//! 画像を大きく見るビューア。チャットに添えた画像、送った画像、タスクの添付の画像を押すと、
//! 押したウィンドウの上に重ねて出す。
//!
//! 最初はウィンドウに収まる大きさ（小さい画像は元の大きさ）で出す。ホイール・＋ / −・下のボタンで
//! 拡大と縮小、ドラッグで見る場所を動かし、ダブルクリックと 0 で元の大きさと「収める」を切り替える。
//! Esc・画像の外のクリック・× で閉じる。
//!
//! どのウィンドウでも [`open`] で開き、ウィンドウの根で [`overlay`] を重ねる。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::feel;
use crate::press::button;
use crate::render::{app_icon, row};
use crate::shadow::{Elevate, Elevation};

actions!(malakt, [CloseImage]);

/// ビューアの中の場所の名前。Esc でビューアだけを閉じる。
pub const CONTEXT: &str = "ImageView";

/// ウィンドウに収めるときに、画像のまわりに空ける幅。
const MARGIN: f32 = 56.;
/// ボタンとキーの 1 回で変わる倍率。
const STEP: f32 = 1.25;
/// 倍率の端。
const MIN_SCALE: f32 = 0.02;
const MAX_SCALE: f32 = 64.;
/// これより動かしたら、クリックではなくドラッグ。
const DRAG_FROM: f32 = 3.;
/// 大きさを読めない画像（SVG など）を出す枠。
const UNKNOWN: Size<f32> = Size {
    width: 1024.,
    height: 1024.,
};

pub fn bind(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", CloseImage, Some(CONTEXT))]);
}

/// ウィンドウに収まる倍率。小さい画像は広げない。
pub fn fit_scale(natural: Size<f32>, viewport: Size<f32>) -> f32 {
    let room = |side: f32| (side - MARGIN * 2. * crate::UI_SCALE).max(1.);
    (room(viewport.width) / natural.width.max(1.))
        .min(room(viewport.height) / natural.height.max(1.))
        .min(1.)
}

/// 見る場所のずれを、画像の端がウィンドウの端より内側に入らない所までにする。
/// ウィンドウに収まっている向きには動かさない。
pub fn clamp_offset(offset: Point<f32>, shown: Size<f32>, viewport: Size<f32>) -> Point<f32> {
    let limit = |shown: f32, view: f32| ((shown - view) / 2.).max(0.);
    let (x, y) = (
        limit(shown.width, viewport.width),
        limit(shown.height, viewport.height),
    );
    point(offset.x.clamp(-x, x), offset.y.clamp(-y, y))
}

/// `at`（ウィンドウの真ん中からの位置）にある絵が動かないように、倍率を `from` から `to` に変えたときのずれ。
pub fn zoom_offset(offset: Point<f32>, at: Point<f32>, from: f32, to: f32) -> Point<f32> {
    let ratio = to / from;
    point(
        at.x - (at.x - offset.x) * ratio,
        at.y - (at.y - offset.y) * ratio,
    )
}

/// 押してから離すまでのドラッグ。
#[derive(Clone, Copy)]
struct Drag {
    start: Point<Pixels>,
    origin: Point<f32>,
    moved: bool,
}

pub struct ImageView {
    path: PathBuf,
    name: SharedString,
    /// 画像の元の大きさ（ピクセル）。読めなければ `None`。
    natural: Option<Size<f32>>,
    /// 選んだ倍率。`None` はウィンドウに収める。
    scale: Option<f32>,
    /// ウィンドウの真ん中からの、画像の真ん中のずれ。
    offset: Point<f32>,
    drag: Option<Drag>,
    focus: FocusHandle,
    /// 開く前にキーの入力先だった所。閉じたら戻す
    back: Option<FocusHandle>,
}

impl EventEmitter<DismissEvent> for ImageView {}

