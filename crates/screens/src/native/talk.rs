use super::{pcs, seat};
use crate::own;
use anyhow::{ensure, Context, Result};
use malakt_ai::tools;
use malakt_core::chats::{self, key, ThreadInfo};
use malakt_core::{lock, new_id, reactions, roots, track::Tracked, Store};
use malakt_words::{mark, say, tell};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

pub mod attached;
pub mod layers;

pub fn commands(s: &Store) -> Result<bool> {
    Ok(!pcs::choice(s)?.pc.is_empty())
}

pub fn threads(s: &Store) -> Result<Vec<Value>> {
    Ok(chats::threads(s)?.iter().map(|t| json!(t)).collect())
}

pub fn items_now(s: &Store, chat: &str, bot: &str) -> Result<Vec<Value>> {
    match own::items(chat) {
        Some(items) => Ok(items),
        None => history(s, chat, bot),
    }
}

pub fn thread_items(s: &Store, of: &Value, bot: &str) -> Result<Vec<Value>> {
    let chat = of["chat"].as_str().unwrap_or_default();
    let mut items = items_now(s, chat, bot)?;
    let at = of["at"].as_u64().unwrap_or_default() as usize;
    items.truncate(at + 1);
    Ok(items)
}

pub fn thread_note(s: &Store, of: &Value, bot: &str) -> Result<String> {
    let items = thread_items(s, of, bot)?;
    let said = |item: &Value| {
        let text = item["t"].as_str().unwrap_or_default().to_owned();
        match item["k"].as_str() {
            Some("user") => Some((true, text)),
            Some("assistant") => Some((false, text)),
            _ => None,
        }
    };
    let (root, before) = items
        .split_last()
        .context(say!("スレッドの元の発言を読めませんでした"))?;
    let before: Vec<_> = before.iter().filter_map(said).collect();
    Ok(tools::thread_note(&before, said(root)))
}

pub const BOT_GONE: &str = mark!("bot が削除されました");

struct Holder {
    bot: String,
    gone: bool,
}

fn holder(
    s: &Store,
    chat: Option<&str>,
    bot: Option<&str>,
    threads: &[ThreadInfo],
) -> malakt_core::Result<Holder> {
    let bots = s.ai_bots()?;
    let there = |bot: &str| bots.iter().any(|one| one.id == bot);
    let held = |bot: &str, gone: bool| Holder {
        bot: bot.to_owned(),
        gone,
    };
    match bot.filter(|bot| !bot.is_empty()) {
        None => return Ok(held(&s.main_ai_bot()?.id, false)),
        Some(bot) if there(bot) => return Ok(held(bot, false)),
        Some(_) => {}
    }
    if let Some(thread) = threads.iter().find(|t| Some(t.id.as_str()) == chat) {
        let origin = chats::load(s, &thread.of.chat)?.unwrap_or_default();
        if let Some(bot) = origin["bot"].as_str().filter(|bot| there(bot)) {
            return Ok(held(bot, false));
        }
    }
    Ok(held(&s.main_ai_bot()?.id, true))
}

fn held(s: &Store, chat: &Value) -> malakt_core::Result<Holder> {
    holder(
        s,
        chat["id"].as_str(),
        chat["bot"].as_str(),
        &chats::threads(s)?,
    )
}

pub fn owner(s: &Store, chat: &Value) -> malakt_core::Result<String> {
    Ok(held(s, chat)?.bot)
}

pub fn bot_gone(s: &Store, chat: &str) -> Result<bool> {
    let saved = saved_chat(s, chat)?;
    Ok(!saved.is_null() && held(s, &saved)?.gone)
}

pub fn ensure_answered(s: &Store, asked: &Value) -> Result<()> {
    for chat in [&asked["id"], &asked["thread"]["chat"]] {
        if let Some(chat) = chat.as_str() {
            ensure!(!bot_gone(s, chat)?, tell(BOT_GONE));
        }
    }
    Ok(())
}

pub fn choose_bot(s: &mut Store, id: &str, bot: &str) -> Result<()> {
    lock::write_while_unlocked(s, |s| {
        let changed = || super::invalid(tell(CHANGED));
        let bot = s.ai_bot(bot)?.id;
        let mut chat = chats::load(s, id)?.ok_or_else(changed)?;
        if !held(s, &chat)?.gone || own::before(id).is_some() {
            return Err(changed());
        }
        chat["bot"] = json!(bot);
        chats::save(s, id, &chat)?;
        let mut all = chats::index(s)?;
        if let Some(row) = all.chats.iter_mut().find(|row| row.id == id) {
            row.bot = Some(bot);
        }
        chats::save_index(s, &all)
    })?;
    own::reread(id)
}

