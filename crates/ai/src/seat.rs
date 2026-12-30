use malakt_words::say;
use std::collections::BTreeMap;

use malakt_core::Store;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::provider::{
    current_id, CatalogModel, Compat, Effort, Provider, Shape, FORMER_GROK_BUILD, UNIFIED,
};

pub const PROVIDER: &str = "ai.provider";
pub const CUSTOM: &str = "ai.custom";
pub const LISTED: &str = "ai.listed";
pub const EFFORTS: &str = "ai.efforts";
pub const PARAMS: &str = "ai.cursor_params";
pub const BOTS: &str = "ai.bot.ai";
pub const ROUTINES: &str = "ai.routine.ai";
pub const START_SHELLS: &str = "ai.start_shells";
const LEGACY_EFFORT: &str = "ai.effort";

pub fn model_key(provider: Provider) -> String {
    format!("ai.model.{}", provider.as_str())
}

pub fn effort_key(provider: Provider, model: &str) -> String {
    level_key(provider.as_str(), model)
}

fn level_key(service: &str, model: &str) -> String {
    format!("{service}:{model}")
}

pub fn listed_key(provider: Provider) -> String {
    match provider.compat() {
        Some(compat) => format!(
            "{}|{}|{}",
            provider.as_str(),
            compat.base,
            compat.shape.as_str()
        ),
        None => provider.as_str().to_owned(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    #[serde(deserialize_with = "service_id")]
    pub provider: String,
    pub model: String,
    pub effort: Effort,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
}

impl Choice {
    pub fn read(v: &Value) -> Option<Self> {
        Some(Self {
            provider: current_id(v["provider"].as_str()?).to_owned(),
            model: v["model"].as_str()?.to_owned(),
            effort: v["effort"].as_str().map_or(Effort::Default, Effort::read),
            shell: v["shell"].as_str().map(str::to_owned),
        })
    }

    pub fn json(&self) -> Value {
        json!(self)
    }

    pub fn changed_over(&self, opened: &Self, latest: &Self) -> Self {
        if [opened, latest].iter().any(|c| c.provider != self.provider) {
            return self.clone();
        }
        let mut merged = latest.clone();
        if self.model != opened.model {
            merged.model.clone_from(&self.model);
            merged.effort = self.effort;
        }
        if self.effort != opened.effort {
            merged.effort = self.effort;
        }
        if self.shell != opened.shell {
            merged.shell.clone_from(&self.shell);
        }
        merged
    }
}

fn service_id<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(current_id(&String::deserialize(deserializer)?).to_owned())
}

fn take_over<T>(saved: &mut BTreeMap<String, T>, former: &str, now: &str) {
    let found: Vec<String> = saved
        .keys()
        .filter(|key| key.starts_with(former))
        .cloned()
        .collect();
    for key in found {
        let next = format!("{now}{}", &key[former.len()..]);
        if let Some(value) = saved.remove(&key) {
            saved.entry(next).or_insert(value);
        }
    }
}

pub type Choices = BTreeMap<String, Choice>;

fn choices_from(saved: &str) -> Result<Choices, String> {
    let saved: BTreeMap<String, Value> = serde_json::from_str(saved).map_err(|e| e.to_string())?;
    Ok(saved
        .into_iter()
        .filter_map(|(id, v)| Some((id, Choice::read(&v)?)))
        .collect())
}

fn customs_from(saved: &str) -> Result<Vec<Provider>, String> {
    let list: Vec<Value> = serde_json::from_str(saved).map_err(|e| e.to_string())?;
    Ok(list
        .iter()
        .filter_map(|v| {
            let number = u32::try_from(v["n"].as_u64()?).ok()?;
            Some(Provider::Compat(Compat::custom_cached(
                number,
                v["name"].as_str().unwrap_or_default(),
                v["url"].as_str().unwrap_or_default(),
                v["api"]
                    .as_str()
                    .and_then(Shape::parse)
                    .unwrap_or(Shape::OpenAi),
            )))
        })
        .collect())
}

fn text(table: &impl Serialize) -> String {
    serde_json::to_string(table).expect("文字列だけの表は JSON にできる")
}

fn put(store: &mut Store, key: &str, value: Option<&str>) -> Result<(), String> {
    store
        .set_setting(key, value)
        .map_err(|e| say!("AI の設定を保存できませんでした: {e}", e))
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    pub models: Vec<String>,
    #[serde(default)]
    pub catalog: Vec<CatalogModel>,
}

impl Listed {
    pub fn ids(&self) -> Vec<String> {
        if !self.models.is_empty() {
            return self.models.clone();
        }
        self.catalog
            .iter()
            .filter(|m| m.api.is_some())
            .map(|m| m.id.clone())
            .collect()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Lists(BTreeMap<String, Listed>);

impl Lists {
    pub fn read(store: &Store) -> Option<Self> {
        serde_json::from_str(&store.setting(LISTED).ok()??).ok()
    }

    pub fn of(&self, provider: Provider) -> Option<&Listed> {
        self.0.get(&listed_key(provider))
    }

    pub fn put(
        &mut self,
        store: &mut Store,
        provider: Provider,
        listed: Listed,
    ) -> Result<bool, String> {
        if self.of(provider) == Some(&listed) {
            return Ok(false);
        }
        let mut next = self.clone();
        next.0.insert(listed_key(provider), listed);
        put(store, LISTED, Some(&text(&next)))?;
        *self = next;
        Ok(true)
    }

    pub fn told(&self, provider: Provider, model: &str) -> Option<Vec<String>> {
        told(&self.of(provider)?.catalog, model)
    }

    fn newest(&self, provider: Provider) -> Option<String> {
        provider
            .recommended(&self.of(provider)?.ids())
            .into_iter()
            .next()
    }
}

pub fn told(catalog: &[CatalogModel], model: &str) -> Option<Vec<String>> {
    let found = catalog.iter().find(|m| m.id == model)?;
    Some(found.efforts.clone())
}

pub fn offered(provider: Provider, told: Option<&[String]>) -> Vec<Effort> {
    if !provider.supports_effort() {
        return Vec::new();
    }
    let told = match told {
        Some(told) => told,
        None if provider == Provider::Local => &[],
        None => return Effort::ALL.to_vec(),
    };
    let mut offered = Effort::ALL.to_vec();
    offered.retain(|e| e.wire().is_none_or(|wire| told.iter().any(|t| t == wire)));
    match offered.len() {
        1 => Vec::new(),
        _ => offered,
    }
}

pub fn model_groups<S>(
    provider: Provider,
    current: &str,
    listed: &[S],
    hit: impl Fn(&str) -> bool,
) -> Vec<(S, Vec<S>)>
where
    S: AsRef<str> + From<String> + Clone + Ord,
{
    let known = |id: &str, among: &[S]| among.iter().any(|one| one.as_ref() == id);
    let mut groups: Vec<(S, Vec<S>)> = Vec::new();
    let mut put =
        |group: String, id: S| match groups.iter_mut().find(|(name, _)| name.as_ref() == group) {
            Some((_, ids)) => ids.push(id),
            None => groups.push((group.into(), vec![id])),
        };
    let mut rest: Vec<S> = listed.to_vec();
    if !current.is_empty() && !known(current, listed) {
        rest.push(current.to_owned().into());
    }
    rest.retain(|id| !id.as_ref().is_empty() && hit(id.as_ref()));
    let mut presets: Vec<S> = provider
        .recommended(listed)
        .into_iter()
        .map(S::from)
        .collect();
    presets.retain(|id| hit(id.as_ref()));
    let mut seen: std::collections::HashSet<String> =
        presets.iter().map(|id| id.as_ref().to_owned()).collect();
    rest.retain(|id| seen.insert(id.as_ref().to_owned()));
    if provider.is_agent() {
        for id in presets {
            put(say!("おすすめ").to_owned(), id);
        }
        for id in rest {
            let maker = id.as_ref().split_once('/').map(|(maker, _)| maker);
            put(maker.unwrap_or(provider.label()).to_owned(), id);
        }
        return groups;
    }
    rest.sort();
    for id in presets {
        put(say!("おすすめ").to_owned(), id);
    }
    for id in rest {
        let family = id.as_ref().chars().take_while(char::is_ascii_alphabetic);
        put(family.collect(), id);
    }
    groups
}

pub fn sent(provider: Provider, told: Option<&[String]>, effort: Effort) -> Effort {
    match told.filter(|_| !provider.is_agent()) {
        Some(told) if !effort.wire().is_some_and(|e| told.iter().any(|t| t == e)) => {
            Effort::Default
        }
        _ => effort,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Offered {
    pub id: String,
    pub model: String,
    pub effort: bool,
    pub free: bool,
    pub depths: Vec<String>,
    pub told: BTreeMap<String, Vec<String>>,
    #[serde(skip)]
    pub ready: bool,
}

impl Offered {
    fn offers(&self, model: &str, effort: &str) -> bool {
        match self.told.get(model) {
            None if self.free => true,
            told => self.effort && told.unwrap_or(&self.depths).iter().any(|own| own == effort),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Wish {
    pub service: String,
    pub model: String,
    pub effort: String,
    pub insists: bool,
    pub wanted: String,
    pub standard: String,
    pub efforts: BTreeMap<String, String>,
    pub earlier: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Seated {
    pub service: String,
    pub model: String,
    pub effort: String,
    pub ready: bool,
    pub kept: bool,
}

pub fn seated(services: &[Offered], wish: &Wish) -> Seated {
    fn first<'a>(among: &[&'a str]) -> &'a str {
        let mut among = among.iter().copied();
        among.find(|one| !one.is_empty()).unwrap_or_default()
    }
    let named = |id: &str| services.iter().find(|one| one.id == id);
    let usable = || named(&wish.service).is_some_and(|one| one.ready);
    let kept = wish.service.is_empty() || wish.insists || usable();
    let [service, model, effort] = match kept {
        true => [&*wish.service, &*wish.model, &*wish.effort],
        false => [""; 3],
    };
    let usual = Provider::Claude.as_str();
    let service = first(&[service, &wish.wanted, &wish.standard, usual]);
    let nothing = Offered::default();
    let own = named(service).or(services.first()).unwrap_or(&nothing);
    let model = first(&[model, &own.model]);
    let level = wish.efforts.get(&level_key(&own.id, model));
    let level = level.map(String::as_str).unwrap_or_default();
    let usual = Effort::Default.as_str();
    let effort = first(&[effort, level, &wish.earlier, usual]);
    let effort = if own.offers(model, effort) {
        effort
    } else {
        usual
    };
    Seated {
        service: own.id.clone(),
        model: model.to_owned(),
        effort: effort.to_owned(),
        ready: own.ready,
        kept,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seats {
    pub customs: Vec<Provider>,
    pub models: BTreeMap<String, String>,
    pub efforts: BTreeMap<String, Effort>,
    pub params: BTreeMap<String, String>,
    pub bots: Choices,
    pub routines: Choices,
    pub last: Choice,
    #[serde(default)]
    pub starts: BTreeMap<String, String>,
    #[serde(default)]
    pub start_shells: BTreeMap<String, Option<String>>,
}

pub struct Loaded {
    pub seats: Seats,
    pub lists: Lists,
    pub legacy_effort: bool,
    pub error: Option<String>,
}

impl Seats {
    pub fn load(store: &Store) -> Loaded {
        let mut error = None;
        let mut read = |key: &str| {
            store.setting(key).unwrap_or_else(|e| {
                error = Some(say!("AI の設定を読めませんでした: {e}", e));
                None
            })
        };
        let tables = [
            EFFORTS,
            PARAMS,
            CUSTOM,
            LISTED,
            BOTS,
            ROUTINES,
            START_SHELLS,
        ];
        let [efforts, params, customs, listed, bots, routines, start_shells] =
            tables.map(&mut read);
        let provider = read(PROVIDER);
        let legacy = match efforts {
            Some(_) => None,
            None => read(LEGACY_EFFORT).and_then(|v| Effort::parse(&v)),
        };
        let mut broken = None;
        let mut fail = |what: &str, e: String| {
            broken = Some(say!("{what}を読めませんでした: {e}", what, e));
        };
        fn table<T: Default>(
            saved: Option<String>,
            read: impl Fn(&str) -> Result<T, String>,
            fail: impl FnOnce(String),
        ) -> T {
            let read = saved.map_or_else(|| Ok(T::default()), |saved| read(&saved));
            read.unwrap_or_else(|e| {
                fail(e);
                T::default()
            })
        }
        fn plain<T: serde::de::DeserializeOwned>(saved: &str) -> Result<T, String> {
            serde_json::from_str(saved).map_err(|e| e.to_string())
        }
        let efforts = table(efforts, plain, |e| {
            fail(say!("モデルごとの考える深さ"; "read"), e)
        });
        let params = table(params, plain, |e| {
            fail(say!("Grok Build のモデルごとの effort と Fast "; "read"), e)
        });
        let customs = table(customs, customs_from, |e| {
            fail(say!("追加したサービス"; "read"), e)
        });
        let lists: Lists = table(listed, plain, |e| {
            fail(say!("保存したモデルの一覧"; "read"), e)
        });
        let bots = table(bots, choices_from, |e| {
            fail(say!("botごとの AI "; "read"), e)
        });
        let routines = table(routines, choices_from, |e| {
            fail(say!("ルーティンごとの AI "; "read"), e)
        });
        let start_shells = table(start_shells, plain, |e| {
            fail(say!("サービスごとのシェル"; "read"), e)
        });
        let mut efforts: BTreeMap<String, Effort> = efforts;
        take_over(
            &mut efforts,
            &level_key(FORMER_GROK_BUILD, ""),
            &level_key(UNIFIED, ""),
        );
        let mut start_shells: BTreeMap<String, Option<String>> = start_shells;
        take_over(&mut start_shells, FORMER_GROK_BUILD, UNIFIED);
        let mut seats = Self {
            customs,
            models: BTreeMap::new(),
            efforts,
            params,
            bots,
            routines,
            last: Choice {
                provider: String::new(),
                model: String::new(),
                effort: Effort::Default,
                shell: None,
            },
            starts: BTreeMap::new(),
            start_shells,
        };
        for p in seats.providers() {
            let former = (p.as_str() == UNIFIED).then(|| format!("ai.model.{FORMER_GROK_BUILD}"));
            let saved = read(&model_key(p)).or_else(|| former.and_then(|key| read(&key)));
            if let Some(model) = saved.or_else(|| lists.newest(p)) {
                seats.models.insert(p.as_str().to_owned(), model);
            }
        }
        let provider = provider
            .and_then(|name| seats.provider_named(&name))
            .unwrap_or(Provider::Claude);
        if let Some(effort) = legacy {
            if provider.supports_effort() {
                let model = seats.model_of(provider).to_owned();
                seats.keep_effort(provider, &model, effort);
            }
        }
        seats.last = seats.choice_of(provider, None);
        Loaded {
            seats,
            lists,
            legacy_effort: legacy.is_some(),
            error: broken.or(error),
        }
    }

    pub fn providers(&self) -> Vec<Provider> {
        Provider::ALL
            .into_iter()
            .chain(self.customs.iter().copied())
            .collect()
    }

    pub fn provider_named(&self, name: &str) -> Option<Provider> {
        let name = current_id(name);
        self.providers().into_iter().find(|p| p.as_str() == name)
    }

    pub fn model_of(&self, provider: Provider) -> &str {
        self.models
            .get(provider.as_str())
            .map_or_else(|| provider.default_model(), String::as_str)
    }

    pub fn effort_of(&self, provider: Provider, model: &str) -> Effort {
        match provider.supports_effort() {
            true => self.level(provider.as_str(), model),
            false => Effort::Default,
        }
    }

    pub fn level(&self, service: &str, model: &str) -> Effort {
        let kept = self.efforts.get(&level_key(service, model));
        kept.copied().unwrap_or(Effort::Default)
    }

    pub fn choice_of(&self, provider: Provider, model: Option<&str>) -> Choice {
        let start = self.starts.get(provider.as_str()).map(String::as_str);
        let model = model.or(start).unwrap_or_else(|| self.model_of(provider));
        Choice {
            provider: provider.as_str().to_owned(),
            model: model.to_owned(),
            effort: self.effort_of(provider, model),
            shell: None,
        }
    }

    pub fn shell_beside(
        &self,
        provider: Provider,
        now: Option<&Choice>,
        otherwise: &Option<String>,
    ) -> Option<String> {
        let on_agent = |now: &&Choice| {
            self.provider_named(&now.provider)
                .is_some_and(|p| p.is_agent())
        };
        let agent = now.filter(on_agent).map(|now| &now.shell);
        let start = self.start_shells.get(provider.as_str());
        agent.or(start).unwrap_or(otherwise).clone()
    }

    fn known(&self, choices: &Choices, id: &str) -> Option<Choice> {
        choices
            .get(id)
            .filter(|c| self.provider_named(&c.provider).is_some())
            .cloned()
    }

    pub fn bot(&self, id: &str) -> Choice {
        self.known(&self.bots, id)
            .unwrap_or_else(|| self.last.clone())
    }

    pub fn routine(&self, id: &str) -> Option<Choice> {
        self.known(&self.routines, id)
    }

    fn fit(&self, mut choice: Choice) -> Result<Choice, String> {
        let provider = self
            .provider_named(&choice.provider)
            .ok_or_else(|| say!("サービス {service} がありません", service = choice.provider))?;
        choice.model = choice.model.trim().to_owned();
        if choice.model.is_empty() {
            choice.model = self.model_of(provider).to_owned();
        }
        if !provider.supports_effort() {
            choice.effort = Effort::Default;
        }
        if !provider.is_agent() {
            choice.shell = None;
        }
        Ok(choice)
    }

    fn every_bot(&self, store: &Store) -> Result<Choices, String> {
        let mut all = self.bots.clone();
        let bots = store
            .ai_bots()
            .map_err(|e| say!("AI bot を読めませんでした: {e}", e))?;
        for bot in bots {
            all.entry(bot.id).or_insert_with(|| self.last.clone());
        }
        Ok(all)
    }

    fn save_bot(&mut self, store: &mut Store, id: &str, choice: Choice) -> Result<bool, String> {
        let mut all = self.every_bot(store)?;
        all.insert(id.to_owned(), choice);
        if all == self.bots {
            return Ok(false);
        }
        put(store, BOTS, Some(&text(&all)))?;
        self.bots = all;
        Ok(true)
    }

    pub fn set_bot(
        &mut self,
        store: &mut Store,
        id: &str,
        choice: Choice,
    ) -> Result<Option<Choice>, String> {
        let choice = self.fit(choice)?;
        if self.bots.get(id) == Some(&choice) {
            return Ok(None);
        }
        self.save_bot(store, id, choice.clone())?;
        Ok(Some(choice))
    }

    pub fn pick_for_bot(
        &mut self,
        store: &mut Store,
        id: &str,
        choice: Choice,
    ) -> Result<bool, String> {
        let saved = self.save_bot(store, id, choice.clone())?;
        self.last = choice;
        Ok(saved)
    }

    pub fn set_routine(
        &mut self,
        store: &mut Store,
        id: &str,
        choice: Option<Choice>,
    ) -> Result<bool, String> {
        let choice = choice.map(|choice| self.fit(choice)).transpose()?;
        if self.routines.get(id) == choice.as_ref() {
            return Ok(false);
        }
        let mut all = self.routines.clone();
        match choice {
            Some(choice) => all.insert(id.to_owned(), choice),
            None => all.remove(id),
        };
        put(store, ROUTINES, Some(&text(&all)))?;
        self.routines = all;
        Ok(true)
    }

    pub fn untouched(&self, store: &Store) -> Result<bool, String> {
        let fail = |e| say!("AI の設定を読めませんでした: {e}", e);
        let models = self.providers().into_iter().map(model_key);
        for key in models.chain([PROVIDER.to_owned(), LEGACY_EFFORT.to_owned()]) {
            if store.setting(&key).map_err(fail)?.is_some() {
                return Ok(false);
            }
        }
        Ok(self.customs.is_empty()
            && self.efforts.is_empty()
            && self.params.is_empty()
            && self.bots.is_empty()
            && self.routines.is_empty()
            && self.start_shells.is_empty())
    }

    pub fn start_with(&mut self, store: &mut Store, provider: Provider) -> Result<(), String> {
        Self::save_provider(store, provider)?;
        self.start(provider);
        self.last = self.choice_of(provider, None);
        Ok(())
    }

    pub fn save_provider(store: &mut Store, provider: Provider) -> Result<(), String> {
        put(store, PROVIDER, Some(provider.as_str()))
    }

    pub fn keep_model(&mut self, provider: Provider, model: &str) {
        self.models
            .insert(provider.as_str().to_owned(), model.to_owned());
    }

    pub fn choose_model(&mut self, provider: Provider, model: &str) {
        self.starts.remove(provider.as_str());
        self.keep_model(provider, model);
    }

    pub fn start(&mut self, provider: Provider) {
        if let Some(model) = self.starts.remove(provider.as_str()) {
            self.keep_model(provider, &model);
        }
    }

    pub fn save_start(&mut self, store: &mut Store, choice: &Choice) -> Result<(), String> {
        let provider = self
            .provider_named(&choice.provider)
            .ok_or_else(|| say!("サービス {service} がありません", service = choice.provider))?;
        let now = self.choice_of(provider, None);
        if (&now.model, now.effort) == (&choice.model, choice.effort) {
            return Ok(());
        }
        self.pin_bots_following(store, &choice.provider)?;
        let reopened = Self::load(store).seats;
        if [now.model.as_str(), reopened.model_of(provider)] != [choice.model.as_str(); 2] {
            put(store, &model_key(provider), Some(&choice.model))?;
            self.starts
                .insert(choice.provider.clone(), choice.model.clone());
        }
        self.save_effort(store, provider, &choice.model, choice.effort)?;
        Ok(())
    }

    fn pin_bots_following(&mut self, store: &mut Store, service: &str) -> Result<(), String> {
        if self.last.provider != service {
            return Ok(());
        }
        let all = self.every_bot(store)?;
        if all != self.bots {
            put(store, BOTS, Some(&text(&all)))?;
            self.bots = all;
        }
        Ok(())
    }

    pub fn keep_picked_model(
        &mut self,
        store: &mut Store,
        provider: Provider,
        model: &str,
    ) -> Result<(), String> {
        self.pin_bots_following(store, provider.as_str())?;
        put(store, &model_key(provider), Some(model))?;
        self.starts
            .insert(provider.as_str().to_owned(), model.to_owned());
        Ok(())
    }

    pub fn save_start_shell(
        &mut self,
        store: &mut Store,
        provider: Provider,
        shell: Option<String>,
    ) -> Result<(), String> {
        let mut next = self.start_shells.clone();
        next.insert(provider.as_str().to_owned(), shell);
        self.save_start_shells(store, next)
    }

    fn save_start_shells(
        &mut self,
        store: &mut Store,
        next: BTreeMap<String, Option<String>>,
    ) -> Result<(), String> {
        if next != self.start_shells {
            let saved = (!next.is_empty()).then(|| text(&next));
            put(store, START_SHELLS, saved.as_deref())?;
            self.start_shells = next;
        }
        Ok(())
    }

    pub fn save_model(
        &mut self,
        store: &mut Store,
        provider: Provider,
        model: &str,
    ) -> Result<(), String> {
        put(store, &model_key(provider), Some(model))?;
        self.choose_model(provider, model);
        Ok(())
    }

    pub fn forget_model(&mut self, store: &mut Store, provider: Provider) -> Result<(), String> {
        put(store, &model_key(provider), None)?;
        self.models.remove(provider.as_str());
        self.starts.remove(provider.as_str());
        let mut shells = self.start_shells.clone();
        shells.remove(provider.as_str());
        self.save_start_shells(store, shells)
    }

    pub fn keep_effort(&mut self, provider: Provider, model: &str, effort: Effort) {
        self.keep_level(provider.as_str(), model, effort);
    }

    fn keep_level(&mut self, service: &str, model: &str, effort: Effort) {
        let key = level_key(service, model);
        if effort == Effort::Default {
            self.efforts.remove(&key);
        } else {
            self.efforts.insert(key, effort);
        }
    }

    pub fn save_effort(
        &mut self,
        store: &mut Store,
        provider: Provider,
        model: &str,
        effort: Effort,
    ) -> Result<bool, String> {
        self.save_level(store, provider.as_str(), model, effort)
    }

    pub fn save_level(
        &mut self,
        store: &mut Store,
        service: &str,
        model: &str,
        effort: Effort,
    ) -> Result<bool, String> {
        let mut next = self.clone();
        next.keep_level(service, model, effort);
        self.save_efforts(store, next.efforts)
    }

    pub fn bring_level(
        &mut self,
        store: &mut Store,
        models: &[(String, String)],
        effort: Effort,
    ) -> Result<bool, String> {
        let mut next = self.clone();
        for (service, model) in models {
            if !next.efforts.contains_key(&level_key(service, model)) {
                next.keep_level(service, model, effort);
            }
        }
        self.save_efforts(store, next.efforts)
    }

    pub fn put_bot(&mut self, store: &mut Store, id: &str, choice: Choice) -> Result<(), String> {
        let mut all = self.bots.clone();
        all.insert(id.to_owned(), choice);
        if all != self.bots {
            put(store, BOTS, Some(&text(&all)))?;
            self.bots = all;
        }
        Ok(())
    }

    pub fn bring_bots(&mut self, store: &mut Store, brought: Choices) -> Result<(), String> {
        let mut all = brought;
        all.extend(self.bots.clone());
        put(store, BOTS, Some(&text(&all)))?;
        self.bots = all;
        Ok(())
    }

    fn save_efforts(
        &mut self,
        store: &mut Store,
        efforts: BTreeMap<String, Effort>,
    ) -> Result<bool, String> {
        if efforts == self.efforts {
            return Ok(false);
        }
        put(store, EFFORTS, Some(&text(&efforts)))?;
        self.efforts = efforts;
        Ok(true)
    }

    pub fn move_legacy_effort(&self, store: &mut Store) -> Result<(), String> {
        put(store, EFFORTS, Some(&text(&self.efforts)))?;
        put(store, LEGACY_EFFORT, None)
    }

    pub fn save_params(
        &mut self,
        store: &mut Store,
        picked: BTreeMap<String, String>,
    ) -> Result<bool, String> {
        let mut params = self.params.clone();
        params.extend(picked);
        if params == self.params {
            return Ok(false);
        }
        put(store, PARAMS, Some(&text(&params)))?;
        self.params = params;
        Ok(true)
    }

    pub fn reread_customs(&mut self, store: &Store) {
        let saved = store.setting(CUSTOM).ok().flatten();
        if let Some(customs) = saved.and_then(|saved| customs_from(&saved).ok()) {
            self.customs = customs;
        }
    }

    pub fn save_customs(
        &mut self,
        store: &mut Store,
        customs: Vec<Provider>,
    ) -> Result<(), String> {
        let list: Vec<Value> = customs
            .iter()
            .filter_map(|p| p.compat())
            .map(|c| {
                json!({"n": c.number(), "name": c.name, "url": c.base, "api": c.shape.as_str()})
            })
            .collect();
        put(store, CUSTOM, Some(&text(&list)))?;
        self.customs = customs;
        Ok(())
    }

    pub fn add_custom(&mut self, store: &mut Store) -> Result<Provider, String> {
        let numbers = self.customs.iter().filter_map(|p| p.compat()?.number());
        let number = numbers.max().unwrap_or(0) + 1;
        let name = (1..)
            .map(|n| say!("サービス {n}", n))
            .find(|name| self.providers().iter().all(|p| p.label() != name))
            .expect("使っていない番号は必ずある");
        let added = Provider::Compat(Compat::custom_cached(number, &name, "", Shape::OpenAi));
        let mut customs = self.customs.clone();
        customs.push(added);
        self.save_customs(store, customs)?;
        Ok(added)
    }

    pub fn remove_custom(&mut self, store: &mut Store, provider: Provider) -> Result<(), String> {
        let mut customs = self.customs.clone();
        customs.retain(|p| *p != provider);
        self.save_customs(store, customs)
    }

    pub fn forget_service(&mut self, store: &mut Store, provider: Provider) -> Result<(), String> {
        self.forget_model(store, provider)?;
        for (key, choices) in [(BOTS, &mut self.bots), (ROUTINES, &mut self.routines)] {
            let mut kept = choices.clone();
            kept.retain(|_, c| c.provider != provider.as_str());
            if kept != *choices {
                put(store, key, Some(&text(&kept)))?;
                *choices = kept;
            }
        }
        let head = effort_key(provider, "");
        let mut efforts = self.efforts.clone();
        efforts.retain(|k, _| !k.starts_with(&head));
        self.save_efforts(store, efforts)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(provider: Provider, model: &str, effort: Effort) -> Choice {
        Choice {
            provider: provider.as_str().to_owned(),
            model: model.to_owned(),
            effort,
            shell: None,
        }
    }

    #[test]
    fn the_settings_of_the_former_grok_build_row_are_read_by_the_unified_row() {
        let mut s = Store::open_in_memory().unwrap();
        let bot =
            json!({"q7xk2mvp": {"provider": "acp-grok", "model": "h3nd8wzr", "effort": "high"}});
        for (key, value) in [
            (PROVIDER, "acp-grok".to_owned()),
            ("ai.model.acp-grok", "k3vn8rtc".to_owned()),
            (EFFORTS, json!({"acp-grok:k3vn8rtc": "low"}).to_string()),
            (START_SHELLS, json!({"acp-grok": "y9fz3wqd"}).to_string()),
            (BOTS, bot.to_string()),
        ] {
            s.set_setting(key, Some(&value)).unwrap();
        }
        let seats = Seats::load(&s).seats;
        let unified = Provider::parse("acp-cursor").unwrap();
        assert_eq!(Provider::parse("acp-grok"), Some(unified));
        assert_eq!(seats.last, choice(unified, "k3vn8rtc", Effort::Low));
        assert_eq!(
            seats.start_shells["acp-cursor"].as_deref(),
            Some("y9fz3wqd")
        );
        assert_eq!(
            seats.bot("q7xk2mvp"),
            choice(unified, "h3nd8wzr", Effort::High)
        );
    }

    fn listed(efforts: &[&str]) -> Listed {
        serde_json::from_value(json!({
            "models": ["q7xk2mvp"],
            "catalog": [{"id": "q7xk2mvp", "name": null, "api": null, "efforts": efforts}],
        }))
        .unwrap()
    }

    fn reopened(store: &Store) -> Seats {
        let loaded = Seats::load(store);
        assert_eq!(loaded.error, None);
        loaded.seats
    }

    #[test]
    fn cursor_over_acp_lists_its_recommended_models_first() {
        let acp = Provider::parse("acp-cursor").unwrap();
        let listed = ["amazon-ergo", "composer-2.5", "grok-4.7"].map(str::to_owned);
        assert_eq!(
            model_groups(acp, "amazon-ergo", &listed, |_| true),
            [
                (
                    "おすすめ".to_owned(),
                    vec!["grok-4.7".to_owned(), "composer-2.5".to_owned()]
                ),
                (
                    "Grok Build (Unified)".to_owned(),
                    vec!["amazon-ergo".to_owned()]
                ),
            ]
        );
    }

    #[test]
    fn nothing_chosen_starts_with_claude_and_its_default_model() {
        let store = Store::open_in_memory().unwrap();
        let seats = reopened(&store);
        let model = Provider::Claude.default_model();
        let first = choice(Provider::Claude, model, Effort::Default);
        assert_eq!(seats.last, first);
        assert_eq!(seats.bot("y9fz3wqd"), first);
        assert_eq!(seats.routine("y9fz3wqd"), None);
        assert_eq!(seats.providers(), Provider::ALL.to_vec());
    }

    #[test]
    fn a_first_service_is_for_every_bot_until_one_is_chosen() {
        let mut store = Store::open_in_memory().unwrap();
        let bot = store.create_ai_bot("q7xk2mvp", "").unwrap().id;
        let mut seats = reopened(&store);
        assert_eq!(seats.untouched(&store), Ok(true));
        let agent = Provider::parse("acp-codex").unwrap();
        seats.start_with(&mut store, agent).unwrap();
        assert_eq!(seats.bot(&bot).provider, "acp-codex");
        let again = reopened(&store);
        assert_eq!(again.bot(&bot).provider, "acp-codex");
        assert_eq!(again.untouched(&store), Ok(false));
    }

    #[test]
    fn a_chosen_model_or_bot_service_counts_as_touched() {
        let mut store = Store::open_in_memory().unwrap();
        let mut seats = reopened(&store);
        seats
            .save_model(&mut store, Provider::Claude, "q7xk2mvp")
            .unwrap();
        assert_eq!(seats.untouched(&store), Ok(false));
        seats.forget_model(&mut store, Provider::Claude).unwrap();
        assert_eq!(seats.untouched(&store), Ok(true));
        let wanted = choice(Provider::Claude, "y9fz3wqd", Effort::Default);
        seats.set_bot(&mut store, "m4rt8zkc", wanted).unwrap();
        assert_eq!(seats.untouched(&store), Ok(false));
    }

    #[test]
    fn a_service_model_and_effort_come_back_after_reopening() {
        let mut store = Store::open_in_memory().unwrap();
        let mut seats = reopened(&store);
        Seats::save_provider(&mut store, Provider::OpenAi).unwrap();
        let (service, model) = (Provider::OpenAi, "q7xk2mvp");
        seats.save_model(&mut store, service, model).unwrap();
        assert_eq!(
            seats.save_effort(&mut store, service, model, Effort::High),
            Ok(true)
        );
        assert_eq!(
            seats.save_effort(&mut store, service, model, Effort::High),
            Ok(false)
        );
        let again = reopened(&store);
        assert_eq!(again.last, choice(service, model, Effort::High));
        assert_eq!(again.model_of(service), model);
        assert_eq!(again.effort_of(service, "y9fz3wqd"), Effort::Default);
        assert_eq!(
            again.choice_of(service, Some("y9fz3wqd")),
            choice(service, "y9fz3wqd", Effort::Default)
        );
        seats
            .save_effort(&mut store, service, model, Effort::Default)
            .unwrap();
        assert_eq!(reopened(&store).effort_of(service, model), Effort::Default);
    }

    #[test]
    fn choosing_for_one_bot_keeps_the_other_bots_as_they_were() {
        let mut store = Store::open_in_memory().unwrap();
        let one = store.create_ai_bot("q7xk2mvp", "").unwrap().id;
        let other = store.create_ai_bot("y9fz3wqd", "").unwrap().id;
        let mut seats = reopened(&store);
        let before = seats.last.clone();
        let wanted = choice(Provider::OpenAi, "m4rt8zkc", Effort::Low);
        seats
            .pick_for_bot(&mut store, &one, wanted.clone())
            .unwrap();
        assert_eq!(seats.last, wanted);
        let again = reopened(&store);
        assert_eq!(again.bot(&one), wanted);
        assert_eq!(again.bot(&other), before);
        let spaced = choice(Provider::OpenAi, " m4rt8zkc ", Effort::Low);
        assert_eq!(
            seats.set_bot(&mut store, &other, spaced),
            Ok(Some(wanted.clone()))
        );
        assert_eq!(seats.set_bot(&mut store, &other, wanted.clone()), Ok(None));
        assert_eq!(reopened(&store).bot(&other), wanted);
    }

    #[test]
    fn what_a_service_starts_with_is_saved_without_moving_a_bot_or_the_talk() {
        for service in [Provider::Claude, Provider::OpenAi] {
            let mut store = Store::open_in_memory().unwrap();
            let bot = store.create_ai_bot("q7xk2mvp", "").unwrap().id;
            let mut seats = reopened(&store);
            let before = seats.bot(&bot);
            let live = seats.model_of(service).to_owned();
            let wanted = choice(service, "y9fz3wqd", Effort::High);
            seats.save_start(&mut store, &wanted).unwrap();
            assert_eq!(seats.model_of(service), live);
            assert_eq!(seats.bot(&bot), before);
            assert_eq!(seats.choice_of(service, None), wanted);
            let again = reopened(&store);
            assert_eq!(again.bot(&bot), before);
            assert_eq!(again.choice_of(service, None), wanted);
            seats.start(service);
            assert_eq!(seats.model_of(service), "y9fz3wqd");
            seats.save_start(&mut store, &wanted).unwrap();
            seats.save_model(&mut store, service, "m4rt8zkc").unwrap();
            assert_eq!(seats.choice_of(service, None).model, "m4rt8zkc");
        }
    }

    #[test]
    fn a_model_picked_beside_the_talk_becomes_the_start_of_its_service() {
        let mut store = Store::open_in_memory().unwrap();
        let bot = store.create_ai_bot("q7xk2mvp", "").unwrap().id;
        let mut seats = reopened(&store);
        let before = seats.bot(&bot);
        let service = Provider::parse("acp-codex").unwrap();
        seats.keep_model(service, "y9fz3wqd");
        seats
            .keep_picked_model(&mut store, service, "y9fz3wqd")
            .unwrap();
        assert_eq!(seats.choice_of(service, None).model, "y9fz3wqd");
        let again = reopened(&store);
        assert_eq!(again.choice_of(service, None).model, "y9fz3wqd");
        assert_eq!(again.bot(&bot), before);
    }

    #[test]
    fn a_depth_chosen_for_a_service_leaves_its_unchosen_model_to_the_list() {
        let mut store = Store::open_in_memory().unwrap();
        let mut seats = reopened(&store);
        let mut wanted = seats.choice_of(Provider::OpenAi, None);
        wanted.effort = Effort::High;
        seats.save_start(&mut store, &wanted).unwrap();
        assert_eq!(reopened(&store).choice_of(Provider::OpenAi, None), wanted);
        assert_eq!(store.setting(&model_key(Provider::OpenAi)).unwrap(), None);
    }

    #[test]
    fn the_shell_a_service_starts_with_comes_back_until_the_service_is_forgotten() {
        let mut store = Store::open_in_memory().unwrap();
        let mut seats = reopened(&store);
        let agent = Provider::parse("acp-codex").unwrap();
        for shell in [Some("q7xk2mvp".to_owned()), None] {
            seats
                .save_start_shell(&mut store, agent, shell.clone())
                .unwrap();
            let again = reopened(&store);
            assert_eq!(again.start_shells.get("acp-codex"), Some(&shell));
            assert_eq!(again.untouched(&store), Ok(false));
        }
        seats.forget_model(&mut store, agent).unwrap();
        assert!(reopened(&store).start_shells.is_empty());
    }

    #[test]
    fn an_agent_runs_in_the_shell_of_the_agent_before_it_or_in_the_one_it_starts_with() {
        let mut store = Store::open_in_memory().unwrap();
        let mut seats = reopened(&store);
        let agent = Provider::parse("acp-codex").unwrap();
        let shell = |name: &str| Some(name.to_owned());
        let mut on_agent = choice(agent, "", Effort::Default);
        on_agent.shell = shell("w5t2");
        let on_api = choice(Provider::OpenAi, "m8x2", Effort::Default);
        let beside = |seats: &Seats, now| seats.shell_beside(agent, now, &shell("h3nd8wzr"));
        assert_eq!(beside(&seats, Some(&on_api)), shell("h3nd8wzr"));
        seats
            .save_start_shell(&mut store, agent, shell("q7xk2mvp"))
            .unwrap();
        assert_eq!(beside(&seats, Some(&on_agent)), shell("w5t2"));
        assert_eq!(beside(&seats, Some(&on_api)), shell("q7xk2mvp"));
    }

    #[test]
    fn only_the_changed_fields_replace_the_latest_choice() {
        let of = |model: &str, effort, shell: &str| Choice {
            shell: Some(shell.to_owned()),
            ..choice(Provider::Claude, model, effort)
        };
        let opened = of("q7xk2mvp", Effort::Low, "m4rt8zkc");
        let latest = of("y9fz3wqd", Effort::High, "h3nd8wzr");
        let (low, medium, high) = (Effort::Low, Effort::Medium, Effort::High);
        for (now, merged) in [
            (opened.clone(), latest.clone()),
            (
                of("k3vn8rtc", low, "m4rt8zkc"),
                of("k3vn8rtc", low, "h3nd8wzr"),
            ),
            (
                of("q7xk2mvp", medium, "m4rt8zkc"),
                of("y9fz3wqd", medium, "h3nd8wzr"),
            ),
            (
                of("q7xk2mvp", low, "b3xv7tkw"),
                of("y9fz3wqd", high, "b3xv7tkw"),
            ),
        ] {
            assert_eq!(now.changed_over(&opened, &latest), merged);
        }
    }

    #[test]
    fn a_choice_drops_what_its_service_does_not_have() {
        let mut store = Store::open_in_memory().unwrap();
        let mut seats = reopened(&store);
        let mut wanted = choice(Provider::Claude, "", Effort::High);
        wanted.shell = Some("q7xk2mvp".to_owned());
        assert_eq!(
            seats.set_routine(&mut store, "y9fz3wqd", Some(wanted)),
            Ok(true)
        );
        let fitted = choice(
            Provider::Claude,
            Provider::Claude.default_model(),
            Effort::High,
        );
        assert_eq!(reopened(&store).routine("y9fz3wqd"), Some(fitted));
        assert_eq!(seats.set_routine(&mut store, "y9fz3wqd", None), Ok(true));
        assert_eq!(reopened(&store).routine("y9fz3wqd"), None);
    }

    #[test]
    fn an_added_service_can_be_chosen_until_it_is_removed() {
        let mut store = Store::open_in_memory().unwrap();
        let mut seats = reopened(&store);
        let added = seats.add_custom(&mut store).unwrap();
        assert_eq!(added.label(), "サービス 1");
        seats.save_model(&mut store, added, "q7xk2mvp").unwrap();
        seats
            .save_effort(&mut store, added, "q7xk2mvp", Effort::High)
            .unwrap();
        let wanted = choice(added, "q7xk2mvp", Effort::High);
        seats
            .set_routine(&mut store, "y9fz3wqd", Some(wanted.clone()))
            .unwrap();
        let again = reopened(&store);
        assert_eq!(again, seats);
        assert_eq!(again.provider_named(added.as_str()), Some(added));
        assert_eq!(again.routine("y9fz3wqd"), Some(wanted));
        seats.remove_custom(&mut store, added).unwrap();
        seats.forget_service(&mut store, added).unwrap();
        let again = reopened(&store);
        assert_eq!(again, seats);
        assert_eq!(again.provider_named(added.as_str()), None);
        assert!(again.efforts.is_empty() && again.routines.is_empty());
        assert_eq!(store.setting(&model_key(added)).unwrap(), None);
    }

    #[test]
    fn a_change_made_elsewhere_to_the_services_is_read_again() {
        let mut store = Store::open_in_memory().unwrap();
        let mut seats = reopened(&store);
        let mut elsewhere = seats.clone();
        let added = elsewhere.add_custom(&mut store).unwrap();
        seats.reread_customs(&store);
        assert_eq!(seats.customs, [added]);
    }

    #[test]
    fn picked_model_settings_join_the_saved_ones() {
        let mut store = Store::open_in_memory().unwrap();
        let mut seats = reopened(&store);
        for (model, value) in [("q7xk2mvp", "fast=true"), ("y9fz3wqd", "fast=false")] {
            let picked = BTreeMap::from([(model.to_owned(), value.to_owned())]);
            assert_eq!(seats.save_params(&mut store, picked.clone()), Ok(true));
            assert_eq!(seats.save_params(&mut store, picked), Ok(false));
        }
        assert_eq!(reopened(&store).params.len(), 2);
    }

    #[test]
    fn the_single_effort_of_old_versions_moves_to_the_model_in_use() {
        let mut store = Store::open_in_memory().unwrap();
        store.set_setting(LEGACY_EFFORT, Some("high")).unwrap();
        let loaded = Seats::load(&store);
        assert!(loaded.legacy_effort);
        assert_eq!(loaded.seats.last.effort, Effort::High);
        loaded.seats.move_legacy_effort(&mut store).unwrap();
        assert_eq!(store.setting(LEGACY_EFFORT).unwrap(), None);
        let loaded = Seats::load(&store);
        assert!(!loaded.legacy_effort);
        assert_eq!(loaded.seats.last.effort, Effort::High);
    }

    #[test]
    fn one_effort_brought_to_many_models_leaves_the_ones_already_chosen() {
        let mut store = Store::open_in_memory().unwrap();
        let mut seats = reopened(&store);
        let place = |service: &str, model: &str| (service.to_owned(), model.to_owned());
        seats
            .save_level(&mut store, "custom", "q7xk2mvp", Effort::Low)
            .unwrap();
        let models = [place("custom", "q7xk2mvp"), place("claude", "y9fz3wqd")];
        assert_eq!(
            seats.bring_level(&mut store, &models, Effort::High),
            Ok(true)
        );
        let again = reopened(&store);
        assert_eq!(again.level("custom", "q7xk2mvp"), Effort::Low);
        assert_eq!(again.effort_of(Provider::Claude, "y9fz3wqd"), Effort::High);
        assert_eq!(again.level("claude", "m4rt8zkc"), Effort::Default);
    }

    #[test]
    fn choices_brought_to_the_bots_leave_the_ones_already_chosen() {
        let mut store = Store::open_in_memory().unwrap();
        let one = store.create_ai_bot("q7xk2mvp", "").unwrap().id;
        let own = choice(Provider::Claude, "m4rt8zkc", Effort::Low);
        let mut seats = reopened(&store);
        seats.set_bot(&mut store, &one, own.clone()).unwrap();
        let brought = choice(Provider::OpenAi, "y9fz3wqd", Effort::High);
        let all = [one.clone(), "n6vj3s".to_owned()].map(|id| (id, brought.clone()));
        seats.bring_bots(&mut store, all.into()).unwrap();
        let again = reopened(&store);
        assert_eq!(again.bots[&one], own);
        assert_eq!(again.bots["n6vj3s"], brought);
    }

    #[test]
    fn the_listed_models_come_back_and_tell_their_efforts() {
        let mut store = Store::open_in_memory().unwrap();
        let mut lists = Seats::load(&store).lists;
        let service = Provider::OpenCode;
        let known = listed(&["low", "high"]);
        assert_eq!(lists.put(&mut store, service, known.clone()), Ok(true));
        assert_eq!(lists.put(&mut store, service, known.clone()), Ok(false));
        assert_eq!(Lists::read(&store), Some(lists.clone()));
        assert_eq!(Seats::load(&store).lists, lists);
        assert_eq!(lists.of(service), Some(&known));
        assert_eq!(known.ids(), ["q7xk2mvp"]);
        let told = lists.told(service, "q7xk2mvp").unwrap();
        assert_eq!(told, ["low", "high"]);
        assert_eq!(lists.told(service, "y9fz3wqd"), None);
    }

    fn offer(id: &str, model: &str, ready: bool) -> Offered {
        Offered {
            id: id.to_owned(),
            model: model.to_owned(),
            effort: true,
            depths: ["default", "low", "high"].map(str::to_owned).into(),
            ready,
            ..Offered::default()
        }
    }

    fn wish(service: &str, model: &str, effort: &str) -> Wish {
        Wish {
            service: service.to_owned(),
            model: model.to_owned(),
            effort: effort.to_owned(),
            ..Wish::default()
        }
    }

    fn at(services: &[Offered], wish: &Wish) -> [String; 3] {
        let found = seated(services, wish);
        [found.service, found.model, found.effort]
    }

    #[test]
    fn a_chosen_service_that_cannot_be_used_gives_way_to_the_standard_one() {
        let services = [
            offer("claude", "q7xk2mvp", true),
            offer("openai", "y9fz3wqd", false),
        ];
        let mut chosen = wish("openai", "m4rt8zkc", "high");
        chosen.standard = "claude".to_owned();
        let found = seated(&services, &chosen);
        assert_eq!((found.kept, found.ready), (false, true));
        assert_eq!(at(&services, &chosen), ["claude", "q7xk2mvp", "default"]);
        chosen.insists = true;
        let found = seated(&services, &chosen);
        assert_eq!((found.kept, found.ready), (true, false));
        assert_eq!(at(&services, &chosen), ["openai", "m4rt8zkc", "high"]);
    }

    #[test]
    fn the_service_picked_last_comes_before_the_standard_one() {
        let services = [
            offer("openai", "y9fz3wqd", true),
            offer("claude", "q7xk2mvp", true),
            offer("local", "m4rt8zkc", true),
        ];
        let mut nothing = Wish::default();
        assert_eq!(seated(&services, &nothing).service, "claude");
        nothing.standard = "openai".to_owned();
        assert_eq!(seated(&services, &nothing).service, "openai");
        nothing.wanted = "local".to_owned();
        assert_eq!(seated(&services, &nothing).service, "local");
    }

    #[test]
    fn the_effort_kept_for_a_model_is_used_when_the_model_has_it() {
        let mut service = offer("openai", "y9fz3wqd", true);
        let mut plain = wish("openai", "", "");
        plain.earlier = "high".to_owned();
        let level = ("openai:y9fz3wqd".to_owned(), "low".to_owned());
        plain.efforts = BTreeMap::from([level]);
        let effort = |service: &Offered, wish: &Wish| {
            let [_, _, effort] = at(std::slice::from_ref(service), wish);
            effort
        };
        assert_eq!(effort(&service, &plain), "low");
        plain.efforts.clear();
        assert_eq!(effort(&service, &plain), "high");
        let ultra = wish("openai", "", "ultra");
        assert_eq!(effort(&service, &ultra), "default");
        service.free = true;
        assert_eq!(effort(&service, &ultra), "ultra");
        let told = vec!["default".to_owned(), "low".to_owned()];
        service.told = BTreeMap::from([("y9fz3wqd".to_owned(), told)]);
        assert_eq!(effort(&service, &ultra), "default");
        assert_eq!(effort(&service, &wish("openai", "", "low")), "low");
    }

    #[test]
    fn only_the_efforts_a_model_has_are_offered_and_sent() {
        let service = Provider::OpenCode;
        let told = ["low".to_owned(), "high".to_owned()];
        let some = Some(&told[..]);
        assert_eq!(
            offered(service, some),
            [Effort::Default, Effort::Low, Effort::High]
        );
        assert_eq!(offered(service, None), Effort::ALL);
        assert_eq!(offered(service, Some(&[])), []);
        assert_eq!(offered(Provider::Local, None), []);
        assert_eq!(sent(service, some, Effort::High), Effort::High);
        assert_eq!(sent(service, some, Effort::Max), Effort::Default);
        assert_eq!(sent(service, None, Effort::Max), Effort::Max);
    }

    #[test]
    fn the_models_of_a_provider_of_its_own_are_kept_under_its_name() {
        assert_eq!(listed_key(Provider::Claude), Provider::Claude.as_str());
    }
}
