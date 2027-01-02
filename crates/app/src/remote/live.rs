use malakt_words::{mark, say, tell};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;
use malakt_ai::chatgpt;
use malakt_ai::keys::{self, KeyStore, Source};
use malakt_ai::local;
use malakt_ai::provider::Shape;
use malakt_ai::Provider;
use malakt_link::host::Line;
use serde_json::{json, Map, Value};

use super::{mind, own, Remote};
use crate::ai::{self, EnvFn, GithubAccount, Session};
use crate::ai_settings::AiRow;
use crate::term;

const ROWS: [(&str, AiRow); 12] = [
    ("AiCustom", AiRow::Custom),
    ("AiServer", AiRow::Server),
    ("AiChatGpt", AiRow::ChatGpt),
    ("AiGrokBuild", AiRow::GrokBuild),
    ("AiUsageShell", AiRow::UsageShell),
    ("AiKey", AiRow::Key),
    ("AiAgentShell", AiRow::AgentShell),
    ("AiClaudeQuota", AiRow::ClaudeQuota),
    ("AiCoordinator", AiRow::Coordinator),
    ("AiShell", AiRow::Shell),
    ("AiAcpShell", AiRow::AcpShell),
    ("AiAccount", AiRow::Account),
];
type KeyConfig = (Arc<dyn KeyStore>, Arc<EnvFn>);

const UNREAD: &str = mark!("設定を確認してください");
const UNSAVED: &str = mark!("設定を保存できませんでした");
const LOOK: Duration = Duration::from_millis(50);
const LONGEST: usize = 600;

pub(super) fn takes(ask: &Value) -> bool {
    let key = ask["key"].as_str().unwrap_or_default();
    ask["act"] == "put"
        && ask["kind"] == "settings"
        && (ROWS.iter().any(|(id, _)| *id == key) || own::ROWS.contains(&key))
}

fn choice(id: &str, name: &str) -> Value {
    json!({"id": id, "name": name})
}

fn menu(value: &str, choices: Vec<Value>) -> Value {
    json!({
        "look": "chips", "value": value, "choices": choices,
        "standard": "", "changed": !value.is_empty(),
    })
}

fn shells(chosen: Option<&str>, standard: &str, cx: &App) -> Value {
    let terms = term::shared(cx).read(cx);
    let mut choices = vec![choice("", standard)];
    choices.extend(terms.profiles().iter().map(|p| choice(&p.id, &p.name)));
    if let Some(gone) = chosen.filter(|id| terms.profiles().iter().all(|p| p.id != *id)) {
        choices.push(choice(gone, &term::agent_shell_label(Some(gone), cx)));
    }
    menu(chosen.unwrap_or_default(), choices)
}

fn coordinator(session: &Session) -> Value {
    let chosen = session
        .coordinator_set()
        .then(|| session.coordinator_model());
    let chosen = chosen.unwrap_or_default();
    let mut models = session.recommended_models_of(session.provider);
    if !chosen.is_empty() && models.iter().all(|id| id.as_ref() != chosen) {
        models.push(chosen.clone().into());
    }
    let mut choices = vec![choice("", say!("今のモデル"))];
    choices.extend(models.iter().map(|id| choice(id, &session.model_label(id))));
    menu(&chosen, choices)
}

fn drawn(id: &str, session: &Session, cx: &App) -> Value {
    let terms = term::shared(cx).read(cx);
    match id {
        "AiShell" => {
            let standard = malakt_ai::shell::Shell::standard().name();
            shells(
                terms.ai_profile.as_deref(),
                &say!("標準（{standard}）", standard),
                cx,
            )
        }
        "AiUsageShell" => {
            let same = say!(
                "AI のタブと同じ（{shell}）",
                shell = terms.ai_shell().name()
            );
            shells(terms.usage_profile.as_deref(), &same, cx)
        }
        "AiAcpShell" => {
            let standard = say!("標準（{shell}）", shell = terms.standard_acp_shell().name());
            shells(terms.acp_profile.as_deref(), &standard, cx)
        }
        "AiAgentShell" => {
            let same = say!("標準（{shell}）", shell = terms.acp_shell().name());
            shells(session.agent_profile.as_deref(), &same, cx)
        }
        "AiClaudeQuota" => {
            let value = crate::usage::claude_quota_on(cx).to_string();
            json!({"look": "switch", "value": value})
        }
        "AiCoordinator" => coordinator(ai::shared(cx).read(cx)),
        "AiServer" => {
            let root = ai::shared(cx).read(cx);
            json!({
                "look": "server", "value": root.local_url, "busy": root.local_searching,
                "fault": root.local_error.as_deref().filter(|_| !root.local_searching),
                "servers": local::choices(&root.local_found, root.local_server.as_ref()),
            })
        }
        "AiAccount" => {
            let text = match ai::shared(cx).read(cx).github() {
                GithubAccount::Login(login) => format!("@{login}"),
                GithubAccount::Missing => say!("gh にログインしていません").into(),
                GithubAccount::Unknown => String::new(),
            };
            json!({"look": "account", "text": text, "busy": ai::shared(cx).read(cx).github_reading()})
        }
        "AiCustom" => {
            let custom = session.custom(session.provider).and_then(Provider::compat);
            let shapes = Shape::ALL.map(|shape| choice(shape.as_str(), shape.label()));
            json!({
                "name": custom.map(|c| c.name), "url": custom.map(|c| c.base),
                "shape": custom.map(|c| c.shape.as_str()), "shapes": shapes,
                "hint": custom.map(|c| c.shape.example()),
            })
        }
        _ => json!({}),
    }
}

