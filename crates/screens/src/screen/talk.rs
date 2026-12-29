use anyhow::Result;
use malakt_core::{
    commentlink,
    diff::{Part, PartKind},
    history::{self, Event, FieldChange, Kind},
    notice::{Notice, NoticeKind},
    tasklink,
    view::{self, Writing},
    Comment, Status, Task,
};
use malakt_words::{say, tell};
use serde_json::{json, Value};

use super::{person_face, prose, status_look, Ctx};

const NOTICES: usize = 200;

pub fn onto(ctx: &Ctx<'_>, task: &Task, comments: &[Comment], sheet: &mut Value) -> Result<()> {
    let shown = |c: &Comment| bubble(ctx, c, false);
    let reports: Vec<Value> = comments
        .iter()
        .filter(|c| c.is_completion_report())
        .map(shown)
        .collect();
    let unresolved = comments
        .iter()
        .filter(|c| c.is_thread_root() && c.resolved_at.is_none())
        .count();
    sheet["reportEmpty"] = json!(reports.is_empty() && task.status == Status::Completed);
    sheet["reports"] = json!(reports);
    sheet["pinned"] = json!(comments
        .iter()
        .filter(|c| c.pinned)
        .map(shown)
        .collect::<Vec<_>>());
    sheet["commentsText"] = json!(if unresolved > 0 {
        say!("（未解決のレビュー {n} 件）", n = unresolved)
    } else {
        String::new()
    });
    sheet["timeline"] = json!(timeline(ctx, task, comments)?);
    sheet["compose"] = compose(ctx, task);
    sheet["mentions"] = json!(mentions(ctx, task.workspace_id.as_deref()));
    Ok(())
}

fn mentions(ctx: &Ctx<'_>, workspace: Option<&str>) -> Vec<Value> {
    ctx.people
        .iter()
        .filter(|p| ctx.person_is_in(p, workspace))
        .map(|p| person_face(&p.name))
        .chain(ctx.bots.iter().map(|b| {
            let mut face = ctx.bot_face(b);
            face["bot"] = json!(true);
            face
        }))
        .collect()
}

fn compose(ctx: &Ctx<'_>, task: &Task) -> Value {
    let buttons = |writing: fn() -> Writing, empty: bool| -> Vec<Value> {
        view::comment_actions(task, ctx.me(), writing(), empty)
            .into_iter()
            .map(|(status, label)| json!({"name":label,"look":status_look(status)}))
            .collect()
    };
    let both = |writing: fn() -> Writing| json!({"empty":buttons(writing, true),"text":buttons(writing, false)});
    let note = view::complete_note_text(task, ctx.me(), &|id| ctx.person_name(id));
    let notes: Vec<String> = if task.status.is_open() {
        std::iter::once(tell(view::REPORT_HINT).to_owned())
            .chain(note)
            .collect()
    } else {
        Vec::new()
    };
    json!({
        "comment":both(|| Writing::Comment),"reply":both(|| Writing::Reply),
        "report":both(|| Writing::Report),"notes":notes
    })
}

fn bubble(ctx: &Ctx<'_>, c: &Comment, grouped: bool) -> Value {
    let machine = c.actor.machine_name();
    let mine = c.author_id.is_some()
        && c.author_id == ctx.me
        && c.actor.bot_id().is_none()
        && machine.is_none();
    let who = match ctx.bot_of(&c.actor) {
        Some(bot) => {
            let mut face = ctx.bot_face(bot);
            face["badge"] = json!(c.actor.badge());
            face
        }
        None => {
            let author = c
                .author_id
                .as_deref()
                .map_or_else(String::new, |id| ctx.person_name(id));
            let mut face = person_face(&author);
            if machine.is_some() {
                face["icon"] = json!(c.actor.machine_icon());
            }
            face["badge"] = json!(machine.or_else(|| c.actor.badge()));
            face
        }
    };
    let cards: Vec<Value> = tasklink::find(&c.body)
        .into_iter()
        .map(|id| match ctx.s.task(id) {
            Ok(task) => json!({
                "id":task.id,"title":task.title,"status":status_look(task.status),
                "workspace":ctx.space_name(task.workspace_id.as_deref())
            }),
            Err(_) => json!({"title":say!("リンク先のタスクが見つかりません")}),
        })
        .collect();
    json!({
        "id":c.id,"url":commentlink::url(&c.id),"mine":mine,"grouped":grouped,"who":who,
        "time":view::format_relative(c.created_at, malakt_core::now_ms()),
        "edited":c.updated_at != c.created_at,"pinned":c.pinned,
        "report":c.is_completion_report(),"body":c.body,
        "prose":prose::blocks(ctx, &tasklink::strip(&c.body)),"cards":cards,
        "agent":c.agent_run.as_ref().map(|run| {
            let run = json!(run);
            let command = super::chat::resume_command(&run);
            json!({"name":super::chat::cli_name(&run),"run":run,"command":command})
        })
    })
}

