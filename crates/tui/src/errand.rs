use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;

use malakt_ai::check::{self, Desk, Missed};
use malakt_ai::watch::Snapshot;
use malakt_ai::watched::{self, Round, Watch, Watched};
use malakt_ai::{keys, permit, runs};
use malakt_catch::{Failure, Heard, Listener};
use malakt_core::catch::{self, CatchJob, Caught, Source};
use malakt_core::settings::CATCH_OS;
use malakt_core::{home, new_id, now_ms, Store};
use serde_json::{json, Value};

use crate::app::Msg;
use crate::bot::{self, Chat, Minds, State};
use crate::seat::Seat;

const KEY_WAIT_SECS: i64 = 60;

pub type End = Result<Vec<Value>, String>;

pub enum Told {
    Ask(String, Sender<End>),
    Checked(Vec<Value>, End),
    Ear(Result<Listener, Failure>),
    Heard(Result<Heard, Failure>),
}

#[derive(Clone)]
pub struct Eyes {
    pub read: Arc<dyn Fn(&Watched) -> Result<Snapshot, Missed> + Send + Sync>,
    pub me: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    pub key: Arc<dyn Fn(&Seat) -> bool + Send + Sync>,
}

impl Default for Eyes {
    fn default() -> Self {
        Self {
            read: Arc::new(check::read_here),
            me: Arc::new(check::me_here),
            key: Arc::new(has_key),
        }
    }
}

enum Errand {
    Check(Sender<End>),
    Catch(CatchJob),
}

#[derive(Default)]
enum Ear {
    #[default]
    Closed,
    Opening,
    Open(#[allow(dead_code)] Listener),
    Failed,
}

#[derive(Default)]
pub struct Errands {
    pub eyes: Eyes,
    running: HashMap<String, (Chat, Errand)>,
    checking: bool,
    ear: Ear,
    no_key: Option<i64>,
    pub trouble: Option<String>,
}

struct Checking<'a> {
    store: &'a mut Store,
    eyes: Eyes,
    out: &'a Sender<Msg>,
    tasks: Vec<Value>,
    said: Vec<Value>,
}

impl Desk for Checking<'_> {
    async fn store<T>(
        &mut self,
        work: impl FnOnce(&mut Store) -> Result<T, String>,
    ) -> Result<T, String> {
        work(self.store)
    }

    async fn read(&mut self, link: &Watched) -> Result<Snapshot, Missed> {
        (self.eyes.read)(link)
    }

    async fn me(&mut self) -> Option<String> {
        (self.eyes.me)()
    }

    async fn ask(&mut self, round: &Round, _: &str, message: String) -> Result<(), String> {
        let tasks = round.tasks().into_iter();
        self.tasks = tasks
            .map(|(id, title)| json!({"id": id, "title": title}))
            .collect();
        let gone = "ターミナル版が閉じました";
        let (end, ended) = channel();
        let ask = Msg::Errand(Told::Ask(message, end));
        self.out.send(ask).map_err(|_| gone)?;
        self.said = ended.recv().map_err(|_| gone)??;
        Ok(())
    }
}

fn check(db: &Path, last: Option<i64>, eyes: Eyes, out: &Sender<Msg>) -> (Vec<Value>, End) {
    let mut store = match Store::open(db) {
        Ok(store) => store,
        Err(why) => return (Vec::new(), Err(why.to_string())),
    };
    let mut desk = Checking {
        store: &mut store,
        eyes,
        out,
        tasks: Vec::new(),
        said: Vec::new(),
    };
    let done = check::wait(check::check(&mut desk, last));
    (desk.tasks, done.map(|_| desk.said))
}

fn has_key(seat: &Seat) -> bool {
    let env = |name: &str| std::env::var(name).ok();
    let key = || keys::lookup(&keys::Keychain, seat.provider, env);
    !seat.provider.needs_key() || !matches!(key(), Ok(None))
}

impl Errands {
    pub fn app_opened(&mut self) {
        self.ear = Ear::Closed;
    }

