use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::catch::DEFAULT_PROMPT;
use crate::prefs::WATCH_INSTRUCTION;
use crate::routine::Routine;
use crate::settings::WATCH_ASK;
use crate::{Id, Result, Store};

const KEY: &str = "ai.routine.advice.";
const CHAT: &str = "ai.routine.chat.";
const EXPECT: &str = "ai.expect.";
const EXPECT_CHAT: &str = "ai.expect.chat.";
const NOTHING: &str = "none";
pub const ROUTING_SKILL: &str = "タスクの入れ先";

fn found_work(mut expects: Vec<String>) -> Vec<String> {
    if expects.is_empty() {
        expects.push(NOTHING.to_owned());
    }
    expects
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Catch,
    Watch,
}

impl Trigger {
    const ALL: [Trigger; 2] = [Trigger::Catch, Trigger::Watch];

    fn key(self) -> String {
        let name = match self {
            Trigger::Catch => "catch",
            Trigger::Watch => "watch",
        };
        format!("{EXPECT}{name}")
    }

    fn usual(self) -> &'static str {
        match self {
            Trigger::Catch => DEFAULT_PROMPT,
            Trigger::Watch => WATCH_INSTRUCTION,
        }
    }

    fn fixed(self, instruction: &str) -> &'static [&'static str] {
        if !(instruction.is_empty() || instruction == self.usual()) {
            return &[];
        }
        match self {
            Trigger::Catch => &["tool:create_task"],
            Trigger::Watch => &["tool:add_comment", "tool:update_task", "program:gh"],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub trigger: Trigger,
    pub name: String,
    pub instruction: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    of: String,
    #[serde(default)]
    asked: bool,
    #[serde(default)]
    risk: String,
    #[serde(default)]
    fix: String,
    #[serde(default)]
    expects: Vec<String>,
    #[serde(default)]
    failed: bool,
    #[serde(default)]
    retried: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Advice {
    pub risk: String,
    pub fix: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Judged {
    pub expects: Vec<String>,
    pub advice: Option<Advice>,
}

fn basis(r: &Routine) -> Result<String> {
    Ok(serde_json::to_string(&(
        &r.prompt,
        &r.bot_id,
        &r.workspace_id,
    ))?)
}

fn key(id: &str) -> String {
    format!("{KEY}{id}")
}

impl Store {
    fn kept_advice(&self, id: &str) -> Result<Option<Kept>> {
        Ok(self
            .setting(&key(id))?
            .and_then(|text| serde_json::from_str(&text).ok()))
    }

    fn keep_advice(&mut self, id: &str, kept: &Kept) -> Result<()> {
        self.set_setting(&key(id), Some(&serde_json::to_string(kept)?))
    }

    pub fn want_advice(&mut self, r: &Routine) -> Result<()> {
        if !r.hook || r.prompt.is_empty() {
            return Ok(());
        }
        let of = basis(r)?;
        if self.kept_advice(&r.id)?.is_some_and(|kept| kept.of == of) {
            return Ok(());
        }
        let wanted = Kept {
            of,
            ..Kept::default()
        };
        self.keep_advice(&r.id, &wanted)
    }

    pub fn claim_advice(&mut self) -> Result<Option<Routine>> {
        for found in self.setting_keys(&format!("{KEY}*"))? {
            let id: Id = found[KEY.len()..].to_owned();
            let Some(kept) = self.kept_advice(&id)?.filter(|kept| !kept.asked) else {
                continue;
            };
            let Ok(routine) = self.routine(&id) else {
                continue;
            };
            if !routine.hook || kept.of != basis(&routine)? {
                continue;
            }
            self.keep_advice(
                &id,
                &Kept {
                    asked: true,
                    ..kept
                },
            )?;
            return Ok(Some(routine));
        }
        Ok(None)
    }

    pub fn advised(&mut self, asked: &Routine, judged: Option<Judged>) -> Result<bool> {
        let of = basis(asked)?;
        if basis(&self.routine(&asked.id)?)? != of {
            return Ok(false);
        }
        let Some(judged) = judged else {
            if let Some(kept) = self.kept_advice(&asked.id)?.filter(|kept| kept.of == of) {
                let failed = Kept {
                    failed: true,
                    ..kept
                };
                self.keep_advice(&asked.id, &failed)?;
            }
            return Ok(false);
        };
        let offered = judged.advice.is_some();
        let (risk, fix) = judged
            .advice
            .map_or_else(Default::default, |a| (a.risk, a.fix));
        self.keep_advice(
            &asked.id,
            &Kept {
                of,
                asked: true,
                risk,
                fix,
                expects: found_work(judged.expects),
                ..Kept::default()
            },
        )?;
        Ok(offered)
    }

    pub fn retry_advice(&mut self, id: &str) -> Result<bool> {
        let of = basis(&self.routine(id)?)?;
        let kept = self.kept_advice(id)?;
        let Some(kept) = kept.filter(|k| k.of == of && k.failed && !k.retried) else {
            return Ok(false);
        };
        let again = Kept {
            asked: false,
            failed: false,
            retried: true,
            ..kept
        };
        self.keep_advice(id, &again)?;
        Ok(true)
    }

    pub fn expected(&self, r: &Routine) -> Result<Vec<String>> {
        let of = basis(r)?;
        Ok(self
            .kept_advice(&r.id)?
            .filter(|kept| kept.of == of)
            .map(|kept| kept.expects)
            .unwrap_or_default())
    }

    fn expectations(&self, trigger: Trigger) -> Result<BTreeMap<String, Kept>> {
        Ok(self
            .setting(&trigger.key())?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    fn keep_expectations(&mut self, trigger: Trigger, all: &BTreeMap<String, Kept>) -> Result<()> {
        self.set_setting(&trigger.key(), Some(&serde_json::to_string(all)?))
    }

    fn instructed(&self, trigger: Trigger) -> Result<Vec<(String, String)>> {
        let mut found: Vec<(String, String)> = match trigger {
            Trigger::Catch => self
                .catch_rules()?
                .into_iter()
                .filter(|rule| rule.enabled)
                .map(|rule| (rule.name, rule.prompt.trim().to_owned()))
                .collect(),
            Trigger::Watch => {
                let asked = self.setting(WATCH_ASK)?.unwrap_or_default();
                vec![("GitHub".to_owned(), asked.trim().to_owned())]
            }
        };
        found.retain(|(_, asked)| !asked.is_empty() && trigger.fixed(asked).is_empty());
        Ok(found)
    }

    pub fn want_expects(&mut self) -> Result<bool> {
        let mut wanted = false;
        for trigger in Trigger::ALL {
            let mut all = self.expectations(trigger)?;
            let mut changed = false;
            for (_, instruction) in self.instructed(trigger)? {
                match all.get_mut(&instruction) {
                    None => {
                        all.insert(instruction, Kept::default());
                        changed = true;
                    }
                    Some(kept) if kept.failed && !kept.retried => {
                        kept.asked = false;
                        kept.failed = false;
                        kept.retried = true;
                        changed = true;
                    }
                    Some(_) => {}
                }
            }
            if changed {
                self.keep_expectations(trigger, &all)?;
                wanted = true;
            }
        }
        Ok(wanted)
    }

    pub fn claim_expects(&mut self) -> Result<Option<Wanted>> {
        for trigger in Trigger::ALL {
            let mut all = self.expectations(trigger)?;
            if all.values().all(|kept| kept.asked) {
                continue;
            }
            for (name, instruction) in self.instructed(trigger)? {
                let Some(kept) = all.get_mut(&instruction).filter(|kept| !kept.asked) else {
                    continue;
                };
                kept.asked = true;
                self.keep_expectations(trigger, &all)?;
                return Ok(Some(Wanted {
                    trigger,
                    name,
                    instruction,
                }));
            }
        }
        Ok(None)
    }

    pub fn expects_judged(&mut self, wanted: &Wanted, expects: Option<Vec<String>>) -> Result<()> {
        let mut all = self.expectations(wanted.trigger)?;
        let Some(kept) = all.get_mut(&wanted.instruction) else {
            return Ok(());
        };
        match expects {
            Some(expects) => kept.expects.extend(found_work(expects)),
            None => kept.failed = true,
        }
        self.keep_expectations(wanted.trigger, &all)
    }

    pub fn expected_for(&self, trigger: Trigger, instruction: &str) -> Result<Vec<String>> {
        let instruction = instruction.trim();
        let mut expected: Vec<String> = trigger
            .fixed(instruction)
            .iter()
            .map(|one| (*one).to_owned())
            .collect();
        if let Some(kept) = self.expectations(trigger)?.remove(instruction) {
            expected.extend(kept.expects);
        }
        Ok(expected)
    }

    pub fn start_expecting(
        &mut self,
        chat: &str,
        trigger: Trigger,
        instruction: &str,
    ) -> Result<()> {
        let kept = serde_json::to_string(&(trigger, instruction.trim()))?;
        self.set_setting(&format!("{EXPECT_CHAT}{chat}"), Some(&kept))
    }

    fn expecting_in(&self, chat: &str) -> Result<Option<(Trigger, String)>> {
        Ok(self
            .setting(&format!("{EXPECT_CHAT}{chat}"))?
            .and_then(|text| serde_json::from_str(&text).ok()))
    }

    pub fn start_hooked(&mut self, chat: &str, routine: &str) -> Result<()> {
        self.set_setting(&format!("{CHAT}{chat}"), Some(routine))
    }

    fn hooked_in(&self, chat: &str) -> Result<Option<Routine>> {
        let id = self.setting(&format!("{CHAT}{chat}"))?;
        Ok(id.and_then(|id| self.routine(&id).ok()))
    }

    pub fn expected_in(&self, chat: &str) -> Result<Vec<String>> {
        let mut expected = match self.hooked_in(chat)? {
            Some(routine) => self.expected(&routine)?,
            None => match self.expecting_in(chat)? {
                Some((trigger, instruction)) => self.expected_for(trigger, &instruction)?,
                None => Vec::new(),
            },
        };
        if expected.iter().any(|work| work == "tool:create_task") {
            let skills = self.ai_skills(None)?.into_iter();
            let routing = skills.filter(|skill| skill.name == ROUTING_SKILL);
            expected.extend(routing.map(|skill| format!("skill:{}", skill.id)));
        }
        Ok(expected)
    }

    pub fn learn_in(&mut self, chat: &str, operations: &[String]) -> Result<()> {
        let Some(routine) = self.hooked_in(chat)? else {
            let Some((trigger, instruction)) = self.expecting_in(chat)? else {
                return Ok(());
            };
            let mut all = self.expectations(trigger)?;
            let kept = all.entry(instruction).or_insert_with(|| Kept {
                asked: true,
                ..Kept::default()
            });
            kept.expects.extend_from_slice(operations);
            return self.keep_expectations(trigger, &all);
        };
        let of = basis(&routine)?;
        let Some(mut kept) = self.kept_advice(&routine.id)?.filter(|kept| kept.of == of) else {
            return Ok(());
        };
        kept.expects.extend_from_slice(operations);
        self.keep_advice(&routine.id, &kept)
    }

    pub fn advice(&self, r: &Routine) -> Result<Option<Advice>> {
        if !r.hook {
            return Ok(None);
        }
        let of = basis(r)?;
        Ok(self
            .kept_advice(&r.id)?
            .filter(|kept| kept.of == of && !kept.risk.is_empty())
            .map(|kept| Advice {
                risk: kept.risk,
                fix: kept.fix,
            }))
    }

    pub fn close_advice(&mut self, id: &str) -> Result<()> {
        let of = basis(&self.routine(id)?)?;
        let expects = self.kept_advice(id)?.map(|kept| kept.expects);
        self.keep_advice(
            id,
            &Kept {
                of,
                asked: true,
                expects: expects.unwrap_or_default(),
                ..Kept::default()
            },
        )
    }

    pub fn take_advice(&mut self, id: &str, now: &str) -> Result<()> {
        let Some(advice) = self.advice(&self.routine(id)?)? else {
            return Ok(());
        };
        let patch = crate::routine::RoutinePatch {
            prompt: Some(advice.fix),
            ..Default::default()
        };
        self.update_routine(id, &patch, now)?;
        self.close_advice(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routine::RoutinePatch;

    const NOW: &str = "2030-07-11 09:00";

    fn hooked(s: &mut Store) -> Routine {
        let made = s.create_routine(None, None, "q7xk2mvp", None, NOW).unwrap();
        let patch = RoutinePatch {
            hook: Some(true),
            prompt: Some("吾輩は猫である。".into()),
            ..RoutinePatch::default()
        };
        let r = s.update_routine(&made.id, &patch, NOW).unwrap();
        s.want_advice(&r).unwrap();
        r
    }

    fn advice() -> Option<Advice> {
        Some(Advice {
            risk: "名前はまだ無い。".into(),
            fix: "どこで生れたか".into(),
        })
    }

    fn found() -> Option<Judged> {
        Some(Judged {
            expects: vec!["tool:create_task".into()],
            advice: advice(),
        })
    }

    fn prompted(s: &mut Store, id: &str, prompt: &str) {
        let patch = RoutinePatch {
            prompt: Some(prompt.into()),
            ..RoutinePatch::default()
        };
        let r = s.update_routine(id, &patch, NOW).unwrap();
        s.want_advice(&r).unwrap();
    }

    #[test]
    fn a_webhook_routine_is_judged_once_until_its_content_changes() {
        let mut s = Store::open_in_memory().unwrap();
        let r = hooked(&mut s);
        assert_eq!(s.claim_advice().unwrap().unwrap().id, r.id);
        assert!(s.claim_advice().unwrap().is_none());
        assert!(s.advised(&r, found()).unwrap());
        assert_eq!(s.advice(&r).unwrap(), advice());
        s.close_advice(&r.id).unwrap();
        let patch = RoutinePatch {
            name: Some("y9fz3wqd".into()),
            ..RoutinePatch::default()
        };
        let renamed = s.update_routine(&r.id, &patch, NOW).unwrap();
        s.want_advice(&renamed).unwrap();
        assert!(s.claim_advice().unwrap().is_none());
        assert!(s.advice(&s.routine(&r.id).unwrap()).unwrap().is_none());
        prompted(&mut s, &r.id, "とんと見当がつかぬ。");
        assert_eq!(s.claim_advice().unwrap().unwrap().id, r.id);
    }

    #[test]
    fn taking_the_advice_rewrites_the_instruction_and_asks_nothing_more() {
        let mut s = Store::open_in_memory().unwrap();
        let r = hooked(&mut s);
        s.claim_advice().unwrap();
        s.advised(&r, found()).unwrap();
        s.take_advice(&r.id, NOW).unwrap();
        let now = s.routine(&r.id).unwrap();
        assert_eq!(now.prompt, "どこで生れたか");
        assert_eq!(s.expected(&now).unwrap(), ["tool:create_task"]);
        assert!(s.advice(&now).unwrap().is_none());
        assert!(s.claim_advice().unwrap().is_none());
    }

    #[test]
    fn what_a_person_allows_in_a_webhook_chat_joins_the_expected_work() {
        let mut s = Store::open_in_memory().unwrap();
        let r = hooked(&mut s);
        s.claim_advice().unwrap();
        s.advised(&r, found()).unwrap();
        assert!(s.expected_in("t4hz9w").unwrap().is_empty());
        s.start_hooked("t4hz9w", &r.id).unwrap();
        assert_eq!(s.expected_in("t4hz9w").unwrap(), ["tool:create_task"]);
        s.learn_in("t4hz9w", &["program:gh".into()]).unwrap();
        assert_eq!(
            s.expected_in("t4hz9w").unwrap(),
            ["tool:create_task", "program:gh"]
        );
    }

    #[test]
    fn a_failed_judgment_is_tried_once_more() {
        let mut s = Store::open_in_memory().unwrap();
        let r = hooked(&mut s);
        s.claim_advice().unwrap();
        assert!(!s.retry_advice(&r.id).unwrap());
        s.advised(&r, None).unwrap();
        assert!(s.claim_advice().unwrap().is_none());
        assert!(s.retry_advice(&r.id).unwrap());
        assert_eq!(s.claim_advice().unwrap().unwrap().id, r.id);
        s.advised(&r, None).unwrap();
        assert!(!s.retry_advice(&r.id).unwrap());
    }

    #[test]
    fn what_was_judged_survives_reopening_and_stays_with_its_routine() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut s = Store::open(&path).unwrap();
        let r = hooked(&mut s);
        drop(s);
        let mut s = Store::open(&path).unwrap();
        assert_eq!(s.claim_advice().unwrap().unwrap().id, r.id);
        s.advised(&r, found()).unwrap();
        let other = hooked(&mut s);
        drop(s);
        let mut s = Store::open(&path).unwrap();
        assert_eq!(s.advice(&r).unwrap(), advice());
        assert_eq!(s.expected(&r).unwrap(), ["tool:create_task"]);
        assert!(s.advice(&other).unwrap().is_none());
        assert!(s.expected(&other).unwrap().is_empty());
        s.close_advice(&r.id).unwrap();
        drop(s);
        let s = Store::open(&path).unwrap();
        assert!(s.advice(&r).unwrap().is_none());
        assert_eq!(s.expected(&r).unwrap(), ["tool:create_task"]);
    }

    #[test]
    fn advice_on_content_that_has_since_changed_is_dropped() {
        let mut s = Store::open_in_memory().unwrap();
        let r = hooked(&mut s);
        s.claim_advice().unwrap();
        prompted(&mut s, &r.id, "とんと見当がつかぬ。");
        assert!(!s.advised(&r, found()).unwrap());
        assert!(s.advice(&s.routine(&r.id).unwrap()).unwrap().is_none());
    }

    #[test]
    fn a_judgment_that_finds_no_change_is_told_apart_from_no_judgment() {
        let mut s = Store::open_in_memory().unwrap();
        let r = hooked(&mut s);
        s.claim_advice().unwrap();
        assert!(s.expected(&r).unwrap().is_empty());
        s.advised(&r, Some(Judged::default())).unwrap();
        assert_eq!(s.expected(&r).unwrap(), [NOTHING]);
        ruled(&mut s, "名前はまだ無い。");
        s.want_expects().unwrap();
        let wanted = s.claim_expects().unwrap().unwrap();
        s.expects_judged(&wanted, Some(Vec::new())).unwrap();
        assert_eq!(
            s.expected_for(Trigger::Catch, "名前はまだ無い。").unwrap(),
            [NOTHING]
        );
    }

    fn ruled(s: &mut Store, prompt: &str) {
        let rule = s.create_catch_rule("q7xk2mvp").unwrap();
        let patch = crate::catch::CatchPatch {
            prompt: Some(prompt.into()),
            ..Default::default()
        };
        s.update_catch_rule(&rule.id, &patch).unwrap();
    }

    #[test]
    fn the_built_in_instructions_expect_fixed_work_without_being_judged() {
        let mut s = Store::open_in_memory().unwrap();
        ruled(&mut s, "");
        assert!(!s.want_expects().unwrap());
        assert!(s.claim_expects().unwrap().is_none());
        assert_eq!(
            s.expected_for(Trigger::Catch, "").unwrap(),
            ["tool:create_task"]
        );
        s.start_expecting("t4hz9w", Trigger::Watch, WATCH_INSTRUCTION)
            .unwrap();
        assert!(s
            .expected_in("t4hz9w")
            .unwrap()
            .contains(&"tool:add_comment".to_owned()));
    }

    #[test]
    fn a_written_instruction_is_judged_once_and_keeps_what_a_person_allows() {
        let mut s = Store::open_in_memory().unwrap();
        ruled(&mut s, "吾輩は猫である。");
        s.set_setting(WATCH_ASK, Some("名前はまだ無い。")).unwrap();
        assert!(s.want_expects().unwrap());
        assert!(!s.want_expects().unwrap());
        let caught = s.claim_expects().unwrap().unwrap();
        assert_eq!(caught.trigger, Trigger::Catch);
        assert_eq!(caught.name, "q7xk2mvp");
        s.expects_judged(&caught, Some(vec!["tool:add_comment".into()]))
            .unwrap();
        let watch = s.claim_expects().unwrap().unwrap();
        assert_eq!(watch.instruction, "名前はまだ無い。");
        assert!(s.claim_expects().unwrap().is_none());
        s.expects_judged(&watch, None).unwrap();
        assert!(s.want_expects().unwrap());
        assert_eq!(s.claim_expects().unwrap().unwrap(), watch);
        s.expects_judged(&watch, None).unwrap();
        assert!(!s.want_expects().unwrap());
        s.start_expecting("t4hz9w", Trigger::Catch, "吾輩は猫である。")
            .unwrap();
        s.learn_in("t4hz9w", &["program:gh".into()]).unwrap();
        assert_eq!(
            s.expected_in("t4hz9w").unwrap(),
            ["tool:add_comment", "program:gh"]
        );
    }

    #[test]
    fn the_built_in_watch_instruction_written_out_is_not_judged() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_setting(WATCH_ASK, Some(WATCH_INSTRUCTION)).unwrap();
        assert!(!s.want_expects().unwrap());
        assert!(s.claim_expects().unwrap().is_none());
    }
}
