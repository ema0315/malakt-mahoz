use gpui_kit::*;
use serde_json::{json, Value};

use malakt_mobile::link::host::Line;
use std::time::Duration;

use crate::{ai, catch, pr_times};

const PR_LOOK: Duration = Duration::from_millis(100);

const AI: [&str; 8] = [
    "AiAutoRun",
    "AiArrange",
    "AiTrack",
    "AiBrowserLinks",
    "AiSlackBrowser",
    "AiWatch",
    "AiWatchMinutes",
    "AiWatchInstruction",
];
const CAUGHT: [&str; 2] = ["AiCatchOs", "AiCatchBrowser"];
const NOT_HERE: &str = "この PC では OS の通知を受け取れません";
const UNREAD: &str = "設定を確認してください";

pub(super) fn takes(ask: &Value) -> bool {
    let key = ask["key"].as_str().unwrap_or_default();
    ask["act"] == "put" && ask["kind"] == "settings" && (AI.contains(&key) || CAUGHT.contains(&key))
}

fn on(value: &Value) -> Result<bool, String> {
    match value {
        Value::Bool(on) => Ok(*on),
        value => value
            .as_str()
            .and_then(|text| text.parse().ok())
            .ok_or_else(|| UNREAD.to_owned()),
    }
}

pub(super) fn turn(ask: &Value, cx: &mut App) -> Result<Value, String> {
    let key = ask["key"].as_str().unwrap_or_default();
    if CAUGHT.contains(&key) {
        return listen(key, on(&ask["value"])?, cx);
    }
    let value = &ask["value"];
    ai::shared(cx).update(cx, |ai, cx| {
        match key {
            "AiAutoRun" => ai.set_auto_run(on(value)?, cx),
            "AiArrange" => ai.set_arrange(on(value)?, cx),
            "AiTrack" => ai.set_track(on(value)?, cx),
            "AiBrowserLinks" => ai.set_browser_links(on(value)?, cx),
            "AiSlackBrowser" => ai.set_slack_browser(on(value)?, cx),
            _ => {
                let mut watch = ai.watch.clone();
                match key {
                    "AiWatch" => watch.enabled = on(value)?,
                    "AiWatchMinutes" => {
                        let minutes = value.as_str().and_then(|text| text.parse().ok());
                        watch.minutes = minutes.ok_or(UNREAD)?;
                    }
                    _ => watch.instruction = value.as_str().unwrap_or_default().trim().to_owned(),
                }
                ai.set_watch(watch.clone(), cx);
                if ai.watch != watch {
                    let why = ai.error.as_ref().map(ToString::to_string);
                    return Err(why.unwrap_or_else(|| UNREAD.into()));
                }
                return Ok(json!({}));
            }
        }
        let now = match key {
            "AiAutoRun" => ai.auto_run,
            "AiArrange" => ai.arrange,
            "AiTrack" => ai.track,
            "AiBrowserLinks" => ai.browser_links,
            _ => ai.slack_browser,
        };
        if now != on(value)? {
            let why = ai.error.as_ref().map(ToString::to_string);
            return Err(why.unwrap_or_else(|| UNREAD.into()));
        }
        Ok(json!({}))
    })
}

fn listen(key: &str, on: bool, cx: &mut App) -> Result<Value, String> {
    catch::shared(cx).update(cx, |catcher, cx| {
        let os = key == "AiCatchOs";
        catcher.act(
            match os {
                true => catch::Cmd::SetOs { on },
                false => catch::Cmd::SetBrowser { on },
            },
            cx,
        );
        let now = if os { catcher.os } else { catcher.browser };
        if now != on {
            let why = catcher.error.as_ref().map(ToString::to_string);
            return Err(why.unwrap_or_else(|| NOT_HERE.into()));
        }
        Ok(json!({}))
    })
}

pub(super) fn check(cx: &mut App) -> Result<Value, String> {
    let started = ai::shared(cx).update(cx, |ai, cx| ai.check_github(cx));
    match started {
        true => Ok(Value::Null),
        false => Err("PC が確認しています".into()),
    }
}

pub(super) fn read_pr(line: Line, ask: Value, cx: &mut App) {
    pr_times::read_now(
        ask["task"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_owned),
        cx,
    );
    cx.spawn(async move |cx| {
        while cx.update(pr_times::running) {
            cx.background_executor().timer(PR_LOOK).await;
        }
        let error = cx.update(|cx| crate::db::shared(cx).read(cx).pr_error.clone());
        let said = match error {
            Some((_, why)) => Err(why),
            None => Ok(json!({"changed": true})),
        };
        line.answer(&ask, said);
    })
    .detach();
}
