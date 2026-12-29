use super::{Error, Result, Values};
use malakt_ai::provider::Effort;
use malakt_ai::seat::{Choice, Choices, Seats, PROVIDER};
use malakt_core::{chats, lock, Store};
use malakt_words::say;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

const SETTLED: &str = "mobile.ai.standard";
pub const EARLIER_EFFORT: &str = "mobile.ai.effort";

#[derive(Deserialize)]
pub struct Place {
    service: String,
    model: String,
}

#[derive(Deserialize)]
pub struct Picked {
    service: String,
    model: String,
    effort: String,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Pick {
    service: String,
    model: String,
    effort: String,
}

impl Pick {
    fn is_empty(&self) -> bool {
        self.service.is_empty() && self.model.is_empty() && self.effort.is_empty()
    }
}

#[derive(Deserialize)]
pub struct Chosen {
    bot: String,
    #[serde(default)]
    chat: String,
    #[serde(flatten)]
    pick: Pick,
}

#[derive(Deserialize)]
pub struct Standing {
    service: Option<String>,
    #[serde(default)]
    models: BTreeMap<String, String>,
    #[serde(default)]
    moved: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Change {
    standing: Option<Standing>,
    standard: String,
    service: String,
    known: Vec<Place>,
    picked: Option<Picked>,
    chosen: Option<Chosen>,
    picks: BTreeMap<String, Pick>,
}

fn depth_rows(told: &[String]) -> Value {
    let own = told.iter().map(|id| json!({"id": id, "name": id}));
    let usual = json!({"id": Effort::Default.as_str(), "name": Effort::Default.label()});
    match told {
        [] => json!([]),
        _ => std::iter::once(usual).chain(own).collect(),
    }
}

pub fn usual_depths(offers: bool) -> Value {
    let all = Effort::ALL.into_iter().filter_map(Effort::wire);
    let all: Vec<_> = all.map(str::to_owned).filter(|_| offers).collect();
    depth_rows(&all)
}

pub fn menu(mut listed: Value, agent: bool) -> Value {
    const USUAL: &str = "default";
    let models = listed["models"].as_array().cloned().unwrap_or_default();
    let (mut depths, mut knobs) = (Map::new(), Map::new());
    let mut take = |id: &str, from: &Value| {
        if let Ok(told) = Vec::<String>::deserialize(&from["efforts"]) {
            depths.insert(id.to_owned(), depth_rows(&told));
        }
        if from["controls"].is_array() {
            knobs.insert(id.to_owned(), from["controls"].clone());
        }
    };
    for model in &models {
        take(model["id"].as_str().unwrap_or_default(), model);
    }
    if agent {
        take(USUAL, &listed);
    }
    let mut rows = models;
    if agent {
        rows.retain(|model| model["id"] != USUAL);
        let picks = rows.iter().any(|model| model["pick"] == true);
        for model in &mut rows {
            let pick = model["pick"] == true;
            let group = match pick {
                true => say!("おすすめ"),
                false => say!("利用可能なモデル"),
            };
            *model = json!({"id": model["id"], "name": model["name"], "group": group});
            if pick {
                model["pick"] = json!(true);
            }
        }
        let mut first =
            json!({"id": USUAL, "name": say!("標準のモデル"), "group": say!("おすすめ")});
        if picks {
            first["pick"] = json!(true);
        }
        rows.insert(0, first);
    }
    listed["rows"] = rows.into();
    listed["depths"] = depths.into();
    listed["knobs"] = knobs.into();
    listed
}

fn model_key(service: &str) -> String {
    format!("ai.model.{service}")
}

fn settled(s: &Store) -> Result<bool> {
    Ok(s.setting(SETTLED)?.is_some())
}

fn stand(s: &mut Store, standing: Standing) -> Result<()> {
    if standing.moved && settled(s)? {
        return Ok(());
    }
    for (service, model) in &standing.models {
        let model = Some(model.trim()).filter(|model| !model.is_empty());
        s.set_setting(&model_key(service), model)?;
    }
    if let Some(service) = &standing.service {
        let service = Some(service.as_str()).filter(|service| !service.is_empty());
        s.set_setting(PROVIDER, service)?;
        s.set_setting(SETTLED, Some("1"))?;
    }
    Ok(())
}

fn standard_models(s: &Store) -> Result<Map<String, Value>> {
    let services = super::services::listed(s);
    let services = services.map_err(|e| super::invalid(&format!("{e:#}")))?;
    let mut models = Map::new();
    let rows = services.as_array().into_iter().flatten();
    for id in rows.filter_map(|row| row["id"].as_str()) {
        if let Some(model) = s.setting(&model_key(id))? {
            models.insert(id.to_owned(), model.into());
        }
    }
    Ok(models)
}

pub fn earlier_model(bot: &str) -> String {
    format!("mobile.model.{bot}")
}

fn earlier_effort(s: &Store) -> Result<Option<Effort>> {
    Ok(s.setting(EARLIER_EFFORT)?.map(|kept| Effort::read(&kept)))
}

fn earlier_models(s: &Store) -> Result<Vec<(String, String)>> {
    let mut found = Vec::new();
    for bot in s.ai_bots()? {
        let kept = s.setting(&earlier_model(&bot.id))?;
        if let Some(model) = kept.filter(|model| !model.trim().is_empty()) {
            found.push((bot.id, model.trim().to_owned()));
        }
    }
    Ok(found)
}

fn service(v: &Values) -> String {
    if let Some(named) = v.get("provider").filter(|id| !id.is_empty()) {
        return named.clone();
    }
    let url = v.get("endpoint").map(String::as_str).unwrap_or_default();
    let known = super::services::catalog(&[]);
    let mut rows = known.as_array().into_iter().flatten();
    let found = rows.find(|row| !url.is_empty() && row["url"] == url);
    let id = found.and_then(|row| row["id"].as_str());
    id.unwrap_or("custom").to_owned()
}

pub fn effort(s: &Store, v: &Values, model: &str) -> Result<Effort> {
    if let Some(chosen) = v.get("effort") {
        return Ok(Effort::read(chosen));
    }
    Ok(match Seats::load(s).seats.level(&service(v), model) {
        Effort::Default => earlier_effort(s)?.unwrap_or(Effort::Default),
        own => own,
    })
}

pub fn model(s: &Store, bot: &str, v: &Values) -> Result<String> {
    let given = v["model"].trim().to_owned();
    if v.get("selectedModel").is_some_and(|on| on == "true") {
        return Ok(given);
    }
    if let Some(own) = Seats::load(s).seats.bots.remove(bot) {
        let same = own.provider == service(v);
        return Ok(if same { own.model } else { given });
    }
    let earlier = s.setting(&earlier_model(bot))?;
    let earlier = earlier.map(|model| model.trim().to_owned());
    Ok(earlier.filter(|model| !model.is_empty()).unwrap_or(given))
}

fn told(choice: &Choice) -> Value {
    json!({"service": choice.provider, "model": choice.model, "effort": choice.effort.as_str()})
}

pub fn of_chat(chat: &Value) -> Value {
    Choice::read(&chat["ai"]).map_or(Value::Null, |choice| told(&choice))
}

pub fn shown(s: &Store) -> Result<Value> {
    let seats = Seats::load(s).seats;
    let mut bots = Map::new();
    for (id, own) in &seats.bots {
        bots.insert(id.clone(), told(own));
    }
    let earlier = earlier_models(s)?;
    let effort = earlier_effort(s)?;
    let moves = effort.is_some() || !earlier.is_empty();
    for (id, model) in earlier {
        bots.entry(id)
            .or_insert_with(|| json!({"service": "", "model": model}));
    }
    let settled = settled(s)?;
    let (standard, models) = match settled {
        true => (s.setting(PROVIDER)?, standard_models(s)?),
        false => (None, Map::new()),
    };
    Ok(json!({
        "settled": settled,
        "standard": standard.unwrap_or_default(),
        "models": models,
        "bots": bots,
        "efforts": seats.efforts,
        "earlier": effort.map(Effort::as_str).unwrap_or_default(),
        "moves": moves,
    }))
}

pub fn save(s: &mut Store, change: Change) -> Result<()> {
    let Change {
        standing,
        standard,
        service,
        known,
        picked,
        chosen,
        picks,
    } = change;
    lock::write_while_unlocked(s, |s| {
        if let Some(standing) = standing {
            stand(s, standing)?;
        }
        let loaded = Seats::load(s);
        if let Some(why) = loaded.error {
            return Err(Error::Invalid(why));
        }
        let mut seats = loaded.seats;
        let resolver = Resolver {
            models: known.iter().map(|p| (&*p.service, &*p.model)).collect(),
            standard: &service,
        };
        let mut used: Vec<_> = known.iter().map(|p| (&*p.service, &*p.model)).collect();
        used.extend(picks.values().map(|pick| match pick.service.as_str() {
            "" => (service.as_str(), pick.model.as_str()),
            own => (own, pick.model.as_str()),
        }));
        bring_level(s, &mut seats, &standard, &used)?;
        if !picks.is_empty() {
            bring_picks(s, &mut seats, &resolver, &picks)?;
        }
        bring_models(s, &mut seats, &standard)?;
        if let Some(chosen) = chosen {
            choose(s, &mut seats, &resolver, chosen)?;
        }
        if let Some(Picked {
            service,
            model,
            effort,
        }) = picked
        {
            seats
                .save_level(s, &service, &model, Effort::read(&effort))
                .map_err(Error::Invalid)?;
        }
        Ok(())
    })
}

struct Resolver<'a> {
    models: BTreeMap<&'a str, &'a str>,
    standard: &'a str,
}

impl Resolver<'_> {
    fn choice(&self, s: &Store, seats: &Seats, bot: &str, pick: &Pick) -> Result<Choice> {
        let own = seats.bots.get(bot);
        if let Some(own) = own.filter(|_| pick.service.is_empty() && pick.model.is_empty()) {
            let mut own = own.clone();
            if !pick.effort.is_empty() {
                own.effort = Effort::read(&pick.effort);
            }
            return Ok(own);
        }
        let mut model = pick.model.clone();
        let mut service = pick.service.as_str();
        if service.is_empty() {
            service = self.standard;
            if model.is_empty() {
                model = s.setting(&earlier_model(bot))?.unwrap_or_default();
            }
        }
        if model.trim().is_empty() {
            model = self.models.get(service).copied().unwrap_or_default().into();
        }
        let model = model.trim().to_owned();
        let effort = match (pick.effort.as_str(), seats.level(service, &model)) {
            ("", Effort::Default) => earlier_effort(s)?.unwrap_or(Effort::Default),
            ("", kept) => kept,
            (own, _) => Effort::read(own),
        };
        Ok(Choice {
            provider: service.to_owned(),
            model,
            effort,
            shell: shell_for(own, service),
        })
    }
}

