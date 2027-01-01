mod common;
use common::*;

use std::sync::Arc;

use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{
    px, size, AnyWindowHandle, Bounds, ElementId, Entity, Pixels, Size, TestAppContext, Window,
};
use malakt_ai::keys::MemoryKeys;
use malakt_core::access::{self, KeyPatch};
use malakt_core::artifact::Kind;
use malakt_core::caldav::Found;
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
    cx.update(|cx| {
        malakt_mahoz::init_with(store, config, cx);
        wait_for_rooms(cx);
    });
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

fn settings_cards(window: &Window) -> Vec<Bounds<Pixels>> {
    let scope = ElementId::Name("appearance-scroll".into());
    window
        .elements()
        .iter()
        .filter(|e| e.visible() && e.path().contains(&scope))
        .filter(|e| {
            let id = format!("{:?}", e.path().last().unwrap());
            id.starts_with("NamedInteger(\"settings-card\"")
        })
        .map(|e| e.bounds())
        .collect()
}

fn settings_column(window: &Window) -> (f32, f32) {
    let scroll = window.find("appearance-scroll").bounds();
    let cards = settings_cards(window);
    let first = *cards.first().expect("吾輩は猫である");
    assert!(first.left() > scroll.left(), "{first:?} {scroll:?}");
    assert!(first.right() < scroll.right(), "{first:?} {scroll:?}");
    for card in &cards {
        assert!((card.left() - first.left()).abs() < px(1.), "{cards:?}");
        assert!((card.right() - first.right()).abs() < px(1.), "{cards:?}");
    }
    (f32::from(first.left()), f32::from(first.right()))
}

fn outside_settings(window: &Window) -> Vec<String> {
    let (left, right) = settings_column(window);
    outside(window, "appearance-scroll", left, right)
}

