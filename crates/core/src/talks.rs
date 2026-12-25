use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use crate::chats::{self, Index, Row, ThreadInfo, INDEX, THREADS};
use crate::handover::PC;
use crate::{roots, Result, Store};

const CHAT: &str = "ai.chat.";
const MARKS: [&str; 3] = ["r", "un", "ed"];
const WOVEN: [&str; 3] = ["items", "turns", "notes"];

pub type Moved = HashMap<String, Vec<usize>>;

#[derive(Debug, Default)]
pub struct Merged {
    pub text: Option<String>,
    pub moved: Vec<usize>,
}

struct Woven {
    rows: Vec<Value>,
    now: Vec<usize>,
    mine: Vec<usize>,
}

pub fn is_talk(key: &str) -> bool {
    key == INDEX || key == THREADS || key.starts_with(CHAT)
}

fn read(text: Option<&str>) -> Option<Value> {
    match text {
        Some(text) => serde_json::from_str(text).ok(),
        None => Some(Value::Null),
    }
}

fn rows(of: &Value) -> &[Value] {
    of.as_array().map_or(&[], Vec::as_slice)
}

fn pick(was: Option<&Value>, now: Option<&Value>, mine: Option<&Value>) -> Option<Value> {
    if mine == was { now } else { mine }.cloned()
}

fn fields(was: &Value, now: &Value, mine: &Value, skip: &[&str]) -> Value {
    let of = |value: &Value| value.as_object().cloned().unwrap_or_default();
    let (was, now, mine) = (of(was), of(now), of(mine));
    let mut all = now.clone();
    for key in was.keys().chain(mine.keys()) {
        if skip.contains(&key.as_str()) {
            continue;
        }
        match pick(was.get(key), now.get(key), mine.get(key)) {
            Some(value) => all.insert(key.clone(), value),
            None => all.remove(key),
        };
    }
    Value::Object(all)
}

fn listed(was: &Value, now: &Value, mine: &Value) -> Vec<Value> {
    let find = |all: &Value, id: &Value| rows(all).iter().find(|row| row["id"] == *id).cloned();
    let mut ids: Vec<&Value> = Vec::new();
    for row in rows(now).iter().chain(rows(mine)) {
        if !ids.contains(&&row["id"]) {
            ids.push(&row["id"]);
        }
    }
    let one = |id: &Value| {
        let (was, now, mine) = (find(was, id), find(now, id), find(mine, id));
        if now == was || mine == was {
            return pick(was.as_ref(), now.as_ref(), mine.as_ref());
        }
        let updated = |row: &Value| row["updated"].as_i64();
        match (now, mine) {
            (Some(now), Some(mine)) if updated(&now) > updated(&mine) => Some(now),
            (now, mine) => mine.or(now),
        }
    };
    ids.into_iter().filter_map(one).collect()
}

fn at_home(threads: &Value, now: &Value) -> Value {
    let mut threads = threads.clone();
    for thread in threads.as_array_mut().into_iter().flatten() {
        let known = rows(now).iter().find(|one| one["id"] == thread["id"]);
        if let Some(known) = known.filter(|one| one["of"]["root"].is_object()) {
            thread["of"] = known["of"].clone();
        }
    }
    threads
}

pub fn same_item(item: &Value) -> String {
    if item["k"] == "user" && item["at"].is_i64() {
        return format!("user {}", item["at"]);
    }
    let mut item = item.clone();
    if let Some(item) = item.as_object_mut() {
        for mark in MARKS {
            item.remove(mark);
        }
    }
    item.to_string()
}

fn begins(row: Option<&Value>) -> bool {
    row.is_some_and(|row| matches!(row["k"].as_str(), Some("user" | "files" | "refs")))
}

fn seats_of(was: &[String], side: &[String]) -> Vec<Option<usize>> {
    let mut next = 0;
    was.iter()
        .map(|id| {
            let at = next + side[next..].iter().position(|one| one == id)?;
            next = at + 1;
            Some(at)
        })
        .collect()
}