fn shell_for(kept: Option<&Choice>, service: &str) -> Option<String> {
    let kept = kept.filter(|kept| kept.provider == service)?;
    kept.shell.clone()
}

fn chats_of(s: &Store, bot: &str) -> Result<Vec<String>> {
    let rows = chats::index(s)?.chats.into_iter().map(|c| (c.id, c.bot));
    let threads = chats::threads(s)?.into_iter().map(|t| (t.id, t.bot));
    let mut own = Vec::new();
    for (id, owner) in rows.chain(threads) {
        if s.ai_bot_or_main(owner.as_deref())?.id == bot {
            own.push(id);
        }
    }
    Ok(own)
}

fn put_chat(s: &mut Store, id: &str, choice: &Choice, replaces: bool) -> Result<()> {
    let Some(mut chat) = chats::load(s, id)? else {
        return Ok(());
    };
    let kept = Choice::read(&chat["ai"]);
    if kept.as_ref() == Some(choice) || (kept.is_some() && !replaces) {
        return Ok(());
    }
    chat["ai"] = choice.json();
    chats::save(s, id, &chat)
}

fn put_bot(s: &mut Store, seats: &mut Seats, bot: &str, choice: Choice) -> Result<()> {
    seats.put_bot(s, bot, choice).map_err(Error::Invalid)?;
    s.set_setting(&earlier_model(bot), None)
}

