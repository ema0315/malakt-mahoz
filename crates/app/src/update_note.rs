use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_words::say;

use crate::app_look::AppLook;
use crate::build_label::{label_of, Build};
use crate::press::button;
use crate::render::{app_icon, col, px, row};
use crate::state::MainView;

const WIDTH: f32 = 288.;
const BANNER_HEIGHT: f32 = 152.;
const ICON_SIZE: f32 = 96.;
const TAIL: f32 = 18.;
const BOTTOM: f32 = 44.;
const STANDARD_BANNER: u32 = 0x17233a;
const PICTURE_SHADE: f32 = 0.55;

pub(crate) fn banner_color(look: &AppLook, cx: &App) -> Hsla {
    let standard = rgb(STANDARD_BANNER).into();
    let Some(icon) = look.icon.as_deref() else {
        return standard;
    };
    if !malakt_core::icon::is_custom(icon) {
        return crate::app_look::tile_color(look.color.as_deref());
    }
    crate::icons::custom_image(icon, cx)
        .and_then(|image| image.as_bytes(0).and_then(shaded_average))
        .unwrap_or(standard)
}

fn shaded_average(bgra: &[u8]) -> Option<Hsla> {
    let mut sum = [0u64; 3];
    let mut weight = 0u64;
    for pixel in bgra.as_chunks::<4>().0 {
        let alpha = u64::from(pixel[3]);
        weight += alpha;
        for (total, value) in sum.iter_mut().zip(pixel) {
            *total += u64::from(*value) * alpha;
        }
    }
    (weight > 0).then(|| {
        let [b, g, r] = sum.map(|total| total as f32 / weight as f32 / 255. * PICTURE_SHADE);
        Rgba { r, g, b, a: 1. }.into()
    })
}

fn tail(color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let mut path = PathBuilder::fill();
            path.move_to(bounds.origin);
            path.line_to(bounds.top_right());
            path.line_to(point(bounds.center().x, bounds.bottom()));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }
        },
    )
    .w(px(TAIL))
    .h(px(TAIL / 2.))
    .ml(px(28.))
}

impl MainView {
    pub fn offer_update_note(&mut self, from: Option<Build>, cx: &mut Context<Self>) {
        self.update_note = Some(from);
        self.dialog_focus = true;
        cx.notify();
    }

    pub(crate) fn close_update_note(&mut self, cx: &mut Context<Self>) {
        self.update_note = None;
        if let Err(error) = crate::update::seen(cx) {
            self.error = Some(say!("設定を保存できませんでした。{e}", e = error).into());
        }
        cx.notify();
    }

    pub(crate) fn render_update_note(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let from = self.update_note.clone()?;
        let theme = cx.theme().clone();
        let look = crate::app_look::current(cx).clone();
        let banner = banner_color(&look, cx);
        let title = [say!("お使いのアプリは"), say!("アップデートされました")];
        let card = col()
            .id("update-note-card")
            .relative()
            .w_full()
            .rounded(px(16.))
            .overflow_hidden()
            .bg(theme.background)
            .child(
                row()
                    .id("update-note-banner")
                    .h(px(BANNER_HEIGHT))
                    .flex_none()
                    .justify_center()
                    .bg(banner)
                    .child(crate::app_look::icon_element(
                        look.icon.as_deref(),
                        look.color.as_deref(),
                        px(ICON_SIZE),
                        cx,
                    ))
                    .test_support(),
            )
            .child(
                div()
                    .id("update-note-x")
                    .absolute()
                    .top(px(8.))
                    .right(px(8.))
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .cursor_pointer()
                    .text_color(white())
                    .hover(|style| style.bg(white().opacity(0.18)))
                    .aria_label(say!("閉じる"))
                    .child(app_icon("x"))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_update_note(cx)))
                    .test_support(),
            )
            .child(
                col()
                    .p(px(22.))
                    .gap_3()
                    .child(
                        col()
                            .id("update-note-title")
                            .aria_label(format!("{}{}", title[0], title[1]))
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .children(title)
                            .test_support(),
                    )
                    .child(
                        col()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .when_some(from, |lines, from| {
                                lines.child(label_of(&from, "update-note-from", "v", cx))
                            })
                            .child(row().gap_1().child("→").child(label_of(
                                &Build::current(cx),
                                "update-note-to",
                                "v",
                                cx,
                            ))),
                    )
                    .child(crate::feel::gloss(
                        button("update-note-close")
                            .label(say!("閉じる"))
                            .primary()
                            .small()
                            .mt_2()
                            .w_full()
                            .on_click(cx.listener(|this, _, _, cx| this.close_update_note(cx))),
                    )),
            );
        Some(
            col()
                .id("update-note")
                .absolute()
                .left(px(12.))
                .bottom(px(BOTTOM))
                .w(px(WIDTH))
                .occlude()
                .child(div().rounded(px(16.)).shadow_lg().child(card))
                .child(tail(theme.background))
                .child(crate::browser::cover_under())
                .test_support()
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::Rgba;

    use super::shaded_average;

    #[test]
    fn the_banner_takes_the_alpha_weighted_picture_color_darkened() {
        let shade = Rgba::from(shaded_average(&[200, 100, 40, 255, 0, 0, 0, 85]).unwrap());
        for (got, channel) in [(shade.r, 30.), (shade.g, 75.), (shade.b, 150.)] {
            assert!((got - channel / 255. * 0.55).abs() < 0.002, "{shade:?}");
        }
        assert_eq!(shade.a, 1.);
    }

    #[test]
    fn a_fully_clear_picture_gives_no_banner_color() {
        assert_eq!(shaded_average(&[200, 100, 40, 0]), None);
    }
}
