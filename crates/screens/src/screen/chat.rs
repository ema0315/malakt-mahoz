use anyhow::Result;
use malakt_core::{
    artifact::{found_by, Kind},
    bots::{AiBot, BubbleLook, Speaker},
    carried,
    chats::{self, ThreadInfo, ThreadOf},
    mention, now_ms,
    palette::Color,
    roots,
    view::{
        chat_elapsed_label, chat_time_break, file_icon, format_chat_time, thread_replies_label,
    },
    AgentRun, Id, Store,
};
use malakt_words::say;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{prose, Ctx};

#[derive(Deserialize)]
pub struct Talk {
    bot: Id,
    id: Option<Id>,
    workspace: Option<Id>,
    routine: Option<Id>,
    thread: Option<Branch>,
    #[serde(default)]
    until: Option<usize>,
}

#[derive(Deserialize)]
struct Branch {
    chat: Id,
    at: usize,
    #[serde(default)]
    seat: String,
}

pub fn carried(ctx: &Ctx<'_>, text: &str) -> Value {
    let found = carried::find(ctx.s, text);
    let about: Vec<Value> = found
        .iter()
        .map(|one| {
            let look = match one.kind {
                carried::Kind::Task => json!({"icon":"list-todo","drop":say!("タスクを外す")}),
                carried::Kind::Workspace => {
                    let mut look = ctx.space(&one.id).map_or(json!({}), super::space_look);
                    look["drop"] = json!(say!("ワークスペースを外す"));
                    look
                }
                carried::Kind::Comment => {
                    json!({"icon":"message-square","drop":say!("コメントを外す")})
                }
            };
            json!({
                "title":one.name,"url":one.url(),"icon":look["icon"],"tint":look["tint"],
                "drop":look["drop"]
            })
        })
        .collect();
    json!({"about":about,"rest":carried::without(text, &found)})
}

fn calls(ctx: &Ctx<'_>, workspace: Option<&str>) -> Result<Value> {
    let workspace: Vec<&str> = workspace.into_iter().collect();
    let skills = ctx.s.callable_skills(&workspace)?;
    let rows = skills.iter().map(|one| {
        let about = match one.shown_description() {
            "" => one.about(),
            written => written,
        };
        json!({"name":mention::handle(one.shown_name()),"about":about})
    });
    Ok(rows.collect())
}

