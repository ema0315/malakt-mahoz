use malakt_core::{
    downloads::{self, Item, Kind, State},
    now_ms,
};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Deserialize)]
#[serde(tag = "fetched", rename_all = "snake_case")]
enum Do {
    Restore,
    Rows {
        #[serde(default)]
        missing: Vec<u64>,
    },
    Start {
        url: String,
        name: String,
    },
    Done {
        id: u64,
        name: String,
        size: u64,
        #[serde(default)]
        place: String,
    },
    Failed {
        id: u64,
        why: String,
    },
    Remove {
        id: u64,
    },
    Clear,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Fetched {
    items: Vec<Item>,
    #[serde(flatten)]
    act: Do,
}

impl Fetched {
    pub fn run(self) -> Value {
        let Fetched { mut items, act } = self;
        let mut made = None;
        match act {
            Do::Rows { missing } => return rows(items, &missing),
            Do::Restore => items = downloads::restored(items),
            Do::Start { url, name } => {
                let id = items.iter().map(|item| item.id).max().unwrap_or(0) + 1;
                made = Some(id);
                let item = Item {
                    id,
                    url,
                    path: name.into(),
                    kind: Kind::File,
                    state: State::Running,
                    received: 0,
                    total: None,
                    started_at: now_ms(),
                    seen: false,
                    place: None,
                    missing: false,
                    waiting: false,
                };
                items.insert(0, item);
            }
            Do::Done {
                id,
                name,
                size,
                place,
            } => {
                if let Some(item) = items.iter_mut().find(|item| item.id == id) {
                    item.path = name.into();
                    item.received = size;
                    item.state = State::Done;
                    item.place = Some(place).filter(|place| !place.is_empty());
                }
            }
            Do::Failed { id, why } => {
                if let Some(item) = items.iter_mut().find(|item| item.id == id) {
                    item.state = State::Failed { reason: why };
                }
            }
            Do::Remove { id } => downloads::remove(&mut items, id),
            Do::Clear => downloads::clear(&mut items),
        }
        json!({"items":items,"made":made})
    }
}

fn rows(items: Vec<Item>, missing: &[u64]) -> Value {
    let now = now_ms();
    let done = items.iter().any(|item| !item.running());
    let rows: Vec<Value> = items
        .into_iter()
        .map(|mut item| {
            item.missing = item.state == State::Done && missing.contains(&item.id);
            let failed = matches!(item.state, State::Failed { .. });
            let detail = match item.running() {
                true => String::new(),
                false => item.detail(now),
            };
            json!({
                "id":item.id,"name":item.name(),"url":item.url,"detail":detail,
                "running":item.running(),"failed":failed,"gone":failed || item.missing,
                "open":item.state == State::Done && !item.missing && item.place.is_some(),
            })
        })
        .collect();
    json!({"rows":rows,"clear":done})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(items: &Value, what: Value) -> Value {
        let mut ask = what;
        ask["items"] = items.clone();
        serde_json::from_str(&crate::request("", &ask.to_string())).unwrap()
    }

    fn fetched() -> Value {
        let url = "https://q7xk2mvp.example/k92c";
        let one = ask(
            &json!([]),
            json!({"fetched":"start","url":url,"name":"k92c.bin"}),
        );
        let done = json!({"fetched":"done","id":1,"name":"k92c 2.bin","size":2048,"place":"m4x"});
        let one = ask(&one["items"], done);
        ask(
            &one["items"],
            json!({"fetched":"start","url":url,"name":"w3p8.bin"}),
        )["items"]
            .clone()
    }

    #[test]
    fn the_newest_download_is_on_top_and_a_finished_one_opens() {
        let shown = ask(&fetched(), json!({"fetched":"rows"}));
        let rows = &shown["rows"];
        assert_eq!(
            (&rows[0]["name"], &rows[0]["running"]),
            (&json!("w3p8.bin"), &json!(true))
        );
        assert_eq!(
            (&rows[1]["name"], &rows[1]["open"]),
            (&json!("k92c 2.bin"), &json!(true))
        );
        assert!(
            rows[1]["detail"].as_str().unwrap().starts_with("2.0 KB"),
            "{shown}"
        );
        let gone = ask(&fetched(), json!({"fetched":"rows","missing":[1]}));
        assert_eq!(gone["rows"][1]["detail"], "ファイルが見つかりません");
        assert_eq!(gone["rows"][1]["open"], false);
    }

    #[test]
    fn removing_and_clearing_leave_what_is_running() {
        let items = fetched();
        let less = ask(&items, json!({"fetched":"remove","id":1}));
        assert_eq!(less["items"].as_array().unwrap().len(), 1);
        let same = ask(&items, json!({"fetched":"remove","id":2}));
        assert_eq!(same["items"].as_array().unwrap().len(), 2);
        let clear = ask(&items, json!({"fetched":"clear"}));
        assert_eq!(clear["items"][0]["id"], 2);
        assert_eq!(clear["items"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_failed_or_cut_off_download_says_why() {
        let items = fetched();
        let failed = ask(
            &items,
            json!({"fetched":"failed","id":2,"why":"吾輩は猫である"}),
        );
        let shown = ask(&failed["items"], json!({"fetched":"rows"}));
        assert_eq!(shown["rows"][0]["detail"], "吾輩は猫である");
        assert_eq!(shown["rows"][0]["failed"], true);
        let cut = ask(&items, json!({"fetched":"restore"}));
        let shown = ask(&cut["items"], json!({"fetched":"rows"}));
        assert_eq!(shown["rows"][0]["detail"], "途中でアプリを終了しました");
    }
}
