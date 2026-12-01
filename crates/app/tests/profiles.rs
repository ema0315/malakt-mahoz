//! ヘッダーのプロファイルのパネルを、画面を通して操作するテスト。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    px, size, AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions,
};
use malakt_core::Store;
use malakt_mahoz::profiles::{self, Profiles};
use malakt_mahoz::{MainView, Modal};

/// 開いたプロファイルの記録。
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

/// 名前を聞いてからプロファイルを足し、別のプロセスで開く。今のプロファイルのデータには触らない。
#[gpui_kit::test]
fn a_new_profile_asks_for_a_name_and_opens_apart(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    let opened = start(cx, &base, "");
    let (window, view) = open(cx);

    // 開いて閉じるだけでは、一覧のファイルは作られない
    ui(cx, window, |window, cx| window.click("profile-menu", cx));
    ui(cx, window, |window, _| {
        assert!(window.find(("profile-row", 0usize)).visible());
        assert!(window.try_find(("profile-row", 1usize)).is_none());
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert!(view.read(cx).profile_menu.is_none()));
    assert!(!base.join("profiles.json").exists());

    // 追加を押すと、その場に名前の欄が出る。Esc で取り消すと、何も足さない
    ui(cx, window, |window, cx| window.click("profile-menu", cx));
    ui(cx, window, |window, cx| window.click("profile-add", cx));
    ui(cx, window, |window, cx| {
        assert!(window.find("profile-name-input").visible());
        window.input("仕事", cx);
        window.press("escape", cx);
    });
    assert_eq!(names(&base), ["デフォルト"]);
    assert!(opened.lock().unwrap().is_empty());
    // パネルは開いたまま（Esc は 1 つだけ閉じる）
    cx.update(|cx| assert!(view.read(cx).profile_menu.is_some()));

    // 空のまま Enter では足さない
    ui(cx, window, |window, cx| window.click("profile-add", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    assert_eq!(names(&base), ["デフォルト"]);

    // 名前を書いて Enter で足し、そのプロファイルを開く
    ui(cx, window, |window, cx| window.click("profile-add", cx));
    ui(cx, window, |window, cx| {
        window.input("仕事", cx);
        window.press("enter", cx);
    });
    let list = profiles::read(&base).unwrap();
    assert_eq!(names(&base), ["デフォルト", "仕事"]);
    assert_eq!(*opened.lock().unwrap(), [list[1].id.clone()]);
    cx.update(|cx| assert!(view.read(cx).profile_menu.is_none()));

    // 一覧から選ぶと開く。今のプロファイルを選んでも、何も開かない
    ui(cx, window, |window, cx| window.click("profile-menu", cx));
    ui(cx, window, |window, cx| {
        window.click(("profile-row", 0usize), cx)
    });
    assert_eq!(opened.lock().unwrap().len(), 1);
    ui(cx, window, |window, cx| window.click("profile-menu", cx));
    ui(cx, window, |window, cx| {
        window.click(("profile-row", 1usize), cx)
    });
    assert_eq!(opened.lock().unwrap().len(), 2);
    assert_eq!(opened.lock().unwrap()[1], list[1].id);
}

/// 名前の変更とアイコンの変更は一覧に残り、ほかのプロセスが足したものを消さない。
#[gpui_kit::test]
fn renaming_and_icons_keep_changes_from_other_windows(cx: &mut TestAppContext) {
    let (_dir, base) = tmp();
    let work = profiles::add(&base, "仕事").unwrap();
    start(cx, &base, &work.id);
    let (window, view) = open(cx);

    // パネルを開いたあとで、ほかのプロセスがプロファイルを足す
    ui(cx, window, |window, cx| window.click("profile-menu", cx));
    profiles::add(&base, "家").unwrap();

    // 名前を変える（パネルの古い一覧で、足されたものを消さない）
    ui(cx, window, |window, cx| {
        window.hover(("profile-row", 1usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("profile-rename", 1usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.input("恒久", cx);
        window.press("enter", cx);
    });
    assert_eq!(names(&base), ["デフォルト", "恒久", "家"]);
    // ヘッダーのボタンの名前も変わる
    cx.update(|cx| assert_eq!(profiles::global(cx).profile.name, "恒久"));

    // アイコンと色を変える
    // パネルは開いたまま
    ui(cx, window, |window, cx| {
        window.hover(("profile-row", 1usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("profile-look", 1usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::ProfileIcon(work.id.clone())));
    ui(cx, window, |window, cx| {
        window.click(("profile-color", 1usize), cx)
    });
    let star = malakt_mahoz::state::WORKSPACE_ICONS
        .iter()
        .position(|name| *name == "star")
        .unwrap();
    ui(cx, window, |window, cx| {
        window.click(("profile-icon", star), cx)
    });
    let list = profiles::read(&base).unwrap();
    assert_eq!(list[1].icon.as_deref(), Some("star"));
    assert_eq!(
        list[1].color.as_deref(),
        Some(malakt_core::WORKSPACE_COLORS[0])
    );
    assert_eq!(list[2].label(), "家");
    cx.update(|cx| assert_eq!(profiles::global(cx).profile.icon.as_deref(), Some("star")));
}

/// 削除は「はい」を押したときだけ。今のプロファイルとデフォルトには削除のボタンがない。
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

    ui(cx, window, |window, cx| window.click("profile-menu", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find(("profile-remove", 0usize)).is_none());
        assert!(window.try_find(("profile-remove", 1usize)).is_none());
    });
    ui(cx, window, |window, cx| {
        window.hover(("profile-row", 2usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("profile-remove", 2usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::RemoveProfile(home.id.clone())));
    // 「いいえ」では消さない
    ui(cx, window, |window, cx| {
        window.click("remove-profile-no", cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    assert!(profiles::dir_in(&base, &home.id).exists());

    ui(cx, window, |window, cx| window.click("profile-menu", cx));
    ui(cx, window, |window, cx| {
        window.hover(("profile-row", 2usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("profile-remove", 2usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click("remove-profile-yes", cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    assert_eq!(names(&base), ["デフォルト", "仕事"]);
    assert!(!profiles::dir_in(&base, &home.id).exists());
    // ほかのプロファイルのデータは残る
    assert_eq!(
        std::fs::read_to_string(profiles::database_in(&base, &work.id)).unwrap(),
        work.id
    );
    assert!(profiles::database_in(&base, "").exists());
}