pub fn talk(ctx: &Ctx<'_>, talk: Talk) -> Result<Value> {
    let bot = match ctx.bots.iter().find(|b| b.id == talk.bot) {
        Some(bot) => bot,
        None => &ctx.s.main_ai_bot()?,
    };
    let threads = chats::threads(ctx.s)?;
    let branch = match &talk.thread {
        Some(of) => {
            let items = crate::native::talk::items_now(ctx.s, &of.chat, &bot.id)?;
            let of = ThreadOf::opened(&of.chat, of.at, &of.seat, &items);
            Some((of, items))
        }
        None => None,
    };
    let kept = branch.as_ref().and_then(|(of, items)| {
        let found = thread_on(&threads, of, items).map(|thread| thread.id.clone());
        found.or_else(|| crate::own::branch(&of.chat, of.at))
    });
    let mut out = crate::native::conversation(
        ctx.s,
        &bot.id,
        kept.or(talk.id),
        talk.workspace.as_deref(),
        talk.routine.as_deref(),
    )?;
    if let Some(of) = &talk.thread {
        out["gone"] = json!(out["gone"] == true || crate::native::talk::bot_gone(ctx.s, &of.chat)?);
    }
    out["face"] = match out["gone"] == true {
        true => ctx.gone_bot_face(),
        false => ctx.bot_face(bot),
    };
    out["bubbles"] = bubbles(ctx, bot)?;
    out["calls"] = calls(ctx, out["workspace"].as_str())?;
    if let Some(space) = out["workspace"].as_str().and_then(|id| ctx.space(id)) {
        out["place"] = super::space_look(space);
    }
    if let Some((of, items)) = &branch {
        out["thread"] = json!(of);
        out["thread"]["seat"] = json!(roots::seat_keys(items).get(of.at));
        let root = items.get(of.at).and_then(|item| item["t"].as_str());
        out["root"] = json!(root.unwrap_or_default());
    }
    if let (Some(until), Some(items)) = (talk.until, out["history"].as_array_mut()) {
        items.truncate(until);
        out["live"] = json!(true);
    }
    let now = now_ms();
    let mut last = None;
    let mut rows = Vec::new();
    let mut tools: Option<(usize, Vec<Value>)> = None;
    let said = out["history"].as_array().cloned().unwrap_or_default();
    let open = open_choices(&said);
    let seats = roots::seat_keys(&said);
    let own = out["id"].as_str().unwrap_or_default().to_owned();
    for (at, turn) in said.iter().enumerate() {
        let body = turn["said"]
            .as_str()
            .or(turn["t"].as_str())
            .unwrap_or_default();
        let time = turn["at"].as_i64();
        if turn["k"] == "tool" {
            if let Some((_, run)) = &mut tools {
                run.push(turn.clone());
                last = time.or(last);
                continue;
            }
        } else if let Some((from, run)) = tools.take() {
            rows.push(tool_row(from, &run));
        }
        if let Some(at) = time {
            if chat_time_break(last, at) {
                rows.push(json!({"kind":"time","text":format_chat_time(at, now)}));
            }
            last = Some(at);
        }
        if turn["k"] == "tool" {
            tools = Some((at, vec![turn.clone()]));
            continue;
        }
        if turn["k"] == "choices" {
            if follows_reply(&said, at) {
                rows.push(choices(&said, at, open == Some(at)));
            }
            continue;
        }
        if let Some(mut row) = beyond_words(ctx, at, turn) {
            if row["kind"] == "files" {
                row["seat"] = json!(seats[at]);
            }
            rows.push(row);
            continue;
        }
        let mine = turn["k"] == "user";
        if mine && turn["said"].is_string() {
            rows.push(json!({"kind":"note","text":body}));
            continue;
        }
        let mut row = json!({
            "kind":if mine { "me" } else { "bot" },"at":at,"seat":seats[at],"text":body,
            "prose":prose::blocks(ctx, body),"reactions":chips(turn, &bot.name)
        });
        let of = ThreadOf::new(&own, at);
        row["thread"] = json!(thread_on(&threads, &of, &said).map(|t| json!({
            "text": thread_replies_label(t.replies),
            "time": format_chat_time(t.updated, now),
            "failed": t.failed,
        })));
        if mine {
            row["from"] = turn["from"].clone();
            if turn["un"] == true {
                row["wait"] = json!({"icon":"circle-alert","text":say!("未送信"),"acts":[]});
            }
            row["edited"] = json!(turn["ed"] == true);
        } else {
            row["model"] = turn["model"].clone();
            row["elapsed"] = json!(turn["elapsed"].as_i64().and_then(chat_elapsed_label));
        }
        let ran = turn["did"].as_array().is_some_and(|did| !did.is_empty());
        if !(ran && body.trim().is_empty()) {
            rows.push(row);
        }
        match turn["did"].as_array().map(Vec::as_slice) {
            Some([]) => rows.push(json!({"kind":"note","text":say!("拒否しました")})),
            Some(did) => {
                let done = did.iter().map(|text| json!({"t":text,"s":"done"}));
                rows.push(tool_row(at, &done.collect::<Vec<_>>()));
            }
            None => {}
        }
    }
    if let Some((from, run)) = tools {
        rows.push(tool_row(from, &run));
    }
    offer_again(&mut rows, &said);
    out["stamp"] = json!(if chat_time_break(last, now) {
        format_chat_time(now, now)
    } else {
        String::new()
    });
    out["rows"] = json!(rows);
    let id = out["id"].as_str().unwrap_or_default();
    out["unread"] = json!(ctx.s.unread_chat_notices(id)?);
    Ok(out)
}

fn offer_again(rows: &mut [Value], said: &[Value]) {
    let ended = said.last().and_then(|turn| turn["k"].as_str());
    if !matches!(ended, Some("error" | "notice")) {
        return;
    }
    if let Some(row) = rows.last_mut() {
        if matches!(row["kind"].as_str(), Some("error" | "note")) {
            row["again"] = json!(true);
            let error = said.last().and_then(|turn| turn["t"].as_str());
            let agent =
                error.and_then(|t| malakt_ai::provider::signed_out_agent(malakt_ai::brief(t)));
            if let Some(agent) = agent {
                row["signIn"] = json!(agent.id);
            }
        }
    }
}

