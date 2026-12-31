use std::time::Duration;

use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{AnyWindowHandle, AppContext, ElementId, Entity, TestAppContext, WindowOptions};
use malakt_core::peer::Selection;
use malakt_core::Store;
use malakt_link::pair::{Event, Pair};
use malakt_mahoz::db;
use malakt_mahoz::devices::Devices;

mod common;
use common::{click, found, input, look, pick, store};

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Devices>) {
    cx.update(|cx| malakt_mahoz::init(Store::open_in_memory().unwrap(), cx));
    cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| Devices::new(window, cx))
        })
        .unwrap()
    })
}

fn label(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<ElementId>,
) -> Option<String> {
    let mut label = None;
    look(cx, window, |window, _| {
        label = window
            .try_find(id)
            .map(|shown| shown.label().unwrap().to_owned());
    });
    label
}

fn wait_for(cx: &mut TestAppContext, window: AnyWindowHandle, id: impl Into<ElementId>) -> String {
    let id = id.into();
    for _ in 0..200 {
        if let Some(label) = label(cx, window, id.clone()) {
            return label;
        }
        std::thread::sleep(Duration::from_millis(10));
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
    }
    panic!("{id:?}")
}

fn receive_from(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    screen: &Entity<Devices>,
    phone: &mut Store,
) {
    screen.update(cx, |screen, cx| {
        screen.start(Some("127.0.0.1:0".into()), cx)
    });
    let address = label(cx, window, "peer-listening").unwrap();
    let other = Pair::start(Selection::Tasks, &address, false).unwrap();
    let code = wait_for(cx, window, "peer-code");
    assert_eq!(code.split_whitespace().count(), 6);
    let on_phone = (0..200).find_map(|_| {
        std::thread::sleep(Duration::from_millis(10));
        other.poll().unwrap()
    });
    assert!(matches!(on_phone, Some(Event::Code(on_phone)) if on_phone == code));
    click(cx, window, "peer-approve");
    other
        .approve(phone.peer_packet(Selection::Tasks).unwrap())
        .unwrap();
    wait_for(cx, window, ("peer-change", 0usize));
}

#[gpui_kit::test]
fn desktop_compares_codes_and_reviews_before_applying(cx: &mut TestAppContext) {
    let (window, screen) = open(cx);
    let mut phone = Store::open_in_memory().unwrap();
    let ws = phone.create_workspace(None, "h5cnp6").unwrap();
    receive_from(cx, window, &screen, &mut phone);
    look(cx, window, |window, _| {
        window.find_by_label("（なし） → h5cnp6");
    });
    assert!(store(cx, |s| s.workspace(&ws.id).is_err()));
    click(cx, window, "peer-apply");
    assert_eq!(store(cx, |s| s.workspace(&ws.id).unwrap().name), ws.name);
}

#[gpui_kit::test]
fn only_the_chosen_scope_is_marked_to_sync(cx: &mut TestAppContext) {
    let (window, _) = open(cx);
    let marked = |cx: &mut TestAppContext| {
        look(cx, window, |window, cx| window.click("peer-scope", cx));
        let mut checked = [false; 5];
        look(cx, window, |window, _| {
            checked = Selection::ALL
                .map(|scope| window.find_by_label(scope.label()).checked() == Some(true));
        });
        checked
    };
    assert_eq!(marked(cx), [true, false, false, false, false]);
    pick(cx, window, Selection::Bots.label());
    assert_eq!(marked(cx), [false, true, false, false, false]);
}

#[gpui_kit::test]
fn names_changed_on_both_devices_are_chosen_on_screen_before_applying(cx: &mut TestAppContext) {
    let (window, screen) = open(cx);
    let mut phone = Store::open_in_memory().unwrap();
    let first = phone.create_workspace(None, "h5cnp6").unwrap().id;
    let second = phone.create_workspace(None, "w2rk9d").unwrap().id;
    let db = cx.update(|cx| db::shared(cx));
    db.update(cx, |db, _| {
        let shared = db.store.peer_packet(Selection::Tasks).unwrap();
        shared
            .review(phone.peer_packet(Selection::Tasks).unwrap())
            .unwrap()
            .apply(&mut db.store, &[])
            .unwrap();
        db.store.rename_workspace(&first, "j4tq8m").unwrap();
        db.store.rename_workspace(&second, "n6vb3x").unwrap();
    });
    phone.rename_workspace(&first, "z8fd5s").unwrap();
    phone.rename_workspace(&second, "c3ym7g").unwrap();
    receive_from(cx, window, &screen, &mut phone);
    let first_is_on_top = label(cx, window, ("peer-change", 0usize)).unwrap() == "j4tq8m → z8fd5s";
    look(cx, window, |window, cx| {
        window.click(("peer-choice", 1usize), cx)
    });
    look(cx, window, |window, cx| {
        window.click(("peer-choice", 2usize), cx)
    });
    look(cx, window, |window, cx| window.click("peer-apply", cx));
    let names = [&first, &second].map(|id| store(cx, |s| s.workspace(id).unwrap().name));
    let expected = if first_is_on_top {
        ["z8fd5s", "n6vb3x"]
    } else {
        ["j4tq8m", "c3ym7g"]
    };
    assert_eq!(names, expected);
}

#[gpui_kit::test]
fn a_wrong_address_is_reported_and_waiting_is_stopped_and_started_again(cx: &mut TestAppContext) {
    let (window, screen) = open(cx);
    click(cx, window, "peer-address");
    input(cx, window, "q7xk2mvp");
    click(cx, window, "peer-connect");
    assert!(found(cx, window, "peer-message"));
    assert!(!found(cx, window, "peer-stop"));

    for _ in 0..2 {
        screen.update(cx, |screen, cx| {
            screen.start(Some("127.0.0.1:0".into()), cx)
        });
        cx.run_until_parked();
        assert!(found(cx, window, "peer-listening"));
        assert!(!found(cx, window, "peer-connect"));
        click(cx, window, "peer-stop");
        assert!(!found(cx, window, "peer-listening"));
        assert!(!found(cx, window, "peer-message"));
        assert!(found(cx, window, "peer-connect"));
    }
}
