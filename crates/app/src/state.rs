use crate::render::SettingKey;
use malakt_core::prefs::Arrange;
use malakt_words::{mark, say, tell};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use gpui_kit::component::text::TextViewState;
use gpui_kit::component::WindowExt;
use gpui_kit::*;
use malakt_core::act::{self, Act, Done, Quick};
use malakt_core::alert;
use malakt_core::attachment::Upload;
use malakt_core::bulk::{self, BulkOp, ListMode};
use malakt_core::defaults::{chosen_items, WorkspaceSettings};
use malakt_core::notice::Notice;
use malakt_core::text::split_list;
use malakt_core::ticket::IssuedTicket;
use malakt_core::view::{self, ListQuery, ListRow};
use malakt_core::when;
use malakt_core::{
    archive, lock, mention, Anchor, Attachment, Change, Comment, DueRule, Id, Person, Scope,
    Status, Store, Task as Todo, TaskDefaults, TaskDraft, Workspace,
};

use crate::ai::{self, KeyState, Session, ShellPlace};
use crate::ai_view::{AiPane, PaneMode};
use crate::db::{self, Db};
use crate::edits::{newer, newer_with_spaces};
use crate::passkey::{self, Passkey};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nav {
    Home,
    All,
    Unfiled,
    Workspace(Id),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Modal {
    None,
    DeleteWorkspace(Id),
    DeleteTasks(Vec<Id>),
    MoveTasks(Vec<Id>),
    History,
    Status(Id, Status),
    WorkspaceSettings(Id),
    WorkspaceIcon(Id),
    LinkTask(Id),
    BulkDue,
    BulkAssignees,
    BulkCategories,
    Notices,
    Ticket(Id),
    Appearance,
    FirstLook,
    AiPromo,
    Stats(Option<Id>),
    ProfileIcon(String),
    RemoveProfile(String),
    Artifacts,
    ArtifactEdit,
    Section(CustomizeSection),
    PluginApproval,
    ConfirmUndo(bool, malakt_core::undo::Ask),
    ConfirmTrackUndo(Id),
    AiEditor(AiEditor),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiEditor {
    Bot,
    Skills,
    Routines,
    Schedules,
}

pub use malakt_core::settings::AI_PROMO_HIDDEN as AI_PROMO_SETTING;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceNaming {
    pub id: Id,
    pub created: bool,
}

pub use malakt_core::act::NEW_TASK as NEW_TASK_TITLE;

pub use malakt_core::act::NEW_PERSON as NEW_PERSON_NAME;

pub use malakt_core::act::NEW_WORKSPACE as NEW_WORKSPACE_NAME;

pub const NEW_PRESET_NAME: &str = mark!("マイテーマ");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitField {
    Port,
    Host,
}

impl LimitField {
    pub fn label(self) -> &'static str {
        match self {
            LimitField::Port => say!("ポート"),
            LimitField::Host => say!("ホスト"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsPage {
    Language,
    Appearance,
    General,
    Tasks,
    Workspaces,
    Ai,
    Notices,
    People,
    Sync,
    Security,
    Keys,
    Plugins,
}

impl SettingsPage {
    pub const ALL: [SettingsPage; 12] = [
        SettingsPage::Language,
        SettingsPage::Appearance,
        SettingsPage::General,
        SettingsPage::Tasks,
        SettingsPage::Workspaces,
        SettingsPage::Ai,
        SettingsPage::Notices,
        SettingsPage::People,
        SettingsPage::Sync,
        SettingsPage::Security,
        SettingsPage::Keys,
        SettingsPage::Plugins,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SettingsPage::Language => say!("言語・Language"),
            SettingsPage::General => say!("一般"),
            SettingsPage::Appearance => say!("見た目"),
            SettingsPage::Tasks => say!("タスク"; "page"),
            SettingsPage::Workspaces => say!("ワークスペース"; "page"),
            SettingsPage::Ai => "AI",
            SettingsPage::Notices => say!("通知"),
            SettingsPage::People => say!("担当者"; "page"),
            SettingsPage::Sync => say!("連携と同期"),
            SettingsPage::Security => say!("セキュリティ"),
            SettingsPage::Keys => say!("キー操作"),
            SettingsPage::Plugins => say!("プラグイン"; "page"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            SettingsPage::Language => "languages",
            SettingsPage::General => "settings",
            SettingsPage::Appearance => "palette",
            SettingsPage::Tasks => "square-check",
            SettingsPage::Workspaces => "folders",
            SettingsPage::Ai => "bot",
            SettingsPage::Notices => "bell",
            SettingsPage::People => "users",
            SettingsPage::Sync => "calendar-sync",
            SettingsPage::Security => "shield",
            SettingsPage::Keys => "keyboard",
            SettingsPage::Plugins => "puzzle",
        }
    }

    pub fn sections(self) -> impl Iterator<Item = CustomizeSection> {
        CustomizeSection::ALL
            .into_iter()
            .filter(move |section| section.page() == self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CustomizeSection {
    Language,
    Theme,
    Layout,
    Backdrop,
    Look,
    Display,
    App,
    Startup,
    Update,
    Window,
    Browser,
    Data,
    NewTask,
    TaskDone,
    TaskList,
    Stats,
    NewWorkspace,
    EachWorkspace,
    AiBots,
    AiModel,
    AiBehavior,
    AiSkills,
    AiRoutines,
    AiSchedules,
    AiGithub,
    AiCatch,
    NoticeList,
    Notices,
    DoneNotices,
    People,
    Sync,
    Remote,
    Lock,
    AccessKeys,
    McpConnection,
    Keys,
    Plugins,
}

impl CustomizeSection {
    pub fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    pub const ALL: [CustomizeSection; 37] = [
        CustomizeSection::Language,
        CustomizeSection::Theme,
        CustomizeSection::Layout,
        CustomizeSection::Backdrop,
        CustomizeSection::Look,
        CustomizeSection::Display,
        CustomizeSection::App,
        CustomizeSection::Startup,
        CustomizeSection::Update,
        CustomizeSection::Window,
        CustomizeSection::Browser,
        CustomizeSection::Data,
        CustomizeSection::NewTask,
        CustomizeSection::TaskDone,
        CustomizeSection::TaskList,
        CustomizeSection::Stats,
        CustomizeSection::NewWorkspace,
        CustomizeSection::EachWorkspace,
        CustomizeSection::AiBots,
        CustomizeSection::AiModel,
        CustomizeSection::AiBehavior,
        CustomizeSection::AiSkills,
        CustomizeSection::AiRoutines,
        CustomizeSection::AiSchedules,
        CustomizeSection::AiGithub,
        CustomizeSection::AiCatch,
        CustomizeSection::NoticeList,
        CustomizeSection::Notices,
        CustomizeSection::DoneNotices,
        CustomizeSection::People,
        CustomizeSection::Sync,
        CustomizeSection::Remote,
        CustomizeSection::Lock,
        CustomizeSection::AccessKeys,
        CustomizeSection::McpConnection,
        CustomizeSection::Keys,
        CustomizeSection::Plugins,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CustomizeSection::Language => say!("言語・Language"),
            CustomizeSection::Theme => say!("テーマ"),
            CustomizeSection::Layout => say!("レイアウト"),
            CustomizeSection::Backdrop => say!("背景"),
            CustomizeSection::Look => say!("色と書体"),
            CustomizeSection::Display => say!("表示"),
            CustomizeSection::App => say!("アプリ"),
            CustomizeSection::NewTask => say!("新しいタスク"),
            CustomizeSection::TaskDone => say!("完了"),
            CustomizeSection::TaskList => say!("一覧"),
            CustomizeSection::Stats => say!("統計"),
            CustomizeSection::NewWorkspace => say!("新しいワークスペース"),
            CustomizeSection::EachWorkspace => say!("ワークスペースごと"),
            CustomizeSection::AiBots => crate::ai_settings::AiGroup::Bots.label(),
            CustomizeSection::AiModel => crate::ai_settings::AiGroup::Model.label(),
            CustomizeSection::AiBehavior => crate::ai_settings::AiGroup::Behavior.label(),
            CustomizeSection::AiSkills => crate::ai_settings::AiGroup::Skills.label(),
            CustomizeSection::AiRoutines => crate::ai_settings::AiGroup::Routines.label(),
            CustomizeSection::AiSchedules => crate::ai_settings::AiGroup::Schedules.label(),
            CustomizeSection::AiGithub => crate::ai_settings::AiGroup::Github.label(),
            CustomizeSection::AiCatch => crate::ai_settings::AiGroup::Catch.label(),
            CustomizeSection::Lock => say!("ロック"),
            CustomizeSection::AccessKeys => say!("アクセスキー"),
            CustomizeSection::McpConnection => say!("MCP の接続"),
            CustomizeSection::NoticeList => say!("一覧"),
            CustomizeSection::Notices => say!("期限"; "notices"),
            CustomizeSection::DoneNotices => say!("ほかの人の完了"),
            CustomizeSection::Startup => say!("スタートアップ"),
            CustomizeSection::Update => say!("アップデート"),
            CustomizeSection::People => say!("担当者"; "page"),
            CustomizeSection::Sync => say!("連携と同期"),
            CustomizeSection::Remote => say!("リモート接続"),
            CustomizeSection::Keys => say!("キー操作"),
            CustomizeSection::Window => say!("ウィンドウ"),
            CustomizeSection::Browser => say!("ブラウザ"),
            CustomizeSection::Plugins => say!("プラグイン"; "page"),
            CustomizeSection::Data => say!("データ"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            CustomizeSection::Language => "languages",
            CustomizeSection::Theme => "palette",
            CustomizeSection::Layout => "layout-panel-left",
            CustomizeSection::Backdrop => "image",
            CustomizeSection::Look => "type",
            CustomizeSection::Display => "rows-3",
            CustomizeSection::App => "shapes",
            CustomizeSection::NewTask => "list-plus",
            CustomizeSection::TaskDone => "circle-check",
            CustomizeSection::TaskList => "list-checks",
            CustomizeSection::Stats => "chart-column",
            CustomizeSection::NewWorkspace => "folder-plus",
            CustomizeSection::EachWorkspace => "sliders-horizontal",
            CustomizeSection::AiBots => "bot-message-square",
            CustomizeSection::AiModel => "brain",
            CustomizeSection::AiBehavior => "bot",
            CustomizeSection::AiSkills => "scroll-text",
            CustomizeSection::AiRoutines => "calendar-clock",
            CustomizeSection::AiSchedules => "alarm-clock",
            CustomizeSection::AiGithub => "github",
            CustomizeSection::AiCatch => "inbox",
            CustomizeSection::Lock => "lock",
            CustomizeSection::AccessKeys => "key-round",
            CustomizeSection::McpConnection => "plug",
            CustomizeSection::NoticeList => "list-checks",
            CustomizeSection::Notices => "bell",
            CustomizeSection::DoneNotices => "check-check",
            CustomizeSection::Startup => "power",
            CustomizeSection::Update => "refresh-cw",
            CustomizeSection::People => "users",
            CustomizeSection::Sync => "calendar-sync",
            CustomizeSection::Remote => "smartphone",
            CustomizeSection::Keys => "keyboard",
            CustomizeSection::Window => "app-window",
            CustomizeSection::Browser => "globe",
            CustomizeSection::Plugins => "puzzle",
            CustomizeSection::Data => "database",
        }
    }

    pub fn page(self) -> SettingsPage {
        match self {
            CustomizeSection::Language => SettingsPage::Language,
            CustomizeSection::Startup
            | CustomizeSection::Update
            | CustomizeSection::Window
            | CustomizeSection::Browser
            | CustomizeSection::Data => SettingsPage::General,
            CustomizeSection::NewTask
            | CustomizeSection::TaskDone
            | CustomizeSection::TaskList
            | CustomizeSection::Stats => SettingsPage::Tasks,
            CustomizeSection::NewWorkspace | CustomizeSection::EachWorkspace => {
                SettingsPage::Workspaces
            }
            CustomizeSection::Theme
            | CustomizeSection::Layout
            | CustomizeSection::Backdrop
            | CustomizeSection::Look
            | CustomizeSection::Display
            | CustomizeSection::App => SettingsPage::Appearance,
            CustomizeSection::AiBots
            | CustomizeSection::AiModel
            | CustomizeSection::AiBehavior
            | CustomizeSection::AiSkills
            | CustomizeSection::AiRoutines
            | CustomizeSection::AiSchedules
            | CustomizeSection::AiGithub
            | CustomizeSection::AiCatch => SettingsPage::Ai,
            CustomizeSection::NoticeList
            | CustomizeSection::Notices
            | CustomizeSection::DoneNotices => SettingsPage::Notices,
            CustomizeSection::People => SettingsPage::People,
            CustomizeSection::Sync | CustomizeSection::Remote => SettingsPage::Sync,
            CustomizeSection::Lock
            | CustomizeSection::AccessKeys
            | CustomizeSection::McpConnection => SettingsPage::Security,
            CustomizeSection::Keys => SettingsPage::Keys,
            CustomizeSection::Plugins => SettingsPage::Plugins,
        }
    }

    pub fn ai_group(self) -> Option<crate::ai_settings::AiGroup> {
        use crate::ai_settings::AiGroup;
        match self {
            CustomizeSection::AiBots => Some(AiGroup::Bots),
            CustomizeSection::AiModel => Some(AiGroup::Model),
            CustomizeSection::AiBehavior => Some(AiGroup::Behavior),
            CustomizeSection::AiSkills => Some(AiGroup::Skills),
            CustomizeSection::AiRoutines => Some(AiGroup::Routines),
            CustomizeSection::AiSchedules => Some(AiGroup::Schedules),
            CustomizeSection::AiGithub => Some(AiGroup::Github),
            CustomizeSection::AiCatch => Some(AiGroup::Catch),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewPick {
    Density(crate::theme::Density),
    Due(malakt_core::view::DueFormat),
    Feel(crate::theme::Feel),
    Cards(bool),
    Float(bool),
    Layout(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubModal {
    AppIcon,
    Font,
    MonoFont,
    Scene,
    Skills,
    Routines,
    Schedules,
    ClearBrowser,
    DonePeople,
    DoneWorkspaces,
    TaskWorkspace,
    WorkspaceSettingsPick,
    EnablePlugin,
    PluginSettings,
    FetchPlugin,
    KeepPlugin,
    AddAccount,
    RemoveAccount,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum When {
    Start,
    Due,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Editing {
    Title,
    Description,
    Url,
    RepeatAi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Compose {
    Description,
    Comment,
    Status,
    Edit,
}

pub enum Incoming {
    Paths(Vec<std::path::PathBuf>),
    Bytes(Vec<(String, Vec<u8>)>),
}

impl Incoming {
    pub fn read(self) -> Vec<(String, malakt_core::Result<Upload>)> {
        match self {
            Incoming::Paths(paths) => read_files(&paths),
            Incoming::Bytes(files) => files
                .into_iter()
                .map(|(name, bytes)| {
                    let upload = Upload::from_bytes(&name, bytes);
                    (name, upload)
                })
                .collect(),
        }
    }
}

impl Compose {
    pub fn rows(self) -> usize {
        match self {
            Compose::Description => 8,
            Compose::Comment => 5,
            Compose::Status => 4,
            Compose::Edit => 3,
        }
    }

    pub fn max_rows(self) -> usize {
        match self {
            Compose::Description => 30,
            Compose::Comment => 20,
            Compose::Status => 12,
            Compose::Edit => 20,
        }
    }

    pub fn widens(self) -> bool {
        matches!(
            self,
            Compose::Description | Compose::Comment | Compose::Edit
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MentionPick {
    Person(Person),
    Bot(malakt_core::bots::AiBot),
}

impl MentionPick {
    pub fn token_id(&self) -> String {
        match self {
            MentionPick::Person(p) => format!("person/{}", p.id),
            MentionPick::Bot(b) => format!("bot/{}", b.id),
        }
    }

    pub fn name(&self) -> &str {
        match self {
            MentionPick::Person(p) => &p.name,
            MentionPick::Bot(b) => &b.name,
        }
    }

    fn named(&self) -> mention::Named<'_> {
        match self {
            MentionPick::Person(p) => mention::Named::Person(&p.name),
            MentionPick::Bot(b) => mention::Named::Bot(&b.name),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum CommentMode {
    #[default]
    New,
    Reply(Id),
    Report,
}

#[derive(Debug, Clone, Default)]
struct TaskTyped {
    comment: String,
    subtask: String,
    mode: CommentMode,
    anchor: Option<Anchor>,
}

pub struct Detail {
    pub task: Todo,
    pub comments: Vec<Comment>,
    pub attachments: Vec<Attachment>,
    pub changes: Vec<Change>,
    pub subtasks: Vec<Todo>,
    pub parent: Option<Todo>,
    pub linked: Vec<Todo>,
    pub artifacts: Vec<malakt_core::artifact::Info>,
    pub repeat: Option<malakt_core::repeat::Repeat>,
    pub work: (usize, i64),
    pub synced: Option<String>,
    pub roles: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRow {
    pub index: usize,
    pub depth: usize,
    pub has_children: bool,
}

pub struct Inputs {
    pub quick_add: Entity<InputState>,
    pub search: Entity<InputState>,
    pub icon_search: Entity<InputState>,
    pub app_name: Entity<InputState>,
    pub workspace_name: Entity<InputState>,
    pub bot_name: Entity<InputState>,
    pub font_search: Entity<InputState>,
    pub customize_search: Entity<InputState>,
    pub language_search: Entity<InputState>,
    pub preset_name: Entity<InputState>,
    pub pane_preset_name: Entity<InputState>,
    pub artifact_title: Entity<InputState>,
    pub artifact_search: Entity<InputState>,
    pub artifact_body: Entity<gpui_kit::component::input::EditorState>,
    pub key_name: Entity<InputState>,
    pub profile_name: Entity<InputState>,
    pub key_limit: Entity<InputState>,
    pub name: Entity<InputState>,
    pub title: Entity<InputState>,
    pub url: Entity<InputState>,
    pub repeat_ai: Entity<TextareaState>,
    pub subtask: Entity<InputState>,
    pub pick_date: Entity<InputState>,
    pub pick_time: Entity<InputState>,
    pub estimate: Entity<InputState>,
    pub category: Entity<InputState>,
    pub description: Entity<TextareaState>,
    pub comment: Entity<TextareaState>,
    pub comment_edit: Entity<TextareaState>,
    pub status_comment: Entity<TextareaState>,
    pub ws_date: Entity<InputState>,
    pub def_days: Entity<InputState>,
    pub def_date: Entity<InputState>,
    pub def_time: Entity<InputState>,
    pub def_categories: Entity<InputState>,
    pub def_description: Entity<TextareaState>,
    pub ws_term_dir: Entity<InputState>,
    pub bulk_categories: Entity<InputState>,
}

#[derive(Clone, Copy, Default)]
pub struct PartFrame {
    pub wide: bool,
    pub table: bool,
    pub narrow: bool,
    pub menu_only: bool,
    pub panel_width: Option<Pixels>,
    pub preview_fits: bool,
    pub under_chat: Pixels,
}

pub struct MainView {
    pub db: Entity<Db>,
    pub focus: FocusHandle,
    pub nav: Nav,
    pub collapsed: HashSet<Id>,
    pub list_open: HashSet<Id>,
    pub naming_task: Option<Id>,
    pub person_naming: Option<Id>,
    pub key_naming: Option<Id>,
    pub issued_access_key: Option<malakt_core::access::IssuedKey>,
    pub pending_key_unlock: Option<Id>,
    pub pending_key_rotate: Option<Id>,
    pub key_limits_open: Option<Id>,
    pub key_hours_per_day: Option<Id>,
    pub mcp_http_error: Option<SharedString>,
    pub mcp_http_busy: bool,
    pub plugin_approving: Option<(String, String)>,
    pub plugin_net: crate::plugin_net::Adding,
    pub plugin_settings: Option<crate::plugin_views::SettingsEdit>,
    pub plugin_views: crate::plugin_views::Views,
    pub key_limit_editing: Option<(Id, LimitField)>,
    pub workspace_naming: Option<WorkspaceNaming>,
    pub bot_naming: Option<Id>,
    pub bots_folded: bool,
    pub bots: Vec<malakt_core::bots::AiBot>,
    pub main_bot: Option<Id>,
    pub icon_category: Option<crate::icons::Category>,
    pub workspaces: Vec<Workspace>,
    pub tree: Vec<TreeRow>,
    pub open_counts: HashMap<Id, u32>,
    pub repeating: HashSet<Id>,
    pub read_only_tasks: HashSet<Id>,
    pub synced_workspaces: HashMap<Id, String>,
    pub people: Vec<Person>,
    pub self_id: Option<Id>,
    pub time_standard: malakt_core::timing::Basis,
    pub categories: Vec<String>,
    pub tasks: malakt_core::Tasks,
    pub visible: Rc<Vec<usize>>,
    pub rows: Rc<Vec<ListRow>>,
    pub homes: Vec<Option<usize>>,
    listing: view::Listing,
    inner_texts: Option<malakt_core::search::InnerTexts>,
    pub row_sizes: [(Rc<Vec<Size<Pixels>>>, Pixels); 2],
    pub row_density: crate::theme::Rows,
    pub counts: view::Counts,
    pub due: Rc<Vec<Arc<Todo>>>,
    pub due_mine: bool,
    pub query: ListQuery,
    pub filters_open: bool,
    pub selected: HashSet<Id>,
    pub cursor: Option<Id>,
    pub select_anchor: Option<Id>,
    pub bulk_mode: ListMode,
    pub bulk_people: Vec<Id>,
    pub bulk_category_add: bool,
    pub quick: TaskDraft,
    quick_nav: Option<Nav>,
    pub quick_touched: bool,
    pub panel: Option<Id>,
    pub detail: Option<Detail>,
    pub editing: Option<Editing>,
    pub comment_mode: CommentMode,
    pub mention_active: usize,
    pub reveal_composer: Rc<Cell<bool>>,
    mention_closed: Option<SharedString>,
    pub pending_anchor: Option<Anchor>,
    pub expanded_threads: HashSet<Id>,
    pub comment_focus: Option<CommentFocus>,
    pub editing_comment: Option<Id>,
    pub(crate) opened: crate::edits::Opened,
    pub comment_text_heights: Rc<std::cell::RefCell<HashMap<Id, Pixels>>>,
    pub comment_edit_floor: Option<Pixels>,
    pub detail_scroll: ScrollHandle,
    pub description_view: Entity<TextViewState>,
    description_shown: String,
    description_rendered: malakt_core::markdown::Rendered,
    pub previewing: HashSet<Compose>,
    pub attaching: usize,
    pub compose_rows: HashMap<Compose, usize>,
    pub compose_seen: Rc<std::cell::RefCell<HashMap<Compose, Pixels>>>,
    pub compose_drag: Option<(Compose, Pixels, usize)>,
    pub wide_compose: Option<Compose>,
    pub compose_focus: Option<Compose>,
    md_cache: std::cell::RefCell<HashMap<String, SharedString>>,
    mention_cache: std::cell::RefCell<(Vec<String>, HashMap<String, String>)>,
    attachment_images: std::cell::RefCell<HashMap<Id, Arc<gpui_kit::Image>>>,
    pub modal: Modal,
    pub(crate) cell_menu: Option<crate::cell_menu::CellMenu>,
    pub(crate) cell_menu_shut: Option<(gpui_kit::ElementId, std::time::Instant)>,
    pub date_pick: Option<crate::date_pick::DatePick>,
    pub profile_menu: Option<crate::profile_menu::ProfileMenu>,
    pub date_opens: usize,
    pub stats_period: malakt_core::timing::Period,
    pr_error_seen: u64,
    pub stats_view: Option<crate::timing_view::StatsView>,
    pub estimate_pick: Option<crate::estimate_pick::EstimatePick>,
    pub estimate_opens: usize,
    pub date_grid: FocusHandle,
    pub month_scroll: ScrollHandle,
    pub bulk_due: Option<String>,
    pub ticket_person: Option<Id>,
    typed_for: Option<Id>,
    task_typed: HashMap<Id, TaskTyped>,
    pub outside_busy: bool,
    pub issued_ticket: Option<IssuedTicket>,
    pub notices: Vec<Notice>,
    notices_read_for: Option<Id>,
    pub unread_notices: u32,
    pub(crate) fresh_notices: std::collections::HashSet<String>,
    pub(crate) notice_pan: Option<(String, Point<Pixels>)>,
    pub(crate) notice_pan_idle: Option<Task<()>>,
    pub(crate) notice_press: Option<(String, std::time::Instant)>,
    pub(crate) opened_notice: Option<String>,
    pub defaults_draft: TaskDefaults,
    ws_settings_opened: WorkspaceForm,
    pub error: Option<SharedString>,
    pub faults: Vec<SharedString>,
    pub faults_open: bool,
    seat: String,
    seated: bool,
    board_cards: Vec<crate::faults::Card>,
    pub undo_over_artifacts: bool,
    fault_seen: Option<(usize, usize)>,
    unrecorded_faults: Vec<SharedString>,
    pub sidebar_open: bool,
    pub ai_open: bool,
    pub ai_log_open: bool,
    pub ai_pane: Option<Entity<AiPane>>,
    pub ai_session: Entity<Session>,
    pub ai_promo_waiting: bool,
    ai_promo_asked: bool,
    agents_sought: Option<Task<()>>,
    agents_known: bool,
    agents_started: bool,
    first_look_waiting: bool,
    pub(crate) update_note: Option<Option<crate::build_label::Build>>,
    pub(crate) tutorial_offered: bool,
    pub(crate) ai_promo_scroll: ScrollHandle,
    pub(crate) dialog_focus: bool,
    pub sidebar_hidden: bool,
    pub sidebar_turns: usize,
    pub sort_turns: usize,
    pub sidebar_width: f32,
    pub sidebar_resizing: bool,
    pub panel_width: f32,
    pub panel_resize: Option<(f32, f32)>,
    pub header_pressed: bool,
    pub bar_pressed: std::rc::Rc<std::cell::Cell<bool>>,
    pub columns: Vec<TableColumn>,
    pub list_width: f32,
    pub list_filters_open: bool,
    pub column_resize: Option<(Column, f32, f32)>,
    pub list_scroll: gpui_kit::base::VirtualListScrollHandle,
    pub due_scroll: UniformListScrollHandle,
    pub page_scroll: gpui_kit::ScrollHandle,
    pub column_menu: Option<ColumnMenu>,
    pub column_drag: Option<ColumnDrag>,
    pub window_place: Option<([f32; 4], bool)>,
    pub on_top: bool,
    pub layout: malakt_core::panes::Layout,
    pub primary: malakt_core::panes::PaneId,
    pub children: HashMap<malakt_core::panes::PaneId, Entity<MainView>>,
    pub embedded: bool,
    pub parent: Option<WeakEntity<MainView>>,
    pub bot_pane: Option<Entity<AiPane>>,
    pub hosted: Option<Entity<AiPane>>,
    pub chats_pane: Option<Entity<crate::chats_pane::ChatsPane>>,
    pub task_pane: bool,
    pub beside_browser: bool,
    pub pane_bounds: Option<Bounds<Pixels>>,
    pub pane_area: Bounds<Pixels>,
    pub bots_window: bool,
    pub tab_drag: Option<malakt_core::panes::PaneId>,
    pub tab_shown: Option<WeakEntity<MainView>>,
    pub tab_guest: Option<(
        SharedString,
        Point<Pixels>,
        Option<malakt_core::panes::PaneId>,
    )>,
    pub pane_pick: Option<(
        malakt_core::panes::PaneId,
        Entity<crate::pane_pick::PanePick>,
    )>,
    pub pane_prefix: bool,
    pub pane_resize: bool,
    pub(crate) pane_prefix_back: Option<(FocusHandle, FocusHandle)>,
    pub pane_keys: malakt_core::panes::Keys,
    pub settings_arrange: malakt_core::prefs::Arrange,
    pub pane_overlay: Option<crate::panes::PaneOverlay>,
    pub keys_help: Option<Entity<crate::keys_help::KeysHelp>>,
    pub pane_presets: Vec<(String, String)>,
    pub pane_preset_naming: Option<String>,
    pub artifacts: Vec<malakt_core::artifact::Info>,
    pub artifact_tasks: HashMap<Id, String>,
    pub artifact_edit: Option<crate::artifact_list::ArtifactEdit>,
    pub artifact_selected: Option<Id>,
    pub(crate) artifact_preview: Option<u64>,
    pub(crate) artifact_scroll: gpui_kit::ScrollHandle,
    pub border_drag: Option<crate::panes::BorderDrag>,
    pub task_drag: Option<TaskDrag>,
    pub task_drop: Option<TaskDrop>,
    pub dropped: bool,
    pub drops: Rc<crate::drops::Surface>,
    pub parts: crate::part::Parts<MainView>,
    pub ai_outside: Option<crate::ai::Outside>,
    pub frame: PartFrame,
    pub ws_drag: Option<crate::ws_drag::WsDrag>,
    pub ws_dropped: bool,
    pub ws_rows: Rc<crate::ws_drag::Rows>,
    pub ws_landed: Option<(Id, usize)>,
    pub assignee_picker: bool,
    pub sub_modal: Option<SubModal>,
    pub open_after_unlock: Option<Id>,
    pub appearance_section: CustomizeSection,
    pub appearance_pinned: bool,
    pub unfolded: std::collections::HashSet<CustomizeSection>,
    pub(crate) settings_laid: std::cell::RefCell<Option<Rc<crate::render::SettingsLaid>>>,
    pub(crate) settings_heights: std::cell::RefCell<Vec<Option<gpui_kit::Pixels>>>,
    pub(crate) settings_target: std::cell::Cell<Option<CustomizeSection>>,
    pub(crate) settings_nav_top: std::cell::Cell<Option<usize>>,
    pub(crate) appearance_drawn: Cell<u64>,
    pub preview_pick: Option<PreviewPick>,
    pub ai_settings: Entity<crate::ai_settings::AiSettings>,
    pub download_settings: Entity<crate::download_settings::DownloadSettings>,
    pub caldav_settings: Entity<crate::caldav_settings::CalDavSettings>,
    pub appearance_scroll: gpui_kit::ListState,
    pub own_presets: Vec<crate::theme::Preset>,
    pub preset_naming: Option<usize>,
    pub app_name_seen: String,
    pub fonts: Vec<String>,
    pub font_scroll: UniformListScrollHandle,
    pub font_drag: Option<FontDrag>,
    pub color_pickers: [Entity<ColorPickerState>; 3],
    pub clear_slider: Entity<SliderState>,
    pub blur_slider: Entity<SliderState>,
    pub motion: bool,
    pub viewport_width: Pixels,
    pub viewport_height: Pixels,
    pub(crate) detail_area: Pixels,
    pub modal_opened: Option<crate::motion::Shown>,
    pub dialog_refused: Option<crate::motion::Shown>,
    pub modal_closing: Option<(
        crate::motion::Shown,
        Modal,
        Option<crate::panes::PaneOverlay>,
    )>,
    pub sub_opened: Option<crate::motion::Shown>,
    pub sub_closing: Option<(crate::motion::Shown, SubModal)>,
    pub motion_frame: bool,
    pub motion_frame_asked: bool,
    pub sub_seen: Option<SubModal>,
    pub(crate) settings_list: Option<SettingKey>,
    pub(crate) list_opened: Option<crate::motion::Shown>,
    pub(crate) list_closing: Option<(crate::motion::Shown, SettingKey)>,
    pub(crate) list_seen: Option<SettingKey>,
    pub motion_now: std::time::Instant,
    pub panel_closing: Option<(std::time::Instant, Detail)>,
    pub modal_seen: Option<(Modal, Option<crate::panes::PaneOverlay>)>,
    pub dialog_t: std::cell::Cell<f32>,
    pub today: String,
    pub inputs: Inputs,
    pub forgotten: bool,
    _subscriptions: Vec<Subscription>,
}

impl MainView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::ai_tools::register(window.window_handle(), cx.weak_entity(), cx);
        Self::bare(window, cx)
    }

    fn bare(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let db = db::shared(cx);
        let drops = Rc::new(crate::drops::Surface::default());
        crate::drops::register(
            &drops,
            window.window_handle(),
            Some(cx.entity().downgrade()),
            cx,
        );
        let input = |window: &mut Window, cx: &mut Context<Self>, placeholder: &'static str| {
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
        };
        let area = |window: &mut Window,
                    cx: &mut Context<Self>,
                    placeholder: &'static str,
                    which: Compose| {
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(which.rows(), which.max_rows())
                    .placeholder(placeholder)
            })
        };
        let inputs = Inputs {
            quick_add: input(window, cx, mark!("タスクを追加…")),
            search: input(window, cx, mark!("キーワード")),
            icon_search: input(window, cx, mark!("アイコンを検索")),
            app_name: input(window, cx, crate::APP_NAME),
            workspace_name: input(window, cx, mark!("ワークスペース名")),
            bot_name: input(window, cx, mark!("bot の名前")),
            font_search: input(window, cx, mark!("フォントを検索")),
            customize_search: input(window, cx, mark!("設定を検索")),
            language_search: input(window, cx, mark!("検索")),
            preset_name: input(window, cx, mark!("テーマの名前")),
            pane_preset_name: input(window, cx, mark!("配置の名前")),
            artifact_title: input(window, cx, mark!("題名")),
            artifact_search: input(window, cx, mark!("題名・タスクで絞り込み")),
            artifact_body: cx.new(|cx| {
                gpui_kit::component::input::EditorState::new(window, cx)
                    .language("html")
                    .line_number(true)
            }),
            name: input(window, cx, mark!("名前")),
            key_name: input(window, cx, mark!("名前")),
            profile_name: input(window, cx, mark!("名前")),
            key_limit: input(window, cx, "12/31 18:00"),
            title: input(window, cx, mark!("タイトル")),
            url: input(window, cx, "https://"),
            repeat_ai: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .submit_on_enter(true)
                    .auto_grow(1, 8)
                    .placeholder(mark!("AI への指示"))
            }),
            subtask: input(window, cx, mark!("サブタスクを追加…")),
            pick_date: input(window, cx, mark!("11/30、明日、金曜")),
            pick_time: input(window, cx, mark!("18:30、18時")),
            estimate: input(window, cx, mark!("1日3時間、90分、1.5h")),
            category: input(window, cx, mark!("ラベルを追加して Enter")),
            description: area(window, cx, mark!("説明"), Compose::Description),
            comment: area(window, cx, mark!("コメントを追加"), Compose::Comment),
            comment_edit: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(Compose::Edit.rows(), Compose::Edit.max_rows())
            }),
            status_comment: area(window, cx, mark!("コメントを追加"), Compose::Status),
            ws_date: input(window, cx, "YYYY-MM-DD"),
            ws_term_dir: input(window, cx, "~/work/project"),
            def_days: input(window, cx, mark!("例: -7（7 日前）")),
            def_date: input(window, cx, "YYYY-MM-DD"),
            def_time: input(window, cx, mark!("HH:MM（空なら日付だけ）")),
            def_categories: input(window, cx, mark!("「、」で区切って入力")),
            def_description: cx
                .new(|cx| TextareaState::new(window, cx).placeholder(mark!("説明の雛形"))),
            bulk_categories: input(window, cx, mark!("「、」で区切って入力")),
        };

        let ai_session = ai::shared(cx);
        let ai_settings = cx.new(|cx| crate::ai_settings::AiSettings::new(window, cx));
        let download_settings =
            cx.new(|cx| crate::download_settings::DownloadSettings::new(window, cx));
        let caldav_settings = cx.new(|cx| crate::caldav_settings::CalDavSettings::new(window, cx));
        let bot_focus = crate::bot_focus::shared(cx);
        let mut subs = vec![
            cx.observe(&ai_settings, |this, _, cx| {
                if this.modal != Modal::None
                    || this.modal_closing.is_some()
                    || this.sub_modal.is_some()
                    || this.sub_closing.is_some()
                {
                    this.redraw_settings(cx);
                }
            }),
            cx.subscribe_in(
                &ai_settings,
                window,
                |this, _, _: &crate::ai_settings::SetUp, window, cx| {
                    if this.sub_modal.is_some() {
                        this.redraw_settings(cx);
                    } else if this.modal == Modal::Appearance {
                        this.show_appearance_section(CustomizeSection::AiModel, window, cx);
                    }
                },
            ),
            cx.observe(&download_settings, |_, _, cx| cx.notify()),
            cx.observe(&caldav_settings, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &caldav_settings,
                window,
                |this, _, event: &crate::caldav_settings::AddDialog, window, cx| {
                    match event {
                        crate::caldav_settings::AddDialog::Open => {
                            this.sub_modal = Some(SubModal::AddAccount);
                        }
                        crate::caldav_settings::AddDialog::Close => {
                            if this.sub_modal == Some(SubModal::AddAccount) {
                                this.sub_modal = None;
                                this.focus.focus(window, cx);
                            }
                        }
                        crate::caldav_settings::AddDialog::AskRemove => {
                            this.sub_modal = Some(SubModal::RemoveAccount);
                        }
                        crate::caldav_settings::AddDialog::Refused => this.shake_dialog(cx),
                        crate::caldav_settings::AddDialog::Imported => {
                            this.reload(cx);
                        }
                    }
                    cx.notify();
                },
            ),
            cx.observe(&db, |this, _, cx| {
                this.reload(cx);
                this.follow_tutorial(cx);
                this.check_ai_promo(cx);
            }),
            cx.observe(&bot_focus, |this, _, cx| {
                if !this.embedded {
                    cx.notify();
                }
            }),
            cx.observe(&ai_session, |this, session, cx| {
                this.check_ai_promo(cx);
                let outside = session.read(cx).outside(cx);
                if this.ai_outside.as_ref() != Some(&outside) {
                    this.ai_outside = Some(outside);
                    cx.notify();
                } else {
                    this.parts.keep();
                }
            }),
            cx.observe_self(|this, cx| {
                if std::mem::take(&mut this.motion_frame) {
                    this.parts.keep();
                    return;
                }
                this.parts.redraw();
                if this.hosted.is_some() {
                    return;
                }
                this.finish_naming_task(cx);
                this.show_first_look(cx);
                let place = this.ai_place();
                let workspace = match &this.nav {
                    Nav::Workspace(id) => Some(id.clone()),
                    _ => None,
                };
                let session = this.ai_session.read(cx);
                if session.place != place || session.workspace != workspace {
                    this.ai_session
                        .update(cx, |s, cx| s.set_place(place, workspace, cx));
                }
            }),
            cx.observe(&crate::update::shared(cx), |_, _, cx| cx.notify()),
            cx.observe(&crate::reminders::shared(cx), |_, _, cx| cx.notify()),
            cx.observe(&crate::mcp_http::shared(cx), |_, _, cx| cx.notify()),
            cx.observe(&crate::remote::shared(cx), |_, _, cx| cx.notify()),
            cx.subscribe(
                &crate::caldav::shared(cx),
                |this, _, failed: &crate::caldav::Failed, cx| {
                    this.error = Some(failed.0.clone());
                    cx.notify();
                },
            ),
            cx.observe(&crate::faults::shared(cx), |this, board, cx| {
                let now = board.read(cx).cards_of(&this.seat).to_vec();
                if this.board_cards != now {
                    this.board_cards = now;
                    cx.notify();
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if this.seated && window.is_window_active() {
                    this.tell_board(
                        crate::faults::Cmd::Use {
                            seat: this.seat.clone(),
                        },
                        cx,
                    );
                }
            }),
            cx.observe_in(&db, window, |this, _, window, cx| {
                this.deliver_notices(window, cx)
            }),
            cx.observe_in(&db, window, |this, _, window, cx| {
                this.sync_workspace_settings(window, cx);
                this.sync_date_texts(window, cx);
                this.sync_estimate_text(window, cx);
                this.sync_editing(window, cx);
                if this.modal == Modal::Appearance {
                    this.sync_color_pickers(window, cx);
                }
            }),
        ];
        macro_rules! on_enter {
            ($field:ident, $method:ident) => {
                subs.push(cx.subscribe_in(
                    &inputs.$field,
                    window,
                    |this, _, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::PressEnter { .. }) {
                            this.$method(window, cx);
                        }
                    },
                ));
            };
        }
        on_enter!(quick_add, submit_quick_add);
        on_enter!(name, save_person_name);
        on_enter!(key_name, save_access_key_name);
        on_enter!(key_limit, save_key_limit);
        subs.push(cx.subscribe_in(
            &inputs.key_limit,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur) && this.key_limit_editing.is_some() {
                    this.save_key_limit(window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &inputs.key_name,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur) && this.key_naming.is_some() {
                    this.save_access_key_name(window, cx);
                }
            },
        ));
        on_enter!(app_name, save_app_name);
        subs.push(cx.subscribe_in(
            &inputs.app_name,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur) {
                    this.save_app_name(window, cx);
                }
            },
        ));
        subs.push(
            cx.observe_global_in::<crate::app_look::AppLook>(window, |this, window, cx| {
                this.sync_app_name(false, window, cx);
                this.size_rows(cx);
                cx.notify();
            }),
        );
        on_enter!(preset_name, save_preset_name);
        on_enter!(pane_preset_name, save_pane_preset_name);
        on_enter!(artifact_title, save_artifact_from_title);
        subs.push(cx.subscribe_in(
            &inputs.preset_name,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur) && this.preset_naming.is_some() {
                    this.save_preset_name(window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &inputs.name,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur) && this.person_naming.is_some() {
                    this.save_person_name(window, cx);
                }
            },
        ));
        on_enter!(url, save_url);
        subs.push(cx.subscribe_in(
            &inputs.url,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur) && this.editing == Some(Editing::Url) {
                    this.save_url(window, cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &inputs.repeat_ai,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => this.save_repeat_ai(window, cx),
                InputEvent::Blur if this.editing == Some(Editing::RepeatAi) => {
                    this.save_repeat_ai(window, cx)
                }
                _ => {}
            },
        ));
        on_enter!(title, save_title);
        subs.push(cx.subscribe_in(
            &inputs.title,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur) && this.editing == Some(Editing::Title) {
                    this.save_title(window, cx);
                }
            },
        ));
        on_enter!(workspace_name, save_workspace_name);
        subs.push(cx.subscribe_in(
            &inputs.workspace_name,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur) && this.workspace_naming.is_some() {
                    this.save_workspace_name(window, cx);
                }
            },
        ));
        on_enter!(bot_name, save_bot_name);
        subs.push(cx.subscribe_in(
            &inputs.bot_name,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Blur) && this.bot_naming.is_some() {
                    this.save_bot_name(window, cx);
                }
            },
        ));
        on_enter!(subtask, submit_subtask);
        subs.push(Self::subscribe_profile_name(
            &inputs.profile_name,
            window,
            cx,
        ));
        subs.extend(Self::subscribe_date_pick(
            [(&inputs.pick_date, false), (&inputs.pick_time, true)],
            window,
            cx,
        ));
        subs.push(Self::subscribe_estimate_pick(&inputs.estimate, window, cx));
        on_enter!(category, submit_category);
        subs.push(cx.subscribe_in(
            &inputs.font_search,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.font_scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &inputs.customize_search,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.appearance_scroll
                        .scroll_to(gpui_kit::ListOffset::default());
                    this.redraw_settings(cx);
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &inputs.artifact_search,
            window,
            |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &inputs.language_search,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.redraw_settings(cx);
                }
            },
        ));
        let slider = |max: u8, cx: &mut Context<Self>| {
            cx.new(|_| SliderState::new().min(0.).max(f32::from(max)).step(1.))
        };
        let clear_slider = slider(crate::theme::MAX_CLEAR, cx);
        let blur_slider = slider(100, cx);
        subs.push(cx.subscribe_in(
            &clear_slider,
            window,
            |this, _, event: &SliderEvent, _, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                if let Err(error) = crate::theme::set_clear(value.end() as u8, cx) {
                    this.error = Some(say!("透明度を保存できませんでした。{error}", error).into());
                }
                cx.notify();
            },
        ));
        subs.push(cx.subscribe_in(
            &blur_slider,
            window,
            |this, _, event: &SliderEvent, _, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                if let Err(error) = crate::theme::set_blur(value.end() as u8, cx) {
                    this.error = Some(error.into());
                }
                cx.notify();
            },
        ));
        let color_pickers = crate::theme::Slot::ALL.map(|slot| {
            let picker = cx.new(|cx| ColorPickerState::new(window, cx));
            subs.push(cx.subscribe_in(
                &picker,
                window,
                move |this, _, event: &ColorPickerEvent, window, cx| {
                    let ColorPickerEvent::Change(color) = event;
                    this.set_color(slot, color.map(crate::theme::color_of), window, cx);
                },
            ));
            picker
        });
        subs.push(cx.subscribe_in(
            &inputs.icon_search,
            window,
            |_, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &inputs.search,
            window,
            |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query.q = input.read(cx).value().to_string();
                    this.load_inner_texts(cx);
                    this.refilter();
                    cx.notify();
                }
            },
        ));
        macro_rules! on_secondary_enter {
            ($field:ident, $method:ident) => {
                subs.push(cx.subscribe_in(
                    &inputs.$field,
                    window,
                    |this, _, event: &InputEvent, window, cx| {
                        if matches!(
                            event,
                            InputEvent::PressEnter {
                                secondary: true,
                                ..
                            }
                        ) {
                            this.$method(window, cx);
                        }
                    },
                ));
            };
        }
        on_secondary_enter!(description, save_description);
        on_secondary_enter!(comment, submit_comment);
        on_secondary_enter!(comment_edit, save_comment_edit);
        subs.push(cx.subscribe_in(
            &inputs.comment_edit,
            window,
            |this, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) && this.comment_edit_floor.is_some() {
                    let value = input.read(cx).value();
                    let unchanged = this.editing_comment.as_ref().is_some_and(|id| {
                        this.detail.as_ref().is_some_and(|d| {
                            d.comments
                                .iter()
                                .any(|c| &c.id == id && c.body == value.as_ref())
                        })
                    });
                    if !unchanged {
                        this.comment_edit_floor = None;
                        cx.notify();
                    }
                }
            },
        ));
        subs.push(cx.observe(&inputs.comment_edit, |this, _, cx| {
            if this.editing_comment.is_some() {
                cx.notify();
            }
        }));
        subs.push(cx.subscribe_in(
            &inputs.comment,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.mention_active = 0;
                    cx.notify();
                }
            },
        ));
        for input in [&inputs.comment, &inputs.comment_edit] {
            subs.push(cx.observe(input, |this, input, cx| this.show_mentions_in(&input, cx)));
        }
        on_secondary_enter!(status_comment, submit_status);
        for input in [&inputs.description, &inputs.comment, &inputs.status_comment] {
            subs.push(
                cx.subscribe_in(input, window, |_, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                        cx.notify();
                    }
                }),
            );
        }

        let mut this = Self {
            db,
            focus: cx.focus_handle(),
            nav: Nav::Home,
            collapsed: HashSet::new(),
            list_open: HashSet::new(),
            icon_category: None,
            workspace_naming: None,
            bot_naming: None,
            bots_folded: false,
            bots: Vec::new(),
            main_bot: None,
            person_naming: None,
            key_naming: None,
            issued_access_key: None,
            key_limits_open: None,
            key_hours_per_day: None,
            pending_key_unlock: None,
            pending_key_rotate: None,
            mcp_http_error: None,
            mcp_http_busy: false,
            plugin_approving: None,
            plugin_net: Default::default(),
            plugin_settings: None,
            plugin_views: Default::default(),
            key_limit_editing: None,
            naming_task: None,
            workspaces: Vec::new(),
            tree: Vec::new(),
            open_counts: HashMap::new(),
            repeating: HashSet::new(),
            read_only_tasks: HashSet::new(),
            synced_workspaces: HashMap::new(),
            people: Vec::new(),
            self_id: None,
            time_standard: Default::default(),
            categories: Vec::new(),
            tasks: Arc::new(Vec::new()),
            visible: Rc::new(Vec::new()),
            rows: Rc::new(Vec::new()),
            homes: Vec::new(),
            row_sizes: Default::default(),
            listing: Default::default(),
            inner_texts: None,
            row_density: Default::default(),
            counts: view::Counts::default(),
            due: Rc::new(Vec::new()),
            due_mine: false,
            query: ListQuery::default(),
            filters_open: false,
            cursor: None,
            selected: HashSet::new(),
            select_anchor: None,
            bulk_mode: ListMode::Add,
            bulk_people: Vec::new(),
            bulk_category_add: true,
            quick: TaskDraft::default(),
            quick_nav: None,
            quick_touched: false,
            panel: None,
            detail: None,
            editing: None,
            comment_mode: CommentMode::New,
            mention_active: 0,
            reveal_composer: Default::default(),
            mention_closed: None,
            pending_anchor: None,
            expanded_threads: HashSet::new(),
            comment_focus: None,
            editing_comment: None,
            opened: Default::default(),
            comment_text_heights: Rc::default(),
            comment_edit_floor: None,
            detail_scroll: ScrollHandle::new(),
            description_view: cx.new(|cx| {
                TextViewState::markdown("", cx)
                    .selectable(true)
                    .selection_format(gpui_kit::component::text::SelectionFormat::Source)
            }),
            description_shown: String::new(),
            description_rendered: Default::default(),
            previewing: HashSet::new(),
            attaching: 0,
            compose_rows: HashMap::new(),
            compose_seen: Rc::default(),
            compose_drag: None,
            wide_compose: None,
            compose_focus: None,
            md_cache: Default::default(),
            mention_cache: Default::default(),
            attachment_images: Default::default(),
            forgotten: false,
            modal: Modal::None,
            cell_menu: None,
            cell_menu_shut: None,
            date_pick: None,
            profile_menu: None,
            date_opens: 0,
            estimate_pick: None,
            estimate_opens: 0,
            stats_period: Default::default(),
            pr_error_seen: 0,
            stats_view: None,
            date_grid: cx.focus_handle(),
            month_scroll: ScrollHandle::new(),
            bulk_due: None,
            ticket_person: None,
            typed_for: None,
            task_typed: HashMap::new(),
            outside_busy: false,
            issued_ticket: None,
            notices: Vec::new(),
            notices_read_for: None,
            unread_notices: 0,
            fresh_notices: Default::default(),
            notice_pan: None,
            notice_pan_idle: None,
            notice_press: None,
            opened_notice: None,
            defaults_draft: TaskDefaults::default(),
            ws_settings_opened: WorkspaceForm::default(),
            error: crate::update::take_failure(cx)
                .or_else(|| crate::theme::take_failure(cx).map(Into::into)),
            faults: Vec::new(),
            faults_open: false,
            seat: malakt_core::model::new_id(),
            seated: false,
            board_cards: Vec::new(),
            undo_over_artifacts: false,
            fault_seen: None,
            unrecorded_faults: Vec::new(),
            sidebar_open: false,
            ai_open: false,
            ai_log_open: false,
            ai_pane: None,
            ai_session,
            ai_promo_waiting: false,
            ai_promo_asked: false,
            agents_sought: None,
            agents_known: false,
            agents_started: false,
            first_look_waiting: false,
            update_note: None,
            tutorial_offered: false,
            ai_promo_scroll: ScrollHandle::new(),
            dialog_focus: false,
            sidebar_hidden: false,
            sidebar_turns: 0,
            sort_turns: 0,
            sidebar_width: SIDEBAR_WIDTH,
            sidebar_resizing: false,
            panel_width: PANEL_WIDTH,
            panel_resize: None,
            header_pressed: false,
            bar_pressed: std::rc::Rc::default(),
            assignee_picker: false,
            columns: Column::ALL.map(TableColumn::new).to_vec(),
            list_width: f32::INFINITY,
            list_filters_open: false,
            column_resize: None,
            column_menu: None,
            list_scroll: gpui_kit::base::VirtualListScrollHandle::new(),
            due_scroll: UniformListScrollHandle::new(),
            page_scroll: gpui_kit::ScrollHandle::new(),
            column_drag: None,
            task_drag: None,
            task_drop: None,
            dropped: false,
            drops,
            ws_drag: None,
            ws_dropped: false,
            ws_rows: Default::default(),
            ws_landed: None,
            layout: Default::default(),
            primary: 0,
            children: HashMap::new(),
            embedded: false,
            parent: None,
            bot_pane: None,
            hosted: None,
            chats_pane: None,
            task_pane: false,
            beside_browser: false,
            pane_bounds: None,
            pane_area: Bounds::default(),
            bots_window: false,
            pane_pick: None,
            tab_drag: None,
            tab_shown: None,
            tab_guest: None,
            pane_prefix: false,
            pane_resize: false,
            pane_prefix_back: None,
            pane_keys: Default::default(),
            settings_arrange: Default::default(),
            pane_overlay: None,
            keys_help: None,
            sub_modal: None,
            open_after_unlock: None,
            appearance_section: CustomizeSection::ALL[0],
            appearance_pinned: false,
            unfolded: Default::default(),
            settings_laid: Default::default(),
            settings_heights: std::cell::RefCell::new(vec![None; CustomizeSection::ALL.len()]),
            settings_target: Default::default(),
            settings_nav_top: Default::default(),
            appearance_drawn: Default::default(),
            preview_pick: None,
            ai_settings,
            download_settings,
            caldav_settings,
            appearance_scroll: crate::render::settings_list_state(cx),
            own_presets: Vec::new(),
            preset_naming: None,
            app_name_seen: String::new(),
            fonts: Vec::new(),
            font_scroll: UniformListScrollHandle::new(),
            font_drag: None,
            color_pickers,
            clear_slider,
            blur_slider,
            pane_presets: Vec::new(),
            pane_preset_naming: None,
            artifacts: Vec::new(),
            artifact_tasks: HashMap::new(),
            artifact_edit: None,
            artifact_selected: None,
            artifact_preview: None,
            artifact_scroll: Default::default(),
            border_drag: None,
            window_place: None,
            on_top: false,
            motion: true,
            viewport_width: Pixels::MAX,
            viewport_height: Pixels::MAX,
            detail_area: Pixels::MAX,
            modal_opened: None,
            dialog_refused: None,
            modal_closing: None,
            sub_opened: None,
            motion_frame: false,
            motion_frame_asked: false,
            panel_closing: None,
            sub_closing: None,
            sub_seen: None,
            settings_list: None,
            list_opened: None,
            list_closing: None,
            list_seen: None,
            motion_now: std::time::Instant::now(),
            parts: Default::default(),
            ai_outside: None,
            frame: PartFrame::default(),
            modal_seen: None,
            dialog_t: std::cell::Cell::new(1.),
            today: view::today(),
            inputs,
            _subscriptions: subs,
        };
        this.sync_app_name(true, window, cx);
        Self::start_timing_clock(cx);
        this._subscriptions
            .push(cx.on_focus_lost(window, |this, window, cx| {
                if this.embedded {
                    return;
                }
                let chat = this
                    .hosted
                    .as_ref()
                    .filter(|_| !this.frame_open() && this.unlocked(cx))
                    .map(|pane| pane.read(cx))
                    .filter(|pane| !pane.is_term())
                    .and_then(|pane| pane.shown_focus(cx));
                match chat {
                    Some(focus) => window.focus(&focus, cx),
                    None => this.focus.focus(window, cx),
                }
            }));
        this.load_sidebar_width(cx);
        this.load_panel_width(cx);
        this.load_columns(cx);
        this.load_pane_keys(cx);
        this.load_settings_arrange(cx);
        this.load_pane_presets(cx);
        this.reload(cx);
        cx.observe_window_appearance(window, |_, window, cx| {
            crate::theme::system_changed(window, cx)
        })
        .detach();
        cx.defer_in(window, |_, window, cx| {
            crate::theme::system_changed(window, cx)
        });
        cx.defer_in(window, |this, window, cx| this.deliver_notices(window, cx));
        if let Some((chat_window, shell_window)) =
            this.ai_session.update(cx, |s, cx| s.take_restore(cx))
        {
            if this.ai_session.read(cx).open {
                this.ai_open = true;
                let main = cx.weak_entity();
                this.ai_pane =
                    Some(cx.new(|cx| AiPane::new(PaneMode::Docked, Some(main), window, cx)));
            }
            let session = this.ai_session.clone();
            cx.defer(move |cx| {
                for (wanted, mode) in [
                    (chat_window, PaneMode::ChatWindow),
                    (shell_window, PaneMode::ShellWindow),
                ] {
                    if !wanted {
                        continue;
                    }
                    let opened = crate::open_ai_window_anywhere(mode, cx);
                    session.update(cx, |s, cx| match (opened, mode) {
                        (Ok(None), _) => {}
                        (Ok(Some(handle)), PaneMode::ChatWindow) => {
                            s.set_chat_window(Some(handle), cx)
                        }
                        (Ok(Some(handle)), _) => s.put_shell(ShellPlace::Window(handle), None, cx),
                        (Err(e), _) => s.set_error(
                            Some(say!("ウィンドウを開けませんでした: {e}", e).into()),
                            cx,
                        ),
                    });
                }
            });
        }
        this
    }

    pub fn hosting(pane: Entity<AiPane>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut view = Self::bare(window, cx);
        let label = std::rc::Rc::new(std::cell::RefCell::new(pane.read(cx).window_label(cx)));
        let seen = label.clone();
        view._subscriptions
            .push(cx.observe(&pane, move |_, pane, cx| {
                let now = pane.read(cx).window_label(cx);
                if *seen.borrow() != now {
                    *seen.borrow_mut() = now;
                    cx.notify();
                }
            }));
        let watched = pane.downgrade();
        view._subscriptions
            .push(cx.observe(&crate::term::shared(cx), move |_, _, cx| {
                let Some(pane) = watched.upgrade() else {
                    return;
                };
                let now = pane.read(cx).window_label(cx);
                if *label.borrow() != now {
                    *label.borrow_mut() = now;
                    cx.notify();
                }
            }));
        view.hosted = Some(pane);
        view
    }

    pub fn unlocked(&self, cx: &App) -> bool {
        self.db.read(cx).unlocked
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if !self.unlocked(cx) {
            self.forget_while_locked(cx);
            return;
        }
        self.forgotten = false;
        self.today = view::today();
        self.load_pane_keys(cx);
        self.load_settings_arrange(cx);
        if !self.quick_touched || self.quick_nav.as_ref() != Some(&self.nav) {
            self.reset_quick(cx);
        }
        let result = self.load(cx);
        if let Err(error) = result {
            self.error = Some(error.to_string().into());
        }
        self.read_shown_task_notices(cx);
        if let Some(error) = self.db.read(cx).repeat_error.clone() {
            self.error = Some(error.into());
        }
        if let Some((n, error)) = self.db.read(cx).pr_error.clone() {
            if n > self.pr_error_seen {
                self.pr_error_seen = n;
                self.error = Some(error.into());
            }
        }
        let description = self
            .detail
            .as_ref()
            .map_or("", |d| d.task.description.as_str());
        if self.description_shown != description {
            self.description_shown = description.to_owned();
            self.description_rendered = malakt_core::markdown::with_line_breaks(description);
            let text = self.description_rendered.text.clone();
            self.description_view
                .update(cx, |view, cx| view.set_text(&text, cx));
        }
        if self.artifacts_shown() {
            self.load_artifacts(cx);
        }
        self.plugin_views.gen += 1;
        self.refilter();
        cx.notify();
    }

    pub fn forget_while_locked(&mut self, cx: &mut Context<Self>) {
        if self.forgotten {
            return;
        }
        self.forgotten = true;
        self.faults_open = false;
        self.workspaces = Vec::new();
        self.bots = Vec::new();
        self.tree = Vec::new();
        self.open_counts = HashMap::new();
        self.repeating = HashSet::new();
        self.read_only_tasks = HashSet::new();
        self.synced_workspaces = HashMap::new();
        self.people = Vec::new();
        self.categories = Vec::new();
        self.notices = Vec::new();
        self.unread_notices = 0;
        self.tasks = Default::default();
        self.visible = Rc::default();
        self.rows = Rc::default();
        self.homes = Vec::new();
        self.listing = Default::default();
        self.inner_texts = None;
        self.counts = Default::default();
        self.due = Rc::default();
        self.detail = None;
        self.panel_closing = None;
        self.artifacts = Vec::new();
        self.artifact_tasks = HashMap::new();
        self.stats_view = None;
        self.description_shown = String::new();
        self.description_rendered = Default::default();
        self.description_view
            .update(cx, |view, cx| view.set_text("", cx));
        self.md_cache.take();
        self.mention_cache.take();
        self.attachment_images.take();
        self.comment_text_heights.take();
        crate::image_view::close_everywhere(cx);
        cx.notify();
    }

    fn load(&mut self, cx: &App) -> malakt_core::Result<()> {
        let store = &self.db.read(cx).store;
        self.workspaces = store.workspaces()?;
        self.bots = store.ai_bots()?;
        self.main_bot = Some(store.main_ai_bot()?.id);
        if let Nav::Workspace(id) = &self.nav {
            if !self.workspaces.iter().any(|w| &w.id == id) {
                self.nav = Nav::Home;
            }
        }
        self.tree = build_tree(&self.workspaces, &self.collapsed);
        self.open_counts = store.listed_open_counts()?;
        self.repeating = store.repeating_task_ids()?;
        self.read_only_tasks = store.read_only_task_ids()?;
        self.synced_workspaces = store.sync_labels_of_workspaces()?;
        self.people = store.people()?;
        if let view::AssigneeFilter::Person(id) = &self.query.assignee {
            if !self.people.iter().any(|p| &p.id == id) {
                self.query.assignee = view::AssigneeFilter::All;
            }
        }
        self.query.forget_missing(&self.workspaces);
        self.self_id = self.people.iter().find(|p| p.is_self).map(|p| p.id.clone());
        self.time_standard = store.time_basis_standard()?;
        self.categories = match &self.nav {
            Nav::Home | Nav::All => store.listed_categories(Scope::All)?,
            Nav::Unfiled => store.listed_categories(Scope::Unfiled)?,
            Nav::Workspace(id) => store.listed_categories(id.as_str())?,
        };
        self.notices = store.notices(NOTICES_SHOWN)?;
        self.unread_notices = store.unread_notice_count()?;
        self.tasks = match &self.nav {
            Nav::Home => Arc::new(Vec::new()),
            Nav::All => store.listed_tasks(Scope::All)?,
            Nav::Unfiled => store.listed_tasks(Scope::Unfiled)?,
            Nav::Workspace(id) => store.listed_tasks(id.as_str())?,
        };
        self.inner_texts = store.searched_texts(&self.query)?;
        let until = view::add_days(&self.today, view::HOME_DUE_DAYS);
        let mine = if self.due_mine {
            self.self_id.as_deref()
        } else {
            None
        };
        self.due = Rc::new(store.listed_due(&until, mine)?);
        let detail = match &self.panel {
            Some(id) => match store.task(id) {
                Ok(task) => Some(Detail {
                    linked: {
                        let comments = store.comments(id)?;
                        let mut ids: Vec<&str> = Vec::new();
                        for c in &comments {
                            for linked in malakt_core::tasklink::find(&c.body) {
                                if !ids.contains(&linked) {
                                    ids.push(linked);
                                }
                            }
                        }
                        ids.into_iter()
                            .filter_map(|linked| store.task(linked).ok())
                            .collect()
                    },
                    comments: store.comments(id)?,
                    artifacts: store.task_artifacts(id)?,
                    attachments: store.attachments(id)?,
                    changes: store.changes(id)?,
                    subtasks: store.subtasks(id)?,
                    repeat: store.repeat(id)?,
                    work: store.work_total(id)?,
                    synced: store.sync_label_of_task(id)?,
                    roles: store.synced_with(&task)?.is_none(),
                    parent: task.parent_id.as_deref().and_then(|p| store.task(p).ok()),
                    task,
                }),
                Err(_) => None,
            },
            None => None,
        };
        self.set_detail(detail, cx);
        if self.detail.is_none() {
            self.panel = None;
            self.editing = None;
        }
        self.refresh_stats(cx);
        Ok(())
    }

    pub fn timing(&self) -> view::Timing<'_> {
        view::Timing {
            workspaces: &self.workspaces,
            standard: self.time_standard,
            now: malakt_core::now_ms(),
        }
    }

    pub fn task_basis(&self, task: &malakt_core::Task) -> malakt_core::timing::Basis {
        malakt_core::timing::basis_of(task, &self.workspaces, self.time_standard)
    }

    pub fn task_span(&self, task: &malakt_core::Task) -> Option<malakt_core::timing::Span> {
        self.timing().span(task, self.self_id.as_deref())
    }

    pub fn load_inner_texts(&mut self, cx: &App) {
        if self.inner_texts.is_some() && self.query.searching() {
            return;
        }
        match self.db.read(cx).store.searched_texts(&self.query) {
            Ok(texts) => self.inner_texts = texts,
            Err(error) => self.error = Some(error.to_string().into()),
        }
    }

    pub fn refilter(&mut self) {
        let (counts, outline) = self.listing.read(&view::Source {
            tasks: &self.tasks,
            inner_texts: self.inner_texts.as_ref(),
            people: &self.people,
            self_id: self.self_id.as_deref(),
            timing: view::Timing {
                workspaces: &self.workspaces,
                standard: self.time_standard,
                now: malakt_core::now_ms(),
            },
            query: &self.query.in_place(self.nav == Nav::All),
            root: match &self.nav {
                Nav::Workspace(id) => Some(id),
                _ => None,
            },
            open: &self.list_open,
        });
        self.counts = counts;
        self.visible = Rc::new(outline.visible);
        self.homes = outline.homes;
        if *self.rows != outline.rows {
            self.rows = Rc::new(outline.rows);
            let density = self.row_density;
            self.row_sizes =
                [true, false].map(|table| crate::render::row_sizes(&self.rows, table, density));
        }
        if let Some(cursor) = &self.cursor {
            if self.workspaces.iter().any(|w| &w.id == cursor) && self.cursor_folder().is_none() {
                self.cursor = None;
            }
        }
        if self.selected.is_empty() {
            return;
        }
        let shown: HashSet<&str> = self
            .visible
            .iter()
            .map(|&i| self.tasks[i].id.as_str())
            .collect();
        self.selected.retain(|id| shown.contains(id.as_str()));
    }

    pub fn write<R>(
        &mut self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Store) -> malakt_core::Result<R>,
    ) -> Option<R> {
        let result = self.db.update(cx, |db, cx| {
            let result = db.store.undo_mark().and_then(|()| f(&mut db.store));
            let marked = db.store.undo_mark();
            cx.notify();
            result.and_then(|value| marked.map(|()| value))
        });
        crate::pr_times::nudge(cx);
        match result {
            Ok(value) => {
                self.error = None;
                Some(value)
            }
            Err(error) => {
                self.error = Some(error.to_string().into());
                cx.notify();
                None
            }
        }
    }

    pub fn act(&mut self, act: Act, cx: &mut Context<Self>) -> Option<Done> {
        self.write(cx, |s| act.run(s))
    }

    pub(crate) fn act_on_open(
        &mut self,
        cx: &mut Context<Self>,
        act: impl FnOnce(Id) -> Act,
    ) -> bool {
        let Some(id) = self.detail.as_ref().map(|d| d.task.id.clone()) else {
            return false;
        };
        self.act(act(id), cx).is_some()
    }

    pub fn set_workspace_icon(
        &mut self,
        id: &str,
        icon: Option<&str>,
        color: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let act = Act::WorkspaceIcon {
            id: id.to_owned(),
            icon: icon.map(str::to_owned),
            color: color.map(str::to_owned),
        };
        self.act(act, cx);
    }

    pub fn add_icon_image(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(say!("アイコンにする").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.first() else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.add_icon_file(&id, path, cx));
        })
        .detach();
    }

    pub fn add_icon_file(&mut self, id: &str, path: &std::path::Path, cx: &mut Context<Self>) {
        let png = match crate::icons::shrink_file(path) {
            Ok(png) => png,
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
                return;
            }
        };
        let color = self
            .workspaces
            .iter()
            .find(|w| w.id == id)
            .and_then(|w| w.color.clone());
        self.write(cx, |s| {
            let icon = s.add_custom_icon(&png)?;
            Act::WorkspaceIcon {
                id: id.to_owned(),
                icon: Some(icon),
                color,
            }
            .run(s)
        });
    }

    pub fn go(&mut self, nav: Nav, cx: &mut Context<Self>) {
        if self.modal == Modal::Artifacts {
            self.modal = Modal::None;
            cx.notify();
        }
        if let Some(child) = self.focused_child() {
            self.sidebar_open = false;
            child.update(cx, |c, cx| {
                c.drop_bot_pane(cx);
                c.chats_pane = None;
                c.task_pane = false;
                c.go_here(nav, cx)
            });
            cx.notify();
            return;
        }
        self.drop_bot_pane(cx);
        self.chats_pane = None;
        self.task_pane = false;
        self.go_here(nav, cx);
    }

    pub fn go_here(&mut self, nav: Nav, cx: &mut Context<Self>) {
        self.sidebar_open = false;
        let moved = self.nav != nav;
        if moved {
            self.leave_task_edits(cx);
            self.nav = nav;
            self.selected.clear();
            self.cursor = None;
            self.panel = None;
        }
        self.reload(cx);
        if moved
            && self
                .query
                .category
                .as_ref()
                .is_some_and(|c| !self.categories.contains(c))
        {
            self.query.category = None;
            self.refilter();
            cx.notify();
        }
    }

    pub fn toggle_list_folder(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.list_open.remove(id) {
            self.list_open.insert(id.to_owned());
        }
        self.refilter();
        cx.notify();
    }

    pub fn cursor_folder(&self) -> Option<(usize, &Workspace)> {
        let cursor = self.cursor.as_ref()?;
        self.rows
            .iter()
            .enumerate()
            .find_map(|(at, row)| match *row {
                ListRow::Folder { workspace, .. } if &self.workspaces[workspace].id == cursor => {
                    Some((at, &self.workspaces[workspace]))
                }
                _ => None,
            })
    }

    pub fn toggle_collapsed(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.collapsed.remove(id) {
            self.collapsed.insert(id.to_owned());
        }
        self.tree = build_tree(&self.workspaces, &self.collapsed);
        cx.notify();
    }

    pub fn current_workspace(&self) -> Option<&str> {
        match &self.nav {
            Nav::Workspace(id) => Some(id),
            _ => None,
        }
    }

    pub fn workspace_name(&self, id: Option<&str>) -> SharedString {
        match id.and_then(|id| self.workspaces.iter().find(|w| w.id == id)) {
            Some(w) => w.name.clone().into(),
            None => say!("未所属").into(),
        }
    }

    pub fn root_of<'a>(&'a self, id: &'a str) -> &'a str {
        crate::ws_drag::root(&self.workspaces, id)
    }

    pub fn person_is_in(&self, person: &Person, workspace: Option<&str>) -> bool {
        if person.is_global() {
            return true;
        }
        let Some(root) = workspace.map(|w| self.root_of(w)) else {
            return false;
        };
        person.workspace_ids.iter().any(|w| self.root_of(w) == root)
    }

    pub fn people_in(&self, workspace: Option<&str>) -> Vec<&Person> {
        self.people
            .iter()
            .filter(|p| self.person_is_in(p, workspace))
            .collect()
    }

    pub fn people_here(&self) -> Vec<&Person> {
        match self.current_workspace() {
            Some(w) => self.people_in(Some(w)),
            None => self.people.iter().collect(),
        }
    }

    pub fn person_name(&self, id: &str) -> &str {
        view::person_name(&self.people, id)
    }

    pub fn assignee_label(&self, ids: &[Id]) -> SharedString {
        if ids.is_empty() {
            return "—".into();
        }
        ids.iter()
            .map(|id| self.person_name(id))
            .collect::<Vec<_>>()
            .join(say!("、"))
            .into()
    }

    fn take(input: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) -> String {
        let value = input.read(cx).value().to_string();
        input.update(cx, |state, cx| state.set_value("", window, cx));
        value
    }

    fn take_area(
        input: &Entity<TextareaState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> String {
        let value = input.read(cx).value().to_string();
        input.update(cx, |state, cx| state.set_value("", window, cx));
        value
    }

    pub fn touch_quick(&mut self, cx: &mut Context<Self>) {
        self.quick_touched = true;
        let act = Act::Quick {
            scope: self.add_scope(),
            quick: Quick::of(&self.quick),
        };
        let saved = self.db.update(cx, |db, _| act.run(&mut db.store));
        if let Err(error) = saved {
            self.error = Some(error.to_string().into());
        }
        cx.notify();
    }

    pub fn reset_quick(&mut self, cx: &mut Context<Self>) {
        let workspace = self.add_target(cx);
        self.quick = self
            .db
            .read(cx)
            .store
            .quick_draft(workspace.as_deref())
            .unwrap_or_default();
        self.quick_nav = Some(self.nav.clone());
        self.quick_touched = false;
    }

    pub(crate) fn add_scope(&self) -> String {
        match &self.nav {
            Nav::Workspace(id) => id.clone(),
            Nav::Unfiled => act::UNFILED.into(),
            Nav::Home | Nav::All => act::ALL.into(),
        }
    }

    pub fn submit_quick_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.inputs.quick_add.read(cx).value().to_string();
        if title.trim().is_empty() {
            return;
        }
        let act = Act::AddTask {
            scope: self.add_scope(),
            title,
            quick: Some(Quick::of(&self.quick)),
        };
        if let Some(done) = self.act(act, cx) {
            Self::take(&self.inputs.quick_add.clone(), window, cx);
            self.reset_quick(cx);
            self.query.tab = done.tab.unwrap_or_default();
            self.refilter();
            cx.notify();
        }
    }

    pub fn open_panel(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_picked_texts(window, cx);
        self.leave_task_edits(cx);
        if self.panel.as_deref() != Some(id) {
            self.leave_task_inputs(window, cx);
            let typed = self.swap_task_typed(id, window, cx);
            self.leave_report(window, cx);
            self.comment_mode = typed.mode;
            self.pending_anchor = typed.anchor;
            self.expanded_threads.clear();
            self.comment_focus = None;
            self.detail_scroll.set_offset(Point::default());
        }
        self.panel = Some(id.to_owned());
        self.cursor = Some(id.to_owned());
        self.assignee_picker = false;
        self.date_pick = None;
        self.estimate_pick = None;
        self.reload(cx);
    }

    fn swap_task_typed(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TaskTyped {
        if self.typed_for.as_deref() == Some(id) {
            return TaskTyped::default();
        }
        let next = self.task_typed.remove(id).unwrap_or_default();
        let last = TaskTyped {
            comment: Self::take_area(&self.inputs.comment.clone(), window, cx),
            subtask: Self::take(&self.inputs.subtask.clone(), window, cx),
            mode: match &self.comment_mode {
                CommentMode::Report => CommentMode::New,
                mode => mode.clone(),
            },
            anchor: self.pending_anchor.clone(),
        };
        if let Some(of) = self.typed_for.replace(id.to_owned()) {
            if !last.comment.is_empty() || !last.subtask.is_empty() {
                self.task_typed.insert(of, last);
            }
        }
        self.previewing.remove(&Compose::Comment);
        self.inputs
            .comment
            .update(cx, |s, cx| s.set_value(next.comment.clone(), window, cx));
        self.inputs
            .subtask
            .update(cx, |s, cx| s.set_value(next.subtask.clone(), window, cx));
        next
    }

    fn leave_task_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let inputs = &self.inputs;
        if inputs.comment.focus_handle(cx).is_focused(window)
            || inputs.subtask.focus_handle(cx).is_focused(window)
        {
            self.focus.focus(window, cx);
        }
    }

    pub fn clear_parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_task_inputs(window, cx);
        self.act_on_open(cx, |id| Act::Parent { id, parent: None });
    }

    fn leave_list_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let inputs = &self.inputs;
        let typing = inputs.search.focus_handle(cx).is_focused(window)
            || inputs.quick_add.focus_handle(cx).is_focused(window);
        if !typing || self.panel.is_some() {
            return false;
        }
        self.focus.focus(window, cx);
        self.error = None;
        cx.notify();
        true
    }

    fn set_detail(&mut self, next: Option<Detail>, cx: &App) {
        if self.detail.as_ref().map(|d| &d.task.id) != next.as_ref().map(|d| &d.task.id) {
            self.wide_compose = None;
        }
        match (self.detail.take(), &next) {
            (Some(last), None) if self.motion => {
                self.panel_closing = Some((cx.background_executor().now(), last));
            }
            (_, Some(_)) => self.panel_closing = None,
            _ => {}
        }
        self.detail = next;
    }

    pub fn close_panel(&mut self, cx: &mut Context<Self>) {
        self.leave_task_edits(cx);
        self.notices_read_for = None;
        self.task_pane = false;
        self.comment_focus = None;
        self.panel = None;
        self.set_detail(None, cx);
        self.assignee_picker = false;
        self.comment_mode = CommentMode::New;
        self.pending_anchor = None;
        cx.notify();
    }

    pub fn start_editing(&mut self, what: Editing, window: &mut Window, cx: &mut Context<Self>) {
        let Some(detail) = &self.detail else { return };
        match what {
            Editing::Title => {
                let title = detail.task.title.clone();
                self.opened.title.clone_from(&title);
                self.inputs.title.update(cx, |s, cx| {
                    s.set_value(title, window, cx);
                    s.focus(window, cx);
                });
            }
            Editing::Description => {
                self.previewing.remove(&Compose::Description);
                if self.wide_compose == Some(Compose::Description) {
                    self.wide_compose = None;
                }
                let description = detail.task.description.clone();
                self.opened.description.clone_from(&description);
                self.inputs.description.update(cx, |s, cx| {
                    s.set_value(description, window, cx);
                    s.focus(window, cx);
                });
            }
            Editing::Url => {
                self.inputs.url.update(cx, |s, cx| {
                    s.set_value("", window, cx);
                    s.focus(window, cx);
                });
            }
            Editing::RepeatAi => {
                let text = detail
                    .repeat
                    .as_ref()
                    .map(|r| r.ai.clone())
                    .unwrap_or_default();
                self.opened.repeat_ai.clone_from(&text);
                self.inputs.repeat_ai.update(cx, |s, cx| {
                    s.set_value(text, window, cx);
                    s.focus(window, cx);
                });
            }
        }
        self.editing = Some(what);
        cx.notify();
    }

    pub(crate) fn sync_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(detail) = &self.detail else { return };
        let (inputs, opened) = (&self.inputs, &mut self.opened);
        match self.editing {
            Some(Editing::Title) => {
                let shown = inputs.title.read(cx).value();
                if let Some(text) = newer(&shown, &mut opened.title, detail.task.title.clone()) {
                    inputs
                        .title
                        .update(cx, |s, cx| s.set_value(text, window, cx));
                }
            }
            Some(Editing::Description) => {
                let shown = inputs.description.read(cx).value();
                let now = detail.task.description.clone();
                if let Some(text) = newer_with_spaces(&shown, &mut opened.description, now) {
                    inputs
                        .description
                        .update(cx, |s, cx| s.set_value(text, window, cx));
                }
            }
            Some(Editing::RepeatAi) => {
                let shown = inputs.repeat_ai.read(cx).value();
                let now = detail.repeat.as_ref().map(|r| r.ai.clone());
                if let Some(text) = newer(&shown, &mut opened.repeat_ai, now.unwrap_or_default()) {
                    inputs
                        .repeat_ai
                        .update(cx, |s, cx| s.set_value(text, window, cx));
                }
            }
            Some(Editing::Url) | None => {}
        }
        let comment = self
            .editing_comment
            .as_ref()
            .and_then(|id| detail.comments.iter().find(|c| &c.id == id));
        if let Some(comment) = comment {
            let shown = inputs.comment_edit.read(cx).value();
            let now = comment.body.clone();
            if let Some(text) = newer_with_spaces(&shown, &mut opened.comment, now) {
                inputs
                    .comment_edit
                    .update(cx, |s, cx| s.set_value(text, window, cx));
            }
        }
    }

    fn store_title(&mut self, cx: &mut Context<Self>) -> bool {
        let title = self.inputs.title.read(cx).value().to_string();
        title == self.opened.title || self.act_on_open(cx, |id| Act::Title { id, text: title })
    }

    fn store_description(&mut self, cx: &mut Context<Self>) -> bool {
        let text = self.inputs.description.read(cx).value().to_string();
        text == self.opened.description || self.act_on_open(cx, |id| Act::Description { id, text })
    }

    fn store_url(&mut self, cx: &mut Context<Self>) -> bool {
        let text = self.inputs.url.read(cx).value().to_string();
        malakt_core::weblink::split(&text).is_empty()
            || self.act_on_open(cx, |id| Act::AddUrl { id, text })
    }

    fn store_repeat_ai(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.panel.clone() else {
            return false;
        };
        let text = self.inputs.repeat_ai.read(cx).value().to_string();
        text == self.opened.repeat_ai || self.act(Act::RepeatAi { id, text }, cx).is_some()
    }

    fn store_comment_edit(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.editing_comment.clone() else {
            return false;
        };
        let body = self.inputs.comment_edit.read(cx).value().to_string();
        !body.trim().is_empty()
            && (body == self.opened.comment
                || self.act(Act::EditComment { id, text: body }, cx).is_some())
    }

    pub(crate) fn leave_task_edits(&mut self, cx: &mut Context<Self>) {
        let open = self
            .detail
            .as_ref()
            .is_some_and(|d| self.db.read(cx).store.task(&d.task.id).is_ok());
        if open {
            match self.editing {
                Some(Editing::Title) => self.store_title(cx),
                Some(Editing::Description) => self.store_description(cx),
                Some(Editing::Url) => self.store_url(cx),
                Some(Editing::RepeatAi) => self.store_repeat_ai(cx),
                None => true,
            };
            self.store_comment_edit(cx);
        }
        self.editing = None;
        self.editing_comment = None;
    }

    pub(crate) fn keep_own_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_workspace_name(window, cx);
        self.save_bot_name(window, cx);
        self.save_person_name(window, cx);
        self.save_preset_name(window, cx);
        self.save_access_key_name(window, cx);
        self.save_pane_preset_name(window, cx);
        self.keep_picked_texts(window, cx);
        self.leave_task_edits(cx);
        self.ai_settings
            .update(cx, |s, cx| s.keep_typed(window, cx));
        if let Some(pane) = self.bot_pane.clone() {
            pane.update(cx, |pane, cx| pane.keep_typed(window, cx));
        }
    }

    pub(crate) fn keep_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_own_typed(window, cx);
        for pane in [self.ai_pane.clone(), self.hosted.clone()]
            .into_iter()
            .flatten()
        {
            pane.update(cx, |pane, cx| pane.keep_typed(window, cx));
        }
        for child in self.children.values().cloned().collect::<Vec<_>>() {
            child.update(cx, |child, cx| child.keep_own_typed(window, cx));
        }
    }

    pub(crate) fn has_draft(&self, cx: &App) -> bool {
        let inputs = &self.inputs;
        let written = |text: SharedString| !text.trim().is_empty();
        self.holds_typed(cx)
            || self.attaching > 0
            || !self.task_typed.is_empty()
            || written(inputs.comment.read(cx).value())
            || written(inputs.subtask.read(cx).value())
            || written(inputs.quick_add.read(cx).value())
            || [&self.ai_pane, &self.hosted, &self.bot_pane]
                .into_iter()
                .flatten()
                .any(|pane| pane.read(cx).has_draft(cx))
            || self
                .children
                .values()
                .any(|child| child.read(cx).has_draft(cx))
    }

    pub(crate) fn drop_bot_pane(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.bot_pane.take() {
            crate::ai_view::keep_dropped(pane, cx);
        }
    }

    pub fn save_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.store_title(cx) {
            self.editing = None;
            self.leave_input(&self.inputs.title.clone(), window, cx);
            cx.notify();
        }
    }

    pub(crate) fn leave_input(
        &mut self,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if input.read(cx).focus_handle(cx).is_focused(window) {
            self.focus.focus(window, cx);
        }
    }

    pub fn save_description(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.store_description(cx) {
            self.editing = None;
            cx.notify();
        }
    }

    pub fn toggle_assignee(&mut self, person_id: &str, cx: &mut Context<Self>) {
        let person = person_id.to_owned();
        self.act_on_open(cx, |id| Act::Person { id, person });
    }

    pub fn toggle_role(
        &mut self,
        person_id: &str,
        role: malakt_core::Role,
        cx: &mut Context<Self>,
    ) {
        let Some(detail) = &self.detail else { return };
        let Some(current) = detail.task.roles_of(person_id) else {
            return;
        };
        if current.contains(role) && current.without(role).is_empty() {
            self.error =
                Some(say!("役は 1 つ以上必要です。別の役を付けてから外してください。").into());
            cx.notify();
            return;
        }
        let person = person_id.to_owned();
        let role = role.code().to_owned();
        self.act_on_open(cx, |id| Act::Role { id, person, role });
    }

    pub fn toggle_assignee_done(&mut self, person_id: &str, cx: &mut Context<Self>) {
        let person = person_id.to_owned();
        self.act_on_open(cx, |id| Act::Share { id, person });
    }

    pub fn save_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing != Some(Editing::Url) {
            return;
        }
        if !self.store_url(cx) {
            return;
        }
        self.editing = None;
        Self::take(&self.inputs.url.clone(), window, cx);
        self.leave_input(&self.inputs.url.clone(), window, cx);
        cx.notify();
    }

    pub fn set_repeat(&mut self, rule: Option<malakt_core::repeat::Rule>, cx: &mut Context<Self>) {
        let Some(id) = self.panel.clone() else { return };
        self.act(Act::Repeat { id, rule }, cx);
    }

    pub fn repeat_base(&self) -> Option<malakt_core::repeat::Rule> {
        let detail = self.detail.as_ref()?;
        Some(match &detail.repeat {
            Some(r) => r.rule.clone(),
            None => malakt_core::repeat::Rule::daily(&malakt_core::repeat::anchor(
                &detail.task,
                &view::now(),
            )),
        })
    }

    pub fn save_repeat_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing != Some(Editing::RepeatAi) {
            return;
        }
        if !self.store_repeat_ai(cx) {
            return;
        }
        self.editing = None;
        if self
            .inputs
            .repeat_ai
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub fn clear_repeat_ai(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.panel.clone() else { return };
        let text = String::new();
        self.act(Act::RepeatAi { id, text }, cx);
    }

    pub fn remove_url(&mut self, url: &str, cx: &mut Context<Self>) {
        let text = url.to_owned();
        self.act_on_open(cx, |id| Act::RemoveUrl { id, text });
    }

    pub fn submit_category(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = Self::take(&self.inputs.category.clone(), window, cx);
        self.act_on_open(cx, |id| Act::AddLabel { id, text });
    }

    pub fn remove_category(&mut self, category: &str, cx: &mut Context<Self>) {
        let text = category.to_owned();
        self.act_on_open(cx, |id| Act::RemoveLabel { id, text });
    }

    pub fn submit_subtask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.inputs.subtask.read(cx).value().to_string();
        if text.trim().is_empty() {
            return;
        }
        if self.act_on_open(cx, |id| Act::Subtask { id, text }) {
            Self::take(&self.inputs.subtask.clone(), window, cx);
        }
    }

    pub fn submit_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.submit_comment_as(false, window, cx);
    }

    pub fn submit_comment_as(&mut self, review: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.comment_mode == CommentMode::Report {
            self.submit_comment_status(Status::Completed, window, cx);
            return;
        }
        let Some(id) = self.panel.clone() else { return };
        let body = self.inputs.comment.read(cx).value().to_string();
        if body.trim().is_empty() {
            return;
        }
        let act = Act::Comment {
            id,
            body,
            review,
            reply: match &self.comment_mode {
                CommentMode::Reply(root) => Some(root.clone()),
                CommentMode::New | CommentMode::Report => None,
            },
            status: None,
            quote: None,
            anchor: self
                .pending_anchor
                .clone()
                .filter(|_| !matches!(self.comment_mode, CommentMode::Reply(_))),
        };
        let done = self.act(act, cx);
        if done.is_some() {
            Self::take_area(&self.inputs.comment.clone(), window, cx);
            self.previewing.remove(&Compose::Comment);
            self.comment_mode = CommentMode::New;
            self.pending_anchor = None;
        }
    }

    pub fn submit_comment_status(
        &mut self,
        status: Status,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.detail.as_ref().map(|d| d.task.id.clone()) else {
            return;
        };
        let body = self.inputs.comment.read(cx).value().to_string();
        let empty = body.trim().is_empty();
        if empty && self.comment_mode == CommentMode::Report {
            return;
        }
        if self.act(Act::Status { id, status, body }, cx).is_none() {
            return;
        }
        Self::take_area(&self.inputs.comment.clone(), window, cx);
        self.previewing.remove(&Compose::Comment);
        self.leave_report(window, cx);
    }

    pub fn comment_actions(&self, cx: &App) -> Vec<(Status, &'static str)> {
        let Some(detail) = &self.detail else {
            return Vec::new();
        };
        let writing = match self.comment_mode {
            CommentMode::Report => view::Writing::Report,
            CommentMode::Reply(_) => view::Writing::Reply,
            CommentMode::New if self.pending_anchor.is_some() => view::Writing::Reply,
            CommentMode::New => view::Writing::Comment,
        };
        let empty = self.inputs.comment.read(cx).value().trim().is_empty();
        view::comment_actions(&detail.task, self.self_id.as_deref(), writing, empty)
    }

    pub fn complete_note_text(&self) -> Option<String> {
        view::complete_note_text(
            &self.detail.as_ref()?.task,
            self.self_id.as_deref(),
            &|id| self.person_name(id).to_owned(),
        )
    }

    pub fn reopen_note_text(&self) -> Option<&'static str> {
        view::reopen_note_text(&self.detail.as_ref()?.task, self.self_id.as_deref())
    }

    pub fn start_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.comment_mode = CommentMode::Report;
        self.pending_anchor = None;
        self.previewing.remove(&Compose::Comment);
        self.reveal_composer.set(true);
        crate::language::hint_area(&self.inputs.comment, REPORT_HINT, window, cx);
        self.inputs.comment.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn leave_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.comment_mode = CommentMode::New;
        crate::language::hint_area(&self.inputs.comment, mark!("コメントを追加"), window, cx);
        cx.notify();
    }

    pub fn description_selected(&self, cx: &App) -> bool {
        !self.description_view.read(cx).selected_text().is_empty()
    }

    pub fn quote_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(detail) = &self.detail else { return };
        let source = detail.task.description.as_str();
        let view = self.description_view.read(cx);
        let rendered = &self.description_rendered;
        let range = view
            .selected_source_range()
            .map(|r| rendered.to_source(r.start)..rendered.to_source(r.end))
            .filter(|r| r.start < r.end && r.end <= source.len())
            .filter(|r| source.is_char_boundary(r.start) && source.is_char_boundary(r.end));
        let Some(range) = range else {
            self.error = Some(say!("説明の文章を選択してください。").into());
            cx.notify();
            return;
        };
        self.set_pending_anchor(Anchor::at(source, range), window, cx);
    }

    pub fn shown_wide(&self) -> Option<Compose> {
        self.detail.as_ref()?;
        self.wide_compose.filter(|w| match w {
            Compose::Comment => true,
            Compose::Description => self.editing == Some(Editing::Description),
            Compose::Edit => self.editing_comment.is_some(),
            Compose::Status => false,
        })
    }

    pub fn set_wide_compose(
        &mut self,
        which: Option<Compose>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = which.or(self.wide_compose);
        self.wide_compose = which;
        if let Some(w) = target.filter(|w| !self.previewing.contains(w)) {
            self.compose_input(w)
                .update(cx, |s, cx| s.focus(window, cx));
        }
        cx.notify();
    }

    pub fn compose_rows_of(&self, which: Compose) -> usize {
        self.compose_rows
            .get(&which)
            .copied()
            .unwrap_or(which.rows())
    }

    fn compose_line(&self, which: Compose, cx: &App) -> Pixels {
        self.compose_input(which)
            .read(cx)
            .line_height()
            .filter(|h| *h > px(0.))
            .unwrap_or(px(20.))
    }

    pub fn start_compose_drag(&mut self, which: Compose, y: Pixels, cx: &mut Context<Self>) {
        let line = self.compose_line(which, cx);
        let seen = self.compose_seen.borrow().get(&which).copied();
        let rows = seen
            .map(|h| (h / line).floor() as usize)
            .unwrap_or(0)
            .max(self.compose_rows_of(which));
        self.compose_drag = Some((which, y, rows));
        cx.notify();
    }

    pub fn drag_compose(&mut self, y: Pixels, cx: &mut Context<Self>) {
        let Some((which, start_y, start_rows)) = self.compose_drag else {
            return;
        };
        let line = self.compose_line(which, cx);
        let moved = ((y - start_y) / line).round() as isize;
        let rows = (start_rows as isize + moved).max(COMPOSE_LEAST_ROWS as isize) as usize;
        self.set_compose_rows(which, rows, cx);
    }

    fn set_compose_rows(&mut self, which: Compose, rows: usize, cx: &mut Context<Self>) {
        if self.compose_rows_of(which) == rows {
            return;
        }
        if rows == which.rows() {
            self.compose_rows.remove(&which);
        } else {
            self.compose_rows.insert(which, rows);
        }
        self.compose_input(which)
            .update(cx, |s, cx| s.set_auto_grow(rows, which.max_rows(), cx));
        cx.notify();
    }

    pub fn finish_compose_drag(&mut self, cx: &mut Context<Self>) {
        if self.compose_drag.take().is_some() {
            cx.notify();
        }
    }

    pub fn reset_compose_rows(&mut self, which: Compose, cx: &mut Context<Self>) {
        self.compose_drag = None;
        self.set_compose_rows(which, which.rows(), cx);
        cx.notify();
    }

    pub fn set_preview(
        &mut self,
        which: Compose,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if on {
            self.previewing.insert(which);
        } else {
            self.previewing.remove(&which);
            self.compose_input(which)
                .update(cx, |s, cx| s.focus(window, cx));
        }
        cx.notify();
    }

    pub fn md_text(&self, body: &str) -> SharedString {
        let mut cache = self.md_cache.borrow_mut();
        if let Some(text) = cache.get(body) {
            return text.clone();
        }
        if cache.len() >= 512 {
            cache.clear();
        }
        let text: SharedString = malakt_core::markdown::with_line_breaks(body).text.into();
        cache.insert(body.to_owned(), text.clone());
        text
    }

    pub fn inline_images(&self, body: &str, cx: &App) -> HashMap<Id, Arc<gpui_kit::Image>> {
        let ids = malakt_core::attachmentlink::find(body);
        if ids.is_empty() {
            return HashMap::new();
        }
        let mut cache = self.attachment_images.borrow_mut();
        if cache.len() >= 64 {
            cache.clear();
        }
        let store = &self.db.read(cx).store;
        let mut out = HashMap::new();
        for id in ids {
            if let Some(image) = cache.get(id) {
                out.insert(id.to_owned(), image.clone());
                continue;
            }
            let Ok(attachment) = store.attachment(id) else {
                continue;
            };
            let Some(format) = image_format(&attachment.name) else {
                continue;
            };
            let Ok(bytes) = store.attachment_data(id) else {
                continue;
            };
            let image = Arc::new(gpui_kit::Image::from_bytes(format, bytes));
            cache.insert(id.to_owned(), image.clone());
            out.insert(id.to_owned(), image);
        }
        out
    }

    pub fn set_pending_anchor(
        &mut self,
        anchor: Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.comment_mode == CommentMode::Report {
            self.leave_report(window, cx);
        }
        self.pending_anchor = Some(anchor);
        self.comment_mode = CommentMode::New;
        self.error = None;
        self.previewing.remove(&Compose::Comment);
        self.reveal_composer.set(true);
        self.inputs.comment.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub fn start_reply(&mut self, root: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.comment_mode == CommentMode::Report {
            self.leave_report(window, cx);
        }
        self.comment_mode = CommentMode::Reply(root.to_owned());
        self.pending_anchor = None;
        self.previewing.remove(&Compose::Comment);
        self.inputs.comment.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub fn start_edit_comment(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(body) = self
            .detail
            .as_ref()
            .and_then(|d| d.comments.iter().find(|c| c.id == id))
            .map(|c| c.body.clone())
        else {
            return;
        };
        self.editing_comment = Some(id.to_owned());
        self.opened.comment.clone_from(&body);
        self.previewing.remove(&Compose::Edit);
        if self.wide_compose == Some(Compose::Edit) {
            self.wide_compose = None;
        }
        self.comment_edit_floor = self
            .comment_text_heights
            .borrow()
            .get(id)
            .map(|height| *height + px(16.));
        self.inputs.comment_edit.update(cx, |s, cx| {
            s.set_value(body, window, cx);
            s.focus(window, cx);
        });
        fn release_floor(frames: usize, view: Entity<MainView>, window: &mut Window) {
            window.on_next_frame(move |window, cx| {
                if frames > 1 {
                    release_floor(frames - 1, view, window);
                    return;
                }
                view.update(cx, |this, cx| {
                    if this.comment_edit_floor.take().is_some() {
                        cx.notify();
                    }
                });
            });
        }
        release_floor(3, cx.entity(), window);
        cx.notify();
    }

    pub fn save_comment_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.store_comment_edit(cx) {
            self.editing_comment = None;
            Self::take_area(&self.inputs.comment_edit.clone(), window, cx);
            cx.notify();
        }
    }

    pub fn cancel_comment_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_comment.take().is_some() {
            Self::take_area(&self.inputs.comment_edit.clone(), window, cx);
            cx.notify();
        }
    }

    pub fn cancel_comment_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.comment_mode == CommentMode::Report {
            self.leave_report(window, cx);
        }
        self.comment_mode = CommentMode::New;
        self.pending_anchor = None;
        cx.notify();
    }

    pub fn set_thread_resolved(&mut self, id: &str, resolved: bool, cx: &mut Context<Self>) {
        self.expanded_threads.remove(id);
        let act = Act::ResolveComment {
            id: id.to_owned(),
            on: resolved,
        };
        self.act(act, cx);
    }

    pub fn toggle_thread(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.expanded_threads.remove(id) {
            self.expanded_threads.insert(id.to_owned());
        }
        cx.notify();
    }

    pub fn mention_candidates(&self, cx: &App) -> Vec<MentionPick> {
        let text = self.inputs.comment.read(cx).value();
        if self.mention_closed.as_ref() == Some(&text) {
            return Vec::new();
        }
        let picks = self.mention_picks();
        let names: Vec<mention::Named<'_>> = picks.iter().map(MentionPick::named).collect();
        mention::candidates(&text, &names)
            .into_iter()
            .take(8)
            .map(|ix| picks[ix].clone())
            .collect()
    }

    fn mention_picks(&self) -> Vec<MentionPick> {
        let workspace = self
            .detail
            .as_ref()
            .and_then(|d| d.task.workspace_id.as_deref());
        self.people_in(workspace)
            .into_iter()
            .cloned()
            .map(MentionPick::Person)
            .chain(self.bots.iter().cloned().map(MentionPick::Bot))
            .collect()
    }

    pub fn mention_spans(&self, text: &str) -> Vec<(std::ops::Range<usize>, MentionPick)> {
        let picks = self.mention_picks();
        let names: Vec<&str> = picks.iter().map(MentionPick::name).collect();
        let typing = mention::pending(text).map(|(at, _)| at);
        mention::spans(text, &names)
            .into_iter()
            .filter(|(range, _)| Some(range.start) != typing)
            .map(|(range, ix)| (range, picks[ix].clone()))
            .collect()
    }

    pub fn md_mentions(&self, body: &str) -> String {
        let picks: Vec<MentionPick> = self
            .people
            .iter()
            .cloned()
            .map(MentionPick::Person)
            .chain(self.bots.iter().cloned().map(MentionPick::Bot))
            .collect();
        let names: Vec<&str> = picks.iter().map(MentionPick::name).collect();
        let ids: Vec<String> = picks
            .iter()
            .map(|p| format!("{} {}", p.token_id(), p.name()))
            .collect();
        let mut cache = self.mention_cache.borrow_mut();
        if cache.0 != ids || cache.1.len() >= 512 {
            *cache = (ids, HashMap::new());
        }
        if let Some(text) = cache.1.get(body) {
            return text.clone();
        }
        let text = malakt_core::markdown::with_mentions(body, &names, &|ix| {
            format!("{}{}", mention::PREFIX, picks[ix].token_id())
        });
        cache.1.insert(body.to_owned(), text.clone());
        text
    }

    pub fn show_mentions_in(&self, input: &Entity<TextareaState>, cx: &mut Context<Self>) {
        let text = input.read(cx).value();
        let mut content = gpui_kit::base::input::InputContent::new(text.clone());
        for (range, pick) in self.mention_spans(&text) {
            let token = gpui_kit::base::input::InlineToken::new(
                pick.token_id(),
                text[range.clone()].to_owned(),
            )
            .with_label(pick.name().to_owned());
            if let Ok(with) = content.clone().with_token(range, token) {
                content = with;
            }
        }
        if input.read(cx).tokens() != content.tokens() {
            input.update(cx, |s, cx| s.set_tokens(content, cx).is_ok());
        }
    }

    pub fn complete_mention(
        &mut self,
        pick: &MentionPick,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.inputs.comment.read(cx).value().to_string();
        let next = mention::complete(&text, pick.name());
        self.previewing.remove(&Compose::Comment);
        self.inputs.comment.update(cx, |s, cx| {
            let end = next.len();
            s.set_value(next, window, cx);
            s.set_selected_range(end..end, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    pub fn mention_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let candidates = self.mention_candidates(cx);
        if candidates.is_empty() {
            return false;
        }
        let n = candidates.len();
        let active = self.mention_active.min(n - 1);
        match key {
            "down" => self.mention_active = (active + 1) % n,
            "up" => self.mention_active = (active + n - 1) % n,
            "enter" | "tab" => {
                self.complete_mention(&candidates[active], window, cx);
                return true;
            }
            "escape" => self.mention_closed = Some(self.inputs.comment.read(cx).value()),
            _ => return false,
        }
        cx.notify();
        true
    }

    pub fn ask_status(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let current = self
            .tasks
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.status)
            .or_else(|| {
                self.detail
                    .as_ref()
                    .filter(|d| d.task.id == id)
                    .map(|d| d.task.status)
            })
            .unwrap_or(Status::NeedsAction);
        let next = if current.is_open() {
            Status::Completed
        } else {
            Status::NeedsAction
        };
        self.inputs
            .status_comment
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.modal = Modal::Status(id.to_owned(), next);
        self.previewing.remove(&Compose::Status);
        let input = self.inputs.status_comment.clone();
        cx.defer_in(window, move |this, window, cx| {
            if matches!(this.modal, Modal::Status(..)) {
                input.update(cx, |s, cx| s.focus(window, cx));
            }
        });
        cx.notify();
    }

    pub fn set_status(&mut self, id: &str, status: Status, cx: &mut Context<Self>) {
        let act = Act::Status {
            id: id.to_owned(),
            status,
            body: String::new(),
        };
        self.act(act, cx);
    }

    pub fn submit_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Modal::Status(id, status) = self.modal.clone() else {
            return;
        };
        let body = self.inputs.status_comment.read(cx).value().to_string();
        if self.act(Act::Status { id, status, body }, cx).is_some() {
            Self::take_area(&self.inputs.status_comment.clone(), window, cx);
            self.previewing.remove(&Compose::Status);
            self.modal = Modal::None;
        }
    }

    pub fn confirm_delete_tasks(&mut self, cx: &mut Context<Self>) {
        let Modal::DeleteTasks(ids) = self.modal.clone() else {
            return;
        };
        if self.act(Act::DeleteTasks { ids }, cx).is_some() {
            self.modal = Modal::None;
            self.selected.clear();
        }
    }

    pub fn unlink_selected_here(&mut self, cx: &mut Context<Self>) {
        let Modal::DeleteTasks(ids) = self.modal.clone() else {
            return;
        };
        let Some(here) = self.current_workspace().map(str::to_owned) else {
            return;
        };
        let act = Act::UnlinkTasks {
            ids,
            workspace: here,
        };
        if self.act(act, cx).is_some() {
            self.modal = Modal::None;
            self.selected.clear();
        }
    }

    pub fn link_task_to(&mut self, workspace: &str, cx: &mut Context<Self>) {
        let Modal::LinkTask(id) = self.modal.clone() else {
            return;
        };
        let workspace = workspace.to_owned();
        if self.act(Act::Link { id, workspace }, cx).is_some() {
            self.modal = Modal::None;
        }
    }

    pub fn unlink_task_from(&mut self, id: &str, workspace: &str, cx: &mut Context<Self>) {
        let act = Act::Unlink {
            id: id.to_owned(),
            workspace: workspace.to_owned(),
        };
        self.act(act, cx);
    }

    pub fn move_tasks_to(&mut self, workspace: Option<Id>, cx: &mut Context<Self>) {
        let Modal::MoveTasks(ids) = self.modal.clone() else {
            return;
        };
        if self.act(Act::Move { ids, workspace }, cx).is_some() {
            self.modal = Modal::None;
            self.selected.clear();
        }
    }

    pub fn start_task_drag(&mut self, id: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(task) = self.tasks.iter().find(|t| t.id == id) else {
            return;
        };
        self.cursor = Some(task.id.clone());
        self.task_drag = Some(TaskDrag {
            id: task.id.clone(),
            title: task.title.clone().into(),
            start: at,
            at,
            moved: false,
            over: None,
            over_view: None,
            shown: Vec::new(),
            chat: None,
            far: None,
        });
        cx.notify();
    }

    pub fn dragging_task(&self) -> bool {
        self.dropped || self.task_drag.as_ref().is_some_and(|d| d.moved)
    }

    pub fn drop_over(&self) -> Option<&DropTarget> {
        match &self.task_drag {
            Some(drag) if drag.moved && drag.over_view.is_none() => {
                drag.over.as_ref().map(|(target, _)| target)
            }
            _ => self.task_drop.as_ref().and_then(|d| d.over.as_ref()),
        }
    }

    pub fn dragged_task(&self) -> Option<&Id> {
        match &self.task_drag {
            Some(drag) if drag.moved => Some(&drag.id),
            _ => self.task_drop.as_ref().map(|d| &d.id),
        }
    }

    fn task_drag_shown(&self) -> Option<Option<DropTarget>> {
        self.task_drag
            .as_ref()
            .filter(|d| d.moved)
            .map(|_| self.drop_over().cloned())
    }

    pub fn drag_task_at(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.task_drag_shown();
        self.move_task_drag(at, window, cx);
        if self.task_drag_shown() != shown {
            cx.notify();
        }
    }

    fn move_task_drag(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.drag_task(at, cx);
        if !self.task_drag.as_ref().is_some_and(|d| d.moved) {
            return;
        }
        let me = cx.entity().downgrade();
        let screen = window.bounds().origin + at;
        let far = crate::far_drag::remote_at(screen, window, cx);
        let hit = match far {
            Some(_) => None,
            None => crate::drops::hit(&me, at, window, cx),
        };
        let Some(drag) = self.task_drag.as_mut() else {
            return;
        };
        drag.far = far.map(|far| (far, screen));
        let (id, title) = (drag.id.clone(), drag.title.clone());
        let carried = crate::far_drag::Carried::Task {
            id: id.to_string(),
            title: title.to_string(),
        };
        crate::far_drag::over(far, screen, &carried, window, cx);
        let Some(drag) = self.task_drag.as_mut() else {
            return;
        };
        let show = |over| TaskDrop {
            id: id.clone(),
            title: title.clone(),
            over,
        };
        let mut shows: Vec<(WeakEntity<MainView>, TaskDrop)> = Vec::new();
        drag.over = None;
        drag.over_view = None;
        let mut chat = None;
        if let Some(hit) = hit {
            if let Some((owner, target)) = hit.zone {
                drag.over = Some((target.clone(), at));
                if let DropTarget::Chat(pane) = &target {
                    chat = Some(pane.clone());
                } else if owner != me {
                    drag.over_view = Some(owner.clone());
                    shows.push((owner, show(Some(target))));
                }
            }
            if let Some(root) = hit.root.filter(|root| *root != me) {
                if !shows.iter().any(|(view, _)| *view == root) {
                    shows.push((root, show(None)));
                }
            }
        }
        let was = std::mem::replace(&mut drag.chat, chat.clone());
        crate::ai_view::show_drop_over(was, chat, cx);
        let Some(drag) = self.task_drag.as_mut() else {
            return;
        };
        let old = std::mem::replace(
            &mut drag.shown,
            shows.iter().map(|(view, _)| view.clone()).collect(),
        );
        for view in old {
            if !shows.iter().any(|(shown, _)| *shown == view) {
                Self::show_drop(&view, None, cx);
            }
        }
        for (view, drop) in shows {
            Self::show_drop(&view, Some(drop), cx);
        }
    }

    fn show_drop(view: &WeakEntity<MainView>, drop: Option<TaskDrop>, cx: &mut Context<Self>) {
        let _ = view.update(cx, |view, cx| {
            if view.task_drop != drop {
                view.task_drop = drop;
                cx.notify();
            }
        });
    }

    pub fn drag_task(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.task_drag else {
            return;
        };
        let (dx, dy) = (
            f32::from(at.x - drag.start.x),
            f32::from(at.y - drag.start.y),
        );
        if !drag.moved && dx.abs().max(dy.abs()) <= 6. {
            return;
        }
        if !drag.moved {
            crate::far_drag::begin(cx);
            cx.notify();
        }
        drag.moved = true;
        if drag.over.as_ref().is_some_and(|(_, seen)| *seen != at) {
            drag.over = None;
        }
        drag.at = at;
    }

    pub fn drag_task_over(
        &mut self,
        target: DropTarget,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if let Some(drag) = self.task_drag.as_mut().filter(|d| d.moved) {
            if drag.over.as_ref().map(|(t, _)| t) != Some(&target) {
                cx.notify();
            }
            drag.over = Some((target, at));
        }
    }

    pub fn finish_task_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.task_drag.take() else {
            return;
        };
        cx.notify();
        for view in &drag.shown {
            Self::show_drop(view, None, cx);
        }
        crate::ai_view::show_drop_over(drag.chat.clone(), None, cx);
        if !drag.moved {
            return;
        }
        if let Some((far, screen)) = drag.far {
            let carried = crate::far_drag::Carried::Task {
                id: drag.id.to_string(),
                title: drag.title.to_string(),
            };
            if !crate::far_drag::drop(far, screen, &carried, None, cx) {
                self.error = Some(
                    say!(
                        "「{title}」をほかのウィンドウに移せませんでした。",
                        title = drag.title
                    )
                    .into(),
                );
            }
            self.dropped = true;
            let me = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = me.update(cx, |this, _| this.dropped = false);
            });
            return;
        }
        crate::far_drag::end(cx);
        self.dropped = true;
        let me = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = me.update(cx, |this, _| this.dropped = false);
        });
        let Some((target, _)) = drag.over else {
            return;
        };
        match drag.over_view {
            _ if matches!(target, DropTarget::Chat(_)) => {
                self.drop_task(&drag.id, drag.title, target, cx)
            }
            Some(view) => {
                let _ = view.update(cx, |view, cx| {
                    view.drop_task(&drag.id, drag.title.clone(), target, cx)
                });
            }
            None => self.drop_task(&drag.id, drag.title, target, cx),
        }
    }

    pub fn drop_task(
        &mut self,
        id: &str,
        title: SharedString,
        target: DropTarget,
        cx: &mut Context<Self>,
    ) {
        let old = match self.db.read(cx).store.task(id) {
            Ok(task) => task,
            Err(error) => {
                self.error =
                    Some(say!("「{title}」を移せませんでした。{error}", title, error).into());
                cx.notify();
                return;
            }
        };
        match target {
            DropTarget::Chat(pane) => {
                let added = pane.update(cx, |pane, cx| pane.attach_task(id, title.clone(), cx));
                if added.is_err() {
                    self.error =
                        Some(say!("「{title}」を AI bot に添えられませんでした。bot の画面が閉じています。", title).into());
                    cx.notify();
                }
            }
            DropTarget::Workspace(workspace) => {
                if old.workspace_id == workspace {
                    return;
                }
                let act = Act::Move {
                    ids: vec![id.to_owned()],
                    workspace: workspace.clone(),
                };
                let done = self.act(act, cx);
                if done.is_some() {
                    cx.notify();
                }
            }
            DropTarget::Row(to) => {
                let mut order: Vec<Id> = self
                    .visible
                    .iter()
                    .map(|&i| self.tasks[i].id.clone())
                    .collect();
                if to >= order.len() {
                    return;
                }
                let from = order.iter().position(|other| other == id);
                let target = match from {
                    Some(from) => {
                        if from == to {
                            return;
                        }
                        let moved = order.remove(from);
                        order.insert(to, moved);
                        let home =
                            |ix: usize| self.homes[ix].map(|w| self.workspaces[w].id.clone());
                        home(to).filter(|_| home(from) != home(to)).map(Some)
                    }
                    None => {
                        let workspace = self.tasks[self.visible[to]].workspace_id.clone();
                        order.insert(to, old.id.clone());
                        (workspace != old.workspace_id).then_some(workspace)
                    }
                };
                let done = self.write(cx, |s| {
                    if let Some(workspace) = target.clone() {
                        let ids = vec![id.to_owned()];
                        Act::Move { ids, workspace }.run(s)?;
                    }
                    Act::TaskOrder { ids: order }.run(s)
                });
                if done.is_some() {
                    self.query.sort = view::Sort::Manual;
                    self.query.descending = false;
                    self.reload(cx);
                }
            }
        }
    }

    pub fn toggle_selected(&mut self, id: &str, cx: &mut Context<Self>) {
        self.click_select(id, false, cx);
    }

    pub fn click_select(&mut self, id: &str, shift: bool, cx: &mut Context<Self>) {
        let visible: Vec<&Id> = self.visible.iter().map(|&i| &self.tasks[i].id).collect();
        if shift {
            bulk::toggle_range(
                &mut self.selected,
                &visible,
                self.select_anchor.as_deref(),
                id,
            );
        } else {
            bulk::toggle(&mut self.selected, id);
        }
        self.select_anchor = Some(id.to_owned());
        cx.notify();
    }

    pub fn toggle_select_all(&mut self, cx: &mut Context<Self>) {
        let visible: Vec<&Id> = self.visible.iter().map(|&i| &self.tasks[i].id).collect();
        bulk::toggle_all(&mut self.selected, &visible);
        cx.notify();
    }

    pub fn selected_ids(&self) -> Vec<Id> {
        self.visible
            .iter()
            .map(|&i| &self.tasks[i].id)
            .filter(|id| self.selected.contains(*id))
            .cloned()
            .collect()
    }

    pub fn bulk_apply(&mut self, op: &BulkOp, cx: &mut Context<Self>) -> bool {
        let act = Act::Bulk {
            ids: self.selected_ids(),
            to: op.clone(),
        };
        self.act(act, cx).is_some()
    }

    pub fn open_bulk(&mut self, modal: Modal, window: &mut Window, cx: &mut Context<Self>) {
        Self::take(&self.inputs.bulk_categories.clone(), window, cx);
        self.bulk_due = None;
        self.date_pick = None;
        if modal == Modal::BulkDue {
            self.open_date_pick(crate::date_pick::DateTarget::Bulk, window, cx);
        }
        self.bulk_mode = ListMode::Add;
        self.bulk_people.clear();
        self.bulk_category_add = true;
        self.error = None;
        self.modal = modal;
        cx.notify();
    }

    pub fn submit_bulk_due(&mut self, clear: bool, window: &mut Window, cx: &mut Context<Self>) {
        let due = if clear {
            None
        } else {
            let read = self.apply_date_texts(window, cx);
            match self.bulk_due.clone() {
                Some(_) if !read => {
                    cx.notify();
                    return;
                }
                Some(value) => Some(value),
                None => {
                    self.error = Some(say!("期限を選んでください。").into());
                    cx.notify();
                    return;
                }
            }
        };
        if self.bulk_apply(&BulkOp::Due(due), cx) {
            self.modal = Modal::None;
            self.date_pick = None;
        }
    }

    pub fn toggle_bulk_person(&mut self, person: &str, cx: &mut Context<Self>) {
        toggle(&mut self.bulk_people, person);
        cx.notify();
    }

    pub fn submit_bulk_assignees(&mut self, cx: &mut Context<Self>) {
        if self.bulk_people.is_empty() && self.bulk_mode != ListMode::Set {
            self.error = Some(say!("担当者を選んでください。").into());
            cx.notify();
            return;
        }
        let op = BulkOp::Assignees {
            mode: self.bulk_mode,
            ids: self.bulk_people.clone(),
        };
        if self.bulk_apply(&op, cx) {
            self.modal = Modal::None;
        }
    }

    pub fn submit_bulk_categories(&mut self, cx: &mut Context<Self>) {
        let values = split_list(self.inputs.bulk_categories.read(cx).value().as_ref());
        if values.is_empty() {
            self.error = Some(say!("ラベルを入力してください。").into());
            cx.notify();
            return;
        }
        let op = BulkOp::Categories {
            add: self.bulk_category_add,
            values,
        };
        if self.bulk_apply(&op, cx) {
            self.modal = Modal::None;
        }
    }

    pub fn add_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.inputs.quick_add.read(cx).value().trim().to_owned();
        let act = Act::AddTask {
            scope: self.add_scope(),
            title: typed.clone(),
            quick: None,
        };
        let Some((id, tab)) = self.act(act, cx).and_then(|done| done.id.zip(done.tab)) else {
            return;
        };
        Self::take(&self.inputs.quick_add.clone(), window, cx);
        self.query.tab = tab;
        if typed.is_empty() {
            let id = id.clone();
            self.ai_session
                .update(cx, |session, cx| session.hold(id, cx));
        }
        self.open_panel(&id, window, cx);
        if typed.is_empty() {
            self.naming_task = Some(id);
            self.start_editing(Editing::Title, window, cx);
            self.inputs
                .title
                .update(cx, |s, cx| s.select_all(window, cx));
        }
    }

    fn finish_naming_task(&mut self, cx: &mut Context<Self>) {
        let Some(id) = &self.naming_task else { return };
        if self.editing == Some(Editing::Title) && self.panel.as_ref() == Some(id) {
            return;
        }
        if let Some(id) = self.naming_task.take() {
            self.ai_session
                .update(cx, |session, cx| session.release(&id, cx));
        }
    }

    pub fn add_workspace(
        &mut self,
        parent: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let act = Act::NewWorkspace {
            parent: parent.clone(),
        };
        let Some(id) = self.act(act, cx).and_then(|done| done.id) else {
            return;
        };
        if let Some(parent) = &parent {
            self.collapsed.remove(parent);
        }
        self.show_sidebar();
        self.sidebar_open = true;
        self.go(Nav::Workspace(id.clone()), cx);
        self.name_workspace(id, true, window, cx);
    }

    pub fn show_sidebar(&mut self) {
        if self.sidebar_hidden {
            self.sidebar_hidden = false;
            self.sidebar_turns += 1;
        }
    }

    pub fn rename_workspace(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        self.show_sidebar();
        self.name_workspace(id, false, window, cx);
    }

    fn name_workspace(
        &mut self,
        id: Id,
        created: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.workspace_name(Some(&id));
        self.opened.workspace = name.to_string();
        self.inputs
            .workspace_name
            .update(cx, |s, cx| s.set_value(name, window, cx));
        self.workspace_naming = Some(WorkspaceNaming { id, created });
        let input = self.inputs.workspace_name.clone();
        cx.defer_in(window, move |this, window, cx| {
            if this.workspace_naming.is_none() {
                return;
            }
            input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        });
        cx.notify();
    }

    pub fn save_workspace_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(naming) = self.workspace_naming.clone() else {
            return;
        };
        let name = self
            .inputs
            .workspace_name
            .read(cx)
            .value()
            .trim()
            .to_owned();
        if !name.is_empty() && name != self.opened.workspace.trim() {
            let act = Act::RenameWorkspace {
                id: naming.id.clone(),
                text: name.clone(),
            };
            if self.act(act, cx).is_none() {
                return;
            }
            let ai_icon = self
                .db
                .read(cx)
                .store
                .workspace_prefs()
                .unwrap_or_default()
                .ai_icon;
            if naming.created && ai_icon {
                self.ai_session.update(cx, |session, cx| {
                    session.suggest_icon(naming.id.clone(), name.clone(), cx)
                });
            }
        }
        self.workspace_naming = None;
        self.leave_input(&self.inputs.workspace_name.clone(), window, cx);
        cx.notify();
    }

    pub fn open_bot_chat(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (bot, from) = (id.to_owned(), window.window_handle());
        cx.defer(move |cx| crate::bot_focus::open_bot(&bot, from, cx));
    }

    pub fn ask_for_a_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bot = match self.ai_session.read(cx).main_bot(cx) {
            Ok(bot) => bot,
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
                return;
            }
        };
        self.dismiss(cx);
        self.ai_session.update(cx, |s, cx| s.set_bot(&bot.id, cx));
        self.show_chat_input(window, cx);
        let text = say!("次の表示言語を追加して: ");
        let elsewhere = self.hosted.is_some() || self.ai_session.read(cx).chat_window.is_some();
        if elsewhere {
            self.ai_session
                .update(cx, |s, cx| s.ask_to_type(Some(text.to_string()), cx));
            return;
        }
        cx.defer_in(window, move |this, window, cx| {
            if let Some(pane) = this.ai_pane.clone() {
                pane.update(cx, |pane, cx| pane.start_typing(text, window, cx));
            }
        });
    }

    pub fn add_bot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bot) = self.write(cx, |s| s.create_ai_bot("", "")) else {
            return;
        };
        self.show_sidebar();
        self.sidebar_open = true;
        self.reload(cx);
        self.ai_session.update(cx, |s, cx| s.set_bot(&bot.id, cx));
        self.show_chat_input(window, cx);
        self.name_bot(bot.id, window, cx);
    }

    pub fn rename_bot(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        self.show_sidebar();
        self.name_bot(id, window, cx);
    }

    fn name_bot(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self
            .bots
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.name.clone())
        else {
            return;
        };
        self.opened.bot.clone_from(&name);
        self.inputs
            .bot_name
            .update(cx, |s, cx| s.set_value(name, window, cx));
        self.bot_naming = Some(id);
        self.bots_folded = false;
        let input = self.inputs.bot_name.clone();
        cx.defer_in(window, move |this, window, cx| {
            if this.bot_naming.is_none() {
                return;
            }
            input.update(cx, |s, cx| {
                s.focus(window, cx);
                s.select_all(window, cx);
            });
        });
        cx.notify();
    }

    pub fn save_bot_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.bot_naming.clone() else {
            return;
        };
        let name = self.inputs.bot_name.read(cx).value().trim().to_owned();
        if !name.is_empty() && name != self.opened.bot.trim() {
            let patch = malakt_core::bots::BotPatch {
                name: Some(name),
                ..Default::default()
            };
            if self.write(cx, |s| s.update_ai_bot(&id, &patch)).is_none() {
                return;
            }
        }
        self.bot_naming = None;
        self.leave_input(&self.inputs.bot_name.clone(), window, cx);
        cx.notify();
    }

    pub fn edit_bot(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_ai_editor(AiEditor::Bot, window, cx);
        self.ai_settings
            .update(cx, |s, cx| s.open_bot(id, window, cx));
    }

    fn open_ai_editor(&mut self, editor: AiEditor, window: &mut Window, cx: &mut Context<Self>) {
        self.open_appearance(window, cx);
        self.modal = Modal::AiEditor(editor);
        self.focus.focus(window, cx);
    }

    pub fn set_main_bot(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.write(cx, |s| s.set_main_ai_bot(id)).is_some() {
            self.reload(cx);
        }
    }

    pub fn delete_bot(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.bot_naming.as_deref() == Some(id) {
            self.bot_naming = None;
        }
        self.write(cx, |s| s.delete_ai_bot(id));
    }

    pub fn shown_bot(&self, cx: &App) -> Option<Id> {
        crate::bot_focus::shown(cx)
    }

    pub fn working_bots(&self, cx: &App) -> HashSet<Id> {
        let session = self.ai_session.read(cx);
        session.lit_bots(&self.bots, self.main_bot.as_deref(), cx)
    }

    pub fn add_person(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(person) = self.act(Act::AddPerson, cx).and_then(|done| done.id) {
            self.reload(cx);
            self.rename_person(person, window, cx);
        }
    }

    pub fn add_assignee_person(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.detail.as_ref().map(|d| d.task.id.clone()) else {
            return;
        };
        let made = self.act(Act::NewPerson { id: task }, cx);
        let Some(person) = made.and_then(|done| done.id) else {
            return;
        };
        self.reload(cx);
        self.assignee_picker = true;
        cx.defer_in(window, move |this, window, cx| {
            this.rename_person(person.clone(), window, cx)
        });
    }

    pub fn register_assignee(&mut self, person: &str, cx: &mut Context<Self>) {
        let person = person.to_owned();
        if self.act_on_open(cx, |id| Act::RegisterPerson { id, person }) {
            self.reload(cx);
        }
    }

    pub fn toggle_person_workspace(
        &mut self,
        person: &str,
        workspace: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.people.iter().find(|p| p.id == person) else {
            return;
        };
        let mut ids = current.workspace_ids.clone();
        match ids.iter().position(|w| w == workspace) {
            Some(i) => {
                ids.remove(i);
            }
            None => ids.push(workspace.to_owned()),
        }
        self.set_person_workspaces(person, ids, cx);
    }

    pub fn set_person_workspaces(&mut self, person: &str, ids: Vec<Id>, cx: &mut Context<Self>) {
        let act = Act::PersonScope {
            id: person.to_owned(),
            workspaces: ids,
        };
        if self.act(act, cx).is_some() {
            self.reload(cx);
        }
    }

    pub fn rename_person(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self
            .people
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
        else {
            return;
        };
        self.opened.person.clone_from(&name);
        self.inputs.name.update(cx, |s, cx| {
            s.set_value(name, window, cx);
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.person_naming = Some(id);
        cx.notify();
    }

    pub fn save_person_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.person_naming.clone() else {
            return;
        };
        let name = self.inputs.name.read(cx).value().trim().to_owned();
        if !name.is_empty() && name != self.opened.person.trim() {
            let renamed = self.act(Act::RenamePerson { id, text: name }, cx);
            if renamed.is_none() {
                return;
            }
        }
        self.person_naming = None;
        self.leave_input(&self.inputs.name.clone(), window, cx);
        cx.notify();
    }

    pub fn confirm_delete_workspace(&mut self, cx: &mut Context<Self>) {
        let Modal::DeleteWorkspace(id) = self.modal.clone() else {
            return;
        };
        if self.act(Act::DeleteWorkspace { id }, cx).is_some() {
            self.modal = Modal::None;
        }
    }

    pub fn clear_browser_data(&mut self, cx: &mut Context<Self>) {
        self.sub_modal = None;
        let cleared = crate::term::shared(cx).update(cx, |terms, cx| terms.clear_browser_data(cx));
        match cleared {
            Ok(()) => {}
            Err(error) => self.error = Some(error.into()),
        }
        crate::browser::count_usage(cx);
        cx.notify();
    }

    pub fn usage(&self, cx: &App) -> malakt_core::Usage {
        self.db.read(cx).store.usage().unwrap_or_default()
    }

    pub fn open_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_color_pickers(window, cx);
        self.focus.focus(window, cx);
        self.sub_modal = None;
        self.settings_list = None;
        self.fonts = crate::theme::fonts(cx);
        crate::term::shared(cx).update(cx, |terms, cx| terms.load_profiles(cx));
        self.preset_naming = None;
        self.key_naming = None;
        self.issued_access_key = None;
        self.key_limits_open = None;
        self.key_hours_per_day = None;
        self.key_limit_editing = None;
        self.plugin_approving = None;
        crate::plugins::refresh(cx);
        self.appearance_section = CustomizeSection::ALL[0];
        self.appearance_pinned = false;
        self.preview_pick = None;
        self.ai_settings.update(cx, |s, cx| {
            s.stop_fitting(cx);
            s.show_skills(None, cx)
        });
        crate::browser::count_usage(cx);
        self.appearance_scroll
            .scroll_to(gpui_kit::ListOffset::default());
        self.settings_target.set(None);
        self.inputs
            .language_search
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.inputs.customize_search.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        self.modal = Modal::Appearance;
        match crate::theme::own_presets(cx) {
            Ok(presets) => self.own_presets = presets,
            Err(error) => self.error = Some(error.into()),
        }
        cx.notify();
    }

    pub fn open_section(
        &mut self,
        section: CustomizeSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_appearance(window, cx);
        self.modal = Modal::Section(section);
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn size_rows(&mut self, cx: &App) {
        let density = crate::theme::rows(cx);
        self.row_density = density;
        self.row_sizes =
            [true, false].map(|table| crate::render::row_sizes(&self.rows, table, density));
    }

    pub fn set_density(&mut self, density: crate::theme::Density, cx: &mut Context<Self>) {
        match crate::theme::set_density(density, cx) {
            Ok(()) => self.error = None,
            Err(error) => {
                self.error = Some(say!("密度を保存できませんでした。{error}", error).into())
            }
        }
        cx.notify();
    }

    pub fn set_text_zoom(&mut self, zoom: crate::theme::TextZoom, cx: &mut Context<Self>) {
        match crate::theme::set_text_zoom(zoom, cx) {
            Ok(()) => self.error = None,
            Err(error) => {
                self.error = Some(say!("文字の大きさを保存できませんでした。{error}", error).into())
            }
        }
        cx.notify();
    }

    pub fn set_language(&mut self, code: Option<&str>, cx: &mut Context<Self>) {
        match crate::language::choose(code, cx) {
            Ok(()) => self.error = None,
            Err(error) => {
                self.error = Some(say!("言語を保存できませんでした。{error}", error).into())
            }
        }
        cx.notify();
    }

    pub fn set_due_format(&mut self, format: malakt_core::view::DueFormat, cx: &mut Context<Self>) {
        match crate::theme::set_due_format(format, cx) {
            Ok(()) => self.error = None,
            Err(error) => {
                self.error = Some(say!("期限の表示を保存できませんでした。{error}", error).into())
            }
        }
        cx.notify();
    }

    pub fn set_chat_time(&mut self, kind: malakt_core::view::ChatTime, cx: &mut Context<Self>) {
        match crate::theme::set_chat_time(kind, cx) {
            Ok(()) => self.error = None,
            Err(error) => {
                self.error = Some(say!("発言の時間を保存できませんでした。{error}", error).into())
            }
        }
        cx.notify();
    }

    pub fn set_feel(&mut self, feel: crate::theme::Feel, cx: &mut Context<Self>) {
        match crate::theme::set_feel(feel, cx) {
            Ok(()) => self.error = None,
            Err(error) => {
                self.error = Some(say!("ホバーの設定を保存できませんでした。{error}", error).into())
            }
        }
        cx.notify();
    }

    pub fn show_settings_page(
        &mut self,
        page: SettingsPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let first = self
            .customize_sections(cx)
            .into_iter()
            .find(|section| section.page() == page)
            .unwrap_or_else(|| page.sections().next().unwrap());
        self.show_appearance_section(first, window, cx);
    }

    pub fn show_appearance_section(
        &mut self,
        section: CustomizeSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let searching = !self.inputs.customize_search.read(cx).value().is_empty();
        self.appearance_section = section;
        self.appearance_pinned = true;
        if searching {
            self.inputs
                .customize_search
                .update(cx, |s, cx| s.set_value("", window, cx));
            self.preview_pick = None;
        }
        self.scroll_to_section(section, cx);
        self.redraw_settings(cx);
    }

    pub(crate) fn scroll_to_section(&mut self, section: CustomizeSection, cx: &App) {
        if let Some(ix) = self
            .customize_sections(cx)
            .into_iter()
            .position(|shown| shown == section)
        {
            self.appearance_scroll.scroll_to(gpui_kit::ListOffset {
                item_ix: ix,
                offset_in_item: gpui_kit::px(0.),
            });
        }
        self.settings_target.set(Some(section));
    }

    pub fn settings_section_bounds(&self, cx: &App) -> Vec<(CustomizeSection, Pixels, Pixels)> {
        let shown = self.customize_sections(cx);
        let heights = self.appearance_scroll.item_heights();
        if heights.len() != shown.len() {
            return Vec::new();
        }
        let mut top = Pixels::ZERO;
        shown
            .into_iter()
            .zip(heights)
            .map(|(section, height)| {
                let bottom = top + height.unwrap_or_default();
                let bounds = (section, top, bottom);
                top = bottom;
                bounds
            })
            .collect()
    }

    pub fn settings_sections_drawn(&self) -> u64 {
        self.appearance_drawn.get()
    }

    pub fn preview_hover(&mut self, pick: PreviewPick, on: bool, cx: &mut Context<Self>) {
        if on {
            self.preview_pick = Some(pick);
        } else if self.preview_pick == Some(pick) {
            self.preview_pick = None;
        } else {
            return;
        }
        self.redraw_settings_preview(cx);
    }

    pub fn apply_preset(
        &mut self,
        preset: &crate::theme::Preset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match crate::theme::apply_preset(preset, window, cx) {
            Ok(()) => self.error = None,
            Err(error) => self.error = Some(error.into()),
        }
        self.sync_color_pickers(window, cx);
        cx.notify();
    }

    pub fn apply_layout(
        &mut self,
        layout: &crate::theme::Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match crate::theme::apply_layout(layout, cx) {
            Ok(()) => self.error = None,
            Err(error) => {
                self.error = Some(
                    say!(
                        "レイアウト「{name}」を保存できませんでした。{error}",
                        name = layout.name,
                        error
                    )
                    .into(),
                )
            }
        }
        if layout
            .chat
            .is_some_and(|wanted| wanted != self.ai_docked(cx))
        {
            self.toggle_ai(window, cx);
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub fn save_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut made = crate::theme::current("", cx);
        let saved = self.change_presets(cx, |presets| {
            made.name = (1..)
                .map(|n| format!("{} {n}", tell(NEW_PRESET_NAME)))
                .find(|name| presets.iter().all(|p| &p.name != name))
                .expect("使っていない番号がある");
            presets.push(made);
        });
        if saved {
            self.rename_preset(self.own_presets.len() - 1, window, cx);
        }
    }

    pub fn rename_preset(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preset) = self.own_presets.get(ix) else {
            return;
        };
        let name = preset.name.clone();
        self.inputs.preset_name.update(cx, |s, cx| {
            s.set_value(name, window, cx);
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.preset_naming = Some(ix);
        cx.notify();
    }

    pub fn save_preset_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.preset_naming else {
            return;
        };
        let name = self.inputs.preset_name.read(cx).value().trim().to_owned();
        let preset = self.own_presets.get(ix).cloned();
        if let Some(preset) = preset.filter(|p| !name.is_empty() && p.name != name) {
            let saved = self.change_presets(cx, |presets| {
                if let Some(found) = presets.iter_mut().find(|p| **p == preset) {
                    found.name = name;
                }
            });
            if !saved {
                return;
            }
        }
        self.preset_naming = None;
        self.leave_input(&self.inputs.preset_name.clone(), window, cx);
        cx.notify();
    }

    pub fn delete_preset(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(preset) = self.own_presets.get(ix).cloned() else {
            return;
        };
        self.preset_naming = None;
        self.change_presets(cx, |presets| {
            if let Some(ix) = presets.iter().position(|p| *p == preset) {
                presets.remove(ix);
            }
        });
    }

    fn change_presets(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Vec<crate::theme::Preset>),
    ) -> bool {
        let mut presets = match crate::theme::own_presets(cx) {
            Ok(presets) => presets,
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
                return false;
            }
        };
        change(&mut presets);
        let saved = crate::theme::set_own_presets(&presets, cx);
        cx.notify();
        match saved {
            Ok(()) => {
                self.own_presets = presets;
                self.error = None;
                true
            }
            Err(error) => {
                self.error = Some(error.into());
                false
            }
        }
    }

    pub(crate) fn sync_color_pickers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (slot, picker) in crate::theme::Slot::ALL.into_iter().zip(&self.color_pickers) {
            let color = crate::theme::shown(slot, cx);
            picker.update(cx, |picker, cx| {
                picker.set_value(crate::theme::hsla_of(color), window, cx)
            });
        }
        let (clear, blur) = (crate::theme::clear(cx), crate::theme::blur(cx));
        self.clear_slider
            .update(cx, |s, cx| s.set_value(f32::from(clear), window, cx));
        self.blur_slider
            .update(cx, |s, cx| s.set_value(f32::from(blur), window, cx));
    }

    pub fn open_scene_picker(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.sub_modal = Some(SubModal::Scene);
        cx.notify();
    }

    pub fn set_scene(
        &mut self,
        scene: crate::theme::Scene,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match crate::theme::set_scene(scene, cx) {
            Ok(()) => self.error = None,
            Err(error) => self.error = Some(error.into()),
        }
        self.sync_color_pickers(window, cx);
        cx.notify();
    }

    pub fn pick_scene_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(say!("背景の画像").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.set_scene(crate::theme::Scene::File(path), window, cx)
            });
        })
        .detach();
    }

    pub fn set_floating(&mut self, on: bool, cx: &mut Context<Self>) {
        match crate::theme::set_floating(on, cx) {
            Ok(()) => self.error = None,
            Err(error) => {
                self.error =
                    Some(say!("パネルの出し方を保存できませんでした。{error}", error).into())
            }
        }
        cx.notify();
    }

    pub fn set_cards(&mut self, on: bool, cx: &mut Context<Self>) {
        match crate::theme::set_cards(on, cx) {
            Ok(()) => self.error = None,
            Err(error) => {
                self.error =
                    Some(say!("一覧の表示のしかたを保存できませんでした。{error}", error).into())
            }
        }
        cx.notify();
    }

    pub fn open_font_picker(&mut self, mono: bool, window: &mut Window, cx: &mut Context<Self>) {
        crate::fonts::forget_installed(cx);
        self.fonts = crate::theme::fonts(cx);
        self.font_drag = None;
        self.inputs.font_search.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        self.font_scroll.scroll_to_item(0, ScrollStrategy::Top);
        self.sub_modal = Some(if mono {
            SubModal::MonoFont
        } else {
            SubModal::Font
        });
        cx.notify();
    }

    pub fn font_list(&self, mono: bool, cx: &App) -> Vec<String> {
        if mono {
            crate::fonts::mono_list(cx)
        } else {
            crate::fonts::ui_list(cx)
        }
    }

    pub fn set_font_list(&mut self, mono: bool, list: Vec<String>, cx: &mut Context<Self>) {
        let list = crate::theme::tidy_fonts(&list);
        if list.is_empty() {
            return;
        }
        let saved = if mono {
            let standard = list == crate::fonts::default_mono(cx);
            crate::theme::set_mono_fonts((!standard).then_some(list.as_slice()), cx)
        } else {
            crate::theme::set_fonts(&list, cx)
        };
        match saved {
            Ok(()) => self.error = None,
            Err(error) => {
                self.error = Some(say!("フォントを保存できませんでした。{error}", error).into())
            }
        }
        cx.notify();
    }

    pub fn toggle_font(&mut self, mono: bool, name: &str, cx: &mut Context<Self>) {
        let mut list = self.font_list(mono, cx);
        match list.iter().position(|have| have == name) {
            Some(ix) => {
                if list.len() == 1 {
                    return;
                }
                list.remove(ix);
            }
            None => list.push(name.to_owned()),
        }
        self.set_font_list(mono, list, cx);
    }

    pub fn remove_font(&mut self, mono: bool, ix: usize, cx: &mut Context<Self>) {
        let mut list = self.font_list(mono, cx);
        if ix < list.len() && list.len() > 1 {
            list.remove(ix);
            self.set_font_list(mono, list, cx);
        }
    }

    pub fn move_font(&mut self, mono: bool, from: usize, to: usize, cx: &mut Context<Self>) {
        let mut list = self.font_list(mono, cx);
        if from >= list.len() || to >= list.len() || from == to {
            return;
        }
        let moved = list.remove(from);
        list.insert(to, moved);
        self.set_font_list(mono, list, cx);
    }

    pub fn reset_fonts(&mut self, mono: bool, cx: &mut Context<Self>) {
        let saved = if mono {
            crate::theme::set_mono_fonts(None, cx)
        } else {
            crate::theme::set_fonts(&[], cx)
        };
        match saved {
            Ok(()) => self.error = None,
            Err(error) => {
                self.error = Some(say!("フォントを保存できませんでした。{error}", error).into())
            }
        }
        cx.notify();
    }

    pub fn finish_font_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.font_drag.take() else {
            return;
        };
        if let Some(to) = drag.over.filter(|_| drag.moved) {
            self.move_font(drag.mono, drag.from, to, cx);
        }
        cx.notify();
    }

    pub fn found_fonts(&self, cx: &App) -> Vec<String> {
        let query = self.inputs.font_search.read(cx).value().to_lowercase();
        self.fonts
            .iter()
            .filter(|name| name.to_lowercase().contains(query.trim()))
            .cloned()
            .collect()
    }

    pub fn set_color(
        &mut self,
        slot: crate::theme::Slot,
        color: Option<crate::theme::Color>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match crate::theme::set_color(slot, color, cx) {
            Ok(()) => self.error = None,
            Err(error) => {
                self.error = Some(
                    say!(
                        "{name}の色を保存できませんでした。{error}",
                        name = slot.label(),
                        error
                    )
                    .into(),
                )
            }
        }
        self.sync_color_pickers(window, cx);
        cx.notify();
    }

    pub fn open_people(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_appearance(window, cx);
        self.person_naming = None;
        self.show_appearance_section(CustomizeSection::People, window, cx);
        self.reveal_list(SettingKey::People);
    }

    fn load_sidebar_width(&mut self, cx: &App) {
        let saved = self.db.read(cx).store.setting(SIDEBAR_WIDTH_SETTING);
        if let Ok(Some(saved)) = saved {
            if let Ok(width) = saved.parse::<f32>() {
                self.sidebar_width = width.clamp(SIDEBAR_MIN, SIDEBAR_MAX);
            }
        }
    }

    pub fn drag_sidebar(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = width.clamp(SIDEBAR_MIN, SIDEBAR_MAX).round();
        if width != self.sidebar_width {
            self.sidebar_width = width;
            cx.notify();
        }
    }

    pub fn finish_sidebar_drag(&mut self, cx: &mut Context<Self>) {
        if !self.sidebar_resizing {
            return;
        }
        self.sidebar_resizing = false;
        let width = self.sidebar_width.to_string();
        self.write(cx, |s| s.set_setting(SIDEBAR_WIDTH_SETTING, Some(&width)));
        cx.notify();
    }

    pub fn set_sidebar_width(&mut self, width: f32, cx: &mut Context<Self>) {
        self.sidebar_width = width.clamp(SIDEBAR_MIN, SIDEBAR_MAX).round();
        self.sidebar_resizing = true;
        self.finish_sidebar_drag(cx);
    }

    pub fn set_panel_width(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = width.clamp(PANEL_MIN, PANEL_MAX).round();
        self.panel_width = width;
        self.panel_resize = Some((0., width));
        self.finish_panel_resize(cx);
    }

    pub fn reset_sidebar_width(&mut self, cx: &mut Context<Self>) {
        self.sidebar_width = SIDEBAR_WIDTH;
        self.sidebar_resizing = true;
        self.finish_sidebar_drag(cx);
    }

    fn load_panel_width(&mut self, cx: &App) {
        let saved = self.db.read(cx).store.setting(PANEL_WIDTH_SETTING);
        if let Ok(Some(saved)) = saved {
            if let Ok(width) = saved.parse::<f32>() {
                self.panel_width = width.clamp(PANEL_MIN, PANEL_MAX);
            }
        }
    }

    pub fn start_panel_resize(&mut self, x: f32, cx: &mut Context<Self>) {
        self.task_drag = None;
        self.panel_resize = Some((x, self.panel_width));
        cx.notify();
    }

    pub fn drag_panel(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some((start_x, start_width)) = self.panel_resize else {
            return;
        };
        let width = (start_width - (x - start_x) / crate::UI_SCALE)
            .clamp(PANEL_MIN, PANEL_MAX)
            .round();
        if width != self.panel_width {
            self.panel_width = width;
            cx.notify();
        }
    }

    pub fn finish_panel_resize(&mut self, cx: &mut Context<Self>) {
        if self.panel_resize.take().is_none() {
            return;
        }
        let width = self.panel_width.to_string();
        self.write(cx, |s| s.set_setting(PANEL_WIDTH_SETTING, Some(&width)));
        cx.notify();
    }

    pub fn reset_panel_width(&mut self, cx: &mut Context<Self>) {
        self.panel_width = PANEL_WIDTH;
        self.panel_resize = Some((0., PANEL_WIDTH));
        self.finish_panel_resize(cx);
    }

    pub fn copy_task_link(&mut self, id: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(malakt_core::tasklink::url(id)));
        cx.notify();
    }

    pub fn copy_comment_link(&mut self, id: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(malakt_core::commentlink::url(id)));
        cx.notify();
    }

    pub fn open_comment(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let comment = match self.db.read(cx).store.comment(id) {
            Ok(comment) => comment,
            Err(error) => {
                self.error = Some(say!("コメントを開けませんでした: {error}", error).into());
                cx.notify();
                return;
            }
        };
        self.open_panel(&comment.task_id, window, cx);
        if self.panel.as_deref() != Some(comment.task_id.as_str()) {
            return;
        }
        self.expanded_threads.insert(
            comment
                .reply_to
                .clone()
                .unwrap_or_else(|| comment.id.clone()),
        );
        let clear = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COMMENT_FOCUS_LIFE).await;
            let _ = this.update(cx, |this, cx| {
                this.comment_focus = None;
                cx.notify();
            });
        });
        self.comment_focus = Some(CommentFocus {
            id: comment.id,
            scroll: Rc::new(Cell::new(true)),
            _clear: clear,
        });
        cx.notify();
    }

    pub fn copy_workspace_link(&mut self, id: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(malakt_core::wslink::url(id)));
        cx.notify();
    }

    fn load_columns(&mut self, cx: &App) {
        if let Ok(Some(saved)) = self.db.read(cx).store.setting(COLUMNS_SETTING) {
            self.columns = parse_columns(&saved);
        }
    }

    pub(crate) fn change_columns(
        &mut self,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Vec<TableColumn>) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut shown = self.columns.clone();
        change(&mut shown)?;
        let saved = self.db.read(cx).store.setting(COLUMNS_SETTING);
        let mut saved = parse_columns(&saved.map_err(|e| e.to_string())?.unwrap_or_default());
        change(&mut saved)?;
        self.columns = shown;
        let saved = format_columns(&saved);
        self.write(cx, |s| s.set_setting(COLUMNS_SETTING, Some(&saved)));
        cx.notify();
        Ok(())
    }

    fn change_column(
        &mut self,
        column: Column,
        cx: &mut Context<Self>,
        change: impl Fn(&mut TableColumn),
    ) {
        let changed = self.change_columns(cx, |columns| {
            columns
                .iter_mut()
                .filter(|c| c.column == column)
                .for_each(&change);
            Ok(())
        });
        if let Err(error) = changed {
            self.error = Some(error.into());
            cx.notify();
        }
    }

    pub fn column_width(&self, column: Column) -> f32 {
        self.columns
            .iter()
            .find(|c| c.column == column)
            .map_or(column.default_width(), |c| c.width)
    }

    pub fn shown_columns(&self) -> impl Iterator<Item = &TableColumn> {
        let mut room = self.list_width - TABLE_FIXED - TITLE_MIN;
        self.columns.iter().filter(|c| !c.hidden).filter(move |c| {
            room -= c.width + COLUMN_GAP;
            room >= 0.
        })
    }

    pub(crate) fn shown_plugin_columns(&self, cx: &App) -> Vec<crate::plugin_views::ShownColumn> {
        let mut room = self.list_width
            - TABLE_FIXED
            - TITLE_MIN
            - self
                .shown_columns()
                .map(|c| c.width + COLUMN_GAP)
                .sum::<f32>();
        self.plugin_columns(cx)
            .into_iter()
            .take_while(|_| {
                room -= crate::plugin_views::COLUMN_WIDTH + COLUMN_GAP;
                room >= 0.
            })
            .collect()
    }

    pub fn start_column_resize(&mut self, column: Column, x: f32, cx: &mut Context<Self>) {
        if let Some(c) = self.columns.iter().find(|c| c.column == column) {
            self.column_resize = Some((column, x, c.width));
            cx.notify();
        }
    }

    pub fn drag_column(&mut self, x: f32, cx: &mut Context<Self>) {
        let Some((column, start_x, start_width)) = self.column_resize else {
            return;
        };
        let width = (start_width - (x - start_x) / crate::UI_SCALE)
            .clamp(COLUMN_MIN, COLUMN_MAX)
            .round();
        if let Some(c) = self.columns.iter_mut().find(|c| c.column == column) {
            if c.width != width {
                c.width = width;
                cx.notify();
            }
        }
    }

    pub fn finish_column_resize(&mut self, cx: &mut Context<Self>) {
        if let Some((column, ..)) = self.column_resize.take() {
            let width = self.column_width(column);
            self.change_column(column, cx, |c| c.width = width);
        }
    }

    pub fn reset_column_width(&mut self, column: Column, cx: &mut Context<Self>) {
        self.column_resize = None;
        self.change_column(column, cx, |c| c.width = column.default_width());
    }

    pub fn toggle_column(&mut self, column: Column, cx: &mut Context<Self>) {
        let shown = self.columns.iter().find(|c| c.column == column);
        let hidden = shown.is_some_and(|c| !c.hidden);
        self.change_column(column, cx, |c| c.hidden = hidden);
    }

    pub fn move_column(&mut self, column: Column, target: Column, cx: &mut Context<Self>) {
        if column == target {
            return;
        }
        let moved = self.change_columns(cx, |columns| {
            let from = columns.iter().position(|c| c.column == column);
            let to = columns.iter().position(|c| c.column == target);
            if let (Some(from), Some(to)) = (from, to) {
                let moved = columns.remove(from);
                columns.insert(to, moved);
            }
            Ok(())
        });
        if let Err(error) = moved {
            self.error = Some(error.into());
            cx.notify();
        }
    }

    pub fn finish_column_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.column_drag.take() {
            if let Some(target) = drag.over.filter(|_| drag.moved) {
                self.move_column(drag.column, target, cx);
            }
            cx.notify();
        }
    }

    pub fn column_sorted(&self, column: Option<Column>) -> Option<bool> {
        let sort = column_sort(column);
        (sort == self.query.sort).then_some(self.query.descending != sort.starts_from_the_largest())
    }

    pub fn toggle_column_menu(
        &mut self,
        column: Option<Column>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .column_menu
            .take()
            .is_some_and(|open| open.column == column)
        {
            cx.notify();
            return;
        }
        let sort = column_sort(column);
        let flip = sort.starts_from_the_largest();
        let current = self.column_sorted(column);
        let columns: Vec<(Column, bool)> =
            self.columns.iter().map(|c| (c.column, c.hidden)).collect();
        let due_format = crate::theme::due_format(cx);
        let view = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |mut menu, _, _| {
            menu = menu.scrollable(true);
            for (text, descending) in [
                (say!("昇順で並べ替え"), false),
                (say!("降順で並べ替え"), true),
            ] {
                let view = view.clone();
                menu = menu.item(
                    PopupMenuItem::new(text)
                        .checked(current == Some(descending))
                        .on_click(move |_, _, cx| {
                            let _ = view
                                .update(cx, |this, cx| this.sort_by(sort, descending != flip, cx));
                        }),
                );
            }
            menu = menu.separator();
            if column == Some(Column::Due) {
                menu = due_format_items(menu, &view, due_format).separator();
            }
            if let Some(column) = column {
                let view = view.clone();
                menu = menu
                    .item(
                        PopupMenuItem::new(say!("この列を隠す")).on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| this.toggle_column(column, cx));
                        }),
                    )
                    .separator();
            }
            for (other, hidden) in columns.iter().copied() {
                let view = view.clone();
                menu = menu.item(PopupMenuItem::new(other.label()).checked(!hidden).on_click(
                    move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| this.toggle_column(other, cx));
                    },
                ));
            }
            menu
        });
        let closed = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, window, cx| {
            this.column_menu = None;
            this.focus.focus(window, cx);
            cx.notify();
        });
        menu.focus_handle(cx).focus(window, cx);
        self.column_menu = Some(ColumnMenu {
            column,
            menu,
            _closed: closed,
        });
        cx.notify();
    }

    pub fn sort_by_column(&mut self, column: Option<Column>, cx: &mut Context<Self>) {
        let sort = column_sort(column);
        let flip = sort.starts_from_the_largest();
        let descending = self.column_sorted(column) == Some(false);
        if self.column_menu.take().is_some() {
            cx.notify();
        }
        self.query.sort = sort;
        self.query.descending = descending != flip;
        self.sort_turns += 1;
        self.reload(cx);
    }

    pub fn sort_by(&mut self, sort: view::Sort, descending: bool, cx: &mut Context<Self>) {
        if self.query.sort == sort && self.query.descending == descending {
            self.query.sort = view::Sort::default();
            self.query.descending = false;
        } else {
            self.query.sort = sort;
            self.query.descending = descending;
        }
        self.reload(cx);
    }

    pub fn lock_enabled(&self, cx: &App) -> bool {
        lock::is_enabled(&self.db.read(cx).store).unwrap_or(false)
    }

    pub fn verifying(&self, cx: &App) -> bool {
        self.db.read(cx).verifying
    }

    pub(crate) fn with_passkey(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let verify = cx.global::<Passkey>().0.clone();
        let request = passkey::Request {
            app: crate::APP_NAME.into(),
            action: action.into(),
            window: passkey::native_window(window),
        };
        if !crate::db::begin_verifying(cx) {
            return;
        }
        self.error = None;
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { verify(request) }).await;
            cx.update(crate::db::end_verifying);
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => done(this, cx),
                    Err(failure) => this.error = Some(failure.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn request_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.unlocked(cx) {
            return;
        }
        self.with_passkey(say!("ロックを解除"), window, cx, |_, cx| {
            crate::db::unlock(cx)
        });
    }

    pub fn enable_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.with_passkey(
            say!("ロックを有効にする"),
            window,
            cx,
            |this, cx| {
                if this.write(cx, lock::enable).is_some() {
                    crate::db::sync_open_mark(cx);
                }
            },
        );
    }

    pub fn open_lock_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_appearance(window, cx);
        self.error = None;
        self.show_appearance_section(CustomizeSection::Lock, window, cx);
    }

    pub fn auto_lock(&self, cx: &App) -> Option<u32> {
        lock::auto_after(&self.db.read(cx).store).ok().flatten()
    }

    pub fn locked_notices(&self, cx: &App) -> lock::LockedNotices {
        lock::locked_notices(&self.db.read(cx).store).unwrap_or_default()
    }

    pub fn set_auto_lock(&mut self, minutes: Option<u32>, cx: &mut Context<Self>) -> bool {
        let saved = self
            .write(cx, |s| lock::set_auto_after(s, minutes))
            .is_some();
        if saved {
            crate::db::note_input(cx);
        }
        cx.notify();
        saved
    }

    pub fn done_notices(&self, cx: &App) -> malakt_core::done_notice::DoneNotices {
        self.db.read(cx).store.done_notices().unwrap_or_default()
    }

    pub fn set_done_notices(
        &mut self,
        notices: &malakt_core::done_notice::DoneNotices,
        cx: &mut Context<Self>,
    ) -> bool {
        let saved = self.write(cx, |s| s.set_done_notices(notices)).is_some();
        cx.notify();
        saved
    }

    pub fn toggle_done_role(&mut self, role: malakt_core::Role, cx: &mut Context<Self>) -> bool {
        let mut notices = self.done_notices(cx);
        let roles = if notices.roles.contains(role) {
            notices.roles.without(role)
        } else {
            notices.roles.with(role)
        };
        if roles.is_empty() {
            return false;
        }
        notices.roles = roles;
        self.set_done_notices(&notices, cx)
    }

    pub fn toggle_done_person(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let mut notices = self.done_notices(cx);
        toggle_id(&mut notices.muted_people, id);
        self.set_done_notices(&notices, cx)
    }

    pub fn toggle_done_workspace(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let mut notices = self.done_notices(cx);
        toggle_id(&mut notices.muted_workspaces, id);
        self.set_done_notices(&notices, cx)
    }

    pub fn open_done_picker(&mut self, people: bool, cx: &mut Context<Self>) {
        self.sub_modal = Some(if people {
            SubModal::DonePeople
        } else {
            SubModal::DoneWorkspaces
        });
        cx.notify();
    }

    pub fn due_alert_standard(&self, cx: &App) -> alert::Standard {
        self.db
            .read(cx)
            .store
            .due_alert_standard()
            .unwrap_or_default()
    }

    pub fn toggle_due_alert_timed(&mut self, minutes: u32, cx: &mut Context<Self>) -> bool {
        let mut values = self.due_alert_standard(cx).timed;
        toggle_value(&mut values, minutes);
        self.set_due_alert_timed(&values, cx)
    }

    pub fn set_due_alert_timed(&mut self, values: &[u32], cx: &mut Context<Self>) -> bool {
        let saved = self.write(cx, |s| s.set_due_alert_timed(values)).is_some();
        cx.notify();
        saved
    }

    pub fn toggle_due_alert_date(&mut self, days: u32, cx: &mut Context<Self>) -> bool {
        let mut values = self.due_alert_standard(cx).date;
        toggle_value(&mut values, days);
        self.set_due_alert_date(&values, cx)
    }

    pub fn set_due_alert_date(&mut self, values: &[u32], cx: &mut Context<Self>) -> bool {
        let saved = self.write(cx, |s| s.set_due_alert_date(values)).is_some();
        cx.notify();
        saved
    }

    pub fn set_due_alert_hour(&mut self, hour: u32, cx: &mut Context<Self>) -> bool {
        let saved = self.write(cx, |s| s.set_due_alert_hour(hour)).is_some();
        cx.notify();
        saved
    }

    pub fn task_alerts(&self, task_id: &str, cx: &App) -> alert::TaskAlerts {
        self.db
            .read(cx)
            .store
            .task_alerts(task_id)
            .unwrap_or_else(|_| alert::TaskAlerts {
                task_id: task_id.to_owned(),
                ..Default::default()
            })
    }

    pub fn toggle_task_alert(
        &mut self,
        task_id: &str,
        timed: bool,
        value: u32,
        cx: &mut Context<Self>,
    ) -> bool {
        self.set_task_alert(task_id, timed, Some(value), cx)
    }

    pub fn reset_task_alerts(
        &mut self,
        task_id: &str,
        timed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        self.set_task_alert(task_id, timed, None, cx)
    }

    fn set_task_alert(
        &mut self,
        task_id: &str,
        timed: bool,
        value: Option<u32>,
        cx: &mut Context<Self>,
    ) -> bool {
        let act = Act::Alert {
            id: task_id.to_owned(),
            timed,
            value,
        };
        let saved = self.act(act, cx).is_some();
        cx.notify();
        saved
    }

    pub fn lock_screen_bot(&self, cx: &App) -> bool {
        lock::shows_bot(&self.db.read(cx).store).unwrap_or(true)
    }

    pub fn set_lock_screen_bot(&mut self, shows: bool, cx: &mut Context<Self>) -> bool {
        let saved = self.write(cx, |s| lock::set_shows_bot(s, shows)).is_some();
        cx.notify();
        saved
    }

    pub fn set_locked_notices(
        &mut self,
        notices: lock::LockedNotices,
        cx: &mut Context<Self>,
    ) -> bool {
        let saved = self
            .write(cx, |s| lock::set_locked_notices(s, notices))
            .is_some();
        cx.notify();
        saved
    }

    pub fn disable_lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.with_passkey(
            say!("ロックを無効にする"),
            window,
            cx,
            |this, cx| {
                if this.write(cx, lock::disable).is_some() {
                    crate::db::sync_open_mark(cx);
                }
            },
        );
    }

    pub fn open_ticket_dialog(&mut self, task_id: &str, cx: &mut Context<Self>) {
        self.ticket_person = self.self_id.clone();
        self.issued_ticket = None;
        self.error = None;
        self.modal = Modal::Ticket(task_id.to_owned());
        cx.notify();
    }

    pub fn issue_ticket(&mut self, cx: &mut Context<Self>) {
        let Modal::Ticket(task_id) = self.modal.clone() else {
            return;
        };
        let person = self.ticket_person.clone();
        self.issued_ticket = self.write(cx, |s| s.issue_ticket(&task_id, person.as_deref()));
    }

    pub fn copy_ticket(&mut self, cx: &mut Context<Self>) {
        if let Some(ticket) = &self.issued_ticket {
            cx.write_to_clipboard(ClipboardItem::new_string(ticket.secret.clone()));
            cx.notify();
        }
    }

    pub fn revoke_tickets(&mut self, cx: &mut Context<Self>) {
        let Modal::Ticket(task_id) = self.modal.clone() else {
            return;
        };
        if self.write(cx, |s| s.revoke_tickets(&task_id)).is_some() {
            self.issued_ticket = None;
        }
    }

    pub fn active_tickets(&self, task_id: &str, cx: &App) -> usize {
        self.db
            .read(cx)
            .store
            .active_ticket_count(task_id)
            .unwrap_or(0)
    }

    pub fn toggle_reminders(&mut self, cx: &mut Context<Self>) {
        let on = !crate::reminders::enabled(cx);
        match crate::reminders::set_enabled(on, cx) {
            Ok(()) => self.error = None,
            Err(error) => {
                self.error = Some(say!("設定を保存できませんでした。{error}", error).into())
            }
        }
        cx.notify();
    }

    pub fn toggle_autostart(&mut self, cx: &mut Context<Self>) {
        self.error = crate::autostart::toggle(cx).err().map(Into::into);
        cx.notify();
    }

    pub fn toggle_auto_update(&mut self, cx: &mut Context<Self>) {
        let on = !crate::update::enabled(cx);
        self.error = crate::update::set_enabled(on, cx).err().map(Into::into);
        cx.notify();
    }

    pub fn toggle_early_update(&mut self, cx: &mut Context<Self>) {
        let on = !crate::update::early(cx);
        self.error = crate::update::set_early(on, cx).err().map(Into::into);
        cx.notify();
    }

    pub fn toggle_smart_update(&mut self, cx: &mut Context<Self>) {
        let on = !crate::update::smart(cx);
        self.error = crate::update::set_smart(on, cx).err().map(Into::into);
        cx.notify();
    }

    pub fn update_now(&mut self, cx: &mut Context<Self>) {
        self.error = crate::update::install_and_restart(cx).err().map(Into::into);
        cx.notify();
    }

    fn tell_board(&self, cmd: crate::faults::Cmd, cx: &mut Context<Self>) {
        let board = crate::faults::shared(cx);
        cx.defer(move |cx| board.update(cx, |board, cx| board.send(cmd, cx)));
    }

    fn take_seat(&mut self, cx: &mut Context<Self>) {
        if self.seated || self.embedded {
            return;
        }
        self.seated = true;
        let seat = self.seat.clone();
        cx.on_release(|this, cx| {
            let seat = this.seat.clone();
            crate::faults::shared(cx).update(cx, |board, cx| {
                board.send(crate::faults::Cmd::Leave { seat }, cx)
            });
        })
        .detach();
        self.tell_board(crate::faults::Cmd::Join { seat }, cx);
    }

    pub fn shown_faults(&self) -> Vec<SharedString> {
        self.board_cards
            .iter()
            .map(|card| SharedString::from(card.text.clone()))
            .chain(self.faults.iter().cloned())
            .collect()
    }

    pub fn hold_fault(&mut self, cx: &mut Context<Self>) {
        self.take_seat(cx);
        if let Some(error) = &self.error {
            if self.fault_seen != Some((error.as_ptr() as usize, error.len())) {
                let own = SharedString::from(error.to_string());
                self.fault_seen = Some((own.as_ptr() as usize, own.len()));
                self.error = Some(own.clone());
                self.faults.retain(|fault| fault != &own);
                self.faults.push(own.clone());
                self.unrecorded_faults.push(own);
            }
        } else {
            self.fault_seen = None;
        }
        if self.unrecorded_faults.is_empty() || !self.unlocked(cx) {
            return;
        }
        let texts = std::mem::take(&mut self.unrecorded_faults);
        let db = self.db.clone();
        cx.defer(move |cx| crate::db::record_faults(&db, &texts, cx));
    }

    pub fn close_faults(&mut self, cx: &mut Context<Self>) {
        if !self.board_cards.is_empty() {
            self.board_cards.clear();
            self.tell_board(crate::faults::Cmd::Close, cx);
        }
        self.faults.clear();
        self.faults_open = false;
        self.fault_seen = None;
        self.error = None;
        cx.notify();
    }

    pub fn deliver_notices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let unlocked = self.unlocked(cx);
        if unlocked {
            if let Some(id) = self.open_after_unlock.take() {
                self.open_notice(&id, window, cx);
            }
        }
        if self.db.read(cx).is_remote() {
            return;
        }
        let shown = if unlocked {
            None
        } else {
            Some(lock::locked_notices(&self.db.read(cx).store).unwrap_or_default())
        };
        let now = crate::db::unix_now();
        let (pending, changed) = self.db.update(cx, |db, cx| {
            let (pending, made) = db.take_notices(now);
            if made {
                cx.notify();
            }
            (pending, made)
        });
        if changed || !pending.is_empty() {
            self.reload(cx);
        }
        for notice in pending {
            let view = cx.entity().downgrade();
            let id = notice.id.clone();
            let title = match shown {
                Some(lock::LockedNotices::Hidden) => {
                    malakt_words::tell(malakt_core::notice::HIDDEN_NOTICE).to_owned()
                }
                _ => notice.headline(),
            };
            let mut note = gpui_kit::component::notification::Notification::new()
                .id1::<Notice>(SharedString::from(notice.id.clone()))
                .title(title)
                .system()
                .on_click(move |_, window, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.unlocked(cx) {
                            this.open_notice(&id, window, cx);
                        } else {
                            this.open_after_unlock = Some(id.clone());
                            this.request_unlock(window, cx);
                        }
                    });
                });
            if shown.is_none() && !notice.excerpt.is_empty() {
                note = note.message(notice.excerpt.clone());
            }
            window.push_notification(note, cx);
        }
    }

    pub fn open_notice(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((kind, task_id, chat)) = self
            .notices
            .iter()
            .find(|n| n.id == id)
            .map(|n| (n.kind, n.task_id.clone(), n.chat_id.clone()))
        else {
            return;
        };
        self.write(cx, |s| s.mark_notice_read(id));
        if kind == malakt_core::notice::NoticeKind::Fault {
            self.opened_notice = (self.opened_notice.as_deref() != Some(id)).then(|| id.to_owned());
            cx.notify();
            return;
        }
        self.modal = Modal::None;
        if kind == malakt_core::notice::NoticeKind::BotCheckIn {
            if let Some(chat) = chat.filter(|chat| !chat.is_empty()) {
                self.ai_session
                    .update(cx, |s, cx| s.open_check_in(&chat, cx));
            }
            self.show_chat_input(window, cx);
            cx.notify();
            return;
        }
        let Some(task_id) = task_id else {
            if matches!(
                kind,
                malakt_core::notice::NoticeKind::Missed | malakt_core::notice::NoticeKind::Fault
            ) {
                cx.notify();
                return;
            }
            let action: Box<dyn Action> = match kind {
                malakt_core::notice::NoticeKind::Pomodoro => {
                    Box::new(crate::pomodoro::OpenPomodoro)
                }
                _ => Box::new(crate::timer::OpenTimer),
            };
            window.dispatch_action(action, cx);
            cx.notify();
            return;
        };
        let tab = self
            .db
            .read(cx)
            .store
            .task(&task_id)
            .map(|t| view::tab_of(&t, self.self_id.as_deref()));
        self.query.tab = tab.unwrap_or(view::Tab::Closed);
        self.go(Nav::All, cx);
        self.open_panel(&task_id, window, cx);
    }

    fn read_shown_task_notices(&mut self, cx: &mut Context<Self>) {
        let shown = self.detail.as_ref().map(|d| d.task.id.clone());
        if shown == self.notices_read_for {
            let answered = shown.filter(|id| {
                self.notices.iter().any(|n| {
                    n.is_unread()
                        && n.kind == malakt_core::notice::NoticeKind::BotCheckIn
                        && n.task_id.as_ref() == Some(id)
                })
            });
            if let Some(id) = answered {
                if let Err(error) =
                    crate::db::mark_read(&self.db, cx, |s| s.mark_task_bot_notices_read(&id))
                {
                    self.error =
                        Some(say!("タスクの通知を既読にできませんでした: {error}", error).into());
                }
            }
            return;
        }
        self.notices_read_for = shown.clone();
        let Some(id) = shown else {
            return;
        };
        if let Err(error) = crate::db::mark_read(&self.db, cx, |s| s.mark_task_notices_read(&id)) {
            self.error = Some(say!("タスクの通知を既読にできませんでした: {error}", error).into());
        }
    }

    pub(crate) fn remove_notice(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.modal == Modal::Notices && self.write(cx, |s| s.remove_notice(id)).is_some() {
            self.fresh_notices.remove(id);
            if self.opened_notice.as_deref() == Some(id) {
                self.opened_notice = None;
            }
            cx.notify();
        }
    }

    pub fn open_notices(&mut self, cx: &mut Context<Self>) {
        self.notice_pan_idle = None;
        self.notice_pan = None;
        self.notice_press = None;
        self.modal = Modal::Notices;
        self.opened_notice = None;
        self.fresh_notices = malakt_core::notice::unread_ids(&self.notices);
        if let Err(error) = crate::db::mark_read(&self.db, cx, |s| s.mark_all_notices_read()) {
            self.error = Some(say!("通知を既読にできませんでした: {error}", error).into());
        }
        cx.notify();
    }

    pub fn notice_keep(&self, cx: &App) -> malakt_core::notice::NoticeKeep {
        self.db.read(cx).store.notice_keep().unwrap_or_default()
    }

    pub fn set_notice_keep(
        &mut self,
        keep: malakt_core::notice::NoticeKeep,
        cx: &mut Context<Self>,
    ) {
        self.write(cx, |s| s.set_notice_keep(keep));
        cx.notify();
    }

    pub fn open_workspace_settings(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = match WorkspaceForm::stored(&self.db.read(cx).store, id) {
            Ok(form) => form,
            Err(error) => {
                self.error = Some(error.to_string().into());
                cx.notify();
                return;
            }
        };
        let defaults = &form.settings.defaults;
        let [days, due_date] = due_texts(&defaults.due);
        let inputs = &self.inputs;
        for (input, text) in [
            (&inputs.ws_date, form.date_text()),
            (&inputs.ws_term_dir, form.term_dir.clone()),
            (&inputs.def_days, days),
            (&inputs.def_date, due_date),
            (&inputs.def_time, defaults.due_time.clone()),
            (&inputs.def_categories, form.labels_text()),
        ] {
            input.update(cx, |s, cx| s.set_value(text, window, cx));
        }
        let description = defaults.description.clone();
        inputs
            .def_description
            .update(cx, |s, cx| s.set_value(description, window, cx));
        self.defaults_draft = defaults.clone();
        self.ws_settings_opened = form;
        self.sub_modal = None;
        self.modal = Modal::WorkspaceSettings(id.to_owned());
        self.error = None;
        cx.notify();
    }

    fn stored_workspace_settings(&self, cx: &App) -> Option<WorkspaceForm> {
        match &self.modal {
            Modal::WorkspaceSettings(id) if self.unlocked(cx) => {
                WorkspaceForm::stored(&self.db.read(cx).store, id).ok()
            }
            _ => None,
        }
    }

    pub(crate) fn sync_workspace_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(now) = self.stored_workspace_settings(cx) else {
            return;
        };
        let draft = &mut self.defaults_draft;
        draft
            .assignee_ids
            .retain(|id| self.people.iter().any(|p| &p.id == id));
        draft
            .link_workspace_ids
            .retain(|id| self.workspaces.iter().any(|w| &w.id == id));
        let mut opened = self.ws_settings_opened.clone();
        if now == opened {
            return;
        }
        let inputs = &self.inputs;
        let follow = |input: &Entity<InputState>,
                      from: String,
                      to: String,
                      window: &mut Window,
                      cx: &mut Context<Self>| {
            let untouched = input.read(cx).value().as_ref() == from;
            if untouched && from != to {
                input.update(cx, |s, cx| s.set_value(to, window, cx));
            }
            untouched
        };
        if follow(
            &inputs.ws_date,
            opened.date_text(),
            now.date_text(),
            window,
            cx,
        ) {
            opened.settings.date = now.settings.date.clone();
        }
        if follow(
            &inputs.ws_term_dir,
            opened.term_dir.clone(),
            now.term_dir.clone(),
            window,
            cx,
        ) {
            opened.term_dir = now.term_dir.clone();
        }
        let labels = follow(
            &inputs.def_categories,
            opened.labels_text(),
            now.labels_text(),
            window,
            cx,
        );
        let picking_due = self
            .date_pick
            .as_ref()
            .is_some_and(|p| p.target == crate::date_pick::DateTarget::DefaultDue);
        let (old, new) = (&mut opened.settings.defaults, now.settings.defaults);
        if labels {
            old.categories = new.categories;
        }
        let description = &inputs.def_description;
        if description.read(cx).value().as_ref() == old.description {
            if old.description != new.description {
                description.update(cx, |s, cx| s.set_value(new.description.clone(), window, cx));
            }
            old.description = new.description;
        }
        if !picking_due {
            let text = |input: &Entity<InputState>, cx: &App| input.read(cx).value().to_string();
            let shown = match &draft.due {
                DueRule::Relative { .. } => [text(&inputs.def_days, cx), String::new()],
                DueRule::Fixed { .. } => [String::new(), text(&inputs.def_date, cx)],
                DueRule::None => Default::default(),
            };
            let rule_untouched = same_kind(&draft.due, &old.due) && shown == due_texts(&old.due);
            let time_untouched = (draft.due == DueRule::None && old.due == DueRule::None)
                || text(&inputs.def_time, cx) == old.due_time;
            let cleared = new.due == DueRule::None;
            let follows = new.due != old.due && rule_untouched && (time_untouched || !cleared);
            if follows {
                let [days, date] = due_texts(&new.due);
                for (input, text) in [(&inputs.def_days, days), (&inputs.def_date, date)] {
                    input.update(cx, |s, cx| s.set_value(text, window, cx));
                }
                draft.due = new.due.clone();
                old.due = new.due;
            }
            let retimed = follows || old.due_time != new.due_time;
            if retimed && time_untouched && (draft.due == DueRule::None || !cleared) {
                let time = new.due_time.clone();
                inputs
                    .def_time
                    .update(cx, |s, cx| s.set_value(time, window, cx));
                old.due_time = new.due_time;
            }
        }
        if draft.priority == old.priority {
            draft.priority = new.priority;
            old.priority = new.priority;
        }
        draft.assignee_ids =
            chosen_items(&draft.assignee_ids, &old.assignee_ids, &new.assignee_ids);
        old.assignee_ids = new.assignee_ids;
        draft.link_workspace_ids = chosen_items(
            &draft.link_workspace_ids,
            &old.link_workspace_ids,
            &new.link_workspace_ids,
        );
        old.link_workspace_ids = new.link_workspace_ids;
        self.ws_settings_opened = opened;
        cx.notify();
    }

    fn reveal_list(&mut self, key: SettingKey) {
        if self.settings_arrange == Arrange::Rows {
            self.settings_list = Some(key);
        }
    }

    pub fn open_workspace_skills(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_ai_editor(AiEditor::Skills, window, cx);
        let id = id.to_owned();
        self.ai_settings
            .update(cx, |s, cx| s.show_skills(Some(id), cx));
    }

    pub fn open_workspace_routines(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_ai_editor(AiEditor::Routines, window, cx);
        let id = id.to_owned();
        self.ai_settings
            .update(cx, |s, cx| s.show_routines(Some(id), cx));
    }

    pub fn open_routines_over_settings(&mut self, cx: &mut Context<Self>) {
        let Modal::WorkspaceSettings(id) = self.modal.clone() else {
            return;
        };
        self.ai_settings.update(cx, |s, cx| {
            s.stop_fitting(cx);
            s.show_routines(Some(id), cx)
        });
        self.sub_modal = Some(SubModal::Routines);
        cx.notify();
    }

    pub fn open_workspace_schedules(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_ai_editor(AiEditor::Schedules, window, cx);
        let id = id.to_owned();
        self.ai_settings
            .update(cx, |s, cx| s.show_schedules(Some(id), cx));
    }

    pub fn open_schedules_over_settings(&mut self, cx: &mut Context<Self>) {
        let Modal::WorkspaceSettings(id) = self.modal.clone() else {
            return;
        };
        self.ai_settings
            .update(cx, |s, cx| s.show_schedules(Some(id), cx));
        self.sub_modal = Some(SubModal::Schedules);
        cx.notify();
    }

    pub fn open_skills_over_settings(&mut self, cx: &mut Context<Self>) {
        let Modal::WorkspaceSettings(id) = self.modal.clone() else {
            return;
        };
        self.ai_settings
            .update(cx, |s, cx| s.show_skills(Some(id), cx));
        self.sub_modal = Some(SubModal::Skills);
        cx.notify();
    }

    pub fn toggle_default_assignee(&mut self, person: &str, cx: &mut Context<Self>) {
        toggle(&mut self.defaults_draft.assignee_ids, person);
        cx.notify();
    }

    pub fn toggle_default_link(&mut self, workspace: &str, cx: &mut Context<Self>) {
        toggle(&mut self.defaults_draft.link_workspace_ids, workspace);
        cx.notify();
    }

    pub fn set_default_priority(&mut self, priority: Option<u8>, cx: &mut Context<Self>) {
        self.defaults_draft.priority = priority;
        if let Some(now) = self.stored_workspace_settings(cx) {
            self.ws_settings_opened.settings.defaults.priority = now.settings.defaults.priority;
        }
        cx.notify();
    }

    pub fn set_default_due(&mut self, due: DueRule, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(now) = self.stored_workspace_settings(cx) {
            let now = now.settings.defaults.due;
            if !same_kind(&now, &due) {
                self.ws_settings_opened.settings.defaults.due = now;
            }
        }
        self.defaults_draft.due = due;
        self.sync_workspace_settings(window, cx);
        cx.notify();
    }

    pub fn save_workspace_settings(&mut self, cx: &mut Context<Self>) {
        let Modal::WorkspaceSettings(id) = self.modal.clone() else {
            return;
        };
        let read = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let mut defaults = self.defaults_draft.clone();
        defaults.workspace_id = id.clone();
        defaults.due = match defaults.due {
            DueRule::None => DueRule::None,
            DueRule::Fixed { .. } => DueRule::Fixed {
                date: when::resolve(&read(&self.inputs.def_date), &view::now(), None),
            },
            DueRule::Relative { .. } => {
                match malakt_core::defaults::days(&read(&self.inputs.def_days)) {
                    Ok(days) => DueRule::Relative { days },
                    Err(error) => {
                        self.error = Some(error.to_string().into());
                        cx.notify();
                        return;
                    }
                }
            }
        };
        defaults.due_time = read(&self.inputs.def_time);
        defaults.categories = split_list(&read(&self.inputs.def_categories));
        defaults.description = self.inputs.def_description.read(cx).value().to_string();
        let date = when::resolve(&read(&self.inputs.ws_date), &view::now(), None);
        let input = WorkspaceSettings {
            date: (!date.is_empty()).then_some(date),
            defaults,
        };
        let opened = self.ws_settings_opened.clone();
        let term_dir = Some(read(&self.inputs.ws_term_dir)).filter(|dir| *dir != opened.term_dir);
        if let Some(dir) = term_dir.as_deref().filter(|dir| !dir.is_empty()) {
            if !crate::term::expand_dir(dir).is_dir() {
                self.error = Some(say!("フォルダーが見つかりません: {dir}", dir).into());
                cx.notify();
                return;
            }
        }
        let dir_key = crate::term::workspace_dir_key(&id);
        let saved = self.write(cx, |s| {
            if let Some(dir) = &term_dir {
                s.set_setting(&dir_key, (!dir.is_empty()).then_some(dir.as_str()))?;
            }
            Act::SaveWorkspace {
                opened: Box::new(opened.settings),
                input: Box::new(input),
            }
            .run(s)
        });
        if saved.is_some_and(|done| done.notice.is_some()) {
            self.modal = Modal::None;
        }
    }

    pub fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(say!("添付").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.attach_paths(&paths, cx));
        })
        .detach();
    }

    pub fn drop_urls(&mut self, task: Option<&str>, text: &str, cx: &mut Context<Self>) {
        let Some(id) = task
            .map(str::to_owned)
            .or_else(|| self.detail.as_ref().map(|d| d.task.id.clone()))
        else {
            return;
        };
        let urls = malakt_core::weblink::found(text);
        if !urls.is_empty() {
            let text = urls.join("\n");
            self.act(Act::AddUrl { id, text }, cx);
        }
    }

    pub fn attach_paths(&mut self, paths: &[std::path::PathBuf], cx: &mut Context<Self>) {
        let Some(task_id) = self.detail.as_ref().map(|d| d.task.id.clone()) else {
            return;
        };
        self.attach_paths_to(&task_id, paths, cx);
    }

    pub fn attach_paths_to(
        &mut self,
        task: &str,
        paths: &[std::path::PathBuf],
        cx: &mut Context<Self>,
    ) {
        let task_id = task.to_owned();
        let files = self.read_in_background(Incoming::Paths(paths.to_vec()), cx);
        cx.spawn(async move |this, cx| {
            let files = files.await;
            let _ = this.update(cx, |this, cx| {
                this.attaching -= 1;
                this.add_files(&task_id, files, cx)
            });
        })
        .detach();
    }

    fn read_in_background(
        &mut self,
        incoming: Incoming,
        cx: &mut Context<Self>,
    ) -> Task<Vec<(String, malakt_core::Result<Upload>)>> {
        self.attaching += 1;
        cx.notify();
        cx.background_spawn(async move { incoming.read() })
    }

    fn add_files(
        &mut self,
        task_id: &str,
        files: Vec<(String, malakt_core::Result<Upload>)>,
        cx: &mut Context<Self>,
    ) -> Vec<malakt_core::Attachment> {
        let author = self.self_id.clone();
        let mut added = Vec::new();
        let mut failed = Vec::new();
        for (name, upload) in files {
            let result = upload.and_then(|upload| {
                self.db.update(cx, |db, cx| {
                    cx.notify();
                    db.store.add_upload(task_id, author.as_deref(), &upload)
                })
            });
            match result {
                Ok(attachment) => added.push(attachment),
                Err(error) => failed.push(format!("{name}: {error}")),
            }
        }
        self.error = (!failed.is_empty()).then(|| failed.join("\n").into());
        cx.notify();
        added
    }

    fn compose_task(&self, which: Compose) -> Option<Id> {
        match (which, &self.modal) {
            (Compose::Status, Modal::Status(id, _)) => Some(id.clone()),
            (Compose::Status, _) => None,
            _ => self.detail.as_ref().map(|d| d.task.id.clone()),
        }
    }

    pub(crate) fn compose_input(&self, which: Compose) -> Entity<TextareaState> {
        match which {
            Compose::Description => self.inputs.description.clone(),
            Compose::Comment => self.inputs.comment.clone(),
            Compose::Status => self.inputs.status_comment.clone(),
            Compose::Edit => self.inputs.comment_edit.clone(),
        }
    }

    pub fn pick_files_into(&mut self, which: Compose, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(say!("添付").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.attach_into(which, Incoming::Paths(paths), window, cx)
            });
        })
        .detach();
    }

    pub fn attach_into(
        &mut self,
        which: Compose,
        incoming: Incoming,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(task_id) = self.compose_task(which) else {
            return;
        };
        let edited = self.editing_comment.clone();
        let files = self.read_in_background(incoming, cx);
        cx.spawn_in(window, async move |this, cx| {
            let files = files.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.attaching -= 1;
                let added = this.add_files(&task_id, files, cx);
                let same = which != Compose::Edit || this.editing_comment == edited;
                if same && this.compose_task(which).as_ref() == Some(&task_id) {
                    this.put_snippets(which, &added, window, cx);
                }
            });
        })
        .detach();
    }

    fn put_snippets(
        &mut self,
        which: Compose,
        added: &[malakt_core::Attachment],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if added.is_empty() {
            return;
        }
        let text = added
            .iter()
            .map(|a| malakt_core::attachmentlink::snippet(&a.name, &a.id))
            .collect::<Vec<_>>()
            .join("\n");
        self.previewing.remove(&which);
        let input = self.compose_input(which);
        input.update(cx, |s, cx| {
            let range = s.selected_range();
            let line =
                malakt_core::attachmentlink::line_of(&s.value(), range.start, range.end, &text);
            s.replace(line, window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    pub fn opened_copy(&self, id: &str, cx: &App) -> malakt_core::Result<std::path::PathBuf> {
        let db = self.db.read(cx);
        let store = &db.store;
        let attachment = store.attachment(id)?;
        let dir = db.opened_dir.join(&attachment.id);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(&attachment.name);
        std::fs::write(&path, store.attachment_data(id)?)?;
        Ok(path)
    }

    pub fn open_attachment(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.opened_copy(id, cx) {
            Ok(path) => {
                self.error = None;
                cx.open_with_system(&path);
            }
            Err(error) => self.error = Some(error.to_string().into()),
        }
        cx.notify();
    }

    pub fn view_attachment(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let attachment = match self.db.read(cx).store.attachment(id) {
            Ok(attachment) => attachment,
            Err(error) => {
                self.error = Some(error.to_string().into());
                return cx.notify();
            }
        };
        if !crate::attachment_page::shows_inside(&attachment.name) {
            return self.open_attachment(id, cx);
        }
        self.error = None;
        let url = crate::attachment_page::page_url(&attachment.id, &attachment.name);
        let task = attachment.task_id;
        window.defer(cx, move |window, cx| {
            crate::browser::open_for(&url, Some(&task), window, cx)
        });
        cx.notify();
    }

    pub fn save_attachment(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(attachment) = self.db.read(cx).store.attachment(id) else {
            return;
        };
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| ".".into());
        let chosen = cx.prompt_for_new_path(&dir, Some(&attachment.name));
        let id = id.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.save_attachment_to(&id, &path, cx));
        })
        .detach();
    }

    pub fn save_attachment_to(&mut self, id: &str, path: &std::path::Path, cx: &mut Context<Self>) {
        let result = self
            .db
            .read(cx)
            .store
            .attachment_data(id)
            .and_then(|bytes| Ok(std::fs::write(path, bytes)?));
        match result {
            Ok(()) => self.error = None,
            Err(error) => self.error = Some(error.to_string().into()),
        }
        cx.notify();
    }

    pub fn export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = dirs::document_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| ".".into());
        let name = format!("malakt-mahoz-{}.zip", self.today);
        let chosen = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.export_to(&path, cx));
        })
        .detach();
    }

    pub fn export_to(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        match archive::export_to_path(&self.db.read(cx).store, path) {
            Ok(_) => self.error = None,
            Err(error) => self.error = Some(error.to_string().into()),
        }
        cx.notify();
    }

    pub fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(say!("インポート").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| this.import_from(&path, cx));
        })
        .detach();
    }

    pub fn import_from(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        if archive::is_export(path) {
            self.write(cx, |s| archive::import_from_path(s, path));
            return;
        }
        let batch = match malakt_core::intake::read_file(path, &Default::default()) {
            Ok(batch) => batch,
            Err(e) => {
                self.error = Some(e.to_string().into());
                cx.notify();
                return;
            }
        };
        let workspace = self.current_workspace().map(str::to_owned);
        let name = batch.source.label();
        self.write(cx, |s| act::import(s, workspace.as_deref(), name, &batch));
    }

    pub fn chat_about_task(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let title = match self.db.read(cx).store.task(id) {
            Ok(task) => task.title,
            Err(e) => {
                self.error = Some(say!("タスクを読めませんでした: {e}", e).into());
                cx.notify();
                return;
            }
        };
        self.ai_session
            .update(cx, |s, cx| s.chat_about_task(id, title.into(), cx));
        self.show_chat_input(window, cx);
    }

    pub fn attach_workspace_to_chat(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = match self.db.read(cx).store.workspace(id) {
            Ok(ws) => ws.name,
            Err(e) => {
                self.error = Some(say!("ワークスペースを読めませんでした: {e}", e).into());
                cx.notify();
                return;
            }
        };
        self.ai_session
            .update(cx, |s, cx| s.attach_workspace(id, name.into(), cx));
        self.show_chat_input(window, cx);
    }

    pub(crate) fn show_chat_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ai_open || self.ai_session.read(cx).chat_window.is_some() {
            self.toggle_ai(window, cx);
        } else if let Some(pane) = self.ai_pane.clone() {
            pane.update(cx, |pane, cx| {
                pane.side = None;
                pane.close_settings(window, cx);
                pane.focus_input(window, cx)
            });
        }
        cx.notify();
    }

    pub fn open_task_terminal(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_terminal(Some(id), None, window, cx);
    }

    pub fn open_terminal(
        &mut self,
        task: Option<&str>,
        profile: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let context = match task {
            Some(id) => {
                let store = &self.db.read(cx).store;
                let loaded = store.task(id).and_then(|task| {
                    let dir = match &task.workspace_id {
                        Some(workspace) => {
                            store.setting(&crate::term::workspace_dir_key(workspace))?
                        }
                        None => None,
                    };
                    Ok((task, dir))
                });
                let (task, dir) = match loaded {
                    Ok(loaded) => loaded,
                    Err(e) => {
                        self.error = Some(say!("タスクを読めませんでした: {e}", e).into());
                        cx.notify();
                        return;
                    }
                };
                let workspace = match &task.workspace_id {
                    Some(workspace) => self.workspace_name(Some(workspace)).to_string(),
                    None => String::new(),
                };
                Some(crate::term::TaskContext {
                    id: task.id.clone(),
                    title: task.title.clone(),
                    workspace,
                    dir: dir.map(|dir| crate::term::expand_dir(&dir)),
                })
            }
            None => None,
        };
        let opened = crate::term::shared(cx)
            .update(cx, |terms, cx| terms.open(profile, context, cx).is_some());
        self.reveal_shell(window, cx);
        if opened {
            crate::term::shared(cx)
                .update(cx, |terms, cx| terms.set_focus(true, terms.focus_ai, cx));
        }
        cx.notify();
    }

    pub fn reveal_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let of = crate::ai_tools::asking(cx);
        if crate::show_shell_home(of.clone(), None, cx) {
            cx.notify();
            return;
        }
        let chat_elsewhere =
            self.hosted.is_some() || self.ai_session.read(cx).chat_window.is_some();
        if chat_elsewhere && !crate::ai_tools::bot_asking(cx) {
            crate::open_shell_window(cx);
            cx.notify();
            return;
        }
        let asked = of.is_some();
        if asked || self.ai_session.read(cx).shell_place != ShellPlace::Docked {
            self.ai_session
                .update(cx, |s, cx| s.put_shell(ShellPlace::Docked, of, cx));
        }
        if !asked && (!self.ai_open || self.ai_session.read(cx).chat_window.is_some()) {
            self.toggle_ai(window, cx);
        }
        cx.notify();
    }

    pub fn toggle_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.ai_session.read(cx).chat_window {
            if crate::ipc::window_op(handle, crate::ipc::WinOp::Activate, cx) {
                return;
            }
            self.ai_session
                .update(cx, |s, cx| s.set_chat_window(None, cx));
        }
        if self.hosted.is_some() {
            let session = self.ai_session.clone();
            cx.defer(move |cx| {
                let opened = crate::open_ai_window_anywhere(PaneMode::ChatWindow, cx);
                session.update(cx, |s, cx| match opened {
                    Ok(None) => {}
                    Ok(Some(handle)) => s.set_chat_window(Some(handle), cx),
                    Err(e) => s.set_error(
                        Some(say!("ウィンドウを開けませんでした: {e}", e).into()),
                        cx,
                    ),
                });
            });
            return;
        }
        self.ai_open = !self.ai_open;
        let open = self.ai_open;
        self.ai_session.update(cx, |s, cx| s.set_open(open, cx));
        if self.ai_open {
            let pane = match &self.ai_pane {
                Some(pane) => pane.clone(),
                None => {
                    let main = cx.weak_entity();
                    let pane = cx.new(|cx| AiPane::new(PaneMode::Docked, Some(main), window, cx));
                    self.ai_pane = Some(pane.clone());
                    pane
                }
            };
            pane.update(cx, |pane, cx| {
                pane.focus_input(window, cx);
                pane.read_shown_notices(cx);
            });
        }
        cx.notify();
    }

    pub fn offer_first_look(&mut self, cx: &mut Context<Self>) {
        self.first_look_waiting = true;
        cx.notify();
    }

    fn show_first_look(&mut self, cx: &mut Context<Self>) {
        if !self.first_look_waiting || self.ai_promo_waiting || self.modal != Modal::None {
            return;
        }
        self.first_look_waiting = false;
        self.fonts = crate::theme::fonts(cx);
        self.modal = Modal::FirstLook;
        self.dialog_focus = true;
        cx.notify();
    }

    pub fn offer_ai(&mut self, cx: &mut Context<Self>) {
        self.ai_promo_waiting = true;
        self.check_ai_promo(cx);
    }

    fn seek_agents(&mut self, cx: &mut Context<Self>) {
        if self.agents_sought.is_some() {
            return;
        }
        let session = self.ai_session.clone();
        self.agents_sought = Some(cx.spawn(async move |this, cx| {
            let search = session.update(cx, |s, cx| s.find_agents(cx));
            let started = search.await;
            let _ = this.update(cx, |this, cx| {
                this.agents_known = true;
                this.agents_started = started;
                this.check_ai_promo(cx);
            });
        }));
    }

    fn check_ai_promo(&mut self, cx: &mut Context<Self>) {
        self.decide_ai_promo(cx);
        self.show_first_look(cx);
    }

    fn decide_ai_promo(&mut self, cx: &mut Context<Self>) {
        if !self.ai_promo_waiting || !self.unlocked(cx) {
            return;
        }
        if !self.agents_known {
            self.seek_agents(cx);
            return;
        }
        let hidden = match self.db.read(cx).store.setting(AI_PROMO_SETTING) {
            Ok(value) => value.as_deref() == Some("1"),
            Err(e) => {
                self.ai_promo_waiting = false;
                self.error = Some(say!("AI のおすすめの設定を読めませんでした: {e}", e).into());
                cx.notify();
                return;
            }
        };
        if hidden {
            self.ai_promo_waiting = false;
            return;
        }
        if self.agents_started {
            self.show_ai_promo(cx);
            return;
        }
        let key = self.ai_session.read(cx).key.clone();
        match key {
            KeyState::Unknown => {
                if !std::mem::replace(&mut self.ai_promo_asked, true) {
                    self.ai_session.update(cx, |s, cx| s.refresh_key(cx));
                }
            }
            KeyState::Missing => self.show_ai_promo(cx),
            KeyState::Present { .. } | KeyState::Failed(_) => self.ai_promo_waiting = false,
        }
    }

    fn show_ai_promo(&mut self, cx: &mut Context<Self>) {
        if self.modal != Modal::None {
            return;
        }
        self.ai_promo_waiting = false;
        self.agents_started = false;
        if !self.ai_open {
            self.modal = Modal::AiPromo;
            self.dialog_focus = true;
            cx.notify();
        }
    }

    pub fn hide_ai_promo(&mut self, cx: &mut Context<Self>) {
        let result = self.db.update(cx, |db, _| {
            db.store.set_setting(AI_PROMO_SETTING, Some("1"))
        });
        match result {
            Ok(()) => self.modal = Modal::None,
            Err(e) => self.error = Some(say!("設定を保存できませんでした: {e}", e).into()),
        }
        cx.notify();
    }

    pub fn open_ai_from_promo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = Modal::None;
        if !self.ai_docked(cx) {
            self.toggle_ai(window, cx);
        }
        cx.notify();
    }

    pub fn ai_docked(&self, cx: &App) -> bool {
        self.ai_open && self.ai_session.read(cx).chat_window.is_none()
    }

    pub fn ai_place(&self) -> String {
        let place = match &self.nav {
            Nav::Home => "ユーザーはホームを開いています。".to_owned(),
            Nav::All => "ユーザーは「すべてのタスク」を開いています。".to_owned(),
            Nav::Unfiled => "ユーザーは「未所属」のタスクの一覧を開いています。".to_owned(),
            Nav::Workspace(id) => format!(
                "ユーザーはワークスペース「{}」（ID: {id}）を開いています。場所を言わずにタスクを作るよう頼まれたら、ここに作ってください。",
                self.workspace_name(Some(id))
            ),
        };
        let mut place = place;
        if !matches!(self.nav, Nav::Home) {
            place.push_str(match self.query.tab {
                view::Tab::Open => "\n一覧は未完了のタブです。",
                view::Tab::Closed => "\n一覧は完了のタブです。",
                view::Tab::Others => {
                    "\n一覧は担当外のタブです（ほかの人だけが担当しているか、自分の分は完了にした未完了のタスク）。"
                }
            });
            if !self.query.q.trim().is_empty() {
                place.push_str(&format!("検索の言葉は「{}」です。", self.query.q.trim()));
            }
            place.push_str(&format!(
                "\n{head}（{} 件）:\n",
                self.visible.len(),
                head = malakt_ai::tools::SCREEN_LIST_HEAD
            ));
            for &ix in self.visible.iter().take(AI_PLACE_TASKS) {
                let task = &self.tasks[ix];
                place.push_str(&format!(
                    "- {}（ID: {}、{}）\n",
                    task.title,
                    task.id,
                    task.status.label()
                ));
            }
        }
        if !self.selected.is_empty() {
            let mut ids: Vec<&str> = self.selected.iter().map(String::as_str).collect();
            ids.sort_unstable();
            place.push_str(&format!(
                "\nチェックを付けて選んでいるタスクの ID: {}\n",
                ids.join("、")
            ));
        }
        if let Some(detail) = &self.detail {
            place.push_str(&format!(
                "\n詳細を開いているタスクは「{}」（ID: {}、{}）です。「これ」「このタスク」は、このタスクのことです。\n",
                detail.task.title,
                detail.task.id,
                detail.task.status.label()
            ));
            if !detail.task.description.trim().is_empty() {
                place.push_str(&format!(
                    "説明: {}\n",
                    malakt_ai::clip_tail(detail.task.description.trim(), AI_PLACE_CHARS)
                ));
            }
        }
        place
    }

    pub fn dismiss_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.dismiss_date_pick(window, cx) || self.dismiss_estimate_pick(window, cx)
    }

    fn drop_pick(&mut self, cx: &mut Context<Self>) -> bool {
        self.drop_date_pick(cx) || self.drop_estimate_pick(cx)
    }

    fn dismiss_dialog_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.date_pick
            .as_ref()
            .is_some_and(|p| p.target.in_dialog())
            && self.dismiss_date_pick(window, cx)
    }

    fn shows_ai_settings(&self) -> bool {
        match self.sub_modal {
            None => matches!(self.modal, Modal::Appearance | Modal::AiEditor(_)),
            Some(sub) => matches!(
                sub,
                SubModal::Skills | SubModal::Routines | SubModal::Schedules
            ),
        }
    }

    fn close_list_filters(&mut self, cx: &mut Context<Self>) -> bool {
        let open = std::mem::take(&mut self.list_filters_open);
        if open {
            cx.notify();
        }
        open
    }

    pub fn dismiss_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.faults_open) {
            cx.notify();
            return;
        }
        if self.dismiss_profile_menu(window, cx) || self.dismiss_dialog_pick(window, cx) {
            return;
        }
        if self.pane_pick.take().is_some() {
            cx.notify();
            return;
        }
        if self.shows_ai_settings()
            && self
                .ai_settings
                .update(cx, |s, cx| s.close_open(window, cx))
        {
            self.focus.focus(window, cx);
            return;
        }
        let child = self.focused_child();
        if !self.covered(cx) {
            let left = match &child {
                Some(child) => child.update(cx, |c, cx| {
                    c.leave_list_input(window, cx) || c.close_list_filters(cx)
                }),
                None => self.leave_list_input(window, cx) || self.close_list_filters(cx),
            };
            if left {
                return;
            }
        }
        if self.update_note.is_some()
            && !self.covered(cx)
            && self.panel.is_none()
            && self.detail.is_none()
        {
            self.close_update_note(cx);
            return;
        }
        if self.tutorial_offered
            && !self.covered(cx)
            && self.panel.is_none()
            && self.detail.is_none()
        {
            self.close_tutorial(cx);
            return;
        }
        if self.refuse_dismiss(cx) {
            return;
        }
        let listed = self.settings_list.is_some();
        self.dismiss_dialog(window, cx);
        if listed && self.settings_list.is_none() {
            self.focus.focus(window, cx);
        }
        let leave = |view: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            if view.panel.is_none() {
                view.leave_task_inputs(window, cx);
            }
        };
        match child {
            Some(child) => child.update(cx, |c, cx| leave(c, window, cx)),
            None => leave(self, window, cx),
        }
    }

    fn holds_typed(&self, cx: &App) -> bool {
        match self.sub_modal {
            None if self.settings_list.is_some() => false,
            Some(SubModal::AddAccount) => self.caldav_settings.read(cx).has_typed(cx),
            Some(SubModal::FetchPlugin) => self.typed_plugin_url(cx),
            Some(_) => false,
            None if self.pane_overlay.is_some() => false,
            None => match &self.modal {
                Modal::Appearance | Modal::AiEditor(_) => {
                    self.ai_settings.read(cx).has_typed_key(cx)
                }
                Modal::Status(..) => !self.inputs.status_comment.read(cx).value().is_empty(),
                Modal::WorkspaceSettings(_) => self.workspace_settings_changed(cx),
                Modal::ArtifactEdit => self.artifact_changed(cx),
                Modal::BulkCategories => !self.inputs.bulk_categories.read(cx).value().is_empty(),
                Modal::BulkDue => {
                    self.bulk_due.is_some()
                        || !self.inputs.pick_date.read(cx).value().is_empty()
                        || !self.inputs.pick_time.read(cx).value().is_empty()
                }
                _ => false,
            },
        }
    }

    fn workspace_settings_changed(&self, cx: &App) -> bool {
        let opened = &self.ws_settings_opened;
        let old = &opened.settings.defaults;
        let draft = &self.defaults_draft;
        let differs = |input: &Entity<InputState>, text: &str| input.read(cx).value() != text;
        let inputs = &self.inputs;
        let [days, date] = due_texts(&old.due);
        let time_changed = || differs(&inputs.def_time, &old.due_time);
        let due_changed = !same_kind(&draft.due, &old.due)
            || match draft.due {
                DueRule::None => false,
                DueRule::Relative { .. } => differs(&inputs.def_days, &days) || time_changed(),
                DueRule::Fixed { .. } => differs(&inputs.def_date, &date) || time_changed(),
            };
        let set = |ids: &[Id]| {
            ids.iter()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>()
        };
        differs(&inputs.ws_date, &opened.date_text())
            || differs(&inputs.ws_term_dir, &opened.term_dir)
            || differs(&inputs.def_categories, &opened.labels_text())
            || inputs.def_description.read(cx).value() != old.description.as_str()
            || due_changed
            || draft.priority != old.priority
            || set(&draft.assignee_ids) != set(&old.assignee_ids)
            || set(&draft.link_workspace_ids) != set(&old.link_workspace_ids)
    }

    pub fn refuse_dismiss(&mut self, cx: &mut Context<Self>) -> bool {
        if self.sub_modal.is_none() && self.modal == Modal::None {
            return self
                .focused_child()
                .is_some_and(|child| child.update(cx, |c, cx| c.refuse_dismiss(cx)));
        }
        if !self.holds_typed(cx) {
            return false;
        }
        self.shake_dialog(cx);
        true
    }

    fn shake_dialog(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        self.dialog_refused = Some(crate::motion::Shown::start(now));
        cx.notify();
    }

    fn dismiss_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let over = self.sub_modal.is_some()
            || self.pane_preset_naming.is_some()
            || self.modal == Modal::ArtifactEdit;
        let child = self.focused_child();
        let picked = self.dismiss(cx);
        if let Some(focus) = picked {
            focus.focus(window, cx);
            if let Some(child) = child {
                child.update(cx, |c, cx| c.sync_workspace_settings(window, cx));
            }
        } else if over {
            self.focus.focus(window, cx);
        }
    }

    pub fn dismiss_beside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.faults_open) {
            cx.notify();
            return;
        }
        if self.dismiss_pick(window, cx) {
            return;
        }
        if self.pane_overlay.take().is_some() {
            cx.notify();
            return;
        }
        if self.refuse_dismiss(cx) {
            return;
        }
        let open = self.sub_modal.is_some()
            || self.modal != Modal::None
            || self.shown_wide().is_some()
            || self.editing_comment.is_some()
            || self.editing.is_some()
            || self.assignee_picker;
        if open {
            self.dismiss_own(cx);
        }
    }

    pub fn close_top_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sub_modal.is_some() {
            if self.dismiss_dialog_pick(window, cx) {
                return;
            }
            self.ai_settings.update(cx, |s, cx| s.save_open(window, cx));
            self.dismiss_dialog(window, cx);
            return;
        }
        if self.pane_overlay.take().is_some() {
            cx.notify();
            return;
        }
        if self.modal == Modal::ArtifactEdit {
            self.close_artifact_edit(cx);
            self.focus.focus(window, cx);
            return;
        }
        if matches!(self.modal, Modal::AiEditor(_)) {
            self.ai_settings.update(cx, |s, cx| {
                s.save_open(window, cx);
                s.stop_fitting(cx);
            });
        }
        if self.modal == Modal::Appearance && self.settings_list.is_some() {
            if self.dismiss_dialog_pick(window, cx) {
                return;
            }
            self.ai_settings.update(cx, |s, cx| s.save_open(window, cx));
            self.person_naming = None;
            self.key_naming = None;
            self.key_limit_editing = None;
            self.close_access_entry();
            self.issued_access_key = None;
            self.settings_list = None;
            self.focus.focus(window, cx);
            cx.notify();
            return;
        }
        self.person_naming = None;
        self.preset_naming = None;
        self.key_naming = None;
        self.key_limit_editing = None;
        self.modal = Modal::None;
        self.issued_ticket = None;
        self.drop_dialog_pick();
        self.issued_access_key = None;
        cx.notify();
    }

    pub fn drop_dialog_pick(&mut self) {
        if self
            .date_pick
            .as_ref()
            .is_some_and(|p| p.target.in_dialog())
        {
            self.date_pick = None;
        }
    }

    pub fn dismiss_outside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.outside_busy) {
            return;
        }
        let issued = self.issued_ticket.is_some() || self.issued_access_key.is_some();
        if self.sub_modal.is_none() && self.pane_overlay.is_none() && issued {
            return;
        }
        if self.refuse_dismiss(cx) {
            return;
        }
        self.close_top_dialog(window, cx);
    }

    pub(crate) fn close_modal(&mut self, cx: &App) {
        if matches!(self.modal, Modal::ConfirmUndo(..)) && self.undo_over_artifacts {
            self.modal = Modal::Artifacts;
            self.load_artifacts(cx);
        } else {
            self.modal = Modal::None;
        }
    }

    pub(crate) fn leave_settings(&mut self, cx: &mut Context<Self>) {
        if self.modal != Modal::Appearance {
            return;
        }
        self.close_modal(cx);
        self.settings_list = None;
        self.issued_ticket = None;
        self.drop_dialog_pick();
        self.issued_access_key = None;
        cx.notify();
    }

    pub fn dismiss(&mut self, cx: &mut Context<Self>) -> Option<FocusHandle> {
        if self.sub_modal == Some(SubModal::PluginSettings) {
            self.flush_plugin_settings(cx);
        }
        if self.sub_modal == Some(SubModal::Routines) || matches!(self.modal, Modal::AiEditor(_)) {
            self.ai_settings.update(cx, |s, cx| {
                s.stop_fitting(cx);
            });
        }
        self.error = None;
        cx.notify();
        if self.cancel_ws_drag(cx)
            || self.sub_modal.take().is_some()
            || self.pane_preset_naming.take().is_some()
        {
        } else if self.pane_overlay.is_some() {
            self.pane_overlay = None;
        } else if self.pane_prefix || self.pane_resize {
            self.pane_prefix = false;
            self.pane_resize = false;
            return self.pane_prefix_back.take().map(|(_, back)| back);
        } else if self.person_naming.take().is_some()
            || self.preset_naming.take().is_some()
            || self.key_naming.take().is_some()
            || self.key_limit_editing.take().is_some()
            || self.close_access_entry()
        {
        } else if self.modal == Modal::Appearance && self.settings_list.take().is_some() {
            self.issued_access_key = None;
        } else if self.modal == Modal::ArtifactEdit {
            self.close_artifact_edit(cx);
        } else if self.modal != Modal::None {
            self.close_modal(cx);
            self.issued_ticket = None;
            self.drop_dialog_pick();
            self.issued_access_key = None;
        } else if self.workspace_naming.take().is_some() || self.bot_naming.take().is_some() {
        } else {
            let (closed, picked) = match self.focused_child() {
                Some(child) => child.update(cx, |c, cx| c.dismiss_own_or_pick(cx)),
                None => self.dismiss_own_or_pick(cx),
            };
            if !closed && self.layout.zoomed() {
                self.layout.toggle_zoom();
            }
            return picked;
        }
        None
    }

    fn dismiss_own_or_pick(&mut self, cx: &mut Context<Self>) -> (bool, Option<FocusHandle>) {
        if self.drop_pick(cx) {
            return (true, Some(self.focus.clone()));
        }
        (self.dismiss_own(cx), None)
    }

    pub fn dismiss_own(&mut self, cx: &mut Context<Self>) -> bool {
        if self.sub_modal == Some(SubModal::PluginSettings) {
            self.flush_plugin_settings(cx);
        }
        if self.sub_modal == Some(SubModal::Routines) || matches!(self.modal, Modal::AiEditor(_)) {
            self.ai_settings.update(cx, |s, cx| {
                s.stop_fitting(cx);
            });
        }
        self.error = None;
        cx.notify();
        if self.sub_modal.take().is_some()
            || self.person_naming.take().is_some()
            || self.preset_naming.take().is_some()
            || self.key_naming.take().is_some()
            || self.key_limit_editing.take().is_some()
            || self.close_access_entry()
        {
        } else if self.modal != Modal::None {
            self.close_modal(cx);
            self.issued_ticket = None;
            self.drop_dialog_pick();
            self.issued_access_key = None;
        } else if self.shown_wide().is_some() {
            self.wide_compose = None;
        } else if self.editing_comment.take().is_some() {
        } else if self.editing.is_some() {
            self.editing = None;
        } else if self.assignee_picker {
            self.assignee_picker = false;
        } else if self.panel.is_some() {
            self.close_panel(cx);
        } else if !self.selected.is_empty() {
            self.selected.clear();
        } else if self.cursor.take().is_some() {
        } else {
            return false;
        }
        true
    }
}

