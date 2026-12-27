mod common;

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{
    px, size, AnyWindowHandle, AppContext, ElementId, Entity, Modifiers, MouseButton, Pixels,
    Point, Role, Size, TestAppContext, TestDispatcher, VisualTestContext,
};
use malakt_core::panes::{Action, Dir};
use malakt_core::view::Priority;
use malakt_core::{NewComment, Scope, Status, Store, TaskDraft, TaskFilter};
use malakt_mahoz::state::{Column, CustomizeSection, Editing};
use malakt_mahoz::{db, MainView, Nav};

const NOT_BUTTONS: &[&str] = &[
    "appearance-scroll",
    "pane",
    "pane-bar",
    "pane-border",
    "pane-mode",
    "pane-view",
    "main-view",
    "sidebar",
    "sidebar-nav",
    "sidebar-resize",
    "rail",
    "rail-nav",
    "detail-panel",
    "dialog",
    "dialog-backdrop",
    "dialog-under-backdrop",
    "popup-menu",
    "col-head",
    "col-resize",
    "input-state",
    "input",
    "task-search",
    "quick-add",
    "list-page",
    "icon-list",
    "icon-search",
    "dialog-under",
    "font-list",
    "font-search",
    "font-chain",
    "customize-search",
    "history-list",
    "notices-scroll",
    "ws-settings-scroll",
    "home",
    "row-cursor",
    "folder-cursor",
    "keys-help",
    "keys-help-body",
    "keys-search",
    "keys-group",
    "browser",
    "browser-page",
    "browser-error",
    "browser-usage",
    "app-version",
    "browser-find",
    "browser-find-input",
    "browser-find-missing",
];

const MIN_HIT: f32 = 17.5;
const WIDE_SWITCHES: &[&str] = &["cards-switch", "float-switch"];

const PANEL_BAR: &[&str] = &["copy-link", "ticket-open", "close-panel"];

const NEVER: &[&str] = &[
    "att-open",
    "window-minimize",
    "window-maximize",
    "window-restore",
    "window-close",
];

const MUST: &[&str] = &[
    "preset",
    "preset-save",
    "layout",
    "own-preset",
    "own-preset-name",
    "own-preset-delete",
    "customize-nav",
    "export-all",
    "import-all",
    "font-open",
    "font",
    "font-reset",
    "font-remove",
    "mono-font-open",
    "mono-font-reset",
    "accent-reset",
    "light-reset",
    "dark-reset",
    "color-open",
    "scene-open",
    "scene",
    "scene-reset",
    "clear-slider",
    "blur-slider",
    "cards-switch",
    "float-switch",
    "density",
    "due-format",
    "feel",
    "shell-choice",
    "acp-shell-choice",
    "lock-none",
    "lock-passkey",
    "auto-lock",
    "locked-notices",
    "keyless-add",
    "mcp-http-start",
    "mcp-http-autostart",
    "access-entry-back",
    "access-entry-expiry-menu",
    "access-key-revoke",
    "access-key-rotate",
    "access-key-add",
    "access-key-copy",
    "access-key-hide",
    "open-sync",
    "alert-timed",
    "alert-date",
    "alert-hour",
    "task-alerts",
];

const LOCK: &[&str] = &["lock-disable", "lock-save", "unlock"];

const ICON_PICKER: &[&str] = &["icon-category", "icon-add-image"];

const INPUTS: &[&str] = &["ws-term-dir", "def-categories"];

const QUIET: &[(&str, &str)] = &[
    ("att-add", "OS は書生という人間中で"),
    ("comment-attach", "OS は書生という人間中で"),
    ("desc-attach", "OS は書生という人間中で"),
    ("status-attach", "OS は書生という人間中で"),
    ("edit-attach", "OS は書生という人間中で"),
    ("att-save#0", "OS というものを見たしか"),
    ("ws-export", "OS というものを見たしか"),
    ("ws-import", "OS は書生という人間中で"),
    ("nav-home", "の書生とい"),
    ("rail-home", "の書生とい"),
    ("nav-all", "の書生とい"),
    ("tab-open", "今のタブ"),
    ("ws#0", "かもあとで聞くとそれ"),
    ("タスクの詳細 > title#1", "に載せられてぷうわ"),
    ("説明を編集中の詳細 > title#1", "に載せられてぷうわ"),
    ("しかしその当時は何と > title#1", "に載せられてぷうわ"),
    (
        "たただ彼の掌に載せられてぷうわ > due#3",
        "いとも思わなかったただ彼の掌に載",
    ),
    ("def-prio#0", "も思わなかったただ"),
    ("def-due-none", "とで聞くとそれは書生とい"),
    ("bulk-mode#0", "う考もなかったから"),
    ("bulk-cat-mode#0", "う考もなかったから"),
    ("ticket-who#0", "前はまだ無いど"),
    ("font#0", "捕えて煮て食うという"),
    ("scene#0", "えて煮て食うという話で"),
    ("カスタマイズ > preset#0", "から別段恐ろしいと"),
    (
        "ワした感じがあったばかりであ > preset#0",
        "から別段恐ろしいと",
    ),
    ("カスタマイズ > customize-nav#0", "のは時々我々を捕えて"),
    ("ホーム > customize-nav#0", "ったそうだこの書生というのは"),
    (
        "始めて人間というも > customize-nav#12",
        "のは時々我々を捕えて",
    ),
    (
        "カスタマイズ（食うという話であ） > customize-nav#0",
        "のは時々我々を捕えて",
    ),
    (
        "カスタマイズのレイアウト > customize-nav#1",
        "のは時々我々を捕えて",
    ),
    (
        "カスタマイズの背景 > customize-nav#2",
        "のは時々我々を捕えて",
    ),
    (
        "かしその当時は何という考もなかった > customize-nav#2",
        "のは時々我々を捕えて",
    ),
    (
        "カスタマイズの色と書体 > customize-nav#3",
        "のは時々我々を捕えて",
    ),
    (
        "中で一番獰悪な種族であった > customize-nav#3",
        "のは時々我々を捕えて",
    ),
    (
        "カスタマイズの表示 > customize-nav#4",
        "のは時々我々を捕えて",
    ),
    (
        "設定の AI のモデル > customize-nav#5",
        "のは時々我々を捕えて",
    ),
    ("設定の AI の動作 > customize-nav#6", "のは時々我々を捕えて"),
    ("設定のスキル > customize-nav#7", "のは時々我々を捕えて"),
    ("設定の GitHub > customize-nav#8", "のは時々我々を捕えて"),
    (
        "れは書生という人間 > customize-nav#9",
        "のは時々我々を捕えて",
    ),
    (
        "ぷうわりと浮いた時ばかりは何 > customize-nav#9",
        "のは時々我々を捕えて",
    ),
    (
        "ロックを有効にした通知 > customize-nav#10",
        "のは時々我々を捕えて",
    ),
    ("設定のデータ > customize-nav#15", "のは時々我々を捕えて"),
    (
        "設定のデータ > customize-nav#14",
        "ニャー泣いていた事だけは記憶して、いうものを見たしかもあとで聞くとそ",
    ),
    ("export-all", "OS というものを見たしか"),
    ("import-all", "OS は書生という人間中で"),
    ("設定の通知 > customize-nav#10", "のは時々我々を捕えて"),
    ("alert-hour#0", "こで生れたかとん"),
    (
        "カスタマイズ（食うという話であ） > preset#0",
        "から別段恐ろしいと",
    ),
    ("own-preset#0", "から別段恐ろしいと"),
    ("layout#0", "吾輩は猫である名前はま"),
    ("density#1", "まだ無いどこで生"),
    ("due-format#0", "があったばかりである吾"),
    ("feel#0", "ワフワした感じがあ"),
    ("scene-file", "OS は書生という人間中で"),
    ("pane-keys#0", "考もなかったから別段恐ろし"),
    ("quick-add-submit", "ぬ何でも薄暗"),
    ("comment-submit", "どこで生れた"),
    ("comment-review", "どこで生れた"),
];

