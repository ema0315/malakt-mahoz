use malakt_core::glyph;
use malakt_screens::screen::look::outlined;
use serde::Deserialize;
use serde_json::{Map, Value};

static WORDS: &[&str] = include!(concat!(env!("OUT_DIR"), "/words.rs"));

#[derive(Deserialize)]
#[serde(tag = "icons", rename_all = "snake_case")]
pub(crate) enum Icons {
    Usual,
    Named { names: Vec<String> },
}

fn drawn<'a>(names: impl Iterator<Item = &'a str>) -> Value {
    let drawing = |name: &str| outlined(&glyph::drawing(name)?).ok();
    let found = names.filter_map(|name| Some((name.to_owned(), drawing(name)?)));
    Value::Object(found.collect::<Map<_, _>>())
}

impl Icons {
    pub fn run(&self) -> Value {
        match self {
            Self::Usual => drawn(WORDS.iter().copied()),
            Self::Named { names } => drawn(names.iter().map(String::as_str)),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    fn ask(ask: Value) -> Value {
        serde_json::from_str(&crate::request("", &ask.to_string())).unwrap()
    }

    #[test]
    fn the_icons_written_in_the_screens_are_drawn_together_without_a_profile() {
        let drawn = ask(json!({"icons": "usual"}));
        for name in ["search", "plus", "ellipsis", "star-filled"] {
            assert!(!drawn[name]["outlines"].as_array().unwrap().is_empty());
        }
        assert!(drawn.get("squirrel").is_none());
    }

    #[test]
    fn named_icons_are_drawn_without_a_profile_and_images_of_a_profile_are_left_out() {
        let drawn = ask(json!({"icons": "named", "names": ["squirrel", "custom:q7xk2mvp"]}));
        assert_eq!(drawn.as_object().unwrap().len(), 1);
        assert_eq!(drawn["squirrel"]["box"], 24.);
    }
}
