use anyhow::Result;
use malakt_core::{
    artifact::Kind,
    bots::{AiBot, BubbleLook, Speaker},
    now_ms,
    palette::Color,
    view::{chat_elapsed_label, chat_time_break, format_chat_time},
    Id,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{prose, Ctx};

#[derive(Deserialize)]
pub struct Talk {
    bot: Id,
    id: Option<Id>,
    workspace: Option<Id>,
    routine: Option<Id>,
}

pub fn talk(ctx: &Ctx<'_>, talk: Talk) -> Result<Value> {
    let bot = match ctx.bots.iter().find(|b| b.id == talk.bot) {
        Some(bot) => bot,
        None => &ctx.s.main_ai_bot()?,
    };
    let mut out = crate::native::conversation(
        ctx.s,
        &bot.id,
        talk.id,
        talk.workspace.as_deref(),
        talk.routine.as_deref(),
    )?;
    out["face"] = ctx.bot_face(bot);
    out["bubbles"] = bubbles(ctx, bot)?;
    if let Some(space) = out["workspace"].as_str().and_then(|id| ctx.space(id)) {
        out["place"] = super::space_look(space);
    }
    let now = now_ms();
    let mut last = None;
    let mut rows = Vec::new();
    let mut tools: Option<(usize, Vec<Value>)> = None;
    for (at, turn) in out["history"].as_array().into_iter().flatten().enumerate() {
        let body = turn["said"]
            .as_str()
            .or(turn["t"].as_str())
            .unwrap_or_default();
        let time = turn["at"].as_i64();
        if turn["k"] == "tool" {
            if let Some((_, run)) = &mut tools {
                run.push(used(turn));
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
            tools = Some((at, vec![used(turn)]));
            continue;
        }
        if let Some(row) = beyond_words(ctx, at, turn) {
            rows.push(row);
            continue;
        }
        let mine = turn["k"] == "user";
        if mine && turn["said"].is_string() {
            rows.push(json!({"kind":"note","text":body}));
            continue;
        }
        let mut row = json!({
            "kind":if mine { "me" } else { "bot" },"at":at,"text":body,
            "prose":prose::blocks(ctx, body),"reactions":chips(turn, &bot.name)
        });
        if !mine {
            row["model"] = turn["model"].clone();
            row["elapsed"] = json!(turn["elapsed"].as_i64().and_then(chat_elapsed_label));
        }
        let ran = turn["did"].as_array().is_some_and(|did| !did.is_empty());
        if !(ran && body.trim().is_empty()) {
            rows.push(row);
        }
        match turn["did"].as_array().map(Vec::as_slice) {
            Some([]) => rows.push(json!({"kind":"note","text":"拒否しました"})),
            Some(did) => rows.push(tool_row(at, did)),
            None => {}
        }
    }
    if let Some((from, run)) = tools {
        rows.push(tool_row(from, &run));
    }
    out["stamp"] = json!(if chat_time_break(last, now) {
        format_chat_time(now, now)
    } else {
        String::new()
    });
    out["rows"] = json!(rows);
    Ok(out)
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
                (true, true) => format!("あなたと {bot}"),
                (true, false) => "あなた".to_owned(),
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
    json!({"groups":groups.map(|(name, rows)| json!({"name":name,"rows":rows})).collect::<Vec<_>>()})
}

fn card(at: usize, text: String, rows: &[Value]) -> Value {
    json!({"kind":"tools","at":at,"text":text,"rows":rows})
}

fn tool_row(at: usize, run: &[Value]) -> Value {
    card(at, format!("ツール {} 件", run.len()), run)
}

fn used(turn: &Value) -> Value {
    match turn["d"].as_str().filter(|_| turn["s"] == "failed") {
        Some(why) => json!(format!("{}: {why}", turn["t"].as_str().unwrap_or_default())),
        None => turn["t"].clone(),
    }
}

fn beyond_words(ctx: &Ctx<'_>, at: usize, turn: &Value) -> Option<Value> {
    let list = |key: &str| turn[key].as_array().map(Vec::as_slice).unwrap_or_default();
    let sent = |key: &str| {
        let names: String = list(key)
            .iter()
            .map(|v| format!("「{}」", v["name"].as_str().unwrap_or_default()))
            .collect();
        json!({"kind":"me","at":at,"prose":prose::blocks(ctx, &names),"text":names})
    };
    let agent = || {
        let part = |key: &str| turn["run"][key].as_str().unwrap_or_default();
        format!("{} の会話: {}", part("cli"), part("id"))
    };
    Some(match turn["k"].as_str() {
        Some("user" | "assistant") => return None,
        Some("refs") => sent("refs"),
        Some("files") => sent("f"),
        Some("choices") => {
            let options: Vec<&str> = list("c").iter().filter_map(Value::as_str).collect();
            json!({"kind":"note","text":options.join(" / ")})
        }
        Some("agent") => card(at, agent(), &[]),
        Some("talk") => card(at, agent(), &[turn["p"].clone(), turn["r"].clone()]),
        Some("agents") => {
            let jobs: Vec<Value> = list("jobs").iter().map(|job| job["t"].clone()).collect();
            let text = format!("エージェントに並列で頼んだ作業: {} 件", jobs.len());
            card(at, text, &jobs)
        }
        Some("thread") => {
            let said = if turn["e"].is_string() {
                &turn["e"]
            } else {
                &turn["reply"]
            };
            let title = turn["t"].as_str().unwrap_or_default().to_owned();
            card(at, title, std::slice::from_ref(said))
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

pub fn artifacts(ctx: &Ctx<'_>) -> Result<Value> {
    let rows: Vec<Value> = ctx
        .s
        .artifacts()?
        .iter()
        .map(|a| {
            let task = a.task_id.as_deref().and_then(|id| ctx.s.task(id).ok());
            let mut meta = vec![a.kind.label().to_owned()];
            meta.extend(task.map(|t| t.title));
            meta.push(malakt_core::view::format_relative(a.updated_at, now_ms()));
            json!({"id":a.id,"title":a.title,"icon":a.kind.icon(),"meta":meta.join(" · ")})
        })
        .collect();
    let kinds = Kind::ALL.map(|k| json!({"id":k.as_str(),"name":k.label(),"icon":k.icon()}));
    Ok(json!({"rows":rows,"kinds":kinds,"empty":"アーティファクトはまだありません。"}))
}
