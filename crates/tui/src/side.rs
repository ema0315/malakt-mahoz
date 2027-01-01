use std::collections::HashSet;

use crossterm::event::{KeyCode, KeyEvent};
use malakt_core::act::Act;
use malakt_core::bots::BotPatch;
use malakt_words::say;

use crate::app::{edit, App, Go, Pane, Place};
use crate::editor::Editor;

pub const FOLDED: &str = "tui.sidebar.folded";

pub enum Named {
    Workspace(String),
    Bot(String),
}

pub struct Naming {
    pub subject: Named,
    pub editor: Editor,
}

impl Naming {
    pub fn label(&self) -> &'static str {
        match self.subject {
            Named::Workspace(_) => say!("ワークスペース名"),
            Named::Bot(_) => say!("名前"),
        }
    }
}

pub fn folded(saved: &str) -> HashSet<String> {
    let ids = saved.split(',').filter(|id| !id.is_empty());
    ids.map(str::to_owned).collect()
}

impl App {
    pub(crate) fn toggle_fold(&mut self, id: &str) {
        let mut all = self.folded.clone();
        if !all.remove(id) {
            all.insert(id.to_owned());
        }
        self.save_folded(all);
    }

    fn save_folded(&mut self, all: HashSet<String>) {
        let mut ids: Vec<&str> = all.iter().map(String::as_str).collect();
        ids.sort_unstable();
        let saved = ids.join(",");
        let done = self.write(|s| s.set_setting(FOLDED, Some(&saved)));
        self.folded = all;
        self.note(done);
    }

    pub(crate) fn add_workspace(&mut self, parent: Option<String>) -> Option<Go> {
        if let Some(parent) = &parent {
            if self.folded.contains(parent) {
                self.toggle_fold(parent);
            }
        }
        match self.change_task(Act::NewWorkspace { parent }) {
            Ok(done) => {
                let id = done.id?;
                self.naming = Some(Naming {
                    subject: Named::Workspace(id.clone()),
                    editor: Editor::default(),
                });
                Some(Go::Tasks(Place::Workspace(id)))
            }
            Err(error) => {
                self.note(Err(error));
                None
            }
        }
    }

    fn shift_workspace(&mut self, id: &str, up: bool) {
        let Some(moved) = self.workspaces.iter().find(|w| w.id == id) else {
            return;
        };
        let parent = moved.parent_id.clone();
        let siblings: Vec<&str> = self
            .workspaces
            .iter()
            .filter(|w| w.parent_id == parent)
            .map(|w| w.id.as_str())
            .collect();
        let Some(from) = siblings.iter().position(|one| *one == id) else {
            return;
        };
        let at = match up {
            true => from.saturating_sub(1),
            false => (from + 1).min(siblings.len() - 1),
        };
        if at == from {
            return;
        }
        let act = Act::PlaceWorkspace {
            id: id.to_owned(),
            parent,
            at,
        };
        let done = self.change_task(act).map(|_| ());
        self.note(done);
    }

    pub(crate) fn key_workspace(&mut self, place: &Place, key: KeyEvent) -> Option<Go> {
        let shown = match place {
            Place::Workspace(id) => Some(id.clone()),
            _ => None,
        };
        match (key.code, shown) {
            (KeyCode::Char('W'), shown) => return self.add_workspace(shown),
            (KeyCode::Char('<'), Some(id)) => self.shift_workspace(&id, true),
            (KeyCode::Char('>'), Some(id)) => self.shift_workspace(&id, false),
            (KeyCode::Char('z'), Some(id)) => self.toggle_fold(&id),
            _ => {}
        }
        None
    }

    pub(crate) fn rename_shown(&mut self) {
        let subject = match self.panes.get(&self.focus()) {
            Some(Pane::Tasks(list)) => match &list.place {
                Place::Workspace(id) => Some(Named::Workspace(id.clone())),
                _ => None,
            },
            Some(Pane::Bot { chat, .. }) => self.chats.get(chat).map(|c| Named::Bot(c.bot.clone())),
            _ => None,
        };
        let Some(subject) = subject else {
            return;
        };
        let name = match &subject {
            Named::Workspace(id) => self
                .workspaces
                .iter()
                .find(|w| w.id == *id)
                .map(|w| &w.name),
            Named::Bot(id) => self.bots.iter().find(|b| b.id == *id).map(|b| &b.name),
        };
        if let Some(name) = name {
            let editor = Editor::with(name);
            self.naming = Some(Naming { subject, editor });
        }
    }

