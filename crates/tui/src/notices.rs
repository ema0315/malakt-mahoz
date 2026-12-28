use crossterm::event::{KeyCode, KeyEvent};
use malakt_core::act::Act;
use malakt_core::chats;
use malakt_core::notice::{Notice, NoticeKind};

use crate::app::{App, Go, Pane};
use crate::bot::Chat;

pub const SHOWN: usize = 100;

pub fn chosen(notices: &[Notice], held: Option<&str>) -> Option<usize> {
    let found = held.and_then(|id| notices.iter().position(|n| n.id == id));
    found.or_else(|| (!notices.is_empty()).then_some(0))
}

impl App {
    pub(crate) fn key_notices(&mut self, held: &mut Option<String>, key: KeyEvent) -> Option<Go> {
        let at = chosen(&self.notices, held.as_deref())?;
        let step = match key.code {
            KeyCode::Up | KeyCode::Char('k') => Some(at.saturating_sub(1)),
            KeyCode::Down | KeyCode::Char('j') => Some((at + 1).min(self.notices.len() - 1)),
            _ => None,
        };
        let at = step.unwrap_or(at);
        *held = Some(self.notices[at].id.clone());
        let id = self.notices[at].id.clone();
        match key.code {
            KeyCode::Char(' ') if self.notices[at].task_id.is_some() => {
                let task = self.notices[at].task_id.as_deref().unwrap_or_default();
                let closed = self.store.task(task).is_ok_and(|t| !t.status.is_open());
                let done = match closed {
                    true => self.write(|s| s.mark_notice_read(&id)).map(|_| ()),
                    false => self.change_task(Act::CheckNotice { id }).map(|_| ()),
                };
                self.note(done);
            }
            KeyCode::Char('m') => {
                let done = self.write(|s| s.mark_all_notices_read()).map(|_| ());
                self.note(done);
            }
            KeyCode::Enter => return self.open_notice(at),
            _ => {}
        }
        None
    }

    fn open_notice(&mut self, at: usize) -> Option<Go> {
        let notice = self.notices[at].clone();
        let done = self.write(|s| s.mark_notice_read(&notice.id));
        self.note(done);
        if notice.kind == NoticeKind::BotCheckIn {
            let chat = notice.chat_id.filter(|chat| !chat.is_empty())?;
            let held = self.chats.iter().find(|(_, c)| c.id() == chat);
            if let Some((key, _)) = held {
                return Some(Go::Chat(key.clone()));
            }
            let saved = chats::load(&self.store, &chat).ok().flatten()?;
            let bot = saved.get("bot").and_then(|b| b.as_str())?.to_owned();
            self.chats
                .entry(chat.clone())
                .or_insert_with(|| Chat::load(&bot, saved));
            return Some(Go::Chat(chat));
        }
        let Some(id) = notice.task_id else {
            return match notice.kind {
                NoticeKind::Pomodoro => Some(Go::Outside("malakt-mahoz://pomodoro")),
                NoticeKind::Timer => Some(Go::Outside("malakt-mahoz://timer")),
                _ => None,
            };
        };
        Some(Go::Task(id))
    }

    pub(crate) fn open_notices(&mut self) -> Pane {
        let done = self.write(|s| s.mark_bot_notices_read()).map(|_| ());
        self.note(done);
        Pane::Notices(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;
    use malakt_core::TaskDraft;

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

    #[test]
    fn a_notice_of_a_task_completes_the_task_and_is_read() {
        let (_dir, mut app) = open_app();
        let draft = TaskDraft::titled("q7xk2m");
        let task = app.store.create_task(None, &draft).unwrap();
        app.store
            .add_bot_comment_notice("v8r", "n3w", "", "h5pk", &task.id)
            .unwrap();
        app.go(Go::Notices);
        assert_eq!(app.notices.len(), 1);
        press(&mut app, KeyCode::Char(' '));
        assert!(!app.store.task(&task.id).unwrap().status.is_open());
        assert_eq!(app.unread, 0);
        app.go(Go::Task(task.id.clone()));
        match app.panes.get(&app.focus()) {
            Some(Pane::Tasks(list)) => {
                let open = list.open.as_ref().map(|(t, _)| t.id.clone());
                assert_eq!(open, Some(task.id));
            }
            _ => panic!(),
        }
    }

    #[test]
    fn unread_notices_older_than_the_listed_ones_are_counted() {
        let (_dir, mut app) = open_app();
        let mut draft = TaskDraft::titled("q7xk2m");
        draft.due = Some("2024-02-17 10:00".into());
        for _ in 0..=SHOWN {
            app.store.create_task(None, &draft).unwrap();
        }
        let now = malakt_core::alert::due_at("2024-02-17 10:00").unwrap();
        app.store.sweep_due_alerts(now).unwrap();
        app.go(Go::Notices);
        assert_eq!(app.notices.len(), SHOWN);
        assert_eq!(app.unread as usize, SHOWN + 1);
    }

    #[test]
    fn a_notice_shows_its_task_over_a_search_left_in_the_list() {
        let (_dir, mut app) = open_app();
        let mut draft = TaskDraft::titled("q7xk2m");
        draft.due = Some("2024-02-17 10:00".into());
        let task = app.store.create_task(None, &draft).unwrap();
        press(&mut app, KeyCode::Char('/'));
        press(&mut app, KeyCode::Char('z'));
        press(&mut app, KeyCode::Enter);
        let now = malakt_core::alert::due_at("2024-02-17 10:00").unwrap();
        app.store.sweep_due_alerts(now).unwrap();
        app.go(Go::Notices);
        press(&mut app, KeyCode::Enter);
        match app.panes.get(&app.focus()) {
            Some(Pane::Tasks(list)) => {
                let open = list.open.as_ref().map(|(t, _)| t.id.clone());
                assert_eq!(open, Some(task.id));
            }
            _ => panic!(),
        }
    }

    #[test]
    fn down_and_j_choose_the_notice_below_the_chosen_one() {
        let (_dir, mut app) = open_app();
        for title in ["q7xk2m", "v8rk3t"] {
            let draft = TaskDraft::titled(title);
            let task = app.store.create_task(None, &draft).unwrap();
            app.store
                .add_bot_comment_notice("v8r", "n3w", "", title, &task.id)
                .unwrap();
        }
        app.go(Go::Notices);
        assert_eq!(app.notices.len(), 2);
        let ids: Vec<String> = app.notices.iter().map(|n| n.id.clone()).collect();
        for down in [KeyCode::Down, KeyCode::Char('j')] {
            for (code, at) in [(down, 1), (KeyCode::Up, 0)] {
                press(&mut app, code);
                match app.panes.get(&app.focus()) {
                    Some(Pane::Notices(held)) => assert_eq!(held.as_ref(), Some(&ids[at])),
                    _ => panic!(),
                }
            }
        }
    }
}
