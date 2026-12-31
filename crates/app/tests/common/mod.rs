#![allow(dead_code)]

#[path = "../../../core/tests/common/executable.rs"]
pub mod executable;

use std::time::Duration;

use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    px, size, AnyWindowHandle, App, AppContext, Bounds, Entity, InputEvent, KeyDownEvent,
    KeyUpEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Size, TestAppContext, WindowBounds, WindowOptions,
};
use malakt_mahoz::ai::{self, Session};
use malakt_mahoz::{AiPane, MainView};
use serde_json::{json, Value};

const OWN_PROCESS: &str = "MALAKT_OWN_PROCESS";

pub fn ran_in_its_own_process() -> bool {
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("main");
    if name == "main" || std::env::var_os(OWN_PROCESS).is_some() {
        return false;
    }
    let ran = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--include-ignored", "--test-threads=1"])
        .env(OWN_PROCESS, "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&ran.stdout);
    let warned = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{said}{warned}");
    assert!(said.contains("1 passed"), "{said}");
    true
}

pub fn wait_for_rooms(cx: &App) {
    cx.background_executor().wait_outside(ai::follow::works(cx));
}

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

pub fn act(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    f: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
) {
    cx.update_window(window, |_, window, cx| f(window, cx))
        .unwrap();
    cx.run_until_parked();
}

pub fn look(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    f: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
) {
    act(cx, window, |window, cx| {
        window.render_frame(cx);
        f(window, cx);
    });
}

pub fn draw_changed(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    window.draw(cx).clear(cx);
}

pub fn tap_at(window: &mut gpui_kit::Window, position: Point<Pixels>, cx: &mut gpui_kit::App) {
    let (button, modifiers) = (MouseButton::Left, window.modifiers());
    let moved = MouseMoveEvent {
        position,
        pressed_button: None,
        modifiers,
    };
    let down = MouseDownEvent {
        button,
        position,
        modifiers,
        click_count: 1,
        first_mouse: false,
    };
    let up = MouseUpEvent {
        button,
        position,
        modifiers,
        click_count: 1,
    };
    for event in [
        moved.to_platform_input(),
        down.to_platform_input(),
        up.to_platform_input(),
    ] {
        window.dispatch_event(event, cx);
        draw_changed(window, cx);
    }
}

pub fn tap(
    window: &mut gpui_kit::Window,
    id: impl Into<gpui_kit::ElementId>,
    cx: &mut gpui_kit::App,
) {
    window.render_frame(cx);
    let id = id.into();
    let target = window.find(id.clone());
    assert!(target.visible(), "{id:?}");
    tap_at(window, target.bounds().center(), cx);
}

pub fn strike(window: &mut gpui_kit::Window, key: &str, cx: &mut gpui_kit::App) {
    window.render_frame(cx);
    let mut keystroke = Keystroke::parse_with_os(key, cx.platform_info().os).unwrap();
    if matches!(keystroke.key.as_str(), "enter" | "tab") {
        let down = KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        };
        window.dispatch_event(down.to_platform_input(), cx);
    } else {
        keystroke = keystroke.with_simulated_ime();
        window.dispatch_keystroke(keystroke.clone(), cx);
    }
    window.dispatch_event(KeyUpEvent { keystroke }.to_platform_input(), cx);
    draw_changed(window, cx);
}

pub fn visible(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
) -> bool {
    let mut shown = false;
    look(cx, window, |window, _| shown = window.find(id).visible());
    shown
}

pub fn found(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
) -> bool {
    let mut there = false;
    look(cx, window, |window, _| {
        there = window.try_find(id).is_some()
    });
    there
}

pub fn key_down(window: &mut gpui_kit::Window, key: &str, cx: &mut gpui_kit::App) {
    let key = gpui_kit::Keystroke::parse_with_os(key, cx.platform_info().os).expect("キー");
    window.dispatch_keystroke(key, cx);
}

pub fn retype(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str, text: &str) {
    click(cx, window, id);
    act(cx, window, |window, cx| {
        key_down(window, "secondary-a", cx);
        type_text(window, text, cx);
    });
}

pub fn copy_all(cx: &mut TestAppContext, window: AnyWindowHandle) -> String {
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
    act(cx, window, |window, cx| {
        key_down(window, "secondary-a", cx);
        key_down(window, "secondary-c", cx);
    });
    cx.read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default()
}

pub fn type_text(window: &mut gpui_kit::Window, text: &str, cx: &mut gpui_kit::App) {
    type_keys(window, text, cx);
    window.render_frame(cx);
}

