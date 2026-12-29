use malakt_core::mention::{self, Named};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(tag = "suggest", rename_all = "snake_case")]
pub(crate) enum Suggest {
    Mentions { before: String, faces: Vec<Face> },
    Calls { before: String, names: Vec<String> },
    Next { rows: Vec<Said> },
    Offered { text: String },
}

#[derive(Deserialize)]
pub(crate) struct Said {
    kind: String,
    text: String,
}

#[derive(Deserialize)]
pub(crate) struct Face {
    name: String,
    #[serde(default)]
    bot: bool,
}

impl Suggest {
    pub fn run(&self) -> Value {
        match self {
            Suggest::Mentions { before, faces } => mentions(before, faces),
            Suggest::Calls { before, names } => calls(before, names),
            Suggest::Next { rows } => next(rows),
            Suggest::Offered { text } => json!({"next":offered(text)}),
        }
    }
}

const NEXT: &str = "You write the next message the user will send to their assistant. It must be a request to the assistant, a question for it, or an answer to what it asked, in the user's own voice. Never write a message that accepts or promises to do the work yourself, comments on your own progress, or speaks as the assistant. Answer with that message only: one short sentence in the language of the conversation. No quotes, labels or explanation. If no such message fits, answer NONE.";
const NONE: &str = "NONE";
const TURNS: usize = 4;
const LETTERS: usize = 400;

fn next(rows: &[Said]) -> Value {
    let said: Vec<&Said> = rows
        .iter()
        .filter(|row| !row.text.trim().is_empty())
        .collect();
    if said.last().is_none_or(|row| row.kind != "bot") {
        return json!({});
    }
    let turns: Vec<String> = said[said.len().saturating_sub(TURNS)..]
        .iter()
        .map(|row| {
            let who = if row.kind == "bot" {
                "Assistant"
            } else {
                "User"
            };
            format!("{who}: {}", tail(row.text.trim()))
        })
        .collect();
    let prompt = format!("{}\n\nThe next message of the user:", turns.join("\n"));
    json!({"instructions":NEXT,"prompt":prompt})
}

fn tail(text: &str) -> &str {
    text.char_indices()
        .rev()
        .nth(LETTERS - 1)
        .map_or(text, |(at, _)| &text[at..])
}

fn offered(text: &str) -> &str {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let words = [('「', '」'), ('"', '"'), ('“', '”')]
        .iter()
        .find_map(|&(open, close)| line.strip_prefix(open)?.strip_suffix(close))
        .unwrap_or(line);
    if words.trim_end_matches(['.', '。']) == NONE {
        ""
    } else {
        words
    }
}

fn calls(before: &str, names: &[String]) -> Value {
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let found: Vec<Value> = mention::callable(before, &names)
        .into_iter()
        .map(|at| json!({"at":at,"before":mention::call(before, names[at])}))
        .collect();
    json!({"found":found})
}

fn mentions(before: &str, faces: &[Face]) -> Value {
    let names: Vec<Named<'_>> = faces
        .iter()
        .map(|face| match face.bot {
            true => Named::Bot(&face.name),
            false => Named::Person(&face.name),
        })
        .collect();
    let found: Vec<Value> = mention::candidates(before, &names)
        .into_iter()
        .map(|at| json!({"at":at,"before":mention::complete(before, &faces[at].name)}))
        .collect();
    json!({"found":found})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(kind: &str, text: &str) -> Said {
        Said {
            kind: kind.to_owned(),
            text: text.to_owned(),
        }
    }

    #[test]
    fn next_message_is_asked_from_the_latest_turns_that_end_with_an_answer() {
        let rows = [
            said("me", "吾輩は"),
            said("bot", "猫である。"),
            said("me", "名前は"),
            said("bot", ""),
            said("bot", "まだ無い。"),
            said("me", "どこで"),
            said("bot", "生れたか"),
        ];
        let asked = next(&rows);
        assert_eq!(
            asked["prompt"],
            "User: 名前は\nAssistant: まだ無い。\nUser: どこで\nAssistant: 生れたか\n\nThe next message of the user:"
        );
        assert_eq!(asked["instructions"], NEXT);
        assert_eq!(next(&rows[..6]), json!({}));
        assert_eq!(next(&[]), json!({}));
    }

    #[test]
    fn only_the_end_of_a_long_turn_is_read() {
        let full = "猫".repeat(LETTERS);
        assert_eq!(tail(&full), full);
        assert_eq!(tail(&format!("吾{full}")), full);
    }

    #[test]
    fn offered_words_are_the_first_line_without_quotes() {
        assert_eq!(
            offered("\n 「名前はまだ無い。」 \n吾輩は猫である。"),
            "名前はまだ無い。"
        );
        assert_eq!(offered("\"吾輩は猫である。\""), "吾輩は猫である。");
        assert_eq!(offered("「吾輩」は猫"), "「吾輩」は猫");
        assert_eq!(offered(""), "");
        assert_eq!(offered("NONE"), "");
        assert_eq!(offered("\"NONE.\""), "");
        assert_eq!(offered("NONE は猫"), "NONE は猫");
    }
}
