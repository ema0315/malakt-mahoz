mod appearance;
mod automation;
mod caldav;
pub(crate) mod chat;
mod console;
mod documents;
mod incoming;
mod settings;
use malakt_core::{
    alert,
    bots::BotPatch,
    estimate, history, lock, now_ms, pomodoro,
    prefs::{NewAssignee, NewDue, WATCH_MINUTES},
    timer,
    timing::{self, Basis, EndBasis, Period, StartBasis, WeekStart},
    view, when, DueRule, Error, Result, Role, Roles, Scope, Status, Store, TaskDefaults, TaskDraft,
    TaskFilter,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(crate) type Values = BTreeMap<String, String>;
pub(crate) use chat::agents::set as set_agent;
pub(crate) use settings::key as settings_key;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Alerts,
    Models {
        values: Values,
    },
    Acp {
        values: Values,
    },
    Incoming {
        command: String,
        #[serde(default)]
        values: Values,
    },
    Account {
        command: String,
        #[serde(default)]
        secret: String,
    },
    Job {
        command: String,
        #[serde(default)]
        values: Values,
    },
    Plugin {
        command: String,
        #[serde(default)]
        values: Values,
    },
    Mcp {
        command: String,
        port: Option<u16>,
        fixed: Option<bool>,
        epoch: Option<u64>,
    },
    #[cfg(target_os = "android")]
    Shell {
        line: String,
        #[serde(default)]
        input: String,
    },
    Program {
        command: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        path: String,
    },
    Ticket {
        secret: String,
        expected: Option<String>,
        body: Option<String>,
    },
    Console {
        line: String,
        #[serde(default)]
        input: String,
    },
    Caldav {
        command: String,
        #[serde(default)]
        values: Values,
    },
    Home {
        query: Option<String>,
        workspace: Option<String>,
        filter: Option<String>,
        order: Option<String>,
    },
    Edit {
        kind: Kind,
        id: Option<String>,
        workspace: Option<String>,
    },
    Save {
        kind: Kind,
        id: Option<String>,
        original: Values,
        values: Values,
    },
    Clock {
        command: Option<String>,
        task: Option<String>,
        length: Option<i64>,
    },
    Toggle {
        id: String,
        status: Status,
    },
    Export {
        path: String,
    },
    Import {
        path: String,
    },
    Attach {
        id: String,
        path: String,
        #[serde(default)]
        schedule: bool,
    },
    CopyFile {
        id: String,
        path: String,
        #[serde(default)]
        schedule: bool,
    },
    Detach {
        id: String,
        parent: String,
        schedule: bool,
    },
    Conversation {
        bot: String,
        workspace: Option<String>,
        routine: Option<String>,
        id: Option<String>,
    },
    DeleteChat {
        id: String,
        bot: String,
        updated: i64,
    },
    ReviewProposal {
        id: String,
        bot: String,
        expected: Value,
        approve: bool,
    },
    Ask {
        original: Value,
        values: Values,
    },
    Stop {
        id: String,
    },
    Answer {
        comment: String,
        bot: String,
        values: Values,
    },
    Preview {
        cache: Option<String>,
        id: Option<String>,
        values: Values,
    },
    Bundle {
        id: String,
        path: String,
        stamp: String,
    },
    AddAsset {
        id: String,
        path: String,
        stamp: String,
    },
    Restore {
        id: String,
        n: i64,
        stamp: String,
    },
    ReadNotices,
    Delete {
        kind: Kind,
        id: String,
        original: Values,
    },
    Arrange {
        id: String,
        values: Values,
        #[serde(default)]
        comment: bool,
    },
    Access {
        command: String,
        id: Option<String>,
        name: Option<String>,
        read_only: Option<bool>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Artifact,
    Task,
    Workspace,
    Bot,
    Person,
    Settings,
    Focus,
    Stats,
    Schedule,
    Routine,
    Rule,
    Catch,
}

fn invalid(message: &str) -> Error {
    Error::Invalid(message.into())
}

fn optional(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

impl Action {
    pub fn run(self, s: &mut Store) -> anyhow::Result<Value> {
        if matches!(self, Self::Home { .. } | Self::Edit { .. }) {
            s.ensure_self()?;
        }
        Ok(match self {
            Self::Caldav { command, values } => caldav::run(s, &command, values)?,
            Self::Mcp {
                command,
                port,
                fixed,
                epoch,
            } => crate::mcp::manage(s, &command, port, fixed, epoch)?,
            #[cfg(target_os = "android")]
            Self::Shell { line, input } => crate::shell::run(s, &line, &input)?,
            Self::Models { values } => chat::services::models(&values)?,
            Self::Acp { values } => chat::acp::check(s, &values)?,
            Self::Program {
                command,
                name,
                path,
            } => crate::programs::manage(s, &command, &name, &path)?,
            Self::Ticket {
                secret,
                expected,
                body,
            } => {
                use sha2::{Digest, Sha256};
                let secret = secret.trim();
                let inspect = |s: &Store| -> Result<Value> {
                    let (task, person) = s.pending_ticket_target(secret)?;
                    let scope = if let Some(id) = person {
                        let assignee = s
                            .people()?
                            .into_iter()
                            .find(|p| p.id == id && task.roles_of(&p.id).is_some())
                            .ok_or_else(|| Error::Invalid("担当者を確認してください".into()))?;
                        format!("担当者　{}", assignee.name)
                    } else {
                        "タスク全体".to_owned()
                    };
                    let stamp = format!(
                        "{:x}",
                        Sha256::digest(serde_json::to_vec(&(secret, &task, &scope))?)
                    );
                    Ok(json!({"title": task.title, "scope":scope,"stamp":stamp}))
                };
                match (expected, body) {
                    (None, None) => inspect(s)?,
                    (Some(stamp), Some(body)) => lock::write_while_unlocked(s, |s| {
                        if inspect(s)?["stamp"] != stamp {
                            return Err(Error::Invalid(
                                "対象のタスクが変更されました。もう一度確認してください".into(),
                            ));
                        }
                        let report = s.redeem_ticket(secret, body.trim())?;
                        Ok(json!({"id":report.id}))
                    })?,
                    _ => return Err(anyhow::anyhow!("タスクと報告内容を確認してください")),
                }
            }
            Self::Console { line, input } => console::run(s, &line, &input)?,
            Self::Plugin { command, values } => crate::plugins::manage(s, &command, values)?,
            Self::Job { command, values } => chat::job(s, &command, values)?,
            Self::Account { command, secret } => crate::account::handle(s, &command, secret)?,
            Self::Incoming { command, values } => incoming::run(s, &command, &values)?,
            Self::Alerts => {
                let now = now_ms() / 1000;
                let hidden = lock::locked_notices(s)? == lock::LockedNotices::Hidden;
                let mut upcoming = Vec::new();
                for task in s.tasks(Scope::All, &TaskFilter::default())? {
                    if task.status.is_open() {
                        for at in s.task_fire_times(&task.id, task.due.as_deref())? {
                            if at > now {
                                let title = if hidden {
                                    "タスクの期限"
                                } else {
                                    &task.title
                                };
                                upcoming.push(
                                    json!({"id":format!("{}-{at}",task.id),"title":title,"at":at}),
                                );
                            }
                        }
                    }
                }
                upcoming.sort_by_key(|item| item["at"].as_i64());
                json!({"alerts":upcoming})
            }
            Self::Home {
                query,
                workspace,
                filter,
                order,
            } => {
                let scope = match workspace.as_deref() {
                    None | Some("") => Scope::All,
                    Some("unfiled") => Scope::Unfiled,
                    Some(id) => Scope::Workspace(id),
                };
                let now = view::now();
                s.sweep_repeats(&now)?;
                s.sweep_schedules(&now)?;
                let mut tasks = s.tasks(
                    scope,
                    &TaskFilter {
                        query: query.filter(|q| !q.is_empty()),
                        include_descendants: true,
                        ..Default::default()
                    },
                )?;
                let today = view::today();
                let end = view::add_days(&today, 30);
                let total = tasks.len();
                let completed = tasks
                    .iter()
                    .filter(|t| t.status == Status::Completed)
                    .count();
                tasks.retain(|t| match filter.as_deref() {
                    Some("open") => t.status.is_open(),
                    Some("finished") => !t.status.is_open(),
                    Some("home") => {
                        t.status.is_open()
                            && t.due.as_ref().is_some_and(|d| {
                                d.split(' ').next().unwrap_or_default() <= end.as_str()
                            })
                    }
                    _ => true,
                });
                match order.as_deref() {
                    Some("due") => tasks
                        .sort_by(|a, b| (a.due.is_none(), &a.due).cmp(&(b.due.is_none(), &b.due))),
                    Some("priority") => tasks.sort_by_key(|t| (t.priority == 0, t.priority)),
                    Some("new") => tasks.sort_by_key(|t| std::cmp::Reverse(t.updated_at)),
                    _ => {}
                }
                let due_format = view::DueFormat::from_key(s.setting("due.format")?.as_deref());
                let mut rows: Vec<_> = tasks
                    .iter()
                    .map(|t| {
                        let mut row = super::task(t);
                        row["priority"] = json!(t.priority);
                        row["percent"] = json!(t.percent);
                        if let Some(due) = &t.due {
                            row["deadline"] = json!(view::format_due(
                                t.start.as_deref(),
                                due,
                                &today,
                                due_format
                            ));
                        }
                        row["labels"] = json!(t.categories);
                        row["overdue"] =
                            json!(t.status.is_open() && t.due.as_ref().is_some_and(|v| v < &today));
                        row
                    })
                    .collect();
                let plugin_error = crate::plugins::columns(s, &mut rows)
                    .err()
                    .map(|e| e.to_string());
                let bots: Vec<_> = s
                    .ai_bots()?
                    .iter()
                    .map(|bot| {
                        let mut row = super::bot(bot);
                        row["color"] = json!(bot.color);
                        row["motion"] = json!(bot.motion);
                        row["badge"] = json!(chat::badge(bot.icon.as_deref()));
                        if let Some(png) = chat::layers::badge(s, bot.icon.as_deref()) {
                            row["badgeImage"] = json!(png);
                        }
                        row
                    })
                    .collect();
                let spaces: Vec<_> = s
                    .workspaces()?
                    .iter()
                    .map(|w| json!({"id":w.id,"name":w.name,"icon":w.icon,"badge":chat::badge(w.icon.as_deref())}))
                    .collect();
                let people: Vec<_> = s.people()?.iter().map(|p| option(&p.id, &p.name)).collect();
                s.sweep_due_alerts(now_ms() / 1000)?;
                let notices: Vec<_> = s
                    .notices(50)?
                    .iter()
                    .map(|n| json!({"id":n.id,"text":n.headline(),"unread":n.is_unread()}))
                    .collect();
                let workspaces = s.workspaces()?;
                let entry = |id: &str, name: &str, ws: Option<&str>, enabled: bool, at: &str| {
                    let name_of = ws
                        .and_then(|key| workspaces.iter().find(|w| w.id == key))
                        .map_or("全体", |w| w.name.as_str());
                    let status = if enabled { "有効" } else { "停止中" };
                    json!({"id":id,"name":name,"detail":format!("{name_of}　{status}　{at}")})
                };
                let schedules = s
                    .all_schedules()?
                    .iter()
                    .map(|v| {
                        entry(
                            &v.id,
                            &v.title,
                            v.workspace_id.as_deref(),
                            v.enabled,
                            &v.next_at,
                        )
                    })
                    .collect::<Vec<_>>();
                let routines = s
                    .all_routines()?
                    .iter()
                    .map(|v| {
                        let mut row = entry(
                            &v.id,
                            &v.name,
                            v.workspace_id.as_deref(),
                            v.enabled,
                            if v.enabled { &v.next_at } else { "" },
                        );
                        row["bot"] = json!(v.bot_id);
                        row
                    })
                    .collect::<Vec<_>>();
                let rules = s
                    .all_ai_rules()?
                    .iter()
                    .map(|v| {
                        entry(
                            &v.id,
                            &v.name,
                            v.workspace_id.as_deref(),
                            v.enabled,
                            v.apply.label(),
                        )
                    })
                    .collect::<Vec<_>>();
                let main_bot = s.main_ai_bot()?;
                let mut panes = vec![
                    json!({"id":"home","name":"ホーム","page":"ホーム","hint":"期限が近いタスクとワークスペース","icon":"house"}),
                    json!({"id":"tasks","name":"すべてのタスク","tab":"tasks","hint":"全ワークスペースのタスク","icon":"checklist"}),
                    json!({"id":"unfiled","name":"未所属","tab":"tasks","workspace":"unfiled","hint":"ワークスペースに属さないタスク","icon":"tray"}),
                ];
                panes.extend(spaces.iter().map(|item|json!({"id":format!("workspace.{}",item["id"]),"workspace":item["id"],"name":item["name"],"tab":"tasks","icon":"folder","hint":"ワークスペース"})));
                panes.extend(bots.iter().map(|item|json!({"id":format!("bot.{}",item["id"]),"name":item["name"],"bot":item["id"],"tab":"bots","hint":"bot と会話","icon":"bubble.left"})));
                for (id, name, icon, hint) in [
                    (
                        "chats",
                        "会話の一覧",
                        "bubble.left.and.bubble.right",
                        "bot との会話履歴",
                    ),
                    ("console", "ターミナル", "terminal", "端末内のシェル"),
                    (
                        "timer",
                        "タイマー",
                        "alarm",
                        "カウントダウンとストップウォッチ",
                    ),
                    ("focus", "ポモドーロ", "timer", "作業時間と休憩"),
                    ("artifacts", "アーティファクト", "doc", "保存した成果物"),
                    ("notices", "通知", "bell", "最近の通知"),
                ] {
                    panes.push(json!({"id":id,"name":name,"page":name,"icon":icon,"hint":hint}));
                }
                json!({"panes":panes,"mainBotId":main_bot.id,"services":crate::ai_services(),"effort":s.setting("mobile.ai.effort")?.unwrap_or_default(),"pluginError":plugin_error,"artifact":documents::list(s)?,"chats":chat::list(s)?,"schedule":schedules,"routine":routines,"rule":rules,"tasks":rows,"bots":bots,"workspaces":spaces,"people":people,"notices":notices,
                    "jobs":chat::jobs(s)?,"catch":incoming::rules(s)?,"caught":incoming::list(s)?,"autoLock":lock::auto_after(s)?,"arrange":s.setting("ai.arrange")?.as_deref()==Some("1"),"track":s.setting("ai.track")?.as_deref()==Some("1"),"mainBot":main_bot.name,"total":total,"completed":completed,"appearance":appearance::home(s)?,"theme":s.setting("theme")?.unwrap_or_else(||"system".into()),
                    "density":s.setting("density")?.unwrap_or_else(||"standard".into())})
            }
            Self::Edit {
                kind,
                id,
                workspace,
            } => {
                let f = form(s, kind, id.as_deref(), workspace.as_deref(), true)?;
                let mut data = serde_json::to_value(&f)?;
                if let Some(id) = id
                    .as_deref()
                    .filter(|id| !id.is_empty() && matches!(kind, Kind::Task | Kind::Workspace))
                {
                    let target = if kind == Kind::Task {
                        "task"
                    } else {
                        "workspace"
                    };
                    match crate::plugins::details(s, target, id) {
                        Ok(rows) => data["plugins"] = rows,
                        Err(e) => data["pluginError"] = json!(e.to_string()),
                    }
                }
                if kind == Kind::Settings {
                    data["pages"] = settings::navigation(&f);
                    data["services"] = crate::ai_services();
                }
                data
            }
            Self::Delete { kind, id, original } => lock::write_while_unlocked(s, |s| {
                let current = form(s, kind, Some(&id), None, false)?;
                if current.values != original {
                    return Err(invalid("内容が変更されています。開き直してください"));
                }
                match kind {
                    Kind::Task => s.delete_task(&id)?,
                    Kind::Person => {
                        if s.people()?.iter().any(|p| p.id == id && p.is_self) {
                            return Err(invalid("自分は削除できません"));
                        }
                        s.delete_person(&id)?;
                    }
                    Kind::Workspace => s.delete_workspace(&id)?,
                    Kind::Artifact => s.delete_artifact(&id)?,
                    Kind::Bot => s.delete_ai_bot(&id)?,
                    Kind::Routine => s.delete_routine(&id)?,
                    Kind::Rule => s.delete_ai_rule(&id)?,
                    Kind::Schedule => s.delete_schedule(&id)?,
                    Kind::Catch => s.delete_catch_rule(&id)?,
                    _ => return Err(invalid("削除できない項目です")),
                }
                Ok(json!({"removed":id}))
            })?,
            Self::Save {
                kind,
                id,
                original,
                values,
            } => lock::write_while_unlocked(s, |s| {
                if kind == Kind::Stats {
                    return Err(invalid("統計は読み取り専用です"));
                }
                let current = form(s, kind, id.as_deref(), None, false)?;
                if (id.is_some() || matches!(kind, Kind::Settings | Kind::Focus))
                    && current.values != original
                {
                    return Err(invalid("別の場所で変更されました。開き直してください"));
                }
                if kind == Kind::Settings {
                    save_settings(s, values, &current.values)?;
                    return Ok(json!({"id":""}));
                }
                if current.values.keys().ne(values.keys()) {
                    return Err(invalid("項目が変わりました。開き直してください"));
                }
                let saved = save(s, kind, id.as_deref(), values)?;
                Ok(json!({"id":saved}))
            })?,
            Self::Clock {
                command,
                task,
                length,
            } => clock(s, command.as_deref(), task, length)?,
            Self::Toggle { id, status } => lock::write_while_unlocked(s, |s| {
                if s.task(&id)?.status != status {
                    return Err(invalid("状態が変わりました。開き直してください"));
                }
                let next = if status == Status::Completed {
                    Status::NeedsAction
                } else {
                    Status::Completed
                };
                s.set_task_status(&id, next)?;
                Ok(json!({}))
            })?,
            Self::Export { path } => {
                let file = std::fs::File::create_new(path)?;
                malakt_core::archive::export(s, file)?;
                json!({})
            }
            Self::Import { path } => {
                malakt_core::archive::import_from_path(s, path)?;
                json!({})
            }
            Self::Attach { id, path, schedule } => {
                let upload =
                    malakt_core::attachment::Upload::from_path(std::path::Path::new(&path))?;
                if schedule {
                    let file = s.add_schedule_upload(&id, &upload)?;
                    option(&file.id, &file.name)
                } else {
                    let file = s.add_upload(&id, None, &upload)?;
                    json!({
                        "id":file.id,"name":file.name,
                        "text":malakt_core::attachmentlink::snippet(&file.name, &file.id)
                    })
                }
            }
            Self::Detach {
                id,
                parent,
                schedule,
            } => {
                lock::write_while_unlocked(s, |s| {
                    if schedule && s.schedule_files(&parent)?.iter().any(|f| f.id == id) {
                        s.delete_schedule_file(&id)
                    } else if !schedule && s.attachments(&parent)?.iter().any(|f| f.id == id) {
                        s.delete_attachment(&id)
                    } else {
                        Err(Error::Invalid("添付を確認してください".into()))
                    }
                })?;
                json!({})
            }
            Self::CopyFile { id, path, schedule } => {
                use std::io::Write;
                let bytes = if schedule {
                    s.schedule_file_data(&id)?
                } else {
                    s.attachment_data(&id)?
                };
                std::fs::File::create_new(path)?.write_all(&bytes)?;
                json!({})
            }
            Self::Conversation {
                bot,
                id,
                workspace,
                routine,
            } => return chat::open(s, &bot, id, workspace.as_deref(), routine.as_deref()),
            Self::DeleteChat { id, bot, updated } => {
                chat::delete(s, &id, &bot, updated)?;
                json!({})
            }
            Self::ReviewProposal {
                id,
                bot,
                expected,
                approve,
            } => return chat::proposal::review(s, &id, &bot, &expected, approve),
            Self::Ask { original, values } => {
                return chat::ask(s, original, values, &ureq::Agent::new_with_defaults())
            }
            Self::Answer {
                comment,
                bot,
                values,
            } => return chat::answer(s, &comment, &bot, values, &ureq::Agent::new_with_defaults()),
            Self::Stop { id } => {
                chat::stop(&id);
                json!({})
            }
            Self::Preview { id, values, cache } => {
                return documents::preview(
                    s,
                    id.as_deref(),
                    &values,
                    cache.as_deref().map(std::path::Path::new),
                )
            }
            Self::Bundle { id, path, stamp } => return documents::bundle(s, &id, &path, &stamp),
            Self::AddAsset { id, path, stamp } => return documents::add(s, &id, &path, &stamp),
            Self::Restore { id, n, stamp } => lock::write_while_unlocked(s, |s| {
                documents::check(s, &id, &stamp)?;
                s.restore_artifact(&id, n)?;
                Ok(json!({}))
            })?,
            Self::Arrange {
                id,
                values,
                comment,
            } => return chat::arrange(s, &id, values, comment),
            Self::Access {
                command,
                id,
                name,
                read_only,
            } => lock::write_while_unlocked(s, |s| {
                let mut secret = None;
                match command.as_str() {
                    "list" => {}
                    "issue" => {
                        secret = Some(
                            s.issue_access_key(
                                name.as_deref().unwrap_or_default(),
                                read_only.unwrap_or(true),
                                false,
                            )?
                            .secret,
                        )
                    }
                    "revoke" => s.revoke_access_key(id.as_deref().unwrap_or_default())?,
                    "rotate" => {
                        secret = Some(
                            s.rotate_access_key(id.as_deref().unwrap_or_default())?
                                .secret,
                        )
                    }
                    "add_rule" => {
                        s.add_keyless_rule(read_only.unwrap_or(true))?;
                    }
                    "remove_rule" => s.remove_keyless_rule(id.as_deref().unwrap_or_default())?,
                    _ => return Err(invalid("操作を選んでください")),
                }
                let row = |key: malakt_core::access::AccessKey| json!({"id":key.id,"name":key.name,"masked":key.masked(),"read_only":key.read_only});
                Ok(
                    json!({"secret":secret,"keys":s.access_keys()?.into_iter().map(row).collect::<Vec<_>>(),"rules":s.keyless_rules()?.into_iter().map(row).collect::<Vec<_>>()}),
                )
            })?,
            Self::ReadNotices => {
                s.mark_all_notices_read()?;
                json!({})
            }
        })
    }
}

pub(crate) fn settings_fields(s: &Store) -> Result<(Values, Vec<Value>)> {
    let form = form(s, Kind::Settings, None, None, false)?;
    Ok((form.values, form.fields))
}

pub(crate) fn agents(s: &Store, scope: &str, id: &str) -> Result<(String, Vec<Value>)> {
    chat::agents::choices(s, scope, Some(id))
}

pub(crate) fn watch_minutes(s: &Store) -> Result<u32> {
    let chosen = s
        .setting("ai.watch.minutes")?
        .and_then(|minutes| minutes.parse().ok());
    Ok(chosen
        .filter(|minutes| WATCH_MINUTES.contains(minutes))
        .unwrap_or(1440))
}

pub(crate) fn bot_model(id: &str) -> String {
    format!("mobile.model.{id}")
}

pub(crate) fn bot_daily(id: &str) -> String {
    format!("mobile.daily.{id}")
}

pub(crate) fn conversation(
    s: &Store,
    bot: &str,
    id: Option<String>,
    workspace: Option<&str>,
    routine: Option<&str>,
) -> anyhow::Result<Value> {
    chat::open(s, bot, id, workspace, routine)
}

pub(crate) fn change_settings(s: &mut Store, key: &str, value: String) -> Result<()> {
    let form = form(s, Kind::Settings, None, None, false)?;
    let mut values = form.values.clone();
    let chosen = form
        .fields
        .iter()
        .filter(|_| key == "preset")
        .find(|field| field["id"] == "preset")
        .and_then(|field| {
            let mut choices = field["choices"].as_array()?.iter();
            choices.find(|choice| choice["id"] == value)
        });
    for (key, value) in chosen
        .and_then(|choice| choice["values"].as_object())
        .into_iter()
        .flatten()
    {
        values.insert(key.clone(), value.as_str().unwrap_or_default().to_owned());
    }
    values.insert(key.into(), value);
    save_settings(s, values, &form.values)
}

fn save_settings(s: &mut Store, mut values: Values, before: &Values) -> Result<()> {
    appearance::save_presets(s, &mut values, before)?;
    if before.keys().ne(values.keys()) {
        return Err(invalid("項目が変わりました。開き直してください"));
    }
    appearance::save(s, &values, before)?;
    settings::save(s, &values, before)?;
    settings::save_prefs(s, &values, before)
}

pub(crate) fn base(s: &Store) -> Result<Value> {
    let main = s.main_ai_bot()?;
    let on = |key: &str| -> Result<bool> { Ok(s.setting(key)?.as_deref() == Some("1")) };
    Ok(json!({
        "services":crate::ai_services(),"jobs":chat::jobs(s)?,"autoLock":lock::auto_after(s)?,
        "effort":s.setting("mobile.ai.effort")?.unwrap_or_default(),
        "arrange":on("ai.arrange")?,"track":on("ai.track")?,"mainBot":main.name,"mainBotId":main.id
    }))
}

fn option(id: &str, name: &str) -> Value {
    json!({"id":id,"name":name})
}

#[derive(Serialize)]
struct Form {
    title: String,
    kind: Kind,
    id: Option<String>,
    values: Values,
    fields: Vec<Value>,
    notes: Vec<String>,
    files: Vec<Value>,
}

impl Form {
    fn add(
        &mut self,
        key: &str,
        label: &str,
        value: impl ToString,
        input: &str,
        choices: Vec<Value>,
    ) {
        self.values.insert(key.into(), value.to_string());
        self.fields
            .push(json!({"id":key,"name":label,"input":input,"choices":choices}));
    }
    fn text(&mut self, key: &str, label: &str, value: &str) {
        self.add(key, label, value, "text", vec![]);
    }
    fn area(&mut self, key: &str, label: &str, value: &str) {
        self.add(key, label, value, "area", vec![]);
    }
    fn choice(&mut self, key: &str, label: &str, value: impl ToString, choices: Vec<Value>) {
        self.add(key, label, value, "choice", choices);
    }
    fn basis(&mut self, value: Option<Basis>, inherit: bool) {
        let mut options = Vec::new();
        if inherit {
            options.push(option("", "上位の設定を使う"));
        }
        for start in StartBasis::ALL {
            for end in EndBasis::ALL {
                let choice = Basis::new(start, end);
                options.push(option(&choice.code(), &choice.label()));
            }
        }
        self.choice(
            "basis",
            "所要時間の計測",
            value.map(|b| b.code()).unwrap_or_default(),
            options,
        );
    }

    fn flag(&mut self, key: &str, label: &str, value: bool) {
        self.add(key, label, value, "toggle", vec![]);
    }
}

fn form(
    s: &Store,
    kind: Kind,
    id: Option<&str>,
    workspace: Option<&str>,
    details: bool,
) -> Result<Form> {
    let title = match kind {
        Kind::Artifact => "アーティファクト",
        Kind::Task => "タスク",
        Kind::Workspace => "ワークスペース",
        Kind::Bot => "bot",
        Kind::Person => "担当者",
        Kind::Settings => "設定",
        Kind::Focus => "ポモドーロの設定",
        Kind::Stats => "統計",
        Kind::Schedule => "定時タスク",
        Kind::Routine => "bot ルーティン",
        Kind::Rule => "AI ルール",
        Kind::Catch => "外部通知のルール",
    };
    let suffix = if matches!(kind, Kind::Settings | Kind::Focus | Kind::Stats) {
        ""
    } else if id.is_some() {
        "を編集"
    } else {
        "を追加"
    };
    let mut f = Form {
        title: format!("{title}{suffix}"),
        kind,
        id: id.map(str::to_owned),
        values: Values::new(),
        fields: vec![],
        notes: vec![],
        files: vec![],
    };
    let spaces = |exclude: Option<&str>| -> Result<Vec<Value>> {
        let mut out = vec![option("", "未分類")];
        out.extend(
            s.workspaces()?
                .iter()
                .filter(|w| Some(w.id.as_str()) != exclude)
                .map(|w| option(&w.id, &w.name)),
        );
        Ok(out)
    };
    let priority = || {
        view::Priority::ALL
            .iter()
            .map(|p| option(&p.value().to_string(), p.label()))
            .collect::<Vec<_>>()
    };
    match kind {
        Kind::Artifact => documents::fields(s, id, &mut f, details)?,
        Kind::Task => {
            let t = id.map(|i| s.task(i)).transpose()?;
            let ws = match &t {
                Some(task) => task.workspace_id.clone(),
                None => match workspace {
                    Some(w) => optional(w),
                    None => s.task_prefs()?.workspace_id,
                },
            };
            let d = match &t {
                Some(task) => TaskDraft::from(task),
                None => s.quick_draft(ws.as_deref())?,
            };
            f.text("title", "タイトル", &d.title);
            f.choice(
                "workspace",
                "ワークスペース",
                ws.unwrap_or_default(),
                spaces(None)?,
            );
            f.choice(
                "status",
                "状態",
                d.status.as_str(),
                Status::ALL
                    .iter()
                    .map(|v| option(v.as_str(), v.label()))
                    .collect(),
            );
            let mut priorities = priority();
            if ![0, 1, 5, 9].contains(&d.priority) {
                priorities.push(option(
                    &d.priority.to_string(),
                    view::Priority::of(d.priority).label(),
                ));
            }
            f.choice("priority", "優先度", d.priority, priorities);
            f.add("percent", "進捗 (%)", d.percent, "number", vec![]);
            f.add("start", "開始", d.start.unwrap_or_default(), "date", vec![]);
            f.add("due", "期限", d.due.unwrap_or_default(), "date", vec![]);
            f.text(
                "estimate",
                "予想工数",
                &d.estimate.map(|v| v.label()).unwrap_or_default(),
            );
            f.area("description", "説明", &d.description);
            f.add(
                "people",
                "担当者",
                d.assignee_ids.join(","),
                "multi",
                s.people()?.iter().map(|p| option(&p.id, &p.name)).collect(),
            );
            if let Some(task) = t.as_ref() {
                f.add(
                    "links",
                    "副所属",
                    task.linked_workspace_ids.join(","),
                    "multi",
                    spaces(task.workspace_id.as_deref())?
                        .into_iter()
                        .skip(1)
                        .collect(),
                );
                let people = s.people()?;
                for person in &task.assignee_ids {
                    let name = people
                        .iter()
                        .find(|p| p.id == *person)
                        .map_or(person.as_str(), |p| p.name.as_str());
                    f.add(
                        &format!("roles_{person}"),
                        &format!("{name} の役割"),
                        task.roles_of(person).unwrap_or_default(),
                        "multi",
                        Role::ALL
                            .iter()
                            .map(|role| option(role.code(), role.label()))
                            .collect(),
                    );
                    f.flag(
                        &format!("done_{person}"),
                        &format!("{name} の分が完了"),
                        task.is_done_by(person),
                    );
                }
            }
            f.basis(d.time_basis, true);
            f.area("labels", "ラベル（各行に 1 つ）", &d.categories.join("\n"));
            f.area("urls", "URL（各行に 1 つ）", &d.urls.join("\n"));
            let mut parents = vec![option("", "なし")];
            if details {
                parents.extend(
                    s.all_tasks()?
                        .iter()
                        .filter(|v| Some(v.id.as_str()) != id)
                        .map(|v| option(&v.id, &v.title)),
                );
            }
            f.choice(
                "parent",
                "親タスク",
                d.parent_id.unwrap_or_default(),
                parents,
            );
            if let Some(id) = id {
                f.area("comment", "コメントを追加", "");
                let comments = s.comments(id)?;
                for comment in &comments {
                    let excerpt = comment.body.chars().take(28).collect::<String>();
                    if !comment.is_completion_report() {
                        f.flag(
                            &format!("pin_{}", comment.id),
                            &format!("ピン留め　{excerpt}"),
                            comment.pinned,
                        );
                    }
                    if comment.is_thread_root() {
                        f.flag(
                            &format!("resolved_{}", comment.id),
                            &format!("解決済み　{excerpt}"),
                            comment.resolved_at.is_some(),
                        );
                    }
                }
                let repeat = s.repeat(id)?;
                f.repeat_fields(repeat.as_ref().map(|v| &v.rule), true);
                if details {
                    f.notes.extend(comments.iter().map(|v| {
                        format!("{}コメント　{}", if v.pinned { "📌 " } else { "" }, v.body)
                    }));
                    f.files
                        .extend(s.attachments(id)?.iter().map(|v| option(&v.id, &v.name)));
                    f.notes.extend(s.changes(id)?.iter().rev().map(|v| {
                        format!(
                            "{}　{} → {}",
                            history::field_label(&v.field),
                            v.old_value,
                            v.new_value
                        )
                    }));
                }
            }
        }
        Kind::Workspace => {
            let item = id.map(|i| s.workspace(i)).transpose()?;
            f.text(
                "name",
                "名前",
                item.as_ref().map(|w| w.name.as_str()).unwrap_or(""),
            );
            f.choice(
                "parent",
                "親ワークスペース",
                item.as_ref()
                    .and_then(|w| w.parent_id.clone())
                    .unwrap_or_default(),
                spaces(id)?,
            );
            if let Some(w) = item {
                f.text(
                    "date",
                    "基準日（YYYY-MM-DD）",
                    w.date.as_deref().unwrap_or_default(),
                );
                f.basis(w.time_basis, true);
                let defaults = s.task_defaults(&w.id)?;
                let mut items = vec![option("", "共通設定を使う")];
                items.extend(priority());
                if let Some(value) = defaults.priority.filter(|p| ![0, 1, 5, 9].contains(p)) {
                    items.push(option(
                        &value.to_string(),
                        view::Priority::of(value).label(),
                    ));
                }
                f.choice(
                    "priority",
                    "既定の優先度",
                    defaults.priority.map(|p| p.to_string()).unwrap_or_default(),
                    items,
                );
                f.add(
                    "people",
                    "既定の担当者",
                    defaults.assignee_ids.join(","),
                    "multi",
                    s.people()?.iter().map(|p| option(&p.id, &p.name)).collect(),
                );
                let due = match defaults.due {
                    DueRule::None => String::new(),
                    DueRule::Fixed { date } => date,
                    DueRule::Relative { days } => days.to_string(),
                };
                f.text("due", "既定の期限（日数または YYYY-MM-DD）", &due);
                f.text("time", "期限の時刻（HH:mm）", &defaults.due_time);
                f.area("description", "説明の雛形", &defaults.description);
                f.area(
                    "labels",
                    "既定のラベル（各行に 1 つ）",
                    &defaults.categories.join("\n"),
                );
                f.add(
                    "links",
                    "既定の副所属",
                    defaults.link_workspace_ids.join(","),
                    "multi",
                    spaces(id)?.into_iter().skip(1).collect(),
                );
            }
        }
        Kind::Bot => {
            let item = id.map(|i| s.ai_bot(i)).transpose()?;
            f.text(
                "name",
                "名前",
                item.as_ref().map(|v| v.name.as_str()).unwrap_or(""),
            );
            f.area(
                "instructions",
                "指示",
                item.as_ref().map(|v| v.instructions.as_str()).unwrap_or(""),
            );
            chat::agents::field(s, &mut f, "bot", id)?;
            if let Some(bot) = item {
                f.add(
                    "icon",
                    "アイコン",
                    bot.icon.as_deref().unwrap_or_default(),
                    "icon",
                    vec![],
                );
                f.choice(
                    "motion",
                    "処理中の動き",
                    bot.motion.as_str(),
                    malakt_core::bots::Motion::ALL
                        .into_iter()
                        .map(|m| option(m.as_str(), m.label()))
                        .collect(),
                );
                f.add(
                    "background",
                    "会話の背景",
                    bot.background.as_deref().unwrap_or_default(),
                    "style",
                    vec![
                        option("","標準"),
                        option("fade:#ddecff,#e7faf8","青い空"),
                        option("fade:#fbe4ee,#ffdeba","夕暮れ"),
                        option("fade:#182134,#31234a","夜"),
                        option("image:forest tint:#182134,alpha=0.4 sparkle:#fff5a9,shape=star,count=18","星の森"),
                        option("image:dusk float:#ffdfb8,shape=rays,count=12","夕暮れの光"),
                        option("fade:#182134,#31234a sparkle","星空"),
                        option("fade:#20718a,#2c4477 float","泡"),
                        option("fade:#8e4ec6,#3e63dd spin","回転"),
                        option("fade:#475c87,#a4bce2 fall","雪"),
                        option("tint:#303653,alpha=1","単色"),
                    ],
                );
                f.add(
                    "bubbles",
                    "吹き出し",
                    bot.bubbles.as_deref().unwrap_or_default(),
                    "style",
                    vec![
                        option("", "標準"),
                        option("bot:#e2ecff,#152143 me:#235bb0,#ffffff", "青い空"),
                        option("bot:#fce5eb,#422433 me:#9a345b,#ffffff", "夕暮れ"),
                        option("bot:#303653,#ffffff me:#6a4ab9,#ffffff", "夜"),
                    ],
                );
                f.area(
                    "memory",
                    "記憶（「bot・記憶・会話の装飾」を選ぶと同期）",
                    &bot.memory,
                );
                f.text(
                    "botModel",
                    "この bot のモデル（登録したサービス内）",
                    &s.setting(&format!("mobile.model.{}", bot.id))?
                        .unwrap_or_default(),
                );
                f.add(
                    "checkIn",
                    "毎日の声かけ",
                    bot.check_in.as_deref().unwrap_or_default(),
                    "time",
                    vec![],
                );
                f.flag(
                    "daily",
                    "声かけ時に明日までの未完了タスクの件名・期限と指示を AI に送る",
                    s.setting(&format!("mobile.daily.{}", bot.id))?.as_deref() == Some("1"),
                );
                let mut colors = vec![option("", "標準")];
                colors.extend(
                    malakt_core::WORKSPACE_COLORS
                        .into_iter()
                        .zip(["赤", "オレンジ", "黄", "緑", "青緑", "青", "紫", "ピンク"])
                        .map(|(id, label)| option(id, label)),
                );
                f.choice(
                    "color",
                    "アイコンの色",
                    bot.color.as_deref().unwrap_or_default(),
                    colors,
                );
            }
        }
        Kind::Person => {
            let person = if let Some(id) = id {
                Some(
                    s.people()?
                        .into_iter()
                        .find(|v| v.id == id)
                        .ok_or_else(|| invalid("担当者が見つかりません"))?,
                )
            } else {
                None
            };
            f.text(
                "name",
                "名前",
                person.as_ref().map(|v| v.name.as_str()).unwrap_or(""),
            );
            f.area(
                "note",
                "メモ",
                person.as_ref().map(|v| v.note.as_str()).unwrap_or(""),
            );
        }
        Kind::Settings => {
            let p = s.task_prefs()?;
            appearance::field(s, &mut f)?;
            settings::fields(s, &mut f)?;
            f.choice(
                "theme",
                "明るさ",
                s.setting("theme")?.unwrap_or_else(|| "system".into()),
                vec![
                    option("system", "システムに合わせる"),
                    option("light", "ライト"),
                    option("dark", "ダーク"),
                ],
            );
            f.choice(
                "density",
                "一覧の密度",
                s.setting("density")?.unwrap_or_else(|| "standard".into()),
                vec![
                    option("roomy", "ゆったり"),
                    option("standard", "標準"),
                    option("compact", "詰める"),
                ],
            );
            f.choice(
                "status",
                "新しいタスクの状態",
                p.status.as_str(),
                malakt_core::prefs::NEW_STATUSES
                    .iter()
                    .map(|v| option(v.as_str(), v.label()))
                    .collect(),
            );
            f.choice("priority", "既定の優先度", p.priority, priority());
            f.choice(
                "due",
                "既定の期限",
                p.due.key(),
                NewDue::ALL
                    .iter()
                    .map(|v| option(v.key(), v.label()))
                    .collect(),
            );
            f.choice(
                "person",
                "既定の担当者",
                p.assignee.key(),
                NewAssignee::ALL
                    .iter()
                    .map(|v| option(v.key(), v.label()))
                    .collect(),
            );
            f.choice(
                "workspace",
                "既定のワークスペース",
                p.workspace_id.unwrap_or_default(),
                spaces(None)?,
            );
            f.flag(
                "all_done",
                "全員が完了したらタスクを完了",
                p.all_done_completes,
            );
            f.flag(
                "first",
                "新しいワークスペースを先頭に追加",
                s.workspace_prefs()?.new_first,
            );
            let alerts = s.due_alert_standard()?;
            for (id, label, values, options, format) in [
                (
                    "timed",
                    "時刻つきの期限通知",
                    alerts.timed,
                    alert::TIMED_CHOICES.to_vec(),
                    alert::timed_label as fn(u32) -> String,
                ),
                (
                    "days",
                    "日付のみの期限通知",
                    alerts.date,
                    alert::DATE_CHOICES.to_vec(),
                    alert::date_label as fn(u32) -> String,
                ),
            ] {
                let mut all = options;
                all.extend(&values);
                all.sort_unstable();
                all.dedup();
                f.add(
                    id,
                    label,
                    values
                        .iter()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(","),
                    "multi",
                    all.iter()
                        .map(|v| option(&v.to_string(), &format(*v)))
                        .collect(),
                );
            }
            f.choice(
                "hour",
                "日付のみの通知時刻",
                alerts.hour,
                (0..24)
                    .map(|v| option(&v.to_string(), &alert::hour_label(v)))
                    .collect(),
            );
            f.basis(Some(s.time_basis_standard()?), false);
            let stats = s.stats_prefs()?;
            f.choice(
                "period",
                "統計の集計期間",
                stats.period.key(),
                Period::ALL
                    .iter()
                    .map(|p| option(p.key(), p.label()))
                    .collect(),
            );
            f.choice(
                "week",
                "週の始まり",
                stats.week.key(),
                WeekStart::ALL
                    .iter()
                    .map(|p| option(p.key(), p.label()))
                    .collect(),
            );
        }
        Kind::Catch => incoming::fields(s, id, &mut f)?,
        Kind::Schedule | Kind::Routine | Kind::Rule => {
            f.automation(s, id, workspace, spaces(None)?)?;
            if kind == Kind::Routine {
                chat::agents::field(s, &mut f, "routine", id)?;
            }
            if kind == Kind::Schedule && details {
                if let Some(id) = id {
                    f.files
                        .extend(s.schedule_files(id)?.iter().map(|v| option(&v.id, &v.name)));
                }
            }
        }
        Kind::Stats => {
            let scope = match workspace {
                None => Scope::All,
                Some("") => Scope::Unfiled,
                Some(ws) => Scope::Workspace(ws),
            };
            let tasks = s.tasks(
                scope,
                &TaskFilter {
                    include_descendants: true,
                    ..Default::default()
                },
            )?;
            let people = s.people()?;
            let me = people.iter().find(|p| p.is_self).map(|p| p.id.as_str());
            let spaces = s.workspaces()?;
            let standard = s.time_basis_standard()?;
            let items = tasks
                .iter()
                .map(|task| timing::Item {
                    task,
                    basis: timing::basis_of(task, &spaces, standard),
                })
                .collect::<Vec<_>>();
            let prefs = s.stats_prefs()?;
            let now = now_ms();
            let stats = timing::stats(&items, me, now, prefs.period.since(now));
            let charts = timing::charts_with(&items, me, now, prefs.period, prefs.week);
            let name = match scope {
                Scope::All => "すべて",
                Scope::Unfiled => "未分類",
                Scope::Workspace(ws) => spaces
                    .iter()
                    .find(|w| w.id == ws)
                    .map_or("", |w| w.name.as_str()),
            };
            let minutes = |ms: Option<i64>| {
                ms.map_or_else(|| "—".to_string(), |v| format!("{} 分", v / 60000))
            };
            f.notes.push(format!("{}　{}\n完了 {} 件　未完了 {} 件\n所要時間 {}　平均 {}　中央値 {}\n見積もり以内 {} 件　未完了で超過 {} 件",name,prefs.period.label(),stats.done,stats.open,minutes(Some(stats.total_ms)),minutes(stats.mean_ms),minutes(stats.median_ms),stats.within,stats.open_over));
            for (label, bars) in [
                ("完了の推移", charts.trend),
                ("所要時間", charts.spread),
                ("見積もりとの比率", charts.ratio),
            ] {
                let mut lines = vec![label.to_string()];
                let max = bars
                    .iter()
                    .map(|bar| bar.total())
                    .max()
                    .unwrap_or_default()
                    .max(1);
                for bar in bars {
                    lines.push(format!(
                        "{}　{} 件　{}",
                        bar.label,
                        bar.total(),
                        "▰".repeat((bar.total() * 9).div_ceil(max))
                    ));
                }
                f.notes.push(lines.join("\n"));
            }
        }
        Kind::Focus => {
            let p = s.pomodoro_settings()?;
            f.add("work", "作業（分）", p.work, "number", vec![]);
            f.add("short", "休憩（分）", p.short_break, "number", vec![]);
            f.add("long", "長い休憩（分）", p.long_break, "number", vec![]);
            f.add("rounds", "長い休憩までの回数", p.rounds, "number", vec![]);
            f.flag("auto", "作業後に休憩を開始", p.auto_break);
        }
    }
    Ok(f)
}

fn save(s: &mut Store, kind: Kind, id: Option<&str>, v: Values) -> Result<String> {
    let number = |key: &str| {
        v[key]
            .parse::<u8>()
            .map_err(|_| invalid("数値を確認してください"))
    };
    let status = || Status::parse(&v["status"]).ok_or_else(|| invalid("状態を確認してください"));
    let flag = |key: &str| {
        v[key]
            .parse::<bool>()
            .map_err(|_| invalid("選択してください"))
    };
    let ids = |key: &str| {
        v[key]
            .split(',')
            .filter(|x| !x.is_empty())
            .map(String::from)
            .collect::<Vec<_>>()
    };
    let basis = || {
        optional(&v["basis"])
            .map(|b| Basis::parse(&b).ok_or_else(|| invalid("計測方法を選んでください")))
            .transpose()
    };
    match kind {
        Kind::Catch => return incoming::save(s, id, &v),
        Kind::Schedule | Kind::Routine | Kind::Rule => return automation::save(s, kind, id, &v),
        Kind::Stats => return Err(invalid("統計は読み取り専用です")),
        Kind::Artifact => return documents::save(s, id, &v),
        Kind::Task => {
            let workspace = optional(&v["workspace"]);

            let old = id.map(|i| s.task(i)).transpose()?;
            let mut draft = old.as_ref().map(TaskDraft::from).unwrap_or_default();
            draft.title = v["title"].clone();
            draft.description = v["description"].clone();
            draft.priority = number("priority")?;
            draft.percent = number("percent")?;
            draft.status = status()?;
            draft.parent_id = optional(&v["parent"]);
            draft.assignee_ids = ids("people");
            draft.time_basis = basis()?;
            draft.urls = v["urls"].lines().map(String::from).collect();
            draft.categories = v["labels"].lines().map(String::from).collect();
            let date = |key: &str| optional(&v[key]).map(|d| when::resolve(&d, &view::now(), None));
            draft.due = date("due");
            draft.start = date("start");
            draft.estimate = optional(&v["estimate"])
                .map(|text| {
                    estimate::parse(&text).ok_or_else(|| invalid("予想工数を確認してください"))
                })
                .transpose()?;
            if let Some(id) = id {
                let next = ids("links");
                if workspace.is_none() && !next.is_empty() {
                    return Err(invalid("未分類にするには副所属をすべて外してください"));
                }
                s.set_primary_workspace(id, workspace.as_deref())?;
                let before = s.task(id)?.linked_workspace_ids;
                for link in &before {
                    if !next.contains(link) {
                        s.unlink_task(id, link)?;
                    }
                }
                for link in next {
                    if !before.contains(&link) && workspace.as_ref() != Some(&link) {
                        s.link_task(id, &link)?;
                    }
                }
                s.update_task(id, &draft)?;
                if let Some(before) = old {
                    for person in &draft.assignee_ids {
                        if let Some(roles) = before.roles_of(person) {
                            let role_key = format!("roles_{person}");
                            if v[&role_key].is_empty() {
                                return Err(invalid("担当者の役割を選んでください"));
                            }
                            let next = Roles::parse(&v[&role_key]);
                            if roles != next {
                                s.set_assignee_roles(id, person, next)?;
                            }
                            let done = flag(&format!("done_{person}"))?;
                            if done != before.is_done_by(person) {
                                s.set_assignee_done(id, person, done)?;
                            }
                        }
                    }
                }
                for comment in s.comments(id)? {
                    if !comment.is_completion_report() {
                        s.set_comment_pinned(&comment.id, flag(&format!("pin_{}", comment.id))?)?;
                    }
                    if comment.is_thread_root() {
                        s.set_comment_resolved(
                            &comment.id,
                            flag(&format!("resolved_{}", comment.id))?,
                        )?;
                    }
                }
                let rule = (!v["repeat"].is_empty())
                    .then(|| automation::rule(&v))
                    .transpose()?;
                let now = view::now();
                s.set_repeat(id, rule.as_ref(), &now)?;
                if !v["comment"].trim().is_empty() {
                    s.add_comment(id, None, &v["comment"])?;
                }
            } else {
                let task = s.create_task_shown(workspace.as_deref(), &draft)?;
                s.remember_quick(workspace.as_deref(), &draft)?;
                return Ok(task.id);
            }
        }
        Kind::Bot => {
            if let Some(id) = id {
                let background = chat::layers::resolve(s, &v["background"])?;
                let icon = chat::layers::save_badge(s, &v["icon"])?;
                s.update_ai_bot(
                    id,
                    &BotPatch {
                        name: Some(v["name"].clone()),
                        instructions: Some(v["instructions"].clone()),
                        icon: Some(icon),
                        motion: Some(
                            malakt_core::bots::Motion::parse(&v["motion"])
                                .ok_or_else(|| invalid("動きを選んでください"))?,
                        ),
                        background: Some(background),
                        bubbles: Some(optional(&v["bubbles"])),
                        memory: Some(v["memory"].clone()),
                        color: Some(optional(&v["color"])),
                        check_in: Some(optional(&v["checkIn"])),
                    },
                )?;
                s.set_setting(
                    &format!("mobile.model.{id}"),
                    optional(&v["botModel"]).as_deref(),
                )?;
                let daily = v["daily"] == "true" && !v["checkIn"].trim().is_empty();
                s.set_setting(&format!("mobile.daily.{id}"), daily.then_some("1"))?;
                chat::agents::save(s, "bot", id, &v)?;
            } else {
                let id = s.create_ai_bot(&v["name"], &v["instructions"])?.id;
                chat::agents::save(s, "bot", &id, &v)?;
                return Ok(id);
            }
        }
        Kind::Workspace => {
            let parent = optional(&v["parent"]);
            if let Some(id) = id {
                let current = s.workspace(id)?;
                if current.name != v["name"] {
                    s.rename_workspace(id, &v["name"])?;
                }
                if current.parent_id != parent {
                    s.move_workspace(id, parent.as_deref())?;
                }
                let date = optional(&v["date"]);
                if date != current.date {
                    s.set_workspace_date(id, date.as_deref())?;
                }
                let measure = basis()?;
                if measure != current.time_basis {
                    s.set_workspace_time_basis(id, measure)?;
                }
                let due = match v["due"].trim() {
                    "" => DueRule::None,
                    value => match value.parse::<i32>() {
                        Ok(days) => DueRule::Relative { days },
                        Err(_) => DueRule::Fixed { date: value.into() },
                    },
                };
                let next = TaskDefaults {
                    workspace_id: id.into(),
                    assignee_ids: ids("people"),
                    due,
                    due_time: v["time"].clone(),
                    priority: if v["priority"].is_empty() {
                        None
                    } else {
                        Some(number("priority")?)
                    },
                    categories: v["labels"].lines().map(String::from).collect(),
                    description: v["description"].clone(),
                    link_workspace_ids: ids("links"),
                };
                if s.task_defaults(id)? != next {
                    s.set_task_defaults(&next)?;
                }
            } else {
                return Ok(s.create_workspace(parent.as_deref(), &v["name"])?.id);
            }
        }
        Kind::Person => {
            let key = match id {
                Some(id) => id.into(),
                None => s.create_person(&v["name"], false)?.id,
            };
            s.update_person(&key, &v["name"], &v["note"])?;
            return Ok(key);
        }
        Kind::Settings => return Err(invalid("設定を開き直してください")),
        Kind::Focus => {
            s.set_pomodoro_settings(&pomodoro::Settings {
                work: number("work")?.into(),
                short_break: number("short")?.into(),
                long_break: number("long")?.into(),
                rounds: number("rounds")?.into(),
                auto_break: flag("auto")?,
                ..s.pomodoro_settings()?
            })?;
        }
    }
    Ok(id.unwrap_or_default().into())
}

fn clock(
    s: &mut Store,
    command: Option<&str>,
    task: Option<String>,
    length: Option<i64>,
) -> Result<Value> {
    use malakt_core::face::{self, Face, Owner};
    let at = now_ms();
    if matches!(command, Some("face" | "focusFace")) {
        let owner = if command == Some("face") {
            Owner::Timer
        } else {
            Owner::Pomodoro
        };
        let face = task
            .as_deref()
            .and_then(Face::parse)
            .ok_or_else(|| invalid("表示テーマを選んでください"))?;
        lock::write_while_unlocked(s, |s| s.set_face(owner, face))?;
    }
    let pomo = match command {
        Some("work") => s.pomodoro(pomodoro::Op::Start { task: None }, at)?,
        Some("select") => s.pomodoro(
            pomodoro::Op::SetTask(task.clone().filter(|v| !v.is_empty())),
            at,
        )?,
        Some("pause") => s.pomodoro(pomodoro::Op::Pause, at)?,
        Some("stop") => s.pomodoro(pomodoro::Op::Stop, at)?,
        Some("skip") => s.pomodoro(pomodoro::Op::Skip, at)?,
        _ => s.pomodoro_now(at)?,
    };
    let timer = match command {
        Some("start") => s.timer(timer::Op::Start, at)?,
        Some("hold") => s.timer(timer::Op::Pause, at)?,
        Some("reset") => s.timer(timer::Op::Reset, at)?,
        Some("add") => s.timer(timer::Op::Add(60), at)?,
        Some("duration") => s.timer(
            timer::Op::SetLength(
                task.as_deref()
                    .and_then(timer::parse_length)
                    .ok_or_else(|| invalid("時間を入力してください"))?,
            ),
            at,
        )?,
        Some("length") => s.timer(
            timer::Op::SetLength(length.ok_or_else(|| invalid("時間を選んでください"))?),
            at,
        )?,
        Some("stopwatch") => s.timer(timer::Op::SetMode(timer::Mode::Stopwatch), at)?,
        Some("countdown") => s.timer(timer::Op::SetMode(timer::Mode::Countdown), at)?,
        _ => s.timer_now(at)?,
    };
    let faces = |owner: Owner| {
        owner
            .faces()
            .iter()
            .map(|face| option(face.as_str(), face.label()))
            .collect::<Vec<_>>()
    };
    let countdown = timer.mode == timer::Mode::Countdown;
    let status = match timer.run() {
        timer::Run::Paused => "一時停止中".into(),
        timer::Run::Done => "終わりました".into(),
        _ if countdown => timer::length_label(timer.length),
        _ => timer.mode.label().to_owned(),
    };
    let seconds = (timer.shown_ms(at) + if countdown { 999 } else { 0 }) / 1000;
    let focus_seconds = (pomo.remaining_ms(at) + 999) / 1000;
    let glyphs = |seconds| {
        let (h, m, s) = face::split(seconds);
        let mut units = vec![];
        if h > 0 {
            units.push(format!("{}時", face::kanji(h)));
        }
        units.push(format!("{}分", face::kanji(m)));
        units.push(format!("{}秒", face::kanji(s)));
        units
    };
    let rounds = s.pomodoro_settings()?.rounds;
    Ok(
        json!({"faces":faces(Owner::Timer),"focusFaces":faces(Owner::Pomodoro),
        "face":s.face(Owner::Timer)?.as_str(),"focusFace":s.face(Owner::Pomodoro)?.as_str(),
        "seconds":seconds,"progress":timer.progress(at),"focusProgress":pomo.progress(at),"focusSeconds":focus_seconds,
        "kanji":glyphs(seconds),"focusKanji":glyphs(focus_seconds),"status":status,"run":timer.run().as_str(),
        "length":timer.length,"rounds":rounds,"done":pomo.done,"focusRun":pomo.run().as_str(),
        "phase":pomo.phase.label(),"task":pomo.task_id,"focus":pomodoro::clock_label(pomo.remaining_ms(at)),
        "active":pomo.running(),"timer":timer.label(at),"running":timer.running(),"mode":timer.mode.as_str()}),
    )
}
