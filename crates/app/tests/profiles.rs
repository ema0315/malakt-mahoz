mod common;
use common::*;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui_kit::test::{TestEventExt, TestWindowExt};
use gpui_kit::{
    px, size, AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions,
};
use malakt_core::columns::{format_columns, Column, TableColumn, COLUMNS_SETTING};
use malakt_core::settings;
use malakt_core::{lock, Store};
use malakt_mahoz::db;
use malakt_mahoz::profiles::{self, Profiles};
use malakt_mahoz::theme::{self, Choice};
use malakt_mahoz::{MainView, Modal};

type Opened = Arc<Mutex<Vec<String>>>;

fn start(cx: &mut TestAppContext, base: &Path, current: &str) -> Opened {
    let store = Store::open_in_memory().unwrap();
    cx.update(|cx| malakt_mahoz::init(store, cx));
    let opened: Opened = Arc::default();
    let log = opened.clone();
    let launch: profiles::Launch = Arc::new(move |_, id| {
        log.lock().unwrap().push(id.to_owned());
        Ok(())
    });
    cx.update(|cx| cx.set_global(Profiles::at(base.to_owned(), current.to_owned(), launch)));
    opened
}

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    let scale = malakt_mahoz::UI_SCALE;
    cx.update(|cx| {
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
        .expect("ウィンドウを開く")
    })
}

fn names(base: &Path) -> Vec<String> {
    profiles::read(base)
        .unwrap()
        .iter()
        .map(|p| p.label().to_owned())
        .collect()
}

fn tmp() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().to_owned();
    (dir, base)
}

#[gpui_kit::test]
fn a_new_profile_asks_for_a_name_and_opens_apart(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    let opened = start(cx, &base, "");
    let (window, view) = open(cx);

    click(cx, window, "profile-menu");
    ui(cx, window, |window, _| {
        assert!(window.find(("profile-row", 0usize)).visible());
        assert!(window.try_find(("profile-row", 1usize)).is_none());
    });
    press(cx, window, "escape");
    cx.update(|cx| assert!(view.read(cx).profile_menu.is_none()));
    assert!(!base.join("profiles.json").exists());

    click(cx, window, "profile-menu");
    click(cx, window, "profile-add");
    ui(cx, window, |window, cx| {
        assert!(window.find("profile-name-input").visible());
        window.input("仕事", cx);
        window.press("escape", cx);
    });
    assert_eq!(names(&base), ["デフォルト"]);
    assert!(opened.lock().unwrap().is_empty());
    cx.update(|cx| assert!(view.read(cx).profile_menu.is_some()));

    click(cx, window, "profile-add");
    press(cx, window, "enter");
    assert_eq!(names(&base), ["デフォルト"]);

    click(cx, window, "profile-add");
    input_and_press(cx, window, "仕事", "enter");
    let list = profiles::read(&base).unwrap();
    assert_eq!(names(&base), ["デフォルト", "仕事"]);
    assert_eq!(*opened.lock().unwrap(), [list[1].id.clone()]);
    cx.update(|cx| assert!(view.read(cx).profile_menu.is_none()));

    click(cx, window, "profile-menu");
    click(cx, window, ("profile-row", 0usize));
    assert_eq!(opened.lock().unwrap().len(), 1);
    click(cx, window, "profile-menu");
    click(cx, window, ("profile-row", 1usize));
    assert_eq!(opened.lock().unwrap().len(), 2);
    assert_eq!(opened.lock().unwrap()[1], list[1].id);
}

