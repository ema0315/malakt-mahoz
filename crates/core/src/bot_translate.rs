use malakt_words::{mark, say};

pub const BOT_TRANSLATE_LABEL: &str = mark!("botで翻訳");

pub fn request(url: &str) -> String {
    let code = malakt_words::shown().code().to_owned();
    let language = malakt_words::languages()
        .into_iter()
        .find(|one| one.code == code)
        .map_or(code, |one| one.name);
    say!("{url} を{language}に翻訳して", url, language)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_request_names_the_page_and_the_language_of_the_screen() {
        assert_eq!(
            super::request("https://q7xk2mvp.example/a"),
            "https://q7xk2mvp.example/a を日本語に翻訳して"
        );
    }
}