fn event(ctx: &Ctx<'_>, event: &Event) -> Value {
    let who = ctx.who(&event.actor);
    json!({
        "kind":"event","icon":event.icon,"text":event.text,"who":who,
        "san":event.actor.bot_id().is_none() && event.actor.machine_name().is_none(),
        "time":view::format_relative(event.at, malakt_core::now_ms()),
        "history":event.opens_history
    })
}

fn timeline(ctx: &Ctx<'_>, task: &Task, comments: &[Comment]) -> Result<Vec<Value>> {
    let entries = history::entries(&ctx.s.changes(&task.id)?);
    let with_status: Vec<(i64, Status)> = comments
        .iter()
        .filter_map(|c| Some((c.created_at, c.status?)))
        .collect();
    let mut events = entries
        .iter()
        .flat_map(|entry| history::events(entry, ctx, &with_status))
        .peekable();
    let mut out = Vec::new();
    let mut prev: Option<&Comment> = None;
    for c in comments {
        if c.reply_to.is_some() || c.is_completion_report() {
            continue;
        }
        while let Some(before) = events.next_if(|e| e.at <= c.created_at) {
            out.push(event(ctx, &before));
            prev = None;
        }
        if c.is_thread_root() {
            out.push(thread(ctx, task, comments, c));
            prev = None;
            continue;
        }
        let mut row = bubble(ctx, c, prev.is_some_and(|p| view::comment_follows(p, c)));
        row["kind"] = json!("comment");
        out.push(row);
        prev = Some(c);
    }
    out.extend(events.map(|e| event(ctx, &e)));
    Ok(out)
}

fn thread(ctx: &Ctx<'_>, task: &Task, comments: &[Comment], root: &Comment) -> Value {
    let mut replies = Vec::new();
    let mut prev = root;
    for reply in comments {
        if reply.reply_to.as_deref() == Some(root.id.as_str()) {
            replies.push(bubble(ctx, reply, view::comment_follows(prev, reply)));
            prev = reply;
        }
    }
    json!({
        "kind":"thread","id":root.id,"resolved":root.resolved_at.is_some(),
        "first":root.body.lines().next().unwrap_or_default(),
        "anchor":root.anchor.as_ref().map(|a| json!({
            "text":a.exact,"found":task.description.contains(a.exact.as_str())
        })),
        "comment":bubble(ctx, root, false),"replies":replies
    })
}

fn tone_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Added => "success",
        Kind::Removed => "danger",
        Kind::Changed => "primary",
    }
}

fn block(tone: &str, lines: &[&Vec<Part>]) -> Option<Value> {
    let mut parts = Vec::new();
    for line in lines.iter().filter(|line| !line.is_empty()) {
        if !parts.is_empty() {
            parts.push(json!({"text":"\n","mark":false}));
        }
        parts.extend(
            line.iter()
                .map(|p| json!({"text":p.text,"mark":p.kind != PartKind::Equal})),
        );
    }
    (!parts.is_empty()).then(|| json!({"tone":tone,"parts":parts}))
}

fn field(change: &FieldChange) -> Value {
    let whole = |text: &str| vec![Part::new(PartKind::Equal, text)];
    let blocks: Vec<Value> = match change.kind {
        _ if !change.hunks.is_empty() => change
            .hunks
            .iter()
            .flat_map(|hunk| {
                let before: Vec<_> = hunk.lines.iter().map(|l| &l.before).collect();
                let after: Vec<_> = hunk.lines.iter().map(|l| &l.after).collect();
                [block("danger", &before), block("success", &after)]
            })
            .flatten()
            .collect(),
        Kind::Changed => [
            block("danger", &[&change.before_parts]),
            block("success", &[&change.after_parts]),
        ]
        .into_iter()
        .flatten()
        .collect(),
        Kind::Added => block("success", &[&whole(&change.after)])
            .into_iter()
            .collect(),
        Kind::Removed => block("danger", &[&whole(&change.before)])
            .into_iter()
            .collect(),
    };
    json!({
        "name":change.label,"kind":change.kind.label(),"tone":tone_of(change.kind),"blocks":blocks
    })
}