fn thread_on<'a>(
    threads: &'a [ThreadInfo],
    of: &ThreadOf,
    items: &[Value],
) -> Option<&'a ThreadInfo> {
    let mut threads = threads.iter().filter(|thread| thread.of.chat == of.chat);
    threads.find(|thread| thread.of.clone().seated_in(items) == *of)
}

fn chips(turn: &Value, bot: &str) -> Vec<Value> {
    let list = turn["r"].as_array().map(Vec::as_slice).unwrap_or_default();
    let by = |emoji: &Value, bot: bool| {
        list.iter()
            .any(|r| r["e"] == *emoji && (r["bot"] == true) == bot)
    };
    let mut seen: Vec<&Value> = Vec::new();
    for emoji in list.iter().map(|r| &r["e"]).filter(|e| e.is_string()) {
        if !seen.contains(&emoji) {
            seen.push(emoji);
        }
    }
    seen.into_iter()
        .map(|emoji| {
            let (mine, theirs) = (by(emoji, false), by(emoji, true));
            let who = match (mine, theirs) {
                (true, true) => say!("あなたと {bot_name}", bot_name = bot),
                (true, false) => say!("あなた").to_owned(),
                _ => bot.to_owned(),
            };
            json!({"emoji":emoji,"mine":mine,"both":mine && theirs,"who":who})
        })
        .collect()
}

pub fn reactions(q: &str) -> Value {
    use malakt_core::reactions::{search, GROUPS};
    if !q.trim().is_empty() {
        return json!({"groups":[{"name":"","rows":search(q)}]});
    }
    let groups = GROUPS.iter();
    json!({"groups":groups.map(|(name, rows)| json!({"name":malakt_words::tell(name),"rows":rows})).collect::<Vec<_>>()})
}

fn list<'a>(turn: &'a Value, key: &str) -> &'a [Value] {
    turn[key].as_array().map(Vec::as_slice).unwrap_or_default()
}

fn follows_reply(said: &[Value], at: usize) -> bool {
    let before = at.checked_sub(1).and_then(|before| said.get(before));
    before.is_some_and(|before| {
        let text = before["t"].as_str().unwrap_or_default();
        before["k"] == "assistant" && !text.trim().is_empty()
    })
}

fn open_choices(said: &[Value]) -> Option<usize> {
    let at = said.iter().rposition(|turn| turn["k"] == "choices")?;
    let answers = |turn: &Value| matches!(turn["k"].as_str(), Some("user" | "refs" | "files"));
    (follows_reply(said, at) && !said[at..].iter().any(answers)).then_some(at)
}

fn choices(said: &[Value], at: usize, open: bool) -> Value {
    let picked = said[at..].iter().find(|turn| turn["k"] == "user");
    let options = list(&said[at], "c").iter();
    let options =
        options.map(|text| json!({"text":text,"on":picked.is_some_and(|p| p["t"] == *text)}));
    json!({"kind":"choices","at":at,"open":open,"options":options.collect::<Vec<_>>()})
}

fn tool_row(at: usize, run: &[Value]) -> Value {
    let ends = |side: usize| {
        run.iter()
            .filter_map(move |turn| turn["span"][side].as_i64())
    };
    let took = ends(1).max().zip(ends(0).min());
    let rows: Vec<Value> = run
        .iter()
        .map(|turn| {
            let state = turn["s"].as_str().unwrap_or("done");
            let detail = match state {
                "failed" => turn["d"].clone(),
                "denied" => json!(say!("拒否しました")),
                _ => Value::Null,
            };
            json!({"text":turn["t"],"state":state,"detail":detail})
        })
        .collect();
    json!({
        "kind":"tools","at":at,"text":say!("ツール {n} 件", n = run.len()),
        "failed":rows.iter().any(|row| row["state"] != "done"),
        "time":took.and_then(|(end, start)| chat_elapsed_label(end - start)),"rows":rows
    })
}

