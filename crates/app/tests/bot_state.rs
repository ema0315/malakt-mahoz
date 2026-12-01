//! bot の設定と会話が、保存して読み直しても、ほかの bot と混ざらないことを確かめるシナリオテスト。
//!
//! 確かめること:
//! - 設定で書いた名前とインストラクションは、閉じる・ほかの bot を開く・別の場所の設定を開く、の
//!   どれでも保存され、開き直すと同じものが出る
//! - 設定を開いて閉じるだけでは、どの bot も 1 文字も変わらない
//! - 設定を開いている間に AI や別の場所が bot を書き換えても、古い中身で上書きしない
//! - 会話と並列の会話は、話した bot のものとしてだけ出る。アプリを開き直しても同じ

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    px, size, AnyWindowHandle, AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds,
    WindowOptions,
};
use malakt_ai::keys::{KeyStore, MemoryKeys};
use malakt_ai::shell::Spec;
use malakt_ai::Provider;
use malakt_core::bots::{AiBot, BotPatch};
use malakt_core::{Store, TaskDraft};
use malakt_mahoz::ai::{self, Item, Session};
use malakt_mahoz::state::CustomizeSection;
use malakt_mahoz::{db, AiConfig, AiPane, MainView, Modal};
use serde_json::{json, Value};

struct World {
    /// AI に送った本文。
    sent: Arc<Mutex<Vec<Value>>>,
    replies: Arc<Mutex<VecDeque<Value>>>,
    /// 振り分け役の答え（NEW で並列の会話にする）。
    routes: Arc<Mutex<VecDeque<String>>>,
    /// GitHub のリンクを読むコマンド。長いコマンドにすると、その会話は読み終わるまで動いたままになる。
    gh: Arc<Mutex<String>>,
    config: AiConfig,
    /// はじめからある bot と、足した 2 つ。
    first: AiBot,
    a: AiBot,
    b: AiBot,
    /// データベースのファイル。別のプロセスの代わりのアプリも、同じファイルを開く（[`Spot::Child`]）。
    db: Option<(tempfile::TempDir, std::path::PathBuf)>,
}

impl World {
    fn reply(&self, value: Value) {
        self.replies.lock().unwrap().push_back(value);
    }

    fn say_back(&self, text: &str) {
        self.reply(text_reply(text));
    }

    /// `n` 番目に送った本文の、最初の指示。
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

fn text_reply(text: &str) -> Value {
    json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": text}]})
}

fn tool_reply(id: &str, name: &str, input: Value) -> Value {
    json!({"stop_reason": "tool_use", "content": [
        {"type": "tool_use", "id": id, "name": name, "input": input},
    ]})
}

/// bot を 3 つ持つデータベース。はじめからある bot、秘書、開発。
fn three_bots(store: &mut Store) -> (AiBot, AiBot, AiBot) {
    let first = store.ai_bots().unwrap().remove(0);
    let a = store.create_ai_bot("迫と", "敬語で短く答える").unwrap();
    let b = store.create_ai_bot("開発", "定するそもそも").unwrap();
    store
        .remember_ai_bot(&a.id, "勅を排除する日本国民")
        .unwrap();
    store.remember_ai_bot(&b.id, "安全と生存を保持").unwrap();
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

/// ファイルのデータベース。別のプロセスの代わりのアプリからも開ける。
fn file_store() -> (tempfile::TempDir, std::path::PathBuf, Store) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let store = Store::open(&path).unwrap();
    (dir, path, store)
}

fn start_with(cx: &mut TestAppContext, store: Store, bots: (AiBot, AiBot, AiBot)) -> World {
    cx.executor().allow_parking();
    let sent: Arc<Mutex<Vec<Value>>> = Arc::default();
    let replies: Arc<Mutex<VecDeque<Value>>> = Arc::default();
    let routes: Arc<Mutex<VecDeque<String>>> = Arc::default();
    let gh = Arc::new(Mutex::new("exit 1".to_owned()));
    let keys = Arc::new(MemoryKeys::default());
    keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let config = AiConfig {
        keys,
        env: Arc::new(|_| None),
        post: Arc::new({
            let (sent, replies, routes) = (sent.clone(), replies.clone(), routes.clone());
            move |_, _, body, _| {
                if body["system"].to_string().contains("振り分け役") {
                    let answer = routes.lock().unwrap().pop_front();
                    return answer
                        .map(|a| text_reply(&a))
                        .ok_or_else(|| "るこれは人類普遍の原理でありこの憲法はかか".into());
                }
                sent.lock().unwrap().push(body.clone());
                replies
                    .lock()
                    .unwrap()
                    .pop_front()
                    .ok_or_else(|| "言しこの憲法を確定するそもそも国".into())
            }
        }),
        get: Arc::new(|url, _| Err(format!("れを享受す {url} を読めません"))),
        probe: Arc::new(|url, _| Err(format!("れを享受す {url} る日本国民は恒"))),
        form: Arc::new(|url, _| Err(format!("れを享受す {url} のであるわれ"))),
        gh: Arc::new({
            let gh = gh.clone();
            move |_| Spec::shell(&gh.lock().unwrap())
        }),
        slack: Arc::new(|_| Vec::new()),
        whoami: Arc::new(|_| vec![Spec::shell("exit 1")]),
        gh_progress: Arc::new(|_| vec![Spec::shell("exit 1")]),
        forge: Arc::new(|_, _| vec![Spec::shell("exit 1")]),
        forge_login: Arc::new(|_| None),
        forge_progress: Arc::new(|_, _| Vec::new()),
        slack_wait: Duration::from_secs(20),
        files: std::env::temp_dir().join(format!("malakt-bot-state-{}", std::process::id())),
    };
    cx.update(|cx| malakt_mahoz::init_with(store, config.clone(), cx));
    World {
        sent,
        replies,
        routes,
        gh,
        config,
        first: bots.0,
        a: bots.1,
        b: bots.2,
        db: None,
    }
}

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    let opened = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size: size(px(2000.), px(1125.)),
            })),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                let mut view = MainView::new(window, cx);
                view.motion = false;
                view
            })
        })
        .expect("ウィンドウを開く")
    });
    // ほかの場所を押したときの保存（Blur）は、手前のウィンドウでだけ起きる
    ui(cx, opened.0, |window, _| window.activate_window());
    opened
}

fn ui(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    f: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
) {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        f(window, cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn session(cx: &mut TestAppContext) -> Entity<Session> {
    cx.update(|cx| ai::shared(cx))
}

fn read<R>(cx: &mut TestAppContext, f: impl FnOnce(&Session) -> R) -> R {
    let session = session(cx);
    cx.update(|cx| f(session.read(cx)))
}

fn wait(cx: &mut TestAppContext, what: &str, f: impl Fn(&Session) -> bool) {
    for _ in 0..1500 {
        cx.run_until_parked();
        if read(cx, &f) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("の代表者がこれを行使しそ: {what}");
}

/// 保存してある bot。並びは一覧の順。
fn bots(cx: &mut TestAppContext) -> Vec<AiBot> {
    cx.update(|cx| db::shared(cx).read(cx).store.ai_bots().unwrap())
}

fn bot(cx: &mut TestAppContext, id: &str) -> AiBot {
    cx.update(|cx| db::shared(cx).read(cx).store.ai_bot(id).unwrap())
}

/// 画面の外（AI のツールや MCP と同じ道）から bot を書き換える。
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

/// 「カスタマイズ」の AI bot を開く。
fn open_customize(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::AiBots, window, cx);
        })
    });
}

/// 「カスタマイズ」を閉じる（× や外側を押したとき）。
fn close_customize(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.close_top_dialog(window, cx))
    });
    // 閉じたあとに届くフォーカスの知らせまで進める
    ui(cx, window, |_, _| {});
}

/// チャットを開き、その中の「AI の設定」を出す。
fn open_pane_settings(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
) -> Entity<AiPane> {
    if !cx.update(|cx| view.read(cx).ai_open) {
        ui(cx, window, |window, cx| window.click("ai-toggle", cx));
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

/// その場所の設定。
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
            .expect("人類普遍の原理であり")
            .read(cx)
            .settings
            .clone(),
    })
}

/// その場所の設定で、今開いている bot。
fn open_bot_of(cx: &mut TestAppContext, view: &Entity<MainView>, place: Place) -> Option<String> {
    let settings = settings_of(cx, view, place);
    cx.update(|cx| settings.read(cx).bot_open.clone())
}

/// 設定の一覧の `ix` 番目の bot の行を押す（閉じていれば開き、開いていれば保存して閉じる）。
/// 開いた bot の中身で下の行が画面の外に出るので、行を押したときの処理を直接呼ぶ。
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

/// 開いている bot があれば、Esc で閉じる。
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

/// 入力欄を押して、中身を全部 `text` に打ち替える。フォーカスは欄に残る。
fn retype(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str, text: &str) {
    ui(cx, window, |window, cx| window.click(id, cx));
    ui(cx, window, |window, cx| window.press("secondary-a", cx));
    ui(cx, window, |window, cx| window.input(text, cx));
}

/// 開いている bot の入力欄に出ている名前とインストラクション。
/// 出ているものを変えずに保存させると何も変わらないことで確かめる代わりに、欄を全部選んでコピーする。
fn shown(cx: &mut TestAppContext, window: AnyWindowHandle) -> (String, String) {
    fn copy(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> String {
        // 空の欄ではコピーされないので、前のものが残らないようにしておく
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new()));
        ui(cx, window, |window, cx| window.click(id, cx));
        ui(cx, window, |window, cx| window.press("secondary-a", cx));
        ui(cx, window, |window, cx| window.press("secondary-c", cx));
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    }
    let name = copy(cx, window, "ai-bot-name");
    let text = copy(cx, window, "ai-bot-text");
    (name, text)
}

/// チャットの入力欄に書いて送る。
fn say(cx: &mut TestAppContext, window: AnyWindowHandle, pane: &Entity<AiPane>, text: &str) {
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input(text, cx);
        window.click("ai-send", cx);
    });
}

fn open_chat_pane(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
) -> Entity<AiPane> {
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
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

/// 設定を開く 2 つの場所。「カスタマイズ」のダイアログと、チャットの中の「AI の設定」。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Customize,
    Pane,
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
                ui(cx, window, |window, cx| window.click("ai-sub-close", cx));
                ui(cx, window, |_, _| {});
            }
        }
    }
}

