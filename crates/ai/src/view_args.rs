use malakt_core::{
    columns::{Column, TableColumn, COLUMN_MAX, COLUMN_MIN},
    view::{AssigneeFilter, ListQuery, Priority, Sort, Tab, TimeFilter, WorkspaceFilter},
    Status,
};
use malakt_words::say;
use serde_json::{json, Value};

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

pub const COLUMNS: [(&str, Column); 9] = [
    ("status", Column::Status),
    ("priority", Column::Priority),
    ("assignee", Column::Assignee),
    ("due", Column::Due),
    ("updated", Column::Updated),
    ("last_comment", Column::LastComment),
    ("comments", Column::Comments),
    ("estimate", Column::Estimate),
    ("elapsed", Column::Elapsed),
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

pub fn width_arg(
    args: &Value,
    key: &str,
    min: f32,
    max: f32,
) -> Result<Option<Option<f32>>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(v) => {
            let n = v
                .as_f64()
                .ok_or_else(|| format!("{key} が正しくありません: {v}"))?
                as f32;
            if !(min..=max).contains(&n) {
                return Err(format!("{key} は {min}〜{max} です: {n}"));
            }
            Ok(Some(Some(n.round())))
        }
    }
}

pub fn arrange_columns(columns: &mut [TableColumn], args: &Value) -> Result<(), String> {
    if let Some(list) = args.get("columns") {
        let list = list.as_array().ok_or("columns が正しくありません")?;
        for item in list {
            let key = item
                .get("column")
                .and_then(Value::as_str)
                .ok_or("column が必要です")?;
            let column = parse_in(&COLUMNS, key, "column")?;
            let width = width_arg(item, "width", COLUMN_MIN, COLUMN_MAX)?;
            let shown = bool_arg(item, "shown")?;
            let c = columns
                .iter_mut()
                .find(|c| c.column == column)
                .ok_or_else(|| say!("列がありません: {key}", key))?;
            if let Some(shown) = shown {
                c.hidden = !shown;
            }
            if let Some(width) = width {
                c.width = width.unwrap_or_else(|| column.default_width());
            }
        }
    }
    if let Some(order) = args.get("order") {
        let order = order.as_array().ok_or("order が正しくありません")?;
        let mut wanted = Vec::new();
        for key in order {
            let key = key.as_str().ok_or("order が正しくありません")?;
            let column = parse_in(&COLUMNS, key, "order")?;
            if !wanted.contains(&column) {
                wanted.push(column);
            }
        }
        columns.sort_by_key(|c| {
            wanted
                .iter()
                .position(|w| *w == c.column)
                .unwrap_or(wanted.len())
        });
    }
    Ok(())
}

pub fn columns_json(columns: &[TableColumn]) -> Value {
    let rows = columns.iter().map(|c| {
        json!({"column": key_of(&COLUMNS, c.column), "label": c.column.label(),
            "shown": !c.hidden, "width": c.width})
    });
    rows.collect()
}

pub fn arrange_list(
    q: &mut ListQuery,
    args: &Value,
    people: &[&str],
    categories: &[String],
    workspaces: &[&str],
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
                        return Err(say!("担当者が見つかりません: {id}", id));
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
                return Err(say!(
                    "この画面のタスクにないラベルです: {label}（ある: {labels}）",
                    label = s,
                    labels = categories.join(say!("、"))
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
    match args.get("workspace") {
        None => {}
        Some(Value::Null) => q.workspace = WorkspaceFilter::All,
        Some(Value::String(s)) => {
            q.workspace = match s.as_str() {
                "" | "all" => WorkspaceFilter::All,
                "unfiled" => WorkspaceFilter::Unfiled,
                id => {
                    if !workspaces.contains(&id) {
                        return Err(say!("ワークスペースが見つかりません: {id}", id));
                    }
                    WorkspaceFilter::Only(id.to_owned())
                }
            }
        }
        Some(other) => return Err(format!("workspace が正しくありません: {other}")),
    }
    if let Some(sort) = str_arg(args, "sort") {
        q.sort = parse_in(&SORTS, sort, "sort")?;
    }
    if let Some(desc) = bool_arg(args, "descending")? {
        q.descending = desc;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_of_a_table_are_listed_in_order() {
        assert_eq!(
            names(&[("q7xk2mvp", 1), ("r4tn8wzc", 2)]),
            ["q7xk2mvp", "r4tn8wzc"]
        );
    }

    #[test]
    fn a_list_is_narrowed_to_a_known_person() {
        let mut query = ListQuery::default();
        let args = json!({"assignee": "q7xk2mvp"});
        arrange_list(&mut query, &args, &["q7xk2mvp"], &[], &[]).unwrap();
        assert_eq!(query.assignee, AssigneeFilter::Person("q7xk2mvp".into()));
    }
}
