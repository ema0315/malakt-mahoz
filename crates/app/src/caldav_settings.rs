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

use crate::ai_view::icon_button;
use crate::caldav::{CalDav, Syncer};
use crate::db::{self, Db};
use crate::feel;
use crate::press::button;
use crate::render::{app_icon, col, px, row};

const ROW_HEIGHT: Pixels = px(32.);
const PICK_WIDTH: Pixels = px(220.);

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
            Provider::Reminders => "リマインダー",
            Provider::Fastmail => "Fastmail",
            Provider::Nextcloud => "Nextcloud",
            Provider::Other => "その他の CalDAV アカウント",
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
            Provider::Fastmail => Some("https://caldav.fastmail.com/"),
            _ => None,
        }
    }

    fn server_hint(self, sync: bool) -> &'static str {
        match self {
            Provider::Nextcloud => "cloud.example.com",
            Provider::Redmine if sync => "redmine.example.com",
            Provider::Redmine => "redmine.example.com（省略可）",
            Provider::Backlog if sync => "example.backlog.jp",
            Provider::Backlog => "example.backlog.jp（省略可）",
            _ => "caldav.example.com",
        }
    }

    fn user_hint(self) -> &'static str {
        match self {
            Provider::Fastmail => "メールアドレス",
            _ => "必須",
        }
    }

    fn password_hint(self) -> &'static str {
        match self {
            Provider::Fastmail => "アプリパスワード",
            Provider::Notion => "インテグレーションのシークレット（ntn_…）",
            Provider::ClickUp => "個人用 API トークン（pk_…）",
            Provider::Redmine => "個人設定の API アクセスキー",
            Provider::Backlog => "個人設定の「API」で発行したキー",
            _ => "必須",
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
    Imported(SharedString),
    AskRemove,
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
            SlackKind::Reminders => "リマインダー",
            SlackKind::List => "Slack リスト",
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
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("省略可"));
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
            sync_mode: false,
            step: None,
            shown: Step::Pick,
            pending: None,
            add_gen: 0,
            connecting: false,
            add_error: None,
            error: None,
            removing: None,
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
                eprintln!("CalDAV のアカウントを読めませんでした: {error}");
                Vec::new()
            }
        }
    }

    pub fn is_adding(&self) -> bool {
        self.step.is_some()
    }

    pub fn add_title(&self) -> &'static str {
        match self.step.unwrap_or(self.shown) {
            Step::Form(p) | Step::Calendars(p) => p.name(),
            Step::Pick => "連携を追加",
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
        self.sync_mode = false;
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
            self.url
                .update(cx, |s, cx| s.set_placeholder(hint, window, cx));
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

    fn choose(&mut self, provider: Provider, window: &mut Window, cx: &mut Context<Self>) {
        if provider == Provider::Reminders {
            match crate::reminders::set_enabled(true, cx) {
                Ok(()) => self.close_adding(cx),
                Err(e) => {
                    self.add_error =
                        Some(format!("リマインダーとの同期を始められませんでした。{e}").into());
                    cx.notify();
                }
            }
            return;
        }
        self.step = Some(Step::Form(provider));
        self.add_error = None;
        let first = if provider == Provider::Slack {
            &self.list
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
            input.update(cx, |s, cx| s.set_placeholder(hint, window, cx));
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
            &[("トークン", &password)]
        } else if keyed {
            &[("サーバー", &url), ("API キー", &password)]
        } else {
            &[
                ("サーバー", &url),
                ("ユーザー名", &user),
                ("パスワード", &password),
            ]
        };
        let missing: Vec<&str> = required
            .iter()
            .filter(|(_, v)| v.is_empty())
            .map(|(name, _)| *name)
            .collect();
        if !missing.is_empty() {
            self.add_error = Some(format!("{}を入れてください", missing.join("・")).into());
            cx.notify();
            return;
        }
        let Some(caldav) = cx.try_global::<CalDav>() else {
            self.add_error = Some("この環境ではサーバーに接続できません".into());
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
                    this.add_error = Some("このアカウントは、もう追加しています".into());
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
            prompt: Some("取り込む".into()),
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
                self.add_error = Some("ファイルを選んでください".into());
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
                        self.add_error = Some("Slack リストの URL を入れてください".into());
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
                    Ok(done) => {
                        this.close_adding(cx);
                        cx.emit(AddDialog::Imported(done.into()));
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
    ) -> Result<String, String> {
        let target = self.import_to.clone();
        self.db.update(cx, |db, cx| {
            let store = &mut db.store;
            let result = store.undo_mark().and_then(|()| match &target {
                Some(w) => store.import_batch(Some(w), batch),
                None => {
                    let w = store.create_workspace(None, provider.name())?;
                    match store.import_batch(Some(&w.id), batch) {
                        Ok(report) => Ok(report),
                        Err(e) => match store.delete_workspace(&w.id) {
                            Ok(()) => Err(e),
                            Err(more) => Err(malakt_core::Error::Invalid(format!(
                                "{e}（作ったワークスペースも消せませんでした。{more}）"
                            ))),
                        },
                    }
                }
            });
            let marked = store.undo_mark();
            cx.notify();
            let report = result
                .and_then(|r| marked.map(|()| r))
                .map_err(|e| e.to_string())?;
            Ok(report.summary(batch.source))
        })
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        let Some(caldav) = cx.try_global::<CalDav>() else {
            self.add_error = Some("この環境ではサーバーに接続できません".into());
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
                self.add_error = Some(format!("アカウントを保存できませんでした。{e}").into());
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
                Err(more) => format!("{e}（追加したアカウントも外せませんでした。{more}）").into(),
            });
            self.pending = Some(pending);
            cx.notify();
            return;
        }
        let chosen: Vec<&str> = found
            .calendars
            .iter()
            .zip(on)
            .filter(|(_, on)| **on)
            .map(|(c, _)| c.href.as_str())
            .collect();
        let linked = self.db.update(cx, |db, cx| {
            let store = &mut db.store;
            let linked = (|| -> malakt_core::Result<usize> {
                let cals: Vec<Calendar> = store
                    .caldav_calendars(&account.id)?
                    .into_iter()
                    .filter(|c| chosen.contains(&c.href.as_str()))
                    .collect();
                if cals.is_empty() {
                    return Ok(0);
                }
                let parent = store.create_workspace(None, &account.label())?;
                for c in &cals {
                    let w = store.create_workspace(Some(&parent.id), &c.name)?;
                    store.link_caldav_calendar(&c.id, Some(&w.id))?;
                }
                Ok(cals.len())
            })();
            cx.notify();
            linked
        });
        self.error = match linked {
            Ok(0) if found.calendars.is_empty() => {
                Some("このアカウントには、タスクを入れられるカレンダーがありません".into())
            }
            Ok(0) => None,
            Ok(_) => {
                let id = account.id.clone();
                self.syncer.update(cx, |s, cx| s.request(&id, true, cx));
                None
            }
            Err(e) => Some(format!("カレンダーをワークスペースにつなげませんでした。{e}").into()),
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
            .map(|e| format!("リマインダーとの同期をやめられませんでした。{e}").into());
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
        let result = self.db.update(cx, |db, cx| {
            let store = &mut db.store;
            let result = match &target {
                Target::None => store.link_caldav_calendar(&calendar.id, None),
                Target::Workspace(w) => store.link_caldav_calendar(&calendar.id, Some(w)),
                Target::New | Target::Again => (|| {
                    let mut parent = None;
                    for c in store.caldav_calendars(account_id)? {
                        if let Some(w) = c.workspace_id.as_deref() {
                            if let Some(p) = store.workspace(w)?.parent_id {
                                parent = Some(p);
                                break;
                            }
                        }
                    }
                    let label = account.label();
                    if parent.is_none() {
                        parent = store
                            .workspaces()?
                            .into_iter()
                            .find(|w| w.parent_id.is_none() && w.name == label)
                            .map(|w| w.id);
                    }
                    let parent = match parent {
                        Some(p) => p,
                        None => store.create_workspace(None, &label)?.id,
                    };
                    let mut reuse = None;
                    if target == Target::Again {
                        let mut linked = std::collections::HashSet::new();
                        for a in store.caldav_accounts()? {
                            for c in store.caldav_calendars(&a.id)? {
                                linked.extend(c.workspace_id);
                            }
                        }
                        reuse = store
                            .workspaces()?
                            .into_iter()
                            .find(|w| {
                                w.parent_id.as_deref() == Some(parent.as_str())
                                    && w.name == calendar.name
                                    && !linked.contains(&w.id)
                            })
                            .map(|w| w.id);
                    }
                    let w = match reuse {
                        Some(w) => w,
                        None => store.create_workspace(Some(&parent), &calendar.name)?.id,
                    };
                    store.link_caldav_calendar(&calendar.id, Some(&w))
                })(),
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
                self.error = Some(format!("「{}」をつなげませんでした。{e}", calendar.name).into())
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
                            .map(|e| format!("カレンダーの一覧を保存できませんでした。{e}").into());
                    }
                    Err(e) => {
                        this.error = Some(format!("カレンダーの一覧を読めませんでした。{e}").into())
                    }
                }
                let id = account.id.clone();
                this.syncer.update(cx, |s, cx| s.request(&id, true, cx));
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
                "アカウントを外す",
                format!("「{label}」を本当に外していいですか？"),
            ),
            Some(Removing::Reminders) => (
                "同期をやめる",
                format!(
                    "「{}」との同期を本当にやめていいですか？",
                    Provider::Reminders.name()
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
            self.error = Some(format!("アカウントを外せませんでした。{e}").into());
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
        let by_id: HashMap<&str, &Workspace> =
            workspaces.iter().map(|w| (w.id.as_str(), w)).collect();
        let path = |w: &Workspace| {
            let mut names = vec![w.name.as_str()];
            let mut at = w.parent_id.as_deref().and_then(|p| by_id.get(p).copied());
            while let Some(p) = at {
                names.push(p.name.as_str());
                at = p.parent_id.as_deref().and_then(|q| by_id.get(q).copied());
            }
            names.reverse();
            names.join(" / ")
        };
        let mut out: Vec<(Workspace, String)> =
            workspaces.iter().map(|w| (w.clone(), path(w))).collect();
        out.sort_by(|a, b| a.1.cmp(&b.1));
        out
    }

    fn calendar_row(
        &self,
        account: &Account,
        cal: &Calendar,
        ix: usize,
        names: &[(Workspace, String)],
        linked: &HashMap<Id, String>,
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
                    "接続しない".to_owned(),
                    cal.workspace_id.is_none(),
                    true,
                ),
                (Target::New, "新しいワークスペース".to_owned(), false, true),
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
        row()
            .h(ROW_HEIGHT)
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
                    .truncate()
                    .child(cal.name.clone())
                    .when(cal.read_only, |d| {
                        d.tooltip(|window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new("読み取りのみ")
                                .build(window, cx)
                        })
                    })
                    .test_support(),
            )
            .when(cal.read_only, |d| {
                d.child(app_icon("lock").size_4().text_color(theme.muted_foreground))
            })
            .when_some(current, |d, current| {
                d.child(
                    button(("caldav-link", ix))
                        .label(current)
                        .icon(app_icon("chevron-down"))
                        .outline()
                        .small()
                        .w(PICK_WIDTH)
                        .pop_menu(move |menu, _, _| {
                            let mut menu = menu;
                            for (i, (target, name, checked, enabled)) in
                                choices.iter().cloned().enumerate()
                            {
                                if i == 2 {
                                    menu = menu.separator();
                                }
                                let (view, account, calendar) =
                                    (view.clone(), account.clone(), calendar.clone());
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
                        }),
                )
            })
    }

    fn account_header(&self, account: &Account, ix: usize, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let state = self.syncer.read(cx).state(&account.id);
        let synced = self
            .db
            .read(cx)
            .store
            .caldav_calendars(&account.id)
            .unwrap_or_default()
            .iter()
            .filter_map(|c| c.synced_at)
            .max();
        let status: AnyElement = if state.syncing {
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("同期中…")
                .into_any_element()
        } else if let Some(error) = state.error.clone() {
            div()
                .id(("caldav-error", ix))
                .child(app_icon("cloud-alert").size_4().text_color(theme.danger))
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(error.clone()).build(window, cx)
                })
                .test_support()
                .into_any_element()
        } else if let Some(at) = synced {
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(format!("{} に同期", view::format_datetime(at)))
                .into_any_element()
        } else {
            div().into_any_element()
        };
        let (sync_account, remove_id) = (account.clone(), account.id.clone());
        let label = account.label();
        row()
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
            .child(status)
            .child(feel::gloss(
                icon_button("caldav-sync", "refresh-cw", "今すぐ同期")
                    .xsmall()
                    .disabled(state.syncing)
                    .on_click(cx.listener(move |this, _, _, cx| this.sync_now(&sync_account, cx))),
            ))
            .child(
                button(("caldav-remove", ix))
                    .icon(app_icon("trash"))
                    .ghost()
                    .xsmall()
                    .tooltip("アカウントを外す")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.ask_remove(Removing::Account(remove_id.clone(), label.clone()), cx)
                    })),
            )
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
                    .tooltip("同期をやめる")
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
                "同期する"
            } else if slack {
                "取り込む"
            } else {
                "ファイルから取り込む"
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
                    .child("方法"),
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
                            for on in [false, true] {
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
                .unwrap_or_else(|| "ファイルを選ぶ".into())
                .into();
            fields = fields.child(line(
                "ファイル",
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
                    "サーバー",
                    Input::new(&self.url)
                        .id("intake-server")
                        .aria_label("サーバー")
                        .into_any_element(),
                ));
            }
        } else {
            let kind = self.slack_kind;
            let v = view.clone();
            fields = fields.child(line(
                "種類",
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
                    "リスト",
                    Input::new(&self.list)
                        .id("intake-list")
                        .aria_label("リスト")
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
            .unwrap_or_else(|| "新しいワークスペース".into())
            .into();
        let picked = self.import_to.clone();
        fields = fields.child(line(
            "取り込む先",
            button("intake-target")
                .label(current)
                .icon(app_icon("chevron-down"))
                .outline()
                .small()
                .w_full()
                .pop_menu(move |menu, _, _| {
                    let mut menu = menu;
                    let choices = std::iter::once((None, "新しいワークスペース".to_owned()))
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
            .on_action(cx.listener(|this, _: &crate::CancelKeyEdit, _, cx| this.close_adding(cx)))
            .child(fields)
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(feel::gloss(
                        button("caldav-cancel")
                            .label("キャンセル")
                            .ghost()
                            .disabled(self.connecting)
                            .on_click(cx.listener(|this, _, _, cx| this.close_adding(cx))),
                    ))
                    .child(feel::gloss(
                        button("intake-run")
                            .label("取り込む")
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
            Step::Calendars(Provider::Notion) => "データベース",
            Step::Calendars(Provider::ClickUp | Provider::Slack) => "リスト",
            Step::Calendars(Provider::Redmine | Provider::Backlog) => "プロジェクト",
            _ => "カレンダー",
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
                            d.child(app_icon("lock").size_4().text_color(theme.muted_foreground))
                        }),
                );
            }
            if p.found.calendars.is_empty() {
                list = list.child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(format!("タスクを入れられる{what}がありません")),
                );
            }
        }
        col()
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(format!("同期する{what}")),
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
                            .label("キャンセル")
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| this.close_adding(cx))),
                    ))
                    .child(feel::gloss(
                        button("caldav-finish")
                            .label("追加")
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
            .on_action(cx.listener(|this, _: &crate::CancelKeyEdit, _, cx| this.close_adding(cx)))
            .child(
                col()
                    .gap_2()
                    .when(provider.syncs(), |d| d.child(self.mode_line(cx)))
                    .when(slack, |d| {
                        d.child(line("リスト", &self.list, "caldav-list"))
                    })
                    .when(provider.server().is_none() && !token && !slack, |d| {
                        d.child(line("サーバー", &self.url, "caldav-url"))
                    })
                    .when(!token && !key && !slack, |d| {
                        d.child(line("ユーザー名", &self.user, "caldav-user"))
                    })
                    .when(!slack, |d| {
                        d.child(line(
                            if token {
                                "トークン"
                            } else if key {
                                "API キー"
                            } else {
                                "パスワード"
                            },
                            &self.password,
                            "caldav-password",
                        ))
                    })
                    .child(line("説明", &self.name, "caldav-name")),
            )
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .child(feel::gloss(
                        button("caldav-cancel")
                            .label("キャンセル")
                            .ghost()
                            .disabled(self.connecting)
                            .on_click(cx.listener(|this, _, _, cx| this.close_adding(cx))),
                    ))
                    .child(feel::gloss(
                        button("caldav-connect")
                            .label("次へ")
                            .primary()
                            .loading(self.connecting)
                            .disabled(self.connecting)
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    )),
            )
    }
}