pub(super) struct Rows {
    shown: Map<String, Value>,
    held: Option<&'static str>,
    usage: Option<Value>,
    provider: Provider,
    config: KeyConfig,
}

impl Rows {
    pub(super) fn of(session: &Session, cx: &App) -> Self {
        let rows = ROWS.iter().filter(|(_, row)| row.shown_for(session, cx));
        let shown: Map<String, Value> = rows
            .map(|(id, _)| ((*id).to_owned(), drawn(id, session, cx)))
            .collect();
        Self {
            held: ["AiKey", "AiChatGpt", "AiGrokBuild"]
                .into_iter()
                .find(|id| shown.contains_key(*id)),
            usage: session
                .key_unread()
                .then(|| drawn("AiUsageShell", session, cx)),
            shown,
            provider: session.provider,
            config: session.key_config(),
        }
    }

    pub(super) fn with_key(mut self) -> Value {
        if let Some(held) = self.held {
            let found = keys::lookup(&*self.config.0, self.provider, |name| (self.config.1)(name));
            if let (Some(usage), Ok(Some((_, Source::ChatGpt)))) = (self.usage.take(), &found) {
                self.shown.insert("AiUsageShell".to_owned(), usage);
            }
            self.shown[held] = match found {
                Ok(Some((key, source))) => json!({
                    "text": keys::shown(&key, source), "own": source != Source::Env,
                }),
                Ok(None) => json!({"text": "", "needed": self.provider.needs_key()}),
                Err(why) => json!({"text": "", "fault": why}),
            };
        }
        Value::Object(self.shown)
    }
}

fn custom(provider: Provider, value: &str, cx: &mut App) -> Result<(), String> {
    let root = ai::shared(cx);
    if value.is_empty() {
        root.update(cx, |s, cx| s.remove_custom(provider, cx));
    } else {
        let next: Value = serde_json::from_str(value).map_err(|_| tell(UNREAD))?;
        let shape = next["shape"].as_str().and_then(Shape::parse);
        let (name, url) = (next["name"].as_str(), next["url"].as_str());
        let (Some(name), Some(url), Some(shape)) = (name, url, shape) else {
            return Err(tell(UNREAD).into());
        };
        root.update(cx, |s, cx| s.edit_custom(provider, name, url, shape, cx));
    }
    fault(root.read(cx))
}

fn fault(session: &Session) -> Result<(), String> {
    match &session.error {
        Some(why) => Err(why.to_string()),
        None => Ok(()),
    }
}

impl Remote {
    pub(super) fn live(&mut self, line: Line, ask: Value, cx: &mut Context<Self>) {
        let seat = match self.seat(&json!({}), cx) {
            Ok(seat) => seat,
            Err(why) => return line.answer(&ask, Err(why)),
        };
        let shown = malakt_words::asked(ask["lang"].as_str());
        let rows = malakt_words::showing(shown, || {
            let mut rows = Rows::of(seat.session.read(cx), cx);
            for id in own::ROWS {
                if let Some(row) = own::drawn(id, cx) {
                    rows.shown.insert(id.to_owned(), row);
                }
            }
            rows
        });
        seat.leave(cx);
        cx.background_executor()
            .spawn(async move { line.answer(&ask, Ok(rows.with_key())) })
            .detach();
    }