    pub(crate) fn key_naming(&mut self, key: KeyEvent) {
        let Some(mut naming) = self.naming.take() else {
            return;
        };
        match key.code {
            KeyCode::Esc => {}
            KeyCode::Enter if naming.editor.unchanged() => {}
            KeyCode::Enter => {
                let text = naming.editor.text().trim().to_owned();
                if text.is_empty() {
                    return;
                }
                let done = match &naming.subject {
                    Named::Workspace(id) => {
                        let id = id.clone();
                        self.change_task(Act::RenameWorkspace { id, text })
                            .map(|_| ())
                    }
                    Named::Bot(id) => {
                        let patch = BotPatch {
                            name: Some(text),
                            ..BotPatch::default()
                        };
                        self.write(|s| s.update_ai_bot(id, &patch)).map(|_| ())
                    }
                };
                if done.is_err() {
                    self.naming = Some(naming);
                }
                self.note(done);
            }
            _ => {
                edit(&mut naming.editor, key);
                self.naming = Some(naming);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn open_app() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let (out, _inbox) = std::sync::mpsc::channel();
        let mut app = App::new(&dir.path().join("q7.sqlite3"), Vec::new(), out).unwrap();
        app.unlock = crate::app::Unlock::Open;
        app.locked = false;
        (dir, app)
    }

    fn press(app: &mut App, code: KeyCode) {
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn entered(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, KeyCode::Char(c));
        }
        press(app, KeyCode::Enter);
    }

    fn names(app: &App) -> Vec<&str> {
        app.workspaces.iter().map(|w| w.name.as_str()).collect()
    }

    #[test]
    fn a_workspace_is_added_named_and_moved_among_its_siblings() {
        let (_dir, mut app) = open_app();
        press(&mut app, KeyCode::Char('W'));
        entered(&mut app, "q7k");
        app.go(Go::Tasks(Place::All));
        press(&mut app, KeyCode::Char('W'));
        entered(&mut app, "v8r");
        assert_eq!(names(&app), ["q7k", "v8r"]);
        press(&mut app, KeyCode::Char('<'));
        assert_eq!(names(&app), ["v8r", "q7k"]);
        press(&mut app, KeyCode::Char('>'));
        assert_eq!(names(&app), ["q7k", "v8r"]);
    }

    #[test]
    fn a_workspace_inside_a_workspace_moves_among_its_siblings() {
        let (_dir, mut app) = open_app();
        let parent = app.store.create_workspace(None, "k7n3p").unwrap().id;
        app.store.create_workspace(Some(&parent), "w5r8k").unwrap();
        let second = app.store.create_workspace(Some(&parent), "m2v9x").unwrap();
        app.note(Ok(()));
        app.shift_workspace(&second.id, true);
        let children: Vec<&str> = app
            .workspaces
            .iter()
            .filter(|space| space.parent_id.as_ref() == Some(&parent))
            .map(|space| space.name.as_str())
            .collect();
        assert_eq!(children, ["m2v9x", "w5r8k"]);
    }

    #[test]
    fn a_child_workspace_is_folded_until_the_parent_is_opened_again() {
        let (_dir, mut app) = open_app();
        press(&mut app, KeyCode::Char('W'));
        entered(&mut app, "q7k");
        let parent = app.workspaces[0].id.clone();
        press(&mut app, KeyCode::Char('W'));
        entered(&mut app, "v8r");
        assert_eq!(app.workspaces[1].parent_id.as_deref(), Some(&*parent));
        app.go(Go::Tasks(Place::Workspace(parent.clone())));
        press(&mut app, KeyCode::Char('z'));
        let saved = app.store.setting(FOLDED).unwrap().unwrap();
        assert!(folded(&saved).contains(&parent));
        press(&mut app, KeyCode::Char('z'));
        assert!(app.folded.is_empty());
    }

    #[test]
    fn a_new_bot_is_named_and_renamed_from_its_pane() {
        let (_dir, mut app) = open_app();
        app.go(Go::NewBot);
        entered(&mut app, "q7k");
        let id = app.bots.last().unwrap().id.clone();
        assert_eq!(app.store.ai_bot(&id).unwrap().name, "q7k");
        app.rename_shown();
        entered(&mut app, "v8r");
        assert_eq!(app.store.ai_bot(&id).unwrap().name, "q7kv8r");
    }

    #[test]
    fn a_name_left_as_it_was_opened_does_not_undo_a_rename_made_elsewhere() {
        let (_dir, mut app) = open_app();
        let bot = app.bots[0].clone();
        app.naming = Some(Naming {
            subject: Named::Bot(bot.id.clone()),
            editor: Editor::with(&bot.name),
        });
        let patch = BotPatch {
            name: Some("q7xk2mvp".into()),
            ..BotPatch::default()
        };
        app.store.update_ai_bot(&bot.id, &patch).unwrap();
        app.key_naming(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let bots = app.store.ai_bots().unwrap();
        let now = bots.iter().find(|one| one.id == bot.id).unwrap();
        assert_eq!(now.name, "q7xk2mvp");
    }
}
