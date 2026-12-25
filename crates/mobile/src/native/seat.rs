use super::{Error, Result, Values};
use malakt_ai::provider::Effort;
use malakt_ai::seat::{Choice, Choices, Seats};
use malakt_core::{lock, Store};
use serde::Deserialize;
use serde_json::{json, Map, Value};

pub(super) const EARLIER_EFFORT: &str = "mobile.ai.effort";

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

pub(crate) fn earlier_model(bot: &str) -> String {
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
    let known = super::chat::services::catalog(&[]);
    let mut rows = known.as_array().into_iter().flatten();
    let found = rows.find(|row| !url.is_empty() && row["url"] == url);
    let id = found.and_then(|row| row["id"].as_str());
    id.unwrap_or("custom").to_owned()
}

pub(super) fn effort(s: &Store, v: &Values, model: &str) -> Result<Effort> {
    if let Some(chosen) = v.get("effort") {
        return Ok(Effort::read(chosen));
    }
    Ok(match Seats::load(s).seats.level(&service(v), model) {
        Effort::Default => earlier_effort(s)?.unwrap_or(Effort::Default),
        own => own,
    })
}

pub(super) fn model(s: &Store, bot: &str, v: &Values) -> Result<String> {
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

pub(super) fn shown(s: &Store) -> Result<Value> {
    let seats = Seats::load(s).seats;
    let mut bots = Map::new();
    for (id, own) in seats.bots {
        bots.insert(id, json!({"service": own.provider, "model": own.model}));
    }
    let earlier = earlier_models(s)?;
    let effort = earlier_effort(s)?;
    let moves = effort.is_some() || !earlier.is_empty();
    for (id, model) in earlier {
        bots.entry(id)
            .or_insert_with(|| json!({"service": "", "model": model}));
    }
    Ok(json!({
        "bots": bots,
        "efforts": seats.efforts,
        "earlier": effort.map(Effort::as_str).unwrap_or_default(),
        "moves": moves,
    }))
}

pub(super) fn save(
    s: &mut Store,
    standard: &str,
    known: Vec<Place>,
    picked: Option<Picked>,
) -> Result<()> {
    lock::write_while_unlocked(s, |s| {
        let loaded = Seats::load(s);
        if let Some(why) = loaded.error {
            return Err(Error::Invalid(why));
        }
        let mut seats = loaded.seats;
        bring(s, &mut seats, standard, known)?;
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

fn bring(s: &mut Store, seats: &mut Seats, standard: &str, known: Vec<Place>) -> Result<()> {
    let bots = earlier_models(s)?;
    if let Some(effort) = earlier_effort(s)? {
        let mut models: Vec<_> = known.into_iter().map(|p| (p.service, p.model)).collect();
        let mut services: Vec<_> = models.iter().map(|(service, _)| service.clone()).collect();
        services.push(standard.to_owned());
        services.sort();
        services.dedup();
        let own = bots.iter().map(|(_, model)| model.clone());
        let coordinator = s.setting("mobile.ai.coordinator")?;
        let coordinator = coordinator.map(|model| model.trim().to_owned());
        let more = own.chain(coordinator.filter(|model| !model.is_empty()));
        for model in more {
            models.extend(services.iter().map(|id| (id.clone(), model.clone())));
        }
        models.retain(|(service, model)| !service.is_empty() && !model.is_empty());
        seats
            .bring_level(s, &models, effort)
            .map_err(Error::Invalid)?;
        s.set_setting(EARLIER_EFFORT, None)?;
    }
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
        save(&mut s, "openai", vec![at("openai", "y9fz3wqd")], None).unwrap();
        assert_eq!(used(&s), before);
        let told = shown(&s).unwrap();
        assert_eq!(
            told["bots"][&bot],
            json!({"service":"openai","model":"q7xk2mvp"})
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
        let kept = json!({"service":"claude","model":"m4rt8zkc"});
        assert_eq!(used(&s), ("m4rt8zkc".into(), kept));
        let before = used(&s);
        save(&mut s, "openai", Vec::new(), None).unwrap();
        assert_eq!(used(&s), before);
        assert_eq!(Seats::load(&s).seats.bots[&bot], own);
    }

    #[test]
    fn the_model_of_a_bot_waits_for_a_service_that_is_set_up() {
        let (mut s, bot) = earlier();
        save(&mut s, "", vec![at("claude", "y9fz3wqd")], None).unwrap();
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
            save(s, "custom", Vec::new(), Some(picked)).unwrap();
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
        let claude = super::super::chat::services::catalog(&[])[0].clone();
        let v = values(&[("endpoint", claude["url"].as_str().unwrap())]);
        assert_eq!(service(&v), claude["id"].as_str().unwrap());
        assert_eq!(service(&values(&[("endpoint", "")])), "custom");
    }

    #[test]
    fn the_model_kept_for_a_bot_is_used_only_with_its_service() {
        let (mut s, bot) = earlier();
        save(&mut s, "openai", Vec::new(), None).unwrap();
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
}
