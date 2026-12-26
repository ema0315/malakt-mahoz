use anyhow::Result;
use malakt_core::bots::{
    bubble_fills, AiBot, Backdrop, BubbleLook, Effect, Scene, Shade, Shadow, Speaker, SHADOW_ALPHA,
    SHADOW_ALPHAS, SHADOW_BLUR, SHADOW_BLURS, SHADOW_WIDTH, SHADOW_WIDTHS,
};
use malakt_words::say;
use serde_json::{json, Value};

use crate::{native::talk::layers, studio};

use super::{
    field::{menu, Put},
    menus::{item, Entry},
    Ctx,
};

const CHECK_IN_HOURS: std::ops::RangeInclusive<u32> = 6..=22;

pub fn list(ctx: &Ctx<'_>) -> Value {
    let rows: Vec<Value> = ctx.bots.iter().map(|b| ctx.bot_face(b)).collect();
    json!({ "rows": rows })
}

pub fn bot(ctx: &Ctx<'_>, id: &str) -> Result<Value> {
    let bot = ctx.s.ai_bot(id)?;
    let put = Put {
        kind: "bot",
        id: &bot.id,
    };
    Ok(json!({
        "face":ctx.bot_face(&bot),"icon":bot.icon,"color":bot.color,
        "instructions":put.area("instructions", say!("インストラクション"), &bot.instructions, ""),
        "backdrops":backdrops(ctx, &put, &bot)?,
        "effects":effects(&put, &bot),
        "shadows":shadows(&put, &bot),
        "bubbles":[
            bubbles(&put, &bot, Speaker::Bot),
            bubbles(&put, &bot, Speaker::Me)
        ],
        "checkIn":check_in(&put, &bot),
        "memories":bot.memories().map(|fact| json!({
            "text":fact,"act":{"act":"forget","id":bot.id,"fact":fact}
        })).collect::<Vec<_>>()
    }))
}

fn check_in(put: &Put<'_>, bot: &AiBot) -> Value {
    let chosen = bot.check_in.as_deref();
    let pick = |time: Option<String>| -> Entry {
        item(time.as_deref().unwrap_or(say!("しない")))
            .checked(time.as_deref() == chosen)
            .act(put.act("checkIn", json!(time)))
    };
    let mut times: Vec<Option<String>> = vec![None];
    times.extend(CHECK_IN_HOURS.map(|h| Some(format!("{h:02}:00"))));
    if !times.contains(&bot.check_in) {
        times.push(bot.check_in.clone());
    }
    menu(
        "checkIn",
        say!("毎日の声かけ"),
        "",
        chosen.map_or_else(|| say!("しない").into(), |time| say!("毎日 {time}", time)),
        times.into_iter().map(pick).collect(),
    )
}

fn scene_act(put: &Put<'_>, scene: Scene) -> Value {
    put.act("background", json!(scene.key()))
}

fn backdrops(ctx: &Ctx<'_>, put: &Put<'_>, bot: &AiBot) -> Result<Vec<Value>> {
    let chosen = bot.backdrop();
    let mut choices = vec![
        None,
        Some(Backdrop::Tint(Vec::new())),
        Some(Backdrop::Fade(Vec::new())),
        Some(Backdrop::Lines(Vec::new())),
    ];
    choices.extend(
        ctx.s
            .custom_icons()?
            .into_iter()
            .map(|name| Some(Backdrop::Image(name))),
    );
    let packs = studio::choices(ctx.s, false)?;
    choices.extend(
        packs
            .iter()
            .map(|(key, _)| Some(Backdrop::Plugin(key.clone()))),
    );
    if !choices.contains(&chosen) {
        choices.push(chosen.clone());
    }
    let scene = bot.scene();
    Ok(choices
        .into_iter()
        .map(|choice| {
            let (name, picture) = match &choice {
                None => (say!("背景なし"), None),
                Some(Backdrop::Tint(_)) => (say!("色"), None),
                Some(Backdrop::Fade(_)) => (say!("グラデーション"), None),
                Some(Backdrop::Lines(_)) => (say!("線"), None),
                Some(Backdrop::Plugin(key)) => (
                    packs
                        .iter()
                        .find(|(k, _)| k == key)
                        .map_or(say!("プラグイン"), |(_, title)| title),
                    None,
                ),
                Some(Backdrop::Image(name)) => (say!("画像"), Some(name.clone())),
            };
            let look = choice
                .as_ref()
                .filter(|_| picture.is_none())
                .map(|backdrop| layers::preview(ctx.s, bot, backdrop));
            json!({
                "name":name,"on":choice == chosen,"picture":picture,"look":look,
                "act":scene_act(put, scene.clone().with_base(choice.clone()))
            })
        })
        .collect())
}

fn hex(color: u32) -> String {
    format!("#{color:06x}")
}