pub fn settle_owner(s: &mut Store, id: &str) -> Result<()> {
    let left = |s: &Store| -> malakt_core::Result<Option<Value>> {
        let Some(mut chat) = chats::load(s, id)? else {
            return Ok(None);
        };
        let now = held(s, &chat)?;
        let saved = chat["bot"].as_str().filter(|bot| !bot.is_empty());
        if now.gone || saved.is_none_or(|bot| bot == now.bot) {
            return Ok(None);
        }
        chat["bot"] = json!(now.bot);
        Ok(Some(chat))
    };
    if own::before(id).is_some() || left(s)?.is_none() {
        return Ok(());
    }
    lock::write_while_unlocked(s, |s| match left(s)? {
        Some(chat) => chats::save(s, id, &chat),
        None => Ok(()),
    })?;
    own::reread(id)
}

pub fn list(s: &Store) -> Result<Vec<Value>> {
    let rows = chats::index(s)?.chats.into_iter();
    rows.map(|c| {
        let held = holder(s, Some(&c.id), c.bot.as_deref(), &[])?;
        Ok(json!({"id":c.id,"bot":held.bot,"gone":held.gone,"title":c.title,"preview":c.preview,"updated":c.updated,"model":c.rest.get("model"),"elapsed":c.rest.get("elapsed")}))
    })
    .collect()
}

pub fn delete(s: &mut Store, id: &str, bot: &str, updated: i64) -> Result<()> {
    lock::write_while_unlocked(s, |s| {
        let invalid = || super::invalid(say!("会話が変更されました。履歴を開き直してください"));
        let all = chats::index(s).map_err(|_| invalid())?;
        let mut rows = all.chats.iter();
        let row = rows
            .find(|c| c.id == id && c.updated == updated)
            .ok_or_else(invalid)?;
        let held = holder(s, Some(id), row.bot.as_deref(), &[])?;
        if held.bot != bot && !(held.gone && bot.is_empty())
            || history(s, id, &held.bot).map_err(|_| invalid())?.is_empty()
        {
            return Err(invalid());
        }
        let gone = chats::delete(s, id)?;
        for id in std::iter::once(id).chain(gone.iter().map(|thread| &*thread.id)) {
            s.set_setting(&format!("mobile.acp.chat.{id}"), None)?;
        }
        Ok(())
    })?;
    own::delete(id)
}

pub fn history(s: &Store, id: &str, bot: &str) -> Result<Vec<Value>> {
    ensure!(
        id.len() == 26 && id.bytes().all(|b| b.is_ascii_alphanumeric()),
        say!("会話を開けません")
    );
    let Some(text) = s.setting(&key(id))? else {
        return Ok(Vec::new());
    };
    let data: Value = serde_json::from_str(&text)?;
    ensure!(
        data["id"] == id && owner(s, &data)? == bot,
        say!("会話を開けません")
    );
    let items = data["items"].as_array().context(say!("会話を開けません"))?;
    Ok(items.clone())
}

pub fn copy_file(
    s: &Store,
    id: &str,
    bot: &str,
    (at, n, seat): (Option<usize>, usize, &str),
    shelf: &str,
    to: &Path,
) -> Result<()> {
    let from = match at {
        None => attached::on_shelf(s, shelf)?,
        Some(at) => {
            let items = history(s, id, bot)?;
            let file = roots::seat_now(&items, at, seat).and_then(|at| items.get(at));
            let file = file.map(|item| &item["f"][n]).context(tell(CHANGED))?;
            let name = file["name"].as_str().unwrap_or_default();
            let from = attached::find(s, file);
            ensure!(
                from.is_file(),
                say!("「{name}」のファイルが見つかりません", name)
            );
            from
        }
    };
    let mut from = std::fs::File::open(from)?;
    std::io::copy(&mut from, &mut std::fs::File::create_new(to)?)?;
    Ok(())
}

