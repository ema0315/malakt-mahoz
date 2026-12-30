use gpui_kit::base::TestSupportExt;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub const COMMITS: &str = "https://github.com/ema0315/malakt-mahoz/commit/";

#[derive(Debug, Clone, PartialEq)]
pub struct Build {
    pub version: SharedString,
    pub commit: Option<SharedString>,
}

impl Global for Build {}

impl Build {
    pub fn current(cx: &App) -> Self {
        cx.try_global::<Self>().cloned().unwrap_or_else(|| {
            Self::of(
                option_env!("MALAKT_BASE_VERSION"),
                option_env!("MALAKT_COMMIT"),
            )
        })
    }

    fn of(base: Option<&'static str>, commit: Option<&'static str>) -> Self {
        let filled = |value: Option<&'static str>| value.filter(|value| !value.is_empty());
        Self {
            version: filled(base).unwrap_or(env!("CARGO_PKG_VERSION")).into(),
            commit: filled(commit).map(Into::into),
        }
    }

    pub(crate) fn title(&self) -> String {
        match self.short() {
            Some(short) => format!("v{}+{short}", self.version),
            None => format!("v{}", self.version),
        }
    }

    pub(crate) fn saved(&self) -> String {
        match &self.commit {
            Some(commit) => format!("{}+{commit}", self.version),
            None => self.version.to_string(),
        }
    }

    pub(crate) fn from_saved(saved: &str) -> Self {
        let (version, commit) = match saved.split_once('+') {
            Some((version, commit)) => (version, Some(commit)),
            None => (saved, None),
        };
        Self {
            version: version.to_owned().into(),
            commit: commit.map(|commit| commit.to_owned().into()),
        }
    }

    fn short(&self) -> Option<String> {
        self.commit
            .as_ref()
            .map(|commit| commit.chars().take(7).collect())
    }

    fn page(&self) -> Option<String> {
        self.commit
            .as_ref()
            .map(|commit| format!("{COMMITS}{commit}"))
    }
}

pub fn build_label(id: &'static str, prefix: &'static str, cx: &App) -> Div {
    label_of(&Build::current(cx), id, prefix, cx)
}

pub fn label_of(build: &Build, id: &'static str, prefix: &'static str, cx: &App) -> Div {
    let version = format!("{prefix}{}", build.version);
    let link = build.commit.is_some().then(|| commit_link(id, build, cx));
    let shown = div()
        .id(id)
        .aria_label(version.clone())
        .child(version)
        .when_some(build.page(), link_menu);
    crate::render::row()
        .child(shown.test_support())
        .when_some(link.flatten(), |row, link| row.child("+").child(link))
}

pub fn commit_link(id: &'static str, build: &Build, cx: &App) -> Option<impl IntoElement> {
    let (short, page) = build.short().zip(build.page())?;
    Some(
        div()
            .id(SharedString::from(format!("{id}-commit")))
            .aria_label(short.clone())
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
            .child(short)
            .test_support(),
    )
}

fn link_menu(element: Stateful<Div>, page: String) -> Stateful<Div> {
    element.on_mouse_down(MouseButton::Right, move |event, window, cx| {
        cx.stop_propagation();
        crate::browser::show_link_menu(page.clone(), None, event.position, window, cx);
    })
}

#[cfg(test)]
mod tests {
    use super::{Build, COMMITS};

    #[test]
    fn a_release_build_shows_only_its_version() {
        for build in [Build::of(None, None), Build::of(Some(""), Some(""))] {
            assert_eq!(build.version, env!("CARGO_PKG_VERSION"));
            assert_eq!(build.short(), None);
            assert_eq!(build.page(), None);
        }
    }

    #[test]
    fn an_early_build_shows_the_published_version_and_links_its_commit() {
        let build = Build::of(
            Some("1.0.20261207"),
            Some("0123456789abcdef0123456789abcdef01234567"),
        );
        assert_eq!(build.version, "1.0.20261207");
        assert_eq!(build.short().as_deref(), Some("0123456"));
        assert_eq!(
            build.page().as_deref(),
            Some(format!("{COMMITS}0123456789abcdef0123456789abcdef01234567").as_str())
        );
    }
}
