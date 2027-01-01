use std::collections::HashMap;

use malakt_ai::acp_options::{self, default_label, entry, models_key};
use malakt_ai::provider::{display_name, CatalogModel};
use malakt_ai::seat::{self, Choice, Lists, Seats};
use malakt_ai::shelf::{by_access, shelve};
use malakt_ai::{Effort, Provider};
use malakt_core::Store;
use malakt_words::say;
use unicode_width::UnicodeWidthStr;

use crate::agents::Found;
use crate::app::Cursor;
use crate::bot::only_in_app;
use crate::editor::Editor;
use crate::lookup::{Lookups, Want};
use crate::seat::Seat;

pub const COMMAND: &str = "/model";

pub fn suggested(typed: &str) -> bool {
    !typed.is_empty() && COMMAND.starts_with(typed)
}

pub fn asked(typed: &str) -> Option<&str> {
    if suggested(typed) {
        return Some("");
    }
    let rest = typed.trim_end().strip_prefix(COMMAND)?;
    let apart = rest.is_empty() || rest.starts_with(char::is_whitespace);
    apart.then_some(rest.trim())
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Service(Provider),
    Model(Provider, String),
    Effort(Provider, String, Effort),
}

#[derive(Debug, PartialEq)]
pub struct Row {
    pub pick: Pick,
    pub name: String,
    pub note: String,
    pub now: bool,
}

#[derive(Clone, Copy, Default)]
pub struct Around<'a> {
    pub app_open: bool,
    pub keyed: Option<&'a [Provider]>,
    pub found: Option<&'a Found>,
    pub lookups: Option<&'a Lookups>,
}

impl<'a> Around<'a> {
    pub fn of(
        app_open: bool,
        keyed: &'a Option<Vec<Provider>>,
        found: &'a Option<Found>,
        lookups: &'a Lookups,
    ) -> Self {
        Self {
            lookups: Some(lookups),
            app_open,
            keyed: keyed.as_deref(),
            found: found.as_ref(),
        }
    }
}

pub struct Known {
    seats: Seats,
    lists: Lists,
    agents: HashMap<String, Vec<CatalogModel>>,
    local_url: bool,
}

impl Known {
    pub fn read(store: &Store) -> Self {
        let loaded = Seats::load(store);
        let agents = store.setting(acp_options::MODELS_SETTING).ok().flatten();
        Self {
            seats: loaded.seats,
            lists: loaded.lists,
            agents: agents
                .and_then(|saved| serde_json::from_str(&saved).ok())
                .unwrap_or_default(),
            local_url: store
                .setting(malakt_ai::moved::LOCAL_URL)
                .ok()
                .flatten()
                .is_some_and(|url| !url.is_empty()),
        }
    }

    pub fn told(&self, provider: Provider, model: &str) -> Option<Vec<String>> {
        self.lists.told(provider, model)
    }

    pub fn services(&self) -> Vec<Provider> {
        self.seats.providers()
    }

    pub fn seats(&self) -> &Seats {
        &self.seats
    }

    fn agent_models(&self, provider: Provider, shell: Option<&str>) -> &[CatalogModel] {
        let found = self.agents.get(&models_key(provider, shell));
        found.map_or(&[], Vec::as_slice)
    }

    fn name(&self, provider: Provider, shell: Option<&str>, model: &str) -> String {
        if provider.is_agent() {
            let models = self.agent_models(provider, shell);
            if model.is_empty() {
                return default_label(models);
            }
            if let Some(name) = entry(models, model).and_then(|m| m.name.clone()) {
                return name;
            }
        }
        match model {
            "" => say!("未選択").into(),
            _ => display_name(model),
        }
    }

    pub fn efforts(&self, provider: Provider, shell: Option<&str>, model: &str) -> Vec<Effort> {
        if provider.is_agent() {
            return acp_options::efforts(self.agent_models(provider, shell), model);
        }
        seat::offered(provider, self.lists.told(provider, model).as_deref())
    }

    fn listed(&self, provider: Provider, shell: Option<&str>) -> Vec<String> {
        if provider.is_agent() {
            let models = self.agent_models(provider, shell).iter();
            return models.map(|m| m.id.clone()).collect();
        }
        let listed = self.lists.of(provider);
        listed.map(seat::Listed::ids).unwrap_or_default()
    }

