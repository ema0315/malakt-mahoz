use malakt_core::{
    artifact, attachmentlink, commentlink, markdown, mention, prose, tasklink, wslink,
};
use serde_json::{json, Value};

use super::{person_face, space_look, Ctx};

pub fn blocks(ctx: &Ctx<'_>, text: &str) -> Value {
    let picks: Vec<(String, String)> = ctx
        .people
        .iter()
        .map(|p| (p.name.clone(), p.id.clone()))
        .chain(
            ctx.bots
                .iter()
                .map(|b| (b.name.clone(), format!("bot/{}", b.id))),
        )
        .collect();
    let names: Vec<&str> = picks.iter().map(|(name, _)| name.as_str()).collect();
    let text = markdown::with_mentions(text, &names, &|at| {
        format!("{}{}", mention::PREFIX, picks[at].1)
    });
    let mut blocks = json!(prose::blocks(&text));
    dress(ctx, &mut blocks);
    blocks
}

fn dress(ctx: &Ctx<'_>, value: &mut Value) {
    match value {
        Value::Array(list) => {
            for value in list {
                dress(ctx, value);
            }
        }
        Value::Object(fields) => {
            if let (Some(Value::String(url)), Some(Value::String(text))) =
                (fields.get("u"), fields.get("t"))
            {
                if let Some(chip) = chip(ctx, url, text) {
                    fields.insert("chip".into(), chip);
                }
                return;
            }
            if fields.get("k") == Some(&json!("image")) {
                if let Some(id) = fields
                    .get("url")
                    .and_then(Value::as_str)
                    .and_then(attachmentlink::id_of)
                    .map(str::to_owned)
                {
                    fields.insert("file".into(), json!(id));
                }
                return;
            }
            for value in fields.values_mut() {
                dress(ctx, value);
            }
        }
        _ => {}
    }
}

fn chip(ctx: &Ctx<'_>, url: &str, text: &str) -> Option<Value> {
    if let Some(who) = url.strip_prefix(mention::PREFIX) {
        let face = match who.strip_prefix("bot/") {
            Some(id) => ctx.bot_face(ctx.bots.iter().find(|b| b.id == id)?),
            None => person_face(text.trim_start_matches('@')),
        };
        return Some(json!({"text":text,"face":face}));
    }
    if let Some(id) = commentlink::id_of(url) {
        let comment = ctx.s.comment(id).ok()?;
        let title = ctx.s.task(&comment.task_id).ok()?.title;
        return Some(json!({
            "text":title,"icon":"message-square",
            "go":{"go":"task","id":comment.task_id,"comment":id}
        }));
    }
    if let Some(id) = tasklink::find(url).first() {
        let title = ctx.s.task(id).ok()?.title;
        return Some(json!({
            "text":title,"icon":"list-todo","go":{"go":"task","id":id}
        }));
    }
    if let Some(id) = wslink::find(url).first() {
        let space = space_look(ctx.space(id)?);
        return Some(json!({
            "text":space["name"],"icon":space["icon"],"tint":space["tint"],
            "go":{"go":"list","scope":id}
        }));
    }
    if let Some(id) = artifact::id_of(url) {
        let title = ctx.s.artifact_title(id).ok()??;
        return Some(json!({
            "text":title,"icon":"panels-top-left","go":{"go":"artifact","id":id}
        }));
    }
    if let Some(id) = attachmentlink::id_of(url) {
        let name = ctx.s.attachment(id).ok()?.name;
        return Some(json!({
            "text":name,"icon":"paperclip","go":{"go":"file","id":id,"name":name}
        }));
    }
    let shown = malakt_ai::link::shown(url);
    (text == url && shown.icon != "link")
        .then(|| json!({"text":shown.label,"icon":shown.icon,"go":{"go":"url","url":url}}))
}
