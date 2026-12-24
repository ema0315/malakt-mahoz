use std::time::Duration;

use gpui_kit::*;
use malakt_ai::provider::Effort;
use malakt_ai::Provider;
use malakt_mobile::link::host::Line;
use serde_json::{json, Value};

use super::live::Rows;
use super::Remote;
use crate::ai::{self, Session};
use crate::ai_pick::{self, Entry, Kind};

const LOOK: Duration = Duration::from_millis(100);
const LONGEST: usize = 300;
const LATE: &str = "モデルの一覧が時間内に届きませんでした。";
const ADD: &str = "add";
const UNKNOWN: &str = "このサービスは PC にありません";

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
        "short": provider.short_label(),
        "group": provider.access().group(),
        "badge": provider.access().badge(),
        "kind": "pc",
    })
}

fn models(session: &Session) -> Vec<Value> {
    let mut group = SharedString::default();
    let mut rows = Vec::new();
    for entry in ai_pick::entries(Kind::Model, "", session) {
        match entry {
            Entry::Head(name) => group = name,
            Entry::Model { id, .. } => rows.push(json!({
                "id": id.as_ref(), "name": session.model_label(&id).as_ref(), "group": group.as_ref(),
            })),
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
        true => "未選択".into(),
    };
    let efforts = session.effort_choices().into_iter();
    json!({
        "service": service(session.provider),
        "services": session.providers().into_iter().map(service).collect::<Vec<_>>(),
        "model": model,
        "modelName": shown.as_ref(),
        "models": models(session),
        "effort": session.effort.as_str(),
        "efforts": efforts
            .map(|effort| json!({"id": effort.as_str(), "name": effort.label()}))
            .collect::<Vec<_>>(),
    })
}

fn choose(session: &mut Session, ask: &Value, cx: &mut Context<Session>) -> Result<(), String> {
    session.error = None;
    if ask["service"] == ADD {
        session.add_custom(cx);
    } else if let Some(id) = ask["service"].as_str() {
        let provider = session.provider_named(id).ok_or(UNKNOWN)?;
        session.set_provider(provider, cx);
    }
    if let Some(model) = ask["model"].as_str() {
        session.set_model(model, cx);
    }
    if let Some(effort) = ask["effort"].as_str() {
        session.set_effort(Effort::read(effort), cx);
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

pub(super) fn chooses(ask: &Value) -> bool {
    ["service", "model", "effort"]
        .iter()
        .any(|key| ask[*key].is_string())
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

    pub(super) fn mind(&mut self, line: Line, ask: Value, cx: &mut Context<Self>) {
        let seat = match self.seat(&ask, cx) {
            Ok(seat) => seat,
            Err(why) => return line.answer(&ask, Err(why)),
        };
        if let Err(why) = seat.session.update(cx, |s, cx| choose(s, &ask, cx)) {
            seat.leave(cx);
            return line.answer(&ask, Err(why));
        }
        if ask["models"] != true {
            let session = seat.session.read(cx);
            let (said, rows) = (told(session), Rows::of(session, cx));
            seat.leave(cx);
            return answer(line, ask, said, rows, cx);
        }
        seat.session.update(cx, |s, cx| match ask["again"] == true {
            true => s.fetch_models(cx),
            false => s.want_models(cx),
        });
        cx.spawn(async move |_, cx| {
            for _ in 0..LONGEST {
                if !cx.update(|cx| seat.session.read(cx).models_loading()) {
                    break;
                }
                cx.background_executor().timer(LOOK).await;
            }
            cx.update(|cx| {
                let session = seat.session.read(cx);
                let mut said = told(session);
                let late = session.models_loading();
                said["busy"] = json!(late);
                said["fault"] = json!(session
                    .models_fault()
                    .or(session.error.clone())
                    .or(late.then(|| LATE.into()))
                    .map(|why| malakt_ai::brief(&why).to_owned()));
                let rows = Rows::of(session, cx);
                seat.leave(cx);
                answer(line, ask, said, rows, cx);
            });
        })
        .detach();
    }
}
