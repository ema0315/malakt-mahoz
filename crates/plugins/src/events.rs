use malakt_core::task_events::TaskEventKind;
use malakt_core::{Result, Store};
use malakt_words::say;
use serde_json::{json, Value};

use crate::shelf::{self, Plugins};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    pub plugin: String,
    pub name: String,
    pub hash: String,
    pub kind: TaskEventKind,
    pub upto: i64,
    pub input: Value,
}

pub fn due(store: &mut Store, plugins: &Plugins) -> Result<Vec<Delivery>> {
    let mut out = Vec::new();
    for plugin in plugins.active() {
        let id = &plugin.manifest.id;
        for &kind in &plugin.manifest.events {
            let Some((events, upto)) = store.plugin_events(id, kind)? else {
                continue;
            };
            let settings = shelf::values(store, plugin).map_err(malakt_core::Error::Invalid)?;
            let tasks: Vec<Value> = events
                .iter()
                .map(|e| json!({"id": e.task_id, "title": e.title}))
                .collect();
            out.push(Delivery {
                plugin: id.clone(),
                name: plugin.manifest.name.clone(),
                hash: plugin.hash.clone(),
                kind,
                upto,
                input: json!({"event": kind.as_str(), "tasks": tasks, "settings": settings}),
            });
        }
    }
    Ok(out)
}

pub fn done(
    store: &mut Store,
    delivery: &Delivery,
    ran: &std::result::Result<(), String>,
) -> Result<()> {
    match ran {
        Ok(()) => store.plugin_events_seen(&delivery.plugin, delivery.kind, delivery.upto),
        Err(why) => {
            let text = say!(
                "プラグイン「{name}」にタスクの変化を渡せませんでした",
                name = delivery.name
            );
            let dedupe = format!("task-event:{}:{why}", delivery.plugin);
            store.add_bot_check_in_notice(&text, why, "", &dedupe)?;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    use malakt_core::TaskDraft;

    use crate::discover::Found;
    use crate::shelf::{save_approved, Approval};

    #[test]
    fn an_enabled_plugin_is_handed_new_tasks_until_it_takes_them() {
        let manifest = "id = \"q7xk2mvp\"\nname = \"h3nd8wzr\"\nversion = \"1\"\napi = 1\nevents = [\"added\"]\n";
        let found = Found::bundled(manifest, b"m2kx9pqa").unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let approved = BTreeMap::from([(found.manifest.id.clone(), Approval::of(&found))]);
        store
            .create_task(None, &TaskDraft::titled("名前はまだ無い"))
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        save_approved(&mut store, &approved).unwrap();
        let mut plugins = Plugins {
            approved,
            ..Plugins::default()
        };
        plugins.found.plugins.push(found);
        assert_eq!(due(&mut store, &plugins).unwrap(), []);
        std::thread::sleep(std::time::Duration::from_millis(2));
        store
            .create_task(None, &TaskDraft::titled("吾輩は猫である"))
            .unwrap();
        let first = due(&mut store, &plugins).unwrap();
        assert_eq!(first[0].input["event"], "added");
        assert_eq!(first[0].input["tasks"][0]["title"], "吾輩は猫である");
        assert_eq!(first[0].input["tasks"].as_array().unwrap().len(), 1);
        done(&mut store, &first[0], &Err("k3vn8rtc".into())).unwrap();
        assert_eq!(due(&mut store, &plugins).unwrap(), first);
        done(&mut store, &first[0], &Ok(())).unwrap();
        assert_eq!(due(&mut store, &plugins).unwrap(), []);
    }
}
