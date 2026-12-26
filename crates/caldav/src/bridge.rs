use malakt_words::say;
use std::collections::HashMap;

use jiff::tz::TimeZone;
use jiff::Timestamp;

use crate::{ical, Attendee, Changes, Created, Fields, Object, Server, WriteError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub id: String,
    pub etag: String,
    pub fields: Fields,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    pub summary: bool,
    pub body: bool,
    pub url: bool,
    pub status: bool,
    pub priority: bool,
    pub percent: bool,
    pub start: bool,
    pub due: bool,
    pub categories: bool,
    pub parent: bool,
    pub attendees: bool,
    pub estimate: bool,
}

impl Held {
    pub fn carry(&self, fresh: &mut Fields, known: &Fields) {
        macro_rules! keep {
            ($($name:ident),*) => {
                $(if !self.$name {
                    fresh.$name = known.$name.clone();
                })*
            };
        }
        keep!(
            summary, body, url, status, priority, percent, start, due, categories, parent,
            attendees, estimate
        );
        fresh.links = known.links.clone();
    }
}

pub trait Service {
    fn list(&mut self, collection: &str) -> Result<Vec<Remote>, String>;
    fn get(&mut self, collection: &str, id: &str) -> Result<Option<Remote>, String>;
    fn create(&mut self, collection: &str, fields: &Fields) -> Result<Remote, WriteError>;
    fn update(
        &mut self,
        collection: &str,
        id: &str,
        etag: &str,
        fields: &Fields,
    ) -> Result<Remote, WriteError>;
    fn delete(&mut self, collection: &str, id: &str) -> Result<(), WriteError>;
    fn held(&self, collection: &str) -> Held;
    fn holds_attendee(&self, _attendee: &Attendee) -> bool {
        true
    }
    fn settle(&self, _collection: &str, _fresh: &mut Fields, _known: &Fields) {}
}

pub struct Bridge<S> {
    pub service: S,
    zone: TimeZone,
    seen: HashMap<String, Remote>,
    created: HashMap<String, String>,
}

fn href_of(collection: &str, id: &str) -> String {
    format!("{}/{id}", collection.trim_end_matches('/'))
}

fn split(href: &str) -> Result<(&str, &str), WriteError> {
    href.trim_end_matches('/')
        .rsplit_once('/')
        .filter(|(c, id)| !c.is_empty() && !id.is_empty())
        .ok_or_else(|| WriteError::Other(say!("タスクの場所 {href} を読めません", href)))
}

impl<S: Service> Bridge<S> {
    pub fn new(service: S, zone: TimeZone) -> Self {
        Bridge {
            service,
            zone,
            seen: HashMap::new(),
            created: HashMap::new(),
        }
    }

    fn object(&self, collection: &str, remote: &Remote) -> Object {
        Object {
            href: href_of(collection, &remote.id),
            etag: remote.etag.clone(),
            ics: ical::build(&remote.id, &remote.fields, &self.zone, Timestamp::now()),
        }
    }

    fn todo_of(&self, ics: &str) -> Result<(String, Fields), WriteError> {
        match ical::parse(ics, &self.zone) {
            Ok(Some(todo)) => {
                let mut fields = todo.fields;
                if let Some(id) = fields.parent.as_ref().and_then(|p| self.created.get(p)) {
                    fields.parent = Some(id.clone());
                }
                Ok((todo.uid, fields))
            }
            Ok(None) => Err(WriteError::Other(say!("タスクではありません").into())),
            Err(e) => Err(WriteError::Other(e)),
        }
    }
}

impl<S: Service> Server for Bridge<S> {
    fn changes(&mut self, calendar: &str, _token: Option<&str>) -> Result<Changes, String> {
        let collection = calendar.trim_end_matches('/');
        let all = self.service.list(collection)?;
        let mut out = Vec::with_capacity(all.len());
        for remote in all {
            let href = href_of(collection, &remote.id);
            out.push((href.clone(), remote.etag.clone()));
            self.seen.insert(href, remote);
        }
        Ok(Changes::Full { all: out })
    }

    fn fetch(&mut self, calendar: &str, hrefs: &[String]) -> Result<Vec<Object>, String> {
        let collection = calendar.trim_end_matches('/');
        let mut out = Vec::with_capacity(hrefs.len());
        for href in hrefs {
            let remote = match self.seen.get(href) {
                Some(r) => Some(r.clone()),
                None => {
                    let (_, id) = split(href).map_err(|e| e.to_string())?;
                    self.service.get(collection, id)?
                }
            };
            if let Some(r) = remote {
                out.push(self.object(collection, &r));
            }
        }
        Ok(out)
    }

