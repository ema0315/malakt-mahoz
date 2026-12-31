use malakt_core::prefs::WATCH_MINUTES;
use malakt_core::settings::{
    Switch, ARRANGE, AUTO_RUN, BROWSER_LINKS, CATCH_BROWSER, CATCH_OS, SLACK_BROWSER, TRACK, WATCH,
    WATCH_ASK, WATCH_EVERY,
};
use malakt_core::Store;
use serde_json::{json, Value};

use crate::view_args::{bool_arg, str_arg};
use crate::watched::Watch;

const SWITCHES: [(&str, Switch); 8] = [
    ("arrange", ARRANGE),
    ("track", TRACK),
    ("browser_links", BROWSER_LINKS),
    ("slack_browser", SLACK_BROWSER),
    ("auto_run", AUTO_RUN),
    ("catch_os", CATCH_OS),
    ("catch_browser", CATCH_BROWSER),
    ("watch_enabled", WATCH),
];
const MINUTES_ROW: &str = "AiWatchMinutes";
const ASK_ROW: &str = "AiWatchInstruction";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SettingsPatch {
    pub switches: Vec<(Switch, bool)>,
    pub minutes: Option<u32>,
    pub instruction: Option<String>,
}

impl SettingsPatch {
    pub fn from_args(args: &Value) -> Result<Self, String> {
        let mut patch = Self::default();
        for (arg, switch) in SWITCHES {
            if let Some(on) = bool_arg(args, arg)? {
                patch.switches.push((switch, on));
            }
        }
        if let Some(v) = args.get("watch_minutes") {
            let minutes = v
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| WATCH_MINUTES.contains(n))
                .ok_or_else(|| {
                    format!("watch_minutes は 60 / 180 / 360 / 720 / 1440 のどれかです: {v}")
                })?;
            patch.minutes = Some(minutes);
        }
        if let Some(text) = str_arg(args, "watch_instruction") {
            if text.trim().is_empty() {
                return Err("watch_instruction が空です".into());
            }
            patch.instruction = Some(text.to_owned());
        }
        Ok(patch)
    }

    pub fn to_json(&self) -> Value {
        let mut args = json!({});
        for (switch, on) in &self.switches {
            if let Some((arg, _)) = SWITCHES.iter().find(|(_, row)| row == switch) {
                args[*arg] = json!(on);
            }
        }
        if let Some(minutes) = self.minutes {
            args["watch_minutes"] = json!(minutes);
        }
        if let Some(text) = &self.instruction {
            args["watch_instruction"] = json!(text);
        }
        args
    }

    pub fn has_row(id: &str) -> bool {
        [MINUTES_ROW, ASK_ROW].contains(&id) || SWITCHES.iter().any(|(_, row)| row.id == id)
    }

    pub fn from_row(id: &str, value: &Value) -> Option<Self> {
        let mut patch = Self::default();
        match id {
            MINUTES_ROW => patch.minutes = Some(value.as_str()?.parse().ok()?),
            ASK_ROW => {
                patch.instruction = Some(value.as_str().unwrap_or_default().trim().to_owned());
            }
            _ => {
                let (_, switch) = SWITCHES.into_iter().find(|(_, row)| row.id == id)?;
                let on = match value {
                    Value::Bool(on) => *on,
                    value => value.as_str()?.parse().ok()?,
                };
                patch.switches.push((switch, on));
            }
        }
        Some(patch)
    }

    pub fn on(&self, switch: Switch) -> Option<bool> {
        let mut switches = self.switches.iter();
        switches.find(|(row, _)| *row == switch).map(|(_, on)| *on)
    }

    pub fn watch(&self, now: &Watch) -> Watch {
        Watch {
            enabled: self.on(WATCH).unwrap_or(now.enabled),
            minutes: self.minutes.unwrap_or(now.minutes),
            instruction: self
                .instruction
                .clone()
                .unwrap_or_else(|| now.instruction.clone()),
        }
    }

    pub fn write(&self, store: &mut Store) -> malakt_core::Result<()> {
        for (switch, on) in &self.switches {
            switch.write(store, *on)?;
        }
        if let Some(minutes) = self.minutes {
            store.set_setting(WATCH_EVERY, Some(&minutes.to_string()))?;
        }
        if let Some(text) = &self.instruction {
            store.set_setting(WATCH_ASK, Some(text.trim()))?;
            store.want_expects()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_and_a_row_of_the_screen_change_the_same_setting() {
        for (arg, switch) in SWITCHES {
            let tool = SettingsPatch::from_args(&json!({arg: true})).unwrap();
            for value in [json!(true), json!("true")] {
                assert_eq!(
                    SettingsPatch::from_row(switch.id, &value),
                    Some(tool.clone())
                );
            }
            assert!(SettingsPatch::has_row(switch.id));
            assert_eq!(tool.on(switch), Some(true));
        }
        let tool = SettingsPatch::from_args(&json!({"watch_minutes": 180})).unwrap();
        assert_eq!(
            SettingsPatch::from_row(MINUTES_ROW, &json!("180")),
            Some(tool)
        );
        let tool = SettingsPatch::from_args(&json!({"watch_instruction": "吾輩"})).unwrap();
        assert_eq!(
            SettingsPatch::from_row(ASK_ROW, &json!(" 吾輩 ")),
            Some(tool)
        );
        assert!(!SettingsPatch::has_row("AiShell"));
    }

    #[test]
    fn settings_are_told_with_the_types_the_tool_takes() {
        let mut args = json!({"watch_minutes": 60, "watch_instruction": "吾輩"});
        for (at, (arg, _)) in SWITCHES.into_iter().enumerate() {
            args[arg] = json!(at % 2 == 0);
        }
        assert_eq!(SettingsPatch::from_args(&args).unwrap().to_json(), args);
    }

    #[test]
    fn only_the_listed_watch_times_are_taken() {
        for (minutes, taken) in [(59, false), (60, true), (1440, true), (1441, false)] {
            let patch = SettingsPatch::from_args(&json!({"watch_minutes": minutes}));
            assert_eq!(patch.is_ok(), taken, "{minutes}");
        }
    }

    #[test]
    fn what_is_written_reads_back_and_the_rest_stays() {
        let mut s = Store::open_in_memory().unwrap();
        let args = json!({"track": false, "watch_enabled": false, "watch_minutes": 60});
        let patch = SettingsPatch::from_args(&args).unwrap();
        let before = Watch::read(&s, true).unwrap();
        patch.write(&mut s).unwrap();
        assert!(!TRACK.read(&s).unwrap() && ARRANGE.read(&s).unwrap());
        let now = Watch::read(&s, true).unwrap();
        assert_eq!(now, patch.watch(&before));
        assert_eq!((now.enabled, now.minutes), (false, 60));
        assert_eq!(now.instruction, before.instruction);
    }
}
