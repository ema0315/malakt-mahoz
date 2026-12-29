use malakt_words::say;
use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::{
    menu::{PopupMenu, PopupMenuItem},
    ActiveTheme,
};
use gpui_kit::*;
use malakt_core::{
    clock_style::{hex, Paint, Style, FONTS},
    face::Owner,
};
use malakt_plugins::{
    studio::{clip, PACK},
    Manifest,
};
use rodio::Source;

use crate::{db, plugins};

fn packs(cx: &App) -> impl Iterator<Item = &Manifest> {
    let plugins = plugins::get(cx);
    let active = plugins
        .found
        .plugins
        .iter()
        .filter(|p| p.manifest.is_pack() && plugins.state(p) == plugins::State::On)
        .map(|p| &p.manifest);
    let builtin = (!active.clone().any(|p| p.id == PACK.id)).then_some(&*PACK);
    builtin.into_iter().chain(active)
}

pub fn choices(sound: bool, cx: &App) -> Vec<(String, String)> {
    packs(cx)
        .flat_map(|pack| {
            let list = if sound { &pack.sounds } else { &pack.styles };
            let own = std::ptr::eq(pack, &*PACK);
            list.iter().map(move |item| {
                let title = if own {
                    malakt_words::tell(&item.title)
                } else {
                    &item.title
                };
                (format!("plugin:{}/{}", pack.id, item.id), title.to_owned())
            })
        })
        .collect()
}

fn lookup<'a>(
    key: &str,
    sound: bool,
    cx: &'a App,
) -> Option<(&'a Manifest, &'a malakt_plugins::manifest::Resource)> {
    let (id, name) = key.strip_prefix("plugin:")?.split_once('/')?;
    let pack = packs(cx).find(|p| p.id == id)?;
    let items = if sound { &pack.sounds } else { &pack.styles };
    Some((pack, items.iter().find(|i| i.id == name)?))
}

fn bytes(pack: &Manifest, file: &str, cx: &App) -> Option<Arc<[u8]>> {
    if std::ptr::eq(pack, &*PACK) {
        return Some(clip(file)?.into());
    }
    plugins::get(cx).plugin(&pack.id)?.assets.get(file).cloned()
}

pub fn paint(style: &Style, cx: &App) -> Paint {
    let mut p = Paint::default();
    if let Some((_, item)) = lookup(&style.background, false, cx) {
        let _ = p.apply(&item.css);
    }
    let _ = p.apply(&style.css);
    if let Some(accent) = hex(&style.accent) {
        p.accent = Some(accent)
    }
    if !style.font.is_empty() {
        p.font = Some(style.font.clone())
    }
    p
}

fn picture(key: &str, cx: &App) -> Option<Arc<RenderImage>> {
    if let Some(name) = key.strip_prefix("image:") {
        return crate::icons::custom_picture(name, 2048, cx);
    }
    let (pack, item) = lookup(key, false, cx)?;
    if item.file.is_empty() {
        return None;
    }
    let data = bytes(pack, &item.file, cx)?;
    type Cache = std::collections::HashMap<String, (std::sync::Weak<[u8]>, Arc<RenderImage>)>;
    thread_local! {static CACHE:std::cell::RefCell<Cache>=Default::default();}
    CACHE.with_borrow_mut(|cache| {
        cache.retain(|_, (source, _)| source.strong_count() > 0);
        let source = Arc::downgrade(&data);
        if let Some((old, image)) = cache.get(key) {
            if old.ptr_eq(&source) {
                return Some(image.clone());
            }
        }
        let pixels = crate::icons::pixels_of(&data, 2048)?;
        let image = crate::faces::render_image(pixels);
        cache.insert(key.to_owned(), (source, image.clone()));
        Some(image)
    })
}

pub fn background(key: &str, p: &Paint, cx: &App) -> Option<Div> {
    material(key, p, false, cx)
}

pub fn material(key: &str, p: &Paint, vivid: bool, cx: &App) -> Option<Div> {
    let image = picture(key, cx);
    if image.is_none() && p.start.is_none() && p.end.is_none() {
        return None;
    }
    let start = p.start.map_or(cx.theme().background, |n| rgb(n).into());
    let end = p.end.map_or(start, |n| rgb(n).into());
    let veil = if vivid {
        0.
    } else if p.ink.is_some() {
        0.12
    } else if cx.theme().mode.is_dark() {
        0.62
    } else {
        0.48
    };
    Some(
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(linear_gradient(
                145.,
                linear_color_stop(start, 0.),
                linear_color_stop(end, 1.),
            ))
            .children(image.map(|art| {
                img(art)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
            }))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(cx.theme().background.opacity(veil)),
            ),
    )
}