#[gpui_kit::test]
fn renaming_and_icons_keep_changes_from_other_windows(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    let work = profiles::add(&base, "仕事").unwrap();
    start(cx, &base, &work.id);
    let (window, view) = open(cx);

    click(cx, window, "profile-menu");
    profiles::add(&base, "家").unwrap();

    ui(cx, window, |window, cx| {
        window.hover(("profile-row", 1usize), cx)
    });
    click(cx, window, ("profile-rename", 1usize));
    input_and_press(cx, window, "かっ", "enter");
    assert_eq!(names(&base), ["デフォルト", "かっ", "家"]);
    cx.update(|cx| assert_eq!(profiles::global(cx).profile.name, "かっ"));

    ui(cx, window, |window, cx| {
        window.hover(("profile-row", 1usize), cx)
    });
    click(cx, window, ("profile-look", 1usize));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::ProfileIcon(work.id.clone())));
    click(cx, window, ("profile-color", 1usize));
    let star = malakt_mahoz::state::WORKSPACE_ICONS
        .iter()
        .position(|name| *name == "star")
        .unwrap();
    click(cx, window, ("profile-icon", star));
    let list = profiles::read(&base).unwrap();
    assert_eq!(list[1].icon.as_deref(), Some("star"));
    assert_eq!(
        list[1].color.as_deref(),
        Some(malakt_core::WORKSPACE_COLORS[0])
    );
    assert_eq!(list[2].label(), "家");
    cx.update(|cx| assert_eq!(profiles::global(cx).profile.icon.as_deref(), Some("star")));
}

#[gpui_kit::test]
fn removing_asks_first_and_keeps_other_profiles(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    let work = profiles::add(&base, "仕事").unwrap();
    let home = profiles::add(&base, "家").unwrap();
    for id in ["", work.id.as_str(), home.id.as_str()] {
        std::fs::create_dir_all(profiles::dir_in(&base, id)).unwrap();
        std::fs::write(profiles::database_in(&base, id), id).unwrap();
    }
    start(cx, &base, &work.id);
    let (window, view) = open(cx);

    click(cx, window, "profile-menu");
    ui(cx, window, |window, _| {
        assert!(window.try_find(("profile-remove", 0usize)).is_none());
        assert!(window.try_find(("profile-remove", 1usize)).is_none());
    });
    ui(cx, window, |window, cx| {
        window.hover(("profile-row", 2usize), cx)
    });
    click(cx, window, ("profile-remove", 2usize));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::RemoveProfile(home.id.clone())));
    click(cx, window, "remove-profile-no");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    assert!(profiles::dir_in(&base, &home.id).exists());

    click(cx, window, "profile-menu");
    ui(cx, window, |window, cx| {
        window.hover(("profile-row", 2usize), cx)
    });
    click(cx, window, ("profile-remove", 2usize));
    click(cx, window, "remove-profile-yes");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    assert_eq!(names(&base), ["デフォルト", "仕事"]);
    assert!(!profiles::dir_in(&base, &home.id).exists());
    assert_eq!(
        std::fs::read_to_string(profiles::database_in(&base, &work.id)).unwrap(),
        work.id
    );
    assert!(profiles::database_in(&base, "").exists());
}

fn click_at(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    at: gpui_kit::Point<gpui_kit::Pixels>,
) {
    ui(cx, window, |window, cx| {
        window.pointer_move(at, None, cx);
        window.pointer_down(at, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(at, gpui_kit::MouseButton::Left, cx);
    });
}

#[gpui_kit::test]
fn opening_a_profile_that_is_already_open_brings_its_window_forward(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    start(cx, &base, "");
    let (first, _) = open(cx);
    let (second, _) = open(cx);
    cx.update(|cx| {
        second
            .update(cx, |_, window, _| window.activate_window())
            .unwrap()
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.active_window()), Some(second));
    let held = malakt_mahoz::mcp::mark_running(&profiles::database_in(&base, "")).unwrap();
    profiles::launch(&base, "").unwrap();
    assert!(profiles::front_mark(&base, "").is_some());
    cx.update(malakt_mahoz::profile_menu::tick);
    cx.run_until_parked();
    let front = cx.update(|cx| cx.windows().first().copied());
    assert_eq!(front, Some(first));
    assert_eq!(cx.update(|cx| cx.active_window()), Some(first));
    cx.update(malakt_mahoz::profile_menu::tick);
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.active_window()), Some(first));
    drop(held);
}

