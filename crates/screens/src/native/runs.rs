use super::{lock, Store, Value, Values};
use anyhow::{anyhow, Result};
pub use malakt_ai::runs::{all, title};
use malakt_ai::runs::{record, save};
use malakt_words::say;
use serde_json::json;

pub const EXPECT_CATCH: &str = "expect.catch";
pub const EXPECT_WATCH: &str = "expect.watch";

fn named(s: &Store, ids: &[String]) -> Vec<Value> {
    let tasks = ids.iter().filter_map(|id| s.task(id).ok());
    tasks
        .map(|task| json!({"id": task.id, "title": task.title}))
        .collect()
}

pub fn failed(s: &mut Store, kind: &str, tasks: &[String], why: &str) -> Result<()> {
    let tasks = named(s, tasks);
    Ok(record(s, kind, &tasks, Err(why.to_owned()))?)
}

pub fn done(s: &mut Store, kind: &str, tasks: &[String], items: Vec<Value>) -> Result<()> {
    let tasks = named(s, tasks);
    Ok(record(s, kind, &tasks, Ok(items))?)
}

pub fn seen(s: &mut Store, id: &str) -> Result<Value> {
    let run = lock::write_while_unlocked(s, |s| {
        let mut runs = all(s)?;
        let run = runs.iter_mut().find(|run| run["id"] == id);
        let run = run.ok_or_else(|| super::invalid(say!("実行が見つかりません")))?;
        run["seen"] = json!(true);
        let run = run.clone();
        save(s, runs)?;
        Ok(run)
    })?;
    Ok(run)
}

pub fn again(s: &mut Store, id: &str) -> Result<Value> {
    let run = seen(s, id)?;
    match run["kind"].as_str() {
        Some("catch") => {
            s.retry_catches()?;
        }
        Some("repeat") => {
            for task in run["tasks"].as_array().into_iter().flatten() {
                let title = task["title"].as_str().unwrap_or_default();
                if !s.retry_repeat_ai(task["id"].as_str().unwrap_or_default())? {
                    return Err(anyhow!(say!(
                        "「{title}」の AI への指示は、もう残っていません",
                        title
                    )));
                }
            }
        }
        _ => {}
    }
    Ok(json!({"kind": run["kind"], "tasks": run["tasks"]}))
}

pub fn waiting(s: &Store) -> malakt_core::Result<Value> {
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

pub fn ended(chat: &Value) -> Result<Vec<Value>> {
    match chat["failed"].as_str() {
        Some(why) => Err(anyhow!("{why}")),
        None => Ok(said(chat)),
    }
}

pub fn repeat(
    s: &mut Store,
    ask: impl FnOnce(&mut Store, String) -> Result<Value>,
) -> Result<Value> {
    let commands = super::talk::commands(s)?;
    let ran = malakt_ai::runs::repeat(s, commands, |s, message| {
        let ended = ask(s, message).and_then(|chat| ended(&chat));
        ended.map_err(|why| why.to_string())
    })?;
    Ok(if ran {
        json!({"changed": true})
    } else {
        json!({})
    })
}

pub fn caught(
    s: &mut Store,
    mut values: Values,
    ask: impl FnOnce(&mut Store, Values, String) -> Result<Value>,
) -> Result<Value> {
    let Some(job) = s.take_catch()? else {
        return Ok(json!({}));
    };
    values.insert(EXPECT_CATCH.into(), job.prompt.clone());
    let end = ask(s, values, malakt_core::catch::prompt(&job)).and_then(|chat| ended(&chat));
    let end = malakt_ai::runs::caught(s, &job, end.map_err(|why| why.to_string()))?;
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
        repeat(&mut s, |_, _| Err(anyhow!("接続できません\nh8mk45"))).unwrap();
        assert_eq!(waiting(&s).unwrap()["repeat"], Value::Null);
        let failed = shown(&mut s).remove(0);
        assert_eq!(failed["title"], "定期実行: w4n9zt");
        let reason = failed["reason"].as_str().unwrap();
        assert!(reason.contains("w4n9zt") && reason.ends_with("接続できません"));
        assert_eq!(failed["detail"], format!("{reason}\nh8mk45"));
        assert_eq!(
            (&failed["failed"], &failed["seen"]),
            (&json!(true), &json!(false))
        );
        again(&mut s, failed["id"].as_str().unwrap()).unwrap();
        assert_eq!(shown(&mut s)[0]["seen"], true);
        repeat(&mut s, |_, asked| {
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
        let reason = failed["reason"].as_str().unwrap();
        assert!(reason.contains("p2syj7") && reason.contains("v8kq3m"));
        assert!(reason.ends_with("接続できません"), "{reason}");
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
        repeat(&mut s, |_, _| {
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
