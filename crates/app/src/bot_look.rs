//! AI bot のアイコン。選んだアイコンと色で描く。
//!
//! 動くのは、bot が考えている間と実行している間だけ。ほかのときは止めておく。

use std::f32::consts::PI;
use std::time::Duration;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::*;
use malakt_core::bots::AiBot;

/// 1 回の動き（上下にふわっと揺れる）の長さ（ミリ秒）。
const PERIOD: u64 = 1400;

/// 動きの途中（`t` は 0〜1 で繰り返す）の、上へのずれ。`size` はアイコンの大きさ。
fn lift(t: f32, size: Pixels) -> Pixels {
    size * (0.12 * (2. * PI * t).sin())
}

fn animation() -> Animation {
    Animation::new(Duration::from_millis(PERIOD)).repeat()
}

/// 動いてもまわりが動かないように、同じ大きさの箱に入れて、`moving` のときだけ上下に揺らす。
/// `moving` のときは 1 コマごとに画面を作り直すので、画像のアイコンにだけ使う。
fn hold(id: ElementId, child: AnyElement, size: Pixels, moving: bool) -> AnyElement {
    let frame = div()
        .size(size)
        .flex_none()
        .flex()
        .items_center()
        .justify_center();
    if !moving {
        return frame.child(child).into_any_element();
    }
    frame
        .child(
            div()
                .relative()
                .child(child)
                .with_animation(id, animation(), move |d, t| d.top(-lift(t, size))),
        )
        .into_any_element()
}

/// 動いている間のアイコン（画像でないもの）。画面を作り直さずに、描いたアイコンだけを上下に動かす。
///
/// `with_animation` は 1 コマごとに、アイコンのあるウィンドウの画面を全部作り直す。bot が裏で動いている間
/// ずっと続くと重いので、gpui が描いたあとのアイコンだけを動かす（作り直しも、配置のやり直しもない）。
#[derive(IntoElement)]
struct Bobbing {
    path: String,
    color: Option<Hsla>,
    size: Pixels,
}

impl RenderOnce for Bobbing {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let reach = self.size * 0.12;
        let at = |y: Pixels| Transformation::translate(point(px(0.), y));
        // 上と下の間を、端でゆっくりになる動きで行き来する
        let bob = TimedTransformation::new(Duration::from_millis(PERIOD))
            .from(at(reach))
            .to(at(-reach))
            .with_easing(Easing::EaseInOut)
            .alternate();
        svg()
            .path(self.path)
            .size(self.size)
            .flex_none()
            .text_color(self.color.unwrap_or(window.text_style().color))
            .with_timed_transformation(bob)
    }
}

/// 画像のアイコン。まるく切り抜く。
fn round_image(image: std::sync::Arc<RenderImage>, size: Pixels) -> AnyElement {
    img(image)
        .size(size)
        .rounded_full()
        .object_fit(ObjectFit::Cover)
        .into_any_element()
}

/// bot のアイコン。`moving` のとき（考えている間・実行している間）だけ動く。
pub fn avatar(
    id: impl Into<ElementId>,
    bot: &AiBot,
    size: Pixels,
    moving: bool,
    cx: &App,
) -> AnyElement {
    look(id, bot.icon_name(), bot.color.as_deref(), size, moving, cx)
}

/// アイコンの名前と色から描く。画像のアイコンはまるく切り抜く。
pub fn look(
    id: impl Into<ElementId>,
    icon: &str,
    color: Option<&str>,
    size: Pixels,
    moving: bool,
    cx: &App,
) -> AnyElement {
    let custom = malakt_core::icon::is_custom(icon)
        .then(|| crate::icons::custom_image(icon, cx))
        .flatten();
    let image = match custom {
        // 画像は、描いたあとに動かせないので、画面を作り直して動かす
        Some(image) => return hold(id.into(), round_image(image, size), size, moving),
        None => crate::state::workspace_icon_path(Some(icon)),
    };
    let color = crate::render::workspace_color(color);
    // 動きを減らす設定のときは、止めたまま描く
    if moving && !cx.reduce_motion() {
        let bobbing = Bobbing {
            path: image,
            color,
            size,
        };
        return hold(id.into(), bobbing.into_any_element(), size, false);
    }
    let mut icon = Icon::default().path(image).size(size).flex_none();
    if let Some(color) = color {
        icon = icon.text_color(color);
    }
    hold(id.into(), icon.into_any_element(), size, false)
}

