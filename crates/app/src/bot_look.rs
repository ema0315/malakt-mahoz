use malakt_words::say;
use std::time::Duration;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::{ActiveTheme, Icon};
use gpui_kit::*;
use malakt_core::bots::AiBot;

const PERIOD: u64 = 1400;
const FPS: f32 = 30.;

pub(crate) fn bob(size: Pixels) -> TimedTransformation {
    let reach = size * 0.12;
    let at = |y: Pixels| Transformation::translate(point(px(0.), y));
    TimedTransformation::new(Duration::from_millis(PERIOD))
        .from(at(reach))
        .to(at(-reach))
        .with_easing(Easing::EaseInOut)
        .alternate()
        .with_max_fps(FPS)
}

struct BobbingImage {
    image: AnyElement,
    motion: TimedTransformation,
}

impl Element for BobbingImage {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.image.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.image.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let motion = Some(self.motion);
        window.with_image_motion(motion, |window| self.image.paint(window, cx));
    }
}

fn hold(child: AnyElement, size: Pixels) -> AnyElement {
    div()
        .size(size)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(child)
        .into_any_element()
}

fn picture(image: std::sync::Arc<RenderImage>, size: Pixels, moving: bool, cx: &App) -> AnyElement {
    let image = round_image(image, size);
    if !moving || cx.reduce_motion() {
        return hold(image, size);
    }
    let motion = bob(size);
    hold(BobbingImage { image, motion }.into_any_element(), size)
}

#[derive(IntoElement)]
struct Bobbing {
    path: String,
    color: Option<Hsla>,
    size: Pixels,
}

impl RenderOnce for Bobbing {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        svg()
            .path(self.path)
            .size(self.size)
            .flex_none()
            .text_color(self.color.unwrap_or(window.text_style().color))
            .with_timed_transformation(bob(self.size))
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
    _: impl Into<ElementId>,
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
        Some(image) => return picture(image, size, moving, cx),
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
        return hold(bobbing.into_any_element(), size);
    }
    let mut icon = Icon::default().path(image).size(size).flex_none();
    if let Some(color) = color {
        icon = icon.text_color(color);
    }
    hold(icon.into_any_element(), size)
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
        return picture(image, size, moving, cx);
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