fn ai_inside(name: &str) -> bool {
    name.starts_with("ai-") && name != "ai-toggle" || name.starts_with("term-")
}

struct World {
    window: AnyWindowHandle,
    view: Entity<MainView>,
    workspace: String,
    task: String,
}

fn window_size(width: f32, height: f32) -> Size<Pixels> {
    let scale = malakt_mahoz::UI_SCALE;
    size(px(width * scale), px(height * scale))
}

fn seed() -> (Store, String, String) {
    let mut s = Store::open_in_memory().unwrap();
    s.ensure_self().unwrap();
    let me = s.people().unwrap().into_iter().find(|p| p.is_self).unwrap();
    let phj6yuzl = s.create_person("zcqb7stw", false).unwrap();
    let w = s.create_workspace(None, "のは時").unwrap();
    s.create_workspace(Some(&w.id), "会場").unwrap();
    let other = s.create_workspace(None, "引っ越し").unwrap();
    let draft = TaskDraft {
        title: "なかったただ".into(),
        description: "で始め 3 かったた、事だけは記。".into(),
        priority: 1,
        start: Some(malakt_core::view::today()),
        due: Some(malakt_core::view::add_days(&malakt_core::view::today(), 3)),
        assignee_ids: vec![me.id.clone(), phj6yuzl.id.clone()],
        categories: vec!["けは".into()],
        ..Default::default()
    };
    let task = s.create_task(Some(&w.id), &draft).unwrap();
    let sub = TaskDraft {
        title: "生という人間中で".into(),
        parent_id: Some(task.id.clone()),
        ..Default::default()
    };
    s.create_task(Some(&w.id), &sub).unwrap();
    s.link_task(&task.id, &other.id).unwrap();
    let pinned = s
        .add_comment(&task.id, Some(&me.id), "せられてぷうわり")
        .unwrap();
    s.set_comment_pinned(&pinned.id, true).unwrap();
    s.add_comment(&task.id, Some(&phj6yuzl.id), "書生と 5 めした所")
        .unwrap();
    let review = NewComment {
        body: "た所でニャーニャー泣いてい".into(),
        review: true,
        ..Default::default()
    };
    s.add_comment_with(&task.id, Some(&phj6yuzl.id), &review)
        .unwrap();
    s.add_attachment(&task.id, Some(&me.id), "んと見当.txt", b"plan")
        .unwrap();
    s.set_due_alert_hour(0).unwrap();
    let today = TaskDraft {
        title: "のを見たしか".into(),
        due: Some(malakt_core::view::today()),
        assignee_ids: vec![me.id.clone()],
        ..Default::default()
    };
    s.create_task(Some(&w.id), &today).unwrap();
    s.set_task_status(&task.id, Status::InProcess).unwrap();
    s.add_task_in(None, "浮いた時ばか").unwrap();
    let done = s.add_task_in(Some(&other.id), "はまだ無いどこで").unwrap();
    s.set_task_status(&done.id, Status::Completed).unwrap();
    (s, w.id, task.id)
}

fn fresh(cx: &mut TestAppContext, size: Size<Pixels>) -> World {
    while cx.did_prompt_for_paths() {
        cx.simulate_path_prompt_response(|_| None);
    }
    while cx.did_prompt_for_new_path() {
        cx.simulate_new_path_selection(|_| None);
    }
    let (store, workspace, task) = seed();
    cx.update(|cx| {
        for window in cx.windows() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        cx.set_global(malakt_mahoz::app_look::AppLook::read(&store).unwrap());
        db::shared(cx).update(cx, |db, _| {
            db.store = store;
            db.unlocked = true;
        });
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.close_all(cx));
        malakt_mahoz::theme::init(cx);
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
    });
    cx.run_until_parked();
    let (window, view) = common::open(cx, size);
    let window: AnyWindowHandle = window;
    cx.run_until_parked();
    World {
        window,
        view,
        workspace,
        task,
    }
}