fn type_keys(window: &mut gpui_kit::Window, text: &str, cx: &mut gpui_kit::App) {
    window.render_frame(cx);
    for character in text.chars() {
        let text = character.to_string();
        let mut key =
            gpui_kit::Keystroke::parse_with_os(&text, cx.platform_info().os).expect("1 文字のキー");
        key.key_char = Some(text);
        window.dispatch_keystroke(key, cx);
    }
}

pub fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: impl Into<gpui_kit::ElementId>) {
    act(cx, window, |window, cx| window.click(id, cx));
}

pub fn toggle_bots_in(window: &mut gpui_kit::Window, cx: &mut App) {
    let root = window.root::<gpui_kit::base::Root>().flatten().unwrap();
    let view = root.read(cx).view().clone().downcast::<MainView>().unwrap();
    view.update(cx, |view, cx| view.toggle_ai(window, cx));
}

pub fn toggle_bots(cx: &mut TestAppContext, window: AnyWindowHandle) {
    act(cx, window, toggle_bots_in);
}

pub fn double_click(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
) {
    act(cx, window, |window, cx| window.double_click(id, cx));
}

pub fn press(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    act(cx, window, |window, cx| window.press(key, cx));
}

pub fn input(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    act(cx, window, |window, cx| type_text(window, text, cx));
}

pub fn press_keys(cx: &mut TestAppContext, window: AnyWindowHandle, keys: &[&str]) {
    act(cx, window, |window, cx| {
        for key in keys {
            window.press(key, cx);
        }
    });
}

pub fn input_and_press(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str, key: &str) {
    act(cx, window, |window, cx| {
        type_text(window, text, cx);
        window.press(key, cx);
    });
}

pub fn click_input(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
    text: &str,
) {
    act(cx, window, |window, cx| {
        window.click(id, cx);
        type_text(window, text, cx);
    });
}

