use super::ties;
use anyhow::{Context, Result};
use malakt_ai::artifact::net::{
    fetch_asked, password_name, read_identity, reply, send, shown_body, state_label, Asked, State,
};
use malakt_core::{
    artifact_net::{origin_of, Host},
    lock, new_id, view, Store,
};
use malakt_words::say;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
};

const FOLDER: &str = "certs";

#[derive(Debug, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Net {
    Look {
        artifact: String,
    },
    Ask {
        artifact: String,
        text: String,
    },
    Fetch {
        artifact: String,
        text: String,
        password: Option<String>,
    },
    Decide {
        artifact: String,
        origin: String,
        allowed: bool,
        cert: Option<String>,
        #[serde(default)]
        only: Option<Only>,
    },
    Forget {
        artifact: String,
        origin: String,
    },
    AddCert {
        path: String,
        password: String,
    },
    RemoveCert {
        cert: String,
    },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Only {
    Allowed,
    Cert,
}

pub fn sends(ask: &Value) -> bool {
    ask["action"] == "page_net" && ask["command"] == "fetch"
}

pub fn writes(ask: &Value) -> bool {
    match ask["command"].as_str() {
        Some("look" | "ask") => false,
        Some("fetch") => {
            let asked = fetch_asked(ask["text"].as_str().unwrap_or_default());
            let asked = asked.and_then(|(_, asked)| asked.ok());
            asked.is_some_and(|asked| !["GET", "HEAD"].contains(&asked.method.as_str()))
        }
        _ => true,
    }
}

fn folder(s: &Store) -> Result<PathBuf> {
    let path = s.path().context(say!("データの場所が分かりません"))?;
    Ok(path.parent().unwrap_or(Path::new("")).to_owned())
}

impl Net {
    pub fn run(self, s: &mut Store) -> Result<Value> {
        match self {
            Self::Look { artifact } => look(s, &artifact),
            Self::Ask { artifact, text } => {
                Ok(ask(s, &artifact, &text).unwrap_or_else(|e| failed(&text, format!("{e:#}"))))
            }
            Self::Fetch {
                artifact,
                text,
                password,
            } => Ok(fetch(s, &artifact, &text, password)
                .unwrap_or_else(|e| failed(&text, format!("{e:#}")))),
            Self::Decide {
                artifact,
                origin,
                allowed,
                cert,
                only,
            } => {
                lock::write_while_unlocked(s, |s| {
                    let (allowed, cert) = match only {
                        None => (allowed, cert),
                        Some(only) => match (only, s.artifact_host(&artifact, &origin)?) {
                            (_, None) => return Ok(()),
                            (Only::Allowed, Some(now)) => (allowed, now.cert_id),
                            (Only::Cert, Some(now)) => (now.allowed, cert),
                        },
                    };
                    s.set_artifact_host(&artifact, &origin, allowed, cert.as_deref())?;
                    Ok(())
                })?;
                look(s, &artifact)
            }
            Self::Forget { artifact, origin } => {
                lock::write_while_unlocked(s, |s| s.forget_artifact_host(&artifact, &origin))?;
                look(s, &artifact)
            }
            Self::AddCert { path, password } => add(s, Path::new(&path), &password),
            Self::RemoveCert { cert } => remove(s, &cert),
        }
    }
}

fn look(s: &Store, artifact: &str) -> Result<Value> {
    let hosts = s.artifact_hosts()?;
    let hosts = hosts
        .into_iter()
        .filter(|host| host.artifact_id.eq_ignore_ascii_case(artifact))
        .map(|host| json!({"id":host.origin,"allowed":host.allowed,"cert":host.cert_id}));
    let certs = s.client_certs()?.into_iter();
    let certs = certs.map(|cert| json!({"id":cert.id,"name":cert.name}));
    Ok(json!({"hosts":hosts.collect::<Vec<_>>(),"certs":certs.collect::<Vec<_>>()}))
}

fn add(s: &mut Store, path: &Path, password: &str) -> Result<Value> {
    let from = path.to_str().context(say!("ファイルを開けません"))?;
    read_identity(from, password).map_err(anyhow::Error::msg)?;
    let name = path.file_name().context(say!("ファイル名がありません"))?;
    let name = name.to_string_lossy().into_owned();
    let (home, id) = (folder(s)?, new_id());
    let own = Path::new(FOLDER).join(&id).join(&name);
    let kept = home.join(&own);
    fs::create_dir_all(kept.parent().unwrap_or(&home))?;
    fs::copy(path, &kept)?;
    if let Some(ties) = ties() {
        ties.keep_password(&password_name(&id), Some(password))
            .map_err(anyhow::Error::msg)?;
    }
    let shown = if super::on_desktop() { kept } else { own };
    let shown = shown.to_string_lossy().into_owned();
    lock::write_while_unlocked(s, |s| s.add_client_cert(Some(&id), &name, &shown))?;
    Ok(json!({"id":id,"name":name}))
}

