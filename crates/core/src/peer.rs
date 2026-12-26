use malakt_words::say;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::bots::BotPatch;
use crate::{lock, new_id, Actor, Error, Result, Scope, Status, Store, TaskDraft, TaskFilter};

mod style;
mod work;

const TRACK: &str = "peer.versions.v1";
const WORKSPACE: &str = "workspace";
const TASK: &str = "task";
const BOT: &str = "bot";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    Tasks,
    Bots,
    Profile,
    Work,
    BotDetails,
}

impl Selection {
    pub const ALL: [Self; 5] = [
        Self::Tasks,
        Self::Bots,
        Self::Profile,
        Self::BotDetails,
        Self::Work,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Tasks => say!("ワークスペースとタスク"),
            Self::Bots => "bot",
            Self::Profile => say!("タスクと bot"),
            Self::BotDetails => say!("bot と記憶・装飾"),
            Self::Work => say!("仕事一式"),
        }
    }

    fn fields(self, kind: &str) -> Result<&'static [&'static str]> {
        match kind {
            WORKSPACE if !matches!(self, Self::Bots | Self::BotDetails) => Ok(&["name", "parent"]),
            TASK if self == Self::Work => Ok(work::TASK_FIELDS),
            TASK if !matches!(self, Self::Bots | Self::BotDetails) => {
                Ok(&["title", "description", "status", "due", "workspace"])
            }
            BOT if self == Self::BotDetails => Ok(&["name", "instructions", "memory", "design"]),
            BOT if matches!(self, Self::Bots | Self::Profile) => Ok(&["name", "instructions"]),
            _ if self == Self::Work => work::schema(kind),
            _ => Err(invalid()),
        }
    }
}

type Clock = BTreeMap<String, u64>;
type Fields = BTreeMap<String, Field>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Field {
    value: String,
    clock: Clock,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Packet {
    selection: Selection,
    rows: BTreeMap<String, Fields>,
}

#[derive(Serialize, Deserialize)]
struct Stamp {
    hash: [u8; 32],
    clock: Clock,
}

#[derive(Serialize, Deserialize)]
struct Ledger {
    device: String,
    rows: BTreeMap<String, BTreeMap<String, Stamp>>,
}

#[derive(Serialize, Debug)]
pub struct Change {
    pub kind: String,
    pub name: String,
    pub field: String,
    pub before: String,
    pub after: String,
    pub conflict: bool,
}

pub struct Review {
    original: Packet,
    merged: Packet,
    changes: Vec<Change>,
    conflicts: Vec<(String, String)>,
}

fn invalid() -> Error {
    Error::Invalid(say!("同期の範囲かデータの形式が一致しません").into())
}

fn split(key: &str) -> Result<(&str, &str)> {
    let (kind, id) = key.split_once('.').ok_or_else(invalid)?;
    if id.len() != 26 || !id.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return Err(invalid());
    }
    Ok((kind, id))
}

fn covers(a: &Clock, b: &Clock) -> bool {
    b.iter().all(|(k, n)| a.get(k).is_some_and(|m| m >= n))
}

fn increment(clock: &mut Clock, device: &str) -> Result<()> {
    let n = clock.entry(device.to_owned()).or_default();
    *n = n.checked_add(1).ok_or_else(invalid)?;
    Ok(())
}

impl Ledger {
    fn read(store: &Store) -> Result<Self> {
        match store.setting(TRACK)? {
            Some(text) => Ok(serde_json::from_str(&text)?),
            None => Ok(Self {
                device: new_id(),
                rows: BTreeMap::new(),
            }),
        }
    }

    fn save(&mut self, store: &mut Store, packet: &Packet) -> Result<()> {
        for (key, row) in &packet.rows {
            let stamps: BTreeMap<_, _> = row
                .iter()
                .map(|(field, cell)| {
                    (
                        field.clone(),
                        Stamp {
                            hash: Sha256::digest(&cell.value).into(),
                            clock: cell.clock.clone(),
                        },
                    )
                })
                .collect();
            self.rows.entry(key.clone()).or_default().extend(stamps);
        }
        store.set_setting(TRACK, Some(&serde_json::to_string(self)?))
    }
}

