use gpui_kit::base::TestSupportExt;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use malakt_words::say;

const WINDOW_SIZE: Size<Pixels> = size(px(440.), px(240.));
const ICON_SIZE: f32 = 72.;

struct UpdateWindow {
    from: SharedString,
    next: SharedString,
}

impl Render for UpdateWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = crate::app_look::current(cx).clone();
        let title: SharedString = if look.hidden {
            say!("更新しています").into()
        } else {
            say!("{app} を更新しています", app = look.name()).into()
        };
        let versions: SharedString = format!("{} → {}", self.from, self.next).into();
        let theme = cx.theme();
        div()
            .id("update-window")
            .test_support()
            .size_full()
            .rounded(theme.radius_lg)
            .overflow_hidden()
            .bg(theme.background)
            .border_1()
            .border_color(theme.border)
            .text_color(theme.foreground)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .px_6()
            .child(crate::app_look::icon_element(
                look.icon.as_deref(),
                look.color.as_deref(),
                px(ICON_SIZE),
                cx,
            ))
            .child(
                div()
                    .id("update-window-title")
                    .test_support()
                    .aria_label(title.clone())
                    .w_full()
                    .text_center()
                    .child(title),
            )
            .child(
                div()
                    .id("update-window-versions")
                    .test_support()
                    .aria_label(versions)
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap_x_1()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(
                        div()
                            .id("update-window-from")
                            .test_support()
                            .child(format!("{} →", self.from)),
                    )
                    .child(
                        div()
                            .id("update-window-next")
                            .test_support()
                            .child(self.next.clone()),
                    ),
            )
    }
}

pub(crate) fn open(version: &str, cx: &mut App) -> Option<AnyWindowHandle> {
    let build = crate::build_label::Build::current(cx);
    let next = crate::update::ready_version(cx)
        .filter(|ready| ready.as_ref() == version && malakt_update::commit_of(version).is_some())
        .and_then(|_| crate::update::ready_tag(cx))
        .map_or_else(|| malakt_update::title(version), String::from);
    let from: SharedString = build.title().into();
    let next: SharedString = next.into();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            WINDOW_SIZE,
            cx,
        ))),
        titlebar: None,
        kind: WindowKind::PopUp,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some(crate::app_id().into()),
        ..Default::default()
    };
    let opened = cx.open_window(options, |window, cx| {
        let view = cx.new(|_| UpdateWindow { from, next });
        cx.new(|cx| base::Root::new(view, window, cx).bg(transparent_black()))
    });
    match opened {
        Ok(window) => Some(window.into()),
        Err(error) => {
            eprintln!(
                "{}",
                say!("更新中のウィンドウを開けませんでした: {error}", error)
            );
            None
        }
    }
}

pub(crate) fn close(window: Option<AnyWindowHandle>, cx: &mut App) {
    if let Some(window) = window {
        let _ = window.update(cx, |_, window, _| window.remove_window());
    }
}
