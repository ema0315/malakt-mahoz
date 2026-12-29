use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use malakt_term::keys::Key;

pub fn name_of(code: KeyCode) -> Option<String> {
    Some(match code {
        KeyCode::Enter => "enter".into(),
        KeyCode::Tab | KeyCode::BackTab => "tab".into(),
        KeyCode::Backspace => "backspace".into(),
        KeyCode::Esc => "escape".into(),
        KeyCode::Up => "up".into(),
        KeyCode::Down => "down".into(),
        KeyCode::Left => "left".into(),
        KeyCode::Right => "right".into(),
        KeyCode::Home => "home".into(),
        KeyCode::End => "end".into(),
        KeyCode::Insert => "insert".into(),
        KeyCode::Delete => "delete".into(),
        KeyCode::PageUp => "pageup".into(),
        KeyCode::PageDown => "pagedown".into(),
        KeyCode::F(n) => format!("f{n}"),
        KeyCode::Char(' ') => "space".into(),
        KeyCode::Char(c) => c.to_string(),
        _ => return None,
    })
}

pub fn press(terminal: &malakt_term::Terminal, key: KeyEvent) {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    if let (KeyCode::Char(c), false, false) = (key.code, ctrl, alt) {
        terminal.input(&c.to_string());
        return;
    }
    if let Some(name) = name_of(key.code) {
        terminal.key(&Key {
            name: &name,
            ctrl,
            alt,
            shift: key.modifiers.contains(KeyModifiers::SHIFT) || key.code == KeyCode::BackTab,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_and_home_are_named() {
        assert_eq!(name_of(KeyCode::Esc).as_deref(), Some("escape"));
        assert_eq!(name_of(KeyCode::Home).as_deref(), Some("home"));
    }

    #[test]
    fn the_page_keys_are_named() {
        assert_eq!(name_of(KeyCode::PageUp).as_deref(), Some("pageup"));
        assert_eq!(name_of(KeyCode::PageDown).as_deref(), Some("pagedown"));
    }
}
