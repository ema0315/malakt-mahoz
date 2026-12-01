//! アプリ内ブラウザの、画面を通したシナリオテスト。OS のブラウザの部品は偽物に差し替え、
//! タブ・リンク・戻る進む・隠す見せる・AI のツールを、本物の画面で確かめる。

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui_kit::test::{ClickOptions, TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    point, px, size, AnyWindowHandle, AppContext, Bounds, ElementId, Entity, MouseButton, Pixels,
    Point, RenderImage, TestAppContext, WindowBounds, WindowOptions,
};
use malakt_ai::keys::{KeyStore, MemoryKeys};
use malakt_ai::shell::Spec;
use malakt_ai::Provider;
use malakt_core::{Store, TaskDraft};
use malakt_mahoz::ai::{self, ShellPlace};
use malakt_mahoz::browser::{self, Engine, Event, Factory, Setup, Shot, WindowHint, Zoom};
use malakt_mahoz::download_rules::{self, Rules};
use malakt_mahoz::downloads::{self, Note};
use malakt_mahoz::print_setup::{self, Margins, Pages, PrintSetup};
use malakt_mahoz::term::{self, Terms};
use malakt_mahoz::{AiConfig, AiPane, MainView, Modal, Nav};
use serde_json::{json, Value};

/// 印刷するときの題名の答えを受ける関数。
type TitleDone = Box<dyn Fn(String) + Send + 'static>;

/// 偽のページが受けた操作と、今の状態。
#[derive(Default)]
struct Fake {
    calls: RefCell<Vec<String>>,
    visible: Cell<bool>,
    bounds: Cell<Option<Bounds<Pixels>>>,
    history: Cell<(bool, bool)>,
    url: RefCell<String>,
    dropped: Cell<bool>,
    /// 見せずに読むページの、スクリプトが置いた結果。
    poll: RefCell<Option<Value>>,
    /// 印刷するときだけページが付ける題名。
    print_title: RefCell<Option<String>>,
    /// 印刷するときの題名の答え。テストがあとから返すときに取っておく。
    hold_print_title: Cell<bool>,
    held_print_title: RefCell<Option<TitleDone>>,
    /// 画像を撮った回数。
    shots: Cell<usize>,
    /// 作っている途中の PDF。テストが終わったことにする。
    pdf: RefCell<Option<browser::PdfDone>>,
    /// PDF を作るときに受け取った設定と、選んだページ。
    pdf_setup: RefCell<Vec<(PrintSetup, Option<Vec<u32>>)>>,
}

struct FakeEngine(Rc<Fake>);

impl Drop for FakeEngine {
    fn drop(&mut self) {
        self.0.dropped.set(true);
    }
}

impl Engine for FakeEngine {
    fn load(&self, url: &str) -> Result<(), String> {
        self.0.calls.borrow_mut().push(format!("load {url}"));
        *self.0.url.borrow_mut() = url.to_owned();
        Ok(())
    }
    fn back(&self) -> Result<(), String> {
        self.0.calls.borrow_mut().push("back".into());
        Ok(())
    }
    fn forward(&self) -> Result<(), String> {
        self.0.calls.borrow_mut().push("forward".into());
        Ok(())
    }
    fn reload(&self) -> Result<(), String> {
        self.0.calls.borrow_mut().push("reload".into());
        Ok(())
    }
    fn stop(&self) -> Result<(), String> {
        self.0.calls.borrow_mut().push("stop".into());
        Ok(())
    }
    fn place(&self, bounds: Bounds<Pixels>) -> Result<(), String> {
        self.0.bounds.set(Some(bounds));
        Ok(())
    }
    fn show(&self, visible: bool) -> Result<(), String> {
        self.0.visible.set(visible);
        Ok(())
    }
    fn focus(&self) -> Result<(), String> {
        self.0.calls.borrow_mut().push("focus".into());
        Ok(())
    }
    fn focus_parent(&self) -> Result<(), String> {
        self.0.calls.borrow_mut().push("focus_parent".into());
        Ok(())
    }
    fn url(&self) -> Option<String> {
        Some(self.0.url.borrow().clone())
    }
    fn history(&self) -> (bool, bool) {
        self.0.history.get()
    }
    fn read(&self, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String> {
        let page = json!({
            "url": self.0.url.borrow().clone(),
            "title": "たわ",
            "selection": "",
            "text": "ページの本文です",
        })
        .to_string();
        done(serde_json::to_string(&page).unwrap());
        Ok(())
    }
    fn eval(&self, script: &str, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String> {
        if script == malakt_ai::page::POLL {
            // スクリプトを動かす前は、結果がまだない
            let ran = self.0.calls.borrow().iter().any(|c| c.starts_with("eval "));
            let answer = self.0.poll.borrow().clone().filter(|_| ran);
            done(
                serde_json::to_string(&answer.map_or("null".to_owned(), |v| v.to_string()))
                    .unwrap(),
            );
        } else {
            self.0.calls.borrow_mut().push(format!("eval {script}"));
            done("null".into());
        }
        Ok(())
    }
    fn print_title(&self, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String> {
        if self.0.hold_print_title.get() {
            *self.0.held_print_title.borrow_mut() = Some(done);
            return Ok(());
        }
        let title = self.0.print_title.borrow().clone().unwrap_or_default();
        done(serde_json::to_string(&title).unwrap());
        Ok(())
    }
    fn clear_data(&self) -> Result<(), String> {
        self.0.calls.borrow_mut().push("clear".into());
        Ok(())
    }
    fn zoom(&self, factor: f64) -> Result<(), String> {
        self.0.calls.borrow_mut().push(format!("zoom {factor}"));
        Ok(())
    }
    fn print(&self) -> Result<(), String> {
        self.0.calls.borrow_mut().push("print".into());
        Ok(())
    }
    fn save_pdf(
        &self,
        path: &std::path::Path,
        setup: &PrintSetup,
        pages: Option<&[u32]>,
        done: browser::PdfDone,
    ) -> Result<(), String> {
        self.0
            .calls
            .borrow_mut()
            .push(format!("pdf {}", path.display()));
        self.0
            .pdf_setup
            .borrow_mut()
            .push((setup.clone(), pages.map(<[u32]>::to_vec)));
        *self.0.pdf.borrow_mut() = Some(done);
        Ok(())
    }
    fn find(
        &self,
        query: &str,
        backwards: bool,
        again: bool,
        done: Box<dyn Fn(bool) + Send + 'static>,
    ) -> Result<(), String> {
        let how = match (backwards, again) {
            (_, false) => "from top",
            (false, true) => "next",
            (true, true) => "previous",
        };
        self.0
            .calls
            .borrow_mut()
            .push(format!("find {query} {how}"));
        done(!query.contains("ない"));
        Ok(())
    }
    fn snapshot(&self, done: Shot) -> Result<(), String> {
        // 本物と同じく、見えていないページは撮らない
        assert!(self.0.visible.get(), "受するこれは人類普遍の原理");
        self.0.shots.set(self.0.shots.get() + 1);
        let frame = image::Frame::new(image::RgbaImage::new(4, 3));
        done(Ok(Arc::new(RenderImage::new(vec![frame]))));
        Ok(())
    }
}

/// 作ったページ（タブの番号、状態、知らせを送る口）。
type Made = Rc<RefCell<Vec<(u64, Rc<Fake>, async_channel::Sender<(u64, Event)>)>>>;

fn fake_browser(cx: &mut TestAppContext) -> Made {
    let made: Made = Rc::default();
    let log = made.clone();
    cx.update(|cx| {
        let app = cx.to_async();
        cx.set_global(Factory(Rc::new(move |_, setup: Setup| {
            let fake = Rc::new(Fake::default());
            *fake.url.borrow_mut() = setup.url.clone();
            fake.bounds.set(Some(setup.bounds));
            let log = log.clone();
            let app = app.clone();
            Ok(Box::new(move || {
                // 本物の部品（Windows の WebView2）は、作っている間にタイマーや裏の仕事の続きを走らせる。
                // それらはアプリの状態を借りるので、借りたまま作っていれば、ここで二重に借りて落ちる
                app.update(|_| {});
                log.borrow_mut()
                    .push((setup.id, fake.clone(), setup.events.clone()));
                Ok(Rc::new(FakeEngine(fake)) as Rc<dyn Engine>)
            }) as browser::Build)
        })))
    });
    made
}

type Sent = Arc<Mutex<Vec<Value>>>;

struct World {
    sent: Sent,
    replies: Arc<Mutex<VecDeque<Value>>>,
    made: Made,
    /// Slack CLI のコマンドを作らせた回数。
    slack_asked: Arc<std::sync::atomic::AtomicUsize>,
}

impl World {
    /// AI がツールを 1 つ呼び、その結果を受けて `done` と答える。
    fn call(&self, name: &str, input: Value, done: &str) {
        let mut replies = self.replies.lock().unwrap();
        let id = format!("toolu_{}", replies.len());
        replies.push_back(json!({"stop_reason": "tool_use", "content": [
            {"type": "tool_use", "id": id, "name": name, "input": input},
        ]}));
        replies.push_back(
            json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": done}]}),
        );
    }

    /// 最後に送ったリクエストの、最後のツールの結果。
    fn last_result(&self) -> (String, bool) {
        let sent = self.sent.lock().unwrap();
        let body = sent.last().expect("恒久の平和");
        let messages = body["messages"].as_array().unwrap();
        let result = messages
            .iter()
            .rev()
            .flat_map(|m| m["content"].as_array().cloned().unwrap_or_default())
            .find(|c| c["type"] == "tool_result")
            .expect("ツールの結果がある");
        (
            result["content"].as_str().unwrap_or_default().to_owned(),
            result["is_error"] == true,
        )
    }

    fn fake(&self, tab: u64) -> Rc<Fake> {
        self.made
            .borrow()
            .iter()
            .rev()
            .find(|(id, _, _)| *id == tab)
            .map(|(_, fake, _)| fake.clone())
            .expect("福利は国民がこれを")
    }

    fn send(&self, tab: u64, event: Event) {
        let made = self.made.borrow();
        let (_, _, events) = made
            .iter()
            .rev()
            .find(|(id, _, _)| *id == tab)
            .expect("福利は国民がこれを");
        events.try_send((tab, event)).unwrap();
    }
}

fn start(cx: &mut TestAppContext, store: Store) -> World {
    cx.executor().allow_parking();
    let sent = Sent::default();
    let replies: Arc<Mutex<VecDeque<Value>>> = Arc::default();
    let keys = Arc::new(MemoryKeys::default());
    keys.set(Provider::Claude, "sk-ant-1").unwrap();
    let (posted, answers) = (sent.clone(), replies.clone());
    let slack_asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let asked = slack_asked.clone();
    let config = AiConfig {
        keys,
        env: Arc::new(|_| None),
        post: Arc::new(move |_, _, body, _| {
            posted.lock().unwrap().push(body.clone());
            answers
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| "言しこの憲法を確定するそもそも国".into())
        }),
        get: Arc::new(|url, _| Err(format!("れを享受す {url} を読めません"))),
        probe: Arc::new(|url, _| Err(format!("れを享受す {url} る日本国民は恒"))),
        form: Arc::new(|url, _| Err(format!("れを享受す {url} のであるわれ"))),
        gh: Arc::new(|_| Spec::shell("exit 1")),
        slack: Arc::new(move |_| {
            asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Vec::new()
        }),
        forge: Arc::new(|_, _| vec![Spec::shell("exit 1")]),
        forge_login: Arc::new(|_| None),
        forge_progress: Arc::new(|_, _| Vec::new()),
        slack_wait: std::time::Duration::from_secs(20),
        whoami: Arc::new(|_| vec![Spec::shell("exit 1")]),
        gh_progress: Arc::new(|_| vec![Spec::shell("exit 1")]),
        files: std::env::temp_dir().join(format!("malakt-ai-files-{}", std::process::id())),
    };
    cx.update(|cx| malakt_mahoz::init_with(store, config, cx));
    let made = fake_browser(cx);
    World {
        sent,
        replies,
        made,
        slack_asked,
    }
}

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    let opened = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size: size(px(2400.), px(1200.)),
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
    cx.run_until_parked();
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
    // 部品を作るのは描き終わってから。作ったあとにもう一度描いて、見せるかを決める
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.run_until_parked();
}

/// チャットを開いて、チャットのメニューの「シェルを開く」でシェルの場所を開く。最初は閉じている。
fn open_shell(cx: &mut TestAppContext, window: AnyWindowHandle) {
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    ui(cx, window, |window, cx| window.click("ai-menu", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
}

fn terms<R>(cx: &mut TestAppContext, f: impl FnOnce(&Terms) -> R) -> R {
    cx.update(|cx| f(term::shared(cx).read(cx)))
}

fn task_with(cx: &mut TestAppContext, description: &str) -> String {
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            let draft = TaskDraft {
                title: "孫のた".into(),
                description: description.into(),
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap().id
        })
    })
}

fn open_task(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>, id: &str) {
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            v.reload(cx);
            v.go(Nav::All, cx);
            v.open_panel(id, window, cx)
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
}

/// 説明の最初の文字（リンク）の上を押す場所。説明は押せる面の内側（左 8・上 4）から始まる。
const ON_LINK: Point<Pixels> = point(px(14.), px(10.));

/// タスクの詳細のリンクを押すと、シェルの場所にブラウザのタブが開き、ページが見える。
#[gpui_kit::test]
fn a_link_in_the_task_detail_opens_in_a_browser_tab(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let id = task_with(cx, "[の憲法法令及](https://ij8nrifm.example/doc)");
    open_task(cx, window, &view, &id);
    ui(cx, window, |window, cx| {
        window.click_at("detail-description", ON_LINK, cx)
    });
    let (tab, url) = terms(cx, |t| {
        let page = t.active_page().expect("国会における代表者を通じ");
        (page.id, page.url.clone())
    });
    assert_eq!(url, "https://ij8nrifm.example/doc");
    // リンクを押したときは、説明の編集にならない
    assert!(cx.update(|cx| view.read(cx).editing.is_none()));
    // チャットとシェルが開き、タブとページが出る
    assert!(cx.update(|cx| view.read(cx).ai_open));
    assert_eq!(
        cx.update(|cx| ai::shared(cx).read(cx).shell_place),
        ShellPlace::Docked
    );
    ui(cx, window, |window, _| {
        assert!(window.find(("browser-tab", tab as usize)).visible());
        assert!(window.find("browser-page").visible());
        assert!(window.find("browser-url").visible());
    });
    let fake = world.fake(tab);
    assert!(fake.visible.get(), "孫のために諸国民と");
    let placed = fake.bounds.get().expect("を確保し政府");
    assert!(placed.size.width > px(100.) && placed.size.height > px(100.));
}

/// タイトルの下の URL を押すと、アプリ内ブラウザで開く。右クリックではメニューを出す。
#[gpui_kit::test]
fn a_task_url_opens_in_a_browser_tab(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let id = cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            let draft = TaskDraft {
                title: "孫のた".into(),
                urls: vec![
                    "https://ij8nrifm.example/a".into(),
                    "https://ij8nrifm.example/b".into(),
                ],
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    open_task(cx, window, &view, &id);
    ui(cx, window, |window, cx| {
        window.click_with_options(
            ("task-url", 1usize),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        )
    });
    assert!(terms(cx, |t| t.pages.is_empty()));
    assert!(cx.update(|cx| browser::menus_open(cx)));
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, cx| {
        window.click(("task-url", 1usize), cx)
    });
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.url.clone())),
        Some("https://ij8nrifm.example/b".to_owned())
    );
}

/// リンクの右クリックで、アプリ内で開く・ブラウザで開く・コピーを選べる。メニューの間はページを隠す。
#[gpui_kit::test]
fn a_right_click_on_a_link_offers_where_to_open(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let id = task_with(cx, "[の憲法法令及](https://ij8nrifm.example/doc)");
    open_task(cx, window, &view, &id);
    ui(cx, window, |window, cx| {
        window.click_with_options(
            "detail-description",
            ClickOptions::new()
                .with_offset(ON_LINK)
                .with_button(MouseButton::Right),
            cx,
        )
    });
    // 右クリックでは開かず、メニューが出る
    assert!(terms(cx, |t| t.pages.is_empty()));
    assert!(cx.update(|cx| browser::menus_open(cx)));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.url.clone())),
        Some("https://ij8nrifm.example/doc".to_owned())
    );
}

/// 「新しいブラウザのタブ」で何もないタブが開き、場所の欄に書いて Enter で開く。
/// 読み込み・題名・戻る進むは、ページの知らせで変わる。
#[gpui_kit::test]
fn the_url_bar_opens_what_is_typed(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    open_shell(cx, window);
    ui(cx, window, |window, cx| window.click("browser-new", cx));
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    ui(cx, window, |window, cx| {
        window.input("ij8nrifm.example/a", cx);
        window.press("enter", cx);
    });
    let fake = world.fake(tab);
    assert!(fake
        .calls
        .borrow()
        .contains(&"load https://ij8nrifm.example/a".to_owned()));
    // ページが読み込みを始め、題名が付き、戻れるようになる
    fake.history.set((true, false));
    world.send(
        tab,
        Event::Load {
            done: false,
            url: "https://ij8nrifm.example/a".into(),
        },
    );
    ui(cx, window, |_, _| {});
    assert!(terms(cx, |t| t.page(tab).unwrap().loading));
    ui(cx, window, |window, _| {
        assert!(window.find("browser-stop").visible())
    });
    world.send(
        tab,
        Event::Load {
            done: true,
            url: "https://ij8nrifm.example/a".into(),
        },
    );
    world.send(tab, Event::Title("例のページ".into()));
    ui(cx, window, |_, _| {});
    assert_eq!(
        terms(cx, |t| t.page(tab).unwrap().label().to_string()),
        "例のページ"
    );
    ui(cx, window, |window, cx| window.click("browser-back", cx));
    ui(cx, window, |window, cx| window.click("browser-reload", cx));
    let calls = fake.calls.borrow().clone();
    assert!(
        calls.ends_with(&["back".to_owned(), "reload".to_owned()]),
        "{calls:?}"
    );
    // ページが新しいウィンドウを開こうとしたら、新しいタブにする
    world.send(tab, Event::NewTab("https://ij8nrifm.example/b".into()));
    ui(cx, window, |_, _| {});
    assert_eq!(terms(cx, |t| t.pages.len()), 2);
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.url.clone())),
        Some("https://ij8nrifm.example/b".to_owned())
    );
}

/// ページを開くと、シェルの場所にはブラウザのタブだけが並ぶ（bot の AI のタブは勝手に出さない）。
/// AI のタブは「∨」のメニューから開け、× で並びから外せる。AI のタブを開かずに最後のタブを閉じると、
/// チャットの横のシェルの場所も閉じる。
#[gpui_kit::test]
fn a_page_opens_without_the_ai_tab(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-shell").is_none())
    });
    cx.update_window(window, |_, window, cx| {
        browser::open("https://ij8nrifm.example/", window, cx)
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    assert_eq!(
        cx.update(|cx| ai::shared(cx).read(cx).shell_place),
        ShellPlace::Docked
    );
    ui(cx, window, |window, _| {
        assert!(window.find(("browser-tab", tab as usize)).visible());
        assert!(
            window.try_find("term-tab-ai").is_none(),
            "AI ける代表者を通じ"
        );
    });
    // 「∨」のメニューのいちばん上で、AI のタブを開く
    ui(cx, window, |window, cx| window.click("term-shells", cx));
    ui(cx, window, |window, cx| {
        window.press("down", cx);
        window.press("enter", cx);
    });
    assert_eq!(terms(cx, |t| (t.ai_shown, t.active)), (true, None));
    ui(cx, window, |window, _| {
        assert!(window.find("term-tab-ai").visible());
        assert!(window.find("ai-shell-prompt").visible());
    });
    // × で並びから外すと、となりのブラウザのタブを見せる
    ui(cx, window, |window, cx| window.click("term-close-ai", cx));
    assert_eq!(terms(cx, |t| (t.ai_shown, t.active)), (false, Some(tab)));
    ui(cx, window, |window, _| {
        assert!(window.try_find("term-tab-ai").is_none());
        assert!(window.find(("browser-tab", tab as usize)).visible());
    });
    // 最後のタブを閉じると、シェルの場所も閉じる。AI のタブに切り替わらない
    ui(cx, window, |window, cx| {
        window.click(("term-close", tab as usize), cx)
    });
    assert_eq!(
        cx.update(|cx| ai::shared(cx).read(cx).shell_place),
        ShellPlace::Closed
    );
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-shell").is_none());
        assert!(window.find("ai-chat").visible(), "によるものであつてそ");
    });
}