pub fn click_input_press(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
    text: &str,
    key: &str,
) {
    act(cx, window, |window, cx| {
        window.click(id, cx);
        type_text(window, text, cx);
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
    look(cx, window, |window, cx| {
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
        look(cx, window, |_, _| {});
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

pub fn free_port() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};
    static TAKEN: AtomicU16 = AtomicU16::new(0);
    let own = (std::process::id() % 1000) as u16 * 10;
    loop {
        let port = 20000 + (own + TAKEN.fetch_add(1, Ordering::Relaxed)) % 12000;
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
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
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(15) {
        cx.run_until_parked();
        if read(cx, &f) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("輩は猫である名前はまだ無: {what}");
}

pub fn keep_looking(time: Duration, mut look: impl FnMut()) {
    let started = std::time::Instant::now();
    while started.elapsed() < time {
        look();
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub fn sleep_and_measure(time: Duration) -> Duration {
    let started = std::time::Instant::now();
    std::thread::sleep(time);
    started.elapsed()
}

pub fn say(cx: &mut TestAppContext, window: AnyWindowHandle, pane: &Entity<AiPane>, text: &str) {
    act(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        type_keys(window, text, cx);
        window.click("ai-send", cx);
    });
}

pub fn text_reply(text: &str) -> Value {
    json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": text}]})
}

pub fn pick_menu_item(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    ui(cx, window, |window, cx| click_menu_item(window, label, cx));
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

pub fn add_tab(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    click(cx, window, "term-new");
    pick_menu_item(cx, window, label);
}

pub fn shell_menu(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    click(cx, window, "ai-shell-more");
    pick_menu_item(cx, window, label);
}

pub fn effort_chip(effort: malakt_ai::Effort) -> gpui_kit::SharedString {
    format!("ai-effort-{}", effort.as_str()).into()
}

#[cfg(unix)]
pub fn fake_acp_agent(dir: &std::path::Path) -> String {
    let model = json!({"id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "%s",
        "options": [{"value": "default", "name": "Default"}, {"value": "y9fz3wqd", "name": "Y9fz"}]});
    let effort = json!({"id": "effort", "name": "Effort", "category": "thought_level", "type": "select", "currentValue": "%s",
        "options": [{"value": "default", "name": "Default"}, {"value": "high", "name": "High"}, {"value": "ultra", "name": "Ultra"}]});
    let fast = json!({"id": "fast", "name": "Fast", "category": "speed", "type": "select", "currentValue": "%s",
        "options": [{"value": "off", "name": "Off"}, {"value": "on", "name": "On"}]});
    let chunk = |text: &str| {
        json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "h3nd8wzr",
               "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})
    };
    let script = format!(
        "#!/bin/sh\n\
         log=\"$(dirname \"$0\")/said.jsonl\"\n\
         model=default; effort=default; fast=off\n\
         options() {{\n\
           printf '{model}' \"$model\"\n\
           if [ \"$model\" = y9fz3wqd ]; then printf ',{effort},{fast}' \"$effort\" \"$fast\"; fi\n\
         }}\n\
         tell() {{ printf '{{\"jsonrpc\":\"2.0\",\"id\":%s,\"result\":{{\"sessionId\":\"h3nd8wzr\",\"configOptions\":[%s]}}}}\\n' \"$id\" \"$(options)\"; }}\n\
         part() {{ printf '%s' \"$line\" | sed -n 's/.*\"'\"$1\"'\":\"\\([^\"]*\\)\".*/\\1/p'; }}\n\
         while IFS= read -r line; do\n\
           printf '%s\\n' \"$line\" >> \"$log\"\n\
           head=${{line%%'\"params\"'*}}\n\
           id=$(printf '%s' \"$head\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n\
           case \"$head\" in\n\
             *'\"initialize\"'*) echo '{{\"jsonrpc\":\"2.0\",\"id\":'$id',\"result\":{{\"protocolVersion\":1,\"agentInfo\":{{\"name\":\"q7xk2mvp\",\"version\":\"0.1.0\"}}}}}}' ;;\n\
             *'\"session/new\"'*) tell ;;\n\
             *'\"session/set_config_option\"'*)\n\
               case \"$(part configId)\" in\n\
                 model) model=$(part value); effort=default; fast=off ;;\n\
                 effort) effort=$(part value) ;;\n\
                 fast) fast=$(part value) ;;\n\
               esac\n\
               tell ;;\n\
             *'\"session/prompt\"'*) echo '{a}'; sleep 1; echo '{b}'; echo '{{\"jsonrpc\":\"2.0\",\"id\":'$id',\"result\":{{\"stopReason\":\"end_turn\"}}}}' ;;\n\
           esac\n\
         done\n",
        a = chunk("名前は"),
        b = chunk("まだ無い。"),
    );
    let program = dir.join("q7xk2mvp-acp");
    executable::write(&program, script);
    program.display().to_string()
}

#[cfg(unix)]
pub fn fake_opencode_acp_agent(dir: &std::path::Path) -> String {
    let usual = fake_acp_agent(dir);
    let reading = "while IFS= read -r line; do\n";
    let script = std::fs::read_to_string(&usual)
        .unwrap()
        .replace("sleep 1; ", "")
        .replace(
            reading,
            &format!(
                "{reading}case \"$line\" in *'\"session/prompt\"'*) printf '%s\\n' \"$OPENCODE_CONFIG_CONTENT\" >> \"$(dirname \"$0\")/config.jsonl\" ;; esac\n"
            ),
        );
    executable::write(std::path::Path::new(&usual), script);
    let program = dir.join("opencode");
    std::fs::rename(usual, &program).unwrap();
    program.display().to_string()
}

#[cfg(unix)]
pub fn acp_agent_that_looks_things_up(dir: &std::path::Path) -> String {
    let update = |update: Value| json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "h3nd8wzr", "update": update}});
    let chunk = |text: &str| {
        update(
            json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}),
        )
    };
    let script = format!(
        "#!/bin/sh\n\
         ends() {{ echo '{{\"jsonrpc\":\"2.0\",\"id\":'$1',\"result\":{{\"stopReason\":\"'$2'\"}}}}'; }}\n\
         while IFS= read -r line; do\n\
           id=$(printf '%s' \"${{line%%'\"params\"'*}}\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n\
           case \"$line\" in\n\
             *'\"optionId\":\"a\"'*) echo '{answer}'; ends $asked end_turn ;;\n\
             *'\"optionId\":\"r\"'*) ends $asked cancelled ;;\n\
             *'\"initialize\"'*) echo '{{\"jsonrpc\":\"2.0\",\"id\":'$id',\"result\":{{\"protocolVersion\":1}}}}' ;;\n\
             *'\"session/new\"'*) echo '{{\"jsonrpc\":\"2.0\",\"id\":'$id',\"result\":{{\"sessionId\":\"h3nd8wzr\"}}}}' ;;\n\
             *'\"session/prompt\"'*)\n\
               asked=$id\n\
               if [ -f \"$(dirname \"$0\")/cancels\" ]; then\n\
                 echo '{first}'; sleep 0.3; ends $id cancelled\n\
               else\n\
                 echo '{first}'; echo '{tool}'; sleep 1; echo '{ask}'\n\
               fi ;;\n\
           esac\n\
         done\n",
        first = chunk("名前は"),
        answer = chunk("まだ無い。"),
        tool = update(json!({"sessionUpdate": "tool_call", "toolCallId": "q7xk2mvp", "title": "y9fz3wqd", "kind": "search"})),
        ask = json!({"jsonrpc": "2.0", "id": 0, "method": "session/request_permission", "params": {
            "sessionId": "h3nd8wzr", "toolCall": {"toolCallId": "q7xk2mvp", "title": "y9fz3wqd", "kind": "search"},
            "options": [{"optionId": "a", "name": "Allow", "kind": "allow_once"},
                        {"optionId": "r", "name": "Reject", "kind": "reject_once"}]}}),
    );
    let program = dir.join("h3nd8wzr-acp");
    executable::write(&program, script);
    program.display().to_string()
}

#[cfg(unix)]
pub fn acp_agent_that_never_ends(dir: &std::path::Path) -> String {
    let answer = json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "w6tb9n", "update":
        {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "名前はまだ無い"}}}});
    let script = format!(
        "#!/bin/sh\n\
         while IFS= read -r line; do\n\
           id=$(printf '%s' \"${{line%%'\"params\"'*}}\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n\
           case \"$line\" in\n\
             *'\"initialize\"'*) echo '{{\"jsonrpc\":\"2.0\",\"id\":'$id',\"result\":{{\"protocolVersion\":1}}}}' ;;\n\
             *'\"session/new\"'*) echo '{{\"jsonrpc\":\"2.0\",\"id\":'$id',\"result\":{{\"sessionId\":\"w6tb9n\"}}}}' ;;\n\
             *'\"session/prompt\"'*) echo '{answer}' ;;\n\
           esac\n\
         done\n",
    );
    let program = dir.join("m2vq7c-acp");
    executable::write(&program, script);
    program.display().to_string()
}

