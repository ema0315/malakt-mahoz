use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use gpui_kit::*;
use malakt_catch::{Failure, Heard, Listener, Sink};
use malakt_core::catch::{Caught, Source, BROWSER_SETTING, OS_SETTING};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::db;

pub const KEY: &str = "catch";
pub const RECENT: usize = 20;
const LOGO: &[u8] = include_bytes!("../assets/icon/icon.png");

static BROWSER_ON: AtomicBool = AtomicBool::new(false);

pub type Start = Arc<dyn Fn(Sink) -> Result<Listener, Failure> + Send + Sync>;
pub type Register = Arc<dyn Fn() -> Result<(), Failure> + Send + Sync>;
pub type Access = Arc<dyn Fn(Box<dyn FnOnce(Result<(), Failure>) + Send>) + Send + Sync>;

#[derive(Clone)]
pub struct Os {
    pub supported: bool,
    pub start: Start,
    pub register: Register,
    pub access: Access,
}

impl Global for Os {}

fn own_names() -> Vec<String> {
    vec![crate::APP_NAME.to_owned(), crate::APP_ID.to_owned()]
}

impl Os {
    pub fn system() -> Os {
        Os {
            supported: malakt_catch::supported(),
            start: Arc::new(|sink| malakt_catch::listen(own_names(), sink)),
            register: Arc::new(|| {
                let exe = std::env::current_exe()
                    .and_then(|e| e.canonicalize())
                    .map_err(|e| Failure::Os(format!("プログラムの場所を読めません: {e}")))?;
                let folder = crate::profiles::base_dir().join("catch");
                malakt_catch::register(&exe, &folder, LOGO)
            }),
            access: Arc::new(malakt_catch::request_access),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", content = "text", rename_all = "snake_case")]
pub enum State {
    Off,
    Listening,
    Working,
    NeedsPackage,
    NeedsDeveloperMode,
    NeedsAccess,
    Denied,
    Unsupported,
    Failed(String),
}

impl State {
    fn of(failure: Failure) -> State {
        match failure {
            Failure::Unsupported => State::Unsupported,
            Failure::NeedsPackage => State::NeedsPackage,
            Failure::NeedsDeveloperMode => State::NeedsDeveloperMode,
            Failure::NeedsAccess => State::NeedsAccess,
            Failure::Denied => State::Denied,
            Failure::Os(text) => State::Failed(Failure::Os(text).to_string()),
        }
    }

    pub fn label(&self) -> Option<&'static str> {
        match self {
            State::Listening => Some("受け取り中"),
            State::Working => Some("処理中"),
            State::NeedsPackage => Some("未登録"),
            State::NeedsDeveloperMode => Some("開発者モード オフ"),
            State::NeedsAccess => Some("未許可"),
            State::Denied => Some("拒否"),
            State::Off | State::Unsupported | State::Failed(_) => None,
        }
    }

    pub fn action(&self) -> Option<(&'static str, Cmd)> {
        match self {
            State::NeedsPackage => Some(("登録", Cmd::Register)),
            State::NeedsDeveloperMode => Some(("Windows の設定", Cmd::OpenDeveloperSettings)),
            State::NeedsAccess => Some(("許可", Cmd::Access)),
            State::Denied => Some(("Windows の設定", Cmd::OpenSettings)),
            _ => None,
        }
    }

    pub fn error(&self) -> Option<String> {
        match self {
            State::Failed(text) => Some(text.clone()),
            State::NeedsPackage => Some(Failure::NeedsPackage.to_string()),
            State::NeedsDeveloperMode => Some(Failure::NeedsDeveloperMode.to_string()),
            State::NeedsAccess => Some(Failure::NeedsAccess.to_string()),
            State::Denied => Some(Failure::Denied.to_string()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    pub at: String,
    pub caught: Caught,
    pub rule: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    SetOs { on: bool },
    SetBrowser { on: bool },
    Register,
    Access,
    OpenSettings,
    OpenDeveloperSettings,
    Heard { caught: Caught },
}

pub struct Catcher {
    remote: bool,
    pub os: bool,
    pub browser: bool,
    pub supported: bool,
    pub state: State,
    pub recent: Vec<Recent>,
    pub error: Option<SharedString>,
    listener: Option<Listener>,
    gen: u64,
}

impl crate::ipc::Shared for Catcher {
    type Cmd = Cmd;

    fn shown(&self, _only: Option<&HashSet<String>>, _cx: &App) -> Map<String, Value> {
        let mut fields = Map::new();
        fields.insert("os".into(), self.os.into());
        fields.insert("browser".into(), self.browser.into());
        fields.insert("supported".into(), self.supported.into());
        fields.insert("state".into(), serde_json::json!(self.state));
        fields.insert("recent".into(), serde_json::json!(self.recent));
        fields.insert(
            "error".into(),
            serde_json::json!(self.error.as_ref().map(|e| e.to_string())),
        );
        fields
    }

    fn take(&mut self, fields: Map<String, Value>, cx: &mut Context<Self>) {
        if let Some(os) = crate::ipc::field::<bool>(&fields, "os") {
            self.os = os;
        }
        if let Some(browser) = crate::ipc::field::<bool>(&fields, "browser") {
            if self.browser != browser {
                self.browser = browser;
                BROWSER_ON.store(browser, Ordering::Release);
                cx.defer(move |cx| apply_to_pages(browser, cx));
            }
        }
        if let Some(supported) = crate::ipc::field::<bool>(&fields, "supported") {
            self.supported = supported;
        }
        if let Some(state) = crate::ipc::field::<State>(&fields, "state") {
            self.state = state;
        }
        if let Some(recent) = crate::ipc::field::<Vec<Recent>>(&fields, "recent") {
            self.recent = recent;
        }
        if let Some(error) = crate::ipc::field::<Option<String>>(&fields, "error") {
            self.error = error.map(Into::into);
        }
        cx.notify();
    }

    fn run(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        self.act(cmd, cx);
    }
}

struct Shared(Entity<Catcher>);

impl Global for Shared {}

pub fn shared(cx: &App) -> Entity<Catcher> {
    cx.global::<Shared>().0.clone()
}

pub fn catching(cx: &App) -> bool {
    cx.try_global::<Shared>()
        .is_some_and(|shared| shared.0.read(cx).browser)
}

pub fn browser_on() -> bool {
    BROWSER_ON.load(Ordering::Acquire)
}

fn apply_to_pages(on: bool, cx: &mut App) {
    if cx.try_global::<crate::term::SharedTerms>().is_none() {
        return;
    }
    crate::term::shared(cx).update(cx, |terms, cx| terms.set_catching(on, cx));
}

fn setting_on(key: &str, cx: &App) -> Result<bool, String> {
    db::shared(cx)
        .read(cx)
        .store
        .setting(key)
        .map(|v| v.as_deref() == Some("1"))
        .map_err(|e| e.to_string())
}

pub fn init(cx: &mut App) {
    if !cx.has_global::<Os>() {
        cx.set_global(Os::system());
    }
    let remote = crate::ipc::is_child(cx);
    let supported = cx.global::<Os>().supported;
    let catcher = cx.new(|_| Catcher {
        remote,
        os: false,
        browser: false,
        supported,
        state: State::Off,
        recent: Vec::new(),
        error: None,
        listener: None,
        gen: 0,
    });
    cx.set_global(Shared(catcher.clone()));
    if remote {
        crate::ipc::hold(KEY, &catcher, cx);
        return;
    }
    crate::ipc::share(KEY, &catcher, cx);
    catcher.update(cx, |c, cx| c.load(cx));
}

pub fn heard(caught: Caught, cx: &mut App) {
    shared(cx).update(cx, |c, cx| c.act(Cmd::Heard { caught }, cx));
}

impl Catcher {
    fn load(&mut self, cx: &mut Context<Self>) {
        let loaded = setting_on(OS_SETTING, cx)
            .and_then(|os| setting_on(BROWSER_SETTING, cx).map(|browser| (os, browser)));
        match loaded {
            Ok((os, browser)) => {
                self.os = os && self.supported;
                self.browser = browser;
                BROWSER_ON.store(browser, Ordering::Release);
                if self.os {
                    self.start(cx);
                } else if !self.supported {
                    self.state = State::Unsupported;
                }
            }
            Err(e) => self.error = Some(format!("外部通知の設定を読めませんでした: {e}").into()),
        }
        cx.notify();
    }

    pub fn act(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        if self.remote {
            if !crate::ipc::call(KEY, &cmd, cx) {
                self.error = Some("外部通知の操作をアプリに頼めませんでした".into());
                cx.notify();
            }
            return;
        }
        match cmd {
            Cmd::SetOs { on } => self.set_os(on, cx),
            Cmd::SetBrowser { on } => self.set_browser(on, cx),
            Cmd::Register => self.register(cx),
            Cmd::Access => self.access(cx),
            Cmd::OpenSettings => cx.open_url("ms-settings:privacy-notifications"),
            Cmd::OpenDeveloperSettings => {
                cx.open_url("ms-settings:developers");
                self.state = State::NeedsPackage;
                cx.notify();
            }
            Cmd::Heard { caught } => self.heard(caught, cx),
        }
    }

    fn save(&mut self, key: &str, on: bool, cx: &mut Context<Self>) -> bool {
        let saved = db::shared(cx).update(cx, |db, cx| {
            let saved = db.store.set_setting(key, on.then_some("1"));
            cx.notify();
            saved
        });
        match saved {
            Ok(()) => {
                self.error = None;
                true
            }
            Err(e) => {
                self.error = Some(format!("外部通知の設定を保存できませんでした: {e}").into());
                cx.notify();
                false
            }
        }
    }

    fn set_os(&mut self, on: bool, cx: &mut Context<Self>) {
        if !self.supported {
            self.state = State::Unsupported;
            cx.notify();
            return;
        }
        if self.os == on || !self.save(OS_SETTING, on, cx) {
            return;
        }
        self.os = on;
        if on {
            self.start(cx);
        } else {
            self.gen += 1;
            self.listener = None;
            self.state = State::Off;
        }
        cx.notify();
    }

    fn set_browser(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.browser == on || !self.save(BROWSER_SETTING, on, cx) {
            return;
        }
        self.browser = on;
        BROWSER_ON.store(on, Ordering::Release);
        cx.defer(move |cx| apply_to_pages(on, cx));
        cx.notify();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.gen += 1;
        self.listener = None;
        self.state = State::Working;
        let gen = self.gen;
        let (tx, rx) = async_channel::unbounded::<Result<Heard, Failure>>();
        let sink: Sink = Box::new(move |heard| {
            if tx.try_send(heard).is_err() {
                eprintln!("受け取った通知を渡せませんでした: アプリが閉じています");
            }
        });
        let start = cx.global::<Os>().start.clone();
        let task = cx.background_executor().spawn(async move { start(sink) });
        cx.spawn(async move |this, cx| {
            let started = task.await;
            let current = this.update(cx, |c, cx| {
                if c.gen != gen {
                    return false;
                }
                match started {
                    Ok(listener) => {
                        c.listener = Some(listener);
                        c.state = State::Listening;
                    }
                    Err(failure) => c.state = State::of(failure),
                }
                cx.notify();
                c.listener.is_some()
            });
            if !matches!(current, Ok(true)) {
                return;
            }
            while let Ok(heard) = rx.recv().await {
                let current = this.update(cx, |c, cx| {
                    if c.gen != gen {
                        return false;
                    }
                    match heard {
                        Ok(heard) => c.heard(
                            Caught {
                                source: Source::Os,
                                app: heard.app,
                                title: heard.title,
                                body: heard.body,
                            },
                            cx,
                        ),
                        Err(failure) => {
                            c.listener = None;
                            c.state = State::of(failure);
                            cx.notify();
                        }
                    }
                    true
                });
                if !matches!(current, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn register(&mut self, cx: &mut Context<Self>) {
        self.state = State::Working;
        let register = cx.global::<Os>().register.clone();
        let task = cx.background_executor().spawn(async move { register() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |c, cx| {
                c.state = match result {
                    Ok(()) => {
                        c.start(cx);
                        return;
                    }
                    Err(failure) => State::of(failure),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn access(&mut self, cx: &mut Context<Self>) {
        self.state = State::Working;
        let (tx, rx) = async_channel::bounded(1);
        let access = cx.global::<Os>().access.clone();
        access(Box::new(move |result| {
            if tx.try_send(result).is_err() {
                eprintln!("通知へのアクセスの答えを渡せませんでした: アプリが閉じています");
            }
        }));
        cx.spawn(async move |this, cx| {
            let Ok(result) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |c, cx| match result {
                Ok(()) => c.start(cx),
                Err(failure) => {
                    c.state = State::of(failure);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn heard(&mut self, caught: Caught, cx: &mut Context<Self>) {
        let caught = caught.clean();
        if caught.title.is_empty() && caught.body.is_empty() {
            return;
        }
        let result = db::shared(cx).update(cx, |db, cx| {
            let rule = db.store.catch_match(&caught)?;
            if let Some(rule) = &rule {
                db.store.push_catch(rule, &caught)?;
                cx.notify();
            }
            Ok::<_, malakt_core::Error>(rule)
        });
        let rule = match result {
            Ok(rule) => rule.map(|r| r.name),
            Err(e) => {
                self.error =
                    Some(format!("「{}」の通知をルールに通せませんでした: {e}", caught.app).into());
                None
            }
        };
        self.recent.insert(
            0,
            Recent {
                at: chrono::Local::now().format("%H:%M").to_string(),
                caught,
                rule,
            },
        );
        self.recent.truncate(RECENT);
        cx.notify();
    }
}

pub const PAGE_SCRIPT: &str = r#"(() => {
  const ON = __ON__;
  if (window.__malaktNotice) { window.__malaktNotice.set(ON); return; }
  const Original = window.Notification;
  const post = (title, options) => {
    try {
      const body = options && typeof options.body === "string" ? options.body : "";
      window.ipc.postMessage("notice:" + JSON.stringify({ title: String(title || ""), body }));
    } catch (_) {}
  };
  const state = { on: false };
  class Notice extends EventTarget {
    constructor(title, options) {
      super();
      this.title = String(title || "");
      this.body = options && typeof options.body === "string" ? options.body : "";
      this.onclick = null;
      this.onclose = null;
      this.onerror = null;
      this.onshow = null;
      post(title, options);
    }
    close() {}
    static get permission() { return "granted"; }
    static requestPermission(done) {
      const answer = Promise.resolve("granted");
      if (typeof done === "function") answer.then(done);
      return answer;
    }
  }
  state.set = (on) => {
    state.on = on;
    try {
      if (on) window.Notification = Notice;
      else if (Original) window.Notification = Original;
      else delete window.Notification;
    } catch (_) {}
  };
  window.__malaktNotice = state;
  const proto = window.ServiceWorkerRegistration && window.ServiceWorkerRegistration.prototype;
  if (proto && typeof proto.showNotification === "function") {
    const show = proto.showNotification;
    proto.showNotification = function (title, options) {
      if (!state.on) return show.call(this, title, options);
      post(title, options);
      return Promise.resolve();
    };
  }
  state.set(ON);
})();"#;

pub fn page_script(on: bool) -> String {
    PAGE_SCRIPT.replace("__ON__", if on { "true" } else { "false" })
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PageNotice {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
}

pub fn page_notice(body: &str) -> Option<PageNotice> {
    serde_json::from_str(body.strip_prefix("notice:")?).ok()
}

pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    host.rsplit_once('@')
        .map_or(host, |(_, h)| h)
        .to_ascii_lowercase()
}
