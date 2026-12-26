use malakt_words::say;
use std::sync::Arc;

use gpui_kit::*;
use malakt_ai::keys::KeyStore;
use malakt_core::artifact_net::origin_of;
use ureq::tls::RootCerts;

pub use crate::artifact::net::*;
use crate::term::Terms;

pub(crate) struct Waiting {
    n: u64,
    page: u64,
    call: u64,
    artifact: String,
    origin: String,
    asked: Asked,
}

fn keys(cx: &App) -> Arc<dyn KeyStore> {
    crate::ai::shared(cx).read(cx).key_store()
}

impl Terms {
    pub(crate) fn reload_net(&mut self, cx: &mut Context<Self>) {
        let (hosts, certs) = {
            let store = &self.db.read(cx).store;
            (store.artifact_hosts(), store.client_certs())
        };
        match (hosts, certs) {
            (Ok(hosts), Ok(certs)) => {
                if self.net.hosts != hosts || self.net.certs != certs {
                    self.net.hosts = hosts;
                    self.net.certs = certs;
                    cx.notify();
                }
            }
            (Err(e), _) | (_, Err(e)) => self.fail(
                say!("アーティファクトの通信の許可を読めませんでした: {e}", e),
                cx,
            ),
        }
    }

    pub(crate) fn net_fetch(
        &mut self,
        page: u64,
        artifact: String,
        call: u64,
        asked: Result<Asked, String>,
        cx: &mut Context<Self>,
    ) {
        let asked = match asked {
            Ok(asked) => asked,
            Err(error) => return self.net_reply(page, call, &Err(error), cx),
        };
        if !self.db.read(cx).unlocked {
            return self.net_reply(
                page,
                call,
                &Err(say!("アプリがロックされています").into()),
                cx,
            );
        }
        let Some(origin) = origin_of(&asked.url) else {
            return self.net_reply(
                page,
                call,
                &Err(say!("{url} に送れません", url = asked.url)),
                cx,
            );
        };
        self.net.next += 1;
        let n = self.net.next;
        self.net.log.push(Sent {
            n,
            artifact: artifact.clone(),
            at: malakt_core::now_ms(),
            method: asked.method.clone(),
            url: asked.url.clone(),
            headers: asked.headers.clone(),
            body: shown_body(asked.body.as_deref()),
            sent: asked.body.as_ref().map_or(0, Vec::len),
            cert: None,
            state: State::Waiting,
        });
        cx.notify();
        let host = self.db.read(cx).store.artifact_host(&artifact, &origin);
        match host {
            Ok(Some(host)) if host.allowed => self.net_run(n, page, call, asked, host.cert_id, cx),
            Ok(Some(_)) => self.net_refuse(n, page, call, &origin, cx),
            Ok(None) => {
                if !self
                    .net
                    .asks
                    .iter()
                    .any(|a| a.artifact.eq_ignore_ascii_case(&artifact) && a.origin == origin)
                {
                    self.net.asks.push(Ask {
                        artifact: artifact.clone(),
                        origin: origin.clone(),
                    });
                }
                self.net_waiting.push(Waiting {
                    n,
                    page,
                    call,
                    artifact,
                    origin,
                    asked,
                });
            }
            Err(e) => self.net_failed(
                n,
                page,
                call,
                say!("通信の許可を読めませんでした: {e}", e),
                cx,
            ),
        }
    }

    pub fn net_decide(
        &mut self,
        artifact: &str,
        origin: &str,
        allowed: bool,
        cert: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.ask_owner(cx, || crate::term::mirror::Cmd::NetDecide {
            artifact: artifact.to_owned(),
            origin: origin.to_owned(),
            allowed,
            cert: cert.clone(),
        }) {
            return;
        }
        let saved = self.db.update(cx, |db, _| {
            db.store
                .set_artifact_host(artifact, origin, allowed, cert.as_deref())
        });
        let host = match saved {
            Ok(host) => host,
            Err(e) => {
                self.net.error = Some(say!("通信の許可を保存できませんでした: {e}", e));
                cx.notify();
                return;
            }
        };
        self.net.error = None;
        self.net
            .asks
            .retain(|a| !(a.artifact.eq_ignore_ascii_case(artifact) && a.origin == host.origin));
        let (ready, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.net_waiting)
            .into_iter()
            .partition(|w| w.artifact.eq_ignore_ascii_case(artifact) && w.origin == host.origin);
        self.net_waiting = rest;
        self.reload_net(cx);
        for waiting in ready {
            if host.allowed {
                self.net_run(
                    waiting.n,
                    waiting.page,
                    waiting.call,
                    waiting.asked,
                    host.cert_id.clone(),
                    cx,
                );
            } else {
                self.net_refuse(waiting.n, waiting.page, waiting.call, &host.origin, cx);
            }
        }
        cx.notify();
    }

