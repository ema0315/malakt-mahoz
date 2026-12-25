use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use malakt_ai::permit::{self, Verdict};
use malakt_ai::{
    clip_tail, http, keys, local, provider, reply, tools, wire, Effort, Provider, Turn,
    MAX_TOOL_OUTPUT_CHARS,
};
use malakt_core::actor::Actor;
use malakt_core::bots::AiBot;
use malakt_core::chats;
use malakt_core::folders::{self, Home};
use malakt_core::pulse::{Begun, REPEAT_PLACE};
use malakt_core::{home, Store};
use serde_json::{json, Value};

use crate::app::Msg;
use crate::seat::Seat;

pub enum Step {
    Text(String),
    Said {
        item: Value,
        turn: Option<Value>,
    },
    Ask {
        question: String,
        answer: Sender<bool>,
    },
    Done(Result<(), String>),
}

#[derive(Clone, PartialEq)]
pub enum State {
    Idle,
    Thinking,
    Asking(String),
    Failed(String),
}

pub struct Chat {
    pub bot: String,
    pub saved: Value,
    pub state: State,
    pub writing: String,
    pub answer: Option<Sender<bool>>,
    pub since: i64,
    pub waiting: bool,
    pub job: Option<Begun>,
    far: Option<Far>,
}

struct Far {
    before: Value,
    said: usize,
    ask: Value,
}

impl Chat {
    pub fn new(id: &str, bot: &str) -> Self {
        Self::load(bot, json!({"id": id, "bot": bot, "items": [], "turns": []}))
    }

    pub fn load(bot: &str, saved: Value) -> Self {
        Self {
            bot: bot.to_owned(),
            saved,
            state: State::Idle,
            writing: String::new(),
            answer: None,
            since: 0,
            waiting: false,
            job: None,
            far: None,
        }
    }

    pub fn begin(id: &str, job: Begun, ai: Value, place: &str) -> Self {
        let now = malakt_core::now_ms();
        let mut chat = Self::new(id, &job.bot.id);
        if !ai.is_null() {
            chat.saved["ai"] = ai;
        }
        chat.push("items", json!({"k": "notice", "t": job.title(), "at": now}));
        chat.push("turns", asked(&job.message(false), place));
        chat.state = State::Thinking;
        chat.since = now;
        chat.job = Some(job);
        chat
    }

    pub fn end_job(&mut self, store: &mut Store) -> malakt_core::Result<()> {
        let Some(job) = &self.job else {
            return Ok(());
        };
        let said = self.items().iter().rev();
        let said = said
            .filter(|item| item["k"] == "assistant")
            .find_map(|item| item["t"].as_str().filter(|text| !text.is_empty()));
        let (failed, text) = match (&self.state, said) {
            (State::Failed(why), _) => (true, why.as_str()),
            (_, Some(said)) => (false, said),
            (_, None) => (true, "返事が空でした"),
        };
        let excerpt = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let kind = job.routine.as_ref().map_or("check_in", |_| "routine");
        let dedupe = format!("{kind}:{}", self.id());
        store.add_bot_check_in_notice(&job.notice(failed), &excerpt, self.id(), &dedupe)?;
        self.job = None;
        Ok(())
    }

