#![allow(dead_code)]

use std::time::Duration;

use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    px, size, AnyWindowHandle, AppContext, Bounds, Entity, MouseButton, Pixels, Point, Size,
    TestAppContext, WindowBounds, WindowOptions,
};
use malakt_mahoz::ai::{self, Session};
use malakt_mahoz::{AiPane, MainView};
use serde_json::{json, Value};

pub fn open(
    cx: &mut TestAppContext,
    window_size: Size<Pixels>,
) -> (AnyWindowHandle, Entity<MainView>) {
    open_at(cx, Point::default(), window_size)
}

pub fn open_at(
    cx: &mut TestAppContext,
    origin: Point<Pixels>,
    window_size: Size<Pixels>,
) -> (AnyWindowHandle, Entity<MainView>) {
    cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin,
                size: window_size,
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

pub fn win(width: f32, height: f32) -> Size<Pixels> {
    let scale = malakt_mahoz::UI_SCALE;
    size(px(width * scale), px(height * scale))
}

pub fn wide() -> Size<Pixels> {
    size(px(2000.), px(1125.))
}

pub fn ui(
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

pub fn visible(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
) -> bool {
    let mut shown = false;
    ui(cx, window, |window, _| shown = window.find(id).visible());
    shown
}

pub fn found(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
) -> bool {
    let mut there = false;
    ui(cx, window, |window, _| {
        there = window.try_find(id).is_some()
    });
    there
}

pub fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: impl Into<gpui_kit::ElementId>) {
    ui(cx, window, |window, cx| window.click(id, cx));
}

pub fn double_click(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
) {
    ui(cx, window, |window, cx| window.double_click(id, cx));
}

pub fn press(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    ui(cx, window, |window, cx| window.press(key, cx));
}

pub fn input(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    ui(cx, window, |window, cx| window.input(text, cx));
}

pub fn press_keys(cx: &mut TestAppContext, window: AnyWindowHandle, keys: &[&str]) {
    ui(cx, window, |window, cx| {
        for key in keys {
            window.press(key, cx);
        }
    });
}

pub fn input_and_press(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str, key: &str) {
    ui(cx, window, |window, cx| {
        window.input(text, cx);
        window.press(key, cx);
    });
}

pub fn click_input(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
    text: &str,
) {
    ui(cx, window, |window, cx| {
        window.click(id, cx);
        window.input(text, cx);
    });
}

pub fn click_input_press(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
    text: &str,
    key: &str,
) {
    ui(cx, window, |window, cx| {
        window.click(id, cx);
        window.input(text, cx);
        window.press(key, cx);
    });
}

pub fn open_section(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    section: malakt_mahoz::state::CustomizeSection,
) {
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(section, window, cx);
        })
    });
}

pub fn pick(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    ui(cx, window, |window, cx| {
        let center = window.find_by_label(label).bounds().center();
        window.pointer_move(center, None, cx);
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
    });
}

