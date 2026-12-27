use malakt_words::say;
use std::cell::RefCell;
use std::time::{Duration, Instant};

use malakt_ai::acp;
use malakt_ai::acp_options::{self, is_switch, MODELS_SETTING};
pub use malakt_ai::acp_options::{efforts, entry, has_settings};
use malakt_ai::cursor::{Control, Param};
use serde::{Deserialize, Serialize};

use super::*;

const FRESH_FOR: Duration = acp::MODELS_FRESH_FOR;
pub const SOUGHT_FOR: Duration = Duration::from_secs(60);

type Models = Arc<Vec<CatalogModel>>;

pub type AskFn = dyn Fn(
        &malakt_ai::provider::Compat,
        &malakt_ai::shell::Shell,
        &str,
    ) -> Result<Vec<CatalogModel>, String>
    + Send
    + Sync;

struct Ask(Arc<AskFn>);

impl Default for Ask {
    fn default() -> Self {
        Self(Arc::new(ask_agent))
    }
}

pub fn ask_agent(
    compat: &malakt_ai::provider::Compat,
    shell: &malakt_ai::shell::Shell,
    model: &str,
) -> Result<Vec<CatalogModel>, String> {
    acp::ask_models(compat, shell, model)
}

pub fn set_ask(ask: Arc<AskFn>, cx: &mut App) {
    cx.default_global::<Agents>().0.borrow_mut().ask = Ask(ask);
}

#[derive(Default)]
struct Known {
    ask: Ask,
    read: Option<u64>,
    models: HashMap<String, Models>,
    fresh: HashMap<String, Instant>,
    asked: HashMap<(String, String), Instant>,
    sought_at: HashMap<Option<String>, Instant>,
    news: News,
    standard_moves: u64,
    running: Vec<Running>,
}

#[derive(Clone)]
struct Running {
    target: Target,
    asker: Option<WeakEntity<Session>>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct News {
    changes: u64,
    asking: Vec<(String, String)>,
    faults: std::collections::BTreeMap<String, SharedString>,
    #[serde(default)]
    found: Vec<String>,
    #[serde(default)]
    sought: bool,
    #[serde(default)]
    elsewhere: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(default)]
    keyed: Option<Vec<String>>,
    #[serde(default)]
    linked: std::collections::BTreeSet<String>,
}

impl News {
    pub fn is_here(&self, provider: Provider) -> bool {
        self.found.iter().any(|id| id == provider.as_str())
    }

    pub fn agents(&self, shell: Option<&str>) -> Option<&[String]> {
        match shell {
            Some(shell) => self.elsewhere.get(shell).map(Vec::as_slice),
            None => self.sought.then_some(&self.found),
        }
    }

    pub fn is_linked(&self, provider: Provider, shell: Option<&str>) -> bool {
        self.linked
            .contains(&acp_options::models_key(provider, shell))
    }

    pub fn has_key(&self, provider: Provider) -> bool {
        let known = |keyed: &Vec<String>| keyed.iter().any(|id| id == provider.as_str());
        self.keyed.as_ref().is_none_or(known)
    }

    pub fn place(&self, provider: Provider) -> usize {
        let place = self.found.iter().position(|id| id == provider.as_str());
        place.unwrap_or(self.found.len())
    }

    pub fn busy(&self, target: &Target) -> bool {
        let key = target.key();
        self.asking.iter().any(|(asking, _)| *asking == key)
    }

    pub fn fault(&self, target: &Target) -> Option<SharedString> {
        self.faults.get(&target.key()).cloned()
    }
}

#[derive(Default)]
pub struct Agents(RefCell<Known>);

impl Global for Agents {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub provider: Provider,
    pub shell: Option<String>,
    pub model: String,
}

impl Target {
    fn key(&self) -> String {
        acp_options::models_key(self.provider, self.shell.as_deref())
    }
}

pub fn version(models: &[CatalogModel]) -> Option<&str> {
    models
        .iter()
        .find_map(|m| m.agent.as_ref()?.version.as_deref())
}