impl Render for CalDavSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let accounts = self.accounts(cx);
        let names = self.workspace_names(cx);
        let linked: HashMap<Id, String> = accounts
            .iter()
            .flat_map(|(_, cals)| cals.iter())
            .filter_map(|c| Some((c.workspace_id.clone()?, c.name.clone())))
            .collect();
        let mut list = col().w_full().gap_1().child(self.devices.clone());
        if crate::reminders::is_app(cx) && crate::reminders::enabled(cx) {
            list = list.child(self.reminders_row(cx));
        }
        let mut cal_ix = 0;
        for (ix, (account, cals)) in accounts.iter().enumerate() {
            list = list.child(self.account_header(account, ix, cx));
            for cal in cals {
                list = list.child(self.calendar_row(account, cal, cal_ix, &names, &linked, cx));
                cal_ix += 1;
            }
        }
        list.child(
            row().child(feel::gloss(
                button("caldav-add")
                    .label("連携を追加")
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
    use gpui_kit::{
        px, size, AnyWindowHandle, AppContext, Bounds, Entity, MouseButton, Point, TestAppContext,
        WindowBounds, WindowOptions,
    };
    use malakt_caldav::http::{Discovery, Found};
    use malakt_core::Store;

    use super::CalDavSettings;
    use crate::caldav::{CalDav, MemorySecrets};
    use crate::state::{CustomizeSection, MainView};

    const URL: &str = "https://v8ne3qjd.example/";

    fn start(cx: &mut TestAppContext) -> Arc<AtomicUsize> {
        cx.update(|cx| crate::init(Store::open_in_memory().unwrap(), cx));
        let server = malakt_caldav::memory::Shared::new(malakt_caldav::memory::Memory::new());
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let caldav = CalDav {
            secrets: Arc::new(MemorySecrets::default()),
            discover: Arc::new(move |_, _, _| {
                let n = count.fetch_add(1, Ordering::SeqCst);
                let mut calendars = vec![Found {
                    href: "/dav/a/".into(),
                    name: "h4xq7mzd".into(),
                    read_only: false,
                }];
                if n > 0 {
                    calendars.push(Found {
                        href: "/dav/b/".into(),
                        name: "t9wk2ncs".into(),
                        read_only: true,
                    });
                }
                Ok(Discovery {
                    base: format!("{URL}dav/"),
                    addresses: Vec::new(),
                    calendars,
                    user: None,
                })
            }),
            connect: Arc::new(move |_, _, _| Box::new(server.clone())),
        };
        cx.update(|cx| crate::caldav::connect(caldav, cx));
        asked
    }

    fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
        let scale = crate::UI_SCALE;
        let opened = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(1280. * scale), px(800. * scale)),
                })),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| {
                    let mut view = MainView::new(window, cx);
                    view.motion = false;
                    view
                })
            })
            .unwrap()
        });
        cx.run_until_parked();
        opened
    }

    fn ui(
        cx: &mut TestAppContext,
        window: AnyWindowHandle,
        f: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
    ) {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            f(window, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn pick(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
        ui(cx, window, |window, cx| {
            let center = window.find_by_label(label).bounds().center();
            window.pointer_move(center, None, cx);
            window.pointer_down(center, MouseButton::Left, cx);
            window.pointer_up(center, MouseButton::Left, cx);
        });
    }

    fn settle(cx: &mut TestAppContext, window: AnyWindowHandle) {
        std::thread::sleep(std::time::Duration::from_millis(200));
        ui(cx, window, |_, _| {});
    }

    fn add(
        cx: &mut TestAppContext,
        window: AnyWindowHandle,
        view: &Entity<MainView>,
        id: &'static str,
    ) {
        ui(cx, window, |window, cx| window.click("open-settings", cx));
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                v.show_appearance_section(CustomizeSection::Sync, window, cx)
            })
        });
        ui(cx, window, |window, cx| window.click("caldav-add", cx));
        ui(cx, window, |window, cx| window.click(id, cx));
    }

    fn settings(cx: &mut TestAppContext, view: &Entity<MainView>) -> Entity<CalDavSettings> {
        cx.update(|cx| view.read(cx).caldav_settings.clone())
    }

    fn add_other(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
        add(cx, window, view, "caldav-pick-other");
        ui(cx, window, |window, cx| {
            window.input("v8ne3qjd.example/", cx)
        });
        ui(cx, window, |window, cx| window.click("caldav-user", cx));
        ui(cx, window, |window, cx| window.input("p2rf6yla", cx));
        ui(cx, window, |window, cx| window.click("caldav-password", cx));
        ui(cx, window, |window, cx| {
            window.input("g7bn4ksw", cx);
            window.press("enter", cx);
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn the_phone_catalog_contains_every_visible_desktop_setting(cx: &mut TestAppContext) {
        start(cx);
        let (_, view) = open(cx);
        let catalog = malakt_mobile::settings_catalog();
        for (page, section, name) in cx.update(|cx| view.read(cx).current_settings(cx)) {
            let p = catalog
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["name"] == page)
                .unwrap();
            let group = p["sections"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["name"] == section)
                .unwrap();
            assert!(
                group["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|r| r["name"] == name),
                "{page} / {section} / {name}"
            );
        }
    }

    #[gpui_kit::test]
    fn the_import_form_picks_its_mode_and_target_from_menus(cx: &mut TestAppContext) {
        start(cx);
        let (window, view) = open(cx);
        cx.update(|cx| {
            crate::db::shared(cx).update(cx, |db, _| {
                let top = db.store.create_workspace(None, "k1dq8wmv").unwrap();
                let middle = db
                    .store
                    .create_workspace(Some(&top.id), "z6pt3hrc")
                    .unwrap();
                db.store
                    .create_workspace(Some(&middle.id), "n5yx2gje")
                    .unwrap();
            })
        });
        add(cx, window, &view, "intake-pick-redmine");
        let settings = settings(cx, &view);

        ui(cx, window, |window, cx| window.click("intake-target", cx));
        pick(cx, window, "k1dq8wmv / z6pt3hrc / n5yx2gje");
        let nested = cx.update(|cx| {
            crate::db::shared(cx)
                .read(cx)
                .store
                .workspaces()
                .unwrap()
                .into_iter()
                .find(|w| w.name == "n5yx2gje")
                .unwrap()
                .id
        });
        cx.update(|cx| {
            assert_eq!(
                settings.read(cx).import_to.as_deref(),
                Some(nested.as_str())
            )
        });

        let file = PathBuf::from("/q3vm9tkc/r8hw1zpe.csv");
        ui(cx, window, |window, cx| window.click("intake-file", cx));
        assert!(cx.did_prompt_for_paths());
        let chosen = file.clone();
        cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(settings.read(cx).file.as_ref(), Some(&file)));

        ui(cx, window, |window, cx| window.click("intake-mode", cx));
        pick(cx, window, "同期する");
        cx.update(|cx| assert!(settings.read(cx).sync_mode));
        ui(cx, window, |window, _| {
            assert!(window.try_find("intake-file").is_none());
            assert!(window.find("caldav-url").visible());
        });
        ui(cx, window, |window, cx| window.click("intake-mode", cx));
        pick(cx, window, "ファイルから取り込む");
        cx.update(|cx| assert!(!settings.read(cx).sync_mode));

        ui(cx, window, |window, cx| window.click("intake-server", cx));
        ui(cx, window, |window, cx| window.press("escape", cx));
        cx.update(|cx| assert!(!settings.read(cx).is_adding()));
    }

    #[gpui_kit::test]
    fn the_slack_import_picks_its_kind_and_cancel_closes_it(cx: &mut TestAppContext) {
        start(cx);
        let (window, view) = open(cx);
        add(cx, window, &view, "intake-pick-slack");
        let settings = settings(cx, &view);
        ui(cx, window, |window, _| {
            assert!(window.try_find("intake-list").is_none())
        });
        ui(cx, window, |window, cx| {
            window.click("intake-slack-kind", cx)
        });
        pick(cx, window, "Slack リスト");
        ui(cx, window, |window, _| {
            assert!(window.find("intake-list").visible())
        });
        cx.update(|cx| assert!(settings.read(cx).is_adding()));
        ui(cx, window, |window, cx| window.click("caldav-cancel", cx));
        cx.update(|cx| assert!(!settings.read(cx).is_adding()));
    }

    #[gpui_kit::test]
    fn sync_now_reads_the_calendars_again(cx: &mut TestAppContext) {
        let asked = start(cx);
        let (window, view) = open(cx);
        add_other(cx, window, &view);
        ui(cx, window, |window, cx| window.click("caldav-finish", cx));
        cx.run_until_parked();
        settle(cx, window);
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        let calendars = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                let store = &crate::db::shared(cx).read(cx).store;
                let account = store.caldav_accounts().unwrap().remove(0);
                store
                    .caldav_calendars(&account.id)
                    .unwrap()
                    .into_iter()
                    .map(|c| (c.name, c.read_only))
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(calendars(cx), [("h4xq7mzd".to_owned(), false)]);

        ui(cx, window, |window, cx| window.click("caldav-sync", cx));
        cx.run_until_parked();
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        let mut found = calendars(cx);
        found.sort();
        assert_eq!(
            found,
            [
                ("h4xq7mzd".to_owned(), false),
                ("t9wk2ncs".to_owned(), true)
            ]
        );
        ui(cx, window, |window, _| {
            assert!(window.find(("caldav-calendar", 1usize)).visible())
        });
    }

    #[gpui_kit::test]
    fn cancel_on_the_calendar_list_adds_nothing(cx: &mut TestAppContext) {
        let asked = start(cx);
        asked.fetch_add(1, Ordering::SeqCst);
        let (window, view) = open(cx);
        add_other(cx, window, &view);
        let settings = settings(cx, &view);
        cx.update(|cx| {
            let pending = settings.read(cx).pending.as_ref().unwrap();
            let found: Vec<_> = pending
                .found
                .calendars
                .iter()
                .map(|c| (c.name.clone(), c.read_only))
                .collect();
            assert_eq!(
                found,
                [
                    ("h4xq7mzd".to_owned(), false),
                    ("t9wk2ncs".to_owned(), true)
                ]
            );
        });
        ui(cx, window, |window, _| {
            assert!(window.find(("caldav-new-on", 1usize)).visible())
        });
        ui(cx, window, |window, cx| window.click("caldav-cancel", cx));
        cx.update(|cx| {
            assert!(settings.read(cx).pending.is_none());
            let store = &crate::db::shared(cx).read(cx).store;
            assert!(store.caldav_accounts().unwrap().is_empty());
        });
    }

    #[gpui_kit::test]
    fn the_same_account_is_not_added_twice(cx: &mut TestAppContext) {
        start(cx);
        let (window, view) = open(cx);
        add_other(cx, window, &view);
        ui(cx, window, |window, cx| window.click("caldav-finish", cx));
        cx.run_until_parked();
        settle(cx, window);
        ui(cx, window, |window, cx| window.click("caldav-add", cx));
        ui(cx, window, |window, cx| {
            window.click("caldav-pick-other", cx)
        });
        ui(cx, window, |window, cx| {
            window.input("v8ne3qjd.example/", cx)
        });
        ui(cx, window, |window, cx| window.click("caldav-user", cx));
        ui(cx, window, |window, cx| window.input("p2rf6yla", cx));
        ui(cx, window, |window, cx| window.click("caldav-password", cx));
        ui(cx, window, |window, cx| {
            window.input("g7bn4ksw", cx);
            window.press("enter", cx);
        });
        cx.run_until_parked();
        ui(cx, window, |window, _| {
            assert!(window.find("caldav-add-error").visible())
        });
        let settings = settings(cx, &view);
        cx.update(|cx| {
            assert_eq!(
                settings.read(cx).add_error.as_deref(),
                Some("このアカウントは、もう追加しています")
            )
        });
        cx.update(|cx| {
            assert_eq!(
                crate::db::shared(cx)
                    .read(cx)
                    .store
                    .caldav_accounts()
                    .unwrap()
                    .len(),
                1
            )
        });
    }
}