/// 設定を開いて閉じる、bot の行を開いて閉じる、Esc で閉じる、ほかの bot を開く。
/// 何も書いていなければ、どの bot も 1 文字も変わらず、更新の時刻も進まない。
#[gpui_kit::test]
fn opening_and_closing_settings_changes_no_bot(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx);
    let before = bots(cx);
    assert_eq!(before.len(), 3);
    for place in PLACES {
        // 開いて、そのまま閉じる
        open_place(cx, window, &view, place);
        close_place(cx, window, &view, place);
        assert_eq!(bots(cx), before, "{place:?}: び戦争の惨禍");
        open_place(cx, window, &view, place);
        for ix in 0..3 {
            close_open_bot(cx, window, &view, place);
            // 行を開いて閉じる
            press_row(cx, window, &view, place, ix);
            press_row(cx, window, &view, place, ix);
            assert_eq!(bots(cx), before, "{place:?}: bot {ix} に諸国民との協");
            // 開いて、欄を押してから Esc
            press_row(cx, window, &view, place, ix);
            ui(cx, window, |window, cx| window.click("ai-bot-name", cx));
            ui(cx, window, |window, cx| window.click("ai-bot-text", cx));
            ui(cx, window, |window, cx| window.press("escape", cx));
            assert_eq!(bots(cx), before, "{place:?}: bot {ix} を Esc で閉じる");
            assert_eq!(
                open_bot_of(cx, &view, place),
                None,
                "{place:?}: Esc で bot が閉じる"
            );
            // 開いたまま、次の bot を開く
            press_row(cx, window, &view, place, ix);
            press_row(cx, window, &view, place, (ix + 1) % 3);
            assert_eq!(bots(cx), before, "{place:?}: bot {ix} から次を開く");
            // 開いたまま、設定ごと閉じて開き直す
            close_place(cx, window, &view, place);
            assert_eq!(bots(cx), before, "{place:?}: bot の協和による成果と");
            open_place(cx, window, &view, place);
            assert_eq!(bots(cx), before, "{place:?}: 定するそ");
        }
        close_place(cx, window, &view, place);
    }
    assert_eq!(bots(cx), before);
}

/// 開いた bot の欄には、その bot の名前とインストラクションが出る。ほかの bot を開くと、その bot のものに変わる。
#[gpui_kit::test]
fn an_open_bot_shows_its_own_name_and_instructions(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    for place in PLACES {
        open_place(cx, window, &view, place);
        for round in 0..2 {
            close_open_bot(cx, window, &view, place);
            for (ix, bot) in [&world.first, &world.a, &world.b].into_iter().enumerate() {
                press_row(cx, window, &view, place, ix);
                assert_eq!(
                    shown(cx, window),
                    (bot.name.clone(), bot.instructions.clone()),
                    "{place:?} {round} の権: bot {ix}"
                );
            }
        }
        close_place(cx, window, &view, place);
    }
    // 見ただけなので、何も変わっていない
    assert_eq!(
        bots(cx),
        vec![world.first.clone(), world.a.clone(), world.b.clone()]
    );
}

/// 設定で書いた名前とインストラクションは、Enter・行を閉じる・ほかの bot を開く、のどれでも保存され、
/// 書いた bot にだけ入る。開き直すと、書いたものが出る。
#[gpui_kit::test]
fn what_is_written_in_settings_is_saved_to_that_bot_and_read_back(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    for (n, place) in PLACES.into_iter().enumerate() {
        open_place(cx, window, &view, place);
        let (a_name, a_text) = (format!("迫と {n}"), format!("生存を保持し {n}\n2 行目"));
        let (b_name, b_text) = (format!("開発 {n}"), format!("コードだけ {n}"));
        let first = bot(cx, &world.first.id);

        // 名前は Enter で保存する
        press_row(cx, window, &view, place, 1);
        retype(cx, window, "ai-bot-name", &a_name);
        ui(cx, window, |window, cx| window.press("enter", cx));
        assert_eq!(bot(cx, &world.a.id).name, a_name, "{place:?}");
        // インストラクションは、書いたままほかの bot を開くと保存する
        retype(cx, window, "ai-bot-text", &a_text);
        press_row(cx, window, &view, place, 2);
        let a = bot(cx, &world.a.id);
        assert_eq!(
            (a.name.as_str(), a.instructions.as_str()),
            (&*a_name, &*a_text)
        );
        // 開いた bot には、その bot の中身が出ている（前の bot に書いたものは出ない）
        let b = bot(cx, &world.b.id);
        assert_eq!(shown(cx, window), (b.name.clone(), b.instructions.clone()));

        // 名前もインストラクションも書いたまま、行を閉じる
        retype(cx, window, "ai-bot-name", &b_name);
        retype(cx, window, "ai-bot-text", &b_text);
        press_row(cx, window, &view, place, 2);
        let b = bot(cx, &world.b.id);
        assert_eq!(
            (b.name.as_str(), b.instructions.as_str()),
            (&*b_name, &*b_text)
        );
        // ほかの bot は変わらない
        assert_eq!(bot(cx, &world.a.id), a, "{place:?}");
        assert_eq!(bot(cx, &world.first.id), first, "{place:?}");
        // 覚えたことなど、書いていない項目もそのまま
        assert_eq!(b.memory, world.b.memory);
        assert_eq!(a.memory, world.a.memory);

        // 開き直すと、保存したものが出る
        press_row(cx, window, &view, place, 1);
        assert_eq!(shown(cx, window), (a_name.clone(), a_text.clone()));
        press_row(cx, window, &view, place, 2);
        assert_eq!(shown(cx, window), (b_name.clone(), b_text.clone()));
        press_row(cx, window, &view, place, 2);
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.a.id), a, "{place:?}");
        assert_eq!(bot(cx, &world.b.id), b, "{place:?}");
    }
}

/// 名前やインストラクションを書いたまま（Enter も、ほかの場所を押すこともせずに）設定を閉じても、
/// 書いたものは保存される。
#[gpui_kit::test]
fn what_is_written_is_saved_when_the_settings_close(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    for (n, place) in PLACES.into_iter().enumerate() {
        let b_before = bot(cx, &world.b.id);
        open_place(cx, window, &view, place);
        press_row(cx, window, &view, place, 1);
        let name = format!("とわが国全土に {n}");
        retype(cx, window, "ai-bot-name", &name);
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.a.id).name, name, "{place:?}: 名前");

        open_place(cx, window, &view, place);
        // 閉じる前に開いていた bot が開いたままでも、閉じていても、押して開いた状態にそろえる
        if open_bot_of(cx, &view, place).is_none() {
            press_row(cx, window, &view, place, 1);
        }
        let text = format!("を享受するこれ {n}");
        retype(cx, window, "ai-bot-text", &text);
        close_place(cx, window, &view, place);
        let a = bot(cx, &world.a.id);
        assert_eq!(a.instructions, text, "{place:?}: インストラクション");
        assert_eq!(a.name, name, "{place:?}");
        assert_eq!(bot(cx, &world.b.id), b_before, "{place:?}: ほかの bot");

        // 開き直しても、閉じても、保存したまま
        open_place(cx, window, &view, place);
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.a.id), a, "{place:?}");
    }
}

/// 設定で bot を開いている間に、AI のツールや別の場所がその bot を書き換える。
/// そのあと設定を閉じても、行を閉じても、ほかの bot を開いても、bot を足しても、
/// 設定が開いたときの古い中身で上書きしない。
#[gpui_kit::test]
fn open_settings_do_not_overwrite_a_bot_changed_elsewhere(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    type Leave = fn(&mut TestAppContext, AnyWindowHandle, &Entity<MainView>, Place);
    let leaves: [(&str, Leave); 5] = [
        ("設定を閉じる", |cx, window, view, place| {
            close_place(cx, window, view, place)
        }),
        ("行を閉じる", |cx, window, view, place| {
            press_row(cx, window, view, place, 1)
        }),
        ("ほかの bot を開く", |cx, window, view, place| {
            press_row(cx, window, view, place, 2)
        }),
        ("bot であり", |cx, window, _, _| {
            ui(cx, window, |window, cx| window.click("ai-bot-add", cx));
        }),
        (
            "を決意しここに、沢を確保し政府",
            |cx, window, view, place| {
                ui(cx, window, |window, cx| window.click("ai-bot-text", cx));
                ui(cx, window, |window, cx| window.click("ai-bot-name", cx));
                ui(cx, window, |window, cx| window.click("ai-bot-text", cx));
                press_row(cx, window, view, place, 1);
            },
        ),
    ];
    let mut n = 0;
    for place in PLACES {
        for (what, leave) in leaves {
            n += 1;
            let case = format!("{place:?}: {what}");
            open_place(cx, window, &view, place);
            // 前の回で開いたままの bot があれば閉じて、秘書を開き直す
            close_open_bot(cx, window, &view, place);
            press_row(cx, window, &view, place, 1);
            let (name, text) = (
                format!("AI 想を深く自覚 {n}"),
                format!("AI 民の公正と信 {n}"),
            );
            let written = write_bot(
                cx,
                &world.a.id,
                BotPatch {
                    name: Some(name.clone()),
                    instructions: Some(text.clone()),
                    ..Default::default()
                },
            );
            let b = bot(cx, &world.b.id);
            leave(cx, window, &view, place);
            assert_eq!(bot(cx, &world.a.id), written, "{case}");
            assert_eq!(bot(cx, &world.b.id), b, "{case}: ほかの bot");
            // 開き直すと、書き換えたあとの中身が出る
            close_place(cx, window, &view, place);
            open_place(cx, window, &view, place);
            close_open_bot(cx, window, &view, place);
            press_row(cx, window, &view, place, 1);
            assert_eq!(shown(cx, window), (name, text), "{case}");
            press_row(cx, window, &view, place, 1);
            close_place(cx, window, &view, place);
            assert_eq!(bot(cx, &world.a.id), written, "{case}: よるものであつて");
        }
    }
}

/// インストラクションを空にする書き換えが外から入っても、設定は古い指示を書き戻さない。
/// 逆に、指示のある bot を、設定が開いたときの空の中身で消さない。
#[gpui_kit::test]
fn open_settings_neither_restore_nor_empty_instructions(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    for place in PLACES {
        // 指示のない bot（はじめからある bot）を開いておき、外から指示を書く
        open_place(cx, window, &view, place);
        press_row(cx, window, &view, place, 0);
        let written = write_bot(
            cx,
            &world.first.id,
            BotPatch {
                instructions: Some(format!("{place:?} 孫のために諸国民との協和に")),
                ..Default::default()
            },
        );
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.first.id), written, "{place:?}: 人間相互の関");
        open_place(cx, window, &view, place);
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.first.id), written, "{place:?}: れらの子");

        // 今度は外から空にする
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
        assert_eq!(bot(cx, &world.first.id), emptied, "{place:?}: 法法令及び詔");
        // 次の場所のために、行を閉じておく
        open_place(cx, window, &view, place);
        close_open_bot(cx, window, &view, place);
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.first.id), emptied, "{place:?}");
    }
}

