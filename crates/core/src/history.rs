use crate::actor::Actor;
use crate::diff::{self, Hunk, Part, PartKind};
use crate::model::{Change, Roles, Status, CREATED_FIELD};
use crate::view::Priority;
use malakt_words::{lang, say, Lang};

pub trait Names {
    fn person(&self, id: &str) -> String;
    fn workspace(&self, id: &str) -> String;
    fn task(&self, id: &str) -> String;
    fn self_id(&self) -> Option<&str>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub at: i64,
    pub actor: Actor,
    pub created: bool,
    pub changes: Vec<Change>,
}

pub fn created_values(c: &Change) -> Vec<Change> {
    let Ok(serde_json::Value::Object(values)) = serde_json::from_str(&c.new_value) else {
        return Vec::new();
    };
    values
        .into_iter()
        .filter_map(|(field, value)| {
            Some(Change {
                id: format!("{}#{field}", c.id),
                task_id: c.task_id.clone(),
                old_value: String::new(),
                new_value: value.as_str()?.to_owned(),
                field,
                created_at: c.created_at,
                actor: c.actor.clone(),
            })
        })
        .collect()
}

pub fn entries(changes: &[Change]) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for c in changes {
        let created = c.field == CREATED_FIELD;
        match out.last_mut() {
            Some(last)
                if !created
                    && !last.created
                    && last.at == c.created_at
                    && last.actor == c.actor =>
            {
                last.changes.push(c.clone());
            }
            _ => out.push(Entry {
                id: c.id.clone(),
                at: c.created_at,
                actor: c.actor.clone(),
                created,
                changes: if created {
                    created_values(c)
                } else {
                    vec![c.clone()]
                },
            }),
        }
    }
    out
}

pub fn misses_older(entries: &[Entry]) -> bool {
    entries.first().is_some_and(|e| !e.created)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Added,
    Removed,
    Changed,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Added => say!("追加"; "change"),
            Kind::Removed => say!("削除"; "change"),
            Kind::Changed => say!("変更"; "change"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldChange {
    pub field: String,
    pub label: &'static str,
    pub kind: Kind,
    pub before: String,
    pub after: String,
    pub before_parts: Vec<Part>,
    pub after_parts: Vec<Part>,
    pub hunks: Vec<Hunk>,
}

pub fn field_label(field: &str) -> &'static str {
    match field {
        "title" => say!("タイトル"),
        "description" => say!("説明"),
        "status" => say!("状態"),
        "priority" => say!("優先度"),
        "start" => say!("開始日"),
        "due" => say!("期限"),
        "percent" => say!("進捗"),
        "parent" => say!("親タスク"),
        "assignees" => say!("担当"),
        "assignee_roles" => say!("担当者の役"),
        "assignee_done" => say!("担当者ごとの完了"),
        "categories" => say!("ラベル"),
        "urls" => "URL",
        "estimate" => say!("予想工数"),
        "time_basis" => say!("所要時間の基準"),
        "workspace" => say!("ワークスペース"),
        "link" => say!("表示するワークスペース"),
        crate::repeat::FIELD => say!("繰り返し"),
        crate::repeat::AI_FIELD => say!("繰り返しの AI への指示"),
        _ => say!("その他"),
    }
}

fn field_order(field: &str) -> usize {
    const ORDER: [&str; 19] = [
        "title",
        "urls",
        "status",
        "assignee_done",
        "assignees",
        "assignee_roles",
        "due",
        "start",
        "priority",
        "categories",
        "parent",
        "percent",
        "estimate",
        "time_basis",
        "workspace",
        "link",
        crate::repeat::FIELD,
        crate::repeat::AI_FIELD,
        "description",
    ];
    ORDER
        .iter()
        .position(|f| *f == field)
        .unwrap_or(ORDER.len())
}

fn list(value: &str) -> Vec<&str> {
    value.split(',').filter(|v| !v.is_empty()).collect()
}

fn url_list(value: &str) -> Vec<&str> {
    value.split('\n').filter(|v| !v.is_empty()).collect()
}

pub fn date_text(value: &str) -> String {
    value.replace('-', "/")
}

fn short_date(value: &str, at: i64) -> String {
    let year = crate::view::format_datetime(at)
        .get(..4)
        .unwrap_or_default()
        .to_owned();
    let (date, time) = value.split_once(' ').unwrap_or((value, ""));
    let mut parts = date.split('-');
    let (y, m, d) = (parts.next(), parts.next(), parts.next());
    let date = match (y, m, d) {
        (Some(y), Some(m), Some(d)) => {
            let (m, d) = (m.trim_start_matches('0'), d.trim_start_matches('0'));
            if y == year {
                format!("{m}/{d}")
            } else {
                format!("{y}/{m}/{d}")
            }
        }
        _ => date.to_owned(),
    };
    if time.is_empty() {
        date
    } else {
        format!("{date} {time}")
    }
}

fn show(field: &str, value: &str, names: &dyn Names) -> String {
    if value.is_empty() {
        return String::new();
    }
    match field {
        "status" => Status::parse(value).map_or_else(|| value.to_owned(), |s| s.label().into()),
        "priority" => match Priority::of(value.parse().unwrap_or(0)) {
            Priority::None => String::new(),
            p => p.label().into(),
        },
        "percent" => match value.parse::<u8>().unwrap_or(0) {
            0 => String::new(),
            n => format!("{n}%"),
        },
        "start" | "due" => date_text(value),
        "assignees" => list(value)
            .into_iter()
            .map(|id| names.person(id))
            .collect::<Vec<_>>()
            .join(say!("、")),
        "categories" => list(value).join(say!("、")),
        "urls" => url_list(value).join("\n"),
        "estimate" => crate::estimate::Estimate::from_iso(value)
            .map_or_else(|| value.to_owned(), |e| e.label()),
        "time_basis" => {
            crate::timing::Basis::parse(value).map_or_else(|| value.to_owned(), |b| b.label())
        }
        "workspace" | "link" => names.workspace(value),
        "parent" => names.task(value),
        _ => value.to_owned(),
    }
}

fn list_parts(items: &[String], other: &[String], highlight: PartKind, sep: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            parts.push(Part::new(PartKind::Equal, sep));
        }
        let kind = if other.contains(item) {
            PartKind::Equal
        } else {
            highlight
        };
        parts.push(Part::new(kind, item.clone()));
    }
    parts
}