#[gpui_kit::test]
fn a_rename_from_another_profile_shows_on_the_next_tick(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    let work = profiles::add(&base, "x4pz7hqa").unwrap();
    start(cx, &base, &work.id);
    open(cx);
    profiles::rename(&base, &work.id, "m9cw3tfy").unwrap();
    cx.update(|cx| assert_eq!(profiles::global(cx).profile.name, "x4pz7hqa"));
    cx.update(malakt_mahoz::profile_menu::tick);
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(profiles::global(cx).profile.name, "m9cw3tfy"));
}

#[gpui_kit::test]
fn clicking_outside_the_menu_closes_it_and_keeps_a_typed_name(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    let opened = start(cx, &base, "");
    let (window, view) = open(cx);
    let outside = gpui_kit::point(px(1200.), px(900.));

    click(cx, window, "profile-menu");
    click_at(cx, window, outside);
    cx.update(|cx| assert!(view.read(cx).profile_menu.is_none()));
    assert!(opened.lock().unwrap().is_empty());

    click(cx, window, "profile-menu");
    click(cx, window, "profile-add");
    input(cx, window, "k5rd8vmz");
    click_at(cx, window, outside);
    cx.update(|cx| assert!(view.read(cx).profile_menu.is_none()));
    let list = profiles::read(&base).unwrap();
    assert_eq!(list[1].label(), "k5rd8vmz");
    assert_eq!(*opened.lock().unwrap(), [list[1].id.clone()]);
}

#[gpui_kit::test]
fn moving_the_focus_off_the_name_saves_it(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    let first = profiles::add(&base, "b6tq2wnx").unwrap();
    profiles::add(&base, "j9fz4ckr").unwrap();
    start(cx, &base, &first.id);
    let (window, _) = open(cx);

    click(cx, window, "profile-menu");
    ui(cx, window, |window, cx| {
        window.hover(("profile-row", 1usize), cx)
    });
    click(cx, window, ("profile-rename", 1usize));
    input(cx, window, "x3hm7pvd");
    ui(cx, window, |window, _| window.activate_window());
    ui(cx, window, |window, cx| window.blur(cx));
    assert_eq!(names(&base), ["デフォルト", "x3hm7pvd", "j9fz4ckr"]);
}

#[gpui_kit::test]
fn the_default_profile_opens_its_icon_page_with_the_standard_icon(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    start(cx, &base, "");
    let (window, view) = open(cx);
    click(cx, window, "profile-menu");
    ui(cx, window, |window, cx| {
        window.hover(("profile-row", 0usize), cx)
    });
    click(cx, window, ("profile-look", 0usize));
    let shown = cx.update(|cx| view.read(cx).modal.clone());
    assert!(matches!(shown, Modal::ProfileIcon(_)), "{shown:?}");
    assert_eq!(profiles::read(&base).unwrap()[0].icon, None);
    assert!(visible(cx, window, ("profile-icon", 0usize)));
}

#[gpui_kit::test]
fn a_typed_name_is_kept_by_every_button_of_the_menu(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    let first = profiles::add(&base, "b6tq2wnx").unwrap();
    profiles::add(&base, "j9fz4ckr").unwrap();
    start(cx, &base, &first.id);
    let (window, view) = open(cx);
    let press_at = |cx: &mut TestAppContext, id: &'static str, ix: usize| {
        ui(cx, window, |window, cx| {
            window.hover(("profile-row", ix), cx)
        });
        click(cx, window, (id, ix));
    };
    let ways: [(&'static str, usize); 4] = [
        ("profile-rename", 2),
        ("profile-look", 2),
        ("profile-remove", 2),
        ("profile-menu", 0),
    ];
    for (n, (id, ix)) in ways.into_iter().enumerate() {
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.modal = malakt_mahoz::Modal::None;
                cx.notify();
            })
        });
        if cx.update(|cx| view.read(cx).profile_menu.is_none()) {
            click(cx, window, "profile-menu");
        } else {
            press(cx, window, "escape");
        }
        press_at(cx, "profile-rename", 1);
        let name = format!("x3hm7pvd{n}");
        press(cx, window, "secondary-a");
        input(cx, window, &name);
        match id {
            "profile-menu" => click(cx, window, id),
            _ => press_at(cx, id, ix),
        }
        assert_eq!(names(&base)[1], name, "{id}");
    }
}