pub fn heard(chat: &Value, items: &[Value]) -> String {
    let notes = chat["notes"].as_array().into_iter().flatten();
    let notes = notes.filter_map(|note| {
        let at = note["at"].as_u64()? as usize;
        let reply = items.get(at)?["t"].as_str()?;
        Some(reactions::note(reply, note["emoji"].as_str()?))
    });
    notes.collect::<Vec<_>>().join("\n")
}

pub fn bot_of(s: &Store, chat: &str) -> Result<Option<String>> {
    let saved = saved_chat(s, chat)?;
    Ok((!saved.is_null()).then(|| owner(s, &saved)).transpose()?)
}

pub fn saved_chat(s: &Store, id: &str) -> Result<Value> {
    Ok(chats::load(s, id)?.unwrap_or_default())
}

pub fn react(
    s: &mut Store,
    id: &str,
    bot: &str,
    (at, seat): (usize, &str),
    emoji: &str,
) -> Result<()> {
    lock::write_while_unlocked(s, |s| {
        let items = history(s, id, bot).map_err(|_| super::invalid(tell(CHANGED)))?;
        let at = roots::seat_now(&items, at, seat).ok_or_else(|| super::invalid(tell(CHANGED)))?;
        chats::react(s, id, at, emoji)
    })?;
    Ok(())
}

pub const CHANGED: &str = mark!("会話が変わりました。開き直してください");

pub fn open(
    s: &Store,
    bot: &str,
    id: Option<String>,
    workspace: Option<&str>,
    routine: Option<&str>,
) -> Result<Value> {
    let run = routine.map(|key| s.routine(key)).transpose()?;
    if let Some(run) = &run {
        ensure!(
            run.bot_id == bot && id.is_none(),
            say!("ルーティンを開き直してください")
        );
    }
    let workspace = match &run {
        Some(r) => r.workspace_id.as_deref(),
        None => workspace.filter(|v| !v.is_empty() && *v != "unfiled"),
    };
    let on = pcs::choice(s)?;
    let message = run.as_ref().map(|r| r.message(!on.pc.is_empty()));
    let shown = run.as_ref().map(|r| r.title());
    let due = run.as_ref().filter(|r| r.enabled);
    let due = due.map(|r| r.next_at.as_str());
    let id = id.unwrap_or_else(new_id);
    let actor = s.ai_bot(bot)?;
    let live = own::before(&id);
    let going = live.is_some();
    let items = match live {
        Some(items) => items,
        None => history(s, &id, bot)?,
    };
    let saved = saved_chat(s, &id)?;
    let gone = !saved.is_null() && held(s, &saved)?.gone;
    let noted = !gone && !heard(&saved, &items).is_empty();
    Ok(
        json!({"id":id,"bot":bot,"gone":gone,"look":layers::render(s,&actor),
        "routine":routine,"shown":shown,"due":due,"workspace":workspace,"history":items,"noted":noted,"live":going,"ai":seat::of_chat(&saved),
        "values":{"pc":on.pc,"pcShell":on.shell,"endpoint":"","model":"","token":"","policy":"false","include":"false","message":message.unwrap_or_default()}}),
    )
}

pub type Place = (Option<PathBuf>, String);

pub static TRACKED: Mutex<BTreeMap<Place, Tracked>> = Mutex::new(BTreeMap::new());

pub fn place(s: &Store, id: &str) -> Place {
    (s.path().map(Into::into), id.to_owned())
}

pub fn tracked() -> MutexGuard<'static, BTreeMap<Place, Tracked>> {
    TRACKED.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn remember(s: &Store, before: malakt_core::Task, after: malakt_core::Task) {
    let mut all = tracked();
    let before = match all.remove(&place(s, &before.id)) {
        Some(old) if old.after.updated_at == before.updated_at => old.before,
        _ => before,
    };
    all.insert(place(s, &after.id), Tracked { before, after });
}

pub fn tracked_label(s: &Store, task: &malakt_core::Task) -> Option<String> {
    tracked().get(&place(s, &task.id))?.label(task)
}

pub fn handed(s: &mut Store, id: &str, command: &str) -> Result<()> {
    ensure!(command == "undo", say!("操作を選んでください"));
    let kept = tracked().get(&place(s, id)).cloned();
    let Some(kept) = kept else {
        return Ok(());
    };
    lock::write_while_unlocked(s, |s| {
        let draft = kept.undone(&s.task(id)?);
        s.update_task(id, &draft)
    })?;
    tracked().remove(&place(s, id));
    Ok(())
}