/// ページはアプリの画面の上に重なるので、ほかのタブ・ダイアログ・ロックの間は隠す。
/// タブを閉じると、ページも捨てる。
#[gpui_kit::test]
fn the_page_hides_when_something_is_over_it(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    cx.update_window(window, |_, window, cx| {
        browser::open("https://ij8nrifm.example/", window, cx)
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    let fake = world.fake(tab);
    assert!(fake.visible.get());
    // AI のタブに切り替えると隠れ、戻すと見える
    cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.show_ai(cx)));
    ui(cx, window, |window, cx| window.click("term-tab-ai", cx));
    assert!(!fake.visible.get());
    ui(cx, window, |window, cx| {
        window.click(("browser-tab", tab as usize), cx)
    });
    assert!(fake.visible.get());
    // ダイアログの間は隠れる
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::Notices;
            cx.notify();
        })
    });
    ui(cx, window, |_, _| {});
    assert!(!fake.visible.get());
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.modal = Modal::None;
            cx.notify();
        })
    });
    ui(cx, window, |_, _| {});
    assert!(fake.visible.get());
    // シェルを閉じると隠れる
    ui(cx, window, |window, cx| window.click("ai-shell-close", cx));
    assert!(!fake.visible.get());
    // 同じリンクをもう一度開くと、同じタブがまた見える
    cx.update_window(window, |_, window, cx| {
        browser::open("https://ij8nrifm.example/", window, cx)
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    assert_eq!(terms(cx, |t| t.pages.len()), 1);
    assert!(fake.visible.get());
    // タブを閉じると、ページを捨てる
    ui(cx, window, |window, cx| {
        window.click(("term-close", tab as usize), cx)
    });
    assert!(fake.dropped.get());
    assert!(terms(cx, |t| t.pages.is_empty() && t.active.is_none()));
}

/// シェルを選ぶメニューを開いても、後ろのページは消えない。ページは上に重なるので隠すが、
/// 隠す前に撮った画像を同じ場所に出す。閉じるとページに戻る。
#[gpui_kit::test]
fn the_page_stays_on_screen_behind_a_menu(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    cx.update_window(window, |_, window, cx| {
        browser::open("https://ij8nrifm.example/", window, cx)
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    let fake = world.fake(tab);
    assert!(fake.visible.get());
    // メニューを開くと、ページの画像を撮ってから隠す
    ui(cx, window, |window, cx| window.click("term-shells", cx));
    assert!(cx.update(|cx| browser::menus_open(cx)));
    assert_eq!(fake.shots.get(), 1);
    assert!(!fake.visible.get());
    assert!(terms(cx, |t| t.page(tab).is_some_and(|p| p.shot.is_some())));
    // 閉じると、ページに戻る
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(!cx.update(|cx| browser::menus_open(cx)));
    assert!(fake.visible.get());
    // ページが変わっていなければ、次は撮った画像ですぐに隠す
    ui(cx, window, |window, cx| window.click("term-shells", cx));
    assert_eq!(fake.shots.get(), 1);
    assert!(!fake.visible.get());
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(fake.visible.get());
    // マウスがページに入ると画像を捨て、出たときに撮り直す
    world.send(tab, Event::Pointer(true));
    cx.run_until_parked();
    assert!(terms(cx, |t| t.page(tab).is_some_and(|p| p.shot.is_none())));
    world.send(tab, Event::Pointer(false));
    cx.run_until_parked();
    assert_eq!(fake.shots.get(), 2);
    assert!(terms(cx, |t| t.page(tab).is_some_and(|p| p.shot.is_some())));
    // 読み込むと、画像を捨てる
    world.send(
        tab,
        Event::Load {
            done: true,
            url: "https://ij8nrifm.example/next".into(),
        },
    );
    cx.run_until_parked();
    assert!(terms(cx, |t| t.page(tab).is_some_and(|p| p.shot.is_none())));
    // メニューの間に読み込みが終わっても、出している画像は閉じるまで残す
    ui(cx, window, |window, cx| window.click("term-shells", cx));
    assert_eq!(fake.shots.get(), 3);
    assert!(!fake.visible.get());
    world.send(
        tab,
        Event::Load {
            done: true,
            url: "https://ij8nrifm.example/last".into(),
        },
    );
    ui(cx, window, |_, _| {});
    assert!(!fake.visible.get());
    assert!(terms(cx, |t| t.page(tab).is_some_and(|p| p.shot.is_some())));
    // 閉じてページを見せたら、古い画像を捨てる
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(fake.visible.get());
    assert!(terms(cx, |t| t.page(tab).is_some_and(|p| p.shot.is_none())));
}

/// 開いていたタブの場所は残り、次に起動したときに並ぶ。ページは見せるときに作る。
#[gpui_kit::test]
fn tabs_come_back_after_a_restart(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(
            "browser.tabs",
            Some(r#"["https://ij8nrifm.example/a","https://ij8nrifm.example/b"]"#),
        )
        .unwrap();
    let world = start(cx, store);
    let (window, _view) = open(cx);
    let tabs = terms(cx, |t| {
        t.pages
            .iter()
            .map(|p| (p.id, p.url.clone()))
            .collect::<Vec<_>>()
    });
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[1].1, "https://ij8nrifm.example/b");
    assert!(world.made.borrow().is_empty(), "の権力は国民の代表者");
    open_shell(cx, window);
    ui(cx, window, |window, cx| {
        window.click(("browser-tab", tabs[1].0 as usize), cx)
    });
    assert_eq!(world.made.borrow().len(), 1);
    assert!(world.fake(tabs[1].0).visible.get());
    // 閉じたタブは、残した場所からも消える
    ui(cx, window, |window, cx| {
        window.click(("term-close", tabs[1].0 as usize), cx)
    });
    let saved = cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .setting("browser.tabs")
            .unwrap()
    });
    assert_eq!(saved.as_deref(), Some(r#"["https://ij8nrifm.example/a"]"#));
}

/// タブは、数で断らずに開ける。前に開いていたタブも、数で切らずに全部並ぶ。
#[gpui_kit::test]
fn tabs_open_without_a_limit(cx: &mut TestAppContext) {
    let saved: Vec<String> = (0..15)
        .map(|n| format!("https://ij8nrifm.example/{n}"))
        .collect();
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(
            "browser.tabs",
            Some(&serde_json::to_string(&saved).unwrap()),
        )
        .unwrap();
    let _world = start(cx, store);
    let (_window, _view) = open(cx);
    assert_eq!(terms(cx, |t| t.pages.len()), 15);
    let opened = cx.update(|cx| {
        malakt_mahoz::term::shared(cx)
            .update(cx, |t, cx| t.open_page("https://ij8nrifm.example/new", cx))
    });
    assert!(opened.is_some());
    assert_eq!(terms(cx, |t| t.pages.len()), 16);
    assert!(terms(cx, |t| t.error.clone()).is_none());
}

fn open_chat(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
) -> Entity<AiPane> {
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    cx.update(|cx| view.read(cx).ai_pane.clone())
        .expect("チャットが開く")
}

fn say(cx: &mut TestAppContext, window: AnyWindowHandle, pane: &Entity<AiPane>, text: &str) {
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input(text, cx);
        window.click("ai-send", cx);
    });
    for _ in 0..200 {
        cx.run_until_parked();
        if !cx.update(|cx| ai::shared(cx).read(cx).busy) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    ui(cx, window, |_, _| {});
}

/// AI はアプリ内ブラウザでページを開き、ユーザーのログインのまま中身を読める。
/// 見ているページは、送るたびに AI に伝わる。
#[gpui_kit::test]
fn the_ai_opens_and_reads_a_page(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    world.call(
        "browser",
        json!({"action": "open", "url": "https://ij8nrifm.example/doc"}),
        "たらす恵沢",
    );
    say(cx, window, &pane, "と偏狭を地上");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    assert!(world.fake(tab).visible.get());
    world.call("read_browser", json!({}), "関係を支配");
    say(cx, window, &pane, "粛な信託によるもので");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    let page: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(page["text"], "ページの本文です");
    assert_eq!(page["tab"], tab);
    // 見ているページを、メッセージに添えている
    let sent = world.sent.lock().unwrap();
    let first = sent
        .iter()
        .rev()
        .find(|body| body.to_string().contains("粛な信託によるもので"))
        .expect("恒久の平和")
        .to_string();
    assert!(first.contains("アプリ内ブラウザ"), "{first}");
    drop(sent);
    // 一覧と、閉じる
    world.call("browser", json!({"action": "list"}), "一覧です");
    say(cx, window, &pane, "タブは？");
    let (result, _) = world.last_result();
    assert!(result.contains("https://ij8nrifm.example/doc"), "{result}");
    world.call(
        "browser",
        json!({"action": "close", "tab": tab}),
        "隷従圧迫と",
    );
    say(cx, window, &pane, "その権");
    assert!(terms(cx, |t| t.pages.is_empty()));
}

/// ページの上で Ctrl+ホイールや Ctrl++ / Ctrl+- を押すと、拡大率が 1 段ずつ変わり、
/// 場所の欄の右に今の拡大率が出る。押すと 100% に戻り、少したつと消える。
#[gpui_kit::test]
fn zooming_the_page_shows_the_zoom_level(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    cx.update_window(window, |_, window, cx| {
        browser::open("https://ij8nrifm.example/", window, cx)
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    let fake = world.fake(tab);
    // 100% のあいだは出さない
    ui(cx, window, |window, _| {
        assert!(window.try_find("browser-zoom").is_none())
    });
    world.send(tab, Event::Zoom(Zoom::In));
    world.send(tab, Event::Zoom(Zoom::In));
    ui(cx, window, |_, _| {});
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().zoom), 1.25);
    assert!(fake
        .calls
        .borrow()
        .ends_with(&["zoom 1.1".to_owned(), "zoom 1.25".to_owned()]));
    ui(cx, window, |window, _| {
        assert!(window.find("browser-zoom").visible())
    });
    assert_eq!(browser::zoom_label(1.25), "125%");
    // 時間がたっても、100% でなければ出したまま
    cx.executor()
        .advance_clock(browser::ZOOM_SHOWN + std::time::Duration::from_secs(1));
    ui(cx, window, |window, _| {
        assert!(window.find("browser-zoom").visible())
    });
    assert!(!terms(cx, |t| t.page(tab).unwrap().zoom_recent));
    // 押すと 100% に戻り、100% を少し出してから消える
    ui(cx, window, |window, cx| window.click("browser-zoom", cx));
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().zoom), 1.0);
    assert_eq!(fake.calls.borrow().last().unwrap(), "zoom 1");
    ui(cx, window, |window, _| {
        assert!(window.find("browser-zoom").visible())
    });
    cx.executor()
        .advance_clock(browser::ZOOM_SHOWN + std::time::Duration::from_secs(1));
    ui(cx, window, |window, _| {
        assert!(window.try_find("browser-zoom").is_none())
    });
    // 縮めるときも 1 段ずつ。端より先へは動かない
    world.send(tab, Event::Zoom(Zoom::Out));
    ui(cx, window, |_, _| {});
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().zoom), 0.9);
    for _ in 0..20 {
        world.send(tab, Event::Zoom(Zoom::Out));
    }
    ui(cx, window, |_, _| {});
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().zoom), 0.25);
    world.send(tab, Event::Zoom(Zoom::Reset));
    ui(cx, window, |_, _| {});
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().zoom), 1.0);
}

/// AI もページの拡大率を変えられる。
#[gpui_kit::test]
fn the_ai_zooms_the_page(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    world.call(
        "browser",
        json!({"action": "open", "url": "https://ij8nrifm.example/doc"}),
        "たらす恵沢",
    );
    say(cx, window, &pane, "と偏狭を地上");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    world.call("browser", json!({"action": "zoom_in"}), "ることのないや");
    say(cx, window, &pane, "る代表者を通じて");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    assert!(result.contains("110%"), "{result}");
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().zoom), 1.1);
    world.call("browser", json!({"action": "zoom_reset"}), "表者がこれ");
    say(cx, window, &pane, "に存すること");
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().zoom), 1.0);
}

/// ページの中のリンクをホイールで押すと、小さなウィンドウで開く。タブの並びには出ない。
/// 「タブで開く」で、ブラウザのタブに移ってウィンドウは閉じる。ウィンドウを閉じると、ページも閉じる。
#[gpui_kit::test]
fn a_middle_click_opens_the_link_in_a_small_window(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    cx.update_window(window, |_, window, cx| {
        browser::open("https://ij8nrifm.example/", window, cx)
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    world.send(tab, Event::Popup("https://ij8nrifm.example/b".into()));
    // ホイールの押下を止められない部品から届く「新しいタブで開く」は、捨てる
    world.send(tab, Event::NewTab("https://ij8nrifm.example/b".into()));
    cx.run_until_parked();
    let small = terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id))
        .expect("らの子孫のために諸国民との協和");
    assert_eq!(terms(cx, |t| t.pages.len()), 2);
    assert_eq!(terms(cx, |t| t.order()), vec![tab]);
    assert_eq!(terms(cx, |t| t.active), Some(tab));
    let popup = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|w| *w != window)
        .expect("うと決意したわれらは平");
    ui(cx, popup, |window, _| {
        assert!(window.find("popup-dock").visible());
        assert!(window.find("popup-title").visible());
        assert!(window.find("browser-page").visible());
    });
    let fake = world.fake(small);
    assert!(fake.visible.get(), "互の関係を支配する崇高な理想を深く自");
    assert!(
        world.fake(tab).visible.get(),
        "に主権が国民に存することを宣言し"
    );
    // 小さなウィンドウの中でも、戻る・拡大縮小ができる
    fake.history.set((true, false));
    *fake.url.borrow_mut() = "https://ij8nrifm.example/b2".into();
    world.send(
        small,
        Event::Load {
            done: true,
            url: "https://ij8nrifm.example/b2".into(),
        },
    );
    world.send(small, Event::Zoom(Zoom::In));
    cx.run_until_parked();
    ui(cx, popup, |window, cx| window.click("popup-back", cx));
    assert!(fake.calls.borrow().contains(&"back".to_owned()));
    ui(cx, popup, |window, _| {
        assert!(window.find("browser-zoom").visible())
    });
    // タブで開くと、ブラウザのタブに移り、ウィンドウは閉じる
    cx.update_window(popup, |_, window, cx| window.click("popup-dock", cx))
        .unwrap();
    cx.run_until_parked();
    assert!(
        fake.dropped.get(),
        "果とわが国全土にわたつて自由のもたらす恵"
    );
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
    assert_eq!(terms(cx, |t| t.order()), vec![tab, small]);
    assert_eq!(terms(cx, |t| t.active), Some(small));
    ui(cx, window, |window, _| {
        assert!(window.find(("browser-tab", small as usize)).visible())
    });
    let docked = world.fake(small);
    assert!(docked.visible.get(), "とわが国全土にわたつて自");
    assert_eq!(docked.url.borrow().as_str(), "https://ij8nrifm.example/b2");
    assert_eq!(terms(cx, |t| t.page(small).unwrap().zoom), 1.1);
    // 小さなウィンドウは、場所を残さない。タブに移したものは残す
    world.send(tab, Event::Popup("https://ij8nrifm.example/c".into()));
    cx.run_until_parked();
    let other =
        terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id)).expect("来しその権力は");
    let saved = cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .setting("browser.tabs")
            .unwrap()
    });
    assert_eq!(
        saved.as_deref(),
        Some(r#"["https://ij8nrifm.example/","https://ij8nrifm.example/b2"]"#)
    );
    // ウィンドウを閉じると、ページも閉じる
    let popup = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|w| *w != window)
        .expect("うと決意したわれらは平");
    ui(cx, popup, |_, _| {});
    let closing = world.fake(other);
    cx.update_window(popup, |_, window, cx| {
        browser::window_closing(window, cx);
        window.remove_window();
    })
    .unwrap();
    cx.run_until_parked();
    assert!(closing.dropped.get());
    assert!(terms(cx, |t| t.page(other).is_none()));
    assert_eq!(terms(cx, |t| t.pages.len()), 2);
}

/// ページの中で新しいウィンドウで開く操作をしたリンクは、タブではなく小さなウィンドウで開く。
/// Shift+クリックで、部品の「新しいウィンドウ」の頼みが届くときも同じ。
/// 右クリックのメニューの「新しいウィンドウで開く」も同じ。ほかの頼み（`target="_blank"`）はタブで開く。
#[gpui_kit::test]
fn opening_in_a_new_window_opens_a_window_not_a_tab(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    cx.update_window(window, |_, window, cx| {
        browser::open("https://ij8nrifm.example/", window, cx)
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    let windows = |cx: &mut TestAppContext| cx.update(|cx| cx.windows().len());
    let popups =
        |cx: &mut TestAppContext| terms(cx, |t| t.pages.iter().filter(|p| p.popup).count());

    // Shift+クリックのあとに、部品の頼みが届く
    world.send(tab, Event::WindowHint(WindowHint::Pressed));
    world.send(tab, Event::NewTab("https://ij8nrifm.example/b".into()));
    cx.run_until_parked();
    assert_eq!(popups(cx), 1, "るのであつて平和を愛す");
    assert_eq!(windows(cx), 2);
    assert_eq!(terms(cx, |t| t.order()), vec![tab], "れらの安全と生");
    assert_eq!(terms(cx, |t| t.active), Some(tab));

    // 右クリックのメニューの「新しいウィンドウで開く」
    world.send(
        tab,
        Event::WindowHint(WindowHint::Menu(Some("https://ij8nrifm.example/c".into()))),
    );
    world.send(tab, Event::NewTab("https://ij8nrifm.example/c".into()));
    cx.run_until_parked();
    assert_eq!(popups(cx), 2);
    assert_eq!(windows(cx), 3);
    assert_eq!(terms(cx, |t| t.order()), vec![tab], "れらの安全と生");

    // Shift+クリックをページが止めて頼みが届かなかったら、次に押した Ctrl+クリックはタブで開く
    world.send(tab, Event::WindowHint(WindowHint::Pressed));
    world.send(tab, Event::Focused);
    world.send(tab, Event::NewTab("https://ij8nrifm.example/e".into()));
    cx.run_until_parked();
    assert_eq!(popups(cx), 2);
    assert_eq!(terms(cx, |t| t.order()).len(), 2, "タブで開く");
    // 新しいウィンドウで開く操作でない頼みは、タブで開く
    world.send(tab, Event::NewTab("https://ij8nrifm.example/d".into()));
    cx.run_until_parked();
    assert_eq!(popups(cx), 2);
    assert_eq!(windows(cx), 3);
    let order = terms(cx, |t| t.order());
    assert_eq!(order.len(), 3, "タブで開く");
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.url.clone())).as_deref(),
        Some("https://ij8nrifm.example/d")
    );
}