#[gpui_kit::test]
fn what_the_terminal_asks_for_opens_once_the_app_is_unlocked(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    start(cx, &base, "");
    let (_, view) = open(cx);
    let task = cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            db.unlocked = false;
            let draft = malakt_core::TaskDraft::titled("k3v8x1");
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    let shown = |cx: &mut TestAppContext| cx.update(|cx| view.read(cx).panel.clone());
    malakt_core::home::ask_open(&base, &malakt_core::tasklink::url(&task)).unwrap();
    cx.update(malakt_mahoz::profile_menu::tick);
    cx.run_until_parked();
    assert_eq!(shown(cx), None);
    cx.update(|cx| malakt_mahoz::db::shared(cx).update(cx, |db, _| db.unlocked = true));
    cx.update(malakt_mahoz::profile_menu::tick);
    cx.run_until_parked();
    assert_eq!(shown(cx), Some(task));
    assert!(malakt_core::home::take_opens(&base).is_empty());
}

fn locked_profile(base: &Path, id: &str) -> PathBuf {
    let path = profiles::database_in(base, id);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    lock::enable(&mut Store::open(&path).unwrap()).unwrap();
    path
}

fn starts_unlocked(cx: &mut TestAppContext, path: &Path) -> bool {
    let store = Store::open(path).unwrap();
    cx.update(|cx| {
        malakt_mahoz::db::init(store, cx);
        malakt_mahoz::db::shared(cx).read(cx).unlocked
    })
}

#[gpui_kit::test]
fn an_unlocked_window_opens_another_profile_without_the_passkey(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    let other = profiles::add(&base, "x4pz7hqa").unwrap();
    let path = locked_profile(&base, &other.id);
    let opened = start(cx, &base, "");
    let (window, _) = open(cx);
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| lock::enable(&mut db.store).unwrap())
    });
    click(cx, window, "profile-menu");
    click(cx, window, ("profile-row", 1usize));
    assert_eq!(*opened.lock().unwrap(), [other.id]);
    assert!(starts_unlocked(cx, &path));
    assert!(!starts_unlocked(cx, &path));
}

#[gpui_kit::test]
fn a_window_without_a_lock_leaves_another_profile_locked(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    let other = profiles::add(&base, "x4pz7hqa").unwrap();
    let path = locked_profile(&base, &other.id);
    start(cx, &base, "");
    let (window, _) = open(cx);
    click(cx, window, "profile-menu");
    click(cx, window, ("profile-row", 1usize));
    assert!(!starts_unlocked(cx, &path));
}

#[gpui_kit::test]
fn a_running_profile_is_unlocked_when_it_is_opened_from_an_unlocked_one(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    let other = profiles::add(&base, "x4pz7hqa").unwrap();
    let path = locked_profile(&base, &other.id);
    cx.update(|cx| {
        malakt_mahoz::init(Store::open(&path).unwrap(), cx);
        malakt_mahoz::db::watch(cx);
    });
    let unlocked = |cx: &mut TestAppContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(3));
        cx.run_until_parked();
        cx.update(|cx| malakt_mahoz::db::shared(cx).read(cx).unlocked)
    };
    assert!(!unlocked(cx));
    profiles::hand_unlock(&base, &other.id).unwrap();
    assert!(unlocked(cx));
}