fn choose(s: &mut Store, seats: &mut Seats, resolver: &Resolver, chosen: Chosen) -> Result<()> {
    let Chosen { bot, chat, pick } = chosen;
    s.ai_bot(&bot)?;
    let before = resolver.choice(s, seats, &bot, &Pick::default())?;
    if !pick.effort.is_empty() {
        let effort = Effort::read(&pick.effort);
        seats
            .save_level(s, &pick.service, &pick.model, effort)
            .map_err(Error::Invalid)?;
    }
    let mut next = resolver.choice(s, seats, &bot, &pick)?;
    let own = chats::load(s, &chat)?;
    let own = own.and_then(|own| Choice::read(&own["ai"]));
    if own
        .as_ref()
        .is_some_and(|own| own.provider == next.provider)
    {
        next.shell = shell_for(own.as_ref(), &next.provider);
    }
    for id in chats_of(s, &bot)? {
        if id != chat {
            put_chat(s, &id, &before, false)?;
        }
    }
    put_chat(s, &chat, &next, true)?;
    put_bot(s, seats, &bot, next)
}

fn bring_picks(
    s: &mut Store,
    seats: &mut Seats,
    resolver: &Resolver,
    picks: &BTreeMap<String, Pick>,
) -> Result<()> {
    for bot in s.ai_bots()? {
        let bot = bot.id;
        let last = picks.get(&bot);
        let before = picks.get(&format!("{bot}.before")).or(last);
        for id in chats_of(s, &bot)? {
            let own = picks.get(&format!("{bot}.{id}"));
            let Some(pick) = own.or(before) else {
                continue;
            };
            if pick.is_empty() && last.is_none_or(Pick::is_empty) {
                continue;
            }
            let choice = resolver.choice(s, seats, &bot, pick)?;
            put_chat(s, &id, &choice, own.is_some())?;
        }
        if let Some(pick) = last.filter(|pick| !pick.is_empty()) {
            let choice = resolver.choice(s, seats, &bot, pick)?;
            put_bot(s, seats, &bot, choice)?;
        }
    }
    Ok(())
}