/// AI は小さなウィンドウのページも一覧で見られ、閉じるとウィンドウも閉じる。
#[gpui_kit::test]
fn the_ai_sees_and_closes_a_small_window(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    cx.update_window(window, |_, window, cx| {
        browser::open("https://ij8nrifm.example/", window, cx)
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    world.send(tab, Event::Popup("https://ij8nrifm.example/b".into()));
    cx.run_until_parked();
    let small = terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id))
        .expect("らの子孫のために諸国民との協和");
    world.call("browser", json!({"action": "list"}), "一覧です");
    say(cx, window, &pane, "タブは？");
    let (result, _) = world.last_result();
    let list: Value = serde_json::from_str(&result).unwrap();
    let found = list["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["tab"] == small)
        .cloned()
        .expect("一覧にある");
    assert_eq!(found["window"], true);
    world.call(
        "browser",
        json!({"action": "close", "tab": small}),
        "隷従圧迫と",
    );
    say(cx, window, &pane, "その権");
    assert!(terms(cx, |t| t.page(small).is_none()));
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
}

/// macOS では ⌘、ほかでは Ctrl などのキー。
fn key(others: &'static str, mac: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        others
    }
}

/// ブラウザのタブを 1 つ開いて、ページの部品を作る。
fn open_page(cx: &mut TestAppContext, window: AnyWindowHandle, url: &str) -> u64 {
    cx.update_window(window, |_, window, cx| browser::open(url, window, cx))
        .unwrap();
    ui(cx, window, |_, _| {});
    terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く")
}

/// ブラウザのタブを 1 つ開いて、ページの部品を作り始める（作り終わる前）。
fn start_page(cx: &mut TestAppContext, window: AnyWindowHandle, url: &str) -> u64 {
    cx.update_window(window, |_, window, cx| {
        browser::open(url, window, cx);
        window.render_frame(cx);
    })
    .unwrap();
    terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く")
}

/// ページの部品を作っている間に閉じたタブは、そのまま閉じる。作り終わった部品は捨てる。
#[gpui_kit::test]
fn a_tab_closed_while_its_page_is_made_stays_closed(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    let tab = start_page(cx, window, "https://ij8nrifm.example/a");
    assert!(world.made.borrow().is_empty(), "民は正当に選挙された国");
    cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.close(tab, cx)));
    ui(cx, window, |_, _| {});
    assert!(terms(cx, |t| t.pages.is_empty()));
    assert!(world.fake(tab).dropped.get(), "諸国民の公正と信義に信頼");
    // 次のタブは、ふつうに開く
    let next = open_page(cx, window, "https://ij8nrifm.example/b");
    assert!(world.fake(next).visible.get());
}

/// ページの部品を作っている間に入れた場所は、作り終わってから開く。
#[gpui_kit::test]
fn a_url_typed_while_the_page_is_made_opens_afterwards(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    let tab = start_page(cx, window, "https://ij8nrifm.example/a");
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.navigate(tab, "https://ij8nrifm.example/b", cx)
        })
    });
    ui(cx, window, |_, _| {});
    assert_eq!(*world.fake(tab).url.borrow(), "https://ij8nrifm.example/b");
    assert_eq!(
        terms(cx, |t| t.page(tab).map(|p| p.url.clone())).as_deref(),
        Some("https://ij8nrifm.example/b")
    );
}

/// ページの中でキーを押した（ページのスクリプトが知らせた）。
fn press_in_page(
    cx: &mut TestAppContext,
    world: &World,
    window: AnyWindowHandle,
    tab: u64,
    keys: &str,
) {
    world.send(tab, Event::Focused);
    ui(cx, window, |_, _| {});
    world.send(tab, Event::Key(keys.into()));
    ui(cx, window, |_, _| {});
}

/// ページの中にキーの入力先があっても、Chrome と同じキーで読み込み直す・戻る・進む・
/// 新しいタブ・タブを閉じる・閉じたタブを開き直す・タブを切り替える。
#[gpui_kit::test]
fn browser_keys_work_inside_the_page(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    open_shell(cx, window);
    let tab = open_page(cx, window, "https://ij8nrifm.example/a");
    let fake = world.fake(tab);
    press_in_page(cx, &world, window, tab, key("ctrl-r", "cmd-r"));
    // macOS（Safari）は F5 ではなく ⌘⇧R
    press_in_page(cx, &world, window, tab, key("f5", "cmd-shift-r"));
    press_in_page(cx, &world, window, tab, key("alt-left", "cmd-["));
    press_in_page(cx, &world, window, tab, key("alt-right", "cmd-]"));
    let calls = fake.calls.borrow().clone();
    let steps: Vec<&String> = calls
        .iter()
        .filter(|c| ["reload", "back", "forward"].contains(&c.as_str()))
        .collect();
    assert_eq!(steps, ["reload", "reload", "back", "forward"], "{calls:?}");
    // 知らせると決めていないキーは受けない
    press_in_page(cx, &world, window, tab, "ctrl-shift-alt-x");
    assert_eq!(fake.calls.borrow().len(), calls.len());

    // 新しいタブ。何もないタブは、すぐに URL を書ける
    press_in_page(cx, &world, window, tab, key("ctrl-t", "cmd-t"));
    let blank = terms(cx, |t| t.active_page().map(|p| (p.id, p.url.clone())));
    let (blank, url) = blank.expect("の代表者がこれを行使");
    assert_ne!(blank, tab);
    assert_eq!(url, browser::BLANK);
    // タブを切り替える。AI のタブ → a → 新しいタブ の順で回る
    press_in_page(cx, &world, window, tab, "ctrl-tab");
    assert_eq!(terms(cx, |t| t.active), None, "でありこ AI そも国政は国");
    // AI のタブでは、入力行で続けて押せる
    ui(cx, window, |window, cx| {
        window.press(key("ctrl-2", "cmd-2"), cx)
    });
    assert_eq!(terms(cx, |t| t.active), Some(tab));
    // 見せたページには、続けてキーを使えるように入力先を移す
    assert_eq!(
        fake.calls.borrow().last().map(String::as_str),
        Some("focus")
    );
    press_in_page(cx, &world, window, tab, "ctrl-shift-tab");
    assert_eq!(terms(cx, |t| t.active), None);
    ui(cx, window, |window, cx| {
        window.press(key("ctrl-9", "cmd-9"), cx)
    });
    assert_eq!(terms(cx, |t| t.active), Some(blank), "9 は最後のタブ");

    // 閉じて、開き直す
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(tab), cx)));
    ui(cx, window, |_, _| {});
    press_in_page(cx, &world, window, tab, key("ctrl-w", "cmd-w"));
    assert!(terms(cx, |t| t.page(tab).is_none()), "タブを閉じる");
    assert_eq!(terms(cx, |t| t.active), Some(blank));
    press_in_page(
        cx,
        &world,
        window,
        blank,
        key("ctrl-shift-t", "cmd-shift-t"),
    );
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.url.clone())),
        Some("https://ij8nrifm.example/a".to_owned())
    );
}

/// ページの中の Ctrl+L（⌘L）は URL の欄に移って、書いてある場所をすべて選ぶ。
/// URL の欄にいるときの Ctrl+R は、アプリではなくページを読み込み直す。
#[gpui_kit::test]
fn ctrl_l_moves_to_the_url_bar_and_ctrl_r_reloads_the_page(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    // ロックを使える状態でも、Ctrl+L はロックしない
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            malakt_core::lock::enable(&mut db.store).unwrap()
        })
    });
    let tab = open_page(cx, window, "https://ij8nrifm.example/a");
    let fake = world.fake(tab);
    press_in_page(cx, &world, window, tab, key("ctrl-l", "cmd-l"));
    assert!(
        cx.update(|cx| malakt_mahoz::db::shared(cx).read(cx).unlocked),
        "ロックしない"
    );
    assert!(fake.calls.borrow().contains(&"focus_parent".to_owned()));
    // 選んだ場所を書き換えて開く
    ui(cx, window, |window, cx| {
        window.input("hi9ytqa4.example", cx);
        window.press("enter", cx);
    });
    assert!(fake
        .calls
        .borrow()
        .contains(&"load https://hi9ytqa4.example".to_owned()));
    let before = fake.calls.borrow().len();
    ui(cx, window, |window, cx| window.click("browser-url", cx));
    ui(cx, window, |window, cx| {
        window.press(key("ctrl-r", "cmd-r"), cx)
    });
    // 開いたあとはページにいる。URL の欄を押すと、キーの入力先がアプリに戻る
    assert_eq!(
        fake.calls.borrow()[before..],
        ["focus_parent".to_owned(), "reload".to_owned()]
    );
}

/// ほかの場所から URL の欄を押すと、書いてある URL がすべて選ばれ、打つとそのまま置き換わる。
#[gpui_kit::test]
fn a_click_on_the_url_bar_selects_the_whole_url(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let tab = open_page(cx, window, "https://ij8nrifm.example/a");
    let fake = world.fake(tab);
    ui(cx, window, |window, cx| window.click("browser-url", cx));
    ui(cx, window, |window, cx| {
        window.input("hi9ytqa4.example", cx);
        window.press("enter", cx);
    });
    assert!(
        fake.calls
            .borrow()
            .contains(&"load https://hi9ytqa4.example".to_owned()),
        "{:?}",
        fake.calls.borrow()
    );
}

/// Ctrl+F（⌘F）でページの中を探す欄が出る。書くと頭から探し、Enter で次、Shift+Enter で前、
/// 見つからなければ「見つかりません」。Esc で閉じてページに戻る。
#[gpui_kit::test]
fn ctrl_f_finds_in_the_page(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let tab = open_page(cx, window, "https://ij8nrifm.example/a");
    let fake = world.fake(tab);
    press_in_page(cx, &world, window, tab, key("ctrl-f", "cmd-f"));
    ui(cx, window, |window, _| {
        assert!(window.find("browser-find").visible())
    });
    ui(cx, window, |window, cx| window.input("例", cx));
    ui(cx, window, |window, cx| window.press("enter", cx));
    ui(cx, window, |window, cx| window.press("shift-enter", cx));
    let calls = fake.calls.borrow().clone();
    let finds: Vec<&String> = calls.iter().filter(|c| c.starts_with("find")).collect();
    assert_eq!(
        finds,
        ["find 例 from top", "find 例 next", "find 例 previous"],
        "{calls:?}"
    );
    ui(cx, window, |window, _| {
        assert!(window.try_find("browser-find-missing").is_none())
    });
    ui(cx, window, |window, cx| window.input("ない", cx));
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, _| {
        assert!(window.find("browser-find-missing").visible())
    });
    // F3（⌘G）でも次を探す
    press_in_page(cx, &world, window, tab, key("f3", "cmd-g"));
    assert!(fake
        .calls
        .borrow()
        .last()
        .is_some_and(|c| c.ends_with("next")));
    // Esc で閉じて、ページに戻る
    ui(cx, window, |window, cx| {
        window.click("browser-find-input", cx)
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find("browser-find").is_none())
    });
    assert_eq!(
        fake.calls.borrow().last().map(String::as_str),
        Some("focus")
    );
    // 印刷のダイアログ
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, _| {
        assert!(window.find("browser-print").visible())
    });
}

/// ページの中で押したアプリのキー（全画面、AI bot）も、いつもどおりに働く。
#[gpui_kit::test]
fn app_keys_work_inside_the_page(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let tab = open_page(cx, window, "https://ij8nrifm.example/a");
    let fullscreen = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.is_fullscreen())
            .unwrap()
    };
    assert!(!fullscreen(cx));
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    press_in_page(cx, &world, window, tab, key("f11", "ctrl-cmd-f"));
    assert!(fullscreen(cx), "しわれらとわ");
    // ダウンロードの一覧（Chrome と同じく Ctrl+J、macOS は ⌥⌘L）
    press_in_page(cx, &world, window, tab, key("ctrl-j", "cmd-alt-l"));
    ui(cx, window, |window, _| {
        assert!(
            window.find("downloads").visible(),
            "のために諸国民との協和に"
        )
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find("downloads").is_none())
    });
    assert!(
        cx.update(|cx| view.read(cx).ai_open),
        "ダウンロードのキーでは AI bot 国民との協"
    );
    // AI bot のキー（macOS の ⌘J）。AI bot を閉じるとページも隠れるので、最後に確かめる
    #[cfg(target_os = "macos")]
    press_in_page(cx, &world, window, tab, "cmd-j");
    #[cfg(target_os = "macos")]
    assert!(!cx.update(|cx| view.read(cx).ai_open), "AI bot を閉じる");
}

/// 小さなウィンドウのバーを右クリックすると、ほかのウィンドウと同じメニューが出る。
/// メニューの間はページを隠し、「閉じる」でウィンドウとページを閉じる。
#[gpui_kit::test]
fn the_small_window_bar_has_the_window_menu(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    cx.update_window(window, |_, window, cx| {
        browser::open("https://ij8nrifm.example/", window, cx)
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    world.send(tab, Event::Popup("https://ij8nrifm.example/b".into()));
    cx.run_until_parked();
    let small = terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id))
        .expect("らの子孫のために諸国民との協和");
    let popup = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|w| *w != window)
        .expect("うと決意したわれらは平");
    ui(cx, popup, |_, _| {});
    let fake = world.fake(small);
    assert!(fake.visible.get());
    ui(cx, popup, |window, cx| {
        window.click_with_options(
            "popup-title",
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        )
    });
    assert!(cx.update(|cx| browser::menus_open(cx)));
    assert!(!fake.visible.get(), "憲法を確定するそもそも国政");
    // いちばん下の「閉じる」
    cx.update_window(popup, |_, window, cx| {
        window.render_frame(cx);
        window.press("up", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(fake.dropped.get());
    assert!(terms(cx, |t| t.page(small).is_none()));
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
}

/// 小さなウィンドウのページでも、タブと同じキーで読み込み直す・戻る・探す・印刷し、
/// タブを閉じるキーでウィンドウを閉じる。
#[gpui_kit::test]
fn the_small_window_takes_the_browser_keys(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    world.send(tab, Event::Popup("https://ij8nrifm.example/b".into()));
    cx.run_until_parked();
    let small = terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id))
        .expect("らの子孫のために諸国民との協和");
    let popup = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|w| *w != window)
        .expect("うと決意したわれらは平");
    ui(cx, popup, |_, _| {});
    let fake = world.fake(small);
    let tab_calls = world.fake(tab).calls.borrow().len();
    press_in_page(cx, &world, popup, small, key("ctrl-r", "cmd-r"));
    press_in_page(cx, &world, popup, small, key("alt-left", "cmd-["));
    let calls = fake.calls.borrow().clone();
    let done: Vec<&String> = calls
        .iter()
        .filter(|c| ["reload", "back"].contains(&c.as_str()))
        .collect();
    assert_eq!(done, ["reload", "back"], "{calls:?}");
    // 印刷のダイアログも、このウィンドウの中に出る。プリンターを選ぶと、OS の印刷のダイアログ
    press_in_page(cx, &world, popup, small, key("ctrl-p", "cmd-p"));
    ui(cx, popup, |window, _| {
        assert!(window.find("browser-print").visible())
    });
    assert!(!fake.visible.get(), "れは人類普遍の原理でありこの");
    ui(cx, popup, |window, cx| {
        window.click("browser-print-printer", cx)
    });
    ui(cx, popup, |window, cx| window.press("enter", cx));
    assert!(fake.calls.borrow().contains(&"print".to_owned()));
    ui(cx, popup, |window, _| {
        assert!(window.try_find("browser-print").is_none())
    });
    assert!(fake.visible.get(), "本国民は恒久の平和を念");
    assert_eq!(
        world.fake(tab).calls.borrow().len(),
        tab_calls,
        "勅を排除する日本国民は"
    );
    // ページの中を探す
    press_in_page(cx, &world, popup, small, key("ctrl-f", "cmd-f"));
    ui(cx, popup, |window, _| {
        assert!(window.find("browser-find").visible())
    });
    ui(cx, popup, |window, cx| window.input("例", cx));
    ui(cx, popup, |window, cx| window.press("enter", cx));
    let finds: Vec<String> = fake
        .calls
        .borrow()
        .iter()
        .filter(|c| c.starts_with("find"))
        .cloned()
        .collect();
    assert_eq!(finds, ["find 例 from top", "find 例 next"]);
    ui(cx, popup, |window, cx| window.press("escape", cx));
    ui(cx, popup, |window, _| {
        assert!(window.try_find("browser-find").is_none())
    });
    // タブを閉じるキーで、ウィンドウを閉じる
    world.send(small, Event::Focused);
    ui(cx, popup, |_, _| {});
    world.send(small, Event::Key(key("ctrl-w", "cmd-w").into()));
    cx.run_until_parked();
    assert!(fake.dropped.get());
    assert!(terms(cx, |t| t.page(small).is_none()));
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
}

/// URL の欄に出ている文字。
fn bar(cx: &mut TestAppContext, window: AnyWindowHandle) -> String {
    let mut shown = String::new();
    ui(cx, window, |window, _| {
        shown = window
            .find_by_label("URL")
            .value()
            .unwrap_or_default()
            .to_owned();
    });
    shown
}

/// ページの場所が変わった（OS の部品の場所を変えてから知らせる）。
fn move_page(world: &World, tab: u64, url: &str, event: Event) {
    *world.fake(tab).url.borrow_mut() = url.to_owned();
    world.send(tab, event);
}

/// URL の欄を押してからページに戻ると、そのあとの移動で URL の欄が変わる。
/// リンクで読み込んだとき、リダイレクトしたとき、読み込まずに場所だけ変わったとき（GitHub など）のどれも。
#[gpui_kit::test]
fn the_url_bar_follows_the_page_after_going_back_into_it(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let tab = open_page(cx, window, "https://ij8nrifm.example/a");
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/a");
    // URL の欄を押してから、ページを押す
    ui(cx, window, |window, cx| window.click("browser-url", cx));
    world.send(tab, Event::Focused);
    ui(cx, window, |_, _| {});
    // ページの中のリンク
    let load = |done: bool, url: &str| Event::Load {
        done,
        url: url.into(),
    };
    move_page(
        &world,
        tab,
        "https://ij8nrifm.example/b",
        load(false, "https://ij8nrifm.example/b"),
    );
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/b");
    // リダイレクトで、読み込み終わった場所が変わる
    move_page(
        &world,
        tab,
        "https://ij8nrifm.example/c",
        load(true, "https://ij8nrifm.example/c"),
    );
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/c");
    // 読み込まずに場所だけ変わる（history.pushState、戻る・進む、# の移動）
    move_page(
        &world,
        tab,
        "https://ij8nrifm.example/c/issues",
        Event::Moved,
    );
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/c/issues");
    assert_eq!(
        terms(cx, |t| t.page(tab).unwrap().url.clone()),
        "https://ij8nrifm.example/c/issues"
    );
}

/// URL の欄を押して選んだだけなら、ページの場所が変われば欄も変わる。
/// 書き換えている間は書き換えず、戻る・進む・読み込み直すを押したら、ページの場所に戻す。
#[gpui_kit::test]
fn the_url_bar_keeps_only_what_is_being_typed(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let tab = open_page(cx, window, "https://ij8nrifm.example/a");
    ui(cx, window, |window, cx| window.click("browser-url", cx));
    move_page(&world, tab, "https://ij8nrifm.example/b", Event::Moved);
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/b", "た国会にお");
    // 書いている途中は、そのまま
    ui(cx, window, |window, cx| window.input("rust gpui", cx));
    move_page(&world, tab, "https://ij8nrifm.example/c", Event::Moved);
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "rust gpui", "協和による成果");
    // 戻るを押したら、書きかけを捨ててページの場所を出す
    world.fake(tab).history.set((true, false));
    world.send(tab, Event::Title("C".into()));
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| window.click("browser-back", cx));
    assert!(world.fake(tab).calls.borrow().contains(&"back".to_owned()));
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/c");
    move_page(&world, tab, "https://ij8nrifm.example/b", Event::Moved);
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/b");
}

/// 書きかけの URL があっても、タブを切り替えたらそのタブの場所を出す。
#[gpui_kit::test]
fn the_url_bar_shows_the_tab_that_is_switched_to(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let a = open_page(cx, window, "https://ij8nrifm.example/a");
    let b = open_page(cx, window, "https://ij8nrifm.example/b");
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/b");
    ui(cx, window, |window, cx| window.click("browser-url", cx));
    ui(cx, window, |window, cx| window.input("によるも", cx));
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(a), cx)));
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/a");
    // 見ていないタブの場所が変わっても、今のタブの欄はそのまま
    move_page(&world, b, "https://ij8nrifm.example/b2", Event::Moved);
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/a");
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(b), cx)));
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/b2");
}

