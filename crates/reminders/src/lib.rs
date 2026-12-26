use malakt_words::say;
use std::collections::{HashMap, HashSet};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Reminders,
    Toasts,
}

pub fn target() -> Option<Target> {
    if cfg!(target_os = "macos") {
        Some(Target::Reminders)
    } else if cfg!(windows) {
        Some(Target::Toasts)
    } else {
        None
    }
}

pub fn run(
    app_id: &str,
    app_name: &str,
    snapshot: &Snapshot,
    links: &[Link],
) -> Result<Outcome, String> {
    #[cfg(target_os = "macos")]
    {
        let _ = (app_id, app_name);
        let mut os = macos::open()?;
        Ok(sync(&mut os, snapshot, links))
    }
    #[cfg(windows)]
    {
        let mut os = windows::open(app_id, app_name)?;
        Ok(sync(&mut os, snapshot, links))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (app_id, app_name, snapshot, links);
        Err(say!("この OS にはリマインダーがありません").into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct List {
    pub key: String,
    pub name: String,
}

pub type DueParts = (i32, u32, u32, Option<(u32, u32)>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub task_id: String,
    pub list: String,
    pub title: String,
    pub notes: String,
    pub due: Option<String>,
    pub alarms: Vec<i64>,
    pub priority: u8,
    pub done: bool,
}

impl Item {
    pub fn due_parts(&self) -> Option<DueParts> {
        let due = self.due.as_deref()?;
        let (date, time) = match due.split_once(' ') {
            Some((date, time)) => (date, Some(time)),
            None => (due, None),
        };
        let mut ymd = date.splitn(3, '-');
        let year = ymd.next()?.parse().ok()?;
        let month = ymd.next()?.parse().ok()?;
        let day = ymd.next()?.parse().ok()?;
        let time = time.and_then(|t| {
            let (h, m) = t.split_once(':')?;
            Some((h.parse().ok()?, m.parse().ok()?))
        });
        Some((year, month, day, time))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub lists: Vec<List>,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    List,
    Item,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::List => "list",
            Kind::Item => "item",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub kind: Kind,
    pub key: String,
    pub external: String,
    pub hash: String,
    pub done: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    Missing,
    Open,
    Done,
    Unknown,
}

pub trait Os {
    fn save_list(
        &mut self,
        external: Option<&str>,
        list: &List,
    ) -> std::result::Result<String, String>;
    fn drop_list(&mut self, external: &str) -> std::result::Result<(), String>;
    fn look(&mut self, external: &str) -> std::result::Result<Seen, String>;
    fn save_item(
        &mut self,
        external: Option<&str>,
        list_external: &str,
        item: &Item,
    ) -> std::result::Result<String, String>;
    fn drop_item(&mut self, external: &str) -> std::result::Result<(), String>;
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub links: Vec<Link>,
    pub completed: Vec<String>,
    pub reopened: Vec<String>,
    pub errors: Vec<String>,
}

pub const TOAST_ID_CHARS: usize = 12;
const _: () = assert!(TOAST_ID_CHARS <= 15);

pub fn toast_id(task_id: &str) -> String {
    let mut id = digest(&[task_id]);
    id.truncate(TOAST_ID_CHARS);
    id
}

pub const MAX_TOASTS: usize = 16;
const _: () = assert!(TOAST_ID_CHARS < 15);

pub fn toast_alarm_id(base: &str, n: usize) -> String {
    format!("{base}{:x}", n % MAX_TOASTS)
}

pub fn digest(parts: &[&str]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for part in parts {
        eat(&(part.len() as u64).to_le_bytes());
        eat(part.as_bytes());
    }
    format!("{hash:016x}")
}

fn item_hash(item: &Item, list_external: &str) -> String {
    let alarms = item
        .alarms
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    digest(&[
        list_external,
        &item.title,
        &item.notes,
        item.due.as_deref().unwrap_or(""),
        &item.priority.to_string(),
        if item.done { "1" } else { "0" },
        &alarms,
    ])
}

pub fn sync(os: &mut dyn Os, snapshot: &Snapshot, links: &[Link]) -> Outcome {
    let mut out = Outcome::default();
    let old: HashMap<(Kind, &str), &Link> = links
        .iter()
        .map(|l| ((l.kind, l.key.as_str()), l))
        .collect();

    let mut list_ids: HashMap<&str, String> = HashMap::new();
    for list in &snapshot.lists {
        let link = old.get(&(Kind::List, list.key.as_str())).copied();
        match os.save_list(link.map(|l| l.external.as_str()), list) {
            Ok(external) => {
                list_ids.insert(&list.key, external.clone());
                out.links.push(Link {
                    kind: Kind::List,
                    key: list.key.clone(),
                    external,
                    hash: String::new(),
                    done: false,
                });
            }
            Err(error) => {
                out.errors
                    .push(say!("リスト「{name}」: {error}", name = list.name, error));
                out.links.extend(link.cloned());
            }
        }
    }

    for item in &snapshot.items {
        let link = old.get(&(Kind::Item, item.task_id.as_str())).copied();
        let Some(list_external) = list_ids.get(item.list.as_str()) else {
            out.links.extend(link.cloned());
            continue;
        };
        let fail = |out: &mut Outcome, error: String| {
            out.errors
                .push(say!("「{name}」: {error}", name = item.title, error));
            out.links.extend(link.cloned());
        };
        let seen = match link {
            Some(link) => match os.look(&link.external) {
                Ok(seen) => seen,
                Err(error) => {
                    fail(&mut out, error);
                    continue;
                }
            },
            None => Seen::Missing,
        };
        let mut want = item.clone();
        if let Some(link) = link {
            match (seen, link.done, item.done) {
                (Seen::Done, false, false) => {
                    out.completed.push(item.task_id.clone());
                    want.done = true;
                }
                (Seen::Open, true, true) => {
                    out.reopened.push(item.task_id.clone());
                    want.done = false;
                }
                _ => {}
            }
        }
        if seen == Seen::Missing && want.done {
            continue;
        }
        let hash = item_hash(&want, list_external);
        let external = match (link, seen) {
            (Some(link), Seen::Open | Seen::Done | Seen::Unknown)
                if link.hash == hash && seen != done_as_seen(!want.done) =>
            {
                link.external.clone()
            }
            (Some(link), Seen::Open | Seen::Done | Seen::Unknown) => {
                match os.save_item(Some(&link.external), list_external, &want) {
                    Ok(external) => external,
                    Err(error) => {
                        fail(&mut out, error);
                        continue;
                    }
                }
            }
            _ => match os.save_item(None, list_external, &want) {
                Ok(external) => external,
                Err(error) => {
                    fail(&mut out, error);
                    continue;
                }
            },
        };
        out.links.push(Link {
            kind: Kind::Item,
            key: item.task_id.clone(),
            external,
            hash,
            done: want.done,
        });
    }

    let wanted: HashSet<(Kind, &str)> = snapshot
        .items
        .iter()
        .map(|i| (Kind::Item, i.task_id.as_str()))
        .chain(snapshot.lists.iter().map(|l| (Kind::List, l.key.as_str())))
        .collect();
    for kind in [Kind::Item, Kind::List] {
        for link in links.iter().filter(|l| l.kind == kind) {
            if wanted.contains(&(link.kind, link.key.as_str())) {
                continue;
            }
            let dropped = match kind {
                Kind::Item => os.drop_item(&link.external),
                Kind::List => os.drop_list(&link.external),
            };
            if let Err(error) = dropped {
                out.errors.push(error);
                out.links.push(link.clone());
            }
        }
    }
    out.links
        .sort_by(|a, b| (a.kind.as_str(), &a.key).cmp(&(b.kind.as_str(), &b.key)));
    out
}

fn done_as_seen(done: bool) -> Seen {
    if done {
        Seen::Done
    } else {
        Seen::Open
    }
}

#[derive(Debug, Default, Clone)]
pub struct Memory {
    pub lists: std::collections::BTreeMap<String, String>,
    pub items: std::collections::BTreeMap<String, (String, Item)>,
    pub writes: usize,
    pub fail_title: Option<String>,
    next: usize,
}

impl Memory {
    fn id(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}{}", self.next)
    }

    pub fn find(&self, title: &str) -> Option<&Item> {
        self.items
            .values()
            .map(|(_, i)| i)
            .find(|i| i.title == title)
    }

    pub fn set_done(&mut self, title: &str, done: bool) {
        for (_, item) in self.items.values_mut() {
            if item.title == title {
                item.done = done;
            }
        }
    }

    pub fn titles_in(&self, list: &str) -> Vec<String> {
        let Some((id, _)) = self.lists.iter().find(|(_, name)| name.as_str() == list) else {
            return Vec::new();
        };
        self.items
            .values()
            .filter(|(l, _)| l == id)
            .map(|(_, i)| i.title.clone())
            .collect()
    }
}

impl Os for Memory {
    fn save_list(
        &mut self,
        external: Option<&str>,
        list: &List,
    ) -> std::result::Result<String, String> {
        let id = match external.filter(|id| self.lists.contains_key(*id)) {
            Some(id) => id.to_owned(),
            None => self.id("L"),
        };
        if self.lists.get(&id) != Some(&list.name) {
            self.writes += 1;
            self.lists.insert(id.clone(), list.name.clone());
        }
        Ok(id)
    }

    fn drop_list(&mut self, external: &str) -> std::result::Result<(), String> {
        if !self.items.values().any(|(l, _)| l == external) {
            self.lists.remove(external);
        }
        Ok(())
    }

    fn look(&mut self, external: &str) -> std::result::Result<Seen, String> {
        Ok(match self.items.get(external) {
            None => Seen::Missing,
            Some((_, item)) => done_as_seen(item.done),
        })
    }

    fn save_item(
        &mut self,
        external: Option<&str>,
        list_external: &str,
        item: &Item,
    ) -> std::result::Result<String, String> {
        if self.fail_title.as_deref() == Some(item.title.as_str()) {
            return Err("保存できませんでした".into());
        }
        let id = match external {
            Some(id) => id.to_owned(),
            None => self.id("R"),
        };
        self.writes += 1;
        self.items
            .insert(id.clone(), (list_external.to_owned(), item.clone()));
        Ok(id)
    }

    fn drop_item(&mut self, external: &str) -> std::result::Result<(), String> {
        self.items.remove(external);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_ids_fit_the_windows_limit_and_stay_the_same() {
        let a = toast_id("01JDF3Z8Q4X7M2N5P9R6S1T0VW");
        let b = toast_id("01JDF3Z8Q4X7M2N5P9R6S1T0VX");
        assert_eq!(a.chars().count(), TOAST_ID_CHARS);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
        assert_eq!(a, toast_id("01JDF3Z8Q4X7M2N5P9R6S1T0VW"));
        let alarm = toast_alarm_id(&a, 15);
        assert!(alarm.chars().count() <= 15 && alarm.starts_with(&a));
    }
}