    pub fn net_forget(&mut self, artifact: &str, origin: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || crate::term::mirror::Cmd::NetForget {
            artifact: artifact.to_owned(),
            origin: origin.to_owned(),
        }) {
            return;
        }
        let done = self
            .db
            .update(cx, |db, _| db.store.forget_artifact_host(artifact, origin));
        self.net.error = done
            .err()
            .map(|e| say!("通信の許可を取り消せませんでした: {e}", e));
        self.reload_net(cx);
        cx.notify();
    }

    pub fn net_add_cert(
        &mut self,
        id: &str,
        name: &str,
        path: &str,
        password: &str,
        cx: &mut Context<Self>,
    ) {
        if self.ask_owner(cx, || crate::term::mirror::Cmd::NetAddCert {
            id: id.to_owned(),
            name: name.to_owned(),
            path: path.to_owned(),
            password: password.to_owned(),
        }) {
            return;
        }
        let keys = keys(cx);
        let saved = keys
            .write(
                &password_name(id),
                malakt_words::tell(PASSWORD_WHAT),
                password,
            )
            .and_then(|()| {
                self.db
                    .update(cx, |db, _| db.store.add_client_cert(Some(id), name, path))
                    .map_err(|e| say!("証明書を保存できませんでした: {e}", e))
            });
        self.net.error = saved.err();
        self.reload_net(cx);
        cx.notify();
    }

    pub fn net_remove_cert(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || crate::term::mirror::Cmd::NetRemoveCert {
            id: id.to_owned(),
        }) {
            return;
        }
        let removed = self
            .db
            .update(cx, |db, _| db.store.remove_client_cert(id))
            .map_err(|e| say!("証明書を外せませんでした: {e}", e))
            .and_then(|()| keys(cx).remove(&password_name(id), malakt_words::tell(PASSWORD_WHAT)));
        self.net.error = removed.err();
        self.reload_net(cx);
        cx.notify();
    }

    fn net_run(
        &mut self,
        n: u64,
        page: u64,
        call: u64,
        asked: Asked,
        cert: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let cert = match cert.map(|id| self.db.read(cx).store.client_cert(&id)) {
            None => None,
            Some(Ok(cert)) => Some(cert),
            Some(Err(e)) => {
                return self.net_failed(n, page, call, say!("証明書を読めませんでした: {e}", e), cx)
            }
        };
        if let Some(sent) = self.net.sent_mut(n) {
            sent.state = State::Sending;
            sent.cert = cert.as_ref().map(|c| c.name.clone());
        }
        cx.notify();
        let keys = keys(cx);
        let (done, result) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let identity = cert
                .map(|cert| {
                    let password = keys
                        .read(&password_name(&cert.id), malakt_words::tell(PASSWORD_WHAT))?
                        .unwrap_or_default();
                    read_identity(&cert.path, &password).map(|i| i.cert)
                })
                .transpose();
            let answer = identity.and_then(|cert| send(&asked, cert, RootCerts::PlatformVerifier));
            if done.send_blocking(answer).is_err() {
                eprintln!("アーティファクトの通信の結果を渡す先がありませんでした");
            }
        });
        cx.spawn(async move |this, cx| {
            let Ok(answer) = result.recv().await else {
                return;
            };
            if let Err(gone) = this.update(cx, |this, cx| this.net_done(n, page, call, answer, cx))
            {
                eprintln!("アーティファクトの通信の結果を受け取る画面がありませんでした: {gone}");
            }
        })
        .detach();
    }

    fn net_done(
        &mut self,
        n: u64,
        page: u64,
        call: u64,
        answer: Result<Answer, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(sent) = self.net.sent_mut(n) {
            sent.state = match &answer {
                Ok(a) => State::Done {
                    status: a.status,
                    received: a.body.len(),
                },
                Err(error) => State::Failed {
                    error: error.clone(),
                },
            };
        }
        cx.notify();
        self.net_reply(page, call, &answer, cx);
    }

    fn net_refuse(&mut self, n: u64, page: u64, call: u64, origin: &str, cx: &mut Context<Self>) {
        if let Some(sent) = self.net.sent_mut(n) {
            sent.state = State::Refused;
        }
        cx.notify();
        let error = say!("{origin} との通信は許可されていません", origin);
        self.net_reply(page, call, &Err(error), cx);
    }

    fn net_failed(&mut self, n: u64, page: u64, call: u64, error: String, cx: &mut Context<Self>) {
        if let Some(sent) = self.net.sent_mut(n) {
            sent.state = State::Failed {
                error: error.clone(),
            };
        }
        cx.notify();
        self.net_reply(page, call, &Err(error), cx);
    }

    fn net_reply(
        &mut self,
        page: u64,
        call: u64,
        answer: &Result<Answer, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(engine) = self.page(page).and_then(|p| p.engine.clone()) else {
            return;
        };
        if let Err(error) = engine.eval(&reply(call, answer), Box::new(|_| {})) {
            self.fail(
                say!(
                    "アーティファクトのページに通信の結果を渡せませんでした: {error}",
                    error
                ),
                cx,
            );
        }
    }
}
