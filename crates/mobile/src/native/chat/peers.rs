use std::{
    collections::BTreeSet,
    path::Path,
    sync::{mpsc, Arc, Mutex, PoisonError},
    time::Duration,
};

use anyhow::{anyhow, bail, ensure, Context, Result};
use malakt_ai::{
    api::{self, Group},
    peers::{self, ASK_BOT, LONE_SPLIT},
    tools,
    wire::ToolCall,
};
use malakt_core::{
    bots::AiBot,
    chats::{self, TITLE_CHARS},
    new_id, now_ms, Store,
};
use serde_json::{json, Value};

use super::{jobs, open, saved_chat, stop, usage, work, Turn, Values, STOPPED};

pub(super) const ASKER: &str = "asker";
pub(super) const NOTE: &str = "askNote";
pub(super) const USER: &str = "askUser";

const TOGETHER: &str =
    "このアプリでは、いくつもの bot に同時に送るとき、args をオブジェクトの配列にして 1 回で返す。";
const STEP: Duration = Duration::from_millis(100);

const WAITS_FOR_YOU: &str =
    "この chat_id の会話は、あなたの返事を待っています。返事に書けば伝わります。別の話は chat_id を空にして送ってください。";

static HELD: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
static WAITS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

pub(super) type Talks =
    Arc<dyn Fn(&mut Store, Value, &Values, String) -> Result<Value> + Send + Sync>;

pub(super) struct Peers {
    pub talks: Talks,
    pub bot: AiBot,
    pub workspace: Option<String>,
    pub values: Values,
    pub user: Option<String>,
}

#[derive(Default)]
pub(super) struct Asked {
    pub rows: Vec<Value>,
    pub output: Value,
    pub worked: bool,
}

struct Job {
    bot: AiBot,
    chat: String,
    message: String,
    from: String,
    workspace: Option<String>,
    values: Values,
    running: Mutex<bool>,
}

struct Wait(String, String);

impl Wait {
    fn begin(asker: &str, asked: &str) -> Result<Self> {
        let mut waits = WAITS.lock().unwrap_or_else(PoisonError::into_inner);
        let mut reached = BTreeSet::from([asked]);
        loop {
            ensure!(!reached.contains(asker), WAITS_FOR_YOU);
            let next = waits.iter().filter(|(from, _)| reached.contains(&**from));
            let next: Vec<&str> = next.map(|(_, to)| to.as_str()).collect();
            let before = reached.len();
            reached.extend(next);
            if reached.len() == before {
                break;
            }
        }
        waits.push((asker.to_owned(), asked.to_owned()));
        Ok(Self(asker.to_owned(), asked.to_owned()))
    }
}

impl Drop for Wait {
    fn drop(&mut self) {
        let mut waits = WAITS.lock().unwrap_or_else(PoisonError::into_inner);
        let own = |(from, to): &(String, String)| *from == self.0 && *to == self.1;
        if let Some(at) = waits.iter().position(own) {
            waits.swap_remove(at);
        }
    }
}

struct Hold(String);

impl Hold {
    fn take(chat: &str) -> Option<Self> {
        if work::speaks(chat) {
            return None;
        }
        let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
        held.insert(chat.to_owned()).then(|| Self(chat.to_owned()))
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
        held.remove(&self.0);
    }
}

pub(super) fn definition() -> Option<Value> {
    api::tool(Group::Data, ASK_BOT).map(|t| {
        json!({"name":t.name,"description":format!("{}{TOGETHER}", t.description),"inputSchema":t.schema})
    })
}

fn row(args: &Value, state: &str, why: Option<&str>, span: Value) -> Value {
    json!({"k":"tool","t":tools::summary(ASK_BOT, args),"s":state,"d":why,"span":span})
}

impl Job {
    fn run(&self, path: &Path, talks: &Talks, asker: &Turn) -> Result<Value> {
        let _wait = Wait::begin(&asker.chat, &self.chat)?;
        let _hold = loop {
            asker.check()?;
            if let Some(hold) = Hold::take(&self.chat) {
                break hold;
            }
            std::thread::sleep(STEP);
        };
        let mut s = Store::open(path)?;
        let chat = Some(self.chat.clone());
        let mut original = open(&s, &self.bot.id, chat, self.workspace.as_deref(), None)?;
        original["from"] = json!(self.from);
        self.runs(true);
        let ended = talks(&mut s, original, &self.values, self.message.clone());
        self.runs(false);
        usage::record(&s);
        ended
    }