pub fn default_label(models: &[CatalogModel]) -> SharedString {
    acp_options::default_label(models).into()
}

pub fn controls(models: &[CatalogModel], model: &str) -> Vec<Control> {
    let settings = entry(models, model)
        .and_then(|m| m.agent.as_ref()?.settings.as_deref())
        .unwrap_or_default();
    settings
        .iter()
        .map(|s| Control {
            id: s.id.clone(),
            label: s.label.clone(),
            switch: is_switch(s.choices.iter().map(|(value, _)| value.as_str())),
            choices: s
                .choices
                .iter()
                .map(|(value, label)| malakt_ai::cursor::Choice {
                    value: value.clone(),
                    label: label.clone(),
                })
                .collect(),
        })
        .collect()
}

pub fn values(
    models: &[CatalogModel],
    model: &str,
    chosen: &std::collections::BTreeMap<String, String>,
) -> Vec<Param> {
    let settings = entry(models, model)
        .and_then(|m| m.agent.as_ref()?.settings.as_deref())
        .unwrap_or_default();
    settings
        .iter()
        .map(|s| {
            let picked = chosen
                .get(&s.id)
                .filter(|value| s.choices.iter().any(|(offered, _)| offered == *value));
            Param::new(&s.id, picked.unwrap_or(&s.current))
        })
        .collect()
}

pub fn models(session: &Session, target: &Target, cx: &App) -> Option<Models> {
    let agents = cx.try_global::<Agents>()?;
    let mut known = agents.0.borrow_mut();
    let wanted = if session.is_mirror() {
        session.agents_news.changes
    } else {
        known.news.changes
    };
    if known.read != Some(wanted) && (session.is_mirror() || known.read.is_none()) {
        known.read = Some(wanted);
        let saved = session.db.read(cx).store.setting(MODELS_SETTING);
        known.models = match saved.map(|s| s.map(|s| serde_json::from_str(&s))) {
            Ok(Some(Ok(saved))) => saved,
            Ok(None) => HashMap::new(),
            Ok(Some(Err(error))) => {
                eprintln!("エージェントのモデルの一覧を読めませんでした: {error}");
                HashMap::new()
            }
            Err(error) => {
                eprintln!("エージェントのモデルの一覧を読めませんでした: {error}");
                HashMap::new()
            }
        };
    }
    known.models.get(&target.key()).cloned()
}

pub fn load(session: &Session, cx: &mut App) {
    if session.is_mirror() {
        return;
    }
    cx.default_global::<Agents>();
    let any = Target {
        provider: session.provider,
        shell: None,
        model: String::new(),
    };
    models(session, &any, cx);
    {
        let mut known = cx.default_global::<Agents>().0.borrow_mut();
        let linked = known.models.keys().cloned().collect();
        if known.news.linked == linked {
            return;
        }
        known.news.linked = linked;
    }
    tell(cx);
}

pub fn connected(target: &Target, cx: &mut App) {
    if models(shared(cx).read(cx), target, cx).is_none() {
        learn(target, Vec::new(), cx);
    }
}

pub fn is_fresh(target: &Target, cx: &App) -> bool {
    cx.try_global::<Agents>()
        .is_some_and(|agents| agents.0.borrow().fresh.contains_key(&target.key()))
}

pub fn news(cx: &App) -> News {
    cx.try_global::<Agents>()
        .map(|agents| agents.0.borrow().news.clone())
        .unwrap_or_default()
}

pub fn search_due(place: Option<&str>, cx: &mut App) -> bool {
    let now = cx.background_executor().now();
    let mut known = cx.default_global::<Agents>().0.borrow_mut();
    let place = place.map(str::to_owned);
    let sought = known.sought_at.get(&place);
    if sought.is_some_and(|at| now - *at < SOUGHT_FOR) {
        return false;
    }
    known.sought_at.insert(place, now);
    true
}

pub fn found_here(found: Vec<String>, cx: &mut App) {
    {
        let mut known = cx.default_global::<Agents>().0.borrow_mut();
        known.news.found = found;
        known.news.sought = true;
    }
    tell(cx);
}