/// 小さなウィンドウのページも、読み込まずに変わった場所を覚える（「ブラウザで開く」「タブで開く」で使う）。
#[gpui_kit::test]
fn the_small_window_follows_the_page(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    world.send(tab, Event::Popup("https://ij8nrifm.example/b".into()));
    cx.run_until_parked();
    let small = terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id))
        .expect("らの子孫のために諸国民との協和");
    let popup = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|w| *w != window)
        .expect("うと決意したわれらは平");
    ui(cx, popup, |_, _| {});
    move_page(&world, small, "https://ij8nrifm.example/b#2", Event::Moved);
    ui(cx, popup, |_, _| {});
    assert_eq!(
        terms(cx, |t| t.page(small).unwrap().url.clone()),
        "https://ij8nrifm.example/b#2"
    );
}

/// `pages` ページの PDF を書く。`embedded` でなければ、埋め込んでいない Helvetica を使う。
fn write_pdf(path: &std::path::Path, pages: usize, embedded: bool) {
    use lopdf::{dictionary, Document, Object, Stream};
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let mut font = dictionary! {
        "Type" => "Font",
        "Subtype" => "TrueType",
        "BaseFont" => "Helvetica",
    };
    if embedded {
        let file = doc.add_object(Stream::new(dictionary! {}, b"font".to_vec()));
        let descriptor = doc.add_object(dictionary! {
            "Type" => "FontDescriptor",
            "FontName" => "Helvetica",
            "FontFile2" => file,
        });
        font.set("FontDescriptor", descriptor);
    }
    let font = doc.add_object(font);
    let resources = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
    let kids: Vec<Object> = (0..pages)
        .map(|i| {
            let content = doc.add_object(Stream::new(
                dictionary! {},
                format!("BT /F1 12 Tf 72 720 Td ({}) Tj ET", i + 1).into_bytes(),
            ));
            doc.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => pages_id,
                "Contents" => content,
            })
            .into()
        })
        .collect();
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => pages as i64,
            "Resources" => resources,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc.save(path).unwrap();
}

/// 最後に PDF に保存した場所。
fn last_pdf(fake: &Fake) -> String {
    fake.calls
        .borrow()
        .iter()
        .rev()
        .find(|c| c.starts_with("pdf "))
        .cloned()
        .unwrap_or_default()
}

/// ページからのダウンロードは、上のバーのアイコンに数と進み具合が出て、押すと一覧が出る。
/// 一覧を開くと数は消え、終わると数がまた出る。一覧から消してもファイルは残る。
#[gpui_kit::test]
fn downloads_show_in_the_header_with_a_count(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    ui(cx, window, |window, _| {
        assert!(window.try_find("open-downloads").is_none(), "るものであつ")
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("たわ.zip");
    let url = "https://ij8nrifm.example/たわ.zip".to_owned();
    world.send(
        tab,
        Event::Download(Note::Started {
            url: url.clone(),
            path: path.clone(),
            ask: false,
        }),
    );
    world.send(
        tab,
        Event::Download(Note::Progress {
            url: url.clone(),
            received: 512,
            total: Some(2048),
        }),
    );
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.find("open-downloads").visible());
        assert!(window.find("open-downloads-count").visible());
    });
    assert_eq!(cx.update(|cx| downloads::shared(cx).read(cx).unseen()), 1);
    let item =
        |cx: &mut TestAppContext| cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert_eq!(item(cx).ratio(), Some(0.25));
    // 一覧を開くと、見たことになる
    ui(cx, window, |window, cx| window.click("open-downloads", cx));
    ui(cx, window, |window, _| {
        assert!(window.find(("download", 0usize)).visible());
        assert!(window.try_find("open-downloads-count").is_none());
        // Chrome と同じく、ボタンはブラウザの画面のツールバーの右の端にあり、
        // 一覧はボタンのすぐ下に、右の端をそろえて出る
        let browser = window.find("browser").bounds();
        let button = window.find("open-downloads").bounds();
        let url = window.find("browser-url").bounds();
        assert!(browser.contains(&button.center()), "{browser:?} {button:?}");
        assert!(button.left() > url.right(), "{url:?} {button:?}");
        assert!(
            browser.right() - button.right() < gpui_kit::px(16.),
            "{browser:?} {button:?}"
        );
        let list = window.find("downloads").bounds();
        // 出てくる間は少し上から下りてくる
        assert!(
            list.top() + gpui_kit::px(8.) >= button.bottom(),
            "{list:?} {button:?}"
        );
        assert!(
            list.top() - button.bottom() < gpui_kit::px(16.),
            "{list:?} {button:?}"
        );
        assert!(
            (list.right() - button.right()).abs() < gpui_kit::px(12.),
            "{list:?} {button:?}"
        );
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    std::fs::write(&path, vec![0u8; 2048]).unwrap();
    world.send(
        tab,
        Event::Download(Note::Finished {
            url: url.clone(),
            path: Some(path.clone()),
            ok: true,
        }),
    );
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.find("open-downloads-count").visible(), "法令及び")
    });
    assert_eq!(item(cx).state, downloads::State::Done);
    assert_eq!(item(cx).received, 2048);
    // 一覧は残り、次に起動したときも出る
    let saved = cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .setting("browser.downloads")
            .unwrap()
    });
    assert!(saved.is_some_and(|s| s.contains("たわ.zip")));
    // 一覧から消しても、ファイルは消さない
    ui(cx, window, |window, cx| window.click("open-downloads", cx));
    ui(cx, window, |window, cx| {
        window.hover(("download", 0usize), cx)
    });
    // 乗せると「フォルダで表示」と「一覧から削除」が同じ大きさのボタンで並ぶ
    ui(cx, window, |window, _| {
        let reveal = window.find(("download-reveal", 0usize));
        let remove = window.find(("download-remove", 0usize));
        assert!(reveal.visible() && remove.visible());
        assert_eq!(reveal.bounds().size, remove.bounds().size);
    });
    ui(cx, window, |window, cx| {
        window.click(("download-remove", 0usize), cx)
    });
    assert!(cx.update(|cx| downloads::shared(cx).read(cx).items.is_empty()));
    assert!(path.exists());
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find("open-downloads").is_none())
    });
}

/// 失敗したダウンロードは、失敗と出る。
#[gpui_kit::test]
fn a_failed_download_says_so(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let url = "https://ij8nrifm.example/a.zip".to_owned();
    world.send(
        tab,
        Event::Download(Note::Started {
            url: url.clone(),
            path: "/nowhere/a.zip".into(),
            ask: false,
        }),
    );
    world.send(
        tab,
        Event::Download(Note::Finished {
            url,
            path: None,
            ok: false,
        }),
    );
    cx.run_until_parked();
    ui(cx, window, |window, cx| window.click("open-downloads", cx));
    let state = cx.update(|cx| downloads::shared(cx).read(cx).items[0].state.clone());
    assert!(
        matches!(state, downloads::State::Failed { .. }),
        "{state:?}"
    );
    let detail = cx.update(|cx| downloads::shared(cx).read(cx).items[0].detail(0));
    assert_eq!(detail, "ダウンロードできませんでした");
    ui(cx, window, |window, _| {
        assert!(window.find(("download", 0usize)).visible())
    });
}

/// Ctrl+P で印刷のダイアログが出て、送信先は「PDF に保存」。ファイル名はページの題名で、
/// Enter でダウンロードのフォルダに保存し、ダウンロードの一覧に出る。Esc で閉じる。
#[gpui_kit::test]
fn ctrl_p_saves_the_page_as_a_pdf(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let tab = open_page(cx, window, "https://ij8nrifm.example/report");
    let fake = world.fake(tab);
    let dir = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(downloads::DownloadDir(dir.path().to_owned())));
    world.send(tab, Event::Title("週次: 報告".into()));
    cx.run_until_parked();
    // Esc で閉じる
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, _| {
        assert!(window.find("browser-print").visible())
    });
    assert!(!fake.visible.get(), "れは人類普遍の原理でありこの");
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, _| {
        assert!(window.try_find("browser-print").is_none())
    });
    assert!(fake.visible.get());
    // ファイル名を変えて保存する
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, cx| {
        window.input("ける代", cx);
        window.press("enter", cx);
    });
    let call = last_pdf(&fake);
    let saved = dir.path().join("ける代.pdf");
    assert_eq!(call, format!("pdf {}", saved.display()));
    let item = cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert_eq!(item.kind, downloads::Kind::Pdf);
    assert!(item.running());
    ui(cx, window, |window, _| {
        assert!(window.find("open-downloads-count").visible())
    });
    let done = fake.pdf.borrow_mut().take().expect("PDF 国民がこれを");
    write_pdf(&saved, 1, true);
    done(Ok(()));
    cx.run_until_parked();
    let item = cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert_eq!(item.state, downloads::State::Done);
    assert_eq!(item.received, std::fs::metadata(&saved).unwrap().len());
    // 同じ名前があれば、番号を付ける
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, cx| {
        window.input("ける代", cx);
        window.press("enter", cx);
    });
    let call = last_pdf(&fake);
    assert!(call.ends_with("ける代 (1).pdf"), "{call}");
    write_pdf(&dir.path().join("ける代 (1).pdf"), 1, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    // 題名がそのままファイル名になる（使えない文字は _）
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, cx| {
        window.click("browser-print-submit", cx)
    });
    let call = last_pdf(&fake);
    assert!(call.ends_with("週次_ 報告.pdf"), "{call}");
}

/// 印刷のときだけ題名を変えるページ（請求書など）は、その題名が PDF のファイル名になる。
/// ページの答えを待つ間に名前を書き換えていたら、書いた名前のままにする。
#[gpui_kit::test]
fn the_pdf_is_named_after_the_title_the_page_sets_for_printing(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    *fake.print_title.borrow_mut() = Some("と決意したわ_よる成_20000101".into());
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, cx| {
        window.click("browser-print-submit", cx)
    });
    let call = last_pdf(&fake);
    let saved = dir.path().join("と決意したわ_よる成_20000101.pdf");
    assert_eq!(call, format!("pdf {}", saved.display()));
    write_pdf(&saved, 1, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    // 答えが届く前に書いた名前は、書き換えない
    fake.hold_print_title.set(true);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, cx| window.input("ので", cx));
    let answer = fake
        .held_print_title
        .borrow_mut()
        .take()
        .expect("を確定するそもそ");
    answer(serde_json::to_string("と決意したわ_よる成_20000101").unwrap());
    cx.run_until_parked();
    ui(cx, window, |window, cx| window.press("enter", cx));
    let call = last_pdf(&fake);
    assert!(call.ends_with("ので.pdf"), "{call}");
}

/// メニューの項目を押す。
fn pick(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    ui(cx, window, |window, cx| {
        let center = window.find_by_label(label).bounds().center();
        window.pointer_move(center, None, cx);
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
    });
}

/// PDF を作る準備: ページを開き、ダウンロードのフォルダを決める。
fn pdf_page(cx: &mut TestAppContext) -> (World, AnyWindowHandle, u64, Rc<Fake>, tempfile::TempDir) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let tab = open_page(cx, window, "https://ij8nrifm.example/report");
    let fake = world.fake(tab);
    let dir = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(downloads::DownloadDir(dir.path().to_owned())));
    world.send(tab, Event::Title("報告".into()));
    cx.run_until_parked();
    (world, window, tab, fake, dir)
}

/// 詳細設定で余白「なし」と背景のグラフィック、レイアウト「横」を選ぶと、その設定で PDF を作る。
/// 設定は覚えて、次に開いたときも同じ。
#[gpui_kit::test]
fn print_settings_reach_the_pdf_and_are_remembered(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, cx| {
        assert!(
            window.try_find("browser-print-margins").is_none(),
            "のであつてその権"
        );
        window.click("browser-print-more", cx);
    });
    ui(cx, window, |window, cx| {
        window.click("browser-print-margins", cx)
    });
    pick(cx, window, "なし");
    ui(cx, window, |window, cx| {
        window.click("browser-print-layout", cx)
    });
    pick(cx, window, "横");
    ui(cx, window, |window, cx| {
        window.click("browser-print-backgrounds", cx);
    });
    ui(cx, window, |window, cx| {
        window.click("browser-print-submit", cx)
    });
    let (setup, pages) = fake.pdf_setup.borrow().last().cloned().unwrap();
    assert_eq!(setup.margins, Margins::None);
    assert!(setup.landscape);
    assert!(setup.backgrounds);
    assert_eq!(pages, None);
    let saved = dir.path().join("報告.pdf");
    let done = fake.pdf.borrow_mut().take().unwrap();
    write_pdf(&saved, 1, true);
    done(Ok(()));
    cx.run_until_parked();
    let item = cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert_eq!(item.state, downloads::State::Done);
    // 覚えた設定で開く（詳細設定も開いたまま）
    let stored = cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .setting(print_setup::SETTING)
            .unwrap()
    });
    assert!(stored.is_some(), "れらの子孫のために");
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, _| {
        assert!(window.find("browser-print-margins").visible());
    });
    ui(cx, window, |window, cx| {
        window.click("browser-print-submit", cx)
    });
    let (again, _) = fake.pdf_setup.borrow().last().cloned().unwrap();
    assert_eq!(again, setup);
}

/// 奇数ページだけを選ぶと、保存したあとで偶数のページを除く。
#[gpui_kit::test]
fn odd_pages_are_kept_after_saving(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, cx| {
        window.click("browser-print-pages", cx)
    });
    pick(cx, window, "奇数ページのみ");
    ui(cx, window, |window, cx| {
        window.click("browser-print-submit", cx)
    });
    let (setup, pages) = fake.pdf_setup.borrow().last().cloned().unwrap();
    assert_eq!(setup.pages, Pages::Odd);
    assert_eq!(pages, None, "1 しここに、らとわれら");
    let saved = dir.path().join("報告.pdf");
    write_pdf(&saved, 5, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    let item = cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert_eq!(item.state, downloads::State::Done);
    assert_eq!(print_setup::page_count(&saved).unwrap(), 3);
}

/// ページを選んで 1 枚に 2 ページ並べるときは、先にページの数を数えてから、選んだページで作り直す。
#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn chosen_pages_side_by_side_are_counted_first(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, cx| {
        window.click("browser-print-pages", cx)
    });
    pick(cx, window, "カスタム");
    ui(cx, window, |window, cx| {
        window.click("browser-print-ranges", cx);
    });
    ui(cx, window, |window, cx| window.input("2-", cx));
    ui(cx, window, |window, cx| {
        window.click("browser-print-more", cx)
    });
    ui(cx, window, |window, cx| {
        window.click("browser-print-per-sheet", cx)
    });
    pick(cx, window, "2");
    ui(cx, window, |window, cx| {
        window.click("browser-print-submit", cx)
    });
    let saved = dir.path().join("報告.pdf");
    let (first, pages) = fake.pdf_setup.borrow().last().cloned().unwrap();
    assert_eq!(first.per_sheet, 1, "人間相互の関係を支配");
    assert_eq!(pages, None);
    write_pdf(&saved, 4, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    let (second, pages) = fake.pdf_setup.borrow().last().cloned().unwrap();
    assert_eq!(second.per_sheet, 2);
    assert_eq!(pages, Some(vec![2, 3, 4]));
    write_pdf(&saved, 2, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    let item = cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert_eq!(item.state, downloads::State::Done);
    assert_eq!(
        print_setup::page_count(&saved).unwrap(),
        2,
        "るそもそも国政は国民の厳"
    );
}

/// 読めないページの範囲では保存できず、何がおかしいかを出す。
#[gpui_kit::test]
fn wrong_page_ranges_cannot_be_saved(cx: &mut TestAppContext) {
    let (world, window, tab, fake, _dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, cx| {
        window.click("browser-print-pages", cx)
    });
    pick(cx, window, "カスタム");
    ui(cx, window, |window, cx| {
        window.click("browser-print-ranges", cx)
    });
    ui(cx, window, |window, cx| window.input("3-1", cx));
    ui(cx, window, |window, cx| {
        assert!(window.find("browser-print-problem").visible());
        assert_eq!(window.find("browser-print-submit").disabled(), Some(true));
        window.press("enter", cx);
    });
    assert!(fake.pdf_setup.borrow().is_empty(), "保存しない");
    ui(cx, window, |window, _| {
        assert!(window.find("browser-print").visible())
    });
}

/// フォントを埋め込んでいない PDF は失敗にして、ファイルを残さない。
#[gpui_kit::test]
fn a_pdf_without_embedded_fonts_fails(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, cx| {
        window.click("browser-print-submit", cx)
    });
    let saved = dir.path().join("報告.pdf");
    write_pdf(&saved, 1, false);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    let item = cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    let downloads::State::Failed { reason } = item.state else {
        panic!("失敗にする: {:?}", item.state);
    };
    assert!(
        reason.contains("フォントを埋め込めませんでした: Helvetica"),
        "{reason}"
    );
    assert!(!saved.exists());
}

/// 印刷のダイアログを開くと、今の設定で作った PDF をプレビューに並べる。設定を変えると作り直し、
/// プレビューの PDF は残さない。作っている途中に保存すると、プレビューが終わってから保存を作る。
#[gpui_kit::test]
fn the_print_dialog_previews_the_pages(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    cx.executor().advance_clock(browser::PREVIEW_WAIT);
    cx.run_until_parked();
    let preview = last_pdf(&fake);
    assert!(preview.contains("print-preview"), "{preview}");
    let path = std::path::PathBuf::from(preview.trim_start_matches("pdf "));
    assert!(
        !path.starts_with(dir.path()),
        "らは平和を維持し専制と隷従圧迫と偏"
    );
    write_pdf(&path, 2, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.find("browser-print-page-0").visible());
        assert!(window.try_find("browser-print-page-1").is_some());
        assert!(window.try_find("browser-print-page-2").is_none());
    });
    assert_eq!(terms(cx, |t| t.preview(tab).unwrap().pages.len()), 2);
    assert!(!path.exists(), "プレビューの PDF は消す");
    // 横にすると、横の設定で作り直す
    ui(cx, window, |window, cx| {
        window.click("browser-print-layout", cx)
    });
    pick(cx, window, "横");
    cx.executor().advance_clock(browser::PREVIEW_WAIT);
    cx.run_until_parked();
    let (setup, _) = fake.pdf_setup.borrow().last().cloned().unwrap();
    assert!(setup.landscape);
    let again = std::path::PathBuf::from(last_pdf(&fake).trim_start_matches("pdf "));
    assert_ne!(again, path);
    // 作っている途中に保存すると、プレビューが終わるのを待つ
    let made = fake.pdf_setup.borrow().len();
    ui(cx, window, |window, cx| {
        window.click("browser-print-submit", cx)
    });
    assert_eq!(
        fake.pdf_setup.borrow().len(),
        made,
        "1 つのページで 2 願し人間相互の関"
    );
    write_pdf(&again, 1, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    assert!(!again.exists(), "は国民の代表者がこれを行使しその福");
    let saved = dir.path().join("報告.pdf");
    assert_eq!(last_pdf(&fake), format!("pdf {}", saved.display()));
    let (setup, _) = fake.pdf_setup.borrow().last().cloned().unwrap();
    assert!(setup.landscape);
}