pub fn drop_on(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
    paths: Vec<std::path::PathBuf>,
) {
    use gpui_kit::{ExternalPaths, FileDropEvent, PlatformInput};
    let id = id.into();
    ui(cx, window, |window, cx| {
        let position = window.find(id).bounds().center();
        window.dispatch_event(
            PlatformInput::FileDrop(FileDropEvent::Entered {
                position,
                paths: ExternalPaths(paths.into()),
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::FileDrop(FileDropEvent::Submit { position }),
            cx,
        );
    });
}

pub fn drop_text_on(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
    text: &str,
) {
    use gpui_kit::{ExternalText, FileDropEvent, PlatformInput};
    let id = id.into();
    ui(cx, window, |window, cx| {
        let position = window.find(id).bounds().center();
        window.dispatch_event(
            PlatformInput::FileDrop(FileDropEvent::TextEntered {
                position,
                text: ExternalText(text.to_owned()),
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::FileDrop(FileDropEvent::Submit { position }),
            cx,
        );
    });
}

pub fn pump(a: &mut TestAppContext, b: &mut TestAppContext) {
    for _ in 0..4 {
        a.run_until_parked();
        b.run_until_parked();
    }
}

pub fn round_corners_show_what_is_around(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    at: &str,
) {
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        cx.simulate_window_scale(window, scale);
        cx.run_until_parked();
        ui(cx, window, |_, _| {});
        let leaks = cx
            .update_window(window, |_, window, _| window.corner_leaks())
            .unwrap();
        assert!(leaks.is_empty(), "{at} {scale} {leaks:?}");
        cx.simulate_window_frame(window);
        cx.run_until_parked();
        let leaks = cx
            .update_window(window, |_, window, _| window.corner_leaks())
            .unwrap();
        assert!(leaks.is_empty(), "{at} {scale} {leaks:?}");
    }
}

pub fn frame_of(cx: &mut TestAppContext, handle: AnyWindowHandle) -> Entity<MainView> {
    cx.update(|cx| {
        handle
            .downcast::<gpui_kit::base::Root>()
            .and_then(|root| root.read(cx).ok())
            .and_then(|root| root.view().clone().downcast::<MainView>().ok())
            .expect("ウィンドウの根")
    })
}

pub fn tiny_png() -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 3, image::Rgb([200, 30, 30])))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

pub fn key(others: &'static str, mac: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        others
    }
}

pub fn store<R>(cx: &mut TestAppContext, f: impl FnOnce(&malakt_core::Store) -> R) -> R {
    cx.update(|cx| f(&malakt_mahoz::db::shared(cx).read(cx).store))
}

pub fn profile(id: &str, program: &str) -> malakt_term::Profile {
    malakt_term::Profile {
        id: id.into(),
        name: id.into(),
        kind: malakt_term::profile::Kind::Shell,
        program: program.into(),
        args: Vec::new(),
    }
}

pub fn write_in<R>(
    cx: &mut TestAppContext,
    view: &Entity<MainView>,
    f: impl FnOnce(&mut malakt_core::Store) -> malakt_core::Result<R>,
) -> Option<R> {
    cx.update(|cx| view.update(cx, |v, cx| v.write(cx, f)))
}

pub fn session(cx: &mut TestAppContext) -> Entity<Session> {
    cx.update(|cx| ai::shared(cx))
}

pub fn read<R>(cx: &mut TestAppContext, f: impl FnOnce(&Session) -> R) -> R {
    let session = session(cx);
    cx.update(|cx| f(session.read(cx)))
}

pub fn wait(cx: &mut TestAppContext, what: &str, f: impl Fn(&Session) -> bool) {
    for _ in 0..1500 {
        cx.run_until_parked();
        if read(cx, &f) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("輩は猫である名前はまだ無: {what}");
}

pub fn say(cx: &mut TestAppContext, window: AnyWindowHandle, pane: &Entity<AiPane>, text: &str) {
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input(text, cx);
        window.click("ai-send", cx);
    });
}

pub fn text_reply(text: &str) -> Value {
    json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": text}]})
}

pub fn click_menu_item(window: &mut gpui_kit::Window, label: &str, cx: &mut gpui_kit::App) {
    let item = |window: &mut gpui_kit::Window| {
        let found: Vec<_> = window
            .find_all_by_label(label)
            .into_iter()
            .filter(|e| format!("{:?}", e.path()).contains("popup-menu"))
            .collect();
        assert_eq!(found.len(), 1, "{label}");
        found[0].bounds()
    };
    for _ in 0..50 {
        window.render_frame(cx);
        let menu = window.find("popup-menu").bounds();
        let at = item(window);
        let dy = if at.top() < menu.top() {
            px(40.)
        } else if at.bottom() > menu.bottom() {
            px(-40.)
        } else {
            let center = at.center();
            window.pointer_move(center, None, cx);
            window.pointer_down(center, MouseButton::Left, cx);
            window.pointer_up(center, MouseButton::Left, cx);
            return;
        };
        window.scroll(
            "popup-menu",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), dy)),
            cx,
        );
    }
    panic!("{label} did not scroll into the menu");
}
