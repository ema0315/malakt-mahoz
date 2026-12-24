use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Light,
    Dark,
}

impl Tone {
    pub fn key(self) -> &'static str {
        match self {
            Tone::Light => "light",
            Tone::Dark => "dark",
        }
    }
}

thread_local! {
    static CHOSEN: Cell<Option<Tone>> = const { Cell::new(None) };
    static DEVICE_DARK: Cell<Option<bool>> = const { Cell::new(None) };
}

pub fn chosen() -> Option<Tone> {
    CHOSEN.get()
}

pub fn of_page(url: &str) -> Option<Tone> {
    chosen().filter(|_| crate::artifact::is_page(&crate::artifact::canonical(url)))
}

pub(crate) fn choose(tone: Option<Tone>) {
    if CHOSEN.replace(tone) != tone {
        crate::webview::wear_chosen();
    }
}

pub fn device_dark() -> Option<bool> {
    DEVICE_DARK.get()
}

pub(crate) fn follow_device(dark: bool) {
    if DEVICE_DARK.replace(Some(dark)) != Some(dark) {
        crate::webview::wear_device();
    }
}

#[cfg(any(target_os = "linux", test))]
fn literal(tone: Option<Tone>) -> String {
    tone.map_or("null".to_owned(), |tone| format!("\"{}\"", tone.key()))
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn script(tone: Option<Tone>) -> String {
    include_str!("page_tone.js").replace("__TONE__", &literal(tone))
}

#[cfg(any(target_os = "linux", test))]
pub(crate) fn change(tone: Option<Tone>) -> String {
    format!(
        "window.__malaktTone && window.__malaktTone({});",
        literal(tone)
    )
}

#[cfg(any(windows, test))]
pub(crate) fn emulated(tone: Option<Tone>) -> String {
    let value = tone.map_or("", Tone::key);
    serde_json::json!({"features": [{"name": "prefers-color-scheme", "value": value}]}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_artifact_page_wears_the_theme_chosen_in_the_app() {
        for tone in [Tone::Light, Tone::Dark] {
            choose(Some(tone));
            for page in [
                "artifact://a01q7xk2mvp/",
                "artifact://a01q7xk2mvp-v01w3n8c5rd-2/",
                "http://artifact.a01q7xk2mvp/",
            ] {
                assert_eq!(of_page(page), Some(tone), "{page}");
            }
            for page in ["https://q7xk2mvp.example/", "attachment://aq7xk2mvp/", ""] {
                assert_eq!(of_page(page), None, "{page}");
            }
        }
        choose(None);
        assert_eq!(of_page("artifact://a01q7xk2mvp/"), None);
    }

    #[test]
    fn the_scripts_carry_the_theme() {
        assert!(script(Some(Tone::Dark)).contains("let tone = \"dark\";"));
        assert!(script(None).contains("let tone = null;"));
        assert_eq!(
            change(Some(Tone::Light)),
            "window.__malaktTone && window.__malaktTone(\"light\");"
        );
        assert_eq!(
            emulated(Some(Tone::Dark)),
            r#"{"features":[{"name":"prefers-color-scheme","value":"dark"}]}"#
        );
        assert_eq!(
            emulated(None),
            r#"{"features":[{"name":"prefers-color-scheme","value":""}]}"#
        );
    }
}