    fn unsettled(&self, provider: Provider, shell: Option<&str>, model: &str) -> bool {
        let found = entry(self.agent_models(provider, shell), model);
        provider.is_agent()
            && found.is_none_or(|m| m.agent.as_ref().is_none_or(|a| a.settings.is_none()))
    }

    pub fn label(&self, seat: &Seat, width: usize) -> String {
        let shell = seat.shell.as_deref();
        let model = self.name(seat.provider, shell, &seat.model);
        let offered = self.efforts(seat.provider, shell, &seat.model);
        let depth = seat
            .effort
            .wire()
            .filter(|_| offered.contains(&seat.effort));
        let depth = depth.map(|depth| format!(" ({depth})"));
        let depth = depth.unwrap_or_default();
        let service = seat.provider.label();
        let whole = match model.starts_with(service) {
            true => format!("{model}{depth}"),
            false => format!("{service}　{model}{depth}"),
        };
        let shorter = [whole, format!("{model}{depth}")];
        let fits = shorter.into_iter().find(|text| text.width() <= width);
        fits.unwrap_or(model)
    }

    fn set(&self, provider: Provider, now: &Seat, around: Around) -> bool {
        use malakt_ai::shelf::{is_set, Needs, Signs};
        let addressed = match provider {
            Provider::Local => self.local_url || self.lists.of(provider).is_some(),
            _ => provider.compat().is_some_and(|c| !c.base.is_empty()),
        };
        let shell = now.shell_for(&self.seats, provider);
        let signs = Signs {
            keyed: around.keyed.is_none_or(|keyed| keyed.contains(&provider)),
            addressed,
            linked: self
                .agents
                .contains_key(&models_key(provider, shell.as_deref())),
            agents: around
                .found
                .and_then(|found| found.get(&shell))
                .map(Vec::as_slice),
        };
        is_set(provider.as_str(), Needs::of(provider), signs)
    }

    fn services_like(&self, query: &str, now: &Seat, around: Around) -> Vec<Row> {
        let found = around.found.and_then(|found| found.get(&None));
        let found = found.map_or(&[][..], Vec::as_slice);
        let mut services = self.services();
        by_access(&mut services, found);
        let shelved = shelve(
            services.iter().copied(),
            |p| p.access().group(),
            |p| self.set(*p, now, around),
        );
        let mut rows = Vec::new();
        for provider in shelved.into_iter().flat_map(|(_, services)| services) {
            let access = provider.access();
            let words = format!("{} {} {}", provider.label(), access.badge(), access.group());
            if !words.to_lowercase().contains(query) && !provider.as_str().contains(query) {
                continue;
            }
            let mut notes = vec![access.badge()];
            if !self.set(provider, now, around) {
                notes.push(say!("未設定"));
            }
            if only_in_app(provider) && !around.app_open {
                notes.push(say!("アプリが必要"));
            }
            rows.push(Row {
                pick: Pick::Service(provider),
                name: provider.label().to_owned(),
                note: notes.join("　"),
                now: provider == now.provider,
            });
        }
        if !query.is_empty() {
            let mut services = self.services();
            services.sort_by_key(|p| {
                let place = found.iter().position(|id| id == p.as_str());
                place.unwrap_or(found.len())
            });
            for provider in services {
                let models = self.models_like(provider, query, now).into_iter();
                rows.extend(models.map(|row| Row {
                    note: provider.full_label(),
                    ..row
                }));
            }
        }
        rows
    }

    fn models_like(&self, provider: Provider, query: &str, now: &Seat) -> Vec<Row> {
        let here = provider == now.provider;
        let shell = now.shell_for(&self.seats, provider);
        let shell = shell.as_deref();
        let current = match here {
            true => &now.model,
            false => self.seats.model_of(provider),
        };
        let hit = |id: &str| {
            let name = self.name(provider, shell, id).to_lowercase();
            id.to_lowercase().contains(query) || name.contains(query)
        };
        let listed = self.listed(provider, shell);
        let groups = seat::model_groups(provider, current, &listed, hit);
        let models = groups.into_iter().flat_map(|(_, models)| models);
        models
            .map(|id| Row {
                name: self.name(provider, shell, &id),
                note: String::new(),
                now: here && id == now.model,
                pick: Pick::Model(provider, id),
            })
            .collect()
    }

