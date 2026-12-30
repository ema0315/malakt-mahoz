use anyhow::{bail, ensure, Context, Result};
use malakt_ai::{
    provider::Effort,
    view_args::{arrange_list, bool_arg},
};
use malakt_core::{
    lock::{LockedNotices, AUTO_CHOICES},
    view::{AssigneeFilter, ListQuery, Priority, Sort, TimeFilter},
    Scope, Store,
};
use serde_json::{json, Value};

use malakt_screens::native::services;

pub(super) const STOCK_ICON: &str = "folder";
pub(super) const LOCKS: [(&str, &str); 3] = [
    ("auto_lock_minutes", "AutoLock"),
    ("locked_notices", "LockedNotices"),
    ("lock_screen_bot", "LockBot"),
];

pub(super) fn list(s: &Store, args: &Value) -> Result<Value> {
    let refused = anyhow::Error::msg;
    let people = s.people()?;
    let people: Vec<&str> = people.iter().map(|p| p.id.as_str()).collect();
    let mut q = ListQuery::default();
    let workspaces = s.workspaces()?;
    let workspaces: Vec<&str> = workspaces.iter().map(|w| w.id.as_str()).collect();
    arrange_list(
        &mut q,
        args,
        &people,
        &s.categories(Scope::All)?,
        &workspaces,
    )
    .map_err(refused)?;
    let cleared = bool_arg(args, "clear_filters").map_err(refused)? == Some(true);
    let mine = bool_arg(args, "home_mine_only").map_err(refused)?;
    let assignee = match &q.assignee {
        AssigneeFilter::All => "",
        AssigneeFilter::Me => "me",
        AssigneeFilter::Unassigned => "none",
        AssigneeFilter::Person(id) => id,
    };
    let sort = Sort::ALL.iter().position(|sort| *sort == q.sort);
    let time = q
        .time
        .and_then(|time| TimeFilter::ALL.iter().position(|t| *t == time));
    let mut set = json!({});
    for (arg, key, filters, value) in [
        ("tab", "tab", false, args["tab"].clone()),
        ("query", "q", true, json!(q.q)),
        (
            "status",
            "status",
            true,
            json!(q.status.map_or("", |status| status.as_str())),
        ),
        ("assignee", "assignee", true, json!(assignee)),
        (
            "priority",
            "priority",
            true,
            json!(q.priority.map(Priority::value)),
        ),
        ("category", "label", true, json!(q.category)),
        ("time", "time", true, json!(time)),
        ("workspace", "workspace", true, json!(q.workspace.as_str())),
        ("sort", "sort", false, json!(sort)),
        ("descending", "descending", false, json!(q.descending)),
    ] {
        if args.get(arg).is_some() || (cleared && filters) {
            set[key] = value;
        }
    }
    if cleared {
        set["role"] = json!("");
    }
    ensure!(
        set != json!({}) || mine.is_some(),
        "変えるものを選んでください"
    );
    Ok(json!({"changed":true,"go":{"go":"arrange","set":set,"mine":mine}}))
}

pub(super) fn dialog(s: &Store, args: &Value) -> Result<Value> {
    let text = |key: &str| args[key].as_str().unwrap_or_default();
    let name = text("name");
    let id = match name {
        "notices" | "keys" | "artifacts" => String::new(),
        "history" if text("task_id").is_empty() => String::new(),
        "workspace_settings" | "workspace_icon" => s.workspace(text("workspace_id"))?.id,
        "history" | "ticket" => s.task(text("task_id"))?.id,
        _ => bail!("name が正しくありません: {name}"),
    };
    Ok(json!({"opened":name,"go":{"go":"dialog","name":name,"id":id}}))
}

pub(super) fn lock(s: &mut Store, args: &Value) -> Result<Value> {
    let asked = |on: bool| json!({"asked":"端末の認証が出ます。通ると変わります","go":{"go":"lock_switch","on":on}});
    Ok(match args["action"].as_str().unwrap_or_default() {
        "lock_now" => json!({"asked":"ロックが有効なら、ロックします","go":{"go":"lock"}}),
        "enable" => asked(true),
        "disable" => asked(false),
        "set_options" => {
            let mut chosen = json!({});
            if let Some(minutes) = args["auto_lock_minutes"].as_u64() {
                let known = AUTO_CHOICES.iter().any(|m| u64::from(*m) == minutes);
                ensure!(
                    known || minutes == 0,
                    "auto_lock_minutes は {AUTO_CHOICES:?} か 0 です"
                );
                let minutes = Some(minutes).filter(|minutes| *minutes > 0);
                chosen["auto_lock_minutes"] = json!(minutes);
            }
            if let Some(code) = args["locked_notices"].as_str() {
                LockedNotices::parse(code)
                    .context("locked_notices は title / hidden のどれかです")?;
                chosen["locked_notices"] = json!(code);
            }
            if let Some(shows) = args["lock_screen_bot"].as_bool() {
                chosen["lock_screen_bot"] = json!(shows);
            }
            ensure!(chosen != json!({}), "変えるものを選んでください");
            super::change(s, &LOCKS, &chosen)?;
            super::values(s, &LOCKS)?
        }
        other => bail!("action が正しくありません: {other}"),
    })
}

pub(super) fn seat(s: &Store, args: &Value) -> Result<Option<Value>> {
    let text = |key: &str| args[key].as_str().map(str::trim);
    let mut go = json!({"go":"mind"});
    if let Some(wanted) = text("provider") {
        let all = services::listed(s)?;
        let all = all.as_array().cloned().unwrap_or_default();
        let plain = wanted.to_lowercase();
        let id = plain.replace([' ', '-'], "_");
        let found = all.iter().find(|row| {
            let part = |key: &str| row[key].as_str().unwrap_or_default().to_lowercase();
            part("id").replace('-', "_") == id || part("name") == plain
        });
        let ids: Vec<&str> = all.iter().filter_map(|row| row["id"].as_str()).collect();
        let found = found
            .with_context(|| format!("provider は {} のどれかです: {wanted}", ids.join(" / ")))?;
        go["provider"] = found["id"].clone();
    }
    if let Some(model) = text("model") {
        ensure!(!model.is_empty(), "model が空です");
        go["model"] = json!(model);
    }
    if let Some(effort) = text("effort") {
        go["effort"] = json!(Effort::read(effort).as_str());
    }
    Ok((go != json!({"go":"mind"})).then_some(go))
}