fn frame(cx: &mut TestAppContext, world: &World) {
    cx.update_window(world.window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(world.window, |_, window, cx| window.render_frame(cx))
        .unwrap();
}

fn key_of(id: &ElementId) -> String {
    match id {
        ElementId::NamedInteger(name, n) => format!("{name}#{n}"),
        other => name_of(other),
    }
}

fn name_of(id: &ElementId) -> String {
    match id {
        ElementId::Name(name) => name.to_string(),
        ElementId::NamedInteger(name, _) => name.to_string(),
        other => format!("{other:?}"),
    }
}

fn targets(cx: &mut TestAppContext, world: &World) -> Vec<ElementId> {
    cx.update_window(world.window, |_, window, _| {
        let elements = window.elements();
        let panel = elements
            .iter()
            .find(|e| {
                e.path()
                    .last()
                    .is_some_and(|id| name_of(id) == "detail-panel")
            })
            .map(|e| e.bounds());
        let dialog = elements
            .iter()
            .any(|e| e.path().last().is_some_and(|id| name_of(id) == "dialog"));
        let list_bottom = elements
            .iter()
            .find(|e| e.path().last().is_some_and(|id| name_of(id) == "quick-add"))
            .map(|e| e.bounds().top() - px(12.));
        let page_bottom = elements
            .iter()
            .find(|e| e.path().last().is_some_and(|id| name_of(id) == "list-page"))
            .map(|e| e.bounds().bottom());
        let list_bottom = match (list_bottom, page_bottom) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        let settings_view = elements
            .iter()
            .find(|e| {
                e.path()
                    .last()
                    .is_some_and(|id| name_of(id) == "appearance-scroll")
            })
            .map(|e| e.bounds());
        let mut found: Vec<ElementId> = Vec::new();
        for element in &elements {
            if settings_view.is_some_and(|view| {
                let bounds = element.bounds();
                (bounds.top() < view.top() || bounds.bottom() > view.bottom())
                    && element
                        .path()
                        .iter()
                        .any(|id| name_of(id) == "appearance-scroll")
            }) {
                continue;
            }
            if list_bottom.is_some_and(|bottom| {
                element.bounds().center().y > bottom
                    && element.path().iter().any(|id| name_of(id) == "task-list")
            }) {
                continue;
            }
            let Some(id) = element.path().last() else {
                continue;
            };
            let name = name_of(id);
            if matches!(
                name.as_str(),
                "open-notices-count" | "nav-notices-count" | "rail-notices-count"
            ) {
                assert_eq!(element.role(), Some(Role::Label));
                assert!(element.value().is_some());
                assert!(!element.clickable());
            }
            if !element.clickable()
                && !matches!(
                    element.role(),
                    Some(
                        Role::Button
                            | Role::Switch
                            | Role::CheckBox
                            | Role::Slider
                            | Role::RadioButton
                            | Role::Tab
                            | Role::ComboBox
                    )
                )
                && !MUST.contains(&name.as_str())
            {
                continue;
            }
            if !element.visible()
                || element.disabled() == Some(true)
                || matches!(
                    element.role(),
                    Some(Role::TextInput | Role::MultilineTextInput)
                )
                || NOT_BUTTONS.contains(&name.as_str())
                || INPUTS.contains(&name.as_str())
                || NEVER.contains(&name.as_str())
                || (dialog && !element.path().iter().any(|id| name_of(id) == "dialog"))
                || name.ends_with("-input")
                || ai_inside(&name)
                || panel.is_some_and(|panel| {
                    let center = element.bounds().center();
                    center.x >= panel.left()
                        && center.x <= panel.right()
                        && !PANEL_BAR.contains(&name.as_str())
                        && !element
                            .path()
                            .iter()
                            .any(|id| name_of(id) == "detail-panel")
                })
                || !matches!(id, ElementId::Name(_) | ElementId::NamedInteger(..))
            {
                continue;
            }
            let same = elements
                .iter()
                .filter(|other| other.path().last() == Some(id))
                .count();
            if same == 1 && !found.contains(id) {
                found.push(id.clone());
            }
        }
        found
    })
    .unwrap()
}

fn overlapping(cx: &mut TestAppContext, world: &World) -> Vec<String> {
    let ids = targets(cx, world);
    cx.update_window(world.window, |_, window, _| {
        let found: Vec<_> = ids.iter().map(|id| window.find(id.clone())).collect();
        let mut pairs = Vec::new();
        for (i, a) in found.iter().enumerate() {
            for b in &found[i + 1..] {
                let nested = a.path().starts_with(b.path()) || b.path().starts_with(a.path());
                let scrolled = [a, b].iter().any(|e| {
                    e.path()
                        .iter()
                        .any(|id| ["task-list", "due-list"].contains(&name_of(id).as_str()))
                });
                let shared = a.bounds().intersect(&b.bounds());
                if !nested && !scrolled && shared.size.width > px(1.) && shared.size.height > px(1.)
                {
                    pairs.push(format!(
                        "{} と {}",
                        key_of(a.path().last().unwrap()),
                        key_of(b.path().last().unwrap())
                    ));
                }
            }
        }
        pairs
    })
    .unwrap()
}

fn too_small(cx: &mut TestAppContext, world: &World) -> Vec<String> {
    let ids = targets(cx, world);
    let least = px(MIN_HIT * malakt_mahoz::UI_SCALE);
    cx.update_window(world.window, |_, window, _| {
        ids.iter()
            .filter(|id| !WIDE_SWITCHES.contains(&name_of(id).as_str()))
            .filter_map(|id| {
                let size = window.find(id.clone()).bounds().size;
                (size.width < least || size.height < least)
                    .then(|| format!("{}（{:?} × {:?}）", key_of(id), size.width, size.height))
            })
            .collect()
    })
    .unwrap()
}

#[gpui_kit::test]
fn system_file_actions_reach_the_platform(cx: &mut TestAppContext) {
    let a = std::path::Path::new("n8hs6cdp");
    let b = std::path::Path::new("fj723qvn");
    cx.update(|cx| {
        cx.open_with_system(a);
        cx.reveal_path(b);
        cx.open_with_system(a);
    });
    assert_eq!(cx.opened_paths(), [a, a]);
    assert_eq!(cx.revealed_paths(), [b]);
}

fn fingerprint(cx: &mut TestAppContext, world: &World) -> String {
    frame(cx, world);
    let external = (
        cx.opened_paths(),
        cx.revealed_paths(),
        cx.opened_url(),
        cx.did_prompt_for_paths(),
        cx.did_prompt_for_new_path(),
        cx.pending_prompt(),
    );
    let elements = cx
        .update_window(world.window, |_, window, _| {
            let visible_text = gpui_kit::base::test_support::texts(window)
                .into_iter()
                .filter(|t| t.visible())
                .map(|t| t.text().to_owned())
                .collect::<Vec<_>>();
            let elements = window
                .elements()
                .iter()
                .map(|e| {
                    format!(
                        "{:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {}",
                        e.path(),
                        e.bounds(),
                        e.checked(),
                        e.selected(),
                        e.expanded(),
                        e.value(),
                        e.label(),
                        e.disabled(),
                        e.visible()
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            format!("{elements}\n{visible_text:?}")
        })
        .unwrap();
    cx.update(|cx| {
        let v = world.view.read(cx);
        let state = format!(
            "{} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {} {} {} {} {} {} {} {:?} {:?} {} {} {} {} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
            v.layout.encode(),
            v.pane_keys,
            v.pane_overlay,
            v.pane_presets,
            v.nav,
            v.panel,
            v.modal,
            v.sub_modal,
            v.editing,
            v.comment_mode,
            v.query,
            v.notice,
            v.error,
            v.selected,
            v.sidebar_open,
            v.sidebar_hidden,
            v.ai_open,
            v.assignee_picker,
            v.column_menu.is_some(),
            v.filters_open,
            v.due_mine,
            v.list_open,
            v.collapsed,
            v.unread_notices,
            v.notices.len(),
            v.issued_ticket.as_ref().map_or("", |t| t.secret.as_str()),
            v.pending_anchor.is_some(),
            v.ticket_person,
            v.expanded_threads,
            v.bulk_mode,
            v.bulk_people,
            v.bulk_category_add,
            v.naming_task,
            v.quick,
            v.defaults_draft,
            v.columns,
        );
        let db = db::shared(cx);
        let store = &db.read(cx).store;
        let tasks = store.tasks(Scope::All, &TaskFilter::default()).unwrap();
        let mut data = format!(
            "{:?} {:?} {:?} {:?}",
            tasks,
            store.workspaces().unwrap(),
            store.people().unwrap(),
            store.categories(Scope::All).unwrap()
        );
        for task in &tasks {
            data.push_str(&format!(
                "{:?} {}",
                store.comments(&task.id).unwrap(),
                store.changes(&task.id).unwrap().len()
            ));
        }
        for key in [
            "theme",
            "table.columns",
            "sidebar.width",
            "font.family",
            "font.families",
            "font.mono",
            "color.accent",
            "color.background.light",
            "color.background.dark",
            "scene",
            "scene.clear",
            "scene.blur",
            "list.cards",
            "panels.float",
            "presets",
            "panel.overlay",
            "density",
            "due.format",
            "feel",
            "due_alerts.timed",
            "due_alerts.date",
            "due_alerts.hour",
        ] {
            data.push_str(&format!("{:?}", store.setting(key).unwrap()));
        }
        let theme = gpui_kit::component::Theme::global(cx);
        let clipboard = cx.read_from_clipboard().and_then(|item| item.text());
        format!(
            "{elements}\n{state}\n{data}\n{:?} {} {:?} {:?} {} {clipboard:?} {} {external:?}",
            v.color_pickers
                .each_ref()
                .map(|picker| (picker.read(cx).is_open(), picker.read(cx).value())),
            theme.mode.is_dark(),
            theme.background,
            theme.primary,
            theme.font_family,
            cx.windows().len()
        )
    })
}

fn click(cx: &mut TestAppContext, world: &World, id: &ElementId) -> bool {
    let found = cx
        .update_window(world.window, |_, window, cx| {
            window.render_frame(cx);
            let found = window
                .try_find(id.clone())
                .is_some_and(|element| element.visible());
            if found {
                window.click(id.clone(), cx);
                window.render_frame(cx);
            }
            found
        })
        .unwrap();
    cx.run_until_parked();
    found
}

fn click_outside(cx: &mut TestAppContext, world: &World) -> Option<bool> {
    let (at, protected) = cx
        .update_window(world.window, |_, window, cx| {
            window.render_frame(cx);
            let v = world.view.read(cx);
            let protected = v.sub_modal.is_none()
                && v.pane_overlay.is_none()
                && (v.issued_ticket.is_some() || v.issued_access_key.is_some());
            let dialog = window.try_find("dialog")?;
            Some((
                dialog.bounds().origin - Point::new(px(4.), px(4.)),
                protected,
            ))
        })
        .unwrap()?;
    let before = fingerprint(cx, world);
    let mut v = VisualTestContext::from_window(world.window, cx);
    v.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    v.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    if protected {
        assert!(cx.update(|cx| {
            let v = world.view.read(cx);
            v.issued_ticket.is_some() || v.issued_access_key.is_some()
        }));
        return None;
    }
    Some(before != fingerprint(cx, world))
}

fn with_view(
    cx: &mut TestAppContext,
    world: &World,
    f: impl FnOnce(&mut MainView, &mut gpui_kit::Window, &mut gpui_kit::Context<MainView>),
) {
    cx.update_window(world.window, |_, window, cx| {
        world.view.update(cx, |view, cx| f(view, window, cx))
    })
    .unwrap();
    cx.run_until_parked();
}

type Setup = fn(&mut TestAppContext, &World);

fn screens() -> Vec<(&'static str, Size<Pixels>, Setup)> {
    let wide = window_size(1600., 2400.);
    vec![
        ("ホーム", wide, |cx, w| {
            with_view(cx, w, |v, _, cx| v.go(Nav::Home, cx))
        }),
        ("すべてのタスク", wide, |cx, w| {
            with_view(cx, w, |v, _, cx| v.go(Nav::All, cx))
        }),
        ("から別段恐ろしいと", wide, |cx, w| {
            let task = w.task.clone();
            with_view(cx, w, |v, _, cx| {
                v.go(Nav::All, cx);
                v.toggle_selected(&task, cx);
            })
        }),
        ("ワークスペース", wide, |cx, w| {
            let workspace = w.workspace.clone();
            with_view(cx, w, |v, _, cx| v.go(Nav::Workspace(workspace), cx))
        }),
        ("アイコンだけのメニュー", wide, |cx, w| {
            with_view(cx, w, |v, _, cx| {
                v.sidebar_hidden = true;
                v.go(Nav::Home, cx);
            })
        }),
        ("タスクの詳細", wide, |cx, w| {
            let task = w.task.clone();
            with_view(cx, w, |v, window, cx| {
                v.go(Nav::All, cx);
                v.open_panel(&task, window, cx);
            })
        }),
        ("説明を編集中の詳細", wide, |cx, w| {
            let task = w.task.clone();
            with_view(cx, w, |v, window, cx| {
                v.go(Nav::All, cx);
                v.open_panel(&task, window, cx);
                v.start_editing(Editing::Description, window, cx);
            })
        }),
        (
            "たただ彼の掌に載せられてぷうわ",
            wide,
            |cx, w| {
                with_view(cx, w, |v, window, cx| {
                    v.go(Nav::All, cx);
                    v.toggle_column_menu(Some(Column::Due), window, cx);
                })
            },
        ),
        ("人間中で一番獰", wide, |cx, w| {
            with_view(cx, w, |v, _, cx| {
                v.go(Nav::All, cx);
                v.query.priority = Some(Priority::High);
                v.reload(cx);
            })
        }),
        (
            "した所でニャーニャー泣いていた事",
            wide,
            |cx, w| {
                let (workspace, task) = (w.workspace.clone(), w.task.clone());
                with_view(cx, w, |v, _, cx| {
                    v.go(Nav::Workspace(workspace), cx);
                    v.toggle_selected(&task, cx);
                })
            },
        ),
        ("始めて人間というも", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| v.open_people(window, cx))
        }),
        ("れは書生という人間", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| v.open_lock_settings(window, cx))
        }),
        (
            "ぷうわりと浮いた時ばかりは何",
            wide,
            |cx, w| {
                with_view(cx, w, |v, window, cx| {
                    v.write(cx, malakt_core::lock::enable);
                    v.open_lock_settings(window, cx);
                })
            },
        ),
        ("カスタマイズ", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| v.open_appearance(window, cx))
        }),
        (
            "カスタマイズ（食うという話であ）",
            wide,
            |cx, w| {
                with_view(cx, w, |v, window, cx| {
                    v.open_appearance(window, cx);
                    v.save_preset(window, cx);
                    v.save_preset_name(window, cx);
                })
            },
        ),
        ("カスタマイズのレイアウト", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::Layout, window, cx);
            })
        }),
        ("カスタマイズの背景", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::Backdrop, window, cx);
            })
        }),
        ("カスタマイズの色と書体", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::Look, window, cx);
            })
        }),
        ("カスタマイズの表示", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::Display, window, cx);
            })
        }),
        ("タスクの一覧", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::TaskList, window, cx);
            })
        }),
        ("設定の AI のモデル", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::AiModel, window, cx);
            })
        }),
        ("設定の AI の動作", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::AiBehavior, window, cx);
            })
        }),
        ("設定のスキル", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::AiSkills, window, cx);
            })
        }),
        ("設定の GitHub", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::AiGithub, window, cx);
            })
        }),
        (
            "設定のアクセスキー（ある名前はまだ無いどこで）",
            wide,
            |cx, w| {
                with_view(cx, w, |v, window, cx| {
                    v.open_appearance(window, cx);
                    v.show_appearance_section(CustomizeSection::AccessKeys, window, cx);
                    v.issue_access_key(window, cx);
                    v.save_access_key_name(window, cx);
                })
            },
        ),
        (
            "設定の MCP の接続（こで始めて人間というも、曜日ごと）",
            wide,
            |cx, w| {
                with_view(cx, w, |v, window, cx| {
                    v.open_appearance(window, cx);
                    v.show_appearance_section(CustomizeSection::McpConnection, window, cx);
                    let rule = v.keyless_rules(cx).remove(0);
                    v.open_access_entry(&rule.id, cx);
                    v.set_key_hours_mode(&rule.id, malakt_core::access::HoursMode::PerDay, cx);
                })
            },
        ),
        ("設定のリモート接続", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::Remote, window, cx);
            })
        }),
        ("設定のデータ", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::Data, window, cx);
            })
        }),
        ("ロックを有効にした通知", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.write(cx, malakt_core::lock::enable);
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::Notices, window, cx);
            })
        }),
        ("設定の通知", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::Notices, window, cx);
            })
        }),
        (
            "ワした感じがあったばかりであ",
            wide,
            |cx, w| {
                with_view(cx, w, |v, window, cx| {
                    v.open_appearance(window, cx);
                    v.inputs
                        .customize_search
                        .update(cx, |s, cx| s.set_value("ガラス", window, cx));
                })
            },
        ),
        ("中で一番獰悪な種族であった", wide, |cx, w| {
            use malakt_mahoz::theme::{Color, Slot};
            with_view(cx, w, |v, window, cx| {
                v.set_font_list(false, vec!["Noto Sans".into(), "LINE Seed JP".into()], cx);
                v.set_font_list(true, vec!["b3z9fp".into()], cx);
                for (slot, hex) in [
                    (Slot::Accent, "#1d4ed8"),
                    (Slot::Light, "#fdf6e3"),
                    (Slot::Dark, "#002b36"),
                ] {
                    v.set_color(slot, Color::parse(hex), window, cx);
                }
                v.set_scene(malakt_mahoz::theme::Scene::Sky, window, cx);
                v.open_appearance(window, cx);
                v.show_appearance_section(CustomizeSection::Look, window, cx);
            })
        }),
        (
            "かしその当時は何という考もなかった",
            wide,
            |cx, w| {
                with_view(cx, w, |v, window, cx| {
                    v.set_scene(malakt_mahoz::theme::Scene::Sky, window, cx);
                    v.open_appearance(window, cx);
                    v.show_appearance_section(CustomizeSection::Backdrop, window, cx);
                })
            },
        ),
        ("背景の画像の一覧", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.open_appearance(window, cx);
                v.open_scene_picker(cx);
            })
        }),
        ("フォントの一覧", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.open_appearance(window, cx);
                v.open_font_picker(false, window, cx);
                v.fonts = ["LINE Seed JP", "Noto Sans", "Noto Serif"]
                    .map(String::from)
                    .to_vec();
            })
        }),
        ("しかしその当時は何と", wide, |cx, w| {
            let task = w.task.clone();
            with_view(cx, w, |v, window, cx| {
                v.go(Nav::All, cx);
                v.open_panel(&task, window, cx);
                v.assignee_picker = true;
                cx.notify();
            })
        }),
        (
            "ったそうだこの書生というのは",
            wide,
            |cx, w| {
                let task = w.task.clone();
                with_view(cx, w, |v, window, cx| {
                    v.go(Nav::All, cx);
                    v.open_panel(&task, window, cx);
                    v.open_ticket_dialog(&task, cx);
                });
                frame(cx, w);
                assert!(click(cx, w, &ElementId::Name("ticket-issue".into())));
            },
        ),
        (
            "間というものを見",
            window_size(1280., 800.),
            |cx, w| {
                cx.update(|cx| {
                    db::shared(cx).update(cx, |db, _| {
                        for n in 0..30 {
                            db.store.add_task_in(None, &format!("タスク {n}")).unwrap();
                        }
                    })
                });
                with_view(cx, w, |v, _, cx| {
                    v.reload(cx);
                    v.go(Nav::All, cx)
                })
            },
        ),
        ("えて煮て食うという", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.go(Nav::Home, cx);
                v.pane_action(Action::Split(Dir::Right), window, cx);
            })
        }),
        ("ペインのキーの一覧", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.go(Nav::Home, cx);
                v.pane_action(Action::Help, window, cx);
            })
        }),
        ("配置のプリセット", wide, |cx, w| {
            with_view(cx, w, |v, window, cx| {
                v.go(Nav::Home, cx);
                v.pane_action(Action::Split(Dir::Right), window, cx);
                v.save_pane_preset(None, cx).unwrap();
                v.pane_action(Action::Split(Dir::Down), window, cx);
                v.pane_action(Action::Presets, window, cx);
            })
        }),
        ("とで聞くとそれ", window_size(420., 900.), |cx, w| {
            with_view(cx, w, |v, _, cx| v.go(Nav::All, cx))
        }),
        ("という人間中で一番獰悪な", wide, |cx, _| {
            use malakt_mahoz::update::{Staged, Updater};
            cx.update(|cx| {
                cx.set_global(Updater {
                    available: true,
                    check: std::sync::Arc::new(|_| {
                        let dir = std::env::temp_dir().join("malakt-mahoz-test-no-such-dir");
                        Ok(Some(Staged {
                            version: "0.2.0".into(),
                            payload: dir.join("payload"),
                            dir,
                        }))
                    }),
                    install: std::sync::Arc::new(|_| Ok(())),
                });
                malakt_mahoz::update::check_now(cx);
            });
            cx.run_until_parked();
        }),
    ]
}

