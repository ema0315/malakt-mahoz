use malakt_words::{mark, say, tell};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gpui_kit::*;
use malakt_caldav::http::Discovery;
use malakt_link::host::Line;
use malakt_screens::serve::Ties;
use serde_json::{json, Value};

use malakt_ai::keys::KeyStore;
use malakt_core::folders::Home;
use malakt_core::Store;
use malakt_plugins::{Plugins, Reply, ShelfChange};

use super::{shelf, Note, Remote};
use crate::artifact_net::PASSWORD_WHAT;
use crate::caldav::{self, CalDav, Discover, Secrets};
use crate::mcp_http::{self, PortMode};
use crate::plugin_net::Net;

const LOOK: Duration = Duration::from_millis(100);
const LONGEST: usize = 1100;
const NONE: &str = mark!("この環境ではサーバーに接続できません");
const NO_PLACE: &str = mark!("データベースの場所が分からないので、MCP を HTTP で起動できません。");

pub(super) type Program = Arc<Mutex<Option<String>>>;

struct Tied {
    keys: Arc<dyn KeyStore>,
    here: Option<(Arc<dyn Secrets>, Discover)>,
    notes: async_channel::Sender<Note>,
    homes: crate::skill_folders::Homes,
    program: Program,
    net: Option<Net>,
}

impl Tied {
    fn here(&self) -> Result<&(Arc<dyn Secrets>, Discover), String> {
        self.here.as_ref().ok_or_else(|| tell(NONE).into())
    }
}

impl Ties for Tied {
    fn discover(&self, url: &str, user: &str, password: &str) -> Result<Discovery, String> {
        (self.here()?.1)(url, user, password)
    }

    fn resume_command(&self, run: &malakt_core::AgentRun) -> Option<String> {
        let program = self.program.lock();
        let program = program.unwrap_or_else(PoisonError::into_inner).clone();
        crate::agent_chip::resume_line(run, program.as_deref()).map(|(_, line)| line)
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

    fn password(&self, name: &str) -> Result<Option<String>, String> {
        self.keys.read(name, malakt_words::tell(PASSWORD_WHAT))
    }

    fn keep_password(&self, name: &str, password: Option<&str>) -> Result<(), String> {
        match password {
            Some(password) => self
                .keys
                .write(name, malakt_words::tell(PASSWORD_WHAT), password),
            None => self.keys.remove(name, malakt_words::tell(PASSWORD_WHAT)),
        }
    }

    fn skill_homes(&self) -> Vec<Home> {
        let homes = self.homes.lock();
        homes.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn shelf(&self, store: &Store) -> Result<Plugins, String> {
        crate::plugins::load(store).opened()
    }

    fn change_shelf(&self, store: &mut Store, change: ShelfChange) -> Result<(), String> {
        let changed = shelf::change(store, change);
        self.notes
            .send_blocking(Note::Shelved)
            .map_err(|_| say!("PC のアプリが閉じられました").to_owned())?;
        changed
    }

    fn web(&self, url: &str, accept: &str, max: u64) -> Result<Reply, String> {
        match &self.net {
            Some(net) => (net.0)(url, accept, max),
            None => malakt_screens::plugins::ask(url, accept, max),
        }
    }

    fn run_plugin(
        &self,
        store: &mut Store,
        hash: &str,
        export: &str,
        input: &Value,
    ) -> Result<String, String> {
        shelf::run(store, hash, export, input)
    }
}

pub(super) fn ties(
    notes: async_channel::Sender<Note>,
    program: Program,
    cx: &App,
) -> Arc<dyn Ties> {
    let caldav = cx.try_global::<CalDav>();
    Arc::new(Tied {
        keys: crate::ai::shared(cx).read(cx).key_store(),
        here: caldav.map(|c| (c.secrets.clone(), c.discover.clone())),
        notes,
        homes: crate::skill_folders::homes(cx),
        program,
        net: cx.try_global::<Net>().cloned(),
    })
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
            "port": port.unwrap_or(config.port), "host": config.host, "url": port.map(mcp_http::url),
        })
    }

    fn start_http(
        &self,
        ask: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Task<Option<String>>, String> {
        let store = &self.db.read(cx).store;
        let place = store.file_path().ok_or(tell(NO_PLACE))?;
        let asked = ask["port"]
            .as_u64()
            .and_then(|port| u16::try_from(port).ok());
        let mut config = mcp_http::config(store).unwrap_or_default();
        if let Some(host) = ask["host"].as_str() {
            config.host = match host.trim() {
                "" => mcp_http::USUAL_HOST.to_owned(),
                host => host.to_owned(),
            };
        }
        let config = mcp_http::Config {
            mode: if ask["fixed"] == true {
                PortMode::Fixed
            } else {
                PortMode::Auto
            },
            port: asked
                .filter(|port| *port > 0)
                .ok_or(say!("ポートを指定してください"))?,
            ..config
        };
        let opening = mcp_http::start(place, config.clone(), cx);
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
