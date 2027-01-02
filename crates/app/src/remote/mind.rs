use malakt_words::{mark, say, tell};
use std::time::Duration;

use gpui_kit::*;
use malakt_ai::cursor::param_value;
use malakt_ai::provider::Effort;
use malakt_ai::shelf::Needs;
use malakt_ai::Provider;
use malakt_link::host::Line;
use serde_json::{json, Value};

use super::agent::knob;
use super::live::Rows;
use super::Remote;
use crate::ai::{self, KeyState, Session};
use crate::ai_pick::{self, Entry, Kind};
use crate::usage::Watched;

const LOOK: Duration = Duration::from_millis(100);
const LONGEST: usize = 300;
const LATE: &str = mark!("モデルの一覧が時間内に届きませんでした。");
const ADD: &str = "add";
const FITTING: &str = "fit:";
pub(super) const UNKNOWN: &str = mark!("このサービスは PC にありません");

pub(super) struct Seat {
    pub(super) session: Entity<Session>,
    lent: bool,
}

impl Seat {
    pub(super) fn leave(self, cx: &mut App) {
        if self.lent {
            ai::shared(cx).update(cx, |shared, cx| shared.release_guest(&self.session, cx));
        }
    }
}

fn service(provider: Provider) -> Value {
    json!({
        "id": provider.as_str(),
        "name": provider.label(),
        "short": provider.label(),
        "group": provider.access().group(),
        "badge": provider.access().badge(),
        "mark": provider.access().icon(),
        "tint": provider.access().tint(),
        "kind": "pc",
    })
}

fn services(session: &Session) -> Vec<Value> {
    let rows = ai_pick::services(session).into_iter().map(|provider| {
        let mut row = service(provider);
        row["unset"] = json!(!session.is_set(provider));
        row["signedOut"] = json!(provider
            .compat()
            .is_some_and(|agent| malakt_ai::acp::is_signed_out(agent.name)));
        row["agent"] = json!(Needs::of(provider) == Needs::Agent);
        row
    });
    rows.collect()
}

fn models(session: &Session) -> Vec<Value> {
    let mut group = SharedString::default();
    let mut rows = Vec::new();
    for entry in ai_pick::entries(Kind::Model, "", session) {
        match entry {
            Entry::Head(name) => group = name,
            Entry::Model { id, .. } => {
                let mut row = json!({
                    "id": id.as_ref(), "name": session.model_label(&id).as_ref(), "group": group.as_ref(),
                });
                if group.as_ref() == say!("おすすめ") {
                    row["pick"] = json!(true);
                }
                rows.push(row);
            }
            _ => {}
        }
    }
    rows
}

fn told(session: &Session) -> Value {
    let model = session.model();
    let shown = match model.is_empty() {
        false => session.model_label(model),
        true if session.provider.is_agent() => session.default_model_label(),
        true => say!("未選択").into(),
    };
    let efforts = session.effort_choices().into_iter();
    let (values, usual) = (session.model_values(model), session.usual_values());
    let controls = session.model_controls().into_iter().map(|control| {
        let value = param_value(&values, &control.id).unwrap_or_default();
        let usual = usual.as_ref();
        knob(
            &control,
            value,
            usual.map(|usual| param_value(usual, &control.id).unwrap_or_default()),
        )
    });
    json!({
        "service": service(session.provider),
        "services": services(session),
        "model": model,
        "modelName": shown.as_ref(),
        "models": models(session),
        "effort": session.effort.as_str(),
        "efforts": efforts
            .map(|effort| json!({"id": effort.as_str(), "name": effort.label()}))
            .collect::<Vec<_>>(),
        "controls": controls.collect::<Vec<_>>(),
    })
}

fn choose(session: &mut Session, ask: &Value, cx: &mut Context<Session>) -> Result<(), String> {
    let picked = ["service", "model", "effort", "param"];
    if picked.iter().all(|key| ask[*key].is_null()) {
        return Ok(());
    }
    session.error = None;
    if ask["service"] == ADD {
        session.add_custom(cx);
    } else if let Some(id) = ask["service"].as_str() {
        let provider = session.provider_named(id).ok_or(tell(UNKNOWN))?;
        session.set_provider(provider, cx);
    }
    if let Some(model) = ask["model"].as_str() {
        session.set_model(model, cx);
    }
    if let Some(effort) = ask["effort"].as_str() {
        session.set_effort(Effort::read(effort), cx);
    }
    if let (Some(id), Some(value)) = (ask["param"]["id"].as_str(), ask["param"]["value"].as_str()) {
        session.set_model_param(id, value, cx);
    }
    match &session.error {
        Some(why) => Err(why.to_string()),
        None => Ok(()),
    }
}

fn answer(line: Line, ask: Value, mut said: Value, rows: Rows, cx: &App) {
    cx.background_executor()
        .spawn(async move {
            said["rows"] = rows.with_key();
            line.answer(&ask, Ok(said));
        })
        .detach();
}

pub(super) fn fitted(ask: &Value) -> Option<&str> {
    ask["chat"].as_str()?.strip_prefix(FITTING)
}

pub(super) fn chooses(ask: &Value) -> bool {
    ["service", "model", "effort"]
        .iter()
        .any(|key| ask[*key].is_string())
        || ask["param"].is_object()
}

