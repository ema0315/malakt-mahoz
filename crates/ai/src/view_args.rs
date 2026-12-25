use malakt_core::{
    view::{AssigneeFilter, ListQuery, Priority, Sort, Tab, TimeFilter},
    Status,
};
use serde_json::Value;

pub const SORTS: [(&str, Sort); 12] = [
    ("due", Sort::Due),
    ("priority", Sort::Priority),
    ("updated", Sort::Updated),
    ("created", Sort::Created),
    ("title", Sort::Title),
    ("status", Sort::Status),
    ("assignee", Sort::Assignee),
    ("estimate", Sort::Estimate),
    ("elapsed", Sort::Elapsed),
    ("last_comment", Sort::LastComment),
    ("comments", Sort::Comments),
    ("manual", Sort::Manual),
];

pub const TIME_FILTERS: [(&str, TimeFilter); 3] = [
    ("estimated", TimeFilter::Estimated),
    ("not_estimated", TimeFilter::NotEstimated),
    ("over", TimeFilter::Over),
];

pub const PRIORITIES: [(&str, Priority); 4] = [
    ("none", Priority::None),
    ("high", Priority::High),
    ("mid", Priority::Mid),
    ("low", Priority::Low),
];

pub fn key_of<T: PartialEq + Copy>(table: &[(&'static str, T)], value: T) -> &'static str {
    table
        .iter()
        .find(|(_, v)| *v == value)
        .map_or("", |(k, _)| k)
}

pub fn parse_in<T: Clone>(table: &[(&'static str, T)], key: &str, what: &str) -> Result<T, String> {
    table
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.clone())
        .ok_or_else(|| {
            let keys: Vec<_> = table.iter().map(|(k, _)| *k).collect();
            format!("{what} は {} のどれかです: {key}", keys.join(" / "))
        })
}

pub fn names<T>(table: &[(&'static str, T)]) -> Vec<&'static str> {
    table.iter().map(|(k, _)| *k).collect()
}

pub fn str_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

pub fn bool_arg(args: &Value, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(other) => Err(format!("{key} が正しくありません: {other}")),
    }
}

pub fn arrange_list(
    q: &mut ListQuery,
    args: &Value,
    people: &[&str],
    categories: &[String],
) -> Result<(), String> {
    if bool_arg(args, "clear_filters")? == Some(true) {
        q.clear_filters();
    }
    if let Some(tab) = str_arg(args, "tab") {
        q.tab = match tab {
            "open" => Tab::Open,
            "closed" => Tab::Closed,
            "others" => Tab::Others,
            other => {
                return Err(format!(
                    "tab は open / closed / others のどれかです: {other}"
                ))
            }
        };
    }
    if let Some(text) = str_arg(args, "query") {
        q.q = text.to_owned();
    }
    match args.get("status") {
        None => {}
        Some(Value::Null) => q.status = None,
        Some(Value::String(s)) => {
            q.status =
                Some(Status::parse(s).ok_or_else(|| format!("status が正しくありません: {s}"))?)
        }
        Some(other) => return Err(format!("status が正しくありません: {other}")),
    }
    match args.get("assignee") {
        None => {}
        Some(Value::Null) => q.assignee = AssigneeFilter::All,
        Some(Value::String(s)) => {
            q.assignee = match s.as_str() {
                "" | "all" => AssigneeFilter::All,
                "me" => AssigneeFilter::Me,
                "unassigned" => AssigneeFilter::Unassigned,
                id => {
                    if !people.contains(&id) {
                        return Err(format!("担当者が見つかりません: {id}"));
                    }
                    AssigneeFilter::Person(id.to_owned())
                }
            }
        }
        Some(other) => return Err(format!("assignee が正しくありません: {other}")),
    }
    match args.get("priority") {
        None => {}
        Some(Value::Null) => q.priority = None,
        Some(Value::String(s)) => q.priority = Some(parse_in(&PRIORITIES, s, "priority")?),
        Some(other) => return Err(format!("priority が正しくありません: {other}")),
    }
    match args.get("category") {
        None => {}
        Some(Value::Null) => q.category = None,
        Some(Value::String(s)) if s.is_empty() => q.category = None,
        Some(Value::String(s)) => {
            if !categories.contains(s) {
                return Err(format!(
                    "この画面のタスクにないラベルです: {s}（ある: {}）",
                    categories.join("、")
                ));
            }
            q.category = Some(s.clone());
        }
        Some(other) => return Err(format!("category が正しくありません: {other}")),
    }
    match args.get("time") {
        None => {}
        Some(Value::Null) => q.time = None,
        Some(Value::String(s)) => q.time = Some(parse_in(&TIME_FILTERS, s, "time")?),
        Some(other) => return Err(format!("time が正しくありません: {other}")),
    }
    if let Some(sort) = str_arg(args, "sort") {
        q.sort = parse_in(&SORTS, sort, "sort")?;
    }
    if let Some(desc) = bool_arg(args, "descending")? {
        q.descending = desc;
    }
    Ok(())
}