impl Packet {
    fn read(store: &Store, selection: Selection, ledger: &Ledger) -> Result<Self> {
        let mut rows = BTreeMap::new();
        let mut payload = 0usize;
        let mut add = |kind: &str, id: String, values: Vec<String>| -> Result<()> {
            payload = payload.saturating_add(values.iter().map(String::len).sum::<usize>());
            if payload > 64 * 1024 * 1024 {
                return Err(Error::Invalid(
                    say!("同期データが 64 MiB を超えます。範囲を変えてください").into(),
                ));
            }
            let key = format!("{kind}.{id}");
            let mut fields = Fields::new();
            let schema = selection.fields(kind)?;
            if schema.len() != values.len() {
                return Err(invalid());
            }
            for (name, value) in schema.iter().zip(values) {
                let prev = ledger.rows.get(&key).and_then(|row| row.get(*name));
                let mut clock = prev.map(|p| p.clock.clone()).unwrap_or_default();
                if !prev.is_some_and(|p| p.hash == <[u8; 32]>::from(Sha256::digest(&value))) {
                    increment(&mut clock, &ledger.device)?;
                }
                fields.insert((*name).into(), Field { value, clock });
            }
            rows.insert(key, fields);
            Ok(())
        };
        if !matches!(selection, Selection::Bots | Selection::BotDetails) {
            for w in store.workspaces()? {
                add(
                    WORKSPACE,
                    w.id,
                    vec![w.name, w.parent_id.unwrap_or_default()],
                )?;
            }
            for t in store.tasks(Scope::All, &TaskFilter::default())? {
                if selection == Selection::Work {
                    work::collect_task(store, t, &mut add)?;
                    continue;
                }
                add(
                    TASK,
                    t.id,
                    vec![
                        t.title,
                        t.description,
                        t.status.as_str().into(),
                        t.due.unwrap_or_default(),
                        t.workspace_id.unwrap_or_default(),
                    ],
                )?;
            }
        }
        if selection == Selection::Work {
            work::documents(store, &mut add)?;
        }
        if selection == Selection::BotDetails {
            for b in store.ai_bots()? {
                let style = style::encode(store, &b)?;
                add(BOT, b.id, vec![b.name, b.instructions, b.memory, style])?;
            }
        } else if matches!(selection, Selection::Bots | Selection::Profile) {
            for b in store.ai_bots()? {
                add(BOT, b.id, vec![b.name, b.instructions])?;
            }
        }
        Ok(Self { selection, rows })
    }

    pub fn review(self, remote: Self) -> Result<Review> {
        if remote.selection != self.selection {
            return Err(invalid());
        }
        let mut merged = self.clone();
        let mut changes = vec![];
        let mut conflicts = vec![];
        for (key, row) in remote.rows {
            let (kind, _) = split(&key)?;
            let schema = self.selection.fields(kind)?;
            if row.len() != schema.len() || !schema.iter().all(|k| row.contains_key(*k)) {
                return Err(invalid());
            }
            let target = merged.rows.entry(key.clone()).or_default();
            let name = target
                .get(schema[0])
                .unwrap_or(&row[schema[0]])
                .value
                .clone();
            for (field, mut incoming) in row {
                if incoming.clock.is_empty()
                    || incoming
                        .clock
                        .keys()
                        .any(|s| ulid::Ulid::from_string(s).is_err())
                {
                    return Err(invalid());
                }
                let mut conflict = false;
                let mut before = String::new();
                if let Some(local) = target.get_mut(&field) {
                    let newer = covers(&incoming.clock, &local.clock);
                    let older = covers(&local.clock, &incoming.clock);
                    if older && !newer {
                        continue;
                    }
                    for (device, n) in &local.clock {
                        let counter = incoming.clock.entry(device.clone()).or_default();
                        *counter = (*counter).max(*n);
                    }
                    if local.value == incoming.value {
                        local.clock = incoming.clock;
                        continue;
                    }
                    conflict = !newer || older;
                    if conflict {
                        conflicts.push((key.clone(), field.clone()));
                    }
                    before.clone_from(&local.value);
                }
                if before != incoming.value {
                    changes.push(Change {
                        kind: kind.into(),
                        name: name.clone(),
                        field: field.clone(),
                        before,
                        after: incoming.value.clone(),
                        conflict,
                    });
                }
                target.insert(field, incoming);
            }
        }
        for change in &mut changes {
            if self.selection == Selection::BotDetails && change.field == "design" {
                change.before = style::summary(&change.before)?;
                change.after = style::summary(&change.after)?;
            }
            if self.selection == Selection::Work {
                work::describe(change, &self, &merged)?;
            }
            if matches!(change.field.as_str(), "parent" | "workspace") {
                for (packet, id) in [(&self, &mut change.before), (&merged, &mut change.after)] {
                    if !id.is_empty() {
                        *id = packet
                            .rows
                            .get(&format!("workspace.{id}"))
                            .and_then(|row| row.get("name"))
                            .ok_or_else(invalid)?
                            .value
                            .clone();
                    }
                }
            }
        }
        Ok(Review {
            original: self,
            merged,
            changes,
            conflicts,
        })
    }
}

