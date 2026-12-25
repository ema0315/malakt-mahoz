use super::{lock, Store, Value, Values};
use anyhow::{anyhow, Result};
use malakt_core::{new_id, now_ms};
use serde_json::json;

const SAVED: &str = "ai.runs";
const NO_COMMANDS: &str = "質問せずに最後まで実行してください。削除はできません。";

pub fn title(kind: &str, tasks: &[&str]) -> String {
    let label = match kind {
        "track" => "コメントからの更新",
        "watch" => "定期チェック",
        "repeat" => "定期実行",
        "catch" => "外部通知",
        _ => "タスクの整理",
    };
    match tasks {
        [] => label.to_owned(),
        tasks => format!("{label}: {}", tasks.join("、")),
    }
}

pub(crate) fn all(s: &Store) -> malakt_core::Result<Vec<Value>> {
    let saved = s.setting(SAVED)?;
    Ok(saved
        .and_then(|runs| serde_json::from_str(&runs).ok())
        .unwrap_or_default())
}

fn save(s: &mut Store, runs: Vec<Value>) -> malakt_core::Result<()> {
    s.set_setting(SAVED, Some(&Value::Array(runs).to_string()))
}

fn record(s: &mut Store, kind: &str, tasks: &[Value], end: Result<Vec<Value>>) -> Result<()> {
    let (items, full) = match end {
        Ok(items) => (items, String::new()),
        Err(why) => (Vec::new(), why.to_string()),
    };
    if items.is_empty() && full.is_empty() && tasks.is_empty() {
        return Ok(());
    }
    let error = (!full.is_empty()).then(|| malakt_ai::brief(&full));
    let run = json!({
        "id": new_id(), "kind": kind, "tasks": tasks, "at": now_ms(), "error": error,
        "detail": full, "seen": error.is_none(), "items": items,
    });
    let same = |old: &Value| {
        ["kind", "tasks", "detail", "seen"]
            .iter()
            .all(|key| old[key] == run[key])
    };
    lock::write_while_unlocked(s, |s| {
        let mut runs = all(s)?;
        match runs.last_mut().filter(|old| error.is_some() && same(old)) {
            Some(old) => old["at"] = run["at"].clone(),
            None => runs.push(run.clone()),
        }
        save(s, runs)
    })?;
    Ok(())
}

fn named(s: &Store, ids: &[String]) -> Vec<Value> {
    let tasks = ids.iter().filter_map(|id| s.task(id).ok());
    tasks
        .map(|task| json!({"id": task.id, "title": task.title}))
        .collect()
}

pub(super) fn failed(s: &mut Store, kind: &str, tasks: &[String], why: &str) -> Result<()> {
    let tasks = named(s, tasks);
    record(s, kind, &tasks, Err(anyhow!("{why}")))
}

pub(super) fn done(s: &mut Store, kind: &str, tasks: &[String], items: Vec<Value>) -> Result<()> {
    let tasks = named(s, tasks);
    record(s, kind, &tasks, Ok(items))
}

pub(super) fn seen(s: &mut Store, id: &str) -> Result<Value> {
    let run = lock::write_while_unlocked(s, |s| {
        let mut runs = all(s)?;
        let run = runs.iter_mut().find(|run| run["id"] == id);
        let run = run.ok_or_else(|| super::invalid("実行が見つかりません"))?;
        run["seen"] = json!(true);
        let run = run.clone();
        save(s, runs)?;
        Ok(run)
    })?;
    Ok(run)
}

pub(super) fn again(s: &mut Store, id: &str) -> Result<Value> {
    let run = seen(s, id)?;
    match run["kind"].as_str() {
        Some("catch") => {
            s.retry_catches()?;
        }
        Some("repeat") => {
            for task in run["tasks"].as_array().into_iter().flatten() {
                let title = task["title"].as_str().unwrap_or_default();
                if !s.retry_repeat_ai(task["id"].as_str().unwrap_or_default())? {
                    return Err(anyhow!("「{title}」の AI への指示は、もう残っていません"));
                }
            }
        }
        _ => {}
    }
    Ok(json!({"kind": run["kind"], "tasks": run["tasks"]}))
}

pub(super) fn waiting(s: &Store) -> malakt_core::Result<Value> {
    let repeat = s.repeat_ai_jobs()?.into_iter().find(|job| !job.failed);
    let caught = s.catch_jobs()?.iter().any(|job| !job.failed);
    Ok(json!({
        "repeat": repeat.map(|job| json!({
            "title": title("repeat", &[&job.title]), "task": job.task_id,
        })),
        "catch": caught.then(|| json!({"title": title("catch", &[])})),
    }))
}