pub fn field_change(c: &Change, names: &dyn Names) -> Option<FieldChange> {
    let field = c.field.as_str();
    let label = field_label(field);
    let (before, after) = match field {
        "assignee_roles" => {
            let side = |value: &str| match value.split_once('=') {
                Some((person, roles)) => format!(
                    "{name}（{roles}）",
                    name = names.person(person),
                    roles = Roles::parse(roles).labels()
                ),
                None => value.to_owned(),
            };
            (side(&c.old_value), side(&c.new_value))
        }
        "assignee_done" => {
            let person = if c.old_value.is_empty() {
                &c.new_value
            } else {
                &c.old_value
            };
            let name = names.person(person);
            let state = |done: bool| match done {
                true => say!("{name}：完了", name),
                false => say!("{name}：未完了", name),
            };
            (
                state(!c.old_value.is_empty()),
                state(!c.new_value.is_empty()),
            )
        }
        _ => (
            show(field, &c.old_value, names),
            show(field, &c.new_value, names),
        ),
    };
    if before == after {
        return None;
    }
    let kind = if before.is_empty() {
        Kind::Added
    } else if after.is_empty() {
        Kind::Removed
    } else {
        Kind::Changed
    };
    let mut change = FieldChange {
        field: c.field.clone(),
        label,
        kind,
        before,
        after,
        before_parts: Vec::new(),
        after_parts: Vec::new(),
        hunks: Vec::new(),
    };
    if kind != Kind::Changed {
        return Some(change);
    }
    match field {
        "description" => {
            change.hunks = diff::hunks(&change.before, &change.after);
        }
        "assignees" | "categories" | "urls" => {
            let items = |value: &str| -> Vec<String> {
                let values = if field == "urls" {
                    url_list(value)
                } else {
                    list(value)
                };
                values
                    .into_iter()
                    .map(|v| {
                        if field == "assignees" {
                            names.person(v)
                        } else {
                            v.to_owned()
                        }
                    })
                    .collect()
            };
            let (old, new) = (items(&c.old_value), items(&c.new_value));
            let sep = if field == "urls" { "\n" } else { say!("、") };
            change.before_parts = list_parts(&old, &new, PartKind::Delete, sep);
            change.after_parts = list_parts(&new, &old, PartKind::Insert, sep);
        }
        _ => {
            let (before, after) = diff::inline(&change.before, &change.after);
            change.before_parts = before;
            change.after_parts = after;
        }
    }
    Some(change)
}

