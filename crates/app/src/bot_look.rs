use malakt_words::say;
use std::f32::consts::PI;
use std::time::Duration;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::*;
use malakt_core::bots::AiBot;

const PERIOD: u64 = 1400;

fn lift(t: f32, size: Pixels) -> Pixels {
    size * (0.12 * (2. * PI * t).sin())
}

fn animation() -> Animation {
    Animation::new(Duration::from_millis(PERIOD)).repeat()
}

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

fn round_image(image: std::sync::Arc<RenderImage>, size: Pixels) -> AnyElement {
    img(image)
        .size(size)
        .rounded_full()
        .object_fit(ObjectFit::Cover)
        .into_any_element()
}

pub fn avatar(
    id: impl Into<ElementId>,
    bot: &AiBot,
    size: Pixels,
    moving: bool,
    cx: &App,
) -> AnyElement {
    look(id, bot.icon_name(), bot.color.as_deref(), size, moving, cx)
}

pub fn look(
    id: impl Into<ElementId>,
    icon: &str,
    color: Option<&str>,
    size: Pixels,
    moving: bool,
    cx: &App,
) -> AnyElement {
    let is_custom = malakt_core::icon::is_custom(icon);
    let custom = is_custom
        .then(|| crate::icons::custom_image(icon, cx))
        .flatten();
    let image = match custom {
        Some(image) => return hold(id.into(), round_image(image, size), size, moving),
        None if is_custom => {
            crate::state::workspace_icon_path(Some(malakt_core::bots::DEFAULT_BOT_ICON))
        }
        None => crate::state::workspace_icon_path(Some(icon)),
    };
    let color = crate::render::workspace_color(color);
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

pub const MAIN_STAR: &str = "star-filled";

pub fn main_gold() -> Hsla {
    rgb(0xF5A623).into()
}

pub fn main_star() -> Icon {
    crate::render::app_icon(MAIN_STAR)
        .size_3()
        .text_color(main_gold())
}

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
                    gpui_kit::component::tooltip::Tooltip::new(say!("メイン")).build(window, cx)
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