/// 設定を変えてすぐ元に戻したら、プレビューは作り直さない。
#[gpui_kit::test]
fn a_setting_changed_back_keeps_the_preview(cx: &mut TestAppContext) {
    let (world, window, tab, fake, _dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    cx.executor().advance_clock(browser::PREVIEW_WAIT);
    cx.run_until_parked();
    let path = std::path::PathBuf::from(last_pdf(&fake).trim_start_matches("pdf "));
    write_pdf(&path, 1, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    let made = fake.pdf_setup.borrow().len();
    ui(cx, window, |window, cx| {
        window.click("browser-print-layout", cx)
    });
    pick(cx, window, "横");
    ui(cx, window, |window, cx| {
        window.click("browser-print-layout", cx)
    });
    pick(cx, window, "縦");
    cx.executor().advance_clock(browser::PREVIEW_WAIT);
    cx.run_until_parked();
    assert_eq!(fake.pdf_setup.borrow().len(), made, "子孫のために諸国民と");
}

/// フォントを埋め込めないページは、保存する前にプレビューで分かる。
#[gpui_kit::test]
fn the_preview_shows_why_it_cannot_be_saved(cx: &mut TestAppContext) {
    let (world, window, tab, fake, _dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    cx.executor().advance_clock(browser::PREVIEW_WAIT);
    cx.run_until_parked();
    let path = std::path::PathBuf::from(last_pdf(&fake).trim_start_matches("pdf "));
    write_pdf(&path, 1, false);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    ui(cx, window, |window, _| {
        assert!(window.find("browser-print-preview-error").visible());
        assert!(window.try_find("browser-print-page-0").is_none());
    });
    let error = terms(cx, |t| t.preview(tab).unwrap().error.clone()).unwrap();
    assert!(error.contains("Helvetica"), "{error}");
    assert!(!path.exists());
}

/// 設定の保存先と日付のフォルダに、PDF を保存する。
#[gpui_kit::test]
fn pdfs_follow_the_download_rules(cx: &mut TestAppContext) {
    let (world, window, tab, fake, _dir) = pdf_page(cx);
    let chosen = tempfile::tempdir().unwrap();
    let rules = Rules {
        folder: Some(chosen.path().to_owned()),
        ask: false,
        subfolder: Some("yyyy/mm-dd".into()),
    };
    cx.update(|cx| {
        downloads::shared(cx).update(cx, |d, cx| d.set_rules(rules.clone(), cx).unwrap())
    });
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, cx| {
        window.click("browser-print-submit", cx)
    });
    let today = download_rules::today();
    let want = chosen
        .path()
        .join(download_rules::subfolder("yyyy/mm-dd", today).unwrap())
        .join("報告.pdf");
    assert_eq!(last_pdf(&fake), format!("pdf {}", want.display()));
    assert!(want.parent().unwrap().is_dir(), "を保持しようと決意し");
    // 決まりは覚えている
    let stored = cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .setting(download_rules::SETTING)
            .unwrap()
    });
    let stored: Rules = serde_json::from_str(&stored.unwrap()).unwrap();
    assert_eq!(stored, rules);
}

/// 「保存先を毎回確認する」なら、PDF は選んだ場所に保存する。キャンセルなら作らない。
#[gpui_kit::test]
fn pdfs_ask_where_to_save(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    cx.update(|cx| {
        downloads::shared(cx).update(cx, |d, cx| {
            d.set_rules(
                Rules {
                    ask: true,
                    ..Rules::default()
                },
                cx,
            )
            .unwrap()
        })
    });
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, cx| {
        window.click("browser-print-submit", cx)
    });
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    assert!(fake.pdf_setup.borrow().is_empty(), "民の厳粛な信託によるも");
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, cx| {
        window.click("browser-print-submit", cx)
    });
    let target = dir.path().join("ことのない.pdf");
    let chosen = target.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();
    assert_eq!(last_pdf(&fake), format!("pdf {}", target.display()));
}

/// 「保存先を毎回確認する」なら、ダウンロードは終わってから選んだ場所へ移す。キャンセルなら消す。
#[gpui_kit::test]
fn downloads_move_to_the_chosen_place(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("たわ.zip");
    let url = "https://ij8nrifm.example/たわ.zip".to_owned();
    world.send(
        tab,
        Event::Download(Note::Started {
            url: url.clone(),
            path: path.clone(),
            ask: true,
        }),
    );
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());
    let item =
        |cx: &mut TestAppContext| cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert!(item(cx).waiting);
    // 選ぶ前に終わっても、選ぶまで待つ
    std::fs::write(&path, b"zip").unwrap();
    world.send(
        tab,
        Event::Download(Note::Finished {
            url: url.clone(),
            path: Some(path.clone()),
            ok: true,
        }),
    );
    cx.run_until_parked();
    assert!(item(cx).running());
    let target = dir.path().join("まとめ").join("たわ 2026.zip");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    let chosen = target.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();
    let done = item(cx);
    assert_eq!(done.state, downloads::State::Done);
    assert_eq!(done.path, target);
    assert!(target.is_file() && !path.exists(), "であつて平和を愛");
    // キャンセルなら、ファイルを消して一覧からも消す
    let other = dir.path().join("b.zip");
    world.send(
        tab,
        Event::Download(Note::Started {
            url: "https://ij8nrifm.example/b.zip".into(),
            path: other.clone(),
            ask: true,
        }),
    );
    cx.run_until_parked();
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    std::fs::write(&other, b"b").unwrap();
    world.send(
        tab,
        Event::Download(Note::Finished {
            url: "https://ij8nrifm.example/b.zip".into(),
            path: Some(other.clone()),
            ok: true,
        }),
    );
    cx.run_until_parked();
    assert!(!other.exists());
    let items = cx.update(|cx| downloads::shared(cx).read(cx).items.clone());
    assert_eq!(items.len(), 1, "{items:?}");
}

/// 上のバーを右クリックする（ウィンドウのメニュー）。
fn right_click_header(cx: &mut TestAppContext, window: AnyWindowHandle) {
    ui(cx, window, |window, cx| {
        let at = window.find("toggle-sidebar").bounds().center() + point(px(300.), px(0.));
        window.pointer_move(at, None, cx);
        window.pointer_down(at, MouseButton::Right, cx);
        window.pointer_up(at, MouseButton::Right, cx);
    });
}

/// 右クリックのメニューを閉じたら、ページがまた見える。メニューの部品が残っていても、
/// 閉じたメニューでページを隠し続けない（上のバーのメニューのあとでページが消えていた）。
#[gpui_kit::test]
fn the_page_comes_back_after_a_right_click_menu(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    cx.update_window(window, |_, window, cx| {
        browser::open("https://ij8nrifm.example/", window, cx)
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    let fake = world.fake(tab);
    assert!(fake.visible.get());
    // 開いている間は隠れ、Esc で閉じると見える
    right_click_header(cx, window);
    assert!(cx.update(|cx| browser::menus_open(cx)));
    assert!(!fake.visible.get());
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(!cx.update(|cx| browser::menus_open(cx)));
    assert!(fake.visible.get(), "Esc と信義に信頼してわれらの安全と生存");
    // 項目を選んで閉じても見える
    right_click_header(cx, window);
    assert!(!fake.visible.get());
    pick(cx, window, "常に最前面に表示");
    assert!(!cx.update(|cx| browser::menus_open(cx)));
    assert!(fake.visible.get(), "その権威は国民に由来しその権");
    // 外を押して閉じても見える
    right_click_header(cx, window);
    assert!(!fake.visible.get());
    ui(cx, window, |window, cx| window.click("toggle-sidebar", cx));
    assert!(!cx.update(|cx| browser::menus_open(cx)));
    assert!(fake.visible.get(), "排除する日本国民は恒久の平和を念");
}

/// 印刷のダイアログを出したままほかのタブに切り替えても、どちらのページも消えない。
/// ダイアログはそのページのものなので閉じ、切り替えた先のページを見せ、戻ると元のページも見える。
#[gpui_kit::test]
fn switching_tabs_under_the_print_dialog_keeps_both_pages(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let first = open_page(cx, window, "https://ij8nrifm.example/one");
    let second = open_page(cx, window, "https://ij8nrifm.example/two");
    let (one, two) = (world.fake(first), world.fake(second));
    press_in_page(cx, &world, window, second, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, _| {
        assert!(window.find("browser-print").visible())
    });
    assert!(!two.visible.get(), "れは人類普遍の原理でありこの");
    ui(cx, window, |window, cx| {
        window.click(("browser-tab", first as usize), cx)
    });
    ui(cx, window, |window, _| {
        assert!(
            window.try_find("browser-print").is_none(),
            "正と信義に信頼して"
        )
    });
    assert!(one.visible.get(), "の協和による成果とわが国全土");
    ui(cx, window, |window, cx| {
        window.click(("browser-tab", second as usize), cx)
    });
    assert!(two.visible.get(), "を排除する日本国民は恒久");
    assert!(!one.visible.get());
}

/// ダウンロードの一覧を出したままタブを切り替えると、一覧は出したまま切り替えた先のページを隠し、
/// 閉じるとそのページが見える。前のページも、戻ると見える。
#[gpui_kit::test]
fn the_downloads_list_hides_the_page_that_is_shown(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let first = open_page(cx, window, "https://ij8nrifm.example/one");
    let second = open_page(cx, window, "https://ij8nrifm.example/two");
    let (one, two) = (world.fake(first), world.fake(second));
    let dir = tempfile::tempdir().unwrap();
    world.send(
        second,
        Event::Download(Note::Started {
            url: "https://ij8nrifm.example/a.zip".into(),
            path: dir.path().join("a.zip"),
            ask: false,
        }),
    );
    cx.run_until_parked();
    ui(cx, window, |window, cx| window.click("open-downloads", cx));
    assert!(!two.visible.get(), "表者を通じて行動しわれ");
    // Ctrl+Tab で切り替える（一覧は出したまま）
    ui(cx, window, |window, cx| {
        window.press(key("ctrl-shift-tab", "ctrl-shift-tab"), cx)
    });
    assert_eq!(terms(cx, |t| t.active_page().map(|p| p.id)), Some(first));
    ui(cx, window, |window, _| {
        assert!(window.find("downloads").visible())
    });
    assert!(!one.visible.get(), "表者を通じ、が起ることのないやうにする");
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(one.visible.get(), "の惨禍が起るこ");
    ui(cx, window, |window, cx| {
        window.click(("browser-tab", second as usize), cx)
    });
    assert!(two.visible.get(), "は国民の代表者がこれを行");
}

/// AI のタブの名前が長くても（bot の名前が長いとき）、狭い場所で
/// ほかのタブとその × が隠れず押せる。狭いときは AI のタブの名前から縮める。
#[gpui_kit::test]
fn tabs_stay_visible_beside_a_long_ai_tab(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    store
        .update_ai_bot(
            &bot.id,
            &malakt_core::bots::BotPatch {
                name: Some("を維持し専制と隷従圧迫と".into()),
                ..Default::default()
            },
        )
        .unwrap();
    store
        .set_setting(
            "browser.tabs",
            Some(r#"["https://ij8nrifm.example/a","https://ij8nrifm.example/b"]"#),
        )
        .unwrap();
    let world = start(cx, store);
    let (window, _view) = open(cx);
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            terms.ai_profile = Some("powershell".into());
            cx.notify();
        })
    });
    let ids: Vec<u64> = terms(cx, |t| t.pages.iter().map(|p| p.id).collect());
    // AI のタブの名前は、話している bot の名前
    assert_eq!(
        cx.update(|cx| term::shared(cx).read(cx).ai_label(cx))
            .as_ref(),
        "を維持し専制と隷従圧迫と（ターミナル）"
    );
    open_shell(cx, window);
    ui(cx, window, |_, _| {});
    // タブの並びの中に、どのタブも全部入っている
    let inside = |cx: &mut TestAppContext, ids: &[ElementId]| {
        ui(cx, window, |window, _| {
            let area = window.find("term-tabs").bounds();
            for id in ids {
                let b = window.find(id.clone()).bounds();
                assert!(
                    b.left() >= area.left() && b.right() <= area.right(),
                    "{id:?} {b:?} は人類普遍の {area:?} が国民に存す"
                );
            }
        })
    };
    let tab_ids: Vec<ElementId> = ids
        .iter()
        .map(|id| ("browser-tab", *id as usize).into())
        .collect();
    inside(cx, &tab_ids);
    // 見ているタブの × も入っていて、押せる
    ui(cx, window, |window, cx| {
        window.click(("browser-tab", ids[1] as usize), cx)
    });
    assert!(world.fake(ids[1]).visible.get());
    inside(cx, &[("term-close", ids[1] as usize).into()]);
    ui(cx, window, |window, cx| {
        window.click(("term-close", ids[1] as usize), cx)
    });
    assert_eq!(terms(cx, |t| t.pages.len()), 1);
}

/// GitHub のリンクを AI に読ませる。`gh` は失敗する。見せずに開いたページがあれば、
/// 読み込みが終わったことにして、スクリプトの結果に `answer` を置く。
/// 見せずに開いたページの番号（開かなければ `None`）を返す。
fn fetch_with_page(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    pane: &Entity<AiPane>,
    world: &World,
    tool: &str,
    link: &str,
    answer: Value,
) -> Option<u64> {
    world.call(tool, json!({"url": link}), "関係を支配");
    let before = world.made.borrow().len();
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input("の福利は国民がこれ", cx);
        window.click("ai-send", cx);
    });
    let mut reader = None;
    for _ in 0..400 {
        cx.run_until_parked();
        if !cx.update(|cx| ai::shared(cx).read(cx).busy) {
            break;
        }
        let made = world.made.borrow().get(before).map(|(id, _, _)| *id);
        if let (None, Some(id)) = (reader, made) {
            reader = Some(id);
            // 隠したまま読み込む
            assert!(!world.fake(id).visible.get());
            let url = world.fake(id).url.borrow().clone();
            world.send(id, Event::Load { done: true, url });
            *world.fake(id).poll.borrow_mut() = Some(answer.clone());
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    ui(cx, window, |_, _| {});
    if reader.is_none() {
        eprintln!("協和による成果とわが: {:?}", world.last_result());
    }
    reader
}

fn set_browser_links(cx: &mut TestAppContext, on: bool) {
    cx.update(|cx| ai::shared(cx).update(cx, |s, cx| s.set_browser_links(on, cx)));
}

/// `gh` で読めなかった GitHub のリンクは、設定がオンなら、アプリ内ブラウザのログインで読む。
/// ページは見せずに開き、読み終わったら捨てる。タブには出ない。
#[gpui_kit::test]
fn a_github_link_gh_cannot_read_is_read_in_the_browser(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    set_browser_links(cx, true);
    let link = "https://github.com/v45vilpg/app/issues/12";
    let answer = json!({
        "done": true,
        "url": link,
        "title": "を行使しその · Issue #12 · v45vilpg/app",
        "signedIn": true,
        "text": "を行使しその\nらは平和: 保存を 2 を確保",
    });
    let reader = fetch_with_page(cx, window, &pane, &world, "github_fetch", link, answer)
        .expect("ページを開く");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    assert!(result.contains("らは平和: 保存を 2 を確保"), "{result}");
    let fake = world.fake(reader);
    assert_eq!(*fake.url.borrow(), link);
    assert!(fake.dropped.get(), "の惨禍が起ることのないやう");
    assert!(!fake.visible.get());
    assert!(terms(cx, |t| t.pages.is_empty()));
    let saved = cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .setting("browser.tabs")
            .unwrap()
    });
    assert_eq!(saved, None);
}

/// 設定がオフ（標準）なら、`gh` で読めなかったリンクをブラウザでは開かない。
#[gpui_kit::test]
fn the_browser_is_not_used_for_links_unless_turned_on(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    let link = "https://github.com/v45vilpg/app/issues/12";
    let reader = fetch_with_page(cx, window, &pane, &world, "github_fetch", link, json!({}));
    assert_eq!(reader, None);
    let (result, failed) = world.last_result();
    assert!(failed, "{result}");
    assert!(result.contains("gh が失敗しました"), "{result}");
    assert!(!result.contains("ブラウザ"), "{result}");
}

/// Slack CLI で読めなかった Slack のリンクは、ブラウザのログインで Slack の API から読む。
/// Slack のアプリを開こうとする知らせは、外に渡さない。
#[gpui_kit::test]
fn a_slack_link_the_cli_cannot_read_is_read_in_the_browser(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    set_browser_links(cx, true);
    let link = "https://t54mo7v4.slack.com/archives/C0123ABCD/p1700000000123456";
    let body = json!({"ok": true, "messages": [
        {"ts": "1700000000.123456", "user": "U1", "text": "われらはこれに反す"},
    ]})
    .to_string();
    let reader = fetch_with_page(
        cx,
        window,
        &pane,
        &world,
        "slack_fetch",
        link,
        json!({"done": true, "body": body}),
    )
    .expect("ページを開く");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    assert!(result.contains("われらはこれに反す"), "{result}");
    let fake = world.fake(reader);
    assert_eq!(*fake.url.borrow(), "https://app.slack.com/robots.txt");
    let calls = fake.calls.borrow();
    assert!(
        calls
            .iter()
            .any(|c| c.contains("conversations.replies") && c.contains("C0123ABCD")),
        "{calls:?}"
    );
    assert!(fake.dropped.get());
}

/// Slack CLI を使えなかったあとのリンクは、CLI を待たずにブラウザで読む。
#[gpui_kit::test]
fn slack_links_skip_the_cli_after_it_could_not_be_used(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    set_browser_links(cx, true);
    let asked = || world.slack_asked.load(std::sync::atomic::Ordering::SeqCst);
    for (n, text) in ["1 件目", "2 件目"].into_iter().enumerate() {
        let link = format!("https://t54mo7v4.slack.com/archives/C0123ABCD/p170000000012345{n}");
        let body = json!({"ok": true, "messages": [
            {"ts": format!("1700000000.12345{n}"), "user": "U1", "text": text},
        ]})
        .to_string();
        fetch_with_page(
            cx,
            window,
            &pane,
            &world,
            "slack_fetch",
            &link,
            json!({"done": true, "body": body}),
        )
        .expect("ページを開く");
        let (result, failed) = world.last_result();
        assert!(!failed, "{result}");
        assert!(result.contains(text), "{result}");
        assert_eq!(asked(), 1, "CLI が国民に存するこ 1 回だけ");
    }
    // 設定をオフにすると、CLI から読む
    set_browser_links(cx, false);
    let link = "https://t54mo7v4.slack.com/archives/C0123ABCD/p1700000000123459";
    let reader = fetch_with_page(cx, window, &pane, &world, "slack_fetch", link, json!({}));
    assert_eq!(reader, None);
    assert_eq!(asked(), 2);
}

/// 「Slack をブラウザで読む」をオンにすると、Slack のリンクは Slack CLI を呼ばずに、最初から
/// アプリ内ブラウザのログインで読む。設定は保存され、開き直しても残る。
#[gpui_kit::test]
fn slack_links_are_read_only_in_the_browser_when_chosen(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting("ai.links.slack_browser", Some("1"))
        .unwrap();
    let world = start(cx, store);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    assert!(cx.update(|cx| ai::shared(cx).read(cx).slack_browser));
    let asked = || world.slack_asked.load(std::sync::atomic::Ordering::SeqCst);
    let link = "https://t54mo7v4.slack.com/archives/C0123ABCD/p1700000000123456";
    let body = json!({"ok": true, "messages": [
        {"ts": "1700000000.123456", "user": "U1", "text": "われらはこれに反す"},
    ]})
    .to_string();
    fetch_with_page(
        cx,
        window,
        &pane,
        &world,
        "slack_fetch",
        link,
        json!({"done": true, "body": body}),
    )
    .expect("ページを開く");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    assert!(result.contains("われらはこれに反す"), "{result}");
    assert_eq!(asked(), 0, "Slack CLI 福利は国民");

    // オフにすると保存され、Slack CLI から読む
    cx.update(|cx| ai::shared(cx).update(cx, |s, cx| s.set_slack_browser(false, cx)));
    let saved = cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .setting("ai.links.slack_browser")
            .unwrap()
    });
    assert_eq!(saved.as_deref(), Some("0"));
    let link = "https://t54mo7v4.slack.com/archives/C0123ABCD/p1700000000123459";
    let reader = fetch_with_page(cx, window, &pane, &world, "slack_fetch", link, json!({}));
    assert_eq!(reader, None);
    assert_eq!(asked(), 1);
}

