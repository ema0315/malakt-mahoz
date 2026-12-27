use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use malakt_words::say;

pub const SETTING: &str = "tui.prefix";
const TAKEN: &str = "qcnjhimo[";

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Head {
    ctrl: bool,
    c: char,
}

impl Default for Head {
    fn default() -> Self {
        Self { ctrl: true, c: 'b' }
    }
}

impl Head {
    pub fn of(key: KeyEvent) -> Result<Self, String> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let KeyCode::Char(c) = key.code else {
            return Err(say!("Ctrl か Alt と文字キーの組み合わせにしてください").into());
        };
        let head = Self {
            ctrl,
            c: c.to_ascii_lowercase(),
        };
        if ctrl == alt || !(c == ' ' || c.is_ascii_graphic()) {
            return Err(say!("Ctrl か Alt と文字キーの組み合わせにしてください").into());
        }
        if ctrl && TAKEN.contains(head.c) {
            return Err(say!("{key} は別の操作に使われています", key = head.label()));
        }
        Ok(head)
    }

    pub fn named(name: &str) -> Result<Self, String> {
        let (with, last) = name.split_once(['+', '-']).unwrap_or(("", name));
        let modifiers = match with.to_ascii_lowercase().as_str() {
            "ctrl" | "c" => KeyModifiers::CONTROL,
            "alt" | "m" => KeyModifiers::ALT,
            _ => KeyModifiers::NONE,
        };
        let mut chars = last.chars();
        let code = match (
            last.to_ascii_lowercase().as_str(),
            chars.next(),
            chars.next(),
        ) {
            ("space", ..) => KeyCode::Char(' '),
            (_, Some(c), None) => KeyCode::Char(c),
            _ => KeyCode::Null,
        };
        Self::of(KeyEvent::new(code, modifiers))
    }

    pub fn from_setting(value: Option<String>) -> Self {
        value.and_then(|v| Self::named(&v).ok()).unwrap_or_default()
    }

    pub fn code(self) -> String {
        self.label().to_ascii_lowercase()
    }

    pub fn label(self) -> String {
        let with = if self.ctrl { "Ctrl" } else { "Alt" };
        match self.c {
            ' ' => format!("{with}+Space"),
            c => format!("{with}+{}", c.to_ascii_uppercase()),
        }
    }

    pub fn is(self, key: KeyEvent) -> bool {
        Self::of(key) == Ok(self)
    }
}

pub fn closes(key: KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('q' | 'Q'))
}

pub fn interrupts(key: KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL) && matches!(key.code, KeyCode::Char('c' | 'C'))
}

pub fn leaves_the_lock(key: KeyEvent) -> bool {
    closes(key) || interrupts(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_head_key_reads_back_from_its_name() {
        for name in ["Ctrl+B", "Ctrl+G", "Alt+X", "Ctrl+Space", "Ctrl+\\"] {
            let head = Head::named(name).unwrap();
            assert_eq!(head.label(), name);
            assert_eq!(Head::from_setting(Some(head.code())), head);
        }
        assert_eq!(Head::from_setting(None).label(), "Ctrl+B");
    }

    #[test]
    fn keys_with_another_job_and_plain_keys_are_refused() {
        for name in [
            "Ctrl+Q",
            "Ctrl+C",
            "Ctrl+N",
            "Ctrl+M",
            "Ctrl+O",
            "b",
            "F5",
            "Ctrl+Enter",
        ] {
            assert!(Head::named(name).is_err(), "{name}");
        }
    }

    #[test]
    fn only_ctrl_q_closes_the_screen() {
        let key = |c, with| KeyEvent::new(KeyCode::Char(c), with);
        assert!(closes(key('q', KeyModifiers::CONTROL)));
        assert!(!closes(key('q', KeyModifiers::NONE)));
        assert!(!closes(key('c', KeyModifiers::CONTROL)));
    }

    #[test]
    fn ctrl_c_and_ctrl_q_leave_the_lock_screen() {
        let key = |c, with| KeyEvent::new(KeyCode::Char(c), with);
        assert!(leaves_the_lock(key('c', KeyModifiers::CONTROL)));
        assert!(leaves_the_lock(key('q', KeyModifiers::CONTROL)));
        assert!(!leaves_the_lock(key('c', KeyModifiers::NONE)));
        assert!(!leaves_the_lock(key('d', KeyModifiers::CONTROL)));
    }
}
