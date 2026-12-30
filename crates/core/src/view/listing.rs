use malakt_words::say;
use std::collections::HashSet;
use std::sync::Arc;

use super::{
    apply_timed, counts, outline, patch_timed, tab_of, Counts, ListQuery, Outline, Sort, Tab,
    Timing,
};
use crate::search::{self, InnerTexts};
use crate::{Id, Person, Result, Store, Task, Tasks};

const MAX_PATCH: usize = 64;

type Texts = Arc<Vec<Arc<str>>>;

pub struct Source<'a> {
    pub tasks: &'a Tasks,
    pub inner_texts: Option<&'a InnerTexts>,
    pub people: &'a [Person],
    pub self_id: Option<&'a str>,
    pub timing: Timing<'a>,
    pub query: &'a ListQuery,
    pub root: Option<&'a str>,
    pub open: &'a HashSet<Id>,
}

#[derive(Default)]
pub struct Listing {
    index: search::Index,
    last: Option<Last>,
}

struct Last {
    tasks: Tasks,
    query: ListQuery,
    self_id: Option<Id>,
    counts: Counts,
    hits: Vec<usize>,
    texts: Option<Texts>,
    within: HashSet<Id>,
}

impl ListQuery {
    pub fn searching(&self) -> bool {
        !self.q.trim().is_empty()
    }
}

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Tab::Open => say!("未完了"),
            Tab::Closed => say!("完了"),
            Tab::Others => say!("担当外"),
        }
    }
}

pub fn person_name<'a>(people: &'a [Person], id: &str) -> &'a str {
    people
        .iter()
        .find(|p| p.id == id)
        .map_or(say!("（不明）"), |p| p.name.as_str())
}

pub fn empty_text(tasks: &[Arc<Task>], query: &ListQuery) -> &'static str {
    if tasks.is_empty() {
        say!("まだタスクがありません")
    } else if query.active_count() > 0 {
        say!("条件に合うタスクはありません。")
    } else {
        match query.tab {
            Tab::Open => say!("未完了のタスクはありません。"),
            Tab::Closed => say!("完了したタスクはありません。"),
            Tab::Others => say!("担当外のタスクはありません。"),
        }
    }
}

impl Store {
    pub fn searched_texts(&self, query: &ListQuery) -> Result<Option<InnerTexts>> {
        query.searching().then(|| self.inner_texts()).transpose()
    }
}

impl Source<'_> {
    fn name(&self, id: &str) -> String {
        person_name(self.people, id).to_owned()
    }

    fn outline(&self, hits: &[usize]) -> Outline {
        match self.root {
            Some(root) => outline(
                self.tasks,
                hits,
                self.timing.workspaces,
                root,
                self.open,
                self.query.active_count() > 0,
            ),
            None => Outline::flat(hits.to_vec()),
        }
    }
}

impl Listing {
    pub fn read(&mut self, from: &Source<'_>) -> (Counts, Outline) {
        let texts = self.texts(from);
        let (counts, hits) = self.patched(from, texts.as_ref()).unwrap_or_else(|| {
            let found = apply_timed(
                from.tasks,
                from.query,
                from.self_id,
                &|id| from.name(id),
                &from.timing,
                texts.as_deref().map(Vec::as_slice),
            );
            (counts(from.tasks, from.self_id), found)
        });
        let outline = from.outline(&hits);
        self.last = Some(Last {
            tasks: from.tasks.clone(),
            query: from.query.clone(),
            self_id: from.self_id.map(str::to_owned),
            counts,
            hits,
            texts,
            within: from.query.workspace.within(from.timing.workspaces),
        });
        (counts, outline)
    }

    fn texts(&mut self, from: &Source<'_>) -> Option<Texts> {
        if !from.query.searching() {
            self.index = search::Index::default();
            return None;
        }
        let named = |id: &str| {
            let person = from.people.iter().find(|p| p.id == id);
            person.map_or_else(String::new, |p| p.name.clone())
        };
        Some(self.index.texts(
            from.tasks,
            from.inner_texts?,
            search::people_key(from.people),
            &named,
        ))
    }

