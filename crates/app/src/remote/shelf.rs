use malakt_core::Store;
use malakt_plugins::{
    shelf, Permission, Plugins, ShelfChange, EXPORT, EXPORT_COLUMN, EXPORT_FIELD, EXPORT_TOOL,
};
use serde_json::Value;

use crate::plugins::{load, run_in};

pub(super) fn change(store: &mut Store, mut change: ShelfChange) -> Result<(), String> {
    if let ShelfChange::AddFolder { path } = &mut change {
        *path = malakt_ai::tools::expand_dir(&path.to_string_lossy());
    }
    let plugins = load(store).opened()?;
    shelf::change(store, &plugins, change)
}

pub(super) fn run(
    store: &mut Store,
    hash: &str,
    export: &str,
    input: &Value,
) -> Result<String, String> {
    let plugins: Plugins = load(store).opened()?;
    let found = plugins.by_hash(hash)?;
    let mut permissions = found.manifest.permissions.clone();
    let export = match export {
        "field" => EXPORT_FIELD,
        "column" => EXPORT_COLUMN,
        "tool" => EXPORT_TOOL,
        _ => EXPORT,
    };
    if [EXPORT_FIELD, EXPORT_COLUMN].contains(&export) {
        permissions.retain(|p| *p == Permission::Read);
    }
    run_in(store, found, hash, export, input, &permissions)
}