    fn said_links(&self) -> impl DoubleEndedIterator<Item = String> + '_ {
        let said = self.items().iter().filter(|i| i["k"] == "assistant");
        said.flat_map(|i| crate::link::read(i["t"].as_str().unwrap_or_default()).1)
            .map(|link| link.url)
    }

    pub fn links(&self) -> usize {
        self.said_links().count()
    }

    pub fn link(&self, ix: usize) -> Option<String> {
        self.said_links().nth(ix)
    }

    pub fn items(&self) -> &[Value] {
        self.saved["items"].as_array().map_or(&[], Vec::as_slice)
    }

    pub fn say_in_app(&mut self, text: &str) {
        let before = self.saved.clone();
        let now = malakt_core::now_ms();
        self.push("items", json!({"k": "user", "t": text, "at": now}));
        self.far = Some(Far {
            before,
            said: self.items().len(),
            ask: Value::Null,
        });
        self.writing.clear();
        self.state = State::Thinking;
        self.since = now;
    }

    pub fn refused_by_app(&mut self) {
        if let Some(far) = self.far.take() {
            self.saved = far.before;
            self.state = State::Idle;
        }
    }

    pub fn told_by_app(&mut self, told: &Value) {
        let Some(far) = &mut self.far else {
            return;
        };
        if let Some(items) = self.saved["items"].as_array_mut() {
            items.truncate(far.said);
            items.extend(told["steps"].as_array().cloned().unwrap_or_default());
        }
        far.ask = told["asks"]["id"].clone();
        self.writing = told["text"].as_str().unwrap_or_default().to_owned();
        self.state = match told["asks"]["text"].as_str() {
            Some(question) => State::Asking(question.to_owned()),
            None => State::Thinking,
        };
        if told["running"] == false {
            self.far = None;
            self.state = State::Idle;
        }
    }

    pub fn left_by_app(&mut self) {
        if self.far.take().is_some() {
            self.writing.clear();
            self.state = State::Failed("アプリが閉じたので、返事が途中で終わりました".into());
        }
    }

    pub fn app_answer(&mut self, allow: bool) -> Option<Value> {
        let ask = std::mem::take(&mut self.far.as_mut()?.ask);
        let answer = if allow { "allow" } else { "deny" };
        Some(json!({"do": "decide", "chat": self.id(), "ask": ask, "answer": answer}))
    }

    pub fn busy(&self) -> bool {
        matches!(self.state, State::Thinking | State::Asking(_))
    }

    pub fn push(&mut self, list: &str, value: Value) {
        match self.saved[list].as_array_mut() {
            Some(items) => items.push(value),
            None => self.saved[list] = json!([value]),
        }
    }

    pub fn title(&self) -> String {
        match &self.job {
            Some(job) => format!("{}: {}", job.bot.name, job.title()),
            None => chats::title(self.items()),
        }
    }

    fn id(&self) -> &str {
        self.saved["id"].as_str().unwrap_or_default()
    }

    pub fn left_waiting(store: &Store) -> malakt_core::Result<Vec<Self>> {
        let mut out = Vec::new();
        for key in store.setting_keys(&waiting_key("*"))? {
            let saved = store.setting(&key)?;
            if let Some(saved) = saved.and_then(|v| serde_json::from_str::<Value>(&v).ok()) {
                let bot = saved["bot"].as_str().unwrap_or_default().to_owned();
                out.push(Self {
                    waiting: true,
                    ..Self::load(&bot, saved)
                });
            }
        }
        Ok(out)
    }

    pub fn save(&mut self, store: &mut Store, db: &Path) -> Result<(), String> {
        let text = |e: malakt_core::Error| e.to_string();
        let Some(_closed) = home::while_app_closed(db).map_err(|e| e.to_string())? else {
            self.saved["bot"] = json!(self.bot);
            self.waiting = true;
            let key = waiting_key(self.id());
            return store
                .set_setting(&key, Some(&self.saved.to_string()))
                .map_err(text);
        };
        self.write(store).map_err(text)
    }

    fn write(&mut self, store: &mut Store) -> malakt_core::Result<()> {
        let waiting = waiting_key(self.id());
        if let Some(mut now) = chats::load(store, self.id())? {
            let list = |v: &Value| v["turns"].as_array().cloned().unwrap_or_default();
            if list(&self.saved).starts_with(&list(&now)) {
                for key in ["items", "turns"] {
                    now[key] = self.saved[key].take();
                }
                self.saved = now;
            } else {
                self.saved["id"] = json!(malakt_core::new_id());
            }
        }
        let id = self.id().to_owned();
        chats::save(store, &id, &self.saved)?;
        chats::touch(
            store,
            chats::Row {
                id,
                title: self.title(),
                bot: Some(self.bot.clone()),
                updated: malakt_core::now_ms(),
                preview: chats::preview(self.items().iter()),
                ..Default::default()
            },
        )?;
        if self.waiting {
            store.set_setting(&waiting, None)?;
            self.waiting = false;
        }
        Ok(())
    }

    pub fn reread(&mut self, store: &Store) -> malakt_core::Result<()> {
        if self.busy() || self.waiting || self.items().is_empty() {
            return Ok(());
        }
        match chats::load(store, self.id())? {
            Some(saved) if saved != self.saved => {
                let grown = saved["items"].as_array().map_or(0, Vec::len) > self.items().len();
                if !self.writing.is_empty() && !grown {
                    return Ok(());
                }
                self.saved = saved;
                self.writing.clear();
                if !matches!(self.state, State::Failed(_)) {
                    self.state = State::Idle;
                }
            }
            Some(_) => {}
            None => *self = Self::new(&malakt_core::new_id(), &self.bot),
        }
        Ok(())
    }
}

