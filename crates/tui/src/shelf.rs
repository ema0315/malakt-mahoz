use malakt_caldav::http::Discovery;
use malakt_core::Store;
use malakt_plugins::{shelf, Plugins, ShelfChange};
use malakt_screens::native::Ties;
use malakt_words::say;
use serde_json::Value;

pub struct Desktop;

pub fn open(store: &Store) -> Result<Plugins, String> {
    shelf::load(store).opened()
}

fn in_the_app() -> String {
    say!("アプリで行います").into()
}

impl Ties for Desktop {
    fn discover(&self, _: &str, _: &str, _: &str) -> Result<Discovery, String> {
        Err(in_the_app())
    }

    fn secret(&self, _: &str, _: &str) -> Result<String, String> {
        Err(in_the_app())
    }

    fn keep(&self, _: &str, _: Option<&str>) -> Result<(), String> {
        Err(in_the_app())
    }

    fn password(&self, _: &str) -> Result<Option<String>, String> {
        Err(in_the_app())
    }

    fn keep_password(&self, _: &str, _: Option<&str>) -> Result<(), String> {
        Err(in_the_app())
    }

    fn shelf(&self, store: &Store) -> Result<Plugins, String> {
        open(store)
    }

    fn change_shelf(&self, store: &mut Store, mut change: ShelfChange) -> Result<(), String> {
        if let ShelfChange::AddFolder { path } = &mut change {
            *path = malakt_ai::tools::expand_dir(&path.to_string_lossy());
        }
        let plugins = open(store)?;
        shelf::change(store, &plugins, change)
    }

    fn run_plugin(&self, _: &mut Store, _: &str, _: &str, _: &Value) -> Result<String, String> {
        Err(in_the_app())
    }
}
