use malakt_words::say;
use rusqlite::{params, Connection, OptionalExtension};

use crate::model::now_ms;
use crate::{Error, Result, Store};

pub const CUSTOM_PREFIX: &str = "custom-";
pub const MAX_CUSTOM_ICON_BYTES: usize = 256 * 1024;

const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";
const HASH_CHARS: usize = 24;

pub fn is_custom(icon: &str) -> bool {
    icon.strip_prefix(CUSTOM_PREFIX).is_some_and(|hash| {
        hash.len() == HASH_CHARS && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

fn name_of(png: &[u8]) -> String {
    let hash = crate::attachment::hash_of(png);
    format!("{CUSTOM_PREFIX}{}", &hash[..HASH_CHARS])
}

const JPEG_MAGIC: &[u8] = b"\xff\xd8\xff";

pub fn is_svg(bytes: &[u8]) -> bool {
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let head = &text[..text.len().min(4096)];
    text.iter()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|&b| b == b'<')
        && head.windows(4).any(|w| w.eq_ignore_ascii_case(b"<svg"))
}

fn check(png: &[u8]) -> Result<()> {
    if png.starts_with(PNG_MAGIC) || png.starts_with(JPEG_MAGIC) || is_svg(png) {
        return Ok(());
    }
    Err(Error::Invalid(
        say!("画像が PNG・JPEG・SVG のどれでもありません").into(),
    ))
}

pub(crate) fn put(conn: &Connection, name: &str, png: &[u8]) -> Result<()> {
    check(png)?;
    if name != name_of(png) {
        return Err(Error::Invalid(say!(
            "アイコンの画像 {name} が壊れています",
            name
        )));
    }
    conn.prepare_cached(
        "INSERT OR IGNORE INTO custom_icons(name, data, created_at) VALUES (?1, ?2, ?3)",
    )?
    .execute(params![name, png, now_ms()])?;
    Ok(())
}

pub(crate) fn get(conn: &Connection, name: &str) -> Result<Option<Vec<u8>>> {
    Ok(conn
        .prepare_cached("SELECT data FROM custom_icons WHERE name = ?1")?
        .query_row(params![name], |r| r.get(0))
        .optional()?)
}

impl Store {
    pub fn add_custom_icon(&mut self, png: &[u8]) -> Result<String> {
        check(png)?;
        let name = name_of(png);
        if get(&self.conn, &name)?.is_none() {
            put(&self.conn, &name, png)?;
        }
        Ok(name)
    }

    pub fn custom_icon(&self, name: &str) -> Result<Option<Vec<u8>>> {
        get(&self.conn, name)
    }

    pub fn custom_icons(&self) -> Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT name FROM custom_icons ORDER BY created_at DESC, name")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(seed: u8) -> Vec<u8> {
        let mut bytes = PNG_MAGIC.to_vec();
        bytes.extend([seed; 16]);
        bytes
    }

    #[test]
    fn an_added_image_becomes_a_workspace_icon() {
        let mut store = Store::open_in_memory().unwrap();
        let ws = store.create_workspace(None, "Lorem").unwrap();
        let name = store.add_custom_icon(&png(1)).unwrap();
        assert!(is_custom(&name), "{name}");
        assert_eq!(store.add_custom_icon(&png(1)).unwrap(), name);
        assert_eq!(store.custom_icons().unwrap(), [name.clone()]);
        assert_eq!(store.custom_icon(&name).unwrap(), Some(png(1)));

        let ws = store
            .set_workspace_icon(&ws.id, Some(&name), Some("blue"))
            .unwrap();
        assert_eq!(ws.icon.as_deref(), Some(name.as_str()));
        let missing = format!("{CUSTOM_PREFIX}{}", "0".repeat(HASH_CHARS));
        assert!(store
            .set_workspace_icon(&ws.id, Some(&missing), None)
            .is_err());
    }

    #[test]
    fn png_jpeg_and_svg_images_of_any_size_are_kept() {
        let mut store = Store::open_in_memory().unwrap();
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"/>"#;
        let mut big = png(0);
        big.resize(MAX_CUSTOM_ICON_BYTES * 8, 0);
        let jpeg = [JPEG_MAGIC, &[9; 16]].concat();
        let kept: Vec<String> = [svg.as_slice(), &big, &jpeg]
            .into_iter()
            .map(|bytes| store.add_custom_icon(bytes).unwrap())
            .collect();
        assert!(kept.iter().all(|name| is_custom(name)), "{kept:?}");
        assert_eq!(
            store.custom_icon(&kept[0]).unwrap().as_deref(),
            Some(svg.as_slice())
        );
        assert!(is_svg(svg) && !is_svg(&big) && !is_svg(&jpeg));
        assert!(store.add_custom_icon(b"q7xk2mvp").is_err());
        assert_eq!(store.custom_icons().unwrap().len(), 3);
    }

    const DAY_MS: i64 = 24 * 60 * 60 * 1000;

    fn age(store: &Store, name: &str, ms: i64) {
        store
            .conn
            .execute(
                "UPDATE custom_icons SET created_at = ?2 WHERE name = ?1",
                params![name, now_ms() - ms],
            )
            .unwrap();
    }

    fn set_bot_icon(store: &mut Store, id: &str, icon: Option<String>) {
        store
            .update_ai_bot(
                id,
                &crate::bots::BotPatch {
                    icon: Some(icon),
                    ..Default::default()
                },
            )
            .unwrap();
    }

    #[test]
    fn images_are_not_removed_even_when_nothing_uses_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("k3wz7pqd.sqlite3");
        let (used, unused) = {
            let mut store = Store::open(&path).unwrap();
            let ws = store.create_workspace(None, "Lorem").unwrap();
            let used = store.add_custom_icon(&png(1)).unwrap();
            let unused = store.add_custom_icon(&png(2)).unwrap();
            store.set_workspace_icon(&ws.id, Some(&used), None).unwrap();
            age(&store, &used, 365 * DAY_MS);
            age(&store, &unused, 365 * DAY_MS);
            store.delete_workspace(&ws.id).unwrap();
            (used, unused)
        };
        let store = Store::open(&path).unwrap();
        assert_eq!(store.custom_icon(&used).unwrap(), Some(png(1)));
        assert_eq!(store.custom_icon(&unused).unwrap(), Some(png(2)));
    }

    #[test]
    fn a_bot_image_stays_after_a_day_and_after_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp.sqlite3");
        let (bot_id, name) = {
            let mut store = Store::open(&path).unwrap();
            let bot = store.create_ai_bot("r4nd0mzq", "").unwrap();
            let name = store.add_custom_icon(&png(5)).unwrap();
            set_bot_icon(&mut store, &bot.id, Some(name.clone()));
            age(&store, &name, 365 * DAY_MS);
            (bot.id, name)
        };
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.ai_bot(&bot_id).unwrap().icon.as_deref(),
            Some(name.as_str())
        );
        assert_eq!(store.custom_icon(&name).unwrap(), Some(png(5)));
        assert_eq!(store.custom_icons().unwrap(), [name]);
    }

    #[test]
    fn an_image_a_bot_stopped_using_stays() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v8pk3tnw.sqlite3");
        let name = {
            let mut store = Store::open(&path).unwrap();
            let bot = store.create_ai_bot("v8pk3tnw", "").unwrap();
            let name = store.add_custom_icon(&png(6)).unwrap();
            set_bot_icon(&mut store, &bot.id, Some(name.clone()));
            set_bot_icon(&mut store, &bot.id, None);
            age(&store, &name, 365 * DAY_MS);
            name
        };
        let store = Store::open(&path).unwrap();
        assert_eq!(store.custom_icon(&name).unwrap(), Some(png(6)));
    }

    #[test]
    fn images_can_be_added_past_two_hundred() {
        let mut store = Store::open_in_memory().unwrap();
        for n in 0..=200u32 {
            let mut image = PNG_MAGIC.to_vec();
            image.extend(n.to_le_bytes());
            store.add_custom_icon(&image).unwrap();
        }
        assert_eq!(store.custom_icons().unwrap().len(), 201);
    }

    #[test]
    fn export_and_import_carry_bot_images() {
        let mut from = Store::open_in_memory().unwrap();
        let bot = from.create_ai_bot("h2jw9cxe", "").unwrap();
        let name = from.add_custom_icon(&png(7)).unwrap();
        set_bot_icon(&mut from, &bot.id, Some(name.clone()));
        let mut zip = std::io::Cursor::new(Vec::new());
        crate::archive::export(&from, &mut zip).unwrap();

        let mut to = Store::open_in_memory().unwrap();
        zip.set_position(0);
        crate::archive::import(&mut to, &mut zip).unwrap();
        assert_eq!(
            to.ai_bot(&bot.id).unwrap().icon.as_deref(),
            Some(name.as_str())
        );
        assert_eq!(to.custom_icon(&name).unwrap(), Some(png(7)));
    }

    #[test]
    fn an_export_without_a_bot_image_still_imports_the_bot() {
        let mut from = Store::open_in_memory().unwrap();
        let bot = from.create_ai_bot("m5tq8ybd", "").unwrap();
        let name = from.add_custom_icon(&png(8)).unwrap();
        set_bot_icon(&mut from, &bot.id, Some(name.clone()));
        from.conn.execute("DELETE FROM custom_icons", []).unwrap();
        let mut zip = std::io::Cursor::new(Vec::new());
        crate::archive::export(&from, &mut zip).unwrap();

        let mut to = Store::open_in_memory().unwrap();
        zip.set_position(0);
        crate::archive::import(&mut to, &mut zip).unwrap();
        assert_eq!(
            to.ai_bot(&bot.id).unwrap().icon.as_deref(),
            Some(name.as_str())
        );
        assert_eq!(to.custom_icon(&name).unwrap(), None);

        to.add_custom_icon(&png(8)).unwrap();
        assert_eq!(to.custom_icon(&name).unwrap(), Some(png(8)));
    }

    #[test]
    fn export_and_import_carry_the_images() {
        let mut from = Store::open_in_memory().unwrap();
        let ws = from.create_workspace(None, "Lorem").unwrap();
        let name = from.add_custom_icon(&png(1)).unwrap();
        from.add_custom_icon(&png(2)).unwrap();
        from.set_workspace_icon(&ws.id, Some(&name), None).unwrap();
        let mut zip = std::io::Cursor::new(Vec::new());
        crate::archive::export(&from, &mut zip).unwrap();

        let mut to = Store::open_in_memory().unwrap();
        zip.set_position(0);
        crate::archive::import(&mut to, &mut zip).unwrap();
        assert_eq!(to.workspace(&ws.id).unwrap().icon, Some(name.clone()));
        assert_eq!(to.custom_icons().unwrap(), [name.clone()]);
        assert_eq!(to.custom_icon(&name).unwrap(), Some(png(1)));
    }

    #[test]
    fn an_export_without_its_image_is_rejected() {
        let mut from = Store::open_in_memory().unwrap();
        let ws = from.create_workspace(None, "Lorem").unwrap();
        let name = from.add_custom_icon(&png(1)).unwrap();
        from.set_workspace_icon(&ws.id, Some(&name), None).unwrap();
        from.conn.execute("DELETE FROM custom_icons", []).unwrap();
        let mut zip = std::io::Cursor::new(Vec::new());
        crate::archive::export(&from, &mut zip).unwrap();

        let mut to = Store::open_in_memory().unwrap();
        zip.set_position(0);
        let error = crate::archive::import(&mut to, &mut zip).unwrap_err();
        assert!(error.to_string().contains("Lorem"), "{error}");
        assert!(to.workspaces().unwrap().is_empty());
    }

    #[test]
    fn 画像の上限の定数() {
        assert_eq!(MAX_CUSTOM_ICON_BYTES, 262_144);
    }

    #[test]
    fn 自分で足した名前は中身のハッシュの形だけ() {
        let hash = "0123456789abcdef01234567";
        assert!(is_custom(&format!("custom-{hash}")));
        assert!(!is_custom(&format!("custom-{}", &hash[..23])));
        assert!(!is_custom(&format!("custom-{hash}0")));
        assert!(!is_custom("custom-abc"));
        assert!(!is_custom(&format!("custom-{}", hash.to_uppercase())));
        assert!(!is_custom(&format!("custom-{}g", &hash[..23])));
        assert!(!is_custom(&format!("other-{hash}")));
        assert!(!is_custom("star"));
    }

    #[test]
    fn 上限ちょうどの大きさの画像は足せる() {
        let mut store = Store::open_in_memory().unwrap();
        let mut exact = png(0);
        exact.resize(MAX_CUSTOM_ICON_BYTES, 0);
        let name = store.add_custom_icon(&exact).unwrap();
        assert_eq!(store.custom_icon(&name).unwrap(), Some(exact));
    }
}