fn waiting_key(id: &str) -> String {
    format!("tui.chat.{id}")
}

fn turns_of(saved: &Value) -> Vec<Turn> {
    chats::turns(saved)
        .filter_map(|turn| Turn::restored(turn, |_| None))
        .collect()
}

pub fn asked(text: &str, place: &str) -> Value {
    let note = tools::turn_note(&malakt_core::view::now_for_ai(), place, "");
    json!({"k": "user", "t": format!("{text}{note}")})
}

pub fn runs_here(store: &Store, bot: &str, routine: Option<&str>) -> bool {
    !only_in_app(Seat::of_job(store, bot, routine).0.provider)
}

pub fn run_of(job: &Begun) -> permit::Run {
    permit::Run {
        read_only: job.routine.is_none(),
        instructed: job.routine.is_some(),
        ..Default::default()
    }
}

pub fn repeats(db: &Path, homes: &[Home]) -> Result<(), String> {
    let core = |e: malakt_core::Error| e.to_string();
    let mut store = Store::open(db).map_err(core)?;
    let ask = |store: &mut Store, message: String| {
        let work = Work {
            db: db.to_owned(),
            chat: String::new(),
            bot: store.main_ai_bot().map_err(core)?,
            saved: json!({"turns": [asked(&message, REPEAT_PLACE)]}),
            homes: homes.to_vec(),
            run: Some(permit::Run {
                automatic: true,
                instructed: true,
                ..Default::default()
            }),
        };
        let items = std::cell::RefCell::new(Vec::new());
        think(&work, &|step| {
            if let Step::Said { item, .. } = step {
                if item["k"] != "assistant" || item["t"] != "" {
                    items.borrow_mut().push(item);
                }
            }
        })?;
        Ok(items.into_inner())
    };
    loop {
        let closed = home::while_app_closed(db).map_err(|e| e.to_string())?;
        if closed.is_none() || !malakt_ai::runs::repeat(&mut store, false, ask).map_err(core)? {
            return Ok(());
        }
    }
}

fn only_in_app(provider: Provider) -> bool {
    use Provider::{ChatGpt, Cursor, OpenCode, OpenCodeGo};
    provider.is_agent() || matches!(provider, ChatGpt | Cursor | OpenCode | OpenCodeGo)
}

fn auto_run(store: &Store) -> bool {
    matches!(store.setting("ai.auto_run"), Ok(Some(on)) if on == "1")
}

fn endpoint(store: &Store, provider: Provider, model: &str) -> Result<provider::Endpoint, String> {
    if only_in_app(provider) {
        return Err(format!(
            "{} は、アプリを開いている間に使えます",
            provider.label()
        ));
    }
    let key = keys::lookup(&keys::Keychain, provider, |name| std::env::var(name).ok())?
        .map(|(key, _)| key)
        .or_else(|| (!provider.needs_key()).then(String::new))
        .ok_or_else(|| format!("{} の API キーがありません", provider.label()))?;
    if provider != Provider::Local {
        return provider::endpoint(provider, model, &key);
    }
    let url = store
        .setting("ai.local.url")
        .map_err(|e| e.to_string())?
        .ok_or("ローカル AI の URL を設定に入れてください")?;
    let server = local::identify(&|url, headers| http::probe(url, headers), &url, &key)
        .map_err(|why| malakt_ai::brief(&why).to_owned())?;
    Ok(local::endpoint(&server, &key))
}

