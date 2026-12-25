use malakt_ai::provider::{Compat, Shape};
use malakt_ai::{Effort, Provider};
use malakt_core::bots::AiBot;
use malakt_core::Store;
use serde_json::{json, Value};

const BOT_AI: &str = "ai.bot.ai";

#[derive(Clone, Debug, PartialEq)]
pub struct Seat {
    pub provider: Provider,
    pub model: String,
    pub effort: Effort,
}

fn setting(store: &Store, key: &str) -> Option<String> {
    store.setting(key).ok().flatten()
}

fn table(store: &Store, key: &str) -> Value {
    let saved = setting(store, key).and_then(|v| serde_json::from_str(&v).ok());
    saved.unwrap_or_default()
}

fn model_key(provider: Provider) -> String {
    format!("ai.model.{}", provider.as_str())
}

fn named(store: &Store, name: &str) -> Option<Provider> {
    if let Some(known) = Provider::parse(name) {
        return Some(known);
    }
    let number: u32 = name.strip_prefix(Compat::CUSTOM)?.parse().ok()?;
    let all = table(store, "ai.custom");
    let own = all.as_array()?.iter().find(|v| v["n"] == number)?;
    let text = |key: &str| own[key].as_str().unwrap_or_default();
    let shape = Shape::parse(text("api")).unwrap_or(Shape::OpenAi);
    let compat = Compat::custom_cached(number, text("name"), text("url"), shape);
    Some(Provider::Compat(compat))
}

impl Seat {
    fn read(store: &Store, saved: &Value) -> Option<Self> {
        let provider = named(store, saved["provider"].as_str()?)?;
        let effort = saved["effort"]
            .as_str()
            .filter(|_| provider.supports_effort());
        Some(Self {
            provider,
            model: saved["model"].as_str()?.to_owned(),
            effort: effort.map_or(Effort::Default, Effort::read),
        })
    }

    fn json(&self) -> Value {
        json!({"provider": self.provider.as_str(), "model": self.model, "effort": self.effort})
    }

    fn with(store: &Store, provider: Provider, model: Option<String>) -> Self {
        let model = model.unwrap_or_else(|| provider.default_model().to_owned());
        let efforts = table(store, "ai.efforts");
        let effort = efforts[format!("{}:{model}", provider.as_str())]
            .as_str()
            .filter(|_| provider.supports_effort());
        Self {
            provider,
            effort: effort.map_or(Effort::Default, Effort::read),
            model,
        }
    }

    fn last(store: &Store) -> Self {
        let provider = setting(store, "ai.provider")
            .and_then(|name| named(store, &name))
            .unwrap_or(Provider::Claude);
        Self::with(store, provider, setting(store, &model_key(provider)))
    }

    pub fn of_bot(store: &Store, bot: &str) -> Self {
        Self::read(store, &table(store, BOT_AI)[bot]).unwrap_or_else(|| Self::last(store))
    }

    pub fn of_chat(store: &Store, bot: &str, chat: &Value) -> Self {
        Self::read(store, &chat["ai"]).unwrap_or_else(|| Self::of_bot(store, bot))
    }
}

pub fn choose_provider(
    store: &mut Store,
    bots: &[AiBot],
    bot: &str,
    provider: Provider,
) -> malakt_core::Result<()> {
    let model = setting(store, &model_key(provider));
    choose(store, bots, bot, provider, model)
}

pub fn choose_model(
    store: &mut Store,
    bots: &[AiBot],
    bot: &str,
    model: Option<&str>,
) -> malakt_core::Result<()> {
    let provider = Seat::of_bot(store, bot).provider;
    choose(store, bots, bot, provider, model.map(str::to_owned))
}

fn choose(
    store: &mut Store,
    bots: &[AiBot],
    bot: &str,
    provider: Provider,
    model: Option<String>,
) -> malakt_core::Result<()> {
    let last = Seat::last(store).json();
    let mut chosen = Seat::with(store, provider, model.clone()).json();
    store.change_setting(BOT_AI, |now| {
        let mut all: Value = match &now {
            Some(text) => match serde_json::from_str(text) {
                Ok(all) => all,
                Err(_) => return now,
            },
            None => json!({}),
        };
        for other in bots {
            if all[&other.id].is_null() {
                all[&other.id] = last.clone();
            }
        }
        let own = &all[bot];
        if own["provider"] == chosen["provider"] && own["shell"].is_string() {
            chosen["shell"] = own["shell"].clone();
        }
        all[bot] = chosen;
        Some(all.to_string())
    })?;
    store.set_setting("ai.provider", Some(provider.as_str()))?;
    store.set_setting(&model_key(provider), model.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        }
    }

    #[test]
    fn each_bot_has_its_own_ai_and_the_others_have_the_last_chosen_one() {
        let (_dir, mut store) = store();
        set(&mut store, "ai.provider", json!("openai"));
        set(&mut store, "ai.model.openai", json!("m8x2"));
        set(&mut store, "ai.efforts", json!({"openai:m8x2": "low"}));
        let own = json!({"b2": {"provider": "claude", "model": "k3v8", "effort": "high"}});
        set(&mut store, BOT_AI, own);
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
        set(&mut store, BOT_AI, own);
        let found = Seat::of_bot(&store, "b2");
        assert_eq!((found.provider.label(), &*found.model), ("w5t2", "k3v8"));
    }

    #[test]
    fn a_new_model_keeps_the_shell_the_bot_runs_in() {
        let (_dir, mut store) = store();
        let own = json!({"b2": {"provider": "claude", "model": "k3v8", "effort": "default",
            "shell": "w5t2"}});
        set(&mut store, BOT_AI, own);
        choose_model(&mut store, &[], "b2", Some("m8x2")).unwrap();
        let saved = &table(&store, BOT_AI)["b2"];
        assert_eq!(
            (&saved["model"], &saved["shell"]),
            (&json!("m8x2"), &json!("w5t2"))
        );
    }

    #[test]
    fn choosing_for_one_bot_leaves_the_others_and_is_still_there_after_reopening() {
        let (dir, mut store) = store();
        let first = store.ai_bots().unwrap().remove(0);
        let mut second = first.clone();
        second.id = "b5".into();
        let bots = [first, second];
        let before = Seat::of_bot(&store, "b5");
        choose_provider(&mut store, &bots, &bots[0].id, Provider::OpenAi).unwrap();
        choose_model(&mut store, &bots, &bots[0].id, Some("m8x2")).unwrap();
        drop(store);
        let store = Store::open(dir.path().join("q7.sqlite3")).unwrap();
        let chosen = Seat::of_bot(&store, &bots[0].id);
        assert_eq!(chosen, seat(Provider::OpenAi, "m8x2", Effort::Default));
        assert_eq!(Seat::of_bot(&store, "b5"), before);
        assert_eq!(Seat::of_bot(&store, "z9"), chosen);
    }
}