fn remove(s: &mut Store, id: &str) -> Result<Value> {
    let kept = folder(s)?.join(s.client_cert(id)?.path);
    let own = folder(s)?.join(FOLDER).join(id);
    lock::write_while_unlocked(s, |s| s.remove_client_cert(id))?;
    if kept.starts_with(&own) && own.exists() {
        fs::remove_dir_all(own)?;
    }
    if let Some(ties) = ties() {
        ties.keep_password(&password_name(id), None)
            .map_err(anyhow::Error::msg)?;
    }
    Ok(json!({}))
}

enum Way {
    Shut(String),
    Closed,
    Open(Host),
    Unasked(String),
}

fn way(s: &Store, artifact: &str, asked: &Asked) -> Result<Way> {
    let Some(origin) = origin_of(&asked.url) else {
        return Ok(Way::Shut(say!("{url} に送れません", url = asked.url)));
    };
    Ok(match s.artifact_host(artifact, &origin)? {
        None => Way::Unasked(origin),
        Some(host) if host.allowed => Way::Open(host),
        Some(_) => Way::Closed,
    })
}

fn row(asked: &Asked, state: &State) -> Value {
    let (label, bad) = state_label(state);
    let heads = asked.headers.iter();
    let heads = heads.map(|(name, value)| format!("{name}: {value}"));
    let fault = match state {
        State::Failed { error } => Some(error),
        _ => None,
    };
    json!({
        "time":view::format_clock(malakt_core::now_ms()),"method":asked.method,"url":asked.url,
        "heads":heads.collect::<Vec<_>>(),"body":shown_body(asked.body.as_deref()),
        "state":label,"bad":bad,"fault":fault,"busy":matches!(state, State::Waiting | State::Sending)
    })
}

fn refused(asked: &Asked) -> String {
    not_allowed(&origin_of(&asked.url).unwrap_or_default())
}

pub fn not_allowed(origin: &str) -> String {
    say!("{origin} との通信は許可されていません", origin)
}

fn ask(s: &Store, artifact: &str, text: &str) -> Result<Value> {
    let (call, asked) = fetch_asked(text).context(say!("ページからの依頼を読めませんでした"))?;
    let stop = |error: String| reply(call, &Err(error));
    let asked = match asked {
        Ok(asked) => asked,
        Err(error) => return Ok(json!({"script":stop(error)})),
    };
    Ok(match way(s, artifact, &asked)? {
        Way::Shut(error) => json!({"script":stop(error)}),
        Way::Closed => {
            json!({"script":stop(refused(&asked)),"row":row(&asked, &State::Refused)})
        }
        Way::Unasked(origin) => json!({"origin":origin,"row":row(&asked, &State::Waiting)}),
        Way::Open(host) => {
            let mut row = row(&asked, &State::Sending);
            let cert = host.cert_id.map(|id| s.client_cert(&id)).transpose()?;
            row["cert"] = json!(cert.as_ref().map(|cert| &cert.name));
            json!({"cert":cert.map(|cert| cert.id),"row":row})
        }
    })
}

fn fetch(s: &Store, artifact: &str, text: &str, password: Option<String>) -> Result<Value> {
    let (call, asked) = fetch_asked(text).context(say!("ページからの依頼を読めませんでした"))?;
    let asked = asked.map_err(anyhow::Error::msg)?;
    let Way::Open(host) = way(s, artifact, &asked)? else {
        let error = Err(refused(&asked));
        return Ok(json!({"script":reply(call, &error),"row":row(&asked, &State::Refused)}));
    };
    let cert = host.cert_id.map(|id| s.client_cert(&id)).transpose()?;
    let name = cert.as_ref().map(|cert| cert.name.clone());
    let home = folder(s)?;
    let identity = cert.map(|cert| {
        let kept = match ties() {
            Some(ties) => ties.password(&password_name(&cert.id))?,
            None => password,
        };
        let path = home.join(&cert.path);
        read_identity(&path.to_string_lossy(), &kept.unwrap_or_default()).map(|i| i.cert)
    });
    let roots = malakt_caldav::server_roots();
    let answer = identity
        .transpose()
        .and_then(|cert| send(&asked, cert, roots));
    let state = match &answer {
        Ok(answer) => State::Done {
            status: answer.status,
            received: answer.body.len(),
        },
        Err(error) => State::Failed {
            error: error.clone(),
        },
    };
    let mut row = row(&asked, &state);
    row["cert"] = json!(name);
    Ok(json!({"script":reply(call, &answer),"row":row}))
}

pub fn failed(text: &str, error: String) -> Value {
    let Some((call, Ok(asked))) = fetch_asked(text) else {
        return json!({"error":error});
    };
    let row = row(
        &asked,
        &State::Failed {
            error: error.clone(),
        },
    );
    json!({"script":reply(call, &Err(error)),"row":row})
}
