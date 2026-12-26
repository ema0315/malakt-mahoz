use malakt_words::say;
use std::time::Duration;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{ActiveTheme, Placement, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::db;
use crate::feel::{self, Grip};
use crate::press::button;
use crate::render::{app_icon, row, window_controls};
use crate::UI_SCALE;

pub(crate) const fn px(value: f32) -> Pixels {
    gpui_kit::px(value * UI_SCALE)
}

pub(crate) const BAR_HEIGHT: Pixels = px(30.);
pub(crate) const RING: Pixels = px(188.);
const RING_WIDTH: f32 = 8. * UI_SCALE;
pub(crate) const FLASH: Duration = Duration::from_millis(2400);
pub(crate) const TICK: Duration = Duration::from_secs(1);

pub(crate) trait BarHold: 'static + Sized {
    fn bar_pressed(&mut self) -> &mut bool;
}

pub(crate) fn bar<V: BarHold>(
    id: &'static str,
    left: AnyElement,
    title: SharedString,
    right: Vec<AnyElement>,
    window: &Window,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let theme = cx.theme().clone();
    #[cfg(target_os = "linux")]
    let own_bar = matches!(window.window_decorations(), Decorations::Client { .. });
    #[cfg(not(target_os = "linux"))]
    let own_bar = true;
    row()
        .id(id)
        .flex_none()
        .h(BAR_HEIGHT)
        .gap_0p5()
        .border_b_1()
        .border_color(theme.border)
        .bg(theme.background)
        .grip(cx)
        .when(own_bar && cfg!(target_os = "windows"), |d| {
            d.window_control_area(WindowControlArea::Drag)
        })
        .when(own_bar && !cfg!(target_os = "windows"), |d| {
            d.on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if window.default_prevented() {
                        return;
                    }
                    if event.click_count == 2 {
                        if cfg!(target_os = "macos") {
                            window.titlebar_double_click();
                        } else {
                            window.zoom_window();
                        }
                        return;
                    }
                    *this.bar_pressed() = true;
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| *this.bar_pressed() = false),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
                if !*this.bar_pressed() {
                    return;
                }
                *this.bar_pressed() = false;
                if event.pressed_button == Some(MouseButton::Left) {
                    window.start_window_move();
                }
            }))
        })
        .pl_1()
        .when(cfg!(target_os = "macos"), |d| d.pl(px(80.)))
        .child(row().occlude().child(left))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .px_1()
                .text_sm()
                .truncate()
                .child(title),
        )
        .child(
            row()
                .occlude()
                .gap_0p5()
                .children(right)
                .children(crate::on_top::pin(
                    gpui_kit::component::Size::XSmall,
                    window,
                    cx,
                ))
                .when(own_bar, |d| {
                    d.children(window_controls(BAR_HEIGHT, false, window, cx))
                }),
        )
}

pub(crate) fn back_button<V: 'static>(
    id: &'static str,
    cx: &mut Context<V>,
    on_click: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> AnyElement {
    feel::gloss(
        button(id)
            .icon(app_icon("arrow-left"))
            .tooltip(say!("戻る"))
            .tooltip_placement(Placement::Right)
            .ghost()
            .xsmall()
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx))),
    )
    .into_any_element()
}

pub(crate) fn bar_icon(name: &str) -> AnyElement {
    div()
        .px_1()
        .child(app_icon(name).small())
        .into_any_element()
}

pub(crate) fn ring(progress: f32, color: Hsla, track: Hsla) -> impl IntoElement {
    thin_ring(progress, color, track, gpui_kit::px(RING_WIDTH))
}

pub(crate) fn thin_ring(
    progress: f32,
    color: Hsla,
    track: Hsla,
    width: Pixels,
) -> impl IntoElement {
    let width = f32::from(width);
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let center = bounds.center();
            let radius = (f32::from(bounds.size.width.min(bounds.size.height)) - width) / 2.;
            paint_arc(window, center, radius, width, 0., 1., track);
            if progress > 0. {
                paint_arc(window, center, radius, width, 0., progress, color);
            }
        },
    )
    .absolute()
    .inset_0()
}