struct Opened {
    first: Vec<ElementId>,
    overlaps: Vec<String>,
    small: Vec<String>,
}

#[derive(Default)]
struct Pressed {
    found: bool,
    changed: bool,
    opened: Vec<ElementId>,
    outside: Option<bool>,
}

type First = (usize, usize);
type Second = (usize, usize, usize);

fn open_screen(cx: &mut TestAppContext, (_, size, setup): &(&str, Size<Pixels>, Setup)) -> Opened {
    let world = fresh(cx, *size);
    setup(cx, &world);
    frame(cx, &world);
    Opened {
        first: targets(cx, &world),
        overlaps: overlapping(cx, &world),
        small: too_small(cx, &world),
    }
}

fn reveal_page(cx: &mut TestAppContext, world: &World, id: &ElementId) {
    let ElementId::NamedInteger(name, ix) = id else {
        return;
    };
    if name.as_ref() != "settings-page" || *ix == 0 {
        return;
    }
    let next = ElementId::NamedInteger(name.clone(), ix + 1);
    let mut before = None;
    for _ in 0..60 {
        let shown = cx
            .update_window(world.window, |_, window, cx| {
                window.render_frame(cx);
                let row = window.try_find(id.clone()).filter(|e| e.visible());
                let at = row.map(|row| row.bounds());
                let shown = at.is_some()
                    && (window.try_find(next.clone()).is_some_and(|e| e.visible()) || at == before);
                before = at;
                if !shown {
                    let rows: Vec<_> = (0..*ix)
                        .map(|i| ElementId::NamedInteger(name.clone(), i))
                        .filter(|row| window.try_find(row.clone()).is_some_and(|e| e.visible()))
                        .collect();
                    window.scroll(
                        rows[rows.len() / 2].clone(),
                        gpui_kit::ScrollDelta::Pixels(Point::new(px(0.), px(-48.))),
                        cx,
                    );
                }
                shown
            })
            .unwrap();
        frame(cx, world);
        if shown {
            break;
        }
    }
}

