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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catch::Source;

    #[test]
    fn a_missed_notification_is_kept_for_its_database() {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(&dir.path().join("q7xk2m.sqlite3")).unwrap();
        let caught = Caught {
            source: Source::Os,
            app: "t4hz9w".into(),
            title: "w4n9zt".into(),
            body: "吾輩は猫である".into(),
        };
        assert!(miss(&s, &caught));
        let kept: Vec<Caught> = missed(&s).into_iter().map(|one| one.caught).collect();
        assert_eq!(kept, [caught]);
    }
}
