use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;
use malakt_caldav::http::Discovery;
use malakt_caldav::{service, Input, Outcome, Server};
use malakt_core::Id;

use crate::db::{self, Db};

const SETTLE: Duration = Duration::from_millis(1500);
const POLL: Duration = Duration::from_secs(60);

pub trait Secrets: Send + Sync {
    fn get(&self, account_id: &str) -> Result<Option<String>, String>;
    fn set(&self, account_id: &str, password: &str) -> Result<(), String>;
    fn delete(&self, account_id: &str) -> Result<(), String>;
}

pub struct Keychain;

impl Keychain {
    fn entry(account_id: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(malakt_ai::keys::service(), &format!("caldav-{account_id}"))
            .map_err(|e| format!("OS のキーチェーンを開けませんでした: {e}"))
    }
}

impl Secrets for Keychain {
    fn get(&self, account_id: &str) -> Result<Option<String>, String> {
        match Self::entry(account_id)?.get_password() {
            Ok(p) => Ok(Some(p)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!(
                "パスワードを OS のキーチェーンから読めませんでした: {e}"
            )),
        }
    }

    fn set(&self, account_id: &str, password: &str) -> Result<(), String> {
        Self::entry(account_id)?
            .set_password(password)
            .map_err(|e| format!("パスワードを OS のキーチェーンに保存できませんでした: {e}"))
    }

