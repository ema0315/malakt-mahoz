use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use base64::prelude::{Engine, BASE64_STANDARD};
use gpui_kit::*;
use malakt_core::held::FED;
use malakt_core::view::format_chat_time;
use malakt_core::{feed, now_ms};
use malakt_link::host::Line;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{Cmd, Note, Remote};

const LASTS: Duration = Duration::from_millis(600);
const CHECK: Duration = Duration::from_secs(3);
const NOT_HELD: &str = "このスマホは持ち主ではありません";
const AGAIN: &str = "はじめから送り直してください";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signal {
    Offline,
    Online,
    Updating,
    Synced,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub signal: Signal,
    pub at: Option<i64>,
}

impl Shown {
    pub fn told(&self, now: i64) -> String {
        let name = match self.signal {
            Signal::Offline => "オフライン",
            Signal::Online => "オンライン",
            Signal::Updating => "更新中",
            Signal::Synced => "同期完了",
        };
        let at = self
            .at
            .map(|at| format!(" · 最終同期 {}", format_chat_time(at, now)));
        format!("{name}{} · 閲覧のみ", at.unwrap_or_default())
    }
}

#[derive(Default)]
pub(super) struct Feed {
    line: Option<u64>,
    pieces: HashMap<u64, Vec<u8>>,
    moving: bool,
    signal: Option<Signal>,
    turn: u64,
}

impl Remote {
    fn feeds(&self, line: &Line, cx: &App) -> bool {
        let holder = self.db.read(cx).store.holder().ok().flatten();
        let phone = self.phone(line);
        holder
            .zip(phone)
            .is_some_and(|(holder, phone)| holder.key == phone.public_key)
    }

    pub(super) fn follow_feed(&mut self, cx: &mut Context<Self>) {
        let store = &self.db.read(cx).store;
        let held = store.holder().is_ok_and(|holder| holder.is_some());
        let shown = held.then(|| Shown {
            signal: match self.feed.line {
                None => Signal::Offline,
                Some(_) => self.feed.signal.unwrap_or(Signal::Online),
            },
            at: store
                .setting(FED)
                .ok()
                .flatten()
                .and_then(|at| at.parse().ok()),
        });
        if self.door.feed != shown {
            self.door.feed = shown;
            cx.notify();
        }
    }

    fn turn_feed(&mut self, signal: Option<Signal>, cx: &mut Context<Self>) {
        self.feed.signal = signal;
        self.feed.turn += 1;
        self.follow_feed(cx);
    }

    fn later_feed(
        &self,
        wait: Duration,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let turn = self.feed.turn;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                if this.feed.turn == turn {
                    then(this, cx);
                }
            });
        })
        .detach();
    }

    fn feed_moves(&mut self, cx: &mut Context<Self>) {
        if self.feed.moving {
            return;
        }
        self.feed.moving = true;
        if self.feed.signal == Some(Signal::Updating) {
            return;
        }
        self.turn_feed(None, cx);
        self.later_feed(
            LASTS,
            |this, cx| this.turn_feed(Some(Signal::Updating), cx),
            cx,
        );
    }

    fn feed_rests(&mut self, cx: &mut Context<Self>) {
        self.feed.moving = false;
        let told = self.feed.signal == Some(Signal::Updating);
        self.keep_fed_at(cx);
        self.turn_feed(told.then_some(Signal::Synced), cx);
        if told {
            self.later_feed(CHECK, |this, cx| this.turn_feed(None, cx), cx);
        }
    }

    fn keep_fed_at(&mut self, cx: &mut Context<Self>) {
        self.write(
            "同期した時刻を保存でき",
            |s| s.set_setting(FED, Some(&now_ms().to_string())),
            cx,
        );
    }

    pub(super) fn feed_left(&mut self, line: u64, cx: &mut Context<Self>) {
        self.feed.pieces.remove(&line);
        if self.feed.line != Some(line) {
            return;
        }
        self.feed.line = None;
        if !std::mem::take(&mut self.feed.moving) {
            self.keep_fed_at(cx);
        }
        self.turn_feed(None, cx);
    }

    pub fn sync_feed(&mut self, cx: &mut Context<Self>) {
        if self.asks_owner(cx, || Cmd::Feed) {
            return;
        }
        let line = self.feed.line.and_then(|line| self.lines.get(&line));
        if let Some(line) = line {
            line.say(&json!({"event": "feed"}));
            self.turn_feed(Some(Signal::Updating), cx);
        }
    }

    pub(super) fn feed(&mut self, line: Line, ask: Value, cx: &mut Context<Self>) {
        if let Err(why) = self.feed_step(&line, &ask, cx) {
            line.answer(&ask, Err(why));
        }
    }

    fn feed_step(
        &mut self,
        line: &Line,
        ask: &Value,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.feeds(line, cx) {
            return Err(NOT_HELD.into());
        }
        let step = ask["step"].as_str().unwrap_or_default();
        if step != "begin" && self.feed.line != Some(line.id) {
            return Err(AGAIN.into());
        }
        let path = self.db.read(cx).store.path().map(PathBuf::from);
        let path = path.ok_or("PC のデータベースを開けません")?;
        let (line, ask) = (line.clone(), ask.clone());
        match step {
            "begin" => {
                self.feed.line = Some(line.id);
                self.feed.pieces.remove(&line.id);
                self.feed_moves(cx);
                std::thread::spawn(move || {
                    let have = feed::have(&path).map_err(|e| e.to_string());
                    line.answer(&ask, have.map(|have| json!({"have": have})));
                });
            }
            "piece" => {
                self.feed_moves(cx);
                let pieces = self.feed.pieces.entry(line.id).or_default();
                let data = ask["data"].as_str().unwrap_or_default();
                let data = BASE64_STANDARD.decode(data).map_err(|e| e.to_string())?;
                if ask["at"] != pieces.len() {
                    return Err(AGAIN.into());
                }
                pieces.extend(data);
                line.answer(&ask, Ok(json!({"held": pieces.len()})));
            }
            "take" => {
                let packed = self.feed.pieces.remove(&line.id).unwrap_or_default();
                let notes = self.notes.clone();
                std::thread::spawn(move || {
                    let taken = feed::take(&path, &packed).map_err(|e| e.to_string());
                    let _ = notes.send_blocking(Note::Wrote);
                    line.answer(&ask, taken.map(|()| json!({})));
                });
            }
            "done" => {
                self.feed_rests(cx);
                line.answer(&ask, Ok(json!({})));
            }
            _ => return Err(AGAIN.into()),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn the_arrow_tells_the_state_and_when_it_was_last_in_sync() {
        let shown = |signal, at| Shown { signal, at };
        let now = now_ms();
        assert_eq!(
            shown(Signal::Offline, None).told(now),
            "オフライン · 閲覧のみ"
        );
        assert_eq!(
            shown(Signal::Synced, Some(now)).told(now),
            format!(
                "同期完了 · 最終同期 {} · 閲覧のみ",
                format_chat_time(now, now)
            )
        );
    }
}
