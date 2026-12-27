use gpui_kit::*;
use malakt_link::cookies::Change;
use malakt_link::host::Line;
use serde_json::{json, Value};

use super::Remote;

impl Remote {
    pub(super) fn cookies(&mut self, line: Line, ask: Value, cx: &mut Context<Self>) {
        let run = self.launch;
        cx.spawn(async move |_, cx| {
            let answer = match serde_json::from_value::<Change>(json!({
                "set": ask.get("set").cloned().unwrap_or_else(|| json!([])),
                "delete": ask.get("delete").cloned().unwrap_or_else(|| json!([])),
            })) {
                Ok(change) => crate::browser::cookie_engine(cx).await.and_then(|engine| {
                    for cookie in &change.delete {
                        engine.delete_cookie(cookie)?;
                    }
                    for cookie in &change.set {
                        engine.set_cookie(cookie)?;
                    }
                    if !change.is_empty() {
                        return Ok(json!({}));
                    }
                    Ok(json!({"cookies": engine.cookies()?, "run": run}))
                }),
                Err(e) => Err(e.to_string()),
            };
            line.answer(&ask, answer);
        })
        .detach();
    }
}
