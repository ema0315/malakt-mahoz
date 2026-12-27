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

#[cfg(test)]
mod tests {
    use super::*;

    struct Kept;

    impl Own for Kept {
        fn items(&self, _: &str) -> Option<Vec<Value>> {
            None
        }
        fn before(&self, _: &str) -> Option<Vec<Value>> {
            None
        }
        fn branch(&self, chat: &str, at: usize) -> Option<String> {
            (chat == "q7xk2mvp").then(|| format!("{chat}{at}"))
        }
        fn delete(&self, _: &str) -> Result<()> {
            Ok(())
        }
        fn reread(&self, _: &str) -> Result<()> {
            Ok(())
        }
        fn reached(&self, _: &str) -> bool {
            false
        }
    }

    #[test]
    fn a_chat_is_branched_by_the_one_who_holds_it() {
        set(&Kept);
        assert_eq!(branch("q7xk2mvp", 2).as_deref(), Some("q7xk2mvp2"));
    }
}
