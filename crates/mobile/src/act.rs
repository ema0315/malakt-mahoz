mod put;

use std::{collections::BTreeMap, path::Path};

use anyhow::Result;
use malakt_core::{
    act::{self, NEW_PERSON},
    archive,
    artifact::{Kind, NEW_TITLE},
    bots::BotPatch,
    columns::{self, Column},
    commentlink,
    face::Owner,
    intake,
    timing::Basis,
    view, Error, Id, Store,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::screen::{scope_target, SavedSpace};

const CUSTOM_ICON_PX: u32 = 96;

#[derive(Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
pub enum Act {
    Sweep,
    Undo,
    ClockStyle {
        owner: Owner,
        set: BTreeMap<String, String>,
    },
    ClockFile {
        owner: Owner,
        field: String,
        path: String,
    },
    Redo,
    Theme {
        value: String,
    },
    WorkspaceBasis {
        id: Id,
        value: Option<String>,
    },
    StandardBasis {
        value: String,
    },
    Column {
        id: String,
        hidden: bool,
    },
    DueFormat {
        value: String,
    },
    DeleteArtifact {
        id: Id,
    },
    NewArtifact {
        task: Option<Id>,
        kind: Option<Kind>,
        body: Option<String>,
    },
    SaveSpace(Box<SavedSpace>),
    AddIcon {
        path: String,
    },
    IssueTicket {
        id: Id,
        person: Option<Id>,
    },
    RevokeTickets {
        id: Id,
    },
    Export {
        path: String,
    },
    Import {
        scope: String,
        path: String,
    },
    NewBot,
    RenameBot {
        id: Id,
        text: String,
    },
    BotIcon {
        id: Id,
        icon: Option<String>,
        color: Option<String>,
    },
    MainBot {
        id: Id,
    },
    DeleteBot {
        id: Id,
    },
    ReadNotice {
        id: Id,
    },
    ReadNotices,
    ReadReports,
    ReadTask {
        id: Id,
        #[serde(default)]
        all: bool,
    },
    ReadChat {
        id: Id,
    },
    Put {
        kind: put::Kind,
        #[serde(default)]
        id: Id,
        key: String,
        value: Value,
    },
    Make {
        kind: put::Kind,
        workspace: Option<Id>,
    },
    Drop {
        kind: put::Kind,
        id: Id,
    },
    RestoreRule {
        key: String,
    },
    Forget {
        id: Id,
        fact: String,
    },
    AppIcon {
        icon: Option<String>,
        color: Option<String>,
    },
    ExceptPerson {
        id: Id,
    },
    ExceptWorkspace {
        id: Id,
    },
    #[serde(untagged)]
    Task(act::Act),
}

fn invalid(text: &str) -> Error {
    Error::Invalid(text.into())
}

fn toggle<T: PartialEq>(list: &mut Vec<T>, value: T) {
    match list.iter().position(|v| *v == value) {
        Some(at) => {
            list.remove(at);
        }
        None => list.push(value),
    }
}

fn done() -> malakt_core::Result<Value> {
    Ok(json!({}))
}

fn notice(text: impl Into<String>) -> malakt_core::Result<Value> {
    let text: String = text.into();
    Ok(json!({"notice":text}))
}

fn removed(name: &str) -> malakt_core::Result<Value> {
    Ok(json!({"notice":format!("「{name}」を削除しました。"),"undo":true}))
}

fn import(s: &mut Store, place: Option<&str>, path: &Path) -> Result<Value> {
    if archive::is_export(path) {
        let manifest = archive::import_from_path(s, path)?;
        return Ok(json!({
            "notice":format!("{} 件のタスクを取り込みました。", manifest.counts.tasks)
        }));
    }
    let batch = intake::read_file(path, &intake::FileOptions::default())?;
    let made = match place {
        Some(_) => None,
        None => Some(s.create_workspace(None, batch.source.label())?.id),
    };
    let report = match s.import_batch(place.or(made.as_deref()), &batch) {
        Ok(report) => report,
        Err(error) => {
            if let Some(id) = made {
                s.delete_workspace(&id)?;
            }
            return Err(error.into());
        }
    };
    Ok(json!({"notice":report.summary(batch.source)}))
}

impl Act {
    pub fn run(self, s: &mut Store) -> Result<Value> {
        match self {
            Act::Undo => {
                let undone = s.undo()?;
                let notice = if undone {
                    "元に戻しました。"
                } else {
                    "元に戻せる操作がありません。"
                };
                return Ok(json!({"undone":undone,"notice":notice}));
            }
            Act::Redo => {
                let redone = s.redo()?;
                let notice = if redone {
                    "やり直しました。"
                } else {
                    "やり直せる操作がありません。"
                };
                return Ok(json!({"redone":redone,"notice":notice}));
            }
            Act::Sweep => {
                let now = view::now();
                s.undo_mark()?;
                let seconds = malakt_core::now_ms() / 1000;
                malakt_core::pulse::Pulse::default().beat(s, &now, seconds)?;
                s.undo_skip()?;
                return Ok(json!({}));
            }
            Act::Export { path } => {
                let manifest = archive::export_to_path(s, path)?;
                return Ok(json!({
                    "notice":format!("{} 件のタスクを書き出しました。", manifest.counts.tasks)
                }));
            }
            Act::Import { scope, path } => {
                return import(s, scope_target(&scope), Path::new(&path));
            }
            _ => {}
        }
        Ok(act::from_outside(s, |s| self.write(s))?)
    }

    fn write(self, s: &mut Store) -> malakt_core::Result<Value> {
        match self {
            Act::Sweep | Act::Undo | Act::Redo | Act::Export { .. } | Act::Import { .. } => done(),
            Act::ClockStyle { owner, set } => {
                let changes: Vec<(&str, &str)> =
                    set.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                s.patch_clock_style(owner, &changes)?;
                let sound = changes
                    .iter()
                    .find(|(field, key)| field.ends_with("sound") && !key.is_empty());
                Ok(json!({"ring":sound.map(|(field, _)| json!({"owner":owner,"field":field}))}))
            }
            Act::ClockFile { owner, field, path } => {
                crate::studio::keep(s, owner, &field, Path::new(&path))
                    .map_err(|why| Error::Invalid(why.to_string()))?;
                let ring = field
                    .ends_with("sound")
                    .then(|| json!({"owner":owner,"field":field}));
                Ok(json!({"ring":ring}))
            }
            Act::Theme { value } => {
                if !["light", "dark", "system"].contains(&value.as_str()) {
                    return Err(invalid("表示の色を選んでください"));
                }
                s.set_setting("theme", Some(&value))?;
                done()
            }
            Act::WorkspaceBasis { id, value } => {
                s.set_workspace_time_basis(&id, value.as_deref().and_then(Basis::parse))?;
                Ok(json!({"readPr":""}))
            }
            Act::StandardBasis { value } => {
                s.set_time_basis_standard(Basis::parse(&value).unwrap_or_default())?;
                Ok(json!({"readPr":""}))
            }
            Act::Column { id, hidden } => {
                let column = Column::of(&id)
                    .ok_or_else(|| Error::Invalid(format!("列がありません: {id}")))?;
                columns::hide(s, column, hidden)?;
                done()
            }
            Act::DueFormat { value } => {
                let value = view::DueFormat::from_key(Some(&value));
                let saved = (value != view::DueFormat::default()).then(|| value.key());
                s.set_setting("due.format", saved)?;
                done()
            }
            Act::DeleteArtifact { id } => {
                let title = s.artifact(&id)?.title;
                s.delete_artifact(&id)?;
                removed(&title)
            }
            Act::NewArtifact { task, kind, body } => {
                let kind = kind.unwrap_or_default();
                let (title, body) = match body.filter(|b| !b.trim().is_empty()) {
                    Some(text) => (
                        commentlink::label(text.trim_start_matches(['#', ' '])),
                        text,
                    ),
                    None => (NEW_TITLE.into(), kind.starter()),
                };
                let made = s.create_artifact(task.as_deref(), &title, kind, &body)?;
                Ok(json!({"id":made.id}))
            }
            Act::SaveSpace(saved) => {
                saved.save(s)?;
                notice("ワークスペースの設定を保存しました。")
            }
            Act::AddIcon { path } => {
                let png = malakt_ai::picture::shrink_file_to(Path::new(&path), CUSTOM_ICON_PX)
                    .map_err(Error::Invalid)?;
                Ok(json!({"name":s.add_custom_icon(&png)?}))
            }
            Act::IssueTicket { id, person } => {
                let made = s.issue_ticket(&id, person.as_deref())?;
                Ok(json!({
                    "secret":made.secret,"until":view::format_datetime(made.expires_at)
                }))
            }
            Act::RevokeTickets { id } => {
                let count = s.revoke_tickets(&id)?;
                notice(format!("{count} 枚の完了チケットを取り消しました。"))
            }
            Act::NewBot => {
                let made = s.create_ai_bot("", "")?;
                Ok(json!({"id":made.id,"name":made.name}))
            }
            Act::RenameBot { id, text } => bot(
                s,
                &id,
                BotPatch {
                    name: Some(text),
                    ..Default::default()
                },
            ),
            Act::BotIcon { id, icon, color } => bot(
                s,
                &id,
                BotPatch {
                    icon: Some(icon),
                    color: Some(color),
                    ..Default::default()
                },
            ),
            Act::MainBot { id } => {
                s.set_main_ai_bot(&id)?;
                done()
            }
            Act::DeleteBot { id } => {
                let name = s.ai_bot(&id)?.name;
                s.delete_ai_bot(&id)?;
                removed(&name)
            }
            Act::ReadNotice { id } => {
                s.mark_notice_read(&id)?;
                done()
            }
            Act::ReadNotices => {
                s.mark_all_notices_read()?;
                done()
            }
            Act::ReadReports => {
                s.mark_bot_notices_read()?;
                done()
            }
            Act::ReadTask { id, all } => {
                if all {
                    s.mark_task_notices_read(&id)?;
                } else {
                    s.mark_task_bot_notices_read(&id)?;
                }
                done()
            }
            Act::ReadChat { id } => {
                s.mark_chat_notices_read(&id)?;
                done()
            }
            Act::Put {
                kind,
                id,
                key,
                value,
            } => put::put(s, kind, &id, &key, value),
            Act::Make { kind, workspace } => put::make(s, kind, workspace.as_deref()),
            Act::Drop { kind, id } => put::drop(s, kind, &id),
            Act::RestoreRule { key } => {
                let made = s.restore_default_ai_skill(&key)?;
                Ok(json!({"id":made.id}))
            }
            Act::Forget { id, fact } => {
                s.forget_ai_bot(&id, &fact)?;
                done()
            }
            Act::AppIcon { icon, color } => {
                s.set_setting("app.icon", icon.as_deref())?;
                s.set_setting("app.icon_color", color.as_deref())?;
                done()
            }
            Act::ExceptPerson { id } => {
                let mut notices = s.done_notices()?;
                toggle(&mut notices.muted_people, id);
                s.set_done_notices(&notices)?;
                done()
            }
            Act::ExceptWorkspace { id } => {
                let mut notices = s.done_notices()?;
                toggle(&mut notices.muted_workspaces, id);
                s.set_done_notices(&notices)?;
                done()
            }
            Act::Task(act) => Ok(json!(act.run(s)?)),
        }
    }
}

fn bot(s: &mut Store, id: &str, patch: BotPatch) -> malakt_core::Result<Value> {
    s.update_ai_bot(id, &patch)?;
    done()
}
