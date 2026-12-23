pub fn newer(shown: &str, loaded: &mut String, now: String) -> Option<String> {
    let same = shown.trim() == now.trim();
    if !same && shown.trim() != loaded.trim() {
        return None;
    }
    loaded.clone_from(&now);
    (!same).then_some(now)
}

#[derive(Default)]
pub struct Opened {
    pub title: String,
    pub description: String,
    pub repeat_ai: String,
    pub comment: String,
    pub workspace: String,
    pub bot: String,
    pub person: String,
    pub key: String,
}
