use super::{work, Result, Store, Turn, Values};
use crate::pc::{self, Caller};
use anyhow::{bail, ensure, Context};
use malakt_ai::gauge::Plan;
use malakt_ai::provider::{Effort, Provider};
use malakt_ai::speed::Speed;
use malakt_ai::tools::SLACK_FETCH;
use malakt_ai::wire;
use malakt_screens::native::{
    pcs::{self, on as chosen, Pc},
    services::PC,
};
use malakt_words::{mark, say, tell};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

const PARAMS: &str = "ai.cursor_params";
const INLINE: usize = 16 * 1024 * 1024;
const PIECE: usize = 4 * 1024 * 1024;
pub(super) const NEEDS_PC: &str = mark!("設定の「シェル」で PC を選んでください");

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

pub(super) fn meter(s: &Store, v: &Values, plan: Plan, email: Option<String>) -> Result<Value> {
    let more = if plan.needs_official_usage() {
        json!({"officialUsage": plan.name(), "agent": ""})
    } else {
        json!({"usage": plan.name(), "email": email})
    };
    Place::find(s, v)?.ask(v, "", more, &|| true, &|_| {})
}

impl Place {
    pub fn at(&self) -> String {
        format!("{}/{}", self.pc.id, self.shell)
    }

    pub fn find(s: &Store, v: &Values) -> Result<Self> {
        let (pc, shell) = chosen(s)?.context(tell(NEEDS_PC))?;
        let secret = v.get("pcSecret").cloned().unwrap_or_default();
        ensure!(!secret.is_empty(), say!("PC を登録し直してください"));
        let profile = s.path().context(say!("プロファイルを開いてください"))?;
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

    pub fn slack(&self, url: &str) -> Result<String> {
        let caller = Caller {
            pc: &self.pc,
            shell: &self.shell,
            secret: &self.secret,
            bot: "",
            name: "",
            runs: &[],
        };
        let ask = json!({"do": "tool", "name": SLACK_FETCH, "args": {"url": url}});
        let told = pc::done(&caller, ask, &|| true, &|_| {});
        pc::settle(work::busy());
        Ok(told?.as_str().unwrap_or_default().to_owned())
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
        bail!(say!(
            "「{name}」を PC に渡せませんでした",
            name = file["name"].as_str().unwrap_or_default()
        ))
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
            "agent": v.get("provider").context(say!("サービスを選んでください"))?,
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
        let known = || pcs::registered(&s, &self.pc.id);
        ensure!(known(), tell(work::REMOVED));
        let done = pc::done(&caller, ask, &|| going() && known(), says);
        if !known() {
            pc::close(&self.pc.id);
            bail!(tell(work::REMOVED));
        }
        done
    }
}

pub(in crate::native) fn models(s: &Store, v: &Values) -> Result<Value> {
    let model = v.get("model").map(String::as_str).unwrap_or_default();
    let fresh = v.get("fresh").is_some_and(|fresh| fresh == "true");
    let mut said = Place::find(s, v)?.ask(v, model, json!({"fresh": fresh}), &|| true, &|_| {})?;
    let provider = v.get("provider").map(String::as_str).unwrap_or_default();
    show_chosen(s, provider, &mut said)?;
    Ok(said)
}

pub(in crate::native) fn show_chosen(s: &Store, provider: &str, said: &mut Value) -> Result<()> {
    if let Some(rows) = said["models"].as_array_mut() {
        recommend(provider, rows);
    }
    let kept = kept(s)?;
    if let Some(controls) = said.get_mut("controls") {
        turned(controls, &chosen_of(&kept, provider, ""));
    }
    for row in said["models"].as_array_mut().into_iter().flatten() {
        let model = row["id"].as_str().unwrap_or_default().to_owned();
        if let Some(controls) = row.get_mut("controls") {
            turned(controls, &chosen_of(&kept, provider, &model));
        }
    }
    Ok(())
}

fn recommend(provider: &str, rows: &mut [Value]) {
    let Some(agent) = Provider::parse(provider).filter(|p| p.runs_cli()) else {
        return;
    };
    let ids: Vec<&str> = rows.iter().filter_map(|row| row["id"].as_str()).collect();
    let picks = agent.recommended(&ids);
    let place = |row: &Value| picks.iter().position(|id| row["id"] == id.as_str());
    rows.sort_by_key(|row| place(row).unwrap_or(picks.len()));
    for row in rows.iter_mut() {
        if place(row).is_some() {
            row["pick"] = json!(true);
        }
    }
}

pub(super) fn speed(s: &Store, model: &str) -> Result<Speed> {
    Ok(Speed::of(&kept(s)?, model))
}

pub(in crate::native) fn here(s: &Store, v: &Values) -> Result<Value> {
    let mut v = v.clone();
    v.insert("provider".into(), String::new());
    Place::find(s, &v)?.ask(&v, "", json!({"here": true}), &|| true, &|_| {})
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

pub(super) struct Asked<'a> {
    pub prompt: &'a str,
    pub model: &'a str,
    pub effort: Effort,
    pub turns: &'a [wire::Turn],
}

pub(super) fn reply(
    place: Option<&Place>,
    v: &Values,
    asked: &Asked,
    turn: Option<&Turn>,
    shown: &dyn Fn(&str),
) -> Result<String> {
    let mut prompt = asked.prompt.to_owned();
    let place = place.context(tell(NEEDS_PC))?;
    let going = || turn.is_none_or(Turn::going);
    let mut room = INLINE;
    let files = asked.turns.iter().flat_map(|turn| match turn {
        wire::Turn::Files(parts) => parts.as_slice(),
        _ => &[],
    });
    let files = files.filter_map(super::attached::carried);
    let (files, large): (Vec<Value>, Vec<Value>) = files.partition(|file| {
        let size = file["data"].as_str().map_or(0, str::len);
        let fits = size <= room;
        room -= if fits { size } else { 0 };
        fits
    });
    for file in &large {
        let path = place.hand(v, file, &going)?;
        prompt = prompt.replace(file["path"].as_str().unwrap_or_default(), &path);
    }
    let more = json!({"prompt": prompt, "effort": asked.effort.wire(), "files": files,
        "settings": place.settings(v, asked.model)?,
        "chat": turn.map(|turn| turn.chat.as_str()),
        "work": malakt_ai::side::of_work(asked.turns)});
    let talking = turn.map(work::Talking::begin);
    let says = |text: &str| {
        shown(text);
        if let Some(talking) = &talking {
            talking.says(text);
        }
    };
    let done = place.ask(v, asked.model, more, &going, &says)?;
    Ok(done["text"].as_str().unwrap_or_default().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_screens::native::pcs::added;

    #[test]
    fn cursor_on_a_pc_puts_its_recommended_models_first() {
        let ids = ["composer-2.5", "amazon-ergo", "grok-4.7"];
        for service in ["cursor", "acp-cursor"] {
            let mut said = json!({"models": ids.map(|id| json!({"id": id, "name": id}))});
            show_chosen(&Store::open_in_memory().unwrap(), service, &mut said).unwrap();
            assert_eq!(
                said["models"],
                json!([
                    {"id": "grok-4.7", "name": "grok-4.7", "pick": true},
                    {"id": "composer-2.5", "name": "composer-2.5", "pick": true},
                    {"id": "amazon-ergo", "name": "amazon-ergo"},
                ]),
                "{service}"
            );
        }
    }

    #[test]
    fn an_agent_needs_a_pc_and_the_agents_added_on_it_are_listed() {
        let mut s = Store::open_in_memory().unwrap();
        let row = json!({"id": "x6r82k", "name": "p7a2b4", "port": 1, "addresses": [], "added": 1,
            "agents": [{"id": "custom-1", "name": "k3vn8rtc"}]});
        s.set_setting("mobile.pcs", Some(&json!([row]).to_string()))
            .unwrap();
        let names = |s: &Store| -> Vec<String> {
            let agents = added(s).unwrap();
            agents.into_iter().map(|agent| agent.name).collect()
        };
        assert_eq!(names(&s), ["k3vn8rtc"]);
        s.set_setting(pcs::SHELL, Some("off")).unwrap();
        assert!(names(&s).is_empty());
        let refused = models(&s, &Values::new()).unwrap_err();
        assert_eq!(refused.to_string(), NEEDS_PC);
    }

    #[test]
    fn the_settings_of_an_agent_are_kept_for_each_service_and_model() {
        assert_eq!(param_key("q7xk2m", " t4hz9w "), "q7xk2m:t4hz9w");
        assert_eq!(param_key("q7xk2m", "default"), "q7xk2m:");
    }
}