const AI_PLACE_TASKS: usize = 30;
const AI_PLACE_CHARS: usize = 1500;

const NOTICES_SHOWN: usize = 100;

pub const COMPOSE_LEAST_ROWS: usize = 2;

pub const COMMENT_FOCUS_LIFE: std::time::Duration = std::time::Duration::from_secs(2);

pub struct CommentFocus {
    pub id: Id,
    pub scroll: Rc<Cell<bool>>,
    _clear: Task<()>,
}

pub const SIDEBAR_WIDTH: f32 = 256.;
pub const SIDEBAR_MIN: f32 = 200.;
pub const SIDEBAR_MAX: f32 = 480.;
pub const RAIL_WIDTH: f32 = 56.;
const SIDEBAR_WIDTH_SETTING: &str = "sidebar.width";
pub const PANEL_WIDTH: f32 = 544.;
pub const PANEL_MIN: f32 = 400.;
pub const PANEL_MAX: f32 = 1600.;
const PANEL_WIDTH_SETTING: &str = "panel.width";

use malakt_core::columns::{format_columns, parse_columns, COLUMNS_SETTING};
pub use malakt_core::columns::{Column, TableColumn, COLUMN_MAX, COLUMN_MIN};

pub const TITLE_MIN: f32 = 140.;
const COLUMN_GAP: f32 = 12.;
const TABLE_FIXED: f32 = 48. + 2. + 24. + 24.;