fn effects(put: &Put<'_>, bot: &AiBot) -> Vec<Value> {
    let scene = bot.scene();
    let style = scene.style();
    let grown = if bot.background.is_none() {
        scene.clone().with_base(Some(Backdrop::Tint(Vec::new())))
    } else {
        scene.clone()
    };
    let chip = |icon: &str, name: &str, on: bool, scene: Scene| json!({"icon":icon,"name":name,"on":on,"act":scene_act(put, scene)});
    let mut chips = vec![
        chip(
            "zap",
            say!("ギラギラ"),
            style.vivid,
            Scene {
                vivid: !style.vivid,
                ..grown.clone()
            },
        ),
        chip(
            "ban",
            say!("動きなし"),
            style.effects.is_empty(),
            scene.clone().still(),
        ),
    ];
    chips.extend(Effect::ALL.map(|effect| {
        let (icon, name) = match effect {
            Effect::Sparkle => ("sparkles", say!("きらきら")),
            Effect::Float => ("bubbles", say!("ふわふわ")),
            Effect::Spin => ("orbit", say!("回転")),
            Effect::Fall => ("cloud-snow", say!("流れる")),
        };
        chip(
            icon,
            name,
            style.effects.contains(effect),
            grown.clone().toggled(effect),
        )
    }));
    chips
}

fn shadows(put: &Put<'_>, bot: &AiBot) -> Vec<Vec<Value>> {
    let scene = bot.scene();
    if scene.layers.is_empty() {
        return Vec::new();
    }
    let shadow = scene.shadow.clone().unwrap_or_default();
    let (alpha, width, blur) = (
        shadow.alpha.unwrap_or(SHADOW_ALPHA),
        shadow.width.unwrap_or(SHADOW_WIDTH),
        shadow.blur.unwrap_or(SHADOW_BLUR),
    );
    let shades = [None, Some(0xffffff), Some(0x000000)];
    let chip = |look: &str, name: String, on: bool, scene: Scene, value: Value| json!({"look":look,"name":name,"on":on,"value":value,"act":scene_act(put, scene)});
    let cast = |shadow: Shadow| scene.clone().with_shadow(shadow);
    vec![
        shades
            .iter()
            .map(|color| {
                let name = match color {
                    None => say!("文字の色 テーマ"),
                    Some(0xffffff) => say!("文字の色 白"),
                    Some(_) => say!("文字の色 黒"),
                };
                chip(
                    "ink",
                    name.to_owned(),
                    scene.text == *color,
                    scene.clone().with_text(*color),
                    json!(color.map(hex)),
                )
            })
            .collect(),
        shades
            .iter()
            .map(|color| {
                let name = match (color, scene.text) {
                    (None, None) => say!("影の色 テーマ"),
                    (None, Some(_)) => say!("影の色 文字の反対"),
                    (Some(0xffffff), _) => say!("影の色 白"),
                    (Some(_), _) => say!("影の色 黒"),
                };
                chip(
                    "shade",
                    name.to_owned(),
                    shadow.color == *color,
                    cast(Shadow {
                        color: *color,
                        ..shadow.clone()
                    }),
                    json!(color.map(hex)),
                )
            })
            .collect(),
        SHADOW_ALPHAS
            .iter()
            .map(|level| {
                chip(
                    "alpha",
                    say!("影の濃さ {value}%", value = (level * 100.).round()),
                    alpha == *level,
                    cast(Shadow {
                        alpha: (*level != SHADOW_ALPHA).then_some(*level),
                        ..shadow.clone()
                    }),
                    json!(level),
                )
            })
            .collect(),
        SHADOW_WIDTHS
            .iter()
            .map(|level| {
                chip(
                    "width",
                    say!("影の幅 {level}px", level),
                    width == *level,
                    cast(Shadow {
                        width: (*level != SHADOW_WIDTH).then_some(*level),
                        ..shadow.clone()
                    }),
                    json!(level),
                )
            })
            .collect(),
        SHADOW_BLURS
            .iter()
            .map(|level| {
                chip(
                    "blur",
                    say!("影のぼかし {level}px", level),
                    blur == *level,
                    cast(Shadow {
                        blur: (*level != SHADOW_BLUR).then_some(*level),
                        ..shadow.clone()
                    }),
                    json!(level),
                )
            })
            .collect(),
    ]
}

fn bubbles(put: &Put<'_>, bot: &AiBot, speaker: Speaker) -> Value {
    let bubbles = bot.bubbles();
    let written = Shade::ALL.map(|shade| bubbles.written(speaker, shade));
    let plain = written[1].is_empty() && written[2].is_empty();
    let looks: Vec<BubbleLook> = bubble_fills()
        .into_iter()
        .map(|fill| fill.map(BubbleLook::filled).unwrap_or_default())
        .collect();
    let custom = !plain || !looks.contains(&written[0]);
    let mut rows: Vec<Value> = looks
        .into_iter()
        .map(|look| {
            json!({
                "fill":look.fill.map(hex),"on":!custom && look == written[0],
                "act":put.act("bubbles", json!(bubbles.with(speaker, look).key()))
            })
        })
        .collect();
    if custom {
        let [light, dark] = [false, true].map(|dark| bubbles.look(speaker, dark).fill.map(hex));
        rows.push(json!({"fill":light,"dark":dark,"on":true}));
    }
    let (icon, name) = match speaker {
        Speaker::Bot => ("bot", say!("台詞")),
        Speaker::Me => ("user", say!("発言"; "me")),
    };
    json!({"icon":icon,"name":name,"me":speaker == Speaker::Me,"rows":rows})
}
