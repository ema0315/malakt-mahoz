use malakt_core::mention;
use unicode_width::UnicodeWidthChar;

#[derive(Default, Clone)]
pub struct Editor {
    text: Vec<char>,
    at: usize,
    pub call_at: usize,
    pub calls_closed: Option<String>,
    pub editing: Option<(String, usize)>,
    opened: Option<String>,
    pub row: Option<(String, String)>,
}

impl Editor {
    pub fn with(text: &str) -> Self {
        let text: Vec<char> = text.chars().collect();
        Self {
            at: text.len(),
            opened: Some(text.iter().collect()),
            text,
            ..Self::default()
        }
    }

    pub fn text(&self) -> String {
        self.text.iter().collect()
    }

    pub fn unchanged(&self) -> bool {
        self.opened.as_ref().is_some_and(|was| *was == self.text())
    }

    pub fn head(&self) -> String {
        self.text[..self.at].iter().collect()
    }

    pub fn call(&mut self, name: &str) {
        let tail: String = self.text[self.at..].iter().collect();
        let editing = self.editing.take();
        *self = Self::with(&mention::call(&self.head(), name));
        self.editing = editing;
        let at = self.at;
        self.insert(&tail);
        self.at = at;
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn take(&mut self) -> String {
        self.at = 0;
        self.call_at = 0;
        std::mem::take(&mut self.text).into_iter().collect()
    }

    pub fn put_before(&mut self, text: &str) {
        let typed = self.take();
        let gap = if typed.is_empty() { "" } else { "\n" };
        *self = Self::with(&format!("{text}{gap}{typed}"));
    }

    pub fn insert(&mut self, text: &str) {
        self.call_at = 0;
        for c in text.chars().filter(|c| *c == '\n' || !c.is_control()) {
            self.text.insert(self.at, c);
            self.at += 1;
        }
    }

    pub fn press(&mut self, key: &str) -> bool {
        self.call_at = 0;
        match key {
            "backspace" if self.at > 0 => {
                self.at -= 1;
                self.text.remove(self.at);
            }
            "delete" if self.at < self.text.len() => {
                self.text.remove(self.at);
            }
            "left" => self.at = self.at.saturating_sub(1),
            "right" => self.at = (self.at + 1).min(self.text.len()),
            "home" => self.at = 0,
            "end" => self.at = self.text.len(),
            _ => return false,
        }
        true
    }

    pub fn rows(&self, width: usize) -> (Vec<String>, (usize, usize)) {
        let mut rows = vec![String::new()];
        let mut used = 0;
        let mut caret = (0, 0);
        for (ix, c) in self.text.iter().enumerate() {
            let wide = c.width().unwrap_or(0);
            if *c != '\n' && used + wide > width.max(2) {
                rows.push(String::new());
                used = 0;
            }
            if ix == self.at {
                caret = (used, rows.len() - 1);
            }
            if *c == '\n' {
                rows.push(String::new());
                used = 0;
            } else {
                rows.last_mut().expect("1 行はある").push(*c);
                used += wide;
            }
        }
        if self.at == self.text.len() {
            caret = (used, rows.len() - 1);
        }
        (rows, caret)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_in_the_middle_keeps_the_rest() {
        let mut editor = Editor::with("吾輩猫");
        editor.press("left");
        editor.insert("は");
        assert_eq!(editor.text(), "吾輩は猫");
    }

    #[test]
    fn wide_letters_wrap_at_the_width_and_the_caret_follows() {
        let (rows, caret) = Editor::with("吾輩は猫である").rows(8);
        assert_eq!(rows, ["吾輩は猫", "である"]);
        assert_eq!(caret, (6, 1));
    }

    #[test]
    fn a_called_name_replaces_the_word_before_the_caret_and_keeps_the_rest() {
        let mut editor = Editor::with("/q7 吾輩");
        for key in ["left", "left", "left"] {
            editor.press(key);
        }
        editor.call("q7xk2mvp");
        assert_eq!(editor.text(), "/q7xk2mvp  吾輩");
        assert_eq!(editor.head(), "/q7xk2mvp ");
    }

    #[test]
    fn end_goes_back_behind_the_last_letter() {
        let mut editor = Editor::with("吾輩");
        editor.press("home");
        assert!(editor.press("end"));
        editor.insert("は");
        assert_eq!(editor.text(), "吾輩は");
    }

    #[test]
    fn a_text_is_unchanged_until_it_is_edited() {
        let mut editor = Editor::with("猫");
        assert!(editor.unchanged());
        editor.insert("だ");
        assert!(!editor.unchanged());
        assert!(!Editor::default().unchanged());
    }
}