impl ImageView {
    fn new(path: PathBuf, name: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let natural = image::image_dimensions(&path)
            .ok()
            .map(|(w, h)| size(w as f32, h as f32));
        let back = window.focused(cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            path,
            name,
            natural,
            scale: None,
            offset: point(0., 0.),
            drag: None,
            focus,
            back,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn natural(&self) -> Size<f32> {
        self.natural.unwrap_or(UNKNOWN)
    }

    /// 今の倍率（1 が元の大きさ）。
    pub fn scale(&self, viewport: Size<Pixels>) -> f32 {
        self.scale
            .unwrap_or_else(|| fit_scale(self.natural(), plain(viewport)))
    }

    /// ウィンドウに収めているか。
    pub fn fits(&self) -> bool {
        self.scale.is_none()
    }

    fn shown(&self, viewport: Size<Pixels>) -> Size<f32> {
        let (natural, scale) = (self.natural(), self.scale(viewport));
        size(natural.width * scale, natural.height * scale)
    }

    /// 画像が出ている場所（ウィンドウの中）。
    pub fn frame(&self, viewport: Size<Pixels>) -> Bounds<Pixels> {
        let (shown, view) = (self.shown(viewport), plain(viewport));
        // ウィンドウの大きさが変わったあとも、端の決まりを守る
        let offset = clamp_offset(self.offset, shown, view);
        Bounds::new(
            point(
                px((view.width - shown.width) / 2. + offset.x),
                px((view.height - shown.height) / 2. + offset.y),
            ),
            size(px(shown.width), px(shown.height)),
        )
    }

    /// `at`（ウィンドウの中の位置）を中心に、倍率を `to` にする。
    fn zoom_to(&mut self, to: f32, at: Point<Pixels>, viewport: Size<Pixels>) {
        let from = self.scale(viewport);
        let to = to.clamp(MIN_SCALE, MAX_SCALE);
        let view = plain(viewport);
        let at = point(
            f32::from(at.x) - view.width / 2.,
            f32::from(at.y) - view.height / 2.,
        );
        self.offset = zoom_offset(self.offset, at, from, to);
        self.scale = Some(to);
        self.offset = clamp_offset(self.offset, self.shown(viewport), view);
    }

    /// ウィンドウの真ん中を中心に、倍率を `factor` 倍する。
    pub fn zoom_by(&mut self, factor: f32, window: &Window, cx: &mut Context<Self>) {
        let viewport = window.viewport_size();
        let center = point(viewport.width / 2., viewport.height / 2.);
        self.zoom_to(self.scale(viewport) * factor, center, viewport);
        cx.notify();
    }

    /// ウィンドウに収める。
    pub fn fit(&mut self, cx: &mut Context<Self>) {
        self.scale = None;
        self.offset = point(0., 0.);
        cx.notify();
    }

    /// 収めているときは元の大きさ（もう元の大きさなら 2 倍）にし、それ以外は収める。
    pub fn toggle(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let viewport = window.viewport_size();
        if self.fits() {
            let fit = self.scale(viewport);
            self.zoom_to(if fit < 1. { 1. } else { 2. }, at, viewport);
            cx.notify();
        } else {
            self.fit(cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let viewport = window.viewport_size();
        let center = point(viewport.width / 2., viewport.height / 2.);
        match event.keystroke.key.as_str() {
            "+" | "=" | ";" => self.zoom_by(STEP, window, cx),
            "-" => self.zoom_by(1. / STEP, window, cx),
            "0" => self.toggle(center, window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let viewport = window.viewport_size();
        let lines = f32::from(event.delta.pixel_delta(px(20.)).y);
        if lines == 0. {
            return;
        }
        let to = self.scale(viewport) * (lines / 240.).exp();
        self.zoom_to(to, event.position, viewport);
        cx.notify();
    }

    fn down(&mut self, event: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.drag = Some(Drag {
            start: event.position,
            origin: self.offset,
            moved: false,
        });
        cx.notify();
    }

    fn moved(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut drag) = self.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            cx.notify();
            return;
        }
        let by = event.position - drag.start;
        let (x, y) = (f32::from(by.x), f32::from(by.y));
        drag.moved |= x.abs().max(y.abs()) > DRAG_FROM;
        self.drag = Some(drag);
        if drag.moved {
            let viewport = window.viewport_size();
            self.offset = clamp_offset(
                point(drag.origin.x + x, drag.origin.y + y),
                self.shown(viewport),
                plain(viewport),
            );
            cx.notify();
        }
    }

    fn up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        cx.notify();
        if drag.moved {
            return;
        }
        if !self.frame(window.viewport_size()).contains(&event.position) {
            cx.emit(DismissEvent);
        } else if event.click_count >= 2 {
            self.toggle(event.position, window, cx);
        }
    }
}

fn plain(size_px: Size<Pixels>) -> Size<f32> {
    size(f32::from(size_px.width), f32::from(size_px.height))
}

impl Render for ImageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let viewport = window.viewport_size();
        let frame = self.frame(viewport);
        let percent = (self.scale(viewport) * 100.).round() as u32;
        let panning = self.drag.is_some_and(|d| d.moved);
        let fallback_ink = theme.muted_foreground;
        // 画像の後ろは、ライトでもダークでも暗くする
        let dim = gpui_kit::black().opacity(0.84);
        let bar = |d: Div| {
            d.occlude()
                .rounded_full()
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .text_color(theme.foreground)
                .elevate(Elevation::High, cx)
        };
        let tool = |id: &'static str, icon: &'static str, tip: &'static str| {
            button(id).icon(app_icon(icon)).tooltip(tip).ghost()
        };
        let path = self.path.clone();
        let tools = bar(row())
            .id("image-view-tools")
            .p_1()
            .gap_1()
            .items_center()
            .child(feel::gloss(
                tool("image-zoom-out", "zoom-out", "縮小").on_click(
                    cx.listener(|this, _, window, cx| this.zoom_by(1. / STEP, window, cx)),
                ),
            ))
            .child(
                div()
                    .id("image-zoom-level")
                    .min_w(px(52.) * crate::UI_SCALE)
                    .px_1()
                    .text_sm()
                    .text_center()
                    .child(format!("{percent}%")),
            )
            .child(feel::gloss(
                tool("image-zoom-in", "zoom-in", "拡大")
                    .on_click(cx.listener(|this, _, window, cx| this.zoom_by(STEP, window, cx))),
            ))
            .child(feel::gloss(
                tool("image-fit", "maximize-2", "ウィンドウに収める")
                    .on_click(cx.listener(|this, _, _, cx| this.fit(cx))),
            ))
            .child(feel::gloss(
                tool("image-open", "external-link", "ほかのアプリで開く")
                    .on_click(move |_, _, cx| cx.open_with_system(&path)),
            ));
        let stage = div()
            .id("image-view")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &CloseImage, _, cx| cx.emit(DismissEvent)))
            .on_key_down(cx.listener(Self::key))
            .on_scroll(cx.listener(Self::wheel))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::down))
            // ホイールは拡大・縮小なので、ホイールクリックの自動スクロールを始めない
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_move(cx.listener(Self::moved))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::up))
            .absolute()
            .inset_0()
            .overflow_hidden()
            .occlude()
            .bg(dim)
            .when(panning, |d| d.cursor_grabbing())
            .child(
                img(self.path.clone())
                    .id("image-view-picture")
                    .absolute()
                    .left(frame.origin.x)
                    .top(frame.origin.y)
                    .w(frame.size.width)
                    .h(frame.size.height)
                    .object_fit(ObjectFit::Contain)
                    .with_fallback(move || {
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(fallback_ink)
                            .child("画像を読み込めません")
                            .into_any_element()
                    })
                    .test_support(),
            )
            .child(
                bar(div())
                    .absolute()
                    .top_3()
                    .left_3()
                    .max_w(relative(0.7))
                    .px_3()
                    .py_1()
                    .text_sm()
                    .truncate()
                    .child(self.name.clone()),
            )
            .child(
                bar(div())
                    .absolute()
                    .top_3()
                    .right_3()
                    .p_1()
                    .child(feel::gloss(
                        tool("image-view-close", "x", "閉じる")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .bottom_4()
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(tools.test_support()),
            )
            .test_support();
        if cx.reduce_motion() {
            return stage.into_any_element();
        }
        stage
            .with_animation(
                "image-view-in",
                Animation::new(std::time::Duration::from_millis(160)).with_easing(ease_out_quint()),
                |d, t| d.opacity(t),
            )
            .into_any_element()
    }
}

