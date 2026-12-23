pub fn newer(shown: &str, loaded: &mut String, now: String) -> Option<String> {
    newer_by(|a, b| a.trim() == b.trim(), shown, loaded, now)
}

pub fn newer_with_spaces(shown: &str, loaded: &mut String, now: String) -> Option<String> {
    newer_by(|a, b| a == b, shown, loaded, now)
}

fn newer_by(
    same: fn(&str, &str) -> bool,
    shown: &str,
    loaded: &mut String,
    now: String,
) -> Option<String> {
    let kept = same(shown, &now);
    if !kept && !same(shown, loaded) {
        return None;
    }
    loaded.clone_from(&now);
    (!kept).then_some(now)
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