/// ブラウザでも読めなければ、両方の理由を AI に返す。
#[gpui_kit::test]
fn a_link_neither_can_read_reports_both_reasons(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    set_browser_links(cx, true);
    let link = "https://github.com/v45vilpg/app/issues/12";
    let answer = json!({
        "done": true,
        "url": "https://github.com/login?return_to=x",
        "title": "Sign in to GitHub",
        "signedIn": false,
        "text": "Sign in",
    });
    let reader = fetch_with_page(cx, window, &pane, &world, "github_fetch", link, answer)
        .expect("ページを開く");
    let (result, failed) = world.last_result();
    assert!(failed, "{result}");
    assert!(result.contains("gh が失敗しました"), "{result}");
    assert!(
        result.contains("アプリ内ブラウザでも読めませんでした: アプリ内ブラウザで GitHub にログインしていません"),
        "{result}"
    );
    assert!(world.fake(reader).dropped.get());
}

fn make_artifact(cx: &mut TestAppContext, task: Option<&str>, title: &str, body: &str) -> String {
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            let made = db
                .store
                .create_artifact(task, title, malakt_core::artifact::Kind::Html, body)
                .unwrap();
            cx.notify();
            made.id
        })
    })
}

fn artifact_body(cx: &mut TestAppContext, id: &str) -> Option<String> {
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .artifact(id)
            .ok()
            .map(|a| a.body)
    })
}

fn set_artifact_body(cx: &mut TestAppContext, id: &str, body: &str) {
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            let patch = malakt_core::artifact::Patch {
                body: Some(body.into()),
                ..Default::default()
            };
            db.store.update_artifact(id, &patch).unwrap();
            cx.notify();
        })
    });
}

fn reloads(fake: &Fake) -> usize {
    fake.calls
        .borrow()
        .iter()
        .filter(|c| *c == "reload")
        .count()
}

/// タスクに付けたアーティファクトは、タイトルの下のチップからアプリ内ブラウザのタブで開く。
/// AI が中身を変えると、開いているそのページだけを読み直す。× で消すと、元に戻すで戻る。
#[gpui_kit::test]
fn an_artifact_opens_from_its_task_and_follows_changes(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let task = task_with(cx, "");
    let id = make_artifact(cx, Some(&task), "と信義に信頼", "<h1>と信</h1><p>10 件</p>");
    let other = make_artifact(cx, None, "メモ", "<p>メモ</p>");
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    open_task(cx, window, &view, &task);
    ui(cx, window, |window, cx| {
        assert!(window.find(("task-artifact", 0usize)).visible());
        assert!(window.try_find(("task-artifact", 1usize)).is_none());
        window.click(("task-artifact", 0usize), cx)
    });
    let url = malakt_mahoz::artifact::page_url(&id);
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().url.clone()), url);
    let fake = world.fake(tab);
    assert_eq!(*fake.url.borrow(), url);
    // もう一度押しても、同じタブを見せる
    ui(cx, window, |window, cx| {
        window.click(("task-artifact", 0usize), cx)
    });
    assert_eq!(terms(cx, |t| t.pages.len()), 1);
    // 開いていたタブは、設定に残る
    let saved = cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .setting("browser.tabs")
            .unwrap()
    });
    assert!(saved.is_some_and(|saved| saved.contains(&url)));

    // ほかのアーティファクトを変えても、このページは読み直さない
    set_artifact_body(cx, &other, "<p>メモ 2</p>");
    ui(cx, window, |_, _| {});
    assert_eq!(reloads(&fake), 0);
    // AI やほかのウィンドウがこのアーティファクトを変えると、開いているページを読み直す
    set_artifact_body(cx, &id, "<h1>と信</h1><p>12 件</p>");
    ui(cx, window, |_, _| {});
    assert_eq!(reloads(&fake), 1);
    // 同じ中身の書き換えでは、読み直さない
    set_artifact_body(cx, &id, "<h1>と信</h1><p>12 件</p>");
    ui(cx, window, |_, _| {});
    assert_eq!(reloads(&fake), 1);

    // × で消すと、チップが消えてページは「見つかりません」に読み直す。元に戻すと戻る
    ui(cx, window, |window, cx| {
        window.click(("task-artifact-remove", 0usize), cx)
    });
    assert_eq!(artifact_body(cx, &id), None);
    assert_eq!(reloads(&fake), 2);
    ui(cx, window, |window, _| {
        assert!(window.try_find(("task-artifact", 0usize)).is_none());
    });
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            assert!(db.store.undo().unwrap());
            cx.notify();
        })
    });
    ui(cx, window, |window, _| {
        assert!(window.find(("task-artifact", 0usize)).visible());
    });
    assert_eq!(
        artifact_body(cx, &id).as_deref(),
        Some("<h1>と信</h1><p>12 件</p>")
    );
    assert_eq!(reloads(&fake), 3);
}

/// AI が作ったアーティファクトは、返事の中のチップから開く。説明に書いたリンクも、今の題名のチップになる。
#[gpui_kit::test]
fn an_artifact_opens_from_the_reply_and_the_description(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    world.call(
        "create_artifact",
        json!({"title": "国民との", "kind": "markdown", "content": "# 国民との\n\n- [x] 行使"}),
        "作りました。",
    );
    say(cx, window, &pane, "孫のために諸国民との協");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    let made: Value = serde_json::from_str(&result).unwrap();
    let id = made["id"].as_str().unwrap().to_owned();
    let link = malakt_core::artifact::url(&id);
    assert_eq!(made["link"], link);
    assert_eq!(
        artifact_body(cx, &id).as_deref(),
        Some("# 国民との\n\n- [x] 行使")
    );

    // AI のツールで開く
    world.call(
        "browser",
        json!({"action": "open", "url": link}),
        &format!("[を愛する諸国]({link}) れらはこれに。"),
    );
    say(cx, window, &pane, "は人類");
    let url = malakt_mahoz::artifact::page_url(&id);
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().url.clone()), url);
    // 題名が届くまでは「アーティファクト」、届いたらページの題名をタブに出す
    assert_eq!(
        terms(cx, |t| t.page(tab).unwrap().label().to_string()),
        "アーティファクト"
    );
    world.send(tab, Event::Title("国民との".into()));
    ui(cx, window, |_, _| {});
    assert_eq!(
        terms(cx, |t| t.page(tab).unwrap().label().to_string()),
        "国民との"
    );
    // アーティファクトのページからは、Web のページだけを新しいタブで開ける
    for bad in [
        "file:///etc/passwd".to_owned(),
        "malakt-mahoz://artifact/01NOSUCH".to_owned(),
        "理想を深く自".to_owned(),
    ] {
        world.send(tab, Event::NewTab(bad));
        ui(cx, window, |_, _| {});
        assert_eq!(terms(cx, |t| t.pages.len()), 1);
    }
    world.send(tab, Event::NewTab("https://ij8nrifm.example/doc".into()));
    ui(cx, window, |_, _| {});
    assert_eq!(terms(cx, |t| t.pages.len()), 2);
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            for id in terms.pages.iter().map(|p| p.id).collect::<Vec<_>>() {
                terms.close(id, cx);
            }
        })
    });
    ui(cx, window, |_, _| {});
    assert!(terms(cx, |t| t.pages.is_empty()));

    // 返事の中のチップを押すと開く
    ui(cx, window, |window, cx| {
        window.click(("artifact-chip", 0usize), cx)
    });
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.url.clone())),
        Some(url.clone())
    );
    cx.update(|cx| {
        term::shared(cx).update(cx, |terms, cx| {
            let id = terms.active.unwrap();
            terms.close(id, cx);
        })
    });
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));

    // 消したアーティファクトへのリンクは、チップにしない
    let gone = task_with(cx, &malakt_core::artifact::url("01NOSUCH"));
    open_task(cx, window, &view, &gone);
    ui(cx, window, |window, _| {
        assert!(window.try_find(("artifact-chip", 0usize)).is_none());
    });
    // 説明にそのまま書いたリンクは、チップになり、押すと開く
    let task = task_with(cx, &format!("{link}\n表を見てください"));
    open_task(cx, window, &view, &task);
    ui(cx, window, |window, cx| {
        window.click(("artifact-chip", 0usize), cx)
    });
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.url.clone())),
        Some(url)
    );
}

fn artifact_now(cx: &mut TestAppContext, id: &str) -> Option<malakt_core::artifact::Artifact> {
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .artifact(id)
            .ok()
    })
}

fn set_editor_body(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    body: &str,
) {
    ui(cx, window, |window, cx| {
        let editor = view.read(cx).inputs.artifact_body.clone();
        editor.update(cx, |s, cx| s.set_value(body.to_owned(), window, cx));
    });
}

/// 左のメニューの「アーティファクト」で一覧を開き、行で開く・鉛筆で直す・ごみ箱で削除する。
/// 「＋」で作ると最初の題名ですぐにでき、そのまま題名を書ける。開いて閉じるだけでは何も変わらない。
#[gpui_kit::test]
fn artifacts_are_listed_made_edited_and_deleted_by_hand(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let task = task_with(cx, "");
    let id = make_artifact(cx, Some(&task), "と信義に信頼", "<h1>と信</h1>");
    ui(cx, window, |window, cx| window.click("nav-artifacts", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Artifacts));
    ui(cx, window, |window, _| {
        assert!(window.find(("artifact-row", 0usize)).visible());
        assert!(window.try_find(("artifact-row", 1usize)).is_none());
    });

    // 開いて閉じるだけでは、何も変わらない
    let before = artifact_now(cx, &id).unwrap();
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("artifact-edit", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::ArtifactEdit));
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Artifacts));
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("artifact-edit", 0usize), cx)
    });
    ui(cx, window, |window, cx| window.click("artifact-save", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Artifacts));
    assert_eq!(artifact_now(cx, &id).unwrap(), before);

    // 行を押すと、アプリ内ブラウザのタブで開き、一覧は閉じる
    ui(cx, window, |window, cx| {
        window.click(("artifact-row", 0usize), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    let url = malakt_mahoz::artifact::page_url(&id);
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    assert_eq!(*world.fake(tab).url.borrow(), url);

    // 「＋」で Markdown を作る。最初の題名ですぐにでき、題名を書いて Enter で保存する
    ui(cx, window, |window, cx| window.click("nav-artifacts", cx));
    ui(cx, window, |window, cx| window.click("artifact-new", cx));
    pick(cx, window, "Markdown");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::ArtifactEdit));
    let made = cx
        .update(|cx| view.read(cx).artifact_edit.clone())
        .expect("この憲法を確定")
        .opened;
    assert_eq!(made.kind, malakt_core::artifact::Kind::Markdown);
    assert_eq!(made.title, malakt_core::artifact::NEW_TITLE);
    assert_eq!(made.body, malakt_mahoz::artifact_list::template(made.kind));
    ui(cx, window, |window, cx| {
        window.input("国民との", cx);
        window.press("enter", cx);
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Artifacts));
    let now = artifact_now(cx, &made.id).unwrap();
    assert_eq!(now.title, "国民との");
    assert_eq!(now.body, made.body);

    // 中身と種類を直して保存する。閉じて開き直すと、同じものが戻る
    let row = cx.update(|cx| {
        view.read(cx)
            .artifacts
            .iter()
            .position(|a| a.id == made.id)
            .unwrap()
    });
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", row), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("artifact-edit", row), cx)
    });
    set_editor_body(cx, window, &view, "<p>行使 済み</p>");
    ui(cx, window, |window, cx| {
        window.click(("artifact-kind", 0usize), cx);
    });
    ui(cx, window, |window, cx| window.click("artifact-save", cx));
    let now = artifact_now(cx, &made.id).unwrap();
    assert_eq!(now.kind, malakt_core::artifact::Kind::Html);
    assert_eq!(now.body, "<p>行使 済み</p>");
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", row), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("artifact-edit", row), cx)
    });
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.inputs.artifact_title.read(cx).value(), "国民との");
        assert_eq!(v.inputs.artifact_body.read(cx).value(), "<p>行使 済み</p>");
        assert_eq!(
            v.artifact_edit.as_ref().unwrap().kind,
            malakt_core::artifact::Kind::Html
        );
    });
    ui(cx, window, |window, cx| window.click("artifact-cancel", cx));

    // ごみ箱で削除すると一覧から消え、元に戻すで戻る
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", row), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("artifact-delete", row), cx)
    });
    assert!(artifact_now(cx, &made.id).is_none());
    cx.update(|cx| assert!(view.read(cx).artifacts.iter().all(|a| a.id != made.id)));
    ui(cx, window, |window, cx| {
        window.press(key("ctrl-z", "cmd-z"), cx)
    });
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Artifacts));
    assert_eq!(artifact_now(cx, &made.id).unwrap().title, "国民との");
    cx.update(|cx| assert!(view.read(cx).artifacts.iter().any(|a| a.id == made.id)));

    // 一覧も Esc で閉じる
    ui(cx, window, |window, cx| window.press("escape", cx));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
}

/// 直す画面を開いている間に、AI やほかのウィンドウがアーティファクトを書き換えても、
/// 開いたときの古い中身で上書きしない。違う項目なら両方残し、同じ項目なら保存せずに知らせる。
#[gpui_kit::test]
fn the_artifact_editor_keeps_changes_made_elsewhere(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let id = make_artifact(cx, None, "メモ", "<p>1</p>");
    ui(cx, window, |window, cx| window.click("nav-artifacts", cx));
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("artifact-edit", 0usize), cx)
    });

    // ほかの場所が中身を変え、この画面では題名だけを変える。中身は上書きしない
    set_artifact_body(cx, &id, "<p>2</p>");
    ui(cx, window, |window, cx| {
        let title = view.read(cx).inputs.artifact_title.clone();
        title.update(cx, |s, cx| s.set_value("らす恵沢を", window, cx));
    });
    ui(cx, window, |window, cx| window.click("artifact-save", cx));
    let now = artifact_now(cx, &id).unwrap();
    assert_eq!(
        (now.title.as_str(), now.body.as_str()),
        ("らす恵沢を", "<p>2</p>")
    );

    // 同じ中身をどちらも変えたら、保存せずに知らせる。「読み直す」で今の中身になる
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("artifact-edit", 0usize), cx)
    });
    set_artifact_body(cx, &id, "<p>3</p>");
    set_editor_body(cx, window, &view, "<p>を保持しよ</p>");
    ui(cx, window, |window, cx| window.click("artifact-save", cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::ArtifactEdit);
        let error = v.error.clone().expect("除する日");
        assert!(error.contains("中身"), "{error}");
        assert!(error.contains("らす恵沢を"), "{error}");
    });
    assert_eq!(artifact_body(cx, &id).as_deref(), Some("<p>3</p>"));
    ui(cx, window, |window, cx| window.click("artifact-reload", cx));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.error, None);
        assert_eq!(v.inputs.artifact_body.read(cx).value(), "<p>3</p>");
    });
    // 読み直したあとは、保存できる
    set_editor_body(cx, window, &view, "<p>4</p>");
    ui(cx, window, |window, cx| window.click("artifact-save", cx));
    assert_eq!(artifact_body(cx, &id).as_deref(), Some("<p>4</p>"));

    // 開いている間に削除されたら、保存せずに知らせる
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", 0usize), cx)
    });
    ui(cx, window, |window, cx| {
        window.click(("artifact-edit", 0usize), cx)
    });
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            db.store.delete_artifact(&id).unwrap();
            cx.notify();
        })
    });
    set_editor_body(cx, window, &view, "<p>5</p>");
    ui(cx, window, |window, cx| window.click("artifact-save", cx));
    cx.update(|cx| {
        let error = view.read(cx).error.clone().expect("除する日");
        assert!(error.contains("削除"), "{error}");
    });
    assert!(artifact_now(cx, &id).is_none());
}

fn opened_setting(cx: &mut TestAppContext) -> Vec<String> {
    cx.update(|cx| {
        malakt_mahoz::artifact::opened(&malakt_mahoz::db::shared(cx).read(cx).store)
            .unwrap()
            .into_iter()
            .collect()
    })
}

/// 消したアーティファクトの片付けを動かす。見せずに開いたページの読み込みを終わらせ、
/// スクリプトの結果に `answer` を置く。開いたページの番号を返す。
fn sweep(cx: &mut TestAppContext, world: &World, answer: Value) -> Vec<u64> {
    let before = world.made.borrow().len();
    let done = Rc::new(Cell::new(false));
    let finished = done.clone();
    cx.spawn(async move |mut cx| {
        malakt_mahoz::artifact::sweep_now(&mut cx).await;
        finished.set(true);
    })
    .detach();
    let mut readers = Vec::new();
    for _ in 0..400 {
        cx.run_until_parked();
        if done.get() {
            break;
        }
        let made: Vec<u64> = world.made.borrow()[before..]
            .iter()
            .map(|(id, _, _)| *id)
            .collect();
        for id in made {
            if !readers.contains(&id) {
                readers.push(id);
                assert!(!world.fake(id).visible.get());
                let url = world.fake(id).url.borrow().clone();
                world.send(id, Event::Load { done: true, url });
                *world.fake(id).poll.borrow_mut() = Some(answer.clone());
            }
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(done.get(), "和による成果と");
    readers
}

/// 開いたアーティファクトのページには保存先（localStorage など）ができる。消したアーティファクトの
/// 保存先は、元に戻せる間は残し、次にアプリを開いたときに、見せずに開いたページの中で空にする。
#[gpui_kit::test]
fn deleted_artifacts_lose_their_page_storage(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    let id = make_artifact(cx, None, "メモ", "<p>メモ</p>");
    let kept = make_artifact(cx, None, "われ", "<p>われ</p>");
    let never = make_artifact(cx, None, "の権力は", "<p>の権力は</p>");
    for opened in [&id, &kept] {
        let url = malakt_mahoz::artifact::page_url(opened);
        let tab = open_page(cx, window, &url);
        world.send(tab, Event::Load { done: true, url });
        ui(cx, window, |_, _| {});
    }
    let mut expected = vec![id.to_ascii_lowercase(), kept.to_ascii_lowercase()];
    expected.sort();
    assert_eq!(opened_setting(cx), expected);

    // 消しても、元に戻せる間は保存先を残す
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            db.store.delete_artifact(&id).unwrap();
            db.store.delete_artifact(&never).unwrap();
            cx.notify();
        })
    });
    ui(cx, window, |_, _| {});
    assert_eq!(opened_setting(cx), expected);

    // ページの中で消せなかったら、覚えたままにして画面に出す
    let readers = sweep(cx, &world, json!({"done": true, "error": "SecurityError"}));
    assert_eq!(readers.len(), 1, "れらは平和を維持、は平和を維持し専制と");
    let fake = world.fake(readers[0]);
    assert_eq!(
        *fake.url.borrow(),
        malakt_mahoz::artifact::page_url(&id.to_ascii_lowercase())
    );
    assert!(fake
        .calls
        .borrow()
        .iter()
        .any(|c| *c == format!("eval {}", malakt_mahoz::artifact::CLEAR_SCRIPT)));
    assert!(fake.dropped.get(), "の福利は国民がこれを享受する");
    assert_eq!(opened_setting(cx), expected);
    let error = cx.update(|cx| malakt_mahoz::db::shared(cx).read(cx).artifact_error.clone());
    let (_, error) = error.expect("圧迫と偏狭");
    assert!(error.contains("SecurityError"), "{error}");

    // 消せたら、覚えている並びから外す
    let readers = sweep(cx, &world, json!({"done": true}));
    assert_eq!(readers.len(), 1);
    assert_eq!(opened_setting(cx), vec![kept.to_ascii_lowercase()]);
    // 片付けるものがなければ、何も開かない
    assert!(sweep(cx, &world, json!({"done": true})).is_empty());
}