pub fn sent(v: &Values) -> Option<Choice> {
    v.get("selectedModel").filter(|on| *on == "true")?;
    let effort = v.get("effort").map(String::as_str).unwrap_or_default();
    Some(Choice {
        provider: service(v),
        model: v.get("model")?.trim().to_owned(),
        effort: Effort::read(effort),
        shell: None,
    })
}

pub fn settle(s: &mut Store, id: &str, sent: Option<Choice>) -> Result<()> {
    let Some(mut choice) = sent else {
        return Ok(());
    };
    if let Some(chat) = chats::load(s, id)? {
        let bot = s.ai_bot_or_main(chat["bot"].as_str())?.id;
        choice.shell = shell_for(Seats::load(s).seats.bots.get(&bot), &choice.provider);
    }
    lock::write_together(s, |s| put_chat(s, id, &choice, false))
}

fn bring_level(
    s: &mut Store,
    seats: &mut Seats,
    standard: &str,
    used: &[(&str, &str)],
) -> Result<()> {
    let Some(effort) = earlier_effort(s)? else {
        return Ok(());
    };
    let own = |(service, model): &(&str, &str)| ((*service).to_owned(), (*model).to_owned());
    let mut models: Vec<_> = used.iter().map(own).collect();
    let mut services: Vec<_> = models.iter().map(|(service, _)| service.clone()).collect();
    services.push(standard.to_owned());
    services.sort();
    services.dedup();
    let bots = earlier_models(s)?.into_iter().map(|(_, model)| model);
    let coordinator = s.setting("mobile.ai.coordinator")?;
    let coordinator = coordinator.map(|model| model.trim().to_owned());
    for model in bots.chain(coordinator.filter(|model| !model.is_empty())) {
        models.extend(services.iter().map(|id| (id.clone(), model.clone())));
    }
    models.retain(|(service, model)| !service.is_empty() && !model.is_empty());
    seats
        .bring_level(s, &models, effort)
        .map_err(Error::Invalid)?;
    s.set_setting(EARLIER_EFFORT, None)
}

