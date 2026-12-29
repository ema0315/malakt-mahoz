use std::collections::{BTreeMap, HashSet};

use jiff::tz::TimeZone;

use crate::{Calendar, Fields, Input, Item, Local, Outcome, Server};

pub fn zone() -> TimeZone {
    TimeZone::fixed(jiff::tz::offset(9))
}

fn no_normalize(_: &mut Fields) {}

#[derive(Default)]
pub struct App {
    pub href: String,
    pub tasks: BTreeMap<String, Fields>,
    pub items: Vec<Item>,
    pub moved: HashSet<String>,
    next: u32,
    pub errors: Vec<String>,
}

impl App {
    pub fn at(href: &str) -> Self {
        App {
            href: href.to_owned(),
            ..Default::default()
        }
    }

    pub fn input(&self) -> Input {
        Input {
            calendars: vec![Calendar {
                id: "c1".into(),
                href: self.href.clone(),
                name: "タスク".into(),
                token: None,
                read_only: false,
            }],
            items: self.items.clone(),
            locals: self
                .tasks
                .iter()
                .map(|(k, f)| Local {
                    key: k.clone(),
                    calendar: "c1".into(),
                    uid: self
                        .items
                        .iter()
                        .find(|i| i.key.as_deref() == Some(k))
                        .map_or_else(|| format!("uid-{k}"), |i| i.uid.clone()),
                    fields: f.clone(),
                })
                .collect(),
            moved: self.moved.clone(),
            zone: zone(),
            now: "2026-11-28T04:00:00Z".parse().unwrap(),
            normalize: no_normalize,
        }
    }

    pub fn sync<S: Server>(&mut self, server: &mut S) -> Outcome {
        let out = crate::sync(server, &self.input());
        self.items = out.items.clone();
        for item in &mut self.items {
            if item.key.is_none() {
                self.next += 1;
                let key = format!("t{}", self.next);
                self.tasks.insert(key.clone(), item.base.clone());
                item.key = Some(key);
            }
        }
        for u in &out.updates {
            if self.tasks.get(&u.key) == Some(&u.expected) {
                self.tasks.insert(u.key.clone(), u.fields.clone());
            }
        }
        for d in &out.deletes {
            self.tasks.remove(&d.key);
        }
        self.errors
            .extend(out.errors.iter().map(ToString::to_string));
        out
    }

    pub fn task(&mut self, title: &str) -> (String, &mut Fields) {
        let (k, f) = self
            .tasks
            .iter_mut()
            .find(|(_, f)| f.summary == title)
            .unwrap_or_else(|| panic!("{title} がない"));
        (k.clone(), f)
    }

    pub fn add(&mut self, title: &str) -> String {
        self.next += 1;
        let key = format!("t{}", self.next);
        let mut f = Fields::empty();
        f.summary = title.into();
        self.tasks.insert(key.clone(), f);
        key
    }
}
