#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Backdrop {
    Tint(Vec<u32>),
    Fade(Vec<u32>),
    Lines(Vec<u32>),
    Image(String),
    Plugin(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Sparkle,
    Float,
    Spin,
    Fall,
}

impl Effect {
    pub const ALL: [Effect; 4] = [Effect::Sparkle, Effect::Float, Effect::Spin, Effect::Fall];

    pub fn as_str(self) -> &'static str {
        match self {
            Effect::Sparkle => "sparkle",
            Effect::Float => "float",
            Effect::Spin => "spin",
            Effect::Fall => "fall",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.as_str() == word)
    }

    fn bit(self) -> u8 {
        1 << Self::ALL
            .iter()
            .position(|e| *e == self)
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Effects(u8);

impl Effects {
    pub fn contains(self, effect: Effect) -> bool {
        self.0 & effect.bit() != 0
    }

    pub fn with(self, effect: Effect) -> Self {
        Self(self.0 | effect.bit())
    }

    pub fn toggled(self, effect: Effect) -> Self {
        Self(self.0 ^ effect.bit())
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = Effect> {
        Effect::ALL.into_iter().filter(move |e| self.contains(*e))
    }
}

impl<const N: usize> From<[Effect; N]> for Effects {
    fn from(effects: [Effect; N]) -> Self {
        effects.into_iter().fold(Self::default(), Self::with)
    }
}

pub const VIVID: &str = "vivid";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BackdropStyle {
    pub vivid: bool,
    pub effects: Effects,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Cover,
    Contain,
    Fill,
    None,
}

impl Fit {
    const ALL: [Fit; 4] = [Fit::Cover, Fit::Contain, Fit::Fill, Fit::None];

    pub fn as_str(self) -> &'static str {
        match self {
            Fit::Cover => "cover",
            Fit::Contain => "contain",
            Fit::Fill => "fill",
            Fit::None => "none",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tuning {
    pub alpha: Option<f32>,
    pub angle: Option<f32>,
    pub count: Option<u32>,
    pub size: Option<(f32, f32)>,
    pub speed: Option<f32>,
    pub shape: Option<String>,
    pub width: Option<f32>,
    pub gap: Option<f32>,
    pub veil: Option<f32>,
    pub fit: Option<Fit>,
    pub seed: Option<u32>,
    pub blur: Option<f32>,
}

const TINT_KEYS: &[&str] = &["alpha"];
const FADE_KEYS: &[&str] = &["alpha", "angle"];
const LINES_KEYS: &[&str] = &["alpha", "width", "gap"];
const IMAGE_KEYS: &[&str] = &["alpha", "veil", "fit"];
const MOTION_KEYS: &[&str] = &["alpha", "angle", "count", "size", "speed", "shape", "seed"];
const SHADOW_KEYS: &[&str] = &["alpha", "width", "blur"];
pub const SHADOW: &str = "shadow";
pub const SHADOW_ALPHA: f32 = 1.;
pub const SHADOW_WIDTH: f32 = 1.5;
pub const SHADOW_BLUR: f32 = 1.5;
pub const SHADOW_ALPHAS: [f32; 4] = [0., 0.4, 0.7, 1.];
pub const SHADOW_WIDTHS: [f32; 3] = [0.5, 1.5, 3.];
pub const SHADOW_BLURS: [f32; 3] = [0., 1.5, 4.];
pub const TEXT: &str = "text";
pub const BUILT_IN_SHAPES: [&str; 3] = ["star", "dot", "rays"];

fn number(key: &str, value: &str) -> Result<f32, String> {
    value
        .parse::<f32>()
        .ok()
        .filter(|n| n.is_finite())
        .ok_or_else(|| format!("{key} の「{value}」は数ではありません"))
}

fn whole(key: &str, value: &str) -> Result<u32, String> {
    value
        .parse::<u32>()
        .map_err(|_| format!("{key} の「{value}」は 0 以上の整数ではありません"))
}

fn written(n: f32) -> String {
    format!("{n}")
}

impl Tuning {
    fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        match key {
            "alpha" => self.alpha = Some(number(key, value)?),
            "angle" => self.angle = Some(number(key, value)?),
            "count" => self.count = Some(whole(key, value)?),
            "size" => {
                let (low, high) = match value.split_once('-').filter(|(low, _)| !low.is_empty()) {
                    Some((low, high)) => (number(key, low)?, number(key, high)?),
                    None => {
                        let one = number(key, value)?;
                        (one, one)
                    }
                };
                self.size = Some((low.min(high), low.max(high)));
            }
            "speed" => self.speed = Some(number(key, value)?),
            "shape" => self.shape = Some(unquote(value).to_owned()),
            "width" => self.width = Some(number(key, value)?),
            "gap" => self.gap = Some(number(key, value)?),
            "veil" => self.veil = Some(number(key, value)?),
            "fit" => {
                self.fit = Some(
                    Fit::ALL
                        .into_iter()
                        .find(|f| f.as_str() == value)
                        .ok_or_else(|| {
                            format!("fit の「{value}」は cover・contain・fill・none のどれかです")
                        })?,
                )
            }
            "seed" => self.seed = Some(whole(key, value)?),
            "blur" => self.blur = Some(number(key, value)?),
            _ => return Err(format!("「{key}」という項目はありません")),
        }
        Ok(())
    }

    fn items(&self) -> Vec<String> {
        let mut items = Vec::new();
        let mut put = |key: &str, value: Option<String>| {
            if let Some(value) = value {
                items.push(format!("{key}={value}"));
            }
        };
        put("alpha", self.alpha.map(written));
        put("angle", self.angle.map(written));
        put("count", self.count.map(|n| n.to_string()));
        put(
            "size",
            self.size.map(|(low, high)| {
                if low == high {
                    written(low)
                } else {
                    format!("{}-{}", written(low), written(high))
                }
            }),
        );
        put("speed", self.speed.map(written));
        put("shape", self.shape.clone());
        put("width", self.width.map(written));
        put("gap", self.gap.map(written));
        put("veil", self.veil.map(written));
        put("fit", self.fit.map(|f| f.as_str().to_owned()));
        put("seed", self.seed.map(|n| n.to_string()));
        put("blur", self.blur.map(written));
        items
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Layer {
    Paint(Backdrop, Tuning),
    Motion(Effect, Vec<u32>, Tuning),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shadow {
    pub color: Option<u32>,
    pub alpha: Option<f32>,
    pub width: Option<f32>,
    pub blur: Option<f32>,
}

impl Shadow {
    pub fn strength(&self) -> f32 {
        self.alpha.unwrap_or_else(|| self.implied()).clamp(0., 1.)
    }

    fn implied(&self) -> f32 {
        if self.color.is_some() || self.width.is_some() || self.blur.is_some() {
            SHADOW_ALPHA
        } else {
            0.
        }
    }

    fn settled(mut self) -> Self {
        if self.alpha == Some(self.implied()) {
            self.alpha = None;
        }
        self
    }

    pub fn faded(&self, alpha: f32) -> Self {
        Self {
            alpha: Some(alpha),
            ..self.clone()
        }
        .settled()
    }

    pub fn styled(&self, change: impl FnOnce(&mut Self)) -> Self {
        let mut next = self.clone();
        change(&mut next);
        next.alpha = Some(match self.strength() {
            0. => SHADOW_ALPHA,
            on => on,
        });
        next.settled()
    }

    pub fn key(&self) -> String {
        let tuning = Tuning {
            alpha: self.alpha,
            width: self.width,
            blur: self.blur,
            ..Tuning::default()
        };
        let colors: Vec<u32> = self.color.into_iter().collect();
        joined(SHADOW, &colors, &tuning)
    }

    fn parse(token: &str) -> Result<Self, String> {
        let body = token.split_once(':').map_or("", |(_, body)| body);
        let (colors, tuning, _) = items_of(SHADOW, body)?;
        if colors.len() > 1 {
            return Err(format!("{SHADOW} の色は 1 つだけ書けます"));
        }
        Ok(Self {
            color: colors.first().copied(),
            alpha: tuning.alpha,
            width: tuning.width,
            blur: tuning.blur,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scene {
    pub vivid: bool,
    pub layers: Vec<Layer>,
    pub text: Option<u32>,
    pub shadow: Option<Shadow>,
}

pub(crate) fn hex(text: &str) -> Option<u32> {
    let digits = text.trim().strip_prefix('#')?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        6 => u32::from_str_radix(digits, 16).ok(),
        3 => u32::from_str_radix(&digits.chars().flat_map(|c| [c, c]).collect::<String>(), 16).ok(),
        _ => None,
    }
}

pub(crate) fn split_outside_quotes(text: &str, at: impl Fn(char) -> bool) -> Vec<String> {
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut quoted = false;
    for c in text.chars() {
        if c == '"' {
            quoted = !quoted;
            part.push(c);
        } else if !quoted && at(c) {
            parts.push(std::mem::take(&mut part));
        } else {
            part.push(c);
        }
    }
    parts.push(part);
    parts
        .into_iter()
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty())
        .collect()
}

pub fn tokens(text: &str) -> Vec<String> {
    let mut joined: Vec<String> = Vec::new();
    for word in split_outside_quotes(text, char::is_whitespace) {
        match joined.last_mut() {
            Some(last) if last.ends_with([':', ',', '=']) || word.starts_with([',', '=']) => {
                last.push_str(&word)
            }
            _ => joined.push(word),
        }
    }
    joined
}

pub fn unquote(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(text)
}

const KINDS: &str = "tint・fade・lines・image・plugin・sparkle・float・spin・fall";
const EXTRAS: &str = "vivid・text・shadow";

fn keys_of(kind: &str) -> &'static [&'static str] {
    match kind {
        "tint" => TINT_KEYS,
        "fade" => FADE_KEYS,
        "lines" => LINES_KEYS,
        "image" => IMAGE_KEYS,
        SHADOW => SHADOW_KEYS,
        _ => MOTION_KEYS,
    }
}

pub fn unknown_token(token: &str) -> String {
    format!(
        "「{token}」は背景の書き方にありません。{KINDS}・{EXTRAS} を空白で区切って並べてください"
    )
}

fn layer_of(token: &str) -> Result<Layer, String> {
    let (kind, body) = match token.split_once(':') {
        Some((kind, body)) => (kind.trim().to_ascii_lowercase(), body),
        None => (token.trim().to_ascii_lowercase(), ""),
    };
    if crate::clock_style::plugin_key(token) {
        return Ok(Layer::Paint(
            Backdrop::Plugin(token.to_owned()),
            Tuning::default(),
        ));
    }
    let effect = Effect::parse(&kind);
    if effect.is_none() && !["tint", "fade", "lines", "image"].contains(&kind.as_str()) {
        return Err(unknown_token(token));
    }
    let (colors, tuning, name) = items_of(&kind, body)?;
    Ok(match (kind.as_str(), effect) {
        (_, Some(effect)) => Layer::Motion(effect, colors, tuning),
        ("tint", _) => Layer::Paint(Backdrop::Tint(colors), tuning),
        ("fade", _) => Layer::Paint(Backdrop::Fade(colors), tuning),
        ("lines", _) => Layer::Paint(Backdrop::Lines(colors), tuning),
        _ => Layer::Paint(
            Backdrop::Image(name.ok_or("image: の後ろに画像を書いてください")?),
            tuning,
        ),
    })
}

fn items_of(kind: &str, body: &str) -> Result<(Vec<u32>, Tuning, Option<String>), String> {
    let keys = keys_of(kind);
    let mut colors = Vec::new();
    let mut tuning = Tuning::default();
    let mut name = None;
    for item in split_outside_quotes(body, |c| c == ',') {
        if item.starts_with('#') {
            colors.push(
                hex(&item).ok_or_else(|| {
                    format!("色「{item}」は #rrggbb か #rgb の形で書いてください")
                })?,
            );
        } else if let Some((key, value)) = item.split_once('=').filter(|(k, _)| !k.contains('"')) {
            let key = key.trim().to_ascii_lowercase();
            if !keys.contains(&key.as_str()) {
                return Err(format!(
                    "{kind} に「{key}」は書けません。{kind} に書ける項目は {} です",
                    keys.join("・")
                ));
            }
            tuning.set(&key, value.trim())?;
        } else if kind == "image" && name.is_none() {
            name = Some(unquote(&item).to_owned());
        } else {
            return Err(format!(
                "{kind} の「{item}」が読めません。色は #rrggbb、項目は {}=値 の形で書いてください",
                keys.join("=値・")
            ));
        }
    }
    Ok((colors, tuning, name))
}

fn joined(kind: &str, colors: &[u32], tuning: &Tuning) -> String {
    let items: Vec<String> = colors
        .iter()
        .map(|c| format!("#{c:06x}"))
        .chain(tuning.items())
        .collect();
    match items.as_slice() {
        [] => kind.to_owned(),
        items => format!("{kind}:{}", items.join(",")),
    }
}

fn quoted(name: &str) -> String {
    if name.contains(|c: char| c.is_whitespace() || c == ',') {
        format!("\"{name}\"")
    } else {
        name.to_owned()
    }
}

impl Layer {
    pub fn key(&self) -> String {
        match self {
            Layer::Paint(Backdrop::Tint(colors), tuning) => joined("tint", colors, tuning),
            Layer::Paint(Backdrop::Fade(colors), tuning) => joined("fade", colors, tuning),
            Layer::Paint(Backdrop::Lines(colors), tuning) => joined("lines", colors, tuning),
            Layer::Paint(Backdrop::Plugin(key), _) => key.clone(),
            Layer::Paint(Backdrop::Image(name), tuning) => std::iter::once(quoted(name))
                .chain(tuning.items())
                .fold("image:".to_owned(), |key, item| match key.as_str() {
                    "image:" => key + &item,
                    _ => key + "," + &item,
                }),
            Layer::Motion(effect, colors, tuning) => joined(effect.as_str(), colors, tuning),
        }
    }

    pub fn tuning(&self) -> &Tuning {
        match self {
            Layer::Paint(_, tuning) | Layer::Motion(_, _, tuning) => tuning,
        }
    }
}

impl Scene {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut scene = Self::default();
        for token in tokens(text) {
            if token.eq_ignore_ascii_case(VIVID) {
                scene.vivid = true;
            } else if is_shadow(&token) {
                scene.shadow = Some(Shadow::parse(&token)?);
            } else if is_extra(&token, TEXT) {
                scene.text = Some(text_color(&token)?);
            } else {
                scene.layers.push(layer_of(&token)?);
            }
        }
        if scene.layers.is_empty() {
            return Err(format!(
                "背景に {KINDS} のどれかを書いてください。{EXTRAS} はその後ろに追加します"
            ));
        }
        Ok(scene)
    }

    pub fn key(&self) -> Option<String> {
        if self.layers.is_empty() {
            return None;
        }
        let mut words: Vec<String> = Vec::new();
        let mut vivid = self.vivid;
        for layer in &self.layers {
            if vivid && matches!(layer, Layer::Motion(..)) {
                words.push(VIVID.into());
                vivid = false;
            }
            words.push(layer.key());
        }
        if vivid {
            words.push(VIVID.into());
        }
        words.extend(self.text.map(|color| format!("{TEXT}:#{color:06x}")));
        words.extend(self.shadow.as_ref().map(Shadow::key));
        Some(words.join(" "))
    }

    pub fn backdrop(&self) -> Option<Backdrop> {
        self.layers.iter().find_map(|layer| match layer {
            Layer::Paint(backdrop, _) => Some(backdrop.clone()),
            Layer::Motion(..) => None,
        })
    }

    pub fn style(&self) -> BackdropStyle {
        BackdropStyle {
            vivid: self.vivid,
            effects: self
                .layers
                .iter()
                .filter_map(|layer| match layer {
                    Layer::Motion(effect, ..) => Some(*effect),
                    Layer::Paint(..) => None,
                })
                .fold(Effects::default(), Effects::with),
        }
    }

    pub fn images(&self) -> Vec<String> {
        self.layers
            .iter()
            .filter_map(|layer| match layer {
                Layer::Paint(Backdrop::Image(name), _) => Some(name.clone()),
                Layer::Motion(_, _, tuning) => tuning
                    .shape
                    .clone()
                    .filter(|shape| crate::icon::is_custom(shape)),
                Layer::Paint(..) => None,
            })
            .collect()
    }

    pub fn shapes(&self) -> Vec<String> {
        self.layers
            .iter()
            .filter_map(|layer| match layer {
                Layer::Motion(_, _, tuning) => tuning.shape.clone(),
                Layer::Paint(..) => None,
            })
            .collect()
    }

    pub fn map_images(
        mut self,
        mut swap: impl FnMut(&str) -> Result<String, String>,
    ) -> Result<Self, String> {
        for layer in &mut self.layers {
            match layer {
                Layer::Paint(Backdrop::Image(name), _) => *name = swap(name)?,
                Layer::Motion(_, _, tuning) => {
                    if let Some(shape) = &mut tuning.shape {
                        *shape = swap(shape)?;
                    }
                }
                Layer::Paint(..) => {}
            }
        }
        Ok(self)
    }

    pub fn with_base(mut self, base: Option<Backdrop>) -> Self {
        let first = self
            .layers
            .iter()
            .position(|layer| matches!(layer, Layer::Paint(..)));
        match (base, first) {
            (None, _) => self
                .layers
                .retain(|layer| matches!(layer, Layer::Motion(..))),
            (Some(base), Some(ix)) => self.layers[ix] = Layer::Paint(base, Tuning::default()),
            (Some(base), None) => self.layers.insert(0, Layer::Paint(base, Tuning::default())),
        }
        self
    }

    pub fn toggled(mut self, effect: Effect) -> Self {
        let had = self.style().effects.contains(effect);
        if had {
            self.layers
                .retain(|layer| !matches!(layer, Layer::Motion(e, ..) if *e == effect));
        } else {
            self.layers
                .push(Layer::Motion(effect, Vec::new(), Tuning::default()));
        }
        self
    }

    pub fn with_shadow(mut self, shadow: Shadow) -> Self {
        self.shadow = (shadow != Shadow::default()).then_some(shadow);
        self
    }

    pub fn with_text(mut self, text: Option<u32>) -> Self {
        self.text = text;
        self
    }

    pub fn still(mut self) -> Self {
        self.layers
            .retain(|layer| matches!(layer, Layer::Paint(..)));
        self
    }
}

fn is_shadow(token: &str) -> bool {
    is_extra(token, SHADOW)
}

fn is_extra(token: &str, extra: &str) -> bool {
    token
        .split_once(':')
        .map_or(token, |(kind, _)| kind)
        .trim()
        .eq_ignore_ascii_case(extra)
}

fn text_color(token: &str) -> Result<u32, String> {
    let body = token.split_once(':').map_or("", |(_, body)| body.trim());
    hex(body)
        .ok_or_else(|| format!("{TEXT} には色を 1 つだけ #rrggbb か #rgb の形で書いてください"))
}

pub fn opposite(text: u32) -> u32 {
    let [_, r, g, b] = text.to_be_bytes();
    if u16::from(r.max(g).max(b)) + u16::from(r.min(g).min(b)) > 255 {
        0x000000
    } else {
        0xffffff
    }
}

pub fn is_shape_word(shape: &str) -> bool {
    !shape.is_empty()
        && shape
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outline_of_text_is_black_on_light_and_white_on_dark() {
        assert_eq!(opposite(0xf4e8c1), 0x000000);
        assert_eq!(opposite(0x223344), 0xffffff);
    }
}
