use malakt_caldav::{Reason, Trouble};
use malakt_core::notice::{Failure, Place};
use malakt_words::say;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;
use malakt_caldav::http::Discovery;
use malakt_caldav::{service, Input, Outcome, Server};
use malakt_core::caldav::Account;
use malakt_core::{Id, Store};

use crate::db::{self, Db};

const SETTLE: Duration = Duration::from_millis(1500);
const POLL: Duration = Duration::from_secs(60);
const RETRY: [u64; 4] = [5, 10, 20, 40];

pub trait Secrets: Send + Sync {
    fn get(&self, account_id: &str) -> Result<Option<String>, String>;
    fn set(&self, account_id: &str, password: &str) -> Result<(), String>;
    fn delete(&self, account_id: &str) -> Result<(), String>;
}

pub struct Keychain;

impl Keychain {
    fn entry(account_id: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(malakt_ai::keys::service(), &format!("caldav-{account_id}"))
            .map_err(|e| say!("OS のキーチェーンを開けませんでした: {e}", e))
    }
}

impl Secrets for Keychain {
    fn get(&self, account_id: &str) -> Result<Option<String>, String> {
        match Self::entry(account_id)?.get_password() {
            Ok(p) => Ok(Some(p)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(say!(
                "パスワードを OS のキーチェーンから読めませんでした: {e}",
                e
            )),
        }
    }

    fn set(&self, account_id: &str, password: &str) -> Result<(), String> {
        Self::entry(account_id)?
            .set_password(password)
            .map_err(|e| {
                say!(
                    "パスワードを OS のキーチェーンに保存できませんでした: {e}",
                    e
                )
            })
    }

    fn delete(&self, account_id: &str) -> Result<(), String> {
        match Self::entry(account_id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(say!(
                "パスワードを OS のキーチェーンから消せませんでした: {e}",
                e
            )),
        }
    }
}

#[derive(Default)]
pub struct MemorySecrets(std::sync::Mutex<HashMap<String, String>>);

impl Secrets for MemorySecrets {
    fn get(&self, account_id: &str) -> Result<Option<String>, String> {
        Ok(self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(account_id)
            .cloned())
    }

    fn set(&self, account_id: &str, password: &str) -> Result<(), String> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(account_id.into(), password.into());
        Ok(())
    }

    fn delete(&self, account_id: &str) -> Result<(), String> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(account_id);
        Ok(())
    }
}

pub type Discover = Arc<dyn Fn(&str, &str, &str) -> Result<Discovery, String> + Send + Sync>;
pub type Connect = Arc<dyn Fn(&str, &str, &str) -> Box<dyn Server + Send> + Send + Sync>;

pub struct CalDav {
    pub secrets: Arc<dyn Secrets>,
    pub discover: Discover,
    pub connect: Connect,
}

impl Global for CalDav {}

struct SlackCli;

impl malakt_caldav::slack::Cli for SlackCli {
    fn call(&mut self, method: &str, args: &[(&str, String)]) -> Result<String, String> {
        let safe = |v: &str| {
            !v.is_empty()
                && v.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))
        };
        let plain: Vec<(&str, &str)> = args
            .iter()
            .filter(|(_, v)| safe(v))
            .map(|(k, v)| (*k, v.as_str()))
            .collect();
        let mut api = malakt_ai::slack::Api::new(method, &plain)
            .ok_or_else(|| say!("Slack の呼び出し {method} を作れませんでした", method))?;
        for (k, v) in args.iter().filter(|(_, v)| !safe(v)) {
            api = api
                .with_data(k, v)
                .ok_or_else(|| say!("Slack の呼び出し {method} を作れませんでした", method))?;
        }
        api.call()
    }
}

pub fn password_of(secrets: &dyn Secrets, account_id: &str, url: &str) -> Result<String, String> {
    if malakt_caldav::slack::is_slack(url) {
        return Ok(String::new());
    }
    secrets.get(account_id)?.ok_or_else(|| {
        say!("パスワードが保存されていません。アカウントを追加し直してください").into()
    })
}