fn said(chat: &Value) -> Vec<Value> {
    let items = chat["history"].as_array().into_iter().flatten();
    items.filter(|item| item["k"] != "user").cloned().collect()
}

pub(super) fn ended(chat: &Value) -> Result<Vec<Value>> {
    match chat["failed"].as_str() {
        Some(why) => Err(anyhow!("{why}")),
        None => Ok(said(chat)),
    }
}

fn repeat_prompt(job: &malakt_core::repeat::AiJob) -> String {
    format!(
        "（アプリの定期実行からの自動のメッセージです）\n\
         繰り返しのタスク「{title}」（id: {id}）の新しい回を、アプリが作りました。\
         次の指示を実行して、結果をこのタスクにコメントしてください。{NO_COMMANDS}\n\n\
         指示: {prompt}\n",
        title = job.title,
        id = job.task_id,
        prompt = job.prompt,
    )
}

pub(super) fn repeat(
    s: &mut Store,
    values: Values,
    ask: impl FnOnce(&mut Store, Values, String) -> Result<Value>,
) -> Result<Value> {
    let Some(job) = s.take_repeat_ai()? else {
        return Ok(json!({}));
    };
    let end = ask(s, values, repeat_prompt(&job)).and_then(|chat| ended(&chat));
    match &end {
        Ok(_) => s.finish_repeat_ai(&job.task_id)?,
        Err(_) => s.fail_repeat_ai(&job.task_id, &job.prompt)?,
    }
    let end = end.map_err(|why| anyhow!("「{}」の定期実行: {why}", job.title));
    let tasks = [json!({"id": job.task_id, "title": job.title})];
    record(s, "repeat", &tasks, end)?;
    Ok(json!({"changed": true}))
}

