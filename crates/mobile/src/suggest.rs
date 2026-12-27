use malakt_core::mention::{self, Named};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(tag = "suggest", rename_all = "snake_case")]
pub(crate) enum Suggest {
    Mentions { before: String, faces: Vec<Face> },
    Calls { before: String, names: Vec<String> },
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
        }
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
