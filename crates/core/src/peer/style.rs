use super::{invalid, BotPatch, Fields};
use crate::{
    bots::{AiBot, Motion},
    icon, Result, Store,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use malakt_words::say;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Style {
    icon: Option<String>,
    color: Option<String>,
    motion: String,
    background: Option<String>,
    bubbles: Option<String>,
    images: BTreeMap<String, String>,
}

pub(super) fn encode(s: &Store, bot: &AiBot) -> Result<String> {
    let mut images = BTreeMap::new();
    for name in bot.custom_images() {
        let data = s.custom_icon(&name)?.ok_or_else(invalid)?;
        images.insert(name, STANDARD.encode(data));
    }
    Ok(serde_json::to_string(&Style {
        icon: bot.icon.clone(),
        color: bot.color.clone(),
        motion: bot.motion.as_str().into(),
        background: bot.background.clone(),
        bubbles: bot.bubbles.clone(),
        images,
    })?)
}

pub(super) fn summary(text: &str) -> Result<String> {
    if text.is_empty() {
        return Ok(String::new());
    }
    let style: Style = serde_json::from_str(text)?;
    Ok(format!(
        "{}　{}　{}　{}　{}　{}",
        style.icon.unwrap_or_default(),
        style.color.unwrap_or_default(),
        style.motion,
        style.background.unwrap_or_default(),
        style.bubbles.unwrap_or_default(),
        say!("画像 {n} 件", n = style.images.len())
    ))
}

pub(super) fn apply(s: &mut Store, id: &str, row: &Fields, mut patch: BotPatch) -> Result<()> {
    let style: Style = serde_json::from_str(&row["design"].value)?;
    for (name, bytes) in &style.images {
        let data = STANDARD.decode(bytes).map_err(|_| invalid())?;
        if data.len() > icon::MAX_CUSTOM_ICON_BYTES || s.add_custom_icon(&data)? != *name {
            return Err(invalid());
        }
    }
    patch.icon = Some(style.icon);
    patch.color = Some(style.color);
    patch.motion = Some(Motion::parse(&style.motion).ok_or_else(invalid)?);
    patch.background = Some(style.background);
    patch.bubbles = Some(style.bubbles);
    patch.memory = Some(row["memory"].value.clone());
    let bot = s.update_ai_bot(id, &patch)?;
    if bot.custom_images().into_iter().collect::<BTreeSet<_>>()
        != style.images.into_keys().collect()
    {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::peer::Selection;
    #[test]
    fn memory_and_style_require_their_own_scope_and_transfer_only_referenced_images() {
        let mut a = Store::open_in_memory().unwrap();
        let mut b = Store::open_in_memory().unwrap();
        let id = a.create_ai_bot("bx5z7n", "g4amrp").unwrap().id;
        let icon = a.add_custom_icon(b"\x89PNG\r\n\x1a\nj7d93g").unwrap();
        let unrelated = a.add_custom_icon(b"\x89PNG\r\n\x1a\n361rta").unwrap();
        a.update_ai_bot(
            &id,
            &BotPatch {
                memory: Some("b5m37y".into()),
                background: Some(Some(format!("image:{icon}"))),
                motion: Some(Motion::Bounce),
                check_in: Some(Some("08:36".into())),
                ..Default::default()
            },
        )
        .unwrap();
        for selection in [
            Selection::Bots,
            Selection::Profile,
            Selection::Work,
            Selection::Tasks,
        ] {
            let raw = serde_json::to_string(&a.peer_packet(selection).unwrap()).unwrap();
            assert!(!raw.contains("b5m37y") && !raw.contains(&icon));
        }
        let pick = Selection::BotDetails;
        let remote = a.peer_packet(pick).unwrap();
        let raw = serde_json::to_string(&remote).unwrap();
        assert!(!raw.contains("08:36") && !raw.contains(&unrelated));
        let review = b.peer_packet(pick).unwrap().review(remote).unwrap();
        review.apply(&mut b, &[]).unwrap();
        let bot = b.ai_bot(&id).unwrap();
        assert_eq!(bot.memory, "b5m37y");
        assert_eq!(bot.motion, Motion::Bounce);
        assert_eq!(bot.check_in, None);
        assert_eq!(bot.custom_images(), vec![icon.clone()]);
        assert_eq!(a.custom_icon(&icon).unwrap(), b.custom_icon(&icon).unwrap());
        assert!(b.custom_icon(&unrelated).unwrap().is_none());
    }
}