fn sent_ref(s: &Store, turn: &Value) -> Value {
    let id = turn["id"].as_str().unwrap_or_default();
    let name = turn["name"].as_str().unwrap_or_default();
    let (gone, icon, go) = match turn["kind"].as_str() {
        Some("workspace") => {
            let space = s.workspace(id).ok().map(|w| super::space_look(&w));
            let icon = space
                .as_ref()
                .map_or(json!("folder"), |look| look["icon"].clone());
            let mut chip = json!({"name":name,"icon":icon});
            match space {
                Some(look) => {
                    chip["tint"] = look["tint"].clone();
                    chip["go"] = json!({"go":"list","scope":id});
                }
                None => {
                    chip["gone"] = json!(say!("ワークスペース「{name}」は削除されています", name))
                }
            }
            return chip;
        }
        Some("comment") => {
            let task = s.comment(id).ok().map(|comment| comment.task_id);
            let go = task.map(|task| json!({"go":"task","id":task,"comment":id}));
            (
                say!("コメント「{name}」は削除されています", name),
                "message-square",
                go,
            )
        }
        _ => {
            let go = s.task(id).ok().map(|_| json!({"go":"task","id":id}));
            (
                say!("タスク「{name}」は削除されています", name),
                "list-todo",
                go,
            )
        }
    };
    let gone = go.is_none().then_some(gone);
    json!({"name":name,"icon":icon,"go":go,"gone":gone})
}

pub fn cli_name(run: &Value) -> &str {
    let key = run["cli"].as_str().unwrap_or_default();
    malakt_ai::cli::Cli::from_key(key).map_or(key, |cli| cli.label())
}

pub fn resume_command(run: &Value) -> Option<String> {
    let run: AgentRun = serde_json::from_value(run.clone()).ok()?;
    crate::native::ties()?.resume_command(&run)
}

fn agents(ctx: &Ctx<'_>, at: usize, jobs: &[Value]) -> Value {
    let failed = jobs.iter().filter(|job| job["s"] != "done").count();
    let rows: Vec<Value> = jobs
        .iter()
        .map(|job| {
            let done = job["s"] == "done";
            let span = |side: usize| job["span"][side].as_i64();
            let took = span(1).zip(span(0)).map(|(end, start)| end - start);
            let task = json!({"kind":"task","id":job["task"],"name":job["t"]});
            let mut row = sent_ref(ctx.s, &task);
            row["state"] = json!(if done { "done" } else { "failed" });
            row["detail"] = if done { Value::Null } else { job["d"].clone() };
            row["time"] = json!(took.and_then(chat_elapsed_label));
            row
        })
        .collect();
    json!({
        "kind":"agents","at":at,"text":say!("エージェント {settled} / {total}", settled = rows.len(), total = rows.len()),
        "note":if failed > 0 { say!("失敗 {n}", n = failed) } else { String::new() },
        "failed":failed > 0,"rows":rows
    })
}

fn beyond_words(ctx: &Ctx<'_>, at: usize, turn: &Value) -> Option<Value> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    Some(match turn["k"].as_str() {
        Some("user" | "assistant") => return None,
        Some("refs") => {
            let chips = list(turn, "refs").iter().map(|one| sent_ref(ctx.s, one));
            json!({"kind":"refs","at":at,"rows":chips.collect::<Vec<_>>()})
        }
        Some("files" | "made") => {
            let files = list(turn, "f").iter().enumerate().map(|(n, file)| {
                let name = text(&file["name"]);
                json!({"n":n,"icon":file_icon(&name),"name":name,"image":file["image"] == true})
            });
            let made = turn["k"] == "made";
            json!({"kind":"files","at":at,"made":made,"rows":files.collect::<Vec<_>>()})
        }
        Some("agent") => {
            json!({"kind":"agent","at":at,"name":cli_name(&turn["run"]),"run":turn["run"],
                "command":resume_command(&turn["run"])})
        }
        Some("talk") => {
            let (name, reply) = (cli_name(&turn["run"]), text(&turn["r"]));
            json!({
                "kind":"talk","at":at,"name":name,"title":say!("{name} の返事", name),
                "run":turn["run"],"command":resume_command(&turn["run"]),"asked":turn["p"],"prose":prose::blocks(ctx, &reply),"text":reply
            })
        }
        Some("agents") => agents(ctx, at, list(turn, "jobs")),
        Some("thread") => {
            let failed = turn["e"].is_string();
            let reply = text(if failed { &turn["e"] } else { &turn["reply"] });
            let blocks = if failed {
                json!([])
            } else {
                prose::blocks(ctx, &reply)
            };
            json!({
                "kind":"thread","at":at,"title":say!("並列: {title}", title = text(&turn["t"])),
                "failed":failed,"time":turn["ms"].as_i64().and_then(chat_elapsed_label),
                "chat":turn["chat"],"bot":crate::native::talk::bot_of(ctx.s, &text(&turn["chat"])).ok(),"prose":blocks,"text":reply
            })
        }
        Some("error") => {
            json!({"kind":"error","at":at,"text":malakt_ai::brief(&text(&turn["t"]))})
        }
        _ => json!({"kind":"note","text":turn["t"]}),
    })
}

