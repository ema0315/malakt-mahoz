use malakt_words::{mark, say, tell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::prelude::{Engine, BASE64_STANDARD};
use gpui_kit::*;
use malakt_core::held::{FED, LENT};
use malakt_core::view::format_chat_time;
use malakt_core::{edits, feed, now_ms};
use malakt_link::host::Line;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{held, Cmd, Note, Remote};

const LASTS: Duration = Duration::from_millis(600);
const CHECK: Duration = Duration::from_secs(3);
const NOT_HELD: &str = mark!("このスマホは持ち主ではありません");
const PIECE: usize = 1024 * 1024;
const AGAIN: &str = mark!("はじめから送り直してください");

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
    pub edits: bool,
}

impl Shown {
    pub fn told(&self, now: i64) -> String {
        let name = match self.signal {
            Signal::Offline => say!("オフライン"),
            Signal::Online => say!("オンライン"),
            Signal::Updating => say!("更新中"),
            Signal::Synced => say!("同期完了"),
        };
        let at = self
            .at
            .map(|at| say!(" · 最終同期 {time}", time = format_chat_time(at, now)));
        let only = if self.edits {
            ""
        } else {
            say!(" · 閲覧のみ")
        };
        format!("{name}{}{only}", at.unwrap_or_default())
    }
}

fn takes_edits(ask: &Value) -> bool {
    ask["edits"] == true && ask["form"].as_u64().is_some_and(|form| form >= edits::FORM)
}

#[derive(Default)]
pub(super) struct Feed {
    line: Option<u64>,
    pieces: HashMap<u64, Vec<u8>>,
    batch: Arc<Mutex<Vec<u8>>>,
    moving: bool,
    refused: bool,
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
        let away = store.holder().is_ok_and(|holder| holder.is_some());
        let line = self.feed.line.and_then(|line| self.lines.get(&line));
        if let Some(line) =
            line.filter(|_| !self.feed.refused && store.unsent().unwrap_or_default())
        {
            line.say(&json!({"event": "edited"}));
        }
        let shown = away.then(|| Shown {
            signal: match self.feed.line {
                None => Signal::Offline,
                Some(_) => self.feed.signal.unwrap_or(Signal::Online),
            },
            at: store
                .setting(FED)
                .ok()
                .flatten()
                .and_then(|at| at.parse().ok()),
            edits: store.lent().unwrap_or_default(),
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
            say!("同期した時刻を保存できませんでした"),
            |s| s.set_setting(FED, Some(&now_ms().to_string())),
            cx,
        );
    }

    pub(super) fn lend(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.db.read(cx).store.lent().unwrap_or_default() != on {
            self.write(
                say!("編集できる状態を切り替えられませんでした"),
                |s| s.set_setting(LENT, on.then_some("1")),
                cx,
            );
        }
    }

    pub(super) fn feed_left(&mut self, line: u64, cx: &mut Context<Self>) {
        self.feed.pieces.remove(&line);
        if self.feed.line != Some(line) {
            return;
        }
        self.feed.line = None;
        self.lend(false, cx);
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
            return Err(tell(NOT_HELD).into());
        }
        let step = ask["step"].as_str().unwrap_or_default();
        if step != "begin" && self.feed.line != Some(line.id) {
            return Err(tell(AGAIN).into());
        }
        let path = self.db.read(cx).store.path().map(PathBuf::from);
        let path = path.ok_or(say!("PC のデータベースを開けません"))?;
        let (line, ask) = (line.clone(), ask.clone());
        match step {
            "begin" => {
                self.feed.line = Some(line.id);
                self.feed.pieces.remove(&line.id);
                self.feed.refused = false;
                self.feed_moves(cx);
                let edits = takes_edits(&ask);
                self.lend(edits, cx);
                std::thread::spawn(move || {
                    let have = feed::have(&path).map_err(|e| e.to_string());
                    line.answer(&ask, have.map(|have| json!({"have": have, "edits": edits})));
                });
            }
            "edits" => {
                if let Some(why) = ask["refused"].as_str() {
                    self.feed.refused = true;
                    self.feed_moves(cx);
                    self.fail(say!("スマホに保存できませんでした: {why}", why), cx);
                    line.answer(&ask, Ok(json!({})));
                    return Ok(());
                }
                self.feed_moves(cx);
                let batch = self.feed.batch.clone();
                std::thread::spawn(move || {
                    let next = edits::next(&path, ask["heard"].as_str());
                    let said = next.map_err(|e| e.to_string()).map(|next| match next {
                        Some(next) => {
                            let size = next.packed.len();
                            *held(&batch) = next.packed;
                            json!({"batch": next.id, "size": size})
                        }
                        None => {
                            held(&batch).clear();
                            json!({})
                        }
                    });
                    line.answer(&ask, said);
                });
            }
            "edit" => {
                let at = ask["at"].as_u64().unwrap_or_default() as usize;
                let batch = held(&self.feed.batch);
                let piece = batch
                    .get(at..batch.len().min(at + PIECE))
                    .ok_or(tell(AGAIN))?;
                line.answer(&ask, Ok(json!({"data": BASE64_STANDARD.encode(piece)})));
            }
            "piece" => {
                self.feed_moves(cx);
                let pieces = self.feed.pieces.entry(line.id).or_default();
                let data = ask["data"].as_str().unwrap_or_default();
                let data = BASE64_STANDARD.decode(data).map_err(|e| e.to_string())?;
                if ask["at"] != pieces.len() {
                    return Err(tell(AGAIN).into());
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
            _ => return Err(tell(AGAIN).into()),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn a_phone_that_cannot_read_the_edits_is_not_sent_them() {
        let ask = |form: Value| json!({"edits": true, "form": form});
        assert!(!takes_edits(&json!({"edits": true})));
        assert!(!takes_edits(&ask(json!(edits::FORM - 1))));
        assert!(takes_edits(&ask(json!(edits::FORM))));
        assert!(takes_edits(&ask(json!(edits::FORM + 1))));
    }

    #[::core::prelude::v1::test]
    fn the_arrow_tells_the_state_and_when_it_was_last_in_sync() {
        let shown = |signal, at, edits| Shown { signal, at, edits };
        let now = now_ms();
        assert_eq!(
            shown(Signal::Offline, None, false).told(now),
            "オフライン · 閲覧のみ"
        );
        assert_eq!(
            shown(Signal::Synced, Some(now), true).told(now),
            format!("同期完了 · 最終同期 {}", format_chat_time(now, now))
        );
    }
}