pub(crate) fn due_format_items(
    mut menu: PopupMenu,
    view: &gpui_kit::WeakEntity<MainView>,
    current: view::DueFormat,
) -> PopupMenu {
    for format in view::DueFormat::ALL {
        let view = view.clone();
        let label = match format {
            view::DueFormat::Date => say!("日付で表示"),
            view::DueFormat::Relative => say!("相対で表示"),
        };
        menu = menu.item(
            PopupMenuItem::new(label)
                .checked(current == format)
                .on_click(move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.set_due_format(format, cx));
                }),
        );
    }
    menu
}

fn column_sort(column: Option<Column>) -> view::Sort {
    match column {
        Some(column) => column.sort(),
        None => view::Sort::Title,
    }
}

pub struct ColumnMenu {
    pub column: Option<Column>,
    pub menu: Entity<PopupMenu>,
    _closed: Subscription,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskDrag {
    pub id: Id,
    pub title: SharedString,
    pub start: Point<Pixels>,
    pub at: Point<Pixels>,
    pub moved: bool,
    pub over: Option<(DropTarget, Point<Pixels>)>,
    pub over_view: Option<WeakEntity<MainView>>,
    pub shown: Vec<WeakEntity<MainView>>,
    pub chat: Option<WeakEntity<AiPane>>,
    pub far: Option<(crate::ipc::WinRef, Point<Pixels>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TaskDrop {
    pub id: Id,
    pub title: SharedString,
    pub over: Option<DropTarget>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DropTarget {
    Row(usize),
    Workspace(Option<Id>),
    Chat(WeakEntity<AiPane>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FontDrag {
    pub mono: bool,
    pub from: usize,
    pub start_y: f32,
    pub moved: bool,
    pub over: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColumnDrag {
    pub column: Column,
    pub start_x: f32,
    pub moved: bool,
    pub over: Option<Column>,
}

#[derive(Clone, Default, PartialEq)]
struct WorkspaceForm {
    settings: WorkspaceSettings,
    term_dir: String,
}

impl WorkspaceForm {
    fn stored(store: &Store, id: &str) -> malakt_core::Result<Self> {
        Ok(Self {
            settings: store.workspace_settings(id)?,
            term_dir: store
                .setting(&crate::term::workspace_dir_key(id))?
                .unwrap_or_default(),
        })
    }

    fn date_text(&self) -> String {
        self.settings.date.clone().unwrap_or_default()
    }

    fn labels_text(&self) -> String {
        self.settings.defaults.categories.join(say!("、"))
    }
}

fn due_texts(rule: &DueRule) -> [String; 2] {
    match rule {
        DueRule::Relative { days } => [days.to_string(), String::new()],
        DueRule::Fixed { date } => [String::new(), date.clone()],
        DueRule::None => Default::default(),
    }
}

fn same_kind(a: &DueRule, b: &DueRule) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b)
}

fn toggle(list: &mut Vec<Id>, id: &str) {
    match list.iter().position(|x| x == id) {
        Some(ix) => {
            list.remove(ix);
        }
        None => list.push(id.to_owned()),
    }
}

pub fn build_tree(workspaces: &[Workspace], collapsed: &HashSet<Id>) -> Vec<TreeRow> {
    let mut children: HashMap<Option<&str>, Vec<usize>> = HashMap::new();
    for (i, w) in workspaces.iter().enumerate() {
        children.entry(w.parent_id.as_deref()).or_default().push(i);
    }
    for list in children.values_mut() {
        list.sort_by_key(|&i| (workspaces[i].position, workspaces[i].id.as_str()));
    }
    let mut rows = Vec::with_capacity(workspaces.len());
    let mut stack: Vec<(usize, usize)> = children
        .get(&None)
        .map(|roots| roots.iter().rev().map(|&i| (i, 0)).collect())
        .unwrap_or_default();
    while let Some((index, depth)) = stack.pop() {
        let id = workspaces[index].id.as_str();
        let kids = children.get(&Some(id));
        rows.push(TreeRow {
            index,
            depth,
            has_children: kids.is_some(),
        });
        if let Some(kids) = kids {
            if !collapsed.contains(id) {
                stack.extend(kids.iter().rev().map(|&i| (i, depth + 1)));
            }
        }
    }
    rows
}

pub const DEFAULT_WORKSPACE_ICON: &str = "folder";

pub use malakt_core::glyph::WORKSPACE_ICONS;

macro_rules! bundled_icons {
    ($($name:literal),* $(,)?) => {
        pub fn icon_svg(name: &str) -> Option<&'static [u8]> {
            match name {
                $($name => Some(include_bytes!(concat!("../assets/icons/", $name, ".svg"))),)*
                _ => None,
            }
        }
    };
}

bundled_icons! {
    "folder",
    "lock-bot",
    "lock-shadow",
    "briefcase",
    "house",
    "book",
    "bookmark",
    "calendar",
    "clipboard",
    "list-todo",
    "circle-check",
    "flag",
    "star",
    "heart",
    "target",
    "rocket",
    "lightbulb",
    "sparkles",
    "zap",
    "feather",
    "pen",
    "palette",
    "camera",
    "music",
    "mic",
    "gamepad-2",
    "code",
    "terminal",
    "bug",
    "wrench",
    "hammer",
    "package",
    "box",
    "archive",
    "inbox",
    "mail",
    "bell",
    "users",
    "globe",
    "plane",
    "truck",
    "coffee",
    "gift",
    "leaf",
    "sun",
    "moon",
    "pipette",
    "layers",
    "graduation-cap",
    "shopping-cart",
    "star-filled",
    "panels-top-left",
    "settings",
    "trash",
    "ellipsis",
    "plus",
    "download",
    "upload",
    "x",
    "message-square-plus",
    "message-square",
    "history",
    "picture-in-picture-2",
    "panel-right",
    "copy",
    "eraser",
    "square",
    "arrow-up",
    "circle-arrow-up",
    "refresh-cw",
    "power",
    "github",
    "gitlab",
    "bitbucket",
    "check",
    "play",
    "menu",
    "circle-question-mark",
    "monitor",
    "user",
    "circle-dot",
    "search",
    "calendar-days",
    "sliders-horizontal",
    "arrow-right",
    "arrow-left",
    "maximize-2",
    "minimize-2",
    "plug",
    "puzzle",
    "rotate-ccw-clock",
    "rotate-ccw",
    "languages",
    "image",
    "circle-x",
    "paperclip",
    "chevron-down",
    "chevron-right",
    "check-check",
    "signal-high",
    "signal-medium",
    "signal-low",
    "circle",
    "link",
    "external-link",
    "rotate-cw",
    "app-window",
    "zoom-in",
    "zoom-out",
    "split",
    "merge",
    "chevron-up",
    "calendar-sync",
    "shield",
    "server",
    "cloud-alert",
    "cloud",
    "timer",
    "chart-column",
    "minus",
    "circle-alert",
}

pub fn icon_path(icon: &str) -> String {
    format!("{ICON_DIR}{icon}.svg")
}

pub fn workspace_icon_path(icon: Option<&str>) -> String {
    icon_path(icon.unwrap_or(DEFAULT_WORKSPACE_ICON))
}

const ICON_DIR: &str = "app-icons/";

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        let own = path
            .strip_prefix(ICON_DIR)
            .and_then(|file| file.strip_suffix(".svg"));
        if let Some(svg) = crate::backdrop::svg_asset(path) {
            return Ok(Some(svg.as_bytes().into()));
        }
        match own {
            Some(name) => Ok(icon_svg(name)
                .map(Into::into)
                .or_else(|| crate::icons::svg(name).map(Into::into))
                .or_else(|| icon_svg(DEFAULT_WORKSPACE_ICON).map(Into::into))),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

fn toggle_id(ids: &mut Vec<Id>, id: &str) {
    if let Some(ix) = ids.iter().position(|v| v == id) {
        ids.remove(ix);
    } else {
        ids.push(id.to_owned());
    }
}

fn toggle_value(values: &mut Vec<u32>, value: u32) {
    if let Some(ix) = values.iter().position(|v| *v == value) {
        values.remove(ix);
    } else {
        values.push(value);
        values.sort_unstable();
    }
}

pub use malakt_core::view::REPORT_HINT;

pub fn read_files(paths: &[std::path::PathBuf]) -> Vec<(String, malakt_core::Result<Upload>)> {
    paths
        .iter()
        .map(|path| {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            (name, Upload::from_path(path))
        })
        .collect()
}

fn image_format(name: &str) -> Option<gpui_kit::ImageFormat> {
    if !malakt_core::attachmentlink::is_inline_image(name) {
        return None;
    }
    let lower = name.to_lowercase();
    Some(match lower.rsplit('.').next().unwrap_or_default() {
        "png" => gpui_kit::ImageFormat::Png,
        "gif" => gpui_kit::ImageFormat::Gif,
        "webp" => gpui_kit::ImageFormat::Webp,
        _ => gpui_kit::ImageFormat::Jpeg,
    })
}

#[cfg(test)]
mod tests {
    use super::{build_tree, HashSet, Id, TreeRow, Workspace};

    #[test]
    fn every_workspace_icon_is_bundled() {
        use gpui_kit::AssetSource;
        let load = |icon| {
            let path = super::workspace_icon_path(icon);
            super::Assets.load(&path).unwrap().unwrap()
        };
        let folder = load(None);
        for icon in super::WORKSPACE_ICONS {
            assert!(load(Some(icon)).starts_with(b"<svg"), "{icon}");
        }
        assert_ne!(load(Some("rocket")), folder);
        assert_eq!(load(Some("no-such-icon")), folder);
        assert!(super::Assets.load("icons/check.svg").unwrap().is_some());
    }

    #[test]
    fn every_icon_named_in_the_code_exists() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut missing = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|ext| ext != "rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for call in ["app_icon(\"", "icon_path(\""] {
                for (at, _) in text.match_indices(call) {
                    let rest = &text[at + call.len()..];
                    let Some(end) = rest.find('"') else { continue };
                    let name = &rest[..end];
                    if super::icon_svg(name).is_none() && crate::icons::svg(name).is_none() {
                        missing.push(format!("{}: {name}", path.display()));
                    }
                }
            }
        }
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn ai_is_shown_with_the_bot_icon() {
        assert_eq!(super::SettingsPage::Ai.icon(), "bot");
        let sparkles = ["app_icon(\"", "sparkles\")"].concat();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        let mut dirs = vec![dir];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|ext| ext == "rs")
                    && std::fs::read_to_string(&path).unwrap().contains(&sparkles)
                {
                    found.push(path.display().to_string());
                }
            }
        }
        assert!(found.is_empty(), "{found:?}");
        for section in super::CustomizeSection::ALL {
            assert_ne!(section.icon(), "sparkles", "{section:?}");
        }
    }

    fn ws(id: &str, parent: Option<&str>, position: i64) -> Workspace {
        Workspace {
            id: id.into(),
            parent_id: parent.map(str::to_owned),
            name: id.into(),
            date: None,
            icon: None,
            color: None,
            time_basis: None,
            position,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn shape(rows: &[TreeRow], all: &[Workspace]) -> Vec<(String, usize, bool)> {
        rows.iter()
            .map(|r| (all[r.index].id.clone(), r.depth, r.has_children))
            .collect()
    }

    #[test]
    fn tree_is_ordered_by_position_and_nested() {
        let all = [
            ws("b", None, 1),
            ws("a", None, 0),
            ws("a2", Some("a"), 1),
            ws("a1", Some("a"), 0),
            ws("a1x", Some("a1"), 0),
        ];
        let rows = build_tree(&all, &HashSet::new());
        let expect = [
            ("a", 0, true),
            ("a1", 1, true),
            ("a1x", 2, false),
            ("a2", 1, false),
            ("b", 0, false),
        ];
        assert_eq!(
            shape(&rows, &all),
            expect.map(|(id, depth, kids)| (id.to_string(), depth, kids))
        );
    }

    #[test]
    fn collapsed_children_are_hidden_but_marked() {
        let all = [ws("a", None, 0), ws("a1", Some("a"), 0), ws("b", None, 1)];
        let collapsed: HashSet<Id> = ["a".to_string()].into();
        let rows = build_tree(&all, &collapsed);
        assert_eq!(
            shape(&rows, &all),
            [("a".to_string(), 0, true), ("b".to_string(), 0, false)]
        );
        assert!(build_tree(&[], &collapsed).is_empty());
    }
}