/// アーティファクトのページは `window.malakt.call` でタスクのデータを読める。答えは頼んだページにだけ返し、
/// ほかの場所へ移ったページや、アーティファクトでないページからの頼みには答えない。
#[gpui_kit::test]
fn an_artifact_page_reads_task_data(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    let task = task_with(cx, "");
    let id = make_artifact(cx, None, "国民との", "<p>読み込み中</p>");
    let other = make_artifact(cx, None, "メモ", "<p>メモ</p>");
    ui(cx, window, |window, cx| window.click("ai-toggle", cx));
    let url = malakt_mahoz::artifact::page_url(&id);
    cx.update_window(window, |_, window, cx| browser::open(&url, window, cx))
        .unwrap();
    ui(cx, window, |_, _| {});
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    let fake = world.fake(tab);
    let answers = |fake: &Fake| -> Vec<String> {
        fake.calls
            .borrow()
            .iter()
            .filter_map(|c| c.strip_prefix("eval window.__malaktData("))
            .map(str::to_owned)
            .collect()
    };
    let ask = |cx: &mut TestAppContext, from: &str, asked: Value| {
        world.send(
            tab,
            Event::Data {
                from: from.to_owned(),
                asked: asked.to_string(),
            },
        );
        ui(cx, window, |_, _| {});
    };
    ask(
        cx,
        &url,
        json!({"id": 1, "name": "get_task", "args": {"id": task}}),
    );
    let got = answers(&fake);
    assert_eq!(got.len(), 1);
    assert!(got[0].starts_with("1, {\"ok\":"), "{}", got[0]);
    assert!(got[0].contains(&task), "{}", got[0]);
    // 書くツールは断る
    ask(
        cx,
        &url,
        json!({"id": 2, "name": "delete_task", "args": {"id": task}}),
    );
    let got = answers(&fake);
    assert!(got[1].starts_with("2, {\"error\":"), "{}", got[1]);
    assert!(cx.update(|cx| malakt_mahoz::db::shared(cx)
        .read(cx)
        .store
        .task(&task)
        .is_ok()));
    // 頼んだあとでほかのアーティファクトへ移っていたら答えない
    ask(
        cx,
        &malakt_mahoz::artifact::page_url(&other),
        json!({"id": 3, "name": "list_tasks"}),
    );
    assert_eq!(answers(&fake).len(), 2);
    // ロック中は読ませない
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| db.unlocked = false);
    });
    ask(cx, &url, json!({"id": 4, "name": "list_tasks"}));
    let got = answers(&fake);
    assert_eq!(got[2], "4, {\"error\":\"アプリがロックされています\"});");
}

// ---- どこに置いたブラウザでも、同じ操作ができる ----

/// シェルの場所（ブラウザのタブ）を置く場所。チャットの横、別のウィンドウ、タスクの画面のペイン、
/// 別のプロセスのウィンドウ。
#[derive(Clone, Copy, Debug)]
enum ShellSpot {
    Docked,
    Window,
    Pane,
    /// 別のプロセスのシェルだけのウィンドウ。タブの一覧は親の写しで、ページの部品はそのプロセスに置く。
    Child,
}

thread_local! {
    /// 別のプロセスのウィンドウのテストで開いた、データベースのファイル。
    static SHELL_DB: std::cell::RefCell<Option<(tempfile::TempDir, std::path::PathBuf)>> =
        const { std::cell::RefCell::new(None) };
}

/// `spot` のテストを始める。別のプロセスのウィンドウなら、子からも開けるファイルのデータベースにする。
fn start_for(cx: &mut TestAppContext, spot: ShellSpot) -> World {
    match spot {
        ShellSpot::Child => {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("data.sqlite3");
            let store = Store::open(&path).unwrap();
            SHELL_DB.with(|db| *db.borrow_mut() = Some((dir, path)));
            start(cx, store)
        }
        _ => start(cx, Store::open_in_memory().unwrap()),
    }
}

/// 置いたシェルの場所。`app` はウィンドウがあるアプリ、`world` は別のプロセスなら、そのプロセスの
/// ページの部品の記録。
struct ShellHere {
    window: AnyWindowHandle,
    app: TestAppContext,
    world: Option<World>,
}

/// `spot` にシェルの場所を置いて、そのウィンドウを返す。
fn shell_place(cx: &mut TestAppContext, spot: ShellSpot) -> ShellHere {
    let (window, view) = open(cx);
    let window = match spot {
        ShellSpot::Docked => {
            open_shell(cx, window);
            window
        }
        ShellSpot::Child => {
            let path = SHELL_DB.with(|db| {
                db.borrow()
                    .as_ref()
                    .map(|(_, path)| path.clone())
                    .expect("start_for で始める")
            });
            let mut child = cx.new_app();
            // 本物の子のプロセスは親より先に終わらない。テストが終わるまで、この代わりのアプリも残す
            std::mem::forget(child.clone());
            let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
            let me = cx.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
            child
                .update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
            let world = start(&mut child, Store::open(&path).unwrap());
            child
                .update(|cx| malakt_mahoz::child::open_here(&malakt_mahoz::child::Open::Shell, cx))
                .unwrap();
            pump(cx, &mut child);
            let window = *child.update(|cx| cx.windows()).last().unwrap();
            assert!(terms(&mut child, |t| t.is_mirror()));
            return ShellHere {
                window,
                app: child,
                world: Some(world),
            };
        }
        ShellSpot::Window => {
            open_shell(cx, window);
            ui(cx, window, |window, cx| window.click("ai-shell-detach", cx));
            match cx.update(|cx| ai::shared(cx).read(cx).shell_place) {
                ShellPlace::Window(handle) => cx
                    .update(|cx| malakt_mahoz::ipc::local_window(handle, cx))
                    .expect("ことを宣言しこの憲法を確定する"),
                other => panic!("することを宣言しこの憲法を: {other:?}"),
            }
        }
        ShellSpot::Pane => {
            cx.update_window(window, |_, window, cx| {
                view.update(cx, |v, cx| {
                    let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
                    v.pane_pick = None;
                    v.put_term_in_pane(id, window, cx);
                })
            })
            .unwrap();
            ui(cx, window, |_, _| {});
            assert!(matches!(
                cx.update(|cx| ai::shared(cx).read(cx).shell_place),
                ShellPlace::Pane(_)
            ));
            window
        }
    };
    ShellHere {
        window,
        app: cx.clone(),
        world: None,
    }
}

macro_rules! every_shell_place {
    ($name:ident, $body:ident) => {
        mod $name {
            use super::*;
            #[gpui_kit::test]
            fn docked(cx: &mut TestAppContext) {
                $body(cx, ShellSpot::Docked);
            }
            #[gpui_kit::test]
            fn window(cx: &mut TestAppContext) {
                $body(cx, ShellSpot::Window);
            }
            #[gpui_kit::test]
            fn pane(cx: &mut TestAppContext) {
                $body(cx, ShellSpot::Pane);
            }
            #[gpui_kit::test]
            fn another_process_window(cx: &mut TestAppContext) {
                $body(cx, ShellSpot::Child);
            }
        }
    };
}

/// どこに置いたブラウザでも、「＋」でタブを開いて URL を打つと開き、戻る・読み込み直す・
/// タブを閉じるができる。
fn a_browser_works_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    ui(cx, window, |window, cx| window.click("browser-new", cx));
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    ui(cx, window, |window, cx| {
        window.input("ij8nrifm.example/a", cx);
        window.press("enter", cx);
    });
    let fake = world.fake(tab);
    assert!(fake
        .calls
        .borrow()
        .contains(&"load https://ij8nrifm.example/a".to_owned()));
    assert!(fake.visible.get(), "らの安全と生存");
    fake.history.set((true, false));
    world.send(
        tab,
        Event::Load {
            done: true,
            url: "https://ij8nrifm.example/a".into(),
        },
    );
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| window.click("browser-back", cx));
    ui(cx, window, |window, cx| window.click("browser-reload", cx));
    let calls = fake.calls.borrow().clone();
    assert!(
        calls.ends_with(&["back".to_owned(), "reload".to_owned()]),
        "{calls:?}"
    );
    ui(cx, window, |window, cx| window.click("browser-new", cx));
    assert_eq!(terms(cx, |t| t.pages.len()), 2);
}
every_shell_place!(every_shell_place_browses, a_browser_works_here);

// ---- ページの右のタスクの詳細 ----

/// URL を 1 つ付けたタスクを作る。
fn task_with_url(cx: &mut TestAppContext, title: &str, url: &str) -> String {
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            let draft = TaskDraft {
                title: title.into(),
                urls: vec![url.into()],
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap().id
        })
    })
}

/// タスク `task` から、ブラウザのタブを開く。
fn open_page_for(cx: &mut TestAppContext, window: AnyWindowHandle, url: &str, task: &str) -> u64 {
    cx.update_window(window, |_, window, cx| {
        browser::open_for(url, Some(task), window, cx)
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く")
}

fn setting(cx: &mut TestAppContext, key: &str) -> Option<String> {
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .setting(key)
            .unwrap()
    })
}

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    let mut found = false;
    ui(cx, window, |window, _| {
        found = window.try_find(id).is_some()
    });
    found
}

/// どこに置いたブラウザでも、タスクから開いたページの右にそのタスクの詳細を並べられる。
/// 詳細は詳細だけのペインと同じ部品で、コメントを書け、× で並べるのをやめてもページは残る。
fn the_task_shows_beside_the_page(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    let id = task_with_url(cx, "レビュー", "https://ij8nrifm.example/pull/1");
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            db.store.add_comment(&id, None, "確認しました").unwrap();
        })
    });
    // タスクから開いていないタブには、詳細のボタンがない
    let plain = open_page(cx, window, "https://ij8nrifm.example/other");
    assert!(!shown(cx, window, "browser-task"));
    assert_eq!(terms(cx, |t| t.page(plain).unwrap().task.clone()), None);

    let tab = open_page_for(cx, window, "https://ij8nrifm.example/pull/1", &id);
    let fake = world.fake(tab);
    assert!(shown(cx, window, "browser-task"));
    // 押すまでは並べない。開いて閉じるだけでは、何も保存しない
    assert!(!shown(cx, window, "browser-task-side"));
    assert_eq!(setting(cx, "browser.task_side"), None);
    let wide = fake.bounds.get().expect("つて自由のもたらす");

    ui(cx, window, |window, cx| window.click("browser-task", cx));
    ui(cx, window, |_, _| {});
    assert!(shown(cx, window, "browser-task-side"));
    assert_eq!(setting(cx, "browser.task_side").as_deref(), Some("1"));
    ui(cx, window, |window, _| {
        let side = window.within("browser-task-side");
        assert!(side.try_find("detail-menu").is_some());
        assert!(side.try_find("close-panel").is_some());
    });
    // ページは詳細の左に収まり、見えたまま
    let narrow = fake.bounds.get().expect("つて自由のもたらす");
    assert!(narrow.size.width < wide.size.width, "{narrow:?} / {wide:?}");
    assert_eq!(narrow.origin.x, wide.origin.x);
    assert!(fake.visible.get());
    let side = cx
        .update_window(window, |_, window, _| {
            window.find("browser-task-side").bounds()
        })
        .unwrap();
    assert!(
        side.origin.x >= narrow.origin.x + narrow.size.width,
        "{side:?} / {narrow:?}"
    );

    // 右の詳細の URL を押しても、ブラウザは同じ場所のまま、同じタブを見せる
    let place = cx.update(|cx| format!("{:?}", ai::shared(cx).read(cx).shell_place));
    ui(cx, window, |window, cx| {
        window
            .within("browser-task-side")
            .click(("task-url", 0usize), cx)
    });
    ui(cx, window, |_, _| {});
    assert_eq!(
        cx.update(|cx| format!("{:?}", ai::shared(cx).read(cx).shell_place)),
        place
    );
    assert_eq!(terms(cx, |t| t.active_page().map(|p| p.id)), Some(tab));
    assert!(shown(cx, window, "browser-task-side"));

    // タスクから開いていないタブに切り替えると、詳細は出ない。戻ると出る
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(plain), cx)));
    ui(cx, window, |_, _| {});
    assert!(!shown(cx, window, "browser-task-side"));
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(tab), cx)));
    ui(cx, window, |_, _| {});
    assert!(shown(cx, window, "browser-task-side"));

    // 詳細の × で並べるのをやめる。ページとウィンドウはそのまま
    ui(cx, window, |window, cx| window.click("close-panel", cx));
    ui(cx, window, |_, _| {});
    assert!(!shown(cx, window, "browser-task-side"));
    assert!(shown(cx, window, "browser-task"));
    assert_eq!(setting(cx, "browser.task_side"), None);
    assert!(terms(cx, |t| t.page(tab).is_some()));
    assert_eq!(
        fake.bounds.get().map(|b| b.size.width),
        Some(wide.size.width)
    );
}
every_shell_place!(
    every_shell_place_shows_the_task_beside_the_page,
    the_task_shows_beside_the_page
);

/// タスクの詳細の URL を押して開いたページは、そのタスクを覚える。タブごとに別のタスクを覚え、
/// 切り替えると右の詳細もそのタブのタスクになる。
#[gpui_kit::test]
fn a_page_remembers_the_task_it_was_opened_from(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let first = cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            let draft = TaskDraft {
                title: "正当に".into(),
                urls: vec![
                    "https://ij8nrifm.example/1".into(),
                    "https://ij8nrifm.example/extra".into(),
                ],
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    let second = task_with_url(cx, "正と信", "https://ij8nrifm.example/2");
    open_task(cx, window, &view, &first);
    ui(cx, window, |window, cx| {
        window.click(("task-url", 0usize), cx)
    });
    let one = terms(cx, |t| t.active_page().map(|p| p.id)).unwrap();
    open_task(cx, window, &view, &second);
    ui(cx, window, |window, cx| {
        window.click(("task-url", 0usize), cx)
    });
    let two = terms(cx, |t| t.active_page().map(|p| p.id)).unwrap();
    assert_ne!(one, two);
    assert_eq!(
        terms(cx, |t| t.page(one).unwrap().task.clone()),
        Some(first.clone())
    );
    assert_eq!(
        terms(cx, |t| t.page(two).unwrap().task.clone()),
        Some(second.clone())
    );
    // 一覧の詳細は閉じて、ページの右の詳細だけを見る
    cx.update_window(window, |_, _, cx| {
        view.update(cx, |v, cx| v.close_panel(cx))
    })
    .unwrap();
    ui(cx, window, |window, cx| window.click("browser-task", cx));
    ui(cx, window, |_, _| {});
    // 一つ目のタスクにだけ、2 つ目の URL がある
    let title = |cx: &mut TestAppContext| {
        let mut two_urls = false;
        ui(cx, window, |window, _| {
            two_urls = window
                .within("browser-task-side")
                .try_find(("task-url", 1usize))
                .is_some()
        });
        if two_urls {
            "正当に"
        } else {
            "正と信"
        }
    };
    assert_eq!(title(cx), "正と信");
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(one), cx)));
    ui(cx, window, |_, _| {});
    assert_eq!(title(cx), "正当に");
    // ページが別の場所へ移っても、開いたタスクは同じ
    cx.update(|cx| {
        term::shared(cx).update(cx, |t, cx| {
            t.navigate(one, "https://ij8nrifm.example/1/files", cx)
        })
    });
    ui(cx, window, |_, _| {});
    assert_eq!(
        terms(cx, |t| t.page(one).unwrap().task.clone()),
        Some(first)
    );
    assert_eq!(title(cx), "正当に");
}

/// タブを開いたタスク・詳細を並べているか・幅は残り、次に起動したときに戻る。
#[gpui_kit::test]
fn the_task_beside_the_page_comes_back_after_a_restart(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let task = store
        .create_task(
            None,
            &TaskDraft {
                title: "レビュー".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .id;
    store
        .set_setting(
            "browser.tabs",
            Some(r#"["https://ij8nrifm.example/a","https://ij8nrifm.example/b"]"#),
        )
        .unwrap();
    store
        .set_setting("browser.tab_tasks", Some(&json!([null, task]).to_string()))
        .unwrap();
    store.set_setting("browser.task_side", Some("1")).unwrap();
    store
        .set_setting("browser.task_side.width", Some("360"))
        .unwrap();
    let _world = start(cx, store);
    let (window, view) = open(cx);
    let tabs = terms(cx, |t| {
        t.pages
            .iter()
            .map(|p| (p.id, p.task.clone()))
            .collect::<Vec<_>>()
    });
    assert_eq!(tabs[0].1, None);
    assert_eq!(tabs[1].1.as_deref(), Some(task.as_str()));
    assert!(terms(cx, |t| t.task_side));
    assert_eq!(terms(cx, |t| t.task_side_width), 360.);
    // 幅を変えられる広さのある、ペインに置く
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
            v.pane_pick = None;
            v.put_term_in_pane(id, window, cx);
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| {
        window.click(("browser-tab", tabs[1].0 as usize), cx)
    });
    ui(cx, window, |_, _| {});
    assert!(shown(cx, window, "browser-task-side"));
    // 戻しただけでは、書き直さない
    assert_eq!(
        setting(cx, "browser.tab_tasks"),
        Some(json!([null, task]).to_string())
    );
    assert_eq!(
        setting(cx, "browser.task_side.width").as_deref(),
        Some("360")
    );
    // 境界をダブルクリックすると、最初の幅に戻る
    ui(cx, window, |window, cx| {
        window.double_click("browser-task-resize", cx)
    });
    assert_eq!(terms(cx, |t| t.task_side_width), browser::TASK_SIDE_WIDTH);
    assert_eq!(setting(cx, "browser.task_side.width"), None);
    // 境界をドラッグすると幅が変わり、放したときに残る
    ui(cx, window, |window, cx| {
        let at = window.find("browser-task-resize").bounds().center();
        window.pointer_down(at, MouseButton::Left, cx);
    });
    ui(cx, window, |window, cx| {
        let at = window.find("browser-task-resize").bounds().center();
        window.pointer_move(at - point(px(50.), px(0.)), Some(MouseButton::Left), cx);
    });
    assert_eq!(
        setting(cx, "browser.task_side.width"),
        None,
        "を確定するそもそも国政は国"
    );
    ui(cx, window, |window, cx| {
        let at = window.find("browser-task-resize").bounds().center();
        window.pointer_up(at, MouseButton::Left, cx);
    });
    let width = terms(cx, |t| t.task_side_width);
    assert_eq!(width, browser::TASK_SIDE_WIDTH + 40.);
    assert_eq!(
        setting(cx, "browser.task_side.width"),
        Some(width.to_string())
    );
    // タスクのタブを閉じると、残したタスクも消える
    ui(cx, window, |window, cx| {
        window.click(("term-close", tabs[1].0 as usize), cx)
    });
    assert_eq!(setting(cx, "browser.tab_tasks"), None);
    assert_eq!(setting(cx, "browser.task_side").as_deref(), Some("1"));
    // 閉じたタブを開き直すと、開いたタスクも戻る
    let reopened = cx
        .update(|cx| term::shared(cx).update(cx, |t, cx| t.reopen_page(cx)))
        .expect("その福利は");
    assert_eq!(
        terms(cx, |t| t.page(reopened).unwrap().task.clone()),
        Some(task.clone())
    );
    assert_eq!(
        setting(cx, "browser.tab_tasks"),
        Some(json!([null, task]).to_string())
    );
}

/// 同じ場所のタブが 2 つあっても、開き直したときにタスクは元のタブに戻る。
#[gpui_kit::test]
fn the_task_stays_with_its_own_tab_after_a_restart(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(
            "browser.tabs",
            Some(r#"["https://ij8nrifm.example/a","https://ij8nrifm.example/a"]"#),
        )
        .unwrap();
    store
        .set_setting("browser.tab_tasks", Some(r#"[null,"t1"]"#))
        .unwrap();
    let _world = start(cx, store);
    let _ = open(cx);
    let tasks = terms(cx, |t| {
        t.pages.iter().map(|p| p.task.clone()).collect::<Vec<_>>()
    });
    assert_eq!(tasks, vec![None, Some("t1".to_owned())]);
}

/// タブの数と合わないタスクの並びは、黙って別のタブに付けず、読めなかったことを出す。
#[gpui_kit::test]
fn tab_tasks_that_do_not_match_the_tabs_are_reported(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting("browser.tabs", Some(r#"["https://ij8nrifm.example/a"]"#))
        .unwrap();
    store
        .set_setting("browser.tab_tasks", Some(r#"[null,"t1"]"#))
        .unwrap();
    let _world = start(cx, store);
    let _ = open(cx);
    assert_eq!(terms(cx, |t| t.pages.len()), 1);
    assert_eq!(terms(cx, |t| t.pages[0].task.clone()), None);
    assert!(terms(cx, |t| t.error.is_some()));
}

/// ページの右の詳細を「…」から別のウィンドウに出すと、詳細のウィンドウが開き、並べるのをやめる。
/// ここには分ける先がないので、分割と「一覧に戻す」は出ない。
#[gpui_kit::test]
fn the_task_beside_the_page_moves_to_its_own_window(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    open_shell(cx, window);
    let id = task_with_url(cx, "レビュー", "https://ij8nrifm.example/pull/1");
    open_page_for(cx, window, "https://ij8nrifm.example/pull/1", &id);
    ui(cx, window, |window, cx| window.click("browser-task", cx));
    ui(cx, window, |_, _| {});
    let before = cx.update(|cx| cx.windows().len());
    ui(cx, window, |window, cx| {
        window.within("browser-task-side").click("detail-menu", cx)
    });
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("右に分割して出す").is_none());
        assert!(window.try_find_by_label("一覧に戻す").is_none());
    });
    pick(cx, window, "別のウィンドウに出す");
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|cx| cx.windows().len()), before + 1);
    assert!(!terms(cx, |t| t.task_side));
    assert!(!shown(cx, window, "browser-task-side"));
    assert!(shown(cx, window, "browser-task"));
}

/// ページの右の詳細のタスクが消されたら、詳細の場所に「タスクが見つかりません」と出る。
/// 一覧には変わらない。
#[gpui_kit::test]
fn a_deleted_task_beside_the_page_says_so(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    open_shell(cx, window);
    let id = task_with_url(cx, "レビュー", "https://ij8nrifm.example/pull/1");
    open_page_for(cx, window, "https://ij8nrifm.example/pull/1", &id);
    ui(cx, window, |window, cx| window.click("browser-task", cx));
    ui(cx, window, |_, _| {});
    assert!(shown(cx, window, "browser-task-side"));
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            db.store.delete_task(&id).unwrap();
            // ほかの場所で消したときと同じく、画面に読み直させる
            cx.notify();
        });
    });
    ui(cx, window, |_, _| {});
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, _| {
        let side = window.within("browser-task-side");
        assert!(side.try_find("task-pane-missing").is_some());
        assert!(side.try_find("quick-add").is_none());
    });
}

