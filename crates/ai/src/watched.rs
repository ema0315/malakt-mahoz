use malakt_core::pulse::in_shown_language;
use malakt_words::{mark, say};
use std::collections::HashMap;

use malakt_core::prefs::{WATCH_INSTRUCTION, WATCH_MINUTES};
use malakt_core::settings::{WATCH, WATCH_ASK, WATCH_EVERY};
use malakt_core::{Scope, Store, Task, TaskFilter};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::link::{forge, github};
use crate::watch::{format_time, Mark, Progress, Snapshot};

pub const OFF: &str =
    mark!("定期チェックがオフです。set_ai_settings の watch_enabled でオンにできます");
pub const BUSY: &str = mark!("今は定期チェックをできません（ほかの処理が動いています）");
pub const LAST: &str = "ai.watch.last";
const SEEN: &str = "ai.watch.seen";
const MAX_LINKS: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watch {
    pub enabled: bool,
    pub minutes: u32,
    pub instruction: String,
}

impl Default for Watch {
    fn default() -> Self {
        Self {
            enabled: true,
            minutes: 1440,
            instruction: WATCH_INSTRUCTION.to_owned(),
        }
    }
}

impl Watch {
    pub fn read(store: &Store, enabled: bool) -> malakt_core::Result<Self> {
        let usual = Self::default();
        Ok(Self {
            enabled: match store.setting(WATCH.key)? {
                Some(on) => on != "0",
                None => enabled,
            },
            minutes: store
                .setting(WATCH_EVERY)?
                .and_then(|minutes| minutes.parse().ok())
                .filter(|minutes| WATCH_MINUTES.contains(minutes))
                .unwrap_or(usual.minutes),
            instruction: store
                .setting(WATCH_ASK)?
                .filter(|text| !text.trim().is_empty())
                .unwrap_or(usual.instruction),
        })
    }

    pub fn due(&self, last: Option<i64>, now: i64) -> bool {
        self.enabled && last.is_none_or(|last| now - last >= i64::from(self.minutes) * 60)
    }
}

pub fn last(store: &Store) -> Option<i64> {
    let at = store.setting(LAST).ok().flatten();
    at.and_then(|at| at.parse().ok())
}