/// 同じ bot を「カスタマイズ」とチャットの「AI の設定」の両方で開く。片方で書いて保存したものを、
/// もう片方が閉じるときに古い中身で上書きしない。
#[gpui_kit::test]
fn two_open_settings_do_not_overwrite_each_other(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    // チャットの設定で秘書を開いたまま、チャットに戻る
    let pane = open_pane_settings(cx, window, &view);
    press_row(cx, window, &view, Place::Pane, 1);
    assert_eq!(
        cx.update(|cx| pane.read(cx).settings.read(cx).bot_open.clone()),
        Some(world.a.id.clone())
    );
    ui(cx, window, |window, cx| window.click("ai-sub-close", cx));
    assert_eq!(bot(cx, &world.a.id), world.a);

    // 「カスタマイズ」で同じ bot を開いて書き、行を閉じて保存する
    open_customize(cx, window, &view);
    press_row(cx, window, &view, Place::Customize, 1);
    retype(cx, window, "ai-bot-name", "し人間相互の関係を支配す");
    retype(cx, window, "ai-bot-text", "確保し政府の行為によつて");
    press_row(cx, window, &view, Place::Customize, 1);
    let saved = bot(cx, &world.a.id);
    assert_eq!(saved.name, "し人間相互の関係を支配す");
    assert_eq!(saved.instructions, "確保し政府の行為によつて");
    close_customize(cx, window, &view);
    assert_eq!(bot(cx, &world.a.id), saved);

    // チャットの設定に戻ると、開いたままの bot には保存した中身が出ている
    open_pane_settings(cx, window, &view);
    assert_eq!(
        open_bot_of(cx, &view, Place::Pane),
        Some(world.a.id.clone())
    );
    assert_eq!(
        shown(cx, window),
        (saved.name.clone(), saved.instructions.clone())
    );
    // 行を閉じても、設定を閉じても、古い中身で上書きしない
    press_row(cx, window, &view, Place::Pane, 1);
    assert_eq!(bot(cx, &world.a.id), saved, "チャットの設定の行を閉じる");
    ui(cx, window, |window, cx| window.click("ai-sub-close", cx));
    assert_eq!(bot(cx, &world.a.id), saved, "チャットの設定を閉じる");

    // 逆に、チャットの設定で書いたものを、「カスタマイズ」が上書きしない
    open_customize(cx, window, &view);
    press_row(cx, window, &view, Place::Customize, 2);
    close_customize(cx, window, &view);
    open_pane_settings(cx, window, &view);
    press_row(cx, window, &view, Place::Pane, 2);
    retype(cx, window, "ai-bot-text", "願し人間相互の関係を支配す");
    press_row(cx, window, &view, Place::Pane, 2);
    ui(cx, window, |window, cx| window.click("ai-sub-close", cx));
    let saved_b = bot(cx, &world.b.id);
    assert_eq!(saved_b.instructions, "願し人間相互の関係を支配す");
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

/// AI がツールで bot を書き換えたあと、開いたままの設定を閉じても、AI が書いた中身が残る。
/// ほかの bot には何も入らない。
#[gpui_kit::test]
fn a_bot_changed_by_the_ai_survives_open_settings(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    let pane = open_chat_pane(cx, window, &view);
    // 「カスタマイズ」で開発の bot を開いたままにする
    open_customize(cx, window, &view);
    press_row(cx, window, &view, Place::Customize, 2);
    close_customize(cx, window, &view);

    world.reply(tool_reply(
        "t1",
        "update_ai_bot",
        json!({"id": world.b.id, "name": "ないやうに", "instructions": "国民は 3 つまで"}),
    ));
    world.say_back("ることを決。");
    say(cx, window, &pane, "開発の bot のないやうにするこ");
    wait(cx, "AI とのないやう", |s| {
        !s.busy && matches!(s.items.last(), Some(Item::Assistant(_)))
    });
    let changed = bot(cx, &world.b.id);
    assert_eq!(
        (changed.name.as_str(), changed.instructions.as_str()),
        ("ないやうに", "国民は 3 つまで")
    );

    // 設定を開いて閉じる、開いたままの行を閉じる
    open_customize(cx, window, &view);
    close_customize(cx, window, &view);
    assert_eq!(bot(cx, &world.b.id), changed, "び戦争の惨禍");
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

/// 今の会話が、会話の一覧でどの bot のものになっているか。まだ保存していない会話は `None`。
fn listed_bot(cx: &mut TestAppContext, first: &str) -> Option<String> {
    read(cx, |s| {
        s.chats
            .iter()
            .find(|c| c.id == s.chat_id())
            .map(|c| c.bot.clone().unwrap_or_else(|| first.to_owned()))
    })
}

/// 開いている会話は、いつもその会話を話した bot のものとして出る。
fn assert_chat_matches_bot(cx: &mut TestAppContext, world: &World, case: &str) {
    if let Some(owner) = listed_bot(cx, &world.first.id) {
        assert_eq!(current_bot(cx), owner, "{case}: 会話の bot 想を深く自 bot");
    }
}

/// bot ごとに話した会話は、その bot のものとして残る。bot を切り替えても、会話を一覧から開いても、
/// 出ている bot と会話の bot は同じで、送るときの指示もその bot のものになる。
#[gpui_kit::test]
fn each_chat_stays_with_the_bot_it_was_held_with(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    let pane = open_chat_pane(cx, window, &view);
    let talks = [
        (world.first.clone(), "最初の bot 和を愛"),
        (world.a.clone(), "て平和を愛"),
        (world.b.clone(), "と決意した"),
    ];
    let mut chats: Vec<String> = Vec::new();
    for (ix, (bot, text)) in talks.iter().enumerate() {
        set_bot(cx, &bot.id);
        assert_eq!(current_bot(cx), bot.id);
        // 切り替えた先に、前の bot の会話は出ない
        assert!(read(cx, |s| s.items.is_empty()), "{}", bot.name);
        world.say_back(&format!("{} です。", bot.name));
        say(cx, window, &pane, text);
        wait(cx, "憲法を確定", |s| !s.busy && s.items.len() >= 2);
        assert!(
            world
                .system(ix)
                .contains(&format!("「{}」という名前", bot.name)),
            "{}",
            world.system(ix)
        );
        for (other, _) in talks.iter().filter(|(other, _)| other.id != bot.id) {
            if !other.instructions.is_empty() {
                assert!(!world.system(ix).contains(&other.instructions));
            }
        }
        assert_chat_matches_bot(cx, &world, &bot.name);
        chats.push(read(cx, |s| s.chat_id().to_owned()));
    }
    // 一覧には、話した bot ごとに 1 つずつ入っている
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
        // はじめからある bot と話した会話は、bot を選ぶ前のものなら bot なしで残る
        let owner = owner.1.as_deref().unwrap_or(&world.first.id);
        assert_eq!(owner, bot.id, "{}", bot.name);
    }

    // bot を切り替えると、その bot と話した会話が開く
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

    // 一覧から会話を開いても、会話の bot と出ている bot はずれない。続きはその会話の bot が答える
    for ((bot, text), chat) in talks.iter().zip(&chats) {
        let shared = session(cx);
        cx.update(|cx| shared.update(cx, |s, cx| s.open_chat(chat, cx)));
        cx.run_until_parked();
        let case = format!("一覧から「{text}」を開く");
        assert_chat_matches_bot(cx, &world, &case);
        if read(cx, |s| s.chat_id().to_owned()) != *chat {
            // ほかの bot の会話は開かない作りなら、今の会話のまま
            continue;
        }
        assert_eq!(current_bot(cx), bot.id, "{case}");
        let n = world.sent_count();
        world.say_back("続きです。");
        say(cx, window, &pane, "続き");
        wait(cx, "憲法を確定", |s| !s.busy && s.items.len() >= 4);
        assert!(
            world
                .system(n)
                .contains(&format!("「{}」という名前", bot.name)),
            "{case}: {}",
            world.system(n)
        );
        assert_chat_matches_bot(cx, &world, &case);
    }
}

/// アプリを閉じて開き直しても、選んでいた bot と、その bot の会話が戻る。
/// ほかの bot の会話は、その bot のものとして一覧に残る。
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
    say(cx, window, &pane, "最初の bot 和を愛");
    wait(cx, "憲法を確定", |s| !s.busy && s.items.len() >= 2);
    let first_chat = read(cx, |s| s.chat_id().to_owned());
    set_bot(cx, &world.a.id);
    world.say_back("とを宣言しこ。");
    say(cx, window, &pane, "て平和を愛");
    wait(cx, "憲法を確定", |s| !s.busy && s.items.len() >= 2);
    let a_chat = read(cx, |s| s.chat_id().to_owned());
    let a_items = read(cx, |s| s.items.clone());
    assert_ne!(first_chat, a_chat);
    cx.update(ai::flush);

    // 同じデータベースから、AI bot を作り直す（アプリの開き直し）
    let config = world.config.clone();
    cx.update(|cx| ai::init(config, cx));
    cx.run_until_parked();
    assert_eq!(current_bot(cx), world.a.id);
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), a_chat);
    assert_eq!(read(cx, |s| s.items.clone()), a_items);
    assert_chat_matches_bot(cx, &world, "れらの子");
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
    // 最初の bot に戻すと、その bot の会話が開く
    set_bot(cx, &world.first.id);
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), first_chat);
    assert_eq!(
        read(cx, |s| s.items.first().cloned()),
        Some(Item::User("最初の bot 和を愛".into()))
    );
    // bot の設定そのものも、開き直したデータベースに同じものがある
    flush(cx);
    let reopened = Store::open(&path).unwrap();
    assert_eq!(
        reopened.ai_bots().unwrap(),
        vec![world.first.clone(), world.a.clone(), world.b.clone()]
    );
}

/// 保存を済ませる（別の接続から読む前に）。
fn flush(cx: &mut TestAppContext) {
    cx.update(ai::flush);
    cx.run_until_parked();
}

/// 入力欄の上に出ている、並列の会話の行の数。
fn parallel_rows(cx: &mut TestAppContext, window: AnyWindowHandle) -> usize {
    let mut rows = 0;
    ui(cx, window, |window, _| {
        rows = (0..8usize)
            .filter(|ix| window.try_find(("ai-parallel", *ix)).is_some())
            .count();
    });
    rows
}

