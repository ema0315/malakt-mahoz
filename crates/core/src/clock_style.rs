use crate::{face::Owner, Error, Result, Store};
use malakt_words::{mark, say};
use serde::{Deserialize, Serialize};

pub fn plugin_key(text: &str) -> bool {
    let part = |s: &str| {
        !s.is_empty()
            && s.len() <= 64
            && !s.starts_with('-')
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    text.strip_prefix("plugin:")
        .and_then(|s| s.split_once('/'))
        .is_some_and(|(a, b)| part(a) && part(b))
}

pub fn hex(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#')?;
    (digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
}

pub const FONTS: [(&str, &str); 5] = [
    ("mono", mark!("等幅")),
    ("sans", mark!("ゴシック")),
    ("serif", mark!("明朝")),
    ("bold", mark!("太字")),
    ("light", mark!("細字")),
];

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Paint {
    pub start: Option<u32>,
    pub end: Option<u32>,
    pub accent: Option<u32>,
    pub ink: Option<u32>,
    pub font: Option<String>,
}

impl Paint {
    pub fn apply(&mut self, css: &str) -> Result<()> {
        if css.len() > 2048 {
            return Err(Error::Invalid(say!("css は 2048 バイトまでです").into()));
        }
        for line in css.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            let bad = || Error::Invalid(say!("使えないスタイルです: {line}", line));
            let (key, value) = line.split_once(':').ok_or_else(bad)?;
            let value = value.trim();
            let color = || hex(value).map(Some).ok_or_else(bad);
            match key.trim() {
                "background-color" => self.start = color()?,
                "--gradient-end" => self.end = color()?,
                "accent-color" => self.accent = color()?,
                "color" => self.ink = color()?,
                "font-family" if FONTS.iter().any(|(id, _)| *id == value) => {
                    self.font = Some(value.to_owned())
                }
                _ => return Err(bad()),
            }
        }
        Ok(())
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct Style {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub background: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub accent: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub font: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub css: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sound: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub break_sound: String,
}

impl Style {
    pub fn set(&mut self, owner: Owner, name: &str, value: &str) -> Result<()> {
        let empty = value.is_empty();
        let field = match name {
            "background"
                if matches!(value, "" | "plain" | "progress" | "jacket")
                    || plugin_key(value)
                    || value
                        .strip_prefix("image:")
                        .is_some_and(crate::icon::is_custom) =>
            {
                &mut self.background
            }
            "font" if empty || FONTS.iter().any(|(id, _)| *id == value) => &mut self.font,
            "accent" if empty || hex(value).is_some() => &mut self.accent,
            "css" => {
                Paint::default().apply(value)?;
                &mut self.css
            }
            "sound" if empty || value == "local" || plugin_key(value) => &mut self.sound,
            "break_sound"
                if owner == Owner::Pomodoro && (empty || value == "local" || plugin_key(value)) =>
            {
                &mut self.break_sound
            }
            _ => {
                return Err(Error::Invalid(say!(
                    "{name} の値を確認してください: {value}",
                    name,
                    value
                )))
            }
        };
        *field = value.to_owned();
        Ok(())
    }
}

impl Store {
    pub fn clock_style(&self, owner: Owner) -> Result<Style> {
        self.setting(&format!("{}.style", owner.key()))?
            .map_or(Ok(Style::default()), |s| {
                serde_json::from_str(&s).map_err(|e| Error::Invalid(e.to_string()))
            })
    }

    pub fn patch_clock_style(&mut self, owner: Owner, changes: &[(&str, &str)]) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        let mut checked = Style::default();
        for &(k, v) in changes {
            checked.set(owner, k, v)?;
        }
        let mut error = None;
        self.change_setting(&format!("{}.style", owner.key()), |previous| {
            let result = (|| {
                let mut style: Style = serde_json::from_str(previous.as_deref().unwrap_or("{}"))
                    .map_err(|e| Error::Invalid(e.to_string()))?;
                for &(k, v) in changes {
                    style.set(owner, k, v)?;
                }
                serde_json::to_string(&style).map_err(|e| Error::Invalid(e.to_string()))
            })();
            match result {
                Ok(value) => Some(value),
                Err(e) => {
                    error = Some(e);
                    previous
                }
            }
        })?;
        error.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_clocks_keep_independent_layers_after_another_writer_and_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp");
        let mut first = Store::open(&path).unwrap();
        let mut second = Store::open(&path).unwrap();
        for (owner, font) in [(Owner::Timer, "bold"), (Owner::Pomodoro, "light")] {
            assert_eq!(first.clock_style(owner).unwrap(), Style::default());
            first
                .patch_clock_style(
                    owner,
                    &[("font", font), ("background", "plugin:q7xk2mvp/r4ny8zqa")],
                )
                .unwrap();
            second
                .patch_clock_style(owner, &[("sound", "plugin:q7xk2mvp/h3nd8wzr")])
                .unwrap();
            first
                .patch_clock_style(owner, &[("accent", "#123456")])
                .unwrap();
        }
        drop((first, second));
        let db = Store::open(path).unwrap();
        for (owner, font) in [(Owner::Timer, "bold"), (Owner::Pomodoro, "light")] {
            let style = db.clock_style(owner).unwrap();
            assert_eq!(style.font, font);
            assert_eq!(style.background, "plugin:q7xk2mvp/r4ny8zqa");
            assert_eq!(style.sound, "plugin:q7xk2mvp/h3nd8wzr");
            assert_eq!(style.accent, "#123456");
        }
    }
    #[test]
    fn style_declarations_override_only_named_properties() {
        let mut p = Paint::default();
        p.apply("background-color:#123456; --gradient-end: #112233; color:#444444; font-family: serif; accent-color:#AB12CD").unwrap();
        p.apply("color:#eeeeee").unwrap();
        assert_eq!(
            (p.start, p.end, p.ink, p.accent, p.font.as_deref()),
            (
                Some(0x123456),
                Some(0x112233),
                Some(0xeeeeee),
                Some(0xab12cd),
                Some("serif")
            )
        );
    }

    #[test]
    fn a_font_and_a_break_sound_take_only_known_values() {
        let mut style = Style::default();
        assert!(style.set(Owner::Timer, "font", "q7xk2mvp").is_err());
        style.set(Owner::Pomodoro, "break_sound", "local").unwrap();
        assert_eq!(style.break_sound, "local");
        assert!(style.set(Owner::Timer, "break_sound", "local").is_err());
    }
}