pub fn until_made(word: &str, room: &std::path::Path) -> String {
    format!(
        "while [ ! -e {word} ]; do [ -d '{}' ] && kill -0 $PPID 2>/dev/null || exit 1; sleep 0.05; done",
        room.display()
    )
}

#[cfg(unix)]
pub fn acp_agent_that_waits(dir: &std::path::Path) -> String {
    let chunk = |text: &str| {
        json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "w6tb9n", "update":
            {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})
    };
    let script = format!(
        "#!/bin/sh\n\
         cd \"$(dirname \"$0\")\"\n\
         while IFS= read -r line; do\n\
           id=$(printf '%s' \"${{line%%'\"params\"'*}}\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n\
           case \"$line\" in\n\
             *'\"initialize\"'*) echo '{{\"jsonrpc\":\"2.0\",\"id\":'$id',\"result\":{{\"protocolVersion\":1}}}}' ;;\n\
             *'\"session/new\"'*) echo '{{\"jsonrpc\":\"2.0\",\"id\":'$id',\"result\":{{\"sessionId\":\"w6tb9n\"}}}}' ;;\n\
             *'\"session/prompt\"'*)\n\
               if [ -f asked ]; then printf '%s\\n' \"$line\" >> asked; echo '{next}'\n\
               else printf '%s\\n' \"$line\" > asked; echo '{first}'\n\
                 {held}; echo '{rest}'\n\
               fi\n\
               echo '{{\"jsonrpc\":\"2.0\",\"id\":'$id',\"result\":{{\"stopReason\":\"end_turn\"}}}}' ;;\n\
           esac\n\
         done\n",
        first = chunk("書生という"),
        rest = chunk("人間"),
        next = chunk("名前はまだ無い"),
        held = until_made("gate", dir),
    );
    let program = dir.join("w6tb9n-acp");
    executable::write(&program, script);
    program.display().to_string()
}

