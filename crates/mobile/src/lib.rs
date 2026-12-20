mod native;
mod pair;
mod terminal;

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
    Native {
        #[serde(flatten)]
        action: native::Action,
    },
    Terminal {
        address: String,
        user: String,
        password: String,
        fingerprint: String,
    },
    Screen {
        input: Option<String>,
        offset: Option<usize>,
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
    Terminal(terminal::Terminal),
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
            Request::Native { action } => return action.run(s),
            Request::Terminal {
                address,
                user,
                password,
                fingerprint,
            } => {
                let shell = terminal::Terminal::open(&address, user, password, fingerprint)?;
                self.stage = Stage::Terminal(shell);
                return Ok(json!({}));
            }
            Request::Screen { input, offset } => {
                let Stage::Terminal(shell) = &self.stage else {
                    bail!("接続していません")
                };
                return shell.view(input, offset.unwrap_or_default());
            }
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
            Request::Addresses => return Ok(json!({"addresses":pair::addresses()?})),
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

pub fn request(path: &str, input: &str) -> String {
    static CLIENT: std::sync::Mutex<Option<Client>> = std::sync::Mutex::new(None);
    let run = || -> Result<String> {
        let mut current = CLIENT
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