    fn delete(&self, account_id: &str) -> Result<(), String> {
        match Self::entry(account_id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!(
                "パスワードを OS のキーチェーンから消せませんでした: {e}"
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
            .ok_or_else(|| format!("Slack の呼び出し {method} を作れませんでした"))?;
        for (k, v) in args.iter().filter(|(_, v)| !safe(v)) {
            api = api
                .with_data(k, v)
                .ok_or_else(|| format!("Slack の呼び出し {method} を作れませんでした"))?;
        }
        api.call()
    }
}

pub fn password_of(secrets: &dyn Secrets, account_id: &str, url: &str) -> Result<String, String> {
    if malakt_caldav::slack::is_slack(url) {
        return Ok(String::new());
    }
    secrets
        .get(account_id)?
        .ok_or_else(|| "パスワードが保存されていません。アカウントを追加し直してください".into())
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
}

pub struct Syncer {
    db: Entity<Db>,
    running: HashSet<Id>,
    again: HashSet<Id>,
    states: HashMap<Id, State>,
    settled: HashMap<Id, u64>,
    shown: HashMap<Id, Vec<String>>,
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
            Err(error) => eprintln!("CalDAV の同期の状態を送れる形にできませんでした: {error}"),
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

    fn take_event(&mut self, event: serde_json::Value, cx: &mut Context<Self>) {
        if let Some(text) = event.get("failed").and_then(serde_json::Value::as_str) {
            cx.emit(Failed(text.to_owned().into()));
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
    let syncer = cx.new(|cx| Syncer {
        _watch: cx.observe(&db, |this: &mut Syncer, _, cx| this.soon(cx)),
        db,
        running: HashSet::new(),
        again: HashSet::new(),
        states: HashMap::new(),
        settled: HashMap::new(),
        shown: HashMap::new(),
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
            Ok(a) => a,
            Err(e) => {
                self.failed(
                    format!("CalDAV のアカウントを読めませんでした。{e}").into(),
                    cx,
                );
                return;
            }
        };
        for account in accounts {
            self.request(&account.id, poll, cx);
        }
    }

    pub fn request(&mut self, account_id: &str, poll: bool, cx: &mut Context<Self>) {
        if self.remote {
            let account = account_id.to_owned();
            if !crate::ipc::call(KEY, &Cmd::Request { account, poll }, cx) {
                self.failed("CalDAV の同期をアプリに頼めませんでした".into(), cx);
            }
            return;
        }
        if self.running.contains(account_id) {
            self.again.insert(account_id.to_owned());
            return;
        }
        if !cx.has_global::<CalDav>() {
            return;
        }
        let read = self.db.update(cx, |db, _| {
            let account = db.store.caldav_account(account_id)?;
            let input = db.store.caldav_input(account_id)?;
            Ok::<_, malakt_core::Error>((account, input))
        });
        let (account, input) = match read {
            Ok(r) => r,
            Err(malakt_core::Error::NotFound(_)) => return,
            Err(e) => {
                self.fail(
                    account_id,
                    vec![format!("同期するタスクを読めませんでした。{e}")],
                    cx,
                );
                return;
            }
        };
        if input.calendars.is_empty() {
            self.states.remove(account_id);
            return;
        }
        if !poll && self.settled.get(account_id) == Some(&fingerprint(&input)) {
            return;
        }
        self.running.insert(account_id.to_owned());
        self.states
            .entry(account_id.to_owned())
            .or_default()
            .syncing = true;
        cx.notify();
        let caldav = cx.global::<CalDav>();
        let (secrets, connect) = (caldav.secrets.clone(), caldav.connect.clone());
        let id = account_id.to_owned();
        let task = cx.background_executor().spawn(async move {
            let password = password_of(&*secrets, &id, &account.url)?;
            let mut server = connect(&account.url, &account.username, &password);
            Ok::<Outcome, String>(malakt_caldav::sync(&mut *server, &input))
        });
        let id = account_id.to_owned();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| this.finish(&id, result, cx));
        })
        .detach();
    }

    fn finish(&mut self, id: &str, result: Result<Outcome, String>, cx: &mut Context<Self>) {
        self.running.remove(id);
        let mut errors = Vec::new();
        let mut notices = Vec::new();
        match result {
            Err(e) => errors.push(e),
            Ok(out) => {
                errors.extend(out.errors.iter().cloned());
                notices.extend(out.notices.iter().cloned());
                let applied = self.db.update(cx, |db, cx| {
                    let applied = db.store.apply_caldav(id, &out);
                    if applied.as_ref().is_ok_and(|a| a.changed) {
                        cx.notify();
                    }
                    applied
                });
                match applied {
                    Ok(a) => errors.extend(a.errors),
                    Err(malakt_core::Error::NotFound(_)) => {}
                    Err(e) => errors.push(format!("同期の結果を保存できませんでした。{e}")),
                }
            }
        }
        if errors.is_empty() {
            let input = self.db.update(cx, |db, _| db.store.caldav_input(id));
            match input {
                Ok(input) => {
                    self.settled.insert(id.to_owned(), fingerprint(&input));
                }
                Err(_) => {
                    self.settled.remove(id);
                }
            }
        } else {
            self.settled.remove(id);
        }
        for n in notices {
            self.failed(n.into(), cx);
        }
        self.fail(id, errors, cx);
        if self.again.remove(id) {
            self.request(id, false, cx);
        }
    }

    fn fail(&mut self, id: &str, errors: Vec<String>, cx: &mut Context<Self>) {
        let state = self.states.entry(id.to_owned()).or_default();
        state.syncing = false;
        state.error = errors.first().cloned();
        if errors.is_empty() {
            self.shown.remove(id);
        } else if self.shown.get(id) != Some(&errors) {
            let what = match self.db.read(cx).store.caldav_account(id) {
                Ok(a) => a.kind().name(),
                Err(_) => "CalDAV",
            };
            self.failed(failure_text(what, &errors).into(), cx);
            self.shown.insert(id.to_owned(), errors);
        }
        cx.notify();
    }

    pub fn forget(&mut self, id: &str, cx: &mut Context<Self>) {
        self.states.remove(id);
        self.settled.remove(id);
        self.shown.remove(id);
        cx.notify();
        if self.remote {
            let account = id.to_owned();
            if !crate::ipc::call(KEY, &Cmd::Forget { account }, cx) {
                self.failed(
                    "外した CalDAV のアカウントをアプリに知らせられませんでした".into(),
                    cx,
                );
            }
        }
    }

    fn failed(&mut self, text: SharedString, cx: &mut Context<Self>) {
        if !self.remote {
            crate::ipc::send_event(KEY, serde_json::json!({ "failed": text.as_ref() }), cx);
        }
        cx.emit(Failed(text));
    }
}

fn failure_text(what: &str, errors: &[String]) -> String {
    match errors {
        [only] => format!("{what} の同期に失敗しました。{only}"),
        [first, ..] => format!(
            "{what} の同期に失敗しました（{} 件）。{first}",
            errors.len()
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