fn weave(was: &[Value], now: &[Value], mine: &[Value], same: fn(&Value) -> String) -> Woven {
    let ids = |side: &[Value]| side.iter().map(same).collect::<Vec<_>>();
    let old = ids(was);
    let (in_now, in_mine) = (seats_of(&old, &ids(now)), seats_of(&old, &ids(mine)));
    let mut all = Woven {
        rows: Vec::new(),
        now: vec![0; now.len()],
        mine: vec![0; mine.len()],
    };
    let (mut now_at, mut mine_at) = (0, 0);
    for at in 0..=was.len() {
        let until = |seats: &[Option<usize>], from: usize, len: usize| match seats.get(at) {
            Some(Some(seat)) => *seat,
            Some(None) => from,
            None => len,
        };
        let new_now = now_at..until(&in_now, now_at, now.len());
        let new_mine = mine_at..until(&in_mine, mine_at, mine.len());
        (now_at, mine_at) = (new_now.end, new_mine.end);
        let mine_goes_on =
            !begins(mine.get(new_mine.start)) && begins(now.get(new_now.start)) && at == was.len();
        for own in [mine_goes_on, !mine_goes_on] {
            let (side, new) = match own {
                true => (mine, new_mine.clone()),
                false => (now, new_now.clone()),
            };
            for from in new {
                let to = all.rows.len();
                match own {
                    true => all.mine[from] = to,
                    false => all.now[from] = to,
                }
                all.rows.push(side[from].clone());
            }
        }
        let Some(old) = was.get(at) else {
            break;
        };
        let to = all.rows.len();
        if let Some(seat) = in_now[at] {
            (all.now[seat], now_at) = (to, seat + 1);
        }
        if let Some(seat) = in_mine[at] {
            (all.mine[seat], mine_at) = (to, seat + 1);
        }
        if let (Some(a), Some(b)) = (in_now[at], in_mine[at]) {
            all.rows.push(fields(old, &now[a], &mine[b], &[]));
        }
    }
    all
}

fn notes(was: &Value, now: &Value, mine: &Value, items: &Woven) -> Vec<Value> {
    let (was, now, mine) = (rows(was), rows(now), rows(mine));
    let place = |note: &Value, to: &[usize]| {
        let mut note = note.clone();
        let at = note["at"].as_u64().and_then(|at| to.get(at as usize));
        if let Some(at) = at {
            note["at"] = json!(at);
        }
        note
    };
    let stays = |note: &&Value, other: &[Value]| !was.contains(note) || other.contains(note);
    let mut all: Vec<Value> = Vec::new();
    let from_now = now.iter().filter(|note| stays(note, mine));
    let from_mine = mine.iter().filter(|note| stays(note, now));
    let from_now = from_now.map(|note| place(note, &items.now));
    for note in from_now.chain(from_mine.map(|note| place(note, &items.mine))) {
        if !all.contains(&note) {
            all.push(note);
        }
    }
    all
}

fn chat(was: &Value, now: &Value, mine: &Value) -> (Value, Vec<usize>) {
    let mut all = fields(was, now, mine, &WOVEN);
    let of = |key: &str| (rows(&was[key]), rows(&now[key]), rows(&mine[key]));
    let (a, b, c) = of("items");
    let items = weave(a, b, c, same_item);
    let (a, b, c) = of("turns");
    let turns = weave(a, b, c, Value::to_string);
    let notes = notes(&was["notes"], &now["notes"], &mine["notes"], &items);
    all["items"] = items.rows.into();
    all["turns"] = turns.rows.into();
    if let Some(all) = all.as_object_mut() {
        all.remove("notes");
        if !notes.is_empty() {
            all.insert("notes".into(), notes.into());
        }
    }
    (all, items.mine)
}

pub fn merged(key: &str, was: Option<&str>, now: Option<&str>, mine: Option<&str>) -> Merged {
    let only = |text: Option<&str>| Merged {
        text: text.map(str::to_owned),
        moved: Vec::new(),
    };
    if now == was || now == mine || now.is_none() {
        return only(mine);
    }
    if mine == was || mine.is_none() {
        return only(now);
    }
    let (Some(was), Some(now), Some(mine)) = (read(was), read(now), read(mine)) else {
        return only(mine);
    };
    let (all, moved) = match key {
        THREADS => {
            let (was, mine) = (at_home(&was, &now), at_home(&mine, &now));
            (listed(&was, &now, &mine).into(), Vec::new())
        }
        INDEX => {
            let mut rows = listed(&was["chats"], &now["chats"], &mine["chats"]);
            rows.sort_by_key(|row| Reverse(row["updated"].as_i64()));
            (
                json!({"current": now["current"], "chats": rows}),
                Vec::new(),
            )
        }
        _ => chat(&was, &now, &mine),
    };
    Merged {
        text: Some(all.to_string()),
        moved,
    }
}