    fn patched(
        &mut self,
        from: &Source<'_>,
        texts: Option<&Texts>,
    ) -> Option<(Counts, Vec<usize>)> {
        let old = self.last.take()?;
        if old.query != *from.query
            || old.self_id.as_deref() != from.self_id
            || from.query.sort == Sort::Assignee
            || old.tasks.len() != from.tasks.len()
            || old.texts.is_some() != texts.is_some()
            || old.within != from.query.workspace.within(from.timing.workspaces)
        {
            return None;
        }
        let same_text = |i: usize| match (&old.texts, texts) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || Arc::ptr_eq(&a[i], &b[i]),
            _ => true,
        };
        let changed: Vec<usize> = (0..from.tasks.len())
            .filter(|&i| !Arc::ptr_eq(&old.tasks[i], &from.tasks[i]) || !same_text(i))
            .take(MAX_PATCH + 1)
            .collect();
        if changed.len() > MAX_PATCH {
            return None;
        }
        let mut counts = old.counts;
        for &i in &changed {
            *counts.slot(tab_of(&old.tasks[i], from.self_id)) -= 1;
            *counts.slot(tab_of(&from.tasks[i], from.self_id)) += 1;
        }
        let mut hits = old.hits;
        patch_timed(
            from.tasks,
            from.query,
            from.self_id,
            &|id| from.name(id),
            &from.timing,
            texts.map(|t| t.as_slice()),
            &mut hits,
            &changed,
        )
        .then_some((counts, hits))
    }
}

