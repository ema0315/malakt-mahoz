use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::*;
use malakt_core::settings::LANGUAGE;
use malakt_words::tell;

use crate::db;

const CHANGED: &str = "language.changed";

struct Hint {
    ja: SharedString,
    shown: SharedString,
    window: AnyWindowHandle,
    input: Input,
}

enum Input {
    Line(WeakEntity<InputState>),
    Area(WeakEntity<TextareaState>),
}

#[derive(Default)]
struct Hints {
    all: Vec<Hint>,
    saved: Option<String>,
}

impl Global for Hints {}

macro_rules! follow_new {
    ($state:ty, $kind:ident, $cx:ident) => {
        $cx.observe_new::<$state>(|state, window, cx| {
            let Some(window) = window else {
                return;
            };
            let ja = state.presentation().placeholder().clone();
            if ja.is_empty() {
                return;
            }
            let shown = SharedString::from(tell(&ja).to_owned());
            if shown != ja {
                state.set_placeholder(shown.clone(), window, cx);
            }
            let hint = Hint {
                ja,
                shown,
                window: window.window_handle(),
                input: Input::$kind(cx.weak_entity()),
            };
            cx.global_mut::<Hints>().all.push(hint);
        })
        .detach();
    };
}

macro_rules! hint_input {
    ($name:ident, $state:ty, $kind:ident) => {
        pub fn $name(
            input: &Entity<$state>,
            ja: impl Into<SharedString>,
            window: &mut Window,
            cx: &mut App,
        ) {
            let ja = ja.into();
            let shown = SharedString::from(tell(&ja).to_owned());
            input.update(cx, |state, cx| {
                state.set_placeholder(shown.clone(), window, cx)
            });
            let own = input.downgrade();
            let hints = &mut cx.global_mut::<Hints>().all;
            hints.retain(|hint| !matches!(&hint.input, Input::$kind(one) if *one == own));
            hints.push(Hint {
                ja,
                shown,
                window: window.window_handle(),
                input: Input::$kind(own),
            });
        }
    };
}

hint_input!(hint_line, InputState, Line);
hint_input!(hint_area, TextareaState, Area);

pub fn init(cx: &mut App) {
    let saved = chosen(cx);
    cx.set_global(Hints {
        saved,
        ..Hints::default()
    });
    follow_new!(InputState, Line, cx);
    follow_new!(TextareaState, Area, cx);
    crate::ipc::on_note(CHANGED, |_, _, cx| follow(cx), cx);
    cx.observe(&db::shared(cx), |_, cx| {
        if chosen(cx) != cx.global::<Hints>().saved {
            follow(cx);
        }
    })
    .detach();
}

pub fn chosen(cx: &App) -> Option<String> {
    let store = &db::shared(cx).read(cx).store;
    store.setting(LANGUAGE).ok().flatten()
}

pub fn component_locale(shown: malakt_words::Shown) -> &'static str {
    match shown.code() {
        "zh-hans" => "zh-CN",
        "zh-hant" => "zh-TW",
        code => code,
    }
}

pub fn choose(code: Option<&str>, cx: &mut App) -> malakt_core::Result<()> {
    db::shared(cx).update(cx, |db, _| db.store.set_setting(LANGUAGE, code))?;
    follow(cx);
    crate::ipc::send_note(None, CHANGED, serde_json::Value::Null, cx);
    Ok(())
}

fn follow(cx: &mut App) {
    let store = &db::shared(cx).read(cx).store;
    let locale = malakt_words::os_locale();
    let changed = malakt_plugins::languages::speak_own(store, locale.as_deref());
    let saved = chosen(cx);
    cx.global_mut::<Hints>().saved = saved;
    if changed {
        malakt_words::on_screen(|| {
            gpui_kit::component::set_locale(component_locale(malakt_words::shown()));
            crate::fonts::refresh(cx);
            retell(cx);
        });
    }
}

pub fn retell(cx: &mut App) {
    if cx.has_global::<Hints>() {
        cx.defer(retell_every_window);
    }
}

fn retell_every_window(cx: &mut App) {
    crate::show_menus(cx);
    crate::app_look::retitle_all(cx);
    let hints = std::mem::take(&mut cx.global_mut::<Hints>().all);
    let kept: Vec<Hint> = hints
        .into_iter()
        .filter_map(|hint| retold(hint, cx))
        .collect();
    cx.global_mut::<Hints>().all.extend(kept);
    cx.refresh_windows();
}

fn retold(mut hint: Hint, cx: &mut App) -> Option<Hint> {
    macro_rules! put {
        ($input:ident) => {{
            let input = $input.upgrade()?;
            let now = SharedString::from(tell(&hint.ja).to_owned());
            if *input.read(cx).presentation().placeholder() == hint.shown {
                hint.window
                    .update(cx, |_, window, cx| {
                        input.update(cx, |s, cx| s.set_placeholder(now.clone(), window, cx))
                    })
                    .ok()?;
                hint.shown = now;
            }
        }};
    }
    match &hint.input {
        Input::Line(input) => put!(input),
        Input::Area(input) => put!(input),
    }
    Some(hint)
}

#[cfg(test)]
mod tests {
    use malakt_core::settings::LANGUAGE;
    use malakt_core::Store;

    use super::{choose, chosen, Hints};
    use crate::db;

    #[gpui_kit::test]
    fn the_language_is_kept_and_a_change_from_another_process_is_followed(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        cx.update(|cx| crate::init(Store::open(&path).unwrap(), cx));
        cx.update(db::watch);
        cx.update(|cx| assert_eq!(chosen(cx), None));
        cx.update(|cx| choose(Some("ja"), cx).unwrap());
        cx.update(|cx| assert_eq!(chosen(cx).as_deref(), Some("ja")));
        let mut outside = Store::open(&path).unwrap();
        assert_eq!(outside.setting(LANGUAGE).unwrap().as_deref(), Some("ja"));
        outside.set_setting(LANGUAGE, None).unwrap();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(chosen(cx), None);
            assert_eq!(cx.global::<Hints>().saved, None);
        });
    }
}
