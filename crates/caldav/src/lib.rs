pub mod backlog;
pub mod bridge;
pub mod clickup;
pub mod http;
pub mod ical;
pub mod memory;
pub mod notion;
pub mod redmine;
pub mod rest;
mod roots;
pub mod service;
pub mod slack;
#[cfg(test)]
mod testkit;
mod trouble;

use std::collections::{HashMap, HashSet};

pub use trouble::{Reason, Trouble};

pub use ical::{Attendee, Fields};
use jiff::tz::TimeZone;
use jiff::Timestamp;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub href: String,
    pub etag: String,
    pub ics: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Changes {
    Delta {
        token: String,
        changed: Vec<(String, String)>,
        removed: Vec<String>,
    },
    Full {
        all: Vec<(String, String)>,
    },
    Reset {
        token: String,
        all: Vec<(String, String)>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteError {
    Conflict,
    Forbidden(String),
    Gone,
    Other(String),
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WriteError::Conflict => f.write_str("ほかで先に変更されていました"),
            WriteError::Forbidden(m) if m.is_empty() => f.write_str("書き込む権限がありません"),
            WriteError::Forbidden(m) => write!(f, "書き込む権限がありません（{m}）"),
            WriteError::Gone => f.write_str("サーバーにありません"),
            WriteError::Other(m) => f.write_str(m),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    pub href: String,
    pub etag: Option<String>,
    pub uid: Option<String>,
    pub ics: Option<String>,
}

pub trait Server {
    fn changes(&mut self, calendar: &str, token: Option<&str>) -> Result<Changes, String>;
    fn fetch(&mut self, calendar: &str, hrefs: &[String]) -> Result<Vec<Object>, String>;
    fn get(&mut self, href: &str) -> Result<Option<Object>, String>;
    fn put(
        &mut self,
        href: &str,
        ics: &str,
        etag: Option<&str>,
    ) -> Result<Option<String>, WriteError>;
    fn delete(&mut self, href: &str) -> Result<(), WriteError>;
    fn create(&mut self, href: &str, ics: &str) -> Result<Created, WriteError> {
        Ok(Created {
            href: href.to_owned(),
            etag: self.put(href, ics, None)?,
            uid: None,
            ics: None,
        })
    }
    fn carry(&self, _href: &str, _fresh: &mut Fields, _known: &Fields) {}
    fn lost(&mut self) -> bool {
        false
    }
    fn reason(&self) -> Reason {
        Reason::Failed
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Calendar {
    pub id: String,
    pub href: String,
    pub name: String,
    pub token: Option<String>,
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub calendar: String,
    pub href: String,
    pub key: Option<String>,
    pub uid: String,
    pub etag: String,
    pub ics: String,
    pub base: Fields,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Local {
    pub key: String,
    pub calendar: String,
    pub uid: String,
    pub fields: Fields,
}

pub struct Input {
    pub calendars: Vec<Calendar>,
    pub items: Vec<Item>,
    pub locals: Vec<Local>,
    pub moved: HashSet<String>,
    pub zone: TimeZone,
    pub now: Timestamp,
    pub normalize: fn(&mut Fields),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub key: String,
    pub fields: Fields,
    pub base: Fields,
    pub expected: Fields,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delete {
    pub calendar: String,
    pub key: String,
    pub base: Fields,
    pub expected: Fields,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outcome {
    pub calendars: Vec<String>,
    pub tokens: Vec<(String, Option<String>)>,
    pub items: Vec<Item>,
    pub updates: Vec<Update>,
    pub deletes: Vec<Delete>,
    pub notices: Vec<String>,
    pub errors: Vec<Trouble>,
    pub offline: Vec<String>,
    pub held: Vec<String>,
}

fn changed_labels(base: &Fields, local: &Fields, remote: &Fields) -> (Fields, Vec<&'static str>) {
    let mut merged = remote.clone();
    let mut conflicts = Vec::new();
    macro_rules! field {
        ($name:ident, $label:expr) => {
            if local.$name == remote.$name {
            } else if local.$name == base.$name {
            } else if remote.$name == base.$name {
                merged.$name = local.$name.clone();
            } else {
                if !conflicts.contains(&$label) {
                    conflicts.push($label);
                }
            }
        };
    }
    field!(summary, "タイトル");
    field!(body, "説明");
    field!(links, "説明");
    field!(url, "URL");
    field!(status, "状態");
    field!(priority, "優先度");
    field!(percent, "進捗");
    field!(estimate, "予想工数");
    field!(start, "開始日");
    field!(due, "期限");
    field!(categories, "ラベル");
    field!(parent, "親タスク");
    merged.attendees = merge_attendees(&base.attendees, &local.attendees, &remote.attendees);
    merged.settle();
    (merged, conflicts)
}

fn merge_attendees(base: &[Attendee], local: &[Attendee], remote: &[Attendee]) -> Vec<Attendee> {
    let find = |list: &[Attendee], uri: &str| list.iter().find(|a| a.uri == uri).cloned();
    let mut uris: Vec<&str> = Vec::new();
    for a in local.iter().chain(remote).chain(base) {
        if !uris.contains(&a.uri.as_str()) {
            uris.push(&a.uri);
        }
    }
    let mut out = Vec::new();
    for uri in uris {
        let (b, l, r) = (find(base, uri), find(local, uri), find(remote, uri));
        let pick = if l.is_some() != b.is_some() {
            l.clone()
        } else {
            r.clone()
        };
        let Some(mut a) = pick else {
            continue;
        };
        macro_rules! attr {
            ($name:ident) => {
                let lv = l.as_ref().map(|x| &x.$name);
                let rv = r.as_ref().map(|x| &x.$name);
                let bv = b.as_ref().map(|x| &x.$name);
                a.$name = match (lv, rv) {
                    (Some(lv), Some(rv)) if rv == lv || bv == Some(lv) => rv.clone(),
                    (Some(lv), _) => lv.clone(),
                    (None, Some(rv)) => rv.clone(),
                    (None, None) => a.$name.clone(),
                };
            };
        }
        attr!(name);
        attr!(role);
        attr!(done);
        out.push(a);
    }
    out
}

pub fn merge(base: &Fields, local: &Fields, remote: &Fields) -> (Fields, Vec<&'static str>) {
    changed_labels(base, local, remote)
}

fn href_segment(uid: &str) -> String {
    let mut out = String::new();
    for b in uid.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn title(f: &Fields) -> &str {
    if f.summary.is_empty() {
        "（タイトルなし）"
    } else {
        &f.summary
    }
}

struct Run<'a, S: Server + ?Sized> {
    server: &'a mut S,
    input: &'a Input,
    out: Outcome,
}

impl<S: Server + ?Sized> Run<'_, S> {
    fn read(&self, ics: &str) -> Result<Option<(String, Fields)>, String> {
        Ok(ical::parse(ics, &self.input.zone)?.map(|t| {
            let mut f = t.fields;
            (self.input.normalize)(&mut f);
            f.settle();
            (t.uid, f)
        }))
    }

    fn read_known(
        &self,
        href: &str,
        ics: &str,
        known: &Fields,
    ) -> Result<Option<(String, Fields)>, String> {
        Ok(self.read(ics)?.map(|(uid, mut f)| {
            self.server.carry(href, &mut f, known);
            f.settle();
            (uid, f)
        }))
    }

    fn after_write(
        &mut self,
        item: &mut Item,
        ics: String,
        etag: Option<String>,
    ) -> Result<(), String> {
        match etag {
            Some(etag) => {
                item.etag = etag;
                item.ics = ics;
                Ok(())
            }
            None => match self.server.get(&item.href)? {
                Some(obj) => {
                    item.etag = obj.etag;
                    item.ics = obj.ics;
                    Ok(())
                }
                None => Err("書いたタスクがサーバーにありません".into()),
            },
        }
    }

    fn take_server_form(&mut self, item: &mut Item, local: &Local, sent: Fields) {
        let after = match self.read_known(&item.href, &item.ics, &sent) {
            Ok(Some((_, f))) => f,
            _ => sent.clone(),
        };
        if after != local.fields {
            self.out.updates.push(Update {
                key: local.key.clone(),
                fields: after.clone(),
                base: sent,
                expected: local.fields.clone(),
            });
        }
        item.base = after;
    }

    fn push_new(&mut self, cal: &Calendar, local: &Local, href: Option<String>) -> Option<Item> {
        let href = href.unwrap_or_else(|| {
            let base = if cal.href.ends_with('/') {
                cal.href.clone()
            } else {
                format!("{}/", cal.href)
            };
            format!("{base}{}.ics", href_segment(&local.uid))
        });
        let ics = ical::build(&local.uid, &local.fields, &self.input.zone, self.input.now);
        let mut item = Item {
            calendar: cal.id.clone(),
            href: href.clone(),
            key: Some(local.key.clone()),
            uid: local.uid.clone(),
            etag: String::new(),
            ics: String::new(),
            base: local.fields.clone(),
        };
        match self.server.create(&href, &ics) {
            Ok(created) => {
                item.href = created.href;
                if let Some(uid) = created.uid {
                    item.uid = uid;
                }
                let ics = created.ics.unwrap_or(ics);
                match self.after_write(&mut item, ics, created.etag) {
                    Ok(()) => {
                        self.take_server_form(&mut item, local, local.fields.clone());
                        Some(item)
                    }
                    Err(e) => {
                        let reason = self.server.reason();
                        self.fail(cal, local, reason, &e);
                        None
                    }
                }
            }
            Err(WriteError::Conflict) => match self.server.get(&href) {
                Ok(Some(obj)) => match self.read(&obj.ics) {
                    Ok(Some((uid, remote))) => Some(Item {
                        uid,
                        etag: obj.etag,
                        ics: obj.ics,
                        base: remote,
                        ..item
                    }),
                    _ => {
                        let why = "同じ名前の、タスクでないものがサーバーにあります";
                        self.fail(cal, local, Reason::Conflict, why);
                        None
                    }
                },
                Ok(None) => {
                    let why = WriteError::Conflict.to_string();
                    self.fail(cal, local, Reason::Conflict, &why);
                    None
                }
                Err(e) => {
                    let reason = self.server.reason();
                    self.fail(cal, local, reason, &e);
                    None
                }
            },
            Err(e) => {
                let reason = self.refusal(&e);
                self.fail(cal, local, reason, &e.to_string());
                None
            }
        }
    }

    fn refusal(&self, error: &WriteError) -> Reason {
        match error {
            WriteError::Conflict => Reason::Conflict,
            WriteError::Forbidden(_) => Reason::ReadOnly,
            WriteError::Gone => Reason::Missing,
            WriteError::Other(_) => self.server.reason(),
        }
    }

    fn trouble(&mut self, cal: &Calendar, reason: Reason, text: String) {
        self.out
            .errors
            .push(Trouble::new(cal.name.clone(), reason, text));
    }

    fn fail(&mut self, cal: &Calendar, local: &Local, reason: Reason, why: &str) {
        let text = format!(
            "「{}」をサーバーに送れませんでした。{why}",
            title(&local.fields)
        );
        self.trouble(cal, reason, text);
    }

    fn reconcile(
        &mut self,
        cal: &Calendar,
        item: &mut Item,
        local: &Local,
        remote: Fields,
    ) -> bool {
        let base = item.base.clone();
        let (mut merged, mut conflicts) = merge(&base, &local.fields, &remote);
        let mut remote = remote;
        if merged != remote {
            if cal.read_only {
                self.out.notices.push(format!(
                    "「{}」は書き込めないカレンダー「{}」にあるので、サーバーの内容に戻しました",
                    title(&local.fields),
                    cal.name
                ));
                merged = remote.clone();
                conflicts.clear();
            } else {
                let mut retried = false;
                loop {
                    let ics = ical::patch(
                        &item.ics,
                        &remote,
                        &merged,
                        &self.input.zone,
                        self.input.now,
                    );
                    match self.server.put(&item.href, &ics, Some(&item.etag)) {
                        Ok(etag) => {
                            if let Err(e) = self.after_write(item, ics, etag) {
                                let reason = self.server.reason();
                                self.fail(cal, local, reason, &e);
                                return false;
                            }
                            if let Ok(Some((_, after))) =
                                self.read_known(&item.href, &item.ics, &merged)
                            {
                                merged = after;
                            }
                            break;
                        }
                        Err(WriteError::Conflict) if !retried => {
                            retried = true;
                            let fresh = match self.server.get(&item.href) {
                                Ok(Some(obj)) => obj,
                                Ok(None) => {
                                    let why = WriteError::Gone.to_string();
                                    self.fail(cal, local, Reason::Missing, &why);
                                    return false;
                                }
                                Err(e) => {
                                    let reason = self.server.reason();
                                    self.fail(cal, local, reason, &e);
                                    return false;
                                }
                            };
                            remote = match self.read_known(&item.href, &fresh.ics, &base) {
                                Ok(Some((_, f))) => f,
                                _ => {
                                    let why = "サーバーのタスクを読めませんでした";
                                    self.fail(cal, local, Reason::Unreadable, why);
                                    return false;
                                }
                            };
                            item.etag = fresh.etag;
                            item.ics = fresh.ics;
                            let (again, more) = merge(&base, &local.fields, &remote);
                            merged = again;
                            for label in more {
                                if !conflicts.contains(&label) {
                                    conflicts.push(label);
                                }
                            }
                            if merged == remote {
                                break;
                            }
                        }
                        Err(WriteError::Forbidden(_)) => {
                            self.out.notices.push(format!(
                                "「{}」はサーバーで書き込めないので、サーバーの内容に戻しました",
                                title(&local.fields)
                            ));
                            merged = remote.clone();
                            conflicts.clear();
                            break;
                        }
                        Err(e) => {
                            let reason = self.refusal(&e);
                            self.fail(cal, local, reason, &e.to_string());
                            return false;
                        }
                    }
                }
            }
        }
        if !conflicts.is_empty() {
            self.out.notices.push(format!(
                "「{}」の{}は、このアプリとサーバーの両方で変わっていたので、サーバーの内容にしました。このアプリの内容は変更履歴にあります",
                title(&merged),
                conflicts.join("・")
            ));
        }
        if merged != local.fields {
            self.out.updates.push(Update {
                key: local.key.clone(),
                fields: merged.clone(),
                base,
                expected: local.fields.clone(),
            });
        }
        item.base = merged;
        true
    }

    fn calendar(&mut self, cal: &Calendar) {
        let input = self.input;
        let mut items: Vec<Item> = input
            .items
            .iter()
            .filter(|i| i.calendar == cal.id)
            .cloned()
            .collect();
        let changes = match self.server.changes(&cal.href, cal.token.as_deref()) {
            Ok(c) => c,
            Err(e) => {
                let text = format!("「{}」と同期できませんでした。{e}", cal.name);
                self.trouble(cal, self.server.reason(), text);
                self.out.items.extend(items);
                return;
            }
        };
        let (token, changed, removed): (Option<String>, Vec<(String, String)>, HashSet<String>) =
            match changes {
                Changes::Delta { token, changed, .. } if cal.token.is_none() => {
                    let removed = absent(&items, &changed);
                    (Some(token), changed, removed)
                }
                Changes::Delta {
                    token,
                    changed,
                    removed,
                } => (Some(token), changed, removed.into_iter().collect()),
                Changes::Reset { token, all } => {
                    let removed = absent(&items, &all);
                    (Some(token), all, removed)
                }
                Changes::Full { all } => {
                    let removed = absent(&items, &all);
                    (None, all, removed)
                }
            };
        let known: HashMap<&str, &str> = items
            .iter()
            .map(|i| (i.href.as_str(), i.etag.as_str()))
            .collect();
        let wanted: Vec<String> = changed
            .iter()
            .filter(|(h, e)| {
                h.trim_end_matches('/') != cal.href.trim_end_matches('/')
                    && known.get(h.as_str()).is_none_or(|k| k != e)
            })
            .map(|(h, _)| h.clone())
            .collect();
        let objects = if wanted.is_empty() {
            Vec::new()
        } else {
            match self.server.fetch(&cal.href, &wanted) {
                Ok(o) => o,
                Err(e) => {
                    let text = format!("「{}」と同期できませんでした。{e}", cal.name);
                    self.trouble(cal, self.server.reason(), text);
                    self.out.items.extend(items);
                    return;
                }
            }
        };
        let mut fresh: HashMap<String, Fields> = HashMap::new();
        for obj in objects {
            match self.read(&obj.ics) {
                Ok(Some((uid, mut fields))) => {
                    if let Some(it) = items.iter_mut().find(|i| i.href == obj.href) {
                        self.server.carry(&obj.href, &mut fields, &it.base);
                        fields.settle();
                        it.etag = obj.etag;
                        it.ics = obj.ics;
                        fresh.insert(obj.href, fields);
                    } else if !items.iter().any(|i| i.uid == uid) {
                        let key = input
                            .locals
                            .iter()
                            .find(|l| l.calendar == cal.id && l.uid == uid)
                            .map(|l| l.key.clone())
                            .filter(|k| !items.iter().any(|i| i.key.as_ref() == Some(k)));
                        items.push(Item {
                            calendar: cal.id.clone(),
                            href: obj.href,
                            key,
                            uid,
                            etag: obj.etag,
                            ics: obj.ics,
                            base: fields,
                        });
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    let text = format!(
                        "「{}」のタスク {} を読めませんでした。{e}",
                        cal.name, obj.href
                    );
                    self.trouble(cal, Reason::Unreadable, text);
                }
            }
        }

        let locals: HashMap<&str, &Local> =
            input.locals.iter().map(|l| (l.key.as_str(), l)).collect();
        let mut kept: Vec<Item> = Vec::new();
        let mut handled: HashSet<String> = HashSet::new();
        for mut item in items {
            let Some(key) = item.key.clone() else {
                kept.push(item);
                continue;
            };
            handled.insert(key.clone());
            let here = locals
                .get(key.as_str())
                .copied()
                .filter(|l| l.calendar == cal.id);
            if removed.contains(&item.href) {
                match here {
                    Some(local) if local.fields != item.base && !cal.read_only => {
                        if let Some(new) = self.push_new(cal, local, Some(item.href.clone())) {
                            self.out.notices.push(format!(
                                "「{}」はサーバーで消されていましたが、このアプリで変更していたので、サーバーに作り直しました",
                                title(&local.fields)
                            ));
                            kept.push(new);
                        }
                    }
                    Some(local) => self.out.deletes.push(Delete {
                        key,
                        calendar: cal.id.clone(),
                        base: item.base.clone(),
                        expected: local.fields.clone(),
                    }),
                    None => {}
                }
                continue;
            }
            let Some(local) = here else {
                if !input.moved.contains(&key) {
                    kept.push(item);
                    continue;
                }
                if cal.read_only {
                    continue;
                }
                match self.server.delete(&item.href) {
                    Ok(()) | Err(WriteError::Gone) => {}
                    Err(e) => {
                        let text = format!(
                            "「{}」をサーバーから消せませんでした。{e}",
                            title(&item.base)
                        );
                        let reason = self.refusal(&e);
                        self.trouble(cal, reason, text);
                        kept.push(item);
                    }
                }
                continue;
            };
            let remote = match fresh.remove(&item.href) {
                Some(f) => f,
                None if local.fields == item.base => {
                    kept.push(item);
                    continue;
                }
                None => match self.read_known(&item.href, &item.ics, &item.base) {
                    Ok(Some((_, f))) => f,
                    _ => item.base.clone(),
                },
            };
            self.reconcile(cal, &mut item, local, remote);
            kept.push(item);
        }

        for local in input.locals.iter().filter(|l| l.calendar == cal.id) {
            if handled.contains(&local.key) {
                continue;
            }
            if cal.read_only {
                self.out.held.push(format!(
                    "「{}」は書き込めないカレンダー「{}」のワークスペースにあるので、サーバーに送れません",
                    title(&local.fields),
                    cal.name
                ));
                continue;
            }
            if let Some(item) = self.push_new(cal, local, None) {
                kept.push(item);
            }
        }
        self.out.tokens.push((cal.id.clone(), token));
        self.out.items.extend(kept);
    }
}

fn absent(items: &[Item], all: &[(String, String)]) -> HashSet<String> {
    let present: HashSet<&str> = all.iter().map(|(h, _)| h.as_str()).collect();
    items
        .iter()
        .filter(|i| !present.contains(i.href.as_str()))
        .map(|i| i.href.clone())
        .collect()
}

pub fn sync<S: Server + ?Sized>(server: &mut S, input: &Input) -> Outcome {
    let mut run = Run {
        server,
        input,
        out: Outcome::default(),
    };
    run.out.calendars = input.calendars.iter().map(|c| c.id.clone()).collect();
    for cal in &input.calendars {
        let before = run.out.errors.len();
        run.calendar(cal);
        if run.server.lost() {
            let lost = run.out.errors.split_off(before);
            run.out
                .offline
                .extend(lost.into_iter().map(|trouble| trouble.text));
        }
    }
    run.out
}

pub use roots::server_roots;

#[cfg(test)]
mod tests;
