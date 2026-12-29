use serde::{Deserialize, Serialize};

use crate::model::new_id;
use crate::{Result, Store};

const OPEN_KEY: &str = "feel.ab.open";
const PICK_PREFIX: &str = "feel.ab.pick.";

pub const BACK: Trial = Trial {
    id: "back-time",
    a: 0.2,
    b: 0.15,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trial {
    pub id: &'static str,
    pub a: f64,
    pub b: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    A,
    B,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Open {
    pub trial: String,
    pub swapped: bool,
    pub second: bool,
    pub shut: bool,
    #[serde(default)]
    pub build: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pick {
    pub trial: String,
    pub side: Side,
    pub value: f64,
    pub note: String,
    pub at: i64,
}

impl Open {
    pub fn side(&self) -> Side {
        if self.swapped == self.second {
            Side::A
        } else {
            Side::B
        }
    }
}

impl Trial {
    pub fn value(&self, side: Side) -> f64 {
        match side {
            Side::A => self.a,
            Side::B => self.b,
        }
    }
}

impl Store {
    pub fn feel_open(&self) -> Result<Option<Open>> {
        Ok(self.feel_last()?.filter(|open| !open.shut))
    }

    fn feel_last(&self) -> Result<Option<Open>> {
        Ok(self
            .setting(OPEN_KEY)?
            .and_then(|text| serde_json::from_str(&text).ok()))
    }

    fn keep_feel_open(&mut self, open: &Open) -> Result<()> {
        let text = serde_json::json!(open).to_string();
        self.set_setting(OPEN_KEY, Some(&text))
    }

    pub fn start_feel(&mut self, trial: &Trial) -> Result<()> {
        let last = self.feel_last()?;
        let build = last
            .as_ref()
            .map(|last| last.build.clone())
            .unwrap_or_default();
        let swapped = match last {
            Some(last) if last.trial == trial.id => !last.swapped,
            _ => rand::random(),
        };
        self.keep_feel_open(&Open {
            trial: trial.id.to_owned(),
            swapped,
            second: false,
            shut: false,
            build,
        })
    }

    pub fn offer_feel(&mut self, trial: &Trial, build: Option<&str>) -> Result<()> {
        let Some(build) = build.filter(|build| !build.is_empty()) else {
            return Ok(());
        };
        let offered = self.feel_last()?.is_some_and(|last| last.build == build);
        if offered || self.feel_picks()?.iter().any(|pick| pick.trial == trial.id) {
            return Ok(());
        }
        self.start_feel(trial)?;
        match self.feel_open()? {
            Some(open) => self.keep_feel_open(&Open {
                build: build.to_owned(),
                ..open
            }),
            None => Ok(()),
        }
    }

    pub fn show_feel(&mut self, second: bool) -> Result<()> {
        match self.feel_open()? {
            Some(open) => self.keep_feel_open(&Open { second, ..open }),
            None => Ok(()),
        }
    }

    pub fn feel_value(&self, trial: &Trial) -> Result<f64> {
        if let Some(open) = self.feel_open()?.filter(|open| open.trial == trial.id) {
            return Ok(trial.value(open.side()));
        }
        let picked = self.feel_picks()?.into_iter().rev();
        Ok(picked
            .filter(|pick| pick.trial == trial.id)
            .map(|pick| trial.value(pick.side))
            .next()
            .unwrap_or(trial.a))
    }

    pub fn pick_feel(&mut self, trial: &Trial, note: &str, at: i64) -> Result<()> {
        let Some(open) = self.feel_open()?.filter(|open| open.trial == trial.id) else {
            return Ok(());
        };
        let pick = Pick {
            trial: open.trial.clone(),
            side: open.side(),
            value: trial.value(open.side()),
            note: note.trim().to_owned(),
            at,
        };
        let text = serde_json::json!(pick).to_string();
        self.set_setting(&format!("{PICK_PREFIX}{}", new_id()), Some(&text))?;
        self.close_feel()
    }

    pub fn close_feel(&mut self) -> Result<()> {
        match self.feel_open()? {
            Some(open) => self.keep_feel_open(&Open { shut: true, ..open }),
            None => Ok(()),
        }
    }

    pub fn feel_picks(&self) -> Result<Vec<Pick>> {
        let mut picks = Vec::new();
        for key in self.setting_keys(&format!("{PICK_PREFIX}*"))? {
            if let Some(text) = self.setting(&key)? {
                picks.extend(serde_json::from_str::<Pick>(&text).ok());
            }
        }
        picks.sort_by_key(|pick| pick.at);
        Ok(picks)
    }
}