const READABLE: f32 = 4.5;

fn bubbles(ctx: &Ctx<'_>, bot: &AiBot) -> Result<Value> {
    let [light, dark] = super::look::tokens(ctx.s)?;
    let side = |tokens: &Value, dark: bool| {
        let read = |key: &str| tokens[key].as_str().and_then(Color::parse);
        let of = |speaker, fill: &str, text: &str| {
            let look = bot.bubbles().look(speaker, dark);
            (look != BubbleLook::default()).then(|| {
                let [page, ink, fill, text] = ["background", "foreground", fill, text]
                    .map(|key| read(key).unwrap_or(Color::BLACK));
                bubble(look, page, ink, fill, text)
            })
        };
        json!({
            "me":of(Speaker::Me, "primary.background", "primary.foreground"),
            "bot":of(Speaker::Bot, "secondary.background", "foreground")
        })
    };
    Ok(json!({"light":side(&light, false),"dark":side(&dark, true)}))
}

fn bubble(look: BubbleLook, page: Color, ink: Color, fill: Color, text: Color) -> Value {
    let rgb = |hex: u32| Color::parse(&format!("#{hex:06x}")).unwrap_or(Color::BLACK);
    let fill = look.fill.map_or(fill, rgb);
    let alpha = look.alpha.unwrap_or(1.).clamp(0., 1.);
    let solid = page.mix(fill, alpha);
    let best = |a: Color, b: Color| {
        if solid.contrast(a) >= solid.contrast(b) {
            a
        } else {
            b
        }
    };
    let themed = best(ink, page);
    let text = match look.text {
        Some(hex) => rgb(hex),
        None if look.fill.is_none() && look.alpha.is_none() => text,
        None if solid.contrast(themed) >= READABLE => themed,
        None => best(Color::BLACK, Color::WHITE),
    };
    json!({
        "fill":format!("{}{:02x}", fill.hex(), (alpha * 255.).round() as u8),"text":text.hex(),
        "border":look.border.map(|hex| rgb(hex).hex())
    })
}

pub fn artifacts(ctx: &Ctx<'_>, q: &str) -> Result<Value> {
    let all = ctx.s.artifacts()?;
    let rows: Vec<Value> = all
        .iter()
        .filter_map(|a| {
            let task = a.task_id.as_deref().and_then(|id| ctx.s.task(id).ok());
            let title = task.as_ref().map(|t| t.title.as_str());
            if !found_by(&a.title, title, q) {
                return None;
            }
            let mut meta = vec![a.kind.label().to_owned()];
            meta.extend(task.map(|t| t.title));
            meta.push(malakt_core::view::format_relative(a.updated_at, now_ms()));
            Some(json!({"id":a.id,"title":a.title,"icon":a.kind.icon(),"meta":meta.join("　")}))
        })
        .collect();
    let kinds = Kind::ALL.map(|k| json!({"id":k.as_str(),"name":k.label(),"icon":k.icon()}));
    let empty = match all.is_empty() {
        true => say!("アーティファクトはまだありません。").to_string(),
        false => String::new(),
    };
    Ok(json!({"rows":rows,"kinds":kinds,"empty":empty}))
}
