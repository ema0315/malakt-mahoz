use anyhow::{Error, Result};
use malakt_core::Store;
use serde_json::Value;

use crate::native::{ties, Ties};

#[derive(Debug, Clone)]
pub struct Shelved {
    pub hash: String,
    pub toml: String,
    pub assets: std::collections::BTreeMap<String, Vec<u8>>,
    pub enabled: bool,
    pub changed: bool,
    pub settings: Value,
}

#[derive(Debug, Default)]
pub struct Shelf {
    pub plugins: Vec<Shelved>,
    pub folders: Value,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum ShelfChange {
    Enable {
        hash: String,
    },
    Disable {
        hash: String,
    },
    Save {
        hash: String,
        settings: Value,
    },
    Remove {
        hash: String,
    },
    Add {
        id: String,
        files: Vec<(String, Vec<u8>)>,
    },
    AddFolder {
        path: String,
    },
    RemoveFolder {
        path: String,
    },
    DefaultFolder {
        on: bool,
    },
}

pub(super) fn shelf(s: &Store) -> Result<Option<Shelf>> {
    let shelf = ties().map(|ties| ties.shelf(s));
    shelf.transpose().map_err(Error::msg)
}

pub(super) fn run(
    ties: &dyn Ties,
    s: &mut Store,
    hash: &str,
    export: &str,
    input: &Value,
) -> Result<Value> {
    let text = ties
        .run_plugin(s, hash, export, input)
        .map_err(Error::msg)?;
    if text.trim().is_empty() {
        return Ok(serde_json::json!({}));
    }
    match serde_json::from_str(&text) {
        Err(_) if export == "tool" => Ok(Value::String(text)),
        said => Ok(said?),
    }
}
