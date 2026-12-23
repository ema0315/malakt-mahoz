use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;
use malakt_caldav::http::Discovery;
use malakt_mobile::link::{host::Line, serve::Ties};
use serde_json::{json, Value};

use super::Remote;
use crate::caldav::{self, CalDav, Discover, Secrets};
use crate::mcp_http::{self, PortMode};

const LOOK: Duration = Duration::from_millis(100);
const LONGEST: usize = 1100;
const NONE: &str = "この環境ではサーバーに接続できません";
const NO_PLACE: &str = "データベースの場所が分からないので、MCP を HTTP で起動できません。";

struct Tied(Option<(Arc<dyn Secrets>, Discover)>);

impl Tied {
    fn here(&self) -> Result<&(Arc<dyn Secrets>, Discover), String> {
        self.0.as_ref().ok_or_else(|| NONE.into())
    }
}

impl Ties for Tied {
    fn discover(&self, url: &str, user: &str, password: &str) -> Result<Discovery, String> {
        (self.here()?.1)(url, user, password)
    }

    fn secret(&self, account: &str, url: &str) -> Result<String, String> {
        caldav::password_of(&*self.here()?.0, account, url)
    }

    fn keep(&self, account: &str, secret: Option<&str>) -> Result<(), String> {
        let secrets = &self.here()?.0;
        match secret {
            Some("") => Ok(()),
            Some(secret) => secrets.set(account, secret),
            None => secrets.delete(account),
        }
    }
}

pub(super) fn ties(cx: &App) -> Arc<dyn Ties> {
    let caldav = cx.try_global::<CalDav>();
    Arc::new(Tied(
        caldav.map(|c| (c.secrets.clone(), c.discover.clone())),
    ))
}

pub(super) fn answer(line: Line, ask: Value, cx: &mut App) {
    let syncer = caldav::shared(cx);
    let account = ask["sync"].as_str().map(str::to_owned);
    if let Some(id) = &account {
        syncer.update(cx, |s, cx| s.request(id, true, cx));
    }
    cx.spawn(async move |cx| {
        let id = account.unwrap_or_default();
        for _ in 0..LONGEST {
            if !cx.update(|cx| syncer.read(cx).busy(&id)) {
                break;
            }
            cx.background_executor().timer(LOOK).await;
        }
        let said = cx.update(|cx| {
            let syncer = syncer.read(cx);
            json!({"states": syncer.states(), "fault": syncer.state(&id).error})
        });
        line.answer(&ask, Ok(said));
    })
    .detach();
}

impl Remote {
    fn http_shown(&self, cx: &App) -> Value {
        let config = mcp_http::config(&self.db.read(cx).store).unwrap_or_default();
        let port = mcp_http::port(cx);
        json!({
            "epoch": 0, "fixed": config.mode == PortMode::Fixed,
            "port": port.unwrap_or(config.port), "url": port.map(mcp_http::url),
        })
    }

    fn start_http(
        &self,
        ask: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Task<Option<String>>, String> {
        let store = &self.db.read(cx).store;
        let place = store.file_path().ok_or(NO_PLACE)?;
        let asked = ask["port"]
            .as_u64()
            .and_then(|port| u16::try_from(port).ok());
        let config = mcp_http::Config {
            mode: if ask["fixed"] == true {
                PortMode::Fixed
            } else {
                PortMode::Auto
            },
            port: asked
                .filter(|port| *port > 0)
                .ok_or("ポートを指定してください")?,
            ..mcp_http::config(store).unwrap_or_default()
        };
        let opening = mcp_http::start(place, config, cx);
        Ok(cx.spawn(async move |this, cx| {
            let port = match opening.await {
                Ok(port) => port,
                Err(why) => return Some(why.to_string()),
            };
            let saved = mcp_http::Config { port, ..config };
            let kept = this.update(cx, |this, cx| {
                this.db.update(cx, |db, cx| {
                    cx.notify();
                    mcp_http::save(&mut db.store, &saved)
                })
            });
            kept.ok()?.err().map(|why| why.to_string())
        }))
    }

    pub(super) fn http(&mut self, line: Line, ask: Value, cx: &mut Context<Self>) {
        let done = match ask["command"].as_str() {
            Some("start") => match self.start_http(&ask, cx) {
                Ok(done) => done,
                Err(why) => return line.answer(&ask, Err(why)),
            },
            Some("stop") => {
                let closing = mcp_http::stop(cx);
                let db = self.db.clone();
                cx.spawn(async move |_, cx| {
                    closing.await;
                    db.update(cx, |_, cx| cx.notify());
                    None
                })
            }
            _ => Task::ready(None),
        };
        cx.spawn(async move |this, cx| {
            let why = done.await;
            let shown = this.read_with(cx, |this, cx| this.http_shown(cx));
            line.answer(
                &ask,
                match (why, shown) {
                    (Some(why), _) => Err(why),
                    (None, shown) => shown.map_err(|e| e.to_string()),
                },
            );
        })
        .detach();
    }
}
