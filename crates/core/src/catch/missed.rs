use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{LazyLock, Mutex, MutexGuard, PoisonError},
};

use super::Caught;
use crate::Store;

#[derive(Clone)]
pub struct Missed {
    pub id: String,
    pub at: i64,
    pub caught: Caught,
}

type Kept = HashMap<Option<PathBuf>, Vec<Missed>>;

fn kept() -> MutexGuard<'static, Kept> {
    static KEPT: LazyLock<Mutex<Kept>> = LazyLock::new(Mutex::default);
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn missed(s: &Store) -> Vec<Missed> {
    kept().get(&s.file_path()).cloned().unwrap_or_default()
}

pub fn miss(s: &Store, caught: &Caught) -> bool {
    let mut kept = kept();
    let kept = kept.entry(s.file_path()).or_default();
    if kept.iter().any(|one| one.caught == *caught) {
        return false;
    }
    let one = Missed {
        id: crate::new_id(),
        at: crate::now_ms(),
        caught: caught.clone(),
    };
    kept.insert(0, one);
    true
}