    fn get(&mut self, href: &str) -> Result<Option<Object>, String> {
        let (collection, id) = split(href).map_err(|e| e.to_string())?;
        let found = self.service.get(collection, id)?;
        Ok(found.map(|r| self.object(collection, &r)))
    }

    fn put(
        &mut self,
        href: &str,
        ics: &str,
        etag: Option<&str>,
    ) -> Result<Option<String>, WriteError> {
        let (collection, id) = split(href)?;
        let Some(etag) = etag else {
            return Err(WriteError::Conflict);
        };
        let (_, fields) = self.todo_of(ics)?;
        let remote = self.service.update(collection, id, etag, &fields)?;
        let etag = remote.etag.clone();
        self.seen.insert(href.to_owned(), remote);
        Ok(Some(etag))
    }

    fn delete(&mut self, href: &str) -> Result<(), WriteError> {
        let (collection, id) = split(href)?;
        self.seen.remove(href);
        self.service.delete(collection, id)
    }

    fn create(&mut self, href: &str, ics: &str) -> Result<Created, WriteError> {
        let (collection, _) = split(href)?;
        let (uid, fields) = self.todo_of(ics)?;
        let mut remote = self.service.create(collection, &fields)?;
        if remote.fields.parent.is_none() && self.service.held(collection).parent {
            remote.fields.parent = fields.parent.clone();
        }
        self.created.insert(uid, remote.id.clone());
        let href = href_of(collection, &remote.id);
        let created = Created {
            href: href.clone(),
            etag: Some(remote.etag.clone()),
            uid: Some(remote.id.clone()),
            ics: Some(self.object(collection, &remote).ics),
        };
        self.seen.insert(href, remote);
        Ok(created)
    }

    fn carry(&self, href: &str, fresh: &mut Fields, known: &Fields) {
        let collection = split(href).map(|(c, _)| c).ok();
        let held = collection.map_or_else(Held::default, |c| self.service.held(c));
        held.carry(fresh, known);
        if let Some(c) = collection {
            self.service.settle(c, fresh, known);
        }
        if held.attendees {
            for a in &known.attendees {
                if !self.service.holds_attendee(a)
                    && !fresh.attendees.iter().any(|f| f.uri == a.uri)
                {
                    fresh.attendees.push(a.clone());
                }
            }
        }
    }
}

pub fn minutes_of(d: &str) -> Option<u64> {
    let d = d.trim().strip_prefix('+').unwrap_or(d.trim());
    let rest = d.strip_prefix('P')?;
    let (date, time) = rest.split_once('T').unwrap_or((rest, ""));
    let mut total: u64 = 0;
    for (part, units) in [
        (date, &[('W', 7 * 24 * 60), ('D', 24 * 60)][..]),
        (time, &[('H', 60), ('M', 1), ('S', 0)][..]),
    ] {
        let mut n = String::new();
        for c in part.chars() {
            if c.is_ascii_digit() {
                n.push(c);
                continue;
            }
            let (_, per) = units.iter().find(|(u, _)| *u == c)?;
            total = total.checked_add(n.parse::<u64>().ok()?.checked_mul(*per)?)?;
            n.clear();
        }
        if !n.is_empty() {
            return None;
        }
    }
    Some(total)
}

pub fn duration_of(minutes: u64) -> String {
    let (h, m) = (minutes / 60, minutes % 60);
    let mut out = String::from("PT");
    if h > 0 {
        out.push_str(&format!("{h}H"));
    }
    if m > 0 || h == 0 {
        out.push_str(&format!("{m}M"));
    }
    out
}

pub fn day(d: &str) -> &str {
    d.get(..10).unwrap_or(d)
}

pub fn keep_finer(fresh: &mut Fields, known: &Fields) {
    for (f, k) in [
        (&mut fresh.start, &known.start),
        (&mut fresh.due, &known.due),
    ] {
        if let (Some(a), Some(b)) = (f.as_deref(), k.as_deref()) {
            if a.len() == 10 && day(b) == a {
                *f = Some(b.to_owned());
            }
        }
    }
    let same = fresh.estimate.as_deref().and_then(minutes_of)
        == known.estimate.as_deref().and_then(minutes_of);
    if same {
        fresh.estimate = known.estimate.clone();
    }
    if known.priority == 0 && fresh.priority == 5 {
        fresh.priority = 0;
    }
}

pub fn digest(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}
