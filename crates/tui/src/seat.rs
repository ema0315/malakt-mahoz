use malakt_ai::seat::{Choice, Seats};
use malakt_ai::{Effort, Provider};
use malakt_core::{Error, Store};
use malakt_words::say;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Seat {
    pub provider: Provider,
    pub model: String,
    pub effort: Effort,
    pub shell: Option<String>,
}

impl Seat {
    fn from(seats: &Seats, choice: Choice) -> Option<Self> {
        let provider = seats.provider_named(&choice.provider)?;
        let effort = provider.supports_effort().then_some(choice.effort);
        Some(Self {
            provider,
            model: choice.model,
            shell: choice.shell,
            effort: effort.unwrap_or(Effort::Default),
        })
    }

    pub fn choice(&self) -> Choice {
        Choice {
            provider: self.provider.as_str().to_owned(),
            model: self.model.clone(),
            effort: self.effort,
            shell: self.shell.clone(),
        }
    }

    pub fn shell_for(&self, seats: &Seats, provider: Provider) -> Option<String> {
        shell_for(seats, &self.choice(), provider)
    }

    pub fn of_bot(store: &Store, bot: &str) -> Self {
        Self::of_chat(store, bot, &Value::Null)
    }

    pub fn of_chat(store: &Store, bot: &str, chat: &Value) -> Self {
        let seats = Seats::load(store).seats;
        Choice::read(&chat["ai"])
            .and_then(|choice| Self::from(&seats, choice))
            .or_else(|| Self::from(&seats, seats.bot(bot)))
            .expect("bot の AI は、あるサービスから選ばれる")
    }
}

fn shell_for(seats: &Seats, now: &Choice, provider: Provider) -> Option<String> {
    if now.provider == provider.as_str() {
        return now.shell.clone();
    }
    let agent = provider.is_agent();
    let beside = agent.then(|| seats.shell_beside(provider, Some(now), &None));
    beside.flatten()
}

pub fn choose_provider(
    store: &mut Store,
    bot: &str,
    provider: Provider,
) -> malakt_core::Result<()> {
    choose(store, bot, |_, _, _| Ok((provider, None)))
}

pub fn choose_model(store: &mut Store, bot: &str, model: Option<&str>) -> malakt_core::Result<()> {
    choose(store, bot, |seats, store, provider| {
        match model {
            Some(model) => seats.save_model(store, provider, model)?,
            None => seats.forget_model(store, provider)?,
        }
        Ok((provider, None))
    })
}

pub fn choose_effort(store: &mut Store, bot: &str, effort: Effort) -> malakt_core::Result<()> {
    let model = Seat::of_bot(store, bot).model;
    choose(store, bot, |seats, store, provider| {
        seats.save_effort(store, provider, &model, effort)?;
        Ok((provider, Some(model.clone())))
    })
}

pub fn choose_all(store: &mut Store, bot: &str, choice: &Choice) -> malakt_core::Result<()> {
    choose(store, bot, |seats, store, _| {
        let provider = seats.provider_named(&choice.provider);
        let provider = provider.ok_or_else(|| {
            let service = &choice.provider;
            say!("サービス {service} がありません", service)
        })?;
        seats.save_model(store, provider, &choice.model)?;
        seats.save_effort(store, provider, &choice.model, choice.effort)?;
        Ok((provider, None))
    })
}

