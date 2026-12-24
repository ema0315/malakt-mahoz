pub fn tokens_of(text: &str) -> u64 {
    let (mut ascii, mut other) = (0u64, 0u64);
    for c in text.chars() {
        if c.is_ascii() {
            ascii += 1;
        } else {
            other += 1;
        }
    }
    ascii.div_ceil(4) + other
}

fn version(model: &str) -> (u32, u32) {
    let parts: Vec<u32> = model
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty() && s.len() <= 2)
        .filter_map(|s| s.parse().ok())
        .collect();
    (
        parts.first().copied().unwrap_or(0),
        parts.get(1).copied().unwrap_or(0),
    )
}

pub fn known_window(model: &str, plan: bool) -> Option<u64> {
    let lower = model.to_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    if ["fable", "mythos"].iter().any(|w| name.contains(w)) {
        return Some(1_000_000);
    }
    if ["claude", "opus", "sonnet", "haiku"]
        .iter()
        .any(|w| name.contains(w))
    {
        let (major, minor) = version(name);
        let long = major >= 5 || (major == 4 && minor >= 6);
        return Some(if long { 1_000_000 } else { 200_000 });
    }
    if name.starts_with("gpt-") {
        if plan {
            return Some(272_000);
        }
        return (version(name) >= (5, 5)).then_some(1_050_000);
    }
    if name.starts_with("gemini-") {
        return Some(1_048_576);
    }
    None
}

pub fn short_count(tokens: u64) -> String {
    match tokens {
        0..1_000 => tokens.to_string(),
        1_000..1_000_000 => trim_one(tokens as f64 / 1_000., "K"),
        _ => trim_one(tokens as f64 / 1_000_000., "M"),
    }
}

fn trim_one(value: f64, unit: &str) -> String {
    let text = if value < 10. {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    };
    format!("{}{unit}", text.strip_suffix(".0").unwrap_or(&text))
}

pub fn meter_text(used: u64, window: Option<u64>) -> String {
    match window.filter(|w| *w > 0) {
        Some(window) => format!(
            "{} / {} {}%",
            short_count(used),
            short_count(window),
            (used * 100).div_ceil(window).min(999)
        ),
        None => short_count(used),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    System,
    Skills,
    Tools,
    Plugins,
    Index,
    Notes,
    Talk,
    Results,
    Files,
}

impl Part {
    pub const ALL: [Part; 9] = [
        Part::System,
        Part::Skills,
        Part::Tools,
        Part::Plugins,
        Part::Index,
        Part::Notes,
        Part::Talk,
        Part::Results,
        Part::Files,
    ];
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContextSize {
    pub used: u64,
    pub window: Option<u64>,
    pub parts: Vec<(Part, u64)>,
}

impl ContextSize {
    pub fn new(used: u64, window: Option<u64>, estimated: &[u64]) -> Self {
        let total: u64 = estimated.iter().sum();
        let parts = Part::ALL
            .iter()
            .zip(estimated)
            .filter(|(_, size)| **size > 0)
            .map(|(part, size)| (*part, size * used / total.max(1)))
            .collect();
        Self {
            used,
            window: window.filter(|w| *w > 0),
            parts,
        }
    }

    pub fn text(&self) -> String {
        meter_text(self.used, self.window)
    }

    pub fn share(&self, size: u64) -> f32 {
        let whole = self.window.unwrap_or(self.used).max(self.used).max(1);
        size as f32 / whole as f32
    }
}
