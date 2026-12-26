use gpui_kit::*;
use malakt_ai::settings_patch::SettingsPatch;
use malakt_core::settings::{AUTO_RUN, CATCH_BROWSER, CATCH_OS};
use malakt_words::{mark, say, tell};
use serde_json::{json, Value};

use malakt_link::host::Line;
use std::time::Duration;

use crate::{ai, catch, pr_times};

const PR_LOOK: Duration = Duration::from_millis(100);

const NOT_HERE: &str = mark!("この PC では OS の通知を受け取れません");
const UNREAD: &str = mark!("設定を確認してください");

pub(super) fn takes(ask: &Value) -> bool {
    let key = ask["key"].as_str().unwrap_or_default();
    ask["act"] == "put" && ask["kind"] == "settings" && SettingsPatch::has_row(key)
}

pub(super) fn turn(ask: &Value, cx: &mut App) -> Result<Value, String> {
    let key = ask["key"].as_str().unwrap_or_default();
    let patch = SettingsPatch::from_row(key, &ask["value"]).ok_or(tell(UNREAD))?;
    for (switch, os) in [(CATCH_OS, true), (CATCH_BROWSER, false)] {
        if let Some(on) = patch.on(switch) {
            return listen(os, on, cx);
        }
    }
    ai::shared(cx).update(cx, |ai, cx| {
        ai.put_settings(&patch, cx);
        if let Some(on) = patch.on(AUTO_RUN) {
            ai.set_auto_run(on, cx);
        }
        if !ai.holds_settings(&patch) {
            let why = ai.error.as_ref().map(ToString::to_string);
            return Err(why.unwrap_or_else(|| tell(UNREAD).into()));
        }
        Ok(json!({}))
    })
}

fn listen(os: bool, on: bool, cx: &mut App) -> Result<Value, String> {
    catch::shared(cx).update(cx, |catcher, cx| {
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
            return Err(why.unwrap_or_else(|| tell(NOT_HERE).into()));
        }
        Ok(json!({}))
    })
}

pub(super) fn check(cx: &mut App) -> Result<Value, String> {
    let started = ai::shared(cx).update(cx, |ai, cx| ai.check_github(cx));
    match started {
        true => Ok(Value::Null),
        false => Err(say!("PC が確認しています").into()),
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
