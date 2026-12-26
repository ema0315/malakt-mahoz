use gpui_kit::*;
use malakt_words::say;

use crate::far_drag::{self, Carried};

#[derive(Default)]
struct Carrying {
    url: Option<String>,
    source: Option<AnyWindowHandle>,
    local: Option<AnyWindowHandle>,
}

impl Global for Carrying {}

fn carrying(cx: &mut App) -> &mut Carrying {
    cx.default_global::<Carrying>()
}

pub struct Grip;

impl Render for Grip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        canvas(
            |_, _, _| {},
            |_, _, window, _| {
                window.on_mouse_event(|event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        moved(event.position, window, cx);
                    }
                });
                window.on_mouse_event(|event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        released(event.position, window, cx);
                    }
                });
            },
        )
        .size_0()
    }
}

pub fn grab(url: &str, window: &Window, cx: &mut App) -> Entity<Grip> {
    let carrying = carrying(cx);
    carrying.url = Some(url.to_owned());
    carrying.source = Some(window.window_handle());
    carrying.local = None;
    far_drag::begin(cx);
    cx.new(|_| Grip)
}

fn source_url(window: &Window, cx: &App) -> Option<String> {
    let carrying = cx.try_global::<Carrying>()?;
    (carrying.source == Some(window.window_handle()))
        .then(|| carrying.url.clone())
        .flatten()
}

fn inside(at: Point<Pixels>, window: &Window) -> bool {
    Bounds::new(Point::default(), window.viewport_size()).contains(&at)
}

fn moved(at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let Some(url) = source_url(window, cx) else {
        return;
    };
    if !cx.has_active_drag() {
        return;
    }
    cx.hold_drag_still();
    let screen = window.bounds().origin + at;
    let outside = !inside(at, window);
    let far = outside
        .then(|| far_drag::remote_at(screen, window, cx))
        .flatten();
    let local = (outside && far.is_none())
        .then(|| local_at(screen, window, cx))
        .flatten();
    if outside && far.is_none() && local.is_none() && hand_to_os(&url, window, cx) {
        return;
    }
    far_drag::over(far, screen, &Carried::Url { url }, window, cx);
    hover_local(local, screen, cx);
}

fn released(at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let Some(url) = source_url(window, cx) else {
        return;
    };
    let was = carrying(cx).local.take();
    carrying(cx).url = None;
    carrying(cx).source = None;
    if inside(at, window) {
        far_drag::end(cx);
        point_away(was, cx);
        return;
    }
    let screen = window.bounds().origin + at;
    if let Some(far) = far_drag::remote_at(screen, window, cx) {
        point_away(was, cx);
        if !far_drag::drop(far, screen, &Carried::Url { url: url.clone() }, None, cx) {
            not_dropped(&url, cx);
        }
        return;
    }
    far_drag::end(cx);
    let Some(target) = local_at(screen, window, cx) else {
        point_away(was, cx);
        return;
    };
    if was != Some(target) {
        point_away(was, cx);
    }
    let dropped = target.update(cx, |_, window, cx| {
        let position = screen - window.bounds().origin;
        window.dispatch_event(
            PlatformInput::FileDrop(FileDropEvent::Pending { position }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::FileDrop(FileDropEvent::Submit { position }),
            cx,
        );
        window.activate_window();
    });
    if dropped.is_err() {
        not_dropped(&url, cx);
    }
}

fn not_dropped(url: &str, cx: &mut App) {
    crate::ai::shared(cx).update(cx, |s, cx| {
        s.set_error(
            Some(say!("{url} をほかのウィンドウに渡せませんでした。", url).into()),
            cx,
        );
    });
}

fn hand_to_os(url: &str, window: &mut Window, cx: &mut App) -> bool {
    let started = crate::file_drag::drag_text(url.to_owned(), window, cx, |error, cx| {
        crate::ai::shared(cx).update(cx, |s, cx| s.set_error(Some(error.into()), cx));
    });
    if !started {
        return false;
    }
    let was = carrying(cx).local.take();
    carrying(cx).url = None;
    carrying(cx).source = None;
    point_away(was, cx);
    far_drag::end(cx);
    cx.stop_active_drag(window);
    true
}

fn local_at(screen: Point<Pixels>, window: &Window, cx: &mut App) -> Option<AnyWindowHandle> {
    let own = window.window_handle();
    let ghost = far_drag::ghost_window(cx);
    let mut found: Vec<AnyWindowHandle> = Vec::new();
    for handle in cx.windows() {
        if handle == own || Some(handle) == ghost {
            continue;
        }
        if handle
            .update(cx, |_, window, _| window.bounds().contains(&screen))
            .unwrap_or(false)
        {
            found.push(handle);
        }
    }
    if let Some(stack) = cx.window_stack() {
        found.sort_by_key(|w| stack.iter().position(|s| s == w).unwrap_or(usize::MAX));
    }
    found.into_iter().next()
}

fn hover_local(local: Option<AnyWindowHandle>, screen: Point<Pixels>, cx: &mut App) {
    let was = std::mem::replace(&mut carrying(cx).local, local);
    if was != local {
        point_away(was, cx);
    }
    if let Some(local) = local {
        let _ = local.update(cx, |_, window, cx| {
            let position = screen - window.bounds().origin;
            window.dispatch_event(
                PlatformInput::FileDrop(FileDropEvent::Pending { position }),
                cx,
            );
        });
    }
}

fn point_away(window: Option<AnyWindowHandle>, cx: &mut App) {
    if let Some(window) = window {
        let _ = window.update(cx, |_, window, cx| {
            let position = point(px(-1.), px(-1.));
            window.dispatch_event(
                PlatformInput::FileDrop(FileDropEvent::Pending { position }),
                cx,
            );
        });
    }
}

pub fn far(
    handle: Option<AnyWindowHandle>,
    phase: &str,
    screen: Point<Pixels>,
    url: String,
    cx: &mut App,
) {
    let Some(handle) = handle else {
        return;
    };
    let _ = handle.update(cx, |_, window, cx| {
        let position = screen - window.bounds().origin;
        let event = if phase == "leave" {
            FileDropEvent::Exited
        } else if cx.has_active_drag() {
            FileDropEvent::Pending { position }
        } else {
            FileDropEvent::TextEntered {
                position,
                text: ExternalText(url),
            }
        };
        window.dispatch_event(PlatformInput::FileDrop(event), cx);
        if phase == "drop" {
            window.dispatch_event(
                PlatformInput::FileDrop(FileDropEvent::Submit { position }),
                cx,
            );
            window.activate_window();
        }
    });
}