impl Review {
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    pub fn apply(mut self, store: &mut Store, prefer_remote: &[bool]) -> Result<()> {
        if prefer_remote.len() != self.conflicts.len() {
            return Err(Error::Invalid(say!("競合した項目を選んでください").into()));
        }
        store.peer_write(|s| {
            let mut ledger = Ledger::read(s)?;
            let current = Packet::read(s, self.original.selection, &ledger)?;
            if current != self.original {
                return Err(Error::Invalid(
                    say!("確認中に内容が変わりました。再接続してください").into(),
                ));
            }
            for ((key, field), take) in self.conflicts.iter().zip(prefer_remote) {
                let cell = self
                    .merged
                    .rows
                    .get_mut(key)
                    .unwrap()
                    .get_mut(field)
                    .unwrap();
                if !take {
                    cell.value.clone_from(&current.rows[key][field].value);
                }
                increment(&mut cell.clock, &ledger.device)?;
            }
            let mut workspaces = BTreeMap::new();
            let mut other = vec![];
            for (key, row) in &self.merged.rows {
                if current
                    .rows
                    .get(key)
                    .is_some_and(|r| row.iter().all(|(k, v)| r[k].value == v.value))
                {
                    continue;
                }
                let (kind, id) = split(key)?;
                let exists = current.rows.contains_key(key);
                if !exists && ledger.rows.contains_key(key) {
                    return Err(Error::Invalid(
                        say!("この端末で削除した項目があります。同期を中止しました").into(),
                    ));
                }
                if kind == WORKSPACE {
                    workspaces.insert(id, (row, exists));
                } else {
                    other.push((kind, id, row, exists));
                }
            }
            while !workspaces.is_empty() {
                let ready: Vec<_> = workspaces
                    .iter()
                    .filter(|(_, (r, _))| !workspaces.contains_key(r["parent"].value.as_str()))
                    .map(|(id, _)| *id)
                    .collect();
                if ready.is_empty() {
                    return Err(Error::Cycle);
                }
                for id in ready {
                    let (row, exists) = workspaces.remove(id).unwrap();
                    let parent = optional(&row["parent"].value);
                    let name = &row["name"].value;
                    if exists {
                        let w = s.workspace(id)?;
                        if name != &w.name {
                            s.rename_workspace(id, name)?;
                        }
                        if parent != w.parent_id.as_deref() {
                            s.move_workspace(id, parent)?;
                        }
                    } else {
                        s.create_workspace_with_id(id.into(), parent, name)?;
                    }
                }
            }
            let mut extras = Vec::new();
            for (kind, id, row, exists) in other {
                if kind != BOT && kind != TASK {
                    extras.push((kind, id, row, exists));
                    continue;
                }
                if kind == BOT {
                    let name = row["name"].value.clone();
                    let instructions = row["instructions"].value.clone();
                    if !exists {
                        s.create_ai_bot_with_id(id.into(), &name, &instructions)?;
                    }
                    let patch = BotPatch {
                        name: Some(name),
                        instructions: Some(instructions),
                        ..Default::default()
                    };
                    if self.original.selection == Selection::BotDetails {
                        style::apply(s, id, row, patch)?;
                    } else if exists {
                        s.update_ai_bot(id, &patch)?;
                    }
                } else {
                    let workspace = optional(&row["workspace"].value);
                    let old = exists.then(|| s.task(id)).transpose()?;
                    let mut draft = TaskDraft {
                        title: row["title"].value.clone(),
                        description: row["description"].value.clone(),
                        status: Status::parse(&row["status"].value).ok_or_else(invalid)?,
                        due: optional(&row["due"].value).map(str::to_owned),
                        ..old.as_ref().map(TaskDraft::from).unwrap_or_default()
                    };
                    if self.original.selection == Selection::Work {
                        work::fill(&mut draft, row)?;
                        extras.push((kind, id, row, exists));
                    }
                    if let Some(task) = old {
                        s.set_task_workspace(&task, workspace, false)?;
                        s.update_task(id, &draft)?;
                    } else {
                        s.create_task_with_id(id.into(), workspace, &draft)?;
                    }
                }
            }
            work::apply(s, extras)?;
            ledger.save(s, &self.merged)
        })
    }
}

fn optional(value: &str) -> Option<&str> {
    (!value.is_empty()).then_some(value)
}

impl Store {
    fn peer_write<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        lock::write_while_unlocked(self, |s| s.acting(Actor::sync("peer"), f))
    }

    pub fn peer_packet(&mut self, selection: Selection) -> Result<Packet> {
        self.peer_write(|s| {
            let mut ledger = Ledger::read(s)?;
            let packet = Packet::read(s, selection, &ledger)?;
            ledger.save(s, &packet)?;
            Ok(packet)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_selection_is_listed_with_its_own_name() {
        assert_eq!(
            Selection::ALL.map(Selection::label),
            [
                "ワークスペースとタスク",
                "bot",
                "タスクと bot",
                "bot と記憶・装飾",
                "仕事一式",
            ]
        );
    }

    #[test]
    fn a_copied_task_keeps_its_status() {
        let mut a = Store::open_in_memory().unwrap();
        let mut b = Store::open_in_memory().unwrap();
        let task = a.create_task(None, &TaskDraft::titled("w4n9zt")).unwrap();
        a.set_task_status(&task.id, Status::Completed).unwrap();
        let remote = a.peer_packet(Selection::Tasks).unwrap();
        let local = b.peer_packet(Selection::Tasks).unwrap();
        local.review(remote).unwrap().apply(&mut b, &[]).unwrap();
        assert_eq!(b.task(&task.id).unwrap().status, Status::Completed);
    }
}
