use malakt_core::catch::CatchJob;
use malakt_core::{lock, new_id, now_ms, Result, Store};
use malakt_words::say;
use serde_json::{json, Value};

const SAVED: &str = "ai.runs";
const HELD: &str = "ai.runs.held";

pub fn title(kind: &str, tasks: &[&str]) -> String {
    let label = match kind {
        "track" => say!("コメントからの更新"),
        "watch" => say!("定期チェック"),
        "repeat" => say!("定期実行"),
        "catch" => say!("外部通知"),
        _ => say!("タスクの整理"),
    };
    match tasks {
        [] => label.to_owned(),
        tasks => format!("{label}: {}", tasks.join(say!("、"))),
    }
}

pub fn all(s: &Store) -> Result<Vec<Value>> {
    let saved = s.setting(SAVED)?;
    Ok(saved
        .and_then(|runs| serde_json::from_str(&runs).ok())
        .unwrap_or_default())
}

pub fn save(s: &mut Store, runs: Vec<Value>) -> Result<()> {
    s.set_setting(SAVED, Some(&Value::Array(runs).to_string()))
}

type End = std::result::Result<Vec<Value>, String>;

fn made(kind: &str, tasks: &[Value], end: End) -> Option<Value> {
    let (items, full) = match end {
        Ok(items) => (items, String::new()),
        Err(why) => (Vec::new(), why),
    };
    if items.is_empty() && full.is_empty() && tasks.is_empty() {
        return None;
    }
    let error = (!full.is_empty()).then(|| crate::brief(&full));
    Some(json!({
        "id": new_id(), "kind": kind, "tasks": tasks, "at": now_ms(), "error": error,
        "detail": full, "seen": error.is_none(), "items": items,
    }))
}

fn add(s: &mut Store, run: &Value) -> Result<()> {
    let same = |old: &Value| {
        ["kind", "tasks", "detail", "seen"]
            .iter()
            .all(|key| old[key] == run[key])
    };
    let mut runs = all(s)?;
    let failed = !run["error"].is_null();
    match runs.last_mut().filter(|old| failed && same(old)) {
        Some(old) => old["at"] = run["at"].clone(),
        None => runs.push(run.clone()),
    }
    save(s, runs)
}

pub fn record(s: &mut Store, kind: &str, tasks: &[Value], end: End) -> Result<()> {
    match made(kind, tasks, end) {
        Some(run) => lock::write_together(s, |s| add(s, &run)),
        None => Ok(()),
    }
}

fn held(s: &Store) -> Result<Vec<Value>> {
    let held = s.setting(HELD)?;
    let held = held.map(|runs| serde_json::from_str(&runs)).transpose()?;
    Ok(held.unwrap_or_default())
}

pub fn hold(s: &mut Store, kind: &str, tasks: &[Value], end: End) -> Result<()> {
    let Some(run) = made(kind, tasks, end) else {
        return Ok(());
    };
    lock::write_together(s, |s| {
        let mut runs = held(s)?;
        runs.push(run);
        s.set_setting(HELD, Some(&Value::Array(runs).to_string()))
    })
}

pub fn release(s: &mut Store) -> Result<()> {
    if s.setting(HELD)?.is_none() {
        return Ok(());
    }
    lock::write_together(s, |s| {
        for run in held(s)? {
            add(s, &run)?;
        }
        s.set_setting(HELD, None)
    })
}

pub fn caught(
    s: &mut Store,
    job: &CatchJob,
    end: std::result::Result<Vec<Value>, String>,
) -> Result<std::result::Result<Vec<Value>, String>> {
    if end.is_ok() {
        s.finish_catch(&job.id)?;
    }
    Ok(end.map_err(|why| job.failure(&why)))
}

pub fn repeat(
    s: &mut Store,
    commands: bool,
    ask: impl FnOnce(&mut Store, String) -> std::result::Result<Vec<Value>, String>,
) -> Result<bool> {
    let Some(job) = s.take_repeat_ai()? else {
        return Ok(false);
    };
    let end = ask(s, job.message(commands));
    match &end {
        Ok(_) => s.finish_repeat_ai(&job.task_id)?,
        Err(_) => s.fail_repeat_ai(&job.task_id, &job.prompt)?,
    }
    let end = end.map_err(|why| say!("「{title}」の定期実行: {why}", title = job.title, why));
    let tasks = [json!({"id": job.task_id, "title": job.title})];
    record(s, "repeat", &tasks, end)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_core::{repeat::Rule, TaskDraft};

    #[test]
    fn a_repeat_is_asked_once_and_its_end_is_kept_even_while_locked() {
        let mut s = Store::open_in_memory().unwrap();
        let task = s.create_task(None, &TaskDraft::titled("w4n9zt")).unwrap();
        let start = "2026-11-27 12:00";
        s.set_repeat(&task.id, Some(&Rule::weekly("2026-11-30")), start)
            .unwrap();
        s.set_repeat_ai(&task.id, "吾輩は猫である。", start)
            .unwrap();
        s.sweep_repeats("2026-12-07 08:00").unwrap();
        lock::enable(&mut s).unwrap();
        lock::mark_closed(&mut s).unwrap();
        let ran = repeat(&mut s, false, |_, message| {
            assert!(message.contains("吾輩は猫である。"));
            Ok(vec![json!({"k": "assistant", "t": "名前はまだ無い。"})])
        });
        assert!(ran.unwrap());
        assert!(!repeat(&mut s, false, |_, _| unreachable!()).unwrap());
        let runs = all(&s).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0]["tasks"][0]["title"], "w4n9zt");
        assert_eq!(runs[0]["items"][0]["t"], "名前はまだ無い。");
    }
}