    fn standard_like(&self, provider: Provider, query: &str, now: &Seat) -> Option<Row> {
        let shell = now.shell_for(&self.seats, provider);
        let listed = self.listed(provider, shell.as_deref());
        if !provider.is_agent() || listed.iter().any(|id| !id.is_empty()) {
            return None;
        }
        let name = self.name(provider, shell.as_deref(), "");
        name.to_lowercase().contains(query).then(|| Row {
            pick: Pick::Model(provider, String::new()),
            name,
            note: String::new(),
            now: provider == now.provider && now.model.is_empty(),
        })
    }
}

enum Step {
    Service,
    Model(Provider),
    Effort(Provider, String),
}

struct Page {
    step: Step,
    query: Editor,
    cursor: Cursor<Pick>,
    moved: bool,
}

#[derive(Debug, Default, PartialEq)]
pub struct Status {
    pub busy: bool,
    pub fault: Option<String>,
    pub reloads: bool,
}

pub enum Next {
    Stay,
    Close,
    Look(Want),
    Choose(Choice),
}

pub struct Chooser {
    now: Seat,
    pages: Vec<Page>,
}

impl Chooser {
    pub fn open(now: Seat, query: &str, known: &Known, around: Around) -> Self {
        let mut chooser = Self {
            now,
            pages: Vec::new(),
        };
        chooser.turn(Step::Service, query, known, around);
        chooser
    }

    fn page(&self) -> &Page {
        self.pages.last().expect("ページは 1 枚以上ある")
    }

    fn page_mut(&mut self) -> &mut Page {
        self.pages.last_mut().expect("ページは 1 枚以上ある")
    }

    fn turn(&mut self, step: Step, query: &str, known: &Known, around: Around) {
        self.pages.push(Page {
            step,
            query: Editor::with(query),
            cursor: Cursor::default(),
            moved: false,
        });
        self.settle(known, around);
    }

    pub fn settle(&mut self, known: &Known, around: Around) {
        let rows = self.rows(known, around);
        let page = self.page();
        if page.moved && page.cursor.on(&picks_of(&rows)).is_some() {
            return;
        }
        let now = match &page.step {
            _ if !page.query.text().is_empty() => None,
            Step::Model(provider) => {
                let used = Pick::Model(*provider, known.seats.model_of(*provider).to_owned());
                let now = rows.iter().position(|row| row.now);
                now.or_else(|| rows.iter().position(|row| row.pick == used))
            }
            _ => rows.iter().position(|row| row.now),
        };
        let picks = picks(rows);
        self.page_mut().cursor.choose(now.unwrap_or(0), &picks);
    }

    fn asked_of(&self) -> Option<(Provider, &str)> {
        match &self.page().step {
            Step::Service => None,
            Step::Model(provider) => Some((*provider, "")),
            Step::Effort(provider, model) => Some((*provider, model)),
        }
    }

    fn want(&self, known: &Known, provider: Provider, model: &str, again: bool) -> Want {
        Want {
            provider,
            shell: self.shell(known, provider).filter(|_| provider.is_agent()),
            model: model.to_owned(),
            picked: false,
            again,
        }
    }

    pub fn status(&self, known: &Known, around: Around) -> Status {
        let Some((provider, model)) = self.asked_of().filter(|(p, _)| p.is_agent()) else {
            return Status::default();
        };
        let key = self.want(known, provider, model, false).key();
        let lookups = around.lookups;
        Status {
            busy: lookups.is_some_and(|l| l.busy(&key)),
            fault: lookups.and_then(|l| l.fault(&key)).map(str::to_owned),
            reloads: true,
        }
    }

    pub fn reload(&self, known: &Known) -> Option<Want> {
        let (provider, model) = self.asked_of().filter(|(p, _)| p.is_agent())?;
        let used = known.seats.model_of(provider);
        let model = Some(model).filter(|m| !m.is_empty()).unwrap_or(used);
        let mut want = self.want(known, provider, model, true);
        want.picked = matches!(self.page().step, Step::Effort(..));
        Some(want)
    }