pub fn history(ctx: &Ctx<'_>, id: &str) -> Result<Value> {
    let entries = history::entries(&ctx.s.changes(id)?);
    let rows: Vec<Value> = entries
        .iter()
        .rev()
        .map(|entry| {
            json!({
                "name":if entry.created { say!("作成"; "history") } else { say!("更新"; "history") },
                "time":view::format_datetime(entry.at),"who":ctx.who(&entry.actor),
                "fields":history::field_changes(entry, ctx)
                    .iter()
                    .map(field)
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    Ok(json!({
        "rows":rows,"empty":say!("変更履歴はまだありません。"),"same":say!("差分はありません。"),
        "older":history::misses_older(&entries).then_some(say!("これより前の変更は記録されていません"))
    }))
}

fn target(n: &Notice, tab: impl Fn(&str) -> &'static str) -> Option<Value> {
    match (n.kind, &n.task_id) {
        (NoticeKind::BotCheckIn, _) => Some(json!({
            "go":"chat","id":n.chat_id.as_deref().filter(|id| !id.is_empty())
        })),
        (_, Some(task)) => Some(json!({
            "go":"task","id":task,"tab":tab(task),"comment":n.comment_id
        })),
        (NoticeKind::Missed | NoticeKind::Fault, None) => None,
        (NoticeKind::Pomodoro, None) => Some(json!({"go":"pomodoro"})),
        (_, None) => Some(json!({"go":"timer"})),
    }
}

pub fn notices(ctx: &Ctx<'_>, id: Option<&str>) -> Result<Value> {
    let now = malakt_core::now_ms();
    let statuses = ctx.s.notice_task_statuses(NOTICES)?;
    let tab = |id: &str| {
        ctx.s
            .task(id)
            .map_or("closed", |task| view::tab_of(&task, ctx.me()).key())
    };
    let notices = match id {
        Some(id) => ctx.s.notice(id)?.into_iter().collect(),
        None => ctx.s.notices(NOTICES)?,
    };
    let reports = notices
        .iter()
        .any(|n| n.is_unread() && n.kind == NoticeKind::BotCheckIn);
    let rows: Vec<Value> = notices
        .iter()
        .map(|n| {
            let done = n
                .task_id
                .as_ref()
                .filter(|_| {
                    matches!(
                        n.kind,
                        NoticeKind::DueToday | NoticeKind::Due | NoticeKind::Assigned
                    )
                })
                .and_then(|id| statuses.get(id))
                .map(|status| !status.is_open());
            let place = n.failure().and_then(|failure| failure.place);
            json!({
                "many":n.many(),"place":place.map(|p| p.code()),
                "place_name":place.map(|p| p.label()),
                "id":n.id,"text":n.headline(),"title":n.title(),"summary":n.summary(),
                "full":(n.kind == NoticeKind::Fault).then_some(&n.text),"icon":n.icon(),
                "unread":n.is_unread(),"day":view::notice_day(n.created_at, now),
                "clock":view::notice_clock(n.created_at),
                "time":view::format_relative(n.created_at, now),"done":done,"go":target(n, tab)
            })
        })
        .collect();
    Ok(json!({
        "rows":rows,"unread":ctx.s.unread_notice_count()?,"reports":reports,
        "new":say!("新着"),"empty":say!("通知はまだありません。")
    }))
}

pub fn chats(ctx: &Ctx<'_>, q: &str) -> Result<Value> {
    let q = q.trim().to_lowercase();
    let now = malakt_core::now_ms();
    let mut list = crate::native::talk::list(ctx.s)?;
    list.sort_by_key(|chat| std::cmp::Reverse(chat["updated"].as_i64()));
    let none = list.is_empty();
    let rows: Vec<Value> = list
        .iter()
        .filter_map(|chat| {
            let bot = match chat["gone"] == true {
                true => ctx.gone_bot_face(),
                false => {
                    let mut bots = ctx.bots.iter();
                    ctx.bot_face(bots.find(|b| Some(b.id.as_str()) == chat["bot"].as_str())?)
                }
            };
            let found = [
                chat["title"].as_str(),
                chat["preview"].as_str(),
                bot["name"].as_str(),
            ]
            .into_iter()
            .flatten()
            .any(|text| text.to_lowercase().contains(&q));
            let updated = chat["updated"].as_i64().unwrap_or_default();
            found.then(|| {
                json!({
                    "id":chat["id"],"bot":bot,"title":chat["title"],
                    "preview":chat["preview"],"updated":updated,
                    "time":view::format_relative(updated, now),"model":chat["model"],
                    "took":chat["elapsed"].as_i64().and_then(view::chat_elapsed_label)
                })
            })
        })
        .collect();
    Ok(json!({
        "bots":ctx.bots.iter().map(|b| ctx.bot_face(b)).collect::<Vec<_>>(),"rows":rows,
        "empty":if none { say!("会話はまだありません") } else { say!("見つかりません") }
    }))
}