/// ある bot との会話から始めた並列の会話は、その bot の会話にだけ出る。
/// ほかの bot に切り替えると出ず、戻すとまた出る。結果も、頼んだ元の会話にだけ届く。
#[gpui_kit::test]
fn a_parallel_chat_shows_only_with_the_bot_that_started_it(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let bots = three_bots(&mut store);
    let task = |store: &mut Store, title: &str| {
        store
            .create_task(
                None,
                &TaskDraft {
                    title: title.into(),
                    ..Default::default()
                },
            )
            .unwrap()
            .id
    };
    let one = task(&mut store, "正当に");
    let world = start_with(cx, store, bots);
    let (window, view) = open(cx);
    let pane = open_chat_pane(cx, window, &view);

    // 秘書との会話を、確認待ちで止めておく
    set_bot(cx, &world.a.id);
    world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
    say(cx, window, &pane, "正当に選挙され");
    wait(cx, "が国民に存", |s| s.busy && s.pending.is_some());
    let a_chat = read(cx, |s| s.chat_id().to_owned());
    // 別の依頼は並列の会話になり、リンクを読み終わるまで動いたままになる
    *world.gh.lock().unwrap() = if cfg!(windows) {
        "ping -n 120 127.0.0.1"
    } else {
        "sleep 120"
    }
    .to_owned();
    world.routes.lock().unwrap().push_back("NEW".into());
    say(
        cx,
        window,
        &pane,
        "https://github.com/example/repo/issues/1 の厳粛な",
    );
    wait(cx, "定するそもそも国", |s| s.parallel.len() == 1);
    let state = {
        let shared = session(cx);
        cx.update(|cx| {
            let p = &shared.read(cx).parallel[0];
            (p.done, p.error.clone(), p.session.read(cx).items.clone())
        })
    };
    assert!(!state.0, "{state:?}");
    assert_eq!(parallel_rows(cx, window), 1, "とを決 bot 恵沢を確保し政");
    let worker_bot = {
        let shared = session(cx);
        cx.update(|cx| {
            let worker = shared.read(cx).parallel[0].session.clone();
            let bot = worker.read(cx).current_bot(cx).unwrap().id;
            bot
        })
    };
    assert_eq!(worker_bot, world.a.id, "並列の会話も、同じ bot 従圧迫と");

    // 開発に切り替えると、秘書の並列の会話は出ない
    set_bot(cx, &world.b.id);
    assert_eq!(current_bot(cx), world.b.id);
    assert!(read(cx, |s| s.items.is_empty()));
    assert_eq!(parallel_rows(cx, window), 0, "ほかの bot 平和を愛す");
    // 最初の bot でも出ない
    set_bot(cx, &world.first.id);
    assert_eq!(parallel_rows(cx, window), 0, "最初の bot 除する日本");
    assert!(read(cx, |s| s.items.is_empty()));

    // 秘書に戻して止めていた会話を開くと、並列の会話がまた出る
    set_bot(cx, &world.a.id);
    assert_eq!(parallel_rows(cx, window), 1, "この憲 bot 政は国民の厳");
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.open_chat(&a_chat, cx)));
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.chat_id().to_owned()), a_chat);
    assert_eq!(current_bot(cx), world.a.id);
    assert_eq!(parallel_rows(cx, window), 1, "持し専制と");
    // 裏で動いていても、止まってはいない
    assert!(read(cx, |s| s.busy && s.pending.is_some()));
    assert!(read(cx, |s| !s.parallel[0].done));
    // 動かしたままのコマンドを片づける
    cx.update(ai::kill_all);
    cx.run_until_parked();
}

/// 設定に出ている bot のエラーの数。
fn bot_errors(cx: &mut TestAppContext, window: AnyWindowHandle) -> usize {
    let mut errors = 0;
    ui(cx, window, |window, _| {
        errors = window.find_all("ai-bots-error").len();
    });
    errors
}

/// 書きかけの入力欄は、同じ bot がほかの場所で書き換えられても、書いたまま残る。
/// 閉じると、書いた欄だけが保存され、書いていない欄はほかの場所の書き換えのまま。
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
            let typed = format!("によるも {n}");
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

/// 書きかけてから元の中身に打ち直した欄は、書いていない欄と同じに扱う。
/// その間にほかの場所が書き換えた中身を、元の中身で上書きしない。
#[gpui_kit::test]
fn typing_the_old_text_back_does_not_overwrite_a_change_elsewhere(cx: &mut TestAppContext) {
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
            let before = bot(cx, &world.a.id);
            let old = if field == "ai-bot-name" {
                before.name.clone()
            } else {
                before.instructions.clone()
            };
            retype(cx, window, field, "によるも");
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
}

/// 名前を空にして閉じても、今の名前のままで、エラーも出ない。
#[gpui_kit::test]
fn an_emptied_name_keeps_the_name_without_an_error(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    for place in PLACES {
        open_place(cx, window, &view, place);
        close_open_bot(cx, window, &view, place);
        press_row(cx, window, &view, place, 1);
        let before = bot(cx, &world.a.id);
        ui(cx, window, |window, cx| window.click("ai-bot-name", cx));
        ui(cx, window, |window, cx| window.press("secondary-a", cx));
        ui(cx, window, |window, cx| window.press("backspace", cx));
        // ほかの欄を押すと、名前の欄を保存しようとする
        ui(cx, window, |window, cx| window.click("ai-bot-text", cx));
        ui(cx, window, |_, _| {});
        assert_eq!(bot(cx, &world.a.id), before, "{place:?}");
        assert_eq!(bot_errors(cx, window), 0, "{place:?}");
        close_open_bot(cx, window, &view, place);
        close_place(cx, window, &view, place);
        assert_eq!(bot(cx, &world.a.id), before, "{place:?}: は国民の代");
    }
}

/// 削除のボタンは、その bot だけを消す。開いている bot を消すと行が閉じ、
/// ほかの bot を消しても、開いている bot は開いたまま。
#[gpui_kit::test]
fn deleting_a_bot_removes_only_that_bot(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    let place = Place::Customize;
    open_place(cx, window, &view, place);
    // いちばん下の bot を開いて、その上の bot を消す
    press_row(cx, window, &view, place, 2);
    let (first, b) = (bot(cx, &world.first.id), bot(cx, &world.b.id));
    let settings = settings_of(cx, &view, place);
    // 開いた bot の中身で行が画面の外に出るので、削除のボタンを押したときの処理を直接呼ぶ
    ui(cx, window, |_, cx| {
        settings.update(cx, |s, cx| s.delete_bot(&world.a.id, cx))
    });
    ui(cx, window, |_, _| {});
    assert_eq!(bots(cx), vec![first.clone(), b.clone()]);
    assert_eq!(
        open_bot_of(cx, &view, place),
        Some(world.b.id.clone()),
        "を確定する bot のであつてそ"
    );
    // 開いている bot を消すと、行が閉じる
    ui(cx, window, |_, cx| {
        settings.update(cx, |s, cx| s.delete_bot(&world.b.id, cx))
    });
    ui(cx, window, |_, _| {});
    assert_eq!(bots(cx), vec![first]);
    assert_eq!(open_bot_of(cx, &view, place), None);
    assert_eq!(bot_errors(cx, window), 0);
}

/// 覚えたことの × は、その bot のその 1 つだけを消す。
#[gpui_kit::test]
fn forgetting_removes_one_memory_of_that_bot(cx: &mut TestAppContext) {
    let world = start(cx);
    let (window, view) = open(cx);
    for id in [&world.a.id, &world.b.id] {
        for fact in ["これを行", "締め切りは金曜"] {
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
    let kept: Vec<&str> = before.memories().filter(|m| *m != "これを行").collect();
    assert_eq!(kept.len() + 1, before.memories().count());
    let place = Place::Customize;
    open_place(cx, window, &view, place);
    press_row(cx, window, &view, place, 1);
    let settings = settings_of(cx, &view, place);
    // 覚えたことは指示の欄の下にあって画面の外に出るので、× を押したときの処理を直接呼ぶ
    ui(cx, window, |_, cx| {
        settings.update(cx, |s, cx| s.forget(&world.a.id, "これを行", cx))
    });
    ui(cx, window, |_, _| {});
    let a = bot(cx, &world.a.id);
    assert_eq!(a.memories().collect::<Vec<_>>(), kept);
    assert_eq!(bot(cx, &world.b.id), b, "ほかの bot 圧迫と偏狭を地上か");
}

/// bots のウィンドウの中身。ペインを持つ画面も一緒に返す。
fn bots_window_panes(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
) -> (Entity<AiPane>, Option<Entity<MainView>>) {
    ui(cx, window, |_, _| {});
    cx.update_window(window, |_, window, cx| {
        let chat: Entity<AiPane> = window
            .root::<gpui_kit::base::Root>()
            .flatten()
            .and_then(|root| root.read(cx).view().clone().downcast().ok())
            .expect("bots のウィンドウ");
        let panes = chat.read(cx).panes();
        (chat, panes)
    })
    .unwrap()
}

/// ペインの配置と、ペインごとの bot・会話・ターミナルか。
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

/// bots のウィンドウで分けたペインとタブは、bot ごとの会話とターミナルも一緒に保存され、
/// ウィンドウを開き直しても、アプリを開き直しても、同じ配置と中身で戻る。
/// 開いて閉じるだけでは、保存した中身は変わらない。ペインを 1 つに戻すと、保存した配置もなくなる。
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
    // 分けていない間は、配置を保存しない
    assert_eq!(setting(cx)["panes"], Value::Null);
    let (chat, _) = bots_window_panes(cx, window);
    let panes = cx
        .update_window(window, |_, window, cx| {
            chat.update(cx, |c, cx| c.window_panes(window, cx))
        })
        .unwrap();
    // 右に分けて秘書を置き、そこにタブを足してターミナルにする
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
    // 秘書のペインで話す。話した会話は、同じ会話で戻る（まだ話していない会話は、新しい会話で始まる）
    let spoken = cx.update(|cx| panes.read(cx).layout.tabs(1)[0]);
    let secretary = cx
        .update(|cx| panes.read(cx).children[&spoken].read(cx).bot_pane.clone())
        .expect("使しその福利");
    world.say_back("とを宣言しこ。");
    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(spoken, cx)));
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| {
        secretary.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input("て平和を愛", cx);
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
    assert_eq!(world.sent.lock().unwrap().len(), 1, "国民は恒久");
    // 比べるのは、配置と、ペインごとの bot・ターミナルか・話した会話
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

    // ウィンドウを閉じて開き直すと、同じ配置と中身で戻る
    drop((chat, panes));
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(read(cx, |s| s.chat_window), None);
    let window = open_bots(cx);
    let (_, panes) = bots_window_panes(cx, window);
    let panes = panes.expect("ペインが戻る");
    assert_eq!(known(pane_shape(cx, &panes)), before);
    // まだ話していない会話のペインは、エラーを出さずに、その bot との新しい会話で始まる
    assert_eq!(read(cx, |s| s.error.clone()), None);
    // 開いて閉じるだけでは、保存した中身は変わらない
    assert_eq!(setting(cx), saved);
    drop(panes);
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    let closed = setting(cx);
    assert_eq!(closed["panes"], saved["panes"]);

    // 同じデータベースから、AI bot を作り直す（アプリの開き直し）。配置も中身も同じで戻る
    let config = world.config.clone();
    cx.update(|cx| ai::init(config, cx));
    cx.run_until_parked();
    // 最初のウィンドウがするのと同じに、前に開いていたウィンドウの覚えを受け取る
    let fresh = session(cx);
    cx.update(|cx| fresh.update(cx, |s, _| s.restore.take()));
    let window = open_bots(cx);
    let (_, panes) = bots_window_panes(cx, window);
    let panes = panes.expect("ペインが戻る");
    assert_eq!(known(pane_shape(cx, &panes)), before);
    // まだ話していない会話のペインは、エラーを出さずに、その bot との新しい会話で始まる
    assert_eq!(read(cx, |s| s.error.clone()), None);
    assert_eq!(setting(cx)["panes"], closed["panes"]);

    // ペインを 1 つに戻すと、保存した配置もなくなる。次に開いたときは分かれていない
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

/// bots のウィンドウで bot を並べると、どのペインの会話もカードの枠の内側に同じ並びで収まる。
/// 最初のペイン（ウィンドウのチャット）だけが枠の外にはみ出して、入力欄が下や右にずれていた。
#[gpui_kit::test]
fn bots_side_by_side_line_up_in_their_cards(cx: &mut TestAppContext) {
    use gpui_kit::test::TestQueryExt;
    use malakt_core::panes::Dir;
    use malakt_mahoz::PaneMode;
    let mut store = Store::open_in_memory().unwrap();
    let bots = three_bots(&mut store);
    // パネルを浮かせる（カードの間にすき間を空ける）配色
    store.set_setting("panels.float", Some("1")).unwrap();
    let world = start_with(cx, store, bots);
    let window = cx.update(|cx| malakt_mahoz::open_ai_window(PaneMode::ChatWindow, cx).unwrap());
    let session = session(cx);
    // シェルは閉じておく（開いていると、ウィンドウのチャットの下に並ぶ）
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
        // 同じ幅に分ける（境界の線の 1px は右のペインに入る）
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
        // 入力欄の送信ボタンは、同じ高さで、カードの右の縁から同じだけ内側にある。
        // カードは、ペインとペインの間ではすき間の半分、ウィンドウの縁ではすき間の分だけ内側
        assert_eq!(a.origin.y, b.origin.y);
        let gap = 8.;
        let ia = f32::from(left.right() - a.right()) - gap / 2.;
        let ib = f32::from(right.right() - b.right()) - gap;
        assert!((ia - ib).abs() <= 1., "{ia} {ib}");
        // はみ出していたときは、カードの外へすき間の分だけ出ていた
        assert!(ia > gap, "{ia}");
    });
}