#[gpui_kit::test]
fn expanded_settings_keep_later_pages_reachable(cx: &mut TestAppContext) {
    cx.update(|cx| malakt_mahoz::init(Store::open_in_memory().unwrap(), cx));
    let w = fresh(cx, window_size(1600., 2400.));
    with_view(cx, &w, |v, window, cx| {
        v.open_appearance(window, cx);
        v.show_appearance_section(CustomizeSection::AiSkills, window, cx);
    });
    frame(cx, &w);
    let id = ElementId::NamedInteger("settings-page".into(), 10);
    reveal_page(cx, &w, &id);
    assert!(click(cx, &w, &id));
    frame(cx, &w);
    assert_eq!(
        cx.update(|cx| w.view.read(cx).appearance_section.page()),
        malakt_mahoz::state::SettingsPage::ALL[10]
    );
}

fn current_choice(cx: &mut TestAppContext, world: &World, id: &ElementId) -> bool {
    cx.update_window(world.window, |_, window, _| {
        let Some(element) = window.try_find(id.clone()) else {
            return false;
        };
        match name_of(id).as_str() {
            "settings-page" | "customize-nav" | "pane-tab" | "p-percent" | "comment-write"
            | "status-write" | "desc-write" | "edit-write" | "lock-none" | "lock-passkey"
            | "task-status" | "task-priority" | "task-assignee" | "task-due" | "task-all-done"
            | "workspace-first" | "stats-period" | "stats-week" | "app-name-shown"
            | "app-icon-standard" | "access-entry-write" | "access-entry-read"
            | "access-entry-lock" | "access-entry-hours" | "mcp-http-port-mode" => {
                element.selected() == Some(true)
            }
            "date-today" => element.checked() == Some(true),
            "routine" | "schedule" => element.expanded() == Some(true),
            _ => false,
        }
    })
    .unwrap()
}

