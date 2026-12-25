use super::{work, Result, Store, Turn, Values};
use crate::pc::{self, Caller, Pc};
use anyhow::{bail, ensure, Context};
use malakt_ai::script::{Script, ASSISTANT, USER};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

const PARAMS: &str = "ai.cursor_params";
const INLINE: usize = 16 * 1024 * 1024;
const PIECE: usize = 4 * 1024 * 1024;
pub(super) const PC: &str = "acp://pc";
pub(super) const NEEDS_PC: &str = "設定の「シェル」で PC を選んでください";

#[derive(Clone)]
pub(super) struct Place {
    pc: Pc,
    shell: String,
    secret: String,
    profile: PathBuf,
}

pub(super) fn is_agent(v: &Values) -> bool {
    v.get("endpoint").is_some_and(|url| url == PC)
}

pub(super) fn meter(s: &Store, v: &Values, plan: &str, email: Option<String>) -> Result<Value> {
    let more = json!({"usage": plan, "email": email});
    Place::find(s, v)?.ask(v, "", more, &|| true, &|_| {})
}

fn chosen(s: &Store) -> Result<Option<(Pc, String)>> {
    let on = work::choice(s)?;
    let found = pc::saved(s)?.into_iter().find(|pc| pc.id == on.pc);
    Ok(found.map(|pc| (pc, on.shell)))
}

pub(in crate::native) fn at(s: &Store) -> Result<String> {
    let on = work::choice(s)?;
    Ok(format!("{}/{}", on.pc, on.shell))
}

pub(super) fn added(s: &Store) -> Result<Vec<pc::Agent>> {
    Ok(chosen(s)?.map(|(pc, _)| pc.agents).unwrap_or_default())
}

impl Place {
    pub fn at(&self) -> String {
        format!("{}/{}", self.pc.id, self.shell)
    }

    pub fn find(s: &Store, v: &Values) -> Result<Self> {
        let (pc, shell) = chosen(s)?.context(NEEDS_PC)?;
        let secret = v.get("pcSecret").cloned().unwrap_or_default();
        ensure!(!secret.is_empty(), "PC を登録し直してください");
        let profile = s.path().context("プロファイルを開いてください")?;
        Ok(Self {
            pc,
            shell,
            secret,
            profile: profile.to_owned(),
        })
    }

    fn settings(&self, v: &Values, model: &str) -> Result<Kept> {
        let provider = v.get("provider").map(String::as_str).unwrap_or_default();
        let kept = kept(&Store::open(&self.profile)?)?;
        Ok(chosen_of(&kept, provider, model))
    }

    pub fn of(s: &Store, v: &Values) -> Result<Option<Self>> {
        is_agent(v).then(|| Self::find(s, v)).transpose()
    }

    fn hand(&self, v: &Values, file: &Value, going: &dyn Fn() -> bool) -> Result<String> {
        let id = malakt_core::new_id();
        let data = file["data"].as_str().unwrap_or_default().as_bytes();
        let mut at = 0;
        while at < data.len() {
            let piece = &data[at..data.len().min(at + PIECE)];
            let last = at + piece.len() == data.len();
            let more = json!({
                "do": "agent_file", "file": id, "at": at, "last": last,
                "name": file["name"], "data": std::str::from_utf8(piece)?,
            });
            let said = self.ask(v, "", more, going, &|_| {})?;
            if let Some(path) = said["path"].as_str() {
                return Ok(path.to_owned());
            }
            at = said["held"]
                .as_u64()
                .map_or(at + piece.len(), |held| held as usize);
        }
        bail!(
            "「{}」を PC に渡せませんでした",
            file["name"].as_str().unwrap_or_default()
        )
    }