impl CalDav {
    pub fn system() -> Self {
        malakt_caldav::slack::install(|| Box::new(SlackCli));
        CalDav {
            secrets: Arc::new(Keychain),
            discover: Arc::new(service::discover),
            connect: Arc::new(service::connect),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct State {
    pub syncing: bool,
    pub error: Option<String>,
    #[serde(default)]
    pub held: Option<String>,
    #[serde(default)]
    pub offline: bool,
}

#[derive(Clone)]
struct Beside {
    path: std::path::PathBuf,
    store: Arc<std::sync::Mutex<Option<Store>>>,
}

#[derive(Default)]
struct Saved {
    errors: Vec<Trouble>,
    offline: Vec<String>,
    held: Vec<String>,
    notices: Vec<String>,
    changed: bool,
    settled: Option<u64>,
}

pub struct Syncer {
    db: Entity<Db>,
    running: HashSet<Id>,
    again: HashMap<Id, bool>,
    beside: Option<Beside>,
    states: HashMap<Id, State>,
    settled: HashMap<Id, u64>,
    tries: HashMap<Id, usize>,
    retries: HashMap<Id, Task<()>>,
    pending: Option<Task<()>>,
    remote: bool,
    _watch: Subscription,
}

pub const KEY: &str = "caldav";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    Request { account: Id, poll: bool },
    Forget { account: Id },
}

impl crate::ipc::Shared for Syncer {
    type Cmd = Cmd;

    fn shown(
        &self,
        _only: Option<&HashSet<String>>,
        _cx: &App,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut fields = serde_json::Map::new();
        match serde_json::to_value(&self.states) {
            Ok(states) => {
                fields.insert("states".into(), states);
            }
            Err(error) => eprintln!(
                "{}",
                say!(
                    "CalDAV の同期の状態を送れる形にできませんでした: {error}",
                    error
                )
            ),
        }
        fields
    }

    fn take(&mut self, fields: serde_json::Map<String, serde_json::Value>, cx: &mut Context<Self>) {
        if let Some(states) = crate::ipc::field::<HashMap<Id, State>>(&fields, "states") {
            if self.states != states {
                self.states = states;
                cx.notify();
            }
        }
    }

    fn run(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        match cmd {
            Cmd::Request { account, poll } => self.request(&account, poll, cx),
            Cmd::Forget { account } => self.forget(&account, cx),
        }
    }
}

pub struct Failed(pub SharedString);

impl EventEmitter<Failed> for Syncer {}

struct SharedSyncer(Entity<Syncer>);

impl Global for SharedSyncer {}

pub fn shared(cx: &App) -> Entity<Syncer> {
    cx.global::<SharedSyncer>().0.clone()
}

pub fn connect_system(cx: &mut App) {
    connect(CalDav::system(), cx);
}

pub fn connect(caldav: CalDav, cx: &mut App) {
    cx.set_global(caldav);
    if let Some(syncer) = cx.try_global::<SharedSyncer>().map(|s| s.0.clone()) {
        syncer.update(cx, |s, cx| s.all(true, cx));
    }
}

pub fn init(cx: &mut App) {
    let db = db::shared(cx);
    let remote = crate::ipc::is_child(cx);
    let beside = db.read(cx).store.path().map(|path| Beside {
        path: path.to_owned(),
        store: Arc::default(),
    });
    let syncer = cx.new(|cx| Syncer {
        _watch: cx.observe(&db, |this: &mut Syncer, _, cx| this.soon(cx)),
        db,
        running: HashSet::new(),
        again: HashMap::new(),
        beside,
        states: HashMap::new(),
        settled: HashMap::new(),
        tries: HashMap::new(),
        retries: HashMap::new(),
        pending: None,
        remote,
    });
    cx.set_global(SharedSyncer(syncer.clone()));
    if remote {
        crate::ipc::hold(KEY, &syncer, cx);
        return;
    }
    crate::ipc::share(KEY, &syncer, cx);
    let weak = syncer.downgrade();
    cx.spawn(async move |cx| loop {
        if weak.update(cx, |this, cx| this.all(true, cx)).is_err() {
            break;
        }
        cx.background_executor().timer(POLL).await;
    })
    .detach();
}

fn fingerprint(input: &Input) -> u64 {
    let mut h = DefaultHasher::new();
    for c in &input.calendars {
        c.id.hash(&mut h);
    }
    for l in &input.locals {
        l.key.hash(&mut h);
        l.calendar.hash(&mut h);
        serde_json::to_string(&l.fields)
            .unwrap_or_default()
            .hash(&mut h);
    }
    h.finish()
}

impl Syncer {
    pub(crate) fn states(&self) -> &HashMap<Id, State> {
        &self.states
    }

    pub(crate) fn busy(&self, account_id: &str) -> bool {
        self.running.contains(account_id)
    }

    pub(crate) fn any_busy(&self) -> bool {
        !self.running.is_empty()
    }

    pub fn state(&self, account_id: &str) -> State {
        self.states.get(account_id).cloned().unwrap_or_default()
    }

    fn soon(&mut self, cx: &mut Context<Self>) {
        if self.remote {
            return;
        }
        self.pending = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            let _ = this.update(cx, |this, cx| {
                this.pending = None;
                this.all(false, cx);
            });
        }));
    }

    fn all(&mut self, poll: bool, cx: &mut Context<Self>) {
        if self.remote {
            return;
        }
        let accounts = match self.db.read(cx).store.caldav_accounts() {
            Ok(a) => {
                crate::faults::recover(KEY, cx);
                a
            }
            Err(e) => {
                let text = say!("CalDAV のアカウントを読めませんでした。{e}", e);
                let title = say!("{what} の同期", what = "CalDAV");
                let trouble = [Trouble::new("", Reason::Unreadable, text.clone())];
                let failures = Failure::grouped(&title, Place::Sync, &trouble);
                crate::faults::raise_with(KEY, vec![text.clone()], text, failures, cx);
                return;
            }
        };
        for account in accounts {
            self.request(&account.id, poll, cx);
        }
    }

    fn store<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Store) -> malakt_core::Result<R> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<malakt_core::Result<R>> {
        let Some(beside) = self.beside.clone() else {
            return Task::ready(self.db.update(cx, |db, _| f(&mut db.store)));
        };
        cx.background_executor().spawn(async move {
            let mut held = beside.store.lock().unwrap_or_else(|e| e.into_inner());
            let store = match held.take() {
                Some(store) => store,
                None => Store::open(&beside.path)?,
            };
            f(held.insert(store))
        })
    }

    pub fn request(&mut self, account_id: &str, poll: bool, cx: &mut Context<Self>) {
        if self.remote {
            let account = account_id.to_owned();
            if !crate::ipc::call(KEY, &Cmd::Request { account, poll }, cx) {
                self.failed(say!("CalDAV の同期をアプリに頼めませんでした").into(), cx);
            }
            return;
        }
        if self.running.contains(account_id) {
            *self.again.entry(account_id.to_owned()).or_default() |= poll;
            return;
        }
        if !cx.has_global::<CalDav>() || self.db.read(cx).at_phone() {
            return;
        }
        self.running.insert(account_id.to_owned());
        if poll {
            self.states
                .entry(account_id.to_owned())
                .or_default()
                .syncing = true;
            cx.notify();
        }
        let id = account_id.to_owned();
        let read = self.store(
            {
                let id = id.clone();
                move |store| {
                    let account = store.caldav_account(&id)?;
                    let input = store.caldav_input(&id)?;
                    let print = fingerprint(&input);
                    Ok((account, input, print))
                }
            },
            cx,
        );
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let Ok(Some(sync)) = this.update(cx, |this, cx| this.start(&id, poll, read, cx)) else {
                return;
            };
            let result = sync.await;
            let Ok(saved) = this.update(cx, |this, cx| this.save(&id, result, cx)) else {
                return;
            };
            let saved = saved.await;
            this.update(cx, |this, cx| this.finish(&id, saved, cx)).ok();
        })
        .detach();
    }

    fn rest(&mut self, id: &str, cx: &mut Context<Self>) {
        self.running.remove(id);
        if let Some(poll) = self.again.remove(id) {
            self.request(id, poll, cx);
        }
    }

    fn start(
        &mut self,
        id: &str,
        poll: bool,
        read: malakt_core::Result<(Account, Input, u64)>,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<Outcome, String>>> {
        let (account, input, print) = match read {
            Ok(r) => r,
            Err(malakt_core::Error::NotFound(_)) => {
                self.states.remove(id);
                cx.notify();
                self.rest(id, cx);
                return None;
            }
            Err(e) => {
                self.fail(
                    id,
                    vec![Trouble::new(
                        "",
                        Reason::Unreadable,
                        say!("同期するタスクを読めませんでした。{e}", e),
                    )],
                    cx,
                );
                self.rest(id, cx);
                return None;
            }
        };
        if input.calendars.is_empty() {
            self.states.remove(id);
            cx.notify();
            self.rest(id, cx);
            return None;
        }
        if !poll && self.settled.get(id) == Some(&print) {
            self.rest(id, cx);
            return None;
        }
        self.states.entry(id.to_owned()).or_default().syncing = true;
        cx.notify();
        let caldav = cx.global::<CalDav>();
        let (secrets, connect) = (caldav.secrets.clone(), caldav.connect.clone());
        let id = id.to_owned();
        Some(cx.background_executor().spawn(async move {
            let password = password_of(&*secrets, &id, &account.url)?;
            let mut server = connect(&account.url, &account.username, &password);
            Ok::<Outcome, String>(malakt_caldav::sync(&mut *server, &input))
        }))
    }

    fn save(
        &mut self,
        id: &str,
        result: Result<Outcome, String>,
        cx: &mut Context<Self>,
    ) -> Task<malakt_core::Result<Saved>> {
        let id = id.to_owned();
        self.store(
            move |store| {
                let mut saved = Saved::default();
                let host = store
                    .caldav_account(&id)
                    .map(|a| a.host().to_string())
                    .unwrap_or_default();
                match result {
                    Err(e) => saved
                        .errors
                        .push(Trouble::new(host.clone(), Reason::Failed, e)),
                    Ok(out) => {
                        saved.errors.extend(out.errors.iter().cloned());
                        saved.offline.extend(out.offline.iter().cloned());
                        saved.held.extend(out.held.iter().cloned());
                        saved.notices.extend(out.notices.iter().cloned());
                        match store.apply_caldav(&id, &out) {
                            Ok(a) => {
                                saved.changed = a.changed;
                                saved.errors.extend(
                                    a.errors
                                        .into_iter()
                                        .map(|e| Trouble::new(host.clone(), Reason::Save, e)),
                                );
                            }
                            Err(malakt_core::Error::NotFound(_)) => {}
                            Err(e) => saved.errors.push(Trouble::new(
                                host.clone(),
                                Reason::Save,
                                say!("同期の結果を保存できませんでした。{e}", e),
                            )),
                        }
                    }
                }
                if saved.errors.is_empty() && saved.offline.is_empty() {
                    if let Ok(input) = store.caldav_input(&id) {
                        saved.settled = Some(fingerprint(&input));
                    }
                }
                Ok(saved)
            },
            cx,
        )
    }

    fn finish(&mut self, id: &str, saved: malakt_core::Result<Saved>, cx: &mut Context<Self>) {
        self.running.remove(id);
        let saved = saved.unwrap_or_else(|e| Saved {
            errors: vec![Trouble::new(
                "",
                Reason::Save,
                say!("同期の結果を保存できませんでした。{e}", e),
            )],
            ..Saved::default()
        });
        if saved.changed {
            self.db.update(cx, |_, cx| cx.notify());
        }
        match saved.settled {
            Some(print) => {
                self.settled.insert(id.to_owned(), print);
            }
            None => {
                self.settled.remove(id);
            }
        }
        for n in saved.notices {
            let key = format!("{KEY}-note:{n}");
            crate::faults::raise(&key, vec![n.clone()], n, cx);
        }
        self.hold(id, &saved.held);
        match saved.offline.first() {
            Some(first) if saved.errors.is_empty() => self.wait(id, first.clone(), cx),
            _ => {
                self.tries.remove(id);
                self.retries.remove(id);
                self.fail(id, saved.errors, cx);
            }
        }
        if self.again.remove(id).is_some() {
            self.request(id, false, cx);
        }
    }

    fn wait(&mut self, id: &str, why: String, cx: &mut Context<Self>) {
        let state = self.states.entry(id.to_owned()).or_default();
        state.syncing = false;
        state.offline = true;
        state.error = Some(why);
        cx.notify();
        let tries = self.tries.entry(id.to_owned()).or_default();
        let Some(&seconds) = RETRY.get(*tries) else {
            return;
        };
        *tries += 1;
        let account = id.to_owned();
        let retry = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(seconds))
                .await;
            let _ = this.update(cx, |this, cx| this.request(&account, true, cx));
        });
        self.retries.insert(id.to_owned(), retry);
    }

    fn hold(&mut self, id: &str, held: &[String]) {
        self.states.entry(id.to_owned()).or_default().held = held_text(held);
    }

    fn fail(&mut self, id: &str, errors: Vec<Trouble>, cx: &mut Context<Self>) {
        let state = self.states.entry(id.to_owned()).or_default();
        state.syncing = false;
        state.offline = false;
        state.error = errors.first().map(ToString::to_string);
        let key = fault_key(id);
        if errors.is_empty() {
            crate::faults::remove(&key, cx);
        } else {
            let what = match self.db.read(cx).store.caldav_account(id) {
                Ok(a) => a.kind().name(),
                Err(_) => "CalDAV",
            };
            let title = say!("{what} の同期", what);
            let failures = Failure::grouped(&title, Place::Sync, &errors);
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            let text = failure_text(what, &errors);
            crate::faults::raise_with(&key, errors, text, failures, cx);
        }
        cx.notify();
    }

    pub fn forget(&mut self, id: &str, cx: &mut Context<Self>) {
        self.states.remove(id);
        self.settled.remove(id);
        self.tries.remove(id);
        self.retries.remove(id);
        if !self.remote {
            crate::faults::remove(&fault_key(id), cx);
        }
        cx.notify();
        if self.remote {
            let account = id.to_owned();
            if !crate::ipc::call(KEY, &Cmd::Forget { account }, cx) {
                self.failed(
                    say!("外した CalDAV のアカウントをアプリに知らせられませんでした").into(),
                    cx,
                );
            }
        }
    }

    fn failed(&mut self, text: SharedString, cx: &mut Context<Self>) {
        cx.emit(Failed(text));
    }
}