fn fail(owner: Owner, error: String, cx: &mut App) {
    match owner {
        Owner::Timer => crate::timer::shared(cx).update(cx, |s, cx| s.fail(error, cx)),
        Owner::Pomodoro => crate::pomodoro::shared(cx).update(cx, |s, cx| s.fail(error, cx)),
    }
}

fn write(owner: Owner, changes: &[(&str, &str)], cx: &mut App) {
    let result = db::shared(cx).update(cx, |db, cx| {
        let result = db.store.patch_clock_style(owner, changes);
        cx.notify();
        result
    });
    if let Err(e) = result {
        fail(owner, e.to_string(), cx)
    }
}

fn local_key(owner: Owner, field: &str) -> String {
    format!("{}.{}.path", owner.key(), field)
}

fn read_sound(path: &std::path::Path) -> Result<Arc<[u8]>, String> {
    let meta = path.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > 32 * 1024 * 1024 {
        return Err(say!("音声は32 MBまでのファイルを選んでください").into());
    }
    let data: Arc<[u8]> = std::fs::read(path).map_err(|e| e.to_string())?.into();
    rodio::Decoder::try_from(Cursor::new(data.clone()))
        .map_err(|e| say!("音声を開けませんでした: {e}", e))?;
    Ok(data)
}

pub fn play(owner: Owner, field: &str, key: &str, cx: &mut App) {
    if key.is_empty() || crate::ipc::is_child(cx) {
        return;
    }
    let local = (key == "local")
        .then(|| {
            db::shared(cx)
                .read(cx)
                .store
                .setting(&local_key(owner, field))
                .ok()
                .flatten()
        })
        .flatten();
    let clip = lookup(key, true, cx).and_then(|(pack, item)| bytes(pack, &item.file, cx));
    let task = cx.background_spawn(async move {
        let data = if let Some(path) = local {
            read_sound(path.as_ref())?
        } else {
            clip.ok_or(say!("通知音がありません。プラグインを確認してください"))?
        };
        let source = rodio::Decoder::try_from(Cursor::new(data)).map_err(|e| e.to_string())?;
        let mut stream =
            rodio::OutputStreamBuilder::open_default_stream().map_err(|e| e.to_string())?;
        stream.log_on_drop(false);
        let sink = rodio::Sink::connect_new(stream.mixer());
        sink.append(source.take_duration(Duration::from_secs(10)));
        sink.sleep_until_end();
        Ok::<(), String>(())
    });
    cx.spawn(async move |cx| {
        if let Err(e) = task.await {
            cx.update(|cx| fail(owner, say!("通知音を再生できませんでした: {e}", e), cx))
        }
    })
    .detach();
}

enum Picked {
    Image(Vec<u8>),
    Sound(String),
}

fn pick_file(owner: Owner, field: &'static str, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(say!("選択").into()),
    });
    cx.spawn(async move |cx| {
        let path = match paths.await {
            Ok(Ok(Some(paths))) => paths.into_iter().next(),
            Ok(Err(e)) => {
                cx.update(|cx| fail(owner, e.to_string(), cx));
                return;
            }
            _ => None,
        };
        let Some(path) = path else { return };
        let read = cx
            .background_executor()
            .spawn(async move {
                if field == "background" {
                    malakt_ai::picture::keep_file(&path).map(Picked::Image)
                } else {
                    read_sound(&path).map(|_| Picked::Sound(path.to_string_lossy().to_string()))
                }
            })
            .await;
        cx.update(|cx| {
            let input = match read {
                Ok(input) => input,
                Err(e) => return fail(owner, e, cx),
            };
            let result = db::shared(cx).update(cx, |db, cx| {
                let key = match input {
                    Picked::Image(bytes) => format!("image:{}", db.store.add_custom_icon(&bytes)?),
                    Picked::Sound(path) => {
                        db.store
                            .set_setting(&local_key(owner, field), Some(&path))?;
                        "local".into()
                    }
                };
                db.store.patch_clock_style(owner, &[(field, &key)])?;
                cx.notify();
                Ok::<_, malakt_core::Error>(key)
            });
            match result {
                Ok(key) if key == "local" => play(owner, field, &key, cx),
                Err(e) => fail(owner, e.to_string(), cx),
                _ => {}
            }
        })
    })
    .detach();
}

fn option(
    owner: Owner,
    field: &'static str,
    current: &str,
    key: String,
    title: impl Into<SharedString>,
) -> PopupMenuItem {
    PopupMenuItem::new(title)
        .checked(key == current)
        .on_click(move |_, _, cx| {
            write(owner, &[(field, &key)], cx);
            if matches!(field, "sound" | "break_sound") {
                play(owner, field, &key, cx)
            }
        })
}

