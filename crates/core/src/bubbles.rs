use crate::backdrop::{hex, split_outside_quotes, tokens};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaker {
    Bot,
    Me,
}

impl Speaker {
    pub const ALL: [Speaker; 2] = [Speaker::Bot, Speaker::Me];

    pub fn as_str(self) -> &'static str {
        match self {
            Speaker::Bot => "bot",
            Speaker::Me => "me",
        }
    }

    fn index(self) -> usize {
        match self {
            Speaker::Bot => 0,
            Speaker::Me => 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shade {
    Both,
    Light,
    Dark,
}

impl Shade {
    pub const ALL: [Shade; 3] = [Shade::Both, Shade::Light, Shade::Dark];

    fn suffix(self) -> &'static str {
        match self {
            Shade::Both => "",
            Shade::Light => ".light",
            Shade::Dark => ".dark",
        }
    }

    fn index(self) -> usize {
        match self {
            Shade::Both => 0,
            Shade::Light => 1,
            Shade::Dark => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BubbleLook {
    pub fill: Option<u32>,
    pub alpha: Option<f32>,
    pub text: Option<u32>,
    pub border: Option<u32>,
}

impl BubbleLook {
    pub fn filled(fill: u32) -> Self {
        Self {
            fill: Some(fill),
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn over(self, top: BubbleLook) -> BubbleLook {
        BubbleLook {
            fill: top.fill.or(self.fill),
            alpha: top.alpha.or(self.alpha),
            text: top.text.or(self.text),
            border: top.border.or(self.border),
        }
    }

    fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let color = |value: &str| {
            hex(value).ok_or_else(|| {
                format!("{key} の「{value}」は色ではありません。#rrggbb か #rgb で書いてください")
            })
        };
        match key {
            "fill" => self.fill = Some(color(value)?),
            "text" => self.text = Some(color(value)?),
            "border" => self.border = Some(color(value)?),
            "alpha" => {
                self.alpha = Some(
                    value
                        .parse::<f32>()
                        .ok()
                        .filter(|n| n.is_finite())
                        .ok_or_else(|| format!("alpha の「{value}」は数ではありません"))?,
                )
            }
            _ => {
                return Err(format!(
                "吹き出しに「{key}」という項目はありません。fill・text・border・alpha のどれかです"
            ))
            }
        }
        Ok(())
    }

    fn items(&self) -> String {
        let color = |n: u32| format!("#{n:06x}");
        [
            self.fill.map(|n| format!("fill={}", color(n))),
            self.alpha.map(|n| format!("alpha={n}")),
            self.text.map(|n| format!("text={}", color(n))),
            self.border.map(|n| format!("border={}", color(n))),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(",")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Bubbles {
    looks: [[BubbleLook; 3]; 2],
}

impl Bubbles {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut bubbles = Self::default();
        for token in tokens(text) {
            let (target, body) = token.split_once(':').unwrap_or((token.as_str(), ""));
            let target = target.trim().to_ascii_lowercase();
            let (who, shade) = target.split_once('.').unwrap_or((target.as_str(), ""));
            let speaker = Speaker::ALL
                .into_iter()
                .find(|s| s.as_str() == who)
                .ok_or_else(|| {
                    format!("「{token}」の「{who}」は吹き出しの書き方にありません。bot か me で始めてください")
                })?;
            let shade = match shade {
                "" => Shade::Both,
                "light" => Shade::Light,
                "dark" => Shade::Dark,
                other => {
                    return Err(format!(
                        "「{token}」の「{other}」は light か dark で書いてください"
                    ))
                }
            };
            let look = &mut bubbles.looks[speaker.index()][shade.index()];
            let mut order = ["fill", "text", "border"].into_iter();
            for item in split_outside_quotes(body, |c| c == ',') {
                if item.starts_with('#') {
                    let key = order.next().ok_or_else(|| {
                        format!("「{token}」の色が多すぎます。色は fill・text・border の順に 3 つまでです")
                    })?;
                    look.set(key, &item)?;
                } else if let Some((key, value)) = item.split_once('=') {
                    look.set(&key.trim().to_ascii_lowercase(), value.trim())?;
                } else {
                    return Err(format!(
                        "「{token}」の「{item}」が読めません。色は #rrggbb、項目は fill=#rrggbb の形で書いてください"
                    ));
                }
            }
        }
        Ok(bubbles)
    }

    pub fn key(&self) -> Option<String> {
        let mut parts = Vec::new();
        for speaker in Speaker::ALL {
            for shade in Shade::ALL {
                let look = self.looks[speaker.index()][shade.index()];
                if !look.is_empty() {
                    parts.push(format!(
                        "{}{}:{}",
                        speaker.as_str(),
                        shade.suffix(),
                        look.items()
                    ));
                }
            }
        }
        (!parts.is_empty()).then(|| parts.join(" "))
    }

    pub fn written(&self, speaker: Speaker, shade: Shade) -> BubbleLook {
        self.looks[speaker.index()][shade.index()]
    }

    pub fn look(&self, speaker: Speaker, dark: bool) -> BubbleLook {
        let shade = if dark { Shade::Dark } else { Shade::Light };
        self.written(speaker, Shade::Both)
            .over(self.written(speaker, shade))
    }

    pub fn with(mut self, speaker: Speaker, look: BubbleLook) -> Self {
        self.looks[speaker.index()] = [look, BubbleLook::default(), BubbleLook::default()];
        self
    }
}