pub(super) fn caught(
    s: &mut Store,
    values: Values,
    ask: impl FnOnce(&mut Store, Values, String) -> Result<Value>,
) -> Result<Value> {
    let Some(job) = s.take_catch()? else {
        return Ok(json!({}));
    };
    let end = ask(s, values, malakt_core::catch::prompt(&job)).and_then(|chat| ended(&chat));
    if end.is_ok() {
        s.finish_catch(&job.id)?;
    }
    let end = end.map_err(|why| {
        anyhow!(
            "外部通知のルール「{}」（{}）: {why}",
            job.rule,
            job.caught.app
        )
    });
    record(s, "catch", &[], end)?;
    Ok(json!({"changed": true}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::View;
    use malakt_core::{
        catch::{CatchPatch, Caught, Source},
        repeat::Rule,
        TaskDraft,
    };

    const CAT: &str = "吾輩は猫である。";

    fn shown(s: &mut Store) -> Vec<Value> {
        let shown = View::Runs.read(s).unwrap();
        shown["rows"].as_array().unwrap().clone()
    }

    fn chat(said: &str) -> Value {
        json!({"history": [{"k": "user", "t": "q7xk2m"}, {"k": "assistant", "t": said}]})
    }

    #[test]
    fn what_a_repeated_task_asks_of_the_bot_is_done_once_and_kept_in_the_runs() {
        let mut s = Store::open_in_memory().unwrap();
        let task = s.create_task(None, &TaskDraft::titled("w4n9zt")).unwrap();
        let start = "2026-11-27 12:00";
        s.set_repeat(&task.id, Some(&Rule::weekly("2026-11-30")), start)
            .unwrap();
        s.set_repeat_ai(&task.id, CAT, start).unwrap();
        assert_eq!(waiting(&s).unwrap()["repeat"], Value::Null);
        s.sweep_repeats("2026-12-07 08:00").unwrap();
        assert_eq!(waiting(&s).unwrap()["repeat"]["title"], "定期実行: w4n9zt");
        repeat(&mut s, Values::new(), |_, _, _| {
            Err(anyhow!("接続できません\nh8mk45"))
        })
        .unwrap();
        assert_eq!(waiting(&s).unwrap()["repeat"], Value::Null);
        let failed = shown(&mut s).remove(0);
        assert_eq!(failed["title"], "定期実行: w4n9zt");
        assert_eq!(failed["reason"], "「w4n9zt」の定期実行: 接続できません");
        assert_eq!(
            failed["detail"],
            "「w4n9zt」の定期実行: 接続できません\nh8mk45"
        );
        assert_eq!(
            (&failed["failed"], &failed["seen"]),
            (&json!(true), &json!(false))
        );
        again(&mut s, failed["id"].as_str().unwrap()).unwrap();
        assert_eq!(shown(&mut s)[0]["seen"], true);
        repeat(&mut s, Values::new(), |_, _, asked| {
            assert!(asked.contains(CAT) && asked.contains("w4n9zt"));
            Ok(chat("名前はまだ無い。"))
        })
        .unwrap();
        let rows = shown(&mut s);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["failed"], false);
        assert_eq!(
            rows[0]["lines"],
            json!([{"text": "名前はまだ無い。", "look": ""}])
        );
        assert!(s.task(rows[0]["task"].as_str().unwrap()).is_ok());
        assert!(s.repeat_ai_jobs().unwrap().is_empty());
    }

    #[test]
    fn a_notice_that_fits_a_rule_is_given_to_the_bot() {
        let mut s = Store::open_in_memory().unwrap();
        let rule = s.create_catch_rule("p2syj7").unwrap();
        s.update_catch_rule(
            &rule.id,
            &CatchPatch {
                prompt: Some(CAT.into()),
                ..Default::default()
            },
        )
        .unwrap();
        let rule = s.catch_rules().unwrap().remove(0);
        let caught_one = Caught {
            source: Source::Os,
            app: "v8kq3m".into(),
            title: "m9z4q".into(),
            body: "どこで生れたか".into(),
        };
        s.push_catch(&rule, &caught_one).unwrap();
        assert_eq!(waiting(&s).unwrap()["catch"]["title"], "外部通知");
        caught(&mut s, Values::new(), |_, _, asked| {
            assert!(asked.contains(CAT) && asked.contains("どこで生れたか"));
            Err(anyhow!("接続できません"))
        })
        .unwrap();
        let failed = shown(&mut s).remove(0);
        assert_eq!(
            failed["reason"],
            "外部通知のルール「p2syj7」（v8kq3m）: 接続できません"
        );
        again(&mut s, failed["id"].as_str().unwrap()).unwrap();
        caught(&mut s, Values::new(), |_, _, _| Ok(chat(CAT))).unwrap();
        assert!(s.catch_jobs().unwrap().is_empty());
        assert_eq!(shown(&mut s)[0]["lines"][0]["text"], CAT);
    }

    #[test]
    fn a_check_that_keeps_failing_is_one_run_until_it_is_seen() {
        let mut s = Store::open_in_memory().unwrap();
        for _ in 0..3 {
            failed(&mut s, "watch", &[], "接続できません").unwrap();
        }
        let rows = shown(&mut s);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["title"], "定期チェック");
        seen(&mut s, rows[0]["id"].as_str().unwrap()).unwrap();
        assert_eq!(shown(&mut s)[0]["seen"], true);
        failed(&mut s, "watch", &[], "接続できません").unwrap();
        assert_eq!(shown(&mut s).len(), 2);
    }

    #[test]
    fn a_run_that_broke_off_midway_waits_to_be_tried_again() {
        let mut s = Store::open_in_memory().unwrap();
        let task = s.create_task(None, &TaskDraft::titled("w4n9zt")).unwrap();
        let start = "2026-11-27 12:00";
        s.set_repeat(&task.id, Some(&Rule::weekly("2026-11-30")), start)
            .unwrap();
        s.set_repeat_ai(&task.id, CAT, start).unwrap();
        s.sweep_repeats("2026-12-07 08:00").unwrap();
        repeat(&mut s, Values::new(), |_, _, _| {
            let mut chat = chat(CAT);
            chat["failed"] = json!("h8mk45");
            Ok(chat)
        })
        .unwrap();
        assert!(s.repeat_ai_jobs().unwrap()[0].failed);
        assert_eq!(shown(&mut s)[0]["reason"], "「w4n9zt」の定期実行: h8mk45");
    }

    #[test]
    fn runs_that_end_at_the_same_time_are_all_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x6r82k");
        Store::open(&path).unwrap();
        let ends = |kind: &'static str| {
            let path = path.clone();
            std::thread::spawn(move || {
                let mut s = Store::open(path).unwrap();
                for at in 0..10 {
                    done(&mut s, kind, &[], vec![json!({"k": "assistant", "t": at})]).unwrap();
                }
            })
        };
        for one in [ends("arrange"), ends("track")] {
            one.join().unwrap();
        }
        assert_eq!(all(&Store::open(&path).unwrap()).unwrap().len(), 20);
    }
}
