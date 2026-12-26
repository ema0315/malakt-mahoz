use crate::{commentlink, tasklink, wslink, Id, Store};
use malakt_words::say;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Task,
    Workspace,
    Comment,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Task => say!("タスク"),
            Kind::Workspace => say!("ワークスペース"),
            Kind::Comment => say!("コメント"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carried {
    pub kind: Kind,
    pub id: Id,
    pub name: String,
}

impl Carried {
    pub fn url(&self) -> String {
        match self.kind {
            Kind::Task => tasklink::url(&self.id),
            Kind::Workspace => wslink::url(&self.id),
            Kind::Comment => commentlink::url(&self.id),
        }
    }
}

pub fn find(s: &Store, text: &str) -> Vec<Carried> {
    let one = |kind, id: &str, name| Carried {
        kind,
        id: id.to_owned(),
        name,
    };
    let tasks = tasklink::find(text).into_iter();
    let spaces = wslink::find(text).into_iter();
    let comments = commentlink::find(text).into_iter();
    tasks
        .filter_map(|id| Some(one(Kind::Task, id, s.task(id).ok()?.title)))
        .chain(spaces.filter_map(|id| Some(one(Kind::Workspace, id, s.workspace(id).ok()?.name))))
        .chain(comments.filter_map(|id| {
            let body = s.comment(id).ok()?.body;
            Some(one(Kind::Comment, id, commentlink::label(&body)))
        }))
        .collect()
}

pub fn without(text: &str, found: &[Carried]) -> String {
    let mut links: Vec<String> = found.iter().map(Carried::url).collect();
    links.sort_by_key(|link| std::cmp::Reverse(link.len()));
    let mut rest = text.to_owned();
    for link in &links {
        rest = rest.replace(link.as_str(), "");
    }
    rest.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_in_a_message_are_carried_apart_from_its_words() {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let space = s.create_workspace(None, "q7xk2mvp").unwrap();
        let task = s.add_task_in(Some(&space.id), "吾輩は猫である。").unwrap();
        let comment = s.add_comment(&task.id, None, "名前はまだ無い。").unwrap();
        let text = format!(
            "{} どこで生れたか {}\n{}",
            commentlink::url(&comment.id),
            wslink::url(&space.id),
            tasklink::url(&task.id)
        );
        let found = find(&s, &text);
        let names: Vec<_> = found.iter().map(|c| (c.kind, c.name.as_str())).collect();
        assert_eq!(
            names,
            [
                (Kind::Task, "吾輩は猫である。"),
                (Kind::Workspace, "q7xk2mvp"),
                (Kind::Comment, "名前はまだ無い。")
            ]
        );
        assert_eq!(without(&text, &found), "どこで生れたか");
    }
}