fn press_and_see(
    cx: &mut TestAppContext,
    w: &World,
    name: &'static str,
    pressed: &mut BTreeSet<String>,
) {
    let id = ElementId::Name(name.into());
    let before = fingerprint(cx, w);
    assert!(click(cx, w, &id), "{name}");
    assert!(before != fingerprint(cx, w), "{name}");
    pressed.insert(name.to_owned());
}

fn task_buttons(cx: &mut TestAppContext, _: &()) -> BTreeSet<String> {
    let wide = window_size(1600., 2400.);
    let mut pressed = BTreeSet::new();
    let mut press = |cx: &mut TestAppContext, w: &World, name: &'static str| {
        press_and_see(cx, w, name, &mut pressed)
    };
    let w = fresh(cx, wide);
    with_view(cx, &w, |v, _, cx| {
        let id = v
            .write(cx, |s| {
                let mut id = w.workspace.clone();
                for name in ["h5fm73", "f9w8tb", "e43az9", "q4jf8p"] {
                    id = s.create_workspace(Some(&id), name)?.id;
                }
                Ok(id)
            })
            .unwrap();
        v.reload(cx);
        v.go(Nav::Workspace(id), cx);
    });
    press(cx, &w, "crumb-more");

    for name in [
        "detail-menu",
        "comment-submit",
        "comment-review",
        "report-write",
    ] {
        let w = fresh(cx, wide);
        with_view(cx, &w, |v, window, cx| {
            if name == "report-write" {
                v.write(cx, |s| s.set_task_status(&w.task, Status::Completed))
                    .unwrap();
                v.reload(cx);
            }
            v.go(Nav::All, cx);
            v.open_panel(&w.task, window, cx);
            if name.starts_with("comment-") {
                v.inputs
                    .comment
                    .update(cx, |s, cx| s.set_value("吾輩は猫である。", window, cx));
            }
        });
        press(cx, &w, name);
    }
    pressed
}

