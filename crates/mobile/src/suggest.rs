use malakt_core::mention::{self, Named};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(tag = "suggest", rename_all = "snake_case")]
pub(crate) enum Suggest {
    Mentions { before: String, faces: Vec<Face> },
}

#[derive(Deserialize)]
pub(crate) struct Face {
    name: String,
    #[serde(default)]
    bot: bool,
}

impl Suggest {
    pub fn run(&self) -> Value {
        let Suggest::Mentions { before, faces } = self;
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
}
