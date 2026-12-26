use gpui_kit::*;
use malakt_words::{mark, tell};
use serde_json::{json, Value};

use super::Remote;
use crate::ai;

const GONE: &str = mark!("この実行は終わっています");

pub(super) fn takes(ask: &Value) -> bool {
    matches!(
        ask["action"].as_str(),
        Some("run_seen" | "run_again" | "let_go" | "handed")
    )
}

pub(super) fn now(cx: &App) -> Value {
    let session = ai::shared(cx).read(cx);
    let autos = session.autos_running().into_iter().map(|(kind, tasks)| {
        json!({"title": kind.titled(tasks), "task": tasks.first().map(|(id, _)| id)})
    });
    let apart = session.parallel_running(cx);
    json!({
        "autos": autos.collect::<Vec<_>>(), "apart": apart, "tasks": session.handed(cx),
        "answering": session.comments_answered(),
    })
}

impl Remote {
    pub(super) fn follow_autos(&mut self, cx: &mut Context<Self>) {
        let autos = now(cx);
        if self.autos != autos {
            self.tell_all(&json!({"event": "autos", "autos": autos}));
            self.autos = autos;
        }
    }
}

pub(super) fn act(ask: &Value, cx: &mut App) -> Result<Value, String> {
    let id = ask["id"].as_str().unwrap_or_default();
    ai::shared(cx).update(cx, |session, cx| match ask["action"].as_str() {
        Some("handed") => {
            match ask["command"].as_str() {
                Some("arrange") => session.retry_arrange(id, cx),
                Some("track") => session.retry_track(id, cx),
                _ => session.undo_track(id, cx),
            }
            Ok(json!({}))
        }
        Some("let_go") => session
            .let_go(id, cx)
            .then(|| json!({}))
            .ok_or(tell(GONE).into()),
        _ if session.runs.iter().all(|run| run.id != id) => Err(tell(GONE).into()),
        Some("run_again") => {
            session.retry_run(id, cx);
            Ok(json!({}))
        }
        _ => {
            session.dismiss_run(id, cx);
            Ok(json!({}))
        }
    })
}