fn choose(
    store: &mut Store,
    bot: &str,
    pick: impl FnOnce(&mut Seats, &mut Store, Provider) -> Result<(Provider, Option<String>), String>,
) -> malakt_core::Result<()> {
    let loaded = Seats::load(store);
    if let Some(e) = loaded.error {
        return Err(Error::Invalid(e));
    }
    let mut seats = loaded.seats;
    let own = seats.bot(bot);
    let now = seats
        .provider_named(&own.provider)
        .unwrap_or(Provider::Claude);
    let change = || {
        let (provider, model) = pick(&mut seats, store, now)?;
        Seats::save_provider(store, provider)?;
        let mut chosen = seats.choice_of(provider, model.as_deref());
        chosen.shell = shell_for(&seats, &own, provider);
        seats.pick_for_bot(store, bot, chosen)
    };
    change().map_err(Error::Invalid).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_ai::seat::BOTS;
    use serde_json::json;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("q7.sqlite3")).unwrap();
        (dir, store)
    }

    fn set(store: &mut Store, key: &str, value: Value) {
        let text = value.as_str().map_or(value.to_string(), str::to_owned);
        store.set_setting(key, Some(&text)).unwrap();
    }

    fn seat(provider: Provider, model: &str, effort: Effort) -> Seat {
        Seat {
            provider,
            model: model.into(),
            effort,
            shell: None,
        }
    }

    #[test]
    fn each_bot_has_its_own_ai_and_the_others_have_the_last_chosen_one() {
        let (_dir, mut store) = store();
        set(&mut store, "ai.provider", json!("openai"));
        set(&mut store, "ai.model.openai", json!("m8x2"));
        set(&mut store, "ai.efforts", json!({"openai:m8x2": "low"}));
        let own = json!({"b2": {"provider": "claude", "model": "k3v8", "effort": "high"}});
        set(&mut store, BOTS, own);
        assert_eq!(
            Seat::of_bot(&store, "b2"),
            seat(Provider::Claude, "k3v8", Effort::High)
        );
        assert_eq!(
            Seat::of_bot(&store, "b5"),
            seat(Provider::OpenAi, "m8x2", Effort::Low)
        );
    }

    #[test]
    fn a_chat_that_began_with_an_ai_keeps_it() {
        let (_dir, store) = store();
        let chat = json!({"ai": {"provider": "openai", "model": "m8x2", "effort": "max"}});
        assert_eq!(
            Seat::of_chat(&store, "b2", &chat),
            seat(Provider::OpenAi, "m8x2", Effort::Max)
        );
        assert_eq!(
            Seat::of_chat(&store, "b2", &json!({})),
            Seat::of_bot(&store, "b2")
        );
    }

    #[test]
    fn a_service_the_user_added_is_found_by_its_number() {
        let (_dir, mut store) = store();
        let url = "https://q7xk2mvp.example/v1";
        let added = json!([{"n": 3, "name": "w5t2", "url": url, "api": "openai"}]);
        set(&mut store, "ai.custom", added);
        let own = json!({"b2": {"provider": "custom-3", "model": "k3v8", "effort": "default"}});
        set(&mut store, BOTS, own);
        let found = Seat::of_bot(&store, "b2");
        assert_eq!((found.provider.label(), &*found.model), ("w5t2", "k3v8"));
    }

    #[test]
    fn a_new_model_keeps_the_shell_the_bot_runs_in() {
        let (_dir, mut store) = store();
        let own = json!({"b2": {"provider": "claude", "model": "k3v8", "effort": "default",
            "shell": "w5t2"}});
        set(&mut store, BOTS, own);
        choose_model(&mut store, "b2", Some("m8x2")).unwrap();
        let saved: Value = serde_json::from_str(&store.setting(BOTS).unwrap().unwrap()).unwrap();
        let saved = &saved["b2"];
        assert_eq!(
            (&saved["model"], &saved["shell"]),
            (&json!("m8x2"), &json!("w5t2"))
        );
    }

    #[test]
    fn a_thinking_effort_is_kept_for_the_bot_and_its_model() {
        let (_dir, mut store) = store();
        let bot = store.ai_bots().unwrap().remove(0).id;
        choose_effort(&mut store, &bot, Effort::High).unwrap();
        assert_eq!(Seat::of_bot(&store, &bot).effort, Effort::High);
    }

    #[test]
    fn choosing_for_one_bot_leaves_the_others_and_is_still_there_after_reopening() {
        let (dir, mut store) = store();
        let first = store.ai_bots().unwrap().remove(0).id;
        let second = store.create_ai_bot("k3v8", "").unwrap().id;
        let before = Seat::of_bot(&store, &second);
        choose_provider(&mut store, &first, Provider::OpenAi).unwrap();
        choose_model(&mut store, &first, Some("m8x2")).unwrap();
        drop(store);
        let store = Store::open(dir.path().join("q7.sqlite3")).unwrap();
        let chosen = Seat::of_bot(&store, &first);
        assert_eq!(chosen, seat(Provider::OpenAi, "m8x2", Effort::Default));
        assert_eq!(Seat::of_bot(&store, &second), before);
        assert_eq!(Seat::of_bot(&store, "z9"), chosen);
    }

    #[test]
    fn a_model_left_empty_goes_back_to_the_default_of_the_service() {
        let (_dir, mut store) = store();
        let bot = store.ai_bots().unwrap().remove(0).id;
        choose_model(&mut store, &bot, Some("m8x2")).unwrap();
        choose_model(&mut store, &bot, None).unwrap();
        let model = Provider::Claude.default_model();
        assert_eq!(
            Seat::of_bot(&store, &bot),
            seat(Provider::Claude, model, Effort::Default)
        );
    }
}