pub struct Work {
    pub db: PathBuf,
    pub chat: String,
    pub bot: AiBot,
    pub saved: Value,
    pub homes: Vec<Home>,
    pub run: Option<permit::Run>,
}

pub fn start(work: Work, out: Sender<Msg>) {
    std::thread::spawn(move || {
        let tell = |step| {
            let _ = out.send(Msg::Bot(work.chat.clone(), step));
        };
        let done = think(&work, &tell);
        tell(Step::Done(done));
    });
}

fn think(work: &Work, tell: &dyn Fn(Step)) -> Result<(), String> {
    let core = |e: malakt_core::Error| e.to_string();
    let mut store = Store::open(&work.db).map_err(core)?;
    store.put_folder_skills(folders::read(&work.homes));
    let Seat {
        provider,
        model,
        mut effort,
    } = Seat::of_chat(&store, &work.bot.id, &work.saved);
    let endpoint = endpoint(&store, provider, &model)?;
    let rules = tools::global_skills(&store, tools::skills_room(None)).map_err(core)?;
    let system = tools::system_prompt_as(Some(&work.bot), &rules);
    let tool_list: Vec<_> = tools::definitions()
        .into_iter()
        .filter(|t| !tools::in_app_only(&t.name))
        .collect();
    let shell = malakt_ai::shell::Shell::standard();
    let mut turns = turns_of(&work.saved);
    loop {
        let body = wire::body(
            endpoint.wire,
            &wire::Request {
                model: &model,
                effort,
                system: &system,
                turns: &turns,
                tools: &tool_list,
                fallbacks: endpoint.fallbacks,
                prefix_ttl: endpoint.prefix_ttl,
                media: wire::Media::None,
                plan: endpoint.plan,
            },
        );
        let sent = http::post_json_with(&endpoint.url, &endpoint.headers, &body, &|text| {
            tell(Step::Text(text.to_owned()));
        });
        let response = match sent {
            Err(error) if effort != Effort::Default && reply::refuses_effort(&error) => {
                effort = Effort::Default;
                continue;
            }
            sent => sent?,
        };
        let reply = wire::parse(endpoint.wire, &response)?;
        let calls = reply.calls.clone();
        let mut turn = json!({
            "k": "assistant", "t": reply.text,
            "calls": calls.iter().map(|c| json!({"id": c.id, "name": c.name, "args": c.args}))
                .collect::<Vec<_>>(),
        });
        if let Some(raw) = &reply.raw {
            turn["raw"] = json!({"wire": endpoint.wire, "v": raw});
        }
        tell(Step::Said {
            item: json!({"k": "assistant", "t": reply.text, "at": malakt_core::now_ms()}),
            turn: Some(turn),
        });
        turns.push(reply.into_turn(endpoint.wire));
        if calls.is_empty() {
            return Ok(());
        }
        for call in calls {
            let refused = work.run.and_then(|run| {
                let call = permit::Call {
                    name: &call.name,
                    args: &call.args,
                    plugin_reads: None,
                    borrows: false,
                    relayed: false,
                    always: false,
                };
                match permit::judge(run, call) {
                    Verdict::Run => None,
                    Verdict::Ask => Some("ユーザーが見ていないので、確認できません"),
                    Verdict::Refuse(why) => Some(why),
                }
            });
            let allowed = work.run.is_some()
                || !tools::needs_confirmation(&call.name)
                || auto_run(&store)
                || {
                    let (answer, wait) = std::sync::mpsc::channel();
                    tell(Step::Ask {
                        question: tools::confirmation_text(&store, &call.name, &call.args, &shell),
                        answer,
                    });
                    wait.recv().unwrap_or(false)
                };
            let started = malakt_core::now_ms();
            let result = if let Some(why) = refused {
                Err(why.into())
            } else if allowed {
                let actor = Actor::Bot {
                    id: work.bot.id.clone(),
                    name: work.bot.name.clone(),
                    via: Box::new(Actor::Ai {
                        name: provider.label().to_owned(),
                        run: None,
                    }),
                };
                store.acting(actor, |store| {
                    tools::execute(store, None, &call.name, &call.args)
                })
            } else {
                Err("ユーザーが拒否しました".into())
            };
            let state = match (&result, allowed) {
                (Ok(_), _) => "done",
                (Err(_), false) => "denied",
                _ => "failed",
            };
            let is_error = result.is_err();
            let output = result.unwrap_or_else(|e| e);
            let held = malakt_ai::compact::skills_in(&turns);
            let output = malakt_ai::compact::skills_once(&held, &call.name, output);
            let output = clip_tail(&output, MAX_TOOL_OUTPUT_CHARS);
            tell(Step::Said {
                item: json!({
                    "k": "tool", "t": tools::summary(&call.name, &call.args), "s": state,
                    "d": is_error.then_some(&output), "at": malakt_core::now_ms(),
                    "span": [started, malakt_core::now_ms()],
                }),
                turn: Some(json!({
                    "k": "tool", "id": call.id, "name": call.name, "t": output, "e": is_error,
                })),
            });
            turns.push(Turn::Tool {
                id: call.id,
                name: call.name,
                output,
                is_error,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Desk {
        dir: tempfile::TempDir,
        store: Store,
    }

    impl Desk {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(dir.path().join("q7.sqlite3")).unwrap();
            Self { dir, store }
        }

        fn db(&self) -> PathBuf {
            self.dir.path().join("q7.sqlite3")
        }

        fn open_app(&self) -> std::fs::File {
            drop(home::while_app_closed(&self.db()).unwrap());
            let app = std::fs::File::open(home::running_file(&self.db())).unwrap();
            app.try_lock().unwrap();
            app
        }

        fn say(&mut self, chat: &mut Chat, text: &str) {
            chat.push("items", json!({"k": "user", "t": text}));
            chat.push("turns", json!({"k": "user", "t": text}));
            chat.save(&mut self.store, &self.dir.path().join("q7.sqlite3"))
                .unwrap();
        }

        fn chats(&self) -> Vec<(String, usize)> {
            let index = self.store.setting("ai.chats").unwrap().unwrap();
            let index: Value = serde_json::from_str(&index).unwrap();
            let rows = index["chats"].as_array().unwrap();
            rows.iter()
                .map(|row| {
                    let id = row["id"].as_str().unwrap();
                    let chat = chats::load(&self.store, id).unwrap().unwrap();
                    (id.to_owned(), chat["turns"].as_array().unwrap().len())
                })
                .collect()
        }
    }

    #[test]
    fn a_routine_becomes_a_chat_of_its_bot_and_a_notice_when_it_ends() {
        use malakt_core::repeat::Rule;
        let mut desk = Desk::new();
        let bot = desk.store.create_ai_bot("q7xk2mvp", "").unwrap();
        let start = "2026-07-10 08:00";
        let rule = Rule {
            time: Some("09:00".into()),
            ..Rule::daily("2026-07-11")
        };
        let made = desk
            .store
            .create_routine(None, Some(&bot.id), "m2kx9pqa", Some(&rule), start)
            .unwrap();
        let patch = malakt_core::routine::RoutinePatch {
            prompt: Some("吾輩は猫である。".into()),
            ..Default::default()
        };
        desk.store.update_routine(&made.id, &patch, start).unwrap();
        let now = "2026-07-11 09:00";
        let job = desk.store.begin_job(now, |_, _, _| true).unwrap().unwrap();
        assert!(run_of(&job).instructed && !run_of(&job).read_only);
        let place = job.place(&desk.store).unwrap();
        let ai = json!({"provider": "claude", "model": "k3v8"});
        let mut chat = Chat::begin("c4", job, ai.clone(), &place);
        let asked = chat.saved["turns"][0]["t"].as_str().unwrap();
        assert!(asked.contains("吾輩は猫である。") && asked.contains(&place));
        assert_eq!(chat.saved["ai"], ai);
        assert_eq!(chat.title(), "q7xk2mvp: ルーティン「m2kx9pqa」");
        chat.push(
            "items",
            json!({"k": "assistant", "t": "名前は\nまだ無い。"}),
        );
        chat.state = State::Idle;
        chat.end_job(&mut desk.store).unwrap();
        chat.end_job(&mut desk.store).unwrap();
        let told = desk.store.notices(10).unwrap();
        let told: Vec<_> = told.iter().filter(|n| n.chat_id.is_some()).collect();
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].text, "q7xk2mvp のルーティン「m2kx9pqa」");
        assert_eq!(told[0].excerpt, "名前は まだ無い。");
    }

    #[test]
    fn an_answer_that_comes_while_the_app_is_open_joins_the_chat_after_it_closes() {
        let mut desk = Desk::new();
        let mut chat = Chat::new("c4", "b2");
        desk.say(&mut chat, "k3");
        let app = desk.open_app();
        desk.say(&mut chat, "k5");
        assert_eq!(desk.chats(), [("c4".to_owned(), 1)]);
        assert!(chat.waiting);
        drop(app);
        let mut left = Chat::left_waiting(&desk.store).unwrap();
        assert_eq!(left.len(), 1);
        let db = desk.db();
        left[0].save(&mut desk.store, &db).unwrap();
        assert_eq!(desk.chats(), [("c4".to_owned(), 2)]);
        assert!(Chat::left_waiting(&desk.store).unwrap().is_empty());
    }

    #[test]
    fn a_chat_that_went_on_in_the_app_is_kept_and_the_answer_becomes_another_chat() {
        let mut desk = Desk::new();
        let mut chat = Chat::new("c4", "b2");
        desk.say(&mut chat, "k3");
        let app = desk.open_app();
        desk.say(&mut chat, "k5");
        let in_app = json!({"items": [], "turns": [
            {"k": "user", "t": "k3"}, {"k": "user", "t": "m8"}, {"k": "user", "t": "m9"},
        ]});
        desk.store
            .set_setting(&chats::key("c4"), Some(&in_app.to_string()))
            .unwrap();
        drop(app);
        let db = desk.db();
        chat.save(&mut desk.store, &db).unwrap();
        let chats = desk.chats();
        assert_eq!(chats.len(), 2);
        assert_ne!(chats[0].0, "c4");
        assert_eq!(chats[0].1, 2);
        assert_eq!(chats[1], ("c4".to_owned(), 3));
        assert_eq!(chats::load(&desk.store, "c4").unwrap(), Some(in_app));
    }

    #[test]
    fn a_chat_follows_what_the_app_wrote() {
        let mut desk = Desk::new();
        let mut chat = Chat::new("c4", "b2");
        desk.say(&mut chat, "k3");
        let mut other = Chat::load("b2", chat.saved.clone());
        desk.say(&mut other, "m8");
        chat.reread(&desk.store).unwrap();
        assert_eq!(chat.saved, other.saved);
        desk.store.set_setting(&chats::key("c4"), None).unwrap();
        chat.reread(&desk.store).unwrap();
        assert!(chat.items().is_empty());
        assert_ne!(chat.id(), "c4");
    }

    fn service(answers: Vec<(u16, Value)>) -> (String, std::thread::JoinHandle<Vec<Value>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", door.local_addr().unwrap());
        let served = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for (status, answer) in answers {
                let (stream, _) = door.accept().unwrap();
                let mut reader = BufReader::new(stream);
                let mut size = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let line = line.trim().to_lowercase();
                    if let Some(length) = line.strip_prefix("content-length:") {
                        size = length.trim().parse().unwrap();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                let mut body = vec![0; size];
                reader.read_exact(&mut body).unwrap();
                asked.push(serde_json::from_slice(&body).unwrap());
                let text = answer.to_string();
                let head = format!(
                    "HTTP/1.1 {status} q7\r\ncontent-type: application/json\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n",
                    text.len()
                );
                let mut stream = reader.into_inner();
                stream.write_all((head + &text).as_bytes()).unwrap();
            }
            asked
        });
        (url, served)
    }

    fn says(text: &str) -> (u16, Value) {
        (200, json!({"choices": [{"message": {"content": text}}]}))
    }

    fn calls(name: &str, args: Value) -> (u16, Value) {
        let call = json!({"id": "c1", "type": "function",
            "function": {"name": name, "arguments": args.to_string()}});
        let message = json!({"content": null, "tool_calls": [call]});
        (200, json!({"choices": [{"message": message}]}))
    }

    fn talk(desk: &mut Desk, url: &str, allow: bool) -> (Vec<Value>, usize) {
        let bot = desk.store.ai_bots().unwrap().remove(0);
        let custom = json!([{"n": 3, "name": "w5t2", "url": url, "api": "openai"}]);
        let own = json!({&bot.id: {"provider": "custom-3", "model": "k3v8", "effort": "high"}});
        for (key, value) in [("ai.custom", custom), ("ai.bot.ai", own)] {
            let done = desk.store.set_setting(key, Some(&value.to_string()));
            done.unwrap();
        }
        let work = Work {
            db: desk.db(),
            chat: "c4".into(),
            bot,
            saved: json!({"turns": [{"k": "user", "t": "k3"}]}),
            homes: Vec::new(),
            run: None,
        };
        let turns = std::cell::RefCell::new(Vec::new());
        let asked = std::cell::Cell::new(0);
        think(&work, &|step| match step {
            Step::Said { turn, .. } => turns.borrow_mut().extend(turn),
            Step::Ask { answer, .. } => {
                asked.set(asked.get() + 1);
                answer.send(allow).unwrap();
            }
            _ => {}
        })
        .unwrap();
        (turns.into_inner(), asked.get())
    }

    fn add_task(desk: &mut Desk, description: String) -> String {
        let draft = malakt_core::TaskDraft {
            title: "m9z4q".into(),
            description,
            ..Default::default()
        };
        desk.store.create_task(None, &draft).unwrap().id
    }

    #[test]
    fn a_bot_is_asked_with_its_own_model_and_depth() {
        let mut desk = Desk::new();
        let (url, served) = service(vec![says("m9z4q")]);
        let (turns, _) = talk(&mut desk, &url, true);
        assert_eq!(turns[0]["t"], "m9z4q");
        let asked = served.join().unwrap();
        assert_eq!(asked[0]["model"], "k3v8");
        assert_eq!(asked[0]["reasoning_effort"], "high");
    }

    #[test]
    fn deleting_asks_first_unless_auto_run_is_on() {
        for (auto, asks) in [("0", 1), ("1", 0)] {
            let mut desk = Desk::new();
            let id = add_task(&mut desk, String::new());
            desk.store.set_setting("ai.auto_run", Some(auto)).unwrap();
            let (url, _) = service(vec![calls("delete_task", json!({"id": id})), says("k5")]);
            let (turns, asked) = talk(&mut desk, &url, false);
            assert_eq!(asked, asks);
            assert_eq!(turns[1]["e"], auto == "0");
            assert_eq!(desk.store.task(&id).is_ok(), auto == "0");
        }
    }

    #[test]
    fn a_long_tool_output_keeps_only_its_end() {
        let mut desk = Desk::new();
        let id = add_task(&mut desk, "k".repeat(MAX_TOOL_OUTPUT_CHARS + 50));
        let (url, _) = service(vec![calls("get_task", json!({"id": id})), says("k5")]);
        let (turns, _) = talk(&mut desk, &url, true);
        let output = turns[1]["t"].as_str().unwrap();
        assert!(output.starts_with("（長いので先頭の"), "{output}");
        assert!(output.chars().count() < MAX_TOOL_OUTPUT_CHARS + 50);
    }
}