pub fn field_changes(entry: &Entry, names: &dyn Names) -> Vec<FieldChange> {
    let mut changes: Vec<FieldChange> = entry
        .changes
        .iter()
        .filter_map(|c| field_change(c, names))
        .collect();
    changes.sort_by_key(|c| field_order(&c.field));
    changes
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub key: String,
    pub at: i64,
    pub actor: Actor,
    pub icon: &'static str,
    pub text: String,
    pub opens_history: bool,
}

fn quote(text: &str) -> String {
    say!("「{text}」", text)
}

fn between_quotes() -> &'static str {
    match lang() {
        Lang::Ja => "",
        Lang::En => ", ",
    }
}

fn person_ref(name: &str) -> String {
    say!("{name} さん", name)
}

pub fn status_verb(before: Option<Status>, after: Status) -> &'static str {
    match (before, after) {
        (_, Status::Completed) => say!("完了にしました"),
        (_, Status::Cancelled) => say!("中止にしました"),
        (Some(Status::InProcess), Status::NeedsAction) => say!("未着手に戻しました"),
        (_, Status::NeedsAction) => say!("再開しました"),
        (_, Status::InProcess) => say!("進行中にしました"),
    }
}

pub type StatusComment = (i64, Status);

const WITH_COMMENT_MS: i64 = 2_000;