    pub fn title(&self, known: &Known) -> String {
        match &self.page().step {
            Step::Service => say!("サービス").into(),
            Step::Model(provider) => format!("{}　{}", provider.label(), say!("モデル")),
            Step::Effort(provider, model) => {
                let name = known.name(*provider, self.shell(known, *provider).as_deref(), model);
                format!("{name}　{}", say!("考える深さ"))
            }
        }
    }

    pub fn query(&self) -> &Editor {
        &self.page().query
    }

    pub fn query_mut(&mut self) -> &mut Editor {
        &mut self.page_mut().query
    }

    pub fn rows(&self, known: &Known, around: Around) -> Vec<Row> {
        let page = self.page();
        let typed = page.query.text();
        let typed = typed.trim();
        let query = typed.to_lowercase();
        match &page.step {
            Step::Service => known.services_like(&query, &self.now, around),
            Step::Model(provider) => {
                let standard = known.standard_like(*provider, &query, &self.now);
                let models = known.models_like(*provider, &query, &self.now);
                let mut rows: Vec<Row> = standard.into_iter().chain(models).collect();
                let own = Pick::Model(*provider, typed.to_owned());
                if !typed.is_empty() && rows.iter().all(|row| row.pick != own) {
                    rows.push(Row {
                        pick: own,
                        name: typed.to_owned(),
                        note: say!("この ID を使う").into(),
                        now: false,
                    });
                }
                rows
            }
            Step::Effort(provider, model) => {
                let here = *provider == self.now.provider && *model == self.now.model;
                let now = match here {
                    true => self.now.effort,
                    false => known.seats.effort_of(*provider, model),
                };
                let shell = self.shell(known, *provider);
                let mut efforts = known.efforts(*provider, shell.as_deref(), model);
                if efforts.is_empty() {
                    efforts.push(Effort::Default);
                }
                let efforts = efforts.into_iter();
                let hit = efforts.filter(|e| e.label().to_lowercase().contains(&query));
                hit.map(|effort| Row {
                    pick: Pick::Effort(*provider, model.clone(), effort),
                    name: effort.label().to_owned(),
                    note: String::new(),
                    now: effort == now,
                })
                .collect()
            }
        }
    }

    fn shell(&self, known: &Known, provider: Provider) -> Option<String> {
        self.now.shell_for(&known.seats, provider)
    }

    pub fn on(&self, rows: &[Row]) -> Option<usize> {
        let picks: Vec<Pick> = rows.iter().map(|row| row.pick.clone()).collect();
        self.page().cursor.on(&picks)
    }

    pub fn at(&self) -> usize {
        self.page().cursor.at
    }

    pub fn step(&mut self, up: bool, known: &Known, around: Around) {
        let picks = picks(self.rows(known, around));
        self.page_mut().moved = true;
        self.page_mut().cursor.step(up, &picks);
    }

    pub fn typed(&mut self, known: &Known, around: Around) {
        self.point(0, known, around);
    }

    pub fn point(&mut self, ix: usize, known: &Known, around: Around) {
        let picks = picks(self.rows(known, around));
        self.page_mut().moved = true;
        self.page_mut().cursor.choose(ix, &picks);
    }

    pub fn back(&mut self) -> Next {
        self.pages.pop();
        match self.pages.is_empty() {
            true => Next::Close,
            false => Next::Stay,
        }
    }

    pub fn enter(&mut self, known: &Known, around: Around) -> Next {
        let mut rows = self.rows(known, around);
        let Some(on) = self.on(&rows) else {
            return Next::Stay;
        };
        let (provider, model, effort) = match rows.swap_remove(on).pick {
            Pick::Service(provider) => {
                self.turn(Step::Model(provider), "", known, around);
                let used = known.seats.model_of(provider).to_owned();
                return Next::Look(self.want(known, provider, &used, false));
            }
            Pick::Model(provider, model) => {
                let shell = self.shell(known, provider);
                let shell = shell.as_deref();
                if !known.efforts(provider, shell, &model).is_empty() {
                    let unsettled = known.unsettled(provider, shell, &model);
                    let mut want = self.want(known, provider, &model, false);
                    want.picked = true;
                    self.turn(Step::Effort(provider, model), "", known, around);
                    return match unsettled {
                        true => Next::Look(want),
                        false => Next::Stay,
                    };
                }
                (provider, model, Effort::Default)
            }
            Pick::Effort(provider, model, effort) => (provider, model, effort),
        };
        Next::Choose(Choice {
            provider: provider.as_str().to_owned(),
            shell: self.shell(known, provider),
            model,
            effort,
        })
    }
}