pub fn start(store: &mut Store, now: i64) -> malakt_core::Result<Option<i64>> {
    let before = last(store);
    store.set_setting(LAST, Some(&now.to_string()))?;
    Ok(before)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Watched {
    GitHub(github::Link),
    Forge(forge::Link),
}

impl Watched {
    pub fn url(&self) -> String {
        match self {
            Self::GitHub(link) => link.url(),
            Self::Forge(link) => link.url(),
        }
    }
}

pub type Target = (Watched, Vec<(String, String)>);

pub fn link_text(task: &Task) -> String {
    let mut text = task.title.clone();
    for url in &task.urls {
        text.push('\n');
        text.push_str(url);
    }
    text.push('\n');
    text.push_str(&task.description);
    text
}

fn targets(store: &Store) -> Result<Vec<Target>, String> {
    let filter = TaskFilter {
        open_only: true,
        ..Default::default()
    };
    let mut tasks = store
        .tasks(Scope::All, &filter)
        .map_err(|e| say!("タスクを読めませんでした: {e}", e))?;
    tasks.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
    let mut targets: Vec<Target> = Vec::new();
    for task in tasks {
        let text = link_text(&task);
        let links = github::find_links(&text)
            .into_iter()
            .filter(|link| matches!(link.kind, github::Kind::Issue(_) | github::Kind::Pull(_)))
            .map(Watched::GitHub)
            .chain(
                forge::find_links(&text)
                    .into_iter()
                    .filter(forge::Link::watchable)
                    .map(Watched::Forge),
            );
        for link in links {
            let entry = (task.id.clone(), task.title.clone());
            match targets.iter().position(|(l, _)| *l == link) {
                Some(ix) => {
                    if !targets[ix].1.contains(&entry) {
                        targets[ix].1.push(entry);
                    }
                }
                None if targets.len() < MAX_LINKS => targets.push((link, vec![entry])),
                None => {}
            }
        }
    }
    Ok(targets)
}

struct Moved {
    link: Watched,
    tasks: Vec<(String, String)>,
    progress: Progress,
    before: Value,
}

pub struct Round {
    pub targets: Vec<Target>,
    last: Option<i64>,
    seen: HashMap<String, Value>,
    now: HashMap<String, Value>,
    moved: Vec<Moved>,
    failed: Vec<String>,
}

impl Round {
    pub fn begin(store: &Store, last: Option<i64>) -> Result<Self, String> {
        let seen = store
            .setting(SEEN)
            .map_err(|e| say!("前回の結果を読めませんでした: {e}", e))?;
        Ok(Self {
            targets: targets(store)?,
            last,
            seen: seen
                .and_then(|seen| serde_json::from_str(&seen).ok())
                .unwrap_or_default(),
            now: HashMap::new(),
            moved: Vec::new(),
            failed: Vec::new(),
        })
    }

    pub fn told(&mut self, (link, tasks): &Target, read: Result<Snapshot, String>) {
        let url = link.url();
        match read {
            Ok(snapshot) => {
                let before = self.seen.get(&url).and_then(Mark::from_json).or_else(|| {
                    self.last.map(|last| Mark {
                        at: format_time(last),
                        state: snapshot.state.clone(),
                    })
                });
                let progress = before.as_ref().and_then(|mark| snapshot.since(mark));
                if let Some((progress, before)) = progress.zip(before) {
                    self.moved.push(Moved {
                        link: link.clone(),
                        tasks: tasks.clone(),
                        progress,
                        before: before.to_json(),
                    });
                }
                self.now.insert(url, snapshot.mark().to_json());
            }
            Err(error) => {
                if let Some(old) = self.seen.remove(&url) {
                    self.now.insert(url.clone(), old);
                }
                self.failed.push(format!("{url}: {error}"));
            }
        }
    }

    pub fn keep_unhandled(&self, store: &mut Store) -> Result<(), String> {
        let mut now = self.now.clone();
        for moved in &self.moved {
            now.insert(moved.link.url(), moved.before.clone());
        }
        Self::save(store, &now)
    }

    pub fn keep(&self, store: &mut Store) -> Result<(), String> {
        Self::save(store, &self.now)
    }

    fn save(store: &mut Store, now: &HashMap<String, Value>) -> Result<(), String> {
        let json = serde_json::to_string(now).map_err(|e| e.to_string())?;
        store
            .set_setting(SEEN, Some(&json))
            .map_err(|e| say!("チェック結果を保存できませんでした: {e}", e))
    }

    pub fn status(&self, at: &str) -> String {
        let mut status = say!(
            "{at} にチェックしました。リンク {links} 件中、進展 {moved} 件。",
            at,
            links = self.targets.len(),
            moved = self.moved.len()
        );
        if !self.failed.is_empty() {
            status.push_str(&say!(
                " 取得できなかったもの: {failed}",
                failed = self.failed.join(" / ")
            ));
        }
        status
    }

    pub fn urls(&self) -> Vec<String> {
        self.moved.iter().map(|moved| moved.link.url()).collect()
    }

    pub fn tasks(&self) -> Vec<(String, String)> {
        let tasks = self.moved.iter().flat_map(|moved| &moved.tasks);
        tasks.cloned().collect()
    }

    pub fn message(&self, me: Option<&str>, instruction: &str) -> Option<String> {
        if self.moved.is_empty() {
            return None;
        }
        let on_github = |moved: &Moved| matches!(moved.link, Watched::GitHub(_));
        let me_note = match me.filter(|_| self.moved.iter().any(on_github)) {
            Some(login) => format!("「自分」はユーザー本人（GitHub の @{login}）です。\n"),
            None => String::new(),
        };
        let mut message = format!(
            "（アプリの定期チェックからの自動のメッセージです）\n\
             タスクに書かれている issue とプルリクエストのリンクに、前回のチェックから進展がありました。\n{me_note}\n指示: {instruction}\n"
        );
        for moved in &self.moved {
            message.push_str(&format!("\n## {}\n関連するタスク:\n", moved.link.url()));
            for (id, title) in &moved.tasks {
                message.push_str(&format!("- {title}（id: {id}）\n"));
            }
            let me = me.filter(|_| on_github(moved));
            message.push_str(&moved.progress.describe(me, |secs| {
                malakt_core::view::format_datetime(secs.saturating_mul(1000))
            }));
        }
        Some(in_shown_language(message))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::Activity;
    use malakt_core::TaskDraft;

    const URL: &str = "https://github.com/q7xk2m/t4hz9w/pull/7";

    fn snapshot(at: &str) -> Snapshot {
        Snapshot {
            title: "k3vn8rtc".into(),
            state: "オープン".into(),
            events: vec![Activity {
                at: at.into(),
                who: "h3nd8wzr".into(),
                what: "コメント".into(),
                body: "名前はまだ無い。".into(),
            }],
        }
    }

    fn check(s: &mut Store, last: Option<i64>, read: Result<Snapshot, String>) -> Round {
        let mut round = Round::begin(s, last).unwrap();
        for target in std::mem::take(&mut round.targets) {
            round.told(&target, read.clone());
            round.targets.push(target);
        }
        round.keep(s).unwrap();
        round
    }

    #[test]
    fn a_check_is_due_when_its_interval_has_passed_and_it_is_on() {
        let mut s = Store::open_in_memory().unwrap();
        assert!(Watch::read(&s, true).unwrap().due(None, 0));
        assert!(!Watch::read(&s, false).unwrap().due(None, 0));
        s.set_setting(WATCH.key, Some("1")).unwrap();
        s.set_setting(WATCH_EVERY, Some("60")).unwrap();
        s.set_setting(LAST, Some("1000")).unwrap();
        let watch = Watch::read(&s, false).unwrap();
        assert_eq!(watch.instruction, WATCH_INSTRUCTION);
        assert!(!watch.due(last(&s), 4599));
        assert!(watch.due(last(&s), 4600));
    }

    #[test]
    fn only_what_moved_since_the_last_check_is_told_with_its_tasks() {
        let mut s = Store::open_in_memory().unwrap();
        let mut draft = TaskDraft::titled("w4n9zt");
        draft.urls = vec![URL.into()];
        let id = s.create_task(None, &draft).unwrap().id;
        let first = check(&mut s, None, Ok(snapshot("2026-11-25T02:00:00Z")));
        assert_eq!(first.message(None, "d8vq5r"), None);
        let moved = check(&mut s, None, Ok(snapshot("2026-11-25T03:00:00Z")));
        let message = moved.message(Some("h3nd8wzr"), "d8vq5r").unwrap();
        for part in [URL, "w4n9zt", &id, "d8vq5r", "自分（@h3nd8wzr）"] {
            assert!(message.contains(part), "{message}");
        }
        assert_eq!(moved.urls(), [URL]);
        assert_eq!(moved.tasks(), [(id, "w4n9zt".to_owned())]);
        moved.keep_unhandled(&mut s).unwrap();
        let again = check(&mut s, None, Ok(snapshot("2026-11-25T03:00:00Z")));
        assert_eq!(again.urls(), [URL]);
        let failed = check(&mut s, None, Err("p2syj7".into()));
        assert!(failed.status("09:00").contains("p2syj7"));
        let same = check(&mut s, None, Ok(snapshot("2026-11-25T03:00:00Z")));
        assert_eq!(same.message(None, "d8vq5r"), None);
    }

    #[test]
    fn progress_no_bot_has_handled_is_told_again_after_the_store_is_opened_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m5zx82");
        let mut s = Store::open(&path).unwrap();
        let mut draft = TaskDraft::titled("w4n9zt");
        draft.urls = vec![URL.into()];
        s.create_task(None, &draft).unwrap();
        check(&mut s, None, Ok(snapshot("2026-11-25T02:00:00Z")));
        let moved = check(&mut s, None, Ok(snapshot("2026-11-25T03:00:00Z")));
        moved.keep_unhandled(&mut s).unwrap();
        let kept = s.setting(SEEN).unwrap();
        drop(s);
        let mut s = Store::open(&path).unwrap();
        Round::begin(&s, None).unwrap();
        assert_eq!(s.setting(SEEN).unwrap(), kept);
        let again = check(&mut s, None, Ok(snapshot("2026-11-25T03:00:00Z")));
        assert_eq!(again.urls(), [URL]);
    }
}