fn bring_models(s: &mut Store, seats: &mut Seats, standard: &str) -> Result<()> {
    let bots = earlier_models(s)?;
    if standard.is_empty() || bots.is_empty() {
        return Ok(());
    }
    let mut brought = Choices::new();
    for (bot, model) in &bots {
        let choice = Choice {
            provider: standard.to_owned(),
            model: model.clone(),
            effort: seats.level(standard, model),
            shell: None,
        };
        brought.insert(bot.clone(), choice);
    }
    seats.bring_bots(s, brought).map_err(Error::Invalid)?;
    for (bot, _) in &bots {
        s.set_setting(&earlier_model(bot), None)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(service: &str, model: &str) -> Place {
        Place {
            service: service.to_owned(),
            model: model.to_owned(),
        }
    }

    fn move_to(s: &mut Store, standard: &str, known: Vec<Place>) {
        let change = Change {
            standard: standard.to_owned(),
            known,
            ..Default::default()
        };
        save(s, change).unwrap();
    }

    fn values(rows: &[(&str, &str)]) -> Values {
        let own = |(key, value): &(&str, &str)| ((*key).to_owned(), (*value).to_owned());
        rows.iter().map(own).collect()
    }

    fn earlier() -> (Store, String) {
        let mut s = Store::open_in_memory().unwrap();
        let bot = s.create_ai_bot("t4hz9w", "").unwrap().id;
        s.set_setting(EARLIER_EFFORT, Some("high")).unwrap();
        s.set_setting(&earlier_model(&bot), Some("q7xk2mvp"))
            .unwrap();
        (s, bot)
    }

    #[test]
    fn choices_of_an_earlier_version_are_used_until_they_move_and_after() {
        let (mut s, bot) = earlier();
        let v = values(&[("provider", "openai"), ("model", "y9fz3wqd")]);
        let used = |s: &Store| {
            let model = model(s, &bot, &v).unwrap();
            let effort = effort(s, &v, &model).unwrap();
            (model, effort, super::effort(s, &v, "y9fz3wqd").unwrap())
        };
        let before = used(&s);
        assert_eq!(before, ("q7xk2mvp".into(), Effort::High, Effort::High));
        let told = shown(&s).unwrap();
        assert_eq!(told["bots"][&bot], json!({"service":"","model":"q7xk2mvp"}));
        assert_eq!(
            (&told["earlier"], &told["moves"]),
            (&json!("high"), &json!(true))
        );
        move_to(&mut s, "openai", vec![at("openai", "y9fz3wqd")]);
        assert_eq!(used(&s), before);
        let told = shown(&s).unwrap();
        assert_eq!(
            told["bots"][&bot],
            json!({"service":"openai","model":"q7xk2mvp","effort":"high"})
        );
        assert_eq!(
            (&told["earlier"], &told["moves"]),
            (&json!(""), &json!(false))
        );
        assert_eq!(s.setting(EARLIER_EFFORT).unwrap(), None);
        assert_eq!(s.setting(&earlier_model(&bot)).unwrap(), None);
        let seats = Seats::load(&s).seats;
        assert_eq!(seats.bot(&bot).effort, Effort::High);
    }

    #[test]
    fn a_choice_already_kept_for_a_bot_wins_over_the_model_of_an_earlier_version() {
        let (mut s, bot) = earlier();
        let own = Choice {
            provider: "claude".into(),
            model: "m4rt8zkc".into(),
            effort: Effort::Low,
            shell: None,
        };
        let mut seats = Seats::load(&s).seats;
        seats.set_bot(&mut s, &bot, own.clone()).unwrap();
        let v = values(&[("provider", "claude"), ("model", "y9fz3wqd")]);
        let used = |s: &Store| {
            let told = shown(s).unwrap()["bots"][&bot].clone();
            (model(s, &bot, &v).unwrap(), told)
        };
        let kept = json!({"service":"claude","model":"m4rt8zkc","effort":"low"});
        assert_eq!(used(&s), ("m4rt8zkc".into(), kept));
        let before = used(&s);
        move_to(&mut s, "openai", Vec::new());
        assert_eq!(used(&s), before);
        assert_eq!(Seats::load(&s).seats.bots[&bot], own);
    }

    #[test]
    fn the_model_of_a_bot_waits_for_a_service_that_is_set_up() {
        let (mut s, bot) = earlier();
        move_to(&mut s, "", vec![at("claude", "y9fz3wqd")]);
        let told = shown(&s).unwrap();
        assert_eq!(told["bots"][&bot]["model"], "q7xk2mvp");
        assert_eq!(
            told["efforts"],
            json!({"claude:q7xk2mvp":"high","claude:y9fz3wqd":"high"})
        );
        assert_eq!(told["moves"], true);
    }

    #[test]
    fn an_effort_belongs_to_the_model_it_was_picked_for() {
        let mut s = Store::open_in_memory().unwrap();
        let pick = |s: &mut Store, effort: &str| {
            let picked = Picked {
                service: "custom".into(),
                model: "q7xk2mvp".into(),
                effort: effort.into(),
            };
            let change = Change {
                standard: "custom".into(),
                picked: Some(picked),
                ..Default::default()
            };
            save(s, change).unwrap();
        };
        let v = values(&[("endpoint", "https://m4rt8zkc.example/v1")]);
        pick(&mut s, "max");
        assert_eq!(effort(&s, &v, "q7xk2mvp").unwrap(), Effort::Max);
        assert_eq!(effort(&s, &v, "y9fz3wqd").unwrap(), Effort::Default);
        pick(&mut s, "default");
        assert_eq!(effort(&s, &v, "q7xk2mvp").unwrap(), Effort::Default);
        assert_eq!(shown(&s).unwrap()["efforts"], json!({}));
    }

    #[test]
    fn a_connection_without_a_service_name_is_known_by_its_address() {
        let claude = super::super::services::catalog(&[])[0].clone();
        let v = values(&[("endpoint", claude["url"].as_str().unwrap())]);
        assert_eq!(service(&v), claude["id"].as_str().unwrap());
        assert_eq!(service(&values(&[("endpoint", "")])), "custom");
    }

    #[test]
    fn the_model_kept_for_a_bot_is_used_only_with_its_service() {
        let (mut s, bot) = earlier();
        move_to(&mut s, "openai", Vec::new());
        let used = |service: &str, selected: &str| {
            let v = values(&[
                ("provider", service),
                ("model", "y9fz3wqd"),
                ("selectedModel", selected),
            ]);
            model(&s, &bot, &v).unwrap()
        };
        assert_eq!(used("openai", "false"), "q7xk2mvp");
        assert_eq!(used("openai", "true"), "y9fz3wqd");
        assert_eq!(used("claude", "false"), "y9fz3wqd");
    }

    fn chat(s: &mut Store, bot: &str, id: &str) {
        let row = chats::Row {
            id: id.to_owned(),
            bot: Some(bot.to_owned()),
            ..Default::default()
        };
        chats::touch(s, row).unwrap();
        chats::save(s, id, &json!({"id": id, "bot": bot, "items": []})).unwrap();
    }

    fn ai(s: &Store, id: &str) -> Value {
        of_chat(&chats::load(s, id).unwrap().unwrap())
    }

    fn seat(service: &str, model: &str, effort: &str) -> Value {
        json!({"service": service, "model": model, "effort": effort})
    }

    fn change(s: &mut Store, more: Value) {
        let mut all = json!({
            "service": "openai",
            "known": [at_json("openai", "y9fz3wqd"), at_json("claude", "m4rt8zkc")],
        });
        for (key, value) in more.as_object().unwrap() {
            all[key] = value.clone();
        }
        save(s, serde_json::from_value(all).unwrap()).unwrap();
    }

    fn at_json(service: &str, model: &str) -> Value {
        json!({"service": service, "model": model})
    }

    #[test]
    fn a_choice_goes_to_its_chat_and_bot_and_leaves_the_other_chats_and_bots() {
        let mut s = Store::open_in_memory().unwrap();
        let bot = s.create_ai_bot("t4hz9w", "").unwrap().id;
        let other = s.create_ai_bot("n6vj3s", "").unwrap().id;
        chat(&mut s, &bot, "c5drx9");
        chat(&mut s, &bot, "h8mk45");
        chat(&mut s, &other, "b2m6tc");
        let chosen = |chat: &str, service: &str, model: &str, effort: &str| json!({"chosen": {"bot": bot, "chat": chat, "service": service, "model": model, "effort": effort}});
        change(&mut s, chosen("c5drx9", "custom", "q7xk2mvp", "high"));
        assert_eq!(ai(&s, "c5drx9"), seat("custom", "q7xk2mvp", "high"));
        assert_eq!(ai(&s, "h8mk45"), seat("openai", "y9fz3wqd", "default"));
        assert_eq!(ai(&s, "b2m6tc"), Value::Null);
        change(&mut s, chosen("h8mk45", "claude", "", ""));
        assert_eq!(ai(&s, "h8mk45"), seat("claude", "m4rt8zkc", "default"));
        assert_eq!(ai(&s, "c5drx9"), seat("custom", "q7xk2mvp", "high"));
        let bots = &shown(&s).unwrap()["bots"];
        assert_eq!(bots[&bot], seat("claude", "m4rt8zkc", "default"));
        assert_eq!(bots.get(&other), None);
        change(&mut s, chosen("w3pn7f", "custom", "q7xk2mvp", ""));
        let bots = &shown(&s).unwrap()["bots"];
        assert_eq!(bots[&bot], seat("custom", "q7xk2mvp", "high"));
        assert!(chats::load(&s, "w3pn7f").unwrap().is_none());
    }

    #[test]
    fn the_shell_of_an_agent_stays_when_only_its_model_or_effort_changes() {
        let mut s = Store::open_in_memory().unwrap();
        let bot = s.create_ai_bot("t4hz9w", "").unwrap().id;
        chat(&mut s, &bot, "c5drx9");
        chat(&mut s, &bot, "h8mk45");
        let kept = |shell: &str| Choice {
            provider: "codex".into(),
            model: "q7xk2mvp".into(),
            effort: Effort::Default,
            shell: Some(shell.into()),
        };
        let mut seats = Seats::load(&s).seats;
        seats.put_bot(&mut s, &bot, kept("k5bm8r")).unwrap();
        put_chat(&mut s, "c5drx9", &kept("n6vj3s"), true).unwrap();
        let shell = |s: &Store, id: &str| {
            let chat = chats::load(s, id).unwrap().unwrap();
            Choice::read(&chat["ai"]).unwrap().shell
        };
        let chosen = |chat: &str, service: &str| json!({"chosen": {"bot": bot, "chat": chat, "service": service, "model": "y9fz3wqd", "effort": "low"}});
        change(&mut s, chosen("h8mk45", "codex"));
        assert_eq!(shell(&s, "h8mk45").as_deref(), Some("k5bm8r"));
        change(&mut s, chosen("c5drx9", "codex"));
        assert_eq!(shell(&s, "c5drx9").as_deref(), Some("n6vj3s"));
        assert_eq!(ai(&s, "c5drx9"), seat("codex", "y9fz3wqd", "low"));
        let own = Seats::load(&s).seats.bots[&bot].clone();
        assert_eq!(own.shell.as_deref(), Some("n6vj3s"));
        change(&mut s, chosen("c5drx9", "claude"));
        assert_eq!(shell(&s, "c5drx9"), None);
    }

    #[test]
    fn the_standard_service_changed_elsewhere_stays_after_the_app_opens_again() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Store::open(dir.path().join("q7xk2m")).unwrap();
        let told = |s: &Store| {
            let told = shown(s).unwrap();
            [&told["standard"], &told["models"]].map(Value::clone)
        };
        let stand = |service: &str, model: &str| json!({"standing": {"service": service, "models": {service: model}}});
        let mut s = open();
        change(&mut s, stand("openai", "q7xk2mvp"));
        drop(s);
        let (mut s, mut elsewhere) = (open(), open());
        assert_eq!(told(&s), [json!("openai"), json!({"openai": "q7xk2mvp"})]);
        change(&mut elsewhere, stand("claude", "m4rt8zkc"));
        let both = json!({"openai": "q7xk2mvp", "claude": "m4rt8zkc"});
        change(&mut s, json!({}));
        assert_eq!(told(&s), [json!("claude"), both.clone()]);
        drop((s, elsewhere));
        assert_eq!(told(&open()), [json!("claude"), both]);
    }

    #[test]
    fn the_choices_kept_by_the_screen_move_to_the_bots_and_chats() {
        let (mut s, bot) = earlier();
        let still = s.create_ai_bot("n6vj3s", "").unwrap().id;
        for id in ["c5drx9", "h8mk45"] {
            chat(&mut s, &bot, id);
        }
        chat(&mut s, &still, "b2m6tc");
        let picks = json!({
            &bot: {"service": "claude", "model": "fj48a6"},
            format!("{bot}.before"): {},
            format!("{bot}.c5drx9"): {"model": "u3tq94", "effort": "low"},
            format!("{still}.b2m6tc"): {},
        });
        change(&mut s, json!({ "picks": picks }));
        assert_eq!(ai(&s, "c5drx9"), seat("openai", "u3tq94", "low"));
        assert_eq!(ai(&s, "h8mk45"), seat("openai", "q7xk2mvp", "high"));
        assert_eq!(ai(&s, "b2m6tc"), Value::Null);
        let told = shown(&s).unwrap();
        assert_eq!(
            told["bots"],
            json!({&bot: seat("claude", "fj48a6", "high")})
        );
        assert_eq!(told["moves"], false);
    }

    #[test]
    fn the_depths_and_settings_of_each_model_of_an_agent_are_told_by_its_id() {
        let knob = json!([{"id": "u3tq94"}]);
        let said = json!({"current": "y9fz3wqd", "efforts": ["low"], "models": [
            {"id": "default", "name": "n6vj3s", "efforts": ["max"]},
            {"id": "y9fz3wqd", "name": "k5bm8r", "efforts": ["ultra"], "controls": knob},
            {"id": "q7xk2mvp", "name": "h8mk45", "efforts": []},
        ]});
        let told = menu(said, true);
        let row = |id: &str, name: &str| json!({"id": id, "name": name});
        let usual = row("default", "標準");
        assert_eq!(
            told["rows"],
            json!([
                {"id": "default", "name": "標準のモデル", "group": "おすすめ"},
                {"id": "y9fz3wqd", "name": "k5bm8r", "group": "利用可能なモデル"},
                {"id": "q7xk2mvp", "name": "h8mk45", "group": "利用可能なモデル"},
            ])
        );
        assert_eq!(
            told["depths"],
            json!({"default": [usual, row("low", "low")], "y9fz3wqd": [usual, row("ultra", "ultra")], "q7xk2mvp": []})
        );
        assert_eq!(told["knobs"], json!({ "y9fz3wqd": knob }));
        assert_eq!(told["current"], "y9fz3wqd");
    }

    #[test]
    fn the_recommended_models_of_an_agent_stand_with_the_standard_one() {
        let models = json!([
            {"id": "q7xk2mvp", "name": "h8mk45", "pick": true},
            {"id": "y9fz3wqd", "name": "k5bm8r"},
        ]);
        let told = menu(json!({ "models": models }), true);
        assert_eq!(
            told["rows"],
            json!([
                {"id": "default", "name": "標準のモデル", "group": "おすすめ", "pick": true},
                {"id": "q7xk2mvp", "name": "h8mk45", "group": "おすすめ", "pick": true},
                {"id": "y9fz3wqd", "name": "k5bm8r", "group": "利用可能なモデル"},
            ])
        );
    }

    #[test]
    fn a_service_without_a_told_depth_offers_the_usual_ones_only_when_it_has_them() {
        let models = json!([{"id": "q7xk2mvp", "name": "h8mk45", "group": "おすすめ"}]);
        let told = menu(json!({ "models": models }), false);
        assert_eq!((&told["rows"], &told["depths"]), (&models, &json!({})));
        let usual = usual_depths(true);
        assert_eq!(usual.as_array().unwrap().len(), Effort::ALL.len());
        assert_eq!(usual[0], json!({"id": "default", "name": "標準"}));
        assert_eq!(usual_depths(false), json!([]));
    }

    #[test]
    fn the_standard_service_and_models_are_kept_where_the_desktop_keeps_them() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_setting(PROVIDER, Some("claude")).unwrap();
        let told = |s: &Store| {
            let told = shown(s).unwrap();
            [&told["settled"], &told["standard"], &told["models"]].map(Value::clone)
        };
        assert_eq!(told(&s), [json!(false), json!(""), json!({})]);
        let stand = |service: Value, models: Value, moved: bool| json!({"standing": {"service": service, "models": models, "moved": moved}});
        let first = json!({"openai": "q7xk2mvp", "custom": "m4rt8zkc"});
        change(&mut s, stand(json!("openai"), first.clone(), true));
        assert_eq!(told(&s), [json!(true), json!("openai"), first.clone()]);
        let seats = Seats::load(&s).seats;
        assert_eq!(
            (&*seats.last.provider, &*seats.last.model),
            ("openai", "q7xk2mvp")
        );
        change(
            &mut s,
            stand(json!("claude"), json!({"openai": "y9fz3wqd"}), true),
        );
        assert_eq!(told(&s), [json!(true), json!("openai"), first]);
        change(&mut s, stand(Value::Null, json!({"custom": ""}), false));
        let left = json!({"openai": "q7xk2mvp"});
        assert_eq!(told(&s), [json!(true), json!("openai"), left.clone()]);
        change(&mut s, stand(json!(""), json!({}), false));
        assert_eq!(told(&s), [json!(true), json!(""), left]);
    }

    #[test]
    fn a_chat_keeps_the_model_it_was_answered_with_until_another_is_chosen() {
        let mut s = Store::open_in_memory().unwrap();
        let bot = s.create_ai_bot("t4hz9w", "").unwrap().id;
        chat(&mut s, &bot, "c5drx9");
        let asked = |model: &str, selected: &str| {
            values(&[
                ("provider", "openai"),
                ("model", model),
                ("effort", "low"),
                ("selectedModel", selected),
            ])
        };
        settle(&mut s, "c5drx9", sent(&asked("q7xk2mvp", "false"))).unwrap();
        assert_eq!(ai(&s, "c5drx9"), Value::Null);
        settle(&mut s, "c5drx9", sent(&asked("q7xk2mvp", "true"))).unwrap();
        settle(&mut s, "c5drx9", sent(&asked("y9fz3wqd", "true"))).unwrap();
        assert_eq!(ai(&s, "c5drx9"), seat("openai", "q7xk2mvp", "low"));
    }
}