impl Remote {
    pub(super) fn seat(&self, ask: &Value, cx: &mut Context<Self>) -> Result<Seat, String> {
        let chat = ask["chat"].as_str().unwrap_or_default();
        if let Some(talk) = self.talks.iter().find(|talk| talk.at(chat)) {
            return Ok(Seat {
                session: talk.session(),
                lent: false,
            });
        }
        let shared = ai::shared(cx);
        if shared.read(cx).chat_id() == chat {
            return Ok(Seat {
                session: shared,
                lent: false,
            });
        }
        let session = shared.update(cx, |shared, cx| {
            if let Some(service) = fitted(ask) {
                let provider = shared.provider_named(service).ok_or(tell(UNKNOWN))?;
                let shell = match ask.get("shell") {
                    Some(shell) => shell.as_str().map(str::to_owned),
                    None => shared.shell_beside(provider),
                };
                return Ok(shared.new_fitting(provider, shell, ai::Whose::Talk, cx));
            }
            if shared.chat_known(chat, cx) {
                return shared.guest_chat(chat, cx);
            }
            let bot = match ask["bot"].as_str().filter(|id| !id.is_empty()) {
                Some(bot) => bot.to_owned(),
                None => shared.main_bot(cx)?.id,
            };
            Ok(shared.new_guest(&bot, cx))
        })?;
        Ok(Seat {
            session,
            lent: true,
        })
    }

    fn watched(&mut self, line: Line, ask: Value, seat: Seat, how: String, cx: &mut Context<Self>) {
        let chat = seat.session.clone();
        let shared = ai::shared(cx);
        let holder = match shared.read(cx).provider == chat.read(cx).provider {
            true => shared,
            false => chat.clone(),
        };
        if matches!(holder.read(cx).key, KeyState::Unknown) {
            holder.update(cx, |s, cx| s.refresh_key(cx));
        }
        cx.spawn(async move |_, cx| {
            let mut waited = 0;
            let mut wait = async |more: &dyn Fn(&App) -> bool, cx: &mut AsyncApp| {
                while waited < LONGEST && cx.update(|cx| more(cx)) {
                    waited += 1;
                    cx.background_executor().timer(LOOK).await;
                }
            };
            let session = &chat;
            let unread = |cx: &App| matches!(session.read(cx).key, KeyState::Unknown);
            wait(&unread, cx).await;
            let watched = |cx: &App| Watched::of(session.read(cx), cx);
            cx.update(|cx| watched(cx).look(&how, cx));
            if how != "now" {
                wait(&|cx| watched(cx).gauge(cx).loading, cx).await;
            }
            cx.update(|cx| {
                let now = session.read(cx);
                let (mut said, rows) = (told(now), Rows::of(now, cx));
                let seen = watched(cx);
                let gauge = seen.gauge(cx);
                said["usage"] = gauge.drawn();
                if let Some(help) = seen.help(&gauge, cx) {
                    said["usage"]["help"] = help.told();
                }
                seat.leave(cx);
                answer(line, ask, said, rows, cx);
            });
        })
        .detach();
    }

    pub(super) fn mind(&mut self, line: Line, ask: Value, cx: &mut Context<Self>) {
        let seat = match self.seat(&ask, cx) {
            Ok(seat) => seat,
            Err(why) => return line.answer(&ask, Err(why)),
        };
        if let Err(why) = seat.session.update(cx, |s, cx| choose(s, &ask, cx)) {
            seat.leave(cx);
            return line.answer(&ask, Err(why));
        }
        if let Some(how) = ask["usage"].as_str().map(str::to_owned) {
            return self.watched(line, ask, seat, how, cx);
        }
        let shown = malakt_words::asked(ask["lang"].as_str());
        if ask["models"] != true {
            let session = seat.session.read(cx);
            let (said, rows) =
                malakt_words::showing(shown, || (told(session), Rows::of(session, cx)));
            seat.leave(cx);
            return answer(line, ask, said, rows, cx);
        }
        cx.spawn(async move |_, cx| {
            let unread = |cx: &App| matches!(seat.session.read(cx).key, KeyState::Unknown);
            for _ in 0..LONGEST {
                if fitted(&ask).is_none() || !cx.update(|cx| unread(cx)) {
                    break;
                }
                cx.background_executor().timer(LOOK).await;
            }
            cx.update(|cx| {
                seat.session.update(cx, |s, cx| match ask["again"] == true {
                    true => s.fetch_models(cx),
                    false => s.want_models(cx),
                })
            });
            for _ in 0..LONGEST {
                if !cx.update(|cx| seat.session.read(cx).models_loading()) {
                    break;
                }
                cx.background_executor().timer(LOOK).await;
            }
            cx.update(|cx| {
                let session = seat.session.read(cx);
                let (mut said, rows) =
                    malakt_words::showing(shown, || (told(session), Rows::of(session, cx)));
                let late = session.models_loading();
                said["busy"] = json!(late);
                said["fault"] = json!(session
                    .models_fault()
                    .or(session.error.clone())
                    .or(late.then(|| tell(LATE).into()))
                    .map(|why| malakt_ai::brief(&why).to_owned()));
                seat.leave(cx);
                answer(line, ask, said, rows, cx);
            });
        })
        .detach();
    }
}