    fn ask(
        &self,
        v: &Values,
        model: &str,
        more: Value,
        going: &dyn Fn() -> bool,
        says: &dyn Fn(&str),
    ) -> Result<Value> {
        let model = Some(model.trim()).filter(|model| *model != "default");
        let mut ask = json!({
            "do": "agent",
            "agent": v.get("provider").context("サービスを選んでください")?,
            "shell": self.shell,
            "model": model.unwrap_or_default(),
        });
        for (key, value) in more.as_object().into_iter().flatten() {
            ask[key] = value.clone();
        }
        let caller = Caller {
            pc: &self.pc,
            secret: &self.secret,
            shell: &self.shell,
            bot: "",
            name: "",
            runs: &[],
        };
        let s = Store::open(&self.profile)?;
        let known = || pc::registered(&s, &self.pc.id);
        ensure!(known(), work::REMOVED);
        let done = pc::done(&caller, ask, &|| going() && known(), says);
        if !known() {
            pc::close(&self.pc.id);
            bail!(work::REMOVED);
        }
        done
    }
}

pub(in crate::native) fn models(s: &Store, v: &Values) -> Result<Value> {
    let model = v.get("model").map(String::as_str).unwrap_or_default();
    let fresh = v.get("fresh").is_some_and(|fresh| fresh == "true");
    let mut said = Place::find(s, v)?.ask(v, model, json!({"fresh": fresh}), &|| true, &|_| {})?;
    let provider = v.get("provider").map(String::as_str).unwrap_or_default();
    let kept = kept(s)?;
    turned(&mut said["controls"], &chosen_of(&kept, provider, ""));
    for row in said["models"].as_array_mut().into_iter().flatten() {
        let model = row["id"].as_str().unwrap_or_default().to_owned();
        turned(&mut row["controls"], &chosen_of(&kept, provider, &model));
    }
    Ok(said)
}

type Kept = BTreeMap<String, String>;

fn kept(s: &Store) -> Result<Kept> {
    let saved = s.setting(PARAMS)?;
    Ok(saved.map_or(Ok(Kept::new()), |saved| serde_json::from_str(&saved))?)
}

fn param_key(provider: &str, model: &str) -> String {
    let model = Some(model.trim()).filter(|model| *model != "default");
    format!("{provider}:{}", model.unwrap_or_default())
}

fn chosen_of(kept: &Kept, provider: &str, model: &str) -> Kept {
    kept.get(&param_key(provider, model))
        .and_then(|saved| serde_json::from_str(saved).ok())
        .unwrap_or_default()
}

fn turned(controls: &mut Value, chosen: &Kept) {
    for control in controls.as_array_mut().into_iter().flatten() {
        let picked = control["id"].as_str().and_then(|id| chosen.get(id));
        let choices = control["choices"].as_array();
        let offered = |value: &&String| {
            choices.is_some_and(|all| all.iter().any(|choice| choice["id"] == value.as_str()))
        };
        if let Some(value) = picked.filter(offered).cloned() {
            control["value"] = json!(value);
        }
    }
}

pub(in crate::native) fn choose(
    s: &mut Store,
    provider: &str,
    model: &str,
    id: &str,
    value: &str,
) -> Result<()> {
    let mut kept = kept(s)?;
    let mut chosen = chosen_of(&kept, provider, model);
    chosen.insert(id.to_owned(), value.to_owned());
    let key = param_key(provider, model);
    kept.insert(key, serde_json::to_string(&chosen)?);
    s.set_setting(PARAMS, Some(&serde_json::to_string(&kept)?))?;
    Ok(())
}

fn script(messages: &[Value]) -> String {
    let text = |message: &Value| message["content"].as_str().unwrap_or_default().to_owned();
    let (system, talk): (Vec<&Value>, Vec<&Value>) = messages
        .iter()
        .partition(|message| message["role"] == "system");
    let system: Vec<String> = system.into_iter().map(text).collect();
    let mut script = Script::new(&system.join("\n\n"));
    script.talk();
    for message in talk {
        let who = match message["role"] == "assistant" {
            true => ASSISTANT,
            false => USER,
        };
        script.says(who, &text(message));
    }
    script.finish()
}

