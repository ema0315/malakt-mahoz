use malakt_core::{put, Id, Result, Store};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{done, invalid};
use crate::native;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Own {
    Settings,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(untagged)]
pub enum Kind {
    Own(Own),
    Shared(put::Kind),
}

fn shared(kind: Kind) -> Result<put::Kind> {
    match kind {
        Kind::Shared(kind) => Ok(kind),
        Kind::Own(Own::Settings) => Err(invalid(
            "この項目は変えられませんでした。画面を開き直してください",
        )),
    }
}

pub fn put(s: &mut Store, kind: Kind, id: &str, key: &str, value: Value) -> Result<Value> {
    match (kind, key) {
        (Kind::Own(Own::Settings), _) => native::change_settings(s, key, plain(value))?,
        (Kind::Shared(put::Kind::Bot), "model") => {
            let model = plain(value);
            let model = Some(model.trim()).filter(|model| !model.is_empty());
            s.set_setting(&native::bot_model(id), model)?;
        }
        (Kind::Shared(kind), _) => {
            let daily = matches!(kind, put::Kind::Bot) && key == "checkIn";
            let on = !value.is_null();
            put::put(s, kind, id, key, value)?;
            if daily && !native::on_desktop() {
                s.set_setting(&native::bot_daily(id), on.then_some("1"))?;
            }
        }
    }
    done()
}

fn plain(value: Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text,
        Value::Array(items) => items.into_iter().map(plain).collect::<Vec<_>>().join(","),
        other => other.to_string(),
    }
}

pub fn make(s: &mut Store, kind: Kind, workspace: Option<&str>) -> Result<Value> {
    Ok(json!(put::make(s, shared(kind)?, workspace)?))
}

pub fn drop(s: &mut Store, kind: Kind, id: &Id) -> Result<Value> {
    put::drop(s, shared(kind)?, id)?;
    done()
}