pub fn found_in(shell: Option<&str>, found: Vec<String>, cx: &mut App) {
    let Some(shell) = shell else {
        return found_here(found, cx);
    };
    {
        let mut known = cx.default_global::<Agents>().0.borrow_mut();
        known.news.elsewhere.insert(shell.to_owned(), found);
    }
    tell(cx);
}

pub fn keyed_here(keyed: Vec<String>, cx: &mut App) {
    cx.default_global::<Agents>().0.borrow_mut().news.keyed = Some(keyed);
    tell(cx);
}

pub fn key_changed(provider: Provider, has_key: bool, cx: &mut App) {
    if let Some(keyed) = &mut cx.default_global::<Agents>().0.borrow_mut().news.keyed {
        keyed.retain(|id| id != provider.as_str());
        if has_key {
            keyed.push(provider.as_str().to_owned());
        }
    }
    tell(cx);
}

fn tell(cx: &mut App) {
    cx.defer(|cx| {
        if !cx.has_global::<SharedSession>() {
            return;
        }
        let news = news(cx);
        for session in sessions(cx) {
            if session.read(cx).agents_news != news {
                session.update(cx, |s, cx| {
                    s.agents_news = news.clone();
                    cx.notify();
                });
            }
        }
    });
}

fn sessions(cx: &App) -> Vec<Entity<Session>> {
    let root = shared(cx);
    let mut sessions = vec![root.clone()];
    sessions.extend(root.read(cx).guests.iter().map(|g| g.session.clone()));
    sessions.extend(root.read(cx).parallel.iter().map(|p| p.session.clone()));
    sessions
}

pub fn ask_again(target: &Target, cx: &mut App) {
    let key = target.key();
    let mut known = cx.default_global::<Agents>().0.borrow_mut();
    if !known.fresh.contains_key(&key) {
        known.asked.retain(|(asked, _), _| *asked != key);
    }
}

pub fn look_up(
    session: &Session,
    target: Target,
    again: bool,
    asker: Option<WeakEntity<Session>>,
    cx: &mut App,
) {
    let Some(compat) = target.provider.compat().filter(|c| c.is_agent()) else {
        return;
    };
    if compat.base.is_empty() {
        return;
    }
    let listed = models(session, &target, cx);
    let at = (target.key(), target.model.clone());
    let now = cx.background_executor().now();
    let standard_moves = {
        let mut known = cx.default_global::<Agents>().0.borrow_mut();
        let recent = |when: Option<&Instant>| when.is_some_and(|when| now - *when < FRESH_FOR);
        let told = recent(known.fresh.get(&at.0))
            && listed.is_some_and(|models| has_settings(&models, &target.model));
        if known.news.asking.contains(&at) || (!again && (told || recent(known.asked.get(&at)))) {
            return;
        }
        known.asked.insert(at.clone(), now);
        known.news.asking.push(at.clone());
        known.running.push(Running {
            target: target.clone(),
            asker: asker.clone(),
        });
        known.standard_moves
    };
    let shell = crate::term::agent_shell(target.shell.as_deref(), cx);
    let ask = cx.default_global::<Agents>().0.borrow().ask.0.clone();
    share_soon(target.clone(), cx);
    cx.spawn(async move |cx| {
        let model = target.model.clone();
        let result = cx
            .background_executor()
            .spawn(async move { ask(compat, &shell, &model) })
            .await;
        cx.update(|cx| {
            {
                let mut known = cx.default_global::<Agents>().0.borrow_mut();
                if target.shell.is_none() && known.standard_moves != standard_moves {
                    return;
                }
                known.news.asking.retain(|asking| *asking != at);
                known.running.retain(|running| running.target != target);
            }
            match result {
                Ok(listed) => learn(&target, listed, cx),
                Err(e) => {
                    let fault =
                        SharedString::from(say!("モデルの一覧を取得できませんでした: {e}", e));
                    cx.default_global::<Agents>()
                        .0
                        .borrow_mut()
                        .news
                        .faults
                        .insert(at.0.clone(), fault.clone());
                    if let Some(asker) = asker.and_then(|asker| asker.upgrade()) {
                        asker.update(cx, |s, cx| {
                            s.error = Some(fault);
                            cx.notify();
                        });
                    }
                    share(&target, None, cx);
                }
            }
        });
    })
    .detach();
}

