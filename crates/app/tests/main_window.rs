use gpui_kit::{AnyWindowHandle, Entity, TestAppContext};
use malakt_mahoz::state::{CustomizeSection, Modal};
use malakt_mahoz::{session, shell_keys, term, LockNow, MainView, Quit};

fn start(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    cx.update(|cx| malakt_mahoz::init(malakt_core::Store::open_in_memory().unwrap(), cx));
    let opened = cx.update(malakt_mahoz::open_main_window).unwrap();
    cx.run_until_parked();
    opened
}

#[gpui_kit::test]
fn the_task_window_is_the_open_window_without_a_hosted_chat(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    cx.update(|cx| {
        assert!(view.read(cx).hosted.is_none());
        assert_eq!(malakt_mahoz::recent_task_window(cx), Some(window));
    });
}

#[gpui_kit::test]
fn quit_from_the_menu_marks_the_app_as_quitting(cx: &mut TestAppContext) {
    let (window, _) = start(cx);
    cx.update(|cx| assert!(!session::is_quitting(cx)));
    cx.dispatch_action(window, Quit);
    cx.run_until_parked();
    cx.update(|cx| assert!(session::is_quitting(cx)));
}

#[gpui_kit::test]
fn the_downloads_key_shows_the_downloads(cx: &mut TestAppContext) {
    let (window, _) = start(cx);
    cx.update(|cx| assert!(!term::shared(cx).read(cx).show_downloads));
    cx.dispatch_action(window, shell_keys::ShowDownloads);
    cx.run_until_parked();
    cx.update(|cx| assert!(term::shared(cx).read(cx).show_downloads));
}

#[gpui_kit::test]
fn lock_now_without_a_lock_opens_the_lock_settings(cx: &mut TestAppContext) {
    let (window, view) = start(cx);
    cx.dispatch_action(window, LockNow);
    cx.run_until_parked();
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.modal, Modal::Appearance);
        assert_eq!(view.appearance_section, CustomizeSection::Lock);
    });
}
