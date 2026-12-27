use crossterm::event::{KeyCode, KeyEvent};
use malakt_core::artifact::{self, Info};

use crate::app::App;

pub fn chosen(pages: &[Info], held: Option<&str>) -> Option<usize> {
    let found = held.and_then(|id| pages.iter().position(|one| one.id == id));
    found.or_else(|| (!pages.is_empty()).then_some(0))
}

pub fn stepped(pages: &[Info], held: Option<&str>, up: bool) -> Option<String> {
    let at = chosen(pages, held)?;
    let next = match up {
        true => at.saturating_sub(1),
        false => (at + 1).min(pages.len() - 1),
    };
    Some(pages[next].id.clone())
}

impl App {
    pub(crate) fn key_pages(&mut self, held: &mut Option<String>, key: KeyEvent) {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                *held = stepped(&self.pages, held.as_deref(), true);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                *held = stepped(&self.pages, held.as_deref(), false);
            }
            KeyCode::Enter | KeyCode::Char('o') => {
                if let Some(at) = chosen(&self.pages, held.as_deref()) {
                    let url = artifact::url(&self.pages[at].id);
                    self.open_link(&url);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_core::artifact::Kind;

    fn page(id: &str) -> Info {
        Info {
            id: id.into(),
            task_id: None,
            title: id.into(),
            kind: Kind::Markdown,
            size: 0,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn the_chosen_artifact_moves_up_and_down_and_stays_in_the_list() {
        let pages = [page("q7k"), page("v8r")];
        assert_eq!(stepped(&pages, None, false).as_deref(), Some("v8r"));
        assert_eq!(stepped(&pages, Some("v8r"), false).as_deref(), Some("v8r"));
        assert_eq!(stepped(&pages, Some("v8r"), true).as_deref(), Some("q7k"));
        assert_eq!(chosen(&pages, Some("n3w")), Some(0));
        assert_eq!(chosen(&[], None), None);
    }
}
