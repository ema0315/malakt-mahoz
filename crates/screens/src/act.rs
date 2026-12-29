mod put;

use malakt_words::say;
use std::{collections::BTreeMap, path::Path};

use anyhow::Result;
use malakt_core::{
    act, archive,
    artifact::{Kind, NEW_TITLE},
    bots::BotPatch,
    columns::{self, Column},
    commentlink,
    face::Owner,
    feel, intake, settings,
    timing::Basis,
    view, Error, Id, Store,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::picked;
use crate::screen::{scope_target, SavedSpace};

const CUSTOM_ICON_PX: u32 = 96;

#[derive(Deserialize)]
#[serde(tag = "act", rename_all = "snake_case")]
pub enum Act {
    Sweep,
    FeelShow {
        second: bool,
    },
    FeelPick {
        note: String,
    },
    FeelClose,
    AskUndo {
        redo: bool,
    },
    Undo {
        step: Option<i64>,
    },
    ClockStyle {
        owner: Owner,
        set: BTreeMap<String, String>,
    },
    ClockFile {
        owner: Owner,
        field: String,
        path: String,
    },
    Redo {
        step: Option<i64>,
    },
    Theme {
        value: String,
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
    HideAiPromo {
        on: bool,
    },
    Tutorial {
        step: crate::tutorial::Turn,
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
    RemoveNotice {
        id: Id,
    },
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
    ImportRules {
        workspace: Option<Id>,
        files: Vec<picked::Picked>,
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

fn asked(s: &mut Store, redo: bool) -> Result<Value> {
    Ok(match s.ask_undo(redo)? {
        Some(ask) => json!({"question":ask.question,"step":ask.step}),
        None => json!({}),
    })
}

fn moved(s: &mut Store, redo: bool, step: Option<i64>) -> Result<bool> {
    let Some(step) = step else {
        return Ok(false);
    };
    Ok(s.ask_undo(redo)?.is_some_and(|ask| ask.step != step))
}

fn removed(name: &str) -> malakt_core::Result<Value> {
    Ok(json!({"notice":say!("「{name}」を削除しました。", name),"undo":true}))
}

fn import(s: &mut Store, place: Option<&str>, path: &Path) -> Result<Value> {
    if archive::is_export(path) {
        let manifest = archive::import_from_path(s, path)?;
        return Ok(json!({
            "notice":say!("{n} 件のタスクを取り込みました。", n = manifest.counts.tasks)
        }));
    }
    let batch = intake::read_file(path, &intake::FileOptions::default())?;
    let name = batch.source.label();
    let report = act::from_outside(s, |s| act::import(s, place, name, &batch))?;
    Ok(json!({"notice":report.summary(batch.source)}))
}

impl Act {
    pub fn run(self, s: &mut Store) -> Result<Value> {
        let done = self.carried_out(s)?;
        crate::tutorial::watch(s)?;
        Ok(done)
    }

    fn carried_out(self, s: &mut Store) -> Result<Value> {
        match self {
            Act::AskUndo { redo } => return asked(s, redo),
            Act::Undo { step } => {
                if moved(s, false, step)? {
                    return asked(s, false);
                }
                let undone = s.undo()?;
                let notice = if undone {
                    say!("元に戻しました。")
                } else {
                    say!("元に戻せる操作がありません。")
                };
                return Ok(json!({"undone":undone,"notice":notice}));
            }
            Act::Redo { step } => {
                if moved(s, true, step)? {
                    return asked(s, true);
                }
                let redone = s.redo()?;
                let notice = if redone {
                    say!("やり直しました。")
                } else {
                    say!("やり直せる操作がありません。")
                };
                return Ok(json!({"redone":redone,"notice":notice}));
            }
            Act::Sweep => {
                let now = view::now();
                s.undo_mark()?;
                let seconds = malakt_core::now_ms() / 1000;
                malakt_core::pulse::Pulse::default().beat(s, &now, seconds)?;
                s.offer_feel(&feel::BACK, option_env!("MALAKT_COMMIT"))?;
                s.undo_skip()?;
                return Ok(json!({}));
            }
            Act::FeelShow { second } => {
                s.show_feel(second)?;
                return Ok(json!({}));
            }
            Act::FeelPick { note } => {
                s.pick_feel(&feel::BACK, &note, malakt_core::now_ms())?;
                return Ok(json!({}));
            }
            Act::FeelClose => {
                s.close_feel()?;
                return Ok(json!({}));
            }
            Act::Export { path } => {
                let manifest = archive::export_to_path(s, path)?;
                return Ok(json!({
                    "notice":say!("{n} 件のタスクを書き出しました。", n = manifest.counts.tasks)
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
            Act::Sweep
            | Act::FeelShow { .. }
            | Act::FeelPick { .. }
            | Act::FeelClose
            | Act::AskUndo { .. }
            | Act::Undo { .. }
            | Act::Redo { .. }
            | Act::Export { .. }
            | Act::Import { .. } => done(),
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
                    return Err(invalid(say!("表示の色を選んでください")));
                }
                s.set_setting("theme", Some(&value))?;
                done()
            }
            Act::StandardBasis { value } => {
                s.set_time_basis_standard(Basis::parse(&value).unwrap_or_default())?;
                Ok(json!({"readPr":""}))
            }
            Act::Column { id, hidden } => {
                let column = Column::of(&id)
                    .ok_or_else(|| Error::Invalid(say!("列がありません: {id}", id)))?;
                columns::hide(s, column, hidden)?;
                done()
            }
            Act::Tutorial { step } => {
                crate::tutorial::turn(s, step)?;
                done()
            }
            Act::HideAiPromo { on } => {
                s.set_setting(settings::AI_PROMO_HIDDEN, on.then_some("1"))?;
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
                    None => (malakt_words::tell(NEW_TITLE).into(), kind.starter()),
                };
                let made = s.create_artifact(task.as_deref(), &title, kind, &body)?;
                Ok(json!({"id":made.id}))
            }
            Act::SaveSpace(saved) => Ok(json!(saved.save(s)?)),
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
                notice(say!("{n} 枚の完了チケットを取り消しました。", n = count))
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
            Act::RemoveNotice { id } => {
                s.remove_notice(&id)?;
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
            Act::ImportRules { workspace, files } => {
                picked::import(s, workspace.as_deref(), &files)?;
                done()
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
