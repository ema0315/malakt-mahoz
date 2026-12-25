mod common;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, Entity, TestAppContext};
use malakt_core::access::AccessKey;
use malakt_core::Store;

use common::ui;
use malakt_mahoz::state::{CustomizeSection, MainView};

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    cx.update(|cx| malakt_mahoz::init(Store::open_in_memory().unwrap(), cx));
    let (window, view) = common::open(cx, common::win(1280., 900.));
    cx.run_until_parked();
    common::open_section(cx, window, &view, CustomizeSection::AccessKeys);
    (window, view)
}

fn key(cx: &mut TestAppContext) -> AccessKey {
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .access_keys()
            .unwrap()[0]
            .clone()
    })
}

#[gpui_kit::test]
fn clicking_outside_the_key_name_saves_it(cx: &mut TestAppContext) {
    let (window, view) = open(cx);
    ui(cx, window, |window, cx| window.click("access-key-add", cx));
    ui(cx, window, |window, cx| {
        assert!(window.find("access-key-input").visible());
        window.input("r4mx8kqe", cx);
    });
    ui(cx, window, |window, cx| {
        window.click(("access-entry-hours", 0usize), cx)
    });
    assert_eq!(key(cx).name, "r4mx8kqe");
    cx.update(|cx| assert_eq!(view.read(cx).key_naming, None));

    ui(cx, window, |window, cx| window.click("access-key-name", cx));
    let id = key(cx).id;
    cx.update(|cx| assert_eq!(view.read(cx).key_naming, Some(id)));
    ui(cx, window, |window, cx| {
        window.input("w8tn3vbz", cx);
        window.press("enter", cx);
    });
    assert_eq!(key(cx).name, "w8tn3vbz");
}

#[gpui_kit::test]
fn an_end_before_the_start_runs_into_the_next_day(cx: &mut TestAppContext) {
    let (window, view) = open(cx);
    ui(cx, window, |window, cx| window.click("access-key-add", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    ui(cx, window, |window, cx| {
        window.click(("access-entry-hours", 1usize), cx)
    });
    let id = key(cx).id;
    ui(cx, window, |_, cx| {
        view.update(cx, |v, cx| {
            v.set_key_hours_time(&id, None, 0, false, 8 * 60, cx)
        })
    });
    ui(cx, window, |window, _| {
        assert_eq!(
            window.find(("access-entry-to", 0usize)).label(),
            Some("終わりの時刻")
        )
    });
    let hours = key(cx).windows[0].clone();
    assert_eq!((hours.from, hours.to), (9 * 60, 8 * 60));
}

#[gpui_kit::test]
fn going_back_from_a_key_closes_its_date_picker(cx: &mut TestAppContext) {
    let (window, view) = open(cx);
    ui(cx, window, |window, cx| window.click("access-key-add", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    ui(cx, window, |window, cx| {
        window.click("access-entry-expires", cx)
    });
    cx.update(|cx| assert!(view.read(cx).date_pick.is_some()));
    ui(cx, window, |window, cx| {
        window.click("access-entry-back", cx)
    });
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.date_pick.is_none());
        assert!(view.key_limits_open.is_none());
    });
}

#[gpui_kit::test]
fn clicking_outside_the_port_saves_it(cx: &mut TestAppContext) {
    let (window, view) = open(cx);
    ui(cx, window, |window, cx| {
        window.click(("mcp-http-port-mode", 1usize), cx)
    });
    ui(cx, window, |window, cx| window.click("mcp-http-port", cx));
    ui(cx, window, |window, cx| {
        assert!(window.find("access-key-limit-input").visible());
        window.press("secondary-a", cx);
        window.input("48213", cx);
    });
    ui(cx, window, |window, cx| {
        window.click(("mcp-http-port-mode", 1usize), cx)
    });
    cx.update(|cx| {
        assert_eq!(view.read(cx).mcp_http(cx).port, 48213);
        assert!(view.read(cx).key_limit_editing.is_none());
    });
}
