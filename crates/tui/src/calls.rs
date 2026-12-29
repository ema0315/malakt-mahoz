use malakt_core::{folders, mention, Store};
use malakt_words::say;

use crate::editor::Editor;
use crate::model;

pub const ROWS: usize = 7;

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub name: String,
    pub about: String,
}

pub fn skills(store: &mut Store, homes: &[folders::Home]) -> malakt_core::Result<Vec<Call>> {
    store.put_folder_skills(folders::read(homes));
    let found = store.callable_skills(&[])?;
    Ok(found
        .iter()
        .map(|one| Call {
            name: mention::handle(one.shown_name()),
            about: match one.shown_description() {
                "" => one.about(),
                written => written,
            }
            .to_owned(),
        })
        .collect())
}

pub fn offered(skills: &[Call], editor: &Editor) -> Vec<Call> {
    let text = editor.text();
    if editor.calls_closed.as_ref() == Some(&text) {
        return Vec::new();
    }
    let command = model::suggested(&text).then(|| Call {
        name: model::COMMAND.trim_start_matches('/').to_owned(),
        about: say!("モデルを変更").to_owned(),
    });
    let names: Vec<&str> = skills.iter().map(|one| one.name.as_str()).collect();
    let found = mention::callable(&editor.head(), &names);
    let found = found.into_iter().map(|ix| skills[ix].clone());
    command.into_iter().chain(found).collect()
}

pub fn chosen(calls: &[Call], editor: &Editor) -> usize {
    editor.call_at.min(calls.len().saturating_sub(1))
}

pub fn is_model(call: &Call, editor: &Editor) -> bool {
    format!("/{}", call.name) == model::COMMAND && model::suggested(&editor.text())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(name: &str) -> Call {
        Call {
            name: name.into(),
            about: String::new(),
        }
    }

    fn names(calls: &[Call]) -> Vec<&str> {
        calls.iter().map(|one| one.name.as_str()).collect()
    }

    #[test]
    fn a_slash_offers_the_model_command_before_the_skills_and_typing_narrows_them() {
        let skills = [skill("q7xk2mvp"), skill("m8w3tz")];
        let offered = |text| super::offered(&skills, &Editor::with(text));
        assert_eq!(names(&offered("/")), ["model", "q7xk2mvp", "m8w3tz"]);
        assert_eq!(names(&offered("/m")), ["model", "m8w3tz"]);
        assert_eq!(names(&offered("吾輩 /q7")), ["q7xk2mvp"]);
        assert!(offered("吾輩/q7").is_empty());
        assert!(offered("/q7 ").is_empty());
    }

    #[test]
    fn closed_candidates_stay_away_until_the_text_changes() {
        let skills = [skill("q7xk2mvp")];
        let mut editor = Editor::with("/q");
        editor.calls_closed = Some("/q".into());
        assert!(offered(&skills, &editor).is_empty());
        editor.insert("7");
        assert_eq!(names(&offered(&skills, &editor)), ["q7xk2mvp"]);
    }

    #[test]
    fn only_the_offered_model_command_is_the_model_command() {
        let editor = Editor::with("/m");
        let offered = super::offered(&[skill("m8w3tz")], &editor);
        assert!(is_model(&offered[0], &editor));
        assert!(!is_model(&offered[1], &editor));
    }
}