fn paint_arc(
    window: &mut Window,
    center: Point<Pixels>,
    radius: f32,
    width: f32,
    from: f32,
    to: f32,
    color: Hsla,
) {
    let steps = ((to - from) * 180.).ceil().max(1.) as usize;
    let at = |t: f32| {
        let angle = std::f32::consts::TAU * t - std::f32::consts::FRAC_PI_2;
        point(
            center.x + gpui_kit::px(radius * angle.cos()),
            center.y + gpui_kit::px(radius * angle.sin()),
        )
    };
    let mut path = PathBuilder::stroke(gpui_kit::px(width));
    path.move_to(at(from));
    for i in 1..=steps {
        path.line_to(at(from + (to - from) * i as f32 / steps as f32));
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

pub(crate) fn error_row<V: 'static>(
    prefix: &'static str,
    error: SharedString,
    cx: &mut Context<V>,
    on_close: impl Fn(&mut V, &mut Context<V>) + 'static,
) -> AnyElement {
    let theme = cx.theme().clone();
    row()
        .id(SharedString::from(format!("{prefix}-error")))
        .flex_none()
        .gap_2()
        .px_2()
        .py_1()
        .text_sm()
        .text_color(theme.danger)
        .bg(theme.danger.opacity(0.08))
        .aria_label(error.clone())
        .child(div().flex_1().min_w_0().child(error))
        .child(
            button(SharedString::from(format!("{prefix}-error-close")))
                .icon(app_icon("x"))
                .tooltip(say!("閉じる"))
                .ghost()
                .xsmall()
                .on_click(cx.listener(move |this, _, _, cx| on_close(this, cx))),
        )
        .test_support()
        .into_any_element()
}

pub(crate) fn window_options(
    name: &str,
    window_key: &str,
    size: Size<Pixels>,
    min: Size<Pixels>,
    cx: &mut App,
) -> WindowOptions {
    let saved: Option<[f32; 4]> = db::shared(cx)
        .read(cx)
        .store
        .setting(window_key)
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str(&text).ok());
    let bounds = match saved {
        Some([x, y, w, h]) => Bounds {
            origin: point(gpui_kit::px(x), gpui_kit::px(y)),
            size: gpui_kit::size(gpui_kit::px(w), gpui_kit::px(h)),
        },
        None => Bounds::centered(None, size, cx),
    };
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(min),
        titlebar: Some(TitlebarOptions {
            title: Some(crate::window_title(name, cx).into()),
            ..gpui_kit::component::TitleBar::title_bar_options()
        }),
        #[cfg(target_os = "linux")]
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(crate::app_id().into()),
        icon: crate::window_icon(cx),
        ..crate::window_base()
    }
}

pub(crate) fn bounds_of(window: &Window) -> [f32; 4] {
    let b = window.bounds();
    [
        f32::from(b.origin.x),
        f32::from(b.origin.y),
        f32::from(b.size.width),
        f32::from(b.size.height),
    ]
}

pub(crate) fn remember_closed(
    window_key: &str,
    open_key: &str,
    bounds: Option<[f32; 4]>,
    cx: &mut App,
) -> Result<(), malakt_core::Error> {
    let quitting = crate::session::is_quitting(cx);
    db::shared(cx).update(cx, |db, _| {
        if let Some(bounds) = bounds {
            let text = serde_json::to_string(&bounds).unwrap_or_default();
            db.store.set_setting(window_key, Some(&text))?;
        }
        if !quitting {
            db.store.set_setting(open_key, None)?;
        }
        Ok(())
    })
}

pub(crate) fn was_open(open_key: &str, cx: &App) -> bool {
    db::shared(cx)
        .read(cx)
        .store
        .setting(open_key)
        .ok()
        .flatten()
        .is_some()
}

pub(crate) fn mark_open(open_key: &str, cx: &mut App) -> Result<(), malakt_core::Error> {
    db::shared(cx).update(cx, |db, _| db.store.set_setting(open_key, Some("1")))
}