/// ページの右の詳細で書き直している題名は、Esc で取り消す。ウィンドウの画面の詳細は閉じない。
/// もう一度 Esc を押しても、右の詳細は並んだまま。
fn esc_stays_in_the_task_beside_the_page(cx: &mut TestAppContext, spot: ShellSpot) {
    let _world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let id = task_with_url(cx, "レビュー", "https://ij8nrifm.example/pull/1");
    open_page_for(cx, window, "https://ij8nrifm.example/pull/1", &id);
    ui(cx, window, |window, cx| window.click("browser-task", cx));
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| {
        window.within("browser-task-side").click("detail-title", cx)
    });
    ui(cx, window, |window, _| {
        assert!(window
            .within("browser-task-side")
            .try_find("detail-title")
            .is_none());
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    ui(cx, window, |window, _| {
        assert!(window
            .within("browser-task-side")
            .try_find("detail-title")
            .is_some());
    });
    ui(cx, window, |window, cx| window.press("escape", cx));
    assert!(shown(cx, window, "browser-task-side"));
}
every_shell_place!(
    every_shell_place_takes_esc_in_the_task_beside_the_page,
    esc_stays_in_the_task_beside_the_page
);

/// ページの右の詳細から親のタスクを開くと、右の詳細に親が出る。タブを切り替えて戻ると、
/// タブのタスクに戻る。
#[gpui_kit::test]
fn the_task_beside_the_page_opens_its_parent(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    open_shell(cx, window);
    let (parent, child) = cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            let parent = db
                .store
                .create_task(
                    None,
                    &TaskDraft {
                        title: "親".into(),
                        ..Default::default()
                    },
                )
                .unwrap()
                .id;
            let child = db
                .store
                .create_task(
                    None,
                    &TaskDraft {
                        title: "子".into(),
                        parent_id: Some(parent.clone()),
                        urls: vec!["https://ij8nrifm.example/child".into()],
                        ..Default::default()
                    },
                )
                .unwrap()
                .id;
            (parent, child)
        })
    });
    let tab = open_page_for(cx, window, "https://ij8nrifm.example/child", &child);
    let other = open_page(cx, window, "https://ij8nrifm.example/other");
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(tab), cx)));
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| window.click("browser-task", cx));
    ui(cx, window, |_, _| {});
    let has_parent = |cx: &mut TestAppContext| {
        let mut found = false;
        ui(cx, window, |window, _| {
            found = window
                .within("browser-task-side")
                .try_find("parent-open")
                .is_some()
        });
        found
    };
    // 子の詳細には親を開くボタンがある。押すと親の詳細になり、そのまま残る
    assert!(has_parent(cx));
    ui(cx, window, |window, cx| {
        window.within("browser-task-side").click("parent-open", cx)
    });
    ui(cx, window, |_, _| {});
    ui(cx, window, |_, _| {});
    assert!(!has_parent(cx), "の行為によつて再（{parent}）");
    assert!(shown(cx, window, "browser-task-side"));
    // タブを切り替えて戻ると、タブのタスク（子）に戻る
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(other), cx)));
    ui(cx, window, |_, _| {});
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(tab), cx)));
    ui(cx, window, |_, _| {});
    assert!(has_parent(cx));
}

/// ページの右の詳細で押したタスクのキーは、その詳細のタスクに効く。F2 で題名を書き直し、
/// Ctrl+C でそのタスクのリンクをコピーする。ウィンドウの画面で開いている別のタスクには効かない。
fn task_keys_work_in_the_task_beside_the_page(cx: &mut TestAppContext, spot: ShellSpot) {
    let _world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let id = task_with_url(cx, "レビュー", "https://ij8nrifm.example/pull/1");
    open_page_for(cx, window, "https://ij8nrifm.example/pull/1", &id);
    ui(cx, window, |window, cx| window.click("browser-task", cx));
    ui(cx, window, |_, _| {});
    // 詳細の題名を書き直して Enter で保存すると、キーの入力先は詳細に残る
    ui(cx, window, |window, cx| {
        window.within("browser-task-side").click("detail-title", cx)
    });
    ui(cx, window, |window, cx| window.press("enter", cx));
    let copy_link = |cx: &mut TestAppContext| {
        cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new())));
        ui(cx, window, |window, cx| {
            window.press(key("ctrl-c", "cmd-c"), cx)
        });
        let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));
        assert_eq!(copied, Some(malakt_core::tasklink::url(&id)));
    };
    copy_link(cx);
    // キーの一覧（F1）は、ほかの場所の詳細と同じく、ウィンドウに出る。もう一度押すと閉じる
    let keys_shown = |cx: &mut TestAppContext| {
        let mut shown = (false, false);
        ui(cx, window, |window, _| {
            shown = (
                window.try_find("keys-search").is_some(),
                window
                    .within("browser-task-side")
                    .try_find("keys-search")
                    .is_some(),
            )
        });
        shown
    };
    ui(cx, window, |window, cx| window.press("f1", cx));
    ui(cx, window, |_, _| {});
    assert_eq!(
        keys_shown(cx),
        (true, false),
        "人類普遍の原理で、定するそもそも国政"
    );
    ui(cx, window, |window, cx| window.press("f1", cx));
    cx.run_until_parked();
    ui(cx, window, |_, _| {});
    assert_eq!(keys_shown(cx), (false, false), "閉じる");
    // 閉じたあとも、詳細のキーはそのまま効く
    copy_link(cx);
    ui(cx, window, |window, cx| window.press("f2", cx));
    ui(cx, window, |window, _| {
        assert!(
            window
                .within("browser-task-side")
                .try_find("detail-title")
                .is_none(),
            "に反する一切の憲法法"
        );
    });
}
every_shell_place!(
    every_shell_place_takes_task_keys_in_the_task_beside_the_page,
    task_keys_work_in_the_task_beside_the_page
);

// ---- 別のプロセスのウィンドウ ----

/// `b` を、`a` の子のプロセスの代わりにつなぐ。`b` のページの一覧は `a` の一覧の写しになり、
/// `b` のウィンドウで見せるページの部品は `b` が作る。
fn start_child(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) -> (World, AnyWindowHandle, Entity<MainView>) {
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    let me = a.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    b.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    let world = start(b, Store::open_in_memory().unwrap());
    let (window, view) = open(b);
    pump(a, b);
    (world, window, view)
}

/// 親と子の間のやりとりが落ち着くまで回す。
fn pump(a: &mut TestAppContext, b: &mut TestAppContext) {
    for _ in 0..4 {
        a.run_until_parked();
        b.run_until_parked();
    }
}

/// 子のウィンドウで操作する。操作のあと、親とのやりとりを落ち着かせて描き直す。
fn ui_in(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
    window: AnyWindowHandle,
    f: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
) {
    ui(b, window, f);
    pump(a, b);
    ui(b, window, |_, _| {});
    pump(a, b);
}

/// 親のチャットで送り、AI が答え終わるまで、子とのやりとりも回しながら待つ。
fn say_two(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
    window: AnyWindowHandle,
    pane: &Entity<AiPane>,
    text: &str,
) {
    ui(a, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input(text, cx);
        window.click("ai-send", cx);
    });
    for _ in 0..400 {
        pump(a, b);
        if !a.update(|cx| ai::shared(cx).read(cx).busy) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    ui(a, window, |_, _| {});
}

/// 子のウィンドウで、チャットのメニューからシェルの場所を開き、新しいタブの場所の欄に `url` を入れて開く。
fn page_in_child(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
    window: AnyWindowHandle,
    url: &str,
) -> u64 {
    ui_in(a, b, window, |window, cx| window.click("ai-toggle", cx));
    ui_in(a, b, window, |window, cx| window.click("ai-menu", cx));
    ui_in(a, b, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    ui_in(a, b, window, |window, cx| window.click("browser-new", cx));
    let tab = terms(a, |t| t.active_page().map(|p| p.id)).expect("持ち主にタブが開く");
    assert_eq!(terms(b, |t| t.active_page().map(|p| p.id)), Some(tab));
    ui_in(a, b, window, |window, cx| {
        window.input(url, cx);
        window.press("enter", cx);
    });
    tab
}

/// 別のプロセスのウィンドウでも、ページをメインと同じように使える。ページの部品は
/// 見せているウィンドウのプロセスに置き、タブの一覧・場所・題名はどのプロセスでも同じになる。
/// 親の AI はそのページを読め、親のウィンドウが見せると、部品は親に移る。
#[gpui_kit::test]
fn a_page_in_another_process_window_works_like_the_main_one(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let main = start(a, Store::open_in_memory().unwrap());
    let (main_window, main_view) = open(a);
    let (child, window, _view) = start_child(a, b);
    assert!(terms(b, |t| t.is_mirror()));
    // 子のウィンドウの場所の欄で開く
    let tab = page_in_child(a, b, window, "q7zt3wkp.example/a");
    // 部品は子が作り、持ち主は作らない
    assert!(main.made.borrow().is_empty(), "持ち主が部品を作った");
    let fake = child.fake(tab);
    assert!(fake.visible.get(), "子のウィンドウにページが出ない");
    assert!(
        fake.calls
            .borrow()
            .contains(&"load https://q7zt3wkp.example/a".to_owned()),
        "{:?}",
        fake.calls.borrow()
    );
    // ページの知らせは、持ち主にも写しにも届く
    fake.history.set((true, false));
    child.send(
        tab,
        Event::Load {
            done: true,
            url: "https://q7zt3wkp.example/a".into(),
        },
    );
    child.send(tab, Event::Title("日本国民は".into()));
    ui_in(a, b, window, |_, _| {});
    for cx in [&mut *a, &mut *b] {
        assert_eq!(
            terms(cx, |t| t.page(tab).unwrap().label().to_string()),
            "日本国民は"
        );
        assert_eq!(
            terms(cx, |t| t.page(tab).unwrap().url.clone()),
            "https://q7zt3wkp.example/a"
        );
    }
    // 子のボタンは、持ち主を通って子の部品を動かす
    ui_in(a, b, window, |window, cx| window.click("browser-back", cx));
    ui_in(a, b, window, |window, cx| {
        window.click("browser-reload", cx)
    });
    let calls = fake.calls.borrow().clone();
    assert!(
        calls.ends_with(&["back".to_owned(), "reload".to_owned()]),
        "{calls:?}"
    );
    // 持ち主の AI は、子のウィンドウのページを読める
    let pane = open_chat(a, main_window, &main_view);
    main.call("read_browser", json!({}), "読みました");
    say_two(a, b, main_window, &pane, "正当に選挙された");
    let (result, failed) = main.last_result();
    assert!(!failed, "{result}");
    let page: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(page["text"], "ページの本文です");
    assert!(
        main.made.borrow().is_empty(),
        "読むだけで持ち主が部品を作った"
    );
    // 子のウィンドウが見せている間、持ち主のウィンドウはページを取らず、「このウィンドウに表示」を出す
    ui(a, main_window, |window, _| {
        assert!(window.find("browser-here").visible());
        assert!(window.try_find("browser-page").is_none());
    });
    // 押すと持ち主のウィンドウに移り、子の部品は捨てる。子のウィンドウは取り返さない
    ui(a, main_window, |window, cx| {
        window.click("browser-here", cx)
    });
    pump(a, b);
    ui(a, main_window, |_, _| {});
    ui_in(a, b, window, |_, _| {});
    assert!(fake.dropped.get(), "子の部品が残った");
    let mine = main.fake(tab);
    assert!(mine.visible.get(), "持ち主のウィンドウにページが出ない");
    assert_eq!(*mine.url.borrow(), "https://q7zt3wkp.example/a");
    ui_in(a, b, window, |window, _| {
        assert!(window.find("browser-here").visible());
    });
    for _ in 0..5 {
        pump(a, b);
        ui(a, main_window, |_, _| {});
        ui_in(a, b, window, |_, _| {});
    }
    assert_eq!(main.made.borrow().len(), 1, "持ち主が作り直し続けた");
    assert_eq!(child.made.borrow().len(), 1, "子が作り直し続けた");
    // 子のウィンドウで押すと、子に戻る
    ui_in(a, b, window, |window, cx| window.click("browser-here", cx));
    ui(a, main_window, |_, _| {});
    ui_in(a, b, window, |_, _| {});
    assert!(mine.dropped.get(), "持ち主の部品が残った");
    let back = child.fake(tab);
    assert!(back.visible.get(), "子のウィンドウにページが戻らない");
    ui(a, main_window, |window, _| {
        assert!(window.find("browser-here").visible());
    });
    // 子のウィンドウを閉じると、持ち主のウィンドウが作り直して見せる
    b.update_window(window, |_, window, cx| {
        browser::window_closing(window, cx);
        window.remove_window();
    })
    .unwrap();
    pump(a, b);
    ui(a, main_window, |_, _| {});
    assert!(back.dropped.get(), "閉じたウィンドウの部品が残った");
    let mine = main.fake(tab);
    assert!(
        mine.visible.get(),
        "子のウィンドウを閉じたあと、持ち主のウィンドウにページが出ない"
    );
    assert_eq!(*mine.url.borrow(), "https://q7zt3wkp.example/a");
}

/// 別のプロセスのウィンドウのページのダウンロードも、メインと同じ一覧に入り、どのウィンドウの
/// ツールバーにも同じ一覧が出る。写しのウィンドウで見た・消した・PDF に保存したものも、同じ一覧に入る。
#[gpui_kit::test]
fn downloads_in_another_process_window_join_the_same_list(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let _main = start(a, Store::open_in_memory().unwrap());
    let (_main_window, _) = open(a);
    let (child, window, _view) = start_child(a, b);
    let tab = page_in_child(a, b, window, "q7zt3wkp.example/f");
    assert!(child.fake(tab).visible.get());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m2vx8rjd.zip");
    let url = "https://q7zt3wkp.example/m2vx8rjd.zip".to_owned();
    child.send(
        tab,
        Event::Download(Note::Started {
            url: url.clone(),
            path: path.clone(),
            ask: false,
        }),
    );
    child.send(
        tab,
        Event::Download(Note::Progress {
            url: url.clone(),
            received: 512,
            total: Some(2048),
        }),
    );
    ui_in(a, b, window, |_, _| {});
    let items =
        |cx: &mut TestAppContext| cx.update(|cx| downloads::shared(cx).read(cx).items.clone());
    assert_eq!(items(a).len(), 1, "持ち主の一覧に入らない");
    assert_eq!(items(b), items(a), "写しの一覧が持ち主と違う");
    assert_eq!(items(b)[0].ratio(), Some(0.25));
    ui_in(a, b, window, |window, _| {
        assert!(window.find("open-downloads").visible());
        assert!(window.find("open-downloads-count").visible());
    });
    // 写しのウィンドウで一覧を開くと、持ち主でも見たことになる
    ui_in(a, b, window, |window, cx| {
        window.click("open-downloads", cx)
    });
    ui_in(a, b, window, |window, _| {
        assert!(window.find(("download", 0usize)).visible());
        assert!(window.try_find("open-downloads-count").is_none());
    });
    assert_eq!(a.update(|cx| downloads::shared(cx).read(cx).unseen()), 0);
    ui_in(a, b, window, |window, cx| window.press("escape", cx));
    // 終わったら、どちらでも終わったことになる
    std::fs::write(&path, vec![0u8; 2048]).unwrap();
    child.send(
        tab,
        Event::Download(Note::Finished {
            url: url.clone(),
            path: Some(path.clone()),
            ok: true,
        }),
    );
    ui_in(a, b, window, |_, _| {});
    assert_eq!(items(a)[0].state, downloads::State::Done);
    assert_eq!(items(b), items(a));
    // 写しで消すと、持ち主の一覧からも消える
    let id = items(b)[0].id;
    b.update(|cx| downloads::shared(cx).update(cx, |d, cx| d.remove(id, cx)));
    pump(a, b);
    assert!(items(a).is_empty() && items(b).is_empty());
    // 写しのウィンドウで PDF に保存したものも、持ち主の一覧に入る。番号は持ち主の番号と重ならない
    let pdf = dir.path().join("x4kq9tzn.pdf");
    let id = b.update(|cx| {
        downloads::shared(cx).update(cx, |d, cx| {
            d.pdf_started("https://q7zt3wkp.example/f".into(), pdf.clone(), cx)
        })
    });
    pump(a, b);
    let owner_next = a.update(|cx| {
        downloads::shared(cx).update(cx, |d, cx| {
            d.pdf_started(
                "https://q7zt3wkp.example/g".into(),
                dir.path().join("p.pdf"),
                cx,
            )
        })
    });
    assert_ne!(id, owner_next);
    pump(a, b);
    assert!(items(a).iter().any(|i| i.id == id && i.running()));
    std::fs::write(&pdf, b"%PDF").unwrap();
    b.update(|cx| downloads::shared(cx).update(cx, |d, cx| d.pdf_done(id, Ok(()), cx)));
    pump(a, b);
    let done = items(a)
        .into_iter()
        .find(|i| i.id == id)
        .expect("PDF が一覧に残る");
    assert_eq!(done.state, downloads::State::Done);
    assert_eq!(items(b), items(a));
}