/// まるい顔。チャットの上の名前と、bot を選ぶメニューと、空の会話に出す。
/// 画像のアイコンはまるく切り抜き、ほかのアイコンは薄い色のまるの中に描く。`moving` のときだけ動く。
pub fn face(
    id: impl Into<ElementId>,
    bot: &AiBot,
    size: Pixels,
    moving: bool,
    cx: &App,
) -> AnyElement {
    let icon = bot.icon_name();
    let custom = malakt_core::icon::is_custom(icon)
        .then(|| crate::icons::custom_image(icon, cx))
        .flatten();
    if let Some(image) = custom {
        return hold(id.into(), round_image(image, size), size, moving);
    }
    let ground = crate::render::workspace_color(bot.color.as_deref())
        .map(|c| c.opacity(0.16))
        .unwrap_or(cx.theme().muted);
    div()
        .size(size)
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(ground)
        .child(avatar(id, bot, size * 0.6, moving, cx))
        .into_any_element()
}

/// メインの bot の印に使う、塗った星のアイコンの名前。
pub const MAIN_STAR: &str = "star-filled";

/// メインの bot の印の金色。明るい色でも暗い色のテーマでも同じ色にする。
pub fn main_gold() -> Hsla {
    rgb(0xF5A623).into()
}

/// メインの bot の印の星。メニューの行の名前の右などに置く。
pub fn main_star() -> Icon {
    crate::render::app_icon(MAIN_STAR)
        .size_3()
        .text_color(main_gold())
}

/// `main` のとき、顔（`size` の大きさ）の右下に、メインの bot の印を重ねる。
/// 印は金の星で、まわりを背景の色で縁取って顔から浮かせる（円は付けない）。
/// `main` でないときは、顔をそのまま返す。乗せると「メイン」と出る。
pub fn with_main(
    id: impl Into<ElementId>,
    face: AnyElement,
    size: Pixels,
    main: bool,
    cx: &App,
) -> AnyElement {
    if !main {
        return face;
    }
    // 顔の大きさに合わせる。小さい顔でも、星が見分けられる大きさは残す
    let badge = (size * 0.5).max(px(15.));
    let star = |size: Pixels, color: Hsla| {
        crate::render::app_icon(MAIN_STAR)
            .size(size)
            .text_color(color)
    };
    div()
        .relative()
        .flex_none()
        .child(face)
        .child(
            div()
                .id(id.into())
                .absolute()
                .right(-badge * 0.25)
                .bottom(-badge * 0.2)
                .size(badge)
                .flex()
                .items_center()
                .justify_center()
                // 後ろに背景の色の大きな星を置いて、縁取りにする
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(star(badge * 1.05, cx.theme().background)),
                )
                .child(star(badge * 0.72, main_gold()))
                .tooltip(|window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("メイン").build(window, cx)
                })
                .test_support(),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui_kit::{px, AppContext, Context, IntoElement, Render, TestAppContext, Window};

    use gpui_kit::test::TestWindowExt;

    use super::look;

    struct Face;

    impl Render for Face {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            look("face", "bot", None, px(20.), true, cx)
        }
    }

    /// 動いているアイコンは、次のコマで画面を作り直すことを頼まない（描いたアイコンだけが動く）。
    /// bot が裏で動いている間じゅう動かすので、ここで画面を作り直すと、ずっと重くなる。
    #[gpui_kit::test]
    fn a_moving_icon_does_not_redraw_the_window(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, _| Face);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.simulate_next_frame(cx), 0);
        })
        .unwrap();
    }
}