    pub fn begin(
        &mut self,
        store: &mut Store,
        minds: &Minds,
        db: &Path,
        out: &Sender<Msg>,
    ) -> malakt_core::Result<()> {
        let Some(_closed) = home::while_app_closed(db)? else {
            return Ok(());
        };
        runs::release(store)?;
        self.listen(store, out)?;
        let bot = store.main_ai_bot()?.id;
        if !bot::runs_here(store, &bot, None) {
            return Ok(());
        }
        let now = now_ms() / 1000;
        let looked = self.no_key.is_some_and(|at| now - at < KEY_WAIT_SECS);
        if !self.checking && !looked && Watch::read(store, true)?.due(watched::last(store), now) {
            let has_key = (self.eyes.key)(&Seat::of_bot(store, &bot));
            self.no_key = (!has_key).then_some(now);
            if has_key {
                let last = watched::start(store, now)?;
                self.checking = true;
                let (db, eyes, out) = (db.to_owned(), self.eyes.clone(), out.clone());
                std::thread::spawn(move || {
                    let (tasks, end) = check(&db, last, eyes, &out);
                    let _ = out.send(Msg::Errand(Told::Checked(tasks, end)));
                });
            }
        }
        let catching = |(_, errand): &(Chat, Errand)| matches!(errand, Errand::Catch(_));
        while !self.running.values().any(catching) {
            let Some(job) = store.take_catch()? else {
                break;
            };
            let message = catch::prompt(&job);
            let run = permit::Run {
                automatic: true,
                caught: true,
                ..Default::default()
            };
            self.ask(minds, &bot, message, catch::PLACE, run, Errand::Catch(job));
            self.settle(store)?;
        }
        Ok(())
    }

    fn listen(&mut self, store: &Store, out: &Sender<Msg>) -> malakt_core::Result<()> {
        if !CATCH_OS.read(store)? || !malakt_catch::supported() {
            self.ear = Ear::Closed;
            return Ok(());
        }
        if !matches!(self.ear, Ear::Closed) {
            return Ok(());
        }
        self.ear = Ear::Opening;
        let out = out.clone();
        std::thread::spawn(move || {
            let heard = out.clone();
            let sink = move |told| {
                let _ = heard.send(Msg::Errand(Told::Heard(told)));
            };
            let own = vec![home::APP_NAME.to_owned(), home::APP_ID.to_owned()];
            let ear = malakt_catch::listen(own, Box::new(sink));
            let _ = out.send(Msg::Errand(Told::Ear(ear)));
        });
        Ok(())
    }

    fn ask(
        &mut self,
        minds: &Minds,
        bot: &str,
        message: String,
        place: &str,
        run: permit::Run,
        errand: Errand,
    ) {
        let id = new_id();
        let (mut chat, sent) = minds.alone(&id, bot, &message, place, run);
        if let Err(why) = sent {
            chat.state = State::Failed(why);
        }
        self.running.insert(id, (chat, errand));
    }

    pub fn told(
        &mut self,
        told: Told,
        store: &mut Store,
        minds: &Minds,
        db: &Path,
    ) -> Result<(), String> {
        let text = |e: malakt_core::Error| e.to_string();
        match told {
            Told::Ask(message, end) => {
                let run = permit::Run {
                    automatic: true,
                    ..Default::default()
                };
                let bot = store.main_ai_bot().map_err(text)?.id;
                self.ask(minds, &bot, message, check::PLACE, run, Errand::Check(end));
                self.settle(store).map_err(text)
            }
            Told::Checked(tasks, end) => {
                self.checking = false;
                let why = end.as_ref().err();
                let why = why.map(|why| format!("定期チェック: {}", malakt_ai::brief(why)));
                runs::hold(store, "watch", &tasks, end).map_err(text)?;
                why.map_or(Ok(()), Err)
            }
            Told::Ear(Ok(ear)) => {
                if matches!(self.ear, Ear::Opening) {
                    self.ear = Ear::Open(ear);
                }
                Ok(())
            }
            Told::Ear(Err(why)) | Told::Heard(Err(why)) => {
                if matches!(self.ear, Ear::Closed) {
                    return Ok(());
                }
                self.ear = Ear::Failed;
                Err(why.to_string())
            }
            Told::Heard(Ok(heard)) => {
                let closed = home::while_app_closed(db).map_err(|e| e.to_string())?;
                if closed.is_some() && !matches!(self.ear, Ear::Closed) {
                    let caught = Caught {
                        source: Source::Os,
                        app: heard.app,
                        title: heard.title,
                        body: heard.body,
                    };
                    store.hear_catch(&caught).map_err(text)?;
                }
                Ok(())
            }
        }
    }