#[cfg(unix)]
pub fn acp_agent_that_uses_a_tool(dir: &std::path::Path) -> String {
    let chunk = |text: &str| {
        json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "w6tb9n", "update":
            {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})
    };
    let script = format!(
        "#!/bin/sh\n\
         cd \"$(dirname \"$0\")\"\n\
         while IFS= read -r line; do\n\
           printf '%s\\n' \"$line\" >> said.jsonl\n\
           id=$(printf '%s' \"${{line%%'\"params\"'*}}\" | sed -n 's/.*\"id\":\\([0-9]*\\).*/\\1/p')\n\
           case \"$line\" in\n\
             *'\"initialize\"'*) echo '{{\"jsonrpc\":\"2.0\",\"id\":'$id',\"result\":{{\"protocolVersion\":1}}}}' ;;\n\
             *'\"session/new\"'*) echo '{{\"jsonrpc\":\"2.0\",\"id\":'$id',\"result\":{{\"sessionId\":\"w6tb9n\"}}}}' ;;\n\
             *'\"session/prompt\"'*)\n\
               if [ -f used ]; then printf '%s\\n' '{done}'\n\
               else : > used; printf '%s\\n' '{call}'\n\
               fi\n\
               echo '{{\"jsonrpc\":\"2.0\",\"id\":'$id',\"result\":{{\"stopReason\":\"end_turn\"}}}}' ;;\n\
           esac\n\
         done\n",
        call = chunk("```malakt-tool\n{\"name\": \"list_tasks\", \"arguments\": {}}\n```"),
        done = chunk("名前はまだ無い"),
    );
    let program = dir.join("r5kd2x-acp");
    executable::write(&program, script);
    program.display().to_string()
}

#[cfg(unix)]
pub fn set_in_the_last_acp_session(dir: &std::path::Path) -> Vec<(String, String)> {
    let said: Vec<Value> = std::fs::read_to_string(dir.join("said.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let last = said.iter().rposition(|m| m["method"] == "session/new");
    said[last.unwrap()..]
        .iter()
        .filter(|m| m["method"] == "session/set_config_option")
        .map(|m| {
            let part = |name: &str| m["params"][name].as_str().unwrap().to_owned();
            (part("configId"), part("value"))
        })
        .collect()
}

#[cfg(unix)]
pub fn add_acp_agent(cx: &mut TestAppContext, dir: &std::path::Path) -> malakt_ai::Provider {
    add_agent_command(cx, &fake_acp_agent(dir))
}

pub fn add_agent_command(cx: &mut TestAppContext, command: &str) -> malakt_ai::Provider {
    let owner = session(cx);
    cx.update(|cx| {
        owner.update(cx, |s, cx| {
            let added = s.add_custom(cx).expect("サービスを足せる");
            s.edit_custom(
                added,
                "k3vn8rtc",
                command,
                malakt_ai::provider::Shape::Acp,
                cx,
            );
        })
    });
    cx.run_until_parked();
    read(cx, |s| {
        s.providers()
            .into_iter()
            .find(|p| p.label() == "k3vn8rtc")
            .unwrap()
    })
}

pub fn why_busy_left_alone(
    owner: &mut TestAppContext,
    mut other: Option<&mut TestAppContext>,
) -> Option<malakt_mahoz::idle::Why> {
    let settle = |owner: &mut TestAppContext, other: &mut Option<&mut TestAppContext>| match other {
        Some(other) => pump(owner, other),
        None => owner.run_until_parked(),
    };
    settle(owner, &mut other);
    owner.update(|cx| malakt_mahoz::db::shared(cx).update(cx, |db, _| db.last_input = 0));
    let told = std::rc::Rc::new(std::cell::RefCell::new(None));
    let put = told.clone();
    owner.update(|cx| {
        let judged = malakt_mahoz::idle::why_busy(cx);
        cx.spawn(async move |_| *put.borrow_mut() = Some(judged.await))
            .detach();
    });
    for _ in 0..200 {
        settle(owner, &mut other);
        if let Some(why) = told.borrow_mut().take() {
            return why;
        }
        owner
            .executor()
            .advance_clock(std::time::Duration::from_millis(100));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("吾輩は猫である");
}

pub fn level(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    pairs: &[(gpui_kit::ElementId, gpui_kit::ElementId)],
) {
    for scale in [1., 1.25, 1.5] {
        cx.simulate_window_scale(window, scale);
        cx.run_until_parked();
        look(cx, window, |window, _| {
            for (name, value) in pairs {
                let name_y = window.find(name.clone()).bounds().center().y;
                let value_y = window.find(value.clone()).bounds().center().y;
                assert!(
                    (name_y - value_y).abs() <= gpui_kit::px(1.),
                    "{name:?} {scale} {name_y:?} {value_y:?}"
                );
            }
        });
    }
}

pub fn ask_before_deleting(store: &mut malakt_core::Store) {
    let rule = r#"{"tools":{"delete_task":"ask"}}"#;
    store.set_setting("ai.autonomy", Some(rule)).unwrap();
}
