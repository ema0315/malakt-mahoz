use super::{Ctx, Result};
use crate::native::runs;
use malakt_core::{now_ms, view};
use malakt_words::say;
use serde_json::{json, Value};

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}

fn names(item: &Value, key: &str) -> String {
    let named = list(item, key).iter();
    named
        .map(|one| {
            say!(
                "「{name}」",
                name = one["name"].as_str().unwrap_or_default()
            )
        })
        .collect()
}

fn talk(run: &Value) -> String {
    let text = |key: &str| run[key].as_str().unwrap_or_default();
    say!("{agent} の会話: {id}", agent = text("cli"), id = text("id"))
}

fn line(item: &Value, explained: bool) -> Option<Value> {
    let text = item["t"].as_str().unwrap_or_default();
    let (text, look) = match item["k"].as_str()? {
        "tool" => match item["d"].as_str() {
            Some(why) => (format!("{text}: {why}"), "quiet"),
            None => (text.to_owned(), "quiet"),
        },
        "error" if explained => return None,
        "error" => (malakt_ai::brief(text).to_owned(), "danger"),
        "user" | "assistant" | "notice" => (text.to_owned(), ""),
        "agent" | "talk" => (talk(&item["run"]), "quiet"),
        "agents" => {
            let count = list(item, "jobs").len();
            (
                say!("エージェントに並列で頼んだ作業: {n} 件", n = count),
                "quiet",
            )
        }
        "choices" => {
            let options = list(item, "c").iter().filter_map(Value::as_str);
            (options.collect::<Vec<_>>().join(" / "), "quiet")
        }
        "refs" => (names(item, "refs"), ""),
        "files" => (names(item, "f"), ""),
        _ => return None,
    };
    Some(json!({"text": text, "look": look}))
}

pub fn runs(ctx: &Ctx<'_>) -> Result<Value> {
    Ok(json!({"rows": rows(ctx, None)?}))
}

pub fn of_task(ctx: &Ctx<'_>, id: &str) -> Result<Vec<Value>> {
    rows(ctx, Some(id))
}

fn rows(ctx: &Ctx<'_>, only: Option<&str>) -> Result<Vec<Value>> {
    let now = now_ms();
    let saved = runs::all(ctx.s)?;
    let rows: Vec<Value> = saved
        .iter()
        .rev()
        .filter(|run| {
            only.is_none_or(|id| list(run, "tasks").iter().any(|task| task["id"] == id))
        })
        .map(|run| {
            let tasks = list(run, "tasks");
            let titles = tasks.iter().filter(|_| only.is_none());
            let titles: Vec<&str> = titles.filter_map(|t| t["title"].as_str()).collect();
            let reason = run["error"].as_str().unwrap_or_default();
            let detail = run["detail"].as_str().unwrap_or_default();
            let items = list(run, "items").iter();
            json!({
                "id": run["id"], "title": runs::title(run["kind"].as_str().unwrap_or_default(), &titles),
                "failed": !reason.is_empty(), "seen": run["seen"], "reason": reason,
                "detail": if detail.is_empty() { reason } else { detail },
                "lines": items.filter_map(|item| line(item, !reason.is_empty())).collect::<Vec<_>>(),
                "task": tasks.first().filter(|_| only.is_none()).map(|task| &task["id"]),
                "time": view::format_relative(run["at"].as_i64().unwrap_or(now), now),
            })
        })
        .collect();
    Ok(rows)
}
