mod common;

#[cfg(unix)]
use common::executable;
use common::*;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{px, size, AnyWindowHandle, AppContext, Bounds, Entity, TestAppContext};
use malakt_ai::keys::{KeyStore, MemoryKeys};
use malakt_ai::route::PROMPT as ROUTE_PROMPT;
use malakt_ai::shell::Spec;
use malakt_ai::Provider;
use malakt_core::bots::{AiBot, BotPatch};
use malakt_core::{Store, TaskDraft};
use malakt_mahoz::ai::{self, Item, Session};
use malakt_mahoz::idle::Why;
use malakt_mahoz::state::CustomizeSection;
use malakt_mahoz::{db, AiConfig, AiPane, MainView, Modal};
use serde_json::{json, Value};

struct World {
    sent: Arc<Mutex<Vec<Value>>>,
    replies: Arc<Mutex<VecDeque<Value>>>,
    routes: Arc<Mutex<VecDeque<String>>>,
    gh: Arc<Mutex<String>>,
    config: AiConfig,
    first: AiBot,
    a: AiBot,
    b: AiBot,
    db: Option<(tempfile::TempDir, std::path::PathBuf)>,
    model_lists: Arc<Mutex<std::collections::HashMap<String, Vec<String>>>>,
}

impl World {
    fn hang_gh(&self) {
        *self.gh.lock().unwrap() = if cfg!(windows) {
            "ping -n 120 127.0.0.1"
        } else {
            "sleep 120"
        }
        .to_owned();
    }

    fn reply(&self, value: Value) {
        self.replies.lock().unwrap().push_back(value);
    }

    fn say_back(&self, text: &str) {
        self.reply(text_reply(text));
    }

    fn system(&self, n: usize) -> String {
        self.sent.lock().unwrap()[n]["system"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn sent_count(&self) -> usize {
        self.sent.lock().unwrap().len()
    }
}

fn tool_reply(id: &str, name: &str, input: Value) -> Value {
    json!({"stop_reason": "tool_use", "content": [
        {"type": "tool_use", "id": id, "name": name, "input": input},
    ]})
}

fn three_bots(store: &mut Store) -> (AiBot, AiBot, AiBot) {
    let first = store.ai_bots().unwrap().remove(0);
    let a = store.create_ai_bot("たば", "敬語で短く答える").unwrap();
    let b = store.create_ai_bot("開発", "浮いた時ばかり").unwrap();
    store
        .remember_ai_bot(&a.id, "うわりと浮いた時ばか")
        .unwrap();
    store.remember_ai_bot(&b.id, "吾輩はここで始め").unwrap();
    let (a, b) = (store.ai_bot(&a.id).unwrap(), store.ai_bot(&b.id).unwrap());
    (first, a, b)
}

fn start(cx: &mut TestAppContext) -> World {
    let (dir, path, mut store) = file_store();
    let bots = three_bots(&mut store);
    let mut world = start_with(cx, store, bots);
    world.db = Some((dir, path));
    world
}

fn file_store() -> (tempfile::TempDir, std::path::PathBuf, Store) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let store = Store::open(&path).unwrap();
    (dir, path, store)
}

fn agents_do_not_start(cx: &mut gpui_kit::App) {
    malakt_mahoz::ai::agents::set_ask(Arc::new(|_, _, _| Err("名前はまだ無い。".into())), cx);
}

fn only_added_agents_start(cx: &mut gpui_kit::App) {
    malakt_mahoz::ai::agents::set_ask(
        Arc::new(|compat, shell, model| match compat.is_custom() {
            true => malakt_mahoz::ai::agents::ask_agent(compat, shell, model),
            false => Err("名前はまだ無い。".into()),
        }),
        cx,
    );
}

fn usage_does_not_start_programs(cx: &mut gpui_kit::App) {
    use malakt_mahoz::usage;
    usage::set_talk(
        Arc::new(|_, _| Err(std::io::ErrorKind::NotFound.into())),
        cx,
    );
    usage::set_shell_run(Arc::new(|_, _| Err("名前はまだ無い。".into())), cx);
}

fn start_with(cx: &mut TestAppContext, mut store: Store, bots: (AiBot, AiBot, AiBot)) -> World {
    ask_before_deleting(&mut store);
    cx.executor().allow_parking();
    let sent: Arc<Mutex<Vec<Value>>> = Arc::default();
    let replies: Arc<Mutex<VecDeque<Value>>> = Arc::default();
    let routes: Arc<Mutex<VecDeque<String>>> = Arc::default();
    let gh = Arc::new(Mutex::new("exit 1".to_owned()));
    let model_lists: Arc<Mutex<std::collections::HashMap<String, Vec<String>>>> = Arc::default();
    let keys = Arc::new(MemoryKeys::default());
    keys.set(Provider::Claude, "sk-ant-1").unwrap();
    if let Some(key) = GO_KEY_AT_START.with(|k| k.take()) {
        keys.set(Provider::OpenCodeGo, &key).unwrap();
    }
    let config = AiConfig {
        cursor: None,
        sdk: SDK_AT_START
            .with(|sdk| sdk.take())
            .unwrap_or_else(|| malakt_ai::cursor_sdk::installed_in("q7xk2mvp".into())),
        keys,
        env: Arc::new(|_| None),
        post: Arc::new({
            let (sent, replies, routes) = (sent.clone(), replies.clone(), routes.clone());
            move |_, _, body, _| {
                if body["system"]
                    .to_string()
                    .contains(ROUTE_PROMPT.lines().next().unwrap())
                {
                    let answer = routes.lock().unwrap().pop_front();
                    return answer
                        .map(|a| text_reply(&a))
                        .ok_or_else(|| "である吾輩は猫である名前はまだ無いどこで生".into());
                }
                sent.lock().unwrap().push(body.clone());
                replies.lock().unwrap().pop_front().ok_or_else(|| {
                    malakt_ai::fault("感じがあったばかりである。", "q7xk2mvp y9fz3wqd")
                })
            }
        }),
        get: Arc::new({
            let model_lists = model_lists.clone();
            move |url, headers| {
                if url == malakt_ai::usage::GO_USAGE_URL {
                    let key = headers[0].1.strip_prefix("Bearer ").unwrap();
                    if GO_DOWN.lock().unwrap().contains(key) {
                        return Err("w3pq".into());
                    }
                    *GO_READS.lock().unwrap().entry(key.to_owned()).or_default() += 1;
                    let percent = if GO_USED_MORE.lock().unwrap().contains(key) {
                        91
                    } else {
                        85
                    };
                    return Ok(json!({"usage": {
                        "rolling": {"percent":62}, "weekly":{"percent":40}, "monthly":{"percent":percent}
                    }}).to_string());
                }
                if let Some(ids) = model_lists.lock().unwrap().get(url) {
                    let rows: Vec<Value> = ids.iter().map(|id| json!({"id": id})).collect();
                    return Ok(json!({"data": rows}).to_string());
                }
                if url == malakt_ai::usage::PRICES_URL {
                    return Ok(json!({"anthropic": {"models": {
                        "claude-opus-5-6": {"cost": {"input": 4, "output": 20}}
                    }}})
                    .to_string());
                }
                if url == "https://api.cursor.com/v1/models" {
                    return Ok(json!({"items": [
                        {"id": "q7xk2mvp", "displayName": "Q7xk 2mvp",
                         "parameters": [
                            {"id": "effort", "values": [{"value": "low"}, {"value": "xhigh"}]},
                            {"id": "fast", "values": [{"value": "true"}, {"value": "false"}]}]},
                    ]})
                    .to_string());
                }
                Err(format!("かもあとで {url} を読めません"))
            }
        }),
        probe: Arc::new({
            let model_lists = model_lists.clone();
            move |url, _| match model_lists.lock().unwrap().get(url) {
                Some(ids) => {
                    let rows: Vec<Value> = ids.iter().map(|id| json!({"id": id})).collect();
                    Ok((200, json!({"data": rows}).to_string()))
                }
                None => Err(format!("かもあとで {url} あったそうだこ")),
            }
        }),
        form: Arc::new(|url, _| Err(format!("かもあとで {url} 輩はここで始"))),
        gh: Arc::new({
            let gh = gh.clone();
            move |_| Spec::shell(&gh.lock().unwrap())
        }),
        slack: Arc::new(|_| Vec::new()),
        agents: Arc::new(|_| Some(Vec::new())),
        whoami: Arc::new(|_| vec![Spec::shell("exit 1")]),
        gh_progress: Arc::new(|_| vec![Spec::shell("exit 1")]),
        forge: Arc::new(|_, _| vec![Spec::shell("exit 1")]),
        forge_login: Arc::new(|_| None),
        forge_progress: Arc::new(|_, _| Vec::new()),
        slack_wait: Duration::from_secs(20),
        turn_grace: malakt_ai::agent::TURN_GRACE,
        files: std::env::temp_dir().join(format!("malakt-bot-state-{}", std::process::id())),
        staged: std::env::temp_dir().join(format!("malakt-bot-staged-{}", std::process::id())),
        warming: Default::default(),
        refreshed: Default::default(),
    };
    cx.update(|cx| {
        malakt_mahoz::init_with(store, config.clone(), cx);
        only_added_agents_start(cx);
        usage_does_not_start_programs(cx);
        wait_for_rooms(cx);
    });
    World {
        sent,
        replies,
        routes,
        gh,
        model_lists,
        config,
        first: bots.0,
        a: bots.1,
        b: bots.2,
        db: None,
    }
}

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    let opened = common::open(cx, size(px(2000.), px(1125.)));
    ui(cx, opened.0, |window, _| window.activate_window());
    opened
}

fn bots(cx: &mut TestAppContext) -> Vec<AiBot> {
    cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap())
}

fn bot(cx: &mut TestAppContext, id: &str) -> AiBot {
    cx.update(|cx| db::shared(cx).read(cx).store.ai_bot(id).unwrap())
}

fn write_bot(cx: &mut TestAppContext, id: &str, patch: BotPatch) -> AiBot {
    let changed = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let bot = db.store.update_ai_bot(id, &patch).unwrap();
            cx.notify();
            bot
        })
    });
    cx.run_until_parked();
    changed
}

fn open_customize(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    open_section(cx, window, view, CustomizeSection::AiBots);
}

fn close_customize(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.close_top_dialog(window, cx))
    });
    ui(cx, window, |_, _| {});
}

fn open_pane_settings(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
) -> Entity<AiPane> {
    if !cx.update(|cx| view.read(cx).ai_open) {
        toggle_bots(cx, window);
    }
    let pane = cx
        .update(|cx| view.read(cx).ai_pane.clone())
        .expect("チャットが開く");
    ui(cx, window, |_, cx| {
        pane.update(cx, |pane, cx| {
            pane.settings_open = true;
            cx.notify();
        })
    });
    pane
}

fn settings_of(
    cx: &mut TestAppContext,
    view: &Entity<MainView>,
    place: Place,
) -> Entity<malakt_mahoz::ai_settings::AiSettings> {
    cx.update(|cx| match place {
        Place::Customize => view.read(cx).ai_settings.clone(),
        Place::Pane => view
            .read(cx)
            .ai_pane
            .clone()
            .expect("間というものを見たし")
            .read(cx)
            .settings
            .clone(),
    })
}

fn open_bot_of(cx: &mut TestAppContext, view: &Entity<MainView>, place: Place) -> Option<String> {
    let settings = settings_of(cx, view, place);
    cx.update(|cx| settings.read(cx).bot_open.clone())
}

fn press_row(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    place: Place,
    ix: usize,
) {
    let id = bots(cx)[ix].id.clone();
    let settings = settings_of(cx, view, place);
    ui(cx, window, |window, cx| {
        settings.update(cx, |s, cx| s.toggle_bot(&id, window, cx))
    });
}

fn close_open_bot(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    place: Place,
) {
    if open_bot_of(cx, view, place).is_some() {
        let settings = settings_of(cx, view, place);
        ui(cx, window, |window, cx| {
            settings.update(cx, |s, cx| s.cancel_bot(window, cx))
        });
    }
}

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle) -> (String, String) {
    click(cx, window, "ai-bot-name");
    let name = copy_all(cx, window);
    click(cx, window, "ai-bot-text");
    (name, copy_all(cx, window))
}

fn open_chat_pane(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
) -> Entity<AiPane> {
    toggle_bots(cx, window);
    cx.update(|cx| view.read(cx).ai_pane.clone())
        .expect("チャットが開く")
}

fn set_bot(cx: &mut TestAppContext, id: &str) {
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_bot(id, cx)));
    cx.run_until_parked();
}

fn current_bot(cx: &mut TestAppContext) -> String {
    let shared = session(cx);
    cx.update(|cx| shared.read(cx).current_bot(cx).unwrap().id)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Customize,
    Pane,
}

macro_rules! each_case {
    ($name:ident, $body:ident, { $($case:ident => ($($arg:expr),+)),+ $(,)? }) => {
        mod $name {
            use super::*;
            $(
                #[gpui_kit::test]
                fn $case(cx: &mut TestAppContext) {
                    $body(cx, $($arg),+)
                }
            )+
        }
    };
}

const PLACES: [Place; 2] = [Place::Customize, Place::Pane];

fn open_place(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    place: Place,
) {
    match place {
        Place::Customize => open_customize(cx, window, view),
        Place::Pane => {
            open_pane_settings(cx, window, view);
        }
    }
}

fn close_place(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    place: Place,
) {
    match place {
        Place::Customize => {
            if cx.update(|cx| view.read(cx).modal != Modal::None) {
                close_customize(cx, window, view);
            }
        }
        Place::Pane => {
            let pane = cx.update(|cx| view.read(cx).ai_pane.clone());
            if pane.is_some_and(|pane| cx.update(|cx| pane.read(cx).settings_open)) {
                click(cx, window, "ai-sub-close");
                ui(cx, window, |_, _| {});
            }
        }
    }
}

fn settings_opened_and_closed_change_no_bot(cx: &mut TestAppContext, place: Place) {
    start(cx);
    let (window, view) = open(cx);
    let before = bots(cx);
    assert_eq!(before.len(), 3);
    open_place(cx, window, &view, place);
    close_place(cx, window, &view, place);
    assert_eq!(bots(cx), before, "{place:?}: あるしかしそ");
    open_place(cx, window, &view, place);
    for ix in 0..3 {
        close_open_bot(cx, window, &view, place);
        press_row(cx, window, &view, place, ix);
        press_row(cx, window, &view, place, ix);
        assert_eq!(bots(cx), before, "{place:?}: bot {ix} かフワフワした");
        press_row(cx, window, &view, place, ix);
        click(cx, window, "ai-bot-name");
        click(cx, window, "ai-bot-text");
        press(cx, window, "escape");
        assert_eq!(bots(cx), before, "{place:?}: bot {ix} を Esc で閉じる");
        assert_eq!(
            open_bot_of(cx, &view, place),
            None,
            "{place:?}: Esc で bot が閉じる"
        );
        press_row(cx, window, &view, place, ix);
        press_row(cx, window, &view, place, (ix + 1) % 3);
        assert_eq!(bots(cx), before, "{place:?}: bot {ix} から次を開く");
        close_place(cx, window, &view, place);
        assert_eq!(bots(cx), before, "{place:?}: bot 名前はまだ無いどこ");
        open_place(cx, window, &view, place);
        assert_eq!(bots(cx), before, "{place:?}: たから別");
    }
    close_place(cx, window, &view, place);
    assert_eq!(bots(cx), before);
}
each_case!(opening_and_closing_settings_changes_no_bot, settings_opened_and_closed_change_no_bot, {
    customize => (Place::Customize),
    pane => (Place::Pane),
});

fn an_open_bot_shows_its_own_texts_in(cx: &mut TestAppContext, place: Place) {
    let world = start(cx);
    let (window, view) = open(cx);
    open_place(cx, window, &view, place);
    for round in 0..2 {
        close_open_bot(cx, window, &view, place);
        for (ix, bot) in [&world.first, &world.a, &world.b].into_iter().enumerate() {
            press_row(cx, window, &view, place, ix);
            assert_eq!(
                shown(cx, window),
                (bot.name.clone(), bot.instructions.clone()),
                "{place:?} {round} かし: bot {ix}"
            );
        }
    }
    close_place(cx, window, &view, place);
    assert_eq!(
        bots(cx),
        vec![world.first.clone(), world.a.clone(), world.b.clone()]
    );
}
each_case!(an_open_bot_shows_its_own_name_and_instructions, an_open_bot_shows_its_own_texts_in, {
    customize => (Place::Customize),
    pane => (Place::Pane),
});

fn what_is_written_is_saved_to_that_bot_in(cx: &mut TestAppContext, place: Place) {
    let world = start(cx);
    let (window, view) = open(cx);
    let n = 0;
    open_place(cx, window, &view, place);
    let (a_name, a_text) = (format!("たば {n}"), format!("た時ばかりは {n}\n2 行目"));
    let (b_name, b_text) = (format!("開発 {n}"), format!("コードだけ {n}"));
    let first = bot(cx, &world.first.id);

    press_row(cx, window, &view, place, 1);
    retype(cx, window, "ai-bot-name", &a_name);
    press(cx, window, "enter");
    assert_eq!(bot(cx, &world.a.id).name, a_name, "{place:?}");
    retype(cx, window, "ai-bot-text", &a_text);
    press_row(cx, window, &view, place, 2);
    let a = bot(cx, &world.a.id);
    assert_eq!(
        (a.name.as_str(), a.instructions.as_str()),
        (&*a_name, &*a_text)
    );
    let b = bot(cx, &world.b.id);
    assert_eq!(shown(cx, window), (b.name.clone(), b.instructions.clone()));

    retype(cx, window, "ai-bot-name", &b_name);
    retype(cx, window, "ai-bot-text", &b_text);
    press_row(cx, window, &view, place, 2);
    let b = bot(cx, &world.b.id);
    assert_eq!(
        (b.name.as_str(), b.instructions.as_str()),
        (&*b_name, &*b_text)
    );
    assert_eq!(bot(cx, &world.a.id), a, "{place:?}");
    assert_eq!(bot(cx, &world.first.id), first, "{place:?}");
    assert_eq!(b.memory, world.b.memory);
    assert_eq!(a.memory, world.a.memory);

    press_row(cx, window, &view, place, 1);
    assert_eq!(shown(cx, window), (a_name.clone(), a_text.clone()));
    press_row(cx, window, &view, place, 2);
    assert_eq!(shown(cx, window), (b_name.clone(), b_text.clone()));
    press_row(cx, window, &view, place, 2);
    close_place(cx, window, &view, place);
    assert_eq!(bot(cx, &world.a.id), a, "{place:?}");
    assert_eq!(bot(cx, &world.b.id), b, "{place:?}");
}
each_case!(what_is_written_in_settings_is_saved_to_that_bot_and_read_back, what_is_written_is_saved_to_that_bot_in, {
    customize => (Place::Customize),
    pane => (Place::Pane),
});

#[gpui_kit::test]
fn what_is_written_is_saved_when_the_settings_close(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    for (n, place) in PLACES.into_iter().enumerate() {
        let b_before = bot(cx, &world.b.id);
        open_place(cx, window, &view, place);
        press_row(cx, window, &view, place, 1);
        let name = format!("恐ろしいとも思 {n}");
        retype(cx, window, "ai-bot-name", &name);
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.a.id).name, name, "{place:?}: 名前");

        open_place(cx, window, &view, place);
        if open_bot_of(cx, &view, place).is_none() {
            press_row(cx, window, &view, place, 1);
        }
        let text = format!("じめじめした所 {n}");
        retype(cx, window, "ai-bot-text", &text);
        close_place(cx, window, &view, place);
        let a = bot(cx, &world.a.id);
        assert_eq!(a.instructions, text, "{place:?}: インストラクション");
        assert_eq!(a.name, name, "{place:?}");
        assert_eq!(bot(cx, &world.b.id), b_before, "{place:?}: ほかの bot");

        open_place(cx, window, &view, place);
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.a.id), a, "{place:?}");
    }
}

type Leave = fn(&mut TestAppContext, AnyWindowHandle, &Entity<MainView>, Place);

const CLOSE_THE_SETTINGS: Leave = close_place;
const CLOSE_THE_ROW: Leave = |cx, window, view, place| press_row(cx, window, view, place, 1);
const OPEN_ANOTHER_BOT: Leave = |cx, window, view, place| press_row(cx, window, view, place, 2);
const ADD_A_BOT: Leave = |cx, window, _, _| {
    reveal_settings(cx, window, "ai-bot-add", 120.);
    click(cx, window, "ai-bot-add");
};
const MOVE_BETWEEN_THE_FIELDS: Leave = |cx, window, view, place| {
    click(cx, window, "ai-bot-text");
    click(cx, window, "ai-bot-name");
    click(cx, window, "ai-bot-text");
    press_row(cx, window, view, place, 1);
};

fn open_settings_keep_a_bot_changed_elsewhere(cx: &mut TestAppContext, place: Place, leave: Leave) {
    let world = start(cx);
    let (window, view) = open(cx);
    open_place(cx, window, &view, place);
    close_open_bot(cx, window, &view, place);
    press_row(cx, window, &view, place, 1);
    let (name, text) = ("AI 時ばかりは何".to_owned(), "AI たそうだこの".to_owned());
    let written = write_bot(
        cx,
        &world.a.id,
        BotPatch {
            name: Some(name.clone()),
            instructions: Some(text.clone()),
            background: Some(Some("tint text:#0f0f0f".into())),
            ..Default::default()
        },
    );
    let b = bot(cx, &world.b.id);
    leave(cx, window, &view, place);
    assert_eq!(bot(cx, &world.a.id), written);
    assert_eq!(bot(cx, &world.b.id), b, "ほかの bot");
    close_place(cx, window, &view, place);
    open_place(cx, window, &view, place);
    close_open_bot(cx, window, &view, place);
    press_row(cx, window, &view, place, 1);
    assert_eq!(shown(cx, window), (name, text));
    press_row(cx, window, &view, place, 1);
    close_place(cx, window, &view, place);
    assert_eq!(bot(cx, &world.a.id), written);
}
each_case!(open_settings_do_not_overwrite_a_bot_changed_elsewhere, open_settings_keep_a_bot_changed_elsewhere, {
    customize_closed => (Place::Customize, CLOSE_THE_SETTINGS),
    customize_row_closed => (Place::Customize, CLOSE_THE_ROW),
    customize_another_bot_opened => (Place::Customize, OPEN_ANOTHER_BOT),
    customize_bot_added => (Place::Customize, ADD_A_BOT),
    customize_fields_visited => (Place::Customize, MOVE_BETWEEN_THE_FIELDS),
    pane_closed => (Place::Pane, CLOSE_THE_SETTINGS),
    pane_row_closed => (Place::Pane, CLOSE_THE_ROW),
    pane_another_bot_opened => (Place::Pane, OPEN_ANOTHER_BOT),
    pane_bot_added => (Place::Pane, ADD_A_BOT),
    pane_fields_visited => (Place::Pane, MOVE_BETWEEN_THE_FIELDS),
});

#[gpui_kit::test]
fn open_settings_neither_restore_nor_empty_instructions(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    for place in PLACES {
        open_place(cx, window, &view, place);
        press_row(cx, window, &view, place, 0);
        let written = write_bot(
            cx,
            &world.first.id,
            BotPatch {
                instructions: Some(format!("{place:?} 所でニャーニャー泣いていた")),
                ..Default::default()
            },
        );
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.first.id), written, "{place:?}: かフワフワし");
        open_place(cx, window, &view, place);
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.first.id), written, "{place:?}: わりと浮");

        open_place(cx, window, &view, place);
        let emptied = write_bot(
            cx,
            &world.first.id,
            BotPatch {
                instructions: Some(String::new()),
                ..Default::default()
            },
        );
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.first.id), emptied, "{place:?}: たただ彼の掌");
        open_place(cx, window, &view, place);
        close_open_bot(cx, window, &view, place);
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.first.id), emptied, "{place:?}");
    }
}

fn acp_shell_saved(cx: &mut TestAppContext) -> Option<String> {
    store(cx, |s| s.setting("ai.acp_shell").unwrap())
}

fn open_acp_shell(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    place: Place,
) {
    match place {
        Place::Customize => open_section(cx, window, view, CustomizeSection::AiBehavior),
        Place::Pane => open_place(cx, window, view, place),
    }
    reveal_settings(cx, window, "acp-shell-choice", -120.);
}

fn shell_shown(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &'static str,
) -> Vec<String> {
    let mut shown = Vec::new();
    ui(cx, window, |window, _| {
        shown = window
            .elements()
            .iter()
            .filter(|e| e.visible() && e.path().contains(&name.into()))
            .filter_map(|e| e.label().map(str::to_owned))
            .collect();
    });
    shown
}

fn acp_shell_shown(cx: &mut TestAppContext, window: AnyWindowHandle) -> Vec<String> {
    shell_shown(cx, window, "acp-shell-choice-name")
}

fn start_with_shells(cx: &mut TestAppContext) -> World {
    let world = start(cx);
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(
                vec![
                    profile("q7xk2mvp", "/bin/sh"),
                    profile("h3nd8wzr", "/bin/sh"),
                ],
                cx,
            )
        })
    });
    world
}

fn choose_acp_shell_elsewhere(cx: &mut TestAppContext, id: &str) {
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.set_acp_profile(Some(id), cx))
    });
    cx.run_until_parked();
}

fn settings_opened_and_closed_keep_the_acp_shell(cx: &mut TestAppContext, place: Place) {
    let _world = start_with_shells(cx);
    let (window, view) = open(cx);
    open_acp_shell(cx, window, &view, place);
    close_place(cx, window, &view, place);
    assert_eq!(acp_shell_saved(cx), None, "{place:?}");
    choose_acp_shell_elsewhere(cx, "q7xk2mvp");
    open_acp_shell(cx, window, &view, place);
    assert_eq!(acp_shell_shown(cx, window), ["q7xk2mvp"], "{place:?}");
    close_place(cx, window, &view, place);
    assert_eq!(
        acp_shell_saved(cx).as_deref(),
        Some("q7xk2mvp"),
        "{place:?}"
    );
}
each_case!(opening_and_closing_settings_keeps_the_acp_shell, settings_opened_and_closed_keep_the_acp_shell, {
    customize => (Place::Customize),
    pane => (Place::Pane),
});

fn open_settings_keep_an_acp_shell_chosen_elsewhere(cx: &mut TestAppContext, place: Place) {
    let _world = start_with_shells(cx);
    choose_acp_shell_elsewhere(cx, "q7xk2mvp");
    let (window, view) = open(cx);
    open_acp_shell(cx, window, &view, place);
    assert_eq!(acp_shell_shown(cx, window), ["q7xk2mvp"], "{place:?}");
    choose_acp_shell_elsewhere(cx, "h3nd8wzr");
    assert_eq!(acp_shell_shown(cx, window), ["h3nd8wzr"], "{place:?}");
    close_place(cx, window, &view, place);
    assert_eq!(
        acp_shell_saved(cx).as_deref(),
        Some("h3nd8wzr"),
        "{place:?}"
    );
    open_acp_shell(cx, window, &view, place);
    assert_eq!(acp_shell_shown(cx, window), ["h3nd8wzr"], "{place:?}");
    assert_eq!(
        acp_shell_saved(cx).as_deref(),
        Some("h3nd8wzr"),
        "{place:?}"
    );
}
each_case!(open_settings_do_not_overwrite_an_acp_shell_chosen_elsewhere, open_settings_keep_an_acp_shell_chosen_elsewhere, {
    customize => (Place::Customize),
    pane => (Place::Pane),
});

fn settings_show_the_name_of_the_ai_shell(cx: &mut TestAppContext, place: Place) {
    let _world = start_with_shells(cx);
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx)
            .update(cx, |terms, cx| terms.set_ai_profile(Some("q7xk2mvp"), cx))
    });
    let (window, view) = open(cx);
    open_acp_shell(cx, window, &view, place);
    reveal_settings(cx, window, "shell-choice", -120.);
    assert_eq!(
        shell_shown(cx, window, "shell-choice-name"),
        ["q7xk2mvp"],
        "{place:?}"
    );
}
each_case!(settings_show_the_chosen_ai_shell_by_its_name, settings_show_the_name_of_the_ai_shell, {
    customize => (Place::Customize),
    pane => (Place::Pane),
});

#[gpui_kit::test]
fn two_open_settings_do_not_overwrite_each_other(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    let pane = open_pane_settings(cx, window, &view);
    press_row(cx, window, &view, Place::Pane, 1);
    assert_eq!(
        cx.update(|cx| pane.read(cx).settings.read(cx).bot_open.clone()),
        Some(world.a.id.clone())
    );
    click(cx, window, "ai-sub-close");
    assert_eq!(bot(cx, &world.a.id), world.a);

    open_customize(cx, window, &view);
    press_row(cx, window, &view, Place::Customize, 1);
    retype(cx, window, "ai-bot-name", "ニャー泣いていた事だけは");
    retype(cx, window, "ai-bot-text", "ある吾輩は猫である名前は");
    press_row(cx, window, &view, Place::Customize, 1);
    let saved = bot(cx, &world.a.id);
    assert_eq!(saved.name, "ニャー泣いていた事だけは");
    assert_eq!(saved.instructions, "ある吾輩は猫である名前は");
    close_customize(cx, window, &view);
    assert_eq!(bot(cx, &world.a.id), saved);

    open_pane_settings(cx, window, &view);
    assert_eq!(
        open_bot_of(cx, &view, Place::Pane),
        Some(world.a.id.clone())
    );
    assert_eq!(
        shown(cx, window),
        (saved.name.clone(), saved.instructions.clone())
    );
    press_row(cx, window, &view, Place::Pane, 1);
    assert_eq!(bot(cx, &world.a.id), saved, "チャットの設定の行を閉じる");
    click(cx, window, "ai-sub-close");
    assert_eq!(bot(cx, &world.a.id), saved, "チャットの設定を閉じる");

    open_customize(cx, window, &view);
    press_row(cx, window, &view, Place::Customize, 2);
    close_customize(cx, window, &view);
    open_pane_settings(cx, window, &view);
    press_row(cx, window, &view, Place::Pane, 2);
    retype(cx, window, "ai-bot-text", "ーニャー泣いていた事だけは");
    press_row(cx, window, &view, Place::Pane, 2);
    click(cx, window, "ai-sub-close");
    let saved_b = bot(cx, &world.b.id);
    assert_eq!(saved_b.instructions, "ーニャー泣いていた事だけは");
    open_customize(cx, window, &view);
    assert_eq!(
        shown(cx, window),
        (saved_b.name.clone(), saved_b.instructions.clone())
    );
    press_row(cx, window, &view, Place::Customize, 2);
    close_customize(cx, window, &view);
    assert_eq!(bot(cx, &world.b.id), saved_b);
    assert_eq!(bot(cx, &world.a.id), saved);
}

#[gpui_kit::test]
fn a_bot_changed_by_the_ai_survives_open_settings(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    let pane = open_chat_pane(cx, window, &view);
    open_customize(cx, window, &view);
    press_row(cx, window, &view, Place::Customize, 2);
    close_customize(cx, window, &view);

    world.reply(tool_reply(
        "t1",
        "update_ai_bot",
        json!({"id": world.b.id, "name": "て煮て食う", "instructions": "ワした 3 つまで"}),
    ));
    world.say_back("うだこの書。");
    say(cx, window, &pane, "開発の bot えて煮て食うという");
    wait(cx, "AI れたかとんと", |s| {
        !s.busy && matches!(s.items.last(), Some(Item::Assistant(_)))
    });
    let changed = bot(cx, &world.b.id);
    assert_eq!(
        (changed.name.as_str(), changed.instructions.as_str()),
        ("て煮て食う", "ワした 3 つまで")
    );

    open_customize(cx, window, &view);
    close_customize(cx, window, &view);
    assert_eq!(bot(cx, &world.b.id), changed, "あるしかしそ");
    open_customize(cx, window, &view);
    if open_bot_of(cx, &view, Place::Customize).is_some() {
        assert_eq!(
            shown(cx, window),
            (changed.name.clone(), changed.instructions.clone())
        );
        press_row(cx, window, &view, Place::Customize, 2);
    }
    close_customize(cx, window, &view);
    assert_eq!(bot(cx, &world.b.id), changed, "行を閉じる");
    assert_eq!(bot(cx, &world.a.id), world.a);
    assert_eq!(bot(cx, &world.first.id), world.first);
}

fn listed_bot(cx: &mut TestAppContext, first: &str) -> Option<String> {
    read(cx, |s| {
        s.chats
            .iter()
            .find(|c| c.id == s.chat_id())
            .map(|c| c.bot.clone().unwrap_or_else(|| first.to_owned()))
    })
}

fn assert_chat_matches_bot(cx: &mut TestAppContext, world: &World, case: &str) {
    if let Some(owner) = listed_bot(cx, &world.first.id) {
        assert_eq!(current_bot(cx), owner, "{case}: 会話の bot うだこの書 bot");
    }
}

#[gpui_kit::test]
fn each_chat_stays_with_the_bot_it_was_held_with(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    let pane = open_chat_pane(cx, window, &view);
    let talks = [
        (world.first.clone(), "最初の bot した所"),
        (world.a.clone(), "じめした所"),
        (world.b.clone(), "いう話であ"),
    ];
    let mut chats: Vec<String> = Vec::new();
    for (ix, (bot, text)) in talks.iter().enumerate() {
        set_bot(cx, &bot.id);
        assert_eq!(current_bot(cx), bot.id);
        assert!(read(cx, |s| s.items.is_empty()), "{}", bot.name);
        world.say_back(&format!("{} です。", bot.name));
        say(cx, window, &pane, text);
        wait(cx, "生れたかと", |s| !s.busy && s.items.len() >= 2);
        assert!(world.system(ix).contains(&bot.id), "{}", world.system(ix));
        for (other, _) in talks.iter().filter(|(other, _)| other.id != bot.id) {
            if !other.instructions.is_empty() {
                assert!(!world.system(ix).contains(&other.instructions));
            }
        }
        assert_chat_matches_bot(cx, &world, &bot.name);
        chats.push(read(cx, |s| s.chat_id().to_owned()));
    }
    let listed: Vec<(String, Option<String>)> = read(cx, |s| {
        s.chats
            .iter()
            .map(|c| (c.id.clone(), c.bot.clone()))
            .collect()
    });
    for ((bot, _), chat) in talks.iter().zip(&chats) {
        let owner = listed
            .iter()
            .find(|(id, _)| id == chat)
            .expect("一覧にある");
        let owner = owner.1.as_deref().unwrap_or(&world.first.id);
        assert_eq!(owner, bot.id, "{}", bot.name);
    }

    for ((bot, text), chat) in talks.iter().zip(&chats) {
        set_bot(cx, &bot.id);
        assert_eq!(current_bot(cx), bot.id);
        assert_eq!(read(cx, |s| s.chat_id().to_owned()), *chat, "{}", bot.name);
        assert_eq!(
            read(cx, |s| s.items.first().cloned()),
            Some(Item::User((*text).into()))
        );
        assert_chat_matches_bot(cx, &world, &bot.name);
    }

    for ((bot, text), chat) in talks.iter().zip(&chats) {
        let shared = session(cx);
        cx.update(|cx| shared.update(cx, |s, cx| s.open_chat(chat, cx)));
        cx.run_until_parked();
        let case = format!("一覧から「{text}」を開く");
        assert_chat_matches_bot(cx, &world, &case);
        if read(cx, |s| s.chat_id().to_owned()) != *chat {
            continue;
        }
        assert_eq!(current_bot(cx), bot.id, "{case}");
        let n = world.sent_count();
        world.say_back("続きです。");
        say(cx, window, &pane, "続き");
        wait(cx, "生れたかと", |s| !s.busy && s.items.len() >= 4);
        assert!(
            world.system(n).contains(&bot.id),
            "{case}: {}",
            world.system(n)
        );
        assert_chat_matches_bot(cx, &world, &case);
    }
}

#[gpui_kit::test]
fn the_bot_and_its_chat_come_back_after_a_restart(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tasks.db");
    let mut store = Store::open(&path).unwrap();
    let bots = three_bots(&mut store);
    let world = start_with(cx, store, bots);
    let (window, view) = open(cx);
    let pane = open_chat_pane(cx, window, &view);
    world.say_back("はい。");
    say(cx, window, &pane, "最初の bot した所");
    wait(cx, "生れたかと", |s| !s.busy && s.items.len() >= 2);
    let first_chat = read(cx, |s| s.chat_id().to_owned());
    set_bot(cx, &world.a.id);
    world.say_back("浮いた時ばか。");
    say(cx, window, &pane, "じめした所");
    wait(cx, "生れたかと", |s| !s.busy && s.items.len() >= 2);
    let a_chat = read(cx, |s| s.chat_id().to_owned());
    let a_items = read(cx, |s| s.items.clone());
    assert_ne!(first_chat, a_chat);
    cx.update(ai::flush);

    let config = world.config.clone();
    cx.update(|cx| ai::init(config, cx));
    cx.run_until_parked();
    assert_eq!(current_bot(cx), world.a.id);
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), a_chat);
    assert_eq!(read(cx, |s| s.items.clone()), a_items);
    assert_chat_matches_bot(cx, &world, "わりと浮");
    let listed: Vec<(String, Option<String>)> = read(cx, |s| {
        s.chats
            .iter()
            .map(|c| (c.id.clone(), c.bot.clone()))
            .collect()
    });
    assert!(
        listed.contains(&(a_chat.clone(), Some(world.a.id.clone()))),
        "{listed:?}"
    );
    let first_owner = listed
        .iter()
        .find(|(id, _)| *id == first_chat)
        .expect("一覧にある");
    assert_eq!(
        first_owner.1.as_deref().unwrap_or(&world.first.id),
        world.first.id,
        "{listed:?}"
    );
    set_bot(cx, &world.first.id);
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), first_chat);
    assert_eq!(
        read(cx, |s| s.items.first().cloned()),
        Some(Item::User("最初の bot した所".into()))
    );
    flush(cx);
    let reopened = Store::open(&path).unwrap();
    assert_eq!(
        reopened.ai_bots().unwrap(),
        vec![world.first.clone(), world.a.clone(), world.b.clone()]
    );
}

fn flush(cx: &mut TestAppContext) {
    cx.update(ai::flush);
    cx.run_until_parked();
}

fn parallel_rows(cx: &mut TestAppContext, window: AnyWindowHandle) -> usize {
    let mut rows = 0;
    ui(cx, window, |window, _| {
        rows = (0..8usize)
            .filter(|ix| window.try_find(("ai-parallel", *ix)).is_some())
            .count();
    });
    rows
}

#[gpui_kit::test]
fn a_parallel_chat_shows_only_with_the_bot_that_started_it(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let bots = three_bots(&mut store);
    let task = |store: &mut Store, title: &str| {
        store
            .create_task(None, &TaskDraft::titled(title))
            .unwrap()
            .id
    };
    let one = task(&mut store, "それは");
    let world = start_with(cx, store, bots);
    let (window, view) = open(cx);
    let pane = open_chat_pane(cx, window, &view);

    set_bot(cx, &world.a.id);
    world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
    say(cx, window, &pane, "聞くとそれは書");
    wait(cx, "しその当時", |s| s.busy && s.pending.is_some());
    let a_chat = read(cx, |s| s.chat_id().to_owned());
    world.hang_gh();
    world.routes.lock().unwrap().push_back("NEW".into());
    say(
        cx,
        window,
        &pane,
        "https://github.com/example/repo/issues/1 ばかりで",
    );
    wait(cx, "じがあったばかり", |s| s.parallel.len() == 1);
    let state = {
        let shared = session(cx);
        cx.update(|cx| {
            let p = &shared.read(cx).parallel[0];
            (p.done, p.error.clone(), p.session.read(cx).items.clone())
        })
    };
    assert!(!state.0, "{state:?}");
    assert_eq!(parallel_rows(cx, window), 1, "した所 bot 々我々を捕えて");
    let worker_bot = {
        let shared = session(cx);
        cx.update(|cx| {
            let worker = shared.read(cx).parallel[0].session.clone();
            let bot = worker.read(cx).current_bot(cx).unwrap().id;
            bot
        })
    };
    assert_eq!(worker_bot, world.a.id, "並列の会話も、同じ bot 間中で一");

    set_bot(cx, &world.b.id);
    assert_eq!(current_bot(cx), world.b.id);
    assert!(read(cx, |s| s.items.is_empty()));
    assert_eq!(parallel_rows(cx, window), 0, "ほかの bot はここで始");
    set_bot(cx, &world.first.id);
    assert_eq!(parallel_rows(cx, window), 0, "最初の bot る吾輩は猫");
    assert!(read(cx, |s| s.items.is_empty()));

    set_bot(cx, &world.a.id);
    assert_eq!(parallel_rows(cx, window), 1, "ワした bot けは記憶して");
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.open_chat(&a_chat, cx)));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), a_chat);
    assert_eq!(current_bot(cx), world.a.id);
    assert_eq!(parallel_rows(cx, window), 1, "うのは時々");
    assert!(read(cx, |s| s.busy && s.pending.is_some()));
    assert!(read(cx, |s| !s.parallel[0].done));
    cx.update(ai::kill_all);
    cx.run_until_parked();
}

fn bot_errors(cx: &mut TestAppContext, window: AnyWindowHandle) -> usize {
    let mut errors = 0;
    ui(cx, window, |window, _| {
        errors = window.find_all("ai-bots-error").len();
    });
    errors
}

#[gpui_kit::test]
fn what_is_being_typed_survives_a_change_elsewhere(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    let mut n = 0;
    for place in PLACES {
        for field in ["ai-bot-name", "ai-bot-text"] {
            n += 1;
            let case = format!("{place:?}: {field}");
            open_place(cx, window, &view, place);
            close_open_bot(cx, window, &view, place);
            press_row(cx, window, &view, place, 1);
            let typed = format!("た時ばか {n}");
            retype(cx, window, field, &typed);
            let (name, text) = (format!("AI の名前 {n}"), format!("AI の指示 {n}"));
            write_bot(
                cx,
                &world.a.id,
                BotPatch {
                    name: Some(name.clone()),
                    instructions: Some(text.clone()),
                    ..Default::default()
                },
            );
            let b = bot(cx, &world.b.id);
            press_row(cx, window, &view, place, 1);
            close_place(cx, window, &view, place);
            let saved = bot(cx, &world.a.id);
            let expected = if field == "ai-bot-name" {
                (typed, text)
            } else {
                (name, typed)
            };
            assert_eq!((saved.name, saved.instructions), expected, "{case}");
            assert_eq!(bot(cx, &world.b.id), b, "{case}: ほかの bot");
        }
    }
}

fn typing_the_old_text_back_keeps_a_change_elsewhere_in(cx: &mut TestAppContext, place: Place) {
    let world = start(cx);
    let (window, view) = open(cx);
    let mut n = 0;
    for field in ["ai-bot-name", "ai-bot-text"] {
        n += 1;
        let case = format!("{place:?}: {field}");
        open_place(cx, window, &view, place);
        close_open_bot(cx, window, &view, place);
        press_row(cx, window, &view, place, 1);
        let before = bot(cx, &world.a.id);
        let old = if field == "ai-bot-name" {
            before.name.clone()
        } else {
            before.instructions.clone()
        };
        retype(cx, window, field, "た時ばか");
        let written = write_bot(
            cx,
            &world.a.id,
            BotPatch {
                name: Some(format!("AI の名前 {n}")),
                instructions: Some(format!("AI の指示 {n}")),
                ..Default::default()
            },
        );
        retype(cx, window, field, &old);
        press_row(cx, window, &view, place, 1);
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.a.id), written, "{case}");
    }
}
each_case!(typing_the_old_text_back_does_not_overwrite_a_change_elsewhere, typing_the_old_text_back_keeps_a_change_elsewhere_in, {
    customize => (Place::Customize),
    pane => (Place::Pane),
});

#[gpui_kit::test]
fn an_emptied_name_keeps_the_name_without_an_error(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    for place in PLACES {
        open_place(cx, window, &view, place);
        close_open_bot(cx, window, &view, place);
        press_row(cx, window, &view, place, 1);
        let before = bot(cx, &world.a.id);
        click(cx, window, "ai-bot-name");
        press(cx, window, "secondary-a");
        press(cx, window, "backspace");
        click(cx, window, "ai-bot-text");
        ui(cx, window, |_, _| {});
        assert_eq!(bot(cx, &world.a.id), before, "{place:?}");
        assert_eq!(bot_errors(cx, window), 0, "{place:?}");
        close_open_bot(cx, window, &view, place);
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.a.id), before, "{place:?}: なかったた");
    }
}

#[gpui_kit::test]
fn deleting_a_bot_removes_only_that_bot(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    let place = Place::Customize;
    open_place(cx, window, &view, place);
    press_row(cx, window, &view, place, 2);
    let (first, b) = (bot(cx, &world.first.id), bot(cx, &world.b.id));
    let settings = settings_of(cx, &view, place);
    ui(cx, window, |_, cx| {
        settings.update(cx, |s, cx| s.delete_bot(&world.a.id, cx))
    });
    ui(cx, window, |_, _| {});
    assert_eq!(bots(cx), vec![first.clone(), b.clone()]);
    assert_eq!(
        open_bot_of(cx, &view, place),
        Some(world.b.id.clone()),
        "捕えて煮て bot ぷうわりと浮"
    );
    ui(cx, window, |_, cx| {
        settings.update(cx, |s, cx| s.delete_bot(&world.b.id, cx))
    });
    ui(cx, window, |_, _| {});
    assert_eq!(bots(cx), vec![first]);
    assert_eq!(open_bot_of(cx, &view, place), None);
    assert_eq!(bot_errors(cx, window), 0);
}

#[gpui_kit::test]
fn forgetting_removes_one_memory_of_that_bot(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    for id in [&world.a.id, &world.b.id] {
        for fact in ["見当がつ", "締め切りは金曜"] {
            cx.update(|cx| {
                db::shared(cx).update(cx, |db, cx| {
                    db.store.remember_ai_bot(id, fact).unwrap();
                    cx.notify();
                })
            });
        }
    }
    cx.run_until_parked();
    let b = bot(cx, &world.b.id);
    let before = bot(cx, &world.a.id);
    let kept: Vec<&str> = before.memories().filter(|m| *m != "見当がつ").collect();
    assert_eq!(kept.len() + 1, before.memories().count());
    let place = Place::Customize;
    open_place(cx, window, &view, place);
    press_row(cx, window, &view, place, 1);
    let settings = settings_of(cx, &view, place);
    ui(cx, window, |_, cx| {
        settings.update(cx, |s, cx| s.forget(&world.a.id, "見当がつ", cx))
    });
    ui(cx, window, |_, _| {});
    let a = bot(cx, &world.a.id);
    assert_eq!(a.memories().collect::<Vec<_>>(), kept);
    assert_eq!(bot(cx, &world.b.id), b, "ほかの bot 書生というのは時々");
}

fn bots_window_panes(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
) -> (Entity<AiPane>, Option<Entity<MainView>>) {
    ui(cx, window, |_, _| {});
    cx.update_window(window, |_, window, cx| {
        let chat: Entity<AiPane> =
            malakt_mahoz::window_pane(window, cx).expect("bots のウィンドウ");
        let panes = chat.read(cx).panes();
        (chat, panes)
    })
    .unwrap()
}

type PaneShape = (String, Vec<(u32, Option<String>, Option<String>, bool)>);

fn pane_shape(cx: &mut TestAppContext, panes: &Entity<MainView>) -> PaneShape {
    cx.update(|cx| {
        let state = panes.read(cx).session_state(cx);
        (
            state.layout.clone().unwrap_or_default(),
            state
                .panes
                .iter()
                .map(|(id, p)| (*id, p.bot.clone(), p.bot_chat.clone(), p.term))
                .collect(),
        )
    })
}

#[gpui_kit::test]
fn the_panes_of_the_bots_window_come_back(cx: &mut TestAppContext) {
    use malakt_core::panes::{Action, Dir};
    use malakt_mahoz::PaneMode;
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("tasks.db")).unwrap();
    let bots = three_bots(&mut store);
    let world = start_with(cx, store, bots);
    let open_bots = |cx: &mut TestAppContext| {
        let window =
            cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
        let session = session(cx);
        cx.update(|cx| {
            let at = malakt_mahoz::ipc::win_ref(window, cx);
            session.update(cx, |s, _| s.chat_window = Some(at))
        });
        cx.run_until_parked();
        window
    };
    let setting = |cx: &mut TestAppContext| -> Value {
        flush(cx);
        let saved = cx.update(|cx| db::shared(cx).read(cx).store.setting("ai.ui").unwrap());
        serde_json::from_str(&saved.expect("画面の状態")).unwrap()
    };
    let window = open_bots(cx);
    assert_eq!(setting(cx)["panes"], Value::Null);
    let (chat, _) = bots_window_panes(cx, window);
    let panes = cx
        .update_window(window, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    let (a, b) = (world.a.id.clone(), world.b.id.clone());
    cx.update_window(window, |_, window, cx| {
        panes.update(cx, |p, cx| {
            let right = p.split_pane(Dir::Right, window, cx);
            p.pane_pick = None;
            p.put_bot_in_pane(right, &a, window, cx);
            p.pane_action(Action::Tab, window, cx);
            p.pane_pick = None;
            let tab = p.layout.focus();
            p.put_term_in_pane(tab, window, cx);
            let down = p.split_pane(Dir::Down, window, cx);
            p.pane_pick = None;
            p.put_bot_in_pane(down, &b, window, cx);
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let spoken = cx.update(|cx| panes.read(cx).layout.tabs(1)[0]);
    let secretary = cx
        .update(|cx| panes.read(cx).children[&spoken].read(cx).bot_pane.clone())
        .expect("感じがあった");
    world.say_back("浮いた時ばか。");
    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(spoken, cx)));
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| {
        secretary.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input("じめした所", cx);
        secretary.update(cx, |pane, cx| pane.submit(window, cx));
    });
    let talked = cx.update(|cx| secretary.read(cx).pane_chat(cx));
    for _ in 0..1500 {
        cx.run_until_parked();
        let shared = session(cx);
        let done = cx.update(|cx| {
            let s = shared.read(cx);
            s.chats.iter().any(|c| c.id == talked) && !s.pane_chat_busy(&talked, cx)
        });
        if done {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(secretary);
    assert_eq!(world.sent.lock().unwrap().len(), 1, "は猫である");
    let known = |shape: PaneShape| -> PaneShape {
        let panes = shape.1.into_iter();
        let panes =
            panes.map(|(id, bot, chat, term)| (id, bot, chat.filter(|_| id == spoken), term));
        (shape.0, panes.collect())
    };
    let before = known(pane_shape(cx, &panes));
    assert_eq!(before.1.len(), 3, "{before:?}");
    assert_eq!(
        before
            .1
            .iter()
            .find(|p| p.0 == spoken)
            .unwrap()
            .2
            .as_deref(),
        Some(talked.as_str())
    );
    assert!(read(cx, |s| s.chats.iter().any(|c| c.id == talked)));
    let bots_shown: Vec<_> = before.1.iter().map(|p| (p.1.clone(), p.3)).collect();
    assert!(bots_shown.contains(&(Some(a.clone()), false)), "{before:?}");
    assert!(bots_shown.contains(&(Some(b.clone()), false)), "{before:?}");
    assert!(bots_shown.contains(&(None, true)), "{before:?}");
    let saved = setting(cx);
    assert!(saved["panes"].is_string(), "{saved}");

    drop((chat, panes));
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.chat_window), None);
    let window = open_bots(cx);
    let (_, panes) = bots_window_panes(cx, window);
    let panes = panes.expect("ペインが戻る");
    assert_eq!(known(pane_shape(cx, &panes)), before);
    assert_eq!(read(cx, |s| s.error.clone()), None);
    assert_eq!(setting(cx), saved);
    drop(panes);
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    let closed = setting(cx);
    assert_eq!(closed["panes"], saved["panes"]);

    let config = world.config.clone();
    cx.update(|cx| ai::init(config, cx));
    cx.run_until_parked();
    let fresh = session(cx);
    cx.update(|cx| fresh.update(cx, |s, _| s.restore.take()));
    let window = open_bots(cx);
    let (_, panes) = bots_window_panes(cx, window);
    let panes = panes.expect("ペインが戻る");
    assert_eq!(known(pane_shape(cx, &panes)), before);
    assert_eq!(read(cx, |s| s.error.clone()), None);
    assert_eq!(setting(cx)["panes"], closed["panes"]);

    cx.update_window(window, |_, window, cx| {
        panes.update(cx, |p, cx| {
            for id in p.layout.panes() {
                if p.children.contains_key(&id) {
                    p.close_pane(id, window, cx);
                }
            }
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| panes.read(cx).layout.panes().len()), 1);
    assert_eq!(setting(cx)["panes"], Value::Null);
    drop(panes);
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    let window = open_bots(cx);
    let (_, panes) = bots_window_panes(cx, window);
    assert!(panes.is_none());
}

#[gpui_kit::test]
fn bots_side_by_side_line_up_in_their_cards(cx: &mut TestAppContext) {
    use gpui_kit::test::TestQueryExt;
    use malakt_core::panes::Dir;
    use malakt_mahoz::PaneMode;
    let mut store = Store::open_in_memory().unwrap();
    let bots = three_bots(&mut store);
    store.set_setting("panels.float", Some("1")).unwrap();
    let world = start_with(cx, store, bots);
    let window = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    let session = session(cx);
    cx.update(|cx| {
        let at = malakt_mahoz::ipc::win_ref(window, cx);
        session.update(cx, |s, _| {
            s.chat_window = Some(at);
            s.shell_place = ai::ShellPlace::Closed;
        })
    });
    cx.run_until_parked();
    let (chat, _) = bots_window_panes(cx, window);
    let panes = cx
        .update_window(window, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    let b = world.b.id.clone();
    cx.update_window(window, |_, window, cx| {
        panes.update(cx, |p, cx| {
            let right = p.split_pane(Dir::Right, window, cx);
            p.pane_pick = None;
            p.put_bot_in_pane(right, &b, window, cx);
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, _| {
        let left = window.find(("pane", 0usize)).bounds();
        let right = window.find(("pane", 1usize)).bounds();
        let (lw, rw) = (f32::from(left.size.width), f32::from(right.size.width));
        assert!((lw - rw).abs() <= 1., "{lw} {rw}");
        let mut sends: Vec<_> = window
            .elements()
            .into_iter()
            .filter(|e| e.path().last() == Some(&gpui_kit::ElementId::from("ai-send")))
            .collect();
        assert_eq!(sends.len(), 2);
        sends.sort_by(|a, b| {
            f32::from(a.bounds().origin.x).total_cmp(&f32::from(b.bounds().origin.x))
        });
        let (a, b) = (sends[0].bounds(), sends[1].bounds());
        assert_eq!(a.origin.y, b.origin.y);
        let gap = 8.;
        let ia = f32::from(left.right() - a.right()) - gap / 2.;
        let ib = f32::from(right.right() - b.right()) - gap;
        assert!((ia - ib).abs() <= 1., "{ia} {ib}");
        assert!(ia > gap, "{ia}");
    });
}

fn window_bots(cx: &mut TestAppContext, panes: &Entity<MainView>) -> Vec<String> {
    let shared = current_bot(cx);
    cx.update(|cx| {
        let p = panes.read(cx);
        p.layout
            .panes()
            .into_iter()
            .map(|id| match p.children.get(&id) {
                Some(child) => {
                    let pane = child.read(cx).bot_pane.clone().expect("bot のペイン");
                    pane.read(cx).pane_bot(cx).expect("ペインの bot")
                }
                None => shared.clone(),
            })
            .collect()
    })
}

fn selected_bot(
    cx: &mut TestAppContext,
    windows: &[AnyWindowHandle],
    view: &Entity<MainView>,
) -> Option<String> {
    for window in windows {
        ui(cx, *window, |_, _| {});
    }
    cx.update(|cx| view.read(cx).shown_bot(cx))
}

#[gpui_kit::test]
fn a_bot_in_the_sidebar_brings_its_pane_forward(cx: &mut TestAppContext) {
    use malakt_core::panes::Dir;
    use malakt_mahoz::PaneMode;
    let world = start(cx);
    let (first, a, b) = (
        world.first.id.clone(),
        world.a.id.clone(),
        world.b.id.clone(),
    );
    let (main, view) = open(cx);
    let order: Vec<String> =
        cx.update(|cx| view.read(cx).bots.iter().map(|b| b.id.clone()).collect());
    let row = |id: &str| {
        order
            .iter()
            .position(|b| b == id)
            .expect("左のメニューの行")
    };

    let bots = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    let shared = session(cx);
    cx.update(|cx| {
        let at = malakt_mahoz::ipc::win_ref(bots, cx);
        shared.update(cx, |s, _| s.chat_window = Some(at))
    });
    set_bot(cx, &a);
    let (chat, _) = bots_window_panes(cx, bots);
    let panes = cx
        .update_window(bots, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    let (left, right) = cx
        .update_window(bots, |_, window, cx| {
            panes.update(cx, |p, cx| {
                let right = p.split_pane(Dir::Right, window, cx);
                p.pane_pick = None;
                p.put_bot_in_pane(right, &b, window, cx);
                (p.primary, right)
            })
        })
        .unwrap();
    assert_eq!(window_bots(cx, &panes), [a.clone(), b.clone()]);
    let windows = [main, bots];

    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(left, cx)));
    ui(cx, bots, |window, _| window.activate_window());
    assert_eq!(selected_bot(cx, &windows, &view), Some(a.clone()));
    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(right, cx)));
    assert_eq!(selected_bot(cx, &windows, &view), Some(b.clone()));
    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(left, cx)));
    assert_eq!(selected_bot(cx, &windows, &view), Some(a.clone()));
    ui(cx, main, |window, _| window.activate_window());
    assert_eq!(selected_bot(cx, &windows, &view), Some(a.clone()));

    click(cx, main, ("bot", row(&b)));
    assert_eq!(window_bots(cx, &panes), [a.clone(), b.clone()]);
    assert_eq!(cx.update(|cx| panes.read(cx).layout.focus()), right);
    assert_eq!(cx.update(|cx| cx.active_window()), Some(bots));
    assert_eq!(selected_bot(cx, &windows, &view), Some(b.clone()));
    ui(cx, main, |window, _| window.activate_window());
    click(cx, main, ("bot", row(&a)));
    assert_eq!(window_bots(cx, &panes), [a.clone(), b.clone()]);
    assert_eq!(cx.update(|cx| panes.read(cx).layout.focus()), left);
    assert_eq!(cx.update(|cx| cx.active_window()), Some(bots));
    assert_eq!(selected_bot(cx, &windows, &view), Some(a.clone()));

    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(right, cx)));
    assert_eq!(selected_bot(cx, &windows, &view), Some(b.clone()));
    ui(cx, main, |window, _| window.activate_window());
    click(cx, main, ("bot", row(&first)));
    assert_eq!(window_bots(cx, &panes), [a.clone(), first.clone()]);
    assert_eq!(cx.update(|cx| panes.read(cx).layout.focus()), right);
    assert_eq!(selected_bot(cx, &windows, &view), Some(first.clone()));

    let tab = cx
        .update_window(bots, |_, window, cx| {
            panes.update(cx, |p, cx| {
                let tab = p.add_pane_tab(window, cx);
                p.put_bot_in_pane(tab, &b, window, cx);
                p.focus_pane(right, cx);
                tab
            })
        })
        .unwrap();
    assert_eq!(selected_bot(cx, &windows, &view), Some(first.clone()));
    let shown = |cx: &mut TestAppContext| -> Vec<u32> {
        cx.update(|cx| {
            panes
                .read(cx)
                .layout
                .visible()
                .into_iter()
                .map(|(id, _)| id)
                .collect()
        })
    };
    assert!(!shown(cx).contains(&tab));
    ui(cx, main, |window, _| window.activate_window());
    click(cx, main, ("bot", row(&b)));
    assert_eq!(cx.update(|cx| panes.read(cx).layout.focus()), tab);
    assert!(shown(cx).contains(&tab));
    assert_eq!(selected_bot(cx, &windows, &view), Some(b.clone()));
    assert_eq!(
        window_bots(cx, &panes),
        [a.clone(), first.clone(), b.clone()]
    );
    assert_eq!(read(cx, |s| s.error.clone()), None);
}

#[gpui_kit::test]
fn a_bot_in_the_sidebar_picks_its_pane_in_a_bots_window_of_another_process(
    cx: &mut TestAppContext,
) {
    use malakt_core::panes::Dir;
    let world = start(cx);
    let (first, a, b) = (
        world.first.id.clone(),
        world.a.id.clone(),
        world.b.id.clone(),
    );
    let (main, view) = open(cx);
    let order: Vec<String> =
        cx.update(|cx| view.read(cx).bots.iter().map(|b| b.id.clone()).collect());
    let row = |id: &str| {
        order
            .iter()
            .position(|b| b == id)
            .expect("左のメニューの行")
    };
    set_bot(cx, &a);
    let mut child = start_child(cx, &world);
    let bots = child.update(|cx| {
        malakt_mahoz::child::open_here(&malakt_mahoz::child::Open::Bots, cx).unwrap();
        cx.windows()[0]
    });
    cx.run_until_parked();
    let (chat, _) = bots_window_panes(&mut child, bots);
    let panes = child
        .update_window(bots, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    let (left, right) = child
        .update_window(bots, |_, window, cx| {
            panes.update(cx, |p, cx| {
                let right = p.split_pane(Dir::Right, window, cx);
                p.pane_pick = None;
                p.put_bot_in_pane(right, &b, window, cx);
                (p.primary, right)
            })
        })
        .unwrap();
    child.update(|cx| panes.update(cx, |p, cx| p.focus_pane(left, cx)));
    ui(&mut child, bots, |_, _| {});
    ui(cx, main, |window, _| window.activate_window());

    click(cx, main, ("bot", row(&b)));
    ui(&mut child, bots, |_, _| {});
    assert_eq!(child.update(|cx| panes.read(cx).layout.focus()), right);
    assert_eq!(window_bots(&mut child, &panes), [a.clone(), b.clone()]);

    ui(cx, main, |window, _| window.activate_window());
    click(cx, main, ("bot", row(&first)));
    ui(&mut child, bots, |_, _| {});
    assert_eq!(window_bots(&mut child, &panes), [a, first]);
    assert_eq!(read(cx, |s| s.error.clone()), None);
}

fn tray_rows(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    pane: Option<u32>,
) -> (usize, usize) {
    let mut rows = (0, 0);
    ui(cx, window, |window, _| {
        let count = |found: &dyn Fn(gpui_kit::ElementId) -> bool| {
            let n = |name: &'static str| (0..8usize).filter(|ix| found((name, *ix).into())).count();
            (n("ai-running"), n("ai-parallel"))
        };
        rows = match pane {
            Some(id) => {
                let scoped = window.within(("pane", id as usize));
                count(&|id| scoped.try_find(id).is_some())
            }
            None => count(&|id| window.try_find(id).is_some()),
        };
    });
    rows
}

#[gpui_kit::test]
fn a_chat_on_the_way_to_another_window_keeps_asking_until_it_is_taken(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let bots = three_bots(&mut store);
    let task = store
        .create_task(None, &TaskDraft::titled("それは"))
        .unwrap()
        .id;
    let world = start_with(cx, store, bots);
    let (window, view) = open(cx);
    let here = bot_in_new_pane(cx, window, &view, &world.a.id);
    world.reply(tool_reply("t1", "delete_task", json!({"id": task})));
    say_here(cx, &here, "聞くとそれは書");
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    let asking = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update(|cx| talk.read(cx).pending.is_some())
    };
    for _ in 0..1500 {
        if asking(cx) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(asking(cx));
    let chat = cx.update(|cx| talk.read(cx).chat_id().to_owned());
    let shared = session(cx);

    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.keep_for_move(&talk, cx);
            s.release_guest(&talk, cx);
        })
    });
    assert!(asking(cx));
    let taken = cx
        .update(|cx| shared.update(cx, |s, cx| s.guest_chat(&chat, cx)))
        .unwrap();
    assert_eq!(taken, talk);
    assert!(asking(cx));
    cx.update(|cx| shared.update(cx, |s, cx| s.release_guest(&taken, cx)));
    assert!(!asking(cx));
}

#[gpui_kit::test]
fn the_work_of_a_bot_shows_only_in_its_own_panes(cx: &mut TestAppContext) {
    use malakt_core::panes::Dir;
    use malakt_mahoz::PaneMode;
    let mut store = Store::open_in_memory().unwrap();
    let bots = three_bots(&mut store);
    let one = store
        .create_task(None, &TaskDraft::titled("それは"))
        .unwrap()
        .id;
    let world = start_with(cx, store, bots);
    let (main_bot, other) = (world.first.id.clone(), world.b.id.clone());
    assert_eq!(
        cx.update(|cx| db::shared(cx).read(cx).store.main_ai_bot().unwrap().id),
        main_bot
    );
    let (main, view) = open(cx);
    let pane = open_chat_pane(cx, main, &view);

    set_bot(cx, &main_bot);
    world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
    say(cx, main, &pane, "聞くとそれは書");
    wait(cx, "しその当時", |s| s.busy && s.pending.is_some());
    world.hang_gh();
    world.routes.lock().unwrap().push_back("NEW".into());
    say(
        cx,
        main,
        &pane,
        "https://github.com/example/repo/issues/1 ばかりで",
    );
    wait(cx, "じがあったばかり", |s| s.parallel.len() == 1);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft::titled("https://github.com/example/repo/issues/2");
            db.store.create_task(None, &draft).unwrap();
            cx.notify();
        })
    });
    wait(cx, "めて人間というもの", |s| {
        s.autos_running().len() == 1
    });
    assert_eq!(
        tray_rows(cx, main, None),
        (1, 1),
        "メインの bot 々我々を捕えて"
    );

    set_bot(cx, &other);
    assert_eq!(tray_rows(cx, main, None), (0, 0), "ほかの bot はここで始");

    let bots = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    let shared = session(cx);
    cx.update(|cx| {
        let at = malakt_mahoz::ipc::win_ref(bots, cx);
        shared.update(cx, |s, _| s.chat_window = Some(at))
    });
    let (chat, _) = bots_window_panes(cx, bots);
    let panes = cx
        .update_window(bots, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    let (left, right) = cx
        .update_window(bots, |_, window, cx| {
            panes.update(cx, |p, cx| {
                let right = p.split_pane(Dir::Right, window, cx);
                p.pane_pick = None;
                p.put_bot_in_pane(right, &main_bot, window, cx);
                (p.primary, right)
            })
        })
        .unwrap();
    assert_eq!(window_bots(cx, &panes), [other.clone(), main_bot.clone()]);
    assert_eq!(
        tray_rows(cx, bots, Some(left)),
        (0, 0),
        "ほかの bot いる吾輩はここで始"
    );
    assert_eq!(
        tray_rows(cx, bots, Some(right)),
        (1, 1),
        "メインの bot ばかりである吾"
    );
    assert_eq!(tray_rows(cx, main, None), (0, 0));

    cx.update_window(bots, |_, window, cx| {
        panes.update(cx, |p, cx| p.put_bot_in_pane(right, &other, window, cx))
    })
    .unwrap();
    set_bot(cx, &main_bot);
    assert_eq!(window_bots(cx, &panes), [main_bot.clone(), other.clone()]);
    assert_eq!(
        tray_rows(cx, bots, Some(left)),
        (1, 1),
        "メインの bot ばかりである吾"
    );
    assert_eq!(
        tray_rows(cx, bots, Some(right)),
        (0, 0),
        "ほかの bot いる吾輩はここで始"
    );

    assert!(read(cx, |s| !s.parallel[0].done && s.autos_running().len() == 1));
    cx.update(ai::kill_all);
    cx.run_until_parked();
}

fn send(cx: &mut TestAppContext, text: &str) {
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| assert!(s.send(text, String::new(), cx))));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_pane_offers_no_continue_for_a_parallel_chat(cx: &mut TestAppContext) {
    use malakt_core::panes::Dir;
    use malakt_mahoz::PaneMode;
    let mut store = Store::open_in_memory().unwrap();
    let bots = three_bots(&mut store);
    let one = store
        .create_task(None, &TaskDraft::titled("それは"))
        .unwrap()
        .id;
    let world = start_with(cx, store, bots);
    let (a, other) = (world.a.id.clone(), world.b.id.clone());
    let (main, view) = open(cx);
    let pane = open_chat_pane(cx, main, &view);

    set_bot(cx, &a);
    world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
    say(cx, main, &pane, "聞くとそれは書");
    wait(cx, "しその当時", |s| s.busy && s.pending.is_some());
    let bots = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    let shared = session(cx);
    cx.update(|cx| {
        let at = malakt_mahoz::ipc::win_ref(bots, cx);
        shared.update(cx, |s, _| s.chat_window = Some(at))
    });
    let (chat, _) = bots_window_panes(cx, bots);
    let panes = cx
        .update_window(bots, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    let right = cx
        .update_window(bots, |_, window, cx| {
            panes.update(cx, |p, cx| {
                let right = p.split_pane(Dir::Right, window, cx);
                p.pane_pick = None;
                p.put_bot_in_pane(right, &a, window, cx);
                right
            })
        })
        .unwrap();
    let left = cx.update(|cx| panes.read(cx).primary);
    world.hang_gh();
    world.routes.lock().unwrap().push_back("NEW".into());
    send(cx, "https://github.com/example/repo/issues/1 ばかりで");
    wait(cx, "じがあったばかり", |s| s.parallel.len() == 1);
    let running = read(cx, |s| s.parallel[0].session.clone());
    assert!(read(cx, |s| s.parallel[0].movable()));
    let continues = |cx: &mut TestAppContext, pane: u32| {
        let mut found = false;
        ui(cx, bots, |window, _| {
            found = window
                .within(("pane", pane as usize))
                .try_find(("ai-parallel-continue", 0usize))
                .is_some();
        });
        found
    };
    assert_eq!(tray_rows(cx, bots, Some(left)), (0, 1));
    assert!(continues(cx, left), "ー泣いていた事だけは記憶して");
    assert_eq!(tray_rows(cx, bots, Some(right)), (0, 1));
    assert!(!continues(cx, right), "てぷうわりと浮いた");

    set_bot(cx, &other);
    assert_eq!(tray_rows(cx, bots, Some(left)), (0, 0));
    assert_eq!(tray_rows(cx, bots, Some(right)), (0, 1));
    assert!(!continues(cx, right), "てぷうわりと浮いた");
    assert!(cx.update(|cx| running.read(cx).busy));
    cx.update(ai::kill_all);
    cx.run_until_parked();
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Spot {
    Right,
    Window,
    WindowPane,
    MainPane,
    Child,
}

struct Here {
    window: AnyWindowHandle,
    pane: Option<u32>,
    chat: Entity<AiPane>,
    app: Option<TestAppContext>,
}

impl Here {
    fn cx(&self, cx: &TestAppContext) -> TestAppContext {
        self.app.clone().unwrap_or_else(|| cx.clone())
    }
}

macro_rules! every_place {
    ($name:ident, $body:ident) => {
        mod $name {
            use super::*;
            #[gpui_kit::test]
            fn right(cx: &mut TestAppContext) {
                $body(cx, Spot::Right)
            }
            #[gpui_kit::test]
            fn bots_window(cx: &mut TestAppContext) {
                $body(cx, Spot::Window)
            }
            #[gpui_kit::test]
            fn bots_window_pane(cx: &mut TestAppContext) {
                $body(cx, Spot::WindowPane)
            }
            #[gpui_kit::test]
            fn task_screen_pane(cx: &mut TestAppContext) {
                $body(cx, Spot::MainPane)
            }
            #[gpui_kit::test]
            fn another_process_window(cx: &mut TestAppContext) {
                $body(cx, Spot::Child)
            }
        }
    };
}

macro_rules! every_place_for_each {
    ($name:ident, $body:ident, { $($case:ident => $arg:expr),+ $(,)? }) => {
        mod $name {
            use super::*;
            $(
                fn $case(cx: &mut TestAppContext, spot: Spot) {
                    $body(cx, spot, $arg)
                }
                every_place!($case, $case);
            )+
        }
    };
}

fn open_bots_window(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<AiPane>) {
    let bots = cx
        .update(|cx| malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap());
    let shared = session(cx);
    cx.update(|cx| {
        let at = malakt_mahoz::ipc::win_ref(bots, cx);
        shared.update(cx, |s, _| s.chat_window = Some(at))
    });
    let (chat, _) = bots_window_panes(cx, bots);
    (bots, chat)
}

fn bot_in_new_pane(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    panes: &Entity<MainView>,
    bot: &str,
) -> Here {
    use malakt_core::panes::Dir;
    let id = cx
        .update_window(window, |_, window, cx| {
            panes.update(cx, |p, cx| {
                let id = p.split_pane(Dir::Right, window, cx);
                p.pane_pick = None;
                p.put_bot_in_pane(id, bot, window, cx);
                id
            })
        })
        .unwrap();
    ui(cx, window, |_, _| {});
    let chat = cx.update(|cx| {
        panes.read(cx).children[&id]
            .read(cx)
            .bot_pane
            .clone()
            .expect("bot のペイン")
    });
    Here {
        window,
        pane: Some(id),
        chat,
        app: None,
    }
}

fn frame_at(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(33));
    cx.run_until_parked();
    cx.simulate_window_frame(window);
}

fn bring_forward(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
}

fn place(cx: &mut TestAppContext, world: &World, spot: Spot, bot: &str) -> Here {
    match spot {
        Spot::Right => {
            let (window, view) = open(cx);
            let chat = open_chat_pane(cx, window, &view);
            set_bot(cx, bot);
            Here {
                window,
                pane: None,
                chat,
                app: None,
            }
        }
        Spot::Window => {
            let (window, chat) = open_bots_window(cx);
            set_bot(cx, bot);
            ui(cx, window, |_, _| {});
            Here {
                window,
                pane: None,
                chat,
                app: None,
            }
        }
        Spot::WindowPane => {
            let (window, chat) = open_bots_window(cx);
            let panes = cx
                .update_window(window, |_, window, cx| {
                    chat.update(cx, |c, cx| c.window_panes(window, cx))
                })
                .unwrap();
            bot_in_new_pane(cx, window, &panes, bot)
        }
        Spot::MainPane => {
            let (window, view) = open(cx);
            bot_in_new_pane(cx, window, &view, bot)
        }
        Spot::Child => {
            set_bot(cx, bot);
            let mut child = start_child(cx, world);
            let window = child.update(|cx| {
                malakt_mahoz::child::open_here(&malakt_mahoz::child::Open::Bots, cx).unwrap();
                cx.windows()[0]
            });
            cx.run_until_parked();
            let (chat, _) = bots_window_panes(&mut child, window);
            Here {
                window,
                pane: None,
                chat,
                app: Some(child),
            }
        }
    }
}

fn start_child(cx: &mut TestAppContext, world: &World) -> TestAppContext {
    let (_, path) = world.db.as_ref().expect("ファイルのデータベースで始める");
    let child = cx.new_app();
    std::mem::forget(child.clone());
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    let me = cx.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    child.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    child.update(|cx| {
        malakt_mahoz::init_with(Store::open(path).unwrap(), world.config.clone(), cx);
        only_added_agents_start(cx);
        usage_does_not_start_programs(cx);
    });
    cx.run_until_parked();
    child
}

fn found_here(cx: &mut TestAppContext, here: &Here, id: impl Into<gpui_kit::ElementId>) -> bool {
    let cx = &mut here.cx(cx);
    let id = id.into();
    let mut found = false;
    look(cx, here.window, |window, _| {
        found = match here.pane {
            Some(pane) => window
                .within(("pane", pane as usize))
                .try_find(id.clone())
                .is_some(),
            None => window.try_find(id.clone()).is_some(),
        };
    });
    found
}

fn bounds_here(
    cx: &mut TestAppContext,
    here: &Here,
    id: impl Into<gpui_kit::ElementId>,
) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    let cx = &mut here.cx(cx);
    let id = id.into();
    let mut bounds = gpui_kit::Bounds::default();
    look(cx, here.window, |window, _| {
        bounds = match here.pane {
            Some(pane) => window
                .within(("pane", pane as usize))
                .find(id.clone())
                .bounds(),
            None => window.find(id.clone()).bounds(),
        };
    });
    bounds
}

fn click_here(cx: &mut TestAppContext, here: &Here, id: impl Into<gpui_kit::ElementId>) {
    let cx = &mut here.cx(cx);
    let id = id.into();
    act(cx, here.window, |window, cx| match here.pane {
        Some(pane) => window.within(("pane", pane as usize)).click(id.clone(), cx),
        None => window.click(id.clone(), cx),
    });
}

fn show_chats_here(cx: &mut TestAppContext, here: &Here) {
    let cx = &mut here.cx(cx);
    if !found_here(cx, here, "ai-chats-search") {
        click_here(cx, here, "ai-chats");
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    assert!(found_here(cx, here, "ai-chats-search"), "フワした感じがあ");
}

fn say_here(cx: &mut TestAppContext, here: &Here, text: &str) {
    let cx = &mut here.cx(cx);
    let chat = here.chat.clone();
    ui(cx, here.window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx));
        type_text(window, text, cx);
        chat.update(cx, |pane, cx| pane.submit(window, cx));
    });
}

fn shown_here(cx: &mut TestAppContext, here: &Here) -> (String, Option<String>) {
    let cx = &mut here.cx(cx);
    cx.update(|cx| {
        let chat = here.chat.read(cx);
        (chat.pane_chat(cx), chat.pane_bot(cx))
    })
}

fn wait_here(cx: &mut TestAppContext, here: &Here, what: &str) {
    let cx = &mut here.cx(cx);
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    for _ in 0..1500 {
        cx.run_until_parked();
        if cx.update(|cx| {
            let s = talk.read(cx);
            !s.busy && !s.items.is_empty()
        }) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("輩は猫である名前はまだ無: {what}");
}

fn two_saved_chats(cx: &mut TestAppContext, world: &World) -> (String, String) {
    let shared = session(cx);
    let mut ids = Vec::new();
    for (bot, text) in [(&world.a.id, "も思わなか"), (&world.b.id, "薄暗いじめじめ")] {
        set_bot(cx, bot);
        world.say_back("名前はまだ無い。");
        send(cx, text);
        wait(cx, "生れたかと", |s| !s.busy);
        ids.push(read(cx, |s| s.chat_id().to_owned()));
        cx.update(|cx| shared.update(cx, |s, cx| s.clear(cx)));
        cx.run_until_parked();
    }
    set_bot(cx, &world.first.id);
    (ids[0].clone(), ids[1].clone())
}

fn lists_every_chat_and_opens_it_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let (a_chat, b_chat) = two_saved_chats(cx, &world);
    let here = place(cx, &world, spot, &world.first.id.clone());
    show_chats_here(cx, &here);
    assert!(found_here(cx, &here, ("ai-chat-row", 0usize)), "{spot:?}");
    assert!(found_here(cx, &here, ("ai-chat-row", 1usize)), "{spot:?}");
    assert!(!found_here(cx, &here, ("ai-chat-row", 2usize)), "{spot:?}");
    click_here(cx, &here, ("ai-chat-row", 1usize));
    assert_eq!(
        shown_here(cx, &here),
        (a_chat.clone(), Some(world.a.id.clone())),
        "{spot:?}: は何という考、話であるし bot 感じがあった"
    );
    show_chats_here(cx, &here);
    click_here(cx, &here, ("ai-chat-row", 0usize));
    assert_eq!(
        shown_here(cx, &here),
        (b_chat, Some(world.b.id.clone())),
        "{spot:?}"
    );
}
every_place!(
    every_place_lists_every_chat_and_opens_it_here,
    lists_every_chat_and_opens_it_here
);

fn unread_chat_notices(cx: &mut TestAppContext) -> Vec<String> {
    cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .notices(10)
            .unwrap()
            .into_iter()
            .filter(|n| n.is_unread())
            .filter_map(|n| n.chat_id)
            .collect()
    })
}

fn opening_a_chat_here_reads_its_notices(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let (a_chat, b_chat) = two_saved_chats(cx, &world);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            for (chat, dedupe) in [(&a_chat, "m2vx8rjd"), (&b_chat, "h5pk7qse")] {
                db.store
                    .add_bot_check_in_notice("吾輩は", "猫である", chat, dedupe)
                    .unwrap();
            }
            cx.notify();
        })
    });
    cx.run_until_parked();
    let mut both = unread_chat_notices(cx);
    both.sort();
    let mut want = vec![a_chat.clone(), b_chat.clone()];
    want.sort();
    assert_eq!(both, want, "{spot:?}");

    let here = place(cx, &world, spot, &world.first.id.clone());
    assert_eq!(unread_chat_notices(cx).len(), 2, "{spot:?}");
    show_chats_here(cx, &here);
    click_here(cx, &here, ("ai-chat-row", 1usize));
    assert_eq!(shown_here(cx, &here).0, a_chat, "{spot:?}");
    let mut on = here.cx(cx);
    on.run_until_parked();
    cx.run_until_parked();
    assert_eq!(
        unread_chat_notices(&mut on),
        std::slice::from_ref(&b_chat),
        "{spot:?}"
    );
    assert_eq!(
        unread_chat_notices(cx),
        std::slice::from_ref(&b_chat),
        "{spot:?}"
    );

    if spot == Spot::Right {
        act(&mut here.cx(cx), here.window, toggle_bots_in);
        cx.run_until_parked();
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                db.store
                    .add_bot_check_in_notice("名前は", "まだ無い", &a_chat, "r3nd8fyq")
                    .unwrap();
                cx.notify();
            })
        });
        cx.run_until_parked();
        assert_eq!(unread_chat_notices(cx).len(), 2);
        act(&mut here.cx(cx), here.window, toggle_bots_in);
        cx.run_until_parked();
        assert_eq!(shown_here(cx, &here).0, a_chat);
        assert_eq!(unread_chat_notices(cx), [b_chat]);
    }
}

#[gpui_kit::test]
fn a_shell_window_reads_no_chat_notices(cx: &mut TestAppContext) {
    let world = start(cx);
    let (a_chat, _) = two_saved_chats(cx, &world);
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.open_chat(&a_chat, cx)));
    cx.run_until_parked();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .add_bot_check_in_notice("吾輩は", "猫である", &a_chat, "m2vx8rjd")
                .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    let shell = cx.update(|cx| {
        malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ShellWindow, cx).unwrap()
    });
    ui(cx, shell, |_, _| {});
    cx.update(|cx| shared.update(cx, |s, cx| s.set_widths(400., 400., cx)));
    cx.run_until_parked();
    assert_eq!(unread_chat_notices(cx), [a_chat]);
}
every_place!(
    every_place_reads_the_notices_of_an_opened_chat,
    opening_a_chat_here_reads_its_notices
);

fn shows_a_failure_in_one_short_line_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    say_here(cx, &here, "吾輩は猫である。");
    let items = {
        let cx = &mut here.cx(cx);
        let talk = cx.update(|cx| here.chat.read(cx).session().clone());
        for _ in 0..1500 {
            cx.run_until_parked();
            if cx.update(|cx| {
                let s = talk.read(cx);
                !s.busy && matches!(s.items.last(), Some(Item::Error(_)))
            }) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        cx.update(|cx| {
            talk.update(cx, |s, cx| {
                s.items.push(Item::Error(
                    format!("感じがあったばかりである。\n{}", "q7xk2mvp ".repeat(200)).into(),
                ));
                cx.notify();
            })
        });
        cx.run_until_parked();
        cx.update(|cx| talk.read(cx).items.clone())
    };
    let fresh = items.len() - 2;
    assert_eq!(
        items[fresh],
        Item::Error("感じがあったばかりである。".into()),
        "{spot:?}"
    );
    let one_line = bounds_here(cx, &here, ("ai-error-body", fresh)).size.height;
    let stored_long = bounds_here(cx, &here, ("ai-error-body", fresh + 1))
        .size
        .height;
    assert_eq!(stored_long, one_line, "{spot:?}");
}
every_place!(
    every_place_shows_a_failure_in_one_short_line_here,
    shows_a_failure_in_one_short_line_here
);

fn wraps_a_long_working_line_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let work = |summary: &str| {
        on.update(|cx| {
            talk.update(cx, |s, cx| {
                s.busy = true;
                s.items = vec![Item::Tool {
                    summary: summary.to_owned().into(),
                    state: ai::ToolState::Running,
                    tab: None,
                }];
                cx.notify();
            })
        });
        on.run_until_parked();
    };
    work("吾輩は猫である。");
    let short = bounds_here(cx, &here, "ai-working-text");
    on.update(|cx| {
        talk.update(cx, |s, cx| {
            s.job_title = Some("吾輩は猫である。名前はまだ無い。".repeat(12));
            cx.notify();
        })
    });
    on.run_until_parked();
    let row = bounds_here(cx, &here, "ai-working");
    let long = bounds_here(cx, &here, "ai-working-text");
    assert!(long.right() <= row.right(), "{spot:?}");
    assert!(long.size.height > short.size.height, "{spot:?}");
}
every_place!(
    every_place_wraps_a_long_working_line,
    wraps_a_long_working_line_here
);

fn texts_here(
    cx: &mut TestAppContext,
    here: &Here,
    id: impl Into<gpui_kit::ElementId>,
) -> Vec<String> {
    let cx = &mut here.cx(cx);
    let id = id.into();
    let pane = here.pane;
    let mut found = Vec::new();
    ui(cx, here.window, |window, _| {
        found = gpui_kit::base::test_support::texts(window)
            .into_iter()
            .filter(|t| {
                t.visible()
                    && t.path().contains(&id)
                    && pane.is_none_or(|pane| t.path().contains(&("pane", pane as usize).into()))
            })
            .map(|t| t.text().to_owned())
            .collect();
    });
    found
}

fn keeps_round_corners_here(
    cx: &mut TestAppContext,
    here: &Here,
    id: (&'static str, usize),
    spot: Spot,
) {
    use malakt_mahoz::theme::{self, Choice};
    let mut on = here.cx(cx);
    for choice in [Choice::Light, Choice::Dark] {
        ui(&mut on, here.window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        assert!(found_here(cx, here, id), "{spot:?} {choice:?} {id:?}");
        round_corners_show_what_is_around(
            &mut on,
            here.window,
            &format!("{spot:?} {choice:?} {id:?}"),
        );
    }
}

fn draws_delegated_replies_as_bubbles_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    world.say_back("名前はまだ無い");
    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "名前はまだ無い");
    let row = reply_row_here(cx, &here);
    let mut at = 0;
    let mut on = here.cx(cx);
    on.update(|cx| {
        let session = here.chat.read(cx).session().clone();
        session.update(cx, |s, cx| {
            at = s.items.len();
            s.items.push(Item::Thread(ai::ThreadResult {
                chat: "q7xk2mvp".into(),
                title: "どこで生れたか".into(),
                reply: "とんと見当がつかぬ".into(),
                error: None,
                ms: 4000,
                told: true,
            }));
            cx.notify();
        })
    });
    on.run_until_parked();
    ui(&mut on, here.window, |_, _| {});
    let said = bounds_here(cx, &here, ("ai-assistant", row));
    let thread = bounds_here(cx, &here, ("ai-thread-reply", at));
    assert_eq!(
        (thread.left(), thread.right()),
        (said.left(), said.right()),
        "{spot:?}"
    );
    keeps_round_corners_here(cx, &here, ("ai-thread-reply", at), spot);
}
every_place!(
    every_place_draws_delegated_replies_as_bubbles,
    draws_delegated_replies_as_bubbles_here
);

fn shows_why_an_automatic_run_failed_here(cx: &mut TestAppContext, spot: Spot) {
    const LINK: &str = "https://q7xk2mvp.slack.com/archives/C8K3VQ7XWD/p1738261904573826";
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .create_task(None, &TaskDraft::titled(LINK))
                .unwrap();
            cx.notify();
        })
    });
    wait(cx, "吾輩は猫である", |s| {
        !s.busy && s.runs.iter().any(|run| run.error.is_some())
    });
    for _ in 0..300 {
        if found_here(cx, &here, ("ai-failed-reason", 0usize)) {
            break;
        }
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }
    let row = texts_here(cx, &here, ("ai-failed-reason", 0usize));
    assert_eq!(row.len(), 2, "{spot:?}: {row:?}");
    assert!(row[0].starts_with("タスクの整理"), "{spot:?}: {row:?}");
    assert_eq!(row[1], "Slack CLI が見つかりません", "{spot:?}");
    assert!(
        !found_here(cx, &here, ("ai-failed-detail", 0usize)),
        "{spot:?}"
    );
    click_here(cx, &here, ("ai-failed", 0usize));
    let detail = texts_here(cx, &here, ("ai-failed-detail", 0usize)).join("\n");
    assert!(detail.contains(LINK), "{spot:?}: {detail}");
    assert!(
        detail.contains("Slack CLI が見つかりません"),
        "{spot:?}: {detail}"
    );
    keeps_round_corners_here(cx, &here, ("ai-failed-detail", 0usize), spot);
    click_here(cx, &here, ("ai-failed", 0usize));
    assert!(
        !found_here(cx, &here, ("ai-failed-detail", 0usize)),
        "{spot:?}"
    );
    click_here(cx, &here, "ai-menu");
    pick_menu_item_here(cx, &here, "AI の実行履歴");
    rest_here(cx, &here);
    assert_eq!(
        texts_here(cx, &here, ("ai-run-reason", 0usize))[1],
        "Slack CLI が見つかりません",
        "{spot:?}"
    );
    click_here(cx, &here, ("ai-run-row", 0usize));
    keeps_round_corners_here(cx, &here, ("ai-run-detail", 0usize), spot);
    click_here(cx, &here, ("ai-run-retry", 0usize));
    wait(cx, "名前はまだ無い", |s| {
        !s.busy && s.runs.len() == 2
    });
}
every_place!(
    every_place_shows_why_an_automatic_run_failed,
    shows_why_an_automatic_run_failed_here
);

fn sends_the_words_said_here_to_another_bot_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.reply(tool_reply(
        "a1",
        "ask_bot",
        json!({"bot_id": world.b.id, "message": "一番獰悪な種族"}),
    ));
    world.say_back("煮て食う。");
    world.say_back("話である。");
    say_here(cx, &here, "どこで生れたか");
    until_here(cx, &here, "とんと見当がつかぬ", |s| !s.busy);

    let to_other = world
        .sent
        .lock()
        .unwrap()
        .iter()
        .map(|sent| sent["messages"].to_string())
        .find(|m| m.contains("一番獰悪な種族") && m.contains(malakt_ai::agent::SENT_BY))
        .unwrap_or_else(|| panic!("{spot:?}"));
    assert!(
        to_other.contains(&malakt_ai::peers::users_words("どこで生れたか")),
        "{spot:?}: {to_other}"
    );
}
every_place!(
    every_place_sends_the_words_said_here_to_another_bot,
    sends_the_words_said_here_to_another_bot_here
);

fn confirms_for_the_bot_asked_from_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = malakt_core::TaskDraft::titled("k3vd9wqa");
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.reply(tool_reply(
        "a1",
        "ask_bot",
        json!({"bot_id": world.b.id, "message": "一番獰悪な種族"}),
    ));
    world.reply(tool_reply("b1", "delete_task", json!({"id": task})));
    say_here(cx, &here, "どこで生れたか");
    until_here(cx, &here, "名前はまだ無い", |s| {
        let asked = s.pending.as_ref().map(|pending| pending.text.to_string());
        asked.is_some_and(|text| text.starts_with(&format!("{}: ", world.b.name)))
    });
    world.say_back("煮て食う。");
    world.say_back("話である。");
    click_here(cx, &here, "ai-deny");
    until_here(cx, &here, "とんと見当がつかぬ", |s| {
        !s.busy && s.pending.is_none()
    });
    assert!(
        cx.update(|cx| db::shared(cx).read(cx).store.task(&task).is_ok()),
        "{spot:?}"
    );
}
every_place!(
    every_place_confirms_for_the_bot_asked_from_it,
    confirms_for_the_bot_asked_from_here
);

fn continues_a_saved_chat_of_another_bot_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let (_, chat) = two_saved_chats(cx, &world);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.reply(tool_reply(
        "a1",
        "ask_bot",
        json!({"bot_id": world.b.id, "chat_id": chat, "message": "一番獰悪な種族"}),
    ));
    world.say_back("煮て食う。");
    world.say_back("話である。");
    say_here(cx, &here, "どこで生れたか");
    until_here(cx, &here, "とんと見当がつかぬ", |s| {
        !s.busy && matches!(s.items.last(), Some(Item::Assistant(text)) if &**text == "話である。")
    });
    let told = world.sent.lock().unwrap().last().unwrap()["messages"].to_string();
    assert!(told.contains("煮て食う。"), "{spot:?}: {told}");
    let saved = stored_chat(cx, &chat);
    let rows = saved["items"].as_array().unwrap().iter();
    let texts: Vec<_> = rows.filter_map(|row| row["t"].as_str()).collect();
    assert_eq!(
        texts[..2],
        ["薄暗いじめじめ", "名前はまだ無い。"],
        "{spot:?}"
    );
    assert_eq!(texts.last(), Some(&"煮て食う。"), "{spot:?}");
}
every_place!(
    every_place_continues_a_saved_chat_of_another_bot,
    continues_a_saved_chat_of_another_bot_here
);

fn switches_its_bot_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let order: Vec<String> = bots(cx).into_iter().map(|b| b.id).collect();
    for bot in [&world.a.id, &world.b.id, &world.first.id] {
        show_chats_here(cx, &here);
        let ix = order.iter().position(|id| id == bot).unwrap();
        click_here(cx, &here, ("ai-side-bot", ix));
        assert_eq!(shown_here(cx, &here).1.as_ref(), Some(bot), "{spot:?}");
    }
}
every_place!(every_place_switches_its_bot_here, switches_its_bot_here);

fn pick_side_bot_here(cx: &mut TestAppContext, here: &Here, bot: &str) {
    let order: Vec<String> = bots(cx).into_iter().map(|b| b.id).collect();
    let ix = order.iter().position(|id| id == bot).unwrap();
    show_chats_here(cx, here);
    click_here(cx, here, ("ai-side-bot", ix));
    cx.run_until_parked();
    here.cx(cx).run_until_parked();
    ui(&mut here.cx(cx), here.window, |_, _| {});
}

fn attached_here(cx: &mut TestAppContext, here: &Here) -> Vec<String> {
    here.cx(cx).update(|cx| {
        let session = here.chat.read(cx).session().read(cx);
        session.attached.iter().map(|(id, _)| id.clone()).collect()
    })
}

fn keeps_what_is_being_written_with_its_bot_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let chat = here.chat.clone();
    ui(&mut here.cx(cx), here.window, |window, cx| {
        chat.update(cx, |pane, cx| {
            pane.focus_input(window, cx);
            pane.attach_task("q7xk2mvp", "吾輩は猫である".into(), cx);
        });
        type_text(window, "見当がつかぬ", cx);
    });
    cx.run_until_parked();
    here.cx(cx).run_until_parked();
    assert_eq!(attached_here(cx, &here), ["q7xk2mvp"], "{spot:?}");

    pick_side_bot_here(cx, &here, &world.b.id);
    assert_eq!(typed_here(cx, &here), "", "{spot:?}");
    assert!(attached_here(cx, &here).is_empty(), "{spot:?}");

    pick_side_bot_here(cx, &here, &world.a.id);
    assert_eq!(typed_here(cx, &here), "見当がつかぬ", "{spot:?}");
    assert_eq!(attached_here(cx, &here), ["q7xk2mvp"], "{spot:?}");
}
every_place!(
    every_place_keeps_what_is_being_written_with_its_bot,
    keeps_what_is_being_written_with_its_bot_here
);

fn asks_the_bot_being_talked_to_and_keeps_the_draft_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.b.id.clone());
    let chat = here.chat.clone();
    ui(&mut here.cx(cx), here.window, |_, cx| {
        chat.update(cx, |pane, cx| {
            pane.attach_task("q7xk2mvp", "吾輩は猫である".into(), cx);
        });
    });
    cx.run_until_parked();
    here.cx(cx).run_until_parked();

    here.cx(cx)
        .update(|cx| malakt_mahoz::bot_focus::say_to_chat("w9tz4bnc".into(), cx));

    until_here(cx, &here, "w9tz4bnc", |s| {
        s.shown_items()
            .iter()
            .any(|item| matches!(item, Item::User(text) if text.as_ref() == "w9tz4bnc"))
    });
    assert_eq!(attached_here(cx, &here), ["q7xk2mvp"], "{spot:?}");
}
every_place!(
    every_place_asks_the_bot_being_talked_to_and_keeps_the_draft,
    asks_the_bot_being_talked_to_and_keeps_the_draft_here
);

fn attach_file_here(cx: &mut TestAppContext, here: &Here, path: std::path::PathBuf) {
    here.cx(cx).update(|cx| {
        let session = here.chat.read(cx).session().clone();
        session.update(cx, |s, cx| s.attach_paths(vec![path], cx));
    });
}

fn files_here(cx: &mut TestAppContext, here: &Here, count: usize) -> Vec<(String, String)> {
    until_here(cx, here, "見当がつかぬ", |s| {
        s.files.len() == count && !s.files_loading()
    });
    here.cx(cx).update(|cx| {
        let files = &here.chat.read(cx).session().read(cx).files;
        let named = files.iter().map(|file| {
            let part = file.part.as_ref().unwrap();
            let text = std::fs::read_to_string(&part.path).unwrap();
            (file.name.to_string(), text)
        });
        named.collect()
    })
}

fn adds_a_file_beside_the_one_kept_with_its_bot_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let dir = tempfile::tempdir().unwrap();
    let [first, second] = [
        ("k3vd.txt", "吾輩は猫である。"),
        ("w8pz.txt", "名前はまだ無い。"),
    ];
    let write = |(name, text): (&str, &str)| {
        let path = dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    attach_file_here(cx, &here, write(first));
    files_here(cx, &here, 1);
    pick_side_bot_here(cx, &here, &world.b.id);
    pick_side_bot_here(cx, &here, &world.a.id);
    attach_file_here(cx, &here, write(second));
    let kept = [first, second].map(|(name, text)| (name.to_owned(), text.to_owned()));
    assert_eq!(files_here(cx, &here, 2), kept, "{spot:?}");
}
every_place!(
    every_place_adds_a_file_beside_the_one_kept_with_its_bot,
    adds_a_file_beside_the_one_kept_with_its_bot_here
);

#[gpui_kit::test]
fn a_file_still_loading_when_the_bot_is_switched_arrives_after_coming_back(
    cx: &mut TestAppContext,
) {
    let world = start(cx);
    let here = place(cx, &world, Spot::MainPane, &world.a.id.clone());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("k3vd.txt");
    std::fs::write(&path, "吾輩は猫である。").unwrap();
    cx.update(|cx| {
        here.chat.update(cx, |pane, cx| {
            let session = pane.session().clone();
            session.update(cx, |s, cx| s.attach_paths(vec![path], cx));
            pane.show_bot(&world.b.id, cx);
            pane.show_bot(&world.a.id, cx);
            assert!(pane.session().read(cx).files_loading());
        })
    });
    let kept = [("k3vd.txt".to_owned(), "吾輩は猫である。".to_owned())];
    assert_eq!(files_here(cx, &here, 1), kept);
}

fn asks_for_another_bot_when_its_bot_is_deleted_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.say_back("名前はまだ無い。");
    say_here(cx, &here, "も思わなか");
    until_here(cx, &here, "名前はまだ無い。", |s| {
        !s.busy && s.items.len() == 2
    });
    let chat = shown_here(cx, &here).0;
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store.delete_ai_bot(&world.a.id).unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    here.cx(cx).run_until_parked();
    let sent = world.sent_count();
    say_here(cx, &here, "薄暗いじめじめ");
    cx.run_until_parked();
    here.cx(cx).run_until_parked();
    assert_eq!(world.sent_count(), sent, "{spot:?}");
    assert_eq!(shown_here(cx, &here), (chat.clone(), None), "{spot:?}");
    assert!(
        found_here(cx, &here, "ai-settings-error"),
        "{spot:?}: 削除されたことが出ない"
    );

    pick_side_bot_here(cx, &here, &world.b.id);
    assert_eq!(
        shown_here(cx, &here),
        (chat.clone(), Some(world.b.id.clone())),
        "{spot:?}"
    );
    world.say_back("煮て食う。");
    let chosen = here.chat.clone();
    ui(&mut here.cx(cx), here.window, |window, cx| {
        chosen.update(cx, |pane, cx| pane.submit(window, cx));
    });
    until_here(cx, &here, "煮て食う。", |s| {
        !s.busy && s.items.len() == 4
    });
    let system = world.system(sent);
    assert!(system.contains(&world.b.instructions), "{spot:?}: {system}");
    assert_eq!(stored_chat(cx, &chat)["bot"], world.b.id, "{spot:?}");
}
every_place!(
    every_place_asks_for_another_bot_when_its_bot_is_deleted,
    asks_for_another_bot_when_its_bot_is_deleted_here
);

fn drop_text_here(
    cx: &mut TestAppContext,
    here: &Here,
    id: impl Into<gpui_kit::ElementId>,
    text: &str,
) {
    use gpui_kit::{ExternalText, FileDropEvent, PlatformInput};
    let cx = &mut here.cx(cx);
    let id = id.into();
    ui(cx, here.window, |window, cx| {
        let position = match here.pane {
            Some(pane) => window.within(("pane", pane as usize)).find(id),
            None => window.find(id),
        }
        .bounds()
        .center();
        window.dispatch_event(
            PlatformInput::FileDrop(FileDropEvent::TextEntered {
                position,
                text: ExternalText(text.to_owned()),
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::FileDrop(FileDropEvent::Submit { position }),
            cx,
        );
    });
}

fn typed_here(cx: &mut TestAppContext, here: &Here) -> String {
    use gpui_kit::component::WindowExt as _;
    let cx = &mut here.cx(cx);
    let mut typed = String::new();
    ui(cx, here.window, |window, cx| {
        typed = window
            .focused_input(cx)
            .map(|input| input.value(cx).to_string())
            .unwrap_or_default();
    });
    typed
}

fn takes_dropped_text_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    drop_text_here(cx, &here, "ai-new-chat", "吾輩は猫である。");
    assert_eq!(typed_here(cx, &here), "吾輩は猫である。", "{spot:?}");
    drop_text_here(cx, &here, "ai-input", "名前はまだ無い。");
    assert_eq!(
        typed_here(cx, &here),
        "吾輩は猫である。名前はまだ無い。",
        "{spot:?}"
    );
}
every_place!(every_place_takes_dropped_text_here, takes_dropped_text_here);

fn starts_a_new_chat_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.say_back("はい");
    say_here(cx, &here, "も思わなか");
    wait_here(cx, &here, "生れたかと");
    let (old, bot) = shown_here(cx, &here);
    assert_eq!(bot.as_ref(), Some(&world.a.id), "{spot:?}");
    click_here(cx, &here, "ai-new-chat");
    let (now, bot) = shown_here(cx, &here);
    assert_ne!(now, old, "{spot:?}: 所でニャーニャー");
    assert_eq!(bot.as_ref(), Some(&world.a.id), "{spot:?}: 同じ bot 種族で");
    assert!(
        here.cx(cx)
            .update(|cx| here.chat.read(cx).session().read(cx).items.is_empty()),
        "{spot:?}: 煮て食う"
    );
    assert!(
        read(cx, |s| s.chats.iter().any(|c| c.id == old)),
        "{spot:?}: から別段恐ろしいとも"
    );
}
every_place!(every_place_starts_a_new_chat_here, starts_a_new_chat_here);

fn set_model(cx: &mut TestAppContext, model: &str) {
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_model(model, cx)));
    cx.run_until_parked();
}

fn model_here(cx: &mut TestAppContext, here: &Here) -> String {
    let there = &mut here.cx(cx);
    pump(cx, there);
    there.update(|cx| here.chat.read(cx).session().read(cx).model().to_owned())
}

fn sent_model(world: &World) -> String {
    world.sent.lock().unwrap().last().unwrap()["model"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn answer_here(cx: &mut TestAppContext, world: &World, here: &Here, text: &str) {
    let before = world.sent_count();
    world.say_back("はい");
    say_here(cx, here, text);
    let talk = here
        .cx(cx)
        .update(|cx| here.chat.read(cx).session().clone());
    for _ in 0..1500 {
        let there = &mut here.cx(cx);
        pump(cx, there);
        if world.sent_count() > before && !there.update(|cx| talk.read(cx).busy) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("輩は猫である名前はまだ無: {text}");
}

fn opens_a_saved_chat_with_its_own_model_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    set_bot(cx, &world.a.id);
    set_model(cx, "w2nq8vkd");
    world.say_back("はい");
    send(cx, "も思わなか");
    wait(cx, "生れたかと", |s| !s.busy && s.items.len() >= 2);
    let chat = read(cx, |s| s.chat_id().to_owned());
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.clear(cx)));
    cx.run_until_parked();
    set_model(cx, "h5rt3zpe");
    assert_eq!(read(cx, |s| s.bot_choice(&world.a.id).model), "h5rt3zpe");

    let here = place(cx, &world, spot, &world.a.id.clone());
    show_chats_here(cx, &here);
    click_here(cx, &here, ("ai-chat-row", 0usize));
    assert_eq!(shown_here(cx, &here).0, chat, "{spot:?}");
    assert_eq!(model_here(cx, &here), "w2nq8vkd", "{spot:?}");
    answer_here(cx, &world, &here, "名前はまだ無い");
    assert_eq!(sent_model(&world), "w2nq8vkd", "{spot:?}");

    click_here(cx, &here, "ai-new-chat");
    assert_eq!(model_here(cx, &here), "h5rt3zpe", "{spot:?}");
}
every_place!(
    every_place_opens_a_saved_chat_with_its_own_model_here,
    opens_a_saved_chat_with_its_own_model_here
);

fn stored_chat(cx: &mut TestAppContext, chat: &str) -> Value {
    cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        malakt_core::chats::load(store, chat).unwrap().unwrap()
    })
}

fn saves_the_model_of_a_finished_chat_and_leaves_the_others_here(
    cx: &mut TestAppContext,
    spot: Spot,
) {
    let world = start(cx);
    let (_, other) = two_saved_chats(cx, &world);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_model("w2nq8vkd", cx)));
    assert_eq!(model_here(cx, &here), "w2nq8vkd", "{spot:?}");
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            malakt_core::chats::rewrite(&mut db.store, &other, 0, "どこで生れたか").unwrap()
        })
    });
    let elsewhere = stored_chat(cx, &other);

    answer_here(cx, &world, &here, "名前はまだ無い");
    cx.run_until_parked();
    let (chat, _) = shown_here(cx, &here);
    let saved = stored_chat(cx, &chat);
    assert_eq!(saved["ai"]["model"], "w2nq8vkd", "{spot:?}");
    assert_eq!(stored_chat(cx, &other), elsewhere, "{spot:?}");

    show_chats_here(cx, &here);
    click_here(cx, &here, ("ai-chat-row", 1usize));
    assert_eq!(shown_here(cx, &here).0, other, "{spot:?}");
    click_here(cx, &here, "ai-new-chat");
    assert_eq!(stored_chat(cx, &other), elsewhere, "{spot:?}");
    assert_eq!(stored_chat(cx, &chat), saved, "{spot:?}");
}
every_place!(
    every_place_saves_the_model_of_a_finished_chat_and_leaves_the_others,
    saves_the_model_of_a_finished_chat_and_leaves_the_others_here
);

#[gpui_kit::test]
fn a_chat_moved_to_another_window_keeps_its_model(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    let here = bot_in_new_pane(cx, window, &view, &world.a.id);
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    cx.update(|cx| talk.update(cx, |s, cx| s.set_model("w2nq8vkd", cx)));
    answer_here(cx, &world, &here, "も思わなか");
    let chat = shown_here(cx, &here).0;
    assert_eq!(read(cx, |s| s.bot_choice(&world.a.id).model), "w2nq8vkd");

    set_bot(cx, &world.a.id);
    set_model(cx, "h5rt3zpe");
    assert_eq!(read(cx, |s| s.bot_choice(&world.a.id).model), "h5rt3zpe");
    assert_eq!(model_here(cx, &here), "w2nq8vkd");

    let pane = here.pane.unwrap();
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.layout.set_focus(pane);
            v.pop_out_pane(window, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    let (moved, opened) = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(|w| {
                let root = w.downcast::<gpui_kit::base::Root>()?;
                let main: Entity<MainView> = root.read(cx).ok()?.view().clone().downcast().ok()?;
                Some((w, main))
            })
            .next_back()
            .unwrap()
    });
    assert_ne!(moved, window);
    ui(cx, moved, |_, _| {});
    let there = Here {
        window: moved,
        pane: None,
        chat: cx.update(|cx| opened.read(cx).bot_pane.clone().expect("bot のペイン")),
        app: None,
    };
    assert_eq!(shown_here(cx, &there).0, chat);
    assert_eq!(model_here(cx, &there), "w2nq8vkd");
    answer_here(cx, &world, &there, "名前はまだ無い");
    assert_eq!(sent_model(&world), "w2nq8vkd");
}

#[gpui_kit::test]
fn the_open_chat_keeps_its_model_after_a_restart(cx: &mut TestAppContext) {
    let world = start(cx);
    set_bot(cx, &world.a.id);
    set_model(cx, "w2nq8vkd");
    world.say_back("はい");
    send(cx, "も思わなか");
    wait(cx, "生れたかと", |s| !s.busy && s.items.len() >= 2);
    let chat = read(cx, |s| s.chat_id().to_owned());

    let (window, view) = open(cx);
    let here = bot_in_new_pane(cx, window, &view, &world.a.id);
    assert_ne!(shown_here(cx, &here).0, chat);
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    cx.update(|cx| talk.update(cx, |s, cx| s.set_model("h5rt3zpe", cx)));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.bot_choice(&world.a.id).model), "h5rt3zpe");
    assert_eq!(read(cx, |s| s.model().to_owned()), "w2nq8vkd");

    cx.update(ai::flush);
    let config = world.config.clone();
    cx.update(|cx| ai::init(config, cx));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), chat);
    assert_eq!(read(cx, |s| s.model().to_owned()), "w2nq8vkd");
    world.say_back("はい");
    send(cx, "名前はまだ無い");
    wait(cx, "生れたかと", |s| !s.busy && s.items.len() >= 4);
    assert_eq!(sent_model(&world), "w2nq8vkd");
}

fn forgets_an_idle_chat_while_locked_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.say_back("はい");
    say_here(cx, &here, "も思わなか");
    wait_here(cx, &here, "生れたかと");
    let items = |cx: &mut TestAppContext| {
        let there = &mut here.cx(cx);
        pump(cx, there);
        there.update(|cx| here.chat.read(cx).session().read(cx).items.clone())
    };
    let held = items(cx);
    let (chat, _) = shown_here(cx, &here);
    assert!(!held.is_empty());

    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            malakt_core::lock::enable(&mut db.store).unwrap()
        })
    });
    cx.update(db::lock_now);
    cx.run_until_parked();
    assert!(items(cx).is_empty(), "{spot:?}");
    assert_eq!(shown_here(cx, &here).0, chat, "{spot:?}");
    assert!(
        read(cx, |s| s.chats.iter().any(|c| c.id == chat)),
        "{spot:?}"
    );

    cx.update(db::unlock);
    cx.run_until_parked();
    assert_eq!(items(cx), held, "{spot:?}");
    assert_eq!(shown_here(cx, &here).0, chat, "{spot:?}");
}
every_place!(
    every_place_forgets_an_idle_chat_while_locked_here,
    forgets_an_idle_chat_while_locked_here
);

fn deletes_a_chat_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let (a_chat, b_chat) = two_saved_chats(cx, &world);
    let here = place(cx, &world, spot, &world.first.id.clone());
    show_chats_here(cx, &here);
    click_here(cx, &here, ("ai-chat-delete", 1usize));
    let left: Vec<String> = read(cx, |s| s.chats.iter().map(|c| c.id.clone()).collect());
    assert!(!left.contains(&a_chat), "{spot:?}: うだこの書生という");
    assert!(left.contains(&b_chat), "{spot:?}: しその当時は何と");
}
every_place!(every_place_deletes_a_chat_here, deletes_a_chat_here);

fn keys_here(cx: &mut TestAppContext, here: &Here, text: Option<&str>, key: Option<&str>) {
    let cx = &mut here.cx(cx);
    ui(cx, here.window, |window, cx| {
        if let Some(text) = text {
            type_text(window, text, cx);
        }
        if let Some(key) = key {
            window.press(key, cx);
        }
    });
    cx.run_until_parked();
}

fn searches_reactions_by_name_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.say_back("名前はまだ無い");
    say_here(cx, &here, "吾輩は猫");
    wait_here(cx, &here, "名前はまだ");
    click_here(cx, &here, ("ai-react-add", 1usize));
    assert!(found_here(cx, &here, "ai-react-pick-👍"), "{spot:?}");
    keys_here(cx, &here, Some("q7xk2mvp"), None);
    assert!(found_here(cx, &here, "ai-react-search"), "{spot:?}");
    assert!(!found_here(cx, &here, "ai-react-pick-👍"), "{spot:?}");
    assert!(!found_here(cx, &here, "ai-react-pick-🐱"), "{spot:?}");
    keys_here(cx, &here, None, Some("escape"));
    assert!(!found_here(cx, &here, "ai-react-search"), "{spot:?}");

    click_here(cx, &here, ("ai-react-add", 1usize));
    assert!(found_here(cx, &here, "ai-react-pick-👍"), "{spot:?}");
    keys_here(cx, &here, Some("猫"), None);
    assert!(found_here(cx, &here, "ai-react-pick-🐱"), "{spot:?}");
    assert!(found_here(cx, &here, "ai-react-pick-😺"), "{spot:?}");
    assert!(!found_here(cx, &here, "ai-react-pick-👍"), "{spot:?}");
    keys_here(cx, &here, None, Some("enter"));
    assert!(!found_here(cx, &here, "ai-react-search"), "{spot:?}");
    let reactions = here.cx(cx).update(|cx| {
        here.chat
            .read(cx)
            .session()
            .read(cx)
            .reactions
            .get(&1)
            .cloned()
            .unwrap_or_default()
    });
    assert_eq!(
        reactions
            .iter()
            .map(|r| r.emoji.to_string())
            .collect::<Vec<_>>(),
        ["😺"],
        "{spot:?}"
    );
}
every_place!(
    every_place_searches_reactions_by_name_here,
    searches_reactions_by_name_here
);

fn tells_a_reaction_once_after_the_chat_is_opened_again_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    answer_here(cx, &world, &here, "吾輩は猫");
    click_here(cx, &here, ("ai-react-add", 1usize));
    click_here(cx, &here, "ai-react-pick-👍");
    let (chat, _) = shown_here(cx, &here);
    click_here(cx, &here, "ai-new-chat");
    show_chats_here(cx, &here);
    click_here(cx, &here, ("ai-chat-row", 0usize));
    assert_eq!(shown_here(cx, &here).0, chat, "{spot:?}");
    assert_eq!(world.sent_count(), 1, "{spot:?}");
    for said in ["名前はまだ無い", "どこで生れたか"] {
        answer_here(cx, &world, &here, said);
        let sent = world.sent.lock().unwrap().last().unwrap()["messages"].to_string();
        let told = sent.matches("👍 のリアクションを付けました").count();
        assert_eq!(told, 1, "{spot:?} {said}");
    }
}
every_place!(
    every_place_tells_a_reaction_once_after_the_chat_is_opened_again_here,
    tells_a_reaction_once_after_the_chat_is_opened_again_here
);

fn labeled_here(cx: &mut TestAppContext, here: &Here, label: &str, scoped: bool) -> bool {
    let cx = &mut here.cx(cx);
    let mut found = false;
    ui(cx, here.window, |window, _| {
        found = match here.pane.filter(|_| scoped) {
            Some(pane) => window
                .within(("pane", pane as usize))
                .try_find_by_label(label)
                .is_some(),
            None => window.try_find_by_label(label).is_some(),
        };
    });
    found
}

fn wait_label_here(cx: &mut TestAppContext, here: &Here, label: &str, scoped: bool, spot: Spot) {
    for _ in 0..1500 {
        cx.run_until_parked();
        here.cx(cx).run_until_parked();
        if labeled_here(cx, here, label, scoped) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut labels = Vec::new();
    ui(&mut here.cx(cx), here.window, |window, _| {
        labels = window
            .elements()
            .iter()
            .filter_map(|e| e.label().map(str::to_owned))
            .collect();
    });
    panic!("{spot:?}: {label} {labels:?}");
}

fn shows_api_cost_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    wait_label_here(cx, &here, "API 料金 $0.00", true, spot);
    let mut reply = text_reply("はい");
    reply["usage"] = json!({"input_tokens": 1_000_000, "output_tokens": 100_000});
    world.reply(reply);
    say_here(cx, &here, "吾輩は猫");
    wait_here(cx, &here, "生れたかと");
    click_here(cx, &here, "ai-usage");
    let month = chrono::Local::now().format("%-m").to_string();
    let model = malakt_ai::provider::display_name("claude-opus-5-6");
    for label in [
        "今日 約 $6.00".to_owned(),
        format!("{month} 月 約 $6.00"),
        format!("{model} 約 $6.00"),
    ] {
        wait_label_here(cx, &here, &label, false, spot);
    }
    wait_label_here(cx, &here, "API 料金 $6.00", true, spot);
}
every_place!(every_place_shows_api_cost_here, shows_api_cost_here);

fn updates_api_cost_after_a_reply_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    wait_label_here(cx, &here, "API 料金 $0.00", true, spot);
    let mut reply = text_reply("はい");
    reply["usage"] = json!({"input_tokens": 1_000_000, "output_tokens": 100_000});
    world.reply(reply);
    say_here(cx, &here, "吾輩は猫");
    wait_here(cx, &here, "生れたかと");
    wait_label_here(cx, &here, "API 料金 $6.00", true, spot);
    hover_usage_here(cx, &here, None);
    let month = chrono::Local::now().format("%-m").to_string();
    assert_eq!(
        usage_tip_here(cx, &here)[..3],
        [
            "セッション 約 $6.00".to_owned(),
            "今日 約 $6.00".to_owned(),
            format!("{month} 月 約 $6.00")
        ],
        "{spot:?}"
    );
}
every_place!(
    every_place_updates_api_cost_after_a_reply_here,
    updates_api_cost_after_a_reply_here
);

fn silent_reply() -> Value {
    json!({"stop_reason": "end_turn", "content": []})
}

fn last_item_here(cx: &mut TestAppContext, here: &Here) -> Option<Item> {
    let cx = &mut here.cx(cx);
    cx.update(|cx| here.chat.read(cx).session().read(cx).items.last().cloned())
}

fn asks_again_for_a_silent_reply_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.reply(silent_reply());
    world.say_back("名前はまだ無い。");
    say_here(cx, &here, "吾輩は猫");
    wait_here(cx, &here, "生れたかと");
    assert_eq!(world.sent_count(), 2, "{spot:?}");
    assert_eq!(
        last_item_here(cx, &here),
        Some(Item::Assistant("名前はまだ無い。".into())),
        "{spot:?}"
    );
}
every_place!(
    every_place_asks_again_for_a_silent_reply_here,
    asks_again_for_a_silent_reply_here
);

fn tells_why_when_a_bot_stays_silent_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.reply(silent_reply());
    world.reply(silent_reply());
    say_here(cx, &here, "吾輩は猫");
    wait_here(cx, &here, "生れたかと");
    assert_eq!(world.sent_count(), 2, "{spot:?}");
    assert_eq!(
        last_item_here(cx, &here),
        Some(Item::Error(
            "bot が返事を書かずに終わりました。続きを頼んでも返事がありませんでした".into()
        )),
        "{spot:?}"
    );
}
every_place!(
    every_place_tells_why_when_a_bot_stays_silent_here,
    tells_why_when_a_bot_stays_silent_here
);

fn shows_context_size_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    wait_label_here(cx, &here, "API 料金 $0.00", true, spot);
    let mut reply = text_reply("はい");
    reply["usage"] =
        json!({"input_tokens": 1_000, "cache_read_input_tokens": 4_000, "output_tokens": 412});
    world.reply(reply);
    say_here(cx, &here, "吾輩は猫");
    wait_here(cx, &here, "生れたかと");
    hover_usage_here(cx, &here, None);
    assert_eq!(
        usage_tip_here(cx, &here).last().map(String::as_str),
        Some("コンテキスト 5.4K / 1M 1%"),
        "{spot:?}"
    );
    click_here(cx, &here, "ai-usage");
    wait_label_here(cx, &here, "コンテキスト 5.4K / 1M 1%", false, spot);
    let parts = [
        "システムプロンプト",
        "スキル",
        "ツール定義",
        "アプリの補足",
        "会話",
    ];
    assert_eq!(
        context_parts_here(cx, &here),
        (parts.len(), parts.map(String::from).to_vec()),
        "{spot:?}"
    );

    world.config.keys.delete(Provider::Claude).unwrap();
    refresh_key_here(cx, &here, ai::KeyState::Missing);
    wait_label_here(cx, &here, "コンテキスト 5.4K / 1M 1%", true, spot);
    click_here(cx, &here, "ai-context");
    for _ in 0..500 {
        cx.run_until_parked();
        here.cx(cx).run_until_parked();
        if !context_parts_here(cx, &here).1.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        context_parts_here(cx, &here),
        (parts.len(), parts.map(String::from).to_vec()),
        "{spot:?}"
    );
}

fn context_parts_here(cx: &mut TestAppContext, here: &Here) -> (usize, Vec<String>) {
    let (mut parts, mut fills) = (Vec::new(), 0);
    ui(&mut here.cx(cx), here.window, |window, _| {
        for e in window.elements().iter().filter(|e| e.visible()) {
            let id = e.path().last().map(|id| id.to_string()).unwrap_or_default();
            if id.contains("ai-context-part") {
                parts.extend(
                    e.label()
                        .and_then(|l| l.rsplit_once(' '))
                        .map(|(name, _)| name.to_owned()),
                );
            }
            if id.contains("ai-context-fill") {
                fills += 1;
            }
        }
    });
    (fills, parts)
}
every_place!(every_place_shows_context_size_here, shows_context_size_here);

fn reads_and_calls_a_listed_tool_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.reply(tool_reply("d1", "delegate", json!({})));
    world.reply(tool_reply(
        "t1",
        "read_tools",
        json!({"names": ["update_ai_bot"]}),
    ));
    world.reply(tool_reply(
        "t2",
        "use_tool",
        json!({"name": "update_ai_bot", "args": {"id": world.b.id, "name": "て煮て食う"}}),
    ));
    world.say_back("done");
    world.say_back("うだこの書。");
    say_here(cx, &here, "開発の bot えて煮て食うという");
    wait_here(cx, &here, "生れたかと");
    assert_eq!(bot(cx, &world.b.id).name, "て煮て食う", "{spot:?}");
    let sent = world.sent.lock().unwrap().clone();
    assert!(
        !sent[0]["tools"]
            .to_string()
            .contains("\"name\":\"update_ai_bot\""),
        "{spot:?}"
    );
    let offered = sent[1]["tools"].to_string();
    assert!(!offered.contains("\"name\":\"update_ai_bot\""), "{spot:?}");
    assert!(offered.contains("\\nupdate_ai_bot: "), "{spot:?}");
    let read = sent[2]["messages"].as_array().unwrap().last().unwrap()["content"][0]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(read.contains("\"input_schema\""), "{spot:?} {read}");
}
every_place!(
    every_place_reads_and_calls_a_listed_tool_here,
    reads_and_calls_a_listed_tool_here
);

fn compacts_the_chat_on_request_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    for said in ["吾輩は猫", "名前はまだ無い", "どこで生れたか"] {
        world.say_back("うだこの書。");
        say_here(cx, &here, said);
        wait_here(cx, &here, said);
    }
    world.reply(tool_reply(
        "t1",
        "use_tool",
        json!({"name": "compact_context", "args": {}}),
    ));
    world.say_back("詰めました。");
    say_here(cx, &here, "とんと見当がつかぬ");
    wait_here(cx, &here, "とんと見当がつかぬ");
    world.say_back("はい。");
    say_here(cx, &here, "何でも薄暗い");
    wait_here(cx, &here, "何でも薄暗い");
    let sent = world.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 6, "{spot:?}");
    let first = |n: usize| {
        sent[n]["messages"][0]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert!(first(3).starts_with("吾輩は猫"), "{spot:?}");
    for n in [4, 5] {
        let head = first(n);
        assert!(
            head.starts_with("（アプリから: 会話が長いので"),
            "{spot:?} {head}"
        );
        assert!(head.contains("とんと見当がつかぬ"), "{spot:?} {head}");
        assert!(
            !sent[n]["messages"].to_string().contains("うだこの書"),
            "{spot:?}"
        );
    }
    assert_eq!(first(5), first(4), "{spot:?}");
    assert!(
        sent[5]["messages"].to_string().contains("何でも薄暗い"),
        "{spot:?}"
    );
}
every_place!(
    every_place_compacts_the_chat_on_request_here,
    compacts_the_chat_on_request_here
);

fn shows_plan_usage_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    world
        .config
        .keys
        .set(Provider::OpenCodeGo, "cur-1")
        .unwrap();
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(Provider::OpenCodeGo, cx)));
    wait_label_here(cx, &here, "使用量 残り 15%", true, spot);
    click_here(cx, &here, "ai-usage");
    for label in ["5 時間 残り 38%", "週間 残り 60%", "月間 残り 15%"] {
        wait_label_here(cx, &here, label, false, spot);
    }
}
every_place!(every_place_shows_plan_usage_here, shows_plan_usage_here);

fn sign_in_to_openai(world: &World) {
    world
        .config
        .keys
        .set(Provider::OpenAi, "sk-proj-q7xk2mvp")
        .unwrap();
    let mut account = malakt_ai::chatgpt::Account::for_this_pc();
    account.client_id = Some("oaiapp_w3pq8zkd".into());
    account.email = Some("qm9z4s7s@ij8nrifm.example".into());
    account.refresh_token = Some("rt_v6tn2kcl".into());
    account.save(&*world.config.keys).unwrap();
}

fn shows_the_chatgpt_account_of_its_own_bot_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    sign_in_to_openai(&world);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let shared = on.update(|cx| ai::shared(cx));
    let apart = talk != shared;
    if apart {
        on.update(|cx| shared.update(cx, |s, cx| s.set_provider(Provider::OpenAi, cx)));
    }
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(Provider::ChatGpt, cx)));
    let chat = here.chat.clone();
    on.update(|cx| {
        chat.update(cx, |pane, cx| {
            pane.settings_open = true;
            cx.notify();
        })
    });
    for _ in 0..1500 {
        cx.run_until_parked();
        here.cx(cx).run_until_parked();
        if found_here(cx, &here, "ai-chatgpt-sign-out")
            || found_here(cx, &here, "ai-chatgpt-sign-in")
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(found_here(cx, &here, "ai-chatgpt-sign-out"), "{spot:?}");
    assert!(!found_here(cx, &here, "ai-chatgpt-sign-in"), "{spot:?}");
    assert!(on.update(|cx| talk.read(cx).on_chatgpt_plan()), "{spot:?}");
    if apart {
        assert_eq!(
            on.update(|cx| shared.read(cx).provider),
            Provider::OpenAi,
            "{spot:?}"
        );
    }
}
every_place!(
    every_place_shows_the_chatgpt_account_of_its_own_bot_here,
    shows_the_chatgpt_account_of_its_own_bot_here
);

#[derive(Default)]
struct GrokNode {
    refuses: std::sync::atomic::AtomicBool,
    asked: Mutex<Vec<Value>>,
}

impl malakt_ai::cursor_sdk::Node for GrokNode {
    fn talk(
        &self,
        ask: &Value,
        _: &std::sync::atomic::AtomicBool,
        said: &mut dyn FnMut(&Value),
    ) -> Result<Value, malakt_ai::cursor_api::Failed> {
        self.asked.lock().unwrap().push(ask.clone());
        match ask["do"].as_str() {
            Some("login") if self.refuses.load(std::sync::atomic::Ordering::SeqCst) => {
                Err(malakt_ai::cursor_api::Failed::Refused("z8gm4pnd".into()))
            }
            Some("login") => {
                said(&json!({"url": "https://q7xk2mvp.example"}));
                Ok(json!({"apiKey": "k3v8q7xk", "email": "q7@k3v8.example"}))
            }
            Some("models") => Ok(json!({"items": [
                {"id": "q7xk2mvp", "displayName": "Q7xk 2mvp"},
            ]})),
            _ => Ok(json!({"result": "名前はまだ無い。", "agentId": "agent-q7"})),
        }
    }
}

fn signs_in_to_grok_and_sends_here(cx: &mut TestAppContext, spot: Spot) {
    let node = Arc::new(GrokNode::default());
    node.refuses
        .store(true, std::sync::atomic::Ordering::SeqCst);
    SDK_AT_START.with(|sdk| sdk.replace(Some(node.clone())));
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(Provider::GrokBuild, cx)));
    let until = |cx: &mut TestAppContext, id: &'static str| {
        for _ in 0..1500 {
            cx.run_until_parked();
            here.cx(cx).run_until_parked();
            if found_here(cx, &here, id) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{spot:?}: {id}");
    };
    until(cx, "ai-empty-grok-sign-in");
    click_here(cx, &here, "ai-empty-grok-sign-in");
    until(cx, "ai-empty-grok-error");
    node.refuses
        .store(false, std::sync::atomic::Ordering::SeqCst);
    click_here(cx, &here, "ai-empty-grok-sign-in");
    let chat = here.chat.clone();
    let settings = |cx: &mut TestAppContext, open: bool| {
        here.cx(cx).update(|cx| {
            chat.update(cx, |pane, cx| {
                pane.settings_open = open;
                cx.notify();
            })
        });
    };
    settings(cx, true);
    until(cx, "ai-grok-sign-out");
    settings(cx, false);

    say_here(cx, &here, "吾輩は猫である");
    let sent = || {
        let asked = node.asked.lock().unwrap();
        asked
            .iter()
            .any(|ask| ask["do"] == "send" && ask["apiKey"] == "k3v8q7xk")
    };
    for _ in 0..1500 {
        cx.run_until_parked();
        here.cx(cx).run_until_parked();
        if sent() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(sent(), "{spot:?}: {:?}", node.asked.lock().unwrap());
    until_here(cx, &here, "名前はまだ無い", |s| !s.busy);

    on.update(|cx| talk.update(cx, |s, cx| s.sign_out_grok(cx)));
    settings(cx, true);
    until(cx, "ai-grok-sign-in");
}
every_place!(
    every_place_signs_in_to_grok_and_sends_here,
    signs_in_to_grok_and_sends_here
);

fn reads_usage_again_when_the_quota_is_switched_on_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_ai::shell::Shell;
    use malakt_mahoz::usage::{self, Plan};
    let world = start(cx);
    let asked: Arc<Mutex<Vec<Shell>>> = Arc::default();
    let quota = |asked: Arc<Mutex<Vec<Shell>>>| {
        Arc::new(move |shell: &Shell| {
            asked.lock().unwrap().push(shell.clone());
            Ok::<_, String>(json!({"pools": [{"poolId": "plan", "meters": [
                {"meterId": "five_hour", "usedPercent": 85}
            ]}]}))
        }) as Arc<usage::QuotaFn>
    };
    cx.update(|cx| usage::set_quota(quota(asked.clone()), cx));
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let claude = *Provider::ALL
        .iter()
        .find(|p| p.as_str() == "acp-claude")
        .unwrap();
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(claude, cx)));
    wait_label_here(cx, &here, "使用量", true, spot);
    let apart = Shell::Wsl {
        distro: "h3nd8wzr".into(),
    };
    cx.update(|cx| usage::used_in(Plan::ClaudeCode, &apart, cx));
    for _ in 0..50 {
        cx.executor().advance_clock(Duration::from_secs(60));
        cx.run_until_parked();
        here.cx(cx).run_until_parked();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(asked.lock().unwrap().is_empty(), "{spot:?}");

    on.update(|cx| talk.update(cx, |s, cx| s.set_claude_quota(true, cx)));
    let both = || {
        let asked = asked.lock().unwrap();
        asked.contains(&apart) && asked.iter().any(|shell| *shell != apart)
    };
    for _ in 0..1500 {
        cx.run_until_parked();
        here.cx(cx).run_until_parked();
        if both() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(both(), "{spot:?}: {:?}", asked.lock().unwrap());
    wait_label_here(cx, &here, "使用量 残り 15%", true, spot);
}
every_place!(
    every_place_reads_usage_again_when_the_quota_is_switched_on_here,
    reads_usage_again_when_the_quota_is_switched_on_here
);

fn usage_tip_here(cx: &mut TestAppContext, here: &Here) -> Vec<String> {
    let mut lines = Vec::new();
    ui(&mut here.cx(cx), here.window, |window, _| {
        lines = window
            .elements()
            .iter()
            .filter(|e| e.visible() && e.path().contains(&"ai-usage-tip".into()))
            .filter_map(|e| e.label().map(str::to_owned))
            .collect();
    });
    lines
}

fn hover_usage_here(
    cx: &mut TestAppContext,
    here: &Here,
    at: Option<gpui_kit::Point<gpui_kit::Pixels>>,
) {
    use gpui_kit::test::TestEventExt;
    let pane = here.pane;
    ui(&mut here.cx(cx), here.window, move |window, cx| {
        let at = at.unwrap_or_else(|| {
            let pill = match pane {
                Some(pane) => window.within(("pane", pane as usize)).find("ai-usage"),
                None => window.find("ai-usage"),
            };
            pill.bounds().center()
        });
        window.pointer_move(at, None, cx);
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    here.cx(cx).executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    here.cx(cx).run_until_parked();
}

fn shows_plan_usage_on_hover_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    world
        .config
        .keys
        .set(Provider::OpenCodeGo, "cur-1")
        .unwrap();
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(Provider::OpenCodeGo, cx)));
    wait_label_here(cx, &here, "使用量 残り 15%", true, spot);
    assert!(usage_tip_here(cx, &here).is_empty(), "{spot:?}");
    hover_usage_here(cx, &here, None);
    assert_eq!(
        usage_tip_here(cx, &here),
        ["5 時間 残り 38%", "週間 残り 60%", "月間 残り 15%",],
        "{spot:?}"
    );
    hover_usage_here(cx, &here, Some(gpui_kit::point(px(1.), px(1.))));
    assert!(usage_tip_here(cx, &here).is_empty(), "{spot:?}");
}
every_place!(
    every_place_shows_plan_usage_on_hover_here,
    shows_plan_usage_on_hover_here
);

fn shows_api_cost_on_hover_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    wait_label_here(cx, &here, "API 料金 $0.00", true, spot);
    hover_usage_here(cx, &here, None);
    let month = chrono::Local::now().format("%-m").to_string();
    assert_eq!(
        usage_tip_here(cx, &here),
        [
            "セッション $0.00".to_owned(),
            "今日 $0.00".to_owned(),
            format!("{month} 月 $0.00")
        ],
        "{spot:?}"
    );
}
every_place!(
    every_place_shows_api_cost_on_hover_here,
    shows_api_cost_on_hover_here
);

fn fills_the_used_part_of_the_usage_bars_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    world
        .config
        .keys
        .set(Provider::OpenCodeGo, "cur-1")
        .unwrap();
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(Provider::OpenCodeGo, cx)));
    wait_label_here(cx, &here, "使用量 残り 15%", true, spot);
    click_here(cx, &here, "ai-usage");
    wait_label_here(cx, &here, "月間 残り 15%", false, spot);
    for (ix, used) in [(0usize, 0.62), (1, 0.40), (2, 0.85)] {
        let mut shares = (0., 0.);
        ui(&mut here.cx(cx), here.window, |window, _| {
            let track = window.find(("ai-usage-bar", ix)).bounds();
            let fill = window.find(("ai-usage-used", ix)).bounds();
            shares = (
                f32::from(fill.size.width) / f32::from(track.size.width),
                used,
            );
            assert_eq!(fill.left(), track.left(), "{spot:?} {ix}");
        });
        assert!(
            (shares.0 - shares.1).abs() < 0.01,
            "{spot:?} {ix}: {shares:?}"
        );
    }
}
every_place!(
    every_place_fills_the_used_part_of_the_usage_bars_here,
    fills_the_used_part_of_the_usage_bars_here
);

fn keeps_the_usage_inside_its_button_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    world
        .config
        .keys
        .set(Provider::OpenCodeGo, "cur-1")
        .unwrap();
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(Provider::OpenCodeGo, cx)));
    wait_label_here(cx, &here, "使用量 残り 15%", true, spot);
    let wide = bounds_here(cx, &here, "ai-usage-face");
    for width in [900., 640., 480., 360.] {
        gpui_kit::VisualTestContext::from_window(here.window, &here.cx(cx))
            .simulate_resize(gpui_kit::size(px(width), px(800.)));
        cx.run_until_parked();
        here.cx(cx).run_until_parked();
        let face = bounds_here(cx, &here, "ai-usage-face");
        let pill = bounds_here(cx, &here, "ai-usage");
        assert!(face.size.width <= wide.size.width, "{spot:?} {width}");
        assert_eq!(face.size.height, wide.size.height, "{spot:?} {width}");
        assert!(
            face.right() <= pill.right(),
            "{spot:?} {width}: {face:?} {pill:?}"
        );
        let service = bounds_here(cx, &here, "ai-pick-model");
        assert!(
            service.top() < pill.bottom() && pill.top() < service.bottom(),
            "{spot:?} {width}: {service:?} {pill:?}"
        );
    }
}
every_place!(
    every_place_keeps_the_usage_inside_its_button_here,
    keeps_the_usage_inside_its_button_here
);

thread_local! {
    static SDK_AT_START: std::cell::RefCell<Option<Arc<dyn malakt_ai::cursor_sdk::Node>>> =
        const { std::cell::RefCell::new(None) };
}

thread_local! {
    static GO_KEY_AT_START: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

#[gpui_kit::test]
fn plan_usage_is_read_at_start_before_any_window_is_drawn(cx: &mut TestAppContext) {
    GO_KEY_AT_START.with(|k| k.replace(Some("cur-start".into())));
    start(cx);
    cx.run_until_parked();
    let percent = cx.update(|cx| {
        malakt_mahoz::usage::shared(cx)
            .read(cx)
            .meter(malakt_mahoz::usage::Plan::Go)
            .map(|m| m.peak())
    });
    assert_eq!(percent, Some(85.));
    assert!(cx.windows().is_empty());
}

static GO_USED_MORE: std::sync::LazyLock<Mutex<std::collections::HashSet<String>>> =
    std::sync::LazyLock::new(Mutex::default);

static GO_READS: std::sync::LazyLock<Mutex<std::collections::HashMap<String, usize>>> =
    std::sync::LazyLock::new(Mutex::default);

fn go_reads(key: &str) -> usize {
    GO_READS.lock().unwrap().get(key).copied().unwrap_or(0)
}

fn reads_plan_usage_again_after_a_reply_here(cx: &mut TestAppContext, spot: Spot) {
    let key = format!("cur-more-{spot:?}");
    let world = start(cx);
    world.config.keys.set(Provider::OpenCodeGo, &key).unwrap();
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(Provider::OpenCodeGo, cx)));
    wait_label_here(cx, &here, "使用量 残り 15%", true, spot);
    assert_eq!(go_reads(&key), 1, "{spot:?}");
    assert_eq!(
        here.cx(cx).update(|cx| malakt_mahoz::ipc::is_child(cx)),
        matches!(spot, Spot::Child)
    );
    GO_USED_MORE.lock().unwrap().insert(key.clone());
    let before = go_reads(&key);
    for _ in 0..3 {
        here.cx(cx)
            .update(|cx| malakt_mahoz::usage::used(malakt_mahoz::usage::Plan::Go, cx));
        cx.run_until_parked();
        here.cx(cx).run_until_parked();
        cx.executor().advance_clock(malakt_mahoz::usage::SETTLE);
        here.cx(cx)
            .executor()
            .advance_clock(malakt_mahoz::usage::SETTLE);
    }
    cx.run_until_parked();
    here.cx(cx).run_until_parked();
    assert!(labeled_here(cx, &here, "使用量 残り 15%", true));
    assert_eq!(go_reads(&key), before, "{spot:?}");
    cx.executor().advance_clock(malakt_mahoz::usage::GAP);
    here.cx(cx)
        .executor()
        .advance_clock(malakt_mahoz::usage::GAP);
    wait_label_here(cx, &here, "使用量 残り 9%", true, spot);
    for _ in 0..50 {
        cx.run_until_parked();
        here.cx(cx).run_until_parked();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(go_reads(&key), before + 1, "{spot:?}");
}
every_place!(
    every_place_reads_plan_usage_again_after_a_reply_here,
    reads_plan_usage_again_after_a_reply_here
);

static GO_DOWN: std::sync::LazyLock<Mutex<std::collections::HashSet<String>>> =
    std::sync::LazyLock::new(Mutex::default);

fn reads_plan_usage_once_while_it_is_opened_again_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_mahoz::usage::{Billing, Plan};
    let key = format!("cur-once-{spot:?}");
    let world = start(cx);
    world.config.keys.set(Provider::OpenCodeGo, &key).unwrap();
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(Provider::OpenCodeGo, cx)));
    for _ in 0..3 {
        here.cx(cx).update(|cx| {
            malakt_mahoz::usage::shared(cx)
                .update(cx, |usage, cx| usage.opened(Billing::Plan(Plan::Go), cx))
        });
    }
    wait_label_here(cx, &here, "使用量 残り 15%", true, spot);
    for _ in 0..50 {
        cx.run_until_parked();
        here.cx(cx).run_until_parked();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(go_reads(&key), 1, "{spot:?}");
}
every_place!(
    every_place_reads_plan_usage_once_while_it_is_opened_again_here,
    reads_plan_usage_once_while_it_is_opened_again_here
);

fn retries_plan_usage_here(cx: &mut TestAppContext, spot: Spot) {
    let key = format!("cur-down-{spot:?}");
    GO_DOWN.lock().unwrap().insert(key.clone());
    let world = start(cx);
    world.config.keys.set(Provider::OpenCodeGo, &key).unwrap();
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(Provider::OpenCodeGo, cx)));
    wait_label_here(cx, &here, "使用量", true, spot);
    click_here(cx, &here, "ai-usage");
    wait_label_here(cx, &here, "OpenCode Go に接続できません", false, spot);
    let reading = |cx: &mut TestAppContext| {
        here.cx(cx).update(|cx| {
            malakt_mahoz::usage::shared(cx)
                .read(cx)
                .meter_loading(malakt_mahoz::usage::Plan::Go)
        })
    };
    let settle = |cx: &mut TestAppContext| {
        keep_looking(Duration::from_millis(200), || {
            cx.run_until_parked();
            here.cx(cx).run_until_parked();
        });
    };
    let shown = |cx: &mut TestAppContext| {
        cx.executor()
            .advance_clock(malakt_mahoz::usage::RETRY_SHOWN);
        here.cx(cx)
            .executor()
            .advance_clock(malakt_mahoz::usage::RETRY_SHOWN);
    };
    assert!(!reading(cx), "{spot:?}");
    ui(&mut here.cx(cx), here.window, |window, cx| {
        window.click("ai-usage-retry", cx)
    });
    settle(cx);
    assert!(reading(cx), "{spot:?}");
    assert!(
        labeled_here(cx, &here, "OpenCode Go に接続できません", false),
        "{spot:?}"
    );
    shown(cx);
    settle(cx);
    assert!(!reading(cx), "{spot:?}");
    wait_label_here(cx, &here, "OpenCode Go に接続できません", false, spot);
    GO_DOWN.lock().unwrap().remove(&key);
    ui(&mut here.cx(cx), here.window, |window, cx| {
        window.click("ai-usage-retry", cx)
    });
    settle(cx);
    shown(cx);
    for label in ["5 時間 残り 38%", "週間 残り 60%", "月間 残り 15%"] {
        wait_label_here(cx, &here, label, false, spot);
    }
    wait_label_here(cx, &here, "使用量 残り 15%", true, spot);
}
every_place!(every_place_retries_plan_usage_here, retries_plan_usage_here);

fn keeps_the_counts_of_a_refused_wsl_beside_the_short_error_here(
    cx: &mut TestAppContext,
    spot: Spot,
) {
    use malakt_mahoz::usage::Plan;
    let world = start(cx);
    let mut account = malakt_ai::chatgpt::Account::for_this_pc();
    account.client_id = Some("q7xk2mvp".into());
    account.email = Some("y9fz3wqd@q7xk2mvp.example".into());
    account.refresh_token = Some("w8dz".into());
    account.save(&*world.config.keys).unwrap();
    let load = malakt_ai::shell::WslLoad { live: 1, recent: 2 };
    let note = malakt_ai::shell::wsl_refusal_note(5, load, Some((3, 4)));
    let said = format!("猫である\n{note}");
    cx.update(|cx| {
        malakt_mahoz::usage::set_talk(
            Arc::new(move |_, _| {
                Err(std::io::Error::new(
                    std::io::ErrorKind::ConnectionRefused,
                    said.clone(),
                ))
            }),
            cx,
        )
    });
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(Provider::ChatGpt, cx)));
    let told = |cx: &mut TestAppContext| {
        here.cx(cx).update(|cx| {
            let usage = malakt_mahoz::usage::shared(cx).read(cx);
            (
                usage.meter_error(Plan::ChatGpt),
                usage.meter_error_note(Plan::ChatGpt),
            )
        })
    };
    for _ in 0..1500 {
        cx.run_until_parked();
        here.cx(cx).run_until_parked();
        if told(cx).0.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let (error, kept) = told(cx);
    let error = error.unwrap_or_default();
    let unstartable = malakt_ai::usage::Gap::Unstartable("").headline();
    assert!(error.ends_with(&unstartable), "{spot:?} {error}");
    assert_eq!(kept.as_deref(), Some(note.as_str()), "{spot:?}");
    click_here(cx, &here, "ai-usage");
    wait_label_here(cx, &here, &error, false, spot);
    assert!(!labeled_here(cx, &here, "猫である", false), "{spot:?}");
}
every_place!(
    every_place_keeps_the_counts_of_a_refused_wsl_beside_the_short_error_here,
    keeps_the_counts_of_a_refused_wsl_beside_the_short_error_here
);

fn picks_cursor_effort_and_fast_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    world.config.keys.set(Provider::Cursor, "cur-1").unwrap();
    let here = place(cx, &world, spot, &world.a.id.clone());
    let mut on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| {
        talk.update(cx, |s, cx| {
            s.set_provider(Provider::Cursor, cx);
            s.set_model("q7xk2mvp", cx);
        })
    });
    let here_model = |on: &mut TestAppContext| {
        on.update(|cx| {
            let s = talk.read(cx);
            (s.model_controls().len(), s.cursor_cli_model("q7xk2mvp"))
        })
    };
    for _ in 0..1500 {
        cx.run_until_parked();
        on.run_until_parked();
        if here_model(&mut on).0 == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        here_model(&mut on),
        (2, "q7xk2mvp-xhigh".into()),
        "{spot:?}"
    );
    click_here(cx, &here, "ai-pick-model");
    click_here(cx, &here, "ai-pick-switch-fast");
    press_here(cx, &here, "escape");
    for _ in 0..1500 {
        cx.run_until_parked();
        on.run_until_parked();
        if read(cx, |s| s.model_values("q7xk2mvp")).len() == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        read(cx, |s| malakt_ai::cursor::preset_key(
            &s.model_values("q7xk2mvp")
        )),
        "effort=xhigh,fast=true",
        "{spot:?}"
    );
    let saved = store(cx, |s| s.setting("ai.cursor_params").unwrap());
    assert_eq!(
        saved,
        Some(r#"{"q7xk2mvp":"effort=xhigh,fast=true"}"#.into()),
        "{spot:?}"
    );
    assert_eq!(
        here_model(&mut on),
        (2, "q7xk2mvp-xhigh-fast".into()),
        "{spot:?}"
    );
}
every_place!(
    every_place_picks_cursor_effort_and_fast_here,
    picks_cursor_effort_and_fast_here
);

fn picks_chatgpt_fast_and_persistent_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let mut account = malakt_ai::chatgpt::Account::for_this_pc();
    account.client_id = Some("oaiapp_h3nd8wzr".into());
    account.email = Some("qm9z4s7s@ij8nrifm.example".into());
    account.refresh_token = Some("rt_v6tn2kcl".into());
    account.save(&*world.config.keys).unwrap();
    malakt_ai::chatgpt::access_token(&*world.config.keys, &|_, _| {
        Ok((
            200,
            json!({"access_token": "at_q7xk2mvp", "refresh_token": "rt_v6tn2kcl", "expires_in": 3600}),
        ))
    })
    .unwrap();
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| {
        talk.update(cx, |s, cx| {
            s.set_provider(Provider::ChatGpt, cx);
            s.set_model("gpt-6.3-astra", cx);
        })
    });
    until_here(cx, &here, "ChatGPT のサインイン", |s| {
        s.on_chatgpt_plan()
    });

    click_here(cx, &here, "ai-pick-model");
    click_here(cx, &here, "ai-pick-switch-fast");
    click_here(cx, &here, "ai-pick-switch-persistent");
    press_here(cx, &here, "escape");
    until_here(cx, &here, "選んだ指定", |s| {
        let values = s.model_values("gpt-6.3-astra");
        ["fast", "persistent"]
            .iter()
            .all(|id| malakt_ai::cursor::param_value(&values, id) == Some("true"))
    });
    world.reply(json!({"status": "completed", "output": [
        {"type": "message", "content": [{"type": "output_text", "text": "吾輩は猫である。"}]},
    ]}));
    say_here(cx, &here, "名前はまだ無い");
    until_here(cx, &here, "ChatGPT の返事", |s| {
        !s.busy && matches!(s.items.last(), Some(Item::Assistant(_)))
    });

    let body = world.sent.lock().unwrap()[0].clone();
    assert_eq!(body["service_tier"], "fast", "{spot:?}");
    assert_eq!(
        body["reasoning"]["experimental"]["persistent"]["deadline"], "24h",
        "{spot:?}"
    );
}
every_place!(
    every_place_sends_the_chatgpt_switches_picked_there,
    picks_chatgpt_fast_and_persistent_here
);

#[cfg(unix)]
fn runs_an_acp_agent_in_the_shell_chosen_beside_the_model_here(
    cx: &mut TestAppContext,
    spot: Spot,
) {
    let world = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let agent = add_acp_agent(cx, dir.path());
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(
                vec![
                    profile("q7xk2mvp", "/bin/sh"),
                    profile("h3nd8wzr", "/bin/sh"),
                ],
                cx,
            )
        })
    });
    let here = place(cx, &world, spot, &world.a.id.clone());
    let talk = here
        .cx(cx)
        .update(|cx| here.chat.read(cx).session().clone());
    here.cx(cx)
        .update(|cx| talk.update(cx, |s, cx| s.set_provider(agent, cx)));
    here.cx(cx).run_until_parked();
    click_here(cx, &here, "ai-menu");
    pick_menu_item_here(cx, &here, "設定");
    rest_here(cx, &here);
    reveal_here(cx, &here, "agent-shell-choice");
    click_here(cx, &here, "agent-shell-choice");
    pick_menu_item_here(cx, &here, "q7xk2mvp");
    here.cx(cx).run_until_parked();
    click_here(cx, &here, "ai-settings-toggle");
    rest_here(cx, &here);
    let chosen = here.cx(cx).update(|cx| talk.read(cx).choice());
    assert_eq!(chosen.shell.as_deref(), Some("q7xk2mvp"), "{spot:?}");
    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "ACP の返事");
    let lines = here.cx(cx).update(|cx| {
        talk.read(cx)
            .shell
            .iter()
            .map(|l| l.text.to_string())
            .collect::<Vec<_>>()
    });
    assert!(
        lines.iter().any(|l| l.contains("（q7xk2mvp、会話 ")),
        "{spot:?} {lines:?}"
    );
    click_here(cx, &here, "ai-context");
    assert!(found_here(cx, &here, "ai-context-shell"), "{spot:?}");
    click_here(cx, &here, "ai-context-shell-pick");
    pick_menu_item_here(cx, &here, "h3nd8wzr");
    here.cx(cx).run_until_parked();
    let chosen = here.cx(cx).update(|cx| talk.read(cx).choice());
    assert_eq!(chosen.shell.as_deref(), Some("h3nd8wzr"), "{spot:?}");
    let bot = cx.update(|cx| ai::shared(cx).read(cx).bot_choice(&world.a.id));
    assert_eq!(bot.shell.as_deref(), Some("h3nd8wzr"), "{spot:?}");
    assert_eq!(
        here.cx(cx).update(|cx| talk.read(cx).items.last().cloned()),
        Some(Item::Assistant("名前はまだ無い。".into())),
        "{spot:?}"
    );
}
#[cfg(unix)]
every_place!(
    every_place_runs_an_acp_agent_in_the_shell_chosen_beside_the_model_here,
    runs_an_acp_agent_in_the_shell_chosen_beside_the_model_here
);

#[cfg(unix)]
fn looks_things_up_through_an_acp_agent_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let command = common::acp_agent_that_looks_things_up(dir.path());
    let agent = common::add_agent_command(cx, &command);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(agent, cx)));
    cx.run_until_parked();
    say_here(cx, &here, "吾輩は猫である");
    let mut written = Vec::new();
    for _ in 0..1500 {
        cx.run_until_parked();
        on.run_until_parked();
        let (busy, text) = on.update(|cx| {
            let s = talk.read(cx);
            (s.busy, s.streaming.clone())
        });
        written.push(text.unwrap_or_default());
        if !busy {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    written.dedup();
    written.retain(|text| !text.is_empty());
    assert_eq!(
        written.first().map(String::as_str),
        Some("名前は"),
        "{spot:?}"
    );
    assert!(
        written.iter().all(|text| text.starts_with("名前は")),
        "{spot:?}: {written:?}"
    );
    let items = on.update(|cx| talk.read(cx).items.clone());
    assert_eq!(
        items.last().cloned(),
        Some(Item::Assistant("名前は\n\nまだ無い。".into())),
        "{spot:?}"
    );

    std::fs::write(dir.path().join("cancels"), "").unwrap();
    say_here(cx, &here, "どこで生れたか");
    wait_here(cx, &here, "途中で終わる返事");
    let items = on.update(|cx| talk.read(cx).items.clone());
    let why = "k3vn8rtc が理由を知らせずに返事を途中でやめました。もう一度送ってください";
    assert_eq!(
        items[items.len() - 3..],
        [
            Item::User("どこで生れたか".into()),
            Item::Assistant("名前は\n\n名前は".into()),
            Item::Error(why.into()),
        ],
        "{spot:?}"
    );
}
#[cfg(unix)]
every_place!(
    every_place_looks_things_up_through_an_acp_agent_here,
    looks_things_up_through_an_acp_agent_here
);

#[cfg(unix)]
fn holds_opencode_to_the_app_outside_auto_run_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let command = common::fake_opencode_acp_agent(dir.path());
    let agent = common::add_agent_command(cx, &command);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(agent, cx)));
    let owner = session(cx);
    let log = dir.path().join("config.jsonl");
    let mut seen = 0;
    for auto_run in [false, true, false] {
        cx.update(|cx| owner.update(cx, |s, cx| s.set_auto_run(auto_run, cx)));
        cx.run_until_parked();
        on.run_until_parked();
        say_here(cx, &here, "吾輩は猫である");
        let mut configs = Vec::new();
        for _ in 0..1500 {
            cx.run_until_parked();
            on.run_until_parked();
            configs = std::fs::read_to_string(&log)
                .unwrap_or_default()
                .lines()
                .skip(seen)
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .collect();
            if !configs.is_empty() && !on.update(|cx| talk.read(cx).busy) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!configs.is_empty(), "{spot:?} {auto_run}");
        seen += configs.len();
        let denied = (!auto_run).then_some("deny");
        for config in configs {
            for tool in ["bash", "edit"] {
                assert_eq!(
                    config["permission"][tool].as_str(),
                    denied,
                    "{spot:?} {auto_run} {tool}"
                );
            }
        }
    }
}
#[cfg(unix)]
every_place!(
    every_place_holds_opencode_to_the_app_outside_auto_run,
    holds_opencode_to_the_app_outside_auto_run_here
);

#[cfg(unix)]
fn talks_through_an_acp_agent_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let agent = add_acp_agent(cx, dir.path());
    assert!(agent.is_agent() && !agent.needs_key());
    let here = place(cx, &world, spot, &world.a.id.clone());
    let mut on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(agent, cx)));
    let listed = |on: &mut TestAppContext| {
        on.update(|cx| {
            talk.read(cx)
                .listed
                .iter()
                .map(|m| m.to_string())
                .collect::<Vec<_>>()
        })
    };
    for _ in 0..1500 {
        cx.run_until_parked();
        on.run_until_parked();
        if !listed(&mut on).is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(listed(&mut on), ["default", "y9fz3wqd"], "{spot:?}");
    on.update(|cx| {
        talk.update(cx, |s, cx| {
            s.set_model("y9fz3wqd", cx);
            s.set_effort(malakt_ai::Effort::High, cx);
        })
    });
    on.run_until_parked();
    assert_eq!(
        on.update(|cx| talk.read(cx).model_label("y9fz3wqd")),
        "Y9fz"
    );
    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "ACP の返事");
    let items = on.update(|cx| talk.read(cx).items.clone());
    assert_eq!(
        items.last().cloned(),
        Some(Item::Assistant("名前はまだ無い。".into())),
        "{spot:?}"
    );
    let said: Vec<Value> = std::fs::read_to_string(dir.path().join("said.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let methods: Vec<&str> = said.iter().filter_map(|m| m["method"].as_str()).collect();
    assert_eq!(
        methods[methods.len() - 5..],
        [
            "initialize",
            "session/new",
            "session/set_config_option",
            "session/set_config_option",
            "session/prompt"
        ],
        "{spot:?}"
    );
    assert_eq!(
        common::set_in_the_last_acp_session(dir.path()),
        [
            ("model".to_owned(), "y9fz3wqd".to_owned()),
            ("effort".to_owned(), "high".to_owned())
        ],
        "{spot:?}"
    );
    let prompt = said.last().unwrap()["params"]["prompt"][0]["text"]
        .as_str()
        .unwrap();
    assert!(prompt.contains("## ユーザー\n吾輩は猫である"), "{spot:?}");
}
#[cfg(unix)]
every_place!(
    every_place_talks_through_an_acp_agent_here,
    talks_through_an_acp_agent_here
);

fn reveal_here(cx: &mut TestAppContext, here: &Here, id: impl Into<gpui_kit::ElementId>) {
    let cx = &mut here.cx(cx);
    let id = id.into();
    let find = |window: &mut gpui_kit::Window, id: &gpui_kit::ElementId| match here.pane {
        Some(pane) => window
            .within(("pane", pane as usize))
            .try_find(id.clone())
            .map(|e| (e.visible(), e.bounds())),
        None => window
            .try_find(id.clone())
            .map(|e| (e.visible(), e.bounds())),
    };
    for _ in 0..40 {
        let mut seen = false;
        ui(cx, here.window, |window, cx| {
            let area = find(window, &"ai-chat".into()).unwrap().1;
            seen = find(window, &id).is_some_and(|(visible, at)| {
                visible && area.contains(&at.origin) && area.contains(&at.bottom_right())
            });
            if !seen {
                window.dispatch_event(
                    gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                        position: area.center(),
                        delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-60.))),
                        ..Default::default()
                    }),
                    cx,
                );
            }
        });
        if seen {
            return;
        }
    }
    panic!("{id:?} が見えるところまで送れません");
}

#[cfg(unix)]
fn shows_the_settings_of_each_acp_model_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let agent = add_acp_agent(cx, dir.path());
    let here = place(cx, &world, spot, &world.a.id.clone());
    let others = read(cx, |s| s.bot_choice(&world.b.id));
    let mut on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let until = |cx: &mut TestAppContext, what: &str, f: &dyn Fn(&Session) -> bool| {
        for _ in 0..1500 {
            cx.run_until_parked();
            here.cx(cx).run_until_parked();
            if here.cx(cx).update(|cx| f(talk.read(cx))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{spot:?}: {what}");
    };
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(agent, cx)));
    until(cx, "モデルの一覧", &|s| {
        s.listed.len() == 2 && !s.models_busy()
    });

    click_here(cx, &here, "ai-pick-model");
    assert!(!found_here(cx, &here, "ai-pick-effort-high"), "{spot:?}");
    ui(&mut on, here.window, |window, cx| {
        window.input("Y9fz", cx);
        window.press("enter", cx);
    });
    until(cx, "選んだモデルの設定", &|s| {
        s.model() == "y9fz3wqd" && s.model_controls().len() == 1 && !s.models_busy()
    });
    let efforts = on.update(|cx| {
        let efforts = talk.read(cx).effort_choices().into_iter();
        efforts.map(|e| e.label()).collect::<Vec<_>>()
    });
    assert_eq!(efforts, ["標準", "high", "ultra"], "{spot:?}");
    let button = bounds_here(cx, &here, "ai-pick-model");
    assert!(button.size.width > px(40.), "{spot:?}: {button:?}");
    click_here(cx, &here, "ai-pick-model");
    click_here(cx, &here, "ai-pick-effort-ultra");
    until(cx, "選んだ深さ", &|s| s.effort.label() == "ultra");
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(&mut on, here.window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        assert!(found_here(cx, &here, "ai-pick-switch-fast"), "{spot:?}");
        round_corners_show_what_is_around(&mut on, here.window, &format!("{spot:?} {choice:?}"));
    }
    click_here(cx, &here, "ai-pick-switch-fast");
    let fast = |s: &Session| {
        let values = s.model_values("y9fz3wqd");
        malakt_ai::cursor::param_value(&values, "fast").map(str::to_owned)
    };
    until(cx, "選んだ速さ", &|s| fast(s).as_deref() == Some("on"));
    press_here(cx, &here, "escape");
    let shown = on.update(|cx| talk.read(cx).settings_label());
    assert_eq!(shown, "ultra　Fast", "{spot:?}");

    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "ACP の返事");
    assert_eq!(
        common::set_in_the_last_acp_session(dir.path()),
        [
            ("model".to_owned(), "y9fz3wqd".to_owned()),
            ("effort".to_owned(), "ultra".to_owned()),
            ("fast".to_owned(), "on".to_owned())
        ],
        "{spot:?}"
    );

    click_here(cx, &here, "ai-menu");
    pick_menu_item_here(cx, &here, "設定");
    rest_here(cx, &here);
    reveal_here(
        cx,
        &here,
        common::effort_chip(malakt_ai::Effort::read("ultra")),
    );
    assert!(
        !found_here(cx, &here, common::effort_chip(malakt_ai::Effort::Low)),
        "{spot:?}"
    );
    click_here(cx, &here, common::effort_chip(malakt_ai::Effort::High));
    until(cx, "設定で選んだ深さ", &|s| {
        s.effort == malakt_ai::Effort::High
    });
    reveal_here(cx, &here, ("ai-model-param", 0usize));
    click_here(cx, &here, ("ai-model-param", 0usize));
    until(cx, "設定で選んだ速さ", &|s| {
        fast(s).as_deref() == Some("off")
    });
    assert_eq!(read(cx, |s| s.bot_choice(&world.b.id)), others, "{spot:?}");
}
#[cfg(unix)]
every_place!(
    every_place_shows_the_settings_of_each_acp_model_here,
    shows_the_settings_of_each_acp_model_here
);

#[cfg(unix)]
fn tells_why_an_acp_list_failed_and_asks_again_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let command = common::fake_acp_agent(dir.path());
    std::fs::write(&command, "#!/bin/sh\nexit 1\n").unwrap();
    let agent = common::add_agent_command(cx, &command);
    let owner = session(cx);
    cx.update(|cx| owner.update(cx, |s, cx| s.set_provider(Provider::Claude, cx)));
    let here = place(cx, &world, spot, &world.a.id.clone());
    let talk = here
        .cx(cx)
        .update(|cx| here.chat.read(cx).session().clone());
    here.cx(cx)
        .update(|cx| talk.update(cx, |s, cx| s.set_provider(agent, cx)));
    let until = |cx: &mut TestAppContext, what: &str, f: &dyn Fn(&Session) -> bool| {
        for _ in 0..1500 {
            cx.run_until_parked();
            here.cx(cx).run_until_parked();
            if here.cx(cx).update(|cx| f(talk.read(cx))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{spot:?}: {what}");
    };
    until(cx, "失敗の理由", &|s| {
        s.models_fault().is_some() && !s.models_busy()
    });
    click_here(cx, &here, "ai-pick-model");
    let shown = |cx: &mut TestAppContext, id: &'static str| {
        let mut found = false;
        ui(&mut here.cx(cx), here.window, |window, _| {
            found = window.try_find(id).is_some()
        });
        found
    };
    assert!(shown(cx, "ai-pick-fault"), "{spot:?}");
    common::fake_acp_agent(dir.path());
    ui(&mut here.cx(cx), here.window, |window, cx| {
        window.click("ai-pick-refresh", cx)
    });
    until(cx, "取り直した一覧", &|s| {
        s.listed.len() == 2 && s.error.is_none()
    });
    assert!(!shown(cx, "ai-pick-fault"), "{spot:?}");
    assert!(shown(cx, "ai-pick-refresh"), "{spot:?}");
}
#[cfg(unix)]
every_place!(
    every_place_tells_why_an_acp_list_failed_and_asks_again_here,
    tells_why_an_acp_list_failed_and_asks_again_here
);

fn keeps_the_models_of_a_local_server_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let url = "http://127.0.0.1:8000/v1/models";
    let here = place(cx, &world, spot, &world.a.id.clone());
    let talk = here
        .cx(cx)
        .update(|cx| here.chat.read(cx).session().clone());
    here.cx(cx)
        .update(|cx| talk.update(cx, |s, cx| s.set_provider(Provider::Local, cx)));
    let shown = |cx: &mut TestAppContext, id: &'static str| {
        let mut found = false;
        ui(&mut here.cx(cx), here.window, |window, _| {
            found = window.try_find(id).is_some()
        });
        found
    };
    let again = |cx: &mut TestAppContext| {
        ui(&mut here.cx(cx), here.window, |window, cx| {
            window.click("ai-pick-refresh", cx)
        })
    };
    click_here(cx, &here, "ai-pick-model");
    until_here(cx, &here, "吾輩は猫である", |s| {
        s.models_fault().is_some()
    });
    assert!(shown(cx, "ai-pick-fault"), "{spot:?}");
    let ids = ["h4wq8n1z", "q7xk2mvp", "y9fz3wqd"].map(str::to_owned);
    let lists = &world.model_lists;
    lists.lock().unwrap().insert(url.into(), ids.to_vec());
    again(cx);
    until_here(cx, &here, "名前はまだ無い", |s| {
        s.listed.len() == 3 && !s.models_loading()
    });
    assert!(!shown(cx, "ai-pick-fault"), "{spot:?}");
    lists.lock().unwrap().remove(url);
    again(cx);
    until_here(cx, &here, "どこで生れたか", |s| {
        s.models_fault().is_some()
    });
    assert!(shown(cx, "ai-pick-fault"), "{spot:?}");
    here.cx(cx)
        .update(|cx| assert_eq!(talk.read(cx).listed.len(), 3, "{spot:?}"));
}
every_place!(
    every_place_keeps_the_models_of_a_local_server_here,
    keeps_the_models_of_a_local_server_here
);

#[cfg(unix)]
fn takes_the_models_of_an_updated_acp_agent_here(
    cx: &mut TestAppContext,
    spot: Spot,
    corners: bool,
) {
    let world = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let command = common::fake_acp_agent(dir.path());
    let script = std::fs::read_to_string(&command).unwrap();
    std::fs::write(&command, script.replace("sleep 1;", "")).unwrap();
    let agent = common::add_agent_command(cx, &command);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let talk = here
        .cx(cx)
        .update(|cx| here.chat.read(cx).session().clone());
    here.cx(cx)
        .update(|cx| talk.update(cx, |s, cx| s.set_provider(agent, cx)));
    let until = |cx: &mut TestAppContext, what: &str, version: &str, model: &str| {
        for _ in 0..1500 {
            cx.run_until_parked();
            here.cx(cx).run_until_parked();
            let found = here.cx(cx).update(|cx| {
                let s = talk.read(cx);
                s.agent_version() == Some(version) && s.listed.iter().any(|m| m.as_ref() == model)
            });
            if found {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{spot:?}: {what}");
    };
    click_here(cx, &here, "ai-menu");
    pick_menu_item_here(cx, &here, "設定");
    rest_here(cx, &here);
    until(cx, "はじめの版", "0.1.0", "y9fz3wqd");
    if corners {
        reveal_here(cx, &here, "ai-agent-version");
        for choice in [
            malakt_mahoz::theme::Choice::Light,
            malakt_mahoz::theme::Choice::Dark,
        ] {
            let on = &mut here.cx(cx);
            ui(on, here.window, |window, cx| {
                malakt_mahoz::theme::set(choice, window, cx).unwrap()
            });
            common::round_corners_show_what_is_around(
                on,
                here.window,
                &format!("{spot:?} {choice:?}"),
            );
        }
        return;
    }
    click_here(cx, &here, "ai-settings-toggle");
    rest_here(cx, &here);

    let script = std::fs::read_to_string(&command).unwrap();
    let newer = script
        .replace("0.1.0", "0.2.0")
        .replace("y9fz3wqd", "t5hw9cjr");
    std::fs::write(&command, newer).unwrap();
    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "ACP の返事");
    until(cx, "新しい版", "0.2.0", "t5hw9cjr");

    let script = std::fs::read_to_string(&command).unwrap();
    let newest = script
        .replace("0.2.0", "0.3.0")
        .replace("t5hw9cjr", "m8dx4vqe");
    std::fs::write(&command, newest).unwrap();
    click_here(cx, &here, "ai-pick-model");
    rest_here(cx, &here);
    assert!(!here.cx(cx).update(|cx| talk.read(cx).models_busy()));
    click_here(cx, &here, "ai-pick-model");
    cx.executor().advance_clock(Duration::from_secs(60 * 60));
    here.cx(cx).run_until_parked();
    click_here(cx, &here, "ai-pick-model");
    until(cx, "1 時間後に開いた一覧", "0.3.0", "m8dx4vqe");

    let script = std::fs::read_to_string(&command).unwrap();
    let pressed = script
        .replace("0.3.0", "0.4.0")
        .replace("m8dx4vqe", "b6rn2kwf");
    std::fs::write(&command, pressed).unwrap();
    click_here(cx, &here, "ai-pick-refresh");
    until(cx, "更新ボタンで聞き直した一覧", "0.4.0", "b6rn2kwf");
}
#[cfg(unix)]
every_place_for_each!(every_place_takes_the_models_of_an_updated_acp_agent_here, takes_the_models_of_an_updated_acp_agent_here, {
    listed => false,
    inside_the_round_corners => true,
});

fn offers_the_newest_listed_models_in_the_service_search_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    world.config.keys.set(Provider::OpenAi, "sk-1").unwrap();
    let before = json!({
        "claude": {"models": ["claude-opus-5-6"]},
        "openai": {"models": ["gpt-6.3-astra"]},
    });
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .set_setting("ai.listed", Some(&before.to_string()))
                .unwrap()
        })
    });
    for (url, ids) in [
        (
            "https://api.anthropic.com/v1/models?limit=100",
            ["claude-opus-5-6", "claude-opus-5-7"],
        ),
        (
            "https://api.openai.com/v1/models",
            ["gpt-6.3-astra", "gpt-6.4-astra"],
        ),
    ] {
        world
            .model_lists
            .lock()
            .unwrap()
            .insert(url.to_owned(), ids.map(str::to_owned).to_vec());
    }
    let here = place(cx, &world, spot, &world.a.id.clone());
    open_services_here(cx, &here);
    let on = here.cx(cx);
    for _ in 0..4 {
        cx.run_until_parked();
        on.run_until_parked();
    }
    let first = |of: Provider, query: &str| {
        on.update(|cx| {
            let talk = here.chat.read(cx).session().clone();
            malakt_mahoz::ai_pick::entries(
                malakt_mahoz::ai_pick::Kind::Service,
                query,
                talk.read(cx),
            )
            .into_iter()
            .find_map(|entry| match entry {
                malakt_mahoz::ai_pick::Entry::Model { provider, id } if provider == of => {
                    Some(id.to_string())
                }
                _ => None,
            })
        })
    };
    assert_eq!(
        first(Provider::Claude, "opus").as_deref(),
        Some("claude-opus-5-7"),
        "{spot:?}"
    );
    assert_eq!(
        first(Provider::OpenAi, "astra").as_deref(),
        Some("gpt-6.4-astra"),
        "{spot:?}"
    );
}
every_place!(
    every_place_offers_the_newest_listed_models_in_the_service_search_here,
    offers_the_newest_listed_models_in_the_service_search_here
);

#[cfg(unix)]
fn starts_an_agent_once_for_its_models_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("q7xk2mvp-acp");
    executable::write(
        &program,
        "#!/bin/sh\necho x >> \"$(dirname \"$0\")/started\"\nexit 1\n",
    );
    let started = || {
        std::fs::read_to_string(dir.path().join("started"))
            .map(|s| s.lines().count())
            .unwrap_or(0)
    };
    let owner = session(cx);
    let agent = cx.update(|cx| {
        owner.update(cx, |s, cx| {
            let added = s.add_custom(cx).expect("サービスを足せる");
            s.edit_custom(
                added,
                "k3vn8rtc",
                &program.display().to_string(),
                malakt_ai::provider::Shape::Acp,
                cx,
            );
            let agent = s.provider;
            s.set_provider(Provider::Claude, cx);
            agent
        })
    });
    let here = place(cx, &world, spot, &world.a.id.clone());
    let mut on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let settle = |cx: &mut TestAppContext, on: &mut TestAppContext| {
        for _ in 0..1500 {
            pump(cx, on);
            let busy = cx.update(|cx| owner.read(cx).models_busy())
                || on.update(|cx| talk.read(cx).models_busy());
            if !busy {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{spot:?}: 一覧を聞き終わらない");
    };
    settle(cx, &mut on);
    let before = started();
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(agent, cx)));
    settle(cx, &mut on);
    assert_eq!(started(), before + 1, "{spot:?}");
    assert!(
        on.update(|cx| talk.read(cx).error.is_some()),
        "{spot:?}: 一覧を聞けなかったことが出る"
    );
    for _ in 0..3 {
        on.update(|cx| talk.update(cx, |s, cx| s.want_models(cx)));
        settle(cx, &mut on);
    }
    assert_eq!(
        started(),
        before + 1,
        "{spot:?}: 開き直しても起動し直さない"
    );
    on.update(|cx| talk.update(cx, |s, cx| s.fetch_models(cx)));
    settle(cx, &mut on);
    assert_eq!(started(), before + 2, "{spot:?}: 更新を押すと聞き直す");
    on.update(|cx| {
        talk.update(cx, |s, cx| {
            s.set_agent_profile(Some("q7xk2mvp"), cx);
            s.want_models(cx);
        })
    });
    settle(cx, &mut on);
    assert_eq!(started(), before + 3, "{spot:?}: シェルを変えると聞き直す");
}
#[cfg(unix)]
every_place!(
    every_place_starts_an_agent_once_for_its_models_here,
    starts_an_agent_once_for_its_models_here
);

fn opens_a_task_chip_in_the_main_window(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let (main, view) = cx.update(|cx| malakt_mahoz::open_main_window(cx).unwrap());
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft::titled("吾輩は");
            let task = db.store.create_task(None, &draft).unwrap();
            cx.notify();
            task.id
        })
    });
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.say_back(&format!("[猫である](malakt-mahoz://task/{task})"));
    say_here(cx, &here, "名前は");
    wait_here(cx, &here, "まだ無い");
    assert!(found_here(cx, &here, ("task-chip", 0usize)), "{spot:?}");
    click_here(cx, &here, ("task-chip", 0usize));
    for _ in 0..4 {
        here.cx(cx).run_until_parked();
        cx.run_until_parked();
    }
    assert_eq!(
        cx.update(|cx| view.read(cx).panel.clone()),
        Some(task),
        "{spot:?}"
    );
    assert_eq!(cx.update(|cx| cx.active_window()), Some(main), "{spot:?}");
}
every_place!(
    every_place_opens_a_task_chip_in_the_main_window,
    opens_a_task_chip_in_the_main_window
);

fn redraws_a_task_chip_after_the_task_is_renamed_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let task = db
                .store
                .create_task(None, &TaskDraft::titled("吾輩は"))
                .unwrap();
            cx.notify();
            task.id
        })
    });
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.say_back(&format!("[猫である](malakt-mahoz://task/{task})"));
    say_here(cx, &here, "名前は");
    wait_here(cx, &here, "まだ無い");
    let before = bounds_here(cx, &here, ("task-chip", 0usize)).size.width;
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .update_task(
                    &task,
                    &TaskDraft::titled("吾輩は猫である。名前はまだ無い。"),
                )
                .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    here.cx(cx).run_until_parked();
    let after = bounds_here(cx, &here, ("task-chip", 0usize)).size.width;
    assert!(after > before, "{spot:?}: {before:?} {after:?}");
}
every_place!(
    every_place_redraws_a_task_chip_after_the_task_is_renamed,
    redraws_a_task_chip_after_the_task_is_renamed_here
);

fn removes_a_reaction_from_its_chip_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    answer_here(cx, &world, &here, "吾輩は猫");
    click_here(cx, &here, ("ai-react-add", 1usize));
    click_here(cx, &here, "ai-react-pick-👍");
    assert!(found_here(cx, &here, ("ai-reactions", 1usize)), "{spot:?}");
    click_here(cx, &here, ("ai-reaction", 100usize));
    assert!(!found_here(cx, &here, ("ai-reactions", 1usize)), "{spot:?}");
}
every_place!(
    every_place_removes_a_reaction_from_its_chip,
    removes_a_reaction_from_its_chip_here
);

type Painted = (
    Bounds<gpui_kit::Pixels>,
    gpui_kit::Background,
    gpui_kit::Hsla,
);

fn same_look(a: &Painted, b: &Painted) -> bool {
    let near = |x: gpui_kit::Hsla, y: gpui_kit::Hsla| {
        (x.h - y.h).abs() < 1e-3
            && (x.s - y.s).abs() < 1e-3
            && (x.l - y.l).abs() < 1e-3
            && (x.a - y.a).abs() < 0.02
    };
    let solid = |b: &gpui_kit::Background| b.as_solid();
    a.0 == b.0
        && near(a.2, b.2)
        && match (solid(&a.1), solid(&b.1)) {
            (Some(x), Some(y)) => near(x, y),
            _ => a.1 == b.1,
        }
}

fn faded(before: &[Painted], now: &[Painted], skip: Bounds<gpui_kit::Pixels>) -> Vec<Painted> {
    before
        .iter()
        .filter(|quad| quad.0.size.width > px(2.))
        .filter(|quad| !quad.0.intersects(&skip) && !now.iter().any(|n| same_look(quad, n)))
        .copied()
        .collect()
}

#[derive(Clone)]
enum Pointer {
    AtRest(std::ops::Range<i32>),
    AtWork(std::ops::Range<i32>),
}

fn keeps_still_under_the_pointer(cx: &mut TestAppContext, spot: Spot, phase: Pointer) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let app = cx;
    let cx = &mut here.cx(app);
    for text in ["はい", "は何という考", "ある名前は"] {
        world.say_back(text);
        say_here(cx, &here, text);
        wait_here(cx, &here, "生れたかと");
    }
    let window = here.window;
    let quads = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .map(|quad| {
                    let b = quad.bounds;
                    let bounds = Bounds::new(
                        gpui_kit::point(px(b.origin.x.0 / scale), px(b.origin.y.0 / scale)),
                        gpui_kit::size(px(b.size.width.0 / scale), px(b.size.height.0 / scale)),
                    );
                    (bounds, quad.background, quad.border_color)
                })
                .collect::<Vec<Painted>>()
        })
        .unwrap()
    };
    let frame = |cx: &mut TestAppContext, wait: Duration| {
        cx.executor().advance_clock(wait);
        cx.run_until_parked();
        cx.simulate_window_frame(window);
    };
    for _ in 0..10 {
        frame(cx, Duration::from_millis(100));
    }
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    for _ in 0..10 {
        frame(cx, Duration::from_millis(100));
    }
    let size = cx
        .update_window(window, |_, window, _| window.viewport_size())
        .unwrap();
    let still = quads(cx);
    assert!(
        still.len() > 10,
        "{spot:?}: ばかりは何だかフワフワし ({})",
        still.len()
    );
    let near = |at: gpui_kit::Point<gpui_kit::Pixels>| {
        Bounds::new(
            gpui_kit::point(at.x - px(160.), at.y - px(48.)),
            gpui_kit::size(px(320.), px(96.)),
        )
    };
    let mut points = Vec::new();
    let (Pointer::AtRest(rows) | Pointer::AtWork(rows)) = phase.clone();
    for row in rows {
        for col in 1..12 {
            let col = if row % 2 == 0 { 12 - col } else { col };
            points.push(gpui_kit::point(
                size.width * (col as f32 / 12.),
                size.height * (row as f32 / 12.),
            ));
        }
    }
    let mut checked = 0;
    let mut sweep = |cx: &mut TestAppContext, still: &[Painted], when: &str| {
        let mut last = points[0];
        for &at in &points {
            cx.update_window(window, |_, window, cx| window.simulate_mouse_move(at, cx))
                .unwrap();
            for step in 0..14 {
                frame(cx, Duration::from_millis(if step == 0 { 0 } else { 50 }));
                let now = quads(cx);
                let gone: Vec<Painted> = faded(still, &now, near(at))
                    .into_iter()
                    .filter(|quad| !quad.0.intersects(&near(last)))
                    .collect();
                assert!(
                    gone.is_empty(),
                    "{spot:?}（{when}）: ({:?}, {:?}) 何でも薄 {} ms 輩はここ、はここで始めて {} 恐ろしいと（悪な種族）: {:?}",
                    at.x,
                    at.y,
                    step * 50,
                    gone.len(),
                    &gone[..gone.len().min(3)]
                );
                checked += 1;
            }
            last = at;
        }
    };
    if matches!(phase, Pointer::AtRest(_)) {
        sweep(cx, &still, "うだこの書生");
        assert!(checked > 0);
        return;
    }

    world.hang_gh();
    say_here(
        cx,
        &here,
        "https://github.com/example/repo/issues/1 ばかりで",
    );
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    for _ in 0..1500 {
        cx.run_until_parked();
        if cx.update(|cx| talk.read(cx).busy) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        cx.update(|cx| talk.read(cx).busy),
        "{spot:?}: bot んと見当がつ"
    );
    let away = gpui_kit::point(px(1.), size.height - px(1.));
    cx.update_window(window, |_, window, cx| window.simulate_mouse_move(away, cx))
        .unwrap();
    for _ in 0..10 {
        frame(cx, Duration::from_millis(100));
    }
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    for _ in 0..10 {
        frame(cx, Duration::from_millis(100));
    }
    let busy = quads(cx);
    sweep(cx, &busy, "bot んと見当がつか");
    assert!(checked > 0);
    app.update(ai::kill_all);
    app.run_until_parked();
}
every_place_for_each!(every_place_keeps_still_under_the_pointer, keeps_still_under_the_pointer, {
    at_rest_above => Pointer::AtRest(1..5),
    at_rest_in_the_middle => Pointer::AtRest(4..9),
    at_rest_below => Pointer::AtRest(8..12),
    at_work_at_the_top => Pointer::AtWork(1..4),
    at_work_above => Pointer::AtWork(3..6),
    at_work_in_the_middle => Pointer::AtWork(5..8),
    at_work_below => Pointer::AtWork(7..10),
    at_work_at_the_bottom => Pointer::AtWork(9..12),
});

fn scrolls_the_settings_without_redrawing_the_rest_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    for text in ["はい", "は何という考", "ある名前は"] {
        world.say_back(text);
        say_here(cx, &here, text);
        wait_here(cx, &here, "生れたかと");
    }
    let window = here.window;
    let view = cx
        .update_window(window, |_, window, cx| {
            window
                .root::<gpui_kit::base::Root>()
                .flatten()
                .and_then(|root| root.read(cx).view().clone().downcast::<MainView>().ok())
        })
        .unwrap()
        .expect("どこで生れたかとんと");
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    let frame = |cx: &mut TestAppContext| frame_at(cx, window);
    for _ in 0..30 {
        frame(cx);
    }
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(30));
    for _ in 0..10 {
        frame(cx);
    }
    let at = cx
        .update_window(window, |_, window, _| {
            let list = window.find("appearance-scroll").bounds();
            gpui_kit::point(list.left() + px(12.), list.center().y)
        })
        .unwrap();
    let offset = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.read(cx)
                .appearance_scroll
                .scroll_px_offset_for_scrollbar()
                .y
        })
    };
    let wheel = |cx: &mut TestAppContext, by: f32| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(
                gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                    position: at,
                    delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(by))),
                    ..Default::default()
                }),
                cx,
            );
        })
        .unwrap();
        frame(cx);
    };
    let length = |cx: &mut TestAppContext| {
        cx.update(|cx| view.read(cx).appearance_scroll.max_offset_for_scrollbar().y)
    };
    for _ in 0..200 {
        wheel(cx, -300.);
        if cx.update(|cx| view.read(cx).appearance_scroll.is_scrolled_to_end()) == Some(true) {
            break;
        }
    }
    wheel(cx, 100_000.);
    frame(cx);
    let whole = length(cx);
    wheel(cx, -40.);
    frame(cx);
    let counts = malakt_mahoz::part::redraw_counts().1;
    let from = offset(cx);
    for _ in 0..20 {
        wheel(cx, -40.);
    }
    assert!(offset(cx) < from - px(400.), "{spot:?}: 見当がつかぬ");
    assert_eq!(
        malakt_mahoz::part::redraw_counts().1,
        counts,
        "{spot:?}: 何でも薄暗いじめじめした"
    );
    assert_eq!(length(cx), whole, "{spot:?}: 所でニャーニャー");
    wheel(cx, -100_000.);
    frame(cx);
    assert_eq!(length(cx), whole, "{spot:?}: 泣いていた事だけは");
    assert_eq!(
        cx.update(|cx| view.read(cx).appearance_scroll.is_scrolled_to_end()),
        Some(true),
        "{spot:?}: 記憶している"
    );
    let last = cx.update(|cx| view.read(cx).customize_sections(cx).len() - 1);
    let end = cx.update(|cx| view.read(cx).appearance_scroll.bounds_for_item(last));
    assert!(end.is_some(), "{spot:?}: 吾輩はここで始めて");
    cx.update(|cx| view.update(cx, |_, cx| cx.notify()));
    frame(cx);
    let redrawn = cx.update(|cx| view.read(cx).appearance_scroll.bounds_for_item(last));
    assert_eq!(redrawn, end, "{spot:?}: 吾輩はここで始めて");
    assert_eq!(length(cx), whole, "{spot:?}: 人間というものを見た");
}

fn moves_inside_the_settings_without_redrawing_the_rest_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    let window = here.window;
    let view = cx
        .update_window(window, |_, window, cx| {
            window
                .root::<gpui_kit::base::Root>()
                .flatten()
                .and_then(|root| root.read(cx).view().clone().downcast::<MainView>().ok())
        })
        .unwrap()
        .expect("どこで生れたかとんと");
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    let frame = |cx: &mut TestAppContext| frame_at(cx, window);
    for _ in 0..30 {
        frame(cx);
    }
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(30));
    for _ in 0..10 {
        frame(cx);
    }
    let counts = malakt_mahoz::part::redraw_counts().1;
    let pages = malakt_mahoz::state::SettingsPage::ALL;
    let sections = cx.update(|cx| view.read(cx).customize_sections(cx));
    for page in pages {
        let Some(first) = sections.iter().find(|s| s.page() == page).copied() else {
            continue;
        };
        cx.update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| v.show_settings_page(page, window, cx))
        })
        .unwrap();
        frame(cx);
        frame(cx);
        let at = sections.iter().position(|s| *s == first).unwrap();
        let (shown, seen) = cx.update(|cx| {
            let scroll = &view.read(cx).appearance_scroll;
            (scroll.bounds_for_item(at), scroll.viewport_bounds())
        });
        let shown = shown.expect("見当がつかぬ");
        assert!(
            shown.top() >= seen.top() - px(1.) && shown.top() < seen.bottom(),
            "{spot:?}: {page:?} 見当がつかぬ"
        );
    }
    assert_eq!(
        malakt_mahoz::part::redraw_counts().1,
        counts,
        "{spot:?}: 薄暗いじめじめした"
    );
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(malakt_mahoz::state::CustomizeSection::Display, window, cx)
        })
    })
    .unwrap();
    frame(cx);
    frame(cx);
    let preview = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            let shown = window.try_find("appearance-preview")?.bounds();
            let scale = window.scale_factor();
            let painted = window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    let b = quad.bounds;
                    let x = px(b.origin.x.0 / scale);
                    let y = px(b.origin.y.0 / scale);
                    x >= shown.left() && x < shown.right() && y >= shown.top() && y < shown.bottom()
                })
                .map(|quad| (quad.bounds, quad.background))
                .collect::<Vec<_>>();
            Some(painted)
        })
        .unwrap()
    };
    let before = preview(cx);
    let counts = malakt_mahoz::part::redraw_counts().1;
    let now = cx.update(|cx| view.read(cx).appearance_scroll.logical_scroll_top());
    let other = cx.update(|cx| {
        let density = malakt_mahoz::theme::density(cx);
        malakt_mahoz::theme::Density::ALL
            .into_iter()
            .position(|d| d != density)
            .unwrap()
    });
    let chip = cx
        .update_window(window, |_, window, _| {
            window.find(("density", other)).bounds().center()
        })
        .unwrap();
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            gpui_kit::PlatformInput::MouseMove(gpui_kit::MouseMoveEvent {
                position: chip,
                ..Default::default()
            }),
            cx,
        );
    })
    .unwrap();
    frame(cx);
    frame(cx);
    if before.is_some() {
        assert_ne!(preview(cx), before, "{spot:?}: ニャーニャー泣いていた");
    }
    assert_eq!(
        cx.update(|cx| view.read(cx).preview_pick),
        Some(malakt_mahoz::state::PreviewPick::Density(
            malakt_mahoz::theme::Density::ALL[other]
        )),
        "{spot:?}: ニャーニャー泣いていた"
    );
    assert_eq!(
        malakt_mahoz::part::redraw_counts().1,
        counts,
        "{spot:?}: 事だけは記憶している"
    );
    assert_eq!(
        cx.update(|cx| view.read(cx).appearance_scroll.logical_scroll_top()),
        now,
        "{spot:?}: 吾輩はここで始めて"
    );
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.inputs
                .customize_search
                .update(cx, |s, cx| s.set_value("q7xk2mvp", window, cx))
        })
    })
    .unwrap();
    frame(cx);
    frame(cx);
    assert!(
        cx.update_window(window, |_, window, _| window
            .try_find(("density", other))
            .is_none())
            .unwrap(),
        "{spot:?}: 人間というものを見た"
    );
    assert_eq!(
        malakt_mahoz::part::redraw_counts().1,
        counts,
        "{spot:?}: しかもあとで聞くと"
    );
}

every_place!(
    every_place_moves_inside_the_settings_without_redrawing_the_rest,
    moves_inside_the_settings_without_redrawing_the_rest_here
);

every_place!(
    every_place_scrolls_the_settings_without_redrawing_the_rest,
    scrolls_the_settings_without_redrawing_the_rest_here
);

fn settings_here(
    cx: &mut TestAppContext,
    world: &World,
    spot: Spot,
) -> (Here, TestAppContext, Entity<MainView>) {
    let here = place(cx, world, spot, &world.first.id.clone());
    let mut on = here.cx(cx);
    world.say_back("吾輩は猫である");
    say_here(&mut on, &here, "名前はまだ無い");
    wait_here(&mut on, &here, "生れたかと");
    let window = here.window;
    let view = on
        .update_window(window, |_, window, cx| {
            window
                .root::<gpui_kit::base::Root>()
                .flatten()
                .and_then(|root| root.read(cx).view().clone().downcast::<MainView>().ok())
        })
        .unwrap()
        .expect("どこで生れたかとんと");
    on.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    ui(&mut on, window, |window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    });
    settle_settings(&mut on, window);
    (here, on, view)
}

fn settings_frame(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(33));
    cx.run_until_parked();
    cx.simulate_window_frame(window);
}

fn settle_settings(cx: &mut TestAppContext, window: AnyWindowHandle) {
    for _ in 0..30 {
        settings_frame(cx, window);
    }
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(30));
    for _ in 0..10 {
        settings_frame(cx, window);
    }
}

fn keeps_the_settings_still_while_the_bot_works_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let (here, mut on, view) = settings_here(cx, &world, spot);
    let cx = &mut on;
    let window = here.window;
    let sections = cx.update(|cx| view.read(cx).customize_sections(cx).len());
    assert_eq!(
        cx.update(|cx| view.read(cx).settings_section_bounds(cx).len()),
        sections,
        "{spot:?}: 吾輩は猫である"
    );
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    let mut text = String::new();
    let mut counts = (0, 0);
    for step in 0..20 {
        if step == 1 {
            counts = cx.update(|cx| {
                (
                    view.read(cx).settings_sections_drawn(),
                    malakt_mahoz::part::redraw_counts().1,
                )
            });
        }
        text.push_str("吾輩は猫である。");
        let now = text.clone();
        cx.update(|cx| {
            talk.update(cx, |s, cx| {
                s.streaming = Some(now);
                cx.emit(ai::TextChanged);
            });
        });
        settings_frame(cx, window);
    }
    assert_eq!(
        cx.update(|cx| {
            (
                view.read(cx).settings_sections_drawn(),
                malakt_mahoz::part::redraw_counts().1,
            )
        }),
        counts,
        "{spot:?}: 名前はまだ無い"
    );
}
every_place!(
    every_place_keeps_the_settings_still_while_the_bot_works,
    keeps_the_settings_still_while_the_bot_works_here
);

fn opens_the_settings_again_with_only_the_near_sections_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let (here, mut on, view) = settings_here(cx, &world, spot);
    let cx = &mut on;
    let window = here.window;
    let sections = cx.update(|cx| view.read(cx).customize_sections(cx).len());
    let whole = cx.update(|cx| view.read(cx).appearance_scroll.max_offset_for_scrollbar().y);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.close_top_dialog(window, cx))
    });
    settle_settings(cx, window);
    assert!(
        cx.update(|cx| view.read(cx).modal == Modal::None),
        "{spot:?}"
    );
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| v.open_appearance(window, cx))
    })
    .unwrap();
    for _ in 0..2 {
        let drawn = cx.update(|cx| view.read(cx).settings_sections_drawn());
        settings_frame(cx, window);
        assert!(
            (cx.update(|cx| view.read(cx).settings_sections_drawn()) - drawn) * 2 < sections as u64,
            "{spot:?}: どこで生れたか"
        );
        settle_settings(cx, window);
    }
    assert_eq!(
        cx.update(|cx| view.read(cx).appearance_scroll.max_offset_for_scrollbar().y),
        whole,
        "{spot:?}: とんと見当がつかぬ"
    );
    ui(cx, window, |window, _| {
        assert!(window.find(("preset", 0usize)).visible(), "{spot:?}");
    });
}
every_place!(
    every_place_opens_the_settings_again_with_only_the_near_sections,
    opens_the_settings_again_with_only_the_near_sections_here
);

fn shows_a_setting_changed_elsewhere_in_the_open_settings_here(
    cx: &mut TestAppContext,
    spot: Spot,
) {
    let world = start(cx);
    let (here, mut on, view) = settings_here(cx, &world, spot);
    let host = cx;
    let cx = &mut on;
    let window = here.window;
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.show_appearance_section(CustomizeSection::AiGithub, window, cx)
        })
    });
    settle_settings(cx, window);
    let minutes = ("ai-watch-minutes", ai::WATCH_MINUTES[0] as usize);
    let shown = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            window.try_find(minutes).is_some_and(|chip| chip.visible())
        })
        .unwrap()
    };
    assert!(
        cx.update_window(window, |_, window, _| window.find("ai-watch").visible())
            .unwrap(),
        "{spot:?}: 何でも薄暗い"
    );
    assert!(shown(cx), "{spot:?}: じめじめした所で");
    let (_, full) = malakt_mahoz::part::redraw_counts();
    let shared = cx.update(|cx| ai::shared(cx));
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            let mut watch = s.watch.clone();
            watch.enabled = false;
            s.set_watch(watch, cx);
        })
    });
    for _ in 0..10 {
        host.run_until_parked();
        settings_frame(cx, window);
    }
    assert!(!shown(cx), "{spot:?}: ニャーニャー泣いていた");
    assert_eq!(
        malakt_mahoz::part::redraw_counts().1,
        full,
        "{spot:?}: 事だけは記憶している"
    );
}
every_place!(
    every_place_shows_a_setting_changed_elsewhere_in_the_open_settings,
    shows_a_setting_changed_elsewhere_in_the_open_settings_here
);

fn jumps_to_a_section_from_a_search_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let (here, mut on, view) = settings_here(cx, &world, spot);
    let cx = &mut on;
    let window = here.window;
    let section = CustomizeSection::AiGithub;
    click_input(cx, window, "customize-search", section.label());
    settle_settings(cx, window);
    assert_eq!(
        cx.update(|cx| view
            .read(cx)
            .appearance_scroll
            .scroll_px_offset_for_scrollbar()
            .y),
        px(0.),
        "{spot:?}: 吾輩は猫である"
    );
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.show_appearance_section(section, window, cx))
    });
    settle_settings(cx, window);
    let (top, offset) = cx.update(|cx| {
        let v = view.read(cx);
        let top = v
            .settings_section_bounds(cx)
            .into_iter()
            .find(|(s, _, _)| *s == section)
            .unwrap()
            .1;
        (top, v.appearance_scroll.scroll_px_offset_for_scrollbar().y)
    });
    assert!(top > px(0.), "{spot:?}: 名前はまだ無い");
    assert!((top + offset).abs() < px(1.), "{spot:?}: {top} {offset}");
}
every_place!(
    every_place_jumps_to_a_settings_section_from_a_search,
    jumps_to_a_section_from_a_search_here
);

fn keeps_the_stacked_settings_inside_the_round_corners_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_core::prefs::Arrange;
    use malakt_mahoz::theme::{self, Choice};
    let world = start(cx);
    let (here, mut on, view) = settings_here(cx, &world, spot);
    let cx = &mut on;
    let window = here.window;
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.set_settings_arrange(Arrange::Stacked, cx);
            v.show_appearance_section(CustomizeSection::ALL[0], window, cx)
        })
    });
    settle_settings(cx, window);
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        settle_settings(cx, window);
        round_corners_show_what_is_around(cx, window, &format!("{spot:?} {choice:?}"));
    }
}
every_place!(
    every_place_keeps_the_stacked_settings_inside_the_round_corners,
    keeps_the_stacked_settings_inside_the_round_corners_here
);

fn keeps_a_settings_list_inside_the_round_corners_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_core::prefs::Arrange;
    use malakt_mahoz::theme::{self, Choice};
    let world = start(cx);
    let (here, mut on, view) = settings_here(cx, &world, spot);
    let cx = &mut on;
    let window = here.window;
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.set_settings_arrange(Arrange::Rows, cx);
            v.show_appearance_section(CustomizeSection::AiBots, window, cx)
        })
    });
    settle_settings(cx, window);
    ui(cx, window, |window, cx| {
        window.click(
            (
                "settings-list",
                malakt_mahoz::ai_settings::AiRow::Bots as usize,
            ),
            cx,
        )
    });
    settle_settings(cx, window);
    ui(cx, window, |window, _| {
        assert!(window.find("dialog-list").visible(), "{spot:?}");
    });
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        settle_settings(cx, window);
        round_corners_show_what_is_around(cx, window, &format!("{spot:?} {choice:?}"));
    }
}
every_place!(
    every_place_keeps_a_settings_list_inside_the_round_corners,
    keeps_a_settings_list_inside_the_round_corners_here
);

fn keeps_the_settings_inside_the_round_corners_here(
    cx: &mut TestAppContext,
    spot: Spot,
    section: CustomizeSection,
) {
    use malakt_mahoz::theme::{self, Choice};
    let world = start(cx);
    let (here, mut on, view) = settings_here(cx, &world, spot);
    let cx = &mut on;
    let window = here.window;
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.show_appearance_section(section, window, cx))
    });
    settle_settings(cx, window);
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        settle_settings(cx, window);
        round_corners_show_what_is_around(cx, window, &format!("{spot:?} {section:?} {choice:?}"));
    }
}
every_place_for_each!(every_place_keeps_the_settings_inside_the_round_corners, keeps_the_settings_inside_the_round_corners_here, {
    first => CustomizeSection::ALL[0],
    github => CustomizeSection::AiGithub,
    remote => CustomizeSection::Remote,
    browser => CustomizeSection::Browser,
});

fn keeps_the_usage_shell_inside_the_round_corners_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_mahoz::theme::{self, Choice};
    let world = start(cx);
    sign_in_chatgpt_with_two_wsl_shells(cx, &world);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(Provider::ChatGpt, cx)));
    until_here(cx, &here, "ChatGPT のサインイン", |s| {
        s.on_chatgpt_plan()
    });
    click_here(cx, &here, "ai-menu");
    pick_menu_item_here(cx, &here, "設定");
    rest_here(cx, &here);
    wait_label_here(cx, &here, "AI のタブと同じ（q7xk2mvp）", false, spot);
    let mut on = here.cx(cx);
    let window = here.window;
    for chosen in [None, Some("wsl:h3nd8wzr")] {
        on.update(|cx| {
            malakt_mahoz::term::shared(cx)
                .update(cx, |terms, cx| terms.set_usage_profile(chosen, cx))
        });
        cx.run_until_parked();
        for choice in [Choice::Light, Choice::Dark] {
            ui(&mut on, window, |window, cx| {
                theme::set(choice, window, cx).unwrap()
            });
            settle_settings(&mut on, window);
            assert!(found_here(cx, &here, "usage-shell-choice"), "{spot:?}");
            round_corners_show_what_is_around(
                &mut on,
                window,
                &format!("{spot:?} {chosen:?} {choice:?}"),
            );
        }
    }
}
every_place!(
    every_place_keeps_the_usage_shell_inside_the_round_corners,
    keeps_the_usage_shell_inside_the_round_corners_here
);

fn keeps_the_usage_help_inside_the_round_corners_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_mahoz::theme::{self, Choice};
    let world = start(cx);
    cx.update(agents_do_not_start);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let mut on = here.cx(cx);
    let window = here.window;
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let claude = *Provider::ALL
        .iter()
        .find(|p| p.as_str() == "acp-claude")
        .unwrap();
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(claude, cx)));
    rest_here(cx, &here);
    click_here(cx, &here, "ai-usage");
    let shown = |cx: &mut TestAppContext, id: &'static str| {
        for _ in 0..1500 {
            cx.run_until_parked();
            let mut on = here.cx(cx);
            on.run_until_parked();
            let mut found = false;
            look(&mut on, window, |window, _| {
                found = window.try_find(id).is_some();
            });
            if found {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{spot:?} {id}");
    };
    shown(cx, "ai-usage-help");
    act(&mut on, window, |window, cx| {
        window.click("ai-usage-help", cx)
    });
    for choice in [Choice::Light, Choice::Dark] {
        ui(&mut on, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        settle_settings(&mut on, window);
        shown(cx, "ai-usage-help-block");
        round_corners_show_what_is_around(&mut on, window, &format!("{spot:?} {choice:?}"));
    }
}
every_place!(
    every_place_keeps_the_usage_help_inside_the_round_corners,
    keeps_the_usage_help_inside_the_round_corners_here
);

fn keeps_the_rows_when_a_terminal_changes_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    world.say_back("どこで生れたか");
    say_here(cx, &here, "名前は");
    wait_here(cx, &here, "どこで生れたか");
    let window = here.window;
    bring_forward(cx, window);
    for _ in 0..30 {
        frame_at(cx, window);
    }
    let (rows, _) = malakt_mahoz::part::redraw_counts();
    cx.update(|cx| malakt_mahoz::term::shared(cx).update(cx, |_, cx| cx.notify()));
    cx.run_until_parked();
    frame_at(cx, window);
    assert_eq!(malakt_mahoz::part::redraw_counts().0, rows, "{spot:?}");
}

every_place!(
    every_place_keeps_the_rows_when_a_terminal_changes,
    keeps_the_rows_when_a_terminal_changes_here
);

fn keeps_the_rows_while_typing_and_on_unrelated_writes_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_arrange(false, cx)));
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    world.say_back("どこで生れたか");
    say_here(cx, &here, "名前は");
    wait_here(cx, &here, "どこで生れたか");
    let window = here.window;
    bring_forward(cx, window);
    let pane = here.chat.clone();
    cx.update_window(window, |_, window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx))
    })
    .unwrap();
    cx.simulate_keystrokes(window, "f19");
    for _ in 0..30 {
        frame_at(cx, window);
    }
    let drawn = || malakt_mahoz::part::redraw_counts().0;
    let rows = drawn();
    for _ in 0..5 {
        cx.simulate_input(window, "q");
        frame_at(cx, window);
    }
    assert_eq!(drawn(), rows, "{spot:?}");
    assert_eq!(typed_here(cx, &here), "qqqqq", "{spot:?}");
    let rows = drawn();
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .create_task(None, &TaskDraft::titled("吾輩は猫である"))
                .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    frame_at(cx, window);
    assert_eq!(drawn(), rows, "{spot:?}");
    write_bot(
        cx,
        &world.first.id,
        BotPatch {
            name: Some("q7xk2mvp".into()),
            ..Default::default()
        },
    );
    frame_at(cx, window);
    frame_at(cx, window);
    assert!(drawn() > rows, "{spot:?}");
}

every_place!(
    every_place_keeps_the_rows_while_typing_and_on_unrelated_writes,
    keeps_the_rows_while_typing_and_on_unrelated_writes_here
);

fn streams_without_redrawing_the_rest_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    for text in ["はい", "は何という考", "ある名前は"] {
        world.say_back(text);
        say_here(cx, &here, text);
        wait_here(cx, &here, "生れたかと");
    }
    let window = here.window;
    bring_forward(cx, window);
    let frame = |cx: &mut TestAppContext| frame_at(cx, window);
    for _ in 0..30 {
        frame(cx);
    }
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    let card = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            window
                .try_find("ai-streaming")
                .map(|card| card.bounds().size.height)
        })
        .unwrap()
    };
    let mut text = String::new();
    let mut stream = |cx: &mut TestAppContext, more: &str| {
        text.push_str(more);
        let now = text.clone();
        cx.update(|cx| {
            talk.update(cx, |s, cx| {
                s.streaming = Some(now);
                cx.emit(ai::TextChanged);
            })
        });
        frame(cx);
    };
    for i in 0..6 {
        stream(
            cx,
            &format!("猫であ{i}話であ。\n\n行\n\n行\n\n行\n\n行\n\n"),
        );
    }
    frame(cx);
    let (_, full) = malakt_mahoz::part::redraw_counts();
    for i in 0..30 {
        stream(cx, &format!("猫であ{i}た事。"));
    }
    assert_eq!(
        malakt_mahoz::part::redraw_counts().1,
        full,
        "{spot:?}: という話であるしかしその当時は何と"
    );
    let at = cx
        .update_window(window, |_, window, _| {
            window
                .try_find("ai-streaming")
                .map(|card| card.bounds().center())
        })
        .unwrap()
        .expect("フワした感じがあった");
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                position: at,
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(100_000.))),
                ..Default::default()
            }),
            cx,
        );
    })
    .unwrap();
    for _ in 0..5 {
        frame(cx);
    }
    let first = card(cx).expect("フワした感じがあった");
    let (rows, full) = malakt_mahoz::part::redraw_counts();
    for i in 0..30 {
        stream(cx, &format!("続きの{i}た事。"));
    }
    let text = text;
    let last = card(cx).expect("フワした感じがあった");
    assert!(
        last > first,
        "{spot:?}: 記憶している吾輩はこ ({first:?} → {last:?})"
    );
    let (rows_now, full_now) = malakt_mahoz::part::redraw_counts();
    assert_eq!(full_now, full, "{spot:?}: るしかしその当時は何と");
    assert_eq!(rows_now, rows, "{spot:?}: 間というものを見たしかもあ");

    cx.update(|cx| {
        talk.update(cx, |s, cx| {
            s.streaming = None;
            s.items.push(Item::Assistant(text.clone().into()));
            cx.notify();
        })
    });
    frame(cx);
    frame(cx);
    assert_eq!(card(cx), None, "{spot:?}: 載せられてぷうわりと浮い");
    for _ in 0..20 {
        frame(cx);
    }
    let settled = malakt_mahoz::part::redraw_counts();
    for _ in 0..10 {
        frame(cx);
    }
    assert_eq!(
        malakt_mahoz::part::redraw_counts(),
        settled,
        "{spot:?}: ぬ何でも薄暗いじめじめした所でニ"
    );
}
fn a_streamed_chunk_draws_once_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    world.say_back("はい");
    say_here(cx, &here, "はい");
    wait_here(cx, &here, "生れたかと");
    let window = here.window;
    bring_forward(cx, window);
    let frame = |cx: &mut TestAppContext| frame_at(cx, window);
    for _ in 0..30 {
        frame(cx);
    }
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    let mut text = String::new();
    let mut stream = |cx: &mut TestAppContext, more: &str| {
        text.push_str(more);
        let now = text.clone();
        cx.update(|cx| {
            talk.update(cx, |s, cx| {
                s.streaming = Some(now);
                cx.emit(ai::TextChanged);
            })
        });
        cx.simulate_window_frame(window);
        frame(cx);
    };
    for i in 0..6 {
        stream(cx, &format!("猫であ{i}話であ。\n\n"));
    }
    frame(cx);
    let card = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            window
                .try_find("ai-streaming")
                .map(|card| card.bounds().size.height)
        })
        .unwrap()
    };
    let first = card(cx).expect("フワした感じがあった");
    let before = malakt_mahoz::ai_view::stream_draws();
    for i in 0..30 {
        stream(cx, &format!("猫であ{i}た事。"));
    }
    let drawn = malakt_mahoz::ai_view::stream_draws() - before;
    assert!(
        (30..45).contains(&drawn),
        "{spot:?}: 名前はまだ無い ({drawn})"
    );
    let last = card(cx).expect("フワした感じがあった");
    assert!(
        last > first,
        "{spot:?}: 吾輩は猫である ({first:?} → {last:?})"
    );
}

every_place!(
    every_place_a_streamed_chunk_draws_once,
    a_streamed_chunk_draws_once_here
);

fn a_long_streamed_reply_builds_only_the_blocks_near_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    world.say_back("はい");
    say_here(cx, &here, "はい");
    wait_here(cx, &here, "生れたかと");
    let window = here.window;
    bring_forward(cx, window);
    let frame = |cx: &mut TestAppContext| frame_at(cx, window);
    for _ in 0..30 {
        frame(cx);
    }
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    let mut text = String::new();
    for i in 0..160 {
        text.push_str(&format!("猫であ{i}た事。\n\n"));
        if i % 8 == 7 {
            let now = text.clone();
            cx.update(|cx| {
                talk.update(cx, |s, cx| {
                    s.streaming = Some(now);
                    cx.emit(ai::TextChanged);
                })
            });
            frame(cx);
        }
    }
    for _ in 0..3 {
        frame(cx);
    }
    let card = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            window.try_find("ai-streaming").map(|card| card.bounds())
        })
        .unwrap()
        .expect("フワした感じがあった")
    };
    let built = |cx: &mut TestAppContext| cx.update(|cx| here.chat.read(cx).stream_blocks(cx));
    let whole = card(cx);
    let near_end = built(cx);
    assert!(
        near_end.contains(&159) && near_end.len() < 80,
        "{spot:?}: 名前はまだ無い {near_end:?}"
    );
    cx.update_window(window, |_, window, cx| {
        window.dispatch_event(
            gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                position: gpui_kit::point(whole.center().x, whole.bottom() - px(40.)),
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                    px(0.),
                    whole.size.height - px(100.),
                )),
                ..Default::default()
            }),
            cx,
        );
    })
    .unwrap();
    for _ in 0..4 {
        frame(cx);
    }
    let near_start = built(cx);
    assert!(
        near_start.contains(&0) && near_start.len() < 80,
        "{spot:?}: 吾輩は猫である {near_start:?}"
    );
    assert_eq!(
        card(cx).size.height,
        whole.size.height,
        "{spot:?}: どこで生れたか"
    );
}

every_place!(
    every_place_a_long_streamed_reply_builds_only_the_blocks_near,
    a_long_streamed_reply_builds_only_the_blocks_near_here
);

fn a_long_reply_ends_with_its_end_in_view_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    world.say_back("はい");
    say_here(cx, &here, "はい");
    wait_here(cx, &here, "生れたかと");
    let window = here.window;
    bring_forward(cx, window);
    let frame = |cx: &mut TestAppContext| frame_at(cx, window);
    for _ in 0..30 {
        frame(cx);
    }
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    let mut text = String::new();
    for i in 0..400 {
        text.push_str(&format!("猫であ{i}た事。\n\n"));
        if i % 100 == 99 {
            let now = text.clone();
            cx.update(|cx| {
                talk.update(cx, |s, cx| {
                    s.streaming = Some(now);
                    cx.emit(ai::TextChanged);
                })
            });
            frame(cx);
            frame(cx);
        }
    }
    let row = cx.update(|cx| talk.read(cx).items.len());
    cx.update(|cx| {
        talk.update(cx, |s, cx| {
            s.streaming = None;
            s.items.push(Item::Assistant(text.clone().into()));
            cx.notify();
        })
    });
    for _ in 0..8 {
        frame(cx);
    }
    let (reply, list) = cx
        .update_window(window, |_, window, _| {
            (
                window
                    .try_find(("ai-assistant", row))
                    .map(|reply| reply.bounds()),
                window.viewport_size().height,
            )
        })
        .unwrap();
    let reply = reply.expect("フワした感じがあった");
    assert!(
        reply.size.height > list && reply.bottom() <= list,
        "{spot:?}: 名前はまだ無い ({reply:?} / {list:?})"
    );
}

every_place!(
    every_place_a_long_reply_ends_with_its_end_in_view,
    a_long_reply_ends_with_its_end_in_view_here
);

every_place!(
    every_place_streams_without_redrawing_the_rest,
    streams_without_redrawing_the_rest_here
);

fn panes_here(cx: &mut TestAppContext, here: &Here) -> Option<Entity<MainView>> {
    here.pane?;
    cx.update_window(
        here.window,
        |_, window, cx| match malakt_mahoz::window_pane(window, cx) {
            Some(host) => host.read(cx).panes(),
            None => window
                .root::<gpui_kit::base::Root>()
                .flatten()
                .and_then(|root| root.read(cx).view().clone().downcast::<MainView>().ok()),
        },
    )
    .unwrap()
}

fn streams_without_drawing_the_other_panes_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_core::panes::Dir;
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    let window = here.window;
    if let Some(panes) = panes_here(cx, &here) {
        for (dir, bot) in [
            (Dir::Down, world.a.id.clone()),
            (Dir::Right, world.b.id.clone()),
        ] {
            cx.update_window(window, |_, window, cx| {
                panes.update(cx, |p, cx| {
                    let id = p.split_pane(dir, window, cx);
                    p.pane_pick = None;
                    p.put_bot_in_pane(id, &bot, window, cx);
                })
            })
            .unwrap();
            ui(cx, window, |_, _| {});
        }
        let shown = cx.update(|cx| panes.read(cx).layout.panes().len());
        assert_eq!(shown, 4, "{spot:?}: 吾輩は猫である");
    }
    for text in ["はい", "は何という考"] {
        world.say_back(text);
        say_here(cx, &here, text);
        wait_here(cx, &here, "生れたかと");
    }
    bring_forward(cx, window);
    for _ in 0..30 {
        frame_at(cx, window);
    }
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    let chat = here.chat.entity_id();
    let mut text = String::new();
    let mut streamed = 0;
    let mut others = Vec::new();
    for i in 0..30 {
        text.push_str(&format!("猫であ{i}た事。\n\n"));
        let now = text.clone();
        cx.update(|cx| {
            talk.update(cx, |s, cx| {
                s.streaming = Some(now);
                cx.emit(ai::TextChanged);
            })
        });
        frame_at(cx, window);
        if i < 6 {
            continue;
        }
        cx.update_window(window, |_, window, _| {
            let around = window.view_path(chat);
            for (view, name) in window.drawn_views() {
                if name.ends_with("ai_view::Streaming") && window.view_path(view).contains(&chat) {
                    streamed += 1;
                }
                let pane_or_part = ["state::MainView", "ai_view::AiPane", "part::"]
                    .iter()
                    .any(|kind| name.contains(kind));
                if pane_or_part
                    && !around.contains(&view)
                    && !window.view_path(view).contains(&chat)
                {
                    others.push(name);
                }
            }
        })
        .unwrap();
    }
    assert_eq!(streamed, 24, "{spot:?}: 名前はまだ無い");
    assert!(
        others.is_empty(),
        "{spot:?}: どこで生れたかとんと見当がつかぬ: {others:?}"
    );
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(cx, window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        for _ in 0..6 {
            text.push_str("猫である。\n\n");
            let now = text.clone();
            cx.update(|cx| {
                talk.update(cx, |s, cx| {
                    s.streaming = Some(now);
                    cx.emit(ai::TextChanged);
                })
            });
            frame_at(cx, window);
        }
        round_corners_show_what_is_around(cx, window, &format!("{spot:?} {choice:?}"));
    }
}

every_place!(
    every_place_streams_without_drawing_the_other_panes,
    streams_without_drawing_the_other_panes_here
);

fn assert_paced(cx: &mut TestAppContext, window: AnyWindowHandle, spot: Spot) {
    let pace = cx
        .update_window(window, |_, window, _| window.animation_interval())
        .unwrap();
    assert!(
        pace >= Some(Duration::from_secs_f64(1. / 60.)),
        "{spot:?}: {pace:?}"
    );
}

fn picture_face_here(cx: &mut TestAppContext, spot: Spot) -> (World, Here) {
    let world = start(cx);
    let mut picture = Vec::new();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([40, 80, 120, 255]))
        .write_to(
            &mut std::io::Cursor::new(&mut picture),
            image::ImageFormat::Png,
        )
        .unwrap();
    let icon = cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| db.store.add_custom_icon(&picture).unwrap())
    });
    write_bot(
        cx,
        &world.first.id,
        BotPatch {
            icon: Some(Some(icon)),
            ..Default::default()
        },
    );
    let here = place(cx, &world, spot, &world.first.id.clone());
    let on = &mut here.cx(cx);
    world.say_back("はい");
    say_here(on, &here, "はい");
    wait_here(on, &here, "生れたかと");
    (world, here)
}

fn keeps_a_bobbing_picture_inside_the_round_corners_here(
    cx: &mut TestAppContext,
    spot: Spot,
    choice: malakt_mahoz::theme::Choice,
) {
    let (_world, here) = picture_face_here(cx, spot);
    let cx = &mut here.cx(cx);
    let window = here.window;
    bring_forward(cx, window);
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    cx.update(|cx| {
        talk.update(cx, |s, cx| {
            s.busy = true;
            cx.notify();
        })
    });
    ui(cx, window, |window, cx| {
        malakt_mahoz::theme::set(choice, window, cx).unwrap()
    });
    for _ in 0..30 {
        frame_at(cx, window);
    }
    let moving = cx
        .update_window(window, |_, window, _| window.image_motions().len())
        .unwrap();
    assert!(moving > 0, "{spot:?} {choice:?}");
    round_corners_show_what_is_around(cx, window, &format!("{spot:?} {choice:?}"));
}

every_place_for_each!(every_place_keeps_a_bobbing_picture_inside_the_round_corners, keeps_a_bobbing_picture_inside_the_round_corners_here, {
    light => malakt_mahoz::theme::Choice::Light,
    dark => malakt_mahoz::theme::Choice::Dark,
});

fn bobs_a_picture_face_without_redrawing_here(cx: &mut TestAppContext, spot: Spot) {
    let (_world, here) = picture_face_here(cx, spot);
    let cx = &mut here.cx(cx);
    let window = here.window;
    bring_forward(cx, window);
    let frame = |cx: &mut TestAppContext| frame_at(cx, window);
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    let moved = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.image_motions().len())
            .unwrap()
    };
    for _ in 0..30 {
        frame(cx);
    }
    assert_eq!(moved(cx), 0, "{spot:?}");
    cx.update(|cx| {
        talk.update(cx, |s, cx| {
            s.busy = true;
            cx.notify();
        })
    });
    for _ in 0..30 {
        frame(cx);
    }
    assert!(moved(cx) > 0, "{spot:?}");
    assert_paced(cx, window, spot);
    let counts = malakt_mahoz::part::redraw_counts();
    for _ in 0..30 {
        frame(cx);
    }
    assert_eq!(malakt_mahoz::part::redraw_counts(), counts, "{spot:?}");
}

every_place!(
    every_place_bobs_a_picture_face_without_redrawing,
    bobs_a_picture_face_without_redrawing_here
);

fn lights_the_working_words_without_redrawing_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    world.say_back("はい");
    say_here(cx, &here, "はい");
    wait_here(cx, &here, "生れたかと");
    let window = here.window;
    bring_forward(cx, window);
    let frame = |cx: &mut TestAppContext| frame_at(cx, window);
    let lit = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.text_shimmers().len())
            .unwrap()
    };
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    let work = |cx: &mut TestAppContext, busy: bool| {
        cx.update(|cx| {
            talk.update(cx, |s, cx| {
                s.busy = busy;
                cx.notify();
            })
        });
    };
    for _ in 0..30 {
        frame(cx);
    }
    assert_eq!(lit(cx), 0, "{spot:?}");

    work(cx, true);
    for _ in 0..10 {
        frame(cx);
    }
    let words = cx
        .update_window(window, |_, window, _| {
            window.try_find("ai-working").is_some()
        })
        .unwrap();
    assert!(words, "{spot:?}");
    assert_eq!(lit(cx), 1, "{spot:?}");
    cx.update_window(window, |_, window, _| {
        assert_eq!(window.text_shimmers()[0].max_fps, Some(60.), "{spot:?}");
    })
    .unwrap();
    let counts = malakt_mahoz::part::redraw_counts();
    for _ in 0..60 {
        frame(cx);
    }
    assert_eq!(malakt_mahoz::part::redraw_counts(), counts, "{spot:?}");
    assert_eq!(lit(cx), 1, "{spot:?}");

    work(cx, false);
    for _ in 0..10 {
        frame(cx);
    }
    assert_eq!(lit(cx), 0, "{spot:?}");
}

every_place!(
    every_place_lights_the_working_words_without_redrawing,
    lights_the_working_words_without_redrawing_here
);

fn bot_in_right_pane(
    cx: &mut TestAppContext,
    bot: &str,
) -> (AnyWindowHandle, u32, Entity<AiPane>, Entity<Session>) {
    use malakt_core::panes::Dir;
    use malakt_mahoz::PaneMode;
    let bots = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    let shared = session(cx);
    cx.update(|cx| {
        let at = malakt_mahoz::ipc::win_ref(bots, cx);
        shared.update(cx, |s, _| s.chat_window = Some(at))
    });
    let (chat, _) = bots_window_panes(cx, bots);
    let panes = cx
        .update_window(bots, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    let right = cx
        .update_window(bots, |_, window, cx| {
            panes.update(cx, |p, cx| {
                let right = p.split_pane(Dir::Right, window, cx);
                p.pane_pick = None;
                p.put_bot_in_pane(right, bot, window, cx);
                right
            })
        })
        .unwrap();
    ui(cx, bots, |_, _| {});
    let pane = cx
        .update(|cx| panes.read(cx).children[&right].read(cx).bot_pane.clone())
        .expect("bot のペイン");
    let guest = cx.update(|cx| pane.read(cx).session().clone());
    (bots, right, pane, guest)
}

fn wait_guest(
    cx: &mut TestAppContext,
    guest: &Entity<Session>,
    what: &str,
    f: impl Fn(&Session) -> bool,
) {
    for _ in 0..1500 {
        cx.run_until_parked();
        if cx.update(|cx| f(guest.read(cx))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("輩は猫である名前はまだ無: {what}");
}

fn say_in(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: u32,
    pane: &Entity<AiPane>,
    text: &str,
) {
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        type_text(window, text, cx);
        window.within(("pane", id as usize)).click("ai-send", cx);
    });
}

#[gpui_kit::test]
fn a_pane_bot_sends_a_waiting_follow_up_to_parallel(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let bots = three_bots(&mut store);
    let one = store
        .create_task(None, &TaskDraft::titled("それは"))
        .unwrap()
        .id;
    let world = start_with(cx, store, bots);
    let a = world.a.id.clone();
    let _main = open(cx);
    let (window, right, pane, guest) = bot_in_right_pane(cx, &a);

    world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
    say_in(cx, window, right, &pane, "聞くとそれは書");
    wait_guest(cx, &guest, "しその当時", |s| {
        s.busy && s.pending.is_some()
    });

    world.routes.lock().unwrap().push_back("CONTINUE".into());
    say_in(cx, window, right, &pane, "吾輩は猫であ？");
    wait_guest(cx, &guest, "感じがあったば", |s| s.queued.len() == 1);
    assert!(world.routes.lock().unwrap().is_empty(), "という考もなかっ");

    world.say_back("ぷうわ 200 した所。");
    let ix = cx.update(|cx| {
        guest
            .read(cx)
            .items
            .iter()
            .position(|i| matches!(i, Item::User(t) if t.as_ref() == "吾輩は猫であ？"))
            .expect("の掌に載せられてぷうわ")
    });
    ui(cx, window, |window, cx| {
        window
            .within(("pane", right as usize))
            .click(("ai-waiting-parallel", ix), cx)
    });
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let conv = cx.update(|cx| guest.read(cx).chat_id().to_owned());
    assert_eq!(read(cx, |s| s.parallel[0].origin().to_owned()), conv);
    assert!(cx.update(|cx| {
        let g = guest.read(cx);
        g.queued.is_empty() && g.busy && g.pending.is_some()
    }));
    let threads = read(cx, |s| s.threads.clone());
    assert_eq!(threads.len(), 1);
    assert_eq!(
        threads[0].of,
        ai::ThreadOf {
            chat: conv.clone(),
            at: ix,
            root: None,
        }
    );
    assert!(cx.update(|cx| guest
        .read(cx)
        .items
        .iter()
        .all(|i| !matches!(i, Item::Thread(_)))));

    world.routes.lock().unwrap().push_back("CONTINUE".into());
    say_in(cx, window, right, &pane, "期限は明日にして");
    wait_guest(cx, &guest, "感じがあったば", |s| s.queued.len() == 1);
    world.say_back("明日にしました。");
    say_in(cx, window, right, &pane, "↑別スレッドで");
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 2 && s.parallel.iter().all(|p| p.done)
    });
    assert!(cx.update(|cx| guest.read(cx).queued.is_empty()));
    assert_eq!(
        read(cx, |s| s.parallel[1].title.to_string()),
        "期限は明日にして"
    );
    let sent: Vec<String> = world
        .sent
        .lock()
        .unwrap()
        .iter()
        .map(|b| b.to_string())
        .collect();
    assert!(sent.iter().all(|b| !b.contains("別スレッドで")));

    world.say_back("は時々我々を捕えて。");
    ui(cx, window, |window, cx| {
        window.within(("pane", right as usize)).click("ai-deny", cx)
    });
    wait_guest(cx, &guest, "生れたかと", |s| !s.busy);
    world.say_back("そうだこの。");
    say_in(cx, window, right, &pane, "2 る吾輩はこ");
    wait_guest(cx, &guest, "生れたかと", |s| {
        !s.busy
            && matches!(s.items.last(), Some(Item::Assistant(t)) if t.as_ref() == "そうだこの。")
    });
    let last = world.sent.lock().unwrap().last().unwrap().to_string();
    assert!(
        !last.contains("ぷうわ 200 した所。") && !last.contains("明日にしました。"),
        "{last}"
    );
    assert_eq!(read(cx, |s| s.threads.len()), 2);
    cx.update(ai::kill_all);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_pane_bot_takes_its_parallel_chat_back_as_a_follow_up(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let bots = three_bots(&mut store);
    let one = store
        .create_task(None, &TaskDraft::titled("それは"))
        .unwrap()
        .id;
    let world = start_with(cx, store, bots);
    let a = world.a.id.clone();
    let _main = open(cx);
    let (window, right, pane, guest) = bot_in_right_pane(cx, &a);
    world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
    say_in(cx, window, right, &pane, "聞くとそれは書");
    wait_guest(cx, &guest, "しその当時", |s| {
        s.busy && s.pending.is_some()
    });

    world.hang_gh();
    world.routes.lock().unwrap().push_back("NEW".into());
    say_in(
        cx,
        window,
        right,
        &pane,
        "https://github.com/example/repo/issues/1 ばかりで",
    );
    wait(cx, "じがあったばかり", |s| s.parallel.len() == 1);
    let running = read(cx, |s| s.parallel[0].session.clone());
    assert!(read(cx, |s| s.parallel[0].movable()));
    assert!(cx.update(|cx| guest.read(cx).queued.is_empty()));

    ui(cx, window, |window, cx| {
        window
            .within(("pane", right as usize))
            .click(("ai-parallel-continue", 0usize), cx)
    });
    assert!(
        read(cx, |s| s.parallel.is_empty() && s.queued.is_empty()),
        "りである吾輩は猫である"
    );
    let queued = cx.update(|cx| {
        guest
            .read(cx)
            .queued
            .iter()
            .map(|q| q.text.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(
        queued,
        ["https://github.com/example/repo/issues/1 ばかりで"]
    );
    assert!(cx.update(|cx| !running.read(cx).busy), "なかったただ彼の掌");
    cx.update(ai::kill_all);
    cx.run_until_parked();
}

fn sends_a_waiting_follow_up_to_parallel_here(cx: &mut TestAppContext, spot: Spot) {
    let (dir, path, mut store) = file_store();
    let bots = three_bots(&mut store);
    let one = store
        .create_task(None, &TaskDraft::titled("それは"))
        .unwrap()
        .id;
    let mut world = start_with(cx, store, bots);
    world.db = Some((dir, path));
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let talking = |cx: &mut TestAppContext, f: &dyn Fn(&Session) -> bool| {
        for _ in 0..1500 {
            cx.run_until_parked();
            if on.update(|cx| f(talk.read(cx))) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
    say_here(cx, &here, "聞くとそれは書");
    assert!(
        talking(cx, &|s| s.busy && s.pending.is_some()),
        "{spot:?}: しその当時"
    );

    let shown = |_: &mut TestAppContext, text: &str| {
        on.update(|cx| {
            talk.read(cx)
                .items
                .iter()
                .position(|i| matches!(i, Item::User(t) if t.as_ref() == text))
        })
    };
    world.routes.lock().unwrap().push_back("CONTINUE".into());
    say_here(cx, &here, "吾輩は猫であ？");
    let ix = shown(cx, "吾輩は猫であ？").expect("の掌に載せられてぷうわ");
    assert!(
        talking(cx, &|s| s.queued.len() == 1),
        "{spot:?}: 感じがあったば"
    );
    assert!(
        found_here(cx, &here, ("ai-waiting-parallel", ix)),
        "{spot:?}: している吾輩はここで始めて人間と"
    );
    assert!(
        !found_here(cx, &here, ("ai-queued", 0usize)),
        "{spot:?}: は時々我々を捕えて煮て食うという"
    );
    world.say_back("ぷうわ 200 した所。");
    click_here(cx, &here, ("ai-waiting-parallel", ix));
    wait(cx, "ワした感じがあった", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    wait_for_the_last_reply_here(cx, &here, ix);
    assert!(
        found_here(cx, &here, ("ai-thread-chip", ix)),
        "{spot:?}: 種族であったそうだこの書生という"
    );
    assert!(
        !found_here(cx, &here, ("ai-sent-parallel", ix)),
        "{spot:?}: 種族であったそうだこの書生という"
    );
    assert!(
        talking(cx, &|s| s.busy
            && s.pending.is_some()
            && s.queued.is_empty()
            && s.items.iter().all(|i| !matches!(i, Item::Thread(_)))),
        "{spot:?}: もなかったから別段、は何だかフワフワした感じが"
    );

    world.hang_gh();
    world.routes.lock().unwrap().push_back("NEW".into());
    let link = "https://github.com/example/repo/issues/1 ばかりで";
    say_here(cx, &here, link);
    wait(cx, "じがあったばかり", |s| s.parallel.len() == 2);
    let ix = shown(cx, link).expect("の掌に載せられてぷうわ");
    assert!(
        found_here(cx, &here, ("ai-sent-continue", ix)),
        "{spot:?}: を見たしかもあとで聞く"
    );
    click_here(cx, &here, ("ai-sent-continue", ix));
    assert!(
        talking(cx, &|s| s.queued.iter().map(|q| q.text.as_str()).eq([link])),
        "{spot:?}: この会話の続きに戻る"
    );
    assert!(
        found_here(cx, &here, ("ai-waiting-cancel", ix)),
        "{spot:?}: 名前はまだ無、暗いじめじめした所"
    );
    assert_eq!(shown(cx, link), Some(ix), "{spot:?}: 会話には 1 悪な種族で");
    assert_eq!(read(cx, |s| s.parallel.len()), 1, "{spot:?}");
    cx.update(ai::kill_all);
    cx.run_until_parked();
}
every_place!(
    every_place_sends_a_waiting_follow_up_to_parallel_here,
    sends_a_waiting_follow_up_to_parallel_here
);

fn keeps_a_waiting_message_below_the_reply_being_written_here(cx: &mut TestAppContext, spot: Spot) {
    let (dir, path, mut store) = file_store();
    let bots = three_bots(&mut store);
    let one = store
        .create_task(None, &TaskDraft::titled("それは"))
        .unwrap()
        .id;
    let mut world = start_with(cx, store, bots);
    world.db = Some((dir, path));
    let here = place(cx, &world, spot, &world.a.id.clone());
    let mut on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let talking = |cx: &mut TestAppContext, on: &TestAppContext, f: &dyn Fn(&Session) -> bool| {
        for _ in 0..1500 {
            cx.run_until_parked();
            if on.update(|cx| f(talk.read(cx))) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    let said = |on: &TestAppContext| {
        on.update(|cx| {
            talk.read(cx)
                .items
                .iter()
                .position(|i| matches!(i, Item::User(t) if t.as_ref() == "吾輩は猫であ"))
        })
    };
    world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
    say_here(cx, &here, "聞くとそれは書");
    assert!(
        talking(cx, &on, &|s| s.busy && s.pending.is_some()),
        "{spot:?}"
    );
    world.routes.lock().unwrap().push_back("CONTINUE".into());
    say_here(cx, &here, "吾輩は猫であ");
    assert!(talking(cx, &on, &|s| s.queued.len() == 1), "{spot:?}");
    on.update(|cx| {
        talk.update(cx, |s, cx| {
            s.streaming = Some("名前はまだ無い。".into());
            cx.emit(ai::TextChanged);
        })
    });
    frame_at(&mut on, here.window);
    let ix = said(&on).expect("q7xk2mvp");
    let writing = bounds_here(cx, &here, "ai-streaming");
    let waiting = bounds_here(cx, &here, ("ai-user", ix));
    assert!(
        writing.bottom() <= waiting.top(),
        "{spot:?}: {writing:?} {waiting:?}"
    );

    world.say_back("ぷうわ");
    click_here(cx, &here, "ai-allow");
    assert!(
        talking(cx, &on, &|s| !s.busy && s.queued.is_empty()),
        "{spot:?}"
    );
    let ix = said(&on).expect("t4hz9w");
    let tool = on.update(|cx| {
        talk.read(cx)
            .items
            .iter()
            .position(|i| matches!(i, Item::Tool { .. }))
    });
    assert!(
        tool.is_some_and(|tool| tool < ix),
        "{spot:?}: {tool:?} {ix}"
    );
    let read = bounds_here(cx, &here, ("ai-user", ix));
    let reply = bounds_here(cx, &here, ("ai-assistant", ix + 1));
    assert!(read.bottom() <= reply.top(), "{spot:?}: {read:?} {reply:?}");
}
every_place!(
    every_place_keeps_a_waiting_message_below_the_reply_being_written,
    keeps_a_waiting_message_below_the_reply_being_written_here
);

fn send_now_here(cx: &mut TestAppContext, here: &Here, text: &str) {
    let cx = &mut here.cx(cx);
    let chat = here.chat.clone();
    ui(cx, here.window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx));
        if !text.is_empty() {
            type_text(window, text, cx);
        }
    });
    cx.simulate_keystrokes(here.window, "secondary-enter");
}

fn sends_now_over_a_running_bot_here(cx: &mut TestAppContext, spot: Spot) {
    let (dir, path, mut store) = file_store();
    let bots = three_bots(&mut store);
    let one = store
        .create_task(None, &TaskDraft::titled("それは"))
        .unwrap()
        .id;
    let mut world = start_with(cx, store, bots);
    world.db = Some((dir, path));
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let talking = |cx: &mut TestAppContext, f: &dyn Fn(&Session) -> bool| {
        for _ in 0..1500 {
            cx.run_until_parked();
            if on.update(|cx| f(talk.read(cx))) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    let shown = |text: &str| {
        on.update(|cx| {
            talk.read(cx)
                .items
                .iter()
                .position(|i| matches!(i, Item::User(t) if t.as_ref() == text))
        })
    };
    let answered = |text: &'static str| {
        move |s: &Session| {
            s.items
                .iter()
                .any(|i| matches!(i, Item::Assistant(t) if t.as_ref() == text))
        }
    };
    let stops = |s: &Session| {
        s.items
            .iter()
            .filter(|i| matches!(i, Item::Notice(t) if ai::stopped_parts(t).is_some()))
            .count()
    };
    let sent_with = |text: &str| {
        world
            .sent
            .lock()
            .unwrap()
            .iter()
            .filter(|body| body["messages"].to_string().contains(text))
            .count()
    };
    let wait_asking = |cx: &mut TestAppContext, said: &str| {
        world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
        say_here(cx, &here, said);
        assert!(
            talking(cx, &|s| s.busy && s.pending.is_some()),
            "{spot:?}: {said}"
        );
    };

    wait_asking(cx, "聞くとそれは書");
    world.routes.lock().unwrap().push_back("CONTINUE".into());
    say_here(cx, &here, "吾輩は猫であ");
    assert!(
        talking(cx, &|s| s.queued.len() == 1),
        "{spot:?}: 感じがあったば"
    );
    let ix = shown("吾輩は猫であ").expect("の掌に載せられて");
    assert!(
        found_here(cx, &here, ("ai-waiting-now", ix)),
        "{spot:?}: している吾輩はここで始めて"
    );
    world.say_back("ぷうわ");
    click_here(cx, &here, ("ai-waiting-now", ix));
    assert!(
        talking(cx, &|s| !s.busy
            && answered("ぷうわ")(s)
            && s.queued.is_empty()
            && stops(s) == 0
            && s.pending.is_none()),
        "{spot:?}: 種族であったそうだ"
    );
    assert_eq!(sent_with("吾輩は猫であ"), 1, "{spot:?}");
    assert!(
        !found_here(cx, &here, ("ai-waiting", ix)),
        "{spot:?}: もなかったから別段"
    );

    wait_asking(cx, "書生という人間");
    world.routes.lock().unwrap().push_back("CONTINUE".into());
    say_here(cx, &here, "名前はまだ無");
    assert!(
        talking(cx, &|s| s.queued.len() == 1),
        "{spot:?}: じがあったばかり"
    );
    world.say_back("ーニャー");
    world.say_back("スーと持ち上げ");
    send_now_here(cx, &here, "どこで生れたか");
    assert!(
        talking(cx, &|s| !s.busy
            && answered("ーニャー")(s)
            && answered("スーと持ち上げ")(s)
            && s.queued.is_empty()
            && stops(s) == 0),
        "{spot:?}: 当時は何という"
    );
    let said = shown("どこで生れたか").expect("とんと見当がつかぬ");
    let waited = shown("名前はまだ無").expect("とんと見当がつかぬ");
    let reply = |text: &str| {
        on.update(|cx| {
            talk.read(cx)
                .items
                .iter()
                .position(|i| matches!(i, Item::Assistant(t) if t.as_ref() == text))
        })
        .expect("返事")
    };
    let order = [said, reply("ーニャー"), waited, reply("スーと持ち上げ")];
    assert!(order.is_sorted(), "{spot:?}: {order:?}");
    assert_eq!(sent_with("どこで生れたか"), 2, "{spot:?}");
    assert_eq!(sent_with("名前はまだ無"), 1, "{spot:?}");
    assert_eq!(typed_here(cx, &here), "", "{spot:?}");

    wait_asking(cx, "ニャーニャー泣");
    world.routes.lock().unwrap().push_back("CONTINUE".into());
    say_here(cx, &here, "ていた事だけは");
    assert!(
        talking(cx, &|s| s.queued.len() == 1),
        "{spot:?}: 記憶している"
    );
    world.say_back("始めて人間");
    send_now_here(cx, &here, "");
    assert!(
        talking(cx, &|s| !s.busy
            && answered("始めて人間")(s)
            && s.queued.is_empty()
            && stops(s) == 0),
        "{spot:?}: ものを見た"
    );
    assert_eq!(sent_with("ていた事だけは"), 1, "{spot:?}");
    cx.update(ai::kill_all);
    cx.run_until_parked();
}
every_place!(
    every_place_sends_now_over_a_running_bot,
    sends_now_over_a_running_bot_here
);

#[cfg(unix)]
fn talks_while_an_agent_runs_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let dir = tempfile::tempdir().unwrap();
    let (fake, gate) = (dir.path().join("agy"), dir.path().join("gate"));
    executable::write(&fake, format!(
            "#!/bin/sh\ncat > /dev/null\n\
             {held}\n\
             echo '{{\"event\":\"result\",\"result\":{{\"conversation_id\":\"q7xk2mvp\",\"status\":\"SUCCESS\",\"response\":\"ーニャー\"}}}}'\n",
            held = until_made(&format!("'{}'", gate.display()), dir.path())
        ));
    let program = fake.to_string_lossy().into_owned();
    let owner = match spot {
        Spot::WindowPane | Spot::MainPane => cx.update(|cx| here.chat.read(cx).session().clone()),
        _ => session(cx),
    };
    cx.update(|cx| owner.update(cx, |s, _| s.agent_program = Some(program.clone())));
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let talking = |cx: &mut TestAppContext, f: &dyn Fn(&Session) -> bool| {
        for _ in 0..1500 {
            cx.run_until_parked();
            if on.update(|cx| f(talk.read(cx))) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    let answered = |text: &'static str| {
        move |s: &Session| {
            s.items
                .iter()
                .any(|i| matches!(i, Item::Assistant(t) if t.as_ref() == text))
        }
    };
    let work = dir.path().to_string_lossy().into_owned();
    world.reply(tool_reply(
        "t1",
        "run_agent",
        json!({"agent": "agy", "prompt": "それは", "dir": work}),
    ));
    say_here(cx, &here, "吾輩は猫");
    assert!(
        talking(cx, &|s| s.pending.is_some()),
        "{spot:?}: どこで生れたか"
    );
    click_here(cx, &here, "ai-allow");
    assert!(
        talking(cx, &|s| s.agents_running()),
        "{spot:?}: 当時は何という"
    );

    world.routes.lock().unwrap().push_back("CONTINUE".into());
    world.say_back("その当時は何という考もなかった");
    say_here(cx, &here, "書生という人間");
    assert!(
        talking(cx, &|s| answered("その当時は何という考もなかった")(s)
            && s.busy
            && s.queued.is_empty()
            && s.agents_running()),
        "{spot:?}: 続きに bot 間中で一"
    );

    world.say_back("スーと持ち上げられた");
    std::fs::write(&gate, "").unwrap();
    assert!(
        talking(cx, &|s| !s.busy && answered("スーと持ち上げられた")(s)),
        "{spot:?}: 見たしかもあとで聞くと"
    );
    assert!(!on.update(|cx| talk.read(cx).agents_running()), "{spot:?}");
    let last = world.sent.lock().unwrap().last().unwrap()["messages"].to_string();
    assert!(
        last.contains("Antigravity に頼んだ作業が終わりました。") && last.contains("ーニャー"),
        "{spot:?}: {last}"
    );
    assert_eq!(world.sent_count(), 3, "{spot:?}: 吾輩はここで始めて");
}
#[cfg(unix)]
every_place!(
    every_place_talks_while_an_agent_runs_here,
    talks_while_an_agent_runs_here
);

#[cfg(unix)]
fn shows_the_jobs_of_the_agents_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let draft = TaskDraft::titled("k3vd9wqa");
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    let here = place(cx, &world, spot, &world.a.id.clone());
    let dir = tempfile::tempdir().unwrap();
    let (fake, gate) = (dir.path().join("claude"), dir.path().join("gate"));
    let script = format!(
        "#!/bin/sh\ncat > /dev/null\n{}\necho q7xk2mvp\n",
        until_made(&format!("'{}'", gate.display()), dir.path())
    );
    executable::write(&fake, script);
    let program = fake.to_string_lossy().into_owned();
    let owner = match spot {
        Spot::WindowPane | Spot::MainPane => cx.update(|cx| here.chat.read(cx).session().clone()),
        _ => session(cx),
    };
    cx.update(|cx| owner.update(cx, |s, _| s.agent_program = Some(program)));
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let job = |cx: &mut TestAppContext, wanted: ai::JobState| {
        for _ in 0..1500 {
            cx.run_until_parked();
            let at = on.update(|cx| {
                talk.read(cx).items.iter().position(|item| match item {
                    Item::Agents(batch) => batch.jobs[0].state == wanted,
                    _ => false,
                })
            });
            if let Some(at) = at {
                return at;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{spot:?}: {wanted:?}");
    };
    let work = dir.path().to_string_lossy().into_owned();
    world.reply(tool_reply(
        "t1",
        "run_agents",
        json!({"agent": "claude", "dir": work, "jobs": [
            {"title": "吾輩は猫である。", "prompt": "名前はまだ無い。", "task_id": task},
        ]}),
    ));
    world.say_back("名前はまだ無い。");
    say_here(cx, &here, "吾輩は猫である。");
    for _ in 0..1500 {
        cx.run_until_parked();
        if on.update(|cx| talk.read(cx).pending.is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    click_here(cx, &here, "ai-allow");
    let running = job(cx, ai::JobState::Running);
    assert!(found_here(cx, &here, ("ai-agents", running)), "{spot:?}");
    std::fs::write(&gate, "").unwrap();
    let done = job(cx, ai::JobState::Done);
    assert_eq!(done, running, "{spot:?}");
    assert!(found_here(cx, &here, ("ai-agents", done)), "{spot:?}");
    wait_here(cx, &here, "吾輩は猫である。");
}
#[cfg(unix)]
every_place!(
    every_place_shows_the_jobs_of_the_agents_here,
    shows_the_jobs_of_the_agents_here
);

fn attaches_a_pasted_comment_link_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_arrange(false, cx)));
    let comment = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let task = db.store.add_task_in(None, "食うという話で").unwrap();
            db.store
                .add_comment(&task.id, None, "会場はwybqrlivにした")
                .unwrap()
        })
    });
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.say_back("という考も");
    let link = malakt_core::commentlink::url(&comment.id);
    say_here(cx, &here, &format!("{link} これで進めて"));
    wait_here(cx, &here, "生れたかと");
    let items = here
        .cx(cx)
        .update(|cx| here.chat.read(cx).session().read(cx).items.clone());
    match &items[0] {
        Item::Refs(refs) => {
            assert_eq!(refs.len(), 1, "{spot:?}");
            assert_eq!(refs[0].kind, ai::RefKind::Comment, "{spot:?}");
            assert_eq!(refs[0].id, comment.id, "{spot:?}");
        }
        other => panic!("{spot:?}: うという話であるしかしその当: {other:?}"),
    }
    assert_eq!(items[1], Item::User("これで進めて".into()), "{spot:?}");
    let sent = world.sent.lock().unwrap().last().unwrap().clone();
    let message = sent["messages"].to_string();
    assert!(
        message.contains("[添えたコメント「会場はwybqrlivにした」]"),
        "{spot:?}: {message}"
    );
    assert!(message.contains("食うという話で"), "{spot:?}: {message}");
}
every_place!(
    every_place_attaches_a_pasted_comment_link_here,
    attaches_a_pasted_comment_link_here
);

const MARKDOWN_REPLY: &str = "## (2) つかぬ何でも薄、た所でニャーニ

**でも**

- しその当時 #5193「v4n8tq2c」ーニャー泣いていた事。https://github.com/e/x/issues/5193を見てください。
- 2024-05-29T08:13:37Z に載せられてぷ。";

fn assert_copied_as_written(copied: &str, source: &str, what: &str) {
    let (head, last) = source.rsplit_once('\n').unwrap();
    let rest = copied
        .strip_prefix(head)
        .unwrap_or_else(|| panic!("{what}: れてぷうわりと浮いた時: {copied:?}"));
    let rest = rest
        .strip_prefix('\n')
        .unwrap_or_else(|| panic!("{what}: {copied:?}"));
    assert!(
        rest.len() > 4 && last.starts_with(rest),
        "{what}: 猫である名前はまだ無い: {copied:?}"
    );
}

fn copies_markdown_as_written_here(cx: &mut TestAppContext, spot: Spot) {
    use gpui_kit::test::{TestEventExt, TestQueryExt};
    use gpui_kit::{Modifiers, MouseButton, VisualTestContext};
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    world.say_back(MARKDOWN_REPLY);
    say_here(cx, &here, "うわり");
    wait_here(cx, &here, "生れたかと");
    let mut bounds = None;
    ui(cx, here.window, |window, _| {
        let id = ("ai-assistant", 1usize);
        bounds = Some(match here.pane {
            Some(pane) => window.within(("pane", pane as usize)).find(id).bounds(),
            None => window.find(id).bounds(),
        })
    });
    let b = bounds.unwrap();
    let (from, to) = (
        gpui_kit::point(b.left() + px(17.), b.top() + px(20.)),
        gpui_kit::point(b.left() + px(120.), b.bottom() - px(24.)),
    );
    let drag = |cx: &mut TestAppContext| {
        let mut v = VisualTestContext::from_window(here.window, cx);
        v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
        v.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
        v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
        ui(cx, here.window, |_, _| {});
    };
    let clipboard =
        |cx: &mut TestAppContext| cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));

    drag(cx);
    ui(cx, here.window, |window, cx| {
        window.press("secondary-c", cx)
    });
    let copied = clipboard(cx).unwrap_or_default();
    assert_copied_as_written(&copied, MARKDOWN_REPLY, &format!("{spot:?}"));

    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into())));
    drag(cx);
    let mut v = VisualTestContext::from_window(here.window, cx);
    v.simulate_mouse_down(to, MouseButton::Right, Modifiers::default());
    v.simulate_mouse_up(to, MouseButton::Right, Modifiers::default());
    v.run_until_parked();
    ui(cx, here.window, |window, cx| {
        let center = window.find_by_label("選択をコピー").bounds().center();
        window.pointer_move(center, None, cx);
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
    });
    assert_eq!(clipboard(cx), Some(copied), "{spot:?}");
}
every_place!(
    every_place_copies_markdown_as_written,
    copies_markdown_as_written_here
);

fn copies_a_part_of_one_element_without_its_marks_here(cx: &mut TestAppContext, spot: Spot) {
    use gpui_kit::{
        Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, VisualTestContext,
    };
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    world.say_back("**zr4wh8tn**\n\n```\nq7xk2mvp\n```");
    say_here(cx, &here, "うわり");
    wait_here(cx, &here, "q7xk2mvp");
    let mut found = None;
    ui(cx, here.window, |window, _| {
        let reply = ("ai-assistant", 1usize);
        found = Some(match here.pane {
            Some(pane) => {
                let pane = window.within(("pane", pane as usize));
                (pane.find(reply).bounds(), pane.find("code-copy").bounds())
            }
            None => (
                window.find(reply).bounds(),
                window.find("code-copy").bounds(),
            ),
        })
    });
    let (reply, button) = found.unwrap();
    let bold = gpui_kit::point(reply.left() + px(30.), reply.top() + px(14.));
    let code = gpui_kit::point(reply.left() + px(40.), button.top() + px(40.));
    let copy = |cx: &mut TestAppContext| {
        ui(cx, here.window, |window, cx| {
            window.press("secondary-c", cx)
        });
        cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
            .unwrap_or_default()
    };
    let double_click = |cx: &mut TestAppContext, at: Point<Pixels>| {
        let mut v = VisualTestContext::from_window(here.window, cx);
        v.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 2,
            first_mouse: false,
        });
        v.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: 2,
        });
        v.run_until_parked();
        ui(cx, here.window, |_, _| {});
    };

    double_click(cx, code);
    assert_eq!(copy(cx), "q7xk2mvp", "{spot:?}");
    double_click(cx, bold);
    assert_eq!(copy(cx), "**zr4wh8tn**", "{spot:?}");

    let mut v = VisualTestContext::from_window(here.window, cx);
    v.simulate_mouse_down(bold, MouseButton::Left, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    v.simulate_mouse_move(code, MouseButton::Left, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    v.simulate_mouse_up(code, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    ui(cx, here.window, |_, _| {});
    let copied = copy(cx);
    assert!(
        copied.contains("**") && copied.contains("```\n"),
        "{spot:?}: {copied:?}"
    );
}
every_place!(
    every_place_copies_a_part_of_one_element_without_its_marks,
    copies_a_part_of_one_element_without_its_marks_here
);

fn opens_a_link_from_its_menu_over_a_selection_here(cx: &mut TestAppContext, spot: Spot) {
    use gpui_kit::test::{TestEventExt, TestQueryExt};
    use gpui_kit::{Modifiers, MouseButton, VisualTestContext};
    let world = start(cx);
    let mut owner = cx.clone();
    let here = place(cx, &world, spot, &world.first.id.clone());
    let mut on = here.cx(cx);
    let cx = &mut on;
    let url = "https://ij8nrifm.example/q7xk2mvp";
    world.say_back(&format!(
        "[たから別段種族であった]({url}) そうだこの書生というのは時々我々を捕"
    ));
    say_here(cx, &here, "うわり");
    wait_here(cx, &here, "そうだこの書生");
    let reply = |cx: &mut TestAppContext| {
        let mut bounds = None;
        ui(cx, here.window, |window, _| {
            let id = ("ai-assistant", 1usize);
            bounds = Some(match here.pane {
                Some(pane) => window.within(("pane", pane as usize)).find(id).bounds(),
                None => window.find(id).bounds(),
            })
        });
        bounds.unwrap()
    };
    let b = reply(cx);
    let (from, to) = (
        gpui_kit::point(b.left() + px(17.), b.top() + px(20.)),
        gpui_kit::point(b.left() + px(120.), b.top() + px(20.)),
    );
    let mut v = VisualTestContext::from_window(here.window, cx);
    v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    v.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    ui(cx, here.window, |_, _| {});
    let mut picked = String::new();
    ui(cx, here.window, |window, cx| {
        picked = gpui_kit::base::TextSelection::selected_text(window, cx)
    });
    assert!(!picked.trim().is_empty(), "{spot:?}");

    let right_click = |cx: &mut TestAppContext| {
        let b = reply(cx);
        let at = gpui_kit::point(b.left() + px(60.), b.top() + px(20.));
        let mut v = VisualTestContext::from_window(here.window, cx);
        v.simulate_mouse_move(at, None, Modifiers::default());
        v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };
    let pick = |cx: &mut TestAppContext, label: &str| {
        ui(cx, here.window, |window, cx| {
            let center = window.find_by_label(label).bounds().center();
            window.pointer_move(center, None, cx);
            window.pointer_down(center, MouseButton::Left, cx);
            window.pointer_up(center, MouseButton::Left, cx);
        });
    };
    right_click(cx);
    ui(cx, here.window, |window, _| {
        for label in [
            "リンクを開く",
            "リンクを新しいタブで開く",
            "リンクを新しいウィンドウで開く",
            "ブラウザで開く",
            "リンクをコピー",
        ] {
            assert!(
                window.try_find_by_label(label).is_some(),
                "{spot:?}: {label}"
            );
        }
        assert!(
            window.try_find_by_label("回答をコピー").is_none(),
            "{spot:?}"
        );
    });
    pick(cx, "選択をコピー");
    assert_eq!(
        cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text())),
        Some(malakt_core::markdown::copied(picked.trim())),
        "{spot:?}"
    );

    let pages = |owner: &mut TestAppContext, popup: bool| {
        owner.update(|cx| {
            malakt_mahoz::term::shared(cx)
                .read(cx)
                .pages
                .iter()
                .filter(|p| p.popup == popup && p.url == url)
                .count()
        })
    };
    let settle = |cx: &mut TestAppContext, owner: &mut TestAppContext| {
        for _ in 0..4 {
            cx.run_until_parked();
            owner.run_until_parked();
        }
    };
    right_click(cx);
    pick(cx, "リンクを新しいタブで開く");
    settle(cx, &mut owner);
    right_click(cx);
    pick(cx, "リンクを新しいタブで開く");
    settle(cx, &mut owner);
    assert_eq!(pages(&mut owner, false), 2, "{spot:?}");
    right_click(cx);
    pick(cx, "リンクを開く");
    settle(cx, &mut owner);
    assert_eq!(pages(&mut owner, false), 2, "{spot:?}");

    let before = cx.update(|cx| cx.windows());
    right_click(cx);
    pick(cx, "リンクを新しいウィンドウで開く");
    settle(cx, &mut owner);
    assert_eq!(pages(&mut owner, true), 1, "{spot:?}");
    let opened = cx
        .update(|cx| cx.windows())
        .into_iter()
        .filter(|w| !before.contains(w))
        .count();
    assert_eq!(opened, 1, "{spot:?}");
}
every_place!(
    every_place_opens_a_link_from_its_menu_over_a_selection,
    opens_a_link_from_its_menu_over_a_selection_here
);

fn opens_a_link_outside_the_browser_from_its_menu_here(cx: &mut TestAppContext, spot: Spot) {
    use gpui_kit::test::{TestEventExt, TestQueryExt};
    use gpui_kit::{Modifiers, MouseButton, VisualTestContext};
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let mut on = here.cx(cx);
    let cx = &mut on;
    let url = "mailto:q7xk2mvp@ij8nrifm.example";
    world.say_back(&format!(
        "[たから別段種族であった]({url}) そうだこの書生というのは時々我々を捕"
    ));
    say_here(cx, &here, "うわり");
    wait_here(cx, &here, "そうだこの書生");
    let right_click = |cx: &mut TestAppContext| {
        let mut bounds = None;
        ui(cx, here.window, |window, _| {
            let id = ("ai-assistant", 1usize);
            bounds = Some(match here.pane {
                Some(pane) => window.within(("pane", pane as usize)).find(id).bounds(),
                None => window.find(id).bounds(),
            })
        });
        let b = bounds.unwrap();
        let at = gpui_kit::point(b.left() + px(60.), b.top() + px(20.));
        let mut v = VisualTestContext::from_window(here.window, cx);
        v.simulate_mouse_move(at, None, Modifiers::default());
        v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };
    let pick = |cx: &mut TestAppContext, label: &str| {
        ui(cx, here.window, |window, cx| {
            let center = window.find_by_label(label).bounds().center();
            window.pointer_move(center, None, cx);
            window.pointer_down(center, MouseButton::Left, cx);
            window.pointer_up(center, MouseButton::Left, cx);
        });
    };
    right_click(cx);
    ui(cx, here.window, |window, _| {
        assert!(
            window.try_find_by_label("リンクを開く").is_some(),
            "{spot:?}"
        );
        assert!(
            window.try_find_by_label("リンクをコピー").is_some(),
            "{spot:?}"
        );
        for label in [
            "リンクを新しいタブで開く",
            "リンクを新しいウィンドウで開く",
            "回答をコピー",
        ] {
            assert!(
                window.try_find_by_label(label).is_none(),
                "{spot:?}: {label}"
            );
        }
    });
    pick(cx, "リンクをコピー");
    assert_eq!(
        cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text()))
            .as_deref(),
        Some(url),
        "{spot:?}"
    );
    right_click(cx);
    pick(cx, "リンクを開く");
    assert_eq!(cx.opened_url().as_deref(), Some(url), "{spot:?}");
}
every_place!(
    every_place_opens_a_link_outside_the_browser_from_its_menu,
    opens_a_link_outside_the_browser_from_its_menu_here
);

fn opens_an_attachment_link_in_a_tab_here(cx: &mut TestAppContext, spot: Spot) {
    use gpui_kit::test::{TestEventExt, TestQueryExt};
    use gpui_kit::{Modifiers, MouseButton, VisualTestContext};
    let world = start(cx);
    let pdf = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let task = db
                .store
                .create_task(None, &TaskDraft::titled("じめした所で"))
                .unwrap();
            let pdf = db
                .store
                .add_attachment(&task.id, None, "q7xk2mvp.pdf", b"%PDF-1.4 q7xk2mvp")
                .unwrap();
            cx.notify();
            pdf
        })
    });
    let mut owner = cx.clone();
    let here = place(cx, &world, spot, &world.first.id.clone());
    let mut on = here.cx(cx);
    let cx = &mut on;
    let url = malakt_mahoz::attachment_page::page_url(&pdf.id, &pdf.name);
    world.say_back(&format!(
        "[たから別段種族であった]({}) そうだこの書生というのは時々我々を捕",
        malakt_core::attachmentlink::url(&pdf.id)
    ));
    say_here(cx, &here, "うわり");
    wait_here(cx, &here, "そうだこの書生");
    let right_click = |cx: &mut TestAppContext| {
        let mut bounds = None;
        ui(cx, here.window, |window, _| {
            let id = ("ai-assistant", 1usize);
            bounds = Some(match here.pane {
                Some(pane) => window.within(("pane", pane as usize)).find(id).bounds(),
                None => window.find(id).bounds(),
            })
        });
        let b = bounds.unwrap();
        let at = gpui_kit::point(b.left() + px(60.), b.top() + px(20.));
        let mut v = VisualTestContext::from_window(here.window, cx);
        v.simulate_mouse_move(at, None, Modifiers::default());
        v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };
    let pick = |cx: &mut TestAppContext, label: &str| {
        ui(cx, here.window, |window, cx| {
            let center = window.find_by_label(label).bounds().center();
            window.pointer_move(center, None, cx);
            window.pointer_down(center, MouseButton::Left, cx);
            window.pointer_up(center, MouseButton::Left, cx);
        });
    };
    right_click(cx);
    ui(cx, here.window, |window, _| {
        for label in [
            "リンクを開く",
            "リンクを新しいタブで開く",
            "リンクを新しいウィンドウで開く",
            "アプリで開く",
            "リンクをコピー",
        ] {
            assert!(
                window.try_find_by_label(label).is_some(),
                "{spot:?}: {label}"
            );
        }
        assert!(
            window.try_find_by_label("ブラウザで開く").is_none(),
            "{spot:?}"
        );
    });
    pick(cx, "リンクを開く");
    let pages = |owner: &mut TestAppContext, popup: bool| {
        owner.update(|cx| {
            malakt_mahoz::term::shared(cx)
                .read(cx)
                .pages
                .iter()
                .filter(|p| p.popup == popup && p.url == url)
                .count()
        })
    };
    let settle = |cx: &mut TestAppContext, owner: &mut TestAppContext| {
        for _ in 0..4 {
            cx.run_until_parked();
            owner.run_until_parked();
        }
    };
    settle(cx, &mut owner);
    assert_eq!(pages(&mut owner, false), 1, "{spot:?}");
    right_click(cx);
    pick(cx, "リンクを開く");
    settle(cx, &mut owner);
    assert_eq!(pages(&mut owner, false), 1, "{spot:?}");
    right_click(cx);
    pick(cx, "リンクを新しいタブで開く");
    settle(cx, &mut owner);
    assert_eq!(pages(&mut owner, false), 2, "{spot:?}");
    right_click(cx);
    pick(cx, "リンクを新しいウィンドウで開く");
    settle(cx, &mut owner);
    assert_eq!(pages(&mut owner, true), 1, "{spot:?}");
}
every_place!(
    every_place_opens_an_attachment_link_in_a_tab,
    opens_an_attachment_link_in_a_tab_here
);

const CODE_REPLY: &str =
    "吾輩は猫である。\n\n```yaml\nq7xk2mvp: 1\nzr4w: 2\n```\n\n```\nh8tn3c\n```";

fn code_labels_here(cx: &mut TestAppContext, here: &Here) -> Vec<String> {
    let mut found = Vec::new();
    ui(cx, here.window, |window, _| {
        found = match here.pane {
            Some(pane) => window.within(("pane", pane as usize)).find_all("code-copy"),
            None => window.find_all("code-copy"),
        }
        .into_iter()
        .filter(|button| button.visible())
        .map(|button| button.label().unwrap_or_default().to_owned())
        .collect();
    });
    found
}

fn code_buttons_here(cx: &mut TestAppContext, here: &Here) -> Vec<Bounds<gpui_kit::Pixels>> {
    let mut found = Vec::new();
    look(cx, here.window, |window, _| {
        found = match here.pane {
            Some(pane) => window.within(("pane", pane as usize)).find_all("code-copy"),
            None => window.find_all("code-copy"),
        }
        .into_iter()
        .filter(|button| button.visible())
        .map(|button| button.bounds())
        .collect();
    });
    found
}

fn press_at(cx: &mut TestAppContext, window: AnyWindowHandle, bounds: Bounds<gpui_kit::Pixels>) {
    use gpui_kit::test::TestEventExt;
    ui(cx, window, |window, cx| {
        let center = bounds.center();
        window.pointer_move(center, None, cx);
        window.pointer_down(center, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(center, gpui_kit::MouseButton::Left, cx);
    });
}

fn clipboard(cx: &mut TestAppContext) -> Option<String> {
    cx.update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
}

fn copies_each_code_block_from_its_button_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    world.say_back(CODE_REPLY);
    say_here(cx, &here, "うわり");
    wait_here(cx, &here, "生れたかと");
    let buttons = code_buttons_here(cx, &here);
    assert_eq!(buttons.len(), 2, "{spot:?}");
    assert!(buttons[0].top() < buttons[1].top(), "{spot:?}");
    let mut lang = Vec::new();
    look(cx, here.window, |window, _| {
        lang = match here.pane {
            Some(pane) => window.within(("pane", pane as usize)).find_all("code-lang"),
            None => window.find_all("code-lang"),
        }
        .into_iter()
        .map(|name| name.bounds())
        .collect();
    });
    assert_eq!(lang.len(), 1, "{spot:?}");
    assert!(lang[0].right() < buttons[0].left(), "{spot:?}");
    assert!(lang[0].center().y > buttons[0].top(), "{spot:?}");
    assert!(lang[0].center().y < buttons[0].bottom(), "{spot:?}");
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(cx, here.window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, here.window, &format!("{spot:?} {choice:?}"));
    }
    let buttons = code_buttons_here(cx, &here);

    assert_eq!(
        code_labels_here(cx, &here),
        ["コピー", "コピー"],
        "{spot:?}"
    );
    press_at(cx, here.window, buttons[1]);
    assert_eq!(clipboard(cx).as_deref(), Some("h8tn3c"), "{spot:?}");
    assert_eq!(
        code_labels_here(cx, &here),
        ["コピー", "コピーしました"],
        "{spot:?}"
    );
    press_at(cx, here.window, buttons[0]);
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("q7xk2mvp: 1\nzr4w: 2"),
        "{spot:?}"
    );
    assert_eq!(code_buttons_here(cx, &here), buttons, "{spot:?}");

    cx.executor().advance_clock(Duration::from_millis(1300));
    cx.run_until_parked();
    assert_eq!(
        code_labels_here(cx, &here),
        ["コピー", "コピー"],
        "{spot:?}"
    );
    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into())));
    press_at(cx, here.window, buttons[1]);
    assert_eq!(clipboard(cx).as_deref(), Some("h8tn3c"), "{spot:?}");
}
every_place!(
    every_place_copies_each_code_block_from_its_button,
    copies_each_code_block_from_its_button_here
);

fn copies_a_code_block_still_being_written_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    world.say_back("名前はまだ無い");
    say_here(cx, &here, "どこで生れたか");
    wait_here(cx, &here, "生れたかと");
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    let stream = |cx: &mut TestAppContext, text: &str| {
        let text = text.to_owned();
        cx.update(|cx| {
            talk.update(cx, |s, cx| {
                s.streaming = Some(text);
                cx.emit(ai::TextChanged);
            })
        });
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        look(cx, here.window, |_, _| {});
    };

    stream(cx, "吾輩は猫である。\n\n```yaml\nq7xk2mvp: 1\nzr");
    let buttons = code_buttons_here(cx, &here);
    assert_eq!(buttons.len(), 1, "{spot:?}");
    press_at(cx, here.window, buttons[0]);
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("q7xk2mvp: 1\nzr"),
        "{spot:?}"
    );

    stream(
        cx,
        "吾輩は猫である。\n\n```yaml\nq7xk2mvp: 1\nzr4w: 2\n```\n\n名前",
    );
    assert_eq!(code_buttons_here(cx, &here), buttons, "{spot:?}");
    press_at(cx, here.window, buttons[0]);
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("q7xk2mvp: 1\nzr4w: 2"),
        "{spot:?}"
    );
}
every_place!(
    every_place_copies_a_code_block_still_being_written,
    copies_a_code_block_still_being_written_here
);

fn items_here(cx: &mut TestAppContext, here: &Here) -> usize {
    let cx = &mut here.cx(cx);
    cx.update(|cx| here.chat.read(cx).session().read(cx).items.len())
}

fn show_bot_here(cx: &mut TestAppContext, here: &Here, bot: &str) {
    let cx = &mut here.cx(cx);
    let chat = here.chat.clone();
    ui(cx, here.window, |_, cx| {
        chat.update(cx, |p, cx| p.show_bot(bot, cx))
    });
}

#[gpui_kit::test]
fn two_panes_with_the_same_bot_keep_their_own_chats(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    let left = bot_in_new_pane(cx, window, &view, &world.a.id);
    let right = bot_in_new_pane(cx, window, &view, &world.a.id);
    assert_ne!(left.pane, right.pane);
    assert_eq!(
        shown_here(cx, &left).1.as_deref(),
        Some(world.a.id.as_str())
    );
    assert_eq!(
        shown_here(cx, &right).1.as_deref(),
        Some(world.a.id.as_str())
    );

    world.say_back("q7xk2mvp");
    say_here(cx, &left, "も思わなか");
    wait_here(cx, &left, "も思わなか");
    assert!(items_here(cx, &left) > 0);
    assert_eq!(items_here(cx, &right), 0);
    assert_ne!(shown_here(cx, &left).0, shown_here(cx, &right).0);
}

#[gpui_kit::test]
fn switching_the_bot_in_one_pane_leaves_the_other_pane(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    let left = bot_in_new_pane(cx, window, &view, &world.a.id);
    let right = bot_in_new_pane(cx, window, &view, &world.a.id);

    show_bot_here(cx, &right, &world.b.id);
    assert_eq!(
        shown_here(cx, &left).1.as_deref(),
        Some(world.a.id.as_str())
    );
    assert_eq!(
        shown_here(cx, &right).1.as_deref(),
        Some(world.b.id.as_str())
    );

    show_bot_here(cx, &left, &world.first.id);
    assert_eq!(
        shown_here(cx, &left).1.as_deref(),
        Some(world.first.id.as_str())
    );
    assert_eq!(
        shown_here(cx, &right).1.as_deref(),
        Some(world.b.id.as_str())
    );
}

#[gpui_kit::test]
fn opening_a_saved_chat_in_one_pane_leaves_the_other_pane(cx: &mut TestAppContext) {
    let world = start(cx);
    let (a_chat, _) = two_saved_chats(cx, &world);
    let (window, view) = open(cx);
    let left = bot_in_new_pane(cx, window, &view, &world.a.id);
    let right = bot_in_new_pane(cx, window, &view, &world.a.id);
    let right_before = shown_here(cx, &right).0;

    let chat = left.chat.clone();
    ui(cx, window, |_, cx| {
        chat.update(cx, |p, cx| {
            p.show_chat(&a_chat, cx);
        })
    });
    assert_eq!(shown_here(cx, &left).0, a_chat);
    assert_eq!(shown_here(cx, &right).0, right_before);
    assert_ne!(shown_here(cx, &right).0, a_chat);
}

#[gpui_kit::test]
fn two_panes_in_the_bots_window_do_not_follow_each_other(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, chat) = open_bots_window(cx);
    let panes = cx
        .update_window(window, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    let left = bot_in_new_pane(cx, window, &panes, &world.a.id);
    let right = bot_in_new_pane(cx, window, &panes, &world.a.id);

    world.say_back("q7xk2mvp");
    say_here(cx, &left, "も思わなか");
    wait_here(cx, &left, "も思わなか");
    assert!(items_here(cx, &left) > 0);
    assert_eq!(items_here(cx, &right), 0);

    show_bot_here(cx, &right, &world.b.id);
    assert_eq!(
        shown_here(cx, &left).1.as_deref(),
        Some(world.a.id.as_str())
    );
    assert_eq!(
        shown_here(cx, &right).1.as_deref(),
        Some(world.b.id.as_str())
    );
}

fn chats_of(cx: &mut TestAppContext, world: &World, bot: &str, n: usize) {
    let shared = session(cx);
    for _ in 0..n {
        set_bot(cx, bot);
        world.say_back("q7xk2mvp");
        send(cx, "も思わなか");
        wait(cx, "も思わなか", |s| !s.busy);
        cx.update(|cx| shared.update(cx, |s, cx| s.clear(cx)));
        cx.run_until_parked();
    }
}

fn pick_bot_here(cx: &mut TestAppContext, here: &Here, bot: &str) {
    let ix = bots(cx).iter().position(|b| b.id == bot).expect("bot いう");
    let cx = &mut here.cx(cx);
    ui(cx, here.window, |window, cx| match here.pane {
        Some(pane) => window
            .within(("pane", pane as usize))
            .click("ai-bot-pick", cx),
        None => window.within("ai-pane-in").click("ai-bot-pick", cx),
    });
    ui(cx, here.window, |window, cx| {
        for _ in 0..=ix {
            window.press("down", cx);
        }
        window.press("enter", cx);
    });
}

fn two_places(cx: &mut TestAppContext, world: &World, spot: Spot) -> (Here, Here) {
    let (left_bot, right_bot) = (world.a.id.clone(), world.b.id.clone());
    set_bot(cx, &left_bot);
    match spot {
        Spot::Right => {
            let (window, view) = open(cx);
            let chat = open_chat_pane(cx, window, &view);
            let left = Here {
                window,
                pane: None,
                chat,
                app: None,
            };
            (left, bot_in_new_pane(cx, window, &view, &right_bot))
        }
        Spot::Window => {
            let (window, chat) = open_bots_window(cx);
            let panes = cx
                .update_window(window, |_, window, cx| {
                    chat.update(cx, |c, cx| c.window_panes(window, cx))
                })
                .unwrap();
            let primary = cx.update(|cx| panes.read(cx).primary);
            let right = bot_in_new_pane(cx, window, &panes, &right_bot);
            let left = Here {
                window,
                pane: Some(primary),
                chat,
                app: None,
            };
            (left, right)
        }
        Spot::WindowPane => {
            let (window, chat) = open_bots_window(cx);
            let panes = cx
                .update_window(window, |_, window, cx| {
                    chat.update(cx, |c, cx| c.window_panes(window, cx))
                })
                .unwrap();
            let left = bot_in_new_pane(cx, window, &panes, &left_bot);
            (left, bot_in_new_pane(cx, window, &panes, &right_bot))
        }
        Spot::MainPane => {
            let (window, view) = open(cx);
            let left = bot_in_new_pane(cx, window, &view, &left_bot);
            (left, bot_in_new_pane(cx, window, &view, &right_bot))
        }
        Spot::Child => {
            let mut child = start_child(cx, world);
            let window = child.update(|cx| {
                malakt_mahoz::child::open_here(&malakt_mahoz::child::Open::Bots, cx).unwrap();
                cx.windows()[0]
            });
            cx.run_until_parked();
            let (chat, _) = bots_window_panes(&mut child, window);
            let panes = child
                .update_window(window, |_, window, cx| {
                    chat.update(cx, |c, cx| c.window_panes(window, cx))
                })
                .unwrap();
            let primary = child.update(|cx| panes.read(cx).primary);
            let mut right = bot_in_new_pane(&mut child, window, &panes, &right_bot);
            right.app = Some(child.clone());
            let left = Here {
                window,
                pane: Some(primary),
                chat,
                app: Some(child),
            };
            (left, right)
        }
    }
}

fn bots_side_by_side_switch_on_their_own(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    chats_of(cx, &world, &world.first.id.clone(), 2);
    chats_of(cx, &world, &world.a.id.clone(), 1);
    chats_of(cx, &world, &world.b.id.clone(), 1);
    let (first, a, b) = (
        world.first.id.clone(),
        world.a.id.clone(),
        world.b.id.clone(),
    );
    let (left, right) = two_places(cx, &world, spot);
    let bots_of = |cx: &mut TestAppContext| {
        (
            shown_here(cx, &left).1.expect("左の bot"),
            shown_here(cx, &right).1.expect("右の bot"),
        )
    };
    assert_eq!(bots_of(cx), (a.clone(), b.clone()), "{spot:?}");

    for (here, bot, want) in [
        (&right, &first, (a.clone(), first.clone())),
        (&left, &b, (b.clone(), first.clone())),
        (&right, &a, (b.clone(), a.clone())),
        (&left, &first, (first.clone(), a.clone())),
        (&right, &first, (first.clone(), first.clone())),
    ] {
        pick_bot_here(cx, here, bot);
        assert_eq!(bots_of(cx), want, "{spot:?}: {bot}");
        assert_ne!(
            shown_here(cx, &left).0,
            shown_here(cx, &right).0,
            "{spot:?}: {bot}"
        );
    }
    assert_eq!(read(cx, |s| s.error.clone()), None, "{spot:?}");
}
every_place!(
    every_place_switches_bots_side_by_side_on_their_own,
    bots_side_by_side_switch_on_their_own
);

fn drags_select_inside_their_own_pane_here(cx: &mut TestAppContext, spot: Spot) {
    use gpui_kit::test::TestQueryExt;
    use gpui_kit::{Modifiers, MouseButton, VisualTestContext};
    let world = start(cx);
    let (left, right) = two_places(cx, &world, spot);
    let (left_text, right_text) = ("吾輩は猫である", "名前はまだ無い");
    for (here, text) in [(&left, left_text), (&right, right_text)] {
        let on = here.cx(cx);
        let talk = on.update(|cx| here.chat.read(cx).session().clone());
        on.update(|cx| {
            talk.update(cx, |s, cx| {
                s.items.push(Item::User(text.into()));
                cx.notify();
            })
        });
    }
    let mut on = left.cx(cx);
    let cx = &mut on;
    let window = left.window;
    let right_pane = right.pane.expect("右のペイン") as usize;
    let mut found = None;
    ui(cx, window, |window, _| {
        let id = gpui_kit::ElementId::from(("ai-user", 0usize));
        let theirs = window
            .within(("pane", right_pane))
            .find(id.clone())
            .bounds();
        let ours: Vec<_> = window
            .elements()
            .into_iter()
            .filter(|e| e.path().last() == Some(&id))
            .map(|e| e.bounds())
            .filter(|b| *b != theirs)
            .collect();
        assert_eq!(ours.len(), 1, "{spot:?}");
        found = Some((ours[0], theirs));
    });
    let (ours, theirs) = found.unwrap();
    let mut drag = |from: gpui_kit::Point<gpui_kit::Pixels>,
                    to: gpui_kit::Point<gpui_kit::Pixels>| {
        let mut v = VisualTestContext::from_window(window, cx);
        v.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
        v.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        v.update(|window, cx| window.render_frame(cx));
        v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        v.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            gpui_kit::base::TextSelection::selected_text(window, cx)
        })
        .unwrap()
    };

    let picked = drag(
        gpui_kit::point(ours.left() + px(20.), ours.center().y),
        theirs.center(),
    );
    assert!(picked.contains(left_text), "{spot:?}: {picked:?}");
    assert!(!picked.contains("名前"), "{spot:?}: {picked:?}");

    let only_left = |picked: &str| picked.chars().any(|c| "吾輩猫である".contains(c));
    let picked = drag(
        gpui_kit::point(theirs.right() - px(18.), theirs.center().y),
        ours.center(),
    );
    let picked = picked.trim();
    assert!(
        !picked.is_empty() && right_text.contains(picked),
        "{spot:?}: {picked:?}"
    );
    assert!(!only_left(picked), "{spot:?}: {picked:?}");

    let picked = drag(
        gpui_kit::point(theirs.right() - px(2.), theirs.center().y),
        ours.center(),
    );
    assert!(!only_left(&picked), "{spot:?}: {picked:?}");
}
every_place!(
    every_place_drags_select_inside_their_own_pane,
    drags_select_inside_their_own_pane_here
);

fn closing_the_window_chat_hands_it_the_right_pane_chat(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let right_bot = world.b.id.clone();
    chats_of(cx, &world, &right_bot, 1);
    let (left, right) = two_places(cx, &world, spot);
    let (handed, bot) = shown_here(cx, &right);
    assert_eq!(bot.as_deref(), Some(right_bot.as_str()), "{spot:?}");
    assert!(
        read(cx, |s| s.chats.iter().any(|c| c.id == handed)),
        "{spot:?}"
    );
    let heir = right.pane.expect("吾輩は猫である");
    drop(right);
    let mut on = left.cx(cx);
    let app = &mut on;
    let (_, panes) = bots_window_panes(app, left.window);
    let panes = panes.expect("名前はまだ無い");
    let own = left.pane.expect("どこで生れたか");
    app.update_window(left.window, |_, window, cx| {
        panes.update(cx, |p, cx| p.close_pane(own, window, cx))
    })
    .unwrap();
    for _ in 0..3 {
        app.run_until_parked();
        cx.run_until_parked();
    }
    ui(app, left.window, |_, _| {});
    assert_eq!(
        app.update(|cx| panes.read(cx).layout.panes()),
        vec![heir],
        "{spot:?}"
    );
    assert!(
        app.update(|cx| panes.read(cx).children.is_empty()),
        "{spot:?}"
    );
    assert_eq!(read(cx, |s| s.error.clone()), None, "{spot:?}");
    assert_eq!(
        app.update(|cx| ai::shared(cx).read(cx).error.clone()),
        None,
        "{spot:?}"
    );
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), handed, "{spot:?}");
    assert_eq!(read(cx, |s| s.guests.len()), 0, "{spot:?}");
    assert_eq!(shown_here(cx, &left), (handed, Some(right_bot)), "{spot:?}");
}

#[gpui_kit::test]
fn closing_the_bots_window_chat_hands_it_the_right_pane_chat(cx: &mut TestAppContext) {
    closing_the_window_chat_hands_it_the_right_pane_chat(cx, Spot::Window)
}

#[gpui_kit::test]
fn closing_another_process_window_chat_hands_it_the_right_pane_chat(cx: &mut TestAppContext) {
    closing_the_window_chat_hands_it_the_right_pane_chat(cx, Spot::Child)
}

#[gpui_kit::test]
fn a_pane_in_another_process_shows_the_picked_bot_before_the_owner_answers(
    cx: &mut TestAppContext,
) {
    let world = start(cx);
    let (left, right) = two_places(cx, &world, Spot::Child);
    assert_eq!(current_bot(cx), world.a.id);
    let child = right.cx(cx);
    let first = world.first.id.clone();
    let shown = child.update(|cx| {
        right.chat.update(cx, |p, cx| p.show_bot(&first, cx));
        right.chat.read(cx).pane_bot(cx)
    });
    assert_eq!(shown.as_deref(), Some(first.as_str()));
    child.run_until_parked();
    assert_eq!(shown_here(cx, &right).1.as_deref(), Some(first.as_str()));
    assert_eq!(shown_here(cx, &left).1, Some(world.a.id.clone()));
}

fn hover(cx: &mut TestAppContext, window: AnyWindowHandle, id: impl Into<gpui_kit::ElementId>) {
    use gpui_kit::test::TestEventExt;
    let id = id.into();
    ui(cx, window, |window, cx| {
        let center = window.find(id).bounds().center();
        window.pointer_move(center, None, cx);
    });
}

fn reveal_settings(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
    step: f32,
) {
    let id: gpui_kit::ElementId = id.into();
    let scroller = |window: &gpui_kit::Window| {
        if window.try_find("appearance-scroll").is_some() {
            "appearance-scroll"
        } else {
            "ai-chat"
        }
    };
    let scroll = |cx: &mut TestAppContext, by: f32| {
        ui(cx, window, |window, cx| {
            let scroller = scroller(window);
            window.scroll(
                scroller,
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(by))),
                cx,
            )
        });
    };
    for _ in 0..40 {
        let mut gap = None;
        ui(cx, window, |window, _| {
            let area = window.find(scroller(window)).bounds();
            gap = window
                .try_find(id.clone())
                .filter(|e| e.visible())
                .map(|e| f32::from(area.center().y - e.bounds().top()));
        });
        if let Some(gap) = gap {
            scroll(cx, gap);
            return;
        }
        scroll(cx, step);
    }
    panic!("{id:?} が見えるところまで送れません");
}

#[gpui_kit::test]
fn bubble_colors_wrap_inside_the_bot_list_of_the_settings(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx);
    for place in PLACES {
        open_place(cx, window, &view, place);
        press_row(cx, window, &view, place, 1);
        reveal_settings(cx, window, ("ai-bot-bubble-me", 16usize), -120.);
        ui(cx, window, |window, _| {
            let area = ["appearance-scroll", "ai-chat"]
                .into_iter()
                .find_map(|id| window.try_find(id))
                .unwrap()
                .bounds();
            let list = window.find("ai-bots").bounds();
            assert!(list.right() <= area.right(), "{place:?}");
            for speaker in ["ai-bot-bubble-bot", "ai-bot-bubble-me"] {
                let last = window.find((speaker, 16usize)).bounds();
                assert!(last.right() <= list.right(), "{place:?}");
            }
        });
        close_place(cx, window, &view, place);
    }
}

#[gpui_kit::test]
fn a_bot_row_is_closed_by_escape_and_edited_by_its_buttons(cx: &mut TestAppContext) {
    let world = start(cx);
    sign_in_to_openai(&world);
    let (window, view) = open(cx);
    let place = Place::Customize;
    open_place(cx, window, &view, place);

    press_row(cx, window, &view, place, 1);
    assert_eq!(open_bot_of(cx, &view, place), Some(world.a.id.clone()));
    click(cx, window, "ai-bot-name");
    press(cx, window, "escape");
    assert_eq!(open_bot_of(cx, &view, place), None);

    press_row(cx, window, &view, place, 1);
    let other = Provider::OpenAi;
    assert_ne!(
        read(cx, |s| s.bot_choice(&world.a.id)).provider,
        other.as_str()
    );
    reveal_settings(cx, window, "ai-bot-service", -120.);
    click(cx, window, "ai-bot-service");
    pick_menu_item(cx, window, &other.full_label());
    assert_eq!(
        read(cx, |s| s.bot_choice(&world.a.id)).provider,
        other.as_str()
    );
    assert_ne!(
        read(cx, |s| s.bot_choice(&world.b.id)).provider,
        other.as_str()
    );

    let memories = bot(cx, &world.a.id).memories().count();
    reveal_settings(cx, window, "ai-bot-memories", -120.);
    ui(cx, window, |window, cx| {
        use gpui_kit::test::TestEventExt;
        use gpui_kit::MouseButton;
        let list = window.find("ai-bot-memories").bounds();
        let x = gpui_kit::point(list.right() - px(12.), list.top() + px(12.));
        window.pointer_move(x, None, cx);
        window.pointer_down(x, MouseButton::Left, cx);
        window.pointer_up(x, MouseButton::Left, cx);
    });
    assert_eq!(bot(cx, &world.a.id).memories().count(), memories - 1);

    close_open_bot(cx, window, &view, place);
    reveal_settings(cx, window, ("ai-bot", 2usize), 120.);
    hover(cx, window, ("ai-bot", 2usize));
    click(cx, window, ("ai-bot-delete", 2usize));
    let left: Vec<String> = bots(cx).into_iter().map(|b| b.id).collect();
    assert_eq!(left, vec![world.first.id.clone(), world.a.id.clone()]);
}

#[gpui_kit::test]
fn escape_in_the_settings_dialog_closes_the_open_bot_row_first(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx);
    let place = Place::Customize;
    open_place(cx, window, &view, place);
    click(cx, window, ("ai-bot", 1usize));
    assert!(open_bot_of(cx, &view, place).is_some());
    press(cx, window, "escape");
    assert_eq!(open_bot_of(cx, &view, place), None);
    assert!(cx.update(|cx| view.read(cx).modal == Modal::Appearance));
    press(cx, window, "escape");
    assert!(cx.update(|cx| view.read(cx).modal == Modal::None));
}

#[gpui_kit::test]
fn the_same_bot_in_a_task_screen_pane_and_another_process_window_keeps_apart(
    cx: &mut TestAppContext,
) {
    let world = start(cx);
    let (window, view) = open(cx);
    let here = bot_in_new_pane(cx, window, &view, &world.a.id);

    let mut child = start_child(cx, &world);
    let far_window = child.update(|cx| {
        malakt_mahoz::child::open_here(&malakt_mahoz::child::Open::Bots, cx).unwrap();
        cx.windows()[0]
    });
    cx.run_until_parked();
    let (far_chat, _) = bots_window_panes(&mut child, far_window);
    let panes = child
        .update_window(far_window, |_, window, cx| {
            far_chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    let mut far = bot_in_new_pane(&mut child, far_window, &panes, &world.a.id);
    far.app = Some(child.clone());
    child.run_until_parked();
    assert_eq!(
        shown_here(cx, &here).1.as_deref(),
        Some(world.a.id.as_str())
    );
    assert_eq!(shown_here(cx, &far).1.as_deref(), Some(world.a.id.as_str()));

    world.say_back("q7xk2mvp");
    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "吾輩は猫である");
    child.run_until_parked();
    assert!(items_here(cx, &here) > 0);
    assert_eq!(items_here(cx, &far), 0);
    assert_ne!(shown_here(cx, &here).0, shown_here(cx, &far).0);

    show_bot_here(cx, &far, &world.b.id);
    child.run_until_parked();
    assert_eq!(shown_here(cx, &far).1.as_deref(), Some(world.b.id.as_str()));
    assert_eq!(
        shown_here(cx, &here).1.as_deref(),
        Some(world.a.id.as_str())
    );
}

#[gpui_kit::test]
fn a_model_chosen_for_a_profile_of_a_phone_is_saved_once(cx: &mut TestAppContext) {
    use malakt_core::held::{away_to, Holder, LENT};
    let _world = start(cx);
    let owner = session(cx);
    let holder = Holder {
        key: "h3nd8w".into(),
        name: "b3xv7t".into(),
    };
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            let away = away_to(&holder).to_string();
            let away_key = malakt_core::handover::AWAY;
            db.store.set_setting(away_key, Some(&away)).unwrap();
            db.store.follow_holder().unwrap();
            db.store.set_setting(LENT, Some("1")).unwrap();
        })
    });
    cx.run_until_parked();
    let told = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = told.clone();
    let _watch = cx.update(|cx| {
        cx.observe(&owner, move |_, _| {
            count.set(count.get() + 1);
            assert!(count.get() < 100);
        })
    });
    cx.update(|cx| owner.update(cx, |s, cx| s.set_model("q7xk2mvp", cx)));
    cx.run_until_parked();
    assert!(told.get() > 0);
    read(cx, |s| {
        assert_eq!(s.model(), "q7xk2mvp");
        assert_eq!(s.error, None);
    });
}

#[gpui_kit::test]
fn another_process_sees_the_chosen_model_and_hands_back_its_window_state(cx: &mut TestAppContext) {
    let world = start(cx);
    let owner = session(cx);
    cx.update(|cx| owner.update(cx, |s, cx| s.set_model("q7xk2mvp", cx)));
    let child = start_child(cx, &world);
    let far = child.update(|cx| ai::shared(cx));
    assert_eq!(
        child.update(|cx| far.read(cx).model().to_owned()),
        "q7xk2mvp"
    );

    child.update(|cx| {
        far.update(cx, |s, cx| {
            s.set_threads_show(Some("x4mq9tbn".into()), cx);
            s.set_threads_open(Some("w8cz3kfe".into()), cx);
            s.set_resizing(true, cx);
        })
    });
    child.run_until_parked();
    cx.run_until_parked();
    let (show, open, resizing) = read(cx, |s| {
        (s.threads_show.clone(), s.threads_open.clone(), s.resizing)
    });
    assert_eq!(show.as_deref(), Some("x4mq9tbn"));
    assert_eq!(open.as_deref(), Some("w8cz3kfe"));
    assert!(resizing);

    child.update(|cx| {
        far.update(cx, |s, cx| {
            s.set_threads(None, Some("j6rp2dvs".into()), None, cx);
            s.set_resizing(false, cx);
        })
    });
    child.run_until_parked();
    cx.run_until_parked();
    let (show, open, resizing) = read(cx, |s| {
        (s.threads_show.clone(), s.threads_open.clone(), s.resizing)
    });
    assert_eq!(show.as_deref(), Some("j6rp2dvs"));
    assert_eq!(open, None);
    assert!(!resizing);
}

#[gpui_kit::test]
fn switches_and_attachments_changed_in_another_process_reach_the_owner(cx: &mut TestAppContext) {
    let world = start(cx);
    let child = start_child(cx, &world);
    let far = child.update(|cx| ai::shared(cx));
    let before = read(cx, |s| {
        (
            s.arrange,
            s.track,
            s.browser_links,
            s.auto_run,
            s.chats_shown,
            s.effort,
        )
    });
    let effort = malakt_ai::Effort::ALL
        .into_iter()
        .find(|e| *e != before.5)
        .unwrap();
    child.update(|cx| {
        far.update(cx, |s, cx| {
            s.set_arrange(!before.0, cx);
            s.set_track(!before.1, cx);
            s.set_browser_links(!before.2, cx);
            s.set_auto_run(!before.3, cx);
            s.set_chats_shown(!before.4, cx);
            s.set_effort(effort, cx);
            s.attach_task("q7xk2mvp", "吾輩は猫である".into(), cx);
            s.attach_workspace("x4mq9tbn", "名前はまだ無い".into(), cx);
            s.attach_comment("w8cz3kfe", "見当がつかぬ".into(), cx);
        })
    });
    child.run_until_parked();
    cx.run_until_parked();
    let after = read(cx, |s| {
        (
            s.arrange,
            s.track,
            s.browser_links,
            s.auto_run,
            s.chats_shown,
            s.effort,
        )
    });
    assert_eq!(
        after,
        (!before.0, !before.1, !before.2, !before.3, !before.4, effort)
    );
    let attached = read(cx, |s| {
        (
            s.attached.clone(),
            s.attached_workspaces.clone(),
            s.attached_comments.clone(),
        )
    });
    assert_eq!(
        attached.0,
        vec![("q7xk2mvp".to_owned(), "吾輩は猫である".into())]
    );
    assert_eq!(
        attached.1,
        vec![("x4mq9tbn".to_owned(), "名前はまだ無い".into())]
    );
    assert_eq!(
        attached.2,
        vec![("w8cz3kfe".to_owned(), "見当がつかぬ".into())]
    );

    child.update(|cx| {
        far.update(cx, |s, cx| {
            s.detach_task("q7xk2mvp", cx);
            s.detach_workspace("x4mq9tbn", cx);
            s.detach_comment("w8cz3kfe", cx);
            s.set_provider(malakt_ai::Provider::OpenAi, cx);
        })
    });
    child.run_until_parked();
    cx.run_until_parked();
    let attached = read(cx, |s| {
        (
            s.attached.is_empty(),
            s.attached_workspaces.is_empty(),
            s.attached_comments.is_empty(),
            s.provider,
        )
    });
    assert_eq!(attached, (true, true, true, malakt_ai::Provider::OpenAi));
}

#[gpui_kit::test]
fn a_confirmation_and_an_added_service_are_handled_from_another_process(cx: &mut TestAppContext) {
    let world = start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let t = db
                .store
                .create_task(None, &TaskDraft::titled("吾輩は猫である"))
                .unwrap();
            cx.notify();
            t.id
        })
    });
    let (window, view) = open(cx);
    let chat = open_chat_pane(cx, window, &view);
    let here = Here {
        window,
        pane: None,
        chat,
        app: None,
    };
    world.reply(tool_reply("t1", "delete_task", json!({"id": task})));
    world.say_back("名前はまだ無い");
    say_here(cx, &here, "どこで生れたか");
    cx.run_until_parked();
    assert!(read(cx, |s| s.pending.is_some()));

    let child = start_child(cx, &world);
    let far = child.update(|cx| ai::shared(cx));
    child.update(|cx| far.update(cx, |s, cx| s.answer(ai::Decision::Deny, cx)));
    child.run_until_parked();
    wait_here(cx, &here, "見当がつかぬ");
    assert!(read(cx, |s| s.pending.is_none()));
    let left = cx.update(|cx| db::shared(cx).read(cx).store.task(&task).is_ok());
    assert!(left);

    let owner = session(cx);
    let custom = cx.update(|cx| owner.update(cx, |s, cx| s.add_custom(cx)));
    let custom = custom.expect("サービスを足せる");
    child.run_until_parked();
    assert!(child.update(|cx| far.read(cx).providers().contains(&custom)));
    child.update(|cx| far.update(cx, |s, cx| s.remove_custom(custom, cx)));
    child.run_until_parked();
    cx.run_until_parked();
    assert!(!read(cx, |s| s.providers().contains(&custom)));
}

#[gpui_kit::test]
fn a_waiting_follow_up_is_taken_back_from_another_process(cx: &mut TestAppContext) {
    let world = start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let t = db
                .store
                .create_task(None, &TaskDraft::titled("吾輩は猫である"))
                .unwrap();
            cx.notify();
            t.id
        })
    });
    let (window, view) = open(cx);
    let chat = open_chat_pane(cx, window, &view);
    let here = Here {
        window,
        pane: None,
        chat,
        app: None,
    };
    world.reply(tool_reply("t1", "delete_task", json!({"id": task})));
    say_here(cx, &here, "どこで生れたか");
    cx.run_until_parked();
    assert!(read(cx, |s| s.busy && s.pending.is_some()));

    world.routes.lock().unwrap().push_back("CONTINUE".into());
    say_here(cx, &here, "名前はまだ無い");
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.queued.len()), 1);
    let child = start_child(cx, &world);
    let far = child.update(|cx| ai::shared(cx));
    child.run_until_parked();
    let id = child.update(|cx| far.read(cx).queued[0].seq());
    child.update(|cx| far.update(cx, |s, cx| s.unqueue(id, cx)));
    child.run_until_parked();
    cx.run_until_parked();
    assert!(read(cx, |s| s.queued.is_empty()));

    world.routes.lock().unwrap().push_back("CONTINUE".into());
    say_here(cx, &here, "見当がつかぬ");
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.queued.len()), 1);
    let ix = read(cx, |s| {
        s.items
            .iter()
            .position(|i| matches!(i, Item::User(t) if t.as_ref() == "見当がつかぬ"))
    })
    .expect("書いた文が出る");
    child.run_until_parked();
    let id = child.update(|cx| far.read(cx).waiting_id(ix, cx));
    let id = id.expect("送信待ちの番号が別のプロセスに届く");
    child.update(|cx| far.update(cx, |s, cx| s.unqueue(id, cx)));
    child.run_until_parked();
    cx.run_until_parked();
    assert!(read(cx, |s| s.queued.is_empty() && s.pending.is_some()));
    cx.update(ai::kill_all);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_failed_run_is_dismissed_and_run_again_from_another_process(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    let _chat = open_chat_pane(cx, window, &view);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft::titled("吾輩は猫である");
            db.store.create_task(None, &draft).unwrap();
            cx.notify();
        })
    });
    wait(cx, "名前はまだ無い", |s| {
        !s.busy && s.runs.iter().any(|r| r.error.is_some())
    });
    let id = read(cx, |s| s.runs[0].id.clone());
    assert!(!read(cx, |s| s.runs[0].seen));

    let child = start_child(cx, &world);
    let far = child.update(|cx| ai::shared(cx));
    child.run_until_parked();
    child.update(|cx| far.update(cx, |s, cx| s.dismiss_run(&id, cx)));
    child.run_until_parked();
    cx.run_until_parked();
    assert!(read(cx, |s| s.runs[0].seen));

    world.say_back("見当がつかぬ");
    child.update(|cx| far.update(cx, |s, cx| s.retry_run(&id, cx)));
    child.run_until_parked();
    wait(cx, "どこで生れたか", |s| {
        !s.busy && s.runs.len() == 2
    });
    assert_eq!(read(cx, |s| s.runs[1].error.clone()), None);
}

#[gpui_kit::test]
fn the_main_chat_pane_of_the_bots_window_is_closed_and_popped_out(cx: &mut TestAppContext) {
    use malakt_core::panes::Action;
    use malakt_mahoz::PaneMode;
    let world = start(cx);
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft::titled("吾輩は猫である");
            let t = db.store.create_task(None, &draft).unwrap();
            cx.notify();
            t.id
        })
    });
    let window = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    let session = session(cx);
    cx.update(|cx| {
        let at = malakt_mahoz::ipc::win_ref(window, cx);
        session.update(cx, |s, _| s.chat_window = Some(at))
    });
    cx.run_until_parked();
    let (chat, _) = bots_window_panes(cx, window);
    let panes = cx
        .update_window(window, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    let a = world.a.id.clone();
    let far = bot_in_new_pane(cx, window, &panes, &a);
    world.say_back("名前はまだ無い");
    say_here(cx, &far, "どこで生れたか");
    wait_here(cx, &far, "とんと見当がつかぬ");
    let talked = shown_here(cx, &far).0;
    assert!(read(cx, |s| s.chats.iter().any(|c| c.id == talked)));
    let far_pane = far.pane;
    drop(far);

    let own = cx.update(|cx| panes.read(cx).primary);
    cx.update_window(window, |_, window, cx| {
        panes.update(cx, |p, cx| {
            p.pick_pane_content(own, window, cx);
            p.close_pane(own, window, cx);
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    cx.run_until_parked();
    cx.update(|cx| {
        let p = panes.read(cx);
        assert_eq!(Some(p.primary), far_pane);
        assert!(p.pane_pick.is_none());
        assert_eq!(p.layout.panes().len(), 1);
    });
    cx.update(|cx| session.update(cx, |s, cx| s.set_error(None, cx)));

    let b = world.b.id.clone();
    let other = bot_in_new_pane(cx, window, &panes, &b);
    world.reply(tool_reply("t1", "delete_task", json!({"id": task})));
    let own = cx.update(|cx| panes.read(cx).primary);
    let here = Here {
        window,
        pane: None,
        chat: chat.clone(),
        app: None,
    };
    say_here(cx, &here, "何でも薄暗い");
    cx.run_until_parked();
    assert!(read(cx, |s| s.busy && s.pending.is_some()));
    cx.update_window(window, |_, window, cx| {
        panes.update(cx, |p, cx| {
            p.focus_pane(own, cx);
            p.pane_action(Action::PopOut, window, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    assert!(read(cx, |s| s.error.is_some()));
    assert_eq!(cx.update(|cx| panes.read(cx).layout.panes().len()), 2);

    world.say_back("じめじめした所");
    cx.update(|cx| session.update(cx, |s, cx| s.answer(ai::Decision::Deny, cx)));
    wait(cx, "でニャーニャー", |s| !s.busy);
    let kept = read(cx, |s| s.chat_id().to_owned());
    let before = cx.windows().len();
    cx.update(|cx| session.update(cx, |s, cx| s.set_error(None, cx)));
    cx.update_window(window, |_, window, cx| {
        panes.update(cx, |p, cx| {
            p.focus_pane(own, cx);
            p.pane_action(Action::PopOut, window, cx);
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.error.clone()), None);
    assert_eq!(cx.windows().len(), before + 1);
    cx.update(|cx| {
        let p = panes.read(cx);
        assert_eq!(Some(p.primary), other.pane);
        assert_eq!(p.layout.panes().len(), 1);
    });
    assert_eq!(current_bot(cx), b);
    assert_ne!(read(cx, |s| s.chat_id().to_owned()), kept);
}

fn a_long_chat_draws_only_the_rows_near_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    let window = here.window;
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    let turns = 80;
    cx.update(|cx| {
        talk.update(cx, |s, cx| {
            for i in 0..turns {
                s.items
                    .push(Item::User(format!("q7xk{i} 吾輩は猫である").into()));
                s.items.push(Item::Assistant(
                    format!("## m2v{i}\n\n名前はまだ無い。 `z9r{i}`\n\n- a1b{i}\n- c2d{i}\n- e3f{i}\n\n```\nk4p{i}\nw3n{i}\n```\n").into(),
                ));
            }
            cx.notify();
        })
    });
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    let frame = |cx: &mut TestAppContext| frame_at(cx, window);
    for _ in 0..30 {
        frame(cx);
    }
    let mut chat = None;
    ui(cx, window, |window, _| {
        chat = Some(match here.pane {
            Some(pane) => window
                .within(("pane", pane as usize))
                .find("ai-messages")
                .bounds(),
            None => window.find("ai-messages").bounds(),
        })
    });
    let chat = chat.unwrap();
    let rows = |cx: &mut TestAppContext, step: &mut dyn FnMut(&mut TestAppContext)| {
        let before = malakt_mahoz::part::redraw_counts().0;
        for _ in 0..10 {
            step(cx);
            frame(cx);
        }
        malakt_mahoz::part::redraw_counts().0 - before
    };
    let pane = here.chat.clone();
    cx.update_window(window, |_, window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx))
    })
    .unwrap();
    frame(cx);
    let typed = rows(cx, &mut |cx| {
        cx.update_window(window, |_, window, cx| window.input("q", cx))
            .unwrap();
    });
    let scrolled = rows(cx, &mut |cx| {
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(
                gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                    position: chat.center(),
                    delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(60.))),
                    ..Default::default()
                }),
                cx,
            );
        })
        .unwrap();
    });
    let whole = 10 * 2 * turns as u64;
    assert!(typed * 4 < whole, "{spot:?}: {typed}");
    assert!(scrolled * 4 < whole, "{spot:?}: {scrolled}");
}
every_place!(
    every_place_a_long_chat_draws_only_the_rows_near,
    a_long_chat_draws_only_the_rows_near_here
);

fn saved_chat(cx: &mut TestAppContext, world: &World, turns: usize) -> String {
    let shared = session(cx);
    set_bot(cx, &world.first.id);
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            for i in 0..turns {
                s.items
                    .push(Item::User(format!("q7xk{i} 吾輩は猫である").into()));
                s.items.push(Item::Assistant(
                    format!("## m2v{i}\n\n名前はまだ無い。\n\n- a1b{i}\n- c2d{i}\n").into(),
                ));
            }
            cx.notify();
        })
    });
    flush(cx);
    read(cx, |s| s.chat_id().to_owned())
}

fn saved_spot(cx: &mut TestAppContext, chat: &str) -> Option<String> {
    store(cx, |s| {
        s.setting(&malakt_mahoz::chat_spot::key(chat)).unwrap()
    })
}

fn spot_here(cx: &mut TestAppContext, here: &Here) -> Option<malakt_mahoz::chat_spot::Spot> {
    let on = here.cx(cx);
    let chat = here.chat.clone();
    on.update(|cx| chat.read(cx).chat_spot(cx))
}

fn frames_here(cx: &mut TestAppContext, here: &Here, n: usize) {
    let on = here.cx(cx);
    for _ in 0..n {
        on.executor().advance_clock(Duration::from_millis(33));
        on.run_until_parked();
        on.simulate_window_frame(here.window);
    }
}

fn rest_here(cx: &mut TestAppContext, here: &Here) {
    frames_here(cx, here, 2);
    let on = here.cx(cx);
    on.executor().advance_clock(Duration::from_secs(2));
    on.run_until_parked();
    cx.run_until_parked();
}

fn scroll_up_here(cx: &mut TestAppContext, here: &Here, by: f32) {
    let cx = &mut here.cx(cx);
    let mut chat = None;
    ui(cx, here.window, |window, _| {
        chat = Some(match here.pane {
            Some(pane) => window
                .within(("pane", pane as usize))
                .find("ai-messages")
                .bounds(),
            None => window.find("ai-messages").bounds(),
        })
    });
    let chat = chat.unwrap();
    cx.update_window(here.window, |_, window, cx| {
        window.dispatch_event(
            gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                position: chat.center(),
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(by))),
                ..Default::default()
            }),
            cx,
        );
    })
    .unwrap();
}

fn open_listed_here(cx: &mut TestAppContext, here: &Here, chat: &str) {
    show_chats_here(cx, here);
    let row = read(cx, |s| s.chats.iter().position(|c| c.id == chat)).expect("一覧にある");
    click_here(cx, here, ("ai-chat-row", row));
    frames_here(cx, here, 16);
    let on = here.cx(cx);
    let pane = here.chat.clone();
    assert_eq!(on.update(|cx| pane.read(cx).pane_chat(cx)), chat);
}

fn a_chat_comes_back_to_where_it_was_scrolled_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_mahoz::chat_spot::Spot as At;
    let world = start(cx);
    let long = saved_chat(cx, &world, 60);
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.clear(cx)));
    cx.run_until_parked();
    let short = saved_chat(cx, &world, 1);
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.clear(cx)));
    cx.run_until_parked();
    let here = place(cx, &world, spot, &world.first.id.clone());

    open_listed_here(cx, &here, &long);
    assert_eq!(spot_here(cx, &here), Some(At::Bottom), "{spot:?}");
    assert!(!found_here(cx, &here, "ai-to-bottom"), "{spot:?}");

    for _ in 0..6 {
        scroll_up_here(cx, &here, 400.);
        frames_here(cx, &here, 1);
    }
    let left = spot_here(cx, &here);
    let Some(At::Row { row, below, .. }) = left else {
        panic!("{spot:?}: {left:?}");
    };
    assert!(found_here(cx, &here, "ai-to-bottom"), "{spot:?}");
    rest_here(cx, &here);
    let saved = saved_spot(cx, &long).expect("どこで生れたか");
    assert_eq!(At::read(Some(&saved)), left.unwrap(), "{spot:?}");

    open_listed_here(cx, &here, &short);
    assert_eq!(spot_here(cx, &here), Some(At::Bottom), "{spot:?}");
    assert!(!found_here(cx, &here, "ai-to-bottom"), "{spot:?}");
    open_listed_here(cx, &here, &long);
    let back = spot_here(cx, &here);
    let Some(At::Row {
        row: row_back,
        below: below_back,
        ..
    }) = back
    else {
        panic!("{spot:?}: {back:?}");
    };
    assert_eq!(row_back, row, "{spot:?}");
    assert!(
        (below_back - below).abs() < 1.,
        "{spot:?}: {below} {below_back}"
    );
    assert!(found_here(cx, &here, "ai-to-bottom"), "{spot:?}");

    click_here(cx, &here, "ai-to-bottom");
    frames_here(cx, &here, 4);
    assert_eq!(spot_here(cx, &here), Some(At::Bottom), "{spot:?}");
    assert!(!found_here(cx, &here, "ai-to-bottom"), "{spot:?}");
    rest_here(cx, &here);
    assert_eq!(
        saved_spot(cx, &long).map(|s| At::read(Some(&s))),
        Some(At::Bottom),
        "{spot:?}"
    );
}
every_place!(
    every_place_a_chat_comes_back_to_where_it_was_scrolled,
    a_chat_comes_back_to_where_it_was_scrolled_here
);

#[gpui_kit::test]
fn the_chat_opens_where_it_was_scrolled_after_a_restart(cx: &mut TestAppContext) {
    use malakt_mahoz::chat_spot::Spot as At;
    let world = start(cx);
    let long = saved_chat(cx, &world, 60);
    let (window, view) = open(cx);
    let pane = open_chat_pane(cx, window, &view);
    let here = Here {
        window,
        pane: None,
        chat: pane,
        app: None,
    };
    frames_here(cx, &here, 4);
    assert_eq!(spot_here(cx, &here), Some(At::Bottom));
    for _ in 0..6 {
        scroll_up_here(cx, &here, 400.);
        frames_here(cx, &here, 1);
    }
    rest_here(cx, &here);
    let left = At::read(saved_spot(cx, &long).as_deref());
    let At::Row { row, below, top } = left else {
        panic!("{left:?}");
    };

    let config = world.config.clone();
    cx.update(|cx| ai::init(config, cx));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), long);
    let (window, view) = open(cx);
    let pane = open_chat_pane(cx, window, &view);
    let again = Here {
        window,
        pane: None,
        chat: pane,
        app: None,
    };
    let first = cx.update(|cx| again.chat.read(cx).chat_spot(cx));
    let Some(At::Row { top: first_top, .. }) = first else {
        panic!("{first:?}");
    };
    assert!((first_top - top).abs() < 1., "{top} {first_top}");
    frames_here(cx, &again, 4);
    let Some(At::Row {
        row: row_again,
        below: below_again,
        ..
    }) = spot_here(cx, &again)
    else {
        panic!("{top}");
    };
    assert_eq!(row_again, row);
    assert!((below_again - below).abs() < 1.);
}

#[gpui_kit::test]
fn opening_and_closing_a_chat_saves_no_spot(cx: &mut TestAppContext) {
    let world = start(cx);
    let long = saved_chat(cx, &world, 60);
    let (window, view) = open(cx);
    let pane = open_chat_pane(cx, window, &view);
    let here = Here {
        window,
        pane: None,
        chat: pane,
        app: None,
    };
    rest_here(cx, &here);
    toggle_bots(cx, window);
    drop(here);
    drop(view);
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(saved_spot(cx, &long), None);
}

fn a_background_shows_only_behind_its_bot(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let (a, b) = (world.a.id.clone(), world.b.id.clone());
    let (left, right) = two_places(cx, &world, spot);
    let saved = |cx: &mut TestAppContext, here: &Here, id: &str| {
        let id = id.to_owned();
        here.cx(cx).update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .ai_bot(&id)
                .unwrap()
                .background
        })
    };
    assert!(!found_here(cx, &left, "ai-backdrop"), "{spot:?}");
    assert!(!found_here(cx, &right, "ai-backdrop"), "{spot:?}");

    left.cx(cx).update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .update_ai_bot(
                    &a,
                    &BotPatch {
                        background: Some(Some("tint:#8e4ec6".into())),
                        ..Default::default()
                    },
                )
                .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(found_here(cx, &left, "ai-backdrop"), "{spot:?}");
    assert!(!found_here(cx, &right, "ai-backdrop"), "{spot:?}");

    click_here(cx, &right, "ai-empty-face");
    click_here(cx, &right, ("ai-bot-backdrop", 2usize));
    assert_eq!(saved(cx, &right, &b).as_deref(), Some("fade"), "{spot:?}");
    assert_eq!(
        saved(cx, &left, &a).as_deref(),
        Some("tint:#8e4ec6"),
        "{spot:?}"
    );
    assert!(found_here(cx, &right, "ai-backdrop"), "{spot:?}");

    click_here(cx, &right, ("ai-bot-pack", 0usize));
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("plugin:studio/mist"),
        "{spot:?}"
    );
    assert_eq!(
        saved(cx, &left, &a).as_deref(),
        Some("tint:#8e4ec6"),
        "{spot:?}"
    );
    assert!(found_here(cx, &right, "ai-backdrop"), "{spot:?}");
    click_here(cx, &right, "ai-bot-backdrop-vivid");
    click_here(cx, &right, ("ai-bot-backdrop-effect", 0usize));
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("plugin:studio/mist vivid sparkle"),
        "{spot:?}"
    );
    click_here(cx, &right, ("ai-bot-pack", 1usize));
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("plugin:studio/mint vivid sparkle"),
        "{spot:?}"
    );
    click_here(cx, &right, "ai-bot-backdrop-still");
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("plugin:studio/mint vivid"),
        "{spot:?}"
    );
    click_here(cx, &right, "ai-bot-backdrop-vivid");
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("plugin:studio/mint"),
        "{spot:?}"
    );
    click_here(cx, &right, ("ai-bot-backdrop", 0usize));
    assert_eq!(saved(cx, &right, &b), None, "{spot:?}");
    assert!(!found_here(cx, &right, "ai-backdrop"), "{spot:?}");
    assert!(found_here(cx, &left, "ai-backdrop"), "{spot:?}");
    assert_eq!(read(cx, |s| s.error.clone()), None, "{spot:?}");
}
every_place!(
    every_place_shows_a_background_only_behind_its_bot,
    a_background_shows_only_behind_its_bot
);

fn a_bot_background_turns_vivid_and_moves_only_behind_its_bot(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let (a, b) = (world.a.id.clone(), world.b.id.clone());
    let (left, right) = two_places(cx, &world, spot);
    let saved = |cx: &mut TestAppContext, here: &Here, id: &str| {
        let id = id.to_owned();
        here.cx(cx).update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .ai_bot(&id)
                .unwrap()
                .background
        })
    };
    click_here(cx, &right, "ai-empty-face");
    click_here(cx, &right, "ai-bot-backdrop-still");
    assert_eq!(saved(cx, &right, &b), None, "{spot:?}");
    click_here(cx, &right, "ai-bot-backdrop-vivid");
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("tint vivid"),
        "{spot:?}"
    );
    assert!(!found_here(cx, &right, "ai-backdrop-effect"), "{spot:?}");
    click_here(cx, &right, ("ai-bot-backdrop-effect", 0usize));
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("tint vivid sparkle"),
        "{spot:?}"
    );
    assert!(found_here(cx, &right, "ai-backdrop-effect"), "{spot:?}");
    click_here(cx, &right, ("ai-bot-backdrop", 2usize));
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("fade vivid sparkle"),
        "{spot:?}"
    );
    click_here(cx, &right, ("ai-bot-backdrop-effect", 2usize));
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("fade vivid sparkle spin"),
        "{spot:?}"
    );
    click_here(cx, &right, ("ai-bot-backdrop-effect", 1usize));
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("fade vivid sparkle spin float"),
        "{spot:?}"
    );
    click_here(cx, &right, ("ai-bot-backdrop-effect", 0usize));
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("fade vivid spin float"),
        "{spot:?}"
    );
    assert!(found_here(cx, &right, "ai-backdrop-effect"), "{spot:?}");
    click_here(cx, &right, ("ai-bot-backdrop", 0usize));
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("vivid spin float"),
        "{spot:?}"
    );
    assert!(found_here(cx, &right, "ai-backdrop-effect"), "{spot:?}");
    click_here(cx, &right, ("ai-bot-backdrop-effect", 0usize));
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("vivid spin float sparkle"),
        "{spot:?}"
    );
    click_here(cx, &right, ("ai-bot-backdrop", 2usize));
    click_here(cx, &right, "ai-bot-backdrop-vivid");
    click_here(cx, &right, "ai-bot-backdrop-still");
    assert_eq!(saved(cx, &right, &b).as_deref(), Some("fade"), "{spot:?}");
    assert!(!found_here(cx, &right, "ai-backdrop-effect"), "{spot:?}");
    assert_eq!(saved(cx, &left, &a), None, "{spot:?}");
    assert_eq!(read(cx, |s| s.error.clone()), None, "{spot:?}");
}
every_place!(
    every_place_turns_a_background_vivid_and_moving_only_behind_its_bot,
    a_bot_background_turns_vivid_and_moves_only_behind_its_bot
);

fn a_plugin_background_and_its_swatches_stay_inside_the_round_corners(
    cx: &mut TestAppContext,
    spot: Spot,
) {
    use malakt_mahoz::theme::{self, Choice};
    let world = start(cx);
    cx.update(|cx| theme::set_floating(true, cx).unwrap());
    let (_, right) = two_places(cx, &world, spot);
    click_here(cx, &right, "ai-empty-face");
    middle_here(cx, &right, ("ai-bot-pack", 0usize));
    click_here(cx, &right, ("ai-bot-pack", 0usize));
    assert!(found_here(cx, &right, "ai-backdrop"), "{spot:?}");
    for ix in 0..8usize {
        assert!(found_here(cx, &right, ("ai-bot-pack", ix)), "{spot:?}");
    }
    let mut on = right.cx(cx);
    for choice in [Choice::Light, Choice::Dark] {
        ui(&mut on, right.window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(&mut on, right.window, &format!("{spot:?} {choice:?}"));
    }
}
every_place!(
    every_place_keeps_the_plugin_background_and_swatches_inside_the_round_corners,
    a_plugin_background_and_its_swatches_stay_inside_the_round_corners
);

fn a_moving_bot_background_stays_inside_the_round_corners(
    cx: &mut TestAppContext,
    spot: Spot,
    effect: usize,
) {
    use malakt_mahoz::theme::{self, Choice};
    let world = start(cx);
    cx.update(|cx| theme::set_floating(true, cx).unwrap());
    let (_, right) = two_places(cx, &world, spot);
    click_here(cx, &right, "ai-empty-face");
    click_here(cx, &right, "ai-bot-backdrop-vivid");
    click_here(cx, &right, ("ai-bot-backdrop-effect", effect));
    assert!(found_here(cx, &right, "ai-backdrop-effect"), "{spot:?}");
    let mut on = right.cx(cx);
    for choice in [Choice::Light, Choice::Dark] {
        ui(&mut on, right.window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(
            &mut on,
            right.window,
            &format!("{spot:?} {effect} {choice:?}"),
        );
    }
}
every_place_for_each!(every_place_keeps_a_moving_background_inside_the_round_corners, a_moving_bot_background_stays_inside_the_round_corners, {
    effect_0 => 0,
    effect_1 => 1,
    effect_2 => 2,
    effect_3 => 3,
});

fn a_background_keeps_the_chat_readable_over_it_and_its_moving_shapes_under_it(
    cx: &mut TestAppContext,
    spot: Spot,
) {
    use gpui_kit::component::ActiveTheme;
    use gpui_kit::SpriteAnimationId;
    use malakt_mahoz::theme::{self, Choice};
    let world = start(cx);
    let b = world.b.id.clone();
    let (_, right) = two_places(cx, &world, spot);
    right.cx(cx).update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let picture = db
                .store
                .add_custom_icon(
                    br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><circle cx="4" cy="4" r="3" fill="#f39"/></svg>"##,
                )
                .unwrap();
            db.store
                .update_ai_bot(
                    &b,
                    &BotPatch {
                        background: Some(Some(format!(
                            "vivid lines:#f2c94c,#fdf3dc,width=14,gap=20 \
                             sparkle:count=60,shape={picture} fall:count=60,shape={picture} \
                             float:shape={picture} shadow:alpha=1"
                        ))),
                        ..Default::default()
                    },
                )
                .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert!(found_here(cx, &right, "ai-backdrop-effect"), "{spot:?}");
    let window = right.window;
    let mut on = right.cx(cx);
    let cx = &mut on;
    for (choice, scale) in [
        (Choice::Light, 1.25),
        (Choice::Dark, 1.5),
        (Choice::Light, 2.),
    ] {
        cx.simulate_window_scale(window, scale);
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        let halo = cx.update(|cx| cx.theme().background.alpha(1.));
        let pick = bounds_here(cx, &right, "ai-pick-model");
        let input = bounds_here(cx, &right, "ai-input");
        let backdrop = bounds_here(cx, &right, "ai-backdrop");
        let (scale, sprites, quads, texts) = cx
            .update_window(window, |_, window, _| {
                (
                    window.scale_factor(),
                    window.painted_sprites(),
                    window.painted_quads(),
                    window.text_halos(),
                )
            })
            .unwrap();
        assert!(
            texts
                .iter()
                .any(|(text, color)| *color == halo && pick.contains(&text.center())),
            "{spot:?} {choice:?}"
        );
        assert!(
            texts.iter().all(|(text, _)| !input.intersects(text)),
            "{spot:?} {choice:?}"
        );
        let shown = |b: gpui_kit::Bounds<gpui_kit::ScaledPixels>| {
            Bounds::new(
                gpui_kit::point(px(b.origin.x.0 / scale), px(b.origin.y.0 / scale)),
                gpui_kit::size(px(b.size.width.0 / scale), px(b.size.height.0 / scale)),
            )
        };
        let moving: Vec<_> = sprites
            .iter()
            .filter(|s| s.animation != SpriteAnimationId::NONE)
            .collect();
        assert!(moving.len() > 100, "{spot:?} {choice:?} {}", moving.len());
        let surface: Vec<_> = quads
            .iter()
            .filter(|q| {
                let b = shown(q.bounds);
                b.contains(&input.center()) && b.size.width < backdrop.size.width - px(16.)
            })
            .collect();
        assert!(!surface.is_empty(), "{spot:?} {choice:?}");
        for shape in &moving {
            for quad in surface
                .iter()
                .filter(|q| shape.content_mask.bounds.intersects(&q.bounds))
            {
                assert!(shape.order < quad.order, "{spot:?} {choice:?}");
            }
        }
    }
}
every_place!(
    every_place_keeps_the_chat_readable_over_a_background_and_its_moving_shapes_under_it,
    a_background_keeps_the_chat_readable_over_it_and_its_moving_shapes_under_it
);

fn a_text_shadow_changes_with_its_chips_only_behind_its_bot(cx: &mut TestAppContext, spot: Spot) {
    use gpui_kit::component::ActiveTheme;
    use gpui_kit::{rgb, Hsla, TextHalo};
    let world = start(cx);
    let (a, b) = (world.a.id.clone(), world.b.id.clone());
    let (left, right) = two_places(cx, &world, spot);
    let saved = |cx: &mut TestAppContext, here: &Here, id: &str| {
        let id = id.to_owned();
        here.cx(cx).update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .ai_bot(&id)
                .unwrap()
                .background
        })
    };
    let halos = |cx: &mut TestAppContext, here: &Here| {
        let pills = bounds_here(cx, here, "ai-pick-model");
        here.cx(cx)
            .update_window(here.window, |_, window, _| window.text_halo_looks())
            .unwrap()
            .into_iter()
            .filter(|(text, _)| pills.contains(&text.center()))
            .map(|(_, halo)| halo)
            .collect::<Vec<_>>()
    };
    click_here(cx, &right, "ai-empty-face");
    assert!(
        !found_here(cx, &right, ("ai-bot-shadow-color", 0usize)),
        "{spot:?}"
    );
    click_here(cx, &right, ("ai-bot-backdrop", 1usize));
    assert_eq!(saved(cx, &right, &b).as_deref(), Some("tint"), "{spot:?}");
    let plain = right.cx(cx).update(|cx| TextHalo {
        color: cx.theme().background.alpha(1.),
        solid: 1.5,
        blur: 1.5,
    });
    let shown = halos(cx, &right);
    assert!(shown.is_empty(), "{spot:?} {shown:?}");

    middle_here(cx, &right, ("ai-bot-shadow-alpha", 2usize));
    click_here(cx, &right, ("ai-bot-shadow-color", 1usize));
    click_here(cx, &right, ("ai-bot-shadow-alpha", 2usize));
    click_here(cx, &right, ("ai-bot-shadow-width", 0usize));
    click_here(cx, &right, ("ai-bot-shadow-blur", 2usize));
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("tint shadow:#ffffff,alpha=0.7,width=0.5,blur=4"),
        "{spot:?}"
    );
    for (chip, picked) in [
        (("ai-bot-shadow-color", 0usize), false),
        (("ai-bot-shadow-color", 1usize), true),
        (("ai-bot-shadow-blur", 1usize), false),
        (("ai-bot-shadow-blur", 2usize), true),
    ] {
        let (_, quads) = painted_bubble(cx, &right, chip);
        assert_eq!(
            quads.iter().any(|q| q.border_color.a > 0.5),
            picked,
            "{spot:?} {chip:?} {quads:?}"
        );
    }
    let chosen = TextHalo {
        color: Hsla::from(rgb(0xffffff)).alpha(0.7),
        solid: 0.5,
        blur: 4.,
    };
    let shown = halos(cx, &right);
    assert!(!shown.is_empty(), "{spot:?}");
    assert!(
        shown.iter().all(|halo| *halo == chosen),
        "{spot:?} {shown:?}"
    );
    assert_eq!(saved(cx, &left, &a), None, "{spot:?}");

    click_here(cx, &right, ("ai-bot-shadow-color", 0usize));
    click_here(cx, &right, ("ai-bot-shadow-alpha", 3usize));
    click_here(cx, &right, ("ai-bot-shadow-width", 1usize));
    click_here(cx, &right, ("ai-bot-shadow-blur", 1usize));
    assert_eq!(
        saved(cx, &right, &b).as_deref(),
        Some("tint shadow:alpha=1"),
        "{spot:?}"
    );
    let shown = halos(cx, &right);
    assert!(!shown.is_empty(), "{spot:?}");
    assert!(
        shown.iter().all(|halo| *halo == plain),
        "{spot:?} {shown:?}"
    );
    click_here(cx, &right, ("ai-bot-shadow-alpha", 0usize));
    assert_eq!(saved(cx, &right, &b).as_deref(), Some("tint"), "{spot:?}");
    assert!(halos(cx, &right).is_empty(), "{spot:?}");
    assert_eq!(read(cx, |s| s.error.clone()), None, "{spot:?}");
}
every_place!(
    every_place_changes_a_text_shadow_only_behind_its_bot,
    a_text_shadow_changes_with_its_chips_only_behind_its_bot
);

fn a_text_color_changes_with_its_chips_only_behind_its_bot(cx: &mut TestAppContext, spot: Spot) {
    use gpui_kit::component::ActiveTheme;
    use gpui_kit::{rgb, Hsla, TextInk};
    let world = start(cx);
    let (a, b) = (world.a.id.clone(), world.b.id.clone());
    let (left, right) = two_places(cx, &world, spot);
    let saved = |cx: &mut TestAppContext, here: &Here, id: &str| {
        let id = id.to_owned();
        here.cx(cx).update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .ai_bot(&id)
                .unwrap()
                .background
        })
    };
    let looks = |cx: &mut TestAppContext, here: &Here, id: &str| {
        let pills = bounds_here(cx, here, "ai-pick-model");
        let input = bounds_here(cx, here, "ai-input");
        let (inks, halos) = here
            .cx(cx)
            .update_window(here.window, |_, window, _| {
                (window.text_inks(), window.text_halo_looks())
            })
            .unwrap();
        assert!(inks.iter().all(|(text, _)| !input.intersects(text)), "{id}");
        (
            inks.into_iter()
                .filter(|(text, _)| pills.contains(&text.center()))
                .map(|(_, ink)| ink)
                .collect::<Vec<_>>(),
            halos
                .into_iter()
                .filter(|(text, _)| pills.contains(&text.center()))
                .map(|(_, halo)| halo)
                .collect::<Vec<_>>(),
        )
    };
    click_here(cx, &right, "ai-empty-face");
    assert!(
        !found_here(cx, &right, ("ai-bot-text-color", 0usize)),
        "{spot:?}"
    );
    click_here(cx, &right, ("ai-bot-backdrop", 1usize));
    assert_eq!(saved(cx, &right, &b).as_deref(), Some("tint"), "{spot:?}");
    let (inks, _) = looks(cx, &right, &b);
    assert!(inks.is_empty(), "{spot:?} {inks:?}");

    middle_here(cx, &right, ("ai-bot-text-color", 1usize));
    for (ix, hex) in [(1usize, 0xffffff), (2, 0x000000)] {
        click_here(cx, &right, ("ai-bot-text-color", ix));
        assert_eq!(
            saved(cx, &right, &b),
            Some(format!("tint text:#{hex:06x}")),
            "{spot:?}"
        );
        let (theme_ground, theme_text) = right
            .cx(cx)
            .update(|cx| (cx.theme().background, cx.theme().foreground));
        let (inks, halos) = looks(cx, &right, &b);
        assert!(!inks.is_empty(), "{spot:?}");
        for ink in &inks {
            assert_eq!(
                *ink,
                TextInk {
                    color: rgb(hex).into(),
                    ground: theme_ground,
                    text: theme_text,
                },
                "{spot:?}"
            );
            assert_eq!(ink.paint(theme_text), Hsla::from(rgb(hex)), "{spot:?}");
        }
        assert!(halos.is_empty(), "{spot:?} {halos:?}");
        assert_eq!(saved(cx, &left, &a), None, "{spot:?}");
        let backdrop = bounds_here(cx, &right, "ai-backdrop");
        let elsewhere: Vec<_> = left
            .cx(cx)
            .update_window(left.window, |_, window, _| window.text_inks())
            .unwrap()
            .into_iter()
            .filter(|(text, _)| left.window != right.window || !backdrop.intersects(text))
            .collect();
        assert!(elsewhere.is_empty(), "{spot:?} {backdrop:?} {elsewhere:?}");
    }

    click_here(cx, &right, ("ai-bot-text-color", 0usize));
    assert_eq!(saved(cx, &right, &b).as_deref(), Some("tint"), "{spot:?}");
    let (inks, _) = looks(cx, &right, &b);
    assert!(inks.is_empty(), "{spot:?} {inks:?}");
    assert_eq!(read(cx, |s| s.error.clone()), None, "{spot:?}");
}
every_place!(
    every_place_changes_the_text_color_only_behind_its_bot,
    a_text_color_changes_with_its_chips_only_behind_its_bot
);

fn a_wide_text_shadow_stays_inside_the_round_corners_of_its_chips(
    cx: &mut TestAppContext,
    spot: Spot,
) {
    use malakt_mahoz::theme::{self, Choice};
    let world = start(cx);
    let b = world.b.id.clone();
    let (_, right) = two_places(cx, &world, spot);
    right.cx(cx).update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .update_ai_bot(
                    &b,
                    &BotPatch {
                        background: Some(Some("tint shadow:width=20,blur=20".into())),
                        ..Default::default()
                    },
                )
                .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    click_here(cx, &right, "ai-empty-face");
    middle_here(cx, &right, ("ai-bot-shadow-width", 0usize));
    assert!(
        found_here(cx, &right, ("ai-bot-shadow-width", 0usize)),
        "{spot:?}"
    );
    let mut on = right.cx(cx);
    for choice in [Choice::Light, Choice::Dark] {
        ui(&mut on, right.window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(&mut on, right.window, &format!("{spot:?} {choice:?}"));
    }
}
every_place!(
    every_place_keeps_a_wide_text_shadow_inside_the_round_corners_of_its_chips,
    a_wide_text_shadow_stays_inside_the_round_corners_of_its_chips
);

fn a_tuned_background_keeps_its_settings_while_chips_change_it_only_behind_its_bot(
    cx: &mut TestAppContext,
    spot: Spot,
) {
    let world = start(cx);
    let (a, b) = (world.a.id.clone(), world.b.id.clone());
    let (left, right) = two_places(cx, &world, spot);
    let saved = |cx: &mut TestAppContext, here: &Here, id: &str| {
        let id = id.to_owned();
        here.cx(cx).update(|cx| {
            db::shared(cx)
                .read(cx)
                .store
                .ai_bot(&id)
                .unwrap()
                .background
        })
    };
    let layers = right.cx(cx).update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let picture = db
                .store
                .add_custom_icon(
                    br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><circle cx="4" cy="4" r="3" fill="#f39"/></svg>"##,
                )
                .unwrap();
            let layers = format!(
                "fade:#8e4ec6,#3e63dd,#ffd23f,angle=90 lines:width=3,gap=20 \
                 image:{picture},veil=0,fit=contain"
            );
            db.store
                .update_ai_bot(
                    &b,
                    &BotPatch {
                        background: Some(Some(format!(
                            "{layers} sparkle:count=40,shape=heart,size=30-4 \
                             float:angle=45,shape={picture} spin:count=2,speed=0.5"
                        ))),
                        ..Default::default()
                    },
                )
                .unwrap();
            cx.notify();
            (layers, picture)
        })
    });
    let (layers, picture) = layers;
    cx.run_until_parked();
    assert!(found_here(cx, &right, "ai-backdrop-effect"), "{spot:?}");
    click_here(cx, &right, "ai-empty-face");
    let moving = format!("float:angle=45,shape={picture} spin:count=2,speed=0.5");
    click_here(cx, &right, ("ai-bot-backdrop-effect", 3usize));
    assert_eq!(
        saved(cx, &right, &b),
        Some(format!(
            "{layers} sparkle:count=40,size=4-30,shape=heart {moving} fall"
        )),
        "{spot:?}"
    );
    click_here(cx, &right, "ai-bot-backdrop-vivid");
    click_here(cx, &right, ("ai-bot-backdrop-effect", 0usize));
    assert_eq!(
        saved(cx, &right, &b),
        Some(format!("{layers} vivid {moving} fall")),
        "{spot:?}"
    );
    assert!(found_here(cx, &right, "ai-backdrop-effect"), "{spot:?}");
    click_here(cx, &right, "ai-bot-backdrop-still");
    assert_eq!(
        saved(cx, &right, &b),
        Some(format!("{layers} vivid")),
        "{spot:?}"
    );
    assert!(!found_here(cx, &right, "ai-backdrop-effect"), "{spot:?}");
    assert_eq!(saved(cx, &left, &a), None, "{spot:?}");
    assert_eq!(read(cx, |s| s.error.clone()), None, "{spot:?}");
}
every_place!(
    every_place_keeps_a_tuned_background_while_chips_change_it_only_behind_its_bot,
    a_tuned_background_keeps_its_settings_while_chips_change_it_only_behind_its_bot
);

fn press_here(cx: &mut TestAppContext, here: &Here, key: &str) {
    let mut on = here.cx(cx);
    ui(&mut on, here.window, |window, cx| window.press(key, cx));
}

fn type_here(cx: &mut TestAppContext, here: &Here, text: &str) {
    let mut on = here.cx(cx);
    ui(&mut on, here.window, |window, cx| {
        type_text(window, text, cx)
    });
}

fn pick_menu_item_here(cx: &mut TestAppContext, here: &Here, label: &str) {
    let mut on = here.cx(cx);
    pick_menu_item(&mut on, here.window, label);
}

fn pane_flag(cx: &mut TestAppContext, here: &Here, f: impl FnOnce(&AiPane) -> bool) -> bool {
    let on = here.cx(cx);
    let chat = here.chat.clone();
    on.update(|cx| f(chat.read(cx)))
}

fn escape_closes_the_looks_one_at_a_time_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let name = bot(cx, &world.first.id).name;

    click_here(cx, &here, "ai-empty-name");
    assert!(found_here(cx, &here, "ai-empty-name-input"), "{spot:?}");
    type_here(cx, &here, "q7xk2mvp");
    press_here(cx, &here, "escape");
    assert!(!found_here(cx, &here, "ai-empty-name-input"), "{spot:?}");
    assert_eq!(bot(cx, &world.first.id).name, name, "{spot:?}");

    click_here(cx, &here, "ai-empty-face");
    assert!(found_here(cx, &here, "ai-empty-looks"), "{spot:?}");
    type_here(cx, &here, "c");
    press_here(cx, &here, "escape");
    assert!(
        !found_here(cx, &here, "ai-empty-looks"),
        "{spot:?}: 検索の欄"
    );

    click_here(cx, &here, "ai-empty-face");
    click_here(cx, &here, ("ai-bot-color", 2usize));
    press_here(cx, &here, "escape");
    assert!(!found_here(cx, &here, "ai-empty-looks"), "{spot:?}: 色");

    click_here(cx, &here, "ai-empty-face");
    click_here(cx, &here, ("ai-bot-icon-choice", 4usize));
    press_here(cx, &here, "escape");
    assert!(
        !found_here(cx, &here, "ai-empty-looks"),
        "{spot:?}: アイコン"
    );
}
every_place!(
    every_place_closes_the_looks_one_at_a_time_by_escape,
    escape_closes_the_looks_one_at_a_time_here
);

fn escape_closes_one_thing_at_a_time_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());

    click_here(cx, &here, "ai-menu");
    pick_menu_item_here(cx, &here, "設定");
    assert!(pane_flag(cx, &here, |p| p.settings_open), "{spot:?}");
    press_here(cx, &here, "escape");
    assert!(!pane_flag(cx, &here, |p| p.settings_open), "{spot:?}: 設定");

    click_here(cx, &here, "ai-menu");
    pick_menu_item_here(cx, &here, "設定");
    click_here(cx, &here, ("ai-bot", 1usize));
    assert!(found_here(cx, &here, "ai-bot-name"), "{spot:?}");
    press_here(cx, &here, "escape");
    assert!(
        !found_here(cx, &here, "ai-bot-name"),
        "{spot:?}: 開いた bot の行"
    );
    assert!(
        pane_flag(cx, &here, |p| p.settings_open),
        "{spot:?}: 開いた行だけ"
    );
    click_here(cx, &here, ("ai-bot", 1usize));
    click_here(cx, &here, "ai-bot-name");
    press_here(cx, &here, "escape");
    assert!(!found_here(cx, &here, "ai-bot-name"), "{spot:?}: bot の行");
    assert!(
        pane_flag(cx, &here, |p| p.settings_open),
        "{spot:?}: bot の行だけ"
    );
    press_here(cx, &here, "escape");
    assert!(
        !pane_flag(cx, &here, |p| p.settings_open),
        "{spot:?}: 次に設定"
    );

    click_here(cx, &here, "ai-menu");
    pick_menu_item_here(cx, &here, "設定");
    click_here(cx, &here, "ai-model-open");
    let models = |cx: &mut TestAppContext| {
        let on = here.cx(cx);
        let chat = here.chat.clone();
        on.update(|cx| chat.read(cx).settings.read(cx).model_open)
    };
    assert!(models(cx), "{spot:?}");
    press_here(cx, &here, "escape");
    assert!(!models(cx), "{spot:?}: モデルの一覧");
    assert!(
        pane_flag(cx, &here, |p| p.settings_open),
        "{spot:?}: 一覧だけ"
    );
    press_here(cx, &here, "escape");
    assert!(
        !pane_flag(cx, &here, |p| p.settings_open),
        "{spot:?}: 一覧の次に設定"
    );

    click_here(cx, &here, "ai-menu");
    pick_menu_item_here(cx, &here, "AI の実行履歴");
    assert!(pane_flag(cx, &here, |p| p.side.is_some()), "{spot:?}");
    press_here(cx, &here, "escape");
    assert!(
        !pane_flag(cx, &here, |p| p.side.is_some()),
        "{spot:?}: 実行履歴"
    );

    show_chats_here(cx, &here);
    press_here(cx, &here, "escape");
    assert!(
        !pane_flag(cx, &here, |p| p.chats_drawer),
        "{spot:?}: 会話の一覧"
    );
}
every_place!(
    every_place_closes_one_thing_at_a_time_by_escape,
    escape_closes_one_thing_at_a_time_here
);

fn reply_row_here(cx: &mut TestAppContext, here: &Here) -> usize {
    let on = here.cx(cx);
    on.update(|cx| {
        here.chat
            .read(cx)
            .session()
            .read(cx)
            .items
            .iter()
            .position(|item| matches!(item, ai::Item::Assistant(_)))
            .unwrap()
    })
}

fn open_thread_here(cx: &mut TestAppContext, here: &Here, id: (&'static str, usize)) -> Here {
    click_here(cx, here, id);
    let mut on = here.cx(cx);
    on.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    on.run_until_parked();
    ui(&mut on, here.window, |_, _| {});
    thread_here(cx, here).unwrap()
}

fn thread_here(cx: &mut TestAppContext, here: &Here) -> Option<Here> {
    let on = here.cx(cx);
    let branch = on.update(|cx| here.chat.read(cx).branch())?;
    Some(Here {
        window: here.window,
        pane: here.pane,
        chat: branch,
        app: here.app.clone(),
    })
}

fn wait_for_the_last_reply_here(cx: &mut TestAppContext, here: &Here, at: usize) {
    let on = here.cx(cx);
    let answered = std::time::Instant::now();
    while !found_here(cx, here, ("ai-thread-last", at)) {
        assert!(answered.elapsed() < Duration::from_secs(2));
        cx.run_until_parked();
        on.run_until_parked();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!found_here(cx, here, ("ai-thread-busy", at)));
}

fn splits_a_thread_from_a_message_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.say_back("名前はまだ無い");
    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "名前はまだ無い");
    let (chat, _) = shown_here(cx, &here);
    let before = items_here(cx, &here);
    let row = reply_row_here(cx, &here);
    assert!(
        !found_here(cx, &here, ("ai-thread-chip", row)),
        "{spot:?}: どこで生れたか"
    );

    let thread = open_thread_here(cx, &here, ("ai-thread-open", row));
    assert!(found_here(cx, &here, "ai-thread-root"), "{spot:?}");
    let asked = world.sent_count();
    world.say_back("とんと見当がつかぬ");
    say_here(cx, &thread, "何でも薄暗い");
    wait_here(cx, &thread, "じめじめした所で");
    wait_for_the_last_reply_here(cx, &here, row);
    assert!(thread_here(cx, &here).is_some(), "{spot:?}");
    assert_eq!(items_here(cx, &here), before, "{spot:?}: 元の会話");
    assert_eq!(items_here(cx, &thread), 2, "{spot:?}");
    let sent = world.sent.lock().unwrap()[asked].to_string();
    assert!(
        sent.contains(malakt_ai::tools::THREAD_ROOT_HEAD),
        "{spot:?}"
    );
    assert!(sent.contains("名前はまだ無い"), "{spot:?}");
    let (thread_chat, bot) = shown_here(cx, &thread);
    assert_eq!(bot.as_ref(), Some(&world.a.id), "{spot:?}");
    let saved = read(cx, |s| s.threads.clone());
    assert_eq!(saved.len(), 1, "{spot:?}");
    assert_eq!(saved[0].id, thread_chat, "{spot:?}");
    assert_eq!(
        saved[0].of,
        ai::ThreadOf {
            chat: chat.clone(),
            at: row,
            root: None,
        },
        "{spot:?}"
    );
    assert_eq!(saved[0].replies, 2, "{spot:?}");
    assert!(
        read(cx, |s| s.chats.iter().all(|c| c.id != thread_chat)),
        "{spot:?}: 会話の一覧"
    );

    click_here(cx, &here, "ai-thread-close");
    assert!(thread_here(cx, &here).is_none(), "{spot:?}");
    let on = here.cx(cx);
    on.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    on.run_until_parked();
    wait_for_the_last_reply_here(cx, &here, row);
    assert!(found_here(cx, &here, ("ai-thread-chip", row)), "{spot:?}");
    assert!(found_here(cx, &here, ("ai-thread-count", row)), "{spot:?}");
    assert!(found_here(cx, &here, ("ai-thread-last", row)), "{spot:?}");
    assert!(
        !found_here(cx, &here, ("ai-thread-failed", row)),
        "{spot:?}"
    );
    let (elbow, chip) = (
        bounds_here(cx, &here, ("ai-thread-elbow", row)),
        bounds_here(cx, &here, ("ai-thread-chip", row)),
    );
    assert!(elbow.right() <= chip.left(), "{spot:?}: {elbow:?} {chip:?}");
    let again = open_thread_here(cx, &here, ("ai-thread-chip", row));
    assert_eq!(shown_here(cx, &again).0, thread_chat, "{spot:?}");
    assert_eq!(items_here(cx, &again), 2, "{spot:?}");

    press_here(cx, &again, "escape");
    assert!(thread_here(cx, &here).is_none(), "{spot:?}: Esc");
    assert_eq!(shown_here(cx, &here).0, chat, "{spot:?}");
}
every_place!(
    every_place_splits_a_thread_from_a_message,
    splits_a_thread_from_a_message_here
);

fn wait_for_items_here(cx: &mut TestAppContext, here: &Here, count: usize) {
    let asked = std::time::Instant::now();
    while items_here(cx, here) != count {
        assert!(asked.elapsed() < Duration::from_secs(2));
        std::thread::sleep(Duration::from_millis(2));
        cx.run_until_parked();
        here.cx(cx).run_until_parked();
    }
}

fn phone_continues_the_chat_before_its_last_reply(
    cx: &mut TestAppContext,
    world: &World,
    here: &Here,
    chat: &str,
) {
    use malakt_core::{chats, handover, held, talks};
    let mut phone = Store::open(&world.db.as_ref().unwrap().1).unwrap();
    let holder = json!({"phone": {"key": "h3nd8w", "name": "b3xv7t"}}).to_string();
    phone.set_setting(handover::AWAY, Some(&holder)).unwrap();
    phone.set_setting(held::LENT, Some("1")).unwrap();
    let key = chats::key(chat);
    let pc = phone.setting(&key).unwrap().unwrap();
    talks::keep(&mut phone, &key, Some(&pc), &pc).unwrap();
    let mut both: Value = serde_json::from_str(&pc).unwrap();
    for rows in ["items", "turns"] {
        both[rows].as_array_mut().unwrap().truncate(2);
    }
    let was = both.to_string();
    let theirs = [
        json!({"k": "user", "t": "n4rj9w", "at": 1}),
        json!({"k": "assistant", "t": "w5hk8d"}),
    ];
    for rows in ["items", "turns"] {
        both[rows].as_array_mut().unwrap().extend(theirs.clone());
    }
    chats::save(&mut phone, chat, &both).unwrap();
    talks::keep(&mut phone, &key, Some(&was), &pc).unwrap();
    for app in [cx.clone(), here.cx(cx)] {
        app.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                db.changed_outside();
                cx.notify();
            })
        });
        app.run_until_parked();
    }
}

fn keeps_a_thread_on_its_message_after_both_devices_continue_here(
    cx: &mut TestAppContext,
    spot: Spot,
) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    for (asked, reply, count) in [
        ("吾輩は猫である", "名前はまだ無い", 2),
        ("どこで生れたか", "とんと見当がつかぬ", 4),
    ] {
        world.say_back(reply);
        say_here(cx, &here, asked);
        wait_for_items_here(cx, &here, count);
        wait_here(cx, &here, reply);
    }
    let (chat, _) = shown_here(cx, &here);
    let thread = open_thread_here(cx, &here, ("ai-thread-open", 3usize));
    world.say_back("何でも薄暗い");
    say_here(cx, &thread, "じめじめした所で");
    wait_here(cx, &thread, "何でも薄暗い");
    wait_for_the_last_reply_here(cx, &here, 3);
    let (thread_chat, _) = shown_here(cx, &thread);
    click_here(cx, &here, "ai-thread-close");
    here.cx(cx).executor().advance_clock(Duration::from_secs(1));
    here.cx(cx).run_until_parked();

    phone_continues_the_chat_before_its_last_reply(cx, &world, &here, &chat);
    wait_for_items_here(cx, &here, 6);
    wait_for_the_last_reply_here(cx, &here, 5);
    assert!(
        !found_here(cx, &here, ("ai-thread-chip", 3usize)),
        "{spot:?}"
    );
    let again = open_thread_here(cx, &here, ("ai-thread-chip", 5usize));
    assert_eq!(shown_here(cx, &again).0, thread_chat, "{spot:?}");
    assert_eq!(items_here(cx, &again), 2, "{spot:?}");
    assert_eq!(read(cx, |s| s.threads.len()), 1, "{spot:?}");
}
every_place!(
    every_place_keeps_a_thread_on_its_message_after_both_devices_continue,
    keeps_a_thread_on_its_message_after_both_devices_continue_here
);

#[gpui_kit::test]
fn a_thread_comes_back_after_a_restart_and_goes_with_its_chat(cx: &mut TestAppContext) {
    let world = start(cx);
    let here = place(cx, &world, Spot::Right, &world.a.id.clone());
    world.say_back("名前はまだ無い");
    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "名前はまだ無い");
    let (chat, _) = shown_here(cx, &here);
    let row = reply_row_here(cx, &here);
    let thread = open_thread_here(cx, &here, ("ai-thread-open", row));
    world.say_back("とんと見当がつかぬ");
    say_here(cx, &thread, "何でも薄暗い");
    wait_here(cx, &thread, "じめじめした所で");
    let saved = read(cx, |s| s.threads.clone());
    click_here(cx, &here, "ai-thread-close");

    let config = world.config.clone();
    cx.update(|cx| ai::init(config, cx));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.threads.clone()), saved);
    let marks = cx.update(|cx| ai::shared(cx).read(cx).thread_marks(&chat, cx));
    assert_eq!(marks[&row].replies, 2);
    assert!(!marks[&row].busy);

    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.delete_chat(&chat, cx)));
    cx.run_until_parked();
    assert!(read(cx, |s| s.threads.is_empty()));
    let left = store(cx, |s| {
        s.setting(&format!("ai.chat.{}", saved[0].id)).unwrap()
    });
    assert_eq!(left, None);
}

fn opens_a_running_parallel_chat_as_a_thread_here(cx: &mut TestAppContext, spot: Spot) {
    let (dir, path, mut store) = file_store();
    let bots = three_bots(&mut store);
    let one = store
        .create_task(None, &TaskDraft::titled("それは"))
        .unwrap()
        .id;
    let mut world = start_with(cx, store, bots);
    world.db = Some((dir, path));
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let seen = |cx: &mut TestAppContext, talk: &Entity<Session>, f: &dyn Fn(&Session) -> bool| {
        for _ in 0..1500 {
            cx.run_until_parked();
            if on.update(|cx| f(talk.read(cx))) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
    say_here(cx, &here, "聞くとそれは書");
    assert!(
        seen(cx, &talk, &|s| s.busy && s.pending.is_some()),
        "{spot:?}"
    );
    world.hang_gh();
    world.routes.lock().unwrap().push_back("NEW".into());
    let text = "https://github.com/k3vq9zmt/x8w2pdln/issues/1 ばかりで";
    say_here(cx, &here, text);
    wait(cx, "じがあったばかり", |s| s.parallel.len() == 1);
    assert!(
        seen(cx, &talk, &|s| s.items.iter().any(
            |item| matches!(item, Item::User(t) if t.as_ref() == text)
        )),
        "{spot:?}"
    );
    let ix = on.update(|cx| {
        talk.read(cx)
            .items
            .iter()
            .position(|item| matches!(item, Item::User(t) if t.as_ref() == text))
            .unwrap()
    });
    let before = items_here(cx, &here);
    let (chat, _) = shown_here(cx, &here);

    let marked = (0..1500).any(|_| {
        cx.run_until_parked();
        on.run_until_parked();
        let found = on.update(|cx| {
            ai::shared(cx)
                .read(cx)
                .thread_marks(&chat, cx)
                .contains_key(&ix)
        });
        if !found {
            std::thread::sleep(Duration::from_millis(10));
        }
        found
    });
    assert!(marked, "{spot:?}");
    let thread = open_thread_here(cx, &here, ("ai-sent-parallel", ix));
    let shown = on.update(|cx| thread.chat.read(cx).session().clone());
    assert!(
        seen(cx, &shown, &|s| s.busy
            && s.thread
                == Some(ai::ThreadOf {
                    chat: chat.clone(),
                    at: ix,
                    root: None,
                })),
        "{spot:?}"
    );
    wait(cx, "じがあったばかり", |s| s.parallel.is_empty());
    assert_eq!(items_here(cx, &here), before, "{spot:?}");
    let marks = cx.update(|cx| ai::shared(cx).read(cx).thread_marks(&chat, cx));
    assert!(marks[&ix].busy, "{spot:?}");
    let on = here.cx(cx);
    on.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    on.run_until_parked();
    assert!(found_here(cx, &here, ("ai-thread-busy", ix)), "{spot:?}");
    assert!(!found_here(cx, &here, ("ai-thread-last", ix)), "{spot:?}");
    cx.update(ai::kill_all);
    cx.run_until_parked();
}
every_place!(
    every_place_opens_a_running_parallel_chat_as_a_thread,
    opens_a_running_parallel_chat_as_a_thread_here
);

fn panes_in_window(cx: &mut TestAppContext, here: &Here) -> usize {
    let mut on = here.cx(cx);
    on.update_window(here.window, |_, window, cx| {
        let main = window
            .root::<gpui_kit::base::Root>()
            .flatten()
            .and_then(|root| root.read(cx).view().clone().downcast::<MainView>().ok())
            .expect("ウィンドウの MainView");
        let main = match main.read(cx).hosted.clone() {
            Some(pane) => match pane.read(cx).panes() {
                Some(panes) => panes,
                None => return 1,
            },
            None => main,
        };
        let count = main.read(cx).layout.panes().len();
        count
    })
    .unwrap()
}

fn typing_has_focus(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    use gpui_kit::test::TestQueryExt;
    let mut typing = false;
    ui(cx, window, |window, _| {
        typing = [
            gpui_kit::Role::TextInput,
            gpui_kit::Role::MultilineTextInput,
        ]
        .into_iter()
        .flat_map(|role| window.find_all_by_role(role))
        .any(|input| input.focused() == Some(true));
    });
    typing
}

fn splits_with_ctrl_b_v_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let mut on = here.cx(cx);
    for _ in 0..2 {
        let before = panes_in_window(&mut on, &here);
        on.update_window(here.window, |_, window, cx| {
            here.chat.update(cx, |c, cx| c.focus_input(window, cx))
        })
        .unwrap();
        assert!(typing_has_focus(&mut on, here.window), "{spot:?}");
        on.simulate_keystrokes(here.window, "ctrl-b");
        assert!(!typing_has_focus(&mut on, here.window), "{spot:?}");
        on.simulate_keystrokes(here.window, "v");
        ui(&mut on, here.window, |_, _| {});
        on.simulate_keystrokes(here.window, "escape");
        ui(&mut on, here.window, |_, _| {});
        assert_eq!(panes_in_window(&mut on, &here), before + 1, "{spot:?}");
    }
    let split = panes_in_window(&mut on, &here);
    on.update_window(here.window, |_, window, cx| {
        here.chat.update(cx, |c, cx| c.focus_input(window, cx))
    })
    .unwrap();
    on.simulate_keystrokes(here.window, "ctrl-b");
    assert!(!typing_has_focus(&mut on, here.window), "{spot:?}");
    on.simulate_keystrokes(here.window, "escape");
    assert!(typing_has_focus(&mut on, here.window), "{spot:?}");
    assert_eq!(panes_in_window(&mut on, &here), split, "{spot:?}");
}
every_place!(
    every_place_splits_with_ctrl_b_v_here,
    splits_with_ctrl_b_v_here
);

const LINK_REPLY: &str =
    "どこで生れたかとんと見当がつかぬ。\n\n[吾輩は猫](https://q7xk2mvp.example/%E5%90%BE%E8%BC%A9)";

fn link_tip_here(cx: &mut TestAppContext, here: &Here) -> Option<String> {
    let mut tip = None;
    ui(cx, here.window, |window, _| {
        tip = gpui_kit::base::test_support::texts(window)
            .into_iter()
            .find(|t| t.visible() && t.path().contains(&"link-tip".into()))
            .map(|t| t.text().to_owned());
    });
    tip
}

fn shows_the_url_over_links_of_replies_here(cx: &mut TestAppContext, spot: Spot) {
    use gpui_kit::test::TestEventExt;
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    world.say_back(LINK_REPLY);
    say_here(cx, &here, "うわり");
    wait_here(cx, &here, "生れたかと");
    cx.executor().advance_clock(Duration::from_secs(1));
    let pane = here.pane;
    ui(cx, here.window, move |window, cx| {
        let text = gpui_kit::base::test_support::texts(window)
            .into_iter()
            .find(|t| {
                t.visible()
                    && t.text() == "吾輩は猫"
                    && pane.is_none_or(|pane| t.path().contains(&("pane", pane as usize).into()))
            })
            .expect("リンクの文字");
        let at = gpui_kit::point(text.bounds().left() + px(6.), text.bounds().center().y);
        window.pointer_move(at, None, cx);
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    assert_eq!(
        link_tip_here(cx, &here).as_deref(),
        Some("https://q7xk2mvp.example/吾輩"),
        "{spot:?}"
    );

    ui(cx, here.window, |window, cx| {
        window.pointer_move(gpui_kit::point(px(1.), px(1.)), None, cx);
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    assert_eq!(link_tip_here(cx, &here), None, "{spot:?}");
}
every_place!(
    every_place_shows_the_url_over_links_of_replies,
    shows_the_url_over_links_of_replies_here
);

fn until_here(cx: &mut TestAppContext, here: &Here, what: &str, f: impl Fn(&Session) -> bool) {
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    for _ in 0..3000 {
        cx.run_until_parked();
        on.run_until_parked();
        if on.update(|cx| f(talk.read(cx))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
        cx.executor().advance_clock(Duration::from_millis(100));
    }
    panic!("輩は猫である名前はまだ無: {what}");
}

#[cfg(unix)]
fn bot_terminals(cx: &mut TestAppContext) -> Vec<(u64, String)> {
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx)
            .read(cx)
            .tabs
            .iter()
            .filter(|tab| tab.bot.is_some())
            .map(|tab| (tab.id, tab.label().to_string()))
            .collect()
    })
}

#[cfg(unix)]
fn wait_terminal(cx: &mut TestAppContext, id: u64, text: &str) {
    let shown = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            malakt_mahoz::term::shared(cx)
                .read(cx)
                .tab(id)
                .map(|tab| tab.terminal.tail(50))
                .unwrap_or_default()
        })
    };
    for _ in 0..1500 {
        cx.run_until_parked();
        if shown(cx).contains(text) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("輩は猫である名前はまだ無: {text}\n{}", shown(cx));
}

#[cfg(unix)]
const SETTLED: f64 = 0.2;

#[cfg(unix)]
fn bot_opens_two_terminals(cx: &mut TestAppContext, spot: Spot) -> (World, Here, [u64; 2]) {
    let world = start(cx);
    let sh = profile("sh", "/bin/sh");
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.set_profiles(vec![sh], cx))
    });
    let here = place(cx, &world, spot, &world.a.id.clone());

    world.reply(tool_reply(
        "t1",
        "terminal",
        json!({"action": "open", "name": "q7xk2mvp", "command": "echo one-$((1+1))", "idle": SETTLED, "explain": "q7xk2mvp"}),
    ));
    world.reply(tool_reply(
        "t2",
        "terminal",
        json!({"action": "open", "name": "h3nd8wzr", "idle": SETTLED}),
    ));
    world.say_back("吾輩は猫である。");
    say_here(cx, &here, "名前はまだ無い");
    until_here(cx, &here, "どこで生れたか", |s| s.pending.is_some());
    click_here(cx, &here, "ai-allow-always");
    until_here(cx, &here, "とんと見当がつかぬ", |s| {
        !s.busy && s.pending.is_none() && !s.items.is_empty()
    });
    let tabs = bot_terminals(cx);
    assert_eq!(
        tabs.iter()
            .map(|(_, label)| label.as_str())
            .collect::<Vec<_>>(),
        [
            format!("q7xk2mvp（{}#1）", world.a.name),
            format!("h3nd8wzr（{}#2）", world.a.name)
        ],
        "{spot:?}"
    );
    let (one, two) = (tabs[0].0, tabs[1].0);
    let seen = here.cx(cx);
    seen.run_until_parked();
    let faces = seen.update(|cx| {
        let terms = malakt_mahoz::term::shared(cx).read(cx);
        [one, two].map(|id| {
            terms
                .tab(id)
                .and_then(|tab| tab.bot_id.as_ref().map(ToString::to_string))
        })
    });
    assert_eq!(
        faces,
        [Some(world.a.id.clone()), Some(world.a.id.clone())],
        "{spot:?}"
    );
    (world, here, [one, two])
}

#[cfg(unix)]
fn terminals_strip(cx: &mut TestAppContext) -> (Vec<u64>, Vec<u64>) {
    cx.update(|cx| {
        let terms = malakt_mahoz::term::shared(cx).read(cx);
        (terms.order(), terms.background())
    })
}

#[cfg(unix)]
fn drives_several_terminals_here(cx: &mut TestAppContext, spot: Spot) {
    let (world, here, [one, two]) = bot_opens_two_terminals(cx, spot);
    world.reply(tool_reply(
        "t3",
        "terminal",
        json!({"action": "send", "id": two, "text": "echo two-$((2+1))", "idle": SETTLED}),
    ));
    world.say_back("吾輩は猫である。");
    say_here(cx, &here, "名前はまだ無い");
    until_here(cx, &here, "とんと見当がつかぬ", |s| !s.busy);
    wait_terminal(cx, one, "one-2");
    wait_terminal(cx, two, "two-3");

    world.reply(tool_reply(
        "t4",
        "terminal",
        json!({"action": "read", "id": one}),
    ));
    world.reply(tool_reply(
        "t5",
        "terminal",
        json!({"action": "read", "id": two}),
    ));
    world.say_back("吾輩は猫である。");
    say_here(cx, &here, "名前はまだ無い");
    until_here(cx, &here, "とんと見当がつかぬ", |s| !s.busy);
    let screens: Vec<String> = {
        let sent = world.sent.lock().unwrap();
        sent.last().unwrap()["messages"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
            .filter(|c| c["type"] == "tool_result")
            .map(|c| {
                let result: Value =
                    serde_json::from_str(c["content"].as_str().unwrap_or_default()).unwrap();
                result["screen"].as_str().unwrap_or_default().to_owned()
            })
            .collect()
    };
    let (first, second) = (&screens[screens.len() - 2], &screens[screens.len() - 1]);
    assert!(
        first.contains("one-2") && !first.contains("two-3"),
        "{spot:?}: {first}"
    );
    assert!(
        second.contains("two-3") && !second.contains("one-2"),
        "{spot:?}: {second}"
    );
    assert_eq!(terminals_strip(cx), (vec![], vec![one, two]), "{spot:?}");
}
#[cfg(unix)]
every_place!(
    every_place_drives_several_terminals_here,
    drives_several_terminals_here
);

#[cfg(unix)]
fn reuses_a_named_terminal_and_closes_another_here(cx: &mut TestAppContext, spot: Spot) {
    let (world, here, [one, two]) = bot_opens_two_terminals(cx, spot);
    assert_eq!(terminals_strip(cx), (vec![], vec![one, two]), "{spot:?}");
    world.reply(tool_reply(
        "t6",
        "terminal",
        json!({"action": "open", "name": "h3nd8wzr", "command": "echo three-$((3+1))", "idle": SETTLED}),
    ));
    world.reply(tool_reply(
        "t7",
        "terminal",
        json!({"action": "close", "id": one}),
    ));
    world.say_back("吾輩は猫である。");
    say_here(cx, &here, "名前はまだ無い");
    until_here(cx, &here, "とんと見当がつかぬ", |s| !s.busy);
    wait_terminal(cx, two, "three-4");
    assert_eq!(
        bot_terminals(cx)
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>(),
        [two],
        "{spot:?}"
    );
    assert_eq!(terminals_strip(cx), (vec![], vec![two]), "{spot:?}");
    cx.update(|cx| malakt_mahoz::term::bot::pick(Some(two), cx));
    assert_eq!(terminals_strip(cx), (vec![two], vec![]), "{spot:?}");
}
#[cfg(unix)]
every_place!(
    every_place_reuses_a_named_terminal_and_closes_another_here,
    reuses_a_named_terminal_and_closes_another_here
);

fn hands_files_from_the_chat_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);

    world.reply(tool_reply(
        "s1",
        "stage_files",
        json!({"inputs": 1, "texts": [{"name": "p5tj2xnc.md", "content": "吾輩は猫である。"}]}),
    ));
    world.say_back("名前はまだ無い。");
    say_here(cx, &here, "どこで生れたかとんと見当がつかぬ。");
    until_here(cx, &here, "何でも薄暗い", |s| {
        s.pending.is_none() && !s.busy && !s.items.is_empty()
    });

    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let folder = on.update(|cx| talk.read(cx).staged_folder());
    assert!(folder.starts_with(&world.config.staged), "{spot:?}");
    assert_eq!(
        std::fs::read_to_string(folder.join("texts").join("p5tj2xnc.md")).unwrap(),
        "吾輩は猫である。",
        "{spot:?}"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("inputs").join("1.md")).unwrap(),
        "どこで生れたかとんと見当がつかぬ。\n",
        "{spot:?}"
    );
    let rows = on.update(|cx| {
        talk.read(cx)
            .items
            .iter()
            .filter(|item| {
                matches!(item, Item::Tool { summary, .. } if summary.as_ref() == "ファイルに書き出す: 2 件")
            })
            .count()
    });
    assert_eq!(rows, 1, "{spot:?}");
}
every_place!(
    every_place_hands_files_from_the_chat,
    hands_files_from_the_chat_here
);

fn brings_the_edit_of_a_cli_into_the_artifact_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let artifact = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .create_artifact(
                    None,
                    "q7xk2mvp",
                    malakt_core::artifact::Kind::Markdown,
                    "# 吾輩は猫である。",
                )
                .unwrap()
                .id
        })
    });
    world.reply(tool_reply(
        "s1",
        "stage_files",
        json!({"artifacts": [artifact]}),
    ));
    world.say_back("名前はまだ無い。");
    say_here(cx, &here, "どこで生れたかとんと見当がつかぬ。");
    until_here(cx, &here, "何でも薄暗い", |s| {
        s.pending.is_none() && !s.busy && !s.items.is_empty()
    });
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let folder = on.update(|cx| talk.read(cx).staged_folder());
    let page = folder.join("artifacts").join(&artifact).join("index.md");
    std::fs::write(&page, "# じめじめした所で\n").unwrap();

    world.reply(tool_reply("s2", "import_staged_artifacts", json!({})));
    world.say_back("名前はまだ無い。");
    say_here(cx, &here, "何でも薄暗い");
    let row = "CLI の変更をアーティファクトに取り込む";
    until_here(cx, &here, "ニャーニャー泣いていた", |s| {
        s.pending.is_none()
            && !s.busy
            && s.items
                .iter()
                .any(|item| matches!(item, Item::Tool { summary, .. } if summary.as_ref() == row))
    });

    let body = cx.update(|cx| {
        db::shared(cx)
            .read(cx)
            .store
            .artifact(&artifact)
            .unwrap()
            .body
    });
    assert_eq!(body, "# じめじめした所で\n", "{spot:?}");
}
every_place!(
    every_place_brings_the_edit_of_a_cli_into_the_artifact,
    brings_the_edit_of_a_cli_into_the_artifact_here
);

fn composes_a_page_and_fixes_its_markdown_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let (frame, text) = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            use malakt_core::artifact::Kind;
            let layout = "<article><malakt-slot></malakt-slot></article>";
            let frame = db
                .store
                .create_artifact(None, "q7xk2mvp", Kind::Html, layout);
            let text =
                db.store
                    .create_artifact(None, "w3n8c5rd", Kind::Markdown, "# 吾輩は猫である。");
            (frame.unwrap().id, text.unwrap().id)
        })
    });
    world.reply(tool_reply(
        "c1",
        "create_artifact",
        json!({"title": "p5tj2xnc", "frame": frame, "parts": [{"id": text}]}),
    ));
    world.reply(tool_reply(
        "c2",
        "update_artifact",
        json!({"id": text, "edits": [{"old": "吾輩は猫である。", "new": "名前はまだ無い。"}]}),
    ));
    world.say_back("どこで生れたか");
    say_here(cx, &here, "とんと見当がつかぬ。");
    until_here(cx, &here, "何でも薄暗い", |s| {
        s.pending.is_none() && !s.busy && !s.items.is_empty()
    });

    let made = cx.update(|cx| {
        let all = db::shared(cx).read(cx).store.artifacts().unwrap();
        all.iter()
            .find(|a| a.title == "p5tj2xnc")
            .unwrap()
            .id
            .clone()
    });
    let page = |cx: &mut TestAppContext| {
        cx.update(|cx| db::shared(cx).read(cx).store.artifact_page(&made).unwrap())
    };
    let shown = page(cx);
    assert!(
        shown.contains("<article><h1>名前はまだ無い。</h1></article>"),
        "{spot:?}: {shown}"
    );

    world.reply(tool_reply(
        "c3",
        "update_artifact",
        json!({"id": made, "parts": []}),
    ));
    world.say_back("じめじめした所で");
    say_here(cx, &here, "ニャーニャー泣いていた");
    until_here(cx, &here, "事だけは記憶している", |s| {
        let tools = s
            .items
            .iter()
            .filter(|item| matches!(item, Item::Tool { .. }));
        s.pending.is_none() && !s.busy && tools.count() >= 3
    });
    let bare = page(cx);
    assert!(bare.contains("<article></article>"), "{spot:?}: {bare}");
}
every_place!(
    every_place_composes_a_page_and_fixes_its_markdown,
    composes_a_page_and_fixes_its_markdown_here
);

fn gives_the_bot_the_artifact_the_user_rewrote_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.reply(tool_reply(
        "f1",
        "create_artifact",
        json!({"title": "q7xk2mvp", "kind": "markdown", "content": "# 吾輩は猫である。"}),
    ));
    world.say_back("名前はまだ無い。");
    say_here(cx, &here, "どこで生れたか");
    until_here(cx, &here, "とんと見当がつかぬ。", |s| {
        s.pending.is_none() && !s.busy && s.items.len() >= 3
    });
    let made = cx.update(|cx| {
        let all = db::shared(cx).read(cx).store.artifacts().unwrap();
        all.iter()
            .find(|a| a.title == "q7xk2mvp")
            .unwrap()
            .id
            .clone()
    });
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let patch = malakt_core::artifact::Patch {
                body: Some("# 何でも薄暗い".into()),
                ..Default::default()
            };
            db.store.update_artifact(&made, &patch).unwrap();
        })
    });

    let before = world.sent_count();
    world.say_back("じめじめした所で");
    say_here(cx, &here, "ニャーニャー泣いていた");
    until_here(cx, &here, "事だけは記憶している", |s| {
        s.pending.is_none() && !s.busy && world.sent_count() > before
    });
    let sent = world.sent.lock().unwrap();
    let head = "書き換えられたアーティファクト";
    assert!(
        !sent[before - 1]["messages"].to_string().contains(head),
        "{spot:?}"
    );
    let asked = sent.last().unwrap()["messages"].to_string();
    assert!(asked.contains(head), "{spot:?}: {asked}");
    assert!(asked.contains("# 何でも薄暗い"), "{spot:?}: {asked}");
}
every_place!(
    every_place_gives_the_bot_the_artifact_the_user_rewrote,
    gives_the_bot_the_artifact_the_user_rewrote_here
);

fn asks_which_framework_shows_the_markdown_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            use malakt_core::artifact::Kind;
            for (title, layout) in [
                ("q7xk2mvp", "<article><malakt-slot></malakt-slot></article>"),
                ("t6rc1vbn", "<section><malakt-slot></malakt-slot></section>"),
            ] {
                db.store
                    .create_artifact(None, title, Kind::Html, layout)
                    .unwrap();
            }
        })
    });
    let options = ["t6rc1vbn", "q7xk2mvp", malakt_ai::tools::NO_FRAME];
    world.reply(tool_reply(
        "c1",
        "create_artifact",
        json!({"title": "w3n8c5rd", "kind": "markdown", "content": "# 吾輩は猫である。"}),
    ));
    world.reply(json!({"stop_reason": "tool_use", "content": [
        {"type": "text", "text": "どこで生れたか"},
        {"type": "tool_use", "id": "c2", "name": "ask_choice", "input": {"options": options}},
    ]}));
    say_here(cx, &here, "とんと見当がつかぬ。");
    until_here(cx, &here, "何でも薄暗い", |s| {
        s.open_choices().is_some()
    });

    let told = world.sent.lock().unwrap().last().unwrap().to_string();
    for option in options {
        assert!(told.contains(option), "{spot:?}: {option}");
    }
    let text = cx.update(|cx| {
        let all = db::shared(cx).read(cx).store.artifacts().unwrap();
        assert_eq!(all.len(), 3, "{spot:?}");
        let text = all.iter().find(|a| a.title == "w3n8c5rd").unwrap();
        assert_eq!(text.kind, malakt_core::artifact::Kind::Markdown, "{spot:?}");
        text.id.clone()
    });

    world.reply(tool_reply(
        "c3",
        "create_artifact",
        json!({"title": "w3n8c5rd", "frame": "q7xk2mvp", "parts": [text]}),
    ));
    world.say_back("じめじめした所で");
    let on = &mut here.cx(cx);
    let ix = on
        .update(|cx| here.chat.read(cx).session().read(cx).open_choices())
        .unwrap();
    click_here(cx, &here, ("ai-choice", ix * ai::MAX_CHOICES + 1));
    until_here(cx, &here, "ニャーニャー泣いていた", |s| {
        let said = |i: &Item| matches!(i, Item::Assistant(t) if t.as_ref() == "じめじめした所で");
        !s.busy && s.items.iter().any(said)
    });
    let page = cx.update(|cx| {
        let store = &db::shared(cx).read(cx).store;
        let all = store.artifacts().unwrap();
        let made = all
            .iter()
            .find(|a| a.kind == malakt_core::artifact::Kind::Composed)
            .unwrap();
        store.artifact_page(&made.id).unwrap()
    });
    assert!(
        page.contains("<article><h1>吾輩は猫である。</h1></article>"),
        "{spot:?}: {page}"
    );
}
every_place!(
    every_place_asks_which_framework_shows_the_markdown,
    asks_which_framework_shows_the_markdown_here
);

#[cfg(unix)]
fn opens_a_page_behind_and_shows_it_from_the_tool_row_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    if matches!(spot, Spot::Window | Spot::WindowPane | Spot::Child) {
        open(cx);
    }
    let on = here.cx(cx);
    let url = "https://q7xk2mvp.example/h3nd8wzr";
    let view = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let terms = malakt_mahoz::term::shared(cx).read(cx);
            (terms.active, ai::shared(cx).read(cx).shell_place)
        })
    };
    let before = view(cx);

    world.reply(tool_reply(
        "b1",
        "browser",
        json!({"action": "open", "url": url}),
    ));
    world.say_back("吾輩は猫である。");
    say_here(cx, &here, "名前はまだ無い");
    until_here(cx, &here, "とんと見当がつかぬ", |s| {
        if s.pending.is_some() {
            return false;
        }
        !s.busy && !s.items.is_empty()
    });
    settle(cx, &on);
    let page = cx
        .update(|cx| {
            malakt_mahoz::term::shared(cx)
                .read(cx)
                .pages
                .iter()
                .find(|page| page.url == url)
                .map(|page| page.id)
        })
        .expect("ページのタブ");
    assert_eq!(view(cx), before, "{spot:?}");
    assert!(
        cx.update(|cx| malakt_mahoz::term::shared(cx)
            .read(cx)
            .order()
            .contains(&page)),
        "{spot:?}"
    );
    let summary = format!("PC のブラウザのタブ {page} で開く: {url}");
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let row = on
        .update(|cx| {
            talk.read(cx).items.iter().position(|item| {
                matches!(item, Item::Tool { summary: shown, .. } if shown.as_ref() == summary)
            })
        })
        .expect("ツールの行");

    click_here(cx, &here, ("ai-tools-shell", row));
    settle(cx, &on);
    assert_eq!(
        cx.update(|cx| malakt_mahoz::term::shared(cx).read(cx).active),
        Some(page),
        "{spot:?}"
    );
    assert!(found_here(cx, &here, "ai-shell"), "{spot:?}");
}
#[cfg(unix)]
every_place!(
    every_place_opens_a_page_behind_and_shows_it_from_the_tool_row,
    opens_a_page_behind_and_shows_it_from_the_tool_row_here
);

#[cfg(unix)]
fn continues_the_cli_in_a_terminal_here(cx: &mut TestAppContext, spot: Spot) {
    continues_the_cli(cx, spot, false);
}

#[cfg(unix)]
fn continues_the_cli_from_its_id_in_a_reply_here(cx: &mut TestAppContext, spot: Spot) {
    continues_the_cli(cx, spot, true);
}

#[cfg(unix)]
fn continues_the_cli(cx: &mut TestAppContext, spot: Spot, from_reply: bool) {
    let world = start(cx);
    let sh = profile("sh", "/bin/sh");
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.set_profiles(vec![sh], cx))
    });
    let (other, _) = open(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("k7vh9p"),
        "printf '%s\\n' \"$@\" > n4fz8c && printf 'x8gb5m\\n'\n",
    )
    .unwrap();
    let run = malakt_core::AgentRun {
        cli: "claude".into(),
        id: "q7xk2mvp".into(),
        shell: "sh".into(),
        dir: dir.path().display().to_string(),
        inner: None,
    };
    let on = here.cx(cx);
    for app in [cx.clone(), on.clone()] {
        app.update(|cx| {
            ai::shared(cx).update(cx, |s, _| s.agent_program = Some("sh ./k7vh9p".into()))
        });
    }
    let talk = match spot {
        Spot::Child => session(cx),
        _ => on.update(|cx| here.chat.read(cx).session().clone()),
    };
    let at = cx.update(|cx| {
        talk.update(cx, |s, cx| {
            s.items.push(Item::Agent(run.clone()));
            if from_reply {
                s.items
                    .push(Item::Assistant("q7xk2mvp 吾輩は猫である。".into()));
            }
            cx.notify();
            s.items.len() - 1
        })
    });
    let chip: (&str, usize) = if from_reply {
        ("agent-id-chip", 0)
    } else {
        ("ai-agent", at)
    };
    for _ in 0..300 {
        cx.run_until_parked();
        if found_here(cx, &here, chip) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    {
        let mut on = on.clone();
        on.update_window(here.window, |_, window, _| window.activate_window())
            .unwrap();
        on.run_until_parked();
    }
    click_here(cx, &here, chip);

    let terms = cx.update(|cx| malakt_mahoz::term::shared(cx));
    let resumed = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let terms = terms.read(cx);
            terms
                .active_tab()
                .is_some_and(|tab| tab.terminal.tail(50).lines().any(|l| l.ends_with("x8gb5m")))
        })
    };
    for _ in 0..1500 {
        cx.run_until_parked();
        let on = on.clone();
        on.run_until_parked();
        if resumed(cx) && found_here(cx, &here, "term-screen") {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        std::fs::read_to_string(dir.path().join("n4fz8c"))
            .as_deref()
            .ok(),
        Some("--resume\nq7xk2mvp\n"),
        "{spot:?}"
    );
    assert!(resumed(cx), "{spot:?}");
    assert_eq!(cx.update(|cx| terms.read(cx).tabs.len()), 1, "{spot:?}");
    assert!(found_here(cx, &here, "term-screen"), "{spot:?}");
    assert_eq!(
        on.update(|cx| cx.active_window()),
        Some(here.window),
        "{spot:?}"
    );
    if !matches!(spot, Spot::Child) {
        assert_ne!(cx.update(|cx| cx.active_window()), Some(other), "{spot:?}");
    }
    let first = cx.update(|cx| terms.read(cx).active_tab().map(|tab| tab.id));
    if from_reply {
        click_here(cx, &here, chip);
        keep_looking(Duration::from_millis(500), || {
            cx.run_until_parked();
            on.run_until_parked();
        });
        assert_eq!(cx.update(|cx| terms.read(cx).tabs.len()), 1, "{spot:?}");
        assert_eq!(
            cx.update(|cx| terms.read(cx).active_tab().map(|tab| tab.id)),
            first,
            "{spot:?}"
        );
        assert!(found_here(cx, &here, "term-screen"), "{spot:?}");
    }
    cx.update(|cx| malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.close_all(cx)));
}
#[cfg(unix)]
every_place!(
    every_place_continues_the_cli_in_a_terminal_here,
    continues_the_cli_in_a_terminal_here
);
#[cfg(unix)]
every_place!(
    every_place_continues_the_cli_from_its_id_in_a_reply_here,
    continues_the_cli_from_its_id_in_a_reply_here
);

static PATHS_SEEN: Mutex<Vec<(&str, std::path::PathBuf)>> = Mutex::new(Vec::new());

fn record_paths(cx: &TestAppContext) {
    cx.update(|cx| {
        cx.set_global(malakt_mahoz::path_chip::PathOs {
            reveal: |path| {
                PATHS_SEEN.lock().unwrap().push(("reveal", path.to_owned()));
                Ok(())
            },
            open: |path, _| PATHS_SEEN.lock().unwrap().push(("open", path.to_owned())),
        })
    });
}

fn path_seen(
    cx: &mut TestAppContext,
    here: &Here,
    what: &str,
    path: &std::path::Path,
    before: usize,
) -> bool {
    let on = here.cx(cx);
    for _ in 0..300 {
        cx.run_until_parked();
        on.run_until_parked();
        let seen = PATHS_SEEN.lock().unwrap();
        let count = seen.iter().filter(|(w, p)| *w == what && p == path).count();
        if count > before {
            return true;
        }
        drop(seen);
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

fn seen_count(what: &str, path: &std::path::Path) -> usize {
    PATHS_SEEN
        .lock()
        .unwrap()
        .iter()
        .filter(|(w, p)| *w == what && p == path)
        .count()
}

fn opens_a_path_in_a_reply_in_the_file_manager_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    record_paths(cx);
    record_paths(&on);
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("k3vn8rtc");
    std::fs::create_dir(&folder).unwrap();
    let file = folder.join("q7xk2mvp.pdf");
    std::fs::write(&file, "q7xk2mvp").unwrap();
    let text = format!(
        "`{}` 吾輩は猫である。`{}`",
        file.display(),
        folder.display()
    );
    let talk = match spot {
        Spot::Child => session(cx),
        _ => on.update(|cx| here.chat.read(cx).session().clone()),
    };
    cx.update(|cx| {
        talk.update(cx, |s, cx| {
            s.items.push(Item::Assistant(text.clone().into()));
            cx.notify();
        })
    });
    let chipped = on
        .update(|cx| malakt_core::markdown::with_paths(&text, malakt_mahoz::path_chip::kinds(cx)));
    let second = chipped.rfind("[`").unwrap();
    let file_chip = (malakt_mahoz::path_chip::NAME, 0usize);
    let folder_chip = (malakt_mahoz::path_chip::NAME, second);
    for _ in 0..300 {
        cx.run_until_parked();
        if found_here(cx, &here, folder_chip) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(found_here(cx, &here, file_chip), "{spot:?}");

    let before = seen_count("reveal", &file);
    click_here(cx, &here, file_chip);
    assert!(path_seen(cx, &here, "reveal", &file, before), "{spot:?}");

    let before = seen_count("open", &folder);
    click_here(cx, &here, folder_chip);
    assert!(path_seen(cx, &here, "open", &folder, before), "{spot:?}");

    let right_click = |cx: &mut TestAppContext| {
        use gpui_kit::{Modifiers, MouseButton, VisualTestContext};
        let at = bounds_here(cx, &here, file_chip).center();
        let on = here.cx(cx);
        let mut v = VisualTestContext::from_window(here.window, &on);
        v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };
    let before = seen_count("open", &file);
    right_click(cx);
    pick_menu_item_here(cx, &here, malakt_mahoz::path_chip::OPEN);
    assert!(path_seen(cx, &here, "open", &file, before), "{spot:?}");

    right_click(cx);
    pick_menu_item_here(cx, &here, malakt_mahoz::path_chip::COPY);
    on.run_until_parked();
    assert_eq!(
        on.update(|cx| cx.read_from_clipboard().and_then(|i| i.text())),
        Some(file.display().to_string()),
        "{spot:?}"
    );

    let mut on = here.cx(cx);
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(&mut on, here.window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        assert!(found_here(cx, &here, folder_chip), "{spot:?} {choice:?}");
        round_corners_show_what_is_around(&mut on, here.window, &format!("{spot:?} {choice:?}"));
    }
}
every_place!(
    every_place_opens_a_path_in_a_reply_in_the_file_manager,
    opens_a_path_in_a_reply_in_the_file_manager_here
);

fn keeps_a_long_path_chip_inside_the_reply_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_mahoz::theme::{self, Choice, Feel};

    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let mut on = here.cx(cx);
    record_paths(cx);
    record_paths(&on);
    let dir = tempfile::tempdir().unwrap();
    let folder = ["k3vn8rtcq7xk2mvp", "w9zd4hbnx2fj6lqe", "r5ty8upmc3gs7nva"]
        .iter()
        .fold(dir.path().to_path_buf(), |path, name| path.join(name));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("p2mx7qkv9dzr4wnt.pdf");
    std::fs::write(&file, "q7xk2mvp").unwrap();
    let text = format!("`{0}`  \n吾輩は猫である。  \n`{0}`", file.display());
    let second = on.update(|cx| {
        malakt_core::markdown::with_paths(&text, malakt_mahoz::path_chip::kinds(cx))
            .rfind("[`")
            .unwrap()
    });
    assert_ne!(second, 0);
    let talk = match spot {
        Spot::Child => session(cx),
        _ => on.update(|cx| here.chat.read(cx).session().clone()),
    };
    let at = cx.update(|cx| {
        talk.update(cx, |s, cx| {
            s.items.push(Item::Assistant(text.into()));
            cx.notify();
            s.items.len() - 1
        })
    });
    let chip = (malakt_mahoz::path_chip::NAME, 0usize);
    for _ in 0..300 {
        cx.run_until_parked();
        if found_here(cx, &here, chip) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    for feel in [Feel::Standard, Feel::Glass] {
        on.update(|cx| theme::set_feel(feel, cx).unwrap());
        for width in [900., 640., 480., 360.] {
            gpui_kit::VisualTestContext::from_window(here.window, &on)
                .simulate_resize(size(px(width), px(800.)));
            cx.run_until_parked();
            on.run_until_parked();
            let reply = bounds_here(cx, &here, ("ai-assistant", at));
            for offset in [0, second] {
                let shown = bounds_here(cx, &here, (malakt_mahoz::path_chip::NAME, offset));
                let row = bounds_here(cx, &here, ("path-chip-row", offset));
                assert!(
                    shown.left() >= reply.left()
                        && shown.right() <= reply.right()
                        && shown.left() >= row.left()
                        && shown.right() <= row.right(),
                    "{spot:?} {feel:?} {width}: {shown:?} {row:?} {reply:?}"
                );
            }
        }
        let before = seen_count("reveal", &file);
        click_here(cx, &here, chip);
        assert!(
            path_seen(cx, &here, "reveal", &file, before),
            "{spot:?} {feel:?}"
        );
    }
    for choice in [Choice::Light, Choice::Dark] {
        ui(&mut on, here.window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(&mut on, here.window, &format!("{spot:?} {choice:?}"));
    }
}
every_place!(
    every_place_keeps_a_long_path_chip_inside_the_reply,
    keeps_a_long_path_chip_inside_the_reply_here
);

#[cfg(unix)]
#[gpui_kit::test]
fn continuing_the_cli_keeps_the_terminal_pane_of_the_same_window(cx: &mut TestAppContext) {
    let world = start(cx);
    let sh = profile("sh", "/bin/sh");
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.set_profiles(vec![sh], cx));
        ai::shared(cx).update(cx, |s, _| s.agent_program = Some("echo".into()));
    });
    let (window, view) = open(cx);
    let term_pane = cx
        .update_window(window, |_, window, cx| {
            view.update(cx, |v, cx| {
                let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                v.pane_pick = None;
                v.put_term_in_pane(id, window, cx);
                id
            })
        })
        .unwrap();
    ui(cx, window, |_, _| {});
    let placed = cx.update(|cx| ai::shared(cx).read(cx).shell_place);
    assert!(matches!(placed, ai::ShellPlace::Pane(_)), "{placed:?}");
    let here = bot_in_new_pane(cx, window, &view, &world.a.id.clone());
    let dir = tempfile::tempdir().unwrap();
    let run = malakt_core::AgentRun {
        cli: "claude".into(),
        id: "q7xk2mvp".into(),
        shell: "sh".into(),
        dir: dir.path().display().to_string(),
        inner: None,
    };
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    let at = cx.update(|cx| {
        talk.update(cx, |s, cx| {
            s.items.push(Item::Agent(run));
            cx.notify();
            s.items.len() - 1
        })
    });
    ui(cx, window, |_, _| {});
    click_here(cx, &here, ("ai-agent", at));
    ui(cx, window, |_, _| {});

    assert_eq!(cx.update(|cx| ai::shared(cx).read(cx).shell_place), placed);
    assert_ne!(
        cx.update(|cx| talk.read(cx).shell_place),
        ai::ShellPlace::Docked
    );
    assert_eq!(
        cx.update(|cx| malakt_mahoz::term::shared(cx).read(cx).tabs.len()),
        1
    );
    ui(cx, window, |window, _| {
        assert!(window
            .within(("pane", term_pane as usize))
            .try_find("term-screen")
            .is_some());
    });
    assert!(!found_here(cx, &here, "term-screen"));
    cx.update(|cx| malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.close_all(cx)));
}

#[cfg(unix)]
fn shows_the_terminal_pane_of_another_window_here(cx: &mut TestAppContext, spot: Spot) {
    shows_the_terminal_pane_of_another_window(cx, spot, false);
}

#[cfg(unix)]
fn shows_the_terminal_pane_behind_a_tab_of_another_window_here(
    cx: &mut TestAppContext,
    spot: Spot,
) {
    shows_the_terminal_pane_of_another_window(cx, spot, true);
}

#[cfg(unix)]
fn shows_the_terminal_pane_of_another_window(cx: &mut TestAppContext, spot: Spot, behind: bool) {
    let world = start(cx);
    let sh = profile("sh", "/bin/sh");
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.set_profiles(vec![sh], cx))
    });
    let (other, view) = open(cx);
    let term_pane = cx
        .update_window(other, |_, window, cx| {
            view.update(cx, |v, cx| {
                let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                v.pane_pick = None;
                v.put_term_in_pane(id, window, cx);
                if behind {
                    v.focus_pane(id, cx);
                    let tab = v.add_pane_tab(window, cx);
                    v.pane_pick = None;
                    assert_eq!(v.layout.focus(), tab);
                }
                id
            })
        })
        .unwrap();
    ui(cx, other, |_, _| {});
    let placed = cx.update(|cx| ai::shared(cx).read(cx).shell_place);
    assert!(matches!(placed, ai::ShellPlace::Pane(_)), "{placed:?}");
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    for app in [cx.clone(), on.clone()] {
        app.update(|cx| ai::shared(cx).update(cx, |s, _| s.agent_program = Some("echo".into())));
    }
    let dir = tempfile::tempdir().unwrap();
    let run = malakt_core::AgentRun {
        cli: "claude".into(),
        id: "q7xk2mvp".into(),
        shell: "sh".into(),
        dir: dir.path().display().to_string(),
        inner: None,
    };
    let talk = match spot {
        Spot::Child => session(cx),
        _ => on.update(|cx| here.chat.read(cx).session().clone()),
    };
    let at = cx.update(|cx| {
        talk.update(cx, |s, cx| {
            s.items.push(Item::Agent(run));
            cx.notify();
            s.items.len() - 1
        })
    });
    let chip = ("ai-agent", at);
    for _ in 0..300 {
        cx.run_until_parked();
        if found_here(cx, &here, chip) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    {
        let mut on = on.clone();
        on.update_window(here.window, |_, window, _| window.activate_window())
            .unwrap();
        on.run_until_parked();
    }
    let shown = |cx: &mut TestAppContext, what: &str| {
        cx.run_until_parked();
        on.run_until_parked();
        cx.run_until_parked();
        assert_eq!(
            cx.update(|cx| ai::shared(cx).read(cx).shell_place),
            placed,
            "{spot:?}: {what}"
        );
        assert_eq!(
            cx.update(|cx| cx.active_window()),
            Some(other),
            "{spot:?}: {what}"
        );
        assert!(!found_here(cx, &here, "term-screen"), "{spot:?}: {what}");
        assert!(!found_here(cx, &here, "ai-shell-more"), "{spot:?}: {what}");
        if what == "メニュー" {
            return;
        }
        ui(cx, other, |window, _| {
            assert!(
                window
                    .within(("pane", term_pane as usize))
                    .try_find("term-screen")
                    .is_some(),
                "{spot:?}: {what}"
            );
        });
    };
    click_here(cx, &here, chip);
    shown(cx, "チップ");
    if here.pane.is_none() {
        let mut on = on.clone();
        on.update_window(here.window, |_, window, _| window.activate_window())
            .unwrap();
        on.run_until_parked();
        click_here(cx, &here, "ai-menu");
        pick_menu_item_here(cx, &here, "シェルを表示");
        shown(cx, "メニュー");
    }
    cx.update(|cx| malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.close_all(cx)));
}
#[cfg(unix)]
every_place!(
    every_place_shows_the_terminal_pane_of_another_window,
    shows_the_terminal_pane_of_another_window_here
);
#[cfg(unix)]
every_place!(
    every_place_shows_the_terminal_pane_behind_a_tab_of_another_window,
    shows_the_terminal_pane_behind_a_tab_of_another_window_here
);

fn owner_talk(cx: &mut TestAppContext, here: &Here) -> Entity<Session> {
    let chat = shown_here(cx, here).0;
    cx.update(|cx| {
        let shared = ai::shared(cx);
        let s = shared.read(cx);
        if s.chat_id() == chat {
            return shared.clone();
        }
        s.guests
            .iter()
            .map(|guest| guest.session.clone())
            .find(|guest| guest.read(cx).chat_id() == chat)
            .expect("ペインの会話")
    })
}

fn docked_talks(cx: &mut TestAppContext) -> Vec<Entity<Session>> {
    cx.update(|cx| {
        let shared = ai::shared(cx);
        let s = shared.read(cx);
        std::iter::once(shared.clone())
            .chain(s.guests.iter().map(|guest| guest.session.clone()))
            .chain(s.parallel.iter().map(|p| p.session.clone()))
            .filter(|talk| talk.read(cx).shell_place == ai::ShellPlace::Docked)
            .collect()
    })
}

fn settle(cx: &mut TestAppContext, on: &TestAppContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        on.run_until_parked();
    }
}

#[derive(Clone, Copy, PartialEq)]
enum ShellAt {
    Beside,
    Pane,
    Window,
}

fn keeps_the_terminal_with_the_bot_that_asked_here(
    cx: &mut TestAppContext,
    spot: Spot,
    shell: ShellAt,
) {
    let world = start(cx);
    let (elsewhere, view) = open(cx);
    let (left, right) = two_places(cx, &world, spot);
    let on = left.cx(cx);
    let names = [world.a.name.clone(), world.b.name.clone()];
    let sides = [&left, &right];
    let talks = [owner_talk(cx, &left), owner_talk(cx, &right)];
    assert_ne!(talks[0], talks[1], "{spot:?}");
    let command =
        malakt_ai::tools::summary(malakt_ai::tools::RUN_SHELL, &json!({"command": "q7xk2mvp"}));
    let rows: Vec<(usize, usize)> = talks
        .iter()
        .enumerate()
        .map(|(side, talk)| {
            cx.update(|cx| {
                talk.update(cx, |s, cx| {
                    for _ in 0..side {
                        s.items.push(Item::Assistant("名前はまだ無い。".into()));
                    }
                    for summary in [command.as_str(), "ターミナル 7 を開く"] {
                        s.items.push(Item::Tool {
                            summary: summary.to_owned().into(),
                            state: ai::ToolState::Done,
                            tab: None,
                        });
                        s.items.push(Item::Assistant("吾輩は猫である。".into()));
                    }
                    cx.notify();
                    (s.items.len() - 4, s.items.len() - 2)
                })
            })
        })
        .collect();
    for _ in 0..300 {
        settle(cx, &on);
        if found_here(cx, &right, ("ai-tools-shell", rows[1].1)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let front = |cx: &mut TestAppContext, here: &Here| {
        let mut on = here.cx(cx);
        on.update_window(here.window, |_, window, _| window.activate_window())
            .unwrap();
        on.run_until_parked();
    };
    let label_of = |name: &str| format!("{name}（ターミナル）");
    let owner = |cx: &mut TestAppContext| cx.update(|cx| ai::shell_owner(cx));
    let close = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            ai::shared(cx).update(cx, |s, cx| s.put_shell(ai::ShellPlace::Closed, None, cx))
        });
        settle(cx, &on);
    };

    if shell == ShellAt::Beside {
        let menu = matches!(spot, Spot::Right | Spot::Window | Spot::Child);
        for (at, ai_tab, what) in [
            (1, true, "サブの bot のコマンドの行"),
            (0, true, "隣の bot のコマンドの行"),
            (1, false, "サブの bot のターミナルの行"),
            (0, false, "隣の bot のターミナルの行"),
            (1, true, "サブの bot に戻る"),
        ] {
            let (here, other) = (sides[at], sides[1 - at]);
            front(cx, here);
            let row = if ai_tab { rows[at].0 } else { rows[at].1 };
            click_here(cx, here, ("ai-tools-shell", row));
            settle(cx, &on);
            assert_eq!(docked_talks(cx), [talks[at].clone()], "{spot:?}: {what}");
            assert_eq!(owner(cx), talks[at], "{spot:?}: {what}");
            assert!(found_here(cx, here, "ai-shell"), "{spot:?}: {what}");
            if other.pane.is_some() {
                assert!(!found_here(cx, other, "ai-shell"), "{spot:?}: {what}");
            }
            let shown = on.update(|cx| malakt_mahoz::term::shared(cx).read(cx).ai_label(cx));
            assert_eq!(shown.as_ref(), label_of(&names[at]), "{spot:?}: {what}");
            assert!(found_here(cx, here, "term-tab-ai"), "{spot:?}: {what}");
            assert_eq!(
                on.update(|cx| cx.active_window()),
                Some(here.window),
                "{spot:?}: {what}"
            );
        }
        if menu {
            front(cx, &left);
            let mut at = left.cx(cx);
            ui(&mut at, left.window, |window, cx| match left.pane {
                Some(pane) => window.within(("pane", pane as usize)).click("ai-menu", cx),
                None => window.within("ai-pane-in").click("ai-menu", cx),
            });
            pick_menu_item_here(cx, &left, "シェルを開く");
            settle(cx, &on);
            assert_eq!(docked_talks(cx), [talks[0].clone()], "{spot:?}: メニュー");
            assert_eq!(owner(cx), talks[0], "{spot:?}: メニュー");
        }
        close(cx);
        assert_eq!(docked_talks(cx).len(), 0, "{spot:?}");
    }

    if shell == ShellAt::Pane {
        let term_pane = cx
            .update_window(elsewhere, |_, window, cx| {
                view.update(cx, |v, cx| {
                    let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                    v.pane_pick = None;
                    v.put_term_in_pane(id, window, cx);
                    id
                })
            })
            .unwrap();
        ui(cx, elsewhere, |_, _| {});
        settle(cx, &on);
        let placed = cx.update(|cx| ai::shared(cx).read(cx).shell_place);
        assert!(matches!(placed, ai::ShellPlace::Pane(_)), "{placed:?}");
        for (at, ai_tab) in [(1, true), (0, true), (1, false), (1, true)] {
            let here = sides[at];
            front(cx, here);
            let row = if ai_tab { rows[at].0 } else { rows[at].1 };
            click_here(cx, here, ("ai-tools-shell", row));
            settle(cx, &on);
            let what = format!("ターミナルのペイン {at} {ai_tab}");
            assert_eq!(
                cx.update(|cx| ai::shared(cx).read(cx).shell_place),
                placed,
                "{spot:?}: {what}"
            );
            assert_eq!(docked_talks(cx).len(), 0, "{spot:?}: {what}");
            assert_eq!(owner(cx), talks[at], "{spot:?}: {what}");
            assert_eq!(
                cx.update(|cx| cx.active_window()),
                Some(elsewhere),
                "{spot:?}: {what}"
            );
            let home = cx.update(|cx| {
                let pane = view.read(cx).children[&term_pane].read(cx).bot_pane.clone();
                pane.expect("ターミナルのペイン").read(cx).session().clone()
            });
            assert_eq!(home, talks[at], "{spot:?}: {what}");
            let shown = cx.update(|cx| malakt_mahoz::term::shared(cx).read(cx).ai_label(cx));
            assert_eq!(shown.as_ref(), label_of(&names[at]), "{spot:?}: {what}");
            ui(cx, elsewhere, |window, _| {
                assert!(
                    window
                        .within(("pane", term_pane as usize))
                        .try_find("term-tab-ai")
                        .is_some(),
                    "{spot:?}: {what}"
                );
            });
            for side in sides {
                if side.window != elsewhere {
                    assert!(!found_here(cx, side, "ai-shell"), "{spot:?}: {what}");
                }
            }
        }
    }

    if shell == ShellAt::Window {
        let shell = cx.update(|cx| {
            let shell =
                malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ShellWindow, cx).unwrap();
            let at = malakt_mahoz::ipc::win_ref(shell, cx);
            ai::shared(cx).update(cx, |s, cx| {
                s.put_shell(ai::ShellPlace::Window(at), None, cx)
            });
            shell
        });
        ui(cx, shell, |_, _| {});
        settle(cx, &on);
        let placed = cx.update(|cx| ai::shared(cx).read(cx).shell_place);
        assert!(matches!(placed, ai::ShellPlace::Window(_)), "{placed:?}");
        assert_eq!(owner(cx), cx.update(|cx| ai::shared(cx)), "{spot:?}");
        for (at, ai_tab) in [(1, true), (0, true), (1, false), (1, true)] {
            let here = sides[at];
            front(cx, here);
            let row = if ai_tab { rows[at].0 } else { rows[at].1 };
            click_here(cx, here, ("ai-tools-shell", row));
            settle(cx, &on);
            let what = format!("ターミナルのウィンドウ {at} {ai_tab}");
            assert_eq!(
                cx.update(|cx| ai::shared(cx).read(cx).shell_place),
                placed,
                "{spot:?}: {what}"
            );
            assert_eq!(docked_talks(cx).len(), 0, "{spot:?}: {what}");
            assert_eq!(owner(cx), talks[at], "{spot:?}: {what}");
            assert_eq!(
                cx.update(|cx| cx.active_window()),
                Some(shell),
                "{spot:?}: {what}"
            );
            let home = cx
                .update_window(shell, |_, window, cx| {
                    let pane =
                        malakt_mahoz::window_pane(window, cx).expect("ターミナルのウィンドウ");
                    pane.read(cx).session().clone()
                })
                .unwrap();
            assert_eq!(home, talks[at], "{spot:?}: {what}");
            let shown = cx.update(|cx| malakt_mahoz::term::shared(cx).read(cx).ai_label(cx));
            assert_eq!(shown.as_ref(), label_of(&names[at]), "{spot:?}: {what}");
            ui(cx, shell, |window, _| {
                assert!(window.try_find("term-tab-ai").is_some(), "{spot:?}: {what}");
            });
            for side in sides {
                assert!(!found_here(cx, side, "ai-shell"), "{spot:?}: {what}");
            }
        }
    }
}
every_place_for_each!(every_place_keeps_the_terminal_with_the_bot_that_asked, keeps_the_terminal_with_the_bot_that_asked_here, {
    beside => ShellAt::Beside,
    pane => ShellAt::Pane,
    window => ShellAt::Window,
});

#[cfg(unix)]
fn a_terminal_opened_by_a_bot_stays_with_that_bot_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let sh = profile("sh", "/bin/sh");
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.set_profiles(vec![sh], cx))
    });
    let _tasks = open(cx);
    let (left, right) = two_places(cx, &world, spot);
    let on = left.cx(cx);
    let sides = [&left, &right];
    let talks = [owner_talk(cx, &left), owner_talk(cx, &right)];
    for (round, at) in [1, 0, 1].into_iter().enumerate() {
        let here = sides[at];
        world.reply(tool_reply(&format!("t{round}"), "open_terminal", json!({})));
        world.say_back("吾輩は猫である。");
        say_here(cx, here, "名前はまだ無い");
        until_here(cx, here, "どこで生れたか", |s| {
            s.pending.is_some() || (!s.busy && !s.items.is_empty())
        });
        let asked = on.update(|cx| here.chat.read(cx).session().read(cx).pending.is_some());
        if asked {
            click_here(cx, here, "ai-allow-always");
        }
        until_here(cx, here, "とんと見当がつかぬ", |s| {
            !s.busy && s.pending.is_none()
        });
        settle(cx, &on);
        assert_eq!(
            cx.update(|cx| malakt_mahoz::term::shared(cx).read(cx).tabs.len()),
            round + 1,
            "{spot:?}: {round}"
        );
        assert_eq!(docked_talks(cx), [talks[at].clone()], "{spot:?}: {round}");
        assert!(found_here(cx, here, "term-screen"), "{spot:?}: {round}");
        let other = sides[1 - at];
        if other.pane.is_some() {
            assert!(!found_here(cx, other, "term-screen"), "{spot:?}: {round}");
        }
    }
    cx.update(|cx| malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.close_all(cx)));
}
#[cfg(unix)]
every_place!(
    every_place_keeps_a_terminal_opened_by_a_bot_with_that_bot,
    a_terminal_opened_by_a_bot_stays_with_that_bot_here
);

#[cfg(unix)]
fn a_terminal_opened_by_a_bot_stays_in_the_terminal_pane_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let sh = profile("sh", "/bin/sh");
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.set_profiles(vec![sh], cx))
    });
    let (tasks, view) = open(cx);
    let (left, _right) = two_places(cx, &world, spot);
    let on = left.cx(cx);
    cx.update_window(tasks, |_, window, cx| {
        view.update(cx, |v, cx| {
            let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
            v.pane_pick = None;
            v.put_term_in_pane(id, window, cx);
        })
    })
    .unwrap();
    ui(cx, tasks, |_, _| {});
    settle(cx, &on);
    let placed = cx.update(|cx| ai::shared(cx).read(cx).shell_place);
    assert!(matches!(placed, ai::ShellPlace::Pane(_)), "{placed:?}");

    world.reply(tool_reply("t0", "open_terminal", json!({})));
    world.say_back("吾輩は猫である。");
    say_here(cx, &left, "名前はまだ無い");
    until_here(cx, &left, "どこで生れたか", |s| {
        s.pending.is_some() || (!s.busy && !s.items.is_empty())
    });
    let asked = on.update(|cx| left.chat.read(cx).session().read(cx).pending.is_some());
    if asked {
        click_here(cx, &left, "ai-allow-always");
    }
    until_here(cx, &left, "とんと見当がつかぬ", |s| {
        !s.busy && s.pending.is_none()
    });
    settle(cx, &on);

    assert_eq!(
        cx.update(|cx| ai::shared(cx).read(cx).shell_place),
        placed,
        "{spot:?}"
    );
    assert_eq!(docked_talks(cx).len(), 0, "{spot:?}");
    if left.window != tasks {
        assert!(!found_here(cx, &left, "ai-shell"), "{spot:?}");
    }
    cx.update(|cx| malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.close_all(cx)));
}
#[cfg(unix)]
every_place!(
    every_place_keeps_a_terminal_opened_by_a_bot_in_the_terminal_pane,
    a_terminal_opened_by_a_bot_stays_in_the_terminal_pane_here
);

fn fits_long_links_in_every_bubble_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let cx = &mut here.cx(cx);
    let body = (0..1)
        .map(|n| format!("吾輩は猫である。名前はまだ無い。q7xk{n}（https://q7xk2mvp.example/zcqb7stw/b8w3nz5r?k3vn8rtc=y9fz3wqd&q7xk2mvp=zcqb7stw{n}）どこで生れたかとんと見当がつかぬ。\n\n- zcqb{n}: https://q7xk2mvp.example/zcqb7stw/b8w3nz5r/k3vn8rtc?y9fz3wqd={n} 吾輩はここで始めて"))
        .collect::<Vec<_>>()
        .join("\n\n");
    let window = here.window;
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    let session = cx.update(|cx| here.chat.read(cx).session().clone());
    let run = malakt_core::AgentRun {
        cli: "claude".into(),
        id: "q7xk2mvp".into(),
        shell: "sh".into(),
        dir: std::env::temp_dir().to_string_lossy().into_owned(),
        inner: None,
    };
    let at = cx.update(|cx| session.read(cx).items.len());
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.agent_program = Some("claude".into());
            s.items.push(Item::User(body.clone().into()));
            s.items.push(Item::Assistant(body.clone().into()));
            s.items.push(Item::AgentTalk {
                run: run.clone(),
                prompt: "名前はまだ無い".into(),
                reply: body.clone().into(),
            });
            s.streaming = Some(body.clone());
            cx.emit(ai::TextChanged);
            cx.notify();
        })
    });
    let frame = |cx: &mut TestAppContext| frame_at(cx, window);
    let check = |cx: &mut TestAppContext, width: f32, ids: Vec<gpui_kit::ElementId>| {
        gpui_kit::VisualTestContext::from_window(window, cx)
            .simulate_resize(gpui_kit::size(px(width), px(3000.)));
        let mut seen: std::collections::HashMap<String, gpui_kit::Bounds<gpui_kit::Pixels>> =
            Default::default();
        for _ in 0..20 {
            frame(cx);
            cx.update_window(window, |_, window, _| {
                for t in gpui_kit::base::test_support::texts(window) {
                    seen.insert(format!("{:?}{}", t.path(), t.text()), t.bounds());
                }
            })
            .unwrap();
        }
        let painted: Vec<_> = seen.values().copied().collect();
        cx.update_window(window, |_, window, _| {
            let view = window.viewport_size().width;
            for id in ids {
                let Some(bubble) = window.try_find(id.clone()).map(|b| b.bounds()) else {
                    panic!("{spot:?} {width} {id:?}: 吾輩は猫である");
                };
                assert!(
                    bubble.right() <= view + px(1.),
                    "{spot:?} {width} {id:?} {bubble:?} {view:?}"
                );
                let inside: Vec<_> = painted
                    .iter()
                    .filter(|t| t.top() >= bubble.top() && t.bottom() <= bubble.bottom() + px(40.))
                    .collect();
                assert!(
                    !inside.is_empty(),
                    "{spot:?} {width} {id:?} {bubble:?} {painted:?}"
                );
                for t in &inside {
                    assert!(
                        t.left() + px(1.) >= bubble.left() && t.right() <= bubble.right() + px(1.),
                        "{spot:?} {width} {id:?} {bubble:?} {t:?}"
                    );
                }
                let last = inside.iter().map(|t| t.bottom()).max().unwrap();
                assert!(
                    bubble.bottom() - last < px(40.),
                    "{spot:?} {width} {id:?} {bubble:?} {last:?}"
                );
            }
        })
        .unwrap();
    };
    let ids = || -> Vec<gpui_kit::ElementId> {
        vec![
            ("ai-user", at).into(),
            ("ai-assistant", at + 1).into(),
            "ai-streaming".into(),
            ("ai-talk-reply", at + 2).into(),
        ]
    };
    check(cx, 420., ids());
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    let center = {
        let mut c = None;
        cx.update_window(window, |_, window, _| {
            c = Some(window.find(("ai-talk", at + 2)).bounds().center())
        })
        .unwrap();
        c.unwrap()
    };
    v.simulate_click(center, gpui_kit::Modifiers::default());
    v.run_until_parked();
    check(cx, 420., vec![("ai-talk-got", at + 2).into()]);
}

every_place!(
    every_place_fits_long_links_in_every_bubble,
    fits_long_links_in_every_bubble_here
);

fn retype_here(cx: &mut TestAppContext, here: &Here, text: &str) {
    let cx = &mut here.cx(cx);
    let chat = here.chat.clone();
    ui(cx, here.window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.press("secondary-a", cx);
        window.press("backspace", cx);
        if !text.is_empty() {
            type_text(window, text, cx);
        }
    });
}

fn send_button_here(cx: &mut TestAppContext, here: &Here) -> (bool, Option<String>) {
    let cx = &mut here.cx(cx);
    let mut out = (false, None);
    ui(cx, here.window, |window, _| {
        let found = match here.pane {
            Some(pane) => window.within(("pane", pane as usize)).try_find("ai-send"),
            None => window.try_find("ai-send"),
        };
        let send = found.expect("送信のボタン");
        out = (
            send.disabled() == Some(true),
            send.description().map(str::to_owned),
        );
    });
    out
}

fn refresh_key_here(cx: &mut TestAppContext, here: &Here, want: ai::KeyState) {
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| ai::shared(cx).update(cx, |s, cx| s.refresh_key(cx)));
    for _ in 0..500 {
        cx.run_until_parked();
        on.run_until_parked();
        if on.update(|cx| talk.read(cx).key == want) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("輩は猫である名前はまだ無: {want:?}");
}

fn greys_the_send_button_when_it_cannot_send_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let enabled = (false, Some("送信（Enter）".to_owned()));
    assert_eq!(
        send_button_here(cx, &here),
        (true, Some(ai::UNSENT_EMPTY.to_owned())),
        "{spot:?}"
    );
    retype_here(cx, &here, "   ");
    assert_eq!(
        send_button_here(cx, &here),
        (true, Some(ai::UNSENT_EMPTY.to_owned())),
        "{spot:?}"
    );
    retype_here(cx, &here, "吾輩は猫");
    assert_eq!(send_button_here(cx, &here), enabled, "{spot:?}");

    let provider = here
        .cx(cx)
        .update(|cx| here.chat.read(cx).session().read(cx).provider);
    let key = world.config.keys.get(provider).unwrap().unwrap();
    world.config.keys.delete(provider).unwrap();
    refresh_key_here(cx, &here, ai::KeyState::Missing);
    assert_eq!(
        send_button_here(cx, &here),
        (true, Some(ai::UNSENT_NO_KEY.to_owned())),
        "{spot:?}"
    );
    click_here(cx, &here, "ai-send");
    assert!(
        here.cx(cx)
            .update(|cx| here.chat.read(cx).session().read(cx).items.is_empty()),
        "{spot:?}"
    );

    world.config.keys.set(provider, &key).unwrap();
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| ai::shared(cx).update(cx, |s, cx| s.refresh_key(cx)));
    for _ in 0..500 {
        cx.run_until_parked();
        on.run_until_parked();
        if on.update(|cx| matches!(talk.read(cx).key, ai::KeyState::Present { .. })) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(send_button_here(cx, &here), enabled, "{spot:?}");

    on.update(|cx| {
        talk.update(cx, |s, cx| {
            s.busy = true;
            cx.notify();
        })
    });
    assert_eq!(send_button_here(cx, &here), enabled, "{spot:?}");
    retype_here(cx, &here, "");
    assert!(found_here(cx, &here, "ai-stop"), "{spot:?}");
    assert!(!found_here(cx, &here, "ai-send"), "{spot:?}");
    on.update(|cx| {
        talk.update(cx, |s, cx| {
            s.busy = false;
            cx.notify();
        })
    });
    assert_eq!(
        send_button_here(cx, &here),
        (true, Some(ai::UNSENT_EMPTY.to_owned())),
        "{spot:?}"
    );

    world.say_back("名前はまだ無い");
    retype_here(cx, &here, "吾輩は猫");
    click_here(cx, &here, "ai-send");
    wait_here(cx, &here, "名前はまだ");
    assert_eq!(
        send_button_here(cx, &here),
        (true, Some(ai::UNSENT_EMPTY.to_owned())),
        "{spot:?}"
    );
}
every_place!(
    every_place_greys_the_send_button_when_it_cannot_send,
    greys_the_send_button_when_it_cannot_send_here
);

fn keeps_the_bar_buttons_inside_the_bar_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_mahoz::theme::{self, Density};
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let chat = here.chat.clone();
    for density in Density::ALL {
        let mut on = here.cx(cx);
        on.update(|cx| {
            theme::set_density(density, cx).unwrap();
            ai::shared(cx).update(cx, |s, cx| s.set_auto_run(true, cx));
            cx.refresh_windows();
        });
        ui(&mut on, here.window, |_, _| {});
        let plain = bounds_here(cx, &here, "ai-bar");
        let menu = bounds_here(cx, &here, "ai-menu");
        for id in ["ai-auto-badge", "ai-new-chat", "ai-menu"] {
            let button = bounds_here(cx, &here, id);
            assert!(
                button.top() >= plain.top() && button.bottom() <= plain.bottom(),
                "{spot:?} {density:?} {id} {button:?} {plain:?}"
            );
        }
        on.update_window(here.window, |_, window, cx| {
            chat.update(cx, |c, cx| c.open_settings(window, cx))
        })
        .unwrap();
        ui(&mut on, here.window, |_, _| {});
        let bar = bounds_here(cx, &here, "ai-bar");
        assert_eq!(bar.size.height, plain.size.height, "{spot:?} {density:?}");
        for id in ["ai-auto-badge", "ai-sub-close"] {
            let button = bounds_here(cx, &here, id);
            assert!(
                button.top() >= bar.top()
                    && button.bottom() <= bar.bottom()
                    && button.right() <= bar.right(),
                "{spot:?} {density:?} {id} {button:?} {bar:?}"
            );
            assert_eq!(button.top(), menu.top(), "{spot:?} {density:?} {id}");
        }
        click_here(cx, &here, "ai-sub-close");
    }
}
every_place!(
    every_place_keeps_the_bar_buttons_inside_the_bar,
    keeps_the_bar_buttons_inside_the_bar_here
);

fn ink_contrast(text: gpui_kit::Hsla, ground: gpui_kit::Hsla) -> f32 {
    let light = |color: gpui_kit::Hsla| {
        let c = gpui_kit::Rgba::from(color);
        let channel = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
    };
    let (a, b) = (light(text), light(ground));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn painted_bubble(
    cx: &mut TestAppContext,
    here: &Here,
    id: impl Into<gpui_kit::ElementId>,
) -> (gpui_kit::Bounds<gpui_kit::Pixels>, Vec<gpui_kit::Quad>) {
    let id = id.into();
    let mut on = here.cx(cx);
    let mut bounds = gpui_kit::Bounds::default();
    ui(&mut on, here.window, |window, _| {
        bounds = match here.pane {
            Some(pane) => window
                .within(("pane", pane as usize))
                .find(id.clone())
                .bounds(),
            None => match window.within("ai-pane-in").try_find(id.clone()) {
                Some(found) => found.bounds(),
                None => window.find(id.clone()).bounds(),
            },
        }
    });
    let quads = on
        .update_window(here.window, |_, window, _| {
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|q| {
                    let b = q.bounds;
                    let near = |a: f32, b: f32| (a / scale - b).abs() <= 1.;
                    near(b.origin.x.0, f32::from(bounds.origin.x))
                        && near(b.origin.y.0, f32::from(bounds.origin.y))
                        && near(b.size.width.0, f32::from(bounds.size.width))
                        && near(b.size.height.0, f32::from(bounds.size.height))
                })
                .collect()
        })
        .unwrap();
    (bounds, quads)
}

fn bubbles_take_the_colors_of_their_own_bot_in_light_and_dark(cx: &mut TestAppContext, spot: Spot) {
    use gpui_kit::component::ActiveTheme;
    use gpui_kit::{rgb, Background, Hsla};
    let close = |painted: Background, color: Hsla| {
        painted.as_solid().is_some_and(|p| {
            let (p, c) = (gpui_kit::Rgba::from(p), gpui_kit::Rgba::from(color));
            [p.r - c.r, p.g - c.g, p.b - c.b, p.a - c.a]
                .iter()
                .all(|d| d.abs() < 0.002)
        })
    };
    use malakt_core::bots::Speaker;
    use malakt_mahoz::theme::{self, Choice};
    let world = start(cx);
    let b = world.b.id.clone();
    cx.update(|cx| theme::set_floating(true, cx).unwrap());
    let (left, right) = two_places(cx, &world, spot);
    for here in [&left, &right] {
        let on = here.cx(cx);
        let talk = on.update(|cx| here.chat.read(cx).session().clone());
        on.update(|cx| {
            talk.update(cx, |s, cx| {
                s.items.push(Item::User("吾輩は猫である。".into()));
                s.items.push(Item::Assistant("名前はまだ無い。".into()));
                cx.notify();
            })
        });
        on.run_until_parked();
    }
    right.cx(cx).update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .update_ai_bot(
                    &b,
                    &BotPatch {
                        background: Some(Some("vivid lines:#ff8fc8,#ffe4f0 shadow:alpha=1".into())),
                        bubbles: Some(Some(
                            "bot:fill=#ffe4f0,alpha=0.3,border=#ff8fc8 me:fill=#d6409f \
                             me.dark:fill=#4a1d33"
                                .into(),
                        )),
                        ..Default::default()
                    },
                )
                .unwrap();
            cx.notify();
        })
    });
    cx.run_until_parked();
    for choice in [Choice::Light, Choice::Dark] {
        for here in [&left, &right] {
            let mut on = here.cx(cx);
            ui(&mut on, here.window, |window, cx| {
                theme::set(choice, window, cx).unwrap()
            });
        }
        for here in [&left, &right] {
            let mut on = here.cx(cx);
            for _ in 0..3 {
                on.executor().advance_clock(Duration::from_secs(1));
                on.run_until_parked();
                on.simulate_window_frame(here.window);
            }
            ui(&mut on, here.window, |_, _| {});
        }
        let dark = choice == Choice::Dark;
        let on = right.cx(cx);
        let (secondary, primary, ground) = on.update(|cx| {
            let theme = cx.theme();
            (theme.secondary, theme.primary, theme.background)
        });
        let colored = on.update(|cx| {
            let bot = db::shared(cx).read(cx).store.ai_bot(&b).unwrap();
            [Speaker::Bot, Speaker::Me]
                .map(|speaker| malakt_mahoz::bubbles::colors(Some(&bot), speaker, cx))
        });
        let bot_fill = Hsla::from(rgb(0xffe4f0)).alpha(0.3);
        let me_fill = Hsla::from(rgb(if dark { 0x4a1d33 } else { 0xd6409f }));
        assert_eq!(colored[0].fill, bot_fill, "{spot:?} {choice:?}");
        assert_eq!(colored[1].fill, me_fill, "{spot:?} {choice:?}");
        let solid = |fill: Hsla| {
            let (top, under) = (gpui_kit::Rgba::from(fill), gpui_kit::Rgba::from(ground));
            let mix = |a: f32, b: f32| b + (a - b) * top.a;
            Hsla::from(gpui_kit::Rgba {
                r: mix(top.r, under.r),
                g: mix(top.g, under.g),
                b: mix(top.b, under.b),
                a: 1.,
            })
        };
        for (colors, fill) in colored.iter().zip([bot_fill, me_fill]) {
            assert!(
                ink_contrast(colors.text, solid(fill)) >= 4.5,
                "{spot:?} {choice:?} {colors:?}"
            );
        }

        let on = right.cx(cx);
        let every = on.update(|cx| {
            malakt_mahoz::bubbles::choices()
                .into_iter()
                .flatten()
                .map(|fill| {
                    let look = malakt_core::bots::BubbleLook::filled(fill);
                    let painted = malakt_mahoz::bubbles::painted(look, secondary, primary, cx);
                    (fill, ink_contrast(painted.text, painted.fill))
                })
                .collect::<Vec<_>>()
        });
        assert_eq!(every.len(), 16);
        for (fill, contrast) in every {
            assert!(contrast >= 4.5, "{spot:?} {choice:?} {fill:06x} {contrast}");
        }
        let (bot_at, quads) = painted_bubble(cx, &right, ("ai-assistant", 1usize));
        assert!(
            quads.iter().any(|q| close(q.background, bot_fill)),
            "{spot:?} {choice:?} {quads:?}"
        );
        assert!(
            quads
                .iter()
                .any(|q| close(q.border_color.into(), Hsla::from(rgb(0xff8fc8)))),
            "{spot:?} {choice:?}"
        );
        let (_, quads) = painted_bubble(cx, &right, ("ai-user", 0usize));
        assert!(
            quads.iter().any(|q| close(q.background, me_fill)),
            "{spot:?} {choice:?} {quads:?}"
        );
        let mut on = right.cx(cx);
        let halos = on
            .update_window(right.window, |_, window, _| window.text_halos())
            .unwrap();
        let inside: Vec<_> = halos
            .iter()
            .filter(|(text, _)| bot_at.contains(&text.center()))
            .collect();
        assert!(!inside.is_empty(), "{spot:?} {choice:?}");
        assert!(
            inside
                .iter()
                .all(|(_, halo)| Some(*halo) == colored[0].halo),
            "{spot:?} {choice:?} {inside:?}"
        );

        let (_, quads) = painted_bubble(cx, &left, ("ai-assistant", 1usize));
        assert!(
            quads.iter().any(|q| close(q.background, secondary)),
            "{spot:?} {choice:?} {quads:?}"
        );
        let (_, quads) = painted_bubble(cx, &left, ("ai-user", 0usize));
        assert!(
            quads.iter().any(|q| close(q.background, primary)),
            "{spot:?} {choice:?} {quads:?}"
        );
        let mut on = right.cx(cx);
        round_corners_show_what_is_around(&mut on, right.window, &format!("{spot:?} {choice:?}"));
    }
}
every_place!(
    every_place_paints_the_bubbles_in_the_colors_of_its_own_bot,
    bubbles_take_the_colors_of_their_own_bot_in_light_and_dark
);

fn middle_here(cx: &mut TestAppContext, here: &Here, id: impl Into<gpui_kit::ElementId>) {
    let chat = bounds_here(cx, here, "ai-messages");
    let target = bounds_here(cx, here, id);
    scroll_up_here(cx, here, f32::from(chat.center().y - target.center().y));
}

fn bubble_colors_chosen_in_a_place_stay_with_its_bot(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let (a, b) = (world.a.clone(), world.b.id.clone());
    let (left, right) = two_places(cx, &world, spot);
    click_here(cx, &right, "ai-empty-face");
    let mut on = right.cx(cx);
    let read =
        |on: &mut TestAppContext| on.update(|cx| db::shared(cx).read(cx).store.ai_bot(&b).unwrap());
    assert_eq!(read(&mut on).bubbles, None, "{spot:?}");
    middle_here(cx, &right, ("ai-bot-bubble-bot", 1usize));
    click_here(cx, &right, ("ai-bot-bubble-bot", 1usize));
    middle_here(cx, &right, ("ai-bot-bubble-me", 16usize));
    click_here(cx, &right, ("ai-bot-bubble-me", 16usize));
    let mut on = right.cx(cx);
    assert_eq!(
        read(&mut on).bubbles.as_deref(),
        Some("bot:fill=#fadadb me:fill=#d6409f"),
        "{spot:?}"
    );
    on.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .update_ai_bot(
                    &b,
                    &BotPatch {
                        bubbles: Some(Some("bot:fill=#123456,text=#abcdef me:fill=#d6409f".into())),
                        ..Default::default()
                    },
                )
                .unwrap();
            cx.notify();
        })
    });
    on.run_until_parked();
    middle_here(cx, &right, ("ai-bot-bubble-me", 0usize));
    click_here(cx, &right, ("ai-bot-bubble-me", 0usize));
    let mut on = right.cx(cx);
    assert_eq!(
        read(&mut on).bubbles.as_deref(),
        Some("bot:fill=#123456,text=#abcdef"),
        "{spot:?}"
    );
    assert!(
        found_here(cx, &right, ("ai-bot-bubble-bot", 17usize)),
        "{spot:?}"
    );
    let shaded = "bot:fill=#123456 bot.light:text=#abcdef bot.dark:fill=#654321";
    let on = right.cx(cx);
    on.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .update_ai_bot(
                    &b,
                    &BotPatch {
                        bubbles: Some(Some(shaded.into())),
                        ..Default::default()
                    },
                )
                .unwrap();
            cx.notify();
        })
    });
    on.run_until_parked();
    middle_here(cx, &right, ("ai-bot-bubble-bot", 17usize));
    click_here(cx, &right, ("ai-bot-bubble-bot", 17usize));
    let mut on = right.cx(cx);
    assert_eq!(read(&mut on).bubbles.as_deref(), Some(shaded), "{spot:?}");
    let on = left.cx(cx);
    assert_eq!(
        on.update(|cx| db::shared(cx).read(cx).store.ai_bot(&a.id).unwrap()),
        a,
        "{spot:?}"
    );
}
every_place!(
    every_place_keeps_bubble_colors_with_the_bot_they_were_chosen_for,
    bubble_colors_chosen_in_a_place_stay_with_its_bot
);

fn bubble_color_swatches_stay_inside_the_round_corners(cx: &mut TestAppContext, spot: Spot) {
    use malakt_mahoz::theme::{self, Choice};
    let world = start(cx);
    cx.update(|cx| theme::set_floating(true, cx).unwrap());
    let (_, right) = two_places(cx, &world, spot);
    click_here(cx, &right, "ai-empty-face");
    middle_here(cx, &right, ("ai-bot-bubble-me", 16usize));
    click_here(cx, &right, ("ai-bot-bubble-me", 16usize));
    for ix in [0usize, 1, 9, 16] {
        assert!(
            found_here(cx, &right, ("ai-bot-bubble-bot", ix)),
            "{spot:?}"
        );
        assert!(found_here(cx, &right, ("ai-bot-bubble-me", ix)), "{spot:?}");
    }
    let mut on = right.cx(cx);
    for choice in [Choice::Light, Choice::Dark] {
        ui(&mut on, right.window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(&mut on, right.window, &format!("{spot:?} {choice:?}"));
    }
}
every_place!(
    every_place_keeps_the_bubble_color_swatches_inside_the_round_corners,
    bubble_color_swatches_stay_inside_the_round_corners
);

fn text_in_a_colored_bubble_draws_links_and_code_in_its_color(cx: &mut TestAppContext, spot: Spot) {
    use gpui_kit::component::ActiveTheme;
    let world = start(cx);
    let b = world.b.id.clone();
    let (_, right) = two_places(cx, &world, spot);
    let mut on = right.cx(cx);
    let talk = on.update(|cx| right.chat.read(cx).session().clone());
    on.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .update_ai_bot(
                    &b,
                    &BotPatch {
                        bubbles: Some(Some("bot:fill=#8a1f5c,text=#ffffff".into())),
                        ..Default::default()
                    },
                )
                .unwrap();
            cx.notify();
        });
        talk.update(cx, |s, cx| {
            s.items.push(Item::User("吾輩".into()));
            s.items.push(Item::Assistant(
                "吾輩は [q7xk2mvp](https://q7xk2mvp.example) と `w3n8c5rd` である。".into(),
            ));
            cx.notify();
        })
    });
    for _ in 0..3 {
        on.executor().advance_clock(Duration::from_secs(1));
        on.run_until_parked();
        on.simulate_window_frame(right.window);
    }
    ui(&mut on, right.window, |_, _| {});
    let link = on.update(|cx| gpui_kit::Rgba::from(cx.theme().link));
    let (bubble, quads) = painted_bubble(cx, &right, ("ai-assistant", 1usize));
    assert!(!quads.is_empty(), "{spot:?}");
    let mut on = right.cx(cx);
    let (scale, underlines, all) = on
        .update_window(right.window, |_, window, _| {
            (
                window.scale_factor(),
                window.painted_underlines(),
                window.painted_quads(),
            )
        })
        .unwrap();
    let inside = |b: gpui_kit::Bounds<gpui_kit::ScaledPixels>| {
        bubble.contains(&gpui_kit::point(
            px(b.center().x.0 / scale),
            px(b.center().y.0 / scale),
        ))
    };
    let white = |color: gpui_kit::Hsla| {
        let c = gpui_kit::Rgba::from(color);
        c.r > 0.99 && c.g > 0.99 && c.b > 0.99 && c.a < 1.
    };
    let lines: Vec<_> = underlines.iter().filter(|u| inside(u.bounds)).collect();
    assert!(!lines.is_empty(), "{spot:?}");
    assert!(lines.iter().all(|u| white(u.color)), "{spot:?} {lines:?}");
    assert!(link.r < 0.99 || link.g < 0.99 || link.b < 0.99, "{spot:?}");
    assert!(
        all.iter()
            .filter(|q| inside(q.bounds)
                && q.bounds.size.width.0 / scale < f32::from(bubble.size.width) / 2.)
            .any(|q| q.background.as_solid().is_some_and(white)),
        "{spot:?}"
    );
}
every_place!(
    every_place_draws_links_and_code_in_the_text_color_of_a_colored_bubble,
    text_in_a_colored_bubble_draws_links_and_code_in_its_color
);

fn up_and_down_reach_the_ends_of_the_input_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.say_back("という考も");
    let chat = here.chat.clone();
    ui(&mut here.cx(cx), here.window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input("名前はまだ", cx);
        window.press("shift-enter", cx);
        window.input("無い。どこで生れたか", cx);
        for key in ["up", "right", "right", "shift-left", "up"] {
            window.press(key, cx);
        }
        window.input("吾輩は", cx);
        for key in ["down", "shift-left", "down"] {
            window.press(key, cx);
        }
        window.input("。", cx);
        chat.update(cx, |pane, cx| pane.submit(window, cx));
    });
    wait_here(cx, &here, "生れたかと");
    let items = here
        .cx(cx)
        .update(|cx| here.chat.read(cx).session().read(cx).items.clone());
    assert_eq!(
        items.first(),
        Some(&Item::User(
            "吾輩は名前はまだ\n無い。どこで生れたか。".into()
        )),
        "{spot:?}"
    );
}
every_place!(
    every_place_moves_to_the_ends_of_the_input_on_the_first_and_last_line,
    up_and_down_reach_the_ends_of_the_input_here
);

fn the_caret_moves_by_japanese_words_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.say_back("という考も");
    let chat = here.chat.clone();
    let word = if cfg!(target_os = "macos") {
        "alt"
    } else {
        "ctrl"
    };
    ui(&mut here.cx(cx), here.window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input("吾輩は猫である", cx);
        window.press(&format!("{word}-left"), cx);
        window.press(&format!("{word}-left"), cx);
        window.input("。", cx);
        window.press(&format!("{word}-shift-left"), cx);
        window.press(&format!("{word}-shift-left"), cx);
        window.input("名前", cx);
        window.press(&format!("{word}-right"), cx);
        window.input("、", cx);
        chat.update(cx, |pane, cx| pane.submit(window, cx));
    });
    wait_here(cx, &here, "生れたかと");
    let items = here
        .cx(cx)
        .update(|cx| here.chat.read(cx).session().read(cx).items.clone());
    assert_eq!(
        items.first(),
        Some(&Item::User("吾輩は名前で、ある".into())),
        "{spot:?}"
    );
}
every_place!(
    every_place_moves_the_caret_by_japanese_words,
    the_caret_moves_by_japanese_words_here
);

fn keeps_the_input_open_to_the_ime_while_it_tells_the_caret_here(
    cx: &mut TestAppContext,
    spot: Spot,
) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.say_back("という考も");
    let chat = here.chat.clone();
    let mut on = here.cx(cx);
    ui(&mut on, here.window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input("名前は", cx);
    });
    frame_at(&mut on, here.window);
    for composing in ["わがはい", "吾輩", "吾輩は猫"] {
        assert!(
            on.simulate_ime_composition(here.window, composing),
            "{spot:?}"
        );
        frame_at(&mut on, here.window);
    }
    let positions = on.window_ime_positions(here.window);
    assert!(!positions.is_empty(), "{spot:?}");
    assert!(
        positions.iter().all(|(_, connected)| *connected),
        "{spot:?}"
    );
    ui(&mut on, here.window, |window, cx| {
        window.input("吾輩は猫", cx);
        chat.update(cx, |pane, cx| pane.submit(window, cx));
    });
    wait_here(cx, &here, "生れたかと");
    let items = here
        .cx(cx)
        .update(|cx| here.chat.read(cx).session().read(cx).items.clone());
    assert_eq!(
        items.first(),
        Some(&Item::User("名前は吾輩は猫".into())),
        "{spot:?}"
    );
}
every_place!(
    every_place_keeps_the_input_open_to_the_ime_while_it_tells_the_caret,
    keeps_the_input_open_to_the_ime_while_it_tells_the_caret_here
);

fn picks_the_ai_of_its_own_bot_in_the_settings_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.b.id.clone());
    let choice = |cx: &mut TestAppContext, id: &str| read(cx, |s| s.bot_choice(id));
    let before = choice(cx, &world.b.id);
    let others = [world.a.id.clone(), world.first.id.clone()];
    let kept: Vec<_> = others.iter().map(|id| choice(cx, id)).collect();
    let effort = malakt_ai::Effort::ALL
        .into_iter()
        .rev()
        .find(|e| *e != before.effort)
        .unwrap();

    click_here(cx, &here, "ai-menu");
    pick_menu_item_here(cx, &here, "設定");
    click_here(cx, &here, common::effort_chip(effort));
    rest_here(cx, &here);

    assert_eq!(choice(cx, &world.b.id).effort, effort, "{spot:?}");
    let now: Vec<_> = others.iter().map(|id| choice(cx, id)).collect();
    assert_eq!(now, kept, "{spot:?}");
    let chat = here.chat.clone();
    let shown = here
        .cx(cx)
        .update(|cx| chat.read(cx).session().read(cx).effort);
    assert_eq!(shown, effort, "{spot:?}");
}
every_place!(
    every_place_picks_the_ai_of_its_own_bot_in_the_settings,
    picks_the_ai_of_its_own_bot_in_the_settings_here
);

fn sign_in_chatgpt_with_two_wsl_shells(cx: &mut TestAppContext, world: &World) {
    use malakt_mahoz::term;
    let mut account = malakt_ai::chatgpt::Account::for_this_pc();
    account.client_id = Some("oaiapp_app_test".into());
    account.email = Some("qm9z4s7s@ij8nrifm.example".into());
    account.refresh_token = Some("rt_test".into());
    account.save(&*world.config.keys).unwrap();
    let profiles: Vec<malakt_term::Profile> = ["q7xk2mvp", "h3nd8wzr"]
        .iter()
        .map(|distro| malakt_term::Profile {
            id: format!("wsl:{distro}"),
            name: (*distro).into(),
            kind: malakt_term::profile::Kind::Wsl,
            program: "wsl.exe".into(),
            args: vec!["-d".into(), (*distro).into()],
        })
        .collect();
    cx.update(|cx| {
        malakt_mahoz::usage::set_talk(
            Arc::new(|_: &malakt_ai::shell::Spec, _: &[String]| {
                Err(std::io::ErrorKind::NotFound.into())
            }),
            cx,
        );
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_profiles(profiles, cx);
            terms.set_ai_profile(Some("wsl:q7xk2mvp"), cx);
        })
    });
}

fn usage_shell_saved(cx: &mut TestAppContext) -> (Option<String>, Option<String>) {
    cx.update(|cx| {
        (
            malakt_mahoz::term::shared(cx)
                .read(cx)
                .usage_profile
                .clone(),
            db::shared(cx)
                .read(cx)
                .store
                .setting("ai.usage_shell")
                .unwrap(),
        )
    })
}

fn picks_the_usage_shell_in_the_model_settings_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_mahoz::term;
    let world = start(cx);
    sign_in_chatgpt_with_two_wsl_shells(cx, &world);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(Provider::ChatGpt, cx)));
    until_here(cx, &here, "ChatGPT のサインイン", |s| {
        s.on_chatgpt_plan()
    });
    click_here(cx, &here, "ai-menu");
    pick_menu_item_here(cx, &here, "設定");
    rest_here(cx, &here);
    wait_label_here(cx, &here, "AI のタブと同じ（q7xk2mvp）", false, spot);
    press_here(cx, &here, "escape");
    rest_here(cx, &here);
    assert!(!pane_flag(cx, &here, |p| p.settings_open), "{spot:?}");
    assert_eq!(usage_shell_saved(cx), (None, None), "{spot:?}");
    click_here(cx, &here, "ai-menu");
    pick_menu_item_here(cx, &here, "設定");
    rest_here(cx, &here);
    wait_label_here(cx, &here, "AI のタブと同じ（q7xk2mvp）", false, spot);

    click_here(cx, &here, "usage-shell-choice");
    pick_menu_item_here(cx, &here, "h3nd8wzr");
    rest_here(cx, &here);
    cx.run_until_parked();
    rest_here(cx, &here);
    let chosen =
        |cx: &mut TestAppContext| cx.update(|cx| term::shared(cx).read(cx).usage_profile.clone());
    assert_eq!(chosen(cx).as_deref(), Some("wsl:h3nd8wzr"), "{spot:?}");
    let seen = here
        .cx(cx)
        .update(|cx| term::shared(cx).read(cx).usage_profile.clone());
    assert_eq!(seen.as_deref(), Some("wsl:h3nd8wzr"), "{spot:?}");
    wait_label_here(cx, &here, "h3nd8wzr", false, spot);
    assert_eq!(
        cx.update(|cx| term::ai_shell(cx)).name(),
        "q7xk2mvp",
        "{spot:?}"
    );

    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.set_usage_profile(Some("wsl:q7xk2mvp"), cx)
        })
    });
    rest_here(cx, &here);
    let mut shown = Vec::new();
    ui(&mut here.cx(cx), here.window, |window, _| {
        shown = window
            .elements()
            .iter()
            .filter(|e| e.visible() && e.path().contains(&"usage-shell-choice-name".into()))
            .filter_map(|e| e.label().map(str::to_owned))
            .collect();
    });
    assert_eq!(shown, ["q7xk2mvp"], "{spot:?}");
    press_here(cx, &here, "escape");
    rest_here(cx, &here);
    assert!(!pane_flag(cx, &here, |p| p.settings_open), "{spot:?}");
    let kept = Some("wsl:q7xk2mvp".to_owned());
    assert_eq!(usage_shell_saved(cx), (kept.clone(), kept), "{spot:?}");
}
every_place!(
    every_place_picks_the_usage_shell_in_the_model_settings,
    picks_the_usage_shell_in_the_model_settings_here
);

fn tells_the_bot_its_tool_failed_the_same_way_again_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.reply(tool_reply("t1", "create_task", json!({})));
    world.reply(tool_reply("t2", "create_task", json!({})));
    world.say_back("吾輩は猫である。");
    say_here(cx, &here, "名前はまだ無い");
    until_here(cx, &here, "どこで生れたか", |s| {
        !s.busy && !s.items.is_empty()
    });
    let results: Vec<(String, bool)> = {
        let sent = world.sent.lock().unwrap();
        sent.last().unwrap()["messages"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
            .filter(|c| c["type"] == "tool_result")
            .map(|c| {
                (
                    c["content"].as_str().unwrap_or_default().to_owned(),
                    c["is_error"].as_bool().unwrap_or(false),
                )
            })
            .collect()
    };
    let note = malakt_ai::wire::repeated_failure_note("create_task");
    let note = note.trim();
    assert_eq!(results.len(), 2, "{spot:?}: {results:?}");
    assert!(results[0].1 && results[1].1, "{spot:?}: {results:?}");
    assert!(!results[0].0.contains(note), "{spot:?}: {}", results[0].0);
    assert!(results[1].0.contains(note), "{spot:?}: {}", results[1].0);
    assert!(
        results[1].0.starts_with(&results[0].0),
        "{spot:?}: {results:?}"
    );
}
every_place!(
    every_place_tells_the_bot_its_tool_failed_the_same_way_again,
    tells_the_bot_its_tool_failed_the_same_way_again_here
);

fn keeps_the_bot_picker_in_the_middle_of_the_bar_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_mahoz::theme;
    let world = start(cx);
    cx.update(|cx| theme::set_floating(true, cx).unwrap());
    let here = place(cx, &world, spot, &world.first.id.clone());
    let mut on = here.cx(cx);
    ui(&mut on, here.window, |_, _| {});
    let bar = bounds_here(cx, &here, "ai-bar");
    let pick = bounds_here(cx, &here, "ai-bot-pick");
    let mut top = bar.top();
    if let Some(pane) = here.pane {
        let strip = bounds_here(cx, &here, ("pane-bar", pane as usize));
        assert!(strip.bottom() <= bar.top(), "{spot:?} {strip:?} {bar:?}");
        top = top.max(strip.bottom());
    }
    let above = pick.top() - top;
    let below = bar.bottom() - pick.bottom();
    assert!(
        (above - below).abs() <= gpui_kit::px(1.),
        "{spot:?} {bar:?} {pick:?}"
    );
    assert_eq!(f32::from(above).fract(), 0., "{spot:?} {above:?}");
}
every_place!(
    every_place_keeps_the_bot_picker_in_the_middle_of_the_bar,
    keeps_the_bot_picker_in_the_middle_of_the_bar_here
);

fn list_sixty_models(cx: &mut TestAppContext, chat: Option<&Entity<AiPane>>) {
    let mut sessions = vec![session(cx)];
    if let Some(chat) = chat {
        sessions.push(cx.update(|cx| chat.read(cx).session().clone()));
    }
    for session in sessions {
        cx.update(|cx| {
            session.update(cx, |s, cx| {
                s.listed = (0..60).map(|i| format!("w8pt{i:03}").into()).collect();
                cx.notify();
            })
        });
    }
}

fn the_wheel_moves_only_the_open_list(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    pane: Option<u32>,
    page: &'static str,
    (open, row): (&'static str, &'static str),
    place: &str,
) {
    let wheel = |cx: &mut TestAppContext, over: gpui_kit::ElementId, by: f32| {
        ui(cx, window, |window, cx| {
            let delta = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(by)));
            match pane {
                Some(pane) => {
                    window
                        .within(("pane", pane as usize))
                        .scroll(over.clone(), delta, cx)
                }
                None => window.scroll(over.clone(), delta, cx),
            }
        })
    };
    let seen = |cx: &mut TestAppContext| {
        let mut rows = Vec::new();
        let mut top = px(0.);
        ui(cx, window, |window, _| {
            let mut shown = |id: gpui_kit::ElementId| match pane {
                Some(pane) => window.within(("pane", pane as usize)).try_find(id),
                None => window.try_find(id),
            };
            rows = (0..120usize)
                .filter(|ix| shown((row, *ix).into()).is_some_and(|found| found.visible()))
                .collect();
            top = shown(open.into()).unwrap().bounds().top();
        });
        (rows, top)
    };
    let middle = |rows: &[usize]| gpui_kit::ElementId::from((row, rows[rows.len() / 2]));

    let opened = seen(cx).1;
    let mut area = px(0.);
    ui(cx, window, |window, _| {
        area = match pane {
            Some(pane) => window.within(("pane", pane as usize)).find(page).bounds(),
            None => window.find(page).bounds(),
        }
        .top()
    });
    wheel(cx, open.into(), f32::from(area + px(120.) - opened));
    let (first, top) = seen(cx);
    assert!(first.len() > 2, "{place} {row}: {first:?}");
    wheel(cx, middle(&first), -120.);
    let (moved, still) = seen(cx);
    assert!(moved[0] > first[0], "{place} {row}: {moved:?}");
    assert_eq!(still, top, "{place} {row}");

    wheel(cx, middle(&moved), -100_000.);
    let (last, still) = seen(cx);
    assert!(last[0] > moved[0], "{place} {row}: {last:?}");
    assert_eq!(still, top, "{place} {row}");
    wheel(cx, middle(&last), -120.);
    assert_eq!(seen(cx), (last.clone(), top), "{place} {row}");

    wheel(cx, middle(&last), 100_000.);
    let (start, still) = seen(cx);
    assert!(start[0] <= first[0], "{place} {row}: {start:?}");
    assert_eq!(still, top, "{place} {row}");
    wheel(cx, open.into(), -40.);
    let (after, behind) = seen(cx);
    assert!(behind < top, "{place} {row}");
    assert_eq!(after[0], start[0], "{place} {row}");
    wheel(cx, middle(&after), -120.);
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(cx, window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("{place} {row} {choice:?}"));
    }
    cx.simulate_window_scale(window, 1.);
    ui(cx, window, |_, _| {});
    wheel(cx, open.into(), f32::from(opened - behind));
}

fn the_service_button_shows_how_the_service_is_paid_for_here(cx: &mut TestAppContext, spot: Spot) {
    let mut world = start(cx);
    sign_in_to_openai(&world);
    world.config.agents = Arc::new(|_| Some(vec!["acp-claude".into()]));
    cx.update(|cx| {
        ai::init(world.config.clone(), cx);
        agents_do_not_start(cx);
        ai::shared(cx).update(cx, |s, cx| {
            s.set_local_url("http://h4vz9kbc.example:1337", cx)
        });
    });
    let here = place(cx, &world, spot, &world.first.id.clone());
    for (query, provider, badge) in [
        ("ChatGPT API", "openai", "key-round"),
        ("ChatGPT サブスク", "chatgpt", "credit-card"),
        ("Claude Code ACP", "acp-claude", "square-terminal"),
        ("ローカル AI", "local", "monitor"),
    ] {
        open_services_here(cx, &here);
        type_here(cx, &here, query);
        press_here(cx, &here, "enter");
        press_here(cx, &here, "escape");
        let on = here.cx(cx);
        let chosen = on.update(|cx| here.chat.read(cx).session().read(cx).provider.as_str());
        assert_eq!(chosen, provider, "{spot:?}");
        for shown in ["key-round", "credit-card", "square-terminal", "monitor"] {
            assert_eq!(
                found_here(cx, &here, shown),
                shown == badge,
                "{spot:?}: {provider} {shown}"
            );
        }
    }
}

every_place!(
    the_service_button_shows_how_the_service_is_paid_for,
    the_service_button_shows_how_the_service_is_paid_for_here
);

fn the_service_button_names_the_kind_only_in_its_list_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let on = here.cx(cx);
    let mut seen = Vec::new();
    for width in [2400., 240.] {
        gpui_kit::VisualTestContext::from_window(here.window, &on)
            .simulate_resize(gpui_kit::size(px(width), px(800.)));
        cx.run_until_parked();
        on.run_until_parked();
        let room = bounds_here(cx, &here, "ai-pills").size.width;
        seen.push((room, found_here(cx, &here, "access-name")));
    }
    assert!(seen.iter().all(|(_, named)| !named), "{spot:?}: {seen:?}");
    gpui_kit::VisualTestContext::from_window(here.window, &on)
        .simulate_resize(gpui_kit::size(px(2400.), px(800.)));
    cx.run_until_parked();
    on.run_until_parked();
    click_here(cx, &here, "ai-pick-model");
    assert!(found_here(cx, &here, "access-name"), "{spot:?}");
}

every_place!(
    the_service_button_names_the_kind_only_in_its_list,
    the_service_button_names_the_kind_only_in_its_list_here
);

fn keeps_the_narrow_buttons_inside_the_round_corners_here(
    cx: &mut TestAppContext,
    spot: Spot,
    choice: malakt_mahoz::theme::Choice,
) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let on = &mut here.cx(cx);
    ui(on, here.window, |window, cx| {
        malakt_mahoz::theme::set(choice, window, cx).unwrap()
    });
    gpui_kit::VisualTestContext::from_window(here.window, on)
        .simulate_resize(gpui_kit::size(px(240.), px(800.)));
    cx.run_until_parked();
    on.run_until_parked();
    assert!(found_here(cx, &here, "ai-pills"), "{spot:?} {choice:?}");
    round_corners_show_what_is_around(on, here.window, &format!("{spot:?} {choice:?}"));
}
every_place_for_each!(every_place_keeps_the_narrow_buttons_inside_the_round_corners, keeps_the_narrow_buttons_inside_the_round_corners_here, {
    light => malakt_mahoz::theme::Choice::Light,
    dark => malakt_mahoz::theme::Choice::Dark,
});

const OPEN_LISTS: [(&str, &str); 2] = [
    ("ai-model-open", "ai-model"),
    ("ai-service-open", "ai-service-row"),
];

fn the_wheel_stays_in_the_open_list_of_the_bot_settings_here(
    cx: &mut TestAppContext,
    spot: Spot,
    list: (&'static str, &'static str),
) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let on = &mut here.cx(cx);
    list_sixty_models(on, Some(&here.chat));
    click_here(cx, &here, "ai-menu");
    pick_menu_item_here(cx, &here, "設定");
    click_here(cx, &here, list.0);
    on.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    the_wheel_moves_only_the_open_list(
        on,
        here.window,
        here.pane,
        "ai-chat",
        list,
        &format!("{spot:?}"),
    );
    click_here(cx, &here, list.0);
}
every_place_for_each!(every_place_keeps_the_wheel_in_the_open_list_of_the_bot_settings, the_wheel_stays_in_the_open_list_of_the_bot_settings_here, {
    models => OPEN_LISTS[0],
    services => OPEN_LISTS[1],
});

#[gpui_kit::test]
fn the_wheel_stays_in_the_open_list_of_the_settings(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx);
    list_sixty_models(cx, None);
    open_section(cx, window, &view, CustomizeSection::AiModel);
    for list in OPEN_LISTS {
        click(cx, window, list.0);
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        the_wheel_moves_only_the_open_list(cx, window, None, "appearance-scroll", list, "設定");
        click(cx, window, list.0);
    }
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_bot_in_a_pane_of_the_task_screen_shows_a_page_without_opening_the_ai_panel(
    cx: &mut TestAppContext,
) {
    let world = start(cx);
    let (window, view) = open(cx);
    let here = bot_in_new_pane(cx, window, &view, &world.a.id.clone());
    let on = here.cx(cx);
    let url = "https://q7xk2mvp.example/h3nd8wzr";
    let asked = |cx: &mut TestAppContext, args: Value, said: &str| {
        world.reply(tool_reply("b1", "browser", args));
        world.say_back("吾輩は猫である。");
        say_here(cx, &here, said);
        until_here(cx, &here, "とんと見当がつかぬ", |s| {
            s.pending.is_none() && !s.busy && !s.items.is_empty()
        });
        settle(cx, &on);
    };

    asked(cx, json!({"action": "open", "url": url}), "名前はまだ無い");
    let page = cx
        .update(|cx| {
            malakt_mahoz::term::shared(cx)
                .read(cx)
                .pages
                .iter()
                .find(|page| page.url == url)
                .map(|page| page.id)
        })
        .expect("ページのタブ");
    assert!(!cx.update(|cx| view.read(cx).ai_open));
    asked(cx, json!({"action": "show", "tab": page}), "どこで生れたか");

    assert!(!cx.update(|cx| view.read(cx).ai_open));
    assert_eq!(
        cx.update(|cx| malakt_mahoz::term::shared(cx).read(cx).active),
        Some(page)
    );
}

struct SettingsHere {
    host: TestAppContext,
    on: TestAppContext,
    window: AnyWindowHandle,
}

impl SettingsHere {
    fn open(
        cx: &mut TestAppContext,
        world: &World,
        spot: Spot,
        section: CustomizeSection,
    ) -> SettingsHere {
        let (here, mut on, view) = settings_here(cx, world, spot);
        ui(&mut on, here.window, |window, cx| {
            view.update(cx, |v, cx| v.show_appearance_section(section, window, cx))
        });
        settle_settings(&mut on, here.window);
        SettingsHere {
            host: cx.clone(),
            on,
            window: here.window,
        }
    }

    fn settle(&mut self) {
        pump(&mut self.host, &mut self.on);
    }

    fn click(&mut self, id: impl Into<gpui_kit::ElementId>) {
        click(&mut self.on, self.window, id);
        self.settle();
    }

    fn retype(&mut self, id: &'static str, text: &str) {
        retype(&mut self.on, self.window, id, text);
        self.settle();
    }

    fn press(&mut self, key: &str) {
        press(&mut self.on, self.window, key);
        self.settle();
    }

    fn owner<R>(
        &mut self,
        f: impl FnOnce(&mut Session, &mut gpui_kit::Context<Session>) -> R,
    ) -> R {
        let owner = session(&mut self.host);
        let result = self.host.update(|cx| owner.update(cx, f));
        self.settle();
        result
    }

    fn setting(&mut self, key: &str) -> Option<String> {
        store(&mut self.host, |s| s.setting(key).unwrap())
    }
}

fn a_catch_rule_changed_elsewhere_is_kept_here(
    cx: &mut TestAppContext,
    spot: Spot,
    (n, field): (usize, &'static str),
) {
    use malakt_core::catch::CatchPatch;
    let world = start(cx);
    let id = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.create_catch_rule("r6tn2wqd").unwrap().id
        })
    });
    let mut here = SettingsHere::open(cx, &world, spot, CustomizeSection::AiCatch);
    let change = |here: &mut SettingsHere, texts: &[String; 5]| {
        let [name, app, text, skip, prompt] = texts.clone().map(Some);
        let patch = CatchPatch {
            name,
            app,
            text,
            skip,
            prompt,
            ..CatchPatch::default()
        };
        here.host.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                db.store.update_catch_rule(&id, &patch).unwrap();
                cx.notify();
            })
        });
        here.settle();
    };
    let saved = |here: &mut SettingsHere| {
        let r = store(&mut here.host, |s| s.catch_rule(&id).unwrap());
        [r.name, r.app, r.text, r.skip, r.prompt]
    };
    let fold = |here: &mut SettingsHere| {
        here.click("catch-app");
        here.click(("catch-fold", 0usize));
    };
    here.click(("catch-fold", 0usize));
    let written = ["h4vz", "p7yc", "w5jz", "k3vn", "b8kt"].map(|t| format!("{t}{n}"));
    change(&mut here, &written);
    here.click(field);
    fold(&mut here);
    assert_eq!(saved(&mut here), written, "{spot:?} {field}");

    here.click(("catch-fold", 0usize));
    here.retype(field, "吾輩は猫である");
    let mut later = ["g4xp", "w3hj", "y9fz", "n3vy", "z6qm"].map(|t| format!("{t}{n}"));
    change(&mut here, &later);
    fold(&mut here);
    later[n] = "吾輩は猫である".into();
    assert_eq!(saved(&mut here), later, "{spot:?} {field}");
}
every_place_for_each!(every_place_keeps_an_open_catch_rule_changed_elsewhere, a_catch_rule_changed_elsewhere_is_kept_here, {
    name => (0, "catch-name"),
    app => (1, "catch-app"),
    text => (2, "catch-text"),
    skip => (3, "catch-skip"),
    prompt => (4, "catch-prompt"),
});

fn the_watch_instruction_changed_elsewhere_is_kept_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let mut here = SettingsHere::open(cx, &world, spot, CustomizeSection::AiGithub);
    let set = |here: &mut SettingsHere, instruction: &str| {
        let instruction = instruction.to_owned();
        here.owner(|s, cx| {
            let watch = ai::Watch {
                instruction,
                ..s.watch.clone()
            };
            s.set_watch(watch, cx)
        })
    };
    let saved = |here: &mut SettingsHere| here.setting("ai.watch.instruction").unwrap();
    let minutes = |ix: usize| ("ai-watch-minutes", ai::WATCH_MINUTES[ix] as usize);

    set(&mut here, "名前はまだ無い");
    here.click(minutes(0));
    assert_eq!(saved(&mut here), "名前はまだ無い", "{spot:?}");
    here.click("ai-watch-save");
    assert_eq!(saved(&mut here), "名前はまだ無い", "{spot:?}");

    here.retype("ai-watch-instruction", "吾輩は猫である");
    set(&mut here, "書生");
    here.click("ai-watch-save");
    assert_eq!(saved(&mut here), "吾輩は猫である", "{spot:?}");

    set(&mut here, "人間");
    here.click("ai-watch");
    assert_eq!(saved(&mut here), "人間", "{spot:?}");
    assert_eq!(here.setting("ai.watch.enabled").as_deref(), Some("0"));
    let first = ai::WATCH_MINUTES[0].to_string();
    assert_eq!(here.setting("ai.watch.minutes"), Some(first));
}
every_place!(
    every_place_keeps_the_watch_instruction_changed_elsewhere,
    the_watch_instruction_changed_elsewhere_is_kept_here
);

fn a_local_server_changed_elsewhere_is_kept_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let mut here = SettingsHere::open(cx, &world, spot, CustomizeSection::AiModel);
    here.owner(|s, cx| s.set_provider(Provider::Local, cx));
    let set = |here: &mut SettingsHere, url: &str| {
        let url = url.to_owned();
        here.owner(|s, cx| s.set_local_url(&url, cx))
    };
    let saved = |here: &mut SettingsHere| here.setting("ai.local.url").unwrap_or_default();

    set(&mut here, "http://h4vz9kbc.example:1337");
    here.click("ai-local-url");
    here.press("enter");
    assert_eq!(saved(&mut here), "http://h4vz9kbc.example:1337", "{spot:?}");

    here.retype("ai-local-url", "http://p7ycm3xs.example:1337");
    set(&mut here, "http://w5jz8nqe.example:1337");
    here.press("enter");
    assert_eq!(saved(&mut here), "http://p7ycm3xs.example:1337", "{spot:?}");
}
every_place!(
    every_place_keeps_a_local_server_changed_elsewhere,
    a_local_server_changed_elsewhere_is_kept_here
);

#[derive(Clone, Copy)]
enum OwnService {
    Untouched,
    Name,
    Url,
}

fn an_own_service_changed_elsewhere_is_kept_here(
    cx: &mut TestAppContext,
    spot: Spot,
    typed: OwnService,
) {
    use malakt_ai::provider::Shape;
    let world = start(cx);
    let mut here = SettingsHere::open(cx, &world, spot, CustomizeSection::AiModel);
    let own = here.owner(|s, cx| s.add_custom(cx)).unwrap();
    let edit = |here: &mut SettingsHere, name: &str, url: &str| {
        let (name, url) = (name.to_owned(), url.to_owned());
        here.owner(|s, cx| s.edit_custom(own, &name, &url, Shape::OpenAi, cx))
    };
    let saved = |here: &mut SettingsHere| {
        let saved: Value = serde_json::from_str(&here.setting("ai.custom").unwrap()).unwrap();
        let text = |key: &str| saved[0][key].as_str().unwrap().to_owned();
        (text("name"), text("url"))
    };

    edit(&mut here, "h4vz9kbc", "https://h4vz9kbc.example/v1");
    let kept = match typed {
        OwnService::Untouched => {
            here.click("ai-custom-name");
            here.click("ai-custom-url");
            here.press("enter");
            ("h4vz9kbc", "https://h4vz9kbc.example/v1")
        }
        OwnService::Name => {
            here.retype("ai-custom-name", "p7ycm3xs");
            edit(&mut here, "h4vz9kbc", "https://w5jz8nqe.example/v1");
            here.press("enter");
            ("p7ycm3xs", "https://w5jz8nqe.example/v1")
        }
        OwnService::Url => {
            here.retype("ai-custom-url", "https://k3vn8rtc.example/v1");
            edit(&mut here, "b8kt5rwm", "https://h4vz9kbc.example/v1");
            here.click(("ai-custom-shape", 0usize));
            ("b8kt5rwm", "https://k3vn8rtc.example/v1")
        }
    };
    let (name, url) = saved(&mut here);
    assert_eq!((name.as_str(), url.as_str()), kept, "{spot:?}");
}
every_place_for_each!(every_place_keeps_an_own_service_changed_elsewhere, an_own_service_changed_elsewhere_is_kept_here, {
    untouched => OwnService::Untouched,
    name => OwnService::Name,
    url => OwnService::Url,
});

fn the_chat_settings_show_the_own_service_of_the_chat_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_ai::provider::Shape;
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let on = &mut here.cx(cx);
    let owner = session(cx);
    let own = ["h4vz9kbc", "p7ycm3xs"].map(|name| {
        cx.update(|cx| {
            owner.update(cx, |s, cx| {
                let own = s.add_custom(cx).unwrap();
                let url = format!("https://{name}.example/v1");
                s.edit_custom(own, name, &url, Shape::OpenAi, cx);
                own
            })
        })
    });
    let saved = |cx: &mut TestAppContext| store(cx, |s| s.setting("ai.custom").unwrap());
    let before = saved(cx);
    pump(cx, on);
    click_here(cx, &here, "ai-menu");
    pick_menu_item_here(cx, &here, "設定");
    for (own, name) in own.into_iter().zip(["h4vz9kbc", "p7ycm3xs"]) {
        let chat = here.chat.clone();
        ui(on, here.window, |_, cx| {
            let session = chat.read(cx).session().clone();
            session.update(cx, |s, cx| s.set_provider(own, cx));
        });
        pump(cx, on);
        for (field, text) in [
            ("ai-custom-name", name.to_owned()),
            ("ai-custom-url", format!("https://{name}.example/v1")),
        ] {
            click_here(cx, &here, field);
            press(on, here.window, "secondary-a");
            press(on, here.window, "secondary-c");
            let shown = on.read_from_clipboard().and_then(|item| item.text());
            assert_eq!(shown, Some(text), "{spot:?}");
        }
        press(on, here.window, "enter");
        pump(cx, on);
        assert_eq!(saved(cx), before, "{spot:?}");
    }
}
every_place!(
    every_place_shows_the_own_service_of_the_chat_in_its_settings,
    the_chat_settings_show_the_own_service_of_the_chat_here
);

fn a_long_text_is_saved_here(
    cx: &mut TestAppContext,
    spot: Spot,
    (n, field, other): (usize, &'static str, &'static str),
) {
    let world = start(cx);
    let long = "吾輩".repeat(5000);

    let mut here = SettingsHere::open(cx, &world, spot, CustomizeSection::AiBots);
    here.click(("ai-bot-fold", 1usize));
    here.click(field);
    here.press("secondary-a");
    let pasted = gpui_kit::ClipboardItem::new_string(long.clone());
    here.on.write_to_clipboard(pasted);
    here.press("secondary-v");
    if n == 0 {
        here.click(other);
    }
    here.click(("ai-bot-fold", 1usize));
    let saved = bot(cx, &world.a.id);
    assert_eq!(
        [saved.name, saved.instructions][n],
        long,
        "{spot:?} {field}"
    );
    here.click(("ai-bot-fold", 1usize));
    let kept = format!("書生{n}");
    here.retype(field, &kept);
    if n == 0 {
        here.click(other);
    }
    here.click(("ai-bot-fold", 1usize));
    let saved = bot(cx, &world.a.id);
    assert_eq!([saved.name, saved.instructions][n], kept, "{spot:?}");
}
every_place_for_each!(every_place_saves_a_long_text, a_long_text_is_saved_here, {
    name => (0, "ai-bot-name", "ai-bot-text"),
    instructions => (1, "ai-bot-text", "ai-bot-name"),
});

fn a_refused_text_stays_in_its_row_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store.create_catch_rule("h4vz9kbc").unwrap();
            db.store.create_catch_rule("r6tn2wqd").unwrap();
        })
    });
    let shown = |here: &mut SettingsHere, id: &'static str| {
        here.click(id);
        copy_all(&mut here.on, here.window)
    };
    let mut here = SettingsHere::open(cx, &world, spot, CustomizeSection::AiCatch);
    here.click(("catch-fold", 0usize));
    here.retype("catch-text", "(");
    here.retype("catch-prompt", "吾輩は猫である");
    for leave in [0usize, 1] {
        here.click(("catch-fold", leave));
        assert_eq!(shown(&mut here, "catch-text"), "(", "{spot:?}");
        assert_eq!(shown(&mut here, "catch-prompt"), "吾輩は猫である");
    }
    here.retype("catch-text", "人間");
    here.click(("catch-fold", 0usize));
    let saved = store(cx, |s| s.catch_rules().unwrap());
    let saved = saved.into_iter().find(|r| r.text == "人間").unwrap();
    assert_eq!(saved.prompt, "吾輩は猫である");
}
every_place!(
    every_place_keeps_a_refused_text_in_its_row,
    a_refused_text_stays_in_its_row_here
);

fn said_over(cx: &mut TestAppContext, here: &Here, ix: usize) -> Vec<String> {
    use gpui_kit::test::TestEventExt;
    let row = ["ai-user", "ai-assistant"][ix];
    let at = bounds_here(cx, here, (row, ix)).center();
    ui(&mut here.cx(cx), here.window, |window, cx| {
        window.pointer_move(at, None, cx);
    });
    pump(cx, &mut here.cx(cx));
    let mut said = Vec::new();
    ui(&mut here.cx(cx), here.window, |window, _| {
        let found = match here.pane {
            Some(pane) => window.within(("pane", pane as usize)).find(("ai-said", ix)),
            None => window.find(("ai-said", ix)),
        };
        said = found.label().map(str::to_owned).into_iter().collect();
    });
    said
}

fn a_message_shows_its_time_over_it_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_core::view::ChatTime;
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.say_back("名前はまだ無い。");
    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "名前はまだ無い");
    for ix in [0, 1] {
        assert_eq!(said_over(cx, &here, ix), ["たった今"], "{spot:?} {ix}");
    }
    said_over(cx, &here, 0);
    let on = &mut here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, _| *s.item_times.get_mut(&1).unwrap() -= 7_200_000));
    assert_ne!(said_over(cx, &here, 1), ["たった今"], "{spot:?}");
    on.update(|cx| {
        talk.update(cx, |s, _| {
            *s.item_times.get_mut(&1).unwrap() = malakt_core::model::now_ms()
        })
    });
    cx.update(|cx| {
        malakt_mahoz::theme::set_chat_time(ChatTime::Absolute, cx).unwrap();
    });
    pump(cx, &mut here.cx(cx));
    for ix in [0, 1] {
        let shown = said_over(cx, &here, ix);
        assert!(shown[0].starts_with("今日 "), "{spot:?} {ix} {shown:?}");
    }
}
every_place!(
    every_place_shows_the_time_of_a_message,
    a_message_shows_its_time_over_it_here
);

#[gpui_kit::test]
fn a_message_with_a_task_shows_its_time_over_its_words(cx: &mut TestAppContext) {
    use gpui_kit::test::TestEventExt;
    let world = start(cx);
    let here = place(cx, &world, Spot::Right, &world.a.id.clone());
    world.say_back("名前はまだ無い。");
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    let task = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            db.store
                .create_task(None, &TaskDraft::titled("吾輩"))
                .unwrap()
        })
    });
    cx.update(|cx| talk.update(cx, |s, cx| s.attach_task(&task.id, "吾輩".into(), cx)));
    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "名前はまだ無い");
    let at = bounds_here(cx, &here, ("ai-user", 1usize)).center();
    ui(cx, here.window, |window, cx| {
        window.pointer_move(at, None, cx)
    });
    cx.run_until_parked();
    ui(cx, here.window, |window, _| {
        let found = window.find(("ai-said", 1usize));
        assert_eq!(found.label(), Some("たった今"));
    });
}

fn the_chat_time_chosen_stays_here(cx: &mut TestAppContext, spot: Spot) {
    use malakt_core::view::ChatTime;
    let world = start(cx);
    let mut here = SettingsHere::open(cx, &world, spot, CustomizeSection::Display);
    assert_eq!(here.setting("chat.time"), None, "{spot:?}");
    reveal_settings(&mut here.on, here.window, ("chat-time", 1usize), -120.);
    here.click(("chat-time", 1usize));
    assert_eq!(here.setting("chat.time").as_deref(), Some("absolute"));
    here.host.update(|cx| {
        malakt_mahoz::theme::set_chat_time(ChatTime::Relative, cx).unwrap();
    });
    here.settle();
    here.press("escape");
    assert_eq!(here.setting("chat.time"), None, "{spot:?}");
}
every_place!(
    every_place_keeps_the_chosen_chat_time,
    the_chat_time_chosen_stays_here
);

#[cfg(unix)]
fn a_waiting_message_to_an_agent_is_put_in_parallel_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let agent = common::add_agent_command(cx, &common::acp_agent_that_waits(dir.path()));
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = &mut here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    on.update(|cx| talk.update(cx, |s, cx| s.set_provider(agent, cx)));
    pump(cx, on);
    let asked = dir.path().join("asked");
    let asks = |cx: &mut TestAppContext, count: usize| {
        for _ in 0..1500 {
            cx.run_until_parked();
            here.cx(cx).run_until_parked();
            let told = std::fs::read_to_string(&asked).unwrap_or_default();
            if told.lines().count() >= count {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{spot:?} {count}");
    };
    say_here(cx, &here, "吾輩は猫である");
    asks(cx, 1);
    say_here(cx, &here, "どこで生れたか");
    asks(cx, 2);
    for _ in 0..1500 {
        pump(cx, on);
        if found_here(cx, &here, ("ai-waiting-parallel", 1usize)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!dir.path().join("gate").exists(), "{spot:?}");
    click_here(cx, &here, ("ai-waiting-parallel", 1usize));
    pump(cx, on);
    asks(cx, 3);
    std::fs::write(dir.path().join("gate"), "").unwrap();
    wait_here(cx, &here, "人間");
}
#[cfg(unix)]
every_place!(
    every_place_puts_a_waiting_message_to_an_agent_in_parallel,
    a_waiting_message_to_an_agent_is_put_in_parallel_here
);

fn edits_a_message_here(cx: &mut TestAppContext, world: &World, here: &Here, text: &str) {
    let on = &mut here.cx(cx);
    world.say_back("書生");
    click_here(cx, here, ("ai-edit", 0usize));
    pump(cx, on);
    press(on, here.window, "secondary-a");
    input(on, here.window, text);
}

fn a_message_edited_before_a_new_chat_is_saved_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = &mut here.cx(cx);
    world.say_back("書生");
    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "名前はまだ無い");
    let (old, _) = shown_here(cx, &here);
    edits_a_message_here(cx, &world, &here, "どこで生れたか");
    click_here(cx, &here, "ai-new-chat");
    pump(cx, on);
    assert_ne!(shown_here(cx, &here).0, old, "{spot:?}");
    let kept = format!("ai.chat.{old}");
    for _ in 0..1500 {
        cx.run_until_parked();
        on.run_until_parked();
        if store(cx, |s| s.setting(&kept).unwrap()).is_some_and(|t| t.contains("どこで生れたか"))
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{spot:?}: {:?}", store(cx, |s| s.setting(&kept).unwrap()));
}
every_place!(
    every_place_saves_a_message_edited_before_a_new_chat,
    a_message_edited_before_a_new_chat_is_saved_here
);

fn an_edited_message_stays_over_the_app_lock_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = &mut here.cx(cx);
    world.say_back("書生");
    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "名前はまだ無い");
    edits_a_message_here(cx, &world, &here, "どこで生れたか");
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            malakt_core::lock::enable(&mut db.store).unwrap()
        })
    });
    let frame = |cx: &mut TestAppContext, on: &mut TestAppContext| {
        pump(cx, on);
        ui(on, here.window, |_, _| {});
        pump(cx, on);
    };
    cx.update(db::lock_now);
    frame(cx, on);
    cx.update(db::unlock);
    frame(cx, on);
    click_here(cx, &here, ("ai-user-edit", 0usize));
    press(on, here.window, "enter");
    pump(cx, on);
    let items = on.update(|cx| here.chat.read(cx).session().read(cx).items.clone());
    assert_eq!(items[0], Item::User("どこで生れたか".into()), "{spot:?}");
}
every_place!(
    every_place_keeps_an_edited_message_over_the_app_lock,
    an_edited_message_stays_over_the_app_lock_here
);

fn the_name_opened_in_the_empty_chat_follows_other_changes_here(
    cx: &mut TestAppContext,
    spot: Spot,
) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = &mut here.cx(cx);
    let rename = |cx: &mut TestAppContext, on: &mut TestAppContext, name: &str| {
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                let patch = malakt_core::bots::BotPatch {
                    name: Some(name.into()),
                    ..Default::default()
                };
                db.store.update_ai_bot(&world.a.id, &patch).unwrap();
                cx.notify();
            })
        });
        pump(cx, on);
    };
    click_here(cx, &here, "ai-empty-name");
    rename(cx, on, "h4vz9kbc");
    press(on, here.window, "enter");
    pump(cx, on);
    assert_eq!(bot(cx, &world.a.id).name, "h4vz9kbc", "{spot:?}");
    click_here(cx, &here, "ai-empty-name");
    rename(cx, on, "p7ycm3xs");
    press(on, here.window, "secondary-a");
    input(on, here.window, "w5jz8nqe");
    press(on, here.window, "enter");
    pump(cx, on);
    assert_eq!(bot(cx, &world.a.id).name, "w5jz8nqe", "{spot:?}");
}
every_place!(
    every_place_keeps_a_bot_name_changed_elsewhere_in_the_empty_chat,
    the_name_opened_in_the_empty_chat_follows_other_changes_here
);

fn settings_typed_before_the_window_closes_are_saved_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let mut here = SettingsHere::open(cx, &world, spot, CustomizeSection::AiBots);
    here.click(("ai-bot-fold", 1usize));
    here.retype("ai-bot-text", "吾輩は猫である");
    let window = here.window;
    here.on
        .update_window(window, |_, window, cx| malakt_mahoz::keep_typed(window, cx))
        .unwrap();
    here.settle();
    assert_eq!(bot(cx, &world.a.id).instructions, "吾輩は猫である");
}
every_place!(
    every_place_saves_settings_typed_before_the_window_closes,
    settings_typed_before_the_window_closes_are_saved_here
);

fn servers_typed_before_the_window_closes_are_saved_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let mut here = SettingsHere::open(cx, &world, spot, CustomizeSection::AiModel);
    let window = here.window;
    let kept = |here: &mut SettingsHere, field: &'static str, url: &str| {
        here.retype(field, url);
        here.on
            .update_window(window, |_, window, cx| malakt_mahoz::keep_typed(window, cx))
            .unwrap();
        here.settle();
    };
    here.owner(|s, cx| s.set_provider(Provider::Local, cx));
    kept(&mut here, "ai-local-url", "http://h4vz9kbc.example:1337");
    assert_eq!(
        here.setting("ai.local.url").as_deref(),
        Some("http://h4vz9kbc.example:1337"),
        "{spot:?}"
    );
    here.owner(|s, cx| s.add_custom(cx)).unwrap();
    kept(&mut here, "ai-custom-url", "https://p7ycm3xs.example/v1");
    let saved = here.setting("ai.custom").unwrap();
    assert!(saved.contains("p7ycm3xs"), "{spot:?} {saved}");
}
every_place!(
    every_place_saves_servers_typed_before_the_window_closes,
    servers_typed_before_the_window_closes_are_saved_here
);

type LeavePane = fn(&mut MainView, u32, &mut gpui_kit::Window, &mut gpui_kit::Context<MainView>);

fn a_message_edited_before_its_pane_goes_away_is_saved(cx: &mut TestAppContext, leave: LeavePane) {
    let world = start(cx);
    let here = place(cx, &world, Spot::MainPane, &world.a.id.clone());
    world.say_back("書生");
    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "名前はまだ無い");
    let (chat, _) = shown_here(cx, &here);
    edits_a_message_here(cx, &world, &here, "どこで生れたか");
    let pane = here.pane.unwrap();
    ui(cx, here.window, |window, cx| {
        let root = window.root::<gpui_kit::base::Root>().flatten().unwrap();
        let view = root.read(cx).view().clone().downcast::<MainView>().unwrap();
        view.update(cx, |v, cx| leave(v, pane, window, cx));
    });
    let kept = format!("ai.chat.{chat}");
    let mut saved = None;
    for _ in 0..1500 {
        cx.run_until_parked();
        saved = store(cx, |s| s.setting(&kept).unwrap());
        if saved.as_ref().is_some_and(|t| t.contains("どこで生れたか")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(saved.unwrap().contains("どこで生れたか"));
}
each_case!(a_message_edited_in_a_pane_is_saved, a_message_edited_before_its_pane_goes_away_is_saved, {
    when_the_pane_closes => (|v, pane, window, cx| v.close_pane(pane, window, cx)),
    when_the_pane_shows_the_chats => (|v, pane, window, cx| v.put_chats_in_pane(pane, window, cx)),
    when_the_pane_shows_a_terminal => (|v, pane, window, cx| v.put_term_in_pane(pane, window, cx)),
    when_the_screen_changes => (|v, _, _, cx| v.go(malakt_mahoz::Nav::All, cx)),
});

#[gpui_kit::test]
fn a_bot_in_a_pane_changes_only_the_asked_app_settings(cx: &mut TestAppContext) {
    let world = start(cx);
    let here = place(cx, &world, Spot::MainPane, &world.a.id.clone());
    let guest = cx.update(|cx| here.chat.read(cx).session().clone());
    assert!(guest != session(cx));
    let owner = session(cx);
    cx.update(|cx| {
        owner.update(cx, |s, cx| {
            let instruction = "吾輩は猫である".to_owned();
            let watch = malakt_mahoz::ai::Watch {
                instruction,
                ..s.watch.clone()
            };
            s.set_watch(watch, cx);
        })
    });
    cx.run_until_parked();
    let args = json!({"watch_enabled": true, "watch_minutes": 180});
    let told =
        cx.update(|cx| guest.update(cx, |s, cx| s.run_setting_tool("set_ai_settings", &args, cx)));
    cx.run_until_parked();
    let told: Value = serde_json::from_str(&told.unwrap()).unwrap();
    assert_eq!(told["watch_instruction"], "吾輩は猫である");
    let watch = read(cx, |s| s.watch.clone());
    assert_eq!(watch.instruction, "吾輩は猫である");
    assert_eq!((watch.enabled, watch.minutes), (true, 180));
    for (key, value) in [
        ("ai.watch.instruction", "吾輩は猫である"),
        ("ai.watch.minutes", "180"),
    ] {
        let saved = store(cx, |s| s.setting(key).unwrap());
        assert_eq!(saved.as_deref(), Some(value), "{key}");
    }
}

fn keeps_services_without_settings_below_and_opens_their_settings_here(
    cx: &mut TestAppContext,
    spot: Spot,
) {
    use malakt_mahoz::ai_pick::{entries, Entry, Kind};
    let world = start(cx);
    let mut config = world.config.clone();
    config.agents = Arc::new(|_| Some(vec!["acp-codex".into()]));
    cx.update(|cx| malakt_mahoz::ai::init(config, cx));
    let here = place(cx, &world, spot, &world.a.id.clone());
    open_services_here(cx, &here);
    let mut on = here.cx(cx);
    let rows = |on: &mut TestAppContext, query: &str| {
        on.update(|cx| {
            let talk = here.chat.read(cx).session().clone();
            entries(Kind::Service, query, talk.read(cx))
        })
    };
    let unset = Entry::Head("未設定".into());
    for _ in 0..200 {
        cx.run_until_parked();
        on.run_until_parked();
        if rows(&mut on, "").contains(&Entry::Service(Provider::OpenAi))
            && rows(&mut on, "openai").first() == Some(&unset)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let shown = rows(&mut on, "");
    let below = shown.iter().position(|row| *row == unset).unwrap();
    let names: Vec<String> = shown[..below]
        .iter()
        .map(|row| match row {
            Entry::Head(name) => name.to_string(),
            Entry::Service(p) => p.as_str().to_owned(),
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(
        names,
        ["ACP エージェント", "acp-codex", "API", "claude"],
        "{spot:?}"
    );

    let pick_openai = |cx: &mut TestAppContext| {
        type_here(cx, &here, "openai");
        let at = rows(&mut here.cx(cx), "openai")
            .iter()
            .position(|row| *row == Entry::Service(Provider::OpenAi))
            .unwrap();
        click_here(cx, &here, ("ai-pick-row", at));
    };
    let settle = |cx: &mut TestAppContext, done: &dyn Fn(&mut TestAppContext) -> bool| {
        for _ in 0..200 {
            cx.run_until_parked();
            here.cx(cx).run_until_parked();
            if done(cx) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("{spot:?}");
    };
    let provider = |cx: &mut TestAppContext| {
        here.cx(cx)
            .update(|cx| here.chat.read(cx).session().read(cx).provider)
    };
    pick_openai(cx);
    settle(cx, &|cx| found_here(cx, &here, "ai-key-input"));
    assert_eq!(provider(cx), Provider::Claude, "{spot:?}");
    assert!(on.update(|cx| here.chat.read(cx).settings_open), "{spot:?}");

    click_here(cx, &here, "ai-key-input");
    type_here(cx, &here, "sk-proj-q7xk2mvp");
    click_here(cx, &here, "ai-key-save");
    settle(cx, &|cx| provider(cx) == Provider::OpenAi);

    let picked = here.cx(cx).update(|cx| {
        let shown = here.chat.read(cx).settings.clone();
        shown.read(cx).picked().clone()
    });
    here.cx(cx)
        .update(|cx| picked.update(cx, |s, cx| s.set_model("y9fz3wqd", cx)));
    let model = |cx: &mut TestAppContext| {
        here.cx(cx).update(|cx| {
            let talk = here.chat.read(cx).session().read(cx);
            talk.choice().model
        })
    };
    settle(cx, &|cx| model(cx) == "y9fz3wqd");

    click_here(cx, &here, "ai-settings-toggle");
    cx.run_until_parked();
    here.cx(cx).run_until_parked();
    assert_eq!(provider(cx), Provider::OpenAi, "{spot:?}");
    assert_eq!(model(cx), "y9fz3wqd", "{spot:?}");
}
every_place!(
    every_place_keeps_services_without_settings_below_and_opens_their_settings_here,
    keeps_services_without_settings_below_and_opens_their_settings_here
);

#[gpui_kit::test]
fn an_agent_is_set_up_only_in_the_shell_that_has_it(cx: &mut TestAppContext) {
    let world = start(cx);
    let mut config = world.config.clone();
    config.agents = Arc::new(|shell| {
        let agent = match shell.is_wsl() {
            true => "acp-codex",
            false => "acp-claude",
        };
        Some(vec![agent.into()])
    });
    cx.update(|cx| {
        ai::init(config, cx);
        agents_do_not_start(cx);
        let profile = malakt_term::Profile {
            id: "wsl:h3nd8wzr".into(),
            name: "h3nd8wzr".into(),
            kind: malakt_term::profile::Kind::Wsl,
            program: "wsl.exe".into(),
            args: vec!["-d".into(), "h3nd8wzr".into()],
        };
        malakt_mahoz::term::shared(cx).update(cx, |t, cx| t.set_profiles(vec![profile], cx));
    });
    let owner = session(cx);
    for (shell, here, gone) in [
        (None, "acp-claude", "acp-codex"),
        (Some("wsl:h3nd8wzr"), "acp-codex", "acp-claude"),
    ] {
        cx.update(|cx| {
            owner.update(cx, |s, cx| {
                s.set_agent_profile(shell, cx);
                s.want_saved_models(cx);
            })
        });
        let set = |cx: &mut TestAppContext, id: &str| {
            read(cx, |s| s.is_set(s.provider_named(id).unwrap()))
        };
        for _ in 0..200 {
            cx.run_until_parked();
            if !set(cx, gone) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(set(cx, here), "{shell:?}");
        assert!(!set(cx, gone), "{shell:?}");
    }
}

#[gpui_kit::test]
fn an_unset_service_picked_for_a_bot_opens_its_settings_and_keeps_the_bot(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    let place = Place::Customize;
    open_place(cx, window, &view, place);
    press_row(cx, window, &view, place, 1);
    cx.run_until_parked();
    let before = read(cx, |s| s.bot_choice(&world.a.id));
    reveal_settings(cx, window, "ai-bot-service", -120.);
    click(cx, window, "ai-bot-service");
    pick_menu_item(cx, window, &Provider::OpenAi.full_label());
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.bot_choice(&world.a.id)), before);
    assert_eq!(read(cx, |s| s.provider), Provider::Claude);
    let mut asks_key = false;
    ui(cx, window, |window, _| {
        asks_key = window.try_find("ai-key-input").is_some()
    });
    assert!(asks_key);
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Key,
    Plan,
    Local,
    Own,
}

const WSL_PLACE: &str = "wsl:h3nd8wzr";

fn agents_only_in_wsl(cx: &mut TestAppContext, world: &World, agents: &'static [&'static str]) {
    let mut config = world.config.clone();
    config.agents = Arc::new(move |shell| match shell.is_wsl() {
        true => Some(agents.iter().map(|id| (*id).to_owned()).collect()),
        false => Some(Vec::new()),
    });
    cx.update(|cx| {
        ai::init(config, cx);
        agents_do_not_start(cx);
        let profile = malakt_term::Profile {
            id: WSL_PLACE.into(),
            name: "h3nd8wzr".into(),
            kind: malakt_term::profile::Kind::Wsl,
            program: "wsl.exe".into(),
            args: vec!["-d".into(), "h3nd8wzr".into()],
        };
        malakt_mahoz::term::shared(cx).update(cx, |t, cx| t.set_profiles(vec![profile], cx));
    });
}

#[gpui_kit::test]
fn agents_of_wsl_are_sought_again_after_a_minute_and_a_failed_search_keeps_them(
    cx: &mut TestAppContext,
) {
    let world = start(cx);
    let answer = Arc::new(std::sync::Mutex::new(Some(vec!["acp-codex".to_owned()])));
    let mut config = world.config.clone();
    let told = answer.clone();
    config.agents = Arc::new(move |shell| match shell.is_wsl() {
        true => told.lock().unwrap().clone(),
        false => Some(Vec::new()),
    });
    cx.update(|cx| {
        ai::init(config, cx);
        agents_do_not_start(cx);
        let profile = malakt_term::Profile {
            id: WSL_PLACE.into(),
            name: "h3nd8wzr".into(),
            kind: malakt_term::profile::Kind::Wsl,
            program: "wsl.exe".into(),
            args: vec!["-d".into(), "h3nd8wzr".into()],
        };
        malakt_mahoz::term::shared(cx).update(cx, |t, cx| t.set_profiles(vec![profile], cx));
    });
    let shared = session(cx);
    let set = |s: &Session, id: &str| s.is_set_in(s.provider_named(id).unwrap(), Some(WSL_PLACE));
    let seek = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            shared.update(cx, |s, cx| {
                s.set_agent_profile(Some(WSL_PLACE), cx);
                s.want_saved_models(cx);
            })
        });
        cx.run_until_parked();
    };
    seek(cx);
    until_shared(cx, "最初の結果", |s| !set(s, "acp-opencode"));

    *answer.lock().unwrap() = Some(vec!["acp-opencode".to_owned()]);
    seek(cx);
    assert!(read(cx, |s| !set(s, "acp-opencode")));

    cx.executor().advance_clock(Duration::from_secs(60));
    seek(cx);
    until_shared(cx, "探し直した結果", |s| set(s, "acp-opencode"));

    *answer.lock().unwrap() = None;
    cx.executor().advance_clock(Duration::from_secs(60));
    seek(cx);
    assert!(read(cx, |s| set(s, "acp-opencode") && !set(s, "acp-codex")));
}

#[gpui_kit::test]
fn an_agent_whose_models_were_read_is_set_up_though_no_sign_of_it_was_found(
    cx: &mut TestAppContext,
) {
    let world = start(cx);
    agents_only_in_wsl(cx, &world, &["acp-codex"]);
    cx.update(|cx| {
        malakt_mahoz::ai::agents::set_ask(Arc::new(|_, _, _| Ok(Vec::new())), cx);
    });
    let shared = session(cx);
    let opencode = |s: &Session| s.provider_named("acp-opencode").unwrap();
    cx.update(|cx| shared.update(cx, |s, cx| s.want_saved_models(cx)));
    until_shared(cx, "未設定になる", |s| !s.is_set(opencode(s)));

    let choice = read(cx, |s| s.choice_of(opencode(s), None));
    cx.update(|cx| shared.update(cx, |s, cx| s.want_choice_models(&choice, true, cx)));
    until_shared(cx, "つながったので設定済み", |s| {
        s.is_set(opencode(s))
    });
}

fn until_shared(cx: &mut TestAppContext, what: &str, done: impl Fn(&Session) -> bool) {
    for _ in 0..200 {
        cx.run_until_parked();
        if read(cx, &done) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("{what}");
}

fn a_service_is_set_up_from_the_menu_of_a_bot(cx: &mut TestAppContext, kind: Kind) {
    let world = start(cx);
    agents_only_in_wsl(cx, &world, &["acp-codex"]);
    let shared = session(cx);
    let url = "http://p7yc.example";
    let models = vec!["y9fz3wqd".to_owned()];
    let mut lists = world.model_lists.lock().unwrap();
    lists.insert(format!("{url}/v1/models"), models);
    drop(lists);
    let id = match kind {
        Kind::Key => "openai".to_owned(),
        Kind::Plan => "chatgpt".to_owned(),
        Kind::Local => "local".to_owned(),
        Kind::Own => cx.update(|cx| {
            shared.update(cx, |s, cx| {
                let added = s.add_custom(cx).unwrap();
                s.set_provider(Provider::Claude, cx);
                added.as_str().to_owned()
            })
        }),
    };
    let named = |s: &Session| s.provider_named(&id).unwrap();
    cx.update(|cx| shared.update(cx, |s, cx| s.want_saved_models(cx)));
    until_shared(cx, "未設定になる", |s| !s.is_set(named(s)));

    let (window, view) = open(cx);
    open_place(cx, window, &view, Place::Customize);
    press_row(cx, window, &view, Place::Customize, 1);
    let before = read(cx, |s| s.bot_choice(&world.a.id));
    let pick = |cx: &mut TestAppContext| {
        let label = read(cx, |s| named(s).full_label());
        reveal_settings(cx, window, "ai-bot-service", -360.);
        click(cx, window, "ai-bot-service");
        pick_menu_item(cx, window, &label);
        cx.run_until_parked();
    };
    pick(cx);
    assert_eq!(read(cx, |s| s.bot_choice(&world.a.id)), before);

    let settings = settings_of(cx, &view, Place::Customize);
    match kind {
        Kind::Key => {
            reveal_settings(cx, window, "ai-key-input", -360.);
            click(cx, window, "ai-key-input");
            input(cx, window, "sk-proj-q7xk2mvp");
            click(cx, window, "ai-key-save");
        }
        Kind::Plan => {
            ui(cx, window, |window, _| {
                assert!(window.try_find("ai-chatgpt-sign-in").is_some())
            });
            sign_in_to_openai(&world);
            let picked = cx.update(|cx| settings.read(cx).picked().clone());
            cx.update(|cx| picked.update(cx, |s, cx| s.refresh_key(cx)));
        }
        Kind::Local => {
            reveal_settings(cx, window, "ai-local-url", -360.);
            retype(cx, window, "ai-local-url", url);
            press(cx, window, "enter");
        }
        Kind::Own => {
            reveal_settings(cx, window, "ai-custom-url", -360.);
            retype(cx, window, "ai-custom-url", url);
            press(cx, window, "enter");
        }
    }
    until_shared(cx, "選ぼうとしたサービスになる", |s| {
        s.bot_choice(&world.a.id).provider == id
    });

    ui(cx, window, |window, cx| {
        settings.update(cx, |s, cx| s.stop_fitting(cx));
        view.update(cx, |v, cx| {
            v.show_appearance_section(CustomizeSection::AiBots, window, cx)
        });
    });
    pick(cx);
    let after = read(cx, |s| s.bot_choice(&world.a.id));
    assert_eq!(after.provider, id);
    assert_eq!(after.shell, None);
}
each_case!(every_kind_of_service_is_set_up_from_the_menu_of_a_bot, a_service_is_set_up_from_the_menu_of_a_bot, {
    a_service_with_a_key => (Kind::Key),
    a_subscription => (Kind::Plan),
    a_local_server => (Kind::Local),
    an_own_service => (Kind::Own),
});

#[gpui_kit::test]
fn an_agent_that_was_not_found_is_chosen_for_a_bot_from_its_menu(cx: &mut TestAppContext) {
    let world = start(cx);
    agents_only_in_wsl(cx, &world, &["acp-codex"]);
    let shared = session(cx);
    let opencode = |s: &Session| s.provider_named("acp-opencode").unwrap();
    cx.update(|cx| shared.update(cx, |s, cx| s.want_saved_models(cx)));
    until_shared(cx, "未設定になる", |s| !s.is_set(opencode(s)));

    let (window, view) = open(cx);
    open_place(cx, window, &view, Place::Customize);
    press_row(cx, window, &view, Place::Customize, 1);
    let label = read(cx, |s| opencode(s).full_label());
    reveal_settings(cx, window, "ai-bot-service", -360.);
    click(cx, window, "ai-bot-service");
    pick_menu_item(cx, window, &label);
    cx.run_until_parked();

    let after = read(cx, |s| s.bot_choice(&world.a.id));
    assert_eq!(after.provider, "acp-opencode");
}

fn an_agent_that_was_not_found_is_chosen_from_the_talk_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    agents_only_in_wsl(cx, &world, &["acp-codex"]);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let opencode = Provider::ALL
        .into_iter()
        .find(|p| p.as_str() == "acp-opencode")
        .unwrap();
    let settle = |cx: &mut TestAppContext, done: &dyn Fn(&Session) -> bool| {
        for _ in 0..200 {
            cx.run_until_parked();
            let on = here.cx(cx);
            on.run_until_parked();
            if on.update(|cx| done(here.chat.read(cx).session().read(cx))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("{spot:?}");
    };
    here.cx(cx).update(|cx| {
        let talk = here.chat.read(cx).session().clone();
        talk.update(cx, |s, cx| s.want_saved_models(cx));
    });
    settle(cx, &|s| !s.is_set(opencode));

    open_services_here(cx, &here);
    type_here(cx, &here, "opencode");
    let at = here.cx(cx).update(|cx| {
        use malakt_mahoz::ai_pick::{entries, Entry, Kind};
        let talk = here.chat.read(cx).session().read(cx);
        entries(Kind::Service, "opencode", talk)
            .iter()
            .position(|row| *row == Entry::Service(opencode))
            .unwrap()
    });
    click_here(cx, &here, ("ai-pick-row", at));

    settle(cx, &|s| s.provider == opencode);
    let opened = here.cx(cx).update(|cx| here.chat.read(cx).settings_open);
    assert!(!opened, "{spot:?}");
}
every_place!(
    every_place_chooses_an_agent_that_was_not_found,
    an_agent_that_was_not_found_is_chosen_from_the_talk_here
);

fn an_unset_agent_is_set_up_in_the_shell_of_the_talk_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    agents_only_in_wsl(cx, &world, &["acp-codex"]);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let named = |id: &str| {
        let found = Provider::ALL.into_iter().find(|p| p.as_str() == id);
        found.unwrap()
    };
    let shown = here.cx(cx).update(|cx| {
        let talk = here.chat.read(cx).session().clone();
        talk.update(cx, |s, cx| {
            s.set_provider(named("acp-codex"), cx);
            s.set_agent_profile(Some(WSL_PLACE), cx);
        });
        here.chat.read(cx).settings.clone()
    });
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..200 {
            cx.run_until_parked();
            let on = here.cx(cx);
            on.run_until_parked();
            let told = on.update(|cx| {
                let talk = here.chat.read(cx).session().read(cx);
                talk.agent_profile.as_deref() == Some(WSL_PLACE)
            });
            if told {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("{spot:?}");
    };
    settle(cx);
    here.cx(cx).update(|cx| {
        let talk = here.chat.read(cx).session().clone();
        shown.update(cx, |s, cx| {
            s.follow(talk, cx);
            s.fit(named("acp-claude"), cx)
        })
    });
    settle(cx);
    here.cx(cx).update(|cx| {
        let picked = shown.read(cx).picked().read(cx);
        assert_eq!(picked.provider.as_str(), "acp-claude", "{spot:?}");
        assert_eq!(picked.agent_profile.as_deref(), Some(WSL_PLACE), "{spot:?}");
        let talk = here.chat.read(cx).session().read(cx);
        assert_eq!(talk.provider.as_str(), "acp-codex", "{spot:?}");
    });
}
every_place!(
    every_place_sets_up_an_agent_in_the_shell_of_its_talk,
    an_unset_agent_is_set_up_in_the_shell_of_the_talk_here
);

#[gpui_kit::test]
fn the_model_and_depth_chosen_while_setting_up_the_shared_service_are_kept(
    cx: &mut TestAppContext,
) {
    use malakt_ai::Effort;
    let world = start(cx);
    let here = place(cx, &world, Spot::MainPane, &world.a.id.clone());
    let shared = session(cx);
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    assert!(talk != shared);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_provider(Provider::OpenAi, cx)));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| talk.read(cx).provider), Provider::Claude);
    let settings = cx.update(|cx| here.chat.read(cx).settings.clone());
    let fit = |cx: &mut TestAppContext| {
        let talk = talk.clone();
        cx.update(|cx| {
            settings.update(cx, |s, cx| {
                s.follow(talk, cx);
                s.fit(Provider::OpenAi, cx)
            })
        });
        cx.run_until_parked();
        cx.update(|cx| settings.read(cx).picked().clone())
    };
    let picked = fit(cx);
    assert!(picked != talk);
    cx.update(|cx| {
        picked.update(cx, |s, cx| {
            s.set_model("y9fz3wqd", cx);
            s.set_effort(Effort::High, cx);
        })
    });
    cx.run_until_parked();
    cx.update(|cx| settings.update(cx, |s, cx| s.stop_fitting(cx)));
    cx.run_until_parked();
    let again = fit(cx);
    let choice = cx.update(|cx| again.read(cx).choice());
    assert_eq!(
        (choice.model.as_str(), choice.effort),
        ("y9fz3wqd", Effort::High)
    );
    let kept = store(cx, |s| malakt_ai::seat::Seats::load(s).seats);
    let kept = kept.choice_of(Provider::OpenAi, None);
    assert_eq!(
        (kept.model.as_str(), kept.effort),
        ("y9fz3wqd", Effort::High)
    );
    assert_eq!(cx.update(|cx| talk.read(cx).provider), Provider::Claude);
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Opener {
    Talk,
    Bot,
    Routine,
}

fn what_is_chosen_while_setting_up_goes_to_one_place(
    cx: &mut TestAppContext,
    from: Opener,
    shared_on_it: bool,
    opener_on_it: bool,
) {
    use malakt_ai::Effort;
    let world = start(cx);
    let shared = session(cx);
    let service = Provider::OpenAi;
    let id = world.b.id.clone();
    let whose = match from {
        Opener::Talk => ai::Whose::Talk,
        Opener::Bot => ai::Whose::Bot(id.clone()),
        Opener::Routine => ai::Whose::Routine(id.clone()),
    };
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            if shared_on_it {
                s.set_provider(service, cx);
            }
            let on = match opener_on_it {
                true => service,
                false => Provider::Claude,
            };
            let choice = s.choice_of(on, None);
            match from {
                Opener::Talk => {}
                Opener::Bot => s.set_bot_choice(&id, choice, cx),
                Opener::Routine => s.set_routine_choice(&id, Some(choice), cx),
            }
        })
    });
    cx.run_until_parked();
    let bots = [&world.first.id, &world.a.id, &world.b.id];
    let all = |s: &Session| {
        let bots = bots.map(|id| s.bot_choice(id));
        (s.choice(), bots, s.routine_choice(&id))
    };
    let mut expected = read(cx, |s| all(s));
    let default = read(cx, |s| s.choice_of(service, None));

    let fitting =
        cx.update(|cx| shared.update(cx, |s, cx| s.new_fitting(service, None, whose, cx)));
    cx.update(|cx| {
        fitting.update(cx, |s, cx| {
            s.set_model("y9fz3wqd", cx);
            s.set_effort(Effort::High, cx);
        })
    });
    cx.run_until_parked();
    cx.update(|cx| shared.update(cx, |s, cx| s.release_guest(&fitting, cx)));
    cx.run_until_parked();

    let mut chosen = default.clone();
    (chosen.model, chosen.effort) = ("y9fz3wqd".into(), Effort::High);
    let start = match opener_on_it {
        true => default,
        false => chosen.clone(),
    };
    match from {
        Opener::Bot if opener_on_it => expected.1[2] = chosen,
        Opener::Routine if opener_on_it => expected.2 = Some(chosen),
        _ => {}
    }
    assert_eq!(read(cx, |s| all(s)), expected);
    assert_eq!(read(cx, |s| s.choice_of(service, None)), start);
    let saved = store(cx, |s| malakt_ai::seat::Seats::load(s).seats);
    assert_eq!(bots.map(|id| saved.bot(id)), expected.1);
    assert_eq!(saved.routine(&id), expected.2);
    assert_eq!(saved.choice_of(service, None), start);
}
each_case!(setting_up_writes_only_where_it_was_opened, what_is_chosen_while_setting_up_goes_to_one_place, {
    a_talk_beside_the_same_service => (Opener::Talk, true, false),
    a_talk_beside_another_service => (Opener::Talk, false, false),
    a_bot_on_it_beside_the_same_service => (Opener::Bot, true, true),
    a_bot_on_it_beside_another_service => (Opener::Bot, false, true),
    a_bot_off_it_beside_the_same_service => (Opener::Bot, true, false),
    a_bot_off_it_beside_another_service => (Opener::Bot, false, false),
    a_routine_on_it_beside_the_same_service => (Opener::Routine, true, true),
    a_routine_on_it_beside_another_service => (Opener::Routine, false, true),
    a_routine_off_it_beside_the_same_service => (Opener::Routine, true, false),
    a_routine_off_it_beside_another_service => (Opener::Routine, false, false),
});

#[gpui_kit::test]
fn a_shell_chosen_for_a_bot_leaves_the_agent_of_the_talk_alone(cx: &mut TestAppContext) {
    let world = start(cx);
    agents_only_in_wsl(cx, &world, &["acp-claude"]);
    let shared = session(cx);
    let named = |id: &str| Provider::ALL.into_iter().find(|p| p.as_str() == id);
    let (codex, claude) = (named("acp-codex").unwrap(), named("acp-claude").unwrap());
    let id = world.b.id.clone();
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            s.set_provider(codex, cx);
            let choice = s.choice_of(Provider::Claude, None);
            s.set_bot_choice(&id, choice, cx);
        })
    });
    cx.update(|cx| shared.update(cx, |s, cx| s.want_saved_models(cx)));
    until_shared(cx, "未設定になる", |s| !s.is_set(claude));
    let (window, view) = open(cx);
    open_place(cx, window, &view, Place::Customize);
    press_row(cx, window, &view, Place::Customize, 2);
    let before = read(cx, |s| s.choice());
    reveal_settings(cx, window, "ai-bot-service", -120.);
    click(cx, window, "ai-bot-service");
    pick_menu_item(cx, window, &claude.full_label());
    cx.run_until_parked();
    reveal_settings(cx, window, "ai-bot-shell", -120.);
    click(cx, window, "ai-bot-shell");
    pick_menu_item(cx, window, "h3nd8wzr");
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.choice()), before);
    let after = read(cx, |s| s.bot_choice(&id));
    assert_eq!(after.shell.as_deref(), Some(WSL_PLACE));
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Field {
    Model,
    Depth,
    Shell,
}

fn only_the_field_changed_while_setting_up_is_saved(
    cx: &mut TestAppContext,
    from: Opener,
    on_it: bool,
    field: Field,
    shown_first: bool,
) {
    use malakt_ai::Effort;
    let world = start(cx);
    agents_only_in_wsl(cx, &world, &["acp-claude"]);
    let shared = session(cx);
    let service = read(cx, |s| s.provider_named("acp-claude")).unwrap();
    let id = world.b.id.clone();
    let whose = match from {
        Opener::Talk => ai::Whose::Talk,
        Opener::Bot => ai::Whose::Bot(id.clone()),
        Opener::Routine => ai::Whose::Routine(id.clone()),
    };
    let own = |s: &Session| match from {
        Opener::Talk => None,
        Opener::Bot => Some(s.bot_choice(&id)),
        Opener::Routine => s.routine_choice(&id),
    };
    let chosen = |s: &Session| match own(s) {
        Some(own) if on_it => own,
        own => s.choice_beside(service, own.as_ref()),
    };
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            let on = if on_it { service } else { Provider::Claude };
            let choice = s.choice_of(on, None);
            match from {
                Opener::Talk => {}
                Opener::Bot => s.set_bot_choice(&id, choice, cx),
                Opener::Routine => s.set_routine_choice(&id, Some(choice), cx),
            }
        })
    });
    cx.run_until_parked();
    let fit = |cx: &mut gpui_kit::App| {
        shared.update(cx, |s, cx| {
            let shell = chosen(s).shell;
            s.new_fitting(service, shell, whose.clone(), cx)
        })
    };
    let (fitting, other) = cx.update(|cx| (fit(cx), fit(cx)));
    cx.run_until_parked();

    let elsewhere = |cx: &mut gpui_kit::App| {
        other.update(cx, |s, cx| {
            s.set_model("y9fz3wqd", cx);
            s.set_effort(Effort::Low, cx);
            s.set_agent_profile(Some("q7xk2mvp"), cx);
        });
        shared.update(cx, |s, cx| s.release_guest(&other, cx));
    };
    let here = |cx: &mut gpui_kit::App| {
        fitting.update(cx, |s, cx| match field {
            Field::Model => s.set_model("m4rt8zkc", cx),
            Field::Depth => s.set_effort(Effort::High, cx),
            Field::Shell => s.set_agent_profile(Some(WSL_PLACE), cx),
        })
    };
    if shown_first {
        cx.update(elsewhere);
        cx.run_until_parked();
        cx.update(here);
    } else {
        cx.update(|cx| {
            elsewhere(cx);
            here(cx);
        });
    }
    cx.run_until_parked();
    cx.update(|cx| shared.update(cx, |s, cx| s.release_guest(&fitting, cx)));
    cx.run_until_parked();

    let (model, effort, shell) = match field {
        Field::Model => ("m4rt8zkc", Effort::Default, "q7xk2mvp"),
        Field::Depth => ("y9fz3wqd", Effort::High, "q7xk2mvp"),
        Field::Shell => ("y9fz3wqd", Effort::Low, WSL_PLACE),
    };
    let expected = malakt_mahoz::ai::Choice {
        provider: service.as_str().into(),
        model: model.into(),
        effort,
        shell: Some(shell.into()),
    };
    assert_eq!(read(cx, chosen), expected, "{shown_first}");

    let config = world.config.clone();
    cx.update(|cx| {
        ai::init(config, cx);
        agents_do_not_start(cx);
    });
    cx.run_until_parked();
    assert_eq!(read(cx, chosen), expected, "{shown_first}");
    if from == Opener::Talk {
        let again = session(cx);
        cx.update(|cx| again.update(cx, |s, cx| s.set_provider(service, cx)));
        assert_eq!(read(cx, |s| s.choice()), expected, "{shown_first}");
    }
}
each_case!(setting_up_saves_only_the_changed_field, only_the_field_changed_while_setting_up_is_saved, {
    the_model_from_a_talk => (Opener::Talk, false, Field::Model, true),
    the_depth_from_a_talk => (Opener::Talk, false, Field::Depth, true),
    the_shell_from_a_talk => (Opener::Talk, false, Field::Shell, true),
    the_model_of_a_bot_on_it => (Opener::Bot, true, Field::Model, true),
    the_depth_of_a_bot_on_it => (Opener::Bot, true, Field::Depth, true),
    the_shell_of_a_bot_on_it => (Opener::Bot, true, Field::Shell, true),
    the_model_from_a_bot_off_it => (Opener::Bot, false, Field::Model, true),
    the_depth_from_a_bot_off_it => (Opener::Bot, false, Field::Depth, true),
    the_shell_from_a_bot_off_it => (Opener::Bot, false, Field::Shell, true),
    the_model_of_a_routine_on_it => (Opener::Routine, true, Field::Model, true),
    the_depth_of_a_routine_on_it => (Opener::Routine, true, Field::Depth, true),
    the_shell_of_a_routine_on_it => (Opener::Routine, true, Field::Shell, true),
    the_model_from_a_routine_off_it => (Opener::Routine, false, Field::Model, true),
    the_depth_from_a_routine_off_it => (Opener::Routine, false, Field::Depth, true),
    the_shell_from_a_routine_off_it => (Opener::Routine, false, Field::Shell, true),
});
each_case!(setting_up_saves_only_the_field_changed_right_after_another, only_the_field_changed_while_setting_up_is_saved, {
    the_model_from_a_talk => (Opener::Talk, false, Field::Model, false),
    the_depth_from_a_talk => (Opener::Talk, false, Field::Depth, false),
    the_shell_from_a_talk => (Opener::Talk, false, Field::Shell, false),
    the_model_of_a_bot_on_it => (Opener::Bot, true, Field::Model, false),
    the_depth_of_a_bot_on_it => (Opener::Bot, true, Field::Depth, false),
    the_shell_of_a_bot_on_it => (Opener::Bot, true, Field::Shell, false),
    the_model_from_a_bot_off_it => (Opener::Bot, false, Field::Model, false),
    the_depth_from_a_bot_off_it => (Opener::Bot, false, Field::Depth, false),
    the_shell_from_a_bot_off_it => (Opener::Bot, false, Field::Shell, false),
    the_model_of_a_routine_on_it => (Opener::Routine, true, Field::Model, false),
    the_depth_of_a_routine_on_it => (Opener::Routine, true, Field::Depth, false),
    the_shell_of_a_routine_on_it => (Opener::Routine, true, Field::Shell, false),
    the_model_from_a_routine_off_it => (Opener::Routine, false, Field::Model, false),
    the_depth_from_a_routine_off_it => (Opener::Routine, false, Field::Depth, false),
    the_shell_from_a_routine_off_it => (Opener::Routine, false, Field::Shell, false),
});

fn only_the_field_changed_in_a_chat_is_saved(
    cx: &mut TestAppContext,
    world: &World,
    here: &Here,
    field: Field,
) {
    use malakt_ai::Effort;
    use malakt_mahoz::ai::Choice;
    let service = read(cx, |s| s.provider_named("acp-claude")).unwrap();
    let of = |model: &str, effort, shell: Option<&str>| Choice {
        provider: service.as_str().into(),
        model: model.into(),
        effort,
        shell: shell.map(str::to_owned),
    };
    let on = here.cx(cx);
    let settings = on.update(|cx| here.chat.read(cx).settings.clone());
    let picked = || on.update(|cx| settings.read(cx).picked().read(cx).choice());
    let until =
        |cx: &mut TestAppContext, what: &str, done: &dyn Fn(&mut TestAppContext) -> bool| {
            for _ in 0..200 {
                cx.run_until_parked();
                on.run_until_parked();
                if done(cx) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("{what}: {field:?} {:?}", picked());
        };
    let start = read(cx, |s| s.choice_beside(service, None));
    let chat = here.chat.clone();
    ui(&mut here.cx(cx), here.window, |window, cx| {
        chat.update(cx, |c, cx| c.open_settings(window, cx))
    });
    rest_here(cx, here);
    on.update(|cx| settings.update(cx, |s, cx| s.fit(service, cx)));
    until(cx, "設定を開く", &|_| picked() == start);

    let shared = session(cx);
    cx.update(|cx| {
        shared.update(cx, |s, cx| {
            let other = s.new_fitting(service, None, ai::Whose::Talk, cx);
            other.update(cx, |s, cx| {
                s.set_model("y9fz3wqd", cx);
                s.set_effort(Effort::Low, cx);
                s.set_agent_profile(Some("q7xk2mvp"), cx);
            });
            s.release_guest(&other, cx);
        })
    });
    let shown = of("y9fz3wqd", Effort::Low, start.shell.as_deref());
    until(cx, "別の場所の変更が届く", &|_| picked() == shown);

    let pick = on.update(|cx| settings.read(cx).picked().clone());
    match field {
        Field::Model => on.update(|cx| pick.update(cx, |s, cx| s.set_model("m4rt8zkc", cx))),
        Field::Depth => on.update(|cx| pick.update(cx, |s, cx| s.set_effort(Effort::High, cx))),
        Field::Shell => {
            reveal_here(cx, here, "agent-shell-choice");
            click_here(cx, here, "agent-shell-choice");
            pick_menu_item_here(cx, here, "h3nd8wzr");
        }
    }
    let expected = match field {
        Field::Model => of("m4rt8zkc", Effort::Default, Some("q7xk2mvp")),
        Field::Depth => of("y9fz3wqd", Effort::High, Some("q7xk2mvp")),
        Field::Shell => of("y9fz3wqd", Effort::Low, Some(WSL_PLACE)),
    };
    let saved = |cx: &mut TestAppContext| read(cx, |s| s.choice_beside(service, None));
    until(cx, "変えた項目だけを保存する", &|cx| {
        saved(cx) == expected
    });

    on.update(|cx| settings.update(cx, |s, cx| s.stop_fitting(cx)));
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    until(cx, "選んだシェルが届く", &|_| {
        on.update(|cx| talk.read(cx).shell_beside(service)) == expected.shell
    });
    on.update(|cx| settings.update(cx, |s, cx| s.fit(service, cx)));
    until(cx, "設定を開き直す", &|_| picked() == expected);

    let (_, path) = world.db.as_ref().unwrap();
    let mut again = cx.new_app();
    std::mem::forget(again.clone());
    let bots = (world.first.clone(), world.a.clone(), world.b.clone());
    start_with(&mut again, Store::open(path).unwrap(), bots);
    assert_eq!(saved(&mut again), expected, "{field:?}");
}

fn saves_only_the_field_changed_here(cx: &mut TestAppContext, spot: Spot, field: Field) {
    let world = start(cx);
    agents_only_in_wsl(cx, &world, &["acp-claude"]);
    let here = place(cx, &world, spot, &world.a.id.clone());
    only_the_field_changed_in_a_chat_is_saved(cx, &world, &here, field);
}
every_place_for_each!(every_place_saves_only_the_field_changed_while_setting_up, saves_only_the_field_changed_here, {
    the_model => Field::Model,
    the_depth => Field::Depth,
    the_shell => Field::Shell,
});

#[gpui_kit::test]
fn a_pane_in_another_process_saves_only_the_field_changed_while_setting_up(
    cx: &mut TestAppContext,
) {
    let world = start(cx);
    agents_only_in_wsl(cx, &world, &["acp-claude"]);
    let (_, here) = two_places(cx, &world, Spot::Child);
    only_the_field_changed_in_a_chat_is_saved(cx, &world, &here, Field::Model);
}

fn main_id(cx: &mut TestAppContext) -> String {
    cx.update(|cx| db::shared(cx).read(cx).store.main_ai_bot().unwrap().id)
}

#[gpui_kit::test]
fn a_memory_the_bot_saved_and_the_user_forgot_is_not_sent_to_the_next_request(
    cx: &mut TestAppContext,
) {
    let world = start(cx);
    let (window, view) = open(cx);
    set_bot(cx, &world.a.id);
    world.reply(tool_reply(
        "t1",
        "remember_for_bot",
        json!({"bot_id": world.a.id, "fact": "獰悪な種族"}),
    ));
    world.reply(tool_reply(
        "t2",
        "remember_for_bot",
        json!({"bot_id": world.a.id, "fact": "ニャーニャー泣"}),
    ));
    world.say_back("名前はまだ無い。");
    send(cx, "書生という人間");
    wait(cx, "しかしその当時", |s| !s.busy);
    let saved = bot(cx, &world.a.id);
    assert!(saved.memories().any(|m| m == "獰悪な種族"));
    assert!(saved.memories().any(|m| m == "ニャーニャー泣"));

    open_place(cx, window, &view, Place::Customize);
    press_row(cx, window, &view, Place::Customize, 1);
    let settings = settings_of(cx, &view, Place::Customize);
    ui(cx, window, |_, cx| {
        settings.update(cx, |s, cx| s.forget(&world.a.id, "獰悪な種族", cx))
    });
    ui(cx, window, |_, _| {});
    let after = bot(cx, &world.a.id);
    let kept: Vec<&str> = after.memories().collect();
    assert!(!kept.contains(&"獰悪な種族"), "{kept:?}");
    assert!(kept.contains(&"ニャーニャー泣"), "{kept:?}");

    set_bot(cx, &world.a.id);
    let before = world.sent_count();
    world.say_back("名前はまだ無い。");
    send(cx, "ここで始めて人間");
    wait(cx, "書生という", |s| !s.busy);
    let request = world.sent.lock().unwrap()[before].to_string();
    assert!(request.contains("- ニャーニャー泣"), "{request}");
    assert!(!request.contains("- 獰悪な種族"), "{request}");

    set_bot(cx, &world.b.id);
    let before = world.sent_count();
    world.say_back("名前はまだ無い。");
    send(cx, "じめじめした所");
    wait(cx, "ニャーニャー泣いて", |s| !s.busy);
    let request = world.sent.lock().unwrap()[before].to_string();
    assert!(request.contains("- 吾輩はここで始め"), "{request}");
    assert!(!request.contains("- ニャーニャー泣"), "{request}");
    assert!(!request.contains("- 獰悪な種族"), "{request}");
}

#[gpui_kit::test]
fn deleting_the_main_bot_hands_main_to_the_first_bot_left(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let seeded = three_bots(&mut store);
    store.set_main_ai_bot(&seeded.1.id).unwrap();
    let world = start_with(cx, store, seeded);
    assert_eq!(main_id(cx), world.a.id);
    let (window, view) = open(cx);
    set_bot(cx, &world.a.id);
    open_place(cx, window, &view, Place::Customize);
    press_row(cx, window, &view, Place::Customize, 1);
    let settings = settings_of(cx, &view, Place::Customize);
    ui(cx, window, |_, cx| {
        settings.update(cx, |s, cx| s.delete_bot(&world.a.id, cx))
    });
    ui(cx, window, |_, _| {});
    assert_eq!(
        bots(cx).into_iter().map(|b| b.id).collect::<Vec<_>>(),
        vec![world.first.id.clone(), world.b.id.clone()]
    );
    assert_eq!(main_id(cx), world.first.id);

    let before = world.sent_count();
    world.say_back("名前はまだ無い。");
    send(cx, "見当がつかぬ");
    wait(cx, "ここで始めて人間", |s| !s.busy);
    assert_eq!(current_bot(cx), world.first.id);
    let system = world.system(before);
    assert!(!system.contains(&world.a.instructions), "{system}");
}

fn calls_a_skill_from_the_input_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .create_ai_skill(None, "q7xk2mvp", "吾輩は猫である。")
                .unwrap();
            cx.notify();
        })
    });
    let here = place(cx, &world, spot, &world.a.id.clone());
    ui(&mut here.cx(cx), here.window, |window, cx| {
        here.chat
            .update(cx, |pane, cx| pane.focus_input(window, cx));
        type_text(window, "/q7", cx);
    });
    assert!(found_here(cx, &here, "ai-calls"), "{spot:?}");
    {
        use malakt_mahoz::theme::{self, Choice};
        let mut on = here.cx(cx);
        for choice in [Choice::Light, Choice::Dark] {
            ui(&mut on, here.window, |window, cx| {
                theme::set(choice, window, cx).unwrap()
            });
            round_corners_show_what_is_around(
                &mut on,
                here.window,
                &format!("{spot:?} {choice:?}"),
            );
        }
    }

    here.cx(cx).simulate_keystrokes(here.window, "escape");
    assert!(!found_here(cx, &here, "ai-calls"), "{spot:?}");
    assert_eq!(typed_here(cx, &here), "/q7", "{spot:?}");

    here.cx(cx).simulate_keystrokes(here.window, "backspace");
    type_here(cx, &here, "7");
    assert!(found_here(cx, &here, "ai-calls"), "{spot:?}");
    here.cx(cx).simulate_keystrokes(here.window, "escape");

    type_here(cx, &here, "x");
    here.cx(cx).simulate_keystrokes(here.window, "enter");
    assert_eq!(typed_here(cx, &here), "/q7xk2mvp ", "{spot:?}");
    assert!(!found_here(cx, &here, "ai-calls"), "{spot:?}");
}
every_place!(
    every_place_calls_a_skill_from_the_input,
    calls_a_skill_from_the_input_here
);

fn scrolls_to_a_hidden_skill_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            for n in 10..22 {
                db.store
                    .create_ai_skill(None, &format!("q7xk{n}"), "吾輩は猫である。")
                    .unwrap();
            }
            cx.notify();
        })
    });
    let here = place(cx, &world, spot, &world.a.id.clone());
    ui(&mut here.cx(cx), here.window, |window, cx| {
        here.chat
            .update(cx, |pane, cx| pane.focus_input(window, cx));
        type_text(window, "/q7", cx);
    });
    let last = ("ai-call", 11usize);
    let list = bounds_here(cx, &here, "ai-calls");
    assert!(
        bounds_here(cx, &here, last).top() >= list.bottom(),
        "{spot:?}"
    );
    ui(&mut here.cx(cx), here.window, |window, cx| {
        window.dispatch_event(
            gpui_kit::PlatformInput::Scroll(gpui_kit::ScrollEvent {
                position: list.center(),
                delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-1000.))),
                ..Default::default()
            }),
            cx,
        );
    });
    assert!(
        bounds_here(cx, &here, last).bottom() <= list.bottom(),
        "{spot:?}"
    );
    click_here(cx, &here, last);
    assert_eq!(typed_here(cx, &here), "/q7xk21 ", "{spot:?}");
}
every_place!(
    every_place_scrolls_to_a_hidden_skill,
    scrolls_to_a_hidden_skill_here
);

fn calls_a_skill_at_the_caret_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .create_ai_skill(None, "q7xk2mvp", "吾輩は猫である。")
                .unwrap();
            cx.notify();
        })
    });
    let here = place(cx, &world, spot, &world.a.id.clone());
    ui(&mut here.cx(cx), here.window, |window, cx| {
        here.chat
            .update(cx, |pane, cx| pane.focus_input(window, cx));
        type_text(window, "吾輩", cx);
    });
    here.cx(cx).simulate_keystrokes(here.window, "home");
    type_here(cx, &here, "/q7");
    assert!(found_here(cx, &here, "ai-calls"), "{spot:?}");
    here.cx(cx).simulate_keystrokes(here.window, "enter");
    assert_eq!(typed_here(cx, &here), "/q7xk2mvp 吾輩", "{spot:?}");
}
every_place!(
    every_place_calls_a_skill_at_the_caret,
    calls_a_skill_at_the_caret_here
);

#[gpui_kit::test]
fn asking_for_a_language_keeps_the_draft_of_the_bot_shown_before(cx: &mut TestAppContext) {
    let world = start(cx);
    let here = place(cx, &world, Spot::Window, &world.a.id.clone());
    ui(&mut here.cx(cx), here.window, |window, cx| {
        here.chat
            .update(cx, |pane, cx| pane.focus_input(window, cx));
        type_text(window, "q7xk2mvp", cx);
    });
    let (window, view) = open(cx);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.ask_for_a_language(window, cx))
    });
    cx.run_until_parked();
    assert_eq!(typed_here(cx, &here), "次の表示言語を追加して: ");
    session(cx).update(cx, |s, cx| s.set_bot(&world.a.id, cx));
    cx.run_until_parked();
    ui(&mut here.cx(cx), here.window, |_, _| {});
    assert_eq!(typed_here(cx, &here), "q7xk2mvp");
}

fn asks_for_a_language_in_the_shown_chat_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    let (window, view) = match spot {
        Spot::Right | Spot::MainPane => (here.window, frame_of(cx, here.window)),
        Spot::Window | Spot::WindowPane | Spot::Child => open(cx),
    };
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.ask_for_a_language(window, cx))
    });
    cx.run_until_parked();
    assert_eq!(
        typed_here(cx, &here),
        "次の表示言語を追加して: ",
        "{spot:?}"
    );
}
every_place!(
    every_place_asks_for_a_language_in_the_shown_chat,
    asks_for_a_language_in_the_shown_chat_here
);

#[cfg(unix)]
fn keeps_the_model_picked_here_as_the_start_of_its_service(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let dir = tempfile::tempdir().unwrap();
    let agent = add_acp_agent(cx, dir.path());
    set_bot(cx, &world.b.id);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let talk = here
        .cx(cx)
        .update(|cx| here.chat.read(cx).session().clone());
    here.cx(cx)
        .update(|cx| talk.update(cx, |s, cx| s.set_provider(agent, cx)));
    here.cx(cx).run_until_parked();
    here.cx(cx)
        .update(|cx| talk.update(cx, |s, cx| s.set_model("y9fz3wqd", cx)));
    let started = |cx: &mut TestAppContext| read(cx, |s| s.choice_of(agent, None).model);
    for _ in 0..200 {
        cx.run_until_parked();
        here.cx(cx).run_until_parked();
        if started(cx) == "y9fz3wqd" {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(started(cx), "y9fz3wqd", "{spot:?}");

    cx.update(ai::flush);
    let config = world.config.clone();
    cx.update(|cx| ai::init(config, cx));
    cx.run_until_parked();
    assert_eq!(started(cx), "y9fz3wqd", "{spot:?}");
}
#[cfg(unix)]
every_place!(
    every_place_keeps_the_model_picked_here_as_the_start_of_its_service,
    keeps_the_model_picked_here_as_the_start_of_its_service
);

fn open_services_here(cx: &mut TestAppContext, here: &Here) {
    click_here(cx, here, "ai-pick-model");
    click_here(cx, here, "ai-pick-service");
}

fn copies_a_tool_call_from_its_menu_here(cx: &mut TestAppContext, spot: Spot) {
    use gpui_kit::{Modifiers, MouseButton, VisualTestContext};
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = match spot {
        Spot::Child => session(cx),
        _ => on.update(|cx| here.chat.read(cx).session().clone()),
    };
    let row = cx.update(|cx| {
        talk.update(cx, |s, cx| {
            s.items.push(Item::Tool {
                summary: "吾輩は https://q7xk2mvp.example/a".into(),
                state: ai::ToolState::Failed("名前はまだ無い".into()),
                tab: None,
            });
            cx.notify();
            s.items.len() - 1
        })
    });
    cx.run_until_parked();
    let right_click = |cx: &mut TestAppContext, id: &'static str| {
        let at = bounds_here(cx, &here, (id, row)).center();
        let on = here.cx(cx);
        let mut v = VisualTestContext::from_window(here.window, &on);
        v.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
        v.run_until_parked();
    };
    let copied = |cx: &mut TestAppContext, label: &str| {
        pick_menu_item_here(cx, &here, label);
        let on = here.cx(cx);
        on.run_until_parked();
        on.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()))
    };
    let whole = "吾輩は https://q7xk2mvp.example/a\n名前はまだ無い";

    right_click(cx, "ai-tools");
    assert_eq!(copied(cx, "コピー").as_deref(), Some(whole), "{spot:?}");

    click_here(cx, &here, ("ai-tools", row));
    settle(cx, &on);
    right_click(cx, "ai-tool");
    assert_eq!(copied(cx, "コピー").as_deref(), Some(whole), "{spot:?}");

    right_click(cx, "ai-tool");
    assert_eq!(
        copied(cx, "リンクをコピー").as_deref(),
        Some("https://q7xk2mvp.example/a"),
        "{spot:?}"
    );
}

every_place!(
    every_place_copies_a_tool_call_from_its_menu,
    copies_a_tool_call_from_its_menu_here
);

fn sends_the_image_it_looks_at_to_the_model_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q7xk2mvp.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([40, 80, 120, 255]))
        .save(&path)
        .unwrap();
    world.reply(tool_reply(
        "c1",
        "view_image",
        json!({"path": path.to_str().unwrap()}),
    ));
    world.say_back("どこで生れたか");

    say_here(cx, &here, "とんと見当がつかぬ。");
    until_here(cx, &here, "何でも薄暗い", |s| {
        let said = |i: &Item| matches!(i, Item::Assistant(t) if t.as_ref() == "どこで生れたか");
        !s.busy && s.items.iter().any(said)
    });

    let told = world.sent.lock().unwrap().last().unwrap().to_string();
    assert!(told.contains("image/png"), "{spot:?}: {told}");
}

every_place!(
    every_place_sends_the_image_it_looks_at_to_the_model,
    sends_the_image_it_looks_at_to_the_model_here
);

fn start_at_the_bot_step_of_the_tutorial(cx: &mut TestAppContext) -> World {
    use malakt_core::tutorial::Step;
    let world = start(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let mut progress = db.store.tutorial().unwrap();
            progress.start(Default::default());
            progress.mark(Step::AddTask);
            progress.mark(Step::CompleteTask);
            db.store.save_tutorial(&progress).unwrap();
            cx.notify();
        })
    });
    world
}

fn hints_here(cx: &mut TestAppContext, here: &Here) -> bool {
    found_here(cx, here, "tutorial-send") || found_here(cx, here, "tutorial-choose")
}

fn closing_the_bot_hint_here_is_saved(cx: &mut TestAppContext, spot: Spot) {
    let world = start_at_the_bot_step_of_the_tutorial(cx);
    let here = place(cx, &world, spot, &world.a.id);
    assert!(hints_here(cx, &here), "{spot:?}");
    click_here(cx, &here, "tutorial-hint-close");
    assert!(!hints_here(cx, &here), "{spot:?}");
    assert!(!store(cx, |s| s.tutorial().unwrap()).on, "{spot:?}");
}

every_place!(
    every_place_saves_the_closed_bot_hint,
    closing_the_bot_hint_here_is_saved
);

fn sending_here_finishes_the_bot_steps(cx: &mut TestAppContext, spot: Spot) {
    let world = start_at_the_bot_step_of_the_tutorial(cx);
    let here = place(cx, &world, spot, &world.a.id);
    world.reply(text_reply("名前はまだ無い"));
    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "名前はまだ無い");
    assert_eq!(
        store(cx, |s| s.tutorial().unwrap().bot_step()),
        None,
        "{spot:?}"
    );
    assert!(!hints_here(cx, &here), "{spot:?}");
}

every_place!(
    every_place_finishes_the_bot_steps_by_sending,
    sending_here_finishes_the_bot_steps
);

fn settle_here(cx: &mut TestAppContext, world: &World, here: &Here, sent: usize) {
    let talk = here
        .cx(cx)
        .update(|cx| here.chat.read(cx).session().clone());
    for _ in 0..1500 {
        let there = &mut here.cx(cx);
        pump(cx, there);
        if world.sent_count() > sent && !there.update(|cx| talk.read(cx).busy) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("輩は猫である名前はまだ無: 返事");
}

fn asks_a_failed_answer_again_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    say_here(cx, &here, "どこで生れたか");
    settle_here(cx, &world, &here, 0);
    assert!(found_here(cx, &here, ("ai-again", 1usize)), "{spot:?}");

    let sent = world.sent_count();
    click_here(cx, &here, ("ai-again", 1usize));
    settle_here(cx, &world, &here, sent);
    assert!(!found_here(cx, &here, ("ai-again", 1usize)), "{spot:?}");

    let sent = world.sent_count();
    let last = 2usize;
    click_here(cx, &here, ("ai-again-else", last));
    let there = &mut here.cx(cx);
    ui(there, here.window, |window, cx| {
        type_text(window, "w2nq8vkd", cx)
    });
    world.say_back("名前はまだ無い。");
    press_keys(there, here.window, &["enter"]);
    settle_here(cx, &world, &here, sent);
    assert_eq!(sent_model(&world), "w2nq8vkd", "{spot:?}");
    assert!(!found_here(cx, &here, ("ai-again-else", last)), "{spot:?}");
}
every_place!(
    every_place_asks_a_failed_answer_again,
    asks_a_failed_answer_again_here
);

fn keeps_round_corners_on_a_bad_end_here(
    cx: &mut TestAppContext,
    spot: Spot,
    (item, button): (Option<Item>, &'static str),
) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    say_here(cx, &here, "どこで生れたか");
    settle_here(cx, &world, &here, 0);
    let mut at = 1;
    if let Some(item) = item {
        let on = here.cx(cx);
        let talk = on.update(|cx| here.chat.read(cx).session().clone());
        on.update(|cx| {
            talk.update(cx, |s, cx| {
                at = s.items.len();
                s.items.push(item);
                cx.notify();
            })
        });
        on.run_until_parked();
    }
    keeps_round_corners_here(cx, &here, (button, at), spot);
}
every_place_for_each!(
    every_place_keeps_round_corners_on_a_bad_end,
    keeps_round_corners_on_a_bad_end_here,
    {
        failed => (None, "ai-again"),
        stopped => (Some(Item::Notice("中止しました　3秒".into())), "ai-again"),
        signed_out => (
            Some(Item::Error(
                format!(
                    "{0} にサインインしていません。ターミナルで {0} を開いてサインインしてください",
                    malakt_ai::provider::Compat::AGENTS[0].name
                )
                .into(),
            )),
            "ai-sign-in"
        ),
    }
);

#[cfg(unix)]
fn opens_the_sign_in_in_a_terminal_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let sh = profile("sh", "/bin/sh");
    cx.update(|cx| {
        malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.set_profiles(vec![sh], cx))
    });
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = match spot {
        Spot::Child => session(cx),
        _ => on.update(|cx| here.chat.read(cx).session().clone()),
    };
    world.reply(text_reply("吾輩は猫である。"));
    say_here(cx, &here, "名前はまだ無い。");
    wait_here(cx, &here, "どこで生れたか");
    let at = cx.update(|cx| {
        talk.update(cx, |s, cx| {
            s.items.push(Item::Error(
                "goose にサインインしていません。ターミナルで goose を開いてサインインしてください"
                    .into(),
            ));
            cx.notify();
            s.items.len() - 1
        })
    });
    let button: (&str, usize) = ("ai-sign-in", at);
    for _ in 0..300 {
        cx.run_until_parked();
        on.run_until_parked();
        if found_here(cx, &here, button) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    click_here(cx, &here, button);
    let typed = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let terms = malakt_mahoz::term::shared(cx).read(cx);
            terms
                .active_tab()
                .is_some_and(|tab| tab.terminal.tail(50).contains("goose configure"))
        })
    };
    for _ in 0..1500 {
        cx.run_until_parked();
        on.run_until_parked();
        if typed(cx) {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(typed(cx), "{spot:?}");
    cx.update(|cx| malakt_mahoz::term::shared(cx).update(cx, |terms, cx| terms.close_all(cx)));
}
#[cfg(unix)]
every_place!(
    every_place_opens_the_sign_in_in_a_terminal,
    opens_the_sign_in_in_a_terminal_here
);

fn an_unsent_message_keeps_the_app_busy_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let mut on = here.cx(cx);
    let apart = here.app.is_some();
    assert_eq!(why_busy_left_alone(cx, apart.then_some(&mut on)), None);
    let chat = here.chat.clone();
    ui(&mut on, here.window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx));
        type_text(window, "どこで生れたか", cx);
    });
    assert_eq!(
        why_busy_left_alone(cx, apart.then_some(&mut on)),
        Some(Why::Draft),
        "{spot:?}"
    );
}
every_place!(
    every_place_keeps_the_app_busy_while_a_message_is_unsent,
    an_unsent_message_keeps_the_app_busy_here
);

fn answers_progress_and_takes_a_change_of_direction_here(cx: &mut TestAppContext, spot: Spot) {
    let (dir, path, mut store) = file_store();
    let bots = three_bots(&mut store);
    let one = store
        .create_task(None, &TaskDraft::titled("それは"))
        .unwrap()
        .id;
    let mut world = start_with(cx, store, bots);
    world.db = Some((dir, path));
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = here.cx(cx);
    let talk = on.update(|cx| here.chat.read(cx).session().clone());
    let talking = |cx: &mut TestAppContext, f: &dyn Fn(&Session) -> bool| {
        for _ in 0..1500 {
            cx.run_until_parked();
            if on.update(|cx| f(talk.read(cx))) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    };
    let answered = |text: &'static str| {
        move |s: &Session| {
            s.items
                .iter()
                .any(|i| matches!(i, Item::Assistant(t) if t.as_ref() == text))
        }
    };

    world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
    say_here(cx, &here, "聞くとそれは書");
    assert!(
        talking(cx, &|s| s.busy && s.pending.is_some()),
        "{spot:?}: しその当時"
    );

    world.routes.lock().unwrap().push_back("STATUS".into());
    world.say_back("ぷうわ");
    say_here(cx, &here, "吾輩は猫であ？");
    assert!(
        talking(cx, &|s| answered("ぷうわ")(s)
            && s.busy
            && s.pending.is_some()
            && s.queued.is_empty()),
        "{spot:?}: 感じがあったば"
    );

    world.routes.lock().unwrap().push_back("REDIRECT".into());
    world.say_back("スーと持ち上げ");
    say_here(cx, &here, "名前はまだ無");
    assert!(
        talking(cx, &|s| !s.busy
            && answered("スーと持ち上げ")(s)
            && s.queued.is_empty()
            && s.pending.is_none()),
        "{spot:?}: じがあったばかり"
    );
    let last = world.sent.lock().unwrap().last().unwrap().to_string();
    assert!(last.contains(malakt_ai::route::REDIRECT_NOTE), "{spot:?}");
    assert!(last.contains("名前はまだ無"), "{spot:?}");
    cx.update(ai::kill_all);
    cx.run_until_parked();
}
every_place!(
    every_place_answers_progress_and_takes_a_change_of_direction,
    answers_progress_and_takes_a_change_of_direction_here
);

fn keeps_a_quote_of_a_reply_inside_its_round_corners_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    world.say_back("> 吾輩は猫である。\n> 名前はまだ無い。");
    say_here(cx, &here, "うわり");
    wait_here(cx, &here, "名前はまだ無い");
    let row = reply_row_here(cx, &here);
    keeps_round_corners_here(cx, &here, ("ai-assistant", row), spot);
}
every_place!(
    every_place_keeps_a_quote_of_a_reply_inside_its_round_corners,
    keeps_a_quote_of_a_reply_inside_its_round_corners_here
);

fn prefixed(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    ui(cx, window, |_, _| {});
    cx.simulate_keystrokes(window, "ctrl-b");
    ui(cx, window, |_, _| {});
    cx.simulate_keystrokes(window, key);
    ui(cx, window, |_, _| {});
}

fn pane_count(cx: &mut TestAppContext, panes: &Entity<MainView>) -> usize {
    cx.update(|cx| panes.read(cx).layout.panes().len())
}

fn pick_new_pane(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    panes: &Entity<MainView>,
    name: &str,
) -> Entity<AiPane> {
    cx.simulate_input(window, name);
    cx.simulate_keystrokes(window, "enter");
    ui(cx, window, |_, _| {});
    cx.update(|cx| {
        let panes = panes.read(cx);
        assert!(panes.pane_pick.is_none());
        panes.children[&panes.layout.focus()]
            .read(cx)
            .bot_pane
            .clone()
            .expect("bot のペイン")
    })
}

fn said_by_keys(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    world: &World,
    talks: &[&Entity<AiPane>],
    text: &str,
) -> Vec<bool> {
    let sent = world.sent_count();
    world.say_back("名前はまだ無い。");
    ui(cx, window, |_, _| {});
    cx.simulate_input(window, text);
    cx.simulate_keystrokes(window, "enter");
    let sessions: Vec<Entity<Session>> = cx.update(|cx| {
        talks
            .iter()
            .map(|talk| talk.read(cx).session().clone())
            .collect()
    });
    for _ in 0..200 {
        cx.run_until_parked();
        let idle = cx.update(|cx| sessions.iter().all(|s| !s.read(cx).busy));
        if world.sent_count() > sent && idle {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(world.sent_count(), sent + 1, "{text}");
    cx.update(|cx| {
        sessions
            .iter()
            .map(|s| format!("{:?}", s.read(cx).items).contains(text))
            .collect()
    })
}

#[gpui_kit::test]
fn typing_follows_the_pane_the_keys_move_to_in_the_bots_window(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, chat) = open_bots_window(cx);
    set_bot(cx, &world.a.id);
    let panes = cx
        .update_window(window, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    ui(cx, window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx))
    });

    prefixed(cx, window, "v");
    let right = pick_new_pane(cx, window, &panes, &world.b.name);
    let talks = [&chat, &right];
    assert_eq!(
        said_by_keys(cx, window, &world, &talks, "q7xk1"),
        [false, true]
    );
    prefixed(cx, window, "h");
    assert_eq!(
        said_by_keys(cx, window, &world, &talks, "y9fz2"),
        [true, false]
    );
    prefixed(cx, window, "l");
    assert_eq!(
        said_by_keys(cx, window, &world, &talks, "w4kd3"),
        [false, true]
    );
    prefixed(cx, window, "x");
    assert_eq!(pane_count(cx, &panes), 1);
    assert_eq!(said_by_keys(cx, window, &world, &[&chat], "m2pv4"), [true]);

    prefixed(cx, window, "v");
    cx.simulate_keystrokes(window, "escape");
    ui(cx, window, |_, _| {});
    assert_eq!(pane_count(cx, &panes), 2);
    prefixed(cx, window, "x");
    assert_eq!(pane_count(cx, &panes), 1);
    prefixed(cx, window, "-");
    cx.simulate_keystrokes(window, "escape");
    ui(cx, window, |_, _| {});
    prefixed(cx, window, "k");
    assert_eq!(said_by_keys(cx, window, &world, &[&chat], "j8tn5"), [true]);
}

#[gpui_kit::test]
fn typing_follows_the_pane_the_keys_move_to_beside_the_tasks(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    ui(cx, window, |window, cx| {
        let focus = view.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    prefixed(cx, window, "v");
    let right = pick_new_pane(cx, window, &view, &world.a.name);
    let talks = [&right];
    assert_eq!(said_by_keys(cx, window, &world, &talks, "q7xk1"), [true]);

    let sent = world.sent_count();
    prefixed(cx, window, "h");
    cx.simulate_input(window, "y9fz2");
    cx.simulate_keystrokes(window, "enter");
    ui(cx, window, |_, _| {});
    assert_eq!(world.sent_count(), sent);
    prefixed(cx, window, "l");
    assert_eq!(said_by_keys(cx, window, &world, &talks, "w4kd3"), [true]);
    let session = cx.update(|cx| right.read(cx).session().clone());
    assert!(!cx.update(|cx| format!("{:?}", session.read(cx).items).contains("y9fz2")));
}

#[gpui_kit::test]
fn a_failed_reply_is_followed_by_a_new_send_and_the_chat_comes_back(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, chat) = open_bots_window(cx);
    set_bot(cx, &world.a.id);
    ui(cx, window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx))
    });
    assert_eq!(said_by_keys(cx, window, &world, &[&chat], "q7xk1"), [true]);

    let shared = session(cx);
    cx.simulate_input(window, "y9fz2");
    cx.simulate_keystrokes(window, "enter");
    wait(cx, "名前はまだ無い", |s| !s.busy);
    ui(cx, window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx))
    });
    assert_eq!(said_by_keys(cx, window, &world, &[&chat], "w4kd3"), [true]);
    let held = cx.update(|cx| shared.read(cx).chat_id().to_owned());

    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    let (window, chat) = open_bots_window(cx);
    ui(cx, window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx))
    });
    assert_eq!(cx.update(|cx| shared.read(cx).chat_id().to_owned()), held);
    assert_eq!(current_bot(cx), world.a.id);
    assert_eq!(said_by_keys(cx, window, &world, &[&chat], "m2pv4"), [true]);
    let items = cx.update(|cx| format!("{:?}", shared.read(cx).items));
    for text in ["q7xk1", "y9fz2", "w4kd3", "m2pv4"] {
        assert!(items.contains(text), "{text}: {items}");
    }
}

fn focused_bot_pane(cx: &mut TestAppContext, panes: &Entity<MainView>) -> Entity<AiPane> {
    cx.update(|cx| {
        let panes = panes.read(cx);
        panes.children[&panes.layout.focus()]
            .read(cx)
            .bot_pane
            .clone()
            .expect("bot のペイン")
    })
}

#[gpui_kit::test]
fn typing_stays_with_the_pane_through_swap_zoom_resize_tabs_and_copies(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, chat) = open_bots_window(cx);
    set_bot(cx, &world.a.id);
    let panes = cx
        .update_window(window, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    ui(cx, window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx))
    });
    prefixed(cx, window, "v");
    let right = pick_new_pane(cx, window, &panes, &world.b.name);
    let talks = [&chat, &right];
    let width = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let layout = &panes.read(cx).layout;
            let at = layout.focus();
            let rects = layout.rects();
            let rect = rects.iter().find(|(id, _)| *id == at).unwrap().1;
            (rect.x, rect.w)
        })
    };

    let before = width(cx);
    prefixed(cx, window, "shift-h");
    assert!(width(cx).0 < before.0);
    assert_eq!(
        said_by_keys(cx, window, &world, &talks, "q7xk1"),
        [false, true]
    );

    prefixed(cx, window, "z");
    assert!(cx.update(|cx| panes.read(cx).layout.zoomed()));
    assert_eq!(
        said_by_keys(cx, window, &world, &talks, "y9fz2"),
        [false, true]
    );
    prefixed(cx, window, "z");
    assert!(!cx.update(|cx| panes.read(cx).layout.zoomed()));

    let before = width(cx);
    prefixed(cx, window, "r");
    cx.simulate_keystrokes(window, "l");
    ui(cx, window, |_, _| {});
    cx.simulate_keystrokes(window, "enter");
    ui(cx, window, |_, _| {});
    assert!(width(cx).1 > before.1);
    assert_eq!(
        said_by_keys(cx, window, &world, &talks, "w4kd3"),
        [false, true]
    );

    prefixed(cx, window, "t");
    cx.simulate_keystrokes(window, "escape");
    ui(cx, window, |_, _| {});
    assert_eq!(pane_count(cx, &panes), 3);
    let tab = focused_bot_pane(cx, &panes);
    let three = [&chat, &right, &tab];
    prefixed(cx, window, "p");
    assert_eq!(
        said_by_keys(cx, window, &world, &three, "m2pv4"),
        [false, true, false]
    );
    prefixed(cx, window, "n");
    assert_eq!(
        said_by_keys(cx, window, &world, &three, "j8tn5"),
        [false, false, true]
    );

    prefixed(cx, window, "d");
    assert_eq!(pane_count(cx, &panes), 4);
    let copy = focused_bot_pane(cx, &panes);
    assert_eq!(said_by_keys(cx, window, &world, &[&copy], "c5rb6"), [true]);
    prefixed(cx, window, "x");
    assert_eq!(pane_count(cx, &panes), 3);

    let windows = cx.update(|cx| cx.windows().len());
    prefixed(cx, window, "w");
    assert_eq!(pane_count(cx, &panes), 2);
    assert_eq!(cx.update(|cx| cx.windows().len()), windows + 1);
}

#[gpui_kit::test]
fn a_bot_pressed_in_the_main_window_takes_what_is_typed_next(cx: &mut TestAppContext) {
    let world = start(cx);
    let (main, view) = open(cx);
    let order: Vec<String> =
        cx.update(|cx| view.read(cx).bots.iter().map(|b| b.id.clone()).collect());
    let row = |id: &str| {
        order
            .iter()
            .position(|b| b == id)
            .expect("左のメニューの行")
    };
    let (bots, chat) = open_bots_window(cx);
    set_bot(cx, &world.a.id);
    let panes = cx
        .update_window(bots, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    ui(cx, bots, |window, cx| {
        window.activate_window();
        chat.update(cx, |pane, cx| pane.focus_input(window, cx))
    });
    prefixed(cx, bots, "v");
    let right = pick_new_pane(cx, bots, &panes, &world.b.name);
    let talks = [&chat, &right];

    for (bot, text, went) in [
        (&world.a, "q7xk1", [true, false]),
        (&world.b, "y9fz2", [false, true]),
        (&world.a, "w4kd3", [true, false]),
    ] {
        ui(cx, main, |window, _| window.activate_window());
        click(cx, main, ("bot", row(&bot.id)));
        assert_eq!(cx.update(|cx| cx.active_window()), Some(bots), "{text}");
        assert_eq!(said_by_keys(cx, bots, &world, &talks, text), went);
    }

    drop((chat, panes, right));
    cx.update_window(bots, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    let (bots, chat) = open_bots_window(cx);
    let (_, panes) = bots_window_panes(cx, bots);
    let panes = panes.expect("ペインが戻る");
    let right = cx.update(|cx| {
        let panes = panes.read(cx);
        panes
            .children
            .values()
            .find_map(|child| child.read(cx).bot_pane.clone())
            .expect("bot のペイン")
    });
    ui(cx, main, |window, _| window.activate_window());
    click(cx, main, ("bot", row(&world.b.id)));
    assert_eq!(cx.update(|cx| cx.active_window()), Some(bots));
    assert_eq!(
        said_by_keys(cx, bots, &world, &[&chat, &right], "m2pv4"),
        [false, true]
    );
}

fn tmux_bots_window(
    cx: &mut TestAppContext,
) -> (World, AnyWindowHandle, Entity<AiPane>, Entity<MainView>) {
    let world = start(cx);
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            db.store.set_setting("panes.keys", Some("tmux")).unwrap()
        })
    });
    let (window, chat) = open_bots_window(cx);
    set_bot(cx, &world.a.id);
    let panes = cx
        .update_window(window, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    ui(cx, window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx))
    });
    (world, window, chat, panes)
}

#[gpui_kit::test]
fn the_tmux_keys_split_down_and_move_between_the_panes_that_take_the_typing(
    cx: &mut TestAppContext,
) {
    let (world, window, chat, panes) = tmux_bots_window(cx);
    prefixed(cx, window, "shift-'->\"");
    let below = pick_new_pane(cx, window, &panes, &world.b.name);
    let talks = [&chat, &below];

    for (key, text, went) in [
        ("o", "q7xk1", [true, false]),
        (";", "y9fz2", [false, true]),
        ("up", "w4kd3", [true, false]),
        ("down", "m2pv4", [false, true]),
    ] {
        prefixed(cx, window, key);
        assert_eq!(said_by_keys(cx, window, &world, &talks, text), went);
    }
}

#[gpui_kit::test]
fn typing_stays_with_the_pane_through_the_tmux_keys(cx: &mut TestAppContext) {
    let (world, window, chat, panes) = tmux_bots_window(cx);
    prefixed(cx, window, "shift-5->%");
    let right = pick_new_pane(cx, window, &panes, &world.b.name);
    let talks = [&chat, &right];
    let left_edge = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let layout = &panes.read(cx).layout;
            let at = layout.focus();
            let rects = layout.rects();
            rects.iter().find(|(id, _)| *id == at).unwrap().1.x
        })
    };

    let before = left_edge(cx);
    prefixed(cx, window, "shift-[->{");
    assert!(left_edge(cx) < before);
    prefixed(cx, window, "z");
    assert!(cx.update(|cx| panes.read(cx).layout.zoomed()));
    assert_eq!(
        said_by_keys(cx, window, &world, &talks, "q7xk1"),
        [false, true]
    );
    prefixed(cx, window, "z");
    prefixed(cx, window, "r");
    cx.simulate_keystrokes(window, "l");
    ui(cx, window, |_, _| {});
    cx.simulate_keystrokes(window, "enter");
    ui(cx, window, |_, _| {});
    assert_eq!(
        said_by_keys(cx, window, &world, &talks, "y9fz2"),
        [false, true]
    );

    prefixed(cx, window, "c");
    cx.simulate_keystrokes(window, "escape");
    ui(cx, window, |_, _| {});
    assert_eq!(pane_count(cx, &panes), 3);
    let tab = focused_bot_pane(cx, &panes);
    let three = [&chat, &right, &tab];
    prefixed(cx, window, "p");
    assert_eq!(
        said_by_keys(cx, window, &world, &three, "w4kd3"),
        [false, true, false]
    );
    prefixed(cx, window, "n");
    assert_eq!(
        said_by_keys(cx, window, &world, &three, "m2pv4"),
        [false, false, true]
    );

    prefixed(cx, window, "d");
    assert_eq!(pane_count(cx, &panes), 4);
    let copy = focused_bot_pane(cx, &panes);
    assert_eq!(said_by_keys(cx, window, &world, &[&copy], "j8tn5"), [true]);
    prefixed(cx, window, "x");
    assert_eq!(pane_count(cx, &panes), 3);

    let windows = cx.update(|cx| cx.windows().len());
    prefixed(cx, window, "shift-1->!");
    assert_eq!(pane_count(cx, &panes), 2);
    assert_eq!(cx.update(|cx| cx.windows().len()), windows + 1);
}

fn keeps_an_edited_message_inside_the_round_corners_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    let on = &mut here.cx(cx);
    world.say_back("書生");
    say_here(cx, &here, "吾輩は猫である");
    wait_here(cx, &here, "名前はまだ無い");
    click_here(cx, &here, ("ai-edit", 0usize));
    pump(cx, on);
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(on, here.window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(on, here.window, &format!("{spot:?} {choice:?}"));
    }
}

every_place!(
    every_place_keeps_an_edited_message_inside_the_round_corners,
    keeps_an_edited_message_inside_the_round_corners_here
);