    pub(super) fn turn(&mut self, line: Line, ask: Value, cx: &mut Context<Self>) {
        if let Err(why) = self.change(&ask["ask"], cx) {
            return line.answer(&ask, Err(why));
        }
        let waiting = match ["AiAccount", "AiServer"]
            .iter()
            .any(|id| ask["ask"]["key"] == *id)
        {
            true => {
                line.answer(&ask, Ok(json!({})));
                None
            }
            false => Some((line, ask)),
        };
        let signing_out = waiting.as_ref().and_then(|(_, ask)| {
            let empty = ask["ask"]["value"].as_str().is_none_or(str::is_empty);
            let grok = ask["ask"]["key"] == "AiGrokBuild";
            (empty && (grok || ask["ask"]["key"] == "AiChatGpt")).then_some(grok)
        });
        cx.spawn(async move |this, cx| {
            for _ in 0..LONGEST {
                if !cx.update(|cx| ai::shared(cx).read(cx).settling()) {
                    break;
                }
                cx.background_executor().timer(LOOK).await;
            }
            match waiting {
                Some((line, ask)) => {
                    let failed = signing_out.and_then(|grok| {
                        cx.update(|cx| {
                            let session = ai::shared(cx).read(cx);
                            match grok {
                                true => session.grok_error.clone(),
                                false => session.chatgpt_error.clone(),
                            }
                        })
                    });
                    match failed {
                        Some(why) => line.answer(&ask, Err(why.to_string())),
                        None => line.answer(&ask, Ok(json!({}))),
                    }
                }
                None => {
                    let _closed =
                        this.update(cx, |this, _| this.tell_all(&json!({"event": "changed"})));
                }
            }
        })
        .detach();
    }

    fn change(&mut self, ask: &Value, cx: &mut Context<Self>) -> Result<(), String> {
        let value = match &ask["value"] {
            Value::Bool(on) => on.to_string(),
            value => value.as_str().unwrap_or_default().trim().to_owned(),
        };
        let picked = (!value.is_empty()).then_some(value.as_str());
        let key = ask["key"].as_str().unwrap_or_default();
        if own::ROWS.contains(&key) {
            return self.set_own(key, &value, cx);
        }
        let root = ai::shared(cx);
        root.update(cx, |s, _| s.error = None);
        match key {
            "AiShell" | "AiUsageShell" | "AiAcpShell" => {
                let kept = term::shared(cx).update(cx, |terms, cx| {
                    let kept = match key {
                        "AiShell" => {
                            terms.set_ai_profile(picked, cx);
                            &terms.ai_profile
                        }
                        "AiAcpShell" => {
                            terms.set_acp_profile(picked, cx);
                            &terms.acp_profile
                        }
                        _ => {
                            terms.set_usage_profile(picked, cx);
                            &terms.usage_profile
                        }
                    };
                    kept.as_deref() == picked
                });
                return match kept {
                    true => Ok(()),
                    false => Err(tell(UNSAVED).into()),
                };
            }
            "AiAccount" => root.update(cx, |s, cx| s.read_github(cx)),
            "AiServer" => root.update(cx, |s, cx| match local::normalize(&value) == s.local_url {
                true => s.search_local(cx),
                false => s.set_local_url(&value, cx),
            }),
            "AiCoordinator" => root.update(cx, |s, cx| s.set_coordinator(picked, cx)),
            "AiClaudeQuota" => root.update(cx, |s, cx| s.set_claude_quota(value == "true", cx)),
            _ => {
                let place = ask["id"].as_str().and_then(|id| id.split_once('/'));
                let (bot, chat) = place.unwrap_or_default();
                let seat = self.seat(&json!({"bot": bot, "chat": chat}), cx)?;
                let session = seat.session.clone();
                let fitting = mind::fitted(&json!({"chat": chat})).is_some();
                let done = self.keep(key, &value, &session, fitting, cx);
                seat.leave(cx);
                done?;
            }
        }
        fault(root.read(cx))
    }

    fn keep(
        &mut self,
        key: &str,
        value: &str,
        session: &Entity<Session>,
        fitting: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let root = ai::shared(cx);
        session.update(cx, |s, _| s.error = None);
        match key {
            "AiCustom" => return custom(session.read(cx).provider, value, cx),
            "AiAgentShell" => {
                for one in [Some(session), fitting.then_some(&root)]
                    .into_iter()
                    .flatten()
                {
                    one.update(cx, |s, cx| {
                        s.set_agent_profile((!value.is_empty()).then_some(value), cx)
                    });
                }
            }
            "AiChatGpt" if !value.is_empty() => {
                chatgpt::adopt(&*session.read(cx).key_config().0, value)?;
                root.update(cx, |s, cx| s.refresh_key(cx));
            }
            "AiChatGpt" => root.update(cx, |s, cx| s.sign_out_chatgpt(cx)),
            "AiGrokBuild" if !value.is_empty() => {
                return Err(say!("Grok Build には PC でサインインしてください").into());
            }
            "AiGrokBuild" => root.update(cx, |s, cx| s.sign_out_grok(cx)),
            _ => {
                session.update(cx, |s, cx| match value {
                    "" => s.delete_key(cx),
                    key => s.save_key(key, cx),
                });
                if *session != root {
                    root.update(cx, |s, cx| {
                        s.read_keyed(cx);
                        s.refresh_key(cx)
                    });
                }
            }
        }
        fault(session.read(cx))
    }
}