    fn runs(&self, on: bool) {
        *self.running.lock().unwrap_or_else(PoisonError::into_inner) = on;
    }

    fn stop(&self) {
        let running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if *running {
            let _ = stop(&self.chat);
        }
    }

    fn title(&self) -> String {
        let head = self.message.lines().next().unwrap_or_default();
        format!("{}: {}", self.bot.name, chats::clip(head, TITLE_CHARS))
    }
}

fn reply_in(ended: &Value) -> Result<String> {
    if let Some(why) = ended["failed"].as_str() {
        bail!("{why}");
    }
    let rows = ended["history"].as_array().into_iter().flatten().rev();
    let own = rows.take_while(|row| !row["from"].is_string());
    let said = own.into_iter().find(|row| row["k"] == "assistant");
    Ok(said
        .and_then(|row| row["t"].as_str())
        .unwrap_or_default()
        .to_owned())
}

impl Peers {
    fn job(&self, s: &Store, turn: &Turn, args: &Value) -> Result<Job> {
        let text = |key: &str| args[key].as_str().unwrap_or_default().trim().to_owned();
        let (bot, message, chat) = (text("bot_id"), text("message"), text("chat_id"));
        ensure!(!message.is_empty(), "message が必要です");
        let bot = match bot.as_str() {
            "" => self.bot.clone(),
            id => s.ai_bot(id).map_err(|_| anyhow!(peers::no_bot(id)))?,
        };
        let chat = match chat.as_str() {
            "" => new_id(),
            id => {
                ensure!(id != turn.chat, peers::OWN_CHAT);
                let saved = saved_chat(s, id)?;
                ensure!(saved["id"] == id, "chat_id「{id}」の会話を開けませんでした");
                let theirs = s.ai_bot_or_main(saved["bot"].as_str())?;
                ensure!(
                    theirs.id == bot.id,
                    peers::not_their_chat(id, &theirs.name, &bot.name)
                );
                id.to_owned()
            }
        };
        let mut values = self.values.clone();
        jobs::as_bot(&mut values, &bot.id)?;
        values.remove("style");
        values.entry(ASKER.into()).or_insert(turn.chat.clone());
        let note = peers::asked_note(&self.bot.name, self.user.as_deref());
        values.insert(NOTE.into(), note);
        match &self.user {
            Some(user) => values.insert(USER.into(), user.clone()),
            None => values.remove(USER),
        };
        Ok(Job {
            bot,
            chat,
            message,
            from: self.bot.name.clone(),
            workspace: self.workspace.clone(),
            values,
            running: Mutex::new(false),
        })
    }