fn dialog_and_pane_buttons(cx: &mut TestAppContext, _: &()) -> BTreeSet<String> {
    let wide = window_size(1600., 2400.);
    let mut pressed = BTreeSet::new();
    let mut press = |cx: &mut TestAppContext, w: &World, name: &'static str| {
        press_and_see(cx, w, name, &mut pressed)
    };
    for name in ["browser-clear-cancel", "browser-clear-confirm"] {
        let w = fresh(cx, wide);
        with_view(cx, &w, |v, window, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::Browser, window, cx);
        });
        press(cx, &w, "browser-clear");
        press(cx, &w, name);
    }
    for name in ["account-remove-no", "account-remove-yes"] {
        let w = fresh(cx, wide);
        with_view(cx, &w, |v, window, cx| {
            v.write(cx, |s| {
                s.add_caldav_account("https://a9k6qy.example/", "b9n7fd", "y49x8j", &[], &[])
            })
            .unwrap();
            v.reload(cx);
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::Sync, window, cx);
        });
        frame(cx, &w);
        assert!(click(
            cx,
            &w,
            &ElementId::NamedInteger("caldav-remove".into(), 0)
        ));
        press(cx, &w, name);
    }
    let w = fresh(cx, wide);
    with_view(cx, &w, |v, window, cx| {
        for _ in 0..2 {
            let id = v.split_pane(Dir::Right, window, cx);
            v.put_term_in_pane(id, window, cx);
        }
        v.pane_pick = None;
    });
    press(cx, &w, "pane-term-here");
    use malakt_mahoz::profiles::{self, Profiles};
    let base = tempfile::tempdir().unwrap();
    let other = profiles::add(base.path(), "h86nuq").unwrap();
    cx.update(|cx| {
        cx.set_global(Profiles::at(
            base.path().to_owned(),
            String::new(),
            std::sync::Arc::new(|_, _| Ok(())),
        ))
    });
    for name in ["remove-profile-no", "remove-profile-yes"] {
        let w = fresh(cx, wide);
        with_view(cx, &w, |v, _, cx| {
            v.ask_remove_profile(other.id.clone(), cx)
        });
        press(cx, &w, name);
    }
    pressed
}

#[test]
fn further_buttons_of_a_task_respond() {
    assert_eq!(pool(&[()], task_buttons)[0].len(), 5);
}

#[test]
fn further_dialogs_and_panes_respond() {
    assert_eq!(pool(&[()], dialog_and_pane_buttons)[0].len(), 8);
}

fn press_first(
    cx: &mut TestAppContext,
    (size, setup, first, one): &(Size<Pixels>, Setup, &[ElementId], &ElementId),
) -> Pressed {
    let world = fresh(cx, *size);
    setup(cx, &world);
    reveal_page(cx, &world, one);
    let before = fingerprint(cx, &world);
    let current = current_choice(cx, &world, one);
    if !click(cx, &world, one) {
        return Pressed::default();
    }
    let after = fingerprint(cx, &world);
    if before == after {
        return Pressed {
            found: true,
            changed: current && current_choice(cx, &world, one),
            ..Pressed::default()
        };
    }
    let opened = targets(cx, &world)
        .into_iter()
        .filter(|id| !first.contains(id))
        .collect();
    Pressed {
        found: true,
        changed: true,
        opened,
        outside: click_outside(cx, &world),
    }
}

fn press_second(
    cx: &mut TestAppContext,
    (size, setup, one, two): &(Size<Pixels>, Setup, &ElementId, &ElementId),
) -> Pressed {
    let world = fresh(cx, *size);
    setup(cx, &world);
    frame(cx, &world);
    click(cx, &world, one);
    reveal_page(cx, &world, two);
    let before = fingerprint(cx, &world);
    let current = current_choice(cx, &world, two);
    if !click(cx, &world, two) {
        return Pressed::default();
    }
    let after = fingerprint(cx, &world);
    Pressed {
        found: true,
        changed: before != after || current && current_choice(cx, &world, two),
        opened: Vec::new(),
        outside: click_outside(cx, &world),
    }
}

fn pool<T: Sync, R: Send>(items: &[T], work: fn(&mut TestAppContext, &T) -> R) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<(usize, R)>> = Mutex::new(Vec::with_capacity(items.len()));
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(items.len());
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|n| {
                let (next, done) = (&next, &done);
                std::thread::Builder::new()
                    .name(format!("every_button_responds-{n}"))
                    .stack_size(8 << 20)
                    .spawn_scoped(scope, move || {
                        let dispatcher = TestDispatcher::new(0);
                        let scheduler = dispatcher.scheduler().clone();
                        let mut cx = TestAppContext::build(
                            dispatcher.clone(),
                            Some("every_button_responds"),
                        );
                        cx.executor().allow_parking();
                        cx.update(|cx| malakt_mahoz::init(Store::open_in_memory().unwrap(), cx));
                        loop {
                            let at = next.fetch_add(1, Ordering::Relaxed);
                            let Some(item) = items.get(at) else {
                                break;
                            };
                            let result = work(&mut cx, item);
                            done.lock().unwrap().push((at, result));
                        }
                        cx.run_until_parked();
                        cx.update(|cx| {
                            cx.background_executor().forbid_parking();
                            cx.quit();
                        });
                        cx.run_until_parked();
                        drop(cx);
                        dispatcher.drain_tasks();
                        drop(dispatcher);
                        scheduler.end_test();
                    })
                    .expect("ったばかりである")
            })
            .collect();
        for handle in handles {
            if let Err(panic) = handle.join() {
                std::panic::resume_unwind(panic);
            }
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, result)| result).collect()
}