pub(super) fn reply(
    place: Option<&Place>,
    v: &Values,
    payload: &Value,
    turn: Option<&Turn>,
) -> Result<String> {
    let messages = payload["messages"]
        .as_array()
        .context("会話を読めませんでした。会話を開き直してください")?;
    ensure!(!messages.is_empty(), "メッセージを入力してください");
    let (filled, files) = super::attached::told(payload);
    let mut prompt = script(filled["messages"].as_array().unwrap_or(messages));
    let model = payload["model"]
        .as_str()
        .context("モデルを選択してください")?;
    let place = place.context(NEEDS_PC)?;
    let going = || turn.is_none_or(Turn::going);
    let mut room = INLINE;
    let (files, large): (Vec<Value>, Vec<Value>) = files.into_iter().partition(|file| {
        let size = file["data"].as_str().map_or(0, str::len);
        let fits = size <= room;
        room -= if fits { size } else { 0 };
        fits
    });
    for file in &large {
        let path = place.hand(v, file, &going)?;
        prompt = prompt.replace(file["path"].as_str().unwrap_or_default(), &path);
    }
    let more = json!({"prompt": prompt, "effort": payload["reasoning_effort"], "files": files,
        "settings": place.settings(v, model)?});
    let talking = turn.map(work::Talking::begin);
    let says = |text: &str| {
        if let Some(talking) = &talking {
            talking.says(text);
        }
    };
    let done = place.ask(v, model, more, &going, &says)?;
    let text = done["text"].as_str().unwrap_or_default();
    ensure!(!text.trim().is_empty(), super::NO_TEXT);
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::Keys;
    use crate::native::chat::{arrange, ask as say, job, open, stop};
    use crate::pc::desk::{alone, until, Far};
    use std::sync::atomic::Ordering;
    use std::sync::MutexGuard;

    struct Room {
        s: Store,
        bot: String,
        v: Values,
        far: Far,
        dir: tempfile::TempDir,
        _one: MutexGuard<'static, ()>,
    }

    fn room() -> Room {
        let one = alone();
        let far = Far::start("p7a2b4");
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("x6r82k")).unwrap();
        let bot = s.create_ai_bot("t6wy8k", "").unwrap().id;
        s.set_setting("mobile.pcs", Some(&json!([far.row()]).to_string()))
            .unwrap();
        let secret = Keys::generate().unwrap().text();
        let v = [
            ("pcSecret", secret.as_str()),
            ("endpoint", PC),
            ("provider", "claude-code"),
            ("token", ""),
            ("model", "default"),
            ("message", "吾輩は猫である。"),
            ("include", "false"),
        ];
        Room {
            s,
            bot,
            v: Values::from(v.map(|(key, value)| (key.to_owned(), value.to_owned()))),
            far,
            dir,
            _one: one,
        }
    }

    impl Drop for Room {
        fn drop(&mut self) {
            pc::close(&self.far.id);
        }
    }

    #[test]
    fn the_models_and_the_answer_come_from_the_agent_of_the_chosen_pc() {
        let mut room = room();
        let chosen = json!({"pc": room.far.id, "shell": "w8dk3r", "name": "n4rj9w"});
        room.s
            .set_setting(work::SHELL, Some(&chosen.to_string()))
            .unwrap();
        let listed = models(&room.s, &room.v).unwrap();
        assert_eq!(listed["models"][0]["id"], "y9fz3wqd");
        assert_eq!(room.far.ran()[0]["model"], "");
        assert_eq!(room.far.ran()[0]["fresh"], false);
        room.v.insert("model".into(), "y9fz3wqd".into());
        room.v.insert("effort".into(), "ultra".into());
        let chat = open(&room.s, &room.bot, None, None, None).unwrap();
        let web = ureq::Agent::new_with_defaults();
        let chat = say(&mut room.s, chat, room.v.clone(), &web).unwrap();
        assert_eq!(chat["history"][1]["t"], "名前はまだ無い。");
        let sent = &room.far.ran()[1];
        assert_eq!(
            [
                &sent["agent"],
                &sent["shell"],
                &sent["model"],
                &sent["effort"]
            ],
            ["claude-code", "w8dk3r", "y9fz3wqd", "ultra"]
        );
        let asked = sent["prompt"].as_str().unwrap();
        assert!(
            asked.ends_with("# これまでの会話\n## ユーザー\n吾輩は猫である。\n\n## アシスタント\n")
        );
        say(&mut room.s, chat, room.v.clone(), &web).unwrap();
        let prompt = room.far.ran()[2]["prompt"].clone();
        assert!(prompt.as_str().unwrap().ends_with(
            "## アシスタント\n名前はまだ無い。\n\n## ユーザー\n吾輩は猫である。\n\n## アシスタント\n"
        ));
    }

    #[test]
    fn a_setting_of_a_model_is_kept_and_told_to_the_agent_with_the_message() {
        let mut room = room();
        room.v.insert("model".into(), "y9fz3wqd".into());
        choose(&mut room.s, "claude-code", "y9fz3wqd", "fast", "on").unwrap();
        let listed = models(&room.s, &room.v).unwrap();
        assert_eq!(listed["models"][0]["controls"][0]["value"], "on");
        assert_eq!(listed["models"][0]["controls"][0]["usual"], "off");
        let chat = open(&room.s, &room.bot, None, None, None).unwrap();
        let web = ureq::Agent::new_with_defaults();
        say(&mut room.s, chat, room.v.clone(), &web).unwrap();
        assert_eq!(room.far.ran()[1]["settings"], json!({"fast": "on"}));
    }

    #[test]
    fn the_text_is_shown_while_the_agent_answers_and_stopping_ends_it() {
        let room = room();
        room.far.front.hold.store(true, Ordering::SeqCst);
        let chat = open(&room.s, &room.bot, None, None, None).unwrap();
        let id = chat["id"].as_str().unwrap().to_owned();
        let path = room.dir.path().join("x6r82k");
        let v = room.v.clone();
        let saying = std::thread::spawn(move || {
            let mut s = Store::open(path).unwrap();
            let web = ureq::Agent::new_with_defaults();
            say(&mut s, chat, v, &web).unwrap_err().to_string()
        });
        until("途中の文が出る", || {
            work::watch(&id, 0)["text"] == "吾輩は"
        });
        assert!(work::busy());
        stop(&id).unwrap();
        assert_eq!(saying.join().unwrap(), "止めました");
        assert_eq!(room.far.front.stops.lock().unwrap().len(), 1);
        let after = work::watch(&id, 0);
        assert_eq!(
            [&after["running"], &after["text"]],
            [&json!(false), &json!("")]
        );
        room.far.front.hold.store(false, Ordering::SeqCst);
    }

    fn told(chat: &Value) -> Vec<&str> {
        let rows = chat["history"].as_array().unwrap().iter();
        rows.map(|row| row["t"].as_str().unwrap()).collect()
    }

    #[test]
    fn an_agent_that_ends_midway_leaves_the_message_its_text_and_the_reason_in_the_chat() {
        let mut room = room();
        *room.far.front.fails.lock().unwrap() = Some("b4hq9n\nk7vd2x".into());
        let chat = open(&room.s, &room.bot, None, None, None).unwrap();
        let id = chat["id"].as_str().unwrap().to_owned();
        let web = ureq::Agent::new_with_defaults();
        say(&mut room.s, chat, room.v.clone(), &web).unwrap();
        let chat = open(&room.s, &room.bot, Some(id), None, None).unwrap();
        assert_eq!(told(&chat), ["吾輩は猫である。", "吾輩は", "b4hq9n"]);
        assert_eq!(chat["history"][2]["k"], "error");
        *room.far.front.fails.lock().unwrap() = None;
        let chat = say(&mut room.s, chat, room.v.clone(), &web).unwrap();
        assert_eq!(chat["history"][4]["t"], "名前はまだ無い。");
        let prompt = room.far.ran()[1]["prompt"].clone();
        let prompt = prompt.as_str().unwrap();
        assert!(prompt.contains("吾輩は") && !prompt.contains("b4hq9n"));
    }

    #[test]
    fn asking_for_the_models_again_reads_them_anew_on_the_pc() {
        let mut room = room();
        room.v.insert("fresh".into(), "true".into());
        models(&room.s, &room.v).unwrap();
        assert_eq!(room.far.ran()[0]["fresh"], true);
    }

    #[test]
    fn a_pc_removed_while_its_agent_answers_stops_the_agent_and_is_left() {
        let mut room = room();
        room.far.front.hold.store(true, Ordering::SeqCst);
        let chat = open(&room.s, &room.bot, None, None, None).unwrap();
        let id = chat["id"].as_str().unwrap().to_owned();
        let path = room.dir.path().join("x6r82k");
        let v = room.v.clone();
        let saying = std::thread::spawn(move || {
            let mut s = Store::open(path).unwrap();
            let web = ureq::Agent::new_with_defaults();
            say(&mut s, chat, v, &web).unwrap()
        });
        until("途中の文が出る", || {
            work::watch(&id, 0)["text"] == "吾輩は"
        });
        let pc = room.far.id.clone();
        pc::Command::Forget { id: pc.clone() }
            .run(&mut room.s)
            .unwrap();
        let chat = saying.join().unwrap();
        assert_eq!(told(&chat), ["吾輩は猫である。", "吾輩は", work::REMOVED]);
        assert_eq!(room.far.front.stops.lock().unwrap().len(), 1);
        let wait = pc::Now::Wait {
            id: pc,
            after: 0,
            terminal: None,
            shown: 0,
        };
        let left = wait.run().unwrap_err();
        assert_eq!(left.to_string(), "PC につながっていません");
        room.far.front.hold.store(false, Ordering::SeqCst);
    }

    #[test]
    fn a_new_task_is_arranged_by_the_agent_of_the_pc() {
        let mut room = room();
        room.s.set_setting("ai.arrange", Some("1")).unwrap();
        let task = room.s.add_task_in(None, "吾輩は猫である。").unwrap().id;
        let failed = arrange(&mut room.s, &task, room.v.clone(), false);
        assert!(failed.unwrap_err().to_string().contains("反映できません"));
        let prompt = room.far.ran()[0]["prompt"].clone();
        assert!(prompt.as_str().unwrap().contains("吾輩は猫である。"));
    }

    #[test]
    fn a_workspace_icon_is_chosen_by_the_agent_of_the_pc_with_the_coordinator_model() {
        let mut room = room();
        *room.far.front.says.lock().unwrap() = Some("book".into());
        for (key, value) in [
            ("mobile.icon.enabled", "1"),
            ("mobile.ai.coordinator", "xn3v7k"),
        ] {
            room.s.set_setting(key, Some(value)).unwrap();
        }
        let id = room.s.create_workspace(None, "h3nd8wzr").unwrap().id;
        room.v.insert("id".into(), id.clone());
        job(&mut room.s, "icon", room.v.clone()).unwrap();
        let icon = room.s.workspace(&id).unwrap().icon;
        assert_eq!(icon.as_deref(), Some("book"));
        assert_eq!(room.far.ran()[0]["model"], "xn3v7k");
    }

    #[test]
    fn an_agent_needs_a_pc_and_the_agents_added_on_it_are_listed() {
        let mut room = room();
        let mut row = room.far.row();
        row["agents"] = json!([{"id": "custom-1", "name": "k3vn8rtc"}]);
        room.s
            .set_setting("mobile.pcs", Some(&json!([row]).to_string()))
            .unwrap();
        let names = |s: &Store| -> Vec<String> {
            let agents = added(s).unwrap();
            agents.into_iter().map(|agent| agent.name).collect()
        };
        assert_eq!(names(&room.s), ["k3vn8rtc"]);
        room.s.set_setting(work::SHELL, Some("off")).unwrap();
        assert!(names(&room.s).is_empty());
        let refused = models(&room.s, &room.v).unwrap_err();
        assert_eq!(refused.to_string(), NEEDS_PC);
    }

    #[test]
    fn a_job_of_the_main_bot_uses_the_connection_of_that_bot() {
        use malakt_core::{repeat::Rule, TaskDraft};
        let mut room = room();
        let start = "2026-11-27 12:00";
        let task = room.s.create_task(None, &TaskDraft::titled("w4n9zt"));
        let task = task.unwrap().id;
        let rule = Rule::weekly("2026-11-30");
        room.s.set_repeat(&task, Some(&rule), start).unwrap();
        room.s
            .set_repeat_ai(&task, "吾輩は猫である。", start)
            .unwrap();
        room.s.sweep_repeats("2026-12-07 08:00").unwrap();
        let main = room.s.main_ai_bot().unwrap().id;
        let own =
            json!({"endpoint": PC, "provider": "claude-code", "token": "", "model": "y9fz3wqd"});
        let v = Values::from([
            ("bots".to_owned(), json!({main: own}).to_string()),
            ("pcSecret".to_owned(), room.v["pcSecret"].clone()),
        ]);
        job(&mut room.s, "repeat", v).unwrap();
        assert_eq!(room.far.ran()[0]["model"], "y9fz3wqd");
        assert!(room.s.repeat_ai_jobs().unwrap().is_empty());
    }

    #[test]
    fn large_files_reach_a_pc_that_does_not_tell_what_it_holds() {
        let mut room = room();
        let mut files = Vec::new();
        for name in ["m5hq2z.txt", "w8dk3r.txt"] {
            let path = room.dir.path().join(name);
            let line = format!("{name}\n");
            std::fs::write(&path, line.repeat(1024 * 1024)).unwrap();
            files.push(crate::native::chat::attached::put(&room.s, &path).unwrap());
        }
        let mut chat = open(&room.s, &room.bot, None, None, None).unwrap();
        chat["files"] = json!(files);
        room.far.front.silent.store(true, Ordering::SeqCst);
        let web = ureq::Agent::new_with_defaults();
        say(&mut room.s, chat, room.v.clone(), &web).unwrap();
        let ran = room.far.ran();
        let (asked, pieces) = ran.split_last().unwrap();
        assert!(pieces.len() > 1);
        assert_eq!(pieces.last().unwrap()["last"], true);
        assert!(asked["prompt"]
            .as_str()
            .unwrap()
            .contains("q7xk2m/w8dk3r.pdf"));
    }

    #[test]
    fn large_files_go_to_the_pc_in_pieces_before_the_message() {
        let mut room = room();
        let mut files = Vec::new();
        for name in ["m5hq2z.txt", "w8dk3r.txt"] {
            let path = room.dir.path().join(name);
            let line = format!("{name}\n");
            std::fs::write(&path, line.repeat(1024 * 1024)).unwrap();
            files.push(crate::native::chat::attached::put(&room.s, &path).unwrap());
        }
        let mut chat = open(&room.s, &room.bot, None, None, None).unwrap();
        chat["files"] = json!(files);
        room.far.front.forgets.store(true, Ordering::SeqCst);
        let web = ureq::Agent::new_with_defaults();
        say(&mut room.s, chat, room.v.clone(), &web).unwrap();
        let mut ran = room.far.ran();
        let asked = ran.pop().unwrap();
        let starts = ran.iter().filter(|one| one["at"] == 0).count();
        assert_eq!(starts, 2);
        assert_eq!(asked["files"].as_array().unwrap().len(), 1);
        assert_eq!(asked["files"][0]["name"], "m5hq2z.txt");
        assert!(asked["prompt"]
            .as_str()
            .unwrap()
            .contains("q7xk2m/w8dk3r.pdf"));
        assert!(ran.len() > 1);
        assert!(ran.iter().all(|one| one["name"] == "w8dk3r.txt"));
        assert_eq!(ran.last().unwrap()["last"], true);
    }
}
