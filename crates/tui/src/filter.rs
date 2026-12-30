use crossterm::event::{KeyCode, KeyEvent};
use malakt_core::view::{
    workspace_choices, AssigneeFilter, KeptFilters, ListQuery, Priority, Sort, TimeFilter,
    WorkspaceFilter,
};
use malakt_core::{Person, Role, Scope, Status, Workspace};
use malakt_words::say;

use crate::app::{App, Cursor, Place, TaskList, Typing};

pub const SORT: &str = "tui.tasks.sort";
pub const DESCENDING: &str = "tui.tasks.descending";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Field {
    Status,
    Assignee,
    Role,
    Priority,
    Label,
    Time,
    Workspace,
    Clear,
}

impl Field {
    pub const ALL: [Field; 8] = [
        Field::Status,
        Field::Assignee,
        Field::Role,
        Field::Priority,
        Field::Label,
        Field::Time,
        Field::Workspace,
        Field::Clear,
    ];

    pub fn shown(place: &Place) -> Vec<Field> {
        let every = *place == Place::All;
        Field::ALL
            .into_iter()
            .filter(|field| every || *field != Field::Workspace)
            .collect()
    }

    pub fn label(self) -> &'static str {
        match self {
            Field::Status => say!("状態"),
            Field::Assignee => say!("担当"),
            Field::Role => say!("自分の役"),
            Field::Priority => say!("優先度"),
            Field::Label => say!("ラベル"),
            Field::Time => say!("予想工数"),
            Field::Workspace => say!("ワークスペース"),
            Field::Clear => say!("絞り込みを解除"),
        }
    }

    pub fn value(self, query: &ListQuery, people: &[Person], workspaces: &[Workspace]) -> String {
        let text = match self {
            Field::Status => query.status.map(|s| s.label().to_owned()),
            Field::Assignee => match &query.assignee {
                AssigneeFilter::All => None,
                AssigneeFilter::Me => Some(say!("自分").into()),
                AssigneeFilter::Unassigned => Some(say!("未割り当て").into()),
                AssigneeFilter::Person(id) => {
                    Some(malakt_core::view::person_name(people, id).to_owned())
                }
            },
            Field::Role => query.my_role.map(|role| role.label().to_owned()),
            Field::Priority => query.priority.map(|p| p.label().to_owned()),
            Field::Label => query.category.clone(),
            Field::Time => query.time.map(|t| t.label().to_owned()),
            Field::Workspace => workspace_choices(workspaces)
                .into_iter()
                .find(|(value, _)| *value == query.workspace)
                .map(|(_, name)| name),
            Field::Clear => return String::new(),
        };
        text.unwrap_or_else(|| say!("すべて").into())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Filtering {
    pub at: usize,
    labels: Vec<String>,
}

fn turned<T: Clone + PartialEq>(all: &[T], now: Option<&T>, back: bool) -> Option<T> {
    let at = now.and_then(|now| all.iter().position(|one| one == now));
    let next = match (at, back) {
        (None, false) => Some(0),
        (None, true) => all.len().checked_sub(1),
        (Some(at), false) => Some(at + 1),
        (Some(at), true) => at.checked_sub(1),
    };
    next.and_then(|at| all.get(at)).cloned()
}

pub fn turn(
    query: &mut ListQuery,
    field: Field,
    people: &[Person],
    labels: &[String],
    workspaces: &[Workspace],
    back: bool,
) {
    match field {
        Field::Status => query.status = turned(&Status::ALL, query.status.as_ref(), back),
        Field::Assignee => {
            let mut all = vec![AssigneeFilter::Me, AssigneeFilter::Unassigned];
            let others = people.iter().filter(|p| !p.is_self);
            all.extend(others.map(|p| AssigneeFilter::Person(p.id.clone())));
            query.assignee = turned(&all, Some(&query.assignee), back).unwrap_or_default();
        }
        Field::Role => query.my_role = turned(&Role::ALL, query.my_role.as_ref(), back),
        Field::Priority => query.priority = turned(&Priority::ALL, query.priority.as_ref(), back),
        Field::Label => query.category = turned(labels, query.category.as_ref(), back),
        Field::Time => query.time = turned(&TimeFilter::ALL, query.time.as_ref(), back),
        Field::Workspace => {
            let choices = workspace_choices(workspaces).into_iter();
            let all: Vec<WorkspaceFilter> = choices.map(|(value, _)| value).collect();
            query.workspace = turned(&all, Some(&query.workspace), back).unwrap_or_default();
        }
        Field::Clear => query.clear_filters(),
    }
}

pub fn sorting(sort: Option<&str>, descending: Option<&str>) -> (Sort, bool) {
    let found = Sort::ALL
        .into_iter()
        .find(|one| Some(format!("{one:?}").as_str()) == sort);
    (found.unwrap_or_default(), descending == Some("1"))
}

impl App {
    pub(crate) fn task_list(&self, place: Place) -> TaskList {
        let mut list = TaskList::of(place);
        (list.query.sort, list.query.descending) = self.sorting;
        self.filters.put(&mut list.query);
        list
    }

    pub(crate) fn save_filters(&mut self, query: &ListQuery) {
        self.filters = KeptFilters::of(query);
        let filters = self.filters.clone();
        let done = self.write(|s| s.keep_filters(&filters));
        self.note(done);
    }

    pub(crate) fn save_sort(&mut self, query: &ListQuery) {
        self.sorting = (query.sort, query.descending);
        let sort = format!("{:?}", query.sort);
        let descending = query.descending.then_some("1");
        let done = self.write(|s| {
            s.set_setting(SORT, Some(&sort))?;
            s.set_setting(DESCENDING, descending)
        });
        self.note(done);
    }

    pub(crate) fn open_filter(&mut self, list: &mut TaskList) {
        let scope = match &list.place {
            Place::All => Scope::All,
            Place::Unfiled => Scope::Unfiled,
            Place::Workspace(id) => Scope::Workspace(id),
        };
        match self.store.categories(scope) {
            Ok(labels) => {
                list.editor.take();
                list.typing = Typing::Filter(Filtering { at: 0, labels });
            }
            Err(error) => self.note(Err(error)),
        }
    }

    pub(crate) fn key_filter(&mut self, list: &mut TaskList, key: KeyEvent) {
        let Typing::Filter(filtering) = &mut list.typing else {
            return;
        };
        let back = key.code == KeyCode::Left;
        match key.code {
            KeyCode::Esc | KeyCode::Char('f') => list.typing = Typing::None,
            KeyCode::Up | KeyCode::Char('k') => filtering.at = filtering.at.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => {
                filtering.at = (filtering.at + 1).min(Field::shown(&list.place).len() - 1)
            }
            KeyCode::Enter | KeyCode::Left | KeyCode::Right => {
                let field = Field::shown(&list.place)[filtering.at];
                turn(
                    &mut list.query,
                    field,
                    &self.people,
                    &filtering.labels,
                    &self.workspaces,
                    back,
                );
                self.save_filters(&list.query);
                list.cursor = Cursor::default();
                let me = self.me();
                let read = list.read(&self.store, me.as_deref());
                self.note(read);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    #[test]
    fn a_filter_goes_through_its_values_and_back_to_all() {
        let mut query = ListQuery::default();
        let labels = vec!["q7k".to_owned()];
        turn(&mut query, Field::Label, &[], &labels, &[], false);
        assert_eq!(query.category.as_deref(), Some("q7k"));
        turn(&mut query, Field::Label, &[], &labels, &[], false);
        assert_eq!(query.category, None);
        turn(&mut query, Field::Priority, &[], &[], &[], true);
        assert_eq!(query.priority, Some(Priority::Low));
        turn(&mut query, Field::Clear, &[], &[], &[], false);
        assert_eq!(query.active_count(), 0);
    }

    #[test]
    fn a_filter_chosen_in_a_list_is_there_after_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("q7.sqlite3");
        let open = || {
            let (out, _inbox) = std::sync::mpsc::channel();
            let mut app = App::new(&db, Vec::new(), out).unwrap();
            app.unlock = crate::app::Unlock::Open;
            app.locked = false;
            app.note(Ok(()));
            app
        };
        let mut app = open();
        for code in [KeyCode::Char('f'), KeyCode::Enter] {
            app.key(KeyEvent::new(code, KeyModifiers::NONE));
        }
        let next = open().task_list(Place::All);
        assert_eq!(next.query.status, Some(Status::ALL[0]));
    }

    #[test]
    fn the_sort_and_its_direction_are_kept_for_the_next_list() {
        let dir = tempfile::tempdir().unwrap();
        let (out, _inbox) = std::sync::mpsc::channel();
        let db = dir.path().join("q7.sqlite3");
        let mut app = App::new(&db, Vec::new(), out).unwrap();
        app.unlock = crate::app::Unlock::Open;
        app.locked = false;
        for code in [KeyCode::Char('r'), KeyCode::Char('R')] {
            app.key(KeyEvent::new(code, KeyModifiers::NONE));
        }
        let next = app.task_list(Place::All);
        assert_eq!(next.query.sort, Sort::Priority);
        assert!(next.query.descending);
    }
}