/// bots のウィンドウの、ペインごとの bot（左から）。1 つ目はウィンドウのチャットの bot。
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

/// 描き直して、左のメニューの選択中の bot を読む。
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

/// 左のメニューの bot の選択中の印は、フォーカスのあるペインの bot に付き、ほかのウィンドウで
/// ペインを替えてもすぐ追う。押した bot がもうどこかのペインに出ていれば（隠れたタブでも）、
/// そのペインとウィンドウを手前に出すだけで、ほかのペインの中身は替えない。どこにも出ていない
/// bot は、選択中の印のペインで替える。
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

    // bots のウィンドウを 2 つのペインに分け、左に秘書、右に開発を出す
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

    // 選択中の印は、フォーカスのあるペインの bot。ペインを替えると、すぐ追う
    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(left, cx)));
    ui(cx, bots, |window, _| window.activate_window());
    assert_eq!(selected_bot(cx, &windows, &view), Some(a.clone()));
    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(right, cx)));
    assert_eq!(selected_bot(cx, &windows, &view), Some(b.clone()));
    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(left, cx)));
    assert_eq!(selected_bot(cx, &windows, &view), Some(a.clone()));
    // タスクの画面のウィンドウを手前に出しても、bot を出していないので、印は bots のウィンドウのまま
    ui(cx, main, |window, _| window.activate_window());
    assert_eq!(selected_bot(cx, &windows, &view), Some(a.clone()));

    // 右に出ている開発を押すと、右のペインと bots のウィンドウが手前に出る。左は秘書のまま
    ui(cx, main, |window, cx| window.click(("bot", row(&b)), cx));
    assert_eq!(window_bots(cx, &panes), [a.clone(), b.clone()]);
    assert_eq!(cx.update(|cx| panes.read(cx).layout.focus()), right);
    assert_eq!(cx.update(|cx| cx.active_window()), Some(bots));
    assert_eq!(selected_bot(cx, &windows, &view), Some(b.clone()));
    // 左に出ている秘書を押すと、左へ戻る
    ui(cx, main, |window, _| window.activate_window());
    ui(cx, main, |window, cx| window.click(("bot", row(&a)), cx));
    assert_eq!(window_bots(cx, &panes), [a.clone(), b.clone()]);
    assert_eq!(cx.update(|cx| panes.read(cx).layout.focus()), left);
    assert_eq!(cx.update(|cx| cx.active_window()), Some(bots));
    assert_eq!(selected_bot(cx, &windows, &view), Some(a.clone()));

    // どこにも出ていない bot は、選択中の印のペイン（右）で替える
    cx.update(|cx| panes.update(cx, |p, cx| p.focus_pane(right, cx)));
    assert_eq!(selected_bot(cx, &windows, &view), Some(b.clone()));
    ui(cx, main, |window, _| window.activate_window());
    ui(cx, main, |window, cx| {
        window.click(("bot", row(&first)), cx)
    });
    assert_eq!(window_bots(cx, &panes), [a.clone(), first.clone()]);
    assert_eq!(cx.update(|cx| panes.read(cx).layout.focus()), right);
    assert_eq!(selected_bot(cx, &windows, &view), Some(first.clone()));

    // 隠れたタブに出ている bot を押すと、そのタブが出る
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
    ui(cx, main, |window, cx| window.click(("bot", row(&b)), cx));
    assert_eq!(cx.update(|cx| panes.read(cx).layout.focus()), tab);
    assert!(shown(cx).contains(&tab));
    assert_eq!(selected_bot(cx, &windows, &view), Some(b.clone()));
    assert_eq!(
        window_bots(cx, &panes),
        [a.clone(), first.clone(), b.clone()]
    );
    assert_eq!(read(cx, |s| s.error.clone()), None);
}

/// 入力欄の上に出ている、動いている自動の実行の行と、並列の会話の行の数。`pane` を渡すと、
/// そのペインの中だけを数える。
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

/// アプリが始めた実行（タスクの整理）はメインの bot がするので、メインの bot の会話にだけ出る。
/// 並列の会話も、頼んだ bot の会話にだけ出る。チャットでほかの bot と話していても、bots のウィンドウで
/// ほかの bot を出したペインにも出ず、その bot を出したペインに出る。
#[gpui_kit::test]
fn the_work_of_a_bot_shows_only_in_its_own_panes(cx: &mut TestAppContext) {
    use malakt_core::panes::Dir;
    use malakt_mahoz::PaneMode;
    let mut store = Store::open_in_memory().unwrap();
    let bots = three_bots(&mut store);
    let one = store
        .create_task(
            None,
            &TaskDraft {
                title: "正当に".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
    let world = start_with(cx, store, bots);
    // メインの bot は、はじめからある bot
    let (main_bot, other) = (world.first.id.clone(), world.b.id.clone());
    assert_eq!(
        cx.update(|cx| db::shared(cx).read(cx).store.main_ai_bot().unwrap().id),
        main_bot
    );
    let (main, view) = open(cx);
    let pane = open_chat_pane(cx, main, &view);

    // メインの bot との会話を確認待ちで止め、別の依頼を並列の会話にする。リンクを読み終わるまで動いたまま
    set_bot(cx, &main_bot);
    world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
    say(cx, main, &pane, "正当に選挙され");
    wait(cx, "が国民に存", |s| s.busy && s.pending.is_some());
    *world.gh.lock().unwrap() = if cfg!(windows) {
        "ping -n 120 127.0.0.1"
    } else {
        "sleep 120"
    }
    .to_owned();
    world.routes.lock().unwrap().push_back("NEW".into());
    say(
        cx,
        main,
        &pane,
        "https://github.com/example/repo/issues/1 の厳粛な",
    );
    wait(cx, "定するそもそも国", |s| s.parallel.len() == 1);
    // リンクのあるタスクを作ると、メインの bot が裏で整え始める
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let draft = TaskDraft {
                title: "https://github.com/example/repo/issues/2".into(),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap();
            cx.notify();
        })
    });
    wait(cx, "民の公正と信義に信", |s| {
        s.autos_running().len() == 1
    });
    assert_eq!(
        tray_rows(cx, main, None),
        (1, 1),
        "メインの bot 恵沢を確保し政"
    );

    // チャットでほかの bot と話すと、どちらも出ない
    set_bot(cx, &other);
    assert_eq!(tray_rows(cx, main, None), (0, 0), "ほかの bot 平和を愛す");

    // bots のウィンドウの左（ウィンドウのチャット）はほかの bot、右のペインにメインの bot を出す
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
        "ほかの bot であつて平和を愛す"
    );
    assert_eq!(
        tray_rows(cx, bots, Some(right)),
        (1, 1),
        "メインの bot 国民の厳粛な信"
    );
    assert_eq!(tray_rows(cx, main, None), (0, 0));

    // 入れ替えると、出る場所も入れ替わる
    cx.update_window(bots, |_, window, cx| {
        panes.update(cx, |p, cx| p.put_bot_in_pane(right, &other, window, cx))
    })
    .unwrap();
    set_bot(cx, &main_bot);
    assert_eq!(window_bots(cx, &panes), [main_bot.clone(), other.clone()]);
    assert_eq!(
        tray_rows(cx, bots, Some(left)),
        (1, 1),
        "メインの bot 国民の厳粛な信"
    );
    assert_eq!(
        tray_rows(cx, bots, Some(right)),
        (0, 0),
        "ほかの bot であつて平和を愛す"
    );

    // 裏で動いていても、止まってはいない
    assert!(read(cx, |s| !s.parallel[0].done && s.autos_running().len() == 1));
    // 動かしたままのコマンドを片づける
    cx.update(ai::kill_all);
    cx.run_until_parked();
}

/// 共有の会話に送る。
fn send(cx: &mut TestAppContext, text: &str) {
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| assert!(s.send(text, String::new(), cx))));
    cx.run_until_parked();
}