    pub fn ask(&self, s: &Store, turn: &Turn, args: &Value) -> Result<Asked> {
        let wanted = match args {
            Value::Array(list) => list.clone(),
            one => vec![one.clone()],
        };
        ensure!(!wanted.is_empty(), "message が必要です");
        let path = s.path().context("プロファイルを開いてください")?;
        let calls: Vec<ToolCall> = wanted
            .iter()
            .map(|args| ToolCall {
                id: String::new(),
                name: ASK_BOT.into(),
                args: args.clone(),
            })
            .collect();
        let lone = peers::lone_split(&calls, &self.bot.id);
        let jobs: Vec<Result<Job>> = wanted
            .iter()
            .enumerate()
            .map(|(at, args)| match lone == Some(at) {
                true => Err(anyhow!(LONE_SPLIT)),
                false => self.job(s, turn, args),
            })
            .collect();
        let from = now_ms();
        let steps: Vec<usize> = wanted
            .iter()
            .map(|args| work::step(turn, None, &row(args, "running", None, Value::Null)))
            .collect();
        let mut asked = Asked::default();
        let mut outputs = Vec::new();
        std::thread::scope(|scope| {
            let (tell, told) = mpsc::channel();
            let mut left = 0;
            let mut ends: Vec<Option<(Result<String>, i64)>> = Vec::new();
            for (at, job) in jobs.iter().enumerate() {
                ends.push(None);
                match job {
                    Err(why) => ends[at] = Some((Err(anyhow!("{why}")), now_ms())),
                    Ok(job) => {
                        left += 1;
                        let tell = tell.clone();
                        scope.spawn(move || {
                            let ended = job.run(path, &self.talks, turn);
                            let _ = tell.send((at, ended.and_then(|ended| reply_in(&ended))));
                        });
                    }
                }
            }
            drop(tell);
            while left > 0 {
                match told.recv_timeout(STEP) {
                    Ok((at, end)) => {
                        left -= 1;
                        let why = end.as_ref().err().map(ToString::to_string);
                        let state = if why.is_some() { "failed" } else { "done" };
                        let shown =
                            row(&wanted[at], state, why.as_deref(), json!([from, now_ms()]));
                        work::step(turn, Some(steps[at]), &shown);
                        ends[at] = Some((end, now_ms()));
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) if !turn.going() => {
                        for job in jobs.iter().flatten() {
                            job.stop();
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            for (at, end) in ends.into_iter().enumerate() {
                let (end, until) = end.unwrap_or_else(|| (Err(anyhow!(STOPPED)), now_ms()));
                let why = end.as_ref().err().map(|why| {
                    let why = why.to_string();
                    malakt_ai::brief(&why).to_owned()
                });
                asked.worked |= why.is_none();
                let state = if why.is_some() { "failed" } else { "done" };
                let shown = row(&wanted[at], state, why.as_deref(), json!([from, until]));
                work::step(turn, Some(steps[at]), &shown);
                asked.rows.push(shown);
                let Ok(job) = &jobs[at] else {
                    outputs.push(json!({ "error": why }));
                    continue;
                };
                let reply = end.as_deref().unwrap_or_default();
                asked.rows.push(json!({
                    "k":"thread","chat":job.chat,"t":job.title(),"reply":reply,
                    "e":why,"ms":until - from,"told":true,
                }));
                let told = peers::answer_of(reply, why.as_deref(), &job.chat);
                outputs.push(match told {
                    Ok(text) => json!(text),
                    Err(text) => json!({ "error": text }),
                });
            }
        });
        asked.output = match outputs.len() {
            1 => outputs.remove(0),
            _ => json!(outputs),
        };
        Ok(asked)
    }
}

#[cfg(test)]
mod tests {
    use super::super::respond_with;
    use super::*;
    use std::sync::mpsc::Sender;

    struct Room {
        s: Store,
        dir: tempfile::TempDir,
        own: AiBot,
        other: AiBot,
        values: Values,
    }

    type Said = (String, Value);

    fn room() -> Room {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("r7k2wx")).unwrap();
        let own = s.create_ai_bot("m2c7yd", "").unwrap();
        let other = s.create_ai_bot("t6wy8k", "").unwrap();
        let bots = json!({&other.id: {"endpoint":"h5","model":"n3v8qd","token":"","selectedModel":"true"}});
        let values = [
            ("endpoint", "h5"),
            ("model", "c35dzq"),
            ("token", ""),
            ("include", "true"),
            ("tools", "true"),
            ("propose", "true"),
            ("message", "吾輩は猫である。"),
            ("bots", &bots.to_string()),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .into();
        Room {
            s,
            dir,
            own,
            other,
            values,
        }
    }

    fn talks(heard: Sender<Said>, reply: fn(&Value) -> String) -> Talks {
        Arc::new(move |s, original, v, message| {
            let again = talks(heard.clone(), reply);
            super::super::answer::alone(s, original, v, message, Some(&again), |v, body| {
                heard
                    .send((v["model"].clone(), body["messages"].clone()))
                    .unwrap();
                Ok(reply(&body["messages"]))
            })
        })
    }

    fn last(messages: &Value) -> &str {
        let all = messages.as_array().unwrap();
        all.last().unwrap()["content"].as_str().unwrap()
    }

    impl Room {
        fn ask(&mut self, talks: &Talks, replies: Vec<String>) -> (Value, Vec<Value>) {
            let original = open(&self.s, &self.own.id, None, None, None).unwrap();
            self.ask_in(original, talks, replies)
        }

        fn ask_in(
            &mut self,
            mut original: Value,
            talks: &Talks,
            replies: Vec<String>,
        ) -> (Value, Vec<Value>) {
            let own = original["values"].take();
            let mut values: Values = serde_json::from_value(own).unwrap();
            values.extend(self.values.clone());
            let mut seen = Vec::new();
            let mut replies = replies.into_iter();
            let done = respond_with(&mut self.s, original, values, Some(talks), |_, body| {
                seen.push(body["messages"].clone());
                Ok(replies.next().unwrap())
            });
            (done.unwrap(), seen)
        }
    }

    fn call(args: Value) -> String {
        json!({"tool": ASK_BOT, "args": args}).to_string()
    }

    #[test]
    fn a_bot_asks_another_bot_and_goes_on_in_the_same_talk() {
        let mut room = room();
        let (tell, heard) = mpsc::channel();
        let talks = talks(tell, |_| "ニャーニャー".into());
        let first = call(json!({"bot_id": room.other.id, "message": "薄暗いじめじめ"}));
        let (done, seen) = room.ask(&talks, vec![first, "書生という人間".into()]);
        assert!(seen[0][0].to_string().contains(ASK_BOT));
        let (model, asked) = heard.recv().unwrap();
        assert_eq!(model, "n3v8qd");
        assert!(last(&asked).starts_with("薄暗いじめじめ"));
        assert!(last(&asked).contains("「m2c7yd」が送った指示"));
        assert!(last(&asked).contains("「吾輩は猫である。」"));
        let rows = done["history"].as_array().unwrap();
        let kinds: Vec<_> = rows.iter().map(|row| row["k"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["user", "tool", "thread", "assistant"]);
        assert_eq!(rows[1]["t"], "ほかの bot に送る: 薄暗いじめじめ");
        assert_eq!(rows[2]["reply"], "ニャーニャー");
        assert_eq!(rows[2]["t"], "t6wy8k: 薄暗いじめじめ");
        let chat = rows[2]["chat"].as_str().unwrap();
        assert!(last(&seen[1]).contains(&format!("ニャーニャー\\nchat_id: {chat}")));
        let kept = open(&room.s, &room.other.id, Some(chat.into()), None, None).unwrap();
        assert_eq!(kept["history"][0]["from"], "m2c7yd");

        let args = json!({"bot_id": room.other.id, "message": "どこで生れたか", "chat_id": chat});
        let wrong = json!({"message": "どこで生れたか", "chat_id": chat});
        let (done, seen) = room.ask(
            &talks,
            vec![call(wrong), call(args), "書生という人間".into()],
        );
        assert!(last(&seen[1]).contains("「t6wy8k」との会話です"));
        let again = heard.recv().unwrap().1.to_string();
        assert!(again.contains("薄暗いじめじめ") && again.contains("ニャーニャー"));
        assert_eq!(done["history"][3]["chat"], chat);
    }

    #[test]
    fn several_bots_work_at_the_same_time_and_a_lone_split_is_refused() {
        let mut room = room();
        let (tell, heard) = mpsc::channel();
        let talks = talks(tell, |asked| {
            static MET: std::sync::Barrier = std::sync::Barrier::new(2);
            MET.wait();
            last(asked).chars().take(3).collect()
        });
        let lone = call(json!({"message": "薄暗い"}));
        let both = call(json!([{"message": "見当が"}, {"message": "どこで"}]));
        let (done, seen) = room.ask(&talks, vec![lone, both, "書生という人間".into()]);
        assert!(last(&seen[1]).contains("分けて実行"));
        assert_eq!(heard.iter().take(2).count(), 2);
        let rows = done["history"].as_array().unwrap().iter();
        let replies: Vec<_> = rows
            .filter(|row| row["k"] == "thread")
            .map(|row| row["reply"].as_str().unwrap())
            .collect();
        assert_eq!(replies, ["見当が", "どこで"]);
    }

    #[test]
    fn removing_something_for_another_bot_is_asked_in_the_talk_that_started_it() {
        let mut room = room();
        let draft = malakt_core::TaskDraft::titled("w4n9zt");
        let task = room.s.create_task(None, &draft).unwrap().id;
        let (tell, _heard) = mpsc::channel();
        let talks = talks(tell, |asked| {
            let said = last(asked);
            match said.split_once("delete:") {
                Some((_, id)) => {
                    let id: String = id.chars().take(26).collect();
                    json!({"tool":"delete_task","args":{"id":id}}).to_string()
                }
                None => "ニャーニャー".into(),
            }
        });
        let ask = json!({"bot_id": room.other.id, "message": format!("delete:{task}")});
        let original = open(&room.s, &room.own.id, None, None, None).unwrap();
        let id = original["id"].as_str().unwrap().to_owned();
        let user = std::thread::spawn(move || {
            let mut after = 0;
            loop {
                let seen = work::watch(&id, after);
                after = seen["revision"].as_u64().unwrap();
                if let Some(ask) = seen["asks"]["id"].as_u64() {
                    work::decide(&id, ask, work::Answer::Allow).unwrap();
                    return seen["asks"]["text"].as_str().unwrap().to_owned();
                }
            }
        });
        let replies = vec![call(ask), "書生という人間".into()];
        let (done, _) = room.ask_in(original, &talks, replies);
        let asked = user.join().unwrap();
        assert!(asked.contains("w4n9zt"), "{asked}");
        assert!(room.s.task(&task).is_err());
        assert_eq!(done["history"][2]["reply"], "ニャーニャー");
    }

    #[test]
    fn stopping_the_talk_stops_the_bots_it_asked() {
        let room = room();
        let (tell, heard) = mpsc::channel();
        let talks: Talks = Arc::new(move |_, original, _, _| {
            let turn = Turn::begin(original["id"].as_str().unwrap());
            tell.send(()).unwrap();
            while turn.going() {
                std::thread::sleep(Duration::from_millis(5));
            }
            bail!(STOPPED)
        });
        let peers = Peers {
            talks,
            bot: room.own.clone(),
            workspace: None,
            values: room.values.clone(),
            user: None,
        };
        let turn = Turn::begin(&new_id());
        let asker = turn.chat.clone();
        let user = std::thread::spawn(move || {
            heard.recv().unwrap();
            stop(&asker).unwrap();
        });
        let s = Store::open(room.dir.path().join("r7k2wx")).unwrap();
        let args = json!({"bot_id": room.other.id, "message": "薄暗い"});
        let asked = peers.ask(&s, &turn, &args).unwrap();
        user.join().unwrap();
        assert_eq!(asked.rows[0]["s"], "failed");
        assert_eq!(asked.rows[1]["e"], STOPPED);
    }

    #[test]
    fn a_bot_that_asks_back_into_the_talk_waiting_for_it_is_refused() {
        let first = Wait::begin("a4k7wz", "b9d3sn").unwrap();
        let second = Wait::begin("b9d3sn", "c44vwx").unwrap();
        let refused = |from, to| Wait::begin(from, to).err().map(|why| why.to_string());
        assert_eq!(refused("b9d3sn", "a4k7wz").unwrap(), WAITS_FOR_YOU);
        assert_eq!(refused("c44vwx", "a4k7wz").unwrap(), WAITS_FOR_YOU);
        assert!(refused("a4k7wz", "c44vwx").is_none());
        drop(second);
        assert!(refused("c44vwx", "a4k7wz").is_none());
        drop(first);
        assert!(refused("b9d3sn", "a4k7wz").is_none());
    }

    #[test]
    fn stopping_the_talk_leaves_the_talks_it_only_waits_for_or_has_finished() {
        let mut room = room();
        let mut chats = Vec::new();
        for _ in 0..2 {
            let original = open(&room.s, &room.other.id, None, None, None).unwrap();
            let id = original["id"].as_str().unwrap().to_owned();
            room.ask_in(
                original,
                &talks(mpsc::channel().0, |_| "ニャーニャー".into()),
                vec!["ニャーニャー".into()],
            );
            chats.push(id);
        }
        let (busy, over) = (chats[0].clone(), chats[1].clone());
        let own = Turn::begin(&busy);
        let _speaking = work::Speaking::begin(&own);
        let next = Arc::new(Mutex::new(None));
        let (tell, heard) = mpsc::channel();
        let done = over.clone();
        let talks: Talks = Arc::new(move |_, original, _, _| {
            let id = original["id"].as_str().unwrap();
            let turn = Turn::begin(id);
            tell.send(()).unwrap();
            if id == done {
                return Ok(json!({"history": []}));
            }
            while turn.going() {
                std::thread::sleep(Duration::from_millis(5));
            }
            bail!(STOPPED)
        });
        let peers = Peers {
            talks,
            bot: room.own.clone(),
            workspace: None,
            values: room.values.clone(),
            user: None,
        };
        let turn = Turn::begin(&new_id());
        let (asker, ended, later) = (turn.chat.clone(), over.clone(), next.clone());
        let user = std::thread::spawn(move || {
            heard.iter().take(2).count();
            crate::pc::desk::until("先の会話が終わる", || {
                let waits = WAITS.lock().unwrap();
                !waits.contains(&(asker.clone(), ended.clone()))
            });
            *later.lock().unwrap() = Some(Turn::begin(&ended));
            stop(&asker).unwrap();
        });
        let bot = &room.other.id;
        let args = json!([
            {"bot_id": bot, "message": "薄暗い", "chat_id": busy},
            {"bot_id": bot, "message": "じめじめ", "chat_id": over},
            {"bot_id": bot, "message": "ニャーニャー"},
        ]);
        let asked = peers.ask(&room.s, &turn, &args).unwrap();
        user.join().unwrap();
        assert_eq!(asked.rows[5]["e"], STOPPED);
        assert!(own.going());
        assert!(next.lock().unwrap().as_ref().unwrap().going());
    }

    #[test]
    fn what_an_asked_bot_spends_is_recorded() {
        let mut room = room();
        let talks: Talks = Arc::new(|_, _, v, _| {
            let mut v = v.clone();
            v.insert("provider".into(), "claude".into());
            let tokens = malakt_ai::usage::Tokens {
                input: 7,
                ..Default::default()
            };
            usage::spent(
                None,
                &v,
                &json!({"model": "n3v8qd", "messages": []}),
                Some(tokens),
            );
            bail!("k7m2xq")
        });
        let ask = call(json!({"bot_id": room.other.id, "message": "薄暗い"}));
        room.ask(&talks, vec![ask, "書生という人間".into()]);
        let kept = room.s.ai_usage_since("anthropic", "").unwrap();
        assert_eq!((kept[0].model.as_str(), kept[0].input), ("n3v8qd", 7));
    }

    #[test]
    fn the_same_request_that_keeps_failing_ends_the_talk() {
        let room = room();
        let mut s = room.s;
        let original = open(&s, &room.own.id, None, None, None).unwrap();
        let mut values: Values = serde_json::from_value(original["values"].clone()).unwrap();
        values.extend(room.values);
        let talks = talks(mpsc::channel().0, |_| "ニャーニャー".into());
        let wrong = call(json!({"bot_id": "h3nd8wzr", "message": "薄暗い"}));
        let mut asked = 0;
        let ended = respond_with(&mut s, original, values, Some(&talks), |_, _| {
            asked += 1;
            Ok(wrong.clone())
        });
        assert_eq!(asked, super::super::SAME_FAILURES);
        assert_eq!(ended.unwrap_err().to_string(), super::super::STUCK);
    }

    #[test]
    fn a_stopped_talk_does_not_wait_for_the_reply_of_the_service() {
        let room = room();
        let mut s = room.s;
        let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", service.local_addr().unwrap());
        let mut values = room.values;
        values.remove("bots");
        values.insert("provider".into(), "local".into());
        values.insert("endpoint".into(), url);
        let original = open(&s, &room.own.id, None, None, None).unwrap();
        let id = original["id"].as_str().unwrap().to_owned();
        let user = std::thread::spawn(move || {
            let (asked, _) = service.accept().unwrap();
            stop(&id).unwrap();
            (service, asked)
        });
        let said = "吾輩は猫である。".to_owned();
        let ended = super::super::alone(&mut s, original, &values, said, &crate::web());
        assert_eq!(ended.unwrap_err().to_string(), STOPPED);
        drop(user.join().unwrap());
    }
}
