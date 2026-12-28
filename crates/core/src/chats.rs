use malakt_words::{mark, say, tell};
use std::borrow::Borrow;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::roots::Root;
use crate::{reactions, talks, Error, Result, Store};

pub const INDEX: &str = "ai.chats";
pub const THREADS: &str = "ai.threads";
pub const TITLE_CHARS: usize = 40;
pub const PREVIEW_CHARS: usize = 80;
pub const UNTITLED: &str = mark!("新しいチャット");

pub fn key(id: &str) -> String {
    format!("ai.chat.{id}")
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    #[serde(default, deserialize_with = "text_or_empty")]
    pub title: String,
    #[serde(default)]
    pub task: Option<String>,
    #[serde(default)]
    pub bot: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub updated: i64,
    #[serde(default, deserialize_with = "text_or_empty")]
    pub preview: String,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

fn text_or_empty<'de, D: serde::Deserializer<'de>>(
    from: D,
) -> std::result::Result<String, D::Error> {
    Ok(Option::deserialize(from)?.unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Index {
    #[serde(default)]
    pub current: Option<String>,
    #[serde(deserialize_with = "rows")]
    pub chats: Vec<Row>,
}

fn rows<'de, D: serde::Deserializer<'de>>(from: D) -> std::result::Result<Vec<Row>, D::Error> {
    let rows = Vec::<Value>::deserialize(from)?.into_iter();
    Ok(rows
        .filter_map(|row| serde_json::from_value(row).ok())
        .collect())
}

impl Index {
    pub fn touch(&mut self, new: Row) {
        let row = match self.chats.iter().position(|row| row.id == new.id) {
            Some(at) => {
                let mut row = self.chats.remove(at);
                row.updated = new.updated;
                row.preview = new.preview;
                row.rest.extend(new.rest);
                row
            }
            None => new,
        };
        self.chats.insert(0, row);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThreadOf {
    pub chat: String,
    pub at: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<Root>,
}

impl PartialEq for ThreadOf {
    fn eq(&self, other: &Self) -> bool {
        (&self.chat, self.at) == (&other.chat, other.at)
    }
}

impl Eq for ThreadOf {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadInfo {
    pub id: String,
    pub of: ThreadOf,
    pub bot: Option<String>,
    pub replies: usize,
    pub updated: i64,
    #[serde(default)]
    pub failed: bool,
}

pub fn load(store: &Store, id: &str) -> Result<Option<Value>> {
    let saved = store.setting(&key(id))?;
    Ok(saved.map(|text| serde_json::from_str(&text)).transpose()?)
}

pub fn save(store: &mut Store, id: &str, chat: &Value) -> Result<()> {
    store.set_setting(&key(id), Some(&chat.to_string()))
}

pub fn index(store: &Store) -> Result<Index> {
    let saved = store.setting(INDEX)?;
    let index = saved.map(|text| serde_json::from_str(&text)).transpose()?;
    Ok(index.unwrap_or_default())
}

pub fn usual(store: &Store, bot: &str) -> Result<Option<String>> {
    let main = store.main_ai_bot()?.id;
    let rows = index(store)?.chats.into_iter();
    let mut own = rows.filter(|row| row.comment.is_none());
    Ok(own
        .find(|row| row.bot.as_ref().unwrap_or(&main) == bot)
        .map(|row| row.id))
}

pub fn save_index(store: &mut Store, index: &Index) -> Result<()> {
    store.set_setting(INDEX, Some(&serde_json::to_string(index)?))
}

pub fn touch(store: &mut Store, row: Row) -> Result<()> {
    let mut done: Result<()> = Ok(());
    store.change_setting(INDEX, |now| {
        let index = match &now {
            Some(text) => serde_json::from_str(text),
            None => Ok(Index {
                current: Some(row.id.clone()),
                chats: Vec::new(),
            }),
        };
        let text = index.and_then(|mut index: Index| {
            index.touch(row);
            serde_json::to_string(&index)
        });
        match text {
            Ok(text) => Some(text),
            Err(why) => {
                done = Err(Error::Json(why));
                now
            }
        }
    })?;
    done
}

pub fn threads(store: &Store) -> Result<Vec<ThreadInfo>> {
    let saved = store.setting(THREADS)?;
    Ok(serde_json::from_str(saved.as_deref().unwrap_or("[]"))?)
}

pub fn save_threads(store: &mut Store, threads: &[ThreadInfo]) -> Result<()> {
    store.set_setting(THREADS, Some(&serde_json::to_string(threads)?))
}

pub fn put_thread(store: &mut Store, mut thread: ThreadInfo) -> Result<()> {
    let before = store.setting(THREADS)?;
    let mut all = threads(store)?;
    if let Some(at) = all.iter().position(|one| one.id == thread.id) {
        let known = all.remove(at).of;
        if known.root.is_some() {
            thread.of = known;
        }
    }
    all.push(thread);
    save_threads(store, &all)?;
    talks::seat_threads(store, before.as_deref())
}

pub fn delete(store: &mut Store, id: &str) -> Result<Vec<ThreadInfo>> {
    let mut all = index(store)?;
    let (gone, kept): (Vec<_>, Vec<_>) = threads(store)?.into_iter().partition(|t| t.of.chat == id);
    for thread in &gone {
        store.set_setting(&key(&thread.id), None)?;
    }
    if !gone.is_empty() {
        save_threads(store, &kept)?;
    }
    store.set_setting(&key(id), None)?;
    all.chats.retain(|row| row.id != id);
    if all.current.as_deref() == Some(id) {
        all.current = None;
    }
    save_index(store, &all)?;
    Ok(gone)
}

pub fn toggle_reaction(list: &mut Vec<Reaction>, emoji: &str) -> bool {
    let mine = Reaction {
        emoji: emoji.to_owned(),
        by_bot: false,
    };
    match list.iter().position(|one| *one == mine) {
        Some(at) => {
            list.remove(at);
            false
        }
        None => {
            list.push(mine);
            true
        }
    }
}

pub fn react_as_bot(list: &mut Vec<Reaction>, emoji: &str) {
    let own = Reaction {
        emoji: emoji.to_owned(),
        by_bot: true,
    };
    if !list.contains(&own) {
        list.push(own);
    }
}

pub fn rewritten<'a>(old: &str, text: &'a str) -> Option<&'a str> {
    let text = text.trim();
    (!text.is_empty() && text != old).then_some(text)
}

fn changed() -> Error {
    Error::Invalid(say!("会話が変わりました。開き直してください").into())
}

pub fn with_reactions<T>(item: &mut Value, change: impl FnOnce(&mut Vec<Reaction>) -> T) -> T {
    let mut marks = Marks::of(item);
    let done = change(&mut marks.reactions);
    if let Some(item) = item.as_object_mut() {
        item.remove("r");
    }
    marks.put(item);
    done
}

pub fn react(store: &mut Store, id: &str, at: usize, emoji: &str) -> Result<()> {
    if !reactions::is_reaction(emoji) {
        return Err(Error::Invalid(reactions::unknown(emoji)));
    }
    let mut chat = load(store, id)?.ok_or_else(changed)?;
    let item = chat["items"].get_mut(at).ok_or_else(changed)?;
    let reply = item["k"] == "assistant";
    if !reply && item["k"] != "user" {
        return Err(changed());
    }
    let added = with_reactions(item, |list| toggle_reaction(list, emoji));
    if reply {
        let mut notes = chat["notes"].as_array().cloned().unwrap_or_default();
        let note = json!({"at": at, "emoji": emoji});
        notes.retain(|one| *one != note);
        if added {
            notes.push(note);
        }
        chat["notes"] = notes.into();
    }
    save(store, id, &chat)
}

pub fn rewrite(store: &mut Store, id: &str, at: usize, text: &str) -> Result<Option<String>> {
    let mut chat = load(store, id)?.ok_or_else(changed)?;
    let item = chat["items"].get_mut(at).ok_or_else(changed)?;
    if item["k"] != "user" || item["from"].is_string() {
        return Err(changed());
    }
    let old = item["t"].as_str().unwrap_or_default().to_owned();
    let Some(text) = rewritten(&old, text) else {
        return Ok(None);
    };
    item["t"] = text.into();
    item["ed"] = true.into();
    save(store, id, &chat)?;
    Ok(Some(old))
}

pub fn clip(text: &str, max: usize) -> String {
    let mut left = text.chars();
    let mut out: String = left.by_ref().take(max).collect();
    if left.next().is_some() {
        out.push('…');
    }
    out
}

fn shown(item: &Value) -> &str {
    let said = item["said"].as_str().filter(|said| !said.is_empty());
    let text = said.or(item["t"].as_str());
    text.unwrap_or_default()
}

pub fn files_shown(files: &[Value]) -> Vec<Value> {
    let row = |(n, file): (usize, &Value)| {
        let name = file["name"].as_str().unwrap_or_default();
        json!({
            "n": n, "name": name, "icon": crate::view::file_icon(name),
            "image": file["image"] == true, "path": file["path"],
        })
    };
    files.iter().enumerate().map(row).collect()
}

pub fn title<T: Borrow<Value>>(items: impl IntoIterator<Item = T>) -> String {
    let mut file = None;
    for item in items {
        let item = item.borrow();
        if item["k"] == "user" && item["apart"] != true {
            return clip(shown(item).lines().next().unwrap_or_default(), TITLE_CHARS);
        }
        if file.is_none() && item["k"] == "files" {
            file = item["f"][0]["name"].as_str().map(str::to_owned);
        }
    }
    file.map_or(tell(UNTITLED).into(), |name| clip(&name, TITLE_CHARS))
}

pub fn matches(query: &str, texts: &[&str]) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty() || texts.iter().any(|t| t.to_lowercase().contains(&query))
}

pub fn preview<T: Borrow<Value>>(items: impl DoubleEndedIterator<Item = T>) -> String {
    let line = |item: T| {
        let item = item.borrow();
        let said = matches!(item["k"].as_str(), Some("user" | "assistant"));
        let mut lines = shown(item).lines().map(str::trim);
        let line = lines.find(|line| !line.is_empty());
        line.filter(|_| said && item["apart"] != true)
            .map(|line| clip(line, PREVIEW_CHARS))
    };
    items.rev().find_map(line).unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reaction {
    pub emoji: String,
    pub by_bot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Marks {
    pub at: Option<i64>,
    pub span: Option<(i64, i64)>,
    pub edited: bool,
    pub unread: bool,
    pub from: Option<String>,
    pub reactions: Vec<Reaction>,
}

impl Marks {
    pub fn of(item: &Value) -> Self {
        let reactions = item["r"].as_array().into_iter().flatten();
        Self {
            at: item["at"].as_i64(),
            span: item["span"][0].as_i64().zip(item["span"][1].as_i64()),
            edited: item["ed"] == true,
            unread: item["un"] == true,
            from: item["from"].as_str().map(str::to_owned),
            reactions: reactions
                .filter_map(|r| {
                    Some(Reaction {
                        emoji: r["e"].as_str()?.to_owned(),
                        by_bot: r["bot"] == true,
                    })
                })
                .collect(),
        }
    }

    pub fn put(&self, item: &mut Value) {
        if let Some(at) = self.at {
            item["at"] = at.into();
        }
        if let Some((start, end)) = self.span {
            item["span"] = json!([start, end]);
        }
        if self.edited {
            item["ed"] = true.into();
        }
        if self.unread {
            item["un"] = true.into();
        }
        if let Some(from) = &self.from {
            item["from"] = from.as_str().into();
        }
        if !self.reactions.is_empty() {
            let reactions = self.reactions.iter();
            item["r"] = reactions
                .map(|r| json!({"e": r.emoji, "bot": r.by_bot}))
                .collect();
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Call {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub args: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Raw {
    pub wire: Value,
    pub v: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "lowercase")]
pub enum Turn {
    User {
        #[serde(rename = "t", default, deserialize_with = "text_or_empty")]
        text: String,
    },
    Files {
        #[serde(default)]
        files: Vec<Value>,
    },
    Assistant {
        #[serde(rename = "t", default, deserialize_with = "text_or_empty")]
        text: String,
        #[serde(default)]
        calls: Vec<Call>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        raw: Option<Raw>,
    },
    Tool {
        #[serde(default)]
        id: String,
        #[serde(default)]
        name: String,
        #[serde(rename = "t", default, deserialize_with = "text_or_empty")]
        output: String,
        #[serde(rename = "e", default)]
        is_error: bool,
    },
}

pub fn turns(chat: &Value) -> impl Iterator<Item = Turn> + '_ {
    let turns = chat["turns"].as_array().into_iter().flatten();
    turns.filter_map(|turn| Turn::deserialize(turn).ok())
}

pub fn from_first_ask(turns: &[Turn]) -> &[Turn] {
    let asked = |turn: &Turn| matches!(turn, Turn::User { .. } | Turn::Files { .. });
    &turns[turns.iter().position(asked).unwrap_or(turns.len())..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_is_found_by_any_of_its_texts_without_regard_to_case() {
        assert!(matches(" ", &["q7xk"]));
        assert!(matches("XK2 ", &["m8", "q7xk2"]));
        assert!(!matches("k3", &["q7xk2", "m8"]));
    }

    fn store() -> Store {
        let mut store = Store::open_in_memory().unwrap();
        let chat = json!({"id": "q7xk2m", "ctx": 7, "items": [
            {"k": "user", "t": "吾輩は猫である。", "at": 1},
            {"k": "assistant", "t": "名前はまだ無い。", "at": 2},
            {"k": "tool", "t": "b8nq3v"},
            {"k": "user", "t": "どこで生れたか", "from": "t4hz9w"},
        ]});
        save(&mut store, "q7xk2m", &chat).unwrap();
        store
    }

    fn saved(store: &Store) -> Value {
        load(store, "q7xk2m").unwrap().unwrap()
    }

    #[test]
    fn files_are_listed_in_order_with_their_icons() {
        let files = [
            json!({"name": "q7xk2m.png", "path": "/t4hz9w/q7xk2m.png", "image": true}),
            json!({"name": "b8nq3v.txt"}),
        ];
        let shown = files_shown(&files);
        assert_eq!(
            shown[0],
            json!({"n": 0, "name": "q7xk2m.png", "icon": crate::view::file_icon("q7xk2m.png"),
                "image": true, "path": "/t4hz9w/q7xk2m.png"})
        );
        assert_eq!(
            (&shown[1]["n"], &shown[1]["image"], &shown[1]["path"]),
            (&json!(1), &json!(false), &Value::Null)
        );
    }

    #[test]
    fn the_same_reaction_again_takes_off_only_the_one_of_the_user() {
        let mut list = Vec::new();
        react_as_bot(&mut list, "👍");
        react_as_bot(&mut list, "👍");
        assert!(toggle_reaction(&mut list, "👍"));
        assert_eq!(
            list.iter().map(|r| r.by_bot).collect::<Vec<_>>(),
            [true, false]
        );
        assert!(!toggle_reaction(&mut list, "👍"));
        assert_eq!(list.iter().map(|r| r.by_bot).collect::<Vec<_>>(), [true]);
    }

    #[test]
    fn a_reaction_to_a_reply_is_saved_with_a_note_and_taken_off_with_it() {
        let mut store = store();
        let before = saved(&store);
        react(&mut store, "q7xk2m", 1, "🤔").unwrap();
        let chat = saved(&store);
        assert_eq!(chat["items"][1]["r"], json!([{"e": "🤔", "bot": false}]));
        assert_eq!(chat["notes"], json!([{"at": 1, "emoji": "🤔"}]));
        react(&mut store, "q7xk2m", 1, "🤔").unwrap();
        let chat = saved(&store);
        assert_eq!(chat["items"], before["items"]);
        assert_eq!(chat["notes"], json!([]));
    }

    #[test]
    fn a_reaction_to_what_the_user_said_leaves_no_note() {
        let mut store = store();
        react(&mut store, "q7xk2m", 0, "🎉").unwrap();
        let chat = saved(&store);
        assert_eq!(chat["items"][0]["r"], json!([{"e": "🎉", "bot": false}]));
        assert_eq!(chat.get("notes"), None);
    }

    #[test]
    fn a_reaction_to_a_message_from_another_bot_stays_on_that_message() {
        let mut store = store();
        let before = saved(&store);
        react(&mut store, "q7xk2m", 3, "👍").unwrap();
        let chat = saved(&store);
        let (items, old) = (chat["items"].as_array().unwrap(), &before["items"]);
        assert_eq!(items[3]["r"], json!([{"e": "👍", "bot": false}]));
        assert_eq!(items[..3], old.as_array().unwrap()[..3]);
    }

    #[test]
    fn a_rewritten_message_is_marked_and_tells_the_old_words() {
        let mut store = store();
        let old = rewrite(&mut store, "q7xk2m", 0, " 名前はまだ無い。\n").unwrap();
        assert_eq!(old.as_deref(), Some("吾輩は猫である。"));
        let chat = saved(&store);
        let item = json!({"k": "user", "t": "名前はまだ無い。", "at": 1, "ed": true});
        assert_eq!((&chat["items"][0], &chat["ctx"]), (&item, &json!(7)));
    }

    #[test]
    fn the_same_or_no_words_change_nothing() {
        let mut store = store();
        let before = saved(&store);
        for text in ["吾輩は猫である。 ", " "] {
            assert_eq!(rewrite(&mut store, "q7xk2m", 0, text).unwrap(), None);
        }
        assert_eq!(saved(&store), before);
    }

    #[test]
    fn rewriting_a_message_keeps_the_others() {
        let mut store = store();
        let before = saved(&store);
        rewrite(&mut store, "q7xk2m", 0, "とんと見当がつかぬ").unwrap();
        let chat = saved(&store);
        let (items, old) = (chat["items"].as_array().unwrap(), &before["items"]);
        assert_eq!(items[0]["t"], "とんと見当がつかぬ");
        assert_eq!(items[1..], old.as_array().unwrap()[1..]);
    }

    #[test]
    fn a_chat_of_only_files_is_titled_after_the_first_of_them() {
        let files = |name: &str| json!({"k": "files", "f": [{"name": name}]});
        assert_eq!(
            title([files("q7xk2m.png"), files("t4hz9w.png")]),
            "q7xk2m.png"
        );
    }
}
