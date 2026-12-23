use std::path::PathBuf;
use std::sync::mpsc::Sender;

use malakt_ai::{http, keys, local, provider, tools, wire, Provider, Turn, Wire};
use malakt_core::actor::Actor;
use malakt_core::bots::AiBot;
use malakt_core::Store;
use serde_json::{json, Value};

use crate::app::Msg;

pub enum Step {
    Text(String),
    Said {
        item: Value,
        turn: Option<Value>,
    },
    Ask {
        question: String,
        answer: Sender<bool>,
    },
    Done(Result<(), String>),
}

#[derive(Clone, PartialEq)]
pub enum State {
    Idle,
    Thinking,
    Asking(String),
    Failed(String),
}

pub struct Chat {
    pub bot: String,
    pub saved: Value,
    pub state: State,
    pub writing: String,
    pub answer: Option<Sender<bool>>,
    pub since: i64,
}

impl Chat {
    pub fn new(id: &str, bot: &str) -> Self {
        Self::load(bot, json!({"id": id, "bot": bot, "items": [], "turns": []}))
    }

    pub fn load(bot: &str, saved: Value) -> Self {
        Self {
            bot: bot.to_owned(),
            saved,
            state: State::Idle,
            writing: String::new(),
            answer: None,
            since: 0,
        }
    }

    pub fn items(&self) -> &[Value] {
        self.saved["items"].as_array().map_or(&[], Vec::as_slice)
    }

    pub fn busy(&self) -> bool {
        matches!(self.state, State::Thinking | State::Asking(_))
    }

    pub fn push(&mut self, list: &str, value: Value) {
        match self.saved[list].as_array_mut() {
            Some(items) => items.push(value),
            None => self.saved[list] = json!([value]),
        }
    }

    pub fn title(&self) -> String {
        self.items()
            .iter()
            .find(|i| i["k"] == "user")
            .and_then(|i| i["t"].as_str()?.lines().next())
            .map_or("新しいチャット".into(), |t| {
                t.chars().take(40).collect()
            })
    }

    pub fn save(&self, store: &mut Store) -> malakt_core::Result<()> {
        let id = self.saved["id"].as_str().unwrap_or_default().to_owned();
        store.set_setting(&format!("ai.chat.{id}"), Some(&self.saved.to_string()))?;
        let preview = self
            .items()
            .iter()
            .rev()
            .find(|i| i["k"] == "assistant")
            .and_then(|i| i["t"].as_str())
            .unwrap_or_default();
        let row = json!({
            "id": id, "title": self.title(), "bot": self.bot,
            "updated": malakt_core::now_ms(),
            "preview": preview.chars().take(80).collect::<String>(),
        });
        store.change_setting("ai.chats", move |now| {
            let mut index: Value = now
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_else(|| json!({"current": id, "chats": []}));
            let chats = index["chats"].as_array_mut()?;
            chats.retain(|c| c["id"] != row["id"]);
            chats.insert(0, row);
            Some(index.to_string())
        })
    }
}

fn turns_of(saved: &Value) -> Vec<Turn> {
    let text = |v: &Value| v["t"].as_str().unwrap_or_default().to_owned();
    let word = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    saved["turns"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            Some(match v["k"].as_str()? {
                "user" => Turn::User(text(v)),
                "assistant" => Turn::Assistant {
                    text: text(v),
                    calls: v["calls"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|c| wire::ToolCall {
                            id: word(&c["id"]),
                            name: word(&c["name"]),
                            args: c["args"].clone(),
                        })
                        .collect(),
                    raw: serde_json::from_value::<Wire>(v["raw"]["wire"].clone())
                        .ok()
                        .map(|wire| (wire, v["raw"]["v"].clone())),
                },
                "tool" => Turn::Tool {
                    id: word(&v["id"]),
                    name: word(&v["name"]),
                    output: text(v),
                    is_error: v["e"] == true,
                },
                _ => return None,
            })
        })
        .collect()
}

pub fn service(store: &Store) -> (Provider, String) {
    let setting = |key: &str| store.setting(key).ok().flatten();
    let provider = setting("ai.provider")
        .and_then(|p| Provider::parse(&p))
        .unwrap_or(Provider::Claude);
    let model = setting(&format!("ai.model.{}", provider.as_str()))
        .unwrap_or_else(|| provider.default_model().to_owned());
    (provider, model)
}