pub fn events(entry: &Entry, names: &dyn Names, status_comments: &[StatusComment]) -> Vec<Event> {
    let mut out = Vec::new();
    let mut add = |field: &str, icon: &'static str, text: String, opens_history: bool| {
        out.push(Event {
            key: format!("{}#{field}", entry.id),
            at: entry.at,
            actor: entry.actor.clone(),
            icon,
            text,
            opens_history,
        });
    };
    if entry.created {
        add(
            "created",
            "plus",
            say!("このタスクを作成しました").into(),
            false,
        );
        return out;
    }
    let mut changes: Vec<&Change> = entry.changes.iter().collect();
    changes.sort_by_key(|c| field_order(&c.field));
    let status_change = changes.iter().find(|c| c.field == "status");
    let involves_completed = status_change.is_some_and(|c| {
        c.old_value == Status::Completed.as_str() || c.new_value == Status::Completed.as_str()
    });
    let me = entry.actor.person(names.self_id());
    for c in changes {
        let (old, new) = (c.old_value.as_str(), c.new_value.as_str());
        match c.field.as_str() {
            "title" => {
                let text = if old.is_empty() {
                    say!("タイトルを{new}に設定しました", new = quote(new))
                } else if new.is_empty() {
                    say!("タイトルを空にしました").into()
                } else {
                    say!(
                        "タイトルを{old}から{new}に変更しました",
                        old = quote(old),
                        new = quote(new)
                    )
                };
                add("title", "pen", text, false);
            }
            "status" => {
                let Some(after) = Status::parse(new) else {
                    continue;
                };
                let with_comment = status_comments.iter().any(|(at, status)| {
                    *status == after && (0..=WITH_COMMENT_MS).contains(&(at - entry.at))
                });
                if !with_comment {
                    let icon = match after {
                        Status::Completed => "circle-check",
                        Status::Cancelled => "circle-x",
                        Status::NeedsAction => "refresh-cw",
                        Status::InProcess => "circle-dot",
                    };
                    add(
                        "status",
                        icon,
                        status_verb(Status::parse(old), after).into(),
                        false,
                    );
                }
            }
            "assignee_done" => {
                let (person, done) = if old.is_empty() {
                    (new, true)
                } else {
                    (old, false)
                };
                let name = (me != Some(person)).then(|| names.person(person));
                if done {
                    add(
                        "assignee_done",
                        "circle-check",
                        match &name {
                            None => say!("自分の分を完了にしました").to_owned(),
                            Some(name) => say!("{name} さんの分を完了にしました", name),
                        },
                        false,
                    );
                } else {
                    add(
                        "assignee_done",
                        "refresh-cw",
                        match &name {
                            None => say!("自分の分を未完了に戻しました").to_owned(),
                            Some(name) => say!("{name} さんの分を未完了に戻しました", name),
                        },
                        false,
                    );
                }
            }
            "assignees" => {
                let (before, after) = (list(old), list(new));
                let names_of = |ids: Vec<&&str>| {
                    ids.into_iter()
                        .map(|id| person_ref(&names.person(id)))
                        .collect::<Vec<_>>()
                        .join(say!("、"))
                };
                let added: Vec<&&str> = after.iter().filter(|id| !before.contains(id)).collect();
                let removed: Vec<&&str> = before.iter().filter(|id| !after.contains(id)).collect();
                if !added.is_empty() {
                    let text = say!("{people}を担当に追加しました", people = names_of(added));
                    add("assignees-added", "user", text, false);
                }
                if !removed.is_empty() {
                    let text = say!("{people}を担当から外しました", people = names_of(removed));
                    add("assignees-removed", "user", text, false);
                }
            }
            "assignee_roles" => {
                let (Some((person, before)), Some((_, after))) =
                    (old.split_once('='), new.split_once('='))
                else {
                    continue;
                };
                add(
                    "assignee_roles",
                    "users",
                    say!(
                        "{who}の役を{before}から{after}に変更しました",
                        who = person_ref(&names.person(person)),
                        before = quote(&Roles::parse(before).labels()),
                        after = quote(&Roles::parse(after).labels())
                    ),
                    false,
                );
            }
            field @ ("due" | "start") => {
                let label = match field {
                    "due" => say!("期限"; "in"),
                    _ => say!("開始日"; "in"),
                };
                let text = if new.is_empty() {
                    say!("{label}を外しました", label)
                } else {
                    let date = short_date(new, entry.at);
                    match old.is_empty() {
                        true => say!("{label}を {date} に設定しました", label, date),
                        false => say!("{label}を {date} に変更しました", label, date),
                    }
                };
                add(field, "calendar-days", text, false);
            }
            "priority" => {
                let label = |v: &str| match Priority::of(v.parse().unwrap_or(0)) {
                    Priority::None => None,
                    p => Some(p.label()),
                };
                let text = match (label(old), label(new)) {
                    (_, None) => say!("優先度を外しました").to_owned(),
                    (None, Some(p)) => {
                        say!("優先度を{priority}に設定しました", priority = quote(p))
                    }
                    (Some(_), Some(p)) => {
                        say!("優先度を{priority}に変更しました", priority = quote(p))
                    }
                };
                add("priority", "flag", text, false);
            }
            "categories" => {
                let (before, after) = (list(old), list(new));
                let quoted = |items: Vec<&&str>| {
                    items
                        .into_iter()
                        .map(|c| quote(c))
                        .collect::<Vec<_>>()
                        .join(between_quotes())
                };
                let added: Vec<&&str> = after.iter().filter(|c| !before.contains(c)).collect();
                let removed: Vec<&&str> = before.iter().filter(|c| !after.contains(c)).collect();
                if !added.is_empty() {
                    let text = say!("ラベル{labels}を追加しました", labels = quoted(added));
                    add("categories-added", "tag", text, false);
                }
                if !removed.is_empty() {
                    let text = say!("ラベル{labels}を外しました", labels = quoted(removed));
                    add("categories-removed", "tag", text, false);
                }
            }
            "urls" => {
                let (before, after) = (url_list(old), url_list(new));
                let quoted = |items: Vec<&&str>| {
                    items
                        .into_iter()
                        .map(|u| quote(u))
                        .collect::<Vec<_>>()
                        .join(between_quotes())
                };
                let added: Vec<&&str> = after.iter().filter(|u| !before.contains(u)).collect();
                let removed: Vec<&&str> = before.iter().filter(|u| !after.contains(u)).collect();
                if !added.is_empty() {
                    let text = say!("URL {urls}を追加しました", urls = quoted(added));
                    add("urls-added", "link", text, false);
                }
                if !removed.is_empty() {
                    let text = say!("URL {urls}を外しました", urls = quoted(removed));
                    add("urls-removed", "link", text, false);
                }
            }
            "estimate" => {
                let text = match crate::estimate::Estimate::from_iso(new) {
                    None => say!("予想工数を外しました").to_owned(),
                    Some(e) => {
                        let estimate = quote(&e.label());
                        match old.is_empty() {
                            true => say!("予想工数を{estimate}に設定しました", estimate),
                            false => say!("予想工数を{estimate}に変更しました", estimate),
                        }
                    }
                };
                add("estimate", "hourglass", text, false);
            }
            "time_basis" => {
                let text = match crate::timing::Basis::parse(new) {
                    None => say!("所要時間の基準を標準に戻しました").to_owned(),
                    Some(b) => say!(
                        "所要時間の基準を{basis}に変更しました",
                        basis = quote(&b.label())
                    ),
                };
                add("time_basis", "timer", text, false);
            }
            "parent" => {
                let text = if new.is_empty() {
                    say!("親タスクを外しました").to_owned()
                } else {
                    let parent = quote(&names.task(new));
                    match old.is_empty() {
                        true => say!("親タスクを{parent}に設定しました", parent),
                        false => say!("親タスクを{parent}に変更しました", parent),
                    }
                };
                add("parent", "corner-down-right", text, false);
            }
            "percent" if !involves_completed => {
                let n = new.parse::<u8>().unwrap_or(0);
                add(
                    "percent",
                    "sliders-horizontal",
                    say!("進捗を {n}% に変更しました", n),
                    false,
                );
            }
            "workspace" => {
                let text = if new.is_empty() {
                    say!("どのワークスペースにも入れない状態にしました").to_owned()
                } else {
                    say!(
                        "{workspace}に移しました",
                        workspace = quote(&names.workspace(new))
                    )
                };
                add("workspace", "folder", text, false);
            }
            "link" => {
                let text = if old.is_empty() {
                    say!(
                        "{workspace}にも表示しました",
                        workspace = quote(&names.workspace(new))
                    )
                } else {
                    say!(
                        "{workspace}での表示をやめました",
                        workspace = quote(&names.workspace(old))
                    )
                };
                add("link", "layers", text, false);
            }
            "description" => {
                let text = if old.trim().is_empty() {
                    say!("説明を追加しました")
                } else if new.trim().is_empty() {
                    say!("説明を削除しました")
                } else {
                    say!("説明を編集しました")
                };
                add("description", "pen", text.into(), true);
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;

    impl Names for Fake {
        fn person(&self, id: &str) -> String {
            match id {
                "me" => "かなで".into(),
                "p1" => "zcqb7stw".into(),
                "p2" => "x0gv8vq4".into(),
                _ => "（悪な種族であ）".into(),
            }
        }
        fn workspace(&self, id: &str) -> String {
            format!("WS-{id}")
        }
        fn task(&self, id: &str) -> String {
            format!("T-{id}")
        }
        fn self_id(&self) -> Option<&str> {
            Some("me")
        }
    }

    fn change(id: &str, at: i64, actor: Actor, field: &str, old: &str, new: &str) -> Change {
        Change {
            id: id.into(),
            task_id: "t".into(),
            field: field.into(),
            old_value: old.into(),
            new_value: new.into(),
            created_at: at,
            actor,
        }
    }

    fn texts(entry: &Entry, comments: &[StatusComment]) -> Vec<String> {
        events(entry, &Fake, comments)
            .into_iter()
            .map(|e| e.text)
            .collect()
    }

    #[test]
    fn groups_by_time_and_actor() {
        let ai = Actor::ai("Claude", None);
        let all = [
            change("1", 10, Actor::Me, CREATED_FIELD, "", r#"{"title":"えて"}"#),
            change("2", 10, Actor::Me, "title", "えて", "会場の"),
            change("3", 20, Actor::Me, "title", "会場の", "した感じが"),
            change("4", 20, Actor::Me, "due", "", "2026-11-30"),
            change("5", 20, ai.clone(), "priority", "0", "1"),
            change("6", 30, Actor::Me, "status", "needs_action", "completed"),
        ];
        let entries = entries(&all);
        assert_eq!(entries.len(), 5, "種族であったそうだこの書生、種族 1 回");
        assert!(entries[0].created);
        assert_eq!(entries[0].changes.len(), 1, "うわりと浮いた");
        assert_eq!(entries[0].changes[0].new_value, "えて");
        assert_eq!(entries[2].changes.len(), 2);
        assert_eq!(entries[3].actor, ai);
        assert!(!misses_older(&entries));
        assert!(misses_older(&entries[1..]));
        assert!(!misses_older(&[]));
    }

    #[test]
    fn a_new_creation_starts_its_own_entry() {
        let all = [
            change("1", 10, Actor::Me, "title", "a", "b"),
            change("2", 10, Actor::Me, CREATED_FIELD, "", ""),
        ];
        assert_eq!(entries(&all).len(), 2);
    }

    #[test]
    fn field_changes_have_kinds_and_highlights() {
        let entry = &entries(&[
            change(
                "1",
                20,
                Actor::Me,
                "title",
                "ワフワした感じ",
                "な種族であった",
            ),
            change("2", 20, Actor::Me, "due", "", "2026-11-30 18:00"),
            change("3", 20, Actor::Me, "priority", "5", "0"),
            change("4", 20, Actor::Me, "assignees", "p1", "p1,p2"),
            change(
                "5",
                20,
                Actor::Me,
                "description",
                "1\n2\n3",
                "1\n2ばかり\n3",
            ),
            change("6", 20, Actor::Me, "percent", "0", "0"),
        ])[0];
        let changes = field_changes(entry, &Fake);
        let get = |field: &str| changes.iter().find(|c| c.field == field).unwrap();
        assert_eq!(changes.len(), 5, "種族であったそうだこの書生という");
        assert_eq!(changes[0].field, "title", "いう考もなか");
        assert_eq!(changes.last().unwrap().field, "description", "説明はあと");
        let title = get("title");
        assert_eq!(title.kind, Kind::Changed);
        assert!(title
            .before_parts
            .contains(&Part::new(PartKind::Delete, "感じ")));
        let due = get("due");
        assert_eq!(
            (due.kind, due.after.as_str()),
            (Kind::Added, "2026/11/30 18:00")
        );
        let prio = get("priority");
        assert_eq!((prio.kind, prio.before.as_str()), (Kind::Removed, "中"));
        let people = get("assignees");
        assert_eq!(people.after, "zcqb7stw、x0gv8vq4");
        assert!(people
            .after_parts
            .contains(&Part::new(PartKind::Insert, "x0gv8vq4")));
        assert!(!people
            .after_parts
            .contains(&Part::new(PartKind::Insert, "zcqb7stw")));
        assert_eq!(get("description").hunks.len(), 1);
    }

    #[test]
    fn roles_and_per_person_completion_read_as_changes() {
        let entry = &entries(&[
            change("1", 20, Actor::Me, "assignee_roles", "p1=R", "p1=R,A"),
            change("2", 20, Actor::Me, "assignee_done", "", "p2"),
        ])[0];
        let changes = field_changes(entry, &Fake);
        assert_eq!(changes[0].before, "x0gv8vq4：未完了");
        assert_eq!(changes[0].after, "x0gv8vq4：完了");
        assert_eq!(changes[1].after, "zcqb7stw（実行責任者・説明責任者）");
    }

    #[test]
    fn urls_read_as_added_and_removed() {
        let (a, b, c) = (
            "https://yhddt7os.example/?x=1,2",
            "https://l560ss7h.example/",
            "https://github.com/o/r/pull/1",
        );
        let entry = &entries(&[change(
            "1",
            20,
            Actor::Me,
            "urls",
            &format!("{a}\n{b}"),
            &format!("{a}\n{c}"),
        )])[0];
        assert_eq!(
            texts(entry, &[]),
            [
                format!("URL 「{c}」を追加しました"),
                format!("URL 「{b}」を外しました"),
            ]
        );
        let changes = field_changes(entry, &Fake);
        assert_eq!(changes[0].label, "URL");
        assert_eq!(changes[0].before, format!("{a}\n{b}"));
        assert_eq!(changes[0].after_parts[0], Part::new(PartKind::Equal, a));
        assert_eq!(changes[0].after_parts[2], Part::new(PartKind::Insert, c));
    }

    #[test]
    fn creation_is_one_event() {
        let entry = &entries(&[change(
            "1",
            10,
            Actor::Me,
            CREATED_FIELD,
            "",
            r#"{"title":"えて","status":"needs_action","assignees":"p1,p2"}"#,
        )])[0];
        assert_eq!(texts(entry, &[]), ["このタスクを作成しました"]);
        let changes = field_changes(entry, &Fake);
        assert_eq!(changes.len(), 3);
        assert!(changes.iter().all(|c| c.kind == Kind::Added));
        assert_eq!(changes[0].after, "えて");
        assert_eq!(changes[1].after, "未着手");
        let broken = change("1", 10, Actor::Me, CREATED_FIELD, "", "{");
        assert!(created_values(&broken).is_empty());
    }

    #[test]
    fn the_same_saved_changes_read_in_english_too() {
        let entry = &entries(&[
            change("1", 20, Actor::Me, "status", "in_process", "needs_action"),
            change("2", 20, Actor::Me, "assignees", "", "p1,p2"),
            change("3", 20, Actor::Me, "categories", "", "a,b"),
            change("4", 20, Actor::Me, "assignee_done", "", "p1"),
        ])[0];
        let mut read = malakt_words::within(Lang::En, || texts(entry, &[]));
        read.sort();
        assert_eq!(
            read,
            [
                "Assigned zcqb7stw, x0gv8vq4",
                "Labels added: \"a\", \"b\"",
                "Marked zcqb7stw's part as done",
                "Moved back to not started",
            ]
        );
    }

    #[test]
    fn events_read_like_sentences() {
        let entry = &entries(&[
            change("1", 20, Actor::Me, "title", "えて", "した感じが"),
            change("2", 20, Actor::Me, "status", "in_process", "needs_action"),
            change("3", 20, Actor::Me, "assignees", "p1", "p2"),
            change("4", 20, Actor::Me, "categories", "a", "b"),
            change("5", 20, Actor::Me, "parent", "", "x"),
            change("6", 20, Actor::Me, "priority", "0", "1"),
            change("7", 20, Actor::Me, "workspace", "a", "b"),
            change("8", 20, Actor::Me, "link", "", "c"),
            change("9", 20, Actor::Me, "description", "", "本文"),
            change("10", 20, Actor::Me, "percent", "0", "40"),
            change("11", 20, Actor::Me, "assignee_roles", "p1=R", "p1=A"),
            change("12", 20, Actor::Me, "due", "2026-11-30", ""),
        ])[0];
        assert_eq!(
            texts(entry, &[]),
            [
                "タイトルを「えて」から「した感じが」に変更しました",
                "未着手に戻しました",
                "x0gv8vq4 さんを担当に追加しました",
                "zcqb7stw さんを担当から外しました",
                "zcqb7stw さんの役を「実行責任者」から「説明責任者」に変更しました",
                "期限を外しました",
                "優先度を「高」に設定しました",
                "ラベル「b」を追加しました",
                "ラベル「a」を外しました",
                "親タスクを「T-x」に設定しました",
                "進捗を 40% に変更しました",
                "「WS-b」に移しました",
                "「WS-c」にも表示しました",
                "説明を追加しました",
            ]
        );
        assert!(events(entry, &Fake, &[]).last().unwrap().opens_history);
    }

    #[test]
    fn completion_hides_its_percent_and_a_status_comment_hides_the_status() {
        let entry = &entries(&[
            change("1", 1000, Actor::Me, "status", "needs_action", "completed"),
            change("2", 1000, Actor::Me, "percent", "0", "100"),
        ])[0];
        assert_eq!(texts(entry, &[]), ["完了にしました"]);
        assert!(texts(entry, &[(1005, Status::Completed)]).is_empty());
        assert_eq!(texts(entry, &[(1005, Status::Cancelled)]).len(), 1);
        assert_eq!(texts(entry, &[(9000, Status::Completed)]).len(), 1);
    }

    #[test]
    fn own_share_is_mine() {
        let entry = &entries(&[change("1", 20, Actor::Me, "assignee_done", "", "me")])[0];
        assert_eq!(texts(entry, &[]), ["自分の分を完了にしました"]);
        let entry = &entries(&[change(
            "1",
            20,
            Actor::Ticket(Some("p1".into())),
            "assignee_done",
            "p1",
            "",
        )])[0];
        assert_eq!(texts(entry, &[]), ["自分の分を未完了に戻しました"]);
        let entry = &entries(&[change("1", 20, Actor::Me, "assignee_done", "", "p1")])[0];
        assert_eq!(texts(entry, &[]), ["zcqb7stw さんの分を完了にしました"]);
    }

    #[test]
    fn dates_drop_the_year_of_the_event() {
        let at = chrono_ms("2026-11-20T12:00:00");
        assert_eq!(short_date("2026-11-30", at), "11/30");
        assert_eq!(short_date("2027-01-05 09:30", at), "2027/1/5 09:30");
        assert_eq!(date_text("2026-11-30 18:00"), "2026/11/30 18:00");
    }

    fn chrono_ms(local: &str) -> i64 {
        use chrono::TimeZone;
        let naive = chrono::NaiveDateTime::parse_from_str(local, "%Y-%m-%dT%H:%M:%S").unwrap();
        chrono::Local
            .from_local_datetime(&naive)
            .single()
            .unwrap()
            .timestamp_millis()
    }

    #[test]
    fn 項目の名前() {
        for (field, label) in [
            ("title", "タイトル"),
            ("description", "説明"),
            ("status", "状態"),
            ("priority", "優先度"),
            ("start", "開始日"),
            ("due", "期限"),
            ("percent", "進捗"),
            ("parent", "親タスク"),
            ("assignees", "担当"),
            ("assignee_roles", "担当者の役"),
            ("assignee_done", "担当者ごとの完了"),
            ("categories", "ラベル"),
            ("urls", "URL"),
            ("workspace", "ワークスペース"),
            ("link", "表示するワークスペース"),
            (crate::repeat::FIELD, "繰り返し"),
            (crate::repeat::AI_FIELD, "繰り返しの AI への指示"),
            ("いとも思", "その他"),
        ] {
            assert_eq!(field_label(field), label, "{field}");
        }
    }

    #[test]
    fn 変更の種類の名前() {
        assert_eq!(Kind::Added.label(), "追加");
        assert_eq!(Kind::Removed.label(), "削除");
        assert_eq!(Kind::Changed.label(), "変更");
    }

    #[test]
    fn 値は項目に合わせて表示の文字になる() {
        let n = &Fake;
        assert_eq!(show("percent", "50", n), "50%");
        assert_eq!(show("percent", "0", n), "");
        assert_eq!(show("categories", "a,b", n), "a、b");
        assert_eq!(
            show("urls", "https://a/x,y\nhttps://b", n),
            "https://a/x,y\nhttps://b"
        );
        assert_eq!(
            show("urls", "https://a\n\nhttps://b\n", n),
            "https://a\nhttps://b"
        );
        assert_eq!(show("workspace", "w1", n), "WS-w1");
        assert_eq!(show("link", "w1", n), "WS-w1");
        assert_eq!(show("parent", "t1", n), "T-t1");
        assert_eq!(show("assignees", "p1,p2", n), "zcqb7stw、x0gv8vq4");
        assert_eq!(show("title", "というも", n), "というも");
        assert_eq!(show("percent", "", n), "");
    }

    #[test]
    fn 一覧の項目は相手側にないものだけを強調する() {
        let change = |field: &str, old: &str, new: &str| {
            field_change(&change_of(field, old, new), &Fake).unwrap()
        };
        let c = change("categories", "a,b", "b,c");
        assert_eq!(
            c.before_parts,
            [
                Part::new(PartKind::Delete, "a"),
                Part::new(PartKind::Equal, "、"),
                Part::new(PartKind::Equal, "b"),
            ]
        );
        assert_eq!(
            c.after_parts,
            [
                Part::new(PartKind::Equal, "b"),
                Part::new(PartKind::Equal, "、"),
                Part::new(PartKind::Insert, "c"),
            ]
        );
        let c = change("urls", "https://a/x,y\nhttps://b", "https://b\nhttps://c");
        assert_eq!(
            c.after_parts,
            [
                Part::new(PartKind::Equal, "https://b"),
                Part::new(PartKind::Equal, "\n"),
                Part::new(PartKind::Insert, "https://c"),
            ]
        );
        assert_eq!(
            c.before_parts[0],
            Part::new(PartKind::Delete, "https://a/x,y")
        );
        let c = change("assignees", "p1", "p1,p2");
        assert_eq!(c.after_parts[0], Part::new(PartKind::Equal, "zcqb7stw"));
        assert_eq!(c.after_parts[2], Part::new(PartKind::Insert, "x0gv8vq4"));
    }

    fn change_of(field: &str, old: &str, new: &str) -> Change {
        change("c", 0, Actor::Me, field, old, new)
    }
}