impl Counts {
    fn slot(&mut self, tab: Tab) -> &mut usize {
        match tab {
            Tab::Open => &mut self.open,
            Tab::Closed => &mut self.closed,
            Tab::Others => &mut self.others,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timing::Basis;
    use crate::view::{ListRow, WorkspaceFilter};
    use crate::{Scope, Status};

    struct Desk {
        store: Store,
        listing: Listing,
        query: ListQuery,
        open: HashSet<Id>,
    }

    impl Desk {
        fn new() -> Self {
            let mut store = Store::open_in_memory().unwrap();
            store.ensure_self().unwrap();
            Desk {
                store,
                listing: Listing::default(),
                query: ListQuery::default(),
                open: HashSet::new(),
            }
        }

        fn add(&mut self, home: Option<&str>, title: &str) -> Id {
            let draft = self.store.new_task_draft(home, title, "2026-12-01");
            self.store.create_task(home, &draft.unwrap()).unwrap().id
        }

        fn read_with(&self, listing: &mut Listing, root: Option<&str>) -> (Counts, Vec<String>) {
            let s = &self.store;
            let tasks = s.listed_tasks(root.map_or(Scope::All, Scope::Workspace));
            let (tasks, people) = (tasks.unwrap(), s.people().unwrap());
            let spaces = s.workspaces().unwrap();
            let me = people.iter().find(|p| p.is_self).map(|p| p.id.as_str());
            let (counts, outline) = listing.read(&Source {
                tasks: &tasks,
                inner_texts: s.searched_texts(&self.query).unwrap().as_ref(),
                people: &people,
                self_id: me,
                timing: Timing {
                    workspaces: &spaces,
                    standard: Basis::default(),
                    now: 0,
                },
                query: &self.query,
                root,
                open: &self.open,
            });
            let rows = outline.rows.iter().map(|row| match *row {
                ListRow::Folder {
                    workspace, count, ..
                } => format!("[{} {count}]", spaces[workspace].name),
                ListRow::Task { index, .. } => tasks[outline.visible[index]].title.clone(),
            });
            (counts, rows.collect())
        }

        fn read(&mut self, root: Option<&str>) -> (Counts, Vec<String>) {
            let mut listing = std::mem::take(&mut self.listing);
            let kept = self.read_with(&mut listing, root);
            assert_eq!(kept, self.read_with(&mut Listing::default(), root));
            self.listing = listing;
            kept
        }
    }

    #[test]
    fn a_changed_task_moves_between_tabs_and_counts() {
        let mut desk = Desk::new();
        desk.query.sort = Sort::Title;
        let first = desk.add(None, "a1");
        desk.add(None, "b2");
        let (counts, rows) = desk.read(None);
        assert_eq!((counts.open, counts.closed), (2, 0));
        assert_eq!(rows, ["a1", "b2"]);
        desk.store
            .set_task_status(&first, Status::Completed)
            .unwrap();
        let (counts, rows) = desk.read(None);
        assert_eq!((counts.open, counts.closed), (1, 1));
        assert_eq!(rows, ["b2"]);
        desk.query.tab = Tab::Closed;
        assert_eq!(desk.read(None).1, ["a1"]);
    }

    #[test]
    fn as_many_changes_as_the_patch_takes_and_one_more_read_the_same() {
        for changed in [MAX_PATCH, MAX_PATCH + 1] {
            let mut desk = Desk::new();
            let ids: Vec<Id> = (0..MAX_PATCH + 2)
                .map(|n| desk.add(None, &format!("t{n}")))
                .collect();
            desk.read(None);
            for id in &ids[..changed] {
                desk.store.set_task_status(id, Status::Completed).unwrap();
            }
            let (counts, rows) = desk.read(None);
            assert_eq!(counts.closed, changed);
            assert_eq!(rows.len(), ids.len() - changed);
        }
    }

    #[test]
    fn a_workspace_shows_its_sub_workspaces_as_folders() {
        let mut desk = Desk::new();
        let top = desk.store.create_workspace(None, "k7").unwrap().id;
        let sub = desk.store.create_workspace(Some(&top), "m3").unwrap().id;
        desk.add(Some(&top), "a1");
        desk.add(Some(&sub), "b2");
        assert_eq!(desk.read(Some(&top)).1, ["[m3 1]", "a1"]);
        desk.open.insert(sub);
        assert_eq!(desk.read(Some(&top)).1, ["[m3 1]", "b2", "a1"]);
        desk.query.q = "a1".into();
        assert_eq!(desk.read(Some(&top)).1, ["a1"]);
    }

    #[test]
    fn a_workspace_filter_takes_the_workspaces_below_it() {
        let mut desk = Desk::new();
        desk.query.sort = Sort::Title;
        let top = desk.store.create_workspace(None, "k7").unwrap().id;
        let sub = desk.store.create_workspace(Some(&top), "m3").unwrap().id;
        let other = desk.store.create_workspace(None, "p5").unwrap().id;
        desk.add(None, "a1");
        desk.add(Some(&top), "b2");
        desk.add(Some(&sub), "c3");
        desk.add(Some(&other), "d4");
        desk.query.workspace = WorkspaceFilter::Only(top.clone());
        assert_eq!(desk.read(None).1, ["b2", "c3"]);
        desk.query.workspace = WorkspaceFilter::Only(sub.clone());
        assert_eq!(desk.read(None).1, ["c3"]);
        desk.query.workspace = WorkspaceFilter::Unfiled;
        assert_eq!(desk.read(None).1, ["a1"]);
        desk.query.workspace = WorkspaceFilter::Only(top.clone());
        desk.read(None);
        desk.store.move_workspace(&sub, Some(&other)).unwrap();
        assert_eq!(desk.read(None).1, ["b2"]);
    }

    #[test]
    fn a_workspace_filter_holds_only_where_every_workspace_is_listed() {
        let query = ListQuery {
            workspace: WorkspaceFilter::Unfiled,
            ..Default::default()
        };
        assert_eq!(query.in_place(true).active_count(), 1);
        assert_eq!(query.in_place(false).active_count(), 0);
    }

    #[test]
    fn a_search_reads_comments_as_they_change() {
        let mut desk = Desk::new();
        let id = desk.add(None, "a1");
        desk.query.q = "書生".into();
        assert!(desk.read(None).1.is_empty());
        desk.store.add_comment(&id, None, "書生という人間").unwrap();
        assert_eq!(desk.read(None).1, ["a1"]);
    }

    #[test]
    fn an_empty_list_says_why() {
        let mut desk = Desk::new();
        let text = |desk: &Desk| {
            let tasks = desk.store.listed_tasks(Scope::All).unwrap();
            empty_text(&tasks, &desk.query)
        };
        assert_eq!(text(&desk), "まだタスクがありません");
        desk.add(None, "a1");
        assert_eq!(text(&desk), "未完了のタスクはありません。");
        desk.query.tab = Tab::Closed;
        assert_eq!(text(&desk), "完了したタスクはありません。");
        desk.query.tab = Tab::Others;
        assert_eq!(text(&desk), "担当外のタスクはありません。");
        desk.query.q = "b2".into();
        assert_eq!(text(&desk), "条件に合うタスクはありません。");
    }

    #[test]
    fn a_person_is_named_by_id() {
        let mut s = Store::open_in_memory().unwrap();
        let person = s.create_person("q7xk2mvp", false).unwrap();
        let people = s.people().unwrap();
        assert_eq!(person_name(&people, &person.id), "q7xk2mvp");
    }

    #[test]
    fn an_empty_sub_workspace_stays_a_folder_without_filters() {
        let mut desk = Desk::new();
        let top = desk.store.create_workspace(None, "k7").unwrap().id;
        desk.store.create_workspace(Some(&top), "m3").unwrap();
        desk.add(Some(&top), "a1");
        assert_eq!(desk.read(Some(&top)).1, ["[m3 0]", "a1"]);
    }
}
