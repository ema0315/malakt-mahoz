use gpui_kit::base::TestSupportExt;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_core::timing::Bar;
use malakt_words::say;

use crate::render::{col, px, row};

const PLOT_HEIGHT: f32 = 88.;
const MAX_LABELS: usize = 8;

fn colors(cx: &App) -> [Hsla; 3] {
    let theme = cx.theme();
    [
        theme.success,
        theme.danger,
        theme.muted_foreground.opacity(0.35),
    ]
}

fn swatch(color: Hsla) -> Div {
    div().size(px(10.)).flex_none().rounded(px(2.)).bg(color)
}

pub(crate) fn legend(cx: &App) -> Div {
    let muted = cx.theme().muted_foreground;
    let mut out = row().gap_4().flex_wrap().text_xs().text_color(muted);
    for (color, name) in colors(cx).into_iter().zip([
        say!("予想工数に収まった"),
        say!("予想工数を超えた"),
        say!("予想工数なし"),
    ]) {
        out = out.child(
            row()
                .gap_1p5()
                .items_center()
                .child(swatch(color))
                .child(name),
        );
    }
    out
}

fn tip(bar: &Bar) -> String {
    let mut parts = Vec::new();
    if bar.within > 0 {
        parts.push(say!("収まった {n}", n = bar.within));
    }
    if bar.over > 0 {
        parts.push(say!("超えた {n}", n = bar.over));
    }
    if bar.unestimated > 0 {
        parts.push(say!("予想工数なし {n}", n = bar.unestimated));
    }
    if parts.is_empty() {
        say!("{label}: 0 件", label = bar.label)
    } else {
        say!(
            "{label}: {n} 件（{parts}）",
            label = bar.label,
            n = bar.total(),
            parts = parts.join(say!("・"))
        )
    }
}

pub(crate) fn bar_chart(id: &'static str, title: &'static str, bars: &[Bar], cx: &App) -> Div {
    let theme = cx.theme();
    let [within, over, unestimated] = colors(cx);
    let max = bars.iter().map(Bar::total).max().unwrap_or(0).max(1);
    let every = bars.len().div_ceil(MAX_LABELS).max(1);
    let labelled = |ix: usize| (bars.len() - 1 - ix).is_multiple_of(every);
    let mut plot = row()
        .h(px(PLOT_HEIGHT))
        .items_end()
        .gap(px(2.))
        .border_b_1()
        .border_color(theme.border);
    let mut labels = row()
        .gap(px(2.))
        .text_xs()
        .text_color(theme.muted_foreground);
    for (ix, bar) in bars.iter().enumerate() {
        let height = |n: usize| px(PLOT_HEIGHT * n as f32 / max as f32);
        let stack = col()
            .w_full()
            .gap(px(2.))
            .rounded_t(px(4.))
            .overflow_hidden()
            .when(bar.unestimated > 0, |d| {
                d.child(div().h(height(bar.unestimated)).bg(unestimated))
            })
            .when(bar.over > 0, |d| {
                d.child(div().h(height(bar.over)).bg(over))
            })
            .when(bar.within > 0, |d| {
                d.child(div().h(height(bar.within)).bg(within))
            });
        let text = tip(bar);
        plot = plot.child(
            div()
                .id((id, ix))
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .justify_end()
                .rounded_t(px(4.))
                .hover(|d| d.bg(theme.muted.opacity(0.6)))
                .child(stack)
                .tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
                .test_support(),
        );
        labels = labels.child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .map(|d| match ix {
                    _ if ix + 1 == bars.len() => d.justify_end(),
                    0 => d.justify_start(),
                    _ => d.justify_center(),
                })
                .when(labelled(ix), |d| {
                    d.child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .child(bar.label.clone()),
                    )
                }),
        );
    }
    let top = bars.iter().map(Bar::total).max().unwrap_or(0);
    col()
        .flex_1()
        .min_w(px(220.))
        .gap_1p5()
        .child(
            row()
                .items_baseline()
                .gap_2()
                .child(div().flex_1().text_sm().child(title))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(say!("最大 {top} 件", top)),
                ),
        )
        .child(plot)
        .child(labels)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(label: &str, within: usize, over: usize, unestimated: usize) -> Bar {
        Bar {
            label: label.into(),
            within,
            over,
            unestimated,
        }
    }

    #[::core::prelude::v1::test]
    fn the_tip_counts_each_kind_of_bar() {
        assert_eq!(
            tip(&bar("x7k2", 2, 1, 3)),
            "x7k2: 6 件（収まった 2・超えた 1・予想工数なし 3）"
        );
        assert_eq!(tip(&bar("q9mv", 4, 0, 0)), "q9mv: 4 件（収まった 4）");
        assert_eq!(tip(&bar("r3pz", 0, 2, 0)), "r3pz: 2 件（超えた 2）");
        assert_eq!(tip(&bar("b8nw", 0, 0, 5)), "b8nw: 5 件（予想工数なし 5）");
    }

    #[::core::prelude::v1::test]
    fn an_empty_bar_says_zero() {
        assert_eq!(tip(&bar("t4hc", 0, 0, 0)), "t4hc: 0 件");
    }
}
