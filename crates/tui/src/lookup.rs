use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Instant;

use malakt_ai::acp;
use malakt_ai::acp_options::{models_key, MODELS_SETTING};
use malakt_ai::provider::{CatalogModel, Compat};
use malakt_ai::shell::Shell;
use malakt_ai::Provider;
use malakt_core::Store;
use malakt_words::say;
use serde_json::{json, Value};

pub type AskFn = dyn Fn(&Compat, &Shell, &str) -> Result<Vec<CatalogModel>, String> + Send + Sync;

pub type Listed = Result<Vec<CatalogModel>, String>;

const ASKS: u32 = 7;

#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub provider: Provider,
    pub shell: Option<String>,
    pub model: String,
    pub picked: bool,
    pub again: bool,
}

impl Want {
    pub fn key(&self) -> String {
        models_key(self.provider, self.shell.as_deref())
    }

    pub fn ask(&self) -> Value {
        let chat = format!("fit:{}", self.provider.as_str());
        let mut ask = json!({"do": "mind", "chat": chat, "models": true});
        if self.provider.is_agent() {
            ask["shell"] = json!(self.shell);
        }
        if self.picked && !self.model.is_empty() {
            ask["model"] = json!(self.model);
        }
        if self.again {
            ask["again"] = json!(true);
        }
        ask
    }

    fn at(&self) -> (String, String) {
        (self.key(), self.model.clone())
    }
}

#[derive(Debug, PartialEq)]
pub enum Answered {
    Again(Want, u32),
    Done,
}

pub struct Lookups {
    pub ask: Arc<AskFn>,
    asking: Vec<(String, String)>,
    faults: HashMap<String, String>,
    asked: HashMap<(String, String), Instant>,
    sent: HashMap<u64, (Want, u32)>,
}

impl Default for Lookups {
    fn default() -> Self {
        Self {
            ask: Arc::new(acp::ask_models),
            asking: Vec::new(),
            faults: HashMap::new(),
            asked: HashMap::new(),
            sent: HashMap::new(),
        }
    }
}

impl Lookups {
    pub fn busy(&self, key: &str) -> bool {
        self.asking.iter().any(|(asking, _)| asking == key)
    }

    pub fn fault(&self, key: &str) -> Option<&str> {
        self.faults.get(key).map(String::as_str)
    }

    pub fn due(&self, want: &Want, now: Instant) -> bool {
        let at = want.at();
        let recent = self
            .asked
            .get(&at)
            .is_some_and(|when| now.duration_since(*when) < acp::MODELS_FRESH_FOR);
        !self.asking.contains(&at) && (want.again || !recent)
    }

    pub fn start(&mut self, want: &Want, now: Instant) {
        self.faults.remove(&want.key());
        self.asked.insert(want.at(), now);
        self.asking.push(want.at());
    }

    pub fn finish(&mut self, want: &Want, fault: Option<String>) {
        let at = want.at();
        self.asking.retain(|asking| *asking != at);
        if let Some(fault) = fault {
            self.faults.insert(at.0, fault);
        }
    }

    pub fn sent(&mut self, id: u64, want: Want, asks: u32) {
        self.sent.insert(id, (want, asks));
    }

    pub fn answered(&mut self, id: u64, answer: &Value) -> Option<Answered> {
        let (want, asks) = self.sent.remove(&id)?;
        if answer["ok"]["busy"] == true && asks < ASKS {
            return Some(Answered::Again(want, asks + 1));
        }
        let fault = answer["error"].as_str().or(answer["ok"]["fault"].as_str());
        self.finish(&want, fault.map(str::to_owned));
        Some(Answered::Done)
    }

    pub fn app_gone(&mut self) {
        let sent: Vec<Want> = self.sent.drain().map(|(_, (want, _))| want).collect();
        for want in sent {
            let fault = say!("アプリに接続できませんでした").into();
            self.asked.remove(&want.at());
            self.finish(&want, Some(fault));
        }
    }
}

pub fn keep(store: &mut Store, key: &str, listed: Vec<CatalogModel>) -> Result<(), String> {
    let failed = |e: String| say!("モデルの一覧を保存できませんでした: {e}", e);
    let saved = store
        .setting(MODELS_SETTING)
        .map_err(|e| failed(e.to_string()))?;
    let mut all: BTreeMap<String, Vec<CatalogModel>> = match saved {
        Some(saved) => serde_json::from_str(&saved).map_err(|e| failed(e.to_string()))?,
        None => BTreeMap::new(),
    };
    let before = all.get(key).map_or(&[][..], Vec::as_slice);
    let merged = acp::with_known_settings(listed, before);
    all.insert(key.to_owned(), merged);
    let json = serde_json::to_string(&all).map_err(|e| failed(e.to_string()))?;
    store
        .set_setting(MODELS_SETTING, Some(&json))
        .map_err(|e| failed(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn want(model: &str, again: bool) -> Want {
        Want {
            provider: Provider::parse("acp-agy").unwrap(),
            shell: None,
            model: model.into(),
            picked: false,
            again,
        }
    }

    #[test]
    fn an_agent_is_asked_again_after_an_hour_or_when_told_to() {
        let mut lookups = Lookups::default();
        let start = Instant::now();
        lookups.start(&want("", false), start);
        assert!(!lookups.due(&want("", true), start));
        lookups.finish(&want("", false), None);
        let hour = acp::MODELS_FRESH_FOR;
        assert!(!lookups.due(&want("", false), start + hour - Duration::from_secs(1)));
        assert!(lookups.due(&want("", false), start + hour));
        assert!(lookups.due(&want("", true), start));
        assert!(lookups.due(&want("k3v8", false), start));
    }

    #[test]
    fn the_app_is_asked_again_while_it_is_still_loading_and_its_reason_is_kept() {
        let mut lookups = Lookups::default();
        let asked = want("", false);
        lookups.start(&asked, Instant::now());
        lookups.sent(4, asked.clone(), 1);
        let busy = json!({"ok": {"busy": true, "fault": "q7xk2mvp"}});
        let again = Answered::Again(asked.clone(), 2);
        assert_eq!(lookups.answered(4, &busy), Some(again));
        lookups.sent(5, asked.clone(), 2);
        assert!(lookups.busy(&asked.key()));
        let failed = json!({"ok": {"busy": false, "fault": "w5t2"}});
        assert_eq!(lookups.answered(5, &failed), Some(Answered::Done));
        assert!(!lookups.busy(&asked.key()));
        assert_eq!(lookups.fault(&asked.key()), Some("w5t2"));
    }

    #[test]
    fn a_list_asked_here_is_saved_beside_the_others() {
        let mut store = Store::open_in_memory().unwrap();
        let told = |id: &str| -> Vec<CatalogModel> {
            serde_json::from_value(json!([{"id": id, "name": null, "api": null, "efforts": [],
                "tools": null, "vision": null, "context": null}]))
            .unwrap()
        };
        keep(&mut store, "w5|", told("k3v8")).unwrap();
        keep(&mut store, "m8|", told("h3nd")).unwrap();
        let saved: Value =
            serde_json::from_str(&store.setting(MODELS_SETTING).unwrap().unwrap()).unwrap();
        assert_eq!(saved["w5|"][0]["id"], "k3v8");
        assert_eq!(saved["m8|"][0]["id"], "h3nd");
    }
}
