pub mod act;
pub mod commands;
pub mod data_tools;
pub mod native;
pub mod own;
pub mod plugins;
pub mod reach;
pub mod screen;
#[cfg(any(feature = "serve", not(any(target_os = "ios", target_os = "android"))))]
pub mod serve;
pub mod studio;
#[path = "../../term/src/palette.rs"]
pub mod terminal_palette;
pub mod tui;

use anyhow::{ensure, Result};
use malakt_core::{lock, now_ms, Store};
use malakt_plugins::manifest;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Screen {
        #[serde(flatten)]
        view: screen::View,
    },
    Act {
        #[serde(flatten)]
        act: act::Act,
    },
    Native {
        #[serde(flatten)]
        action: native::Action,
    },
}

pub struct Client {
    store: Store,
}

pub fn open(path: impl AsRef<Path>) -> Result<Store> {
    static OPENING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one_at_a_time = OPENING.lock().unwrap_or_else(|e| e.into_inner());
    let mut store = Store::open(path)?;
    store.ensure_self()?;
    plugins::unpack_zips(&mut store);
    Ok(store)
}

pub fn marked(s: &mut Store, run: impl FnOnce(&mut Store) -> Result<Value>) -> Result<Value> {
    s.undo_mark()?;
    let done = run(s);
    s.undo_mark()?;
    done
}

impl Client {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Ok(Self { store: open(path)? })
    }

    pub fn call(&mut self, input: &str) -> String {
        match self.handle(input) {
            Ok(value) => value.to_string(),
            Err(e) => json!({"error":told(&e)}).to_string(),
        }
    }

    fn handle(&mut self, input: &str) -> Result<Value> {
        let request: Request = serde_json::from_str(input)?;
        let s = &mut self.store;
        ensure!(lock::allows_outside(s, now_ms() / 1000)?, "ロック中です");
        match request {
            Request::Screen { view } => view.read(s),
            Request::Act { act } => act.run(s),
            Request::Native { action } => marked(s, |s| action.run(s)),
        }
    }
}

pub const UNKNOWN: &str = "操作を完了できませんでした。アプリを開き直して、もう一度試してください";

pub fn japanese(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, 'ぁ'..='ん' | 'ァ'..='ヶ' | '一'..='龠'))
}

pub fn told(error: &anyhow::Error) -> String {
    let whole = error.to_string();
    let mut line = malakt_ai::brief(&whole);
    if !japanese(line) {
        return UNKNOWN.to_owned();
    }
    while let Some((said, raw)) = line.rsplit_once(": ") {
        if japanese(raw) || !japanese(said) {
            break;
        }
        line = said;
    }
    let wrong = "入力が正しくありません: ";
    line.strip_prefix(wrong).unwrap_or(line).to_owned()
}

pub fn task(t: &malakt_core::Task) -> Value {
    json!({"id":t.id,"title":t.title,"description":t.description,"status":t.status,"due":t.due,"workspace":t.workspace_id})
}

pub fn settings_catalog() -> Value {
    screen::settings::worded(
        serde_json::from_str(include_str!("native/settings.json")).expect("設定の一覧"),
    )
}

#[cfg(test)]
mod tests {
    use super::{told, UNKNOWN};

    #[test]
    fn an_error_is_told_in_words_the_user_can_read() {
        for (error, shown) in [
            ("missing field `id` at line 1", UNKNOWN),
            ("PC を開けません: os error 2", "PC を開けません"),
            (
                "入力が正しくありません: 数字で入力してください",
                "数字で入力してください",
            ),
            ("止めました\nq7xk2mvp", "止めました"),
        ] {
            assert_eq!(told(&anyhow::anyhow!(error)), shown);
        }
    }
}
