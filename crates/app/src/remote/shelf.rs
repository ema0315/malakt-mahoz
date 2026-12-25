use malakt_core::Store;
use malakt_plugins::{permit, shelf, Plugins, ShelfChange};
use serde_json::Value;

use crate::plugins::load;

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
    permit::run_in(store, found, hash, export, input)
}
