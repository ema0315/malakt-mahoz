mod common;
use common::*;

use std::sync::Arc;

use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{
    px, size, AnyWindowHandle, ElementId, Entity, Pixels, Size, TestAppContext, Window,
};
use malakt_ai::keys::MemoryKeys;
use malakt_core::artifact::Kind;
use malakt_core::{Store, TaskDraft};
use malakt_mahoz::state::CustomizeSection;
use malakt_mahoz::{ai::KeyState, AiConfig, MainView};

const TITLE: &str = "吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。";

fn phone() -> Size<Pixels> {
    size(px(390.), px(844.))
}

fn start(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>, String) {
    let mut store = Store::open_in_memory().unwrap();
    store.set_due_alert_hour(0).unwrap();
    let ws = store.create_workspace(None, "q7xk2mvp").unwrap().id;
    let today = malakt_core::view::today();
    let task = store
        .create_task(
            Some(&ws),
            &TaskDraft {
                title: TITLE.into(),
                start: Some(malakt_core::view::add_days(&today, -3)),
                due: Some(format!("{today} 18:00")),
                categories: vec!["w4t9bz".into()],
                ..Default::default()
            },
        )
        .unwrap()
        .id;
    let config = AiConfig {
        keys: Arc::new(MemoryKeys::default()),
        env: Arc::new(|_| None),
        ..Default::default()
    };
    cx.executor().allow_parking();
    cx.update(|cx| malakt_mahoz::init_with(store, config, cx));
    let (window, view) = open(cx, phone());
    (window, view, task)
}

fn outside(window: &Window, scope: &'static str, left: f32, right: f32) -> Vec<String> {
    let scope = ElementId::Name(scope.into());
    window
        .elements()
        .iter()
        .filter(|e| e.visible() && e.path().contains(&scope) && e.path().last() != Some(&scope))
        .filter(|e| e.bounds().size.width > px(0.))
        .filter(|e| e.bounds().left() < px(left - 0.5) || e.bounds().right() > px(right + 0.5))
        .map(|e| {
            let bounds = e.bounds();
            format!(
                "{:?} {:?}..{:?}",
                e.path().last().unwrap(),
                bounds.left(),
                bounds.right()
            )
        })
        .collect()
}

#[gpui_kit::test]
fn a_phone_wide_home_shows_the_title_over_the_due_date(cx: &mut TestAppContext) {
    let (window, _, _) = start(cx);
    ui(cx, window, |window, _| {
        let row = window.find(("due", 0usize)).bounds();
        let title = window.find(("due-title", 0usize)).bounds();
        let due = window.find(("home-due", 0usize)).bounds();
        assert_eq!(row.size.height, px(75.));
        assert!(title.size.width > px(200.), "{title:?}");
        assert!(title.bottom() <= due.top(), "{title:?} {due:?}");
        assert_eq!(title.left(), due.left());
        assert!(due.bottom() < row.bottom());
        assert_eq!(outside(window, "home", 0., 390.), Vec::<String>::new());
    });
    let (window, _) = open(cx, wide());
    ui(cx, window, |window, _| {
        let title = window.find(("due-title", 0usize)).bounds();
        let due = window.find(("home-due", 0usize)).bounds();
        assert!(title.right() < due.left());
        assert!((title.center().y - due.center().y).abs() < px(1.));
    });
}

#[gpui_kit::test]
fn a_phone_wide_header_keeps_the_title_and_one_theme_button(cx: &mut TestAppContext) {
    let (window, _, _) = start(cx);
    ui(cx, window, |window, _| {
        assert!(window.find("theme-menu").visible());
        assert!(window.try_find(("theme", 0usize)).is_none());
    });
    click(cx, window, "theme-menu");
    pick(cx, window, "ダーク");
    cx.update(|cx| {
        assert_eq!(
            malakt_mahoz::theme::choice(cx),
            malakt_mahoz::theme::Choice::Dark
        )
    });
    let (window, _) = open(cx, wide());
    ui(cx, window, |window, _| {
        assert!(window.try_find("theme-menu").is_none());
        assert!(window.find(("theme", 0usize)).visible());
    });
}

