use crate::ai_view::appear;
use crate::remote::feed::Signal;
use crate::sync_mark::SyncMark;
use malakt_words::{mark, say};
use std::collections::HashMap;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_caldav::http::Discovery;
use malakt_core::caldav::{Account, Calendar, Kind};
use malakt_core::intake::{Batch, FileOptions, Source};
use malakt_core::{view, Id, Workspace};

use crate::caldav::{CalDav, Syncer};
use crate::db::{self, Db};
use crate::feel;
use crate::press::button;
use crate::render::{app_icon, col, px, row, NARROW};

const ROW_HEIGHT: Pixels = px(32.);

const LABEL_WIDTH: Pixels = px(96.);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Reminders,
    Fastmail,
    Nextcloud,
    Other,
    Notion,
    Redmine,
    Backlog,
    ClickUp,
    Slack,
}

impl Provider {
    pub const ALL: [Provider; 9] = [
        Provider::Reminders,
        Provider::Fastmail,
        Provider::Nextcloud,
        Provider::Other,
        Provider::Notion,
        Provider::Redmine,
        Provider::Backlog,
        Provider::ClickUp,
        Provider::Slack,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Provider::Reminders => say!("リマインダー"),
            Provider::Fastmail => "Fastmail",
            Provider::Nextcloud => "Nextcloud",
            Provider::Other => say!("その他の CalDAV アカウント"),
            Provider::Notion => "Notion",
            Provider::Redmine => "Redmine",
            Provider::Backlog => "Backlog",
            Provider::ClickUp => "ClickUp",
            Provider::Slack => "Slack",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Provider::Reminders => "list-todo",
            Provider::Fastmail => "mail",
            Provider::Nextcloud => "cloud",
            Provider::Other => "server",
            Provider::Notion => "book",
            Provider::Redmine => "bug",
            Provider::Backlog => "layers",
            Provider::ClickUp => "check-check",
            Provider::Slack => "message-square",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Provider::Reminders => "caldav-pick-reminders",
            Provider::Fastmail => "caldav-pick-fastmail",
            Provider::Nextcloud => "caldav-pick-nextcloud",
            Provider::Other => "caldav-pick-other",
            Provider::Notion => "intake-pick-notion",
            Provider::Redmine => "intake-pick-redmine",
            Provider::Backlog => "intake-pick-backlog",
            Provider::ClickUp => "intake-pick-clickup",
            Provider::Slack => "intake-pick-slack",
        }
    }

    fn token_only(self) -> bool {
        matches!(self, Provider::Notion | Provider::ClickUp)
    }

    fn needs_key(self) -> bool {
        matches!(self, Provider::Redmine | Provider::Backlog)
    }

    pub fn syncs(self) -> bool {
        matches!(
            self,
            Provider::Notion
                | Provider::Redmine
                | Provider::Backlog
                | Provider::ClickUp
                | Provider::Slack
        )
    }

    pub fn imports(self) -> bool {
        self.source().is_some() || self == Provider::Slack
    }

    fn source(self) -> Option<Source> {
        match self {
            Provider::Notion => Some(Source::Notion),
            Provider::Redmine => Some(Source::Redmine),
            Provider::Backlog => Some(Source::Backlog),
            Provider::ClickUp => Some(Source::ClickUp),
            _ => None,
        }
    }

    fn server(self) -> Option<&'static str> {
        match self {
            // https://www.fastmail.com/help/articles/1500000278342/
            Provider::Fastmail => Some("https://caldav.fastmail.com/"),
            _ => None,
        }
    }

    fn server_hint(self, sync: bool) -> &'static str {
        match self {
            Provider::Nextcloud => "cloud.example.com",
            Provider::Redmine if sync => "redmine.example.com",
            Provider::Redmine => mark!("redmine.example.com（省略可）"),
            Provider::Backlog if sync => "example.backlog.jp",
            Provider::Backlog => mark!("example.backlog.jp（省略可）"),
            _ => "caldav.example.com",
        }
    }

    fn user_hint(self) -> &'static str {
        match self {
            Provider::Fastmail => mark!("メールアドレス"),
            _ => mark!("必須"),
        }
    }

    fn password_hint(self) -> &'static str {
        match self {
            Provider::Fastmail => mark!("アプリパスワード"),
            Provider::Notion => mark!("インテグレーションのシークレット（ntn_…）"),
            Provider::ClickUp => mark!("個人用 API トークン（pk_…）"),
            Provider::Redmine => mark!("個人設定の API アクセスキー"),
            Provider::Backlog => mark!("個人設定の「API」で発行したキー"),
            _ => mark!("必須"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Pick,
    Form(Provider),
    Calendars(Provider),
}

struct Pending {
    user: String,
    password: String,
    name: String,
    found: Discovery,
    on: Vec<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddDialog {
    Open,
    Close,
    Imported,
    AskRemove,
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Removing {
    Account(String, String),
    Reminders,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlackKind {
    Reminders,
    List,
}

impl SlackKind {
    fn label(self) -> &'static str {
        match self {
            SlackKind::Reminders => say!("リマインダー"),
            SlackKind::List => say!("Slack リスト"),
        }
    }
}

pub fn server_url(input: &str) -> String {
    let input = input.trim();
    if input.is_empty() || input.contains("://") {
        input.to_owned()
    } else {
        format!("https://{input}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    None,
    New,
    Again,
    Workspace(Id),
}

struct Spaces {
    names: Vec<(Workspace, String)>,
    linked: HashMap<Id, String>,
}

pub struct CalDavSettings {
    devices: Entity<crate::devices::Devices>,
    db: Entity<Db>,
    syncer: Entity<Syncer>,
    url: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    name: Entity<InputState>,
    list: Entity<InputState>,
    file: Option<std::path::PathBuf>,
    import_to: Option<Id>,
    slack_kind: SlackKind,
    sync_mode: bool,
    step: Option<Step>,
    shown: Step,
    pending: Option<Pending>,
    add_gen: u64,
    connecting: bool,
    add_error: Option<SharedString>,
    error: Option<SharedString>,
    removing: Option<Removing>,
    refreshing: std::collections::HashSet<malakt_core::Id>,
    opened: Option<Id>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<AddDialog> for CalDavSettings {}

impl CalDavSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let db = db::shared(cx);
        let syncer = crate::caldav::shared(cx);
        let url = cx.new(|cx| InputState::new(window, cx));
        let user = cx.new(|cx| InputState::new(window, cx));
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(mark!("省略可")));
        let list = cx
            .new(|cx| InputState::new(window, cx).placeholder("https://example.slack.com/lists/…"));
        let mut subs = vec![
            cx.observe(&db, |_, _, cx| cx.notify()),
            cx.observe(&syncer, |_, _, cx| cx.notify()),
        ];
        for input in [&url, &user, &password, &name, &list] {
            subs.push(
                cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.submit(window, cx);
                    }
                }),
            );
        }
        CalDavSettings {
            devices: cx.new(|cx| crate::devices::Devices::new(window, cx)),
            db,
            syncer,
            url,
            user,
            password,
            name,
            list,
            file: None,
            import_to: None,
            slack_kind: SlackKind::Reminders,
            sync_mode: true,
            step: None,
            shown: Step::Pick,
            pending: None,
            add_gen: 0,
            connecting: false,
            add_error: None,
            error: None,
            removing: None,
            refreshing: Default::default(),
            opened: None,
            _subscriptions: subs,
        }
    }

    fn accounts(&self, cx: &App) -> Vec<(Account, Vec<Calendar>)> {
        let store = &self.db.read(cx).store;
        let read = store.caldav_accounts().and_then(|accounts| {
            accounts
                .into_iter()
                .map(|a| {
                    let cals = store.caldav_calendars(&a.id)?;
                    Ok((a, cals))
                })
                .collect::<malakt_core::Result<Vec<_>>>()
        });
        match read {
            Ok(list) => list,
            Err(error) => {
                eprintln!(
                    "{}",
                    say!("CalDAV のアカウントを読めませんでした: {error}", error)
                );
                Vec::new()
            }
        }
    }

    pub fn is_adding(&self) -> bool {
        self.step.is_some()
    }

    pub fn has_typed(&self, cx: &App) -> bool {
        self.step.is_some()
            && (self.pending.is_some()
                || self.connecting
                || self.file.is_some()
                || self.import_to.is_some()
                || [
                    &self.url,
                    &self.user,
                    &self.password,
                    &self.name,
                    &self.list,
                ]
                .into_iter()
                .any(|input| !input.read(cx).value().is_empty()))
    }

    pub fn add_title(&self) -> &'static str {
        match self.step.unwrap_or(self.shown) {
            Step::Form(p) | Step::Calendars(p) => p.name(),
            Step::Pick => say!("連携を追加"),
        }
    }

    pub fn start_adding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_gen += 1;
        self.step = Some(Step::Pick);
        self.shown = Step::Pick;
        self.pending = None;
        self.connecting = false;
        self.add_error = None;
        for input in [
            &self.url,
            &self.user,
            &self.password,
            &self.name,
            &self.list,
        ] {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.file = None;
        self.import_to = None;
        self.slack_kind = SlackKind::Reminders;
        self.sync_mode = true;
        cx.emit(AddDialog::Open);
        cx.notify();
    }

    fn importing(&self, provider: Provider) -> bool {
        provider.imports() && !(provider.syncs() && self.sync_mode)
    }

    pub fn set_sync_mode(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.sync_mode == on {
            return;
        }
        self.sync_mode = on;
        self.add_error = None;
        if let Some(Step::Form(provider)) = self.step {
            let hint = provider.server_hint(on);
            crate::language::hint_line(&self.url, hint, window, cx);
            let first = if provider == Provider::Slack {
                &self.list
            } else if on && provider.needs_key() && self.url.read(cx).value().trim().is_empty() {
                &self.url
            } else {
                &self.password
            };
            if on {
                first.update(cx, |s, cx| s.focus(window, cx));
            }
        }
        cx.notify();
    }

    pub fn end_adding(&mut self, cx: &mut Context<Self>) {
        if self.step.take().is_some() {
            self.add_gen += 1;
            self.pending = None;
            self.connecting = false;
            self.add_error = None;
            cx.notify();
        }
    }

    fn close_adding(&mut self, cx: &mut Context<Self>) {
        self.end_adding(cx);
        cx.emit(AddDialog::Close);
    }

    fn escape_adding(&mut self, cx: &mut Context<Self>) {
        if self.has_typed(cx) {
            cx.emit(AddDialog::Refused);
        } else {
            self.close_adding(cx);
        }
    }

    fn choose(&mut self, provider: Provider, window: &mut Window, cx: &mut Context<Self>) {
        if provider == Provider::Reminders {
            match crate::reminders::set_enabled(true, cx) {
                Ok(()) => self.close_adding(cx),
                Err(e) => {
                    self.add_error =
                        Some(say!("リマインダーとの同期を始められませんでした。{e}", e).into());
                    cx.notify();
                }
            }
            return;
        }
        self.step = Some(Step::Form(provider));
        self.add_error = None;
        let first = if provider == Provider::Slack {
            &self.list
        } else if provider.token_only() {
            &self.password
        } else if provider.server().is_some() {
            &self.user
        } else {
            &self.url
        };
        for (input, hint) in [
            (&self.url, provider.server_hint(self.sync_mode)),
            (&self.user, provider.user_hint()),
            (&self.password, provider.password_hint()),
        ] {
            crate::language::hint_line(input, hint, window, cx);
        }
        first.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Step::Form(provider)) = self.step else {
            return;
        };
        if self.connecting {
            return;
        }
        if self.importing(provider) {
            self.start_import(provider, window, cx);
            return;
        }
        let slack_lists = if provider == Provider::Slack {
            match malakt_caldav::slack::list_ids(&self.list.read(cx).value()) {
                Ok(ids) => Some(ids),
                Err(e) => {
                    self.add_error = Some(e.into());
                    cx.notify();
                    return;
                }
            }
        } else {
            None
        };
        let notion = provider.token_only();
        let keyed = provider.needs_key();
        let server = server_url(&self.url.read(cx).value());
        let url = match provider.server() {
            _ if slack_lists.is_some() => {
                malakt_caldav::slack::account_url(slack_lists.as_deref().unwrap_or_default())
            }
            _ if provider == Provider::Notion => malakt_caldav::notion::BASE.to_owned(),
            _ if provider == Provider::ClickUp => malakt_caldav::clickup::BASE.to_owned(),
            _ if provider == Provider::Redmine && !server.is_empty() => {
                malakt_caldav::redmine::account_url(&server)
            }
            _ if provider == Provider::Backlog && !server.is_empty() => {
                malakt_caldav::backlog::account_url(&server)
            }
            Some(server) => server.to_owned(),
            None => server,
        };
        let user = self.user.read(cx).value().trim().to_owned();
        let password = self.password.read(cx).value().trim().to_string();
        let name = self.name.read(cx).value().trim().to_owned();
        let required: &[(&str, &String)] = if slack_lists.is_some() {
            &[]
        } else if notion {
            &[(say!("トークン"), &password)]
        } else if keyed {
            &[(say!("サーバー"), &url), (say!("API キー"), &password)]
        } else {
            &[
                (say!("サーバー"), &url),
                (say!("ユーザー名"), &user),
                (say!("パスワード"), &password),
            ]
        };
        let missing: Vec<&str> = required
            .iter()
            .filter(|(_, v)| v.is_empty())
            .map(|(name, _)| *name)
            .collect();
        if !missing.is_empty() {
            self.add_error = Some(
                say!(
                    "{missing}を入れてください",
                    missing = missing.join(say!("・"; "list"))
                )
                .into(),
            );
            cx.notify();
            return;
        }
        let Some(caldav) = cx.try_global::<CalDav>() else {
            self.add_error = Some(say!("この環境ではサーバーに接続できません").into());
            cx.notify();
            return;
        };
        let discover = caldav.discover.clone();
        self.connecting = true;
        self.add_error = None;
        cx.notify();
        let gen = self.add_gen;
        let (u, n, p) = (url.clone(), user.clone(), password.clone());
        let task = cx
            .background_executor()
            .spawn(async move { discover(&u, &n, &p) });
        cx.spawn_in(window, async move |this, cx| {
            let found = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.add_gen != gen {
                    return;
                }
                this.connecting = false;
                let found = match found {
                    Ok(found) => found,
                    Err(e) => {
                        this.add_error = Some(e.into());
                        cx.notify();
                        return;
                    }
                };
                let user = found.user.clone().unwrap_or(user);
                let duplicate = this
                    .accounts(cx)
                    .iter()
                    .any(|(a, _)| a.url == found.base && a.username == user);
                if duplicate {
                    this.add_error = Some(say!("このアカウントは、もう追加しています").into());
                    cx.notify();
                    return;
                }
                this.pending = Some(Pending {
                    on: vec![true; found.calendars.len()],
                    user,
                    password,
                    name,
                    found,
                });
                this.step = Some(Step::Calendars(provider));
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(say!("取り込む").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.choose_file(path, cx));
        })
        .detach();
    }

    pub fn choose_file(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        self.file = Some(path);
        self.add_error = None;
        cx.notify();
    }

    fn start_import(&mut self, provider: Provider, window: &mut Window, cx: &mut Context<Self>) {
        enum Pull {
            File(std::path::PathBuf, FileOptions),
            Reminders,
            List(String),
        }
        let pull = if let Some(source) = provider.source() {
            let Some(path) = self.file.clone() else {
                self.add_error = Some(say!("ファイルを選んでください").into());
                cx.notify();
                return;
            };
            let base = self.url.read(cx).value().trim().to_owned();
            Pull::File(
                path,
                FileOptions {
                    source: Some(source),
                    base_url: (source.needs_base_url() && !base.is_empty()).then_some(base),
                },
            )
        } else {
            match self.slack_kind {
                SlackKind::Reminders => Pull::Reminders,
                SlackKind::List => {
                    let list = self.list.read(cx).value().trim().to_owned();
                    if list.is_empty() {
                        self.add_error = Some(say!("Slack リストの URL を入れてください").into());
                        cx.notify();
                        return;
                    }
                    Pull::List(list)
                }
            }
        };
        self.connecting = true;
        self.add_error = None;
        cx.notify();
        let gen = self.add_gen;
        let task = cx.background_executor().spawn(async move {
            match pull {
                Pull::File(path, options) => {
                    malakt_core::intake::read_file(&path, &options).map_err(|e| e.to_string())
                }
                Pull::Reminders => malakt_ai::slack::import_reminders(),
                Pull::List(list) => malakt_ai::slack::import_list(&list),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let batch = task.await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.add_gen != gen {
                    return;
                }
                this.connecting = false;
                match batch.and_then(|batch| this.import_batch(provider, &batch, cx)) {
                    Ok(()) => {
                        this.close_adding(cx);
                        cx.emit(AddDialog::Imported);
                    }
                    Err(e) => {
                        this.add_error = Some(e.into());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn import_batch(
        &mut self,
        provider: Provider,
        batch: &Batch,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let target = self.import_to.clone();
        self.db.update(cx, |db, cx| {
            let store = &mut db.store;
            let result = store.undo_mark().and_then(|()| {
                malakt_core::act::import(store, target.as_deref(), provider.name(), batch)
            });
            let marked = store.undo_mark();
            cx.notify();
            result.and(marked).map_err(|e| e.to_string())
        })
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let Some(caldav) = cx.try_global::<CalDav>() else {
            self.add_error = Some(say!("この環境ではサーバーに接続できません").into());
            self.pending = Some(pending);
            cx.notify();
            return;
        };
        let secrets = caldav.secrets.clone();
        let Pending {
            user,
            password,
            name,
            found,
            on,
        } = &pending;
        let added = self.db.update(cx, |db, cx| {
            let added = db.store.add_caldav_account(
                &found.base,
                user,
                name,
                &found.addresses,
                &found.calendars,
            );
            cx.notify();
            added
        });
        let account = match added {
            Ok(a) => a,
            Err(e) => {
                self.add_error = Some(say!("アカウントを保存できませんでした。{e}", e).into());
                self.pending = Some(pending);
                cx.notify();
                return;
            }
        };
        let saved = if malakt_caldav::slack::is_slack(&found.base) {
            Ok(())
        } else {
            secrets.set(&account.id, password)
        };
        if let Err(e) = saved {
            let undone = self
                .db
                .update(cx, |db, _| db.store.remove_caldav_account(&account.id));
            self.add_error = Some(match undone {
                Ok(()) => e.into(),
                Err(more) => say!(
                    "{e}（追加したアカウントも外せませんでした。{more}）",
                    e,
                    more
                )
                .into(),
            });
            self.pending = Some(pending);
            cx.notify();
            return;
        }
        let chosen: Vec<String> = found
            .calendars
            .iter()
            .zip(on)
            .filter(|(_, on)| **on)
            .map(|(c, _)| c.href.clone())
            .collect();
        let linked = self.db.update(cx, |db, cx| {
            let linked = db.store.place_caldav_calendars(&account, &chosen);
            cx.notify();
            linked
        });
        self.error = match linked {
            Ok(0) if found.calendars.is_empty() => {
                Some(say!("このアカウントには、タスクを入れられるカレンダーがありません").into())
            }
            Ok(0) => None,
            Ok(_) => {
                let id = account.id.clone();
                self.syncer.update(cx, |s, cx| s.request(&id, true, cx));
                None
            }
            Err(e) => Some(say!("カレンダーをワークスペースにつなげませんでした。{e}", e).into()),
        };
        self.close_adding(cx);
    }

    fn toggle_pending(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(on) = self.pending.as_mut().and_then(|p| p.on.get_mut(ix)) {
            *on = !*on;
            cx.notify();
        }
    }

    fn stop_reminders(&mut self, cx: &mut Context<Self>) {
        self.error = crate::reminders::set_enabled(false, cx)
            .err()
            .map(|e| say!("リマインダーとの同期をやめられませんでした。{e}", e).into());
        cx.notify();
    }

    fn link(
        &mut self,
        account: &Account,
        calendar: &Calendar,
        target: Target,
        cx: &mut Context<Self>,
    ) {
        let account_id = account.id.as_str();
        if target == Target::None && self.opened.as_ref() == Some(&calendar.id) {
            self.opened = None;
        }
        let result = self.db.update(cx, |db, cx| {
            let store = &mut db.store;
            let result = match &target {
                Target::None => store.link_caldav_calendar(&calendar.id, None),
                Target::Workspace(w) => store.link_caldav_calendar(&calendar.id, Some(w)),
                Target::New => store.link_caldav_to_own(account, calendar, false),
                Target::Again => store.link_caldav_to_own(account, calendar, true),
            };
            cx.notify();
            result
        });
        match result {
            Ok(()) => {
                self.error = None;
                if target != Target::None {
                    let id = account_id.to_owned();
                    self.syncer.update(cx, |s, cx| s.request(&id, true, cx));
                }
            }
            Err(e) => {
                self.error = Some(
                    say!(
                        "「{name}」をつなげませんでした。{e}",
                        name = calendar.name,
                        e
                    )
                    .into(),
                )
            }
        }
        cx.notify();
    }

    fn sync_now(&mut self, account: &Account, cx: &mut Context<Self>) {
        let Some(caldav) = cx.try_global::<CalDav>() else {
            return;
        };
        let (discover, secrets) = (caldav.discover.clone(), caldav.secrets.clone());
        let account = account.clone();
        self.refreshing.insert(account.id.clone());
        cx.notify();
        let task = cx.background_executor().spawn({
            let account = account.clone();
            async move {
                let password = crate::caldav::password_of(&*secrets, &account.id, &account.url)?;
                discover(&account.url, &account.username, &password)
            }
        });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |this, cx| {
                match found {
                    Ok(found) => {
                        let saved = this.db.update(cx, |db, cx| {
                            cx.notify();
                            db.store.refresh_caldav_calendars(
                                &account.id,
                                &found.addresses,
                                &found.calendars,
                            )
                        });
                        this.error = saved
                            .err()
                            .map(|e| say!("カレンダーの一覧を保存できませんでした。{e}", e).into());
                    }
                    Err(e) => {
                        this.error = Some(say!("カレンダーの一覧を読めませんでした。{e}", e).into())
                    }
                }
                let id = account.id.clone();
                this.syncer.update(cx, |s, cx| s.request(&id, true, cx));
                this.refreshing.remove(&id);
                cx.notify();
            });
        })
        .detach();
    }

    fn ask_remove(&mut self, removing: Removing, cx: &mut Context<Self>) {
        self.removing = Some(removing);
        cx.emit(AddDialog::AskRemove);
        cx.notify();
    }

    pub fn remove_question(&self) -> (&'static str, String) {
        match &self.removing {
            Some(Removing::Account(_, label)) => (
                say!("アカウントを外す"),
                say!("「{label}」を本当に外していいですか？", label),
            ),
            Some(Removing::Reminders) => (
                say!("同期をやめる"),
                say!(
                    "「{name}」との同期を本当にやめていいですか？",
                    name = Provider::Reminders.name()
                ),
            ),
            None => ("", String::new()),
        }
    }

    pub fn confirm_remove(&mut self, cx: &mut Context<Self>) {
        match self.removing.take() {
            Some(Removing::Account(id, _)) => self.remove(&id, cx),
            Some(Removing::Reminders) => self.stop_reminders(cx),
            None => {}
        }
    }

    fn remove(&mut self, account_id: &str, cx: &mut Context<Self>) {
        let removed = self.db.update(cx, |db, cx| {
            cx.notify();
            db.store.remove_caldav_account(account_id)
        });
        if let Err(e) = removed {
            self.error = Some(say!("アカウントを外せませんでした。{e}", e).into());
            cx.notify();
            return;
        }
        let id = account_id.to_owned();
        self.syncer.update(cx, |s, cx| s.forget(&id, cx));
        if let Some(caldav) = cx.try_global::<CalDav>() {
            if let Err(e) = caldav.secrets.delete(account_id) {
                self.error = Some(e.into());
            }
        }
        cx.notify();
    }

    fn workspace_names(&self, cx: &App) -> Vec<(Workspace, String)> {
        let workspaces = self.db.read(cx).store.workspaces().unwrap_or_default();
        let mut paths = view::workspace_paths(&workspaces);
        let mut out: Vec<(Workspace, String)> = workspaces
            .iter()
            .map(|w| (w.clone(), paths.remove(w.id.as_str()).unwrap_or_default()))
            .collect();
        out.sort_by(|a, b| a.1.cmp(&b.1));
        out
    }

    fn calendar_row(
        &self,
        (account, cal): (&Account, &Calendar),
        ix: usize,
        Spaces { names, linked }: &Spaces,
        locked: bool,
        slim: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = cx.theme().clone();
        let current = cal
            .workspace_id
            .as_deref()
            .and_then(|w| names.iter().find(|(ws, _)| ws.id == w))
            .map(|(_, n)| n.clone());
        let view = cx.entity().downgrade();
        let choices: Vec<(Target, String, bool, bool)> = {
            let mut list = vec![
                (
                    Target::None,
                    say!("接続しない").to_owned(),
                    cal.workspace_id.is_none(),
                    true,
                ),
                (
                    Target::New,
                    say!("新しいワークスペース").to_owned(),
                    false,
                    true,
                ),
            ];
            for (w, name) in names {
                let mine = cal.workspace_id.as_deref() == Some(w.id.as_str());
                let free = mine || !linked.contains_key(&w.id);
                list.push((Target::Workspace(w.id.clone()), name.clone(), mine, free));
            }
            list
        };
        let on = cal.workspace_id.is_some();
        let (toggle_account, toggle_cal) = (account.clone(), cal.clone());
        let (account, calendar) = (account.clone(), cal.clone());
        let synced = current.is_some();
        let opened = synced && self.opened.as_ref() == Some(&cal.id);
        let cal_id = cal.id.clone();
        let named = row()
            .min_h(ROW_HEIGHT)
            .gap_2()
            .pl_6()
            .child(
                Checkbox::new(("caldav-on", ix))
                    .checked(on)
                    .on_click(cx.listener(move |this, _: &bool, _, cx| {
                        let target = if on { Target::None } else { Target::Again };
                        this.link(&toggle_account, &toggle_cal, target, cx)
                    })),
            )
            .child(
                div()
                    .id(("caldav-calendar", ix))
                    .flex_1()
                    .min_w_0()
                    .min_h(ROW_HEIGHT)
                    .flex()
                    .items_center()
                    .child(div().w_full().child(cal.name.clone()))
                    .when(synced, |d| {
                        d.cursor_pointer()
                            .active(|d| d.opacity(0.6))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.opened = (!opened).then(|| cal_id.clone());
                                cx.notify();
                            }))
                    })
                    .when(cal.read_only, |d| d.tooltip(read_only_tip))
                    .test_support(),
            )
            .when(cal.read_only && !locked, |d| {
                d.child(lock_mark(("caldav-lock", ix), &theme))
            });
        let body = col()
            .rounded(theme.radius)
            .overflow_hidden()
            .when(synced, |d| d.hover(|d| d.bg(theme.list_hover)))
            .when(opened, |d| d.bg(theme.secondary));
        let Some(current) = current.filter(|_| opened) else {
            return body.child(named);
        };
        let pick = button(("caldav-link", ix))
            .label(current)
            .icon(app_icon("chevron-down"))
            .outline()
            .small();
        let pick = if slim {
            pick.w_full()
        } else {
            pick.max_w_full()
        }
        .pop_menu(move |menu, _, _| {
            let mut menu = menu;
            for (i, (target, name, checked, enabled)) in choices.iter().cloned().enumerate() {
                if i == 2 {
                    menu = menu.separator();
                }
                let (view, account, calendar) = (view.clone(), account.clone(), calendar.clone());
                menu = menu.item(
                    PopupMenuItem::new(name)
                        .checked(checked)
                        .disabled(!enabled)
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.link(&account, &calendar, target.clone(), cx)
                            });
                        }),
                );
            }
            menu
        });
        body.child(named).child(
            row()
                .gap_2()
                .pl_12()
                .pr_2()
                .pb_2()
                .child(
                    app_icon("folder")
                        .size_4()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(!slim, |d| d.flex())
                        .child(pick),
                ),
        )
    }

    fn account_header(
        &self,
        account: &Account,
        ix: usize,
        locked: bool,
        slim: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = cx.theme().clone();
        let mut state = self.syncer.read(cx).state(&account.id);
        state.syncing |= self.refreshing.contains(&account.id);
        let synced = self
            .db
            .read(cx)
            .store
            .caldav_calendars(&account.id)
            .unwrap_or_default()
            .iter()
            .filter_map(|c| c.synced_at)
            .max();
        let error = state.error.clone().filter(|_| !state.syncing);
        let (offline, error) = if state.offline {
            (error, None)
        } else {
            (None, error)
        };
        let held = state
            .held
            .clone()
            .filter(|_| !state.syncing && error.is_none() && offline.is_none());
        let said = if state.syncing {
            Some(say!("同期中…").to_owned())
        } else if error.is_some() || offline.is_some() {
            None
        } else {
            synced.map(|at| say!("{at} に同期", at = view::format_datetime(at)))
        };
        let said = said.map(|text| {
            let key = SharedString::from(format!("caldav-said-{}-{text}", account.id));
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(text)
                .with_animation(key, appear(), |d, t| d.opacity(t))
                .into_any_element()
        });
        let (beside, under) = if slim { (None, said) } else { (said, None) };
        let signal = if state.syncing {
            Signal::Updating
        } else if offline.is_some() {
            Signal::Offline
        } else {
            Signal::Online
        };
        let mark = SyncMark::new(
            SharedString::from(format!("caldav-mark-{}", account.id)),
            signal,
        )
        .failed(error.is_some())
        .size(gpui_kit::component::Size::XSmall)
        .color(state.syncing.then_some(theme.muted_foreground));
        let (sync_account, remove_id) = (account.clone(), account.id.clone());
        let label = account.label();
        let named = row()
            .h(ROW_HEIGHT)
            .gap_2()
            .child(
                app_icon(match account.kind() {
                    Kind::Notion => Provider::Notion.icon(),
                    Kind::ClickUp => Provider::ClickUp.icon(),
                    Kind::Slack => Provider::Slack.icon(),
                    Kind::Redmine => Provider::Redmine.icon(),
                    Kind::Backlog => Provider::Backlog.icon(),
                    Kind::CalDav => "server",
                })
                .size_4()
                .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .id(("caldav-account", ix))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(account.label())
                    .test_support(),
            )
            .children(error.map(|error| {
                div()
                    .id(("caldav-error", ix))
                    .child(app_icon("cloud-alert").size_4().text_color(theme.danger))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(error.clone()).build(window, cx)
                    })
                    .test_support()
            }))
            .children(held.map(|held| {
                div()
                    .id(("caldav-held", ix))
                    .child(app_icon("cloud-alert").size_4().text_color(theme.warning))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(held.clone()).build(window, cx)
                    })
                    .test_support()
            }))
            .when(locked, |d| {
                d.child(lock_mark(("caldav-account-lock", ix), &theme))
            })
            .children(beside)
            .child(
                mark.over(feel::gloss(
                    button("caldav-sync")
                        .icon(gpui_kit::component::Icon::empty())
                        .tooltip(
                            offline.map_or_else(|| say!("今すぐ同期").into(), SharedString::from),
                        )
                        .ghost()
                        .xsmall()
                        .disabled(state.syncing)
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.sync_now(&sync_account, cx)),
                        ),
                )),
            )
            .child(
                button(("caldav-remove", ix))
                    .icon(app_icon("trash"))
                    .ghost()
                    .xsmall()
                    .tooltip(say!("アカウントを外す"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ask_remove(Removing::Account(remove_id.clone(), label.clone()), cx)
                    })),
            );
        col()
            .child(named)
            .children(under.map(|said| div().pl_6().pb_1().child(said)))
    }

    fn reminders_row(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        row()
            .h(ROW_HEIGHT)
            .gap_2()
            .child(
                app_icon(Provider::Reminders.icon())
                    .size_4()
                    .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .id("reminders-account")
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(Provider::Reminders.name())
                    .test_support(),
            )
            .child(
                button("reminders-remove")
                    .icon(app_icon("trash"))
                    .ghost()
                    .xsmall()
                    .tooltip(say!("同期をやめる"))
                    .on_click(
                        cx.listener(|this, _, _, cx| this.ask_remove(Removing::Reminders, cx)),
                    ),
            )
    }

    fn providers(&self, cx: &App) -> Vec<Provider> {
        let reminders = crate::reminders::is_app(cx) && !crate::reminders::enabled(cx);
        Provider::ALL
            .into_iter()
            .filter(|p| *p != Provider::Reminders || reminders)
            .collect()
    }

    pub fn add_dialog(&mut self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        if let Some(step) = self.step {
            self.shown = step;
        }
        let body = match self.shown {
            Step::Form(provider) if self.importing(provider) => self.import_form(provider, cx),
            Step::Form(provider) => self.add_form(provider, cx),
            Step::Calendars(_) => self.add_calendars(cx),
            Step::Pick => {
                let mut list = col().id("caldav-providers").gap_1();
                let mut was_sync = false;
                for provider in self.providers(cx) {
                    if provider.imports() && was_sync {
                        list = list.child(div().my_1().h(px(1.)).bg(theme.border));
                    }
                    was_sync = !provider.imports();
                    list = list.child(feel::gloss(
                        button(provider.id())
                            .ghost()
                            .w_full()
                            .h(px(40.))
                            .child(
                                row()
                                    .w_full()
                                    .gap_3()
                                    .child(
                                        app_icon(provider.icon())
                                            .size_4()
                                            .text_color(theme.muted_foreground),
                                    )
                                    .child(div().flex_1().child(provider.name()))
                                    .child(
                                        app_icon("chevron-right")
                                            .size_4()
                                            .text_color(theme.muted_foreground),
                                    ),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.choose(provider, window, cx)
                            })),
                    ));
                }
                col().child(list)
            }
        };
        body.gap_3().children(self.add_error.clone().map(|e| {
            div()
                .id("caldav-add-error")
                .aria_label(e.clone())
                .text_sm()
                .text_color(theme.danger)
                .child(e)
                .test_support()
        }))
    }

    fn mode_line(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let view = cx.entity().downgrade();
        let sync = self.sync_mode;
        let slack = self.shown == Step::Form(Provider::Slack);
        let label = move |on: bool| {
            if on {
                say!("同期する")
            } else if slack {
                say!("取り込む")
            } else {
                say!("ファイルから取り込む")
            }
        };
        row()
            .gap_3()
            .child(
                div()
                    .w(LABEL_WIDTH)
                    .flex_none()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(say!("方法")),
            )
            .child(
                div().flex_1().min_w_0().child(
                    button("intake-mode")
                        .label(label(sync))
                        .icon(app_icon("chevron-down"))
                        .outline()
                        .small()
                        .w_full()
                        .pop_menu(move |menu, _, _| {
                            let mut menu = menu;
                            for on in [true, false] {
                                let v = view.clone();
                                menu = menu.item(
                                    PopupMenuItem::new(label(on)).checked(on == sync).on_click(
                                        move |_, window, cx| {
                                            let _ = v.update(cx, |this, cx| {
                                                this.set_sync_mode(on, window, cx)
                                            });
                                        },
                                    ),
                                );
                            }
                            menu
                        }),
                ),
            )
    }

    fn import_form(&self, provider: Provider, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let label = |text: &'static str| {
            div()
                .w(LABEL_WIDTH)
                .flex_none()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(text)
        };
        let line = |name: &'static str, field: AnyElement| {
            row()
                .gap_3()
                .child(label(name))
                .child(div().flex_1().min_w_0().child(field))
        };
        let view = cx.entity().downgrade();
        let mut fields = col().gap_2();
        if provider.syncs() {
            fields = fields.child(self.mode_line(cx));
        }
        if provider.source().is_some() {
            let chosen: SharedString = self
                .file
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| say!("ファイルを選ぶ").into())
                .into();
            fields = fields.child(line(
                say!("ファイル"),
                feel::gloss(
                    button("intake-file")
                        .label(chosen)
                        .icon(app_icon("folder"))
                        .outline()
                        .small()
                        .w_full()
                        .on_click(cx.listener(|this, _, window, cx| this.pick_file(window, cx))),
                )
                .into_any_element(),
            ));
            if provider.source().is_some_and(Source::needs_base_url) {
                fields = fields.child(line(
                    say!("サーバー"),
                    Input::new(&self.url)
                        .id("intake-server")
                        .aria_label(say!("サーバー"))
                        .into_any_element(),
                ));
            }
        } else {
            let kind = self.slack_kind;
            let v = view.clone();
            fields = fields.child(line(
                say!("種類"),
                button("intake-slack-kind")
                    .label(kind.label())
                    .icon(app_icon("chevron-down"))
                    .outline()
                    .small()
                    .w_full()
                    .pop_menu(move |menu, _, _| {
                        let mut menu = menu;
                        for k in [SlackKind::Reminders, SlackKind::List] {
                            let v = v.clone();
                            menu = menu.item(
                                PopupMenuItem::new(k.label()).checked(k == kind).on_click(
                                    move |_, _, cx| {
                                        let _ = v.update(cx, |this, cx| {
                                            this.slack_kind = k;
                                            this.add_error = None;
                                            cx.notify();
                                        });
                                    },
                                ),
                            );
                        }
                        menu
                    })
                    .into_any_element(),
            ));
            if kind == SlackKind::List {
                fields = fields.child(line(
                    say!("リスト"),
                    Input::new(&self.list)
                        .id("intake-list")
                        .aria_label(say!("リスト"))
                        .into_any_element(),
                ));
            }
        }
        let names = self.workspace_names(cx);
        let current: SharedString = self
            .import_to
            .as_deref()
            .and_then(|w| names.iter().find(|(ws, _)| ws.id == w))
            .map(|(_, n)| n.clone())
            .unwrap_or_else(|| say!("新しいワークスペース").into())
            .into();
        let picked = self.import_to.clone();
        fields = fields.child(line(
            say!("取り込む先"),
            button("intake-target")
                .label(current)
                .icon(app_icon("chevron-down"))
                .outline()
                .small()
                .w_full()
                .pop_menu(move |menu, _, _| {
                    let mut menu = menu;
                    let choices = std::iter::once((None, say!("新しいワークスペース").to_owned()))
                        .chain(names.iter().map(|(w, n)| (Some(w.id.clone()), n.clone())));
                    for (i, (target, name)) in choices.enumerate() {
                        if i == 1 {
                            menu = menu.separator();
                        }
                        let v = view.clone();
                        let checked = target == picked;
                        menu = menu.item(PopupMenuItem::new(name).checked(checked).on_click(
                            move |_, _, cx| {
                                let _ = v.update(cx, |this, cx| {
                                    this.import_to = target.clone();
                                    cx.notify();
                                });
                            },
                        ));
                    }
                    menu
                })
                .into_any_element(),
        ));
        col()
            .key_context("CalDavForm")
            .on_action(cx.listener(|this, _: &crate::CancelKeyEdit, _, cx| this.escape_adding(cx)))
            .child(fields)
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(feel::gloss(
                        button("caldav-cancel")
                            .label(say!("キャンセル"))
                            .ghost()
                            .disabled(self.connecting)
                            .on_click(cx.listener(|this, _, _, cx| this.close_adding(cx))),
                    ))
                    .child(feel::gloss(
                        button("intake-run")
                            .label(say!("取り込む"))
                            .primary()
                            .loading(self.connecting)
                            .disabled(self.connecting)
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    )),
            )
    }

    fn add_calendars(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let what = match self.shown {
            Step::Calendars(Provider::Notion) => say!("データベース"; "several"),
            Step::Calendars(Provider::ClickUp | Provider::Slack) => say!("リスト"; "several"),
            Step::Calendars(Provider::Redmine | Provider::Backlog) => {
                say!("プロジェクト"; "several")
            }
            _ => say!("カレンダー"; "several"),
        };
        let mut list = col().id("caldav-new-calendars").gap_1();
        if let Some(p) = &self.pending {
            for (ix, (cal, on)) in p.found.calendars.iter().zip(&p.on).enumerate() {
                list = list.child(
                    row()
                        .h(ROW_HEIGHT)
                        .gap_2()
                        .child(
                            Checkbox::new(("caldav-new-on", ix))
                                .checked(*on)
                                .label(cal.name.clone())
                                .on_click(cx.listener(move |this, _: &bool, _, cx| {
                                    this.toggle_pending(ix, cx)
                                })),
                        )
                        .when(cal.read_only, |d| {
                            d.child(
                                div()
                                    .id(("caldav-new-locked", ix))
                                    .child(
                                        app_icon("lock")
                                            .size_4()
                                            .text_color(theme.muted_foreground),
                                    )
                                    .test_support(),
                            )
                        }),
                );
            }
            if p.found.calendars.is_empty() {
                list = list.child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(say!("タスクを入れられる{what}がありません", what)),
                );
            }
        }
        col()
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(say!("同期する{what}", what)),
            )
            .child(
                div()
                    .id("caldav-new-calendars-scroll")
                    .max_h(px(360.))
                    .overflow_y_scrollbar()
                    .child(list),
            )
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(feel::gloss(
                        button("caldav-cancel")
                            .label(say!("キャンセル"))
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| this.close_adding(cx))),
                    ))
                    .child(feel::gloss(
                        button("caldav-finish")
                            .label(say!("追加"))
                            .primary()
                            .on_click(cx.listener(|this, _, _, cx| this.finish(cx))),
                    )),
            )
    }

    fn add_form(&self, provider: Provider, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let line = |label: &'static str, input: &Entity<InputState>, id: &'static str| {
            row()
                .gap_3()
                .child(
                    div()
                        .w(LABEL_WIDTH)
                        .flex_none()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(input).id(id).aria_label(label)),
                )
        };
        let token = provider.token_only();
        let key = provider.needs_key();
        let slack = provider == Provider::Slack;
        col()
            .key_context("CalDavForm")
            .on_action(cx.listener(|this, _: &crate::CancelKeyEdit, _, cx| this.escape_adding(cx)))
            .child(
                col()
                    .gap_2()
                    .when(provider.syncs(), |d| d.child(self.mode_line(cx)))
                    .when(slack, |d| {
                        d.child(line(say!("リスト"), &self.list, "caldav-list"))
                    })
                    .when(provider.server().is_none() && !token && !slack, |d| {
                        d.child(line(say!("サーバー"), &self.url, "caldav-url"))
                    })
                    .when(!token && !key && !slack, |d| {
                        d.child(line(say!("ユーザー名"), &self.user, "caldav-user"))
                    })
                    .when(!slack, |d| {
                        d.child(line(
                            if token {
                                say!("トークン")
                            } else if key {
                                say!("API キー")
                            } else {
                                say!("パスワード")
                            },
                            &self.password,
                            "caldav-password",
                        ))
                    })
                    .child(line(say!("説明"), &self.name, "caldav-name")),
            )
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(feel::gloss(
                        button("caldav-cancel")
                            .label(say!("キャンセル"))
                            .ghost()
                            .disabled(self.connecting)
                            .on_click(cx.listener(|this, _, _, cx| this.close_adding(cx))),
                    ))
                    .child(feel::gloss(
                        button("caldav-connect")
                            .label(say!("次へ"))
                            .primary()
                            .loading(self.connecting)
                            .disabled(self.connecting)
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    )),
            )
    }
}