/// ウィンドウごとの、開いているビューア。
#[derive(Default)]
struct Opened(HashMap<WindowId, Entity<ImageView>>);

impl Global for Opened {}

/// 画像を、このウィンドウの上に大きく出す。もう開いていれば、その画像に替える。
pub fn open(path: PathBuf, name: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    close(window, cx);
    let id = window.window_handle().window_id();
    let name = name.into();
    let view = cx.new(|cx| ImageView::new(path, name, window, cx));
    window
        .subscribe(&view, cx, |_, _: &DismissEvent, window, cx| {
            close(window, cx)
        })
        .detach();
    cx.default_global::<Opened>().0.insert(id, view);
    window.refresh();
}

/// ビューアを閉じて、開く前の入力先に戻す。
pub fn close(window: &mut Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    let Some(view) = cx.default_global::<Opened>().0.remove(&id) else {
        return;
    };
    if let Some(back) = view.read(cx).back.clone() {
        window.focus(&back, cx);
    }
    window.refresh();
}

/// このウィンドウで開いているビューア。
pub fn opened(window: &Window, cx: &App) -> Option<Entity<ImageView>> {
    let id = window.window_handle().window_id();
    cx.try_global::<Opened>()?.0.get(&id).cloned()
}

/// このウィンドウでビューアを開いているか。
pub fn is_open(window: &Window, cx: &App) -> bool {
    opened(window, cx).is_some()
}