pub(crate) fn follow_rows(threads: &str, moved: &Moved) -> Result<String> {
    let mut all: Vec<Value> = serde_json::from_str(threads)?;
    for thread in &mut all {
        let of = &mut thread["of"];
        let rows = of["chat"].as_str().and_then(|chat| moved.get(chat));
        let at = of["at"].as_u64().unwrap_or_default() as usize;
        if let Some(to) = rows.and_then(|rows| rows.get(at)) {
            of["at"] = json!(to);
        }
    }
    Ok(serde_json::to_string(&all)?)
}

pub(crate) fn chat_of(key: &str) -> Option<&str> {
    key.strip_prefix(CHAT)
}

pub(crate) fn without_current(index: &str) -> Result<String> {
    let mut index: Value = serde_json::from_str(index)?;
    if let Some(index) = index.as_object_mut() {
        index.remove("current");
    }
    Ok(index.to_string())
}

pub(crate) fn with_current(index: &str, before: Option<&str>) -> Result<String> {
    let before = read(before).unwrap_or_default();
    let mut index: Value = serde_json::from_str(index)?;
    if index.is_object() {
        index["current"] = before["current"].clone();
    }
    Ok(index.to_string())
}

pub fn seats(was: &[Value], now: &[Value]) -> Vec<Option<usize>> {
    let ids = |side: &[Value]| side.iter().map(same_item).collect::<Vec<_>>();
    seats_of(&ids(was), &ids(now))
}

fn shared(store: &Store) -> Result<bool> {
    Ok(store.holder()?.is_some() || store.setting(PC)?.is_some())
}

pub(crate) fn seat_threads(store: &Store, before: Option<&str>) -> Result<()> {
    if shared(store)? {
        roots::seat(&store.conn, &HashSet::new(), before)?;
    }
    Ok(())
}

pub fn keep(store: &mut Store, key: &str, was: Option<&str>, mine: &str) -> Result<String> {
    if !shared(store)? {
        store.set_setting(key, Some(mine))?;
        return Ok(mine.to_owned());
    }
    let touched: HashSet<String> = chat_of(key).map(str::to_owned).into_iter().collect();
    let before = roots::mark(&store.conn, &touched)?;
    let mut kept = mine.to_owned();
    store.change_setting(key, |now| {
        if let Some(text) = merged(key, was, now.as_deref(), Some(mine)).text {
            kept = text;
        }
        Some(kept.clone())
    })?;
    if key == INDEX {
        return Ok(kept);
    }
    roots::seat(&store.conn, &touched, before.as_deref())?;
    match key {
        THREADS => Ok(store.setting(key)?.unwrap_or(kept)),
        _ => Ok(kept),
    }
}

#[derive(Debug, Default)]
pub struct Known(HashMap<String, String>);

impl Known {
    fn know(&mut self, store: &Store, key: &str, text: Option<String>) {
        let held = store.holder().is_ok_and(|holder| holder.is_some());
        match text.filter(|_| held) {
            Some(text) => self.0.insert(key.to_owned(), text),
            None => self.0.remove(key),
        };
    }

    fn keep(&self, store: &mut Store, key: &str, mine: &str) -> Result<String> {
        let was = match self.0.get(key) {
            Some(known) => Some(known.clone()),
            None => store.setting(key)?,
        };
        keep(store, key, was.as_deref(), mine)
    }

    pub fn read(&mut self, store: &Store, id: &str) -> Result<Option<String>> {
        let key = chats::key(id);
        let text = store.setting(&key)?;
        self.know(store, &key, text.clone());
        Ok(text)
    }

    pub fn read_changed(&mut self, store: &Store, id: &str) -> Result<Option<Option<Value>>> {
        let known = self.0.get(&chats::key(id)).cloned();
        let now = self.read(store, id)?;
        if now == known {
            return Ok(None);
        }
        let chat = now.map(|text| serde_json::from_str(&text)).transpose()?;
        Ok(Some(chat))
    }

    pub fn know_lists(
        &mut self,
        store: &Store,
        chats: Vec<Row>,
        threads: &[ThreadInfo],
    ) -> Result<()> {
        if store.holder()?.is_none() {
            return Ok(());
        }
        let index = Index {
            current: None,
            chats,
        };
        self.know(store, INDEX, Some(serde_json::to_string(&index)?));
        self.know(store, THREADS, Some(serde_json::to_string(threads)?));
        Ok(())
    }

    pub fn save(&mut self, store: &mut Store, id: &str, chat: &str) -> Result<()> {
        let key = chats::key(id);
        if store.holder()?.is_none() {
            return store.set_setting(&key, Some(chat));
        }
        self.keep(store, &key, chat)?;
        self.know(store, &key, Some(chat.to_owned()));
        Ok(())
    }

