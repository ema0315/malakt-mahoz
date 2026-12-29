use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::store::Store;
use crate::Result;

pub const SETTING: &str = "tutorial";

const SITE: &str = "https://malakt-mahoz.ema0315.link";

const GUIDES: [(&str, &str); 5] = [
    ("acp-claude", "bot-claude-code"),
    ("acp-codex", "bot-codex"),
    ("acp-agy", "bot-antigravity"),
    ("acp-cursor", "bot-cursor"),
    ("acp-grok", "bot-grok"),
];

pub fn guide_url(service: &str, japanese: bool) -> Option<String> {
    let (_, page) = GUIDES.iter().find(|(id, _)| *id == service)?;
    let lang = if japanese { "/ja" } else { "" };
    Some(format!("{SITE}{lang}/docs/{page}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Step {
    AddTask,
    CompleteTask,
    Choose,
    Send,
}

const TASK_STEPS: [Step; 2] = [Step::AddTask, Step::CompleteTask];
const BOT_STEPS: [Step; 2] = [Step::Choose, Step::Send];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Counts {
    pub tasks: u64,
    pub completed: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    pub answered: bool,
    pub on: bool,
    done: BTreeSet<Step>,
    base: Option<Counts>,
}

impl Progress {
    pub fn start(&mut self, now: Counts) {
        self.answered = true;
        self.on = true;
        if TASK_STEPS
            .iter()
            .chain(&BOT_STEPS)
            .all(|step| self.done.contains(step))
        {
            self.done.clear();
            self.base = None;
        }
        self.base.get_or_insert(now);
    }

    pub fn close(&mut self) {
        self.answered = true;
        self.on = false;
    }

    pub fn mark(&mut self, step: Step) -> bool {
        self.on && self.done.insert(step)
    }

    pub fn observe(&mut self, now: Counts) -> bool {
        if !self.on {
            return false;
        }
        let base = self.base.get_or_insert(now);
        let lowered = Counts {
            tasks: base.tasks.min(now.tasks),
            completed: base.completed.min(now.completed),
        };
        let mut changed = lowered != *base;
        *base = lowered;
        if now.tasks > lowered.tasks {
            changed |= self.done.insert(Step::AddTask);
        }
        if now.completed > lowered.completed {
            changed |= self.done.insert(Step::CompleteTask);
        }
        changed
    }

    fn next(&self, steps: &[Step]) -> Option<Step> {
        steps
            .iter()
            .copied()
            .find(|step| self.on && !self.done.contains(step))
    }

    pub fn task_step(&self) -> Option<Step> {
        self.next(&TASK_STEPS)
    }

    pub fn bot_step(&self) -> Option<Step> {
        self.next(&BOT_STEPS)
    }
}

impl Store {
    pub fn tutorial(&self) -> Result<Progress> {
        match self.setting(SETTING)? {
            Some(saved) => Ok(serde_json::from_str(&saved)?),
            None => Ok(Progress::default()),
        }
    }

    pub fn save_tutorial(&mut self, progress: &Progress) -> Result<()> {
        let saved = serde_json::to_string(progress)?;
        self.set_setting(SETTING, Some(&saved))
    }

    pub fn tutorial_counts(&self) -> Result<Counts> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*), COUNT(completed_at) FROM tasks",
            [],
            |row| {
                Ok(Counts {
                    tasks: row.get::<_, i64>(0)?.unsigned_abs(),
                    completed: row.get::<_, i64>(1)?.unsigned_abs(),
                })
            },
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Status, TaskDraft};

    fn counts(tasks: u64, completed: u64) -> Counts {
        Counts { tasks, completed }
    }

    #[test]
    fn progress_comes_back_as_it_was_saved() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(store.tutorial().unwrap(), Progress::default());
        let mut progress = Progress::default();
        progress.start(counts(3, 1));
        progress.mark(Step::Choose);
        store.save_tutorial(&progress).unwrap();
        assert_eq!(store.tutorial().unwrap(), progress);
    }

    #[test]
    fn only_tasks_added_and_completed_after_the_start_count() {
        let mut progress = Progress::default();
        assert!(!progress.observe(counts(9, 9)));
        assert_eq!(progress.task_step(), None);
        progress.start(counts(3, 1));
        assert_eq!(progress.task_step(), Some(Step::AddTask));
        assert!(!progress.observe(counts(3, 1)));
        assert!(progress.observe(counts(4, 1)));
        assert_eq!(progress.task_step(), Some(Step::CompleteTask));
        assert!(progress.observe(counts(4, 2)));
        assert_eq!(progress.task_step(), None);
    }

    #[test]
    fn a_task_added_after_others_were_deleted_still_counts() {
        let mut progress = Progress::default();
        progress.start(counts(3, 0));
        assert!(progress.observe(counts(1, 0)));
        assert!(progress.observe(counts(2, 0)));
        assert_eq!(progress.task_step(), Some(Step::CompleteTask));
    }

    #[test]
    fn closing_and_starting_again_goes_on_from_the_same_step() {
        let mut progress = Progress::default();
        progress.start(counts(0, 0));
        assert!(progress.mark(Step::Choose));
        progress.close();
        assert_eq!(progress.bot_step(), None);
        assert!(!progress.mark(Step::Send));
        progress.start(counts(5, 5));
        assert_eq!(progress.bot_step(), Some(Step::Send));
        assert_eq!(progress.task_step(), Some(Step::AddTask));
    }

    #[test]
    fn starting_a_finished_tutorial_begins_again() {
        let mut progress = Progress::default();
        progress.start(counts(0, 0));
        for step in [Step::AddTask, Step::CompleteTask, Step::Choose, Step::Send] {
            progress.mark(step);
        }
        progress.start(counts(1, 1));
        assert_eq!(progress.task_step(), Some(Step::AddTask));
        assert_eq!(progress.bot_step(), Some(Step::Choose));
        assert!(!progress.observe(counts(1, 1)));
    }

    #[test]
    fn the_counts_are_read_from_the_stored_tasks() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(store.tutorial_counts().unwrap(), counts(0, 0));
        store
            .create_task(None, &TaskDraft::titled("q7xk2mvp"))
            .unwrap();
        let done = TaskDraft {
            status: Status::Completed,
            ..TaskDraft::titled("h3ndw8rz")
        };
        store.create_task(None, &done).unwrap();
        assert_eq!(store.tutorial_counts().unwrap(), counts(2, 1));
    }

    #[test]
    fn each_built_in_agent_of_the_tutorial_has_its_page() {
        assert_eq!(
            guide_url("acp-claude", true).unwrap(),
            "https://malakt-mahoz.ema0315.link/ja/docs/bot-claude-code"
        );
        assert_eq!(
            guide_url("acp-grok", false).unwrap(),
            "https://malakt-mahoz.ema0315.link/docs/bot-grok"
        );
        assert_eq!(guide_url("acp-qwen", true), None);
    }
}
