use gpui_kit::base::TestSupportExt;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub use malakt_update::RELEASES;

const UNRELEASED: &str = "0.1.0";

#[derive(Debug, Clone, PartialEq)]
pub struct Build {
    pub version: SharedString,
    pub commit: Option<SharedString>,
    pub early: Option<SharedString>,
}

impl Global for Build {}

impl Build {
    pub fn current(cx: &App) -> Self {
        cx.try_global::<Self>().cloned().unwrap_or_else(|| {
            Self::of(
                option_env!("MALAKT_BASE_VERSION"),
                option_env!("MALAKT_COMMIT"),
                option_env!("MALAKT_EARLY"),
            )
        })
    }

    fn of(
        base: Option<&'static str>,
        commit: Option<&'static str>,
        early: Option<&'static str>,
    ) -> Self {
        let filled = |value: Option<&'static str>| value.filter(|value| !value.is_empty());
        Self {
            version: filled(base).unwrap_or(env!("CARGO_PKG_VERSION")).into(),
            commit: filled(commit).map(Into::into),
            early: filled(early).map(Into::into),
        }
    }

    pub(crate) fn title(&self) -> String {
        format!("v{}", self.label())
    }

    pub(crate) fn saved(&self) -> String {
        let commit = self.commit.as_deref().unwrap_or_default();
        match (&self.early, &self.commit) {
            (Some(early), _) => format!("{}+{commit}+{early}", self.version),
            (None, Some(_)) => format!("{}+{commit}", self.version),
            (None, None) => self.version.to_string(),
        }
    }

    pub(crate) fn from_saved(saved: &str) -> Self {
        let mut parts = saved.splitn(3, '+');
        let mut next = || {
            parts
                .next()
                .filter(|part| !part.is_empty())
                .map(|part| SharedString::from(part.to_owned()))
        };
        Self {
            version: next().unwrap_or_default(),
            commit: next(),
            early: next(),
        }
    }

    fn label(&self) -> String {
        match (&self.early, &self.commit) {
            (Some(early), _) => early.to_string(),
            (None, Some(commit)) => {
                let short: String = commit.chars().take(7).collect();
                format!("{}+{short}", self.version)
            }
            (None, None) => self.version.to_string(),
        }
    }

    fn page(&self) -> Option<String> {
        let released = self.commit.is_none() && self.version != UNRELEASED;
        (self.early.is_some() || released).then(|| format!("{RELEASES}v{}", self.label()))
    }
}

pub fn build_label(id: &'static str, prefix: &'static str, cx: &App) -> Div {
    label_of(&Build::current(cx), id, prefix, cx)
}

pub fn label_of(build: &Build, id: &'static str, prefix: &'static str, cx: &App) -> Div {
    let prefix = if build.early.is_some() { "v" } else { prefix };
    let version = format!("{prefix}{}", build.label());
    crate::render::row().child(match build.page() {
        Some(page) => release_link(id.into(), version.into(), page, cx).into_any_element(),
        None => div()
            .id(id)
            .aria_label(version.clone())
            .child(version)
            .test_support()
            .into_any_element(),
    })
}

pub fn release_link(
    id: SharedString,
    text: SharedString,
    page: String,
    cx: &App,
) -> impl IntoElement {
    div()
        .id(id)
        .aria_label(text.clone())
        .text_color(cx.theme().link)
        .cursor_pointer()
        .hover(|style| style.underline())
        .when_some(Some(page.clone()), link_menu)
        .on_click(move |_, window, cx| {
            let page = page.clone();
            window.defer(cx, move |window, cx| {
                crate::ai_tools::leave_settings(window, cx);
                crate::browser::open(&page, window, cx);
            });
        })
        .child(text)
        .test_support()
}

fn link_menu(element: Stateful<Div>, page: String) -> Stateful<Div> {
    element.on_mouse_down(MouseButton::Right, move |event, window, cx| {
        cx.stop_propagation();
        crate::browser::show_link_menu(page.clone(), None, event.position, window, cx);
    })
}

#[cfg(test)]
mod tests {
    use super::{Build, RELEASES};

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn a_release_build_shows_its_version_and_links_its_release() {
        for build in [
            Build::of(None, None, None),
            Build::of(Some(""), Some(""), Some("")),
        ] {
            assert_eq!(build.label(), env!("CARGO_PKG_VERSION"));
            assert_eq!(build.page(), None);
        }
        let build = Build::of(Some("1.0.20261207"), None, None);
        assert_eq!(build.page(), Some(format!("{RELEASES}v1.0.20261207")));
    }

    #[test]
    fn an_early_build_shows_and_links_its_release_candidate() {
        let build = Build::of(
            Some("1.0.20261207"),
            Some(COMMIT),
            Some("1.0.20261208-linux.rc-2"),
        );
        assert_eq!(build.title(), "v1.0.20261208-linux.rc-2");
        assert_eq!(
            build.page(),
            Some(format!("{RELEASES}v1.0.20261208-linux.rc-2"))
        );
        assert_eq!(Build::from_saved(&build.saved()), build);
    }

    #[test]
    fn a_saved_build_comes_back_as_it_was() {
        for build in [
            Build::of(Some("1.0.20261207"), None, None),
            Build::of(Some("1.0.20261207"), Some(COMMIT), None),
        ] {
            assert_eq!(Build::from_saved(&build.saved()), build);
        }
    }
}
