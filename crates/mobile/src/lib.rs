pub mod account;
mod act;
mod data_tools;
#[path = "../../plugins/src/manifest.rs"]
pub mod manifest;
mod mcp;
mod native;
pub mod pair;
mod plugins;
mod programs;
mod screen;
#[cfg(any(target_os = "android", all(test, unix)))]
mod shell;
#[path = "../../core/src/mcp_transport.rs"]
pub mod transport;

use anyhow::{bail, ensure, Context, Result};
use malakt_core::{
    bots::BotPatch,
    lock, now_ms,
    peer::{Packet, Review, Selection},
    Scope, Status, Store, TaskDraft, TaskFilter,
};
use pair::{Event, Pair};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Request {
    Screen {
        #[serde(flatten)]
        view: screen::View,
    },
    Act {
        #[serde(flatten)]
        act: act::Act,
    },
    Native {
        #[serde(flatten)]
        action: native::Action,
    },
    List,
    Workspace {
        name: String,
    },
    Task {
        id: Option<String>,
        workspace: Option<String>,
        title: String,
        description: String,
        due: Option<String>,
        status: Status,
        original: Option<Value>,
    },
    Bot {
        id: Option<String>,
        name: String,
        instructions: String,
        original: Option<Value>,
    },
    Addresses,
    Start {
        selection: Selection,
        address: String,
        listen: bool,
    },
    Poll,
    Approve {
        code: String,
    },
    Apply {
        choices: Vec<bool>,
    },
    Cancel,
}

#[derive(Default)]
enum Stage {
    #[default]
    Idle,
    Pairing(Pair, Option<String>),
    Sending(Pair, Packet),
    Reviewing(Review),
}

pub struct Client {
    store: Store,
    stage: Stage,
}

fn task(t: &malakt_core::Task) -> Value {
    json!({"id":t.id,"title":t.title,"description":t.description,"status":t.status,"due":t.due,"workspace":t.workspace_id})
}

fn bot(b: &malakt_core::bots::AiBot) -> Value {
    json!({"id":b.id,"name":b.name,"instructions":b.instructions})
}

fn check_original(current: Value, original: Option<Value>) -> malakt_core::Result<()> {
    if Some(current) != original {
        return Err(malakt_core::Error::Invalid(
            "別の場所で変更されました。開き直してください".into(),
        ));
    }
    Ok(())
}

