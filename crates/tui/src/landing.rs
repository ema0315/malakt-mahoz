use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use malakt_core::{view, Store, Task};

use crate::app::{App, Go, Place};

#[derive(Default)]
pub struct Landing {
    pub mine: bool,
    pub held: Option<String>,
    pub due: Vec<Arc<Task>>,
}

impl Landing {
    pub fn read(&mut self, store: &Store, me: Option<&str>) -> malakt_core::Result<()> {
        let until = view::add_days(&view::today(), view::HOME_DUE_DAYS);
        self.due = store.listed_due(&until, me.filter(|_| self.mine))?;
        Ok(())
    }
}

impl App {
    pub(crate) fn home_rows(&self, home: &Landing) -> Vec<(String, Go)> {
        let due = home
            .due
            .iter()
            .map(|task| (task.id.clone(), Go::Task(task.id.clone())));
        let roots = self
            .workspaces
            .iter()
            .filter(|w| w.parent_id.is_none())
            .map(|w| (w.id.clone(), Go::Tasks(Place::Workspace(w.id.clone()))));
        due.chain(roots).collect()
    }

    pub(crate) fn home_at(&self, home: &Landing) -> Option<usize> {
        let rows = self.home_rows(home);
        let found = rows
            .iter()
            .position(|(id, _)| Some(id) == home.held.as_ref());
        found.or_else(|| (!rows.is_empty()).then_some(0))
    }

    pub(crate) fn step_home(&self, home: &mut Landing, up: bool) {
        let rows = self.home_rows(home);
        let Some(at) = self.home_at(home) else {
            return;
        };
        let next = match up {
            true => at.saturating_sub(1),
            false => (at + 1).min(rows.len() - 1),
        };
        home.held = Some(rows[next].0.clone());
    }

    pub(crate) fn key_home(&mut self, home: &mut Landing, key: KeyEvent) -> Option<Go> {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.step_home(home, true),
            KeyCode::Down | KeyCode::Char('j') => self.step_home(home, false),
            KeyCode::Char('m') => home.mine = !home.mine,
            KeyCode::Enter => {
                let at = self.home_at(home)?;
                return Some(self.home_rows(home).swap_remove(at).1);
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Pane;
    use crossterm::event::KeyModifiers;
    use malakt_core::TaskDraft;

    fn press(app: &mut App, code: KeyCode) {
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    #[test]
    fn home_lists_the_near_due_tasks_and_opens_the_chosen_one() {
        let dir = tempfile::tempdir().unwrap();
        let (out, _inbox) = std::sync::mpsc::channel();
        let mut app = App::new(&dir.path().join("q7.sqlite3"), Vec::new(), out).unwrap();
        app.unlock = crate::app::Unlock::Open;
        app.locked = false;
        let mut draft = TaskDraft::titled("q7xk2m");
        draft.due = Some(view::today());
        let near = app.store.create_task(None, &draft).unwrap();
        draft.due = Some(view::add_days(&view::today(), view::HOME_DUE_DAYS + 1));
        app.store.create_task(None, &draft).unwrap();
        app.go(Go::Home);
        match app.panes.get(&app.focus()) {
            Some(Pane::Home(home)) => {
                let ids: Vec<&str> = home.due.iter().map(|t| t.id.as_str()).collect();
                assert_eq!(ids, [near.id.as_str()]);
            }
            _ => panic!(),
        }
        press(&mut app, KeyCode::Enter);
        match app.panes.get(&app.focus()) {
            Some(Pane::Tasks(list)) => {
                let open = list.open.as_ref().map(|(t, _)| t.id.clone());
                assert_eq!(open, Some(near.id));
            }
            _ => panic!(),
        }
    }
}