/// ペインの bot の並列の会話の行には「続きにする」を出さない。続きは頼んだ共有の会話に入り、
/// ペインの会話には入らないため。ウィンドウのチャットで同じ bot と話していれば出る。
#[gpui_kit::test]
fn a_pane_offers_no_continue_for_a_parallel_chat(cx: &mut TestAppContext) {
    use malakt_core::panes::Dir;
    use malakt_mahoz::PaneMode;
    let mut store = Store::open_in_memory().unwrap();
    let bots = three_bots(&mut store);
    let one = store
        .create_task(
            None,
            &TaskDraft {
                title: "正当に".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
    let world = start_with(cx, store, bots);
    let (a, other) = (world.a.id.clone(), world.b.id.clone());
    let (main, view) = open(cx);
    let pane = open_chat_pane(cx, main, &view);

    // 秘書との会話を確認待ちで止める
    set_bot(cx, &a);
    world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
    say(cx, main, &pane, "正当に選挙され");
    wait(cx, "が国民に存", |s| s.busy && s.pending.is_some());
    // bots のウィンドウの右のペインに、秘書の新しい会話を出しておく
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
    // 別の依頼は並列の会話になり、リンクを読み終わるまで動いたまま
    *world.gh.lock().unwrap() = if cfg!(windows) {
        "ping -n 120 127.0.0.1"
    } else {
        "sleep 120"
    }
    .to_owned();
    world.routes.lock().unwrap().push_back("NEW".into());
    send(cx, "https://github.com/example/repo/issues/1 の厳粛な");
    wait(cx, "定するそもそも国", |s| s.parallel.len() == 1);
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
    assert!(continues(cx, left), "もたらす恵沢を確保し政府の行");
    assert_eq!(tray_rows(cx, bots, Some(right)), (0, 1));
    assert!(!continues(cx, right), "し人間相互の関係を");

    // チャットはほかの bot にする
    set_bot(cx, &other);
    assert_eq!(tray_rows(cx, bots, Some(left)), (0, 0));
    assert_eq!(tray_rows(cx, bots, Some(right)), (0, 1));
    assert!(!continues(cx, right), "し人間相互の関係を");
    assert!(cx.update(|cx| running.read(cx).busy));
    cx.update(ai::kill_all);
    cx.run_until_parked();
}

// ---- どこに置いた bot でも同じ操作ができる（docs/subjects.md） ----

/// bot の画面を置ける場所。どこに置いても、同じ操作で同じことができる。
#[derive(Debug, Clone, Copy, PartialEq)]
enum Spot {
    /// タスクの画面の右
    Right,
    /// bots のウィンドウ
    Window,
    /// bots のウィンドウを分けたペイン
    WindowPane,
    /// タスクの画面を分けたペイン
    MainPane,
    /// 別のプロセスの bots のウィンドウ（会話は親の写し）
    Child,
}

/// 置いた bot の画面。`pane` は、分けたペインに置いたときのペインの番号。`app` は、別のプロセスに
/// 置いたときの、そのプロセスの代わりのアプリ。
struct Here {
    window: AnyWindowHandle,
    pane: Option<u32>,
    chat: Entity<AiPane>,
    app: Option<TestAppContext>,
}

impl Here {
    /// 置いた画面があるアプリ。画面（`window`・`chat`）は、これで触る。
    fn cx(&self, cx: &TestAppContext) -> TestAppContext {
        self.app.clone().unwrap_or_else(|| cx.clone())
    }
}

/// テストを置き場所ごとに作る。どの置き場所も、新しいアプリから始める。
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

/// bots のウィンドウを開く。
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

/// `panes` を右に分け、そのペインに bot `bot` を置く。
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

/// `spot` に bot `bot` の画面を置く。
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

/// 別のプロセスの代わりのアプリを作り、親（`cx`）の子としてつなぐ。データベースは同じファイルを開く。
fn start_child(cx: &mut TestAppContext, world: &World) -> TestAppContext {
    let (_, path) = world.db.as_ref().expect("ファイルのデータベースで始める");
    let child = cx.new_app();
    // 本物の子のプロセスは親より先に終わらない。テストが終わるまで、この代わりのアプリも残す
    std::mem::forget(child.clone());
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    let me = cx.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    child.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    child
        .update(|cx| malakt_mahoz::init_with(Store::open(path).unwrap(), world.config.clone(), cx));
    cx.run_until_parked();
    child
}

/// 置いた画面の中に `id` の部品があるか。
fn found_here(cx: &mut TestAppContext, here: &Here, id: impl Into<gpui_kit::ElementId>) -> bool {
    let mut on = here.cx(cx);
    let cx = &mut on;
    let id = id.into();
    let mut found = false;
    ui(cx, here.window, |window, _| {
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

/// 置いた画面の中の `id` の部品を押す。
fn click_here(cx: &mut TestAppContext, here: &Here, id: impl Into<gpui_kit::ElementId>) {
    let mut on = here.cx(cx);
    let cx = &mut on;
    let id = id.into();
    ui(cx, here.window, |window, cx| match here.pane {
        Some(pane) => window.within(("pane", pane as usize)).click(id.clone(), cx),
        None => window.click(id.clone(), cx),
    });
}

/// 置いた画面の会話の一覧を出す（広い画面では、はじめから左に並んでいる）。
fn show_chats_here(cx: &mut TestAppContext, here: &Here) {
    let mut on = here.cx(cx);
    let cx = &mut on;
    if !found_here(cx, here, "ai-chats-search") {
        click_here(cx, here, "ai-chats");
        // 狭い画面では、一覧は横から出てくる。出きってから押す
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    assert!(found_here(cx, here, "ai-chats-search"), "言しこの憲法を確");
}

/// 置いた画面の入力欄に書いて送る。
fn say_here(cx: &mut TestAppContext, here: &Here, text: &str) {
    let mut on = here.cx(cx);
    let cx = &mut on;
    let chat = here.chat.clone();
    ui(cx, here.window, |window, cx| {
        chat.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input(text, cx);
        chat.update(cx, |pane, cx| pane.submit(window, cx));
    });
}

/// 置いた画面が出している会話と bot。
fn shown_here(cx: &mut TestAppContext, here: &Here) -> (String, Option<String>) {
    let mut on = here.cx(cx);
    let cx = &mut on;
    cx.update(|cx| {
        let chat = here.chat.read(cx);
        (chat.pane_chat(cx), chat.pane_bot(cx))
    })
}

/// 置いた画面の会話が答え終わるまで待つ。
fn wait_here(cx: &mut TestAppContext, here: &Here, what: &str) {
    let mut on = here.cx(cx);
    let cx = &mut on;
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
    panic!("の代表者がこれを行使しそ: {what}");
}

/// 秘書と開発に 1 つずつ会話を残し、はじめからある bot の空の会話にしておく。
/// 返すのは、秘書の会話と開発の会話の ID。
fn two_saved_chats(cx: &mut TestAppContext, world: &World) -> (String, String) {
    let shared = session(cx);
    let mut ids = Vec::new();
    for (bot, text) in [(&world.a.id, "その権威は"), (&world.b.id, "開発と話す")] {
        set_bot(cx, bot);
        world.say_back("はい");
        send(cx, text);
        wait(cx, "憲法を確定", |s| !s.busy);
        ids.push(read(cx, |s| s.chat_id().to_owned()));
        cx.update(|cx| shared.update(cx, |s, cx| s.clear(cx)));
        cx.run_until_parked();
    }
    set_bot(cx, &world.first.id);
    (ids[0].clone(), ids[1].clone())
}

/// どこに置いた bot の会話の一覧にも全 bot の会話が出て、押すとその会話がその場所に出る。
/// 会話は、その会話の bot が続ける。
fn lists_every_chat_and_opens_it_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let (a_chat, b_chat) = two_saved_chats(cx, &world);
    let here = place(cx, &world, spot, &world.first.id.clone());
    show_chats_here(cx, &here);
    assert!(found_here(cx, &here, ("ai-chat-row", 0usize)), "{spot:?}");
    assert!(found_here(cx, &here, ("ai-chat-row", 1usize)), "{spot:?}");
    assert!(!found_here(cx, &here, ("ai-chat-row", 2usize)), "{spot:?}");
    // 新しい順なので、開発の会話が上
    click_here(cx, &here, ("ai-chat-row", 1usize));
    assert_eq!(
        shown_here(cx, &here),
        (a_chat.clone(), Some(world.a.id.clone())),
        "{spot:?}: 由来しその権、力は国民の bot われらの安全"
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

/// どこに置いた bot の画面でも、会話の一覧の上の bot を押すと、その場所の bot が替わる。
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

/// どこに置いた bot の画面でも、「新しいチャット」でその bot の空の会話になり、前の会話は一覧に残る。
fn starts_a_new_chat_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.say_back("はい");
    say_here(cx, &here, "その権威は");
    wait_here(cx, &here, "憲法を確定");
    let (old, bot) = shown_here(cx, &here);
    assert_eq!(bot.as_ref(), Some(&world.a.id), "{spot:?}");
    click_here(cx, &here, "ai-new-chat");
    let (now, bot) = shown_here(cx, &here);
    assert_ne!(now, old, "{spot:?}: らす恵沢を確保し");
    assert_eq!(bot.as_ref(), Some(&world.a.id), "{spot:?}: 同じ bot 愛する");
    assert!(
        here.cx(cx)
            .update(|cx| here.chat.read(cx).session().read(cx).items.is_empty()),
        "{spot:?}: する諸国"
    );
    assert!(
        read(cx, |s| s.chats.iter().any(|c| c.id == old)),
        "{spot:?}: くものであるわれらは"
    );
}
every_place!(every_place_starts_a_new_chat_here, starts_a_new_chat_here);

/// どこに置いた bot の画面でも、会話の一覧のごみ箱でその会話だけが消える。
fn deletes_a_chat_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let (a_chat, b_chat) = two_saved_chats(cx, &world);
    let here = place(cx, &world, spot, &world.first.id.clone());
    show_chats_here(cx, &here);
    // 新しい順なので、秘書の会話は 2 つ目
    click_here(cx, &here, ("ai-chat-delete", 1usize));
    let left: Vec<String> = read(cx, |s| s.chats.iter().map(|c| c.id.clone()).collect());
    assert!(!left.contains(&a_chat), "{spot:?}: 由来しその権力は国");
    assert!(left.contains(&b_chat), "{spot:?}: 福利は国民がこれ");
}
every_place!(every_place_deletes_a_chat_here, deletes_a_chat_here);

/// 前のコマに描いた面のうち、今のコマで同じ場所・同じ色のまま残っていないもの。
/// `skip` に重なる面（ポインターを載せた所の色が変わる部品）は数えない。
type Painted = (
    Bounds<gpui_kit::Pixels>,
    gpui_kit::Background,
    gpui_kit::Hsla,
);

/// 同じ見た目の面か。濃さは 1/50 まで違ってよい（全部を描き直す回に、部分の入れ物の濃さを
/// 1/4096 だけ変えている。malakt_mahoz::part）。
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
        // 入力欄のカーソル（細い縦線）は点滅するので比べない
        .filter(|quad| quad.0.size.width > px(2.))
        .filter(|quad| !quad.0.intersects(&skip) && !now.iter().any(|n| same_look(quad, n)))
        .copied()
        .collect()
}

/// どこに置いた bot の画面でも、ポインターを載せて動かしただけで、会話の発言がちらつかない
/// （一度消えて、ふわっと出直さない）。
///
/// 前は、ホバーで描き直した部分のあとで全部を作り直すたびに、発言の「現れる動き」が最初から
/// 流れ、bot の画面全体がちらついていた（#396 の行ごとの描き直しで、動きの状態を捨てていた）。
/// 毎コマの絵（面の場所と色）を比べ、ポインターの近く以外の面が変わらないことを確かめる。
fn keeps_still_under_the_pointer(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    // ここからは、置いた画面があるアプリで操作する
    let mut on = here.cx(cx);
    let cx = &mut on;
    for text in ["はい", "を保持しよう", "と偏狭を地"] {
        world.say_back(text);
        say_here(cx, &here, text);
        wait_here(cx, &here, "憲法を確定");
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
    // 頼まれた描き直しだけをするコマを、時計を進めながら描く
    let frame = |cx: &mut TestAppContext, wait: Duration| {
        cx.executor().advance_clock(wait);
        cx.run_until_parked();
        cx.simulate_window_frame(window);
    };
    // 出てくる動きを終わらせる。全部を描き直したあとも、動きが流れ終わるまで待つ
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
        "{spot:?}: が国民に存することを宣言 ({})",
        still.len()
    );
    // ポインターの近く（載せた部品の色、出てくるボタン）は変わってよい
    let near = |at: gpui_kit::Point<gpui_kit::Pixels>| {
        Bounds::new(
            gpui_kit::point(at.x - px(160.), at.y - px(48.)),
            gpui_kit::size(px(320.), px(96.)),
        )
    };
    // 画面を端から端までなぞる。前に載せていた所の色は、離したあとも少しの間変わってよい
    let mut points = Vec::new();
    for row in 1..12 {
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
            // 載せたあとのコマと、少し待って全部を作り直すコマ（malakt_mahoz::part::OWED）を全部見る
            for step in 0..14 {
                frame(cx, Duration::from_millis(if step == 0 { 0 } else { 50 }));
                let now = quads(cx);
                let gone: Vec<Painted> = faded(still, &now, near(at))
                    .into_iter()
                    .filter(|quad| !quad.0.intersects(&near(last)))
                    .collect();
                assert!(
                    gone.is_empty(),
                    "{spot:?}（{when}）: ({:?}, {:?}) を排除す {} ms 禍が起る、民がこれを享受 {} 理想を深く（これに反）: {:?}",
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
    sweep(cx, &still, "相互の関係を");

    // bot が動いている間（経過時間の時計が進み、時計の行だけを描き直す）も同じ
    *world.gh.lock().unwrap() = if cfg!(windows) {
        "ping -n 120 127.0.0.1"
    } else {
        "sleep 120"
    }
    .to_owned();
    say_here(
        cx,
        &here,
        "https://github.com/example/repo/issues/1 の厳粛な",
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
        "{spot:?}: bot 諸国民の公正"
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
    // 時計の数字の面は進むたびに変わるので、時計の行は比べない（行の中の文字は面ではない）
    let busy = quads(cx);
    sweep(cx, &busy, "bot 諸国民の公正と");
    assert!(checked > 0);
}
every_place!(
    every_place_keeps_still_under_the_pointer,
    keeps_still_under_the_pointer
);

/// どこに置いた bot の画面でも、書きかけの返事が伸びる間は、前の発言の行と、ほかの画面
/// （タスクの一覧、左のメニュー）を作り直さない。返事が終わったら、増えた行だけを描く。
///
/// 前は、届いた文字の Markdown を読み終えるたびに（1 秒に 30 回ほど）、チャットの全部の行と、
/// 置いた場所の画面全体を作り直していて、bot が動く間、どのウィンドウもかくかくした。
fn streams_without_redrawing_the_rest_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    // ここからは、置いた画面があるアプリで操作する
    let mut on = here.cx(cx);
    let cx = &mut on;
    for text in ["はい", "を保持しよう", "と偏狭を地"] {
        world.say_back(text);
        say_here(cx, &here, text);
        wait_here(cx, &here, "憲法を確定");
    }
    let window = here.window;
    // 操作しているウィンドウにする。前に出ていないウィンドウは、本当の時計で間を空けてしか
    // 次のコマを描かない（gpui の inactive_frame_interval）ので、テストの時計では数が揃わない
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    // 1 コマ。届く文字（1 秒に 30 回ほど）に合わせて時計を進める。出てくるときの動きも終わる
    let frame = |cx: &mut TestAppContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(33));
        cx.run_until_parked();
        cx.simulate_window_frame(window);
    };
    for _ in 0..30 {
        frame(cx);
    }
    let talk = cx.update(|cx| here.chat.read(cx).session().clone());
    // 書きかけの返事のカードの高さ。出ていなければ `None`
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
    // 数える前に、一度だけ起きる描き直しを済ませておく。書きかけのカードが出た回は、選べる
    // 文字が増えるので gpui-base の文字選びがウィンドウを 1 回描き直す（返事 1 つに 1 回）。
    // 返事がチャットからはみ出した回は、行の切り抜きが変わるので行を 1 回描き直す
    for i in 0..6 {
        stream(
            cx,
            &format!("しその{i}は国民。\n\n行\n\n行\n\n行\n\n行\n\n"),
        );
    }
    frame(cx);
    // 下を追っている間: 画面全体は作り直さない（追って動いた行は、gpui が位置ごとに描き直す）
    let (_, full) = malakt_mahoz::part::redraw_counts();
    for i in 0..30 {
        stream(cx, &format!("しその{i}わた。"));
    }
    assert_eq!(
        malakt_mahoz::part::redraw_counts().1,
        full,
        "{spot:?}: の福利は国民がこれを享受するこれは"
    );
    // 上へスクロールして前の発言を読んでいる間: 前の発言の行も描き直さない
    let at = cx
        .update_window(window, |_, window, _| {
            window
                .try_find("ai-streaming")
                .map(|card| card.bounds().center())
        })
        .unwrap()
        .expect("することを決意しここ");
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
    let first = card(cx).expect("することを決意しここ");
    let (rows, full) = malakt_mahoz::part::redraw_counts();
    for i in 0..30 {
        stream(cx, &format!("続きの{i}わた。"));
    }
    let text = text;
    let last = card(cx).expect("することを決意しここ");
    assert!(
        last > first,
        "{spot:?}: つて自由のもたらす恵 ({first:?} → {last:?})"
    );
    let (rows_now, full_now) = malakt_mahoz::part::redraw_counts();
    assert_eq!(full_now, full, "{spot:?}: がこれを享受するこれは");
    assert_eq!(rows_now, rows, "{spot:?}: 再び戦争の惨禍が起ることの");

    // 返事が終わって発言が 1 つ増えたら、増えた行だけを描く
    cx.update(|cx| {
        talk.update(cx, |s, cx| {
            s.streaming = None;
            s.items.push(Item::Assistant(text.clone().into()));
            cx.notify();
        })
    });
    frame(cx);
    frame(cx);
    assert_eq!(card(cx), None, "{spot:?}: 人類普遍の原理でありこの");
    // 返事が終わったあと、増えた行が出てくる動きを終えて選べる文字の並びが変わると、gpui-base の
    // 文字選びがウィンドウを 1 回描き直す（返事 1 つに 1 回）。そのあとは、何も変わらなければ
    // 何も描き直さない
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
        "{spot:?}: らの子孫のために諸国民との協和に"
    );
}
every_place!(
    every_place_streams_without_redrawing_the_rest,
    streams_without_redrawing_the_rest_here
);

/// bots のウィンドウの右のペインに `bot` を出して、そのペインの画面と会話を返す。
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
    panic!("の代表者がこれを行使しそ: {what}");
}

/// ペイン `id` の入力欄に書いて送る。
fn say_in(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: u32,
    pane: &Entity<AiPane>,
    text: &str,
) {
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input(text, cx);
        window.within(("pane", id as usize)).click("ai-send", cx);
    });
}

/// ペインに置いた bot の会話でも、考え中に送った発言は振り分け、「続き」の行の「並列にする」で
/// 並列の会話として今の実行を止めずに始められる。結果はそのペインの会話に届く。
/// 「↑別スレッドで」も、そのペインの続きを並列に移す。
#[gpui_kit::test]
fn a_pane_bot_sends_a_waiting_follow_up_to_parallel(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let bots = three_bots(&mut store);
    let one = store
        .create_task(
            None,
            &TaskDraft {
                title: "正当に".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
    let world = start_with(cx, store, bots);
    let a = world.a.id.clone();
    let _main = open(cx);
    let (window, right, pane, guest) = bot_in_right_pane(cx, &a);

    // ペインの会話を確認待ちで止める
    world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
    say_in(cx, window, right, &pane, "正当に選挙され");
    wait_guest(cx, &guest, "が国民に存", |s| {
        s.busy && s.pending.is_some()
    });

    // 考え中に送った発言は、振り分け役に聞いて続きにする
    world.routes.lock().unwrap().push_back("CONTINUE".into());
    say_in(cx, window, right, &pane, "て平和を愛す？");
    wait_guest(cx, &guest, "圧迫と偏狭を地", |s| s.queued.len() == 1);
    assert!(world.routes.lock().unwrap().is_empty(), "義に信頼してわれ");

    // 「並列にする」は、ペインの行に出て、押すと並列の会話がすぐ始まる。今の実行は止めない
    world.say_back("法はか 200 深く自。");
    let ix = cx.update(|cx| {
        guest
            .read(cx)
            .items
            .iter()
            .position(|i| matches!(i, Item::User(t) if t.as_ref() == "て平和を愛す？"))
            .expect("憲法はかかる原理に基く")
    });
    ui(cx, window, |window, cx| {
        window
            .within(("pane", right as usize))
            .click(("ai-waiting-parallel", ix), cx)
    });
    wait(cx, "行動しわれらとわれ", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    let conv = cx.update(|cx| guest.read(cx).chat_id().to_owned());
    assert_eq!(read(cx, |s| s.parallel[0].origin().to_owned()), conv);
    assert!(cx.update(|cx| {
        let g = guest.read(cx);
        g.queued.is_empty() && g.busy && g.pending.is_some()
    }));
    // 結果はペインの会話に届く
    wait_guest(cx, &guest, "こに主権が", |s| {
        s.items
            .iter()
            .any(|i| matches!(i, Item::Thread(r) if r.reply.as_ref() == "法はか 200 深く自。"))
    });

    // 「↑別スレッドで」は、ペインの続きを並列に移す
    world.routes.lock().unwrap().push_back("CONTINUE".into());
    say_in(cx, window, right, &pane, "期限は明日にして");
    wait_guest(cx, &guest, "圧迫と偏狭を地", |s| s.queued.len() == 1);
    world.say_back("明日にしました。");
    say_in(cx, window, right, &pane, "↑別スレッドで");
    wait(cx, "行動しわれらとわれ", |s| {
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

    // 並列の会話の結果は、ペインの bot にも次の発言で 1 度だけ伝わる
    world.say_back("る諸国民の公正と信。");
    ui(cx, window, |window, cx| {
        window.within(("pane", right as usize)).click("ai-deny", cx)
    });
    wait_guest(cx, &guest, "憲法を確定", |s| !s.busy);
    world.say_back("の関係を支。");
    say_in(cx, window, right, &pane, "2 する一切の");
    wait_guest(cx, &guest, "憲法を確定", |s| {
        !s.busy
            && matches!(s.items.last(), Some(Item::Assistant(t)) if t.as_ref() == "の関係を支。")
    });
    let last = world.sent.lock().unwrap().last().unwrap().to_string();
    assert!(
        last.contains("並列の別の会話「て平和を愛す？」が終わりました")
            && last.contains("法はか 200 深く自。")
            && last.contains("明日にしました。"),
        "{last}"
    );
    cx.update(ai::kill_all);
    cx.run_until_parked();
}

/// ペインの bot が並列にした会話は、そのペインの「続きにする」で止めて、そのペインの会話の続きに戻せる。
#[gpui_kit::test]
fn a_pane_bot_takes_its_parallel_chat_back_as_a_follow_up(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let bots = three_bots(&mut store);
    let one = store
        .create_task(
            None,
            &TaskDraft {
                title: "正当に".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
    let world = start_with(cx, store, bots);
    let a = world.a.id.clone();
    let _main = open(cx);
    let (window, right, pane, guest) = bot_in_right_pane(cx, &a);
    world.reply(tool_reply("t1", "delete_task", json!({"id": one})));
    say_in(cx, window, right, &pane, "正当に選挙され");
    wait_guest(cx, &guest, "が国民に存", |s| {
        s.busy && s.pending.is_some()
    });

    // 別の依頼は並列の会話になり、リンクを読み終わるまで動いたまま
    *world.gh.lock().unwrap() = if cfg!(windows) {
        "ping -n 120 127.0.0.1"
    } else {
        "sleep 120"
    }
    .to_owned();
    world.routes.lock().unwrap().push_back("NEW".into());
    say_in(
        cx,
        window,
        right,
        &pane,
        "https://github.com/example/repo/issues/1 の厳粛な",
    );
    wait(cx, "定するそもそも国", |s| s.parallel.len() == 1);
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
        "かかる原理に基くもので"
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
        ["https://github.com/example/repo/issues/1 の厳粛な"]
    );
    assert!(cx.update(|cx| !running.read(cx).busy), "て再び戦争の惨禍が");
    cx.update(ai::kill_all);
    cx.run_until_parked();
}

/// どこに置いた bot でも、考え中に送った発言は送った瞬間に会話へ出て、その下の「並列にする」で今の実行を
/// 止めずに並列の会話として始まる。発言には並列の会話へのリンクが付き、結果はその場所の会話に届く。
/// 動いている並列の会話は、発言の「続きにする」でその場所の会話の続きに戻せる。
fn sends_a_waiting_follow_up_to_parallel_here(cx: &mut TestAppContext, spot: Spot) {
    let (dir, path, mut store) = file_store();
    let bots = three_bots(&mut store);
    let one = store
        .create_task(
            None,
            &TaskDraft {
                title: "正当に".into(),
                ..Default::default()
            },
        )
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
    say_here(cx, &here, "正当に選挙され");
    assert!(
        talking(cx, &|s| s.busy && s.pending.is_some()),
        "{spot:?}: が国民に存"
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
    say_here(cx, &here, "て平和を愛す？");
    let ix = shown(cx, "て平和を愛す？").expect("憲法はかかる原理に基く");
    assert!(
        talking(cx, &|s| s.queued.len() == 1),
        "{spot:?}: 圧迫と偏狭を地"
    );
    assert!(
        found_here(cx, &here, ("ai-waiting-parallel", ix)),
        "{spot:?}: 詔勅を排除する日本国民は恒久の平"
    );
    assert!(
        !found_here(cx, &here, ("ai-queued", 0usize)),
        "{spot:?}: な理想を深く自覚するのであつて平"
    );
    world.say_back("法はか 200 深く自。");
    click_here(cx, &here, ("ai-waiting-parallel", ix));
    wait(cx, "行動しわれらとわれ", |s| {
        s.parallel.len() == 1 && s.parallel[0].done
    });
    assert!(
        found_here(cx, &here, ("ai-sent-parallel", ix)),
        "{spot:?}: の安全と生存を保持しようと決意し"
    );
    assert!(
        talking(cx, &|s| s.busy
            && s.pending.is_some()
            && s.queued.is_empty()
            && s.items.iter().any(
                |i| matches!(i, Item::Thread(r) if r.reply.as_ref() == "法はか 200 深く自。")
            )),
        "{spot:?}: 由のもたらす恵沢を、は恒久の平和を念願し人間相"
    );

    // 動いている並列の会話は、「続きにする」でこの会話の続きに戻す
    *world.gh.lock().unwrap() = if cfg!(windows) {
        "ping -n 120 127.0.0.1"
    } else {
        "sleep 120"
    }
    .to_owned();
    world.routes.lock().unwrap().push_back("NEW".into());
    let link = "https://github.com/example/repo/issues/1 の厳粛な";
    say_here(cx, &here, link);
    wait(cx, "定するそもそも国", |s| s.parallel.len() == 2);
    let ix = shown(cx, link).expect("憲法はかかる原理に基く");
    assert!(
        found_here(cx, &here, ("ai-sent-continue", ix)),
        "{spot:?}: りこの憲法はかかる原理"
    );
    click_here(cx, &here, ("ai-sent-continue", ix));
    assert!(
        talking(cx, &|s| s.queued.iter().map(|q| q.text.as_str()).eq([link])),
        "{spot:?}: この会話の続きに戻る"
    );
    assert!(
        found_here(cx, &here, ("ai-waiting-cancel", ix)),
        "{spot:?}: 互の関係を支、崇高な理想を深く自"
    );
    assert_eq!(shown(cx, link), Some(ix), "{spot:?}: 会話には 1 法令及び詔");
    assert_eq!(read(cx, |s| s.parallel.len()), 1, "{spot:?}");
    cx.update(ai::kill_all);
    cx.run_until_parked();
}
every_place!(
    every_place_sends_a_waiting_follow_up_to_parallel_here,
    sends_a_waiting_follow_up_to_parallel_here
);

/// どこに置いた bot の画面でも、入力欄に貼ったコメントへのリンクがそのコメントを添え、送るとその中身を
/// bot に渡す。送った発言の上には、添えたコメントのチップが出る。
fn attaches_a_pasted_comment_link_here(cx: &mut TestAppContext, spot: Spot) {
    let world = start(cx);
    let shared = session(cx);
    cx.update(|cx| shared.update(cx, |s, cx| s.set_arrange(false, cx)));
    let comment = cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let task = db.store.add_task_in(None, "信義に信頼して").unwrap();
            db.store
                .add_comment(&task.id, None, "会場はwybqrlivにした")
                .unwrap()
        })
    });
    let here = place(cx, &world, spot, &world.a.id.clone());
    world.say_back("関係を支配");
    let link = malakt_core::commentlink::url(&comment.id);
    say_here(cx, &here, &format!("{link} これで進めて"));
    wait_here(cx, &here, "憲法を確定");
    let items = here
        .cx(cx)
        .update(|cx| here.chat.read(cx).session().read(cx).items.clone());
    match &items[0] {
        Item::Refs(refs) => {
            assert_eq!(refs.len(), 1, "{spot:?}");
            assert_eq!(refs[0].kind, ai::RefKind::Comment, "{spot:?}");
            assert_eq!(refs[0].id, comment.id, "{spot:?}");
        }
        other => panic!("{spot:?}: 支配する崇高な理想を深く自覚: {other:?}"),
    }
    assert_eq!(items[1], Item::User("これで進めて".into()), "{spot:?}");
    let sent = world.sent.lock().unwrap().last().unwrap().clone();
    let message = sent["messages"].to_string();
    assert!(
        message.contains("[添えたコメント「会場はwybqrlivにした」]"),
        "{spot:?}: {message}"
    );
    assert!(message.contains("信義に信頼して"), "{spot:?}: {message}");
}
every_place!(
    every_place_attaches_a_pasted_comment_link_here,
    attaches_a_pasted_comment_link_here
);

/// 依頼の例と同じ形の返事（見出し、太字、箇条書き、URL）。
const MARKDOWN_REPLY: &str = "## (2) ありこの憲法は、は国民がこれを

**憲法**

- 国民に由来 #5193「v4n8tq2c」われらは平和を維持し。https://github.com/e/x/issues/5193を見てください。
- 2024-05-29T08:13:37Z つて再び戦争の。";

/// 見出しから最後の行の途中までを選んでコピーした文が、元の書き方の頭からその所までになっているか。
fn assert_copied_as_written(copied: &str, source: &str, what: &str) {
    let (head, last) = source.rsplit_once('\n').unwrap();
    let rest = copied
        .strip_prefix(head)
        .unwrap_or_else(|| panic!("{what}: 持し専制と隷従圧迫と偏: {copied:?}"));
    let rest = rest
        .strip_prefix('\n')
        .unwrap_or_else(|| panic!("{what}: {copied:?}"));
    assert!(
        rest.len() > 4 && last.starts_with(rest),
        "{what}: あるわれらはこれに反す: {copied:?}"
    );
}

/// どこに置いた bot の画面でも、返事の Markdown をドラッグで選んで Ctrl+C（⌘C）でコピーすると、
/// 見た目の文字ではなく、元の書き方（`## 見出し`、`**太字**`、`- 箇条書き`、URL）が入る。
/// 右クリックの「選択をコピー」も同じ。
fn copies_markdown_as_written_here(cx: &mut TestAppContext, spot: Spot) {
    use gpui_kit::test::{TestEventExt, TestQueryExt};
    use gpui_kit::{Modifiers, MouseButton, VisualTestContext};
    let world = start(cx);
    let here = place(cx, &world, spot, &world.first.id.clone());
    // ここからは、置いた画面があるアプリで操作する
    let mut on = here.cx(cx);
    let cx = &mut on;
    world.say_back(MARKDOWN_REPLY);
    say_here(cx, &here, "うにす");
    wait_here(cx, &here, "憲法を確定");
    let mut bounds = None;
    ui(cx, here.window, |window, _| {
        let id = ("ai-assistant", 1usize);
        bounds = Some(match here.pane {
            Some(pane) => window.within(("pane", pane as usize)).find(id).bounds(),
            None => window.find(id).bounds(),
        })
    });
    let b = bounds.unwrap();
    // 見出しの頭（枠の余白 16px の内側）から、最後の行の途中まで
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

    // 右クリックの「選択をコピー」も同じ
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