#[test]
#[ignore = "時は何という考も: mise run test-buttons"]
fn every_button_responds() {
    let screens = screens();
    let quiet = |screen: &str, id: &ElementId| {
        let key = key_of(id);
        QUIET
            .iter()
            .any(|(quiet, _)| *quiet == key || *quiet == format!("{screen} > {key}"))
    };

    let opened = pool(&screens, open_screen);
    let mut overlaps: Vec<String> = Vec::new();
    let mut small: Vec<String> = Vec::new();
    let mut firsts: Vec<First> = Vec::new();
    for (s, ((screen, _, _), o)) in screens.iter().zip(&opened).enumerate() {
        assert!(!o.first.is_empty(), "{screen}: たかとんと見当がつかぬ何");
        overlaps.extend(o.overlaps.iter().map(|pair| format!("{screen} > {pair}")));
        small.extend(o.small.iter().map(|one| format!("{screen} > {one}")));
        firsts.extend((0..o.first.len()).map(|i| (s, i)));
    }
    let jobs: Vec<_> = firsts
        .iter()
        .map(|&(s, i)| {
            let (_, size, setup) = screens[s];
            (size, setup, opened[s].first.as_slice(), &opened[s].first[i])
        })
        .collect();
    let first: std::collections::HashMap<First, Pressed> = firsts
        .iter()
        .copied()
        .zip(pool(&jobs, press_first))
        .collect();

    let mut second: std::collections::HashMap<Second, Pressed> = std::collections::HashMap::new();
    loop {
        let mut dead: Vec<String> = Vec::new();
        let mut pressed: BTreeSet<String> = BTreeSet::new();
        let mut stuck: Vec<String> = Vec::new();
        let mut outside = 0;
        let mut missing: Vec<Second> = Vec::new();
        let mut tally = |result: Option<bool>, what: String, outside: &mut usize| match result {
            Some(true) => *outside += 1,
            Some(false) => stuck.push(what),
            None => {}
        };
        for (s, (screen, _, _)) in screens.iter().enumerate() {
            for (i, one) in opened[s].first.iter().enumerate() {
                let r = &first[&(s, i)];
                if !r.found {
                    continue;
                }
                pressed.insert(name_of(one));
                if !r.changed {
                    if !quiet(screen, one) {
                        dead.push(format!("{screen} > {one:?}"));
                    }
                    continue;
                }
                for (j, two) in r.opened.iter().enumerate() {
                    if pressed.contains(&name_of(two)) {
                        continue;
                    }
                    let Some(p) = second.get(&(s, i, j)) else {
                        missing.push((s, i, j));
                        pressed.insert(name_of(two));
                        continue;
                    };
                    if !p.found {
                        continue;
                    }
                    pressed.insert(name_of(two));
                    if !p.changed && !quiet(screen, two) {
                        dead.push(format!("{screen} > {one:?} > {two:?}"));
                    }
                    tally(
                        p.outside,
                        format!("{screen} > {one:?} > {two:?}"),
                        &mut outside,
                    );
                }
                tally(r.outside, format!("{screen} > {one:?}"), &mut outside);
            }
        }
        if !missing.is_empty() {
            let jobs: Vec<_> = missing
                .iter()
                .map(|&(s, i, j)| {
                    let (_, size, setup) = screens[s];
                    (size, setup, &opened[s].first[i], &first[&(s, i)].opened[j])
                })
                .collect();
            let results = pool(&jobs, press_second);
            second.extend(missing.into_iter().zip(results));
            continue;
        }
        pressed.extend(pool(&[()], task_buttons).pop().unwrap());
        pressed.extend(pool(&[()], dialog_and_pane_buttons).pop().unwrap());
        return finish(dead, pressed, overlaps, small, stuck, outside);
    }
}

fn finish(
    dead: Vec<String>,
    pressed: BTreeSet<String>,
    overlaps: Vec<String>,
    small: Vec<String>,
    stuck: Vec<String>,
    outside: usize,
) {
    let source = [
        include_str!("../src/render.rs"),
        include_str!("../src/ai_view.rs"),
        include_str!("../src/panes.rs"),
    ]
    .concat();
    let mut missed: Vec<&str> = Vec::new();
    for (at, _) in source.match_indices("button(") {
        if source[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            continue;
        }
        let rest = source[at + "button(".len()..].trim_start();
        let rest = rest.strip_prefix('(').unwrap_or(rest).trim_start();
        if let Some(name) = rest.strip_prefix('"').and_then(|r| r.split('"').next()) {
            if !pressed.contains(name)
                && !ai_inside(name)
                && !NEVER.contains(&name)
                && !LOCK.contains(&name)
                && !ICON_PICKER.contains(&name)
                && !missed.contains(&name)
            {
                missed.push(name);
            }
        }
    }
    assert!(
        overlaps.is_empty(),
        "は書生という人間中で一番:\n{}",
        overlaps.join("\n")
    );
    assert!(
        small.is_empty(),
        "捕えて煮て食うという話であるしか:\n{}",
        small.join("\n")
    );
    assert!(
        stuck.is_empty(),
        "ニャーニャー泣いていた事だけは記憶して:\n{}",
        stuck.join("\n")
    );
    assert!(
        outside >= 20,
        "かフワフワした感じがあったばかりである: {outside}"
    );
    println!(
        "のを見たし {} 種類、たから別段恐ろしいとも {outside} 回",
        pressed.len()
    );
    for name in MUST {
        assert!(
            pressed.contains(*name),
            "{name} る吾輩は猫であ: {pressed:?}"
        );
    }
    assert!(
        missed.is_empty(),
        "は猫である名前はまだ無いどこで生れた。掌に載せられ、ったそうだこの書生: {missed:?}"
    );
    assert!(
        dead.is_empty(),
        "この書生というのは時々我々を捕えて:\n{}",
        dead.join("\n")
    );
}