fn picks_of(rows: &[Row]) -> Vec<Pick> {
    rows.iter().map(|row| row.pick.clone()).collect()
}

fn picks(rows: Vec<Row>) -> Vec<Pick> {
    rows.into_iter().map(|row| row.pick).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const OPEN: Around = Around {
        app_open: true,
        keyed: None,
        found: None,
        lookups: None,
    };

    fn known(settings: &[(&str, serde_json::Value)]) -> Known {
        let mut store = Store::open_in_memory().unwrap();
        for (key, value) in settings {
            store.set_setting(key, Some(&value.to_string())).unwrap();
        }
        Known::read(&store)
    }

    fn sits(provider: Provider, model: &str, effort: Effort) -> Seat {
        Seat {
            provider,
            model: model.into(),
            effort,
            shell: None,
        }
    }

    fn names(chooser: &Chooser, known: &Known) -> Vec<String> {
        let rows = chooser.rows(known, OPEN).into_iter();
        rows.map(|row| row.name).collect()
    }

    #[test]
    fn a_narrow_label_leaves_out_the_service_and_then_the_depth() {
        let known = known(&[]);
        let seat = sits(Provider::OpenAi, "q7xk2mvp", Effort::High);
        for (width, label) in [
            (24, "ChatGPT　q7xk2mvp (high)"),
            (23, "q7xk2mvp (high)"),
            (15, "q7xk2mvp (high)"),
            (14, "q7xk2mvp"),
        ] {
            assert_eq!(known.label(&seat, width), label);
        }
    }

    #[test]
    fn the_standard_depth_and_a_service_named_in_the_model_are_not_written_apart() {
        let seat = sits(Provider::Claude, "claude-opus-5-6", Effort::Default);
        assert_eq!(known(&[]).label(&seat, 80), "Claude Opus 5.6");
    }

    #[test]
    fn the_command_is_suggested_while_it_is_typed_and_takes_the_words_behind_it() {
        assert!(suggested("/") && suggested("/model"));
        assert!(!suggested("") && !suggested("/model ") && !suggested("k3"));
        assert_eq!(asked("/mo"), Some(""));
        assert_eq!(asked("/model  w5t2 "), Some("w5t2"));
        assert_eq!(asked("/models"), None);
        assert_eq!(asked("/compact"), None);
    }

    #[test]
    fn enter_goes_from_the_service_to_the_model_to_the_depth_and_esc_goes_back() {
        let known = known(&[]);
        let now = sits(Provider::Claude, "claude-opus-5-6", Effort::High);
        let mut chooser = Chooser::open(now, "", &known, OPEN);
        assert!(matches!(
            chooser.enter(&known, OPEN),
            Next::Look(want) if want.ask()["chat"] == "fit:claude"
        ));
        assert_eq!(names(&chooser, &known)[0], "Claude Opus 5.6");
        chooser.step(false, &known, OPEN);
        assert!(matches!(chooser.enter(&known, OPEN), Next::Stay));
        assert_eq!(names(&chooser, &known)[..2], ["標準", "low"]);
        assert!(matches!(chooser.back(), Next::Stay));
        assert!(matches!(chooser.enter(&known, OPEN), Next::Stay));
        chooser.step(false, &known, OPEN);
        let Next::Choose(choice) = chooser.enter(&known, OPEN) else {
            panic!("選び終わっていない");
        };
        assert_eq!(
            choice.json(),
            json!({"provider": "claude", "model": "claude-fable-5-2", "effort": "low"})
        );
        assert!(matches!(chooser.back(), Next::Stay));
        assert!(matches!(chooser.back(), Next::Stay));
        assert!(matches!(chooser.back(), Next::Close));
    }

    #[test]
    fn words_find_models_of_every_service_by_name() {
        let known = known(&[]);
        let now = sits(Provider::OpenAi, "gpt-6.2-sol", Effort::Default);
        let mut chooser = Chooser::open(now, "Sonnet 5.6", &known, OPEN);
        let rows = chooser.rows(&known, OPEN);
        assert!(rows.iter().all(|row| row.name == "Claude Sonnet 5.6"));
        assert!(rows.iter().any(|row| row.note == "Claude　API"));
        assert!(matches!(chooser.enter(&known, OPEN), Next::Stay));
        assert_eq!(names(&chooser, &known)[0], "標準");
    }

    #[test]
    fn words_list_the_models_of_a_found_service_first() {
        let known = known(&[]);
        let now = sits(Provider::OpenAi, "gpt-6.2-sol", Effort::Default);
        let found = Found::from([(None, vec!["claude".to_owned()])]);
        let around = Around {
            found: Some(&found),
            ..OPEN
        };
        let chooser = Chooser::open(now, "Sonnet 5.6", &known, around);
        let rows = chooser.rows(&known, around);
        assert!(matches!(rows[0].pick, Pick::Model(Provider::Claude, _)));
    }

    #[test]
    fn a_model_that_is_not_listed_is_chosen_by_its_id() {
        let known = known(&[]);
        let now = sits(Provider::Local, "", Effort::Default);
        let mut chooser = Chooser::open(now, "", &known, OPEN);
        chooser.enter(&known, OPEN);
        chooser.query_mut().insert("q7xk2mvp");
        chooser.typed(&known, OPEN);
        assert_eq!(names(&chooser, &known), ["q7xk2mvp"]);
        assert!(matches!(
            chooser.enter(&known, OPEN),
            Next::Choose(choice) if choice.model == "q7xk2mvp"
        ));
    }

    #[test]
    fn a_local_service_is_set_up_once_its_address_is_saved() {
        let unset = |known: Known| {
            let now = sits(Provider::Claude, "claude-opus-5-6", Effort::Default);
            let chooser = Chooser::open(now, "", &known, OPEN);
            let rows = chooser.rows(&known, OPEN);
            let local = Pick::Service(Provider::Local);
            let row = rows.iter().find(|row| row.pick == local);
            row.unwrap().note.contains("未設定")
        };
        let address = json!("http://q7xk2mvp.example/v1");
        assert!(!unset(known(&[("ai.local.url", address)])));
        assert!(unset(known(&[])));
    }

    #[test]
    fn a_service_without_a_key_comes_after_the_others() {
        let known = known(&[]);
        let now = sits(Provider::Claude, "claude-opus-5-6", Effort::Default);
        let around = Around {
            app_open: true,
            keyed: Some(&[Provider::Claude, Provider::OpenCode]),
            found: None,
            lookups: None,
        };
        let chooser = Chooser::open(now, "", &known, around);
        let rows = chooser.rows(&known, around);
        let at = |p| rows.iter().position(|row| row.pick == Pick::Service(p));
        assert!(at(Provider::OpenCode) < at(Provider::OpenAi));
        assert!(rows[at(Provider::OpenAi).unwrap()].note.contains("未設定"));
    }

    #[test]
    fn services_are_listed_in_the_order_of_the_app_wherever_the_chosen_one_is() {
        let known = known(&[]);
        let now = sits(Provider::Claude, "claude-opus-5-6", Effort::Default);
        let found = Found::from([(None, vec!["acp-codex".to_owned()])]);
        for app_open in [true, false] {
            let around = Around {
                app_open,
                keyed: Some(&[Provider::Claude, Provider::ChatGpt]),
                found: Some(&found),
                lookups: None,
            };
            let chooser = Chooser::open(now.clone(), "", &known, around);
            let rows = chooser.rows(&known, around);
            let picks: Vec<_> = rows.iter().take(3).map(|row| row.pick.clone()).collect();
            let agent = Provider::parse("acp-codex").unwrap();
            assert_eq!(
                picks,
                [Provider::ChatGpt, agent, Provider::Claude].map(Pick::Service)
            );
            assert!(rows.iter().skip(3).all(|row| row.note.contains("未設定")));
        }
    }

    #[test]
    fn an_agent_whose_models_were_read_is_set_up_though_no_sign_of_it_was_found() {
        let provider = Provider::parse("acp-codex").unwrap();
        let listed = json!({models_key(provider, None): [told("k3v8")]});
        let known = known(&[(acp_options::MODELS_SETTING, listed)]);
        let now = sits(Provider::Claude, "claude-opus-5-6", Effort::Default);
        let found = Found::from([(None, Vec::new())]);
        let around = Around {
            found: Some(&found),
            ..OPEN
        };
        assert!(known.set(provider, &now, around));
        assert!(!known.set(Provider::parse("acp-claude").unwrap(), &now, around));
    }

    #[test]
    fn an_agent_shows_the_names_and_depths_it_told() {
        let provider = Provider::parse("acp-codex").unwrap();
        let model = json!({"id": "k3v8", "name": "h3nd8wzr", "api": null, "efforts": ["ultra"],
            "tools": null, "vision": null, "context": null,
            "agent": {"current": true, "settings": []}});
        let listed = json!({models_key(provider, None): [model]});
        let known = known(&[(acp_options::MODELS_SETTING, listed)]);
        let seat = sits(provider, "k3v8", Effort::read("ultra"));
        assert!(known.label(&seat, 80).ends_with("h3nd8wzr (ultra)"));
    }

    fn told(id: &str) -> Value {
        json!({"id": id, "name": null, "api": null, "efforts": [], "tools": null,
            "vision": null, "context": null, "agent": {"current": true, "settings": []}})
    }

    fn opened_at_agent(known: &Known) -> (Chooser, Value) {
        let now = sits(Provider::OpenAi, "m8x2", Effort::Default);
        let mut chooser = Chooser::open(now, "acp-codex", known, OPEN);
        let Next::Look(want) = chooser.enter(known, OPEN) else {
            panic!("サービスを選んでいない");
        };
        (chooser, want.ask())
    }

    #[test]
    fn an_agent_is_looked_up_and_listed_in_the_shell_it_starts_with() {
        let provider = Provider::parse("acp-codex").unwrap();
        let listed = json!({models_key(provider, Some("w5t2")): [told("k3v8")]});
        let known = known(&[
            (acp_options::MODELS_SETTING, listed),
            (seat::START_SHELLS, json!({"acp-codex": "w5t2"})),
        ]);
        let (mut chooser, ask) = opened_at_agent(&known);
        assert_eq!(ask["shell"], "w5t2");
        assert_eq!(names(&chooser, &known), ["k3v8"]);
        let Next::Choose(choice) = chooser.enter(&known, OPEN) else {
            panic!("選び終わっていない");
        };
        assert_eq!(choice.shell.as_deref(), Some("w5t2"));
    }

    #[test]
    fn an_agent_without_models_to_choose_is_chosen_with_its_standard_model() {
        let provider = Provider::parse("acp-codex").unwrap();
        let listed = json!({models_key(provider, None): [told("")]});
        let known = known(&[(acp_options::MODELS_SETTING, listed)]);
        let (mut chooser, _) = opened_at_agent(&known);
        assert_eq!(names(&chooser, &known), ["標準のモデル"]);
        assert!(matches!(
            chooser.enter(&known, OPEN),
            Next::Choose(choice) if choice.provider == "acp-codex" && choice.model.is_empty()
        ));
    }

    #[test]
    fn a_list_that_arrives_takes_the_place_of_the_one_model_and_asks_for_its_depths() {
        let provider = Provider::parse("acp-codex").unwrap();
        let empty = known(&[]);
        let (mut chooser, _) = opened_at_agent(&empty);
        assert_eq!(names(&chooser, &empty), ["標準のモデル"]);
        let mut model = told("k3v8");
        model["agent"]["settings"] = Value::Null;
        let listed = json!({models_key(provider, None): [model]});
        let filled = known(&[(acp_options::MODELS_SETTING, listed)]);
        chooser.settle(&filled, OPEN);
        assert_eq!(names(&chooser, &filled), ["k3v8"]);
        assert!(matches!(
            chooser.enter(&filled, OPEN),
            Next::Look(want) if want.model == "k3v8"
        ));
    }

    #[test]
    fn reloading_the_depths_asks_about_the_model_on_the_page() {
        let provider = Provider::parse("acp-codex").unwrap();
        let mut model = told("k3v8");
        model["agent"]["settings"] = Value::Null;
        let listed = json!({models_key(provider, None): [model]});
        let known = known(&[(acp_options::MODELS_SETTING, listed)]);
        let (mut chooser, _) = opened_at_agent(&known);
        chooser.enter(&known, OPEN);
        let want = chooser.reload(&known).unwrap();
        assert_eq!(want.ask()["model"], "k3v8");
        assert_eq!(want.ask()["again"], true);
    }
}
