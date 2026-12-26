use anyhow::Result;
use serde_json::Value;
use std::sync::OnceLock;

pub trait Own: Sync {
    fn items(&self, chat: &str) -> Option<Vec<Value>>;
    fn before(&self, chat: &str) -> Option<Vec<Value>>;
    fn branch(&self, chat: &str, at: usize) -> Option<String>;
    fn delete(&self, chat: &str) -> Result<()>;
    fn reread(&self, chat: &str) -> Result<()>;
    fn reached(&self, pc: &str) -> bool;
}

static OWN: OnceLock<&'static dyn Own> = OnceLock::new();

pub fn set(own: &'static dyn Own) {
    OWN.get_or_init(|| own);
}

fn own() -> Option<&'static dyn Own> {
    OWN.get().copied()
}

pub fn items(chat: &str) -> Option<Vec<Value>> {
    own()?.items(chat)
}

pub fn before(chat: &str) -> Option<Vec<Value>> {
    own()?.before(chat)
}

pub fn branch(chat: &str, at: usize) -> Option<String> {
    own()?.branch(chat, at)
}

pub fn delete(chat: &str) -> Result<()> {
    own().map_or(Ok(()), |own| own.delete(chat))
}

pub fn reread(chat: &str) -> Result<()> {
    own().map_or(Ok(()), |own| own.reread(chat))
}

pub fn reached(pc: &str) -> bool {
    own().is_some_and(|own| own.reached(pc))
}