    pub fn hear(
        &mut self,
        id: &str,
        store: &mut Store,
        minds: &Minds,
    ) -> Option<Result<(), String>> {
        let (chat, _) = self.running.get_mut(id)?;
        let heard = minds.hear(id, chat, |_| Ok(()));
        let settled = self.settle(store).map_err(|e| e.to_string());
        Some(heard.and(settled))
    }

    fn settle(&mut self, store: &mut Store) -> malakt_core::Result<()> {
        let idle = |(id, (chat, _)): (&String, &(Chat, Errand))| (!chat.busy()).then(|| id.clone());
        let ended: Vec<_> = self.running.iter().filter_map(idle).collect();
        for id in ended {
            let Some((chat, errand)) = self.running.remove(&id) else {
                continue;
            };
            let end = match &chat.state {
                State::Failed(why) => Err(why.clone()),
                _ => {
                    let items = chat.items().iter();
                    Ok(items.filter(|item| item["k"] != "user").cloned().collect())
                }
            };
            match errand {
                Errand::Check(done) => {
                    let _ = done.send(end);
                }
                Errand::Catch(job) => {
                    let end = runs::caught(store, &job, end)?;
                    if let Err(why) = &end {
                        self.trouble = Some(malakt_ai::brief(why).to_owned());
                    }
                    runs::hold(store, "catch", &[], end)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::tests::{calls, says, seat, service, Desk as Room};
    use malakt_ai::watch::Activity;
    use malakt_core::catch::CatchPatch;
    use malakt_core::settings::WATCH;
    use malakt_core::TaskDraft;
    use std::sync::mpsc::Receiver;
    use std::sync::Mutex;
    use std::time::Duration;

    struct Table {
        room: Room,
        minds: Minds,
        out: Sender<Msg>,
        inbox: Receiver<Msg>,
        errands: Errands,
        at: Arc<Mutex<&'static str>>,
    }

    impl Table {
        fn new(url: &str) -> Self {
            let mut room = Room::new();
            seat(&mut room, url);
            let (out, inbox) = channel();
            let minds = Minds::new(&room.db(), Vec::new(), out.clone()).unwrap();
            let at = Arc::new(Mutex::new("2026-11-25T02:00:00Z"));
            let now = at.clone();
            let read = move |_: &Watched| {
                Ok(Snapshot {
                    title: "k3vn8rtc".into(),
                    state: "オープン".into(),
                    events: vec![Activity {
                        at: (*now.lock().unwrap()).into(),
                        who: "h3nd8wzr".into(),
                        what: "コメント".into(),
                        body: "名前はまだ無い。".into(),
                    }],
                })
            };
            let errands = Errands {
                eyes: Eyes {
                    read: Arc::new(read),
                    me: Arc::new(|| None),
                    key: Arc::new(|_| true),
                },
                ..Default::default()
            };
            Self {
                room,
                minds,
                out,
                inbox,
                errands,
                at,
            }
        }

        fn begin(&mut self) {
            let (db, store) = (self.room.db(), &mut self.room.store);
            let begun = self.errands.begin(store, &self.minds, &db, &self.out);
            begun.unwrap();
        }

        fn finish(&mut self) {
            self.begin();
            while self.errands.checking || !self.errands.running.is_empty() {
                let db = self.room.db();
                let store = &mut self.room.store;
                match self.inbox.recv_timeout(Duration::from_secs(2)).unwrap() {
                    Msg::Bot(id) => {
                        self.errands.hear(&id, store, &self.minds).unwrap().unwrap();
                    }
                    Msg::Errand(told) => {
                        self.errands.told(told, store, &self.minds, &db).unwrap();
                    }
                    _ => {}
                }
                self.begin();
            }
        }

        fn catch(&mut self) {
            let store = &mut self.room.store;
            let rule = store.create_catch_rule("p2syj7").unwrap();
            let patch = CatchPatch {
                prompt: Some("吾輩は猫である。".into()),
                ..Default::default()
            };
            store.update_catch_rule(&rule.id, &patch).unwrap();
            store.set_setting(WATCH.key, Some("0")).unwrap();
            let caught = Caught {
                source: Source::Os,
                app: "v8kq3m".into(),
                title: "m9z4q".into(),
                body: "どこで生れたか".into(),
            };
            store.hear_catch(&caught).unwrap();
        }
    }

    #[test]
    fn progress_on_a_link_of_a_task_is_given_to_the_main_bot_and_kept_in_the_runs() {
        let (url, served) = service(vec![says("k5")]);
        let mut table = Table::new(&url);
        let mut draft = TaskDraft::titled("w4n9zt");
        draft.urls = vec!["https://github.com/q7xk2m/t4hz9w/pull/7".into()];
        table.room.store.create_task(None, &draft).unwrap();
        table.finish();
        assert!(runs::all(&table.room.store).unwrap().is_empty());
        *table.at.lock().unwrap() = "2026-11-25T03:00:00Z";
        table.finish();
        assert!(runs::all(&table.room.store).unwrap().is_empty());
        let store = &mut table.room.store;
        store.set_setting(watched::LAST, Some("0")).unwrap();
        table.finish();
        assert!(served.join().unwrap()[0].to_string().contains("w4n9zt"));
        let kept = runs::all(&table.room.store).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0]["kind"], "watch");
        assert_eq!(kept[0]["tasks"][0]["title"], "w4n9zt");
        assert_eq!(kept[0]["items"][0]["t"], "k5");
    }

    #[test]
    fn a_check_waits_for_the_key_of_the_main_bot() {
        let mut table = Table::new("http://q7xk2mvp.example/v1");
        table.errands.eyes.key = Arc::new(|_| false);
        table.finish();
        assert_eq!(watched::last(&table.room.store), None);
        table.errands.eyes.key = Arc::new(|_| true);
        table.finish();
        assert_eq!(watched::last(&table.room.store), None);
        table.errands.no_key = Some(now_ms() / 1000 - KEY_WAIT_SECS);
        table.finish();
        assert!(watched::last(&table.room.store).is_some());
    }

    #[test]
    fn what_ended_while_the_app_was_open_is_kept_in_the_runs_after_it_closes() {
        let mut table = Table::new("http://q7xk2mvp.example/v1");
        table.room.store.set_setting(WATCH.key, Some("0")).unwrap();
        let app = table.room.open_app();
        let tasks = vec![json!({"id": "x6r82k", "title": "w4n9zt"})];
        let told = Told::Checked(tasks, Ok(vec![json!({"k": "assistant", "t": "k5"})]));
        let (db, store) = (table.room.db(), &mut table.room.store);
        table.errands.told(told, store, &table.minds, &db).unwrap();
        table.begin();
        assert!(runs::all(&table.room.store).unwrap().is_empty());
        drop(app);
        table.errands = Errands::default();
        table.begin();
        table.begin();
        let kept = runs::all(&table.room.store).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0]["tasks"][0]["title"], "w4n9zt");
    }

    #[test]
    fn a_caught_notification_is_given_to_the_main_bot_which_cannot_delete() {
        let delete = calls("delete_task", json!({"id": "x6r82k"}));
        let (url, served) = service(vec![delete, says("k5")]);
        let mut table = Table::new(&url);
        table.catch();
        table.finish();
        let asked = served.join().unwrap();
        assert!(asked[0].to_string().contains("どこで生れたか"));
        assert!(asked[1].to_string().contains("外部通知からの実行では"));
        assert!(table.room.store.catch_jobs().unwrap().is_empty());
        assert_eq!(runs::all(&table.room.store).unwrap()[0]["kind"], "catch");
    }

    #[test]
    fn errands_are_left_for_the_app_while_it_is_open() {
        let mut table = Table::new("http://q7xk2mvp.example/v1");
        table.catch();
        let store = &mut table.room.store;
        store.set_setting(WATCH.key, Some("1")).unwrap();
        let _app = table.room.open_app();
        table.finish();
        assert!(!table.room.store.catch_jobs().unwrap()[0].failed);
        assert_eq!(watched::last(&table.room.store), None);
    }
}