fn read_only_tip(window: &mut Window, cx: &mut App) -> AnyView {
    gpui_kit::component::tooltip::Tooltip::new(say!("読み取りのみ")).build(window, cx)
}

fn lock_mark(id: (&'static str, usize), theme: &gpui_kit::component::Theme) -> impl IntoElement {
    div()
        .id(id)
        .flex_none()
        .child(app_icon("lock").size_4().text_color(theme.muted_foreground))
        .tooltip(read_only_tip)
        .test_support()
}

impl Render for CalDavSettings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let slim = window.viewport_size().width < NARROW;
        let accounts = self.accounts(cx);
        let spaces = Spaces {
            names: self.workspace_names(cx),
            linked: accounts
                .iter()
                .flat_map(|(_, cals)| cals.iter())
                .filter_map(|c| Some((c.workspace_id.clone()?, c.name.clone())))
                .collect(),
        };
        let mut list = col().w_full().gap_1().child(self.devices.clone());
        if crate::reminders::is_app(cx) && crate::reminders::enabled(cx) {
            list = list.child(self.reminders_row(cx));
        }
        let mut first = 0;
        for (ix, (account, cals)) in accounts.iter().enumerate() {
            let locked = !cals.is_empty() && cals.iter().all(|c| c.read_only);
            list = list.child(self.account_header(account, ix, locked, slim, cx));
            let (synced, rest): (Vec<_>, Vec<_>) = cals
                .iter()
                .enumerate()
                .partition(|(_, c)| c.workspace_id.is_some());
            let parted = !synced.is_empty() && !rest.is_empty();
            for (i, cal) in &synced {
                list = list.child(self.calendar_row(
                    (account, cal),
                    first + i,
                    &spaces,
                    locked,
                    slim,
                    cx,
                ));
            }
            if parted {
                list = list.child(
                    div()
                        .id(("caldav-parted", ix))
                        .ml_6()
                        .my_1()
                        .h(px(1.))
                        .bg(theme.border)
                        .test_support(),
                );
            }
            for (i, cal) in &rest {
                list = list.child(self.calendar_row(
                    (account, cal),
                    first + i,
                    &spaces,
                    locked,
                    slim,
                    cx,
                ));
            }
            first += cals.len();
        }
        list.child(
            row().child(feel::gloss(
                button("caldav-add")
                    .label(say!("連携を追加"))
                    .icon(app_icon("plus"))
                    .outline()
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.start_adding(window, cx))),
            )),
        )
        .children(self.error.clone().map(|e| {
            div()
                .id("caldav-form-error")
                .text_xs()
                .text_color(theme.danger)
                .child(e)
                .test_support()
        }))
    }
}