    pub fn save_index(&self, store: &mut Store, index: &Index) -> Result<Vec<Row>> {
        let kept = self.keep(store, INDEX, &serde_json::to_string(index)?)?;
        let mut all: Index = serde_json::from_str(&kept)?;
        if all.current != index.current {
            all.current.clone_from(&index.current);
            chats::save_index(store, &all)?;
        }
        Ok(all.chats)
    }

    pub fn save_threads(
        &self,
        store: &mut Store,
        threads: &[ThreadInfo],
    ) -> Result<Vec<ThreadInfo>> {
        let kept = self.keep(store, THREADS, &serde_json::to_string(threads)?)?;
        Ok(serde_json::from_str(&kept)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{handover::AWAY, held::LENT};

    fn held_by_a_phone() -> Store {
        let mut store = Store::open_in_memory().unwrap();
        let holder = json!({"phone": {"key": "h3nd8w", "name": "b3xv7t"}}).to_string();
        store.set_setting(AWAY, Some(&holder)).unwrap();
        store.set_setting(LENT, Some("1")).unwrap();
        store
    }

    #[test]
    fn a_chat_is_read_again_only_after_it_changed_elsewhere() {
        let (mut store, mut known) = (held_by_a_phone(), Known::default());
        let first = talk(&[said(1, "q7xk2mvp", "h3nd8w")]);
        known
            .save(&mut store, "k92cvb", &first.to_string())
            .unwrap();
        assert_eq!(known.read_changed(&store, "k92cvb").unwrap(), None);
        let more = talk(&[said(1, "q7xk2mvp", "h3nd8w"), said(2, "b3xv7t", "m5zx82")]);
        chats::save(&mut store, "k92cvb", &more).unwrap();
        let changed = known.read_changed(&store, "k92cvb").unwrap();
        assert_eq!(changed, Some(Some(more)));
        assert_eq!(known.read_changed(&store, "k92cvb").unwrap(), None);
    }

    #[test]
    fn a_chat_saved_after_the_phone_continued_it_keeps_both() {
        let (mut store, mut known) = (held_by_a_phone(), Known::default());
        let first = said(1, "q7xk2mvp", "h3nd8w");
        let phone = said(2, "b3xv7t", "m5zx82");
        let pc = said(3, "n4rj9w", "w5hk8d");
        let was = talk(std::slice::from_ref(&first));
        known.save(&mut store, "k92cvb", &was.to_string()).unwrap();
        let theirs = talk(&[first.clone(), phone.clone()]);
        chats::save(&mut store, "k92cvb", &theirs).unwrap();
        let mine = talk(&[first.clone(), pc.clone()]).to_string();
        known.save(&mut store, "k92cvb", &mine).unwrap();
        let kept = chats::load(&store, "k92cvb").unwrap();
        assert_eq!(kept, Some(talk(&[first, phone, pc])));
    }

    #[test]
    fn the_list_saved_on_the_pc_keeps_a_chat_of_the_phone_and_opens_its_own() {
        let (mut store, mut known) = (held_by_a_phone(), Known::default());
        let row = |id: &str, updated: i64| Row {
            id: id.to_owned(),
            updated,
            ..Default::default()
        };
        known.know_lists(&store, Vec::new(), &[]).unwrap();
        chats::touch(&mut store, row("b3xv7t", 1)).unwrap();
        let mine = Index {
            current: Some("n4rj9w".to_owned()),
            chats: vec![row("n4rj9w", 2)],
        };
        let all = known.save_index(&mut store, &mine).unwrap();
        assert_eq!(all, [row("n4rj9w", 2), row("b3xv7t", 1)]);
        let kept = chats::index(&store).unwrap();
        assert_eq!((kept.current, kept.chats), (mine.current, all));
    }

    #[test]
    fn a_thread_saved_on_the_pc_is_listed_with_one_of_the_phone() {
        let (mut store, mut known) = (held_by_a_phone(), Known::default());
        let thread = |id: &str| ThreadInfo {
            id: id.to_owned(),
            of: chats::ThreadOf::new("k92cvb", 1),
            bot: None,
            replies: 1,
            updated: 1,
            failed: false,
        };
        known.know_lists(&store, Vec::new(), &[]).unwrap();
        chats::save_threads(&mut store, &[thread("b3xv7t")]).unwrap();
        let all = known.save_threads(&mut store, &[thread("n4rj9w")]);
        assert_eq!(all.unwrap(), [thread("b3xv7t"), thread("n4rj9w")]);
    }

    fn said(at: i64, ask: &str, reply: &str) -> [Value; 2] {
        [
            json!({"k": "user", "t": ask, "at": at}),
            json!({"k": "assistant", "t": reply}),
        ]
    }

    fn talk(said: &[[Value; 2]]) -> Value {
        let rows: Vec<&Value> = said.iter().flatten().collect();
        json!({"id": "k92cvb", "items": rows, "turns": rows})
    }

    fn merge(key: &str, was: &Value, now: &Value, mine: &Value) -> (Value, Vec<usize>) {
        let [was, now, mine] = [was, now, mine].map(Value::to_string);
        let all = merged(key, Some(&was), Some(&now), Some(&mine));
        (serde_json::from_str(&all.text.unwrap()).unwrap(), all.moved)
    }

    #[test]
    fn a_chat_continued_on_both_keeps_every_message() {
        let first = said(1, "q7xk2mvp", "h3nd8w");
        let phone = said(2, "b3xv7t", "m5zx82");
        let pc = said(3, "n4rj9w", "w5hk8d");
        let (all, moved) = merge(
            "ai.chat.k92cvb",
            &talk(std::slice::from_ref(&first)),
            &talk(&[first.clone(), phone.clone()]),
            &talk(&[first.clone(), pc.clone()]),
        );
        assert_eq!(all, talk(&[first, phone, pc]));
        assert_eq!(moved, [0, 1, 4, 5]);
    }

    #[test]
    fn a_reply_that_was_still_being_written_stays_next_to_its_question() {
        let [ask, reply] = said(1, "q7xk2mvp", "h3nd8w");
        let other = said(2, "b3xv7t", "m5zx82");
        let of = |rows: &[&Value]| json!({"items": rows, "turns": rows});
        let (all, _) = merge(
            "ai.chat.k92cvb",
            &of(&[&ask]),
            &of(&[&ask, &other[0], &other[1]]),
            &of(&[&ask, &reply]),
        );
        assert_eq!(all["items"], json!([ask, reply, other[0], other[1]]));
    }

    #[test]
    fn a_reaction_and_a_new_message_are_both_kept() {
        let first = said(1, "q7xk2mvp", "h3nd8w");
        let was = talk(std::slice::from_ref(&first));
        let mut mine = was.clone();
        mine["items"][1]["r"] = json!([{"e": "👍", "bot": false}]);
        mine["notes"] = json!([{"at": 1, "emoji": "👍"}]);
        let now = talk(&[first, said(2, "b3xv7t", "m5zx82")]);
        let (all, _) = merge("ai.chat.k92cvb", &was, &now, &mine);
        assert_eq!(all["items"].as_array().unwrap().len(), 4);
        assert_eq!(all["items"][1]["r"], mine["items"][1]["r"]);
        assert_eq!(all["notes"], mine["notes"]);
    }

    #[test]
    fn chats_added_on_both_are_listed_and_a_removed_one_is_not() {
        let row = |id: &str, updated: i64| json!({"id": id, "updated": updated});
        let index = |current: &str, rows: &[Value]| json!({"current": current, "chats": rows});
        let (old, gone) = (row("q7xk2mvp", 1), row("h3nd8w", 2));
        let (phone, pc) = (row("b3xv7t", 3), row("n4rj9w", 4));
        let (all, _) = merge(
            INDEX,
            &index("q7xk2mvp", &[gone.clone(), old.clone()]),
            &index("b3xv7t", &[phone.clone(), gone, old.clone()]),
            &index("n4rj9w", &[pc.clone(), old.clone()]),
        );
        assert_eq!(all, index("b3xv7t", &[pc, phone, old]));
    }

    #[test]
    fn a_chat_removed_on_one_side_and_continued_on_the_other_stays() {
        let was = talk(&[said(1, "q7xk2mvp", "h3nd8w")]).to_string();
        let more = talk(&[said(1, "q7xk2mvp", "h3nd8w"), said(2, "b3xv7t", "m5zx82")]).to_string();
        for (now, mine) in [(None, Some(&*more)), (Some(&*more), None)] {
            let all = merged("ai.chat.k92cvb", Some(&was), now, mine);
            assert_eq!(all.text.as_deref(), Some(&*more));
        }
    }

    #[test]
    fn a_thread_follows_the_message_it_was_made_from() {
        let threads = json!([{"id": "t8mz4q", "of": {"chat": "k92cvb", "at": 2}}]).to_string();
        let moved = Moved::from([("k92cvb".to_owned(), vec![0, 1, 4, 5])]);
        let all: Value = serde_json::from_str(&follow_rows(&threads, &moved).unwrap()).unwrap();
        assert_eq!(all[0]["of"]["at"], 4);
    }
}