#[gpui_kit::test]
fn a_phone_wide_task_keeps_every_field_inside_the_card(cx: &mut TestAppContext) {
    let (window, view, task) = start(cx);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&task, window, cx));
    });
    cx.run_until_parked();
    let mut seen = 0;
    for step in 0..12 {
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                let end = v.detail_scroll.max_offset().y;
                let at = (px(300.) * step as f32).min(end);
                v.detail_scroll.set_offset(gpui_kit::point(px(0.), -at));
                cx.notify();
            })
        });
        ui(cx, window, |window, _| {
            for id in [
                "category-input",
                "elapsed-basis",
                "comment-write",
                "comment-wide",
            ] {
                let Some(found) = window.try_find(id) else {
                    continue;
                };
                let bounds = found.bounds();
                assert!(bounds.right() <= px(355.5), "{id} {bounds:?}");
                seen += 1;
            }
            assert_eq!(
                outside(window, "detail-panel", 0., 390.),
                Vec::<String>::new()
            );
        });
    }
    assert!(seen >= 3);
}

#[gpui_kit::test]
fn a_phone_wide_date_popover_fits_the_window(cx: &mut TestAppContext) {
    let (window, view, task) = start(cx);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&task, window, cx));
    });
    cx.run_until_parked();
    click(cx, window, "due-value");
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        let panel = window.find("date-pick").bounds();
        assert!(panel.left() >= px(0.) && panel.right() <= px(390.));
        assert_eq!(panel.size.width, px(370.));
        assert_eq!(
            outside(
                window,
                "date-pick",
                f32::from(panel.left()),
                f32::from(panel.right())
            ),
            Vec::<String>::new()
        );
    });
}

#[gpui_kit::test]
fn a_phone_wide_estimate_popover_fits_the_window(cx: &mut TestAppContext) {
    let (window, view, task) = start(cx);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_panel(&task, window, cx));
    });
    cx.run_until_parked();
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.detail_scroll
                .set_offset(gpui_kit::point(px(0.), px(-300.)));
            cx.notify();
        })
    });
    cx.run_until_parked();
    click(cx, window, "estimate-value");
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        let panel = window.find("estimate-pick").bounds();
        assert_eq!(panel.size.width, px(370.));
        assert_eq!(panel.left(), px(10.));
        assert_eq!(
            outside(window, "estimate-pick", 10., 380.),
            Vec::<String>::new()
        );
    });
}

#[gpui_kit::test]
fn a_phone_wide_artifact_editor_keeps_the_name_and_the_buttons(cx: &mut TestAppContext) {
    let (window, view, _) = start(cx);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.new_artifact(Kind::Html, window, cx).unwrap());
    });
    cx.run_until_parked();
    let row = |window: &Window| {
        let title = window.find("artifact-title").bounds();
        let body = window.find("artifact-body").bounds();
        let save = window.find("artifact-save").bounds();
        (title, body, save)
    };
    ui(cx, window, |window, _| {
        let (title, body, save) = row(window);
        let kind = window.find(("artifact-kind", 0usize)).bounds();
        assert_eq!((title.left(), title.right()), (body.left(), body.right()));
        assert!(title.bottom() <= kind.top(), "{title:?} {kind:?}");
        assert_eq!(save.right(), body.right());
    });
    let (window, view) = open(cx, wide());
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.new_artifact(Kind::Html, window, cx).unwrap());
    });
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        let (title, body, save) = row(window);
        let kind = window.find(("artifact-kind", 0usize)).bounds();
        assert!(title.right() < kind.left());
        assert!((title.center().y - kind.center().y).abs() < px(1.));
        assert_eq!(save.right(), body.right());
    });
}

#[gpui_kit::test]
fn phone_wide_settings_stay_inside_their_cards(cx: &mut TestAppContext) {
    let (window, view, _) = start(cx);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    let mut wrong = Vec::new();
    for section in CustomizeSection::ALL {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.show_appearance_section(section, window, cx))
        });
        cx.run_until_parked();
        ui(cx, window, |window, _| {
            wrong.extend(
                outside(window, "appearance-scroll", 108., 361.)
                    .into_iter()
                    .map(|line| format!("{} {line}", section.label())),
            );
        });
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[gpui_kit::test]
fn phone_wide_keys_and_ports_stay_inside_their_cards(cx: &mut TestAppContext) {
    let (window, view, _) = start(cx);
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.refresh_key(cx)));
    wait(cx, "q7xk2mvp", |s| s.key == KeyState::Missing);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    for (section, id) in [
        (CustomizeSection::AiModel, "ai-key-save"),
        (CustomizeSection::McpConnection, "keyless-add"),
        (CustomizeSection::McpConnection, "mcp-http-port"),
    ] {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| v.show_appearance_section(section, window, cx))
        });
        for _ in 0..200 {
            cx.run_until_parked();
            if found(cx, window, id) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        ui(cx, window, |window, _| {
            let bounds = window.find(id).bounds();
            assert!(bounds.left() >= px(108.), "{id} {bounds:?}");
            assert!(bounds.right() <= px(361.), "{id} {bounds:?}");
        });
    }
}
