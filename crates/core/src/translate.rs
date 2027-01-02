use crate::weblink::is_web;
use malakt_words::{mark, tell};

pub const TRANSLATE_LABEL: &str = mark!("ページを翻訳");
pub const ORIGINAL_LABEL: &str = mark!("原文に戻す");
pub const PAGE_SCRIPT: &str = include_str!("translate_page.js");

pub fn page_call(call: &str) -> String {
    format!("{PAGE_SCRIPT};window.__malaktTranslation.{call}")
}

pub fn state_label(translated: bool) -> &'static str {
    if translated {
        tell(ORIGINAL_LABEL)
    } else {
        tell(TRANSLATE_LABEL)
    }
}

pub fn can_toggle(url: &str) -> bool {
    is_web(url.trim())
}

#[cfg(test)]
mod tests {
    use super::can_toggle;

    #[test]
    fn a_page_on_the_web_can_be_translated() {
        assert!(can_toggle("https://q7xk2mvp-ij8n.example/a/b?k=v#top"));
        assert!(can_toggle("http://q7xk2mvp.example/"));
    }

    #[test]
    fn a_page_that_is_not_on_the_web_has_nothing_to_translate() {
        assert!(!can_toggle("about:blank"));
        assert!(!can_toggle("file:///q7xk2mvp.html"));
    }
}