fn endpoint(store: &Store, provider: Provider, model: &str) -> Result<provider::Endpoint, String> {
    let key = keys::lookup(&keys::Keychain, provider, |name| std::env::var(name).ok())?
        .map(|(key, _)| key)
        .ok_or_else(|| format!("{} の API キーがありません", provider.label()))?;
    if provider != Provider::Local {
        return provider::endpoint(provider, model, &key);
    }
    let url = store
        .setting("ai.local.url")
        .map_err(|e| e.to_string())?
        .ok_or("ローカル AI の URL を設定に入れてください")?;
    let server = local::identify(&|url, headers| http::probe(url, headers), &url, &key)
        .ok_or_else(|| format!("ローカル AI（{url}）につながりません"))?;
    Ok(local::endpoint(&server, &key))
}

pub struct Work {
    pub db: PathBuf,
    pub chat: String,
    pub bot: AiBot,
    pub saved: Value,
}

pub fn start(work: Work, out: Sender<Msg>) {
    std::thread::spawn(move || {
        let tell = |step| {
            let _ = out.send(Msg::Bot(work.chat.clone(), step));
        };
        let done = think(&work, &tell);
        tell(Step::Done(done));
    });
}

fn think(work: &Work, tell: &dyn Fn(Step)) -> Result<(), String> {
    let core = |e: malakt_core::Error| e.to_string();
    let mut store = Store::open(&work.db).map_err(core)?;
    let (provider, model) = service(&store);
    let endpoint = endpoint(&store, provider, &model)?;
    let rules = tools::global_rules(&store, false, tools::RuleForm::Names).map_err(core)?;
    let system = tools::system_prompt_as(Some(&work.bot), &rules);
    let tool_list: Vec<_> = tools::definitions()
        .into_iter()
        .filter(|t| !tools::in_app_only(&t.name))
        .collect();
    let shell = malakt_ai::shell::Shell::standard();
    let mut turns = turns_of(&work.saved);
    loop {
        let body = wire::body(
            endpoint.wire,
            &wire::Request {
                model: &model,
                effort: malakt_ai::Effort::Default,
                system: &system,
                turns: &turns,
                tools: &tool_list,
                fallbacks: endpoint.fallbacks,
                prefix_ttl: endpoint.prefix_ttl,
                media: wire::Media::None,
                plan: endpoint.plan,
            },
        );
        let response = http::post_json_with(&endpoint.url, &endpoint.headers, &body, &|text| {
            tell(Step::Text(text.to_owned()));
        })?;
        let reply = wire::parse(endpoint.wire, &response)?;
        let calls = reply.calls.clone();
        let mut turn = json!({
            "k": "assistant", "t": reply.text,
            "calls": calls.iter().map(|c| json!({"id": c.id, "name": c.name, "args": c.args}))
                .collect::<Vec<_>>(),
        });
        if let Some(raw) = &reply.raw {
            turn["raw"] = json!({"wire": endpoint.wire, "v": raw});
        }
        tell(Step::Said {
            item: json!({"k": "assistant", "t": reply.text, "at": malakt_core::now_ms()}),
            turn: Some(turn),
        });
        turns.push(reply.into_turn(endpoint.wire));
        if calls.is_empty() {
            return Ok(());
        }
        for call in calls {
            let allowed = !tools::needs_confirmation(&call.name) || {
                let (answer, wait) = std::sync::mpsc::channel();
                tell(Step::Ask {
                    question: tools::confirmation_text(&store, &call.name, &call.args, &shell),
                    answer,
                });
                wait.recv().unwrap_or(false)
            };
            let started = malakt_core::now_ms();
            let result = if allowed {
                let actor = Actor::Bot {
                    id: work.bot.id.clone(),
                    name: work.bot.name.clone(),
                    via: Box::new(Actor::Ai {
                        name: provider.label().to_owned(),
                        run: None,
                    }),
                };
                malakt_core::lock::write_while_unlocked(&mut store, |_| Ok(()))
                    .map_err(core)
                    .and_then(|()| {
                        store.acting(actor, |store| {
                            tools::execute(store, None, &call.name, &call.args)
                        })
                    })
            } else {
                Err("ユーザーが拒否しました".into())
            };
            let state = match (&result, allowed) {
                (Ok(_), _) => "done",
                (Err(_), false) => "denied",
                _ => "failed",
            };
            let is_error = result.is_err();
            let output = result.unwrap_or_else(|e| e);
            tell(Step::Said {
                item: json!({
                    "k": "tool", "t": tools::summary(&call.name, &call.args), "s": state,
                    "d": is_error.then_some(&output), "at": malakt_core::now_ms(),
                    "span": [started, malakt_core::now_ms()],
                }),
                turn: Some(json!({
                    "k": "tool", "id": call.id, "name": call.name, "t": output, "e": is_error,
                })),
            });
            turns.push(Turn::Tool {
                id: call.id,
                name: call.name,
                output,
                is_error,
            });
        }
    }
}