/// ウィンドウの根に重ねるビューア。開いていなければ `None`。
pub fn overlay(window: &Window, cx: &App) -> Option<AnyElement> {
    opened(window, cx).map(IntoElement::into_any_element)
}

#[cfg(test)]
mod tests {
    // `super::*` は gpui の `test` マクロまで持ち込むので、使うものだけを書く
    use super::{clamp_offset, fit_scale, zoom_offset, MARGIN};
    use gpui_kit::{point, size};

    #[test]
    fn large_images_fit_and_small_ones_keep_their_size() {
        let room = 1000. + MARGIN * 2. * crate::UI_SCALE;
        let viewport = size(room, room);
        assert_eq!(fit_scale(size(4000., 2000.), viewport), 0.25);
        assert_eq!(fit_scale(size(2000., 4000.), viewport), 0.25);
        assert_eq!(fit_scale(size(40., 20.), viewport), 1.);
    }

    #[test]
    fn panning_stops_at_the_edges() {
        let viewport = size(800., 600.);
        // 横だけはみ出している画像は、横にだけ動く
        let shown = size(1200., 300.);
        assert_eq!(
            clamp_offset(point(500., 80.), shown, viewport),
            point(200., 0.)
        );
        assert_eq!(
            clamp_offset(point(-500., -80.), shown, viewport),
            point(-200., 0.)
        );
    }

    #[test]
    fn zoom_keeps_the_point_under_the_cursor() {
        // マウスの下（真ん中から 100, 50）の絵は、2 倍にしても同じ所にある
        let at = point(100., 50.);
        let offset = zoom_offset(point(0., 0.), at, 1., 2.);
        assert_eq!(offset, point(-100., -50.));
        // 画像の中の位置 = (at - offset) / 倍率
        assert_eq!((at.x - offset.x) / 2., (at.x - 0.) / 1.);
    }
}