pub fn menu(
    mut menu: PopupMenu,
    owner: Owner,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let style = match db::shared(cx).read(cx).store.clock_style(owner) {
        Ok(s) => s,
        Err(e) => return menu.label(e.to_string()),
    };
    menu = menu
        .separator()
        .submenu(say!("背景"), window, cx, move |mut m, _, cx| {
            m = m.scrollable(true).max_h(crate::clock::px(295.)).item(
                PopupMenuItem::new(say!("画像ファイルを選択…"))
                    .on_click(move |_, _, cx| pick_file(owner, "background", cx)),
            );
            for (key, title) in [
                ("", say!("盤面の標準")),
                ("plain", say!("背景なし")),
                ("progress", say!("進捗の塗り")),
                ("jacket", say!("再生中のジャケット")),
            ] {
                m = m.item(option(
                    owner,
                    "background",
                    &style.background,
                    key.into(),
                    title,
                ));
            }
            for (key, title) in choices(false, cx) {
                m = m.item(option(owner, "background", &style.background, key, title));
            }
            m
        })
        .submenu(say!("配色"), window, cx, move |mut m, _, _| {
            m = m.scrollable(true);
            for (key, title) in [
                ("", say!("標準")),
                ("#128BA8", say!("青磁")),
                ("#4378DC", say!("瑠璃")),
                ("#855BD4", say!("藤")),
                ("#DA4775", say!("木苺")),
                ("#EC693C", say!("柿")),
                ("#DDA520", say!("琥珀")),
                ("#249561", say!("若葉")),
                ("#8494AA", say!("銀鼠")),
            ] {
                m = m.item(option(owner, "accent", &style.accent, key.into(), title));
            }
            m
        })
        .submenu(say!("フォント"), window, cx, move |mut m, _, _| {
            m = m.scrollable(true);
            for (key, title) in std::iter::once(("", say!("標準"))).chain(FONTS) {
                m = m.item(option(
                    owner,
                    "font",
                    &style.font,
                    key.into(),
                    malakt_words::tell(title),
                ));
            }
            m
        });
    for (field, title, current) in [
        (
            "sound",
            if owner == Owner::Timer {
                say!("終了音")
            } else {
                say!("作業終了音")
            },
            style.sound,
        ),
        ("break_sound", say!("休憩終了音"), style.break_sound),
    ] {
        if owner == Owner::Timer && field == "break_sound" {
            continue;
        }
        menu = menu.submenu(title, window, cx, move |mut m, _, cx| {
            m = m
                .scrollable(true)
                .max_h(crate::clock::px(295.))
                .item(option(owner, field, &current, String::new(), say!("無音")))
                .item(
                    PopupMenuItem::new(say!("音声ファイルを選択…"))
                        .on_click(move |_, _, cx| pick_file(owner, field, cx)),
                );
            if let Ok(Some(path)) = db::shared(cx)
                .read(cx)
                .store
                .setting(&local_key(owner, field))
            {
                let name = std::path::Path::new(&path)
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy();
                m = m.item(option(
                    owner,
                    field,
                    &current,
                    "local".into(),
                    name.chars().take(22).collect::<String>(),
                ));
            }
            for (key, title) in choices(true, cx) {
                m = m.item(option(owner, field, &current, key, title));
            }
            m
        })
    }
    menu.separator().item(
        PopupMenuItem::new(say!("装飾を標準に戻す")).on_click(move |_, _, cx| {
            write(
                owner,
                &[
                    ("background", ""),
                    ("accent", ""),
                    ("font", ""),
                    ("css", ""),
                ],
                cx,
            )
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::{bytes, clip, Cursor, Owner, Paint, FONTS, PACK};

    #[gpui_kit::test]
    fn each_built_in_sound_is_handed_out_to_be_played(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            for entry in &PACK.sounds {
                let data = bytes(&PACK, &entry.file, cx);
                assert_eq!(data.as_deref(), clip(&entry.file), "{}", entry.file);
            }
        });
    }

    #[test]
    fn each_sound_decodes_and_each_style_has_an_independent_palette() {
        assert_eq!(PACK.sounds.len(), 20);
        for entry in &PACK.sounds {
            let data = clip(&entry.file).unwrap();
            let decoded = rodio::Decoder::try_from(Cursor::new(data)).unwrap();
            assert!(decoded.take(48000).any(|sample| sample.abs() > 0.01));
        }
        assert!(PACK.styles.len() * FONTS.len() * Owner::Timer.faces().len() > 100);
        for entry in &PACK.styles {
            let mut p = Paint::default();
            p.apply(&entry.css).unwrap();
            assert_ne!(p.start, p.end);
            assert!(p.accent.is_some());
        }
    }
}
