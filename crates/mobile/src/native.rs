use malakt_core::{
    bots::BotPatch,
    estimate, history, lock, now_ms, pomodoro,
    prefs::{NewAssignee, NewDue, TaskPref, WorkspacePref},
    timer, view, when, Error, Result, Scope, Status, Store, TaskDraft, TaskFilter,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

type Values = BTreeMap<String, String>;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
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
    },
    CopyFile {
        id: String,
        path: String,
    },
    ReadNotices,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Task,
    Workspace,
    Bot,
    Person,
    Settings,
    Focus,
}

fn invalid(message: &str) -> Error {
    Error::Invalid(message.into())
}

fn optional(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

impl Action {
    pub fn run(self, s: &mut Store) -> anyhow::Result<Value> {
        Ok(match self {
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
                let rows: Vec<_> = tasks
                    .iter()
                    .map(|t| {
                        let mut row = super::task(t);
                        row["priority"] = json!(t.priority);
                        row["percent"] = json!(t.percent);
                        row["labels"] = json!(t.categories);
                        row["overdue"] =
                            json!(t.status.is_open() && t.due.as_ref().is_some_and(|v| v < &today));
                        row
                    })
                    .collect();
                let bots: Vec<_> = s.ai_bots()?.iter().map(super::bot).collect();
                let spaces: Vec<_> = s
                    .workspaces()?
                    .iter()
                    .map(|w| option(&w.id, &w.name))
                    .collect();
                let people: Vec<_> = s.people()?.iter().map(|p| option(&p.id, &p.name)).collect();
                let notices: Vec<_> = s
                    .notices(50)?
                    .iter()
                    .map(|n| json!({"id":n.id,"text":n.headline(),"unread":n.is_unread()}))
                    .collect();
                json!({"tasks":rows,"bots":bots,"workspaces":spaces,"people":people,"notices":notices,
                    "total":total,"completed":completed,"theme":s.setting("theme")?.unwrap_or_else(||"system".into()),
                    "density":s.setting("density")?.unwrap_or_else(||"standard".into())})
            }
            Self::Edit {
                kind,
                id,
                workspace,
            } => serde_json::to_value(form(s, kind, id.as_deref(), workspace.as_deref(), true)?)?,
            Self::Save {
                kind,
                id,
                original,
                values,
            } => lock::write_while_unlocked(s, |s| {
                let current = form(s, kind, id.as_deref(), None, false)?;
                if (id.is_some() || matches!(kind, Kind::Settings | Kind::Focus))
                    && current.values != original
                {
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
            Self::Attach { id, path } => {
                let upload =
                    malakt_core::attachment::Upload::from_path(std::path::Path::new(&path))?;
                let file = s.add_upload(&id, None, &upload)?;
                option(&file.id, &file.name)
            }
            Self::CopyFile { id, path } => {
                use std::io::Write;
                let bytes = s.attachment_data(&id)?;
                std::fs::File::create_new(path)?.write_all(&bytes)?;
                json!({})
            }
            Self::ReadNotices => {
                s.mark_all_notices_read()?;
                json!({})
            }
        })
    }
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
        Kind::Task => "タスク",
        Kind::Workspace => "ワークスペース",
        Kind::Bot => "bot",
        Kind::Person => "担当者",
        Kind::Settings => "設定",
        Kind::Focus => "ポモドーロの設定",
    };
    let suffix = if matches!(kind, Kind::Settings | Kind::Focus) {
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
                None => s.new_task_draft(ws.as_deref(), "", &view::today())?,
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
                if details {
                    f.notes.extend(s.comments(id)?.iter().map(|v| {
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
                item.and_then(|w| w.parent_id).unwrap_or_default(),
                spaces(id)?,
            );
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
            if let Some(bot) = item {
                f.area("memory", "記憶（この端末のみ）", &bot.memory);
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
            f.choice(
                "theme",
                "外観",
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
    match kind {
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
            draft.assignee_ids = v["people"]
                .split(',')
                .filter(|id| !id.is_empty())
                .map(String::from)
                .collect();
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
                s.set_primary_workspace(id, workspace.as_deref())?;
                s.update_task(id, &draft)?;
                if !v["comment"].trim().is_empty() {
                    s.add_comment(id, None, &v["comment"])?;
                }
            } else {
                return Ok(s.create_task(workspace.as_deref(), &draft)?.id);
            }
        }
        Kind::Bot => {
            if let Some(id) = id {
                s.update_ai_bot(
                    id,
                    &BotPatch {
                        name: Some(v["name"].clone()),
                        instructions: Some(v["instructions"].clone()),
                        memory: Some(v["memory"].clone()),
                        ..Default::default()
                    },
                )?;
            } else {
                return Ok(s.create_ai_bot(&v["name"], &v["instructions"])?.id);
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
        Kind::Settings => {
            if !matches!(v["theme"].as_str(), "system" | "light" | "dark")
                || !matches!(v["density"].as_str(), "roomy" | "standard" | "compact")
            {
                return Err(invalid("外観を選んでください"));
            }
            s.set_setting("theme", Some(&v["theme"]))?;
            s.set_setting(
                "density",
                (v["density"] != "standard").then_some(v["density"].as_str()),
            )?;
            let due = NewDue::parse(&v["due"]).ok_or_else(|| invalid("期限を選んでください"))?;
            let who = NewAssignee::parse(&v["person"])
                .ok_or_else(|| invalid("担当者を選んでください"))?;
            for pref in [
                TaskPref::Status(status()?),
                TaskPref::Priority(number("priority")?),
                TaskPref::Assignee(who),
                TaskPref::Due(due),
                TaskPref::Workspace(optional(&v["workspace"])),
                TaskPref::AllDoneCompletes(flag("all_done")?),
            ] {
                s.set_task_pref(&pref)?;
            }
            s.set_workspace_pref(WorkspacePref::NewFirst(flag("first")?))?;
        }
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
    let at = now_ms();
    let pomo = match command {
        Some("work") => s.pomodoro(pomodoro::Op::Start { task: None }, at)?,
        Some("select") => s.pomodoro(pomodoro::Op::SetTask(task.filter(|v| !v.is_empty())), at)?,
        Some("pause") => s.pomodoro(pomodoro::Op::Pause, at)?,
        Some("stop") => s.pomodoro(pomodoro::Op::Stop, at)?,
        Some("skip") => s.pomodoro(pomodoro::Op::Skip, at)?,
        _ => s.pomodoro_now(at)?,
    };
    let timer = match command {
        Some("start") => s.timer(timer::Op::Start, at)?,
        Some("hold") => s.timer(timer::Op::Pause, at)?,
        Some("reset") => s.timer(timer::Op::Reset, at)?,
        Some("length") => s.timer(
            timer::Op::SetLength(length.ok_or_else(|| invalid("時間を選んでください"))?),
            at,
        )?,
        Some("stopwatch") => s.timer(timer::Op::SetMode(timer::Mode::Stopwatch), at)?,
        Some("countdown") => s.timer(timer::Op::SetMode(timer::Mode::Countdown), at)?,
        _ => s.timer_now(at)?,
    };
    Ok(
        json!({"phase":pomo.phase.label(),"task":pomo.task_id,"focus":pomodoro::clock_label(pomo.remaining_ms(at)),
        "active":pomo.running(),"timer":timer.label(at),"running":timer.running(),"mode":timer.mode.as_str()}),
    )
}