fn lets_go(running: impl Fn() -> bool) -> bool {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while running() {
        if std::time::Instant::now() > until {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    true
}

#[test]
fn the_running_mark_is_seen_until_the_app_lets_go() {
    use malakt_mahoz::mcp::{app_running, mark_running};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("data.sqlite3");
    assert!(!app_running(&db));
    let running = mark_running(&db).unwrap();
    assert!(app_running(&db));
    assert!(app_running(&db));
    assert!(mark_running(&db).is_err());
    drop(running);
    assert!(lets_go(|| app_running(&db)));
    let again = mark_running(&db).unwrap();
    assert!(app_running(&db));
    drop(again);
}

#[test]
fn a_running_profile_is_not_removed() {
    use malakt_mahoz::profiles::{database_in, dir_in};
    let root = tempfile::tempdir().unwrap();
    let base = root.path();
    let a = profiles::add(base, "A").unwrap();
    std::fs::create_dir_all(dir_in(base, &a.id)).unwrap();
    assert!(!profiles::running(base, &a.id));
    let held = malakt_mahoz::mcp::mark_running(&database_in(base, &a.id)).unwrap();
    assert!(profiles::running(base, &a.id));
    assert!(!profiles::running(base, ""));
    let error = profiles::remove(base, &a.id).unwrap_err();
    assert!(error.contains("「A」"), "{error}");
    assert!(dir_in(base, &a.id).exists());
    drop(held);
    assert!(lets_go(|| profiles::running(base, &a.id)));
    profiles::remove(base, &a.id).unwrap();
}

fn start_on_disk(cx: &mut TestAppContext, base: &Path, current: &str) -> Opened {
    std::fs::create_dir_all(profiles::dir_in(base, current)).unwrap();
    let store = Store::open(profiles::database_in(base, current)).unwrap();
    cx.update(|cx| malakt_mahoz::init(store, cx));
    let opened: Opened = Arc::default();
    let log = opened.clone();
    let launch: profiles::Launch = Arc::new(move |_, id| {
        log.lock().unwrap().push(id.to_owned());
        Ok(())
    });
    cx.update(|cx| cx.set_global(Profiles::at(base.to_owned(), current.to_owned(), launch)));
    opened
}

fn titles_in(path: &Path) -> Vec<String> {
    Store::open(path)
        .unwrap()
        .tasks(malakt_core::Scope::All, &malakt_core::TaskFilter::default())
        .unwrap()
        .into_iter()
        .map(|task| task.title)
        .collect()
}

#[gpui_kit::test]
fn a_change_in_one_profile_stays_out_of_the_other_and_removing_one_keeps_the_rest(
    cx: &mut TestAppContext,
) {
    let (_dir, base) = tmp();
    let work = profiles::add(&base, "書生という").unwrap();
    let home = profiles::add(&base, "見当がつかぬ").unwrap();
    std::fs::create_dir_all(profiles::dir_in(&base, &home.id)).unwrap();
    Store::open(profiles::database_in(&base, &home.id)).unwrap();
    let work_db = profiles::database_in(&base, &work.id);
    let home_db = profiles::database_in(&base, &home.id);
    let opened = start_on_disk(cx, &base, &work.id);
    let (window, view) = open(cx);

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = malakt_core::TaskDraft::titled("吾輩は猫である");
            db.store.create_task(None, &draft).unwrap();
            cx.notify();
        })
    });
    cx.update_window(window, |_, window, cx| {
        theme::set(Choice::Dark, window, cx).unwrap()
    })
    .unwrap();
    let mut columns: Vec<TableColumn> = Column::ALL.map(TableColumn::new).to_vec();
    columns[0].hidden = true;
    columns[1].width = 200.;
    let columns = format_columns(&columns);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .set_setting(COLUMNS_SETTING, Some(&columns))
                .unwrap();
        })
    });
    assert_eq!(titles_in(&work_db), ["吾輩は猫である"]);
    assert_eq!(
        Store::open(&work_db)
            .unwrap()
            .setting(COLUMNS_SETTING)
            .unwrap()
            .as_deref(),
        Some(columns.as_str())
    );

    click(cx, window, "profile-menu");
    click(cx, window, ("profile-row", 2usize));
    assert_eq!(opened.lock().unwrap().last(), Some(&home.id));
    let other = Store::open(&home_db).unwrap();
    assert!(titles_in(&home_db).is_empty());
    assert_eq!(other.setting(COLUMNS_SETTING).unwrap(), None);
    assert_eq!(other.setting(settings::MODE).unwrap(), None);
    drop(other);

    click(cx, window, "profile-menu");
    ui(cx, window, |window, cx| {
        window.hover(("profile-row", 2usize), cx)
    });
    click(cx, window, ("profile-remove", 2usize));
    click(cx, window, "remove-profile-yes");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    assert_eq!(names(&base), ["デフォルト", "書生という"]);
    assert!(!profiles::dir_in(&base, &home.id).exists());
    assert_eq!(titles_in(&work_db), ["吾輩は猫である"]);
    assert_eq!(
        Store::open(&work_db)
            .unwrap()
            .setting(COLUMNS_SETTING)
            .unwrap()
            .as_deref(),
        Some(columns.as_str())
    );
}

