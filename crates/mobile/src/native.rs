mod access;
mod appearance;
mod automation;
mod caldav;
pub(crate) mod chat;
pub(crate) mod console;
mod documents;
mod earlier;
pub(crate) mod incoming;
pub(crate) mod page_net;
pub(crate) mod pages;
pub(crate) mod runs;
mod settings;
use malakt_ai::watched::Watch;
use malakt_core::{
    act::{self, Act, Quick, When},
    alert, estimate, lock,
    notice::HIDDEN_NOTICE,
    now_ms, pomodoro,
    prefs::{NewAssignee, NewDue},
    timer,
    timing::{Basis, EndBasis, Period, StartBasis, WeekStart},
    view, when, Error, Id, Result, Role, Roles, Scope, Status, Store, TaskDraft, TaskFilter,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::Cell;
use std::collections::BTreeMap;

pub(crate) type Values = BTreeMap<String, String>;
pub use caldav::Ties;
pub(crate) use caldav::{tie_this_thread, ties};
pub(crate) use chat::work::chosen as chosen_shell;
pub(crate) use chat::work::shown as files_shown;
pub(crate) use chat::{thread_root, threads, tracked_label};
pub(crate) use settings::{key as settings_key, mono_fonts, STOCK_MONO};

const CHIME_MS: i64 = 5000;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Alerts,
    News {
        #[serde(default)]
        quiet: bool,
        #[serde(default)]
        after: Option<i64>,
        #[serde(default)]
        told: Option<Vec<Id>>,
        #[serde(default)]
        open: Vec<String>,
    },
    Models {
        values: Values,
    },
    LocalServers {
        values: Values,
    },
    Acp {
        values: Values,
    },
    ModelParam {
        provider: String,
        model: String,
        id: String,
        value: String,
    },
    Usage {
        chat: String,
        how: chat::usage::How,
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
    Pc {
        #[serde(flatten)]
        command: crate::pc::Command,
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
        task: Option<String>,
    },
    Console {
        line: String,
        #[serde(default)]
        values: Values,
    },
    Gh {
        command: String,
        #[serde(default)]
        values: Values,
    },
    Caldav {
        command: String,
        #[serde(default)]
        values: Values,
    },
    Home,
    Agenda {
        #[serde(flatten)]
        outside: malakt_core::agenda::Outside,
    },
    AgendaPlaces,
    Earlier {
        drafts: Vec<earlier::Draft>,
    },
    Resume {
        draft: earlier::Draft,
    },
    Edit {
        kind: Kind,
        id: Option<String>,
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
    ClockSound {
        owner: malakt_core::face::Owner,
        field: String,
        path: String,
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
    ChatFile {
        id: String,
        bot: String,
        at: Option<usize>,
        n: usize,
        #[serde(default)]
        shelf: String,
        path: String,
    },
    ChatAttach {
        path: String,
    },
    Detach {
        id: String,
        parent: String,
        schedule: bool,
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
        #[serde(default)]
        values: Values,
    },
    Ask {
        original: Value,
        values: Values,
    },
    Stop {
        id: String,
    },
    Steer {
        id: String,
        bot: String,
        text: String,
        #[serde(default)]
        mark: String,
        #[serde(default)]
        files: Value,
        #[serde(default)]
        routes: bool,
    },
    Route {
        id: String,
        mark: String,
        values: Values,
    },
    Waiting {
        id: String,
        mark: String,
        act: String,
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
    PageOpen {
        id: String,
        n: Option<documents::Version>,
    },
    PageBody {
        host: String,
        at: String,
        path: String,
    },
    PageSay {
        host: String,
        at: String,
        text: String,
        #[serde(default)]
        draft: Value,
    },
    PageLink {
        url: String,
    },
    PageMenu {
        url: String,
    },
    PageNet(page_net::Net),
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
        n: documents::Version,
        stamp: String,
    },
    Arrange {
        id: String,
        values: Values,
        #[serde(default)]
        comment: bool,
    },
    RunFailed {
        kind: String,
        tasks: Vec<String>,
        why: String,
    },
    Handed {
        id: String,
        command: String,
    },
    RunSeen {
        id: String,
    },
    RunAgain {
        id: String,
    },
    React {
        id: String,
        bot: String,
        at: usize,
        emoji: String,
    },
    Access {
        command: String,
        #[serde(default)]
        id: String,
        #[serde(default)]
        values: Values,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Artifact,
    Task,
    Focus,
}

pub(crate) const HIDDEN_ALERT: &str = "タスクの期限";

pub(crate) fn hides_titles(s: &Store) -> Result<bool> {
    Ok(lock::locked_notices(s)? == lock::LockedNotices::Hidden)
}

thread_local! {
    static DESKTOP: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn as_desktop<T>(run: impl FnOnce() -> T) -> T {
    let was = DESKTOP.replace(true);
    let made = run();
    DESKTOP.set(was);
    made
}

pub(crate) fn on_desktop() -> bool {
    DESKTOP.get()
}

fn invalid(message: &str) -> Error {
    Error::Invalid(message.into())
}

fn optional(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

const NEWS_STARTED: &str = "mobile.news";

fn news(
    s: &mut Store,
    quiet: bool,
    after: Option<i64>,
    told: Option<Vec<Id>>,
    open: &[String],
) -> Result<Value> {
    let mut last = after.unwrap_or_else(now_ms);
    let mut told = told.or_else(|| after.is_none().then(Vec::new));
    let (found, quiet) = if on_desktop() {
        let found = match &told {
            Some(ids) => s.unread_notices_since(last, ids)?,
            None => s.unread_notices_since(last + 1, &[])?,
        };
        (found, quiet || after.is_none())
    } else {
        let first = s.setting(NEWS_STARTED)?.is_none();
        if first {
            s.set_setting(NEWS_STARTED, Some("1"))?;
        }
        (s.take_notices()?, quiet || first)
    };
    for notice in &found {
        let ids = told.get_or_insert_default();
        if notice.created_at > last {
            last = notice.created_at;
            ids.clear();
        }
        ids.push(notice.id.clone());
    }
    let hidden = !on_desktop() && hides_titles(s)?;
    let rows: Vec<Value> = found
        .iter()
        .filter(|n| !quiet && !n.kind.rings_by_itself() && !n.is_read_in(open))
        .map(|n| match hidden {
            true => json!({"id":n.id,"title":HIDDEN_NOTICE,"body":""}),
            false => json!({"id":n.id,"title":n.headline(),"body":n.excerpt}),
        })
        .collect();
    Ok(json!({"news":rows,"last":last,"told":told}))
}

impl Action {
    pub fn run(self, s: &mut Store) -> anyhow::Result<Value> {
        let done = self.act(s);
        chat::usage::record(s);
        done
    }

    fn act(self, s: &mut Store) -> anyhow::Result<Value> {
        Ok(match self {
            Self::Pc { command } => return command.run(s),
            Self::Caldav { command, values } => caldav::run(s, &command, values)?,
            Self::Mcp {
                command,
                port,
                fixed,
                epoch,
            } => crate::mcp::manage(s, &command, port, fixed, epoch)?,
            #[cfg(target_os = "android")]
            Self::Shell { line, task } => crate::shell::run(s, &line, task.as_deref())?,
            Self::Models { values } => chat::services::models(&values)?,
            Self::LocalServers { values } => chat::services::servers(s, &values)?,
            Self::Acp { values } => chat::agent::models(s, &values)?,
            Self::ModelParam {
                provider,
                model,
                id,
                value,
            } => {
                chat::agent::choose(s, &provider, &model, &id, &value)?;
                json!({})
            }
            Self::Usage { chat, how, values } => chat::usage::drawn(s, &chat, how, &values)?,
            Self::Console { line, values } => console::run(s, &line, &values)?,
            Self::Gh { command, values } => crate::gh::handle(s, &command, &values)?,
            Self::Plugin { command, values } => crate::plugins::manage(s, &command, values)?,
            Self::Job { command, values } => chat::job(s, &command, values)?,
            Self::Account { command, secret } => crate::account::handle(s, &command, secret)?,
            Self::Incoming { command, values } => incoming::run(s, &command, &values)?,
            Self::Alerts => {
                let now = now_ms() / 1000;
                let hidden = !on_desktop() && hides_titles(s)?;
                let mut upcoming = Vec::new();
                for task in s.tasks(Scope::All, &TaskFilter::default())? {
                    if task.status.is_open() {
                        for at in s.task_fire_times(&task.id, task.due.as_deref())? {
                            if at > now {
                                let title = if hidden { HIDDEN_ALERT } else { &task.title };
                                upcoming.push(
                                    json!({"id":format!("{}-{at}",task.id),"title":title,"at":at}),
                                );
                            }
                        }
                    }
                }
                for ClockEnd {
                    owner,
                    title,
                    field,
                    at,
                } in clock_ends(s)?
                {
                    if at > now_ms() {
                        upcoming.push(json!({
                            "id":format!("clock-{at}"),"title":title,"at":(at + 999) / 1000,
                            "chime":chime_id(owner, at),"owner":owner,"field":field,
                            "sound":crate::studio::sound_name(s, owner, field)?
                        }));
                    }
                }
                upcoming.sort_by_key(|item| item["at"].as_i64());
                json!({"alerts":upcoming})
            }
            Self::News {
                quiet,
                after,
                told,
                open,
            } => news(s, quiet, after, told, &open)?,
            Self::Home => {
                let now = view::now();
                if !on_desktop() {
                    if let Some(error) = s.make_due_tasks(&now).error {
                        return Err(invalid(&error).into());
                    }
                }
                let tasks: Vec<_> = s
                    .tasks(Scope::All, &TaskFilter::default())?
                    .iter()
                    .map(super::task)
                    .collect();
                json!({ "tasks": tasks })
            }
            Self::Agenda { outside } => {
                let made = lock::write_while_unlocked(s, |s| s.sync_agenda(&outside))?;
                serde_json::to_value(made)?
            }
            Self::AgendaPlaces => {
                let places = s.agenda_places()?;
                let shown: Vec<_> = places.iter().map(|(id, name)| option(id, name)).collect();
                json!({ "places": shown })
            }
            Self::Earlier { drafts } => {
                let shown: Vec<Value> = drafts.iter().map(earlier::Draft::shown).collect();
                json!({"drafts":shown})
            }
            Self::Resume { draft } => act::from_outside(s, |s| draft.resume(s))?,
            Self::Edit { kind, id } => {
                let f = form(s, kind, id.as_deref(), true)?;
                let mut data = serde_json::to_value(&f)?;
                data["kind"] = json!(kind);
                data["id"] = json!(id);
                data
            }
            Self::Save {
                kind,
                id,
                original,
                values,
            } => act::from_outside(s, |s| {
                let current = form(s, kind, id.as_deref(), false)?;
                if id.is_some() && current.values != original {
                    return Err(invalid("別の場所で変更されました。開き直してください"));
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
            Self::ClockSound { owner, field, path } => {
                std::fs::write(path, crate::studio::sound(s, owner, &field)?)?;
                json!({})
            }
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
                let name = lock::write_while_unlocked(s, |s| {
                    let kept = if schedule {
                        let mut files = s.schedule_files(&parent)?.into_iter();
                        files.find(|f| f.id == id).map(|f| f.name)
                    } else {
                        let mut files = s.attachments(&parent)?.into_iter();
                        files.find(|f| f.id == id).map(|f| f.name)
                    };
                    let name = kept.ok_or_else(|| {
                        invalid("添付ファイルが見つかりません。画面を開き直してください")
                    })?;
                    if schedule {
                        s.delete_schedule_file(&id)?;
                    } else {
                        s.delete_attachment(&id)?;
                    }
                    Ok(name)
                })?;
                json!({"notice":format!("「{name}」を削除しました。"),"undo":true})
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
            Self::ChatAttach { path } => {
                return chat::attached::put(s, std::path::Path::new(&path))
            }
            Self::ChatFile {
                id,
                bot,
                at,
                n,
                shelf,
                path,
            } => {
                chat::copy_file(s, &id, &bot, (at, n), &shelf, std::path::Path::new(&path))?;
                json!({})
            }
            Self::DeleteChat { id, bot, updated } => {
                chat::delete(s, &id, &bot, updated)?;
                json!({})
            }
            Self::RunFailed { kind, tasks, why } => {
                runs::failed(s, &kind, &tasks, &why)?;
                json!({})
            }
            Self::Handed { id, command } => {
                chat::handed(s, &id, &command)?;
                json!({})
            }
            Self::RunSeen { id } => {
                runs::seen(s, &id)?;
                json!({})
            }
            Self::RunAgain { id } => runs::again(s, &id)?,
            Self::React { id, bot, at, emoji } => {
                chat::react(s, &id, &bot, at, &emoji)?;
                json!({})
            }
            Self::ReviewProposal {
                id,
                bot,
                expected,
                approve,
                values,
            } => return chat::proposal::settle(s, &id, &bot, &expected, approve, &values),
            Self::Ask { original, values } => return chat::ask(s, original, values, &crate::web()),
            Self::Answer {
                comment,
                bot,
                values,
            } => return chat::answer(s, &comment, &bot, values, &crate::web()),
            Self::Stop { id } => {
                chat::stop(&id)?;
                json!({})
            }
            Self::Steer {
                id,
                bot,
                text,
                mark,
                files,
                routes,
            } => return chat::steer(s, &id, &bot, &mark, &text, &files, routes),
            Self::Route { id, mark, values } => {
                return chat::route(s, &id, &mark, &values, &crate::web())
            }
            Self::Waiting { id, mark, act } => return chat::waiting(&id, &mark, &act),
            Self::Preview { id, values, cache } => {
                return documents::preview(
                    s,
                    id.as_deref(),
                    &values,
                    cache.as_deref().map(std::path::Path::new),
                )
            }
            Self::PageOpen { id, n } => return pages::open(s, &id, n.as_ref()),
            Self::PageBody { host, at, path } => {
                return pages::body(s, &host, &at, std::path::Path::new(&path))
            }
            Self::PageSay {
                host,
                at,
                text,
                draft,
            } => return pages::say(s, &host, &at, &text, &draft),
            Self::PageLink { url } => pages::link(s, &url),
            Self::PageMenu { url } => {
                let to = malakt_core::translate::toggled(&url);
                json!({"name":malakt_core::translate::label(&url),"to":to})
            }
            Self::PageNet(net) => return net.run(s),
            Self::Bundle { id, path, stamp } => return documents::bundle(s, &id, &path, &stamp),
            Self::AddAsset { id, path, stamp } => return documents::add(s, &id, &path, &stamp),
            Self::Restore { id, n, stamp } => lock::write_while_unlocked(s, |s| {
                documents::check(s, &id, &stamp)?;
                let (part, n) = n.of(&id)?;
                s.restore_artifact(part, n)?;
                Ok(json!({}))
            })?,
            Self::Arrange {
                id,
                values,
                comment,
            } => {
                let made = chat::arrange(s, &id, values, comment)?;
                let kind = if comment { "track" } else { "arrange" };
                runs::done(s, kind, &[id], Vec::new())?;
                return Ok(made);
            }
            Self::Access {
                command,
                id,
                values,
            } => access::run(s, &command, &id, &values)?,
        })
    }
}

pub(crate) fn settings_fields(s: &Store) -> Result<(Values, Vec<Value>)> {
    let form = settings_form(s)?;
    Ok((form.values, form.fields))
}

pub(crate) fn watch(s: &Store) -> malakt_core::Result<Watch> {
    Watch::read(s, on_desktop())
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

pub(crate) fn settings_values(s: &Store) -> Result<Values> {
    Ok(settings_form(s)?.values)
}

pub(crate) fn appearance_form(s: &Store) -> Result<Value> {
    let form = settings_form(s)?;
    let mut fields = form.fields.into_iter();
    fields
        .find(|field| field["id"] == "preset")
        .ok_or_else(|| invalid("テーマを選んでください"))
}

pub(crate) fn change_settings(s: &mut Store, key: &str, value: String) -> Result<()> {
    let form = settings_form(s)?;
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
    let ends = clock_ends(s)?.into_iter().map(|end| end.at).min();
    Ok(json!({
        "clockAt":ends,
        "services":chat::services::listed(s).map_err(|e| invalid(&format!("{e:#}")))?,"agentAt":chat::agent::at(s).map_err(|e| invalid(&format!("{e:#}")))?,"jobs":chat::jobs(s)?,"autoLock":lock::phone_auto_after(s)?,
        "effort":s.setting("mobile.ai.effort")?.unwrap_or_default(),
        "arrange":on("ai.arrange")?,"track":on("ai.track")?,"mainBot":main.name,"mainBotId":main.id
    }))
}

fn option(id: &str, name: &str) -> Value {
    json!({"id":id,"name":name})
}

#[derive(Default, Serialize)]
struct Form {
    values: Values,
    fields: Vec<Value>,
    files: Vec<Value>,
}

impl Form {
    fn set(&mut self, key: &str, value: impl ToString) {
        self.values.insert(key.into(), value.to_string());
    }
    fn add(&mut self, key: &str, value: impl ToString, input: &str, choices: Vec<Value>) {
        self.set(key, value);
        self.fields
            .push(json!({"id":key,"input":input,"choices":choices}));
    }
    fn choice(&mut self, key: &str, value: impl ToString, choices: Vec<Value>) {
        self.add(key, value, "choice", choices);
    }
    fn flag(&mut self, key: &str, value: bool) {
        self.add(key, value, "toggle", vec![]);
    }
}

fn form(s: &Store, kind: Kind, id: Option<&str>, details: bool) -> Result<Form> {
    let mut f = Form::default();
    match kind {
        Kind::Artifact => documents::fields(s, id, &mut f, details)?,
        Kind::Task => {
            let t = id.map(|i| s.task(i)).transpose()?;
            let ws = match &t {
                Some(task) => task.workspace_id.clone(),
                None => s.task_prefs()?.workspace_id,
            };
            let d = match &t {
                Some(task) => TaskDraft::from(task),
                None => s.quick_draft(ws.as_deref())?,
            };
            f.set("title", &d.title);
            f.set("workspace", ws.unwrap_or_default());
            f.set("status", d.status.as_str());
            f.set("priority", d.priority);
            f.set("percent", d.percent);
            f.set("start", d.start.unwrap_or_default());
            f.set("due", d.due.unwrap_or_default());
            f.set(
                "estimate",
                d.estimate.map(|v| v.label()).unwrap_or_default(),
            );
            f.set("description", &d.description);
            f.set("people", d.assignee_ids.join(","));
            if let Some(task) = &t {
                f.set("links", task.linked_workspace_ids.join(","));
                for person in &task.assignee_ids {
                    let roles = task.roles_of(person).unwrap_or_default();
                    f.set(&format!("roles_{person}"), roles);
                    f.set(&format!("done_{person}"), task.is_done_by(person));
                }
            }
            f.set("basis", d.time_basis.map(|b| b.code()).unwrap_or_default());
            f.set("labels", d.categories.join("\n"));
            f.set("urls", d.urls.join("\n"));
            f.set("parent", d.parent_id.unwrap_or_default());
            if let Some(id) = id {
                f.set("comment", "");
                for comment in s.comments(id)? {
                    if !comment.is_completion_report() {
                        f.set(&format!("pin_{}", comment.id), comment.pinned);
                    }
                    if comment.is_thread_root() {
                        let resolved = comment.resolved_at.is_some();
                        f.set(&format!("resolved_{}", comment.id), resolved);
                    }
                }
                f.repeat(s.repeat(id)?.as_ref().map(|v| &v.rule));
            }
        }
        Kind::Focus => {
            let p = s.pomodoro_settings()?;
            f.set("work", p.work);
            f.set("short", p.short_break);
            f.set("long", p.long_break);
            f.set("rounds", p.rounds);
            f.set("auto", p.auto_break);
            if on_desktop() {
                f.set("work_media", p.work_media.as_str());
                f.set("break_media", p.break_media.as_str());
            }
        }
    }
    Ok(f)
}

fn settings_form(s: &Store) -> Result<Form> {
    let mut f = Form::default();
    let mut spaces = vec![option("", "未分類")];
    spaces.extend(s.workspaces()?.iter().map(|w| option(&w.id, &w.name)));
    let priorities = view::Priority::ALL
        .iter()
        .map(|p| option(&p.value().to_string(), p.label()))
        .collect();
    let p = s.task_prefs()?;
    appearance::field(s, &mut f)?;
    settings::fields(s, &mut f)?;
    f.choice(
        "theme",
        s.setting("theme")?.unwrap_or_else(|| "system".into()),
        vec![
            option("system", "システムに合わせる"),
            option("light", "ライト"),
            option("dark", "ダーク"),
        ],
    );
    f.choice(
        "density",
        s.setting("density")?.unwrap_or_else(|| "standard".into()),
        vec![
            option("roomy", "ゆったり"),
            option("standard", "標準"),
            option("compact", "詰める"),
        ],
    );
    f.choice(
        "status",
        p.status.as_str(),
        malakt_core::prefs::NEW_STATUSES
            .iter()
            .map(|v| option(v.as_str(), v.label()))
            .collect(),
    );
    f.choice("priority", p.priority, priorities);
    f.choice(
        "due",
        p.due.key(),
        NewDue::ALL
            .iter()
            .map(|v| option(v.key(), v.label()))
            .collect(),
    );
    f.choice(
        "person",
        p.assignee.key(),
        NewAssignee::ALL
            .iter()
            .map(|v| option(v.key(), v.label()))
            .collect(),
    );
    f.choice("workspace", p.workspace_id.unwrap_or_default(), spaces);
    f.flag("all_done", p.all_done_completes);
    f.flag("first", s.workspace_prefs()?.new_first);
    let alerts = s.due_alert_standard()?;
    for (id, values, options, format) in [
        (
            "timed",
            alerts.timed,
            alert::TIMED_CHOICES.to_vec(),
            alert::timed_label as fn(u32) -> String,
        ),
        (
            "days",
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
        alerts.hour,
        (0..24)
            .map(|v| option(&v.to_string(), &alert::hour_label(v)))
            .collect(),
    );
    let bases = StartBasis::ALL
        .into_iter()
        .flat_map(|start| {
            EndBasis::ALL
                .into_iter()
                .map(move |end| Basis::new(start, end))
        })
        .map(|basis| option(&basis.code(), &basis.label()))
        .collect();
    f.choice("basis", s.time_basis_standard()?.code(), bases);
    let stats = s.stats_prefs()?;
    f.choice(
        "period",
        stats.period.key(),
        Period::ALL
            .iter()
            .map(|p| option(p.key(), p.label()))
            .collect(),
    );
    f.choice(
        "week",
        stats.week.key(),
        WeekStart::ALL
            .iter()
            .map(|p| option(p.key(), p.label()))
            .collect(),
    );
    Ok(f)
}

fn list(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .filter(|item| !item.is_empty())
        .map(String::from)
        .collect()
}

fn only_in(these: &[String], others: &[String]) -> Vec<String> {
    let mut found = these.to_vec();
    found.retain(|item| !others.contains(item));
    found
}

struct Edits<'a> {
    before: &'a Values,
    after: &'a Values,
}

impl Edits<'_> {
    fn text(&self, key: &str) -> String {
        self.after.get(key).cloned().unwrap_or_default()
    }

    fn changed(&self, key: &str) -> Option<String> {
        (self.before.get(key) != self.after.get(key)).then(|| self.text(key))
    }

    fn number(&self, key: &str) -> Result<u8> {
        let number = self.text(key).parse();
        number.map_err(|_| invalid("数字で入力してください"))
    }

    fn status(&self) -> Result<Status> {
        Status::parse(&self.text("status")).ok_or_else(|| invalid("状態を選び直してください"))
    }

    fn date(&self, key: &str) -> Option<String> {
        optional(&self.text(key)).map(|date| when::resolve(&date, &view::now(), None))
    }

    fn lists(&self, key: &str) -> (Vec<String>, Vec<String>) {
        let before = self.before.get(key).map(|text| list(text));
        let (before, after) = (before.unwrap_or_default(), list(&self.text(key)));
        (only_in(&before, &after), only_in(&after, &before))
    }

    fn flags(&self, prefix: &str) -> Result<Vec<(Id, bool)>> {
        let keys = self.after.keys();
        keys.filter_map(|key| Some((key.strip_prefix(prefix)?, self.changed(key)?)))
            .map(|(id, on)| match on.parse() {
                Ok(on) => Ok((id.to_owned(), on)),
                Err(_) => Err(invalid("選択してください")),
            })
            .collect()
    }

    fn quick(&self) -> Result<Quick> {
        Ok(Quick {
            status: Some(self.status()?),
            priority: Some(self.number("priority")?),
            people: Some(list(&self.text("people"))),
            due: Some(self.date("due").unwrap_or_default()),
        })
    }

    fn places(&self, id: &str) -> Result<Vec<Act>> {
        let home = optional(&self.text("workspace"));
        if home.is_none() && !self.text("links").is_empty() {
            return Err(invalid("未分類にするには副所属をすべて外してください"));
        }
        let mut acts = Vec::new();
        if self.changed("workspace").is_some() {
            acts.push(Act::Move {
                ids: vec![id.to_owned()],
                workspace: home.clone(),
            });
        }
        let (mut gone, mut new) = self.lists("links");
        gone.retain(|place| Some(place) != home.as_ref());
        new.retain(|place| Some(place) != home.as_ref());
        acts.extend(gone.into_iter().map(|workspace| Act::Unlink {
            id: id.to_owned(),
            workspace,
        }));
        acts.extend(new.into_iter().map(|workspace| Act::Link {
            id: id.to_owned(),
            workspace,
        }));
        Ok(acts)
    }

    fn roles(&self, id: &str) -> Result<Vec<Act>> {
        let people = list(&self.text("people"));
        let mut acts = Vec::new();
        for person in people {
            let key = format!("roles_{person}");
            let Some(next) = self.changed(&key) else {
                continue;
            };
            if next.is_empty() {
                return Err(invalid("担当者の役割を選んでください"));
            }
            let next = Roles::parse(&next);
            let now = Roles::parse(self.before.get(&key).map_or("", String::as_str));
            let turned = |role: &Role| now.contains(*role) != next.contains(*role);
            let mut turned: Vec<Role> = Role::ALL.into_iter().filter(turned).collect();
            turned.sort_by_key(|role| now.contains(*role));
            acts.extend(turned.into_iter().map(|role| Act::Role {
                id: id.to_owned(),
                person: person.clone(),
                role: role.code().into(),
            }));
        }
        for (person, _) in self.flags("done_")? {
            if list(&self.text("people")).contains(&person) {
                let id = id.to_owned();
                acts.push(Act::Share { id, person });
            }
        }
        Ok(acts)
    }

    fn fields(&self, id: &str) -> Result<Vec<Act>> {
        let id = || id.to_owned();
        let mut acts = Vec::new();
        if let Some(text) = self.changed("description") {
            acts.push(Act::Description { id: id(), text });
        }
        if self.changed("percent").is_some() {
            let value = self.number("percent")?;
            acts.push(Act::Percent { id: id(), value });
        }
        if self.changed("start").is_some() {
            acts.push(Act::Date {
                id: id(),
                field: When::Start,
                value: self.date("start"),
            });
        }
        if let Some(text) = self.changed("estimate") {
            if optional(&text).is_some() && estimate::parse(&text).is_none() {
                return Err(invalid("予想工数は 1:30 のように入力してください"));
            }
            acts.push(Act::Estimate { id: id(), text });
        }
        if let Some(basis) = self.changed("basis") {
            let value = optional(&basis);
            if value.as_deref().is_some_and(|b| Basis::parse(b).is_none()) {
                return Err(invalid("計測方法を選んでください"));
            }
            acts.push(Act::TaskBasis { id: id(), value });
        }
        let lines = |values: &Values, key: &str| -> Vec<String> {
            let text = values.get(key).map(String::as_str).unwrap_or_default();
            text.lines().map(String::from).collect()
        };
        for key in ["labels", "urls"] {
            let (before, after) = (lines(self.before, key), lines(self.after, key));
            for text in only_in(&before, &after) {
                acts.push(match key {
                    "labels" => Act::RemoveLabel { id: id(), text },
                    _ => Act::RemoveUrl { id: id(), text },
                });
            }
            for text in only_in(&after, &before) {
                acts.push(match key {
                    "labels" => Act::AddLabel { id: id(), text },
                    _ => Act::AddUrl { id: id(), text },
                });
            }
        }
        if let Some(parent) = self.changed("parent") {
            let parent = optional(&parent);
            acts.push(Act::Parent { id: id(), parent });
        }
        Ok(acts)
    }

    fn acts(&self, id: &str) -> Result<Vec<Act>> {
        let own = || id.to_owned();
        let mut acts = self.places(id)?;
        if let Some(text) = self.changed("title") {
            acts.push(Act::Title { id: own(), text });
        }
        if self.changed("priority").is_some() {
            let value = self.number("priority")?;
            acts.push(Act::Priority { id: own(), value });
        }
        if self.changed("due").is_some() {
            acts.push(Act::Date {
                id: own(),
                field: When::Due,
                value: self.date("due"),
            });
        }
        acts.extend(self.fields(id)?);
        let (gone, new) = self.lists("people");
        acts.extend(
            gone.into_iter()
                .chain(new)
                .map(|person| Act::Person { id: own(), person }),
        );
        acts.extend(self.roles(id)?);
        if self.changed("status").is_some() {
            acts.push(Act::Status {
                id: own(),
                status: self.status()?,
                body: String::new(),
            });
        }
        for (id, on) in self.flags("pin_")? {
            acts.push(Act::PinComment { id, on });
        }
        for (id, on) in self.flags("resolved_")? {
            acts.push(Act::ResolveComment { id, on });
        }
        let rhythm = ["repeat", "every", "from", "at", "weekdays"];
        if rhythm.iter().any(|key| self.changed(key).is_some()) {
            let set = !self.text("repeat").is_empty();
            let rule = set.then(|| automation::rule(self.after)).transpose()?;
            acts.push(Act::Repeat { id: own(), rule });
        }
        let body = self.text("comment");
        if !body.trim().is_empty() {
            acts.push(Act::Comment {
                id: own(),
                body,
                review: false,
                reply: None,
                status: None,
                quote: None,
                anchor: None,
            });
        }
        Ok(acts)
    }
}

fn save(s: &mut Store, kind: Kind, id: Option<&str>, v: Values) -> Result<String> {
    match kind {
        Kind::Artifact => documents::save(s, id, &v),
        Kind::Task => {
            let before = form(s, kind, id, false)?.values;
            let edits = Edits {
                before: &before,
                after: &v,
            };
            if let Some(id) = id {
                for act in edits.acts(id)? {
                    act.run(s)?;
                }
                return Ok(id.into());
            }
            edits.fields("")?;
            let place = optional(&v["workspace"]);
            let scope = place.unwrap_or_else(|| act::UNFILED.into());
            let add = Act::AddTask {
                scope: scope.clone(),
                title: v["title"].clone(),
                quick: Some(edits.quick()?),
            };
            let id = add.run(s)?.id.unwrap_or_default();
            for act in edits.fields(&id)? {
                act.run(s)?;
            }
            let quick = edits.quick()?;
            Act::Quick { scope, quick }.run(s)?;
            Ok(id)
        }
        Kind::Focus => Err(invalid(
            "この項目は変えられませんでした。画面を開き直してください",
        )),
    }
}

struct ClockEnd {
    owner: malakt_core::face::Owner,
    title: String,
    field: &'static str,
    at: i64,
}

fn clock_ends(s: &Store) -> Result<Vec<ClockEnd>> {
    use malakt_core::face::Owner;
    let (timer, pomo) = (s.timer_state()?, s.pomodoro_timer()?);
    let countdown = timer.mode == timer::Mode::Countdown;
    let timer = timer.ends_at().filter(|_| countdown);
    let ends = [
        (Owner::Timer, "タイマー", "sound", timer),
        (
            Owner::Pomodoro,
            pomo.phase.label(),
            end_field(pomo.phase.is_break()),
            pomo.ends_at(),
        ),
    ];
    let running = ends.into_iter().filter_map(|(owner, name, field, at)| {
        Some(ClockEnd {
            owner,
            title: format!("{name}が終わりました"),
            field,
            at: at?,
        })
    });
    Ok(running.collect())
}

fn chimes(s: &Store, timer: &timer::Timer, pomo: &pomodoro::Timer, now: i64) -> Result<Vec<Value>> {
    use malakt_core::face::Owner;
    let rested = pomo.last_ended.is_some_and(pomodoro::Phase::is_break);
    let ends = [
        (Owner::Timer, "sound", timer.ended_at),
        (Owner::Pomodoro, end_field(rested), pomo.ended_at),
    ];
    let mut made = Vec::new();
    for (owner, field, at) in ends {
        let Some(at) = at.filter(|at| now - at < CHIME_MS) else {
            continue;
        };
        if !end_sound(s, owner, field)?.is_empty() {
            made.push(json!({
                "id":chime_id(owner, at),"owner":owner,"field":field
            }));
        }
    }
    Ok(made)
}

fn chime_id(owner: malakt_core::face::Owner, at: i64) -> String {
    format!("{}:{at}", owner.key())
}

fn end_field(rest: bool) -> &'static str {
    match rest {
        true => "break_sound",
        false => "sound",
    }
}

pub(crate) fn end_sound(s: &Store, owner: malakt_core::face::Owner, field: &str) -> Result<String> {
    let style = s.clock_style(owner)?;
    Ok(match field {
        "break_sound" => style.break_sound,
        _ => style.sound,
    })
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
    let midnight = pomodoro::day_start(&malakt_core::view::today()).unwrap_or(0);
    let (worked, spent) = s.work_total_since(midnight)?;
    let worked = format!("今日 {worked} 回・{}", pomodoro::duration_label(spent));
    let look =
        |owner: Owner| crate::studio::look(s, owner).map_err(|why| Error::Invalid(why.to_string()));
    Ok(
        json!({"faces":faces(Owner::Timer),"focusFaces":faces(Owner::Pomodoro),
        "face":s.face(Owner::Timer)?.as_str(),"focusFace":s.face(Owner::Pomodoro)?.as_str(),
        "seconds":seconds,"progress":timer.progress(at),"focusProgress":pomo.progress(at),"focusSeconds":focus_seconds,
        "kanji":glyphs(seconds),"focusKanji":glyphs(focus_seconds),"status":status,"run":timer.run().as_str(),
        "length":timer.length,"style":look(Owner::Timer)?,"focusStyle":look(Owner::Pomodoro)?,
        "chimes":chimes(s, &timer, &pomo, at)?,
        "rounds":rounds,"worked":worked,"done":pomo.done,"focusRun":pomo.run().as_str(),
        "phase":pomo.phase.label(),"task":pomo.task_id,"focus":pomodoro::clock_label(pomo.remaining_ms(at)),
        "active":pomo.running(),"timer":timer.label(at),"running":timer.running(),"mode":timer.mode.as_str()}),
    )
}