#[gpui_kit::test]
fn a_phone_wide_home_shows_the_title_over_the_due_date(cx: &mut TestAppContext) {
    let (window, _, _) = start(cx);
    ui(cx, window, |window, _| {
        let row = window.find(("due", 0usize)).bounds();
        let title = window.find(("due-title", 0usize)).bounds();
        let due = window.find(("home-due", 0usize)).bounds();
        assert!(title.top() >= row.top(), "{row:?} {title:?}");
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
fn the_english_home_keeps_its_content_inside_the_round_corners(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    let (narrow, _, _) = start(cx);
    let (roomy, _) = open(cx, wide());
    malakt_words::within(malakt_words::Lang::En, || {
        for (place, window) in [("narrow", narrow), ("roomy", roomy)] {
            for choice in [Choice::Light, Choice::Dark] {
                ui(cx, window, |window, cx| {
                    theme::set(choice, window, cx).unwrap();
                    window.refresh();
                });
                ui(cx, window, |window, _| {
                    assert!(window.find(("due", 0usize)).visible());
                });
                round_corners_show_what_is_around(cx, window, &format!("{place} {choice:?}"));
            }
        }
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
            let panel = window.find("detail-panel").bounds();
            let column = window.find("subtask-input").bounds().right();
            assert!(column < panel.right(), "{column:?} {panel:?}");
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
                assert!(
                    bounds.right() <= column + px(0.5),
                    "{id} {bounds:?} {column:?}"
                );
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
        assert!(panel.size.width >= px(390. * 0.8), "{panel:?}");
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
        assert!(panel.left() > px(0.) && panel.right() < px(390.));
        assert!(panel.size.width >= px(390. * 0.8), "{panel:?}");
        assert!(
            (panel.left() - (px(390.) - panel.right())).abs() <= px(1.),
            "{panel:?}"
        );
        assert_eq!(
            outside(
                window,
                "estimate-pick",
                f32::from(panel.left()),
                f32::from(panel.right())
            ),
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
                outside_settings(window)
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
            let (left, right) = settings_column(window);
            assert!(bounds.left() >= px(left), "{id} {bounds:?} {left}");
            assert!(bounds.right() <= px(right), "{id} {bounds:?} {right}");
        });
    }
}

fn scroll_settings(cx: &mut TestAppContext, view: &Entity<MainView>, by: f32) {
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.appearance_scroll.scroll_by(px(by));
            cx.notify();
        })
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn phone_wide_access_keys_wrap_instead_of_cutting_the_text(cx: &mut TestAppContext) {
    let (window, view, _) = start(cx);
    let days: [Vec<(u32, u32)>; 7] = std::array::from_fn(|day| match day {
        0..=4 => vec![(9 * 60, 12 * 60), (13 * 60, 18 * 60)],
        _ => Vec::new(),
    });
    write_in(cx, &view, |s| {
        let key = s
            .issue_access_key("吾輩は猫である。名前はまだ無い。", false, false)?
            .key;
        s.update_access_key(
            &key.id,
            &KeyPatch {
                expires: Some(Some("2041-04-09".into())),
                windows: Some(access::windows_of(&days)),
                ..Default::default()
            },
        )
    })
    .unwrap();
    open_section(cx, window, &view, CustomizeSection::AccessKeys);
    let row = |window: &Window| window.find(("access-key", 0usize)).bounds();
    let mut wrapped = px(0.);
    ui(cx, window, |window, _| {
        wrapped = row(window).size.height;
        assert_eq!(outside_settings(window), Vec::<String>::new());
    });

    click(cx, window, ("access-key", 0usize));
    for (id, menu) in [
        ("access-key-name", false),
        ("access-entry-starts", false),
        ("access-entry-expiry-menu", false),
        ("access-key-rotate", true),
        ("access-key-revoke", true),
    ] {
        for _ in 0..20 {
            let mut near = false;
            ui(cx, window, |window, _| {
                assert_eq!(outside_settings(window), Vec::<String>::new());
                near = window
                    .try_find(id)
                    .is_some_and(|e| e.visible() && e.bounds().bottom() < px(740.));
            });
            if near {
                break;
            }
            scroll_settings(cx, &view, 100.);
        }
        assert!(found(cx, window, id), "{id}");
        if menu {
            click(cx, window, id);
            ui(cx, window, |window, _| {
                let menu = window.find("popup-menu").bounds();
                assert!(menu.left() >= px(0.), "{id} {menu:?}");
                assert!(menu.right() <= px(390.), "{id} {menu:?}");
                assert!(menu.bottom() <= px(844.), "{id} {menu:?}");
            });
            press(cx, window, "escape");
        }
    }

    let (window, view) = open(cx, wide());
    open_section(cx, window, &view, CustomizeSection::AccessKeys);
    ui(cx, window, |window, _| {
        let flat = row(window).size.height;
        assert!(flat < wrapped, "{flat:?} {wrapped:?}");
    });
}

#[gpui_kit::test]
fn phone_wide_calendars_show_the_workspace_under_the_name(cx: &mut TestAppContext) {
    let (window, view, _) = start(cx);
    write_in(cx, &view, |s| {
        let ws = s
            .create_workspace(None, "名前はまだ無い。どこで生れたか")?
            .id;
        let account = s.add_caldav_account(
            "https://q7xk2mvp.example/dav/",
            "u4hz9kqe",
            "",
            &[],
            &[Found {
                href: "/dav/r8vn2wtc/".into(),
                name: "吾輩は猫である。名前はまだ無い。".into(),
                read_only: true,
            }],
        )?;
        let calendar = s.caldav_calendars(&account.id)?.remove(0);
        s.link_caldav_calendar(&calendar.id, Some(&ws))
    })
    .unwrap();
    open_section(cx, window, &view, CustomizeSection::Sync);
    click(cx, window, ("caldav-calendar", 0usize));
    let parts = |window: &Window| {
        (
            window.find(("caldav-calendar", 0usize)).bounds(),
            window.find(("caldav-link", 0usize)).bounds(),
        )
    };
    ui(cx, window, |window, _| {
        let (name, link) = parts(window);
        assert!(name.bottom() <= link.top(), "{name:?} {link:?}");
        assert!(name.left() <= link.left(), "{name:?} {link:?}");
        assert_eq!(outside_settings(window), Vec::<String>::new());
    });

    let (window, view) = open(cx, wide());
    open_section(cx, window, &view, CustomizeSection::Sync);
    click(cx, window, ("caldav-calendar", 0usize));
    ui(cx, window, |window, _| {
        let (name, link) = parts(window);
        assert!(name.bottom() <= link.top(), "{name:?} {link:?}");
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_phone_shell_keeps_each_tabs_half_line_and_its_screen_inside_the_phone_width(
    cx: &mut TestAppContext,
) {
    let (window, view, task) = start(cx);
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |t, cx| {
            t.set_profiles(vec![profile("sh", "/bin/sh")], cx)
        })
    });
    ui(cx, window, |window, cx| {
        view.update(cx, |view, cx| view.open_panel(&task, window, cx));
    });
    click(cx, window, "task-terminal");
    ui(cx, window, |window, cx| {
        window.input("echo q7xk2mvp-$((9+9))", cx)
    });
    add_tab(cx, window, "ターミナル");
    ui(cx, window, |window, cx| window.input("echo z3r8wq", cx));
    ui(cx, window, |window, _| {
        assert_eq!(
            outside(window, "term-screen", 0., 390.),
            Vec::<String>::new()
        );
    });
    let first = cx
        .update(|cx| {
            malakt_mahoz::term::shared(cx)
                .read(cx)
                .tabs
                .first()
                .map(|tab| tab.id as usize)
        })
        .unwrap();
    ui(cx, window, |window, cx| {
        show_tab_in_strip(window, ("term-tab", first), cx);
        window.click(("term-tab", first), cx)
    });
    ui(cx, window, |window, cx| window.press("enter", cx));
    for _ in 0..1500 {
        cx.run_until_parked();
        let shown = cx.update(|cx| {
            malakt_mahoz::term::shared(cx)
                .read(cx)
                .active_tab()
                .map(|tab| tab.terminal.snapshot().text())
                .unwrap_or_default()
        });
        if shown.contains("q7xk2mvp-18\n") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let shown = cx.update(|cx| {
        malakt_mahoz::term::shared(cx)
            .read(cx)
            .active_tab()
            .map(|tab| tab.terminal.snapshot().text())
            .unwrap_or_default()
    });
    assert!(shown.contains("q7xk2mvp-18\n"), "{shown}");
    ui(cx, window, |window, _| {
        assert_eq!(
            outside(window, "term-screen", 0., 390.),
            Vec::<String>::new()
        );
    });
}

#[cfg(unix)]
fn show_tab_in_strip(window: &mut Window, id: (&'static str, usize), cx: &mut gpui_kit::App) {
    let strip = window.find("term-tabs").bounds();
    let tab = window.find(id).bounds();
    let delta = if tab.left() < strip.left() {
        strip.left() - tab.left()
    } else if tab.right() > strip.right() {
        strip.right() - tab.right()
    } else {
        return;
    };
    window.scroll(
        "term-tabs",
        gpui_kit::ScrollDelta::Pixels(gpui_kit::point(delta, px(0.))),
        cx,
    );
}