impl Client {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Ok(Self {
            store: Store::open(path)?,
            stage: Stage::Idle,
        })
    }

    pub fn call(&mut self, input: &str) -> String {
        match self.handle(input) {
            Ok(value) => value.to_string(),
            Err(e) => {
                self.stage = Stage::Idle;
                json!({"error":e.to_string()}).to_string()
            }
        }
    }

    fn handle(&mut self, input: &str) -> Result<Value> {
        let request: Request = serde_json::from_str(input)?;
        let s = &mut self.store;
        ensure!(lock::allows_outside(s, now_ms() / 1000)?, "ロック中です");
        match request {
            Request::Screen { view } => return view.read(s),
            Request::Act { act } => return act.run(s),
            Request::Native { action } => return action.run(s),
            Request::List => {}
            Request::Workspace { name } => {
                s.create_workspace(None, &name)?;
            }
            Request::Task {
                id,
                workspace,
                title,
                description,
                due,
                status,
                original,
            } => {
                if let Some(id) = id {
                    lock::write_while_unlocked(s, |s| {
                        let old = s.task(&id)?;
                        check_original(task(&old), original)?;
                        let mut draft = TaskDraft::from(&old);
                        draft.title = title;
                        draft.description = description;
                        draft.status = status;
                        draft.due = due;
                        s.update_task(&id, &draft)
                    })?;
                } else {
                    s.create_task(
                        workspace.as_deref(),
                        &TaskDraft {
                            title,
                            description,
                            status,
                            due,
                            ..Default::default()
                        },
                    )?;
                }
            }
            Request::Bot {
                id,
                name,
                instructions,
                original,
            } => {
                if let Some(id) = id {
                    lock::write_while_unlocked(s, |s| {
                        check_original(bot(&s.ai_bot(&id)?), original)?;
                        s.update_ai_bot(
                            &id,
                            &BotPatch {
                                name: Some(name),
                                instructions: Some(instructions),
                                ..Default::default()
                            },
                        )
                    })?;
                } else {
                    s.create_ai_bot(&name, &instructions)?;
                }
            }
            Request::Addresses => {
                let selections: Vec<_> = malakt_core::peer::Selection::ALL
                    .into_iter()
                    .map(|part| json!({"id":part,"name":part.label()}))
                    .collect();
                return Ok(json!({"addresses":pair::addresses()?,"selections":selections}));
            }
            Request::Start {
                selection,
                address,
                listen,
            } => {
                self.stage = Stage::Idle;
                let pair = Pair::start(selection, &address, listen)?;
                let result = json!({"address":pair.address});
                self.stage = Stage::Pairing(pair, None);
                return Ok(result);
            }
            Request::Poll => {
                let pair = match &self.stage {
                    Stage::Pairing(p, _) | Stage::Sending(p, _) => p,
                    _ => bail!("接続していません"),
                };
                match pair.poll()? {
                    Some(Event::Code(code)) => {
                        let Stage::Pairing(_, c) = &mut self.stage else {
                            bail!("接続し直してください")
                        };
                        *c = Some(code.clone());
                        return Ok(json!({"code":code}));
                    }
                    Some(Event::Received(packet)) => {
                        let Stage::Sending(_, local) = std::mem::take(&mut self.stage) else {
                            bail!("承認が必要です")
                        };
                        let review = local.review(packet)?;
                        let result = json!({"changes":review.changes()});
                        self.stage = Stage::Reviewing(review);
                        return Ok(result);
                    }
                    None => return Ok(json!({})),
                }
            }
            Request::Approve { code } => {
                let Stage::Pairing(pair, Some(expected)) = std::mem::take(&mut self.stage) else {
                    bail!("照合してください")
                };
                ensure!(code == expected, "照合コードが一致しません");
                let local = s.peer_packet(pair.selection)?;
                pair.approve(local.clone())?;
                self.stage = Stage::Sending(pair, local);
                return Ok(json!({}));
            }
            Request::Apply { choices } => {
                let Stage::Reviewing(review) = std::mem::take(&mut self.stage) else {
                    bail!("受信データがありません")
                };
                review.apply(s, &choices)?;
            }
            Request::Cancel => {
                self.stage = Stage::Idle;
                return Ok(json!({}));
            }
        }
        let tasks = s
            .tasks(Scope::All, &TaskFilter::default())?
            .iter()
            .map(task)
            .collect::<Vec<_>>();
        let mut sorted_bots = s.ai_bots()?;
        sorted_bots.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
        let bots = sorted_bots.iter().map(bot).collect::<Vec<_>>();
        let workspaces = s
            .workspaces()?
            .iter()
            .map(|w| json!({"id":w.id,"name":w.name}))
            .collect::<Vec<_>>();
        Ok(json!({"tasks":tasks,"workspaces":workspaces,"bots":bots}))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lane {
    Edits,
    Views,
    Own,
}

const SLOW: [&str; 14] = [
    "answer", "account", "acp", "arrange", "ask", "bundle", "caldav", "console", "job", "mcp",
    "models", "plugin", "program", "shell",
];

fn lane(input: &str) -> Lane {
    let ask: Value = serde_json::from_str(input).unwrap_or_default();
    match ask["op"].as_str() {
        Some("screen") => Lane::Views,
        Some("native") if ask["action"].as_str().is_some_and(|a| SLOW.contains(&a)) => Lane::Own,
        _ => Lane::Edits,
    }
}

pub fn request(path: &str, input: &str) -> String {
    static EDITS: std::sync::Mutex<Option<Client>> = std::sync::Mutex::new(None);
    static VIEWS: std::sync::Mutex<Option<Client>> = std::sync::Mutex::new(None);
    let run = || -> Result<String> {
        let kept = match lane(input) {
            Lane::Edits => &EDITS,
            Lane::Views => &VIEWS,
            Lane::Own => return Ok(Client::open(path)?.call(input)),
        };
        let mut current = kept
            .lock()
            .map_err(|_| anyhow::anyhow!("アプリを開き直してください"))?;
        if current
            .as_ref()
            .is_none_or(|c| c.store.path() != Some(Path::new(path)))
        {
            *current = Some(Client::open(path)?);
        }
        Ok(current.as_mut().context("データを開けません")?.call(input))
    };
    run().unwrap_or_else(|e| json!({"error":e.to_string()}).to_string())
}

#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_app_malakt_mobile_Main_call(
    mut env: jni::JNIEnv,
    _: jni::objects::JClass,
    path: jni::objects::JString,
    input: jni::objects::JString,
) -> jni::sys::jstring {
    let mut run = || -> jni::errors::Result<_> {
        let path: String = env.get_string(&path)?.into();
        let input: String = env.get_string(&input)?.into();
        Ok(env.new_string(request(&path, &input))?.into_raw())
    };
    run().unwrap_or(std::ptr::null_mut())
}

#[cfg(target_os = "ios")]
mod ios {
    use std::ffi::{c_char, CStr, CString};

    #[no_mangle]
    unsafe extern "C" fn malakt_call(path: *const c_char, input: *const c_char) -> *mut c_char {
        let path = CStr::from_ptr(path).to_string_lossy();
        let input = CStr::from_ptr(input).to_string_lossy();
        CString::new(super::request(&path, &input))
            .unwrap()
            .into_raw()
    }

    #[no_mangle]
    unsafe extern "C" fn malakt_free(value: *mut c_char) {
        drop(CString::from_raw(value));
    }
}

pub fn ai_services() -> Value {
    native::chat::services::catalog()
}

pub fn settings_catalog() -> Value {
    serde_json::from_str(include_str!("native/settings.json")).expect("設定の一覧")
}