fn fault_key(id: &str) -> String {
    format!("{KEY}:{id}")
}

fn held_text(held: &[String]) -> Option<String> {
    match held {
        [] => None,
        [only] => Some(only.clone()),
        [first, ..] => Some(say!("{n} 件を送れません。{first}", n = held.len(), first)),
    }
}

fn failure_text(what: &str, errors: &[String]) -> String {
    match errors {
        [only] => say!("{what} の同期に失敗しました。{only}", what, only),
        [first, ..] => say!(
            "{what} の同期に失敗しました（{n} 件）。{first}",
            what,
            n = errors.len(),
            first
        ),
        [] => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::{failure_text, password_of, MemorySecrets, Secrets};

    #[test]
    fn one_failure_is_shown_as_it_is() {
        assert_eq!(
            failure_text("CalDAV", &["k3vq9m2x".to_owned()]),
            "CalDAV の同期に失敗しました。k3vq9m2x"
        );
    }

    #[test]
    fn many_failures_show_the_first_and_the_count() {
        assert_eq!(
            failure_text("CalDAV", &["k3vq9m2x".to_owned(), "p7wd1nzs".to_owned()]),
            "CalDAV の同期に失敗しました（2 件）。k3vq9m2x"
        );
    }

    #[test]
    fn held_tasks_are_told_with_their_count() {
        assert_eq!(super::held_text(&[]), None);
        assert_eq!(
            super::held_text(&["k3vq9m2x".to_owned()]).as_deref(),
            Some("k3vq9m2x")
        );
        assert_eq!(
            super::held_text(&["k3vq9m2x".to_owned(), "p7wd1nzs".to_owned()]).as_deref(),
            Some("2 件を送れません。k3vq9m2x")
        );
    }

    #[test]
    fn memory_secrets_keep_each_account_apart() {
        let secrets = MemorySecrets::default();
        secrets.set("a8ft2kqe", "r5nb7vxc").unwrap();
        secrets.set("m1zh6wyd", "j9ps3gtl").unwrap();
        assert_eq!(
            secrets.get("a8ft2kqe").unwrap().as_deref(),
            Some("r5nb7vxc")
        );
        assert_eq!(
            secrets.get("m1zh6wyd").unwrap().as_deref(),
            Some("j9ps3gtl")
        );
        secrets.delete("a8ft2kqe").unwrap();
        assert_eq!(secrets.get("a8ft2kqe").unwrap(), None);
        assert_eq!(
            secrets.get("m1zh6wyd").unwrap().as_deref(),
            Some("j9ps3gtl")
        );
    }

    #[test]
    fn the_password_comes_from_the_secrets_of_the_account() {
        let secrets = MemorySecrets::default();
        secrets.set("a8ft2kqe", "r5nb7vxc").unwrap();
        assert_eq!(
            password_of(&secrets, "a8ft2kqe", "https://q7xk2mvp.example/dav/").unwrap(),
            "r5nb7vxc"
        );
    }

    #[test]
    fn a_slack_account_needs_no_password() {
        let secrets = MemorySecrets::default();
        let url = malakt_caldav::slack::account_url(&["c4nw8ryt".to_owned()]);
        assert_eq!(password_of(&secrets, "a8ft2kqe", &url).unwrap(), "");
    }
}