pub fn standard_shell_moved(cx: &mut App) {
    let mut known = cx.default_global::<Agents>().0.borrow_mut();
    known.fresh.retain(|key, _| !key.ends_with('|'));
    known.asked.retain(|(key, _), _| !key.ends_with('|'));
    known.news.faults.retain(|key, _| !key.ends_with('|'));
    known.news.asking.retain(|(key, _)| !key.ends_with('|'));
    known.standard_moves += 1;
    known.news.sought = false;
    known.sought_at.remove(&None);
    let (outdated, running) = std::mem::take(&mut known.running)
        .into_iter()
        .partition::<Vec<_>, _>(|running| running.target.shell.is_none());
    known.running = running;
    drop(known);
    cx.defer(move |cx| {
        if cx.has_global::<SharedSession>() {
            shared(cx).update(cx, |s, cx| {
                for Running { target, asker } in outdated {
                    look_up(s, target, false, asker, cx);
                }
                s.standard_shell_moved(cx);
            });
        }
    });
}

pub fn learn(target: &Target, listed: Vec<CatalogModel>, cx: &mut App) {
    let root = shared(cx);
    let key = target.key();
    let before = models(root.read(cx), target, cx);
    let merged = acp::with_known_settings(listed, before.as_deref().map_or(&[], Vec::as_slice));
    let updated = before
        .as_deref()
        .is_some_and(|before| version(before) != version(&merged));
    let changed = before.is_none_or(|before| *before != merged);
    let named: Vec<(String, Option<String>)> = merged
        .iter()
        .filter(|m| !m.id.is_empty())
        .map(|m| (m.id.clone(), m.name.clone()))
        .collect();
    let now = cx.background_executor().now();
    let told = !merged.is_empty();
    let (json, healed) = {
        let mut known = cx.default_global::<Agents>().0.borrow_mut();
        known.fresh.insert(key.clone(), now);
        if updated {
            known
                .asked
                .retain(|(asked, model), _| *asked != key || *model == target.model);
        }
        let healed = known.news.faults.remove(&key);
        known.news.linked.insert(key.clone());
        if changed {
            known.models.insert(key, Arc::new(merged));
            known.news.changes += 1;
            known.read = Some(known.news.changes);
        }
        let sorted: std::collections::BTreeMap<&String, &Models> = known.models.iter().collect();
        (changed.then(|| serde_json::to_string(&sorted)), healed)
    };
    match json {
        Some(Ok(json)) => {
            root.update(cx, |s, cx| {
                let error = s.error.take();
                if s.save_setting(MODELS_SETTING, &json, cx) {
                    s.error = error;
                }
            });
        }
        Some(Err(e)) => root.update(cx, |s, _| {
            s.error = Some(say!("モデルの一覧を保存できませんでした: {e}", e).into())
        }),
        None => {}
    }
    if changed && told {
        root.update(cx, |s, cx| {
            let ids = named.iter().map(|(id, _)| id.clone()).collect();
            s.save_listed(target.provider, Some(ids), None, cx);
            s.keep_names(&named, cx);
        });
    }
    share(target, healed, cx);
}

fn share_soon(target: Target, cx: &mut App) {
    cx.defer(move |cx| share(&target, None, cx));
}

fn share(target: &Target, healed: Option<SharedString>, cx: &mut App) {
    let news = news(cx);
    let key = target.key();
    for session in sessions(cx) {
        session.update(cx, |s, cx| {
            let uses = s.agent_target().is_some_and(|t| t.key() == key);
            if uses {
                s.take_agent_models(cx);
            }
            if healed.is_some() && s.error == healed {
                s.error = None;
                cx.notify();
            }
            if uses || s.agents_news != news {
                s.agents_news = news.clone();
                cx.notify();
            }
        });
    }
}