#[gpui_kit::test]
fn profiles_beyond_the_window_height_scroll_to_the_last_one_which_renames_and_opens(
    cx: &mut TestAppContext,
) {
    let (_dir, base) = tmp();
    let long = "吾輩は猫である名前はまだ無い".repeat(4);
    for n in 0..30 {
        profiles::add(&base, &format!("{long}{n}")).unwrap();
    }
    let opened = start(cx, &base, "");
    let (window, view) = open(cx);
    let last = ("profile-row", 30usize);
    let inside_the_window = |window: &gpui_kit::Window, bounds: Bounds<gpui_kit::Pixels>| {
        bounds.bottom() <= window.viewport_size().height
            && bounds.right() <= window.viewport_size().width
    };

    click(cx, window, "profile-menu");
    ui(cx, window, |window, cx| {
        let panel = window.find("profile-panel").bounds();
        assert!(inside_the_window(window, panel), "{panel:?}");
        assert!(window.find("profile-add").visible());
        assert!(window.find("profile-sync").visible());
        window.scroll(
            ("profile-row", 0usize),
            gpui_kit::ScrollDelta::Pixels(Point::new(px(0.), px(-5000.))),
            cx,
        );
    });
    ui(cx, window, |window, cx| {
        let panel = window.find("profile-panel").bounds();
        let row = window.find(last);
        assert!(row.visible());
        let row = row.bounds();
        assert!(
            row.right() <= panel.right() && row.bottom() <= panel.bottom(),
            "{row:?} {panel:?}"
        );
        window.hover(last, cx);
    });

    click(cx, window, ("profile-rename", 30usize));
    input_and_press(cx, window, "q7xk2mvp", "enter");
    assert_eq!(names(&base).len(), 31);
    assert_eq!(names(&base)[30], "q7xk2mvp");

    press(cx, window, "escape");
    cx.update(|cx| assert!(view.read(cx).profile_menu.is_none()));
    click(cx, window, "profile-menu");
    ui(cx, window, |window, cx| {
        window.scroll(
            ("profile-row", 0usize),
            gpui_kit::ScrollDelta::Pixels(Point::new(px(0.), px(-5000.))),
            cx,
        );
    });
    click(cx, window, last);
    let list = profiles::read(&base).unwrap();
    assert_eq!(*opened.lock().unwrap(), [list[30].id.clone()]);
    cx.update(|cx| assert!(view.read(cx).profile_menu.is_none()));
}

#[gpui_kit::test]
fn the_corners_of_an_overflowing_profile_list_stay_clipped(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    for n in 0..30 {
        profiles::add(&base, &format!("q7xk2mvp{n}")).unwrap();
    }
    start(cx, &base, "");
    let (window, _view) = open(cx);
    click(cx, window, "profile-menu");
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("profiles {choice:?}"));
    }
}
