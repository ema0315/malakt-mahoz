mod common;
use common::{
    add_tab, click_menu_item, drop_on, drop_text_on, key, pick_menu_item, pump,
    round_corners_show_what_is_around, shell_menu, store, toggle_bots, toggle_bots_in,
    wait_for_rooms,
};

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui_kit::test::{ClickOptions, TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    point, px, size, AnyWindowHandle, AppContext, Bounds, ClipboardItem, Corners, ElementId,
    Entity, MouseButton, Pixels, Point, RenderImage, TestAppContext, Window,
};
use malakt_ai::keys::{KeyStore, MemoryKeys};
use malakt_ai::shell::Spec;
use malakt_ai::Provider;
use malakt_core::{Store, TaskDraft};
use malakt_mahoz::ai::{self, ShellPlace};
use malakt_mahoz::artifact_list;
use malakt_mahoz::browser::{self, Engine, Event, Factory, Setup, Shot, WindowHint, Zoom};
use malakt_mahoz::download_rules::{self, Rules};
use malakt_mahoz::downloads::{self, Note};
use malakt_mahoz::extensions;
use malakt_mahoz::file_drag;
use malakt_mahoz::print_setup::{self, Margins, Pages, PrintSetup};
use malakt_mahoz::state::CustomizeSection;
use malakt_mahoz::term::{self, Terms};
use malakt_mahoz::{AiConfig, AiPane, MainView, Modal, Nav};
use serde_json::{json, Value};

type TextDone = Box<dyn Fn(String) + Send + 'static>;

#[derive(Default)]
struct Fake {
    calls: RefCell<Vec<String>>,
    visible: Cell<bool>,
    parked: Cell<bool>,
    bounds: Cell<Option<Bounds<Pixels>>>,
    corners: Cell<Option<Corners<Pixels>>>,
    history: Cell<(bool, bool)>,
    url: RefCell<String>,
    dropped: Cell<bool>,
    poll: RefCell<Option<Value>>,
    page_tool: RefCell<Option<Value>>,
    busy: RefCell<String>,
    print_title: RefCell<Option<String>>,
    hold_print_title: Cell<bool>,
    held_print_title: RefCell<Option<TextDone>>,
    shots: Cell<usize>,
    pdf: RefCell<Option<browser::PdfDone>>,
    pdf_setup: RefCell<Vec<(PrintSetup, Option<Vec<u32>>)>>,
    hold_read: Cell<bool>,
    held_read: RefCell<Option<TextDone>>,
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
    fn round(&self, corners: Corners<Pixels>) -> Result<(), String> {
        self.0.corners.set(Some(corners));
        Ok(())
    }
    fn show(&self, visible: bool) -> Result<(), String> {
        self.0.visible.set(visible);
        self.0.parked.set(false);
        Ok(())
    }
    fn park(&self) -> Result<(), String> {
        self.0.visible.set(false);
        self.0.parked.set(true);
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
            "title": "とい",
            "selection": "",
            "text": "ページの本文です",
        })
        .to_string();
        if self.0.hold_read.get() {
            *self.0.held_read.borrow_mut() = Some(done);
            return Ok(());
        }
        done(serde_json::to_string(&page).unwrap());
        Ok(())
    }
    fn eval(&self, script: &str, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String> {
        if script == malakt_ai::page::POLL {
            let ran = self.0.calls.borrow().iter().any(|c| c.starts_with("eval "));
            let answer = self.0.poll.borrow().clone().filter(|_| ran);
            done(
                serde_json::to_string(&answer.map_or("null".to_owned(), |v| v.to_string()))
                    .unwrap(),
            );
        } else if script == malakt_mahoz::artifact_snapshot::POLL {
            let answer =
                serde_json::json!({"html": "<p>q7xk2mvp</p>\n", "wants": [], "mark": "h3"});
            done(serde_json::to_string(&answer.to_string()).unwrap());
        } else if script == browser::BUSY_CHECK {
            done(serde_json::to_string(&*self.0.busy.borrow()).unwrap());
        } else if script.contains("__malaktWebMcp.ready") {
            done("null".into());
        } else if script.contains("__malaktWebMcp.poll") {
            let state = self.0.page_tool.borrow().clone().unwrap_or_default();
            done(serde_json::to_string(&state.to_string()).unwrap());
        } else {
            self.0.calls.borrow_mut().push(format!("eval {script}"));
            let started = script
                .contains("__malaktWebMcp.start")
                .then(|| script.rsplit_once(", ")?.1.split_once(')'))
                .flatten();
            done(started.map_or("null".to_owned(), |(run, _)| format!("\"{run}\"")));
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
        done(!query.contains("に載"));
        Ok(())
    }
    fn move_into(&self, _window: &mut Window) -> Result<(), String> {
        self.0.calls.borrow_mut().push("move".into());
        Ok(())
    }
    fn snapshot(&self, done: Shot) -> Result<(), String> {
        assert!(self.0.visible.get(), "いた事だけは記憶している吾");
        self.0.shots.set(self.0.shots.get() + 1);
        let frame = image::Frame::new(image::RgbaImage::new(4, 3));
        done(Ok(Arc::new(RenderImage::new(vec![frame]))));
        Ok(())
    }
}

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
    slack_asked: Arc<std::sync::atomic::AtomicUsize>,
}

impl World {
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

    fn last_result(&self) -> (String, bool) {
        let sent = self.sent.lock().unwrap();
        let body = sent.last().expect("かしその当");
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
            .expect("書生というのは時々")
    }

    fn opened_by(&self, tab: u64, url: &str, popup: bool) -> Rc<Fake> {
        let events = {
            let made = self.made.borrow();
            let (_, _, events) = made
                .iter()
                .rev()
                .find(|(id, _, _)| *id == tab)
                .expect("書生というのは時々");
            events.clone()
        };
        let fake = Rc::new(Fake::default());
        *fake.url.borrow_mut() = url.to_owned();
        let route = browser::Route::new(tab, events).waiting();
        route.send(Event::Title("w3nq8tdz".into()));
        let token = browser::hand_over(Rc::new(FakeEngine(fake.clone())), route);
        self.send(
            tab,
            Event::Opened {
                url: url.to_owned(),
                popup,
                page: Ok(token),
            },
        );
        fake
    }

    fn send_through(&self, tab: u64, page: u64, event: Event) {
        let made = self.made.borrow();
        let (_, _, events) = made
            .iter()
            .rev()
            .find(|(id, _, _)| *id == tab)
            .expect("書生というのは時々");
        events.try_send((page, event)).unwrap();
    }

    fn send(&self, tab: u64, event: Event) {
        let made = self.made.borrow();
        let (_, _, events) = made
            .iter()
            .rev()
            .find(|(id, _, _)| *id == tab)
            .expect("書生というのは時々");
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
        cursor: None,
        keys,
        env: Arc::new(|_| None),
        post: Arc::new(move |_, _, body, _| {
            posted.lock().unwrap().push(body.clone());
            answers
                .lock()
                .unwrap()
                .pop_front()
                .ok_or_else(|| "感じがあったばかりである吾輩は猫".into())
        }),
        get: Arc::new(|url, _| Err(format!("かもあとで {url} を読めません"))),
        probe: Arc::new(|url, _| Err(format!("かもあとで {url} あったそうだこ"))),
        form: Arc::new(|url, _| Err(format!("かもあとで {url} 輩はここで始"))),
        gh: Arc::new(|_| Spec::shell("exit 1")),
        slack: Arc::new(move |_| {
            asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Vec::new()
        }),
        forge: Arc::new(|_, _| vec![Spec::shell("exit 1")]),
        forge_login: Arc::new(|_| None),
        forge_progress: Arc::new(|_, _| Vec::new()),
        slack_wait: std::time::Duration::from_secs(20),
        turn_grace: malakt_ai::agent::TURN_GRACE,
        agents: Arc::new(|_| Some(Vec::new())),
        whoami: Arc::new(|_| vec![Spec::shell("exit 1")]),
        gh_progress: Arc::new(|_| vec![Spec::shell("exit 1")]),
        files: std::env::temp_dir().join(format!("malakt-ai-files-{}", std::process::id())),
        staged: std::env::temp_dir().join(format!("malakt-ai-staged-{}", std::process::id())),
        warming: Default::default(),
        refreshed: Default::default(),
    };
    cx.update(|cx| {
        malakt_mahoz::init_with(store, config, cx);
        wait_for_rooms(cx);
    });
    let made = fake_browser(cx);
    World {
        sent,
        replies,
        made,
        slack_asked,
    }
}

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    let opened = common::open(cx, size(px(2400.), px(1200.)));
    cx.run_until_parked();
    opened
}

fn saved_items(cx: &mut TestAppContext) -> Vec<downloads::Item> {
    cx.update(|cx| downloads::shared(cx).read(cx).items.clone())
}

fn choose_path(cx: &mut TestAppContext, chosen: Option<std::path::PathBuf>) {
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(move |_| chosen);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn an_artifact_downloads_from_the_list_the_editor_the_page_and_the_chip(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let dir = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(downloads::DownloadDir(dir.path().to_owned())));
    let id = make_artifact(cx, None, "かっ", "<h1>かっ</h1>");
    let page = cx.update(|cx| {
        malakt_core::artifact::file_text(
            &malakt_mahoz::db::shared(cx)
                .read(cx)
                .store
                .artifact(&id)
                .unwrap(),
        )
    });
    let note = cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            db.store
                .create_artifact(
                    None,
                    "生とい",
                    malakt_core::artifact::Kind::Markdown,
                    "# 生とい\n",
                )
                .unwrap()
                .id
        })
    });
    click(cx, window, "nav-artifacts");
    let row_of = |cx: &mut TestAppContext, id: &str| {
        cx.update(|cx| {
            view.read(cx)
                .artifacts
                .iter()
                .position(|a| a.id == id)
                .unwrap()
        })
    };
    let row = row_of(cx, &id);
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", row), cx)
    });
    click(cx, window, ("artifact-download", row));
    let html = dir.path().join("かっ.html");
    assert_eq!(std::fs::read_to_string(&html).unwrap(), page);
    assert!(!cx.did_prompt_for_new_path());
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::Artifacts);
        assert!(v.error.is_none());
    });
    let items = saved_items(cx);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].path, html);
    assert_eq!(items[0].kind, downloads::Kind::File);
    assert_eq!(items[0].state, downloads::State::Done);
    assert_eq!(items[0].received, page.len() as u64);
    assert_eq!(items[0].url, malakt_core::artifact::url(&id));

    let row = row_of(cx, &note);
    ui(cx, window, |window, cx| {
        window.click_with_options(
            ("artifact-row", row),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        )
    });
    pick(cx, window, "ダウンロード");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("生とい.md")).unwrap(),
        "# 生とい\n"
    );
    assert_eq!(saved_items(cx).len(), 2);

    let row = row_of(cx, &id);
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", row), cx)
    });
    click(cx, window, ("artifact-download", row));
    choose_path(cx, None);
    assert_eq!(saved_items(cx).len(), 2);
    let again = dir.path().join("q7xk2mvp.html");
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", row), cx)
    });
    click(cx, window, ("artifact-download", row));
    choose_path(cx, Some(again.clone()));
    assert_eq!(std::fs::read_to_string(&again).unwrap(), page);
    assert_eq!(saved_items(cx)[0].path, again);

    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", row), cx)
    });
    click(cx, window, ("artifact-edit", row));
    set_editor_body(cx, window, &view, "<p>があ</p>");
    click(cx, window, "artifact-download");
    let edited = dir.path().join("w3nd8zqa.html");
    choose_path(cx, Some(edited.clone()));
    assert!(std::fs::read_to_string(&edited)
        .unwrap()
        .contains("<title>かっ</title><p>があ</p>"));
    assert_eq!(artifact_body(cx, &id).as_deref(), Some("<h1>かっ</h1>"));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::ArtifactEdit));
    click(cx, window, "artifact-cancel");
    press(cx, window, "escape");

    cx.update(|cx| {
        downloads::shared(cx).update(cx, |d, cx| {
            d.set_rules(
                Rules {
                    ask: true,
                    ..Default::default()
                },
                cx,
            )
            .unwrap()
        })
    });
    toggle_bots(cx, window);
    let url = malakt_mahoz::artifact::page_url(&note);
    let tab = open_page(cx, window, &url);
    assert_eq!(*world.fake(tab).url.borrow(), url);
    click(cx, window, "browser-artifact-download");
    let shown = dir.path().join("p4tq9hcz.md");
    choose_path(cx, Some(shown.clone()));
    assert_eq!(std::fs::read_to_string(&shown).unwrap(), "# 生とい\n");
    assert!(visible(cx, window, "downloads"));
    press(cx, window, "escape");
    click(cx, window, "browser-artifact-html");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(100));
    cx.run_until_parked();
    let rendered = dir.path().join("m4kd7w2q.html");
    choose_path(cx, Some(rendered.clone()));
    assert_eq!(
        std::fs::read_to_string(&rendered).unwrap(),
        "<p>q7xk2mvp</p>\n"
    );
    press(cx, window, "escape");
    let web = open_page(cx, window, "https://ij8nrifm.example/");
    assert_ne!(web, tab);
    assert!(!found(cx, window, "browser-artifact-download"));

    let task = task_with(cx, &format!("{}\n表", malakt_core::artifact::url(&id)));
    open_task(cx, window, &view, &task);
    ui(cx, window, |window, cx| {
        window.click_with_options(
            ("artifact-chip", 0usize),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        )
    });
    pick(cx, window, "ダウンロード");
    let chipped = dir.path().join("x8vb2kfm.html");
    choose_path(cx, Some(chipped.clone()));
    assert_eq!(std::fs::read_to_string(&chipped).unwrap(), page);
    assert_eq!(saved_items(cx)[0].path, chipped);
    assert_eq!(saved_items(cx).len(), 7);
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
    cx.update_window(window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.run_until_parked();
}

fn visible(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
) -> bool {
    let mut shown = false;
    ui(cx, window, |window, _| shown = window.find(id).visible());
    shown
}

fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: impl Into<gpui_kit::ElementId>) {
    ui(cx, window, |window, cx| window.click(id, cx));
}

fn press(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    ui(cx, window, |window, cx| window.press(key, cx));
}

fn input(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    ui(cx, window, |window, cx| window.input(text, cx));
}

fn press_keys(cx: &mut TestAppContext, window: AnyWindowHandle, keys: &[&str]) {
    ui(cx, window, |window, cx| {
        for key in keys {
            window.press(key, cx);
        }
    });
}

fn input_and_press(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str, key: &str) {
    ui(cx, window, |window, cx| {
        window.input(text, cx);
        window.press(key, cx);
    });
}

fn double_click(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
) {
    ui(cx, window, |window, cx| window.double_click(id, cx));
}

fn pick(cx: &mut TestAppContext, window: AnyWindowHandle, label: &str) {
    ui(cx, window, |window, cx| {
        let center = window.find_by_label(label).bounds().center();
        window.pointer_move(center, None, cx);
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
    });
}

fn found(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
) -> bool {
    let mut there = false;
    ui(cx, window, |window, _| {
        there = window.try_find(id).is_some()
    });
    there
}

fn open_shell(cx: &mut TestAppContext, window: AnyWindowHandle) {
    toggle_bots(cx, window);
    click(cx, window, "ai-menu");
    press_keys(cx, window, &["down", "down", "enter"]);
}

fn terms<R>(cx: &mut TestAppContext, f: impl FnOnce(&Terms) -> R) -> R {
    cx.update(|cx| f(term::shared(cx).read(cx)))
}

fn task_with(cx: &mut TestAppContext, description: &str) -> String {
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            let draft = TaskDraft {
                title: "んと見".into(),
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

const ON_LINK: Point<Pixels> = point(px(14.), px(10.));

#[gpui_kit::test]
fn a_link_in_the_task_detail_opens_in_a_browser_tab(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let id = task_with(cx, "[れてぷうわり](https://ij8nrifm.example/doc)");
    open_task(cx, window, &view, &id);
    ui(cx, window, |window, cx| {
        window.click_at("detail-description", ON_LINK, cx)
    });
    let (tab, url) = terms(cx, |t| {
        let page = t.active_page().expect("かったから別段恐ろしいと");
        (page.id, page.url.clone())
    });
    assert_eq!(url, "https://ij8nrifm.example/doc");
    assert!(cx.update(|cx| view.read(cx).editing.is_none()));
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
    assert!(fake.visible.get(), "る吾輩はここで始め");
    let placed = fake.bounds.get().expect("かもあとで聞");
    assert!(placed.size.width > px(100.) && placed.size.height > px(100.));
}

#[gpui_kit::test]
fn a_task_url_opens_in_a_browser_tab(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let id = cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            let draft = TaskDraft {
                title: "んと見".into(),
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
    press(cx, window, "escape");
    click(cx, window, ("task-url", 1usize));
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.url.clone())),
        Some("https://ij8nrifm.example/b".to_owned())
    );
}

#[gpui_kit::test]
fn a_right_click_on_a_link_offers_where_to_open(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let id = task_with(cx, "[れてぷうわり](https://ij8nrifm.example/doc)");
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
    assert!(terms(cx, |t| t.pages.is_empty()));
    assert!(cx.update(|cx| browser::menus_open(cx)));
    press_keys(cx, window, &["down", "enter"]);
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.url.clone())),
        Some("https://ij8nrifm.example/doc".to_owned())
    );
}

#[gpui_kit::test]
fn the_url_bar_opens_what_is_typed(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    open_shell(cx, window);
    add_tab(cx, window, "ブラウザ");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(cx, window, "ij8nrifm.example/a", "enter");
    let fake = world.fake(tab);
    assert!(fake
        .calls
        .borrow()
        .contains(&"load https://ij8nrifm.example/a".to_owned()));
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
    assert!(visible(cx, window, "browser-stop"));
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
    click(cx, window, "browser-back");
    click(cx, window, "browser-reload");
    let calls = fake.calls.borrow().clone();
    assert!(
        calls.ends_with(&["back".to_owned(), "reload".to_owned()]),
        "{calls:?}"
    );
    world.send(tab, Event::NewTab("https://ij8nrifm.example/b".into()));
    ui(cx, window, |_, _| {});
    assert_eq!(terms(cx, |t| t.pages.len()), 2);
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.url.clone())),
        Some("https://ij8nrifm.example/b".to_owned())
    );
}

#[gpui_kit::test]
fn a_page_opens_without_the_ai_tab(cx: &mut TestAppContext) {
    let (_world, window, _view) = start_with_chat(cx);
    assert!(!found(cx, window, "ai-shell"));
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    assert_eq!(
        cx.update(|cx| ai::shared(cx).read(cx).shell_place),
        ShellPlace::Docked
    );
    ui(cx, window, |window, _| {
        assert!(window.find(("browser-tab", tab as usize)).visible());
        assert!(
            window.try_find("term-tab-ai").is_none(),
            "AI であるしかしその"
        );
    });
    click(cx, window, "term-new");
    press_keys(cx, window, &["down", "enter"]);
    assert_eq!(terms(cx, |t| (t.ai_shown, t.active)), (true, None));
    ui(cx, window, |window, _| {
        assert!(window.find("term-tab-ai").visible());
        assert!(window.find("ai-shell-prompt").visible());
    });
    click(cx, window, "term-close-ai");
    assert_eq!(terms(cx, |t| (t.ai_shown, t.active)), (false, Some(tab)));
    ui(cx, window, |window, _| {
        assert!(window.try_find("term-tab-ai").is_none());
        assert!(window.find(("browser-tab", tab as usize)).visible());
    });
    click(cx, window, ("term-close", tab as usize));
    assert_eq!(
        cx.update(|cx| ai::shared(cx).read(cx).shell_place),
        ShellPlace::Closed
    );
    ui(cx, window, |window, _| {
        assert!(window.try_find("ai-shell").is_none());
        assert!(window.find("ai-chat").visible(), "ある吾輩は猫である名");
    });
}

#[gpui_kit::test]
fn the_page_hides_when_something_is_over_it(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    toggle_bots(cx, window);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    let fake = world.fake(tab);
    assert!(fake.visible.get());
    cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.show_ai(cx)));
    click(cx, window, "term-tab-ai");
    assert!(!fake.visible.get());
    click(cx, window, ("browser-tab", tab as usize));
    assert!(fake.visible.get());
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
    shell_menu(cx, window, "パネルを隠す");
    assert!(!fake.visible.get());
    cx.update_window(window, |_, window, cx| {
        browser::open("https://ij8nrifm.example/", window, cx)
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    assert_eq!(terms(cx, |t| t.pages.len()), 1);
    assert!(fake.visible.get());
    click(cx, window, ("term-close", tab as usize));
    assert!(fake.dropped.get());
    assert!(terms(cx, |t| t.pages.is_empty() && t.active.is_none()));
}

fn open_a_bottom_left_card_beside_a_pane(
    cx: &mut TestAppContext,
    side: malakt_core::panes::Dir,
    offer: fn(&mut MainView, &mut gpui_kit::Context<MainView>),
    close: &'static str,
    under: bool,
) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            let id = v.split_pane(side, window, cx);
            v.pane_pick = None;
            v.put_term_in_pane(id, window, cx);
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let first = open_page(cx, window, "https://ij8nrifm.example/a");
    let second = open_page(cx, window, "https://ij8nrifm.example/b");
    assert!(world.fake(second).visible.get());
    cx.update_window(window, |_, _, cx| view.update(cx, offer))
        .unwrap();
    ui(cx, window, |_, _| {});
    assert_eq!(world.fake(second).visible.get(), !under);
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(first), cx)));
    ui(cx, window, |_, _| {});
    assert_eq!(world.fake(first).visible.get(), !under);
    click(cx, window, close);
    ui(cx, window, |_, _| {});
    assert!(world.fake(first).visible.get());
}

fn the_update_note(view: &mut MainView, cx: &mut gpui_kit::Context<MainView>) {
    view.offer_update_note(None, cx)
}

#[gpui_kit::test]
fn a_page_under_the_update_note_hides_until_it_closes(cx: &mut TestAppContext) {
    let left = malakt_core::panes::Dir::Left;
    open_a_bottom_left_card_beside_a_pane(cx, left, the_update_note, "update-note-x", true);
}

#[gpui_kit::test]
fn a_page_clear_of_the_update_note_stays_on_screen(cx: &mut TestAppContext) {
    let right = malakt_core::panes::Dir::Right;
    open_a_bottom_left_card_beside_a_pane(cx, right, the_update_note, "update-note-x", false);
}

#[gpui_kit::test]
fn a_page_under_the_tutorial_welcome_hides_until_it_closes(cx: &mut TestAppContext) {
    let left = malakt_core::panes::Dir::Left;
    open_a_bottom_left_card_beside_a_pane(
        cx,
        left,
        MainView::offer_tutorial,
        "tutorial-card-x",
        true,
    );
}

#[gpui_kit::test]
fn the_page_stays_on_screen_behind_a_menu(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    let fake = world.fake(tab);
    assert!(fake.visible.get());
    click(cx, window, "term-new");
    assert!(cx.update(|cx| browser::menus_open(cx)));
    assert_eq!(fake.shots.get(), 1);
    assert!(!fake.visible.get());
    assert!(terms(cx, |t| t.page(tab).is_some_and(|p| p.shot.is_some())));
    press(cx, window, "escape");
    assert!(!cx.update(|cx| browser::menus_open(cx)));
    assert!(fake.visible.get());
    click(cx, window, "term-new");
    assert_eq!(fake.shots.get(), 1);
    assert!(!fake.visible.get());
    press(cx, window, "escape");
    assert!(fake.visible.get());
    world.send(tab, Event::Pointer(true));
    cx.run_until_parked();
    assert!(terms(cx, |t| t.page(tab).is_some_and(|p| p.shot.is_none())));
    world.send(tab, Event::Pointer(false));
    cx.run_until_parked();
    assert_eq!(fake.shots.get(), 2);
    assert!(terms(cx, |t| t.page(tab).is_some_and(|p| p.shot.is_some())));
    world.send(
        tab,
        Event::Load {
            done: true,
            url: "https://ij8nrifm.example/next".into(),
        },
    );
    cx.run_until_parked();
    assert!(terms(cx, |t| t.page(tab).is_some_and(|p| p.shot.is_none())));
    click(cx, window, "term-new");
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
    press(cx, window, "escape");
    assert!(fake.visible.get());
    assert!(terms(cx, |t| t.page(tab).is_some_and(|p| p.shot.is_none())));
}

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
    assert!(world.made.borrow().is_empty(), "所でニャーニャー泣い");
    open_shell(cx, window);
    click(cx, window, ("browser-tab", tabs[1].0 as usize));
    assert_eq!(world.made.borrow().len(), 1);
    assert!(world.fake(tabs[1].0).visible.get());
    click(cx, window, ("term-close", tabs[1].0 as usize));
    let saved = cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .setting("browser.tabs")
            .unwrap()
    });
    assert_eq!(saved.as_deref(), Some(r#"["https://ij8nrifm.example/a"]"#));
}

#[gpui_kit::test]
fn tab_numbers_continue_after_a_restart(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let _world = start(cx, Store::open(&path).unwrap());
    let (window, _view) = open(cx);
    let kept = open_page(cx, window, "https://ij8nrifm.example/a");
    let closed = open_page(cx, window, "https://ij8nrifm.example/b");
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.group_tabs(vec![kept], None, cx)));
    let group = terms(cx, |t| t.groups[0].id);
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.end(closed, cx)));

    let mut again = cx.new_app();
    std::mem::forget(again.clone());
    let _again = start(&mut again, Store::open(&path).unwrap());
    let tabs = terms(&mut again, |t| {
        t.pages
            .iter()
            .map(|p| (p.id, p.url.clone()))
            .collect::<Vec<_>>()
    });
    assert_eq!(tabs, [(kept, "https://ij8nrifm.example/a".to_owned())]);
    assert_eq!(terms(&mut again, |t| t.groups[0].id), group);
    let new = again.update(|cx| {
        term::shared(cx).update(cx, |t, cx| t.open_page("https://ij8nrifm.example/c", cx))
    });
    assert!(new.expect("タブが開く") > group.max(closed));
}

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
    toggle_bots(cx, window);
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

#[gpui_kit::test]
fn the_ai_calls_a_tool_that_the_page_offers(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = start_chat(cx);
    world.call(
        "browser",
        json!({"action": "open", "url": "https://ij8nrifm.example/doc"}),
        "とそれは書",
    );
    say(cx, window, &pane, "人間中で一番");
    let opened: Value = serde_json::from_str(&world.last_result().0).unwrap();
    let tab = opened["tab"].as_u64().expect("タブが開く");
    *world.fake(tab).page_tool.borrow_mut() =
        Some(json!({"done": true, "result": r#"{"added":"q7xk2mvp"}"#}));
    world.call(
        "call_page_tool",
        json!({"tab": tab, "name": "q7xk2mvp", "input": {"v": "w3nd8kfa"}}),
        "という考も",
    );
    say(cx, window, &pane, "名前はまだ無いどこで");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    let answered: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(answered["result"]["added"], "q7xk2mvp");
    assert!(world
        .fake(tab)
        .calls
        .borrow()
        .iter()
        .any(|c| c.contains(r#"start("q7xk2mvp", {"v":"w3nd8kfa"}, "#)));
}

#[gpui_kit::test]
fn the_ai_opens_and_reads_a_page(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = start_chat(cx);
    world.call(
        "browser",
        json!({"action": "open", "url": "https://ij8nrifm.example/doc"}),
        "とそれは書",
    );
    say(cx, window, &pane, "人間中で一番");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    let opened: Value = serde_json::from_str(&result).unwrap();
    let tab = opened["tab"].as_u64().expect("タブが開く");
    assert_eq!(terms(cx, |t| t.active), None);
    assert!(!world.fake(tab).visible.get());
    world.call("read_browser", json!({"tab": tab}), "という考も");
    say(cx, window, &pane, "名前はまだ無いどこで");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    let page: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(page["text"], "ページの本文です");
    assert_eq!(page["tab"], tab);
    let sent = world.sent.lock().unwrap();
    let first = sent
        .iter()
        .rev()
        .find(|body| body.to_string().contains("名前はまだ無いどこで"))
        .expect("かしその当")
        .to_string();
    assert!(first.contains("\"name\":\"delegate\""), "{first}");
    assert!(first.contains("terminal, shell, browser"), "{first}");
    drop(sent);
    world.call("browser", json!({"action": "list"}), "一覧です");
    say(cx, window, &pane, "タブは？");
    let (result, _) = world.last_result();
    assert!(result.contains("https://ij8nrifm.example/doc"), "{result}");
    world.call(
        "browser",
        json!({"action": "close", "tab": tab}),
        "であるしか",
    );
    say(cx, window, &pane, "してい");
    assert!(terms(cx, |t| t.pages.is_empty()));
}

#[gpui_kit::test]
fn a_tab_number_that_is_gone_is_answered_with_the_open_tabs(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = start_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    let gone = tab + 100;
    for (name, args) in [
        ("read_browser", json!({"tab": gone})),
        ("browser", json!({"action": "reload", "tab": gone})),
    ] {
        world.call(name, args, "という考も");
        say(cx, window, &pane, "名前はまだ無いどこで");
        let (result, failed) = world.last_result();
        assert!(failed, "{result}");
        let (head, rest) = result.split_once('\n').expect("一覧は 2 行目");
        assert!(
            head.ends_with(&format!("タブ {gone} はありません")),
            "{head}"
        );
        let list = &rest[rest.find('[').expect("一覧がある")..=rest.rfind(']').unwrap()];
        let list: Value = serde_json::from_str(list).unwrap();
        assert_eq!(list[0]["tab"], tab);
        assert_eq!(list[0]["url"], "https://ij8nrifm.example/");
    }
    world.call("read_browser", json!({"tab": tab}), "猫である");
    say(cx, window, &pane, "吾輩は");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
}

#[gpui_kit::test]
fn zooming_the_page_shows_the_zoom_level(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    let fake = world.fake(tab);
    assert!(!found(cx, window, "browser-zoom"));
    world.send(tab, Event::Zoom(Zoom::In));
    world.send(tab, Event::Zoom(Zoom::In));
    ui(cx, window, |_, _| {});
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().zoom), 1.25);
    assert!(fake
        .calls
        .borrow()
        .ends_with(&["zoom 1.1".to_owned(), "zoom 1.25".to_owned()]));
    assert!(visible(cx, window, "browser-zoom"));
    assert_eq!(browser::zoom_label(1.25), "125%");
    cx.executor()
        .advance_clock(browser::ZOOM_SHOWN + std::time::Duration::from_secs(1));
    assert!(visible(cx, window, "browser-zoom"));
    assert!(!terms(cx, |t| t.page(tab).unwrap().zoom_recent));
    click(cx, window, "browser-zoom");
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().zoom), 1.0);
    assert_eq!(fake.calls.borrow().last().unwrap(), "zoom 1");
    assert!(visible(cx, window, "browser-zoom"));
    cx.executor()
        .advance_clock(browser::ZOOM_SHOWN + std::time::Duration::from_secs(1));
    assert!(!found(cx, window, "browser-zoom"));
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

#[gpui_kit::test]
fn the_ai_zooms_the_page(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = start_chat(cx);
    world.call(
        "browser",
        json!({"action": "open", "url": "https://ij8nrifm.example/doc"}),
        "とそれは書",
    );
    say(cx, window, &pane, "人間中で一番");
    let (result, _) = world.last_result();
    let opened: Value = serde_json::from_str(&result).unwrap();
    let tab = opened["tab"].as_u64().expect("タブが開く");
    world.call(
        "browser",
        json!({"action": "zoom_in", "tab": tab}),
        "いた事だけは記",
    );
    say(cx, window, &pane, "じめした所でニャ");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    assert!(result.contains("110%"), "{result}");
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().zoom), 1.1);
    world.call(
        "browser",
        json!({"action": "zoom_reset", "tab": tab}),
        "獰悪な種族",
    );
    say(cx, window, &pane, "だけは記憶し");
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().zoom), 1.0);
}

#[gpui_kit::test]
fn a_middle_click_opens_the_link_in_a_small_window(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    world.send(tab, Event::Popup("https://ij8nrifm.example/b".into()));
    world.send(tab, Event::NewTab("https://ij8nrifm.example/b".into()));
    cx.run_until_parked();
    let small = terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id))
        .expect("と見当がつかぬ何でも薄暗いじめ");
    assert_eq!(terms(cx, |t| t.pages.len()), 2);
    assert_eq!(terms(cx, |t| t.order()), vec![tab]);
    assert_eq!(terms(cx, |t| t.active), Some(tab));
    let popup = other_window(cx, window).expect("いう話であるしかしその");
    ui(cx, popup, |window, _| {
        assert!(window.find("popup-dock").visible());
        assert!(window.find("popup-title").visible());
        assert!(window.find("browser-page").visible());
    });
    let fake = world.fake(small);
    assert!(fake.visible.get(), "事だけは記憶している吾輩はここで始め");
    assert!(
        world.fake(tab).visible.get(),
        "かりは何だかフワフワした感じがあ"
    );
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
    click(cx, popup, "popup-back");
    assert!(fake.calls.borrow().contains(&"back".to_owned()));
    assert!(visible(cx, popup, "browser-zoom"));
    cx.update_window(popup, |_, window, cx| window.click("popup-dock", cx))
        .unwrap();
    cx.run_until_parked();
    assert!(
        fake.dropped.get(),
        "である名前はまだ無いどこで生れたかとんと"
    );
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
    assert_eq!(terms(cx, |t| t.order()), vec![tab, small]);
    assert_eq!(terms(cx, |t| t.active), Some(small));
    assert!(visible(cx, window, ("browser-tab", small as usize)));
    let docked = world.fake(small);
    assert!(docked.visible.get(), "ある名前はまだ無いどこで");
    assert_eq!(docked.url.borrow().as_str(), "https://ij8nrifm.example/b2");
    assert_eq!(terms(cx, |t| t.page(small).unwrap().zoom), 1.1);
    world.send(tab, Event::Popup("https://ij8nrifm.example/c".into()));
    cx.run_until_parked();
    let other =
        terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id)).expect("という人間中で");
    let saved = store(cx, |s| s.setting("browser.tabs").unwrap());
    assert_eq!(
        saved.as_deref(),
        Some(r#"["https://ij8nrifm.example/","https://ij8nrifm.example/b2"]"#)
    );
    let popup = other_window(cx, window).expect("いう話であるしかしその");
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

#[gpui_kit::test]
fn opening_in_a_new_window_opens_a_window_not_a_tab(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    let windows = |cx: &mut TestAppContext| cx.update(|cx| cx.windows().len());
    let popups =
        |cx: &mut TestAppContext| terms(cx, |t| t.pages.iter().filter(|p| p.popup).count());

    world.send(tab, Event::WindowHint(WindowHint::Pressed));
    world.send(tab, Event::NewTab("https://ij8nrifm.example/b".into()));
    cx.run_until_parked();
    assert_eq!(popups(cx), 1, "人間中で一番獰悪な種族");
    assert_eq!(windows(cx), 2);
    assert_eq!(terms(cx, |t| t.order()), vec![tab], "かりは何だかフ");
    assert_eq!(terms(cx, |t| t.active), Some(tab));

    world.send(
        tab,
        Event::WindowHint(WindowHint::Menu(Some("https://ij8nrifm.example/c".into()))),
    );
    world.send(tab, Event::NewTab("https://ij8nrifm.example/c".into()));
    cx.run_until_parked();
    assert_eq!(popups(cx), 2);
    assert_eq!(windows(cx), 3);
    assert_eq!(terms(cx, |t| t.order()), vec![tab], "かりは何だかフ");

    world.send(tab, Event::WindowHint(WindowHint::Pressed));
    world.send(tab, Event::Focused);
    world.send(tab, Event::NewTab("https://ij8nrifm.example/e".into()));
    cx.run_until_parked();
    assert_eq!(popups(cx), 2);
    assert_eq!(terms(cx, |t| t.order()).len(), 2, "タブで開く");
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

#[gpui_kit::test]
fn the_ai_sees_and_closes_a_small_window(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = start_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    world.send(tab, Event::Popup("https://ij8nrifm.example/b".into()));
    cx.run_until_parked();
    let small = terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id))
        .expect("と見当がつかぬ何でも薄暗いじめ");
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
        "であるしか",
    );
    say(cx, window, &pane, "してい");
    assert!(terms(cx, |t| t.page(small).is_none()));
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
}

fn other_window(cx: &mut TestAppContext, window: AnyWindowHandle) -> Option<AnyWindowHandle> {
    cx.update(|cx| cx.windows())
        .into_iter()
        .find(|w| *w != window)
}

fn start_with_chat(cx: &mut TestAppContext) -> (World, AnyWindowHandle, Entity<MainView>) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    toggle_bots(cx, window);
    (world, window, view)
}

fn start_chat(
    cx: &mut TestAppContext,
) -> (World, AnyWindowHandle, Entity<MainView>, Entity<AiPane>) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    (world, window, view, pane)
}

fn open_page(cx: &mut TestAppContext, window: AnyWindowHandle, url: &str) -> u64 {
    cx.update_window(window, |_, window, cx| browser::open(url, window, cx))
        .unwrap();
    ui(cx, window, |_, _| {});
    terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く")
}

fn start_page(cx: &mut TestAppContext, window: AnyWindowHandle, url: &str) -> u64 {
    cx.update_window(window, |_, window, cx| {
        browser::open(url, window, cx);
        window.render_frame(cx);
    })
    .unwrap();
    terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く")
}

#[gpui_kit::test]
fn a_closed_page_ends_and_reopens_from_its_address(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    let kept = open_page(cx, window, "https://ij8nrifm.example/a");
    let tab = open_page(cx, window, "https://ij8nrifm.example/b");
    let fake = world.fake(tab);
    click(cx, window, ("term-close", tab as usize));
    assert!(fake.dropped.get());
    assert_eq!(
        terms(cx, |t| (t.order(), t.background(), t.pages.len())),
        (vec![kept], vec![], 1)
    );
    ui(cx, window, |window, _| {
        assert!(window.try_find("term-background").is_none());
    });
    let back = cx
        .update(|cx| term::shared(cx).update(cx, |t, cx| t.reopen_page(cx)))
        .expect("吾輩は猫である");
    assert_eq!(
        terms(cx, |t| t.page(back).map(|p| p.url.clone())).as_deref(),
        Some("https://ij8nrifm.example/b")
    );
}

#[gpui_kit::test]
fn a_tab_closed_while_its_page_is_made_stays_closed(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    let tab = start_page(cx, window, "https://ij8nrifm.example/a");
    assert!(world.made.borrow().is_empty(), "だ無いどこで生れたかと");
    cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.end(tab, cx)));
    ui(cx, window, |_, _| {});
    assert!(terms(cx, |t| t.pages.is_empty()));
    assert!(world.fake(tab).dropped.get(), "思わなかったただ彼の掌に");
    let next = open_page(cx, window, "https://ij8nrifm.example/b");
    assert!(world.fake(next).visible.get());
}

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

#[gpui_kit::test]
fn browser_keys_work_inside_the_page(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    open_shell(cx, window);
    let tab = open_page(cx, window, "https://ij8nrifm.example/a");
    let fake = world.fake(tab);
    press_in_page(cx, &world, window, tab, key("ctrl-e", "cmd-e"));
    assert!(!fake
        .calls
        .borrow()
        .contains(&format!("eval {}", malakt_mahoz::artifact_direct::TOGGLE)));
    press_in_page(cx, &world, window, tab, key("ctrl-r", "cmd-r"));
    press_in_page(cx, &world, window, tab, key("f5", "cmd-shift-r"));
    press_in_page(cx, &world, window, tab, key("alt-left", "cmd-["));
    press_in_page(cx, &world, window, tab, key("alt-right", "cmd-]"));
    let calls = fake.calls.borrow().clone();
    let steps: Vec<&String> = calls
        .iter()
        .filter(|c| ["reload", "back", "forward"].contains(&c.as_str()))
        .collect();
    assert_eq!(steps, ["reload", "reload", "back", "forward"], "{calls:?}");
    press_in_page(cx, &world, window, tab, "ctrl-shift-alt-x");
    assert_eq!(fake.calls.borrow().len(), calls.len());

    press_in_page(cx, &world, window, tab, key("ctrl-t", "cmd-t"));
    let blank = terms(cx, |t| t.active_page().map(|p| (p.id, p.url.clone())));
    let (blank, url) = blank.expect("は猫である名前はまだ");
    assert_ne!(blank, tab);
    assert_eq!(url, browser::BLANK);
    press_in_page(cx, &world, window, tab, "ctrl-tab");
    assert_eq!(terms(cx, |t| t.active), None, "書生とい AI たしかもあと");
    press(cx, window, key("ctrl-2", "cmd-2"));
    assert_eq!(terms(cx, |t| t.active), Some(tab));
    assert_eq!(
        fake.calls.borrow().last().map(String::as_str),
        Some("focus")
    );
    press_in_page(cx, &world, window, tab, "ctrl-shift-tab");
    assert_eq!(terms(cx, |t| t.active), None);
    press(cx, window, key("ctrl-9", "cmd-9"));
    assert_eq!(terms(cx, |t| t.active), Some(blank), "9 は最後のタブ");

    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(tab), cx)));
    ui(cx, window, |_, _| {});
    press_in_page(cx, &world, window, tab, key("ctrl-w", "cmd-w"));
    assert!(terms(cx, |t| !t.order().contains(&tab)), "タブを閉じる");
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

#[gpui_kit::test]
fn ctrl_l_moves_to_the_url_bar_and_ctrl_r_reloads_the_page(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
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
    input_and_press(cx, window, "hi9ytqa4.example", "enter");
    assert!(fake
        .calls
        .borrow()
        .contains(&"load https://hi9ytqa4.example".to_owned()));
    let before = fake.calls.borrow().len();
    click(cx, window, "browser-url");
    press(cx, window, key("ctrl-r", "cmd-r"));
    assert_eq!(
        fake.calls.borrow()[before..],
        ["focus_parent".to_owned(), "reload".to_owned()]
    );
}

#[gpui_kit::test]
fn a_click_on_the_url_bar_selects_the_whole_url(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/a");
    let fake = world.fake(tab);
    click(cx, window, "browser-url");
    input_and_press(cx, window, "hi9ytqa4.example", "enter");
    assert!(
        fake.calls
            .borrow()
            .contains(&"load https://hi9ytqa4.example".to_owned()),
        "{:?}",
        fake.calls.borrow()
    );
}

#[gpui_kit::test]
fn an_empty_url_bar_takes_what_is_typed(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, browser::BLANK);
    assert_eq!(bar(cx, window), "");
    input(cx, window, "q7xk2mvp");
    assert_eq!(bar(cx, window), "q7xk2mvp");
    press_keys(cx, window, &["backspace", "backspace"]);
    assert_eq!(bar(cx, window), "q7xk2m");
    input(cx, window, ".example");
    assert_eq!(bar(cx, window), "q7xk2m.example");
    press(cx, window, "enter");
    assert!(world
        .fake(tab)
        .calls
        .borrow()
        .contains(&"load https://q7xk2m.example".to_owned()));
}

#[gpui_kit::test]
fn a_click_on_an_empty_url_bar_takes_the_keys_from_the_page(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, browser::BLANK);
    let fake = world.fake(tab);
    let before = fake.calls.borrow().len();
    click(cx, window, "browser-url");
    assert_eq!(fake.calls.borrow()[before..], ["focus_parent".to_owned()]);
    input_and_press(cx, window, "q7xk2mvp.example", "enter");
    assert!(fake
        .calls
        .borrow()
        .contains(&"load https://q7xk2mvp.example".to_owned()));
}

#[gpui_kit::test]
fn ctrl_f_finds_in_the_page(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/a");
    let fake = world.fake(tab);
    press_in_page(cx, &world, window, tab, key("ctrl-f", "cmd-f"));
    assert!(visible(cx, window, "browser-find"));
    input(cx, window, "例");
    press(cx, window, "enter");
    press(cx, window, "shift-enter");
    let calls = fake.calls.borrow().clone();
    let finds: Vec<&String> = calls.iter().filter(|c| c.starts_with("find")).collect();
    assert_eq!(
        finds,
        ["find 例 from top", "find 例 next", "find 例 previous"],
        "{calls:?}"
    );
    assert!(!found(cx, window, "browser-find-missing"));
    input(cx, window, "に載");
    ui(cx, window, |_, _| {});
    assert!(visible(cx, window, "browser-find-missing"));
    press_in_page(cx, &world, window, tab, key("f3", "cmd-g"));
    assert!(fake
        .calls
        .borrow()
        .last()
        .is_some_and(|c| c.ends_with("next")));
    click(cx, window, "browser-find-input");
    press(cx, window, "escape");
    assert!(!found(cx, window, "browser-find"));
    assert_eq!(
        fake.calls.borrow().last().map(String::as_str),
        Some("focus")
    );
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    assert!(visible(cx, window, "browser-print"));
}

#[gpui_kit::test]
fn app_keys_work_inside_the_page(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    toggle_bots(cx, window);
    let tab = open_page(cx, window, "https://ij8nrifm.example/a");
    let fullscreen = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.is_fullscreen())
            .unwrap()
    };
    assert!(!fullscreen(cx));
    cx.update_window(window, |_, window, _| window.activate_window())
        .unwrap();
    press_in_page(cx, &world, window, tab, key("f11", "ctrl-cmd-f"));
    assert!(fullscreen(cx), "当がつかぬ何");
    press_in_page(cx, &world, window, tab, key("ctrl-j", "cmd-alt-l"));
    ui(cx, window, |window, _| {
        assert!(
            window.find("downloads").visible(),
            "ものを見たしかもあとで聞"
        )
    });
    press(cx, window, "escape");
    assert!(!found(cx, window, "downloads"));
    assert!(
        cx.update(|cx| view.read(cx).ai_open),
        "ダウンロードのキーでは AI bot しかもあと"
    );
    #[cfg(target_os = "macos")]
    press_in_page(cx, &world, window, tab, "cmd-j");
    #[cfg(target_os = "macos")]
    assert!(!cx.update(|cx| view.read(cx).ai_open), "AI bot を閉じる");
}

#[gpui_kit::test]
fn the_small_window_bar_has_the_window_menu(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    world.send(tab, Event::Popup("https://ij8nrifm.example/b".into()));
    cx.run_until_parked();
    let small = terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id))
        .expect("と見当がつかぬ何でも薄暗いじめ");
    let popup = other_window(cx, window).expect("いう話であるしかしその");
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
    assert!(!fake.visible.get(), "輩は猫である名前はまだ無い");
    cx.update_window(popup, |_, window, cx| {
        window.render_frame(cx);
        window.press("up", cx);
        window.press("up", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(fake.dropped.get());
    assert!(terms(cx, |t| t.page(small).is_none()));
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
}

#[gpui_kit::test]
fn the_small_window_takes_the_browser_keys(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    world.send(tab, Event::Popup("https://ij8nrifm.example/b".into()));
    cx.run_until_parked();
    let small = terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id))
        .expect("と見当がつかぬ何でも薄暗いじめ");
    let popup = other_window(cx, window).expect("いう話であるしかしその");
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
    press_in_page(cx, &world, popup, small, key("ctrl-p", "cmd-p"));
    assert!(visible(cx, popup, "browser-print"));
    assert!(!fake.visible.get(), "は記憶している吾輩はここで始");
    click(cx, popup, "browser-print-printer");
    press(cx, popup, "enter");
    assert!(fake.calls.borrow().contains(&"print".to_owned()));
    assert!(!found(cx, popup, "browser-print"));
    assert!(fake.visible.get(), "という話であるしかしそ");
    assert_eq!(
        world.fake(tab).calls.borrow().len(),
        tab_calls,
        "いどこで生れたかとんと"
    );
    press_in_page(cx, &world, popup, small, key("ctrl-f", "cmd-f"));
    assert!(visible(cx, popup, "browser-find"));
    input(cx, popup, "例");
    press(cx, popup, "enter");
    let finds: Vec<String> = fake
        .calls
        .borrow()
        .iter()
        .filter(|c| c.starts_with("find"))
        .cloned()
        .collect();
    assert_eq!(finds, ["find 例 from top", "find 例 next"]);
    press(cx, popup, "escape");
    assert!(!found(cx, popup, "browser-find"));
    world.send(small, Event::Focused);
    ui(cx, popup, |_, _| {});
    world.send(small, Event::Key(key("ctrl-w", "cmd-w").into()));
    cx.run_until_parked();
    assert!(fake.dropped.get());
    assert!(terms(cx, |t| t.page(small).is_none()));
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
}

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

fn move_page(world: &World, tab: u64, url: &str, event: Event) {
    *world.fake(tab).url.borrow_mut() = url.to_owned();
    world.send(tab, event);
}

#[gpui_kit::test]
fn the_url_bar_follows_the_page_after_going_back_into_it(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/a");
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/a");
    click(cx, window, "browser-url");
    world.send(tab, Event::Focused);
    ui(cx, window, |_, _| {});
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
    move_page(
        &world,
        tab,
        "https://ij8nrifm.example/c",
        load(true, "https://ij8nrifm.example/c"),
    );
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/c");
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

#[gpui_kit::test]
fn the_url_bar_keeps_only_what_is_being_typed(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/a");
    click(cx, window, "browser-url");
    move_page(&world, tab, "https://ij8nrifm.example/b", Event::Moved);
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/b", "くとそれは");
    input(cx, window, "rust gpui");
    move_page(&world, tab, "https://ij8nrifm.example/c", Event::Moved);
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "rust gpui", "だこの書生とい");
    world.fake(tab).history.set((true, false));
    world.send(tab, Event::Title("C".into()));
    ui(cx, window, |_, _| {});
    click(cx, window, "browser-back");
    assert!(world.fake(tab).calls.borrow().contains(&"back".to_owned()));
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/c");
    move_page(&world, tab, "https://ij8nrifm.example/b", Event::Moved);
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/b");
}

#[gpui_kit::test]
fn the_url_bar_shows_the_tab_that_is_switched_to(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let a = open_page(cx, window, "https://ij8nrifm.example/a");
    let b = open_page(cx, window, "https://ij8nrifm.example/b");
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/b");
    click(cx, window, "browser-url");
    input(cx, window, "た時ばか");
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(a), cx)));
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/a");
    move_page(&world, b, "https://ij8nrifm.example/b2", Event::Moved);
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/a");
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(b), cx)));
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://ij8nrifm.example/b2");
}

#[gpui_kit::test]
fn the_small_window_follows_the_page(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    world.send(tab, Event::Popup("https://ij8nrifm.example/b".into()));
    cx.run_until_parked();
    let small = terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id))
        .expect("と見当がつかぬ何でも薄暗いじめ");
    let popup = other_window(cx, window).expect("いう話であるしかしその");
    ui(cx, popup, |_, _| {});
    move_page(&world, small, "https://ij8nrifm.example/b#2", Event::Moved);
    ui(cx, popup, |_, _| {});
    assert_eq!(
        terms(cx, |t| t.page(small).unwrap().url.clone()),
        "https://ij8nrifm.example/b#2"
    );
}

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

fn last_pdf(fake: &Fake) -> String {
    fake.calls
        .borrow()
        .iter()
        .rev()
        .find(|c| c.starts_with("pdf "))
        .cloned()
        .unwrap_or_default()
}

#[gpui_kit::test]
fn downloads_show_in_the_header_with_a_count(cx: &mut TestAppContext) {
    downloads_show_in_the_header_with_a_count_where(cx, false);
}

#[gpui_kit::test]
fn downloads_show_in_the_header_left_of_the_extensions_button(cx: &mut TestAppContext) {
    downloads_show_in_the_header_with_a_count_where(cx, true);
}

fn downloads_show_in_the_header_with_a_count_where(cx: &mut TestAppContext, with_extensions: bool) {
    let (world, window, _view) = start_with_chat(cx);
    cx.update(|cx| cx.set_global(extensions::Support(with_extensions)));
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    ui(cx, window, |window, _| {
        assert!(window.try_find("open-downloads").is_none(), "に載せられて")
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("とい.zip");
    let url = "https://ij8nrifm.example/とい.zip".to_owned();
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
    click(cx, window, "open-downloads");
    ui(cx, window, |window, _| {
        assert!(window.find(("download", 0usize)).visible());
        assert!(window.try_find("open-downloads-count").is_none());
        let browser = window.find("browser").bounds();
        let button = window.find("open-downloads").bounds();
        let url = window.find("browser-url").bounds();
        assert!(browser.contains(&button.center()), "{browser:?} {button:?}");
        assert!(button.left() > url.right(), "{url:?} {button:?}");
        let end = match window.try_find("browser-extensions") {
            Some(puzzle) => {
                assert!(with_extensions);
                let puzzle = puzzle.bounds();
                assert!(browser.right() - puzzle.right() < puzzle.size.width);
                puzzle.left()
            }
            None => {
                assert!(!with_extensions);
                browser.right()
            }
        };
        assert!(
            end - button.right() < button.size.width,
            "{browser:?} {button:?}"
        );
        let list = window.find("downloads").bounds();
        assert!(list.top() >= button.center().y, "{list:?} {button:?}");
        assert!(
            list.top() - button.bottom() < button.size.height,
            "{list:?} {button:?}"
        );
        assert!(
            (list.right() - button.right()).abs() < button.size.width / 2.,
            "{list:?} {button:?}"
        );
    });
    press(cx, window, "escape");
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
        assert!(window.find("open-downloads-count").visible(), "で聞くと")
    });
    assert_eq!(item(cx).state, downloads::State::Done);
    assert_eq!(item(cx).received, 2048);
    let saved = store(cx, |s| s.setting("browser.downloads").unwrap());
    assert!(saved.is_some_and(|s| s.contains("とい.zip")));
    click(cx, window, "open-downloads");
    ui(cx, window, |window, cx| {
        window.hover(("download", 0usize), cx)
    });
    ui(cx, window, |window, _| {
        let reveal = window.find(("download-reveal", 0usize));
        let remove = window.find(("download-remove", 0usize));
        assert!(reveal.visible() && remove.visible());
        assert_eq!(reveal.bounds().size, remove.bounds().size);
    });
    click(cx, window, ("download-remove", 0usize));
    assert!(cx.update(|cx| downloads::shared(cx).read(cx).items.is_empty()));
    assert!(path.exists());
    press(cx, window, "escape");
    assert!(!found(cx, window, "open-downloads"));
}

#[gpui_kit::test]
fn downloads_in_a_row_finish_from_their_files_when_no_end_is_told(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    cx.update(|cx| cx.set_global(downloads::RenamesWhenDone(true)));
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<_> = ["q7xk2mvp", "w4n9zt3h", "c6nij8nr"]
        .iter()
        .map(|name| dir.path().join(name))
        .collect();
    for path in &paths {
        world.send(
            tab,
            Event::Download(Note::Started {
                url: "https://ij8nrifm.example/pdf".into(),
                path: path.clone(),
                ask: false,
            }),
        );
        std::fs::write(path, [0u8; 8]).unwrap();
    }
    cx.run_until_parked();
    for _ in 0..3 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    let items = saved_items(cx);
    assert_eq!(items.len(), paths.len());
    for item in items {
        assert_eq!(item.state, downloads::State::Done, "{item:?}");
        assert_eq!(item.received, 8);
    }
    assert_eq!(
        cx.update(|cx| downloads::shared(cx).read(cx).activity()),
        None
    );
}

#[gpui_kit::test]
fn downloads_wait_for_their_end_to_be_told_where_files_are_not_renamed(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    cx.update(|cx| cx.set_global(downloads::RenamesWhenDone(false)));
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    let url = "https://ij8nrifm.example/pdf".to_owned();
    let path = dir.path().join("q7xk2mvp");
    world.send(
        tab,
        Event::Download(Note::Started {
            url: url.clone(),
            path: path.clone(),
            ask: false,
        }),
    );
    std::fs::write(&path, [0u8; 8]).unwrap();
    cx.run_until_parked();
    for _ in 0..3 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    cx.update(|cx| {
        let items = &downloads::shared(cx).read(cx).items;
        assert_eq!(items.len(), 1);
        assert!(items.iter().all(|i| i.state != downloads::State::Done));
    });
    world.send(
        tab,
        Event::Download(Note::Finished {
            url,
            path: Some(path),
            ok: true,
        }),
    );
    cx.run_until_parked();
    cx.update(|cx| {
        let items = &downloads::shared(cx).read(cx).items;
        assert!(items.iter().all(|i| i.state == downloads::State::Done));
    });
}

#[gpui_kit::test]
fn a_failed_download_says_so(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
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
    click(cx, window, "open-downloads");
    let state = cx.update(|cx| downloads::shared(cx).read(cx).items[0].state.clone());
    assert!(
        matches!(state, downloads::State::Failed { .. }),
        "{state:?}"
    );
    let detail = cx.update(|cx| downloads::shared(cx).read(cx).items[0].detail(0));
    assert_eq!(detail, "ダウンロードできませんでした");
    assert!(visible(cx, window, ("download", 0usize)));
}

#[gpui_kit::test]
fn ctrl_p_saves_the_page_as_a_pdf(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/report");
    let fake = world.fake(tab);
    let dir = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(downloads::DownloadDir(dir.path().to_owned())));
    world.send(tab, Event::Title("週次: 報告".into()));
    cx.run_until_parked();
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    assert!(visible(cx, window, "browser-print"));
    assert!(!fake.visible.get(), "は記憶している吾輩はここで始");
    press(cx, window, "escape");
    assert!(!found(cx, window, "browser-print"));
    assert!(fake.visible.get());
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    input_and_press(cx, window, "うのは", "enter");
    let call = last_pdf(&fake);
    let saved = dir.path().join("うのは.pdf");
    assert_eq!(call, format!("pdf {}", saved.display()));
    let item = cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert_eq!(item.kind, downloads::Kind::Pdf);
    assert!(item.running());
    assert!(visible(cx, window, "open-downloads-count"));
    let done = fake.pdf.borrow_mut().take().expect("PDF めじめした所");
    write_pdf(&saved, 1, true);
    done(Ok(()));
    cx.run_until_parked();
    let item = cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert_eq!(item.state, downloads::State::Done);
    assert_eq!(item.received, std::fs::metadata(&saved).unwrap().len());
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    input_and_press(cx, window, "うのは", "enter");
    assert!(cx.did_prompt_for_new_path());
    let asked_in = Rc::new(RefCell::new(std::path::PathBuf::new()));
    let seen = asked_in.clone();
    let chosen = saved.clone();
    cx.simulate_new_path_selection(move |start| {
        *seen.borrow_mut() = start.to_path_buf();
        Some(chosen)
    });
    cx.run_until_parked();
    assert_eq!(*asked_in.borrow(), dir.path());
    assert_eq!(last_pdf(&fake), format!("pdf {}", saved.display()));
    write_pdf(&saved, 1, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    click(cx, window, "browser-print-submit");
    let call = last_pdf(&fake);
    assert!(call.ends_with("週次_ 報告.pdf"), "{call}");
}

#[gpui_kit::test]
fn the_pdf_is_named_after_the_title_the_page_sets_for_printing(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    *fake.print_title.borrow_mut() = Some("ぬ何でも薄暗_してい_20000101".into());
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    click(cx, window, "browser-print-submit");
    let call = last_pdf(&fake);
    let saved = dir.path().join("ぬ何でも薄暗_してい_20000101.pdf");
    assert_eq!(call, format!("pdf {}", saved.display()));
    write_pdf(&saved, 1, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    fake.hold_print_title.set(true);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    input(cx, window, "かと");
    let answer = fake
        .held_print_title
        .borrow_mut()
        .take()
        .expect("ニャーニャー泣い");
    answer(serde_json::to_string("ぬ何でも薄暗_してい_20000101").unwrap());
    cx.run_until_parked();
    press(cx, window, "enter");
    let call = last_pdf(&fake);
    assert!(call.ends_with("かと.pdf"), "{call}");
}

fn pdf_page(cx: &mut TestAppContext) -> (World, AnyWindowHandle, u64, Rc<Fake>, tempfile::TempDir) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/report");
    let fake = world.fake(tab);
    let dir = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(downloads::DownloadDir(dir.path().to_owned())));
    world.send(tab, Event::Title("報告".into()));
    cx.run_until_parked();
    (world, window, tab, fake, dir)
}

#[gpui_kit::test]
fn print_settings_reach_the_pdf_and_are_remembered(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    ui(cx, window, |window, cx| {
        assert!(
            window.try_find("browser-print-margins").is_none(),
            "とんと見当がつか"
        );
        window.click("browser-print-more", cx);
    });
    click(cx, window, "browser-print-margins");
    pick(cx, window, "なし");
    click(cx, window, "browser-print-layout");
    pick(cx, window, "横");
    click(cx, window, "browser-print-backgrounds");
    click(cx, window, "browser-print-submit");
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
    let stored = store(cx, |s| s.setting(print_setup::SETTING).unwrap());
    assert!(stored.is_some(), "しかもあとで聞くと");
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    assert!(visible(cx, window, "browser-print-margins"));
    click(cx, window, "browser-print-submit");
    let (again, _) = fake.pdf_setup.borrow().last().cloned().unwrap();
    assert_eq!(again, setup);
}

#[gpui_kit::test]
fn odd_pages_are_kept_after_saving(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    click(cx, window, "browser-print-pages");
    pick(cx, window, "奇数ページのみ");
    click(cx, window, "browser-print-submit");
    let (setup, pages) = fake.pdf_setup.borrow().last().cloned().unwrap();
    assert_eq!(setup.pages, Pages::Odd);
    assert_eq!(pages, None, "1 人間とい、している吾");
    let saved = dir.path().join("報告.pdf");
    write_pdf(&saved, 5, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    let item = cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert_eq!(item.state, downloads::State::Done);
    assert_eq!(print_setup::page_count(&saved).unwrap(), 3);
}

#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn chosen_pages_side_by_side_are_counted_first(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    click(cx, window, "browser-print-pages");
    pick(cx, window, "カスタム");
    click(cx, window, "browser-print-ranges");
    input(cx, window, "2-");
    click(cx, window, "browser-print-more");
    click(cx, window, "browser-print-per-sheet");
    pick(cx, window, "2");
    click(cx, window, "browser-print-submit");
    let saved = dir.path().join("報告.pdf");
    let (first, pages) = fake.pdf_setup.borrow().last().cloned().unwrap();
    assert_eq!(first.per_sheet, 1, "という人間中で一番獰");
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
        "とも思わなかったただ彼の"
    );
}

#[gpui_kit::test]
fn wrong_page_ranges_cannot_be_saved(cx: &mut TestAppContext) {
    let (world, window, tab, fake, _dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    click(cx, window, "browser-print-pages");
    pick(cx, window, "カスタム");
    click(cx, window, "browser-print-ranges");
    input(cx, window, "3-1");
    ui(cx, window, |window, cx| {
        assert!(window.find("browser-print-problem").visible());
        assert_eq!(window.find("browser-print-submit").disabled(), Some(true));
        window.press("enter", cx);
    });
    assert!(fake.pdf_setup.borrow().is_empty(), "保存しない");
    assert!(visible(cx, window, "browser-print"));
}

#[gpui_kit::test]
fn a_pdf_without_embedded_fonts_fails(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    click(cx, window, "browser-print-submit");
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
        "を捕えて煮て食うという話であるしか"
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
    assert!(path.exists(), "開いている間はプレビューの PDF を残す");
    click(cx, window, "browser-print-layout");
    pick(cx, window, "横");
    cx.executor().advance_clock(browser::PREVIEW_WAIT);
    cx.run_until_parked();
    assert!(!path.exists(), "前の設定のプレビューの PDF は消す");
    let (setup, _) = fake.pdf_setup.borrow().last().cloned().unwrap();
    assert!(setup.landscape);
    let again = std::path::PathBuf::from(last_pdf(&fake).trim_start_matches("pdf "));
    assert_ne!(again, path);
    let made = fake.pdf_setup.borrow().len();
    click(cx, window, "browser-print-submit");
    assert!(!found(cx, window, "browser-print"));
    write_pdf(&again, 3, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    assert_eq!(
        fake.pdf_setup.borrow().len(),
        made,
        "作りかけのプレビューの PDF を保存に使う"
    );
    assert!(fake.pdf.borrow().is_none());
    let saved = dir.path().join("報告.pdf");
    assert_eq!(print_setup::page_count(&saved).unwrap(), 3);
    let item = cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert_eq!(item.state, downloads::State::Done);
    assert_eq!(item.path, saved);
    assert!(!again.exists(), "と浮いた時ばかりは何だかフワフワし");
}

#[gpui_kit::test]
fn the_page_under_the_print_dialog_keeps_drawing_while_its_pdf_is_made(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    assert!(!fake.visible.get());
    assert!(!fake.parked.get(), "吾輩は猫である");
    cx.executor().advance_clock(browser::PREVIEW_WAIT);
    cx.run_until_parked();
    assert!(fake.parked.get(), "名前はまだ無い");
    let preview = std::path::PathBuf::from(last_pdf(&fake).trim_start_matches("pdf "));
    write_pdf(&preview, 1, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    assert!(!fake.parked.get(), "どこで生れたか");
    assert!(!fake.visible.get());
    click(cx, window, "browser-print-layout");
    pick(cx, window, "横");
    click(cx, window, "browser-print-submit");
    cx.run_until_parked();
    assert!(fake.visible.get());
    let saved = dir.path().join("報告.pdf");
    assert_eq!(last_pdf(&fake), format!("pdf {}", saved.display()));
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    assert!(fake.parked.get(), "とんと見当がつかぬ");
    write_pdf(&saved, 1, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    assert!(!fake.parked.get());
    assert!(!fake.visible.get());
}

#[gpui_kit::test]
fn saving_after_the_preview_uses_the_previewed_pdf(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    cx.executor().advance_clock(browser::PREVIEW_WAIT);
    cx.run_until_parked();
    let path = std::path::PathBuf::from(last_pdf(&fake).trim_start_matches("pdf "));
    write_pdf(&path, 2, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    let made = fake.pdf_setup.borrow().len();
    click(cx, window, "browser-print-submit");
    cx.run_until_parked();
    assert_eq!(fake.pdf_setup.borrow().len(), made, "吾輩はここで始めて");
    let saved = dir.path().join("報告.pdf");
    assert_eq!(print_setup::page_count(&saved).unwrap(), 2);
    let item = cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert_eq!(item.state, downloads::State::Done);
    assert_eq!(item.received, std::fs::metadata(&saved).unwrap().len());
    assert!(!path.exists());
}

#[gpui_kit::test]
fn saving_with_other_settings_than_the_preview_makes_a_new_pdf(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    cx.executor().advance_clock(browser::PREVIEW_WAIT);
    cx.run_until_parked();
    let path = std::path::PathBuf::from(last_pdf(&fake).trim_start_matches("pdf "));
    write_pdf(&path, 2, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    click(cx, window, "browser-print-layout");
    pick(cx, window, "横");
    click(cx, window, "browser-print-submit");
    let saved = dir.path().join("報告.pdf");
    assert_eq!(last_pdf(&fake), format!("pdf {}", saved.display()));
    let (setup, _) = fake.pdf_setup.borrow().last().cloned().unwrap();
    assert!(setup.landscape);
    assert!(!path.exists());
}

#[gpui_kit::test]
fn a_failed_preview_fails_the_save_waiting_for_it(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    cx.executor().advance_clock(browser::PREVIEW_WAIT);
    cx.run_until_parked();
    let path = std::path::PathBuf::from(last_pdf(&fake).trim_start_matches("pdf "));
    click(cx, window, "browser-print-submit");
    write_pdf(&path, 1, false);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    let item = cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    let downloads::State::Failed { reason } = item.state else {
        panic!("失敗にする: {:?}", item.state);
    };
    assert!(reason.contains("Helvetica"), "{reason}");
    assert!(!dir.path().join("報告.pdf").exists());
    assert!(!path.exists());
}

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
    click(cx, window, "browser-print-layout");
    pick(cx, window, "横");
    click(cx, window, "browser-print-layout");
    pick(cx, window, "縦");
    cx.executor().advance_clock(browser::PREVIEW_WAIT);
    cx.run_until_parked();
    assert_eq!(fake.pdf_setup.borrow().len(), made, "なかったただ彼の掌に");
}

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
    click(cx, window, "browser-print-submit");
    let today = download_rules::today();
    let want = chosen
        .path()
        .join(download_rules::subfolder("yyyy/mm-dd", today).unwrap())
        .join("報告.pdf");
    assert_eq!(last_pdf(&fake), format!("pdf {}", want.display()));
    assert!(want.parent().unwrap().is_dir(), "しかもあとで聞くとそ");
    let stored = store(cx, |s| s.setting(download_rules::SETTING).unwrap());
    let stored: Rules = serde_json::from_str(&stored.unwrap()).unwrap();
    assert_eq!(stored, rules);
}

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
    click(cx, window, "browser-print-submit");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    assert!(fake.pdf_setup.borrow().is_empty(), "生という人間中で一番獰");
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    click(cx, window, "browser-print-submit");
    let target = dir.path().join("しいとも思.pdf");
    let chosen = target.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();
    assert_eq!(last_pdf(&fake), format!("pdf {}", target.display()));
    write_pdf(&target, 1, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    cx.executor().advance_clock(browser::PREVIEW_WAIT);
    cx.run_until_parked();
    let preview = std::path::PathBuf::from(last_pdf(&fake).trim_start_matches("pdf "));
    write_pdf(&preview, 2, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    cx.run_until_parked();
    let made = fake.pdf_setup.borrow().len();
    click(cx, window, "browser-print-submit");
    let other = dir.path().join("でも薄暗.pdf");
    let chosen = other.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();
    assert_eq!(fake.pdf_setup.borrow().len(), made, "名前はまだ無い");
    assert_eq!(print_setup::page_count(&other).unwrap(), 2);
    assert!(!preview.exists());
}

#[gpui_kit::test]
fn downloads_move_to_the_chosen_place(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("とい.zip");
    let url = "https://ij8nrifm.example/とい.zip".to_owned();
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
    let target = dir.path().join("まとめ").join("とい 2026.zip");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    let chosen = target.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();
    let done = item(cx);
    assert_eq!(done.state, downloads::State::Done);
    assert_eq!(done.path, target);
    assert!(target.is_file() && !path.exists(), "いとも思わなかっ");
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
    assert_eq!(std::fs::read(&other).unwrap(), b"b");
    let items = cx.update(|cx| downloads::shared(cx).read(cx).items.clone());
    assert_eq!(items.len(), 2, "{items:?}");
    assert_eq!(items[0].path, other);
    assert_eq!(items[0].state, downloads::State::Done);
    assert!(!items[0].waiting);
}

#[gpui_kit::test]
fn a_download_with_a_taken_name_asks_where_instead_of_numbering(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(downloads::DownloadDir(dir.path().to_owned())));
    let kept = dir.path().join("q7xk2mvp.md");
    std::fs::write(&kept, b"old").unwrap();
    let url = "https://ij8nrifm.example/q7xk2mvp.md".to_owned();
    let target = downloads::target_in(dir.path(), &url, &dir.path().join("q7xk2mvp (1).md"));
    assert!(target.taken);
    let download = |world: &World, cx: &mut TestAppContext| {
        let target = downloads::target_in(dir.path(), &url, &kept);
        std::fs::create_dir_all(target.path.parent().unwrap()).unwrap();
        world.send(
            tab,
            Event::Download(Note::Started {
                url: url.clone(),
                path: target.path.clone(),
                ask: target.taken,
            }),
        );
        cx.run_until_parked();
        std::fs::write(&target.path, b"new").unwrap();
        world.send(
            tab,
            Event::Download(Note::Finished {
                url: url.clone(),
                path: Some(target.path.clone()),
                ok: true,
            }),
        );
        cx.run_until_parked();
        target.path
    };
    let held = download(&world, cx);
    let item =
        |cx: &mut TestAppContext| cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert!(item(cx).waiting);
    assert_eq!(item(cx).name(), "q7xk2mvp.md");
    let asked_in = Rc::new(RefCell::new(std::path::PathBuf::new()));
    let seen = asked_in.clone();
    cx.simulate_new_path_selection(move |start| {
        *seen.borrow_mut() = start.to_path_buf();
        None
    });
    cx.run_until_parked();
    assert_eq!(*asked_in.borrow(), dir.path());
    let kept_aside = item(cx);
    assert_eq!(kept_aside.state, downloads::State::Done);
    assert!(!kept_aside.waiting);
    assert_eq!(kept_aside.path, held);
    assert_eq!(std::fs::read(&held).unwrap(), b"new");
    assert_eq!(std::fs::read(&kept).unwrap(), b"old");
    let held = download(&world, cx);
    let chosen = kept.clone();
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();
    let done = item(cx);
    assert_eq!(done.state, downloads::State::Done);
    assert_eq!(done.path, kept);
    assert_eq!(std::fs::read(&kept).unwrap(), b"new");
    assert!(!held.parent().unwrap().exists());
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["q7xk2mvp.md"]);
}

fn right_click_header(cx: &mut TestAppContext, window: AnyWindowHandle) {
    ui(cx, window, |window, cx| {
        let at = window.find("toggle-sidebar").bounds().center() + point(px(300.), px(0.));
        window.pointer_move(at, None, cx);
        window.pointer_down(at, MouseButton::Right, cx);
        window.pointer_up(at, MouseButton::Right, cx);
    });
}

#[gpui_kit::test]
fn the_page_comes_back_after_a_right_click_menu(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    let fake = world.fake(tab);
    assert!(fake.visible.get());
    right_click_header(cx, window);
    assert!(cx.update(|cx| browser::menus_open(cx)));
    assert!(!fake.visible.get());
    press(cx, window, "escape");
    assert!(!cx.update(|cx| browser::menus_open(cx)));
    assert!(fake.visible.get(), "Esc た事だけは記憶している吾輩はここで");
    right_click_header(cx, window);
    assert!(!fake.visible.get());
    pick(cx, window, "常に最前面に表示");
    assert!(!cx.update(|cx| browser::menus_open(cx)));
    assert!(fake.visible.get(), "しその当時は何という考もなか");
    right_click_header(cx, window);
    assert!(!fake.visible.get());
    click(cx, window, "toggle-sidebar");
    assert!(!cx.update(|cx| browser::menus_open(cx)));
    assert!(fake.visible.get(), "じがあったばかりである吾輩は猫で");
}

#[gpui_kit::test]
fn switching_tabs_under_the_print_dialog_keeps_both_pages(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let first = open_page(cx, window, "https://ij8nrifm.example/one");
    let second = open_page(cx, window, "https://ij8nrifm.example/two");
    let (one, two) = (world.fake(first), world.fake(second));
    press_in_page(cx, &world, window, second, key("ctrl-p", "cmd-p"));
    assert!(visible(cx, window, "browser-print"));
    assert!(!two.visible.get(), "は記憶している吾輩はここで始");
    click(cx, window, ("browser-tab", first as usize));
    ui(cx, window, |window, _| {
        assert!(
            window.try_find("browser-print").is_none(),
            "いていた事だけは記"
        )
    });
    assert!(one.visible.get(), "と浮いた時ばかりは何だかフワ");
    click(cx, window, ("browser-tab", second as usize));
    assert!(two.visible.get(), "は書生という人間中で一番");
    assert!(!one.visible.get());
}

#[gpui_kit::test]
fn the_downloads_list_hides_the_page_that_is_shown(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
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
    click(cx, window, "open-downloads");
    assert!(!two.visible.get(), "れは書生という人間中で");
    press(cx, window, key("ctrl-shift-tab", "ctrl-shift-tab"));
    assert_eq!(terms(cx, |t| t.active_page().map(|p| p.id)), Some(first));
    assert!(visible(cx, window, "downloads"));
    assert!(!one.visible.get(), "れは書生と、はここで始めて人間というも");
    press(cx, window, "escape");
    assert!(one.visible.get(), "載せられてぷう");
    click(cx, window, ("browser-tab", second as usize));
    assert!(two.visible.get(), "暗いじめじめした所でニャ");
}

#[gpui_kit::test]
fn tabs_stay_visible_beside_a_long_ai_tab(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let bot = store.ai_bots().unwrap().remove(0);
    store
        .update_ai_bot(
            &bot.id,
            &malakt_core::bots::BotPatch {
                name: Some("まだ無いどこで生れたかと".into()),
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
    assert_eq!(
        cx.update(|cx| term::shared(cx).read(cx).ai_label(cx))
            .as_ref(),
        "まだ無いどこで生れたかと（ターミナル）"
    );
    open_shell(cx, window);
    ui(cx, window, |_, _| {});
    let inside = |cx: &mut TestAppContext, ids: &[ElementId]| {
        ui(cx, window, |window, _| {
            let area = window.find("term-tabs").bounds();
            for id in ids {
                let b = window.find(id.clone()).bounds();
                assert!(
                    b.left() >= area.left() && b.right() <= area.right(),
                    "{id:?} {b:?} ものを見たし {area:?} であるしかし"
                );
            }
        })
    };
    let tab_ids: Vec<ElementId> = ids
        .iter()
        .map(|id| ("browser-tab", *id as usize).into())
        .collect();
    inside(cx, &tab_ids);
    click(cx, window, ("browser-tab", ids[1] as usize));
    assert!(world.fake(ids[1]).visible.get());
    inside(cx, &[("term-close", ids[1] as usize).into()]);
    click(cx, window, ("term-close", ids[1] as usize));
    assert_eq!(terms(cx, |t| t.order().len()), 1);
}

fn fetch_with_page(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    pane: &Entity<AiPane>,
    world: &World,
    tool: &str,
    link: &str,
    answer: Value,
) -> Option<u64> {
    world.call(tool, json!({"url": link}), "という考も");
    let before = world.made.borrow().len();
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input("かしその当時は何と", cx);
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
        eprintln!("生れたかとんと見当が: {:?}", world.last_result());
    }
    reader
}

fn set_browser_links(cx: &mut TestAppContext, on: bool) {
    cx.update(|cx| ai::shared(cx).update(cx, |s, cx| s.set_browser_links(on, cx)));
}

#[gpui_kit::test]
fn a_github_link_gh_cannot_read_is_read_in_the_browser(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = start_chat(cx);
    set_browser_links(cx, true);
    let link = "https://github.com/v45vilpg/app/issues/12";
    let answer = json!({
        "done": true,
        "url": link,
        "title": "な種族であっ · Issue #12 · v45vilpg/app",
        "signedIn": true,
        "text": "な種族であっ\nワした感: 保存を 2 ばかり",
    });
    let reader = fetch_with_page(cx, window, &pane, &world, "github_fetch", link, answer)
        .expect("ページを開く");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    assert!(result.contains("ワした感: 保存を 2 ばかり"), "{result}");
    let fake = world.fake(reader);
    assert_eq!(*fake.url.borrow(), link);
    assert!(fake.dropped.get(), "しかもあとで聞くとそれは書");
    assert!(!fake.visible.get());
    assert!(terms(cx, |t| t.pages.is_empty()));
    let saved = store(cx, |s| s.setting("browser.tabs").unwrap());
    assert_eq!(saved, None);
}

#[gpui_kit::test]
fn the_browser_is_not_used_for_links_unless_turned_on(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = start_chat(cx);
    let link = "https://github.com/v45vilpg/app/issues/12";
    let reader = fetch_with_page(cx, window, &pane, &world, "github_fetch", link, json!({}));
    assert_eq!(reader, None);
    let (result, failed) = world.last_result();
    assert!(failed, "{result}");
    assert!(result.contains("gh が失敗しました"), "{result}");
    assert!(!result.contains("ブラウザ"), "{result}");
}

#[gpui_kit::test]
fn a_slack_link_the_cli_cannot_read_is_read_in_the_browser(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = start_chat(cx);
    set_browser_links(cx, true);
    let link = "https://t54mo7v4.slack.com/archives/C0123ABCD/p1700000000123456";
    let body = json!({"ok": true, "messages": [
        {"ts": "1700000000.123456", "user": "U1", "text": "当時は何という考も"},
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
    assert!(result.contains("当時は何という考も"), "{result}");
    let fake = world.fake(reader);
    assert_eq!(*fake.url.borrow(), "https://t54mo7v4.slack.com/robots.txt");
    let calls = fake.calls.borrow();
    assert!(
        calls
            .iter()
            .any(|c| c.contains("conversations.replies") && c.contains("C0123ABCD")),
        "{calls:?}"
    );
    assert!(fake.dropped.get());
}

#[gpui_kit::test]
fn slack_links_skip_the_cli_after_it_could_not_be_used(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = start_chat(cx);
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
        assert_eq!(asked(), 1, "CLI りである吾輩は猫 1 回だけ");
    }
    set_browser_links(cx, false);
    let link = "https://t54mo7v4.slack.com/archives/C0123ABCD/p1700000000123459";
    let reader = fetch_with_page(cx, window, &pane, &world, "slack_fetch", link, json!({}));
    assert_eq!(reader, None);
    assert_eq!(asked(), 2);
}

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
        {"ts": "1700000000.123456", "user": "U1", "text": "当時は何という考も"},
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
    assert!(result.contains("当時は何という考も"), "{result}");
    assert_eq!(asked(), 0, "Slack CLI かりは何だ");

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

#[gpui_kit::test]
fn a_link_neither_can_read_reports_both_reasons(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = start_chat(cx);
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
    store(cx, |s| s.artifact(id).ok().map(|a| a.body))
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

#[gpui_kit::test]
fn an_artifact_opens_from_its_task_and_follows_changes(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let task = task_with(cx, "");
    let id = make_artifact(cx, Some(&task), "かったただ彼", "<h1>かっ</h1><p>10 件</p>");
    let other = make_artifact(cx, None, "メモ", "<p>メモ</p>");
    toggle_bots(cx, window);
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
    click(cx, window, ("task-artifact", 0usize));
    assert_eq!(terms(cx, |t| t.pages.len()), 1);
    let saved = store(cx, |s| s.setting("browser.tabs").unwrap());
    assert!(saved.is_some_and(|saved| saved.contains(&url)));

    set_artifact_body(cx, &other, "<p>メモ 2</p>");
    ui(cx, window, |_, _| {});
    assert_eq!(reloads(&fake), 0);
    set_artifact_body(cx, &id, "<h1>かっ</h1><p>12 件</p>");
    ui(cx, window, |_, _| {});
    assert_eq!(reloads(&fake), 1);
    set_artifact_body(cx, &id, "<h1>かっ</h1><p>12 件</p>");
    ui(cx, window, |_, _| {});
    assert_eq!(reloads(&fake), 1);

    click(cx, window, ("task-artifact-remove", 0usize));
    assert_eq!(artifact_body(cx, &id), None);
    assert_eq!(reloads(&fake), 2);
    assert!(!found(cx, window, ("task-artifact", 0usize)));
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            assert!(db.store.undo().unwrap());
            cx.notify();
        })
    });
    assert!(visible(cx, window, ("task-artifact", 0usize)));
    assert_eq!(
        artifact_body(cx, &id).as_deref(),
        Some("<h1>かっ</h1><p>12 件</p>")
    );
    assert_eq!(reloads(&fake), 3);
}

#[gpui_kit::test]
fn an_artifact_opens_from_the_reply_and_the_description(cx: &mut TestAppContext) {
    let (world, window, view, pane) = start_chat(cx);
    world.call(
        "create_artifact",
        json!({"title": "て人間と", "kind": "markdown", "content": "# て人間と\n\n- [x] があ"}),
        "作りました。",
    );
    say(cx, window, &pane, "はここで始めて人間とい");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    let made: Value = serde_json::from_str(&result).unwrap();
    let id = made["id"].as_str().unwrap().to_owned();
    let link = malakt_core::artifact::url(&id);
    assert_eq!(made["link"], link);
    assert_eq!(
        artifact_body(cx, &id).as_deref(),
        Some("# て人間と\n\n- [x] があ")
    );

    world.call(
        "browser",
        json!({"action": "open", "url": link}),
        &format!("[がつかぬ何で]({link}) である名前は。"),
    );
    say(cx, window, &pane, "かりで");
    let url = malakt_mahoz::artifact::page_url(&id);
    let tab = terms(cx, |t| t.pages.last().map(|p| p.id)).expect("タブが開く");
    assert_eq!(terms(cx, |t| t.active), None);
    cx.update(|cx| browser::pick(tab, cx));
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().url.clone()), url);
    assert_eq!(
        terms(cx, |t| t.page(tab).unwrap().label().to_string()),
        "アーティファクト"
    );
    world.send(tab, Event::Title("て人間と".into()));
    ui(cx, window, |_, _| {});
    assert_eq!(
        terms(cx, |t| t.page(tab).unwrap().label().to_string()),
        "て人間と"
    );
    for bad in [
        "file:///etc/passwd".to_owned(),
        "malakt-mahoz://artifact/01NOSUCH".to_owned(),
        "て食うという".to_owned(),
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
                terms.end(id, cx);
            }
        })
    });
    ui(cx, window, |_, _| {});
    assert!(terms(cx, |t| t.pages.is_empty()));

    click(cx, window, ("artifact-chip", 0usize));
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
    toggle_bots(cx, window);

    let gone = task_with(cx, &malakt_core::artifact::url("01NOSUCH"));
    open_task(cx, window, &view, &gone);
    assert!(!found(cx, window, ("artifact-chip", 0usize)));
    let task = task_with(cx, &format!("{link}\n表を見てください"));
    open_task(cx, window, &view, &task);
    click(cx, window, ("artifact-chip", 0usize));
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.url.clone())),
        Some(url)
    );
    cx.update(|cx| assert!(view.read(cx).editing.is_none()));
}

#[gpui_kit::test]
fn the_artifact_page_shows_what_is_chosen_and_narrows_as_one_types(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let older = make_artifact(cx, None, "q7xk2mvp", "<h1>q7xk2mvp</h1>");
    let newer = make_artifact(cx, None, "k8vz2qpa", "<h1>k8vz2qpa</h1>");
    click(cx, window, "nav-artifacts");
    let shown = |cx: &mut TestAppContext| {
        terms(cx, |t| {
            t.pages
                .iter()
                .map(|p| (p.id, p.url.clone()))
                .collect::<Vec<_>>()
        })
    };
    let pages = shown(cx);
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].1, malakt_mahoz::artifact::page_url(&newer));
    press(cx, window, "down");
    assert_eq!(
        shown(cx),
        [(pages[0].0, malakt_mahoz::artifact::page_url(&older))]
    );
    assert_eq!(
        *world.fake(pages[0].0).url.borrow(),
        malakt_mahoz::artifact::page_url(&older)
    );
    input(cx, window, "k8v");
    ui(cx, window, |window, _| {
        assert!(window.find(("artifact-row", 0usize)).visible());
        assert!(window.try_find(("artifact-row", 1usize)).is_none());
    });
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(cx, window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("artifacts {choice:?}"));
    }
    press(cx, window, "enter");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.url.clone())),
        Some(malakt_mahoz::artifact::page_url(&newer))
    );
}

fn artifact_now(cx: &mut TestAppContext, id: &str) -> Option<malakt_core::artifact::Artifact> {
    store(cx, |s| s.artifact(id).ok())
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

#[gpui_kit::test]
fn the_artifact_preview_stays_clear_of_a_chat_laid_over_the_page(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = common::open(cx, size(px(1470.), px(900.)));
    cx.run_until_parked();
    make_artifact(cx, None, "かっ", "<h1>かっ</h1>");
    toggle_bots(cx, window);
    click(cx, window, "nav-artifacts");
    ui(cx, window, |_, _| {});
    cx.run_until_parked();
    let page = terms(cx, |t| t.pages.iter().map(|p| p.id).next()).expect("かしその当");
    let shown = world.fake(page).bounds.get().expect("書生というのは時々");
    let mut chat = Bounds::default();
    ui(cx, window, |window, _| {
        chat = window.find("ai-chat").bounds()
    });
    assert!(shown.right() <= chat.left(), "{shown:?} {chat:?}");
}

#[gpui_kit::test]
fn the_corners_of_an_artifact_preview_beside_a_laid_over_chat_stay_clipped(
    cx: &mut TestAppContext,
) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = common::open(cx, size(px(1470.), px(900.)));
    cx.run_until_parked();
    make_artifact(cx, None, "かっ", "<h1>かっ</h1>");
    toggle_bots(cx, window);
    click(cx, window, "nav-artifacts");
    ui(cx, window, |_, _| {});
    cx.run_until_parked();
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(cx, window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("artifacts with chat {choice:?}"));
    }
}

#[gpui_kit::test]
fn the_corners_of_a_page_in_a_pane_beside_a_laid_over_chat_stay_clipped(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = common::open(cx, size(px(1100.), px(900.)));
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            let id = v.split_pane(malakt_core::panes::Dir::Down, window, cx);
            v.pane_pick = None;
            v.put_term_in_pane(id, window, cx);
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    open_page(cx, window, "https://ij8nrifm.example/");
    toggle_bots(cx, window);
    ui(cx, window, |_, _| {});
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(cx, window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("page with chat {choice:?}"));
    }
}

#[gpui_kit::test]
fn a_page_in_a_pane_stays_clear_of_a_chat_laid_over_it(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = common::open(cx, size(px(1100.), px(900.)));
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            let id = v.split_pane(malakt_core::panes::Dir::Down, window, cx);
            v.pane_pick = None;
            v.put_term_in_pane(id, window, cx);
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    let page = open_page(cx, window, "https://ij8nrifm.example/");
    let fake = world.fake(page);
    let shown = || fake.bounds.get().expect("書生というのは時々");
    let whole = shown();
    toggle_bots(cx, window);
    ui(cx, window, |_, _| {});
    let mut chat = Bounds::default();
    ui(cx, window, |window, _| {
        chat = window.find("ai-chat").bounds()
    });
    assert!(fake.visible.get());
    assert!(chat.left() < whole.right(), "{whole:?} {chat:?}");
    assert!(shown().right() <= chat.left(), "{:?} {chat:?}", shown());
    toggle_bots(cx, window);
    ui(cx, window, |_, _| {});
    assert_eq!(shown().right(), whole.right());
}

#[gpui_kit::test]
fn artifacts_are_listed_made_edited_and_deleted_by_hand(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let task = task_with(cx, "");
    let id = make_artifact(cx, Some(&task), "かったただ彼", "<h1>かっ</h1>");
    click(cx, window, "nav-artifacts");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Artifacts));
    ui(cx, window, |window, _| {
        assert!(window.find(("artifact-row", 0usize)).visible());
        assert!(window.try_find(("artifact-row", 1usize)).is_none());
    });

    let before = artifact_now(cx, &id).unwrap();
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", 0usize), cx)
    });
    click(cx, window, ("artifact-edit", 0usize));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::ArtifactEdit));
    press(cx, window, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Artifacts));
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", 0usize), cx)
    });
    click(cx, window, ("artifact-edit", 0usize));
    click(cx, window, "artifact-save");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Artifacts));
    assert_eq!(artifact_now(cx, &id).unwrap(), before);

    click(cx, window, "artifact-preview-open");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
    let url = malakt_mahoz::artifact::page_url(&id);
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    assert_eq!(*world.fake(tab).url.borrow(), url);

    click(cx, window, "nav-artifacts");
    click(cx, window, "artifact-new");
    pick(cx, window, "Markdown");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::ArtifactEdit));
    let made = cx
        .update(|cx| view.read(cx).artifact_edit.clone())
        .expect("ていた事だけは")
        .opened;
    assert_eq!(made.kind, malakt_core::artifact::Kind::Markdown);
    assert_eq!(made.title, malakt_core::artifact::NEW_TITLE);
    assert_eq!(made.body, made.kind.starter());
    input_and_press(cx, window, "て人間と", "enter");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Artifacts));
    let now = artifact_now(cx, &made.id).unwrap();
    assert_eq!(now.title, "て人間と");
    assert_eq!(now.body, made.body);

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
    click(cx, window, ("artifact-edit", row));
    set_editor_body(cx, window, &view, "<p>があ 済み</p>");
    click(cx, window, ("artifact-kind", 0usize));
    click(cx, window, "artifact-save");
    let now = artifact_now(cx, &made.id).unwrap();
    assert_eq!(now.kind, malakt_core::artifact::Kind::Html);
    assert_eq!(now.body, "<p>があ 済み</p>");
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", row), cx)
    });
    click(cx, window, ("artifact-edit", row));
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.inputs.artifact_title.read(cx).value(), "て人間と");
        assert_eq!(v.inputs.artifact_body.read(cx).value(), "<p>があ 済み</p>");
        assert_eq!(
            v.artifact_edit.as_ref().unwrap().kind,
            malakt_core::artifact::Kind::Html
        );
    });
    click(cx, window, "artifact-cancel");

    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", row), cx)
    });
    click(cx, window, ("artifact-delete", row));
    assert!(artifact_now(cx, &made.id).is_none());
    cx.update(|cx| assert!(view.read(cx).artifacts.iter().all(|a| a.id != made.id)));
    press(cx, window, key("ctrl-z", "cmd-z"));
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::Artifacts));
    assert_eq!(artifact_now(cx, &made.id).unwrap().title, "て人間と");
    cx.update(|cx| assert!(view.read(cx).artifacts.iter().any(|a| a.id == made.id)));

    press(cx, window, "escape");
    cx.update(|cx| assert_eq!(view.read(cx).modal, Modal::None));
}

fn wired(frame: Option<&str>, parts: &[&str]) -> String {
    malakt_core::artifact::Composition {
        frame: frame.map(str::to_owned),
        parts: parts
            .iter()
            .map(|id| malakt_core::artifact::Part {
                slot: malakt_core::artifact::MAIN_SLOT.to_owned(),
                id: (*id).to_owned(),
            })
            .collect(),
    }
    .body()
}

fn make_composed(cx: &mut TestAppContext, title: &str, frame: &str, parts: &[&str]) -> String {
    let body = wired(Some(frame), parts);
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            let kind = malakt_core::artifact::Kind::Composed;
            let made = db.store.create_artifact(None, title, kind, &body).unwrap();
            cx.notify();
            made.id
        })
    })
}

#[gpui_kit::test]
fn a_composed_artifact_is_made_wired_and_downloaded_by_hand(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let dir = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(downloads::DownloadDir(dir.path().to_owned())));
    let text = make_artifact(cx, None, "w3n8c5rd", "<p>吾輩は猫である。</p>");
    click(cx, window, "nav-artifacts");
    click(cx, window, "artifact-new");
    pick(cx, window, "組み合わせ");
    let made = cx
        .update(|cx| view.read(cx).artifact_edit.clone())
        .expect("ていた事だけは")
        .opened;
    assert_eq!(made.kind, malakt_core::artifact::Kind::Composed);
    assert_eq!(made.body, made.kind.starter());
    input_and_press(cx, window, "p5tj2xnc", "enter");
    let row_of = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            view.read(cx)
                .artifacts
                .iter()
                .position(|a| a.id == made.id)
                .unwrap()
        })
    };
    let edit = |cx: &mut TestAppContext| {
        let row = row_of(cx);
        ui(cx, window, |window, cx| {
            window.hover(("artifact-row", row), cx)
        });
        click(cx, window, ("artifact-edit", row));
    };

    edit(cx);
    cx.update(|cx| {
        let edit = view.read(cx).artifact_edit.clone().unwrap();
        assert_eq!(edit.kind, malakt_core::artifact::Kind::Composed);
    });
    set_editor_body(
        cx,
        window,
        &view,
        &format!("{{\"parts\": [{{\"id\": \"{text}\"}}]}}"),
    );
    click(cx, window, "artifact-save");
    let saved = artifact_now(cx, &made.id).unwrap();
    assert_eq!(saved.body, wired(None, &[&text]));

    edit(cx);
    cx.update(|cx| {
        let body = view.read(cx).inputs.artifact_body.read(cx).value();
        assert_eq!(body, saved.body);
    });
    click(cx, window, "artifact-save");
    assert_eq!(artifact_now(cx, &made.id).unwrap(), saved);

    edit(cx);
    set_editor_body(cx, window, &view, "<p>名前はまだ無い。</p>");
    click(cx, window, "artifact-save");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::ArtifactEdit);
        let broken = malakt_core::artifact::not_composition("");
        assert!(v.error.as_ref().unwrap().contains(&broken));
    });
    assert_eq!(artifact_now(cx, &made.id).unwrap(), saved);
    click(cx, window, "artifact-cancel");

    let row = row_of(cx);
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", row), cx)
    });
    click(cx, window, ("artifact-download", row));
    let page = store(cx, |s| s.artifact_page(&made.id).unwrap());
    assert!(page.contains("<main><p>吾輩は猫である。</p></main>"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("p5tj2xnc.html")).unwrap(),
        page
    );

    let frame = cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            let layout = "<article><malakt-slot></malakt-slot></article>";
            let files = [("y9fz3wqd.css".to_owned(), b"p{}".to_vec())];
            let kind = malakt_core::artifact::Kind::Html;
            let made = db
                .store
                .create_artifact_with_files(None, "h3nd8wzr", kind, layout, &files);
            cx.notify();
            made.unwrap().id
        })
    });
    edit(cx);
    set_editor_body(cx, window, &view, &wired(Some(&frame), &[&text]));
    click(cx, window, "artifact-download");
    let saved_zip = std::fs::File::open(dir.path().join("p5tj2xnc.zip")).unwrap();
    let mut zip = zip::ZipArchive::new(saved_zip).unwrap();
    let mut names: Vec<String> = zip.file_names().map(str::to_owned).collect();
    names.sort();
    assert_eq!(names, ["index.html", "y9fz3wqd.css"]);
    let mut whole = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("index.html").unwrap(), &mut whole).unwrap();
    assert!(
        whole.contains("<article><p>吾輩は猫である。</p></article>"),
        "{whole}"
    );
    assert_eq!(artifact_now(cx, &made.id).unwrap(), saved);
}

#[gpui_kit::test]
fn the_artifact_editor_keeps_changes_made_elsewhere(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let id = make_artifact(cx, None, "メモ", "<p>1</p>");
    click(cx, window, "nav-artifacts");
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", 0usize), cx)
    });
    click(cx, window, ("artifact-edit", 0usize));

    set_artifact_body(cx, &id, "<p>2</p>");
    ui(cx, window, |window, cx| {
        let title = view.read(cx).inputs.artifact_title.clone();
        title.update(cx, |s, cx| s.set_value("考もなかっ", window, cx));
    });
    click(cx, window, "artifact-save");
    let now = artifact_now(cx, &id).unwrap();
    assert_eq!(
        (now.title.as_str(), now.body.as_str()),
        ("考もなかっ", "<p>2</p>")
    );

    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", 0usize), cx)
    });
    click(cx, window, ("artifact-edit", 0usize));
    set_artifact_body(cx, &id, "<p>3</p>");
    set_editor_body(cx, window, &view, "<p>ャーニャー</p>");
    click(cx, window, "artifact-save");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::ArtifactEdit);
        let error = v.error.clone().expect("前はまだ");
        assert_eq!(
            error.to_string(),
            artifact_list::clashed_edit("考もなかっ", &[artifact_list::Field::Body])
        );
    });
    assert_eq!(artifact_body(cx, &id).as_deref(), Some("<p>3</p>"));
    click(cx, window, "artifact-reload");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.error, None);
        assert_eq!(v.inputs.artifact_body.read(cx).value(), "<p>3</p>");
    });
    set_editor_body(cx, window, &view, "<p>4</p>");
    click(cx, window, "artifact-save");
    assert_eq!(artifact_body(cx, &id).as_deref(), Some("<p>4</p>"));

    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", 0usize), cx)
    });
    click(cx, window, ("artifact-edit", 0usize));
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            db.store.delete_artifact(&id).unwrap();
            cx.notify();
        })
    });
    set_editor_body(cx, window, &view, "<p>5</p>");
    click(cx, window, "artifact-save");
    cx.update(|cx| {
        let error = view.read(cx).error.clone().expect("前はまだ");
        assert_eq!(
            error.to_string(),
            artifact_list::deleted_elsewhere("考もなかっ")
        );
    });
    assert!(artifact_now(cx, &id).is_none());
}

#[gpui_kit::test]
fn an_artifact_page_reads_task_data(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    let task = task_with(cx, "");
    let id = make_artifact(cx, None, "て人間と", "<p>読み込み中</p>");
    let other = make_artifact(cx, None, "メモ", "<p>メモ</p>");
    toggle_bots(cx, window);
    let url = malakt_mahoz::artifact::page_url(&id);
    let tab = open_page(cx, window, &url);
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
    ask(
        cx,
        &malakt_mahoz::artifact::page_url(&other),
        json!({"id": 3, "name": "list_tasks"}),
    );
    assert_eq!(answers(&fake).len(), 2);
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| db.unlocked = false);
    });
    ask(cx, &url, json!({"id": 4, "name": "list_tasks"}));
    let got = answers(&fake);
    let locked = malakt_ai::artifact::Barred::Locked.headline();
    assert_eq!(got[2], format!("4, {{\"error\":\"{locked}\"}});"));
}

#[gpui_kit::test]
fn an_artifact_page_copies_text_and_saves_its_files_as_a_zip(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let dir = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(downloads::DownloadDir(dir.path().to_owned())));
    let id = cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            db.store
                .create_artifact_with_files(
                    None,
                    "吾輩",
                    malakt_core::artifact::Kind::Html,
                    "<script src=\"app.js\"></script>",
                    &[("app.js".into(), b"let a = 1;".to_vec())],
                )
                .unwrap()
                .id
        })
    });
    toggle_bots(cx, window);
    let url = malakt_mahoz::artifact::page_url(&id);
    let tab = open_page(cx, window, &url);
    let fake = world.fake(tab);
    world.send(
        tab,
        Event::Data {
            from: url.clone(),
            asked: json!({"id": 5, "name": "copy_text", "args": {"text": "吾輩は猫である"}})
                .to_string(),
        },
    );
    ui(cx, window, |_, _| {});
    assert!(fake
        .calls
        .borrow()
        .iter()
        .any(|c| c == "eval window.__malaktData(5, {\"ok\":null});"));
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(copied.as_deref(), Some("吾輩は猫である"));

    click(cx, window, "nav-artifacts");
    let row = cx.update(|cx| {
        view.read(cx)
            .artifacts
            .iter()
            .position(|a| a.id == id)
            .unwrap()
    });
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", row), cx)
    });
    click(cx, window, ("artifact-download", row));
    let saved = dir.path().join("吾輩.zip");
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&saved).unwrap()).unwrap();
    let mut names: Vec<String> = zip.file_names().map(str::to_owned).collect();
    names.sort();
    assert_eq!(names, ["app.js", "index.html"]);
    let mut script = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("app.js").unwrap(), &mut script).unwrap();
    assert_eq!(script, "let a = 1;");
}

#[derive(Clone, Copy, Debug)]
enum ShellSpot {
    Docked,
    Window,
    Pane,
    Child,
}

thread_local! {
    static SHELL_DB: std::cell::RefCell<Option<(tempfile::TempDir, std::path::PathBuf)>> =
        const { std::cell::RefCell::new(None) };
}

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

struct ShellHere {
    window: AnyWindowHandle,
    app: TestAppContext,
    world: Option<World>,
}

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
            shell_menu(cx, window, "別ウィンドウで開く");
            match cx.update(|cx| ai::shared(cx).read(cx).shell_place) {
                ShellPlace::Window(handle) => cx
                    .update(|cx| malakt_mahoz::ipc::local_window(handle, cx))
                    .expect("しかもあとで聞くとそれは書生と"),
                other => panic!("した感じがあったばかりであ: {other:?}"),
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

fn a_browser_works_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(cx, window, "ブラウザ");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(cx, window, "ij8nrifm.example/a", "enter");
    let fake = world.fake(tab);
    assert!(fake
        .calls
        .borrow()
        .contains(&"load https://ij8nrifm.example/a".to_owned()));
    assert!(fake.visible.get(), "られてぷうわり");
    fake.history.set((true, false));
    world.send(
        tab,
        Event::Load {
            done: true,
            url: "https://ij8nrifm.example/a".into(),
        },
    );
    ui(cx, window, |_, _| {});
    click(cx, window, "browser-back");
    click(cx, window, "browser-reload");
    let calls = fake.calls.borrow().clone();
    assert!(
        calls.ends_with(&["back".to_owned(), "reload".to_owned()]),
        "{calls:?}"
    );
    add_tab(cx, window, "ブラウザ");
    assert_eq!(terms(cx, |t| t.pages.len()), 2);
}
every_shell_place!(every_shell_place_browses, a_browser_works_here);

fn a_page_tool_answers_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(&mut on, window, "ブラウザ");
    let tab = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(&mut on, window, "ij8nrifm.example/a", "enter");
    pump(cx, &mut on);
    *world.fake(tab).page_tool.borrow_mut() =
        Some(json!({"done": true, "result": r#"{"added":"q7xk2mvp"}"#}));
    let answer = Rc::new(RefCell::new(None));
    let slot = answer.clone();
    on.update(|cx| {
        cx.spawn(async move |cx| {
            let args = json!({"tab": tab, "name": "q7xk2mvp", "input": {}});
            *slot.borrow_mut() = Some(browser::call_page_tool(&args, None, cx).await);
        })
        .detach();
    });
    for _ in 0..40 {
        pump(cx, &mut on);
        if answer.borrow().is_some() {
            break;
        }
        on.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    let told = answer.borrow_mut().take().expect("返事が届く").unwrap();
    let told: Value = serde_json::from_str(&told).unwrap();
    assert_eq!(told["result"]["added"], "q7xk2mvp", "{spot:?}");
}
every_shell_place!(
    every_shell_place_calls_a_page_tool,
    a_page_tool_answers_here
);

#[gpui_kit::test]
fn a_finished_page_tool_leaves_another_running_one_keeping_pages_behind(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    let call = |cx: &mut TestAppContext, done: bool| {
        let state = match done {
            true => json!({"done": true, "result": "null"}),
            false => json!({"done": false}),
        };
        *world.fake(tab).page_tool.borrow_mut() = Some(state);
        cx.update(|cx| {
            cx.spawn(async move |cx| {
                let args = json!({"tab": tab, "name": "q7xk2mvp", "input": {}});
                browser::call_page_tool(&args, None, cx).await.unwrap();
            })
            .detach();
        });
        cx.run_until_parked();
    };
    call(cx, false);
    call(cx, true);
    *world.fake(tab).page_tool.borrow_mut() = Some(json!({"done": false}));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(4));
    cx.run_until_parked();
    world.send(tab, Event::NewTab("https://ij8nrifm.example/b".into()));
    cx.run_until_parked();
    assert_eq!(terms(cx, |t| t.order()).len(), 2);
    assert_eq!(terms(cx, |t| t.active), Some(tab));
}

#[gpui_kit::test]
fn pages_opened_while_a_bot_calls_a_page_tool_stay_behind(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    let windows = |cx: &mut TestAppContext| cx.update(|cx| cx.windows().len());
    *world.fake(tab).page_tool.borrow_mut() = Some(json!({"done": true, "result": "null"}));
    cx.update(|cx| {
        cx.spawn(async move |cx| {
            let args = json!({"tab": tab, "name": "q7xk2mvp", "input": {}});
            browser::call_page_tool(&args, None, cx).await.unwrap();
        })
        .detach();
    });
    cx.run_until_parked();
    world.send(tab, Event::NewTab("https://ij8nrifm.example/b".into()));
    world.send(tab, Event::Popup("https://ij8nrifm.example/c".into()));
    world.opened_by(tab, "https://ij8nrifm.example/d", true);
    cx.run_until_parked();
    assert_eq!(terms(cx, |t| t.order()).len(), 4);
    assert_eq!(terms(cx, |t| t.active), Some(tab));
    assert_eq!(windows(cx), 1);
    world.send(tab, Event::WindowHint(WindowHint::User));
    world.send(tab, Event::NewTab("https://ij8nrifm.example/e".into()));
    cx.run_until_parked();
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.url.clone())).as_deref(),
        Some("https://ij8nrifm.example/e")
    );
}

fn a_page_opened_behind_by_a_page_tool_is_kept_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(&mut on, window, "ブラウザ");
    let tab = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(&mut on, window, "ij8nrifm.example/a", "enter");
    pump(cx, &mut on);
    *world.fake(tab).page_tool.borrow_mut() = Some(json!({"done": false}));
    let args = json!({"tab": tab, "name": "q7xk2mvp", "input": {}});
    let running = on.update(|cx| {
        cx.spawn(async move |cx| browser::call_page_tool(&args, None, cx).await.map(drop))
    });
    pump(cx, &mut on);
    world.opened_by(tab, "https://ij8nrifm.example/b", false);
    for _ in 0..4 {
        pump(cx, &mut on);
    }
    let opened = terms(&mut on, |t| t.order().last().copied()).expect("タブが開く");
    assert_ne!(opened, tab, "{spot:?}");
    assert_eq!(terms(&mut on, |t| t.active), Some(tab), "{spot:?}");
    for app in [cx.clone(), on.clone()].iter_mut() {
        assert_eq!(
            terms(app, |t| t.page(opened).and_then(|p| p.title.clone())).as_deref(),
            Some("w3nq8tdz"),
            "{spot:?}"
        );
    }
    drop(running);
}
every_shell_place!(
    every_shell_place_keeps_a_page_opened_behind_by_a_page_tool,
    a_page_opened_behind_by_a_page_tool_is_kept_here
);

fn a_page_tool_still_running_is_waited_for_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(&mut on, window, "ブラウザ");
    let tab = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(&mut on, window, "ij8nrifm.example/a", "enter");
    pump(cx, &mut on);
    let mut call = |args: Value, state: Value, stopped: bool| {
        *world.fake(tab).page_tool.borrow_mut() = Some(state);
        let answer = Rc::new(RefCell::new(None));
        let slot = answer.clone();
        let asked = on.update(|cx| {
            cx.spawn(async move |cx| {
                *slot.borrow_mut() = Some(browser::call_page_tool(&args, None, cx).await);
            })
        });
        if stopped {
            pump(cx, &mut on);
            drop(asked);
            pump(cx, &mut on);
            return Value::Null;
        }
        asked.detach();
        for _ in 0..100 {
            pump(cx, &mut on);
            if answer.borrow().is_some() {
                break;
            }
            on.executor()
                .advance_clock(std::time::Duration::from_secs(1));
        }
        let told = answer.borrow_mut().take().expect("返事が届く").unwrap();
        serde_json::from_str::<Value>(&told).unwrap()
    };
    let first = call(
        json!({"tab": tab, "name": "q7xk2mvp", "input": {}}),
        json!({"done": false}),
        false,
    );
    call(
        json!({"name": "q7xk2mvp", "run": first["running"]}),
        json!({"done": false}),
        true,
    );
    let done = call(
        json!({"name": "q7xk2mvp", "run": first["running"]}),
        json!({"done": true, "result": r#"{"added":"w3nd8kfa"}"#}),
        false,
    );
    assert_eq!(done["result"]["added"], "w3nd8kfa", "{spot:?} {first}");
}
every_shell_place!(
    every_shell_place_waits_for_a_running_page_tool,
    a_page_tool_still_running_is_waited_for_here
);

fn a_page_tool_receives_a_file_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(&mut on, window, "ブラウザ");
    let tab = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(&mut on, window, "ij8nrifm.example/a", "enter");
    pump(cx, &mut on);
    *world.fake(tab).page_tool.borrow_mut() = Some(json!({"done": true, "result": "null"}));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q7xk2mvp.svg");
    std::fs::write(&path, "<svg/>").unwrap();
    let answer = Rc::new(RefCell::new(None));
    let slot = answer.clone();
    on.update(|cx| {
        cx.spawn(async move |cx| {
            let args = json!({"tab": tab, "name": "q7xk2mvp", "input": {"k3vb8wza": {"$file": path, "as": "base64"}}});
            *slot.borrow_mut() = Some(browser::call_page_tool(&args, None, cx).await);
        })
        .detach();
    });
    for _ in 0..40 {
        pump(cx, &mut on);
        if answer.borrow().is_some() {
            break;
        }
        on.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    answer.borrow_mut().take().expect("返事が届く").unwrap();
    let calls = world.fake(tab).calls.borrow().clone();
    assert!(
        calls
            .iter()
            .any(|c| c.contains(r#"{"k3vb8wza":"PHN2Zy8+"}"#)),
        "{spot:?} {calls:?}"
    );
}
every_shell_place!(
    every_shell_place_sends_a_file_to_a_page_tool,
    a_page_tool_receives_a_file_here
);

fn a_page_tool_receives_the_clipboard_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(&mut on, window, "ブラウザ");
    let tab = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(&mut on, window, "ij8nrifm.example/a", "enter");
    pump(cx, &mut on);
    *world.fake(tab).page_tool.borrow_mut() = Some(json!({"done": true, "result": "null"}));
    on.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("q7xk2mvp".into())));
    let answer = Rc::new(RefCell::new(None));
    let slot = answer.clone();
    on.update(|cx| {
        cx.spawn(async move |cx| {
            let args = json!({"tab": tab, "name": "q7xk2mvp", "input": {"k3vb8wza": {"$clipboard": true, "as": "text"}}});
            *slot.borrow_mut() = Some(browser::call_page_tool(&args, None, cx).await);
        })
        .detach();
    });
    for _ in 0..40 {
        pump(cx, &mut on);
        if answer.borrow().is_some() {
            break;
        }
        on.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    let told = answer.borrow_mut().take().expect("返事が届く").unwrap();
    let told: Value = serde_json::from_str(&told).unwrap();
    assert_eq!(
        told["clipboard"],
        json!({"kind": "text", "size": 8}),
        "{spot:?}"
    );
    let calls = world.fake(tab).calls.borrow().clone();
    assert!(
        calls
            .iter()
            .any(|c| c.contains(r#"{"k3vb8wza":"q7xk2mvp"}"#)),
        "{spot:?} {calls:?}"
    );
}
every_shell_place!(
    every_shell_place_sends_the_clipboard_to_a_page_tool,
    a_page_tool_receives_the_clipboard_here
);

const RED_ICON: &str = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'%3E%3Crect width='16' height='16' fill='red'/%3E%3C/svg%3E";

fn a_tab_shows_the_icon_of_its_page_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(&mut on, window, "ブラウザ");
    let tab = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(&mut on, window, "ij8nrifm.example/a", "enter");
    move_page(
        world,
        tab,
        "https://ij8nrifm.example/a",
        Event::Load {
            done: true,
            url: "https://ij8nrifm.example/a".into(),
        },
    );
    pump(cx, &mut on);
    let icon = ("browser-tab-favicon", tab as usize);
    assert!(!found(&mut on, window, icon), "{spot:?}");
    world.send(tab, Event::Icon(RED_ICON.into()));
    pump(cx, &mut on);
    assert!(visible(&mut on, window, icon), "{spot:?}");
    assert!(
        visible(&mut on, window, ("browser-tab", tab as usize)),
        "{spot:?}"
    );
    move_page(
        world,
        tab,
        "https://w3n8c5rd.example/",
        Event::Load {
            done: false,
            url: "https://w3n8c5rd.example/".into(),
        },
    );
    pump(cx, &mut on);
    assert!(!found(&mut on, window, icon), "{spot:?}");
}
every_shell_place!(
    every_shell_place_shows_the_page_icon_on_its_tab,
    a_tab_shows_the_icon_of_its_page_here
);

#[gpui_kit::test]
fn tab_icons_come_back_after_a_restart(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(
            "browser.tabs",
            Some(r#"["https://ij8nrifm.example/a","https://w3n8c5rd.example/b"]"#),
        )
        .unwrap();
    let icons = json!([RED_ICON, null]).to_string();
    store
        .set_setting("browser.tab_icons", Some(&icons))
        .unwrap();
    let world = start(cx, store);
    let (window, _view) = open(cx);
    let tabs: Vec<u64> = terms(cx, |t| t.pages.iter().map(|p| p.id).collect());
    open_shell(cx, window);
    assert!(world.made.borrow().is_empty());
    assert!(visible(
        cx,
        window,
        ("browser-tab-favicon", tabs[0] as usize)
    ));
    assert!(!found(
        cx,
        window,
        ("browser-tab-favicon", tabs[1] as usize)
    ));
    let saved = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            malakt_mahoz::db::shared(cx)
                .read(cx)
                .store
                .setting("browser.tab_icons")
                .unwrap()
        })
    };
    click(cx, window, ("browser-tab", tabs[1] as usize));
    click(cx, window, ("browser-tab", tabs[0] as usize));
    assert_eq!(saved(cx).as_deref(), Some(icons.as_str()));
    click(cx, window, ("browser-tab", tabs[1] as usize));
    world.send(tabs[1], Event::Icon(RED_ICON.into()));
    ui(cx, window, |_, _| {});
    assert!(visible(
        cx,
        window,
        ("browser-tab-favicon", tabs[1] as usize)
    ));
    assert_eq!(saved(cx), Some(json!([RED_ICON, RED_ICON]).to_string()));
    click(cx, window, ("browser-tab", tabs[0] as usize));
    click(cx, window, ("term-close", tabs[0] as usize));
    assert_eq!(saved(cx), Some(json!([RED_ICON]).to_string()));
}

fn a_composed_page_follows_its_frame_and_parts_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let frame = make_artifact(
        cx,
        None,
        "q7xk2mvp",
        "<article><malakt-slot></malakt-slot></article>",
    );
    let text = make_artifact(cx, None, "w3n8c5rd", "<p>吾輩は猫である。</p>");
    let other = make_artifact(cx, None, "t6rc1vbn", "<p>何でも薄暗い</p>");
    let made = make_composed(cx, "p5tj2xnc", &frame, &[&text]);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(&mut on, window, "ブラウザ");
    let tab = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(&mut on, window, &malakt_core::artifact::url(&made), "enter");
    pump(cx, &mut on);
    let fake = world.fake(tab);
    assert_eq!(
        *fake.url.borrow(),
        malakt_mahoz::artifact::page_url(&made),
        "{spot:?}"
    );

    set_artifact_body(cx, &other, "<p>じめじめした所で</p>");
    pump(cx, &mut on);
    assert_eq!(reloads(&fake), 0, "{spot:?}");
    set_artifact_body(cx, &text, "<p>名前はまだ無い。</p>");
    pump(cx, &mut on);
    assert_eq!(reloads(&fake), 1, "{spot:?}");
    set_artifact_body(cx, &frame, "<section><malakt-slot></malakt-slot></section>");
    pump(cx, &mut on);
    assert_eq!(reloads(&fake), 2, "{spot:?}");
}
every_shell_place!(
    every_shell_place_reloads_a_composed_page_when_what_is_inside_changes,
    a_composed_page_follows_its_frame_and_parts_here
);

fn a_page_rewrites_what_is_wired_into_it_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let layout = "<textarea></textarea><malakt-slot as=\"page\"></malakt-slot>";
    let frame = make_artifact(cx, None, "q7xk2mvp", layout);
    let game = make_artifact(cx, None, "w3n8c5rd", "<p>吾輩は猫である。</p>");
    let other = make_artifact(cx, None, "t6rc1vbn", "<p>何でも薄暗い</p>");
    let made = make_composed(cx, "p5tj2xnc", &frame, &[&game]);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let world = here.world.as_ref().unwrap_or(&world);
    let url = malakt_mahoz::artifact::page_url(&made);
    add_tab(&mut on, window, "ブラウザ");
    let tab = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(&mut on, window, &malakt_core::artifact::url(&made), "enter");
    pump(cx, &mut on);
    let fake = world.fake(tab);
    assert_eq!(*fake.url.borrow(), url, "{spot:?}");
    set_artifact_body(cx, &other, "<p>じめじめした所で</p>");
    pump(cx, &mut on);
    let ask = |cx: &mut TestAppContext, on: &mut TestAppContext, call: u64, asked: Value| {
        let asked = json!({"id": call, "name": asked["name"], "args": asked["args"]});
        world.send(
            tab,
            Event::Data {
                from: url.clone(),
                asked: asked.to_string(),
            },
        );
        pump(cx, on);
        let answer = page_answer(on, window, &fake, call);
        let answer = answer.strip_suffix(");").unwrap_or(&answer);
        serde_json::from_str::<Value>(answer).unwrap()
    };

    let read = ask(cx, &mut on, 1, json!({"name": "parts"}));
    let part = &read["ok"][0];
    assert_eq!(part["id"], game.as_str(), "{spot:?}: {read}");
    assert_eq!(part["content"], "<p>吾輩は猫である。</p>", "{spot:?}");
    assert_eq!(reloads(&fake), 0, "{spot:?}");

    let quiet = json!({"name": "save_part", "args": {
        "id": game, "content": "<p>名前はまだ無い。</p>", "at": part["updated_at"], "reload": false,
    }});
    let saved = ask(cx, &mut on, 2, quiet);
    assert!(saved["ok"]["updated_at"].is_i64(), "{spot:?}: {saved}");
    assert_eq!(
        artifact_body(cx, &game).as_deref(),
        Some("<p>名前はまだ無い。</p>"),
        "{spot:?}"
    );
    assert_eq!(reloads(&fake), 0, "{spot:?}");

    let stale = json!({"name": "save_part", "args": {
        "id": game, "content": "<p>どこで生れたか</p>", "at": part["updated_at"],
    }});
    let refused = ask(cx, &mut on, 3, stale);
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|e| malakt_ai::artifact::Barred::Rewritten("w3n8c5rd").shows(e)),
        "{spot:?}: {refused}"
    );
    assert_eq!(reloads(&fake), 0, "{spot:?}");
    let loud = json!({"name": "save_part", "args": {
        "id": game, "content": "<p>どこで生れたか</p>", "at": saved["ok"]["updated_at"],
    }});
    ask(cx, &mut on, 4, loud);
    assert_eq!(
        artifact_body(cx, &game).as_deref(),
        Some("<p>どこで生れたか</p>"),
        "{spot:?}"
    );
    assert_eq!(reloads(&fake), 1, "{spot:?}");

    set_artifact_body(cx, &game, "<p>とんと見当がつかぬ。</p>");
    pump(cx, &mut on);
    assert_eq!(reloads(&fake), 2, "{spot:?}");
}
every_shell_place!(
    every_shell_place_lets_a_page_rewrite_what_is_wired_into_it,
    a_page_rewrites_what_is_wired_into_it_here
);

fn make_markdown(cx: &mut TestAppContext, title: &str, body: &str) -> String {
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            let kind = malakt_core::artifact::Kind::Markdown;
            let made = db.store.create_artifact(None, title, kind, body).unwrap();
            cx.notify();
            made.id
        })
    })
}

fn a_page_is_rewritten_where_it_is_shown_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let layout = "<article><malakt-slot></malakt-slot></article>";
    let frame = make_artifact(cx, None, "q7xk2mvp", layout);
    let written = "# 吾輩は猫である\n\n名前はまだ無い。\n";
    let text = make_markdown(cx, "w3n8c5rd", written);
    let other = make_markdown(cx, "t6rc1vbn", "何でも薄暗い");
    let made = make_composed(cx, "p5tj2xnc", &frame, &[&text]);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let world = here.world.as_ref().unwrap_or(&world);
    let url = malakt_mahoz::artifact::page_url(&made);
    let edit = format!("{url}.edit/");
    add_tab(&mut on, window, "ブラウザ");
    let tab = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(&mut on, window, &malakt_core::artifact::url(&made), "enter");
    pump(cx, &mut on);
    let fake = world.fake(tab);
    assert_eq!(*fake.url.borrow(), url, "{spot:?}");
    set_artifact_body(cx, &other, "じめじめした所で");
    pump(cx, &mut on);
    let toggled = |fake: &Fake| {
        let asked = format!("eval {}", malakt_mahoz::artifact_direct::TOGGLE);
        fake.calls.borrow().iter().filter(|c| **c == asked).count()
    };
    let shown = |on: &mut TestAppContext| terms(on, |t| t.page(tab).unwrap().url.clone());
    let moved = |cx: &mut TestAppContext, on: &mut TestAppContext, to: &str| {
        to.clone_into(&mut fake.url.borrow_mut());
        for done in [false, true] {
            let url = to.to_owned();
            world.send(tab, Event::Load { done, url });
        }
        pump(cx, on);
    };
    let ask = |cx: &mut TestAppContext, on: &mut TestAppContext, from: &str, call: u64, at: i64| {
        let blocks = json!([{"keep": [0, 23]}, {"html": "<p>名前は<b>まだ</b>無い。</p>"}]);
        let parts = json!([{"id": text, "at": at, "blocks": blocks}]);
        let asked = json!({"id": call, "name": "direct_save", "args": {"parts": parts}});
        let (from, asked) = (from.to_owned(), asked.to_string());
        world.send(tab, Event::Data { from, asked });
        pump(cx, on);
        let answer = page_answer(on, window, &fake, call);
        let answer = answer.strip_suffix(");").unwrap_or(&answer);
        serde_json::from_str::<Value>(answer).unwrap()
    };
    let at = |cx: &mut TestAppContext| store(cx, |s| s.artifact(&text).unwrap().updated_at);

    assert_eq!(toggled(&fake), 0, "{spot:?}");
    press_in_page(&mut on, world, window, tab, key("ctrl-e", "cmd-e"));
    pump(cx, &mut on);
    assert_eq!(toggled(&fake), 1, "{spot:?}");
    moved(cx, &mut on, &edit);
    assert_eq!(shown(&mut on), edit, "{spot:?}");
    press_in_page(&mut on, world, window, tab, key("ctrl-e", "cmd-e"));
    pump(cx, &mut on);
    assert_eq!(toggled(&fake), 1, "{spot:?}");
    assert_eq!(
        setting(cx, "browser.tabs"),
        Some(json!([url]).to_string()),
        "{spot:?}"
    );

    let first = at(cx);
    set_artifact_body(cx, &text, "# 吾輩は猫である\n\nどこで生れたか\n");
    pump(cx, &mut on);
    assert_eq!(reloads(&fake), 0, "{spot:?}");
    let refused = ask(cx, &mut on, &edit, 1, first);
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|e| e.contains(malakt_ai::artifact::direct::rewritten_elsewhere())),
        "{spot:?}: {refused}"
    );
    assert_eq!(
        artifact_body(cx, &text).as_deref(),
        Some("# 吾輩は猫である\n\nどこで生れたか\n"),
        "{spot:?}"
    );

    let now = at(cx);
    let outside = ask(cx, &mut on, &url, 2, now);
    assert!(outside["error"].is_string(), "{spot:?}: {outside}");
    assert_eq!(at(cx), now, "{spot:?}");
    let saved = ask(cx, &mut on, &edit, 3, now);
    assert_eq!(saved["ok"]["saved"], 1, "{spot:?}: {saved}");
    assert_eq!(
        artifact_body(cx, &text).as_deref(),
        Some("# 吾輩は猫である\n\n名前は**まだ**無い。\n"),
        "{spot:?}"
    );
    assert_eq!(reloads(&fake), 0, "{spot:?}");
    assert_eq!(
        artifact_body(cx, &other).as_deref(),
        Some("じめじめした所で"),
        "{spot:?}"
    );
    moved(cx, &mut on, &url);
    assert_eq!(shown(&mut on), url, "{spot:?}");
    assert_eq!(reloads(&fake), 0, "{spot:?}");

    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            assert!(db.store.undo().unwrap());
            cx.notify();
        })
    });
    pump(cx, &mut on);
    assert_eq!(
        artifact_body(cx, &text).as_deref(),
        Some("# 吾輩は猫である\n\nどこで生れたか\n"),
        "{spot:?}"
    );
    let focused = |fake: &Fake| fake.calls.borrow().iter().filter(|c| *c == "focus").count();
    let before = focused(&fake);
    click(&mut on, window, "browser-artifact-edit");
    pump(cx, &mut on);
    assert_eq!(focused(&fake), before + 1, "{spot:?}");
    assert_eq!(toggled(&fake), 2, "{spot:?}");
    world.send(tab, Event::EditPage);
    pump(cx, &mut on);
    assert_eq!(toggled(&fake), 3, "{spot:?}");
}
every_shell_place!(
    every_shell_place_rewrites_a_page_where_it_is_shown,
    a_page_is_rewritten_where_it_is_shown_here
);

fn what_is_being_written_on_a_page_stays_with_its_tab_here(
    cx: &mut TestAppContext,
    spot: ShellSpot,
) {
    let world = start_for(cx, spot);
    let made = make_markdown(cx, "w3n8c5rd", "名前はまだ無い。\n");
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let world = here.world.as_ref().unwrap_or(&world);
    let url = malakt_mahoz::artifact::page_url(&made);
    let edit = format!("{url}.edit/");
    let open = |cx: &mut TestAppContext, on: &mut TestAppContext| {
        add_tab(on, window, "ブラウザ");
        let tab = terms(on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
        input_and_press(on, window, &malakt_core::artifact::url(&made), "enter");
        pump(cx, on);
        tab
    };
    let moved = |cx: &mut TestAppContext, on: &mut TestAppContext, tab: u64, to: &str| {
        to.clone_into(&mut world.fake(tab).url.borrow_mut());
        for done in [false, true] {
            let url = to.to_owned();
            world.send(tab, Event::Load { done, url });
        }
        pump(cx, on);
    };
    let send =
        |cx: &mut TestAppContext, on: &mut TestAppContext, tab: u64, from: &str, asked: Value| {
            let call = asked["id"].as_u64().unwrap();
            let (from, asked) = (from.to_owned(), asked.to_string());
            world.send(tab, Event::Data { from, asked });
            pump(cx, on);
            let answer = page_answer(on, window, &world.fake(tab), call);
            let answer = answer.strip_suffix(");").unwrap_or(&answer);
            serde_json::from_str::<Value>(answer).unwrap()
        };
    let keep =
        |cx: &mut TestAppContext, on: &mut TestAppContext, tab: u64, call: u64, draft: Value| {
            let asked = json!({"id": call, "name": "direct_draft", "args": {"draft": draft}});
            send(cx, on, tab, &edit, asked)
        };
    let read = |cx: &mut TestAppContext,
                on: &mut TestAppContext,
                tab: u64,
                from: &str,
                call: u64,
                at: i64| {
        let shown = json!([{"id": made, "nth": 0, "at": at}]);
        let asked = json!({"id": call, "name": "direct_draft_read", "args": {"areas": shown}});
        send(cx, on, tab, from, asked)
    };
    let area = |html: &str| json!({"id": made, "nth": 0, "at": 7, "html": html});
    let typed = area("<p>どこで生れたか</p>");
    let draft = json!({"areas": [typed], "fresh": false});
    let back = json!({"ok": {"areas": [typed], "rest": [], "stale": false}});

    let tab = open(cx, &mut on);
    moved(cx, &mut on, tab, &edit);
    assert_eq!(
        read(cx, &mut on, tab, &edit, 1, 7),
        json!({"ok": null}),
        "{spot:?}"
    );
    assert_eq!(
        keep(cx, &mut on, tab, 2, draft.clone()),
        json!({"ok": null}),
        "{spot:?}"
    );
    assert_eq!(read(cx, &mut on, tab, &edit, 3, 7), back, "{spot:?}");
    moved(cx, &mut on, tab, &edit);
    assert_eq!(read(cx, &mut on, tab, &edit, 4, 7), back, "{spot:?}");
    let outside = read(cx, &mut on, tab, &url, 5, 7);
    assert!(outside["error"].is_string(), "{spot:?}: {outside}");
    assert_eq!(
        artifact_body(cx, &made).as_deref(),
        Some("名前はまだ無い。\n"),
        "{spot:?}"
    );

    let beside = open(cx, &mut on);
    assert_ne!(beside, tab, "{spot:?}");
    moved(cx, &mut on, beside, &edit);
    assert_eq!(
        read(cx, &mut on, beside, &edit, 6, 7),
        json!({"ok": null}),
        "{spot:?}"
    );
    let other = json!({"areas": [area("<p>とんと見当がつかぬ</p>")], "fresh": false});
    assert_eq!(
        keep(cx, &mut on, beside, 7, other),
        json!({"ok": null}),
        "{spot:?}"
    );
    click(&mut on, window, ("browser-tab", tab as usize));
    pump(cx, &mut on);
    assert_eq!(read(cx, &mut on, tab, &edit, 8, 7), back, "{spot:?}");

    let stale = json!({"ok": {"areas": [typed], "rest": [], "stale": true}});
    assert_eq!(read(cx, &mut on, tab, &edit, 9, 8), stale, "{spot:?}");
    assert_eq!(read(cx, &mut on, tab, &edit, 10, 8), stale, "{spot:?}");
    let fresh = json!({"areas": [typed], "fresh": true});
    assert_eq!(
        keep(cx, &mut on, tab, 11, fresh),
        json!({"ok": null}),
        "{spot:?}"
    );
    assert_eq!(
        read(cx, &mut on, tab, &edit, 12, 8),
        json!({"ok": {"areas": [null], "rest": [], "stale": false}}),
        "{spot:?}"
    );
    assert_eq!(
        read(cx, &mut on, tab, &edit, 13, 8),
        json!({"ok": null}),
        "{spot:?}"
    );

    assert_eq!(
        keep(cx, &mut on, tab, 14, draft.clone()),
        json!({"ok": null}),
        "{spot:?}"
    );
    assert_eq!(
        keep(cx, &mut on, tab, 15, Value::Null),
        json!({"ok": null}),
        "{spot:?}"
    );
    assert_eq!(
        read(cx, &mut on, tab, &edit, 16, 7),
        json!({"ok": null}),
        "{spot:?}"
    );

    assert_eq!(
        keep(cx, &mut on, tab, 17, draft.clone()),
        json!({"ok": null}),
        "{spot:?}"
    );
    moved(cx, &mut on, tab, &url);
    moved(cx, &mut on, tab, &edit);
    assert_eq!(
        read(cx, &mut on, tab, &edit, 18, 7),
        json!({"ok": null}),
        "{spot:?}"
    );
}
every_shell_place!(
    every_shell_place_keeps_what_is_being_written_on_a_page_with_its_tab,
    what_is_being_written_on_a_page_stays_with_its_tab_here
);

fn a_browser_opens_what_is_dropped_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(cx, window, "ブラウザ");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    drop_text_on(cx, window, "browser-url", "ij8nrifm.example/a");
    assert!(world
        .fake(tab)
        .calls
        .borrow()
        .contains(&"load https://ij8nrifm.example/a".to_owned()));
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.url.clone())).as_deref(),
        Some("https://ij8nrifm.example/a")
    );

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("q7xk2mvp.html");
    std::fs::write(&file, "<p>吾輩は猫である。</p>").unwrap();
    drop_on(cx, window, "browser-url", vec![file]);
    let url = terms(cx, |t| t.active_page().map(|p| p.url.clone())).unwrap();
    assert!(url.starts_with("file://"), "{spot:?} {url}");
    assert!(url.ends_with("/q7xk2mvp.html"), "{spot:?} {url}");

    drop_text_on(
        cx,
        window,
        "term-tab-area",
        "吾輩は猫である。 https://w3nd8r.example/b https://u4hz9kqe.example/c",
    );
    let urls = terms(cx, |t| {
        t.pages
            .iter()
            .filter(|p| !p.popup)
            .map(|p| p.url.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(urls.len(), 3, "{spot:?} {urls:?}");
    assert!(
        urls.contains(&"https://w3nd8r.example/b".to_owned()),
        "{urls:?}"
    );
    assert!(
        urls.contains(&"https://u4hz9kqe.example/c".to_owned()),
        "{urls:?}"
    );
}
every_shell_place!(
    every_shell_place_opens_dropped_links_and_files,
    a_browser_opens_what_is_dropped_here
);

fn a_link_menu_in_a_page_opens_the_link_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(cx, window, "ブラウザ");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    ui(cx, window, |window, cx| {
        window.input("ij8nrifm.example/a", cx);
        window.press("enter", cx);
    });
    let url = "https://ij8nrifm.example/q7xk2mvp";
    let tabs = |cx: &mut TestAppContext| {
        terms(cx, |t| {
            t.pages.iter().filter(|p| !p.popup && p.url == url).count()
        })
    };
    let settle = |cx: &mut TestAppContext| {
        ui(cx, window, |_, _| {});
        cx.run_until_parked();
        ui(cx, window, |_, _| {});
    };

    world.send(tab, Event::LinkTab(Some(url.into())));
    settle(cx);
    assert_eq!(tabs(cx), 1, "{spot:?}");
    world.send(tab, Event::LinkTab(Some(url.into())));
    settle(cx);
    assert_eq!(tabs(cx), 2, "{spot:?}");

    world.send(tab, Event::WindowHint(WindowHint::Menu(Some(url.into()))));
    world.send(tab, Event::LinkTab(None));
    settle(cx);
    assert_eq!(tabs(cx), 3, "{spot:?}");
    assert!(terms(cx, |t| t.pages.iter().all(|p| !p.popup)), "{spot:?}");

    world.send(tab, Event::FollowLink(url.into()));
    settle(cx);
    let fake = world.fake(tab);
    assert!(
        fake.calls.borrow().contains(&format!("load {url}")),
        "{spot:?}: {:?}",
        fake.calls.borrow()
    );
    assert_eq!(tabs(cx), 4, "{spot:?}");
}
every_shell_place!(
    every_shell_place_opens_a_link_from_the_menu_in_a_page,
    a_link_menu_in_a_page_opens_the_link_here
);

fn an_attachment_link_shows_the_file_in_a_tab_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let pdf = cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            let task = db
                .store
                .create_task(None, &TaskDraft::titled("んと見"))
                .unwrap();
            db.store
                .add_attachment(&task.id, None, "吾輩は猫.pdf", b"%PDF-1.4 q7xk2mvp")
                .unwrap()
        })
    });
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    let url = malakt_mahoz::attachment_page::page_url(&pdf.id, &pdf.name);
    add_tab(cx, window, "ブラウザ");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(
        cx,
        window,
        &malakt_core::attachmentlink::url(&pdf.id),
        "enter",
    );
    let fake = world.fake(tab);
    assert!(
        fake.calls.borrow().contains(&format!("load {url}")),
        "{spot:?}: {:?}",
        fake.calls.borrow()
    );
    assert_eq!(
        terms(cx, |t| t.page(tab).map(|p| p.label())),
        Some("吾輩は猫.pdf".into()),
        "{spot:?}"
    );
    assert!(found(cx, window, "browser-attachment-app"), "{spot:?}");
    assert!(!found(cx, window, "browser-artifact-download"), "{spot:?}");
    add_tab(cx, window, "ブラウザ");
    input_and_press(cx, window, "ij8nrifm.example/a", "enter");
    assert_ne!(terms(cx, |t| t.active_page().map(|p| p.id)), Some(tab));
    assert!(!found(cx, window, "browser-attachment-app"), "{spot:?}");
}
every_shell_place!(
    every_shell_place_shows_an_attachment_in_a_tab,
    an_attachment_link_shows_the_file_in_a_tab_here
);

fn web_server(reply: &'static [u8]) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let got: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = got.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                break;
            };
            let mut read = Vec::new();
            let mut buf = [0u8; 1024];
            loop {
                let end = read.windows(4).position(|w| w == b"\r\n\r\n");
                if let Some(end) = end {
                    let head = String::from_utf8_lossy(&read[..end]).to_ascii_lowercase();
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .map_or(0, |n| n.trim().parse::<usize>().unwrap());
                    if read.len() >= end + 4 + length {
                        break;
                    }
                }
                match std::io::Read::read(&mut stream, &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => read.extend_from_slice(&buf[..n]),
                }
            }
            seen.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&read).into_owned());
            let _ = std::io::Write::write_all(&mut stream, reply);
        }
    });
    (port, got)
}

fn page_answer(cx: &mut TestAppContext, window: AnyWindowHandle, fake: &Fake, call: u64) -> String {
    let head = format!("eval window.__malaktData({call}, ");
    for _ in 0..500 {
        ui(cx, window, |_, _| {});
        let answer = fake
            .calls
            .borrow()
            .iter()
            .find_map(|c| c.strip_prefix(&head).map(str::to_owned));
        if let Some(answer) = answer {
            return answer;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!(
        "ページに {call} の答えが届かない: {:?}",
        fake.calls.borrow()
    );
}

fn page_fetch(world: &World, tab: u64, from: &str, call: u64, url: &str) {
    world.send(
        tab,
        Event::Data {
            from: from.to_owned(),
            asked: json!({"id": call, "name": "fetch", "args": {
                "url": url,
                "method": "POST",
                "headers": [["x-q7xk2mvp", "w8dz"]],
                "body": "5ZC+6Lyp44Gv54yr44Gn44GC44KL",
            }})
            .to_string(),
        },
    );
}

const CREATED: &[u8] =
    b"HTTP/1.1 201 Created\r\ncontent-length: 8\r\nx-w8dz: r4ty\r\nconnection: close\r\n\r\nq7xk2mvp";

fn open_artifact(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> (u64, String) {
    add_tab(cx, window, "ブラウザ");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(cx, window, &malakt_core::artifact::url(id), "enter");
    let page = malakt_mahoz::artifact::page_url(id);
    assert_eq!(
        terms(cx, |t| t.page(tab).map(|p| p.url.clone())),
        Some(page.clone())
    );
    (tab, page)
}

fn an_artifact_page_talks_to_an_api_the_user_allows_here(cx: &mut TestAppContext, spot: ShellSpot) {
    cx.executor().allow_parking();
    let world = start_for(cx, spot);
    let id = make_artifact(cx, None, "q7xk2mvp", "<p>q7xk2mvp</p>");
    let (port, got) = web_server(CREATED);
    let api = format!("http://127.0.0.1:{port}/v1/q7xk2mvp");
    let origin = format!("http://127.0.0.1:{port}");
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    let (tab, page) = open_artifact(cx, window, &id);
    let fake = world.fake(tab);

    page_fetch(world, tab, &page, 1, &api);
    ui(cx, window, |_, _| {});
    assert!(found(cx, window, "net-ask"), "{spot:?}");
    assert!(
        found(cx, window, "open-net-busy"),
        "許可を待つ間は通信中に見せる"
    );
    assert!(got.lock().unwrap().is_empty(), "許可の前に送らない");

    click(cx, window, "net-ask-cert");
    pick(cx, window, "p12 を追加");
    assert!(cx.did_prompt_for_paths(), "{spot:?}");
    let p12 = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/legacy.p12");
    cx.simulate_path_prompt_response(move |_| Some(vec![p12]));
    ui(cx, window, |_, _| {});
    assert!(found(cx, window, "net-cert-password"), "{spot:?}");
    input(cx, window, "r4ty9vbn");
    click(cx, window, "net-cert-add");
    assert!(
        found(cx, window, "net-cert-error"),
        "違うパスワードは読めない"
    );
    ui(cx, window, |window, cx| {
        window.click("net-cert-password", cx);
        for _ in 0..8 {
            window.press("backspace", cx);
        }
        window.input("w8dz3nq7", cx);
        window.press("enter", cx);
    });
    for _ in 0..100 {
        if terms(cx, |t| t.net.certs.len()) == 1 {
            break;
        }
        ui(cx, window, |_, _| {});
    }
    let cert = terms(cx, |t| t.net.certs.clone());
    assert_eq!(cert.len(), 1, "{spot:?}");
    assert_eq!(cert[0].name, "legacy.p12");

    click(cx, window, "net-ask-allow");
    let answer = page_answer(cx, window, &fake, 1);
    assert!(
        answer.starts_with("{\"ok\":{\"status\":201,"),
        "{spot:?}: {answer}"
    );
    assert!(answer.contains("\"cTd4azJtdnA=\""), "{answer}");
    assert!(answer.contains("[\"x-w8dz\",\"r4ty\"]"), "{answer}");
    let request = got.lock().unwrap()[0].clone();
    assert!(
        request.starts_with("POST /v1/q7xk2mvp HTTP/1.1"),
        "{request}"
    );
    assert!(request.contains("x-q7xk2mvp: w8dz"), "{request}");
    assert!(request.ends_with("吾輩は猫である"), "{request}");
    assert!(!found(cx, window, "net-ask"), "{spot:?}");
    let host = store(cx, |s| s.artifact_host(&id, &origin).unwrap()).expect("許可が残る");
    assert!(host.allowed);
    assert_eq!(host.cert_id.as_deref(), Some(cert[0].id.as_str()));
    let log = terms(cx, |t| t.net.log.clone());
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].url, api);
    assert_eq!(log[0].body, "吾輩は猫である");
    assert_eq!(log[0].cert.as_deref(), Some("legacy.p12"));
}
every_shell_place!(
    every_shell_place_lets_an_artifact_talk_to_an_allowed_api,
    an_artifact_page_talks_to_an_api_the_user_allows_here
);

fn an_allowed_api_is_refused_and_forgotten_here(cx: &mut TestAppContext, spot: ShellSpot) {
    cx.executor().allow_parking();
    let world = start_for(cx, spot);
    let id = make_artifact(cx, None, "q7xk2mvp", "<p>q7xk2mvp</p>");
    let (port, got) = web_server(CREATED);
    let api = format!("http://127.0.0.1:{port}/v1/q7xk2mvp");
    let origin = format!("http://127.0.0.1:{port}");
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    let (tab, page) = open_artifact(cx, window, &id);
    let fake = world.fake(tab);
    page_fetch(world, tab, &page, 1, &api);
    ui(cx, window, |_, _| {});
    click(cx, window, "net-ask-allow");
    let answer = page_answer(cx, window, &fake, 1);
    assert!(answer.starts_with("{\"ok\":"), "{spot:?}: {answer}");

    page_fetch(world, tab, &page, 2, &api);
    let answer = page_answer(cx, window, &fake, 2);
    assert!(
        answer.starts_with("{\"ok\":"),
        "許可した送り先は聞き直さない: {answer}"
    );
    assert!(!found(cx, window, "open-net-busy"));

    let before = store(cx, |s| s.artifact_hosts().unwrap());
    click(cx, window, "open-net");
    assert!(found(cx, window, "net"), "{spot:?}");
    assert!(found(cx, window, ("net-sent", 2usize)));
    click(cx, window, ("net-sent", 2usize));
    press(cx, window, "escape");
    assert!(!found(cx, window, "net"), "Esc で閉じる");
    assert_eq!(
        store(cx, |s| s.artifact_hosts().unwrap()),
        before,
        "開いて閉じるだけでは変わらない"
    );
    click(cx, window, "open-net");
    click(cx, window, ("net-host-state", 0usize));
    click(cx, window, "net-close");
    let host = store(cx, |s| s.artifact_host(&id, &origin).unwrap()).unwrap();
    assert!(!host.allowed, "{spot:?}");
    page_fetch(world, tab, &page, 3, &api);
    let answer = page_answer(cx, window, &fake, 3);
    assert_eq!(
        answer,
        format!("{{\"error\":\"{origin} との通信は許可されていません\"}});")
    );
    assert_eq!(got.lock().unwrap().len(), 2);

    click(cx, window, "open-net");
    click(cx, window, ("net-host-forget", 0usize));
    click(cx, window, "net-close");
    assert_eq!(store(cx, |s| s.artifact_host(&id, &origin).unwrap()), None);
    page_fetch(world, tab, &page, 4, &api);
    ui(cx, window, |_, _| {});
    assert!(found(cx, window, "net-ask"), "取り消すと聞き直す");
    click(cx, window, "net-ask-deny");
    let answer = page_answer(cx, window, &fake, 4);
    assert!(answer.starts_with("{\"error\":"), "{answer}");
    assert_eq!(got.lock().unwrap().len(), 2);
    assert_eq!(
        terms(cx, |t| t
            .net
            .log
            .iter()
            .map(|s| s.state.clone())
            .collect::<Vec<_>>()),
        vec![
            malakt_mahoz::artifact_net::State::Done {
                status: 201,
                received: 8
            },
            malakt_mahoz::artifact_net::State::Done {
                status: 201,
                received: 8
            },
            malakt_mahoz::artifact_net::State::Refused,
            malakt_mahoz::artifact_net::State::Refused,
        ]
    );
}
every_shell_place!(
    every_shell_place_refuses_and_forgets_an_allowed_api,
    an_allowed_api_is_refused_and_forgotten_here
);

fn the_net_panel_keeps_inside_its_round_corners_here(cx: &mut TestAppContext, spot: ShellSpot) {
    cx.executor().allow_parking();
    let world = start_for(cx, spot);
    let id = make_artifact(cx, None, "q7xk2mvp", "<p>q7xk2mvp</p>");
    let (port, _) = web_server(CREATED);
    let api = format!("http://127.0.0.1:{port}/v1/q7xk2mvp");
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    let (tab, page) = open_artifact(cx, window, &id);
    let fake = world.fake(tab);
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            db.store
                .add_client_cert(None, "legacy.p12", "legacy.p12")
                .unwrap()
        })
    });
    page_fetch(world, tab, &page, 1, &api);
    ui(cx, window, |_, _| {});
    click(cx, window, "net-ask-allow");
    for call in [1, 2] {
        if call == 2 {
            page_fetch(world, tab, &page, call, &api);
        }
        let answer = page_answer(cx, window, &fake, call);
        assert!(answer.starts_with("{\"ok\":"), "{spot:?}: {answer}");
    }
    assert_eq!(terms(cx, |t| t.net.certs.len()), 1, "{spot:?}");
    click(cx, window, "open-net");
    click(cx, window, ("net-sent", 2usize));
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(cx, window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("{spot:?} {choice:?}"));
    }
}
every_shell_place!(
    every_shell_place_keeps_the_net_panel_inside_its_round_corners,
    the_net_panel_keeps_inside_its_round_corners_here
);

static DRAGGED_OUT: Mutex<Vec<(u64, std::path::PathBuf)>> = Mutex::new(Vec::new());

fn drag_out(native: file_drag::Native, path: &std::path::Path) -> Result<(), String> {
    let file_drag::Native::Fake(source) = native else {
        return Err(format!("{native:?}"));
    };
    DRAGGED_OUT.lock().unwrap().push((source, path.to_owned()));
    Ok(())
}

fn dragged_out(path: &std::path::Path) -> Vec<u64> {
    DRAGGED_OUT
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, p)| p == path)
        .map(|(source, _)| *source)
        .collect()
}

fn drag_download_row(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
) -> impl FnMut(Point<Pixels>) + '_ {
    let mut from = Point::default();
    ui(cx, window, |window, _| {
        from = window.find(("download", 0usize)).bounds().center()
    });
    let mut v = gpui_kit::VisualTestContext::from_window(window, cx);
    let keys = gpui_kit::Modifiers::default();
    v.simulate_mouse_down(from, MouseButton::Left, keys);
    move |by| {
        v.simulate_mouse_move(from + by, MouseButton::Left, keys);
        v.run_until_parked();
    }
}

fn a_downloaded_file_drags_out_to_other_apps_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(&mut on, window, "ブラウザ");
    let tab = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("w8kq3zrx.zip");
    std::fs::write(&path, b"q7xk2mvp").unwrap();
    let url = "https://w8kq3zrx.example/w8kq3zrx.zip".to_owned();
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
        Event::Download(Note::Finished {
            url,
            path: Some(path.clone()),
            ok: true,
        }),
    );
    pump(cx, &mut on);
    click(&mut on, window, "open-downloads");
    pump(cx, &mut on);
    for (source, later) in [(3, false), (4, true)] {
        on.update(|cx| {
            cx.set_global(file_drag::FileDragOs {
                native: if source == 3 {
                    |_| Some(file_drag::Native::Fake(3))
                } else {
                    |_| Some(file_drag::Native::Fake(4))
                },
                drag: drag_out,
                later,
                ..Default::default()
            })
        });
        let mut moved = drag_download_row(&mut on, window);
        moved(point(px(1.), px(2.)));
        assert!(!dragged_out(&path).contains(&source), "{spot:?}");
        moved(point(px(-400.), px(-6.)));
        drop(moved);
        on.run_until_parked();
        assert!(dragged_out(&path).contains(&source), "{spot:?} {later}");
        ui(&mut on, window, |window, _| {
            assert!(window.find(("download", 0usize)).visible(), "{spot:?}");
            assert!(window.try_find("downloads-error").is_none(), "{spot:?}");
        });
    }
    assert!(path.exists());
}
every_shell_place!(
    every_shell_place_drags_a_downloaded_file_out,
    a_downloaded_file_drags_out_to_other_apps_here
);

fn a_tab_a_page_opens_keeps_the_page_that_opened_it(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(cx, window, "ブラウザ");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    let builds = world.made.borrow().len();
    let opened = world.opened_by(tab, "https://k2vd8qmz.example/sign", false);
    ui(cx, window, |_, _| {});
    cx.run_until_parked();
    ui(cx, window, |_, _| {});
    let new = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    assert_ne!(new, tab, "{spot:?}");
    assert_eq!(cx.update(|_| browser::waiting_opened()), 0, "{spot:?}");
    assert_eq!(world.made.borrow().len(), builds, "{spot:?}");
    assert!(!opened.dropped.get(), "{spot:?}");
    assert!(
        opened.calls.borrow().contains(&"move".to_owned()),
        "{spot:?}"
    );
    assert!(opened.visible.get(), "{spot:?}");
    assert_eq!(
        terms(cx, |t| t.page(new).and_then(|p| p.title.clone())),
        Some("w3nq8tdz".into())
    );
    world.send_through(tab, new, Event::Closed);
    ui(cx, window, |_, _| {});
    cx.run_until_parked();
    assert!(opened.dropped.get(), "{spot:?}");
    assert!(terms(cx, |t| t.page(new).is_none()), "{spot:?}");
    assert_eq!(terms(cx, |t| t.active), Some(tab));
}
every_shell_place!(
    every_shell_place_keeps_the_opener_of_a_tab_a_page_opens,
    a_tab_a_page_opens_keeps_the_page_that_opened_it
);

fn a_small_window_a_page_opens_keeps_the_page_that_opened_it(
    cx: &mut TestAppContext,
    spot: ShellSpot,
) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(cx, window, "ブラウザ");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    let before = cx.update(|cx| cx.windows());
    let opened = world.opened_by(tab, "https://k2vd8qmz.example/gsi", true);
    ui(cx, window, |_, _| {});
    cx.run_until_parked();
    ui(cx, window, |_, _| {});
    assert_eq!(cx.update(|_| browser::waiting_opened()), 0, "{spot:?}");
    let small = terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id))
        .expect("と見当がつかぬ何でも薄暗いじめ");
    assert_eq!(terms(cx, |t| t.active), Some(tab));
    let popup = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|w| !before.contains(w))
        .expect("いう話であるしかしその");
    assert!(visible(cx, popup, "browser-page"));
    assert!(!opened.dropped.get(), "{spot:?}");
    assert!(
        opened.calls.borrow().contains(&"move".to_owned()),
        "{spot:?}"
    );
    assert!(opened.visible.get(), "{spot:?}");
    assert_eq!(
        terms(cx, |t| t.page(small).and_then(|p| p.title.clone())),
        Some("w3nq8tdz".into())
    );
    world.send_through(tab, small, Event::Closed);
    cx.run_until_parked();
    assert!(opened.dropped.get(), "{spot:?}");
    assert!(terms(cx, |t| t.page(small).is_none()), "{spot:?}");
    assert!(!cx.update(|cx| cx.windows()).contains(&popup), "{spot:?}");
}
every_shell_place!(
    every_shell_place_keeps_the_opener_of_a_small_window_a_page_opens,
    a_small_window_a_page_opens_keeps_the_page_that_opened_it
);

fn a_small_window_a_page_opens_docks_into_a_tab(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(cx, window, "ブラウザ");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    let before = cx.update(|cx| cx.windows());
    let opened = world.opened_by(tab, "https://k2vd8qmz.example/dock", true);
    ui(cx, window, |_, _| {});
    cx.run_until_parked();
    let small = terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id))
        .expect("と見当がつかぬ何でも薄暗いじめ");
    let popup = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|w| !before.contains(w))
        .expect("いう話であるしかしその");
    cx.update_window(popup, |_, window, cx| window.click("popup-dock", cx))
        .unwrap();
    cx.run_until_parked();
    ui(cx, window, |_, _| {});
    cx.run_until_parked();
    assert!(opened.dropped.get(), "{spot:?}");
    assert!(!cx.update(|cx| cx.windows()).contains(&popup), "{spot:?}");
    assert!(
        terms(cx, |t| t.page(small).is_some_and(|p| !p.popup)),
        "{spot:?}"
    );
    assert!(terms(cx, |t| t.order().contains(&small)), "{spot:?}");
    assert_eq!(cx.update(|_| browser::waiting_opened()), 0, "{spot:?}");
}
every_shell_place!(
    every_shell_place_docks_a_small_window_a_page_opens,
    a_small_window_a_page_opens_docks_into_a_tab
);

fn a_page_hides_in_the_frame_that_leaves_it(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(cx, window, "ブラウザ");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    cx.update(|cx| term::shared(cx).update(cx, |terms, cx| terms.show_ai(cx)));
    click(cx, window, ("browser-tab", tab as usize));
    let fake = world.fake(tab);
    assert!(fake.visible.get(), "{spot:?}");
    cx.update_window(window, |_, window, cx| window.click("term-tab-ai", cx))
        .unwrap();
    cx.run_until_parked();
    assert!(!fake.visible.get(), "{spot:?}");
}
every_shell_place!(
    every_shell_place_hides_the_page_in_the_frame_that_leaves_it,
    a_page_hides_in_the_frame_that_leaves_it
);

fn a_page_rounds_its_corners_with_the_card_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    cx.update(|cx| malakt_mahoz::theme::set_floating(true, cx).unwrap());
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(cx, window, "ブラウザ");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("名前はまだ無い。");
    ui(cx, window, |_, _| {});
    let fake = world.fake(tab);
    let shown = |cx: &mut TestAppContext| {
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            cx.simulate_window_scale(window, scale);
            cx.run_until_parked();
            ui(cx, window, |_, _| {});
            let leaks = cx
                .update_window(window, |_, window, _| window.corner_leaks())
                .unwrap();
            assert!(leaks.is_empty(), "{spot:?} {scale} {leaks:?}");
            cx.simulate_window_frame(window);
            cx.run_until_parked();
            let leaks = cx
                .update_window(window, |_, window, _| window.corner_leaks())
                .unwrap();
            assert!(leaks.is_empty(), "{spot:?} {scale} {leaks:?}");
        }
        fake.corners.get().expect("どこで生れたか")
    };
    if matches!(spot, ShellSpot::Docked) {
        assert_eq!(shown(cx), Corners::default());
        return;
    }
    if matches!(spot, ShellSpot::Window | ShellSpot::Child) {
        assert_eq!(shown(cx), Corners::default(), "{spot:?}");
        click(cx, window, "pane-split");
        press(cx, window, "escape");
    }
    let corners = shown(cx);
    assert!(corners.bottom_left > px(0.), "{spot:?} {corners:?}");
    assert_eq!(
        corners.bottom_right, corners.bottom_left,
        "{spot:?} {corners:?}"
    );
    assert_eq!(corners.top_left, px(0.), "{spot:?} {corners:?}");
    assert_eq!(corners.top_right, px(0.), "{spot:?} {corners:?}");

    cx.update(|cx| malakt_mahoz::theme::set_floating(false, cx).unwrap());
    ui(cx, window, |_, _| {});
    assert_eq!(fake.corners.get(), Some(Corners::default()), "{spot:?}");
}
every_shell_place!(
    every_shell_place_rounds_the_page_with_its_card,
    a_page_rounds_its_corners_with_the_card_here
);

fn last_load(fake: &Fake) -> Option<String> {
    fake.calls
        .borrow()
        .iter()
        .rev()
        .find(|c| c.starts_with("load "))
        .cloned()
}

fn a_page_is_translated_from_its_menus_here(cx: &mut TestAppContext, spot: ShellSpot) {
    const PAGE: &str = "https://ij8nrifm.example/a";
    const ON_THE_WAY: &str =
        "https://w4tz9k.example/translate?sl=auto&tl=ja&hl=ja&u=https%3A%2F%2Fij8nrifm.example%2Fa";
    const SHOWN: &str =
        "https://ij8nrifm-example.w4tz9k.example/a?_x_tr_sl=auto&_x_tr_tl=ja&_x_tr_hl=ja";
    browser::translate::use_service(browser::translate::Service {
        entry: "https://w4tz9k.example/translate",
        proxy_suffix: ".w4tz9k.example",
    });
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(cx, window, "ブラウザ");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(cx, window, "ij8nrifm.example/a", "enter");
    let fake = world.fake(tab);
    let loaded = |world: &World, url: &str, cx: &mut TestAppContext| {
        world.send(
            tab,
            Event::Load {
                done: true,
                url: url.into(),
            },
        );
        ui(cx, window, |_, _| {});
    };
    let tab_menu = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| {
            window.click_with_options(
                ("browser-tab", tab as usize),
                ClickOptions::new().with_button(MouseButton::Right),
                cx,
            )
        })
    };
    loaded(world, PAGE, cx);
    tab_menu(cx);
    ui(cx, window, |window, _| {
        assert!(window.try_find_by_label("原文に戻す").is_none())
    });
    pick(cx, window, "ページを翻訳");
    assert_eq!(last_load(&fake), Some(format!("load {ON_THE_WAY}")));
    loaded(world, SHOWN, cx);
    tab_menu(cx);
    pick(cx, window, "原文に戻す");
    assert_eq!(last_load(&fake), Some(format!("load {PAGE}")));
    loaded(world, PAGE, cx);
    world.send(tab, Event::Translate);
    ui(cx, window, |_, _| {});
    assert_eq!(last_load(&fake), Some(format!("load {ON_THE_WAY}")));
    loaded(world, SHOWN, cx);
    world.send(tab, Event::Translate);
    ui(cx, window, |_, _| {});
    assert_eq!(last_load(&fake), Some(format!("load {PAGE}")));
    assert!(!cx.update(|cx| browser::menus_open(cx)));
}
every_shell_place!(
    every_shell_place_translates_the_page,
    a_page_is_translated_from_its_menus_here
);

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

fn open_page_for(cx: &mut TestAppContext, window: AnyWindowHandle, url: &str, task: &str) -> u64 {
    cx.update_window(window, |_, window, cx| {
        browser::open_for(url, Some(task), window, cx)
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く")
}

fn setting(cx: &mut TestAppContext, key: &str) -> Option<String> {
    store(cx, |s| s.setting(key).unwrap())
}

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
    let plain = open_page(cx, window, "https://ij8nrifm.example/other");
    assert!(!found(cx, window, "browser-task"));
    assert_eq!(terms(cx, |t| t.page(plain).unwrap().task.clone()), None);

    let tab = open_page_for(cx, window, "https://ij8nrifm.example/pull/1", &id);
    let fake = world.fake(tab);
    assert!(found(cx, window, "browser-task"));
    assert!(!found(cx, window, "browser-task-side"));
    assert_eq!(setting(cx, "browser.task_side"), None);
    let wide = fake.bounds.get().expect("るしかしその当時は");

    click(cx, window, "browser-task");
    ui(cx, window, |_, _| {});
    assert!(found(cx, window, "browser-task-side"));
    assert_eq!(setting(cx, "browser.task_side").as_deref(), Some("1"));
    ui(cx, window, |window, _| {
        let side = window.within("browser-task-side");
        assert!(side.try_find("detail-menu").is_some());
        assert!(side.try_find("close-panel").is_some());
    });
    let narrow = fake.bounds.get().expect("るしかしその当時は");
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
    assert!(found(cx, window, "browser-task-side"));

    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(plain), cx)));
    ui(cx, window, |_, _| {});
    assert!(!found(cx, window, "browser-task-side"));
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(tab), cx)));
    ui(cx, window, |_, _| {});
    assert!(found(cx, window, "browser-task-side"));

    click(cx, window, "close-panel");
    ui(cx, window, |_, _| {});
    assert!(!found(cx, window, "browser-task-side"));
    assert!(found(cx, window, "browser-task"));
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

#[gpui_kit::test]
fn a_task_url_brings_the_page_the_bot_opened_to_front_without_a_new_tab(cx: &mut TestAppContext) {
    let (world, window, view, pane) = start_chat(cx);
    world.call(
        "browser",
        json!({"action": "open", "url": "https://ij8nrifm.example/doc"}),
        "一番獰悪な種族",
    );
    say(cx, window, &pane, "人間中で一番");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    let tab = serde_json::from_str::<Value>(&result).unwrap()["tab"]
        .as_u64()
        .expect("吾輩は猫");
    assert_eq!(terms(cx, |t| t.active), None);
    assert_eq!(terms(cx, |t| t.pages.len()), 1);

    let id = cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            let draft = TaskDraft {
                title: "獰悪な種族".into(),
                urls: vec!["https://ij8nrifm.example/doc".into()],
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    open_task(cx, window, &view, &id);
    click(cx, window, ("task-url", 0usize));
    assert_eq!(terms(cx, |t| t.pages.len()), 1);
    assert_eq!(terms(cx, |t| t.active), Some(tab));
    assert_eq!(
        terms(cx, |t| t.active_page().and_then(|p| p.task.clone())),
        Some(id.clone())
    );

    click(cx, window, ("task-url", 0usize));
    assert_eq!(terms(cx, |t| t.pages.len()), 1);
    assert_eq!(terms(cx, |t| t.active), Some(tab));
}

#[gpui_kit::test]
fn a_page_remembers_the_task_it_was_opened_from(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let first = cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            let draft = TaskDraft {
                title: "それは".into(),
                urls: vec![
                    "https://ij8nrifm.example/1".into(),
                    "https://ij8nrifm.example/extra".into(),
                ],
                ..Default::default()
            };
            db.store.create_task(None, &draft).unwrap().id
        })
    });
    let second = task_with_url(cx, "た時ば", "https://ij8nrifm.example/2");
    open_task(cx, window, &view, &first);
    click(cx, window, ("task-url", 0usize));
    let one = terms(cx, |t| t.active_page().map(|p| p.id)).unwrap();
    open_task(cx, window, &view, &second);
    click(cx, window, ("task-url", 0usize));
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
    cx.update_window(window, |_, _, cx| {
        view.update(cx, |v, cx| v.close_panel(cx))
    })
    .unwrap();
    click(cx, window, "browser-task");
    ui(cx, window, |_, _| {});
    let title = |cx: &mut TestAppContext| {
        let mut two_urls = false;
        ui(cx, window, |window, _| {
            two_urls = window
                .within("browser-task-side")
                .try_find(("task-url", 1usize))
                .is_some()
        });
        if two_urls {
            "それは"
        } else {
            "た時ば"
        }
    };
    assert_eq!(title(cx), "た時ば");
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(one), cx)));
    ui(cx, window, |_, _| {});
    assert_eq!(title(cx), "それは");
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
    assert_eq!(title(cx), "それは");
}

#[gpui_kit::test]
fn the_task_beside_the_page_comes_back_after_a_restart(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    let task = store
        .create_task(None, &TaskDraft::titled("レビュー"))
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
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
            v.pane_pick = None;
            v.put_term_in_pane(id, window, cx);
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
    click(cx, window, ("browser-tab", tabs[1].0 as usize));
    ui(cx, window, |_, _| {});
    assert!(found(cx, window, "browser-task-side"));
    assert_eq!(
        setting(cx, "browser.tab_tasks"),
        Some(json!([null, task]).to_string())
    );
    assert_eq!(
        setting(cx, "browser.task_side.width").as_deref(),
        Some("360")
    );
    double_click(cx, window, "browser-task-resize");
    assert_eq!(terms(cx, |t| t.task_side_width), browser::TASK_SIDE_WIDTH);
    assert_eq!(setting(cx, "browser.task_side.width"), None);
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
        "いていた事だけは記憶してい"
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
    click(cx, window, ("term-close", tabs[1].0 as usize));
    assert_eq!(setting(cx, "browser.tab_tasks"), None);
    assert_eq!(setting(cx, "browser.task_side").as_deref(), Some("1"));
    let reopened = cx
        .update(|cx| term::shared(cx).update(cx, |t, cx| t.reopen_page(cx)))
        .expect("間中で一番");
    assert_eq!(
        terms(cx, |t| t.page(reopened).unwrap().task.clone()),
        Some(task.clone())
    );
    assert_eq!(
        setting(cx, "browser.tab_tasks"),
        Some(json!([null, task]).to_string())
    );
}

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

#[gpui_kit::test]
fn the_task_beside_the_page_moves_to_its_own_window(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    open_shell(cx, window);
    let id = task_with_url(cx, "レビュー", "https://ij8nrifm.example/pull/1");
    open_page_for(cx, window, "https://ij8nrifm.example/pull/1", &id);
    click(cx, window, "browser-task");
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
    assert!(!found(cx, window, "browser-task-side"));
    assert!(found(cx, window, "browser-task"));
}

#[gpui_kit::test]
fn a_deleted_task_beside_the_page_says_so(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    open_shell(cx, window);
    let id = task_with_url(cx, "レビュー", "https://ij8nrifm.example/pull/1");
    open_page_for(cx, window, "https://ij8nrifm.example/pull/1", &id);
    click(cx, window, "browser-task");
    ui(cx, window, |_, _| {});
    assert!(found(cx, window, "browser-task-side"));
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            db.store.delete_task(&id).unwrap();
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

fn esc_stays_in_the_task_beside_the_page(cx: &mut TestAppContext, spot: ShellSpot) {
    let _world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let id = task_with_url(cx, "レビュー", "https://ij8nrifm.example/pull/1");
    open_page_for(cx, window, "https://ij8nrifm.example/pull/1", &id);
    click(cx, window, "browser-task");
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
    press(cx, window, "escape");
    ui(cx, window, |window, _| {
        assert!(window
            .within("browser-task-side")
            .try_find("detail-title")
            .is_some());
    });
    press(cx, window, "escape");
    assert!(found(cx, window, "browser-task-side"));
}
every_shell_place!(
    every_shell_place_takes_esc_in_the_task_beside_the_page,
    esc_stays_in_the_task_beside_the_page
);

#[gpui_kit::test]
fn the_task_beside_the_page_opens_its_parent(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    open_shell(cx, window);
    let (parent, child) = cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            let parent = db
                .store
                .create_task(None, &TaskDraft::titled("親"))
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
    click(cx, window, "browser-task");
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
    assert!(has_parent(cx));
    for _ in 0..40 {
        let mut seen = false;
        ui(cx, window, |window, _| {
            seen = window
                .within("browser-task-side")
                .find("parent-open")
                .visible();
        });
        if seen {
            break;
        }
        ui(cx, window, |window, cx| {
            window.within("browser-task-side").scroll(
                "detail-panel",
                gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                    gpui_kit::px(0.),
                    gpui_kit::px(-120.),
                )),
                cx,
            )
        });
    }
    ui(cx, window, |window, cx| {
        window.within("browser-task-side").click("parent-open", cx)
    });
    ui(cx, window, |_, _| {});
    ui(cx, window, |_, _| {});
    assert!(!has_parent(cx), "の当時は何という（{parent}）");
    assert!(found(cx, window, "browser-task-side"));
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(other), cx)));
    ui(cx, window, |_, _| {});
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(tab), cx)));
    ui(cx, window, |_, _| {});
    assert!(has_parent(cx));
}

fn task_keys_work_in_the_task_beside_the_page(cx: &mut TestAppContext, spot: ShellSpot) {
    let _world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let id = task_with_url(cx, "レビュー", "https://ij8nrifm.example/pull/1");
    open_page_for(cx, window, "https://ij8nrifm.example/pull/1", &id);
    click(cx, window, "browser-task");
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, cx| {
        window.within("browser-task-side").click("detail-title", cx)
    });
    press(cx, window, "enter");
    let copy_link = |cx: &mut TestAppContext| {
        cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(String::new())));
        press(cx, window, key("ctrl-c", "cmd-c"));
        let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|i| i.text()));
        assert_eq!(copied, Some(malakt_core::tasklink::url(&id)));
    };
    copy_link(cx);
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
    press(cx, window, "f1");
    ui(cx, window, |_, _| {});
    assert_eq!(
        keys_shown(cx),
        (true, false),
        "めて人間というも、名前はまだ無いどこ"
    );
    press(cx, window, "f1");
    cx.run_until_parked();
    ui(cx, window, |_, _| {});
    assert_eq!(keys_shown(cx), (false, false), "閉じる");
    copy_link(cx);
    press(cx, window, "f2");
    ui(cx, window, |window, _| {
        assert!(
            window
                .within("browser-task-side")
                .try_find("detail-title")
                .is_none(),
            "ったそうだこの書生と"
        );
    });
}
every_shell_place!(
    every_shell_place_takes_task_keys_in_the_task_beside_the_page,
    task_keys_work_in_the_task_beside_the_page
);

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
        a.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    ui(a, window, |_, _| {});
}

fn page_in_child(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
    window: AnyWindowHandle,
    url: &str,
) -> u64 {
    ui_in(a, b, window, toggle_bots_in);
    ui_in(a, b, window, |window, cx| window.click("ai-menu", cx));
    ui_in(a, b, window, |window, cx| {
        window.press("down", cx);
        window.press("down", cx);
        window.press("enter", cx);
    });
    ui_in(a, b, window, |window, cx| window.click("term-new", cx));
    ui_in(a, b, window, |window, cx| {
        click_menu_item(window, "ブラウザ", cx)
    });
    let tab = terms(a, |t| t.active_page().map(|p| p.id)).expect("持ち主にタブが開く");
    assert_eq!(terms(b, |t| t.active_page().map(|p| p.id)), Some(tab));
    ui_in(a, b, window, |window, cx| {
        window.input(url, cx);
        window.press("enter", cx);
    });
    tab
}

#[gpui_kit::test]
fn a_page_in_another_process_window_works_like_the_main_one(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let main = start(a, Store::open_in_memory().unwrap());
    let (main_window, main_view) = open(a);
    let (child, window, _view) = start_child(a, b);
    assert!(terms(b, |t| t.is_mirror()));
    let tab = page_in_child(a, b, window, "q7zt3wkp.example/a");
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
    fake.history.set((true, false));
    child.send(
        tab,
        Event::Load {
            done: true,
            url: "https://q7zt3wkp.example/a".into(),
        },
    );
    child.send(tab, Event::Title("ニャーニャ".into()));
    ui_in(a, b, window, |_, _| {});
    for cx in [&mut *a, &mut *b] {
        assert_eq!(
            terms(cx, |t| t.page(tab).unwrap().label().to_string()),
            "ニャーニャ"
        );
        assert_eq!(
            terms(cx, |t| t.page(tab).unwrap().url.clone()),
            "https://q7zt3wkp.example/a"
        );
    }
    ui_in(a, b, window, |window, cx| window.click("browser-back", cx));
    ui_in(a, b, window, |window, cx| {
        window.click("browser-reload", cx)
    });
    let calls = fake.calls.borrow().clone();
    assert!(
        calls.ends_with(&["back".to_owned(), "reload".to_owned()]),
        "{calls:?}"
    );
    let pane = open_chat(a, main_window, &main_view);
    main.call("read_browser", json!({}), "読みました");
    say_two(a, b, main_window, &pane, "々我々を捕えて煮");
    let (result, failed) = main.last_result();
    assert!(!failed, "{result}");
    let page: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(page["text"], "ページの本文です");
    assert!(
        main.made.borrow().is_empty(),
        "読むだけで持ち主が部品を作った"
    );
    ui(a, main_window, |window, _| {
        assert!(window.find("browser-here").visible());
        assert!(window.try_find("browser-page").is_none());
    });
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
    ui_in(a, b, window, |window, cx| window.click("browser-here", cx));
    ui(a, main_window, |_, _| {});
    ui_in(a, b, window, |_, _| {});
    assert!(mine.dropped.get(), "持ち主の部品が残った");
    let back = child.fake(tab);
    assert!(back.visible.get(), "子のウィンドウにページが戻らない");
    ui(a, main_window, |window, _| {
        assert!(window.find("browser-here").visible());
    });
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

#[gpui_kit::test]
fn a_tab_a_page_in_another_process_window_opens_stays_in_that_window(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let main = start(a, Store::open_in_memory().unwrap());
    let (main_window, main_view) = open(a);
    let (child, window, _view) = start_child(a, b);
    let tab = page_in_child(a, b, window, "q7zt3wkp.example/a");
    let _pane = open_chat(a, main_window, &main_view);
    ui(a, main_window, |window, _| {
        assert!(window.find("browser-here").visible());
    });
    let opened = child.opened_by(tab, "https://k2vd8qmz.example/sign", false);
    b.run_until_parked();
    a.run_until_parked();
    ui(a, main_window, |_, _| {});
    for _ in 0..3 {
        pump(a, b);
        ui(a, main_window, |_, _| {});
        ui_in(a, b, window, |_, _| {});
    }
    let new = terms(a, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    assert_ne!(new, tab);
    assert_eq!(terms(b, |t| t.active_page().map(|p| p.id)), Some(new));
    assert!(main.made.borrow().is_empty(), "持ち主が部品を作った");
    assert_eq!(b.update(|_| browser::waiting_opened()), 0);
    assert!(opened.visible.get(), "子のウィンドウにページが出ない");
    ui(a, main_window, |window, _| {
        assert!(window.find("browser-here").visible());
    });
    ui_in(a, b, window, |window, _| {
        assert!(window.try_find("browser-here").is_none());
    });
}

fn attach_child(a: &mut TestAppContext, b: &mut TestAppContext) -> World {
    let ((to_child, parent_in), (to_parent, child_in)) = malakt_mahoz::ipc::wire::pair();
    let me = a.update(|cx| malakt_mahoz::ipc::add_child(to_child, parent_in, cx));
    b.update(|cx| malakt_mahoz::ipc::attach_parent(to_parent, child_in, me, |_| {}, cx));
    let world = start(b, Store::open_in_memory().unwrap());
    pump(a, b);
    world
}

fn bots_window(a: &mut TestAppContext, b: &mut TestAppContext) -> AnyWindowHandle {
    let window = b
        .update(|cx| malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap());
    pump(a, b);
    window
}

#[gpui_kit::test]
fn a_small_window_of_a_link_is_known_to_another_process_until_it_closes(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let main = start(a, Store::open_in_memory().unwrap());
    let (window, _view) = open(a);
    let _child = attach_child(a, b);
    ui(a, window, toggle_bots_in);
    a.update_window(window, |_, window, cx| {
        browser::open("https://q7zt3wkp.example/a", window, cx)
    })
    .unwrap();
    ui(a, window, |_, _| {});
    let tab = terms(a, |t| t.active_page().map(|p| p.id)).expect("x8rd2wnf");
    main.send(tab, Event::Popup("https://q7zt3wkp.example/b".into()));
    pump(a, b);
    let popup = a
        .update(|cx| cx.windows())
        .into_iter()
        .find(|w| *w != window)
        .expect("m4kq9zvt");
    let r = a.update(|cx| malakt_mahoz::ipc::win_ref(popup, cx));
    assert!(b
        .update(|cx| malakt_mahoz::ipc::remote_windows(cx))
        .contains(&r));
    assert!(b.update(|cx| malakt_mahoz::ipc::window_op(r, malakt_mahoz::ipc::WinOp::Close, cx)));
    pump(a, b);
    assert_eq!(a.update(|cx| cx.windows()), [window]);
    assert!(!b
        .update(|cx| malakt_mahoz::ipc::remote_windows(cx))
        .contains(&r));
}

#[gpui_kit::test]
fn a_link_opens_in_the_shell_window_already_open_in_another_process(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let _main = start(a, Store::open_in_memory().unwrap());
    let (main_window, _main_view) = open(a);
    let _child = attach_child(a, b);
    b.update(|cx| malakt_mahoz::child::open_here(&malakt_mahoz::child::Open::Shell, cx))
        .unwrap();
    pump(a, b);
    let shell = b.update(|cx| *cx.windows().last().unwrap());
    let bots = bots_window(a, b);
    b.update_window(bots, |_, window, _| window.activate_window())
        .unwrap();
    assert_eq!(b.update(|cx| cx.active_window()), Some(bots));
    let place = a.update(|cx| ai::shared(cx).read(cx).shell_place);

    a.update_window(main_window, |_, window, cx| {
        browser::open("https://q7zt3wkp.example/a", window, cx)
    })
    .unwrap();
    pump(a, b);
    ui(a, main_window, |_, _| {});
    ui_in(a, b, shell, |_, _| {});

    let tab = terms(a, |t| t.active_page().map(|p| p.id)).expect("x8rd2wnf");
    assert_eq!(
        terms(a, |t| t.page(tab).unwrap().url.clone()),
        "https://q7zt3wkp.example/a"
    );
    assert_eq!(a.update(|cx| ai::shared(cx).read(cx).shell_place), place);
    assert!(matches!(place, ShellPlace::Window(_)), "{place:?}");
    ui(b, shell, |window, _| {
        assert!(window.find(("browser-tab", tab as usize)).visible());
    });
    ui(a, main_window, |window, _| {
        assert!(window.try_find(("browser-tab", tab as usize)).is_none());
    });
    assert_eq!(b.update(|cx| cx.active_window()), Some(shell));
}

#[gpui_kit::test]
fn a_link_in_a_bots_window_of_another_process_opens_in_the_shell_of_a_task_window(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let _main = start(a, Store::open_in_memory().unwrap());
    let (main_window, main_view) = open(a);
    let _child = attach_child(a, b);
    let bots = bots_window(a, b);

    b.update_window(bots, |_, window, cx| {
        browser::open("https://q7zt3wkp.example/b", window, cx)
    })
    .unwrap();
    pump(a, b);
    ui(a, main_window, |_, _| {});

    let tab = terms(a, |t| t.active_page().map(|p| p.id)).expect("k3vq9mzt");
    assert_eq!(
        terms(a, |t| t.page(tab).unwrap().url.clone()),
        "https://q7zt3wkp.example/b"
    );
    assert_eq!(
        a.update(|cx| ai::shared(cx).read(cx).shell_place),
        ShellPlace::Docked
    );
    assert!(a.update(|cx| main_view.read(cx).ai_open));
    ui(a, main_window, |window, _| {
        assert!(window.find(("browser-tab", tab as usize)).visible());
    });
    assert_eq!(a.update(|cx| cx.active_window()), Some(main_window));
}

#[gpui_kit::test]
fn links_beside_a_bots_window_open_in_a_browser_window(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let bots = cx.update(|cx| {
        let bots = malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap();
        let at = malakt_mahoz::ipc::win_ref(bots, cx);
        ai::shared(cx).update(cx, |s, cx| s.set_chat_window(Some(at), cx));
        bots
    });
    cx.run_until_parked();
    let id = task_with(cx, "[q7xk2mvp](https://ij8nrifm.example/doc)");
    open_task(cx, window, &view, &id);

    ui(cx, window, |window, cx| {
        window.click_at("detail-description", ON_LINK, cx)
    });
    let shell = match cx.update(|cx| ai::shared(cx).read(cx).shell_place) {
        ShellPlace::Window(at) => cx
            .update(|cx| malakt_mahoz::ipc::local_window(at, cx))
            .expect("m3vd8wpa"),
        other => panic!("x8rd2wnf: {other:?}"),
    };
    let first = terms(cx, |t| t.active_page().map(|p| p.id)).expect("k3vq9mzt");
    assert!(cx.update(|cx| !view.read(cx).ai_open));
    assert!(!found(cx, bots, "browser-page"));
    ui(cx, shell, |window, _| {
        assert!(window.find(("browser-tab", first as usize)).visible());
    });

    cx.update_window(bots, |_, window, cx| {
        browser::open("https://q7zt3wkp.example/b", window, cx)
    })
    .unwrap();
    ui(cx, shell, |_, _| {});
    let second = terms(cx, |t| t.active_page().map(|p| p.id)).expect("p2hw7ncv");
    assert_ne!(second, first);
    assert_eq!(cx.update(|cx| cx.windows().len()), 3);
    assert!(!found(cx, bots, "browser-page"));
    ui(cx, shell, |window, _| {
        assert!(window.find(("browser-tab", second as usize)).visible());
    });
}

fn put_shell_in_a_pane(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    cx.update_window(window, |_, window, cx| {
        view.update(cx, |v, cx| {
            let id = v.split_pane(malakt_core::panes::Dir::Right, window, cx);
            v.pane_pick = None;
            v.put_term_in_pane(id, window, cx);
        })
    })
    .unwrap();
    ui(cx, window, |_, _| {});
}

#[gpui_kit::test]
fn a_page_shown_by_a_bot_stays_in_the_terminal_pane_of_the_window_its_tools_act_on(
    cx: &mut TestAppContext,
) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    put_shell_in_a_pane(cx, window, &view);
    let place = cx.update(|cx| ai::shared(cx).read(cx).shell_place);
    assert!(matches!(place, ShellPlace::Pane(_)), "{place:?}");
    let bots = cx.update(|cx| {
        let bots = malakt_mahoz::open_ai_window(malakt_mahoz::PaneMode::ChatWindow, cx).unwrap();
        let at = malakt_mahoz::ipc::win_ref(bots, cx);
        ai::shared(cx).update(cx, |s, cx| s.set_chat_window(Some(at), cx));
        bots
    });
    cx.run_until_parked();
    let tab = cx
        .update(|cx| {
            term::shared(cx).update(cx, |terms, cx| {
                terms.open_page_behind("https://q7xk2mvp.example/a", cx)
            })
        })
        .expect("q7xk2mvp");

    cx.update(|cx| {
        malakt_mahoz::ai_tools::run_view_tool(
            "browser",
            &json!({"action": "show", "tab": tab}),
            None,
            cx,
        )
    })
    .unwrap();
    ui(cx, window, |_, _| {});

    assert_eq!(cx.update(|cx| ai::shared(cx).read(cx).shell_place), place);
    assert!(visible(cx, window, ("browser-tab", tab as usize)));
    assert!(!found(cx, bots, "browser-page"));
}

#[gpui_kit::test]
fn a_task_link_brings_the_window_with_the_browser_pane_to_the_front(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (browser_window, browser_view) = open(cx);
    put_shell_in_a_pane(cx, browser_window, &browser_view);
    let place = cx.update(|cx| ai::shared(cx).read(cx).shell_place);
    assert!(matches!(place, ShellPlace::Pane(_)), "{place:?}");
    let (task_window, task_view) = open(cx);
    let id = task_with_url(cx, "掌に載", "https://ij8nrifm.example/a");
    open_task(cx, task_window, &task_view, &id);
    cx.update_window(task_window, |_, window, _| window.activate_window())
        .unwrap();
    assert_eq!(cx.update(|cx| cx.active_window()), Some(task_window));

    click(cx, task_window, ("task-url", 0usize));
    ui(cx, browser_window, |_, _| {});

    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("q7xk2mvp");
    assert_eq!(
        terms(cx, |t| t.page(tab).unwrap().url.clone()),
        "https://ij8nrifm.example/a"
    );
    assert_eq!(cx.update(|cx| ai::shared(cx).read(cx).shell_place), place);
    assert_eq!(cx.update(|cx| cx.active_window()), Some(browser_window));
    assert!(visible(cx, browser_window, ("browser-tab", tab as usize)));
    assert!(!found(cx, task_window, ("browser-tab", tab as usize)));
}

#[gpui_kit::test]
fn a_task_link_brings_the_window_of_another_process_with_the_browser_pane_to_the_front(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let _main = start(a, Store::open_in_memory().unwrap());
    let (task_window, task_view) = open(a);
    let _child = attach_child(a, b);
    let (browser_window, browser_view) = open(b);
    put_shell_in_a_pane(b, browser_window, &browser_view);
    pump(a, b);
    let place = a.update(|cx| ai::shared(cx).read(cx).shell_place);
    let child = b.update(|cx| malakt_mahoz::ipc::here(cx));
    assert!(
        matches!(place, ShellPlace::Pane(v) if v.proc == child),
        "{place:?}"
    );
    let (other_window, _) = open(b);
    b.update_window(other_window, |_, window, _| window.activate_window())
        .unwrap();
    assert_eq!(b.update(|cx| cx.active_window()), Some(other_window));
    let id = task_with_url(a, "掌に載", "https://q7zt3wkp.example/c");
    open_task(a, task_window, &task_view, &id);

    ui(a, task_window, |window, cx| {
        window.click(("task-url", 0usize), cx)
    });
    pump(a, b);
    ui(b, browser_window, |_, _| {});

    let tab = terms(a, |t| t.active_page().map(|p| p.id)).expect("x8rd2wnf");
    assert_eq!(
        terms(a, |t| t.page(tab).unwrap().url.clone()),
        "https://q7zt3wkp.example/c"
    );
    assert_eq!(a.update(|cx| ai::shared(cx).read(cx).shell_place), place);
    assert_eq!(b.update(|cx| cx.active_window()), Some(browser_window));
    ui(b, browser_window, |window, _| {
        assert!(window.find(("browser-tab", tab as usize)).visible());
    });
    ui(a, task_window, |window, _| {
        assert!(window.try_find(("browser-tab", tab as usize)).is_none());
    });
}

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
    ui_in(a, b, window, |window, cx| {
        window.click("open-downloads", cx)
    });
    ui_in(a, b, window, |window, _| {
        assert!(window.find(("download", 0usize)).visible());
        assert!(window.try_find("open-downloads-count").is_none());
    });
    assert_eq!(a.update(|cx| downloads::shared(cx).read(cx).unseen()), 0);
    ui_in(a, b, window, |window, cx| window.press("escape", cx));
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
    let id = items(b)[0].id;
    b.update(|cx| downloads::shared(cx).update(cx, |d, cx| d.remove(id, cx)));
    pump(a, b);
    assert!(items(a).is_empty() && items(b).is_empty());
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

fn download(world: &World, tab: u64, url: &str, path: &std::path::Path, done: Option<bool>) {
    world.send(
        tab,
        Event::Download(Note::Started {
            url: url.into(),
            path: path.to_owned(),
            ask: false,
        }),
    );
    if let Some(ok) = done {
        if ok {
            std::fs::write(path, b"q7xk2mvp").unwrap();
        }
        world.send(
            tab,
            Event::Download(Note::Finished {
                url: url.into(),
                path: Some(path.to_owned()),
                ok,
            }),
        );
    }
}

fn items(cx: &mut TestAppContext) -> Vec<downloads::Item> {
    cx.update(|cx| downloads::shared(cx).read(cx).items.clone())
}

fn rules(cx: &mut TestAppContext) -> Rules {
    cx.update(|cx| downloads::shared(cx).read(cx).rules.clone())
}

fn open_browser_settings(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
) {
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| {
            v.open_appearance(window, cx);
            v.show_appearance_section(CustomizeSection::Browser, window, cx);
        })
    });
}

#[gpui_kit::test]
fn download_settings_are_changed_on_the_settings_screen_and_saved(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    open_browser_settings(cx, window, &view);
    ui(cx, window, |window, _| {
        assert!(window.find("download-folder").visible());
        assert!(window.find("download-ask").visible());
        assert!(window.find("download-subfolder").visible());
        assert!(window.try_find("download-pattern-preview").is_none());
    });
    assert_eq!(rules(cx), Rules::default());

    click(cx, window, "download-ask");
    assert!(rules(cx).ask);

    click(cx, window, "download-subfolder");
    assert_eq!(
        rules(cx).subfolder.as_deref(),
        Some(download_rules::DEFAULT_PATTERN)
    );
    assert!(visible(cx, window, "download-pattern-preview"));

    ui(cx, window, |window, cx| {
        window.click("download-pattern", cx);
        window.press(key("ctrl-a", "cmd-a"), cx);
        window.input("yyyy/mm", cx);
    });
    assert_eq!(rules(cx).subfolder.as_deref(), Some("yyyy/mm"));

    let chosen = tempfile::tempdir().unwrap();
    click(cx, window, "download-folder");
    assert!(cx.did_prompt_for_paths());
    let folder = chosen.path().to_owned();
    cx.simulate_path_prompt_response(move |_| Some(vec![folder]));
    cx.run_until_parked();
    assert_eq!(rules(cx).folder.as_deref(), Some(chosen.path()));
    assert_eq!(
        cx.update(|cx| downloads::root_dir(cx)),
        chosen.path().to_owned()
    );

    let saved = setting(cx, download_rules::SETTING).expect("う考もなかったから別段");
    let saved: Rules = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved, rules(cx));

    click(cx, window, "download-folder-reset");
    assert_eq!(rules(cx).folder, None);
    click(cx, window, "download-subfolder");
    assert_eq!(rules(cx).subfolder, None);
    click(cx, window, "download-ask");
    assert_eq!(rules(cx), Rules::default());
}

#[gpui_kit::test]
fn download_settings_come_back_after_a_restart(cx: &mut TestAppContext) {
    let kept = Rules {
        folder: Some(std::env::temp_dir().join("q7xk2mvp")),
        ask: true,
        subfolder: Some("yyyy/mm".into()),
    };
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(
            download_rules::SETTING,
            Some(&serde_json::to_string(&kept).unwrap()),
        )
        .unwrap();
    let _world = start(cx, store);
    let (window, view) = open(cx);
    assert_eq!(rules(cx), kept);
    open_browser_settings(cx, window, &view);
    ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.close_top_dialog(window, cx))
    });
    assert_eq!(rules(cx), kept);
    let saved: Rules =
        serde_json::from_str(&setting(cx, download_rules::SETTING).unwrap()).unwrap();
    assert_eq!(saved, kept);
}

#[gpui_kit::test]
fn the_downloads_list_clears_what_has_finished(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    download(
        &world,
        tab,
        "https://ij8nrifm.example/a.zip",
        &dir.path().join("a.zip"),
        Some(true),
    );
    download(
        &world,
        tab,
        "https://ij8nrifm.example/b.zip",
        &dir.path().join("b.zip"),
        None,
    );
    cx.run_until_parked();
    assert_eq!(items(cx).len(), 2);
    assert_eq!(cx.update(|cx| downloads::shared(cx).read(cx).unseen()), 2);
    assert_eq!(
        cx.update(|cx| downloads::shared(cx).read(cx).activity()),
        Some(None)
    );
    click(cx, window, "open-downloads");
    assert_eq!(cx.update(|cx| downloads::shared(cx).read(cx).unseen()), 0);
    ui(cx, window, |window, _| {
        assert!(window.find(("download", 0usize)).visible());
        assert!(window.find(("download", 1usize)).visible());
        assert!(window.find("downloads-folder").visible());
    });
    click(cx, window, "downloads-clear");
    let left = items(cx);
    assert_eq!(left.len(), 1);
    assert!(left[0].running());
    assert_eq!(left[0].name(), "b.zip");
    assert!(dir.path().join("a.zip").exists());
    assert!(!found(cx, window, "downloads-clear"));
    click(cx, window, "downloads-close");
    assert!(!found(cx, window, "downloads"));
}

#[gpui_kit::test]
fn download_progress_adds_up_over_the_running_files(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    for (name, received, total) in [("a.zip", 100, 400), ("b.zip", 300, 400)] {
        let url = format!("https://ij8nrifm.example/{name}");
        download(&world, tab, &url, &dir.path().join(name), None);
        world.send(
            tab,
            Event::Download(Note::Progress {
                url,
                received,
                total: Some(total),
            }),
        );
    }
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| downloads::shared(cx).read(cx).activity()),
        Some(Some(0.5))
    );
    let shown: Vec<String> = items(cx).iter().map(|i| i.detail(0)).collect();
    assert!(shown.iter().all(|d| d.contains(" / ")), "{shown:?}");
}

#[gpui_kit::test]
fn a_download_whose_file_is_gone_is_shown_as_missing(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.zip");
    download(
        &world,
        tab,
        "https://ij8nrifm.example/a.zip",
        &path,
        Some(true),
    );
    cx.run_until_parked();
    std::fs::remove_file(&path).unwrap();
    click(cx, window, "open-downloads");
    let item = items(cx).remove(0);
    assert!(item.missing);
    assert_eq!(item.detail(0), "ファイルが見つかりません");
    let id = item.id;
    cx.update(|cx| downloads::shared(cx).update(cx, |d, cx| d.reveal(id, cx)));
    cx.update(|cx| downloads::shared(cx).update(cx, |d, cx| d.open_file(id, cx)));
    cx.run_until_parked();
    assert!(items(cx)[0].missing);
    assert!(cx.update(|cx| downloads::shared(cx).read(cx).error.is_none()));
}

#[gpui_kit::test]
fn the_link_of_a_download_is_copied_from_its_menu(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    let url = "https://ij8nrifm.example/q7xk2mvp.zip";
    download(
        &world,
        tab,
        url,
        &dir.path().join("q7xk2mvp.zip"),
        Some(true),
    );
    cx.run_until_parked();
    click(cx, window, "open-downloads");
    ui(cx, window, |window, cx| {
        window.click_with_options(
            ("download", 0usize),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        )
    });
    pick(cx, window, "リンクをコピー");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some(url)
    );
}

#[gpui_kit::test]
fn the_downloads_settings_button_opens_the_browser_settings(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    download(
        &world,
        tab,
        "https://ij8nrifm.example/a.zip",
        &dir.path().join("a.zip"),
        Some(true),
    );
    cx.run_until_parked();
    click(cx, window, "open-downloads");
    click(cx, window, "downloads-settings");
    ui(cx, window, |_, _| {});
    ui(cx, window, |window, _| {
        assert!(window.try_find("downloads").is_none());
        assert!(window.find("download-ask").visible());
    });
}

#[gpui_kit::test]
fn a_finished_pdf_is_listed_with_its_size(cx: &mut TestAppContext) {
    let (_world, window, _tab, _fake, dir) = pdf_page(cx);
    let path = dir.path().join("q7xk2mvp.pdf");
    let id = cx.update(|cx| {
        downloads::shared(cx).update(cx, |d, cx| {
            d.pdf_started("https://ij8nrifm.example/report".into(), path.clone(), cx)
        })
    });
    assert_eq!(items(cx)[0].detail(0), "PDF を作成中");
    std::fs::write(&path, vec![0u8; 2048]).unwrap();
    cx.update(|cx| downloads::shared(cx).update(cx, |d, cx| d.pdf_done(id, Ok(()), cx)));
    let item = items(cx).remove(0);
    assert_eq!(item.state, downloads::State::Done);
    assert_eq!(item.kind, downloads::Kind::Pdf);
    assert_eq!(item.received, 2048);
    assert!(visible(cx, window, "open-downloads"));
}

#[gpui_kit::test]
fn the_toolbar_buttons_move_the_page(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let url = "https://ij8nrifm.example/q7xk2mvp";
    let tab = open_page(cx, window, url);
    let fake = world.fake(tab);
    fake.history.set((true, true));
    world.send(
        tab,
        Event::Load {
            done: false,
            url: url.into(),
        },
    );
    ui(cx, window, |_, _| {});
    click(cx, window, "browser-stop");
    world.send(
        tab,
        Event::Load {
            done: true,
            url: url.into(),
        },
    );
    ui(cx, window, |_, _| {});
    click(cx, window, "browser-back");
    click(cx, window, "browser-forward");
    click(cx, window, "browser-reload");
    let calls = fake.calls.borrow().clone();
    let steps: Vec<&String> = calls
        .iter()
        .filter(|c| ["stop", "back", "forward", "reload"].contains(&c.as_str()))
        .collect();
    assert_eq!(steps, ["stop", "back", "forward", "reload"], "{calls:?}");
    click(cx, window, "browser-external");
    assert_eq!(cx.opened_url().as_deref(), Some(url));
}

#[gpui_kit::test]
fn zoom_keys_on_the_toolbar_zoom_the_page(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/q7xk2mvp");
    let fake = world.fake(tab);
    click(cx, window, "browser-url");
    let zoom = |cx: &mut TestAppContext| terms(cx, |t| t.page(tab).unwrap().zoom);
    press(cx, window, key("ctrl-=", "cmd-="));
    assert_eq!(zoom(cx), 1.1);
    assert_eq!(
        cx.update(|cx| malakt_mahoz::theme::text_zoom(cx).percent()),
        100
    );
    press(cx, window, key("ctrl-=", "cmd-="));
    assert_eq!(zoom(cx), 1.25);
    press(cx, window, key("ctrl--", "cmd--"));
    assert_eq!(zoom(cx), 1.1);
    press(cx, window, key("ctrl-0", "cmd-0"));
    assert_eq!(zoom(cx), 1.0);
    assert_eq!(
        fake.calls.borrow().last().map(String::as_str),
        Some("zoom 1")
    );
}

#[gpui_kit::test]
fn the_find_bar_buttons_search_up_and_down_and_close(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/q7xk2mvp");
    let fake = world.fake(tab);
    press_in_page(cx, &world, window, tab, key("ctrl-f", "cmd-f"));
    input(cx, window, "国");
    click(cx, window, "browser-find-next");
    click(cx, window, "browser-find-previous");
    press_in_page(cx, &world, window, tab, key("shift-f3", "cmd-shift-g"));
    let calls = fake.calls.borrow().clone();
    let finds: Vec<&String> = calls.iter().filter(|c| c.starts_with("find")).collect();
    assert_eq!(
        finds,
        [
            "find 国 from top",
            "find 国 next",
            "find 国 previous",
            "find 国 previous"
        ],
        "{calls:?}"
    );
    click(cx, window, "browser-find-close");
    assert!(!found(cx, window, "browser-find"));
}

#[gpui_kit::test]
fn the_downloads_key_opens_the_downloads_list(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    download(
        &world,
        tab,
        "https://ij8nrifm.example/a.zip",
        &dir.path().join("a.zip"),
        Some(true),
    );
    cx.run_until_parked();
    click(cx, window, "browser-url");
    press(cx, window, key("ctrl-j", "cmd-shift-j"));
    assert!(visible(cx, window, "downloads"));
    press(cx, window, "escape");
    assert!(!found(cx, window, "downloads"));
    cx.update(|cx| cx.dispatch_action(&malakt_mahoz::shell_keys::ShowDownloads));
    ui(cx, window, |_, _| {});
    assert!(visible(cx, window, "downloads"));
    assert!(!terms(cx, |t| t.show_downloads));
}

#[gpui_kit::test]
fn the_small_window_goes_forward_zooms_and_opens_outside(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    let url = "https://ij8nrifm.example/q7xk2mvp";
    world.send(tab, Event::Popup(url.into()));
    cx.run_until_parked();
    let small = terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id))
        .expect("聞くとそれは書生という人間");
    let popup = other_window(cx, window).expect("で一番獰悪な種族であったそうだこ");
    ui(cx, popup, |_, _| {});
    let fake = world.fake(small);
    press_in_page(cx, &world, popup, small, key("alt-right", "cmd-]"));
    assert_eq!(
        fake.calls.borrow().last().map(String::as_str),
        Some("forward")
    );
    let zoom = |cx: &mut TestAppContext| terms(cx, |t| t.page(small).unwrap().zoom);
    press(cx, popup, key("ctrl-=", "cmd-="));
    assert_eq!(zoom(cx), 1.1);
    press(cx, popup, key("ctrl--", "cmd--"));
    assert_eq!(zoom(cx), 1.0);
    press(cx, popup, key("ctrl-=", "cmd-="));
    press(cx, popup, key("ctrl-0", "cmd-0"));
    assert_eq!(zoom(cx), 1.0);
    press(cx, popup, key("ctrl-=", "cmd-="));
    click(cx, popup, "browser-zoom");
    assert_eq!(zoom(cx), 1.0);
    assert_eq!(terms(cx, |t| t.page(tab).unwrap().zoom), 1.0);

    press_in_page(cx, &world, popup, small, key("ctrl-f", "cmd-f"));
    input(cx, popup, "国");
    press_in_page(cx, &world, popup, small, key("f3", "cmd-g"));
    press_in_page(cx, &world, popup, small, key("shift-f3", "cmd-shift-g"));
    let finds: Vec<String> = fake
        .calls
        .borrow()
        .iter()
        .filter(|c| c.starts_with("find"))
        .cloned()
        .collect();
    assert_eq!(
        finds,
        ["find 国 from top", "find 国 next", "find 国 previous"]
    );
    click(cx, popup, "popup-external");
    assert_eq!(cx.opened_url().as_deref(), Some(url));
}

#[gpui_kit::test]
fn the_paper_and_the_scale_chosen_reach_the_pdf(cx: &mut TestAppContext) {
    let (world, window, tab, fake, _dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    click(cx, window, "browser-print-printer");
    click(cx, window, "browser-print-pdf");
    click(cx, window, "browser-print-more");
    click(cx, window, "browser-print-paper");
    pick(cx, window, "A3");
    click(cx, window, "browser-print-scale");
    pick(cx, window, "カスタム");
    assert!(visible(cx, window, "browser-print-scale-value"));
    if print_setup::HEADER_FOOTER {
        click(cx, window, "browser-print-header-footer");
    }
    click(cx, window, "browser-print-submit");
    let (setup, _) = fake.pdf_setup.borrow().last().cloned().unwrap();
    assert_eq!(setup.paper, print_setup::Paper::A3);
    assert_eq!(setup.scale, Some(100));
    assert_eq!(setup.header_footer, print_setup::HEADER_FOOTER);
}

#[gpui_kit::test]
fn the_print_dialog_closes_without_printing(cx: &mut TestAppContext) {
    let (world, window, tab, fake, _dir) = pdf_page(cx);
    for close in ["browser-print-close", "browser-print-cancel", "outside"] {
        press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
        assert!(visible(cx, window, "browser-print"));
        ui(cx, window, |window, cx| {
            if close == "outside" {
                let card = window.find("browser-print").bounds();
                let at = point(card.center().x, card.top() - px(6.));
                window.pointer_move(at, None, cx);
                window.pointer_down(at, MouseButton::Left, cx);
                window.pointer_up(at, MouseButton::Left, cx);
            } else {
                window.click(close, cx)
            }
        });
        ui(cx, window, |window, _| {
            assert!(window.try_find("browser-print").is_none(), "{close}")
        });
    }
    assert!(fake.pdf_setup.borrow().is_empty());
    assert!(!fake.calls.borrow().contains(&"print".to_owned()));
}

fn tool(cx: &mut TestAppContext, args: Value) -> (Value, bool) {
    let mut reveal = false;
    let out = cx
        .update(|cx| browser::run_tool(&args, &mut reveal, cx))
        .unwrap_or_else(|e| panic!("{args}: {e}"));
    cx.run_until_parked();
    (out, reveal)
}

#[gpui_kit::test]
fn the_browser_tool_says_it_cannot_open_a_page_while_locked(cx: &mut TestAppContext) {
    let (_world, _window, _view) = start_with_chat(cx);
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| db.unlocked = false);
    });
    let mut reveal = false;
    let args = json!({"action": "open", "url": "ij8nrifm.example/q7xk2mvp"});
    let refused = cx.update(|cx| browser::run_tool(&args, &mut reveal, cx));
    assert_eq!(refused.unwrap_err(), browser::locked_page());
}

#[gpui_kit::test]
fn every_browser_tool_action_works_on_the_tab_it_names(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let first = open_page(cx, window, "https://ij8nrifm.example/a");
    world.send(first, Event::Title("ニャーニ".into()));
    cx.run_until_parked();
    let (opened, reveal) = tool(
        cx,
        json!({"action": "open", "url": "ij8nrifm.example/q7xk2mvp"}),
    );
    assert!(!reveal);
    assert_eq!(terms(cx, |t| t.active), Some(first));
    assert_eq!(opened["url"], "https://ij8nrifm.example/q7xk2mvp");
    let second = opened["tab"].as_u64().unwrap();
    ui(cx, window, |_, _| {});
    let (listed, _) = tool(cx, json!({"action": "list"}));
    let tabs = listed["tabs"].as_array().unwrap();
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs[0]["title"], "ニャーニ");
    assert_eq!(tabs[1]["url"], "https://ij8nrifm.example/q7xk2mvp");

    let (shown, reveal) = tool(cx, json!({"action": "show", "tab": first}));
    assert!(reveal);
    assert_eq!(shown["tab"], first);
    assert_eq!(terms(cx, |t| t.active), Some(first));
    ui(cx, window, |_, _| {});

    tool(
        cx,
        json!({"action": "navigate", "tab": first, "url": "ij8nrifm.example/b"}),
    );
    let fake = world.fake(first);
    assert!(fake
        .calls
        .borrow()
        .contains(&"load https://ij8nrifm.example/b".to_owned()));
    for action in ["back", "forward", "reload"] {
        tool(cx, json!({"action": action, "tab": first}));
    }
    let steps: Vec<String> = fake
        .calls
        .borrow()
        .iter()
        .filter(|c| ["back", "forward", "reload"].contains(&c.as_str()))
        .cloned()
        .collect();
    assert_eq!(steps, ["back", "forward", "reload"]);

    let (zoomed, _) = tool(cx, json!({"action": "zoom_in", "tab": first}));
    assert_eq!(zoomed["zoom"], "110%");
    let (zoomed, _) = tool(cx, json!({"action": "zoom_out", "tab": first}));
    assert_eq!(zoomed["zoom"], "100%");
    tool(cx, json!({"action": "zoom_in", "tab": first}));
    let (zoomed, _) = tool(cx, json!({"action": "zoom_reset", "tab": first}));
    assert_eq!(zoomed["zoom"], "100%");
    assert_eq!(terms(cx, |t| t.page(second).unwrap().zoom), 1.0);

    let (outside, _) = tool(cx, json!({"action": "open_external", "tab": second}));
    assert_eq!(outside["opened"], "https://ij8nrifm.example/q7xk2mvp");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://ij8nrifm.example/q7xk2mvp")
    );
    tool(
        cx,
        json!({"action": "open_external", "url": "https://ij8nrifm.example/c"}),
    );
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://ij8nrifm.example/c")
    );

    let (closed, _) = tool(cx, json!({"action": "close", "tab": second}));
    assert_eq!(closed["closed"], second);
    assert!(terms(cx, |t| t.page(second).is_none()));
    assert!(terms(cx, |t| t.page(first).is_some()));
}

#[gpui_kit::test]
fn the_show_tool_brings_up_a_small_window(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    world.send(
        tab,
        Event::Popup("https://ij8nrifm.example/q7xk2mvp".into()),
    );
    cx.run_until_parked();
    let small = terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id))
        .expect("聞くとそれは書生という人間");
    let (shown, reveal) = tool(cx, json!({"action": "show", "tab": small}));
    assert_eq!(shown, json!({"tab": small, "window": true}));
    assert!(!reveal);
    assert_eq!(terms(cx, |t| t.active), Some(tab));
}

#[gpui_kit::test]
fn the_link_menu_opens_outside_and_copies_the_link(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let id = task_with(cx, "[れてぷうわり](https://ij8nrifm.example/q7xk2mvp)");
    open_task(cx, window, &view, &id);
    let right_click = |cx: &mut TestAppContext| {
        ui(cx, window, |window, cx| {
            window.click_with_options(
                "detail-description",
                ClickOptions::new()
                    .with_offset(ON_LINK)
                    .with_button(MouseButton::Right),
                cx,
            )
        })
    };
    right_click(cx);
    pick(cx, window, "ブラウザで開く");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://ij8nrifm.example/q7xk2mvp")
    );
    assert!(terms(cx, |t| t.pages.is_empty()));
    right_click(cx);
    pick(cx, window, "リンクをコピー");
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("https://ij8nrifm.example/q7xk2mvp")
    );
    assert!(terms(cx, |t| t.pages.is_empty()));
    assert!(!cx.update(|cx| browser::menus_open(cx)));
}

#[gpui_kit::test]
fn browser_data_is_cleared_from_the_settings(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    toggle_bots(cx, window);
    let tab = open_page(cx, window, "https://ij8nrifm.example/q7xk2mvp");
    let fake = world.fake(tab);
    open_browser_settings(cx, window, &view);
    click(cx, window, "browser-clear");
    click(cx, window, "browser-clear-cancel");
    assert!(!fake.calls.borrow().contains(&"clear".to_owned()));
    click(cx, window, "browser-clear");
    click(cx, window, "browser-clear-confirm");
    assert!(fake.calls.borrow().contains(&"clear".to_owned()));
    assert!(cx.update(|cx| view.read(cx).error.is_none()));
    assert!(!found(cx, window, "browser-clear-confirm"));
}

#[gpui_kit::test]
fn a_download_without_a_size_counts_what_is_on_disk(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("q7xk2mvp.zip");
    download(
        &world,
        tab,
        "https://ij8nrifm.example/q7xk2mvp.zip",
        &path,
        None,
    );
    cx.run_until_parked();
    std::fs::write(dir.path().join("q7xk2mvp.zip.crdownload"), vec![0u8; 300]).unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(500));
    cx.run_until_parked();
    let item = items(cx).remove(0);
    assert_eq!(item.received, 300);
    assert_eq!(item.total, None);
    assert_eq!(item.detail(0), "300 B");
}

#[gpui_kit::test]
fn the_downloads_list_comes_back_after_a_restart(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let kept = dir.path().join("q7xk2mvp.zip");
    std::fs::write(&kept, b"q7xk2mvp").unwrap();
    let saved = json!([{
        "id": 7,
        "url": "https://ij8nrifm.example/q7xk2mvp.zip",
        "path": kept,
        "kind": "file",
        "state": "done",
        "received": 8,
        "total": 8,
        "started_at": 0,
        "seen": true,
    }]);
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting("browser.downloads", Some(&saved.to_string()))
        .unwrap();
    let world = start(cx, store);
    let (window, _view) = open(cx);
    let restored = items(cx);
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].id, 7);
    assert_eq!(restored[0].state, downloads::State::Done);
    assert_eq!(cx.update(|cx| downloads::shared(cx).read(cx).unseen()), 0);
    toggle_bots(cx, window);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    download(
        &world,
        tab,
        "https://ij8nrifm.example/b.zip",
        &dir.path().join("b.zip"),
        None,
    );
    cx.run_until_parked();
    let now = items(cx);
    assert_eq!(now.len(), 2);
    assert_eq!(now[0].id, 8);
    assert_eq!(now[1].id, 7);
}

#[gpui_kit::test]
fn the_downloads_list_closes_with_a_click_outside(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    download(
        &world,
        tab,
        "https://ij8nrifm.example/q7xk2mvp.zip",
        &dir.path().join("q7xk2mvp.zip"),
        Some(true),
    );
    cx.run_until_parked();
    click(cx, window, "open-downloads");
    ui(cx, window, |window, cx| {
        window.click_with_options(
            ("download", 0usize),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        )
    });
    press(cx, window, "escape");
    assert!(visible(cx, window, "downloads"));
    ui(cx, window, |window, cx| {
        let away = window.find("browser-url").bounds().center();
        window.pointer_move(away, None, cx);
        window.pointer_down(away, MouseButton::Left, cx);
        window.pointer_up(away, MouseButton::Left, cx);
    });
    assert!(!found(cx, window, "downloads"));
    assert_eq!(items(cx).len(), 1);
}

fn open_small_window(
    cx: &mut TestAppContext,
    world: &World,
    window: AnyWindowHandle,
    tab: u64,
) -> (u64, AnyWindowHandle) {
    world.send(
        tab,
        Event::Popup("https://ij8nrifm.example/q7xk2mvp".into()),
    );
    cx.run_until_parked();
    let small =
        terms(cx, |t| t.pages.iter().find(|p| p.popup).map(|p| p.id)).expect("吾輩は猫である");
    let popup = other_window(cx, window).expect("名前はまだ無い");
    ui(cx, popup, |_, _| {});
    (small, popup)
}

#[gpui_kit::test]
fn the_small_window_goes_full_screen_shows_the_keys_and_hides_the_page_while_locked(
    cx: &mut TestAppContext,
) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/");
    let (small, popup) = open_small_window(cx, &world, window, tab);
    ui(cx, popup, |window, cx| {
        assert!(!window.is_fullscreen());
        window.click("popup-title", cx);
    });
    press(cx, popup, key("f11", "ctrl-cmd-f"));
    ui(cx, popup, |window, _| assert!(window.is_fullscreen()));
    press(cx, popup, "f1");
    assert!(visible(cx, popup, "keys-search"));
    press(cx, popup, "escape");
    assert!(visible(cx, popup, "popup-back"));
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            db.unlocked = false;
            cx.notify();
        })
    });
    ui(cx, popup, |window, _| {
        assert!(window.find("popup").visible());
        assert!(window.try_find("popup-back").is_none());
    });
    assert!(terms(cx, |t| t.page(small).is_some()));
}

#[gpui_kit::test]
fn a_download_whose_file_goes_away_while_the_list_is_open_is_shown_as_missing(
    cx: &mut TestAppContext,
) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    let names = ["q7xk2mvp", "ij8nrifm", "w3zt5bqd", "h6pv9sne"];
    let paths: Vec<_> = names
        .iter()
        .map(|name| dir.path().join(format!("{name}.zip")))
        .collect();
    for (name, path) in names.iter().zip(&paths) {
        download(
            &world,
            tab,
            &format!("https://ij8nrifm.example/{name}.zip"),
            path,
            Some(true),
        );
    }
    cx.run_until_parked();
    click(cx, window, "open-downloads");
    assert!(items(cx).iter().all(|item| !item.missing));
    for path in &paths {
        std::fs::remove_file(path).unwrap();
    }
    let missing = |cx: &mut TestAppContext, at: usize| items(cx)[at].missing;
    let menu = |cx: &mut TestAppContext, at: usize, label: &str| {
        ui(cx, window, |window, cx| {
            window.click_with_options(
                ("download", at),
                ClickOptions::new().with_button(MouseButton::Right),
                cx,
            )
        });
        pick(cx, window, label);
    };

    click(cx, window, ("download", 0usize));
    assert!(missing(cx, 0));
    menu(cx, 1, "開く");
    assert!(missing(cx, 1));
    menu(cx, 2, "フォルダで表示");
    assert!(missing(cx, 2));
    ui(cx, window, |window, cx| {
        window.hover(("download", 3usize), cx)
    });
    click(cx, window, ("download-reveal", 3usize));
    assert!(missing(cx, 3));
    assert_eq!(items(cx)[3].detail(0), "ファイルが見つかりません");

    menu(cx, 0, "一覧から削除");
    assert_eq!(items(cx).len(), 3);
    assert!(cx.update(|cx| downloads::shared(cx).read(cx).error.is_none()));
}

#[gpui_kit::test]
fn a_download_that_starts_while_the_list_is_open_is_already_seen(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    download(
        &world,
        tab,
        "https://ij8nrifm.example/q7xk2mvp.zip",
        &dir.path().join("q7xk2mvp.zip"),
        None,
    );
    cx.run_until_parked();
    let unseen = |cx: &mut TestAppContext| cx.update(|cx| downloads::shared(cx).read(cx).unseen());
    assert_eq!(unseen(cx), 1);
    click(cx, window, "open-downloads");
    assert_eq!(unseen(cx), 0);
    download(
        &world,
        tab,
        "https://ij8nrifm.example/ij8nrifm.zip",
        &dir.path().join("ij8nrifm.zip"),
        None,
    );
    cx.run_until_parked();
    ui(cx, window, |_, _| {});
    assert_eq!(items(cx).len(), 2);
    assert_eq!(unseen(cx), 0);
}

#[gpui_kit::test]
fn custom_margins_reach_the_pdf(cx: &mut TestAppContext) {
    let (world, window, tab, fake, _dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    click(cx, window, "browser-print-more");
    ui(cx, window, |window, cx| {
        assert!(window.try_find("browser-print-margin-top").is_none());
        window.click("browser-print-margins", cx)
    });
    pick(cx, window, "カスタム");
    ui(cx, window, |window, cx| {
        for side in ["top", "right", "bottom", "left"] {
            assert!(window
                .find(gpui_kit::SharedString::from(format!(
                    "browser-print-margin-{side}"
                )))
                .visible());
        }
        window
            .within("browser-print-margin-top")
            .click("input-state", cx);
    });
    ui(cx, window, |window, cx| {
        window.press("secondary-a", cx);
        window.input("25", cx);
    });
    click(cx, window, "browser-print-submit");
    let (setup, _) = fake.pdf_setup.borrow().last().cloned().unwrap();
    assert_eq!(setup.margins, Margins::Custom);
    assert_eq!(setup.custom_margins.top, 25.);
    assert_eq!(setup.custom_margins.left, print_setup::DEFAULT_MARGIN_MM);
}

#[gpui_kit::test]
fn find_zoom_and_small_windows_in_another_process_window_reach_the_page(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let _main = start(a, Store::open_in_memory().unwrap());
    let (_main_window, _) = open(a);
    let (child, window, _view) = start_child(a, b);
    let tab = page_in_child(a, b, window, "q7zt3wkp.example/a");
    let fake = child.fake(tab);
    child.send(tab, Event::Focused);
    ui_in(a, b, window, |_, _| {});
    child.send(tab, Event::Key(key("ctrl-f", "cmd-f").into()));
    ui_in(a, b, window, |_, _| {});
    ui_in(a, b, window, |window, cx| window.input("猫", cx));
    let finds: Vec<String> = fake
        .calls
        .borrow()
        .iter()
        .filter(|c| c.starts_with("find"))
        .cloned()
        .collect();
    assert_eq!(finds, ["find 猫 from top"]);
    child.send(tab, Event::Zoom(Zoom::In));
    ui_in(a, b, window, |_, _| {});
    assert_eq!(terms(a, |t| t.page(tab).unwrap().zoom), 1.1);
    assert!(fake.calls.borrow().contains(&"zoom 1.1".to_owned()));
    let small = "https://q7zt3wkp.example/q7xk2mvp";
    child.send(tab, Event::Popup(small.into()));
    ui_in(a, b, window, |_, _| {});
    assert!(terms(a, |t| t
        .pages
        .iter()
        .any(|p| p.popup && p.url == small)));
}

#[gpui_kit::test]
fn a_page_in_another_process_window_previews_and_saves_its_pdf(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let _main = start(a, Store::open_in_memory().unwrap());
    let (_main_window, _) = open(a);
    let (child, window, _view) = start_child(a, b);
    let tab = page_in_child(a, b, window, "q7zt3wkp.example/a");
    let fake = child.fake(tab);
    let dir = tempfile::tempdir().unwrap();
    for cx in [&mut *a, &mut *b] {
        cx.update(|cx| cx.set_global(downloads::DownloadDir(dir.path().to_owned())));
    }
    child.send(tab, Event::Title("報告".into()));
    child.send(tab, Event::Focused);
    ui_in(a, b, window, |_, _| {});
    child.send(tab, Event::Key(key("ctrl-p", "cmd-p").into()));
    ui_in(a, b, window, |_, _| {});
    b.executor().advance_clock(browser::PREVIEW_WAIT);
    ui_in(a, b, window, |_, _| {});
    let preview = std::path::PathBuf::from(last_pdf(&fake).trim_start_matches("pdf "));
    assert!(
        preview.to_string_lossy().contains("print-preview"),
        "{preview:?}"
    );
    write_pdf(&preview, 2, true);
    fake.pdf.borrow_mut().take().unwrap()(Ok(()));
    ui_in(a, b, window, |_, _| {});
    ui_in(a, b, window, |window, _| {
        assert!(window.find("browser-print-page-0").visible());
        assert!(window.try_find("browser-print-page-1").is_some());
    });
    ui_in(a, b, window, |window, cx| {
        window.click("browser-print-submit", cx)
    });
    let saved = dir.path().join("報告.pdf");
    assert_eq!(print_setup::page_count(&saved).unwrap(), 2);
    let item = a.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert_eq!(item.state, downloads::State::Done);
}

fn catch_browser(cx: &mut TestAppContext, on: bool) {
    let catcher = cx.update(|cx| malakt_mahoz::catch::shared(cx));
    cx.update(|cx| {
        catcher.update(cx, |c, cx| {
            c.act(malakt_mahoz::catch::Cmd::SetBrowser { on }, cx)
        })
    });
    cx.run_until_parked();
}

fn page_evals(fake: &Fake, on: bool) -> usize {
    let script = format!("eval {}", malakt_core::catch::page_script(on));
    fake.calls.borrow().iter().filter(|c| **c == script).count()
}

#[gpui_kit::test]
fn page_notifications_go_to_the_rules_while_the_browser_is_caught(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    open_shell(cx, window);
    let tab = open_page(cx, window, "https://q7xk2mvp.example/r4tn");
    let fake = world.fake(tab);
    let notice = |title: &str| Event::Notice {
        title: title.into(),
        body: "c6ni".into(),
    };
    let recent = |cx: &mut TestAppContext| {
        cx.update(|cx| malakt_mahoz::catch::shared(cx).read(cx).recent.clone())
    };

    world.send(tab, notice("w8dz"));
    ui(cx, window, |_, _| {});
    assert!(recent(cx).is_empty());

    catch_browser(cx, true);
    assert_eq!(page_evals(&fake, true), 1);
    world.send(tab, notice("w8dz"));
    ui(cx, window, |_, _| {});
    let got = recent(cx);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].caught.source, malakt_core::catch::Source::Browser);
    assert_eq!(got[0].caught.app, "q7xk2mvp.example");
    assert_eq!(got[0].caught.title, "w8dz");
    assert_eq!(got[0].caught.body, "c6ni");

    world.send(
        tab,
        Event::Load {
            done: true,
            url: "https://q7xk2mvp.example/g7hu".into(),
        },
    );
    ui(cx, window, |_, _| {});
    assert_eq!(page_evals(&fake, true), 2);

    catch_browser(cx, false);
    assert_eq!(page_evals(&fake, false), 1);
    world.send(tab, notice("x5gt"));
    ui(cx, window, |_, _| {});
    assert_eq!(recent(cx).len(), 1);
}

#[test]
fn the_page_reports_its_notifications_as_a_message() {
    let script = malakt_core::catch::page_script(true);
    assert!(script.contains("const ON = true;"));
    assert!(script.contains("window.ipc.postMessage(\"notice:\""));
    assert!(malakt_core::catch::page_script(false).contains("const ON = false;"));
    assert_eq!(
        malakt_core::catch::page_notice(r#"notice:{"title":"w8dz","body":"c6ni"}"#),
        Some(malakt_core::catch::PageNotice {
            title: "w8dz".into(),
            body: "c6ni".into(),
        })
    );
    assert_eq!(malakt_core::catch::page_notice("w8dz"), None);
    assert_eq!(
        malakt_core::catch::host_of("https://q7xk2mvp@Q7XK2MVP.example:8080/r4tn?a#b"),
        "q7xk2mvp.example:8080"
    );
}

const EXTENSION_ID: &str = "kfmpbgnaojcdlhiekfmpbgnaojcdlhie";

#[derive(Default)]
struct FakeHost {
    calls: RefCell<Vec<String>>,
    installed: RefCell<Vec<String>>,
    hold_add: Cell<bool>,
    held_add: RefCell<Option<extensions::Done<String>>>,
}

struct Hosting(Rc<FakeHost>);

impl extensions::Host for Hosting {
    fn installed(&self, done: extensions::Done<Vec<String>>) {
        self.0.calls.borrow_mut().push("installed".into());
        done(Ok(self.0.installed.borrow().clone()))
    }
    fn add(&self, path: &std::path::Path, done: extensions::Done<String>) {
        self.0
            .calls
            .borrow_mut()
            .push(format!("add {}", path.display()));
        self.0.installed.borrow_mut().push(EXTENSION_ID.into());
        if self.0.hold_add.get() {
            *self.0.held_add.borrow_mut() = Some(done);
            return;
        }
        done(Ok(EXTENSION_ID.into()))
    }
    fn remove(&self, id: &str, done: extensions::Done<()>) {
        self.0.calls.borrow_mut().push(format!("remove {id}"));
        self.0.installed.borrow_mut().retain(|have| have != id);
        done(Ok(()))
    }
}

fn extension_in(root: &std::path::Path, profile: &str, version: &str) -> std::path::PathBuf {
    let dir = root
        .join(profile)
        .join("Extensions")
        .join(EXTENSION_ID)
        .join(format!("{version}_0"));
    std::fs::create_dir_all(dir.join("_locales").join("en")).unwrap();
    std::fs::write(
        dir.join("manifest.json"),
        json!({
            "manifest_version": 3,
            "name": "__MSG_extName__",
            "version": version,
            "default_locale": "en",
            "key": "q7xk2mvpw3nq8tdz",
            "action": {"default_popup": "popup/index.html"},
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.join("_locales").join("en").join("messages.json"),
        r#"{"extName": {"message": "q7xk2mvp"}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(dir.join("_metadata")).unwrap();
    std::fs::write(dir.join("_metadata").join("verified_contents.json"), "[]").unwrap();
    dir
}

fn staged(root: &std::path::Path, version_dir: &std::path::Path) -> std::path::PathBuf {
    let source = version_dir.parent().unwrap();
    let manifest = extensions::manifest(version_dir).unwrap();
    extensions::staged_path(&root.join("staged"), source, &manifest)
}

fn use_extensions(cx: &mut TestAppContext, root: &std::path::Path) -> Rc<FakeHost> {
    let host = Rc::new(FakeHost::default());
    let hosting = Rc::new(Hosting(host.clone()));
    let root = root.to_path_buf();
    cx.update(|cx| {
        cx.set_global(extensions::Support(true));
        cx.set_global(extensions::Staging(root.join("staged")));
        cx.set_global(extensions::Browsers(vec![("Chrome", root)]));
        extensions::use_host(hosting, cx);
    });
    host
}

fn saved_extensions(cx: &mut TestAppContext) -> Vec<extensions::Entry> {
    store(cx, |s| extensions::saved(s).unwrap())
}

fn an_extension_from_a_browser_is_added_opened_and_removed_here(
    cx: &mut TestAppContext,
    spot: ShellSpot,
) {
    start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let cx = &mut on;
    let root = tempfile::tempdir().unwrap();
    extension_in(root.path(), "Default", "8.12.44");
    let newest = extension_in(root.path(), "Profile 4", "8.12.48");
    let host = use_extensions(cx, root.path());
    add_tab(cx, window, "ブラウザ");
    click(cx, window, "browser-extensions");
    pick(cx, window, "q7xk2mvp を Chrome から追加");
    cx.run_until_parked();
    let copy = staged(root.path(), &newest);
    assert_eq!(
        host.calls.borrow().clone(),
        vec![format!("add {}", copy.display())],
        "{spot:?}"
    );
    assert!(copy.join("manifest.json").is_file(), "{spot:?}");
    assert!(
        copy.join("_locales")
            .join("en")
            .join("messages.json")
            .is_file(),
        "{spot:?}"
    );
    assert!(!copy.join("_metadata").exists(), "{spot:?}");
    assert_eq!(
        saved_extensions(cx),
        vec![extensions::Entry {
            dir: newest.parent().unwrap().to_path_buf(),
            name: "q7xk2mvp".into(),
            id: Some(EXTENSION_ID.into()),
            path: Some(copy.clone()),
        }],
        "{spot:?}"
    );

    click(cx, window, "browser-extensions");
    let mut offered = true;
    ui(cx, window, |window, _| {
        offered = window
            .try_find_by_label("q7xk2mvp を Chrome から追加")
            .is_some()
    });
    assert!(!offered, "{spot:?}");
    pick(cx, window, "q7xk2mvp");
    cx.run_until_parked();
    ui(cx, window, |_, _| {});
    let popup = format!("chrome-extension://{EXTENSION_ID}/popup/index.html");
    assert!(
        terms(cx, |t| t.pages.iter().any(|p| p.popup && p.url == popup)),
        "{spot:?}"
    );

    click(cx, window, "browser-extensions");
    pick(cx, window, "q7xk2mvp を外す");
    cx.run_until_parked();
    assert_eq!(
        host.calls.borrow().last().cloned(),
        Some(format!("remove {EXTENSION_ID}")),
        "{spot:?}"
    );
    assert_eq!(saved_extensions(cx), Vec::new(), "{spot:?}");
    assert!(!copy.exists(), "{spot:?}");
    assert!(newest.join("manifest.json").is_file(), "{spot:?}");
}
every_shell_place!(
    every_shell_place_adds_opens_and_removes_an_extension,
    an_extension_from_a_browser_is_added_opened_and_removed_here
);

fn save_staged(
    cx: &mut TestAppContext,
    root: &std::path::Path,
    version_dir: &std::path::Path,
) -> std::path::PathBuf {
    let source = version_dir.parent().unwrap().to_path_buf();
    let (copy, _) = extensions::stage(&root.join("staged"), &source).unwrap();
    let entry = extensions::Entry {
        dir: source,
        name: "q7xk2mvp".into(),
        id: Some(EXTENSION_ID.into()),
        path: Some(copy.clone()),
    };
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            extensions::save(&mut db.store, &[entry]).unwrap()
        })
    });
    copy
}

#[gpui_kit::test]
fn a_saved_extension_is_updated_in_place_after_the_browser_updated_it(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let root = tempfile::tempdir().unwrap();
    let old = extension_in(root.path(), "Default", "8.12.44");
    let host = use_extensions(cx, root.path());
    host.installed.borrow_mut().push(EXTENSION_ID.into());
    let old_copy = save_staged(cx, root.path(), &old);
    let newest = extension_in(root.path(), "Default", "8.12.48");
    let copy = staged(root.path(), &newest);
    let (window, _) = open(cx);
    open_page(cx, window, "https://ij8nrifm.example/a");
    cx.run_until_parked();
    assert_eq!(
        host.calls.borrow().clone(),
        vec!["installed".to_owned(), format!("add {}", copy.display())]
    );
    assert_eq!(
        saved_extensions(cx)
            .first()
            .and_then(|entry| entry.path.clone()),
        Some(copy.clone())
    );
    assert!(copy.join("manifest.json").is_file());
    assert!(!old_copy.exists());
    open_page(cx, window, "https://ij8nrifm.example/b");
    cx.run_until_parked();
    assert_eq!(host.calls.borrow().len(), 2);
}

#[gpui_kit::test]
fn a_saved_extension_that_is_still_loaded_is_not_added_again(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let root = tempfile::tempdir().unwrap();
    let path = extension_in(root.path(), "Default", "8.12.48");
    let host = use_extensions(cx, root.path());
    host.installed.borrow_mut().push(EXTENSION_ID.into());
    save_staged(cx, root.path(), &path);
    let (window, _) = open(cx);
    open_page(cx, window, "https://ij8nrifm.example/a");
    cx.run_until_parked();
    assert_eq!(host.calls.borrow().clone(), vec!["installed".to_owned()]);
}

fn without_key(version_dir: &std::path::Path) {
    let path = version_dir.join("manifest.json");
    let mut manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    manifest.as_object_mut().unwrap().remove("key");
    std::fs::write(&path, manifest.to_string()).unwrap();
}

#[gpui_kit::test]
fn an_extension_without_a_key_keeps_the_copy_it_was_added_from(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let root = tempfile::tempdir().unwrap();
    let old = extension_in(root.path(), "Default", "8.12.44");
    without_key(&old);
    let host = use_extensions(cx, root.path());
    let old_copy = save_staged(cx, root.path(), &old);
    let newer = extension_in(root.path(), "Default", "8.12.48");
    without_key(&newer);
    let (window, _) = open(cx);
    open_page(cx, window, "https://ij8nrifm.example/a");
    cx.run_until_parked();
    assert_eq!(
        host.calls.borrow().clone(),
        vec![
            "installed".to_owned(),
            format!("add {}", old_copy.display())
        ]
    );
    assert_eq!(
        saved_extensions(cx)
            .first()
            .and_then(|entry| entry.path.clone()),
        Some(old_copy.clone())
    );
    assert!(!staged(root.path(), &newer).exists());
}

#[gpui_kit::test]
fn an_extension_removed_while_it_updates_stays_removed(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let root = tempfile::tempdir().unwrap();
    let old = extension_in(root.path(), "Default", "8.12.44");
    let host = use_extensions(cx, root.path());
    host.installed.borrow_mut().push(EXTENSION_ID.into());
    save_staged(cx, root.path(), &old);
    let newer = extension_in(root.path(), "Default", "8.12.48");
    host.hold_add.set(true);
    let (window, _) = open(cx);
    open_page(cx, window, "https://ij8nrifm.example/a");
    cx.run_until_parked();
    let entry = saved_extensions(cx).remove(0);
    cx.update(|cx| extensions::remove(entry, cx));
    cx.run_until_parked();
    assert_eq!(saved_extensions(cx), Vec::new());
    let done = host
        .held_add
        .borrow_mut()
        .take()
        .expect("読み込みを待っている");
    done(Ok(EXTENSION_ID.into()));
    cx.run_until_parked();
    assert_eq!(saved_extensions(cx), Vec::new());
    assert_eq!(
        host.calls.borrow().clone(),
        vec![
            "installed".to_owned(),
            format!("add {}", staged(root.path(), &newer).display()),
            format!("remove {EXTENSION_ID}"),
            format!("remove {EXTENSION_ID}"),
        ]
    );
    assert!(host.installed.borrow().is_empty());
    assert!(!staged(root.path(), &newer).exists());
}

#[gpui_kit::test]
fn the_extensions_button_shows_only_where_extensions_load(cx: &mut TestAppContext) {
    start(cx, Store::open_in_memory().unwrap());
    let (window, _) = open(cx);
    open_page(cx, window, "https://ij8nrifm.example/a");
    cx.update(|cx| cx.set_global(extensions::Support(false)));
    assert!(!found(cx, window, "browser-extensions"));
    cx.update(|cx| cx.set_global(extensions::Support(true)));
    assert!(found(cx, window, "browser-extensions"));
}

#[test]
fn an_extension_page_typed_in_the_url_bar_opens_as_it_is() {
    let url = format!("chrome-extension://{EXTENSION_ID}/popup/index.html");
    assert_eq!(browser::normalize(&url), url);
    assert!(browser::opens_inside(&url));
}

#[gpui_kit::test]
fn a_group_name_typed_before_the_app_ends_is_saved(cx: &mut TestAppContext) {
    use malakt_mahoz::update::{Staged, Updater};
    type End = fn(&mut TestAppContext, AnyWindowHandle, &Entity<MainView>);
    let ways: [End; 3] = [
        |cx, window, _| cx.dispatch_action(window, malakt_mahoz::Quit),
        |cx, _, _| cx.update(malakt_mahoz::quit_app),
        |cx, window, view| {
            cx.update(|cx| {
                cx.set_global(Updater {
                    available: true,
                    check: Arc::new(|_| {
                        let dir = std::env::temp_dir().join("x9rt4kzd");
                        Ok(Some(Staged {
                            version: "9.9.9".into(),
                            payload: dir.join("p2hw7ncv"),
                            dir,
                        }))
                    }),
                    install: Arc::new(|_| Ok(())),
                });
                malakt_mahoz::update::check_now(cx);
            });
            cx.run_until_parked();
            ui(cx, window, |_, cx| {
                view.update(cx, |_, cx| {
                    malakt_mahoz::update::install_and_restart(cx).unwrap()
                })
            });
        },
    ];
    for (n, end) in ways.into_iter().enumerate() {
        let cx = &mut cx.new_app();
        let mut store = Store::open_in_memory().unwrap();
        for (key, value) in [
            ("browser.tabs", r#"["https://q7xk2mvp.example/a"]"#),
            (
                "browser.tab_groups",
                r#"{"groups":[{"name":"m3vd8wpa","color":"teal","collapsed":false}],"of":[0]}"#,
            ),
        ] {
            store.set_setting(key, Some(value)).unwrap();
        }
        let _world = start(cx, store);
        let (window, view) = open(cx);
        ui(cx, window, |window, cx| {
            view.update(cx, |view, cx| view.reveal_shell(window, cx))
        });
        let group = terms(cx, |t| t.groups[0].id);
        ui(cx, window, |window, cx| {
            window.right_click(("term-group", group as usize), cx)
        });
        pick(cx, window, "名前を変更");
        ui(cx, window, |window, cx| window.input("w2rj6cyn", cx));
        end(cx, window, &view);
        cx.run_until_parked();
        cx.executor().advance_clock(malakt_mahoz::update::SHOWN);
        cx.run_until_parked();
        assert!(cx.update(malakt_mahoz::session::is_quitting));
        let saved = setting(cx, "browser.tab_groups").unwrap();
        assert!(saved.contains("w2rj6cyn"), "{n}: {saved}");
    }
}

#[gpui_kit::test]
fn the_ai_gathers_the_tabs_of_a_topic_and_closes_the_group(cx: &mut TestAppContext) {
    let (world, window, view, pane) = start_chat(cx);
    for (url, group) in [
        ("https://q7xk2mvp.example/a", "m3vd8wpa"),
        ("https://q7xk2mvp.example/b", "m3vd8wpa"),
        ("https://x9rt4kzd.example/c", "p2hw7ncv"),
    ] {
        world.call(
            "browser",
            json!({"action": "open", "url": url, "group": group}),
            "吾輩は猫である",
        );
        say(cx, window, &pane, "名前はまだ無い");
        let (result, failed) = world.last_result();
        assert!(!failed, "{result}");
    }
    ui(cx, window, |window, cx| {
        view.update(cx, |view, cx| view.reveal_shell(window, cx))
    });
    let groups = terms(cx, |t| {
        t.groups
            .iter()
            .map(|g| (g.name.clone(), g.tabs.len()))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        groups,
        [("m3vd8wpa".to_owned(), 2), ("p2hw7ncv".to_owned(), 1)]
    );
    let kept = terms(cx, |t| t.groups[1].id);
    assert!(found(cx, window, ("term-group", kept as usize)));
    world.call("tab_groups", json!({"action": "list"}), "どこで生れたか");
    say(cx, window, &pane, "とんと見当がつかぬ");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    let listed: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(listed["groups"][0]["name"], "m3vd8wpa");
    assert_eq!(listed["groups"][0]["tabs"].as_array().unwrap().len(), 2);
    assert_eq!(listed["groups"][0]["tabs"][0]["kind"], "browser");
    world.call(
        "tab_groups",
        json!({"action": "close", "name": "m3vd8wpa"}),
        "何でも薄暗い",
    );
    say(cx, window, &pane, "じめじめした所で");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    assert_eq!(terms(cx, |t| t.pages.len()), 1);
    assert_eq!(terms(cx, |t| t.groups.len()), 1);
    assert_eq!(terms(cx, |t| t.groups[0].name.clone()), "p2hw7ncv");
    assert!(terms(cx, |t| t.pages[0].url.contains("x9rt4kzd")));
}

#[gpui_kit::test]
fn the_ai_closes_used_up_tabs_and_keeps_the_ones_in_use(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = start_chat(cx);
    let urls = ["a", "b", "c", "d", "e"].map(|path| format!("https://q7xk2mvp.example/{path}"));
    for (url, group) in urls
        .iter()
        .zip(["m3vd8wpa", "m3vd8wpa", "m3vd8wpa", "p2hw7ncv", "p2hw7ncv"])
    {
        world.call(
            "browser",
            json!({"action": "open", "url": url, "group": group}),
            "吾輩は猫である",
        );
        say(cx, window, &pane, "名前はまだ無い");
    }
    let tabs = terms(cx, |t| t.pages.iter().map(|p| p.id).collect::<Vec<_>>());
    world.call(
        "browser",
        json!({"action": "open", "url": urls[0], "group": "p2hw7ncv"}),
        "どこで生れたか",
    );
    say(cx, window, &pane, "とんと見当がつかぬ");
    assert_eq!(
        terms(cx, |t| t.group_of(tabs[0]).unwrap().name.clone()),
        "m3vd8wpa"
    );
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(tabs[1]), cx)));
    cx.run_until_parked();
    *world.fake(tabs[2]).busy.borrow_mut() = "typing".into();
    *world.fake(tabs[3]).busy.borrow_mut() = "playing".into();
    cx.update(|cx| {
        browser::note_bot(
            &json!({"tab": tabs[4]}),
            "{}",
            ("x9rt4kzd".into(), "h5nq2bfa".into()),
            cx,
        )
    });
    world.call(
        "browser",
        json!({"action": "finish", "tabs": tabs}),
        "何でも薄暗い",
    );
    say(cx, window, &pane, "じめじめした所で");
    let (result, failed) = world.last_result();
    assert!(!failed, "{result}");
    let done: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(done["closed"], json!([tabs[0]]));
    let kept: Vec<_> = done["kept"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["tab"].as_u64().unwrap())
        .collect();
    assert_eq!(kept, tabs[1..]);
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.reopen_page(cx)));
    cx.run_until_parked();
    assert!(terms(cx, |t| t.pages.iter().any(|p| p.url == urls[0])));
}

#[gpui_kit::test]
fn the_tab_groups_come_back_after_a_restart(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting(
            "browser.tabs",
            Some(
                r#"["https://q7xk2mvp.example/a","https://q7xk2mvp.example/b","https://q7xk2mvp.example/c"]"#,
            ),
        )
        .unwrap();
    let saved =
        r#"{"groups":[{"name":"m3vd8wpa","color":"teal","collapsed":true}],"of":[0,null,0]}"#;
    store
        .set_setting("browser.tab_groups", Some(saved))
        .unwrap();
    let _world = start(cx, store);
    let (window, _view) = open(cx);
    ui(cx, window, |_, _| {});
    let ids = terms(cx, |t| t.pages.iter().map(|p| p.id).collect::<Vec<_>>());
    let groups = terms(cx, |t| t.groups.clone());
    assert_eq!(groups.len(), 1);
    let group = &groups[0];
    assert_eq!(group.name, "m3vd8wpa");
    assert_eq!(group.color, "teal");
    assert!(group.collapsed);
    assert_eq!(group.tabs, [ids[0], ids[2]]);
    assert_eq!(terms(cx, |t| t.order()), [ids[0], ids[2], ids[1]]);
    assert_eq!(setting(cx, "browser.tab_groups").as_deref(), Some(saved));
    let id = group.id;
    cx.update(|cx| {
        term::shared(cx).update(cx, |t, cx| {
            t.set_group_collapsed(id, false, cx);
            t.rename_group(id, "x9rt4kzd".into(), cx);
        })
    });
    assert_eq!(
        setting(cx, "browser.tab_groups").as_deref(),
        Some(
            r#"{"groups":[{"name":"x9rt4kzd","color":"teal","collapsed":false}],"of":[0,null,0]}"#
        )
    );
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.end(ids[0], cx)));
    assert_eq!(
        setting(cx, "browser.tab_groups").as_deref(),
        Some(r#"{"groups":[{"name":"x9rt4kzd","color":"teal","collapsed":false}],"of":[null,0]}"#)
    );
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.end(ids[2], cx)));
    assert_eq!(setting(cx, "browser.tab_groups"), None);
    assert!(terms(cx, |t| t.groups.is_empty()));
}

fn the_history_of_a_page_shows_an_old_version_and_restores_it_here(
    cx: &mut TestAppContext,
    spot: ShellSpot,
) {
    let world = start_for(cx, spot);
    let made = make_markdown(cx, "q7xk2mvp", "吾輩は猫である。\n");
    set_artifact_body(cx, &made, "名前はまだ無い。\n");
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let world = here.world.as_ref().unwrap_or(&world);
    let url = malakt_mahoz::artifact::page_url(&made);
    let old = malakt_mahoz::artifact::version_url(&made, &made, 1);
    add_tab(&mut on, window, "ブラウザ");
    let tab = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(&mut on, window, &malakt_core::artifact::url(&made), "enter");
    pump(cx, &mut on);
    let fake = world.fake(tab);
    let moved = |cx: &mut TestAppContext, on: &mut TestAppContext, to: &str| {
        to.clone_into(&mut fake.url.borrow_mut());
        for done in [false, true] {
            let url = to.to_owned();
            world.send(tab, Event::Load { done, url });
        }
        pump(cx, on);
    };
    let loaded = |to: &str| fake.calls.borrow().last() == Some(&format!("load {to}"));

    assert!(!found(&mut on, window, "artifact-history"), "{spot:?}");
    click(&mut on, window, "browser-artifact-history");
    pump(cx, &mut on);
    assert!(found(&mut on, window, "artifact-history"), "{spot:?}");
    assert!(
        found(&mut on, window, ("artifact-version", 1usize)),
        "{spot:?}"
    );
    assert!(
        !found(&mut on, window, ("artifact-version", 2usize)),
        "{spot:?}"
    );
    assert!(
        found(&mut on, window, ("artifact-version-latest", 0usize)),
        "{spot:?}"
    );

    click(&mut on, window, ("artifact-version", 1usize));
    pump(cx, &mut on);
    assert!(loaded(&old), "{spot:?}: {:?}", fake.calls.borrow());
    moved(cx, &mut on, &old);
    assert!(
        visible(&mut on, window, ("artifact-version-restore", 1usize)),
        "{spot:?}"
    );
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(&mut on, window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(&mut on, window, &format!("{spot:?} {choice:?}"));
    }

    click(&mut on, window, ("artifact-version-restore", 1usize));
    pump(cx, &mut on);
    assert_eq!(
        artifact_body(cx, &made).as_deref(),
        Some("吾輩は猫である。\n"),
        "{spot:?}"
    );
    assert!(loaded(&url), "{spot:?}: {:?}", fake.calls.borrow());
    let versions = store(cx, |s| s.artifact_versions(&made).unwrap());
    assert_eq!(
        versions
            .iter()
            .map(|v| (v.n, v.restored))
            .collect::<Vec<_>>(),
        [(3, Some(1)), (2, None), (1, None)],
        "{spot:?}"
    );
    moved(cx, &mut on, &url);
    assert!(
        found(&mut on, window, ("artifact-version", 2usize)),
        "{spot:?}"
    );
    assert!(
        found(&mut on, window, ("artifact-version-latest", 0usize)),
        "{spot:?}"
    );

    click(&mut on, window, ("artifact-version", 2usize));
    pump(cx, &mut on);
    moved(cx, &mut on, &old);
    click(&mut on, window, "artifact-history-close");
    pump(cx, &mut on);
    assert!(!found(&mut on, window, "artifact-history"), "{spot:?}");
    assert!(loaded(&url), "{spot:?}: {:?}", fake.calls.borrow());
}
every_shell_place!(
    every_shell_place_shows_and_restores_an_old_version_of_a_page,
    the_history_of_a_page_shows_an_old_version_and_restores_it_here
);

#[gpui_kit::test]
fn a_slack_link_read_in_the_browser_says_to_sign_in(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store
        .set_setting("ai.links.slack_browser", Some("1"))
        .unwrap();
    let world = start(cx, store);
    let (window, view) = open(cx);
    let pane = open_chat(cx, window, &view);
    let link = "https://t54mo7v4.slack.com/archives/C0123ABCD/p1700000000123456";
    fetch_with_page(
        cx,
        window,
        &pane,
        &world,
        "slack_fetch",
        link,
        json!({"done": true, "error": "signed_out"}),
    )
    .expect("ページを開く");
    let (result, failed) = world.last_result();
    assert!(failed, "{result}");
    assert!(
        result.starts_with("アプリ内ブラウザで Slack にログインしてください"),
        "{result}"
    );
}

fn an_artifact_read_again_after_an_edit_keeps_the_reload_button_here(
    cx: &mut TestAppContext,
    spot: ShellSpot,
) {
    let world = start_for(cx, spot);
    let made = make_artifact(cx, None, "q7xk2mvp", "<p>吾輩は猫である。</p>");
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(&mut on, window, "ブラウザ");
    let tab = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(&mut on, window, &malakt_core::artifact::url(&made), "enter");
    pump(cx, &mut on);
    let url = world.fake(tab).url.borrow().clone();
    let send = |cx: &mut TestAppContext, on: &mut TestAppContext, event: Event| {
        world.send(tab, event);
        pump(cx, on);
    };
    send(cx, &mut on, Event::Title("w3n8c5rd".into()));
    let load = |done| Event::Load {
        done,
        url: url.clone(),
    };
    send(cx, &mut on, load(true));

    send(cx, &mut on, load(false));

    assert!(!found(&mut on, window, "browser-stop"), "{spot:?}");
    assert!(found(&mut on, window, "browser-reload"), "{spot:?}");
}
every_shell_place!(
    every_shell_place_keeps_the_reload_button_while_an_artifact_is_read_again,
    an_artifact_read_again_after_an_edit_keeps_the_reload_button_here
);

#[gpui_kit::test]
fn a_folder_pattern_changed_in_another_window_is_kept(cx: &mut TestAppContext) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (first, view) = open(cx);
    open_browser_settings(cx, first, &view);
    let (second, other) = open(cx);
    open_browser_settings(cx, second, &other);
    click(cx, second, "download-subfolder");
    ui(cx, second, |window, cx| {
        window.click("download-pattern", cx);
        window.press(key("ctrl-a", "cmd-a"), cx);
        window.input("yyyy/mm", cx);
    });
    for expected in [None, Some("yyyy/mm")] {
        click(cx, first, "download-subfolder");
        assert_eq!(rules(cx).subfolder.as_deref(), expected);
    }
}

#[gpui_kit::test]
fn a_downloaded_file_is_attached_to_a_task_and_opened_again_from_the_attachment(
    cx: &mut TestAppContext,
) {
    let (world, window, view) = start_with_chat(cx);
    let task = cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| {
            db.store
                .create_task(None, &TaskDraft::titled("んと見"))
                .unwrap()
                .id
        })
    });
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("吾輩は猫.pdf");
    let url = "https://ij8nrifm.example/吾輩は猫.pdf".to_owned();
    world.send(
        tab,
        Event::Download(Note::Started {
            url: url.clone(),
            path: path.clone(),
            ask: false,
        }),
    );
    cx.run_until_parked();
    std::fs::write(&path, b"%PDF-1.4 q7xk2mvp").unwrap();
    world.send(
        tab,
        Event::Download(Note::Finished {
            url,
            path: Some(path.clone()),
            ok: true,
        }),
    );
    cx.run_until_parked();
    let item = cx.update(|cx| downloads::shared(cx).read(cx).items[0].clone());
    assert_eq!(item.state, downloads::State::Done);

    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.attach_paths_to(&task, std::slice::from_ref(&path), cx)
        })
    });
    cx.run_until_parked();
    let attached = store(cx, |s| s.attachments(&task).unwrap());
    assert_eq!(attached.len(), 1);
    assert_eq!(attached[0].name, "吾輩は猫.pdf");
    let id = attached[0].id.clone();
    let url = malakt_mahoz::attachment_page::page_url(&id, &attached[0].name);

    for _ in 0..2 {
        add_tab(cx, window, "ブラウザ");
        let opened = terms(cx, |t| t.active_page().map(|p| p.id)).expect("吾輩は猫である");
        input_and_press(cx, window, &malakt_core::attachmentlink::url(&id), "enter");
        assert!(
            world
                .fake(opened)
                .calls
                .borrow()
                .contains(&format!("load {url}")),
            "{:?}",
            world.fake(opened).calls.borrow()
        );
        assert_eq!(
            terms(cx, |t| t.page(opened).map(|p| p.label())),
            Some("吾輩は猫.pdf".into())
        );
        assert!(found(cx, window, "browser-attachment-app"));
        click(cx, window, ("term-close", opened as usize));
    }
    assert_eq!(store(cx, |s| s.attachments(&task).unwrap()).len(), 1);
}

#[gpui_kit::test]
fn zoom_stays_with_its_own_tab_and_the_tab_order_is_saved(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let first = open_page(cx, window, "https://ij8nrifm.example/a");
    world.send(first, Event::Zoom(Zoom::In));
    ui(cx, window, |_, _| {});
    press_in_page(cx, &world, window, first, key("ctrl-f", "cmd-f"));
    input(cx, window, "書生");
    press(cx, window, "enter");
    assert!(visible(cx, window, "browser-find"));
    assert!(world
        .fake(first)
        .calls
        .borrow()
        .iter()
        .any(|c| c == "find 書生 from top"));

    let second = open_page(cx, window, "https://ij8nrifm.example/b");
    assert_eq!(terms(cx, |t| t.page(second).unwrap().zoom), 1.0);
    assert_eq!(terms(cx, |t| t.page(first).unwrap().zoom), 1.1);
    assert!(!world
        .fake(second)
        .calls
        .borrow()
        .iter()
        .any(|c| c.starts_with("find")));

    click(cx, window, ("browser-tab", first as usize));
    ui(cx, window, |_, _| {});
    assert_eq!(terms(cx, |t| t.active_page().map(|p| p.id)), Some(first));
    assert_eq!(terms(cx, |t| t.page(first).unwrap().zoom), 1.1);
    assert_eq!(terms(cx, |t| t.page(second).unwrap().zoom), 1.0);
    assert_eq!(
        saved_tabs(cx).as_deref(),
        Some(r#"["https://ij8nrifm.example/a","https://ij8nrifm.example/b"]"#)
    );
}

fn saved_tabs(cx: &mut TestAppContext) -> Option<String> {
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx)
            .read(cx)
            .store
            .setting("browser.tabs")
            .unwrap()
    })
}

#[gpui_kit::test]
fn a_changed_download_folder_takes_the_next_download_and_clearing_the_list_keeps_both_files(
    cx: &mut TestAppContext,
) {
    let (world, window, view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();

    open_browser_settings(cx, window, &view);
    click(cx, window, "download-folder");
    assert!(cx.did_prompt_for_paths());
    let folder = first.path().to_owned();
    cx.simulate_path_prompt_response(move |_| Some(vec![folder]));
    cx.run_until_parked();
    assert_eq!(rules(cx).folder.as_deref(), Some(first.path()));

    let download = |cx: &mut TestAppContext, name: &str| {
        let url = format!("https://ij8nrifm.example/{name}");
        let dir = cx.update(|cx| downloads::download_dir(cx)).unwrap();
        let target = downloads::target_in(&dir, &url, std::path::Path::new(name));
        std::fs::create_dir_all(target.path.parent().unwrap()).unwrap();
        world.send(
            tab,
            Event::Download(Note::Started {
                url: url.clone(),
                path: target.path.clone(),
                ask: target.taken,
            }),
        );
        cx.run_until_parked();
        std::fs::write(&target.path, b"q7xk2mvp").unwrap();
        world.send(
            tab,
            Event::Download(Note::Finished {
                url,
                path: Some(target.path.clone()),
                ok: true,
            }),
        );
        cx.run_until_parked();
        target.path
    };
    let one = download(cx, "a.zip");
    assert_eq!(one, first.path().join("a.zip"));
    assert_eq!(items(cx).len(), 1);
    assert_eq!(items(cx)[0].state, downloads::State::Done);

    open_browser_settings(cx, window, &view);
    click(cx, window, "download-folder");
    let folder = second.path().to_owned();
    cx.simulate_path_prompt_response(move |_| Some(vec![folder]));
    cx.run_until_parked();
    assert_eq!(rules(cx).folder.as_deref(), Some(second.path()));

    let two = download(cx, "b.zip");
    assert_eq!(two, second.path().join("b.zip"));
    let mut names: Vec<String> = items(cx).iter().map(|i| i.name()).collect();
    names.sort();
    assert_eq!(names, ["a.zip", "b.zip"]);

    click(cx, window, ("browser-tab", tab as usize));
    click(cx, window, "open-downloads");
    ui(cx, window, |window, _| {
        assert!(window.find(("download", 0usize)).visible());
        assert!(window.find(("download", 1usize)).visible());
    });
    click(cx, window, "downloads-clear");
    assert!(items(cx).is_empty());
    assert!(one.is_file() && two.is_file());
}

#[gpui_kit::test]
fn the_artifact_title_changed_elsewhere_is_reported_and_read_again_on_save(
    cx: &mut TestAppContext,
) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let id = make_artifact(cx, None, "q7xk2mvp", "<p>1</p>");
    click(cx, window, "nav-artifacts");
    ui(cx, window, |window, cx| {
        window.hover(("artifact-row", 0usize), cx)
    });
    click(cx, window, ("artifact-edit", 0usize));
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            let patch = malakt_core::artifact::Patch {
                title: Some("w3n8c5rd".into()),
                ..Default::default()
            };
            db.store.update_artifact(&id, &patch).unwrap();
            cx.notify();
        })
    });
    ui(cx, window, |window, cx| {
        let title = view.read(cx).inputs.artifact_title.clone();
        title.update(cx, |s, cx| s.set_value("k5p2w9ds".to_owned(), window, cx));
    });
    set_editor_body(cx, window, &view, "<p>2</p>");
    click(cx, window, "artifact-save");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.modal, Modal::ArtifactEdit);
        let error = v.error.clone().expect("title conflict error");
        assert_eq!(
            error.to_string(),
            artifact_list::clashed_edit("w3n8c5rd", &[artifact_list::Field::Title])
        );
    });
    let kept = artifact_now(cx, &id).unwrap();
    assert_eq!(
        (kept.title.as_str(), kept.body.as_str()),
        ("w3n8c5rd", "<p>1</p>")
    );

    click(cx, window, "artifact-reload");
    cx.update(|cx| {
        let v = view.read(cx);
        assert_eq!(v.error, None);
        assert_eq!(v.inputs.artifact_title.read(cx).value(), "w3n8c5rd");
        assert_eq!(v.inputs.artifact_body.read(cx).value(), "<p>1</p>");
    });
    set_editor_body(cx, window, &view, "<p>3</p>");
    click(cx, window, "artifact-save");
    let now = artifact_now(cx, &id).unwrap();
    assert_eq!(
        (now.title.as_str(), now.body.as_str()),
        ("w3n8c5rd", "<p>3</p>")
    );
}

#[gpui_kit::test]
fn a_draft_typed_in_one_tab_is_not_loaded_by_enter_in_the_other_tab(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let first = open_page(cx, window, "https://q7xk2mvp.example/a");
    let second = open_page(cx, window, "https://q7xk2mvp.example/b");
    click(cx, window, ("browser-tab", first as usize));
    ui(cx, window, |_, _| {});
    click(cx, window, "browser-url");
    input(cx, window, "m5xq8t w2dk9v");
    assert_eq!(bar(cx, window), "m5xq8t w2dk9v");
    click(cx, window, ("browser-tab", second as usize));
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://q7xk2mvp.example/b");
    click(cx, window, "browser-url");
    press(cx, window, "enter");
    assert!(!world
        .fake(second)
        .calls
        .borrow()
        .iter()
        .any(|c| c.contains("m5xq8t w2dk9v")));
    assert_eq!(
        terms(cx, |t| t.page(second).unwrap().url.clone()),
        "https://q7xk2mvp.example/b"
    );
    assert_eq!(terms(cx, |t| t.active_page().map(|p| p.id)), Some(second));
    click(cx, window, ("browser-tab", first as usize));
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), "https://q7xk2mvp.example/a");
    assert!(!world
        .fake(first)
        .calls
        .borrow()
        .iter()
        .any(|c| c.contains("m5xq8t w2dk9v")));
}

#[gpui_kit::test]
fn a_late_title_and_icon_go_to_the_tab_they_came_from_after_a_switch(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let first = open_page(cx, window, "https://q7xk2mvp.example/a");
    let second = open_page(cx, window, "https://q7xk2mvp.example/b");
    click(cx, window, ("browser-tab", second as usize));
    ui(cx, window, |_, _| {});
    let second_label = terms(cx, |t| t.page(second).unwrap().label().to_string());
    world.send(first, Event::Title("ニャーニ".into()));
    world.send(first, Event::Icon(RED_ICON.into()));
    ui(cx, window, |_, _| {});
    assert_eq!(
        terms(cx, |t| t.page(first).unwrap().label().to_string()),
        "ニャーニ"
    );
    assert_eq!(
        terms(cx, |t| t.page(first).unwrap().icon_url().map(str::to_owned)),
        Some(RED_ICON.to_owned())
    );
    assert_eq!(
        terms(cx, |t| t.page(second).unwrap().label().to_string()),
        second_label
    );
    assert_eq!(
        terms(cx, |t| t
            .page(second)
            .unwrap()
            .icon_url()
            .map(str::to_owned)),
        None
    );
    assert_eq!(terms(cx, |t| t.active_page().map(|p| p.id)), Some(second));
}

#[gpui_kit::test]
fn a_task_deleted_elsewhere_leaves_its_page_open_and_is_gone_from_the_side(
    cx: &mut TestAppContext,
) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    let task = task_with_url(cx, "それは", "https://q7xk2mvp.example/1");
    open_task(cx, window, &view, &task);
    click(cx, window, ("task-url", 0usize));
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).unwrap();
    cx.update_window(window, |_, _, cx| {
        view.update(cx, |v, cx| v.close_panel(cx))
    })
    .unwrap();
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, _| db.store.delete_task(&task).unwrap())
    });
    ui(cx, window, |_, _| {});
    assert_eq!(
        terms(cx, |t| t.page(tab).unwrap().url.clone()),
        "https://q7xk2mvp.example/1"
    );
    click(cx, window, "browser-task");
    ui(cx, window, |_, _| {});
    assert!(terms(cx, |t| t.page(tab).is_some()));
    assert_eq!(terms(cx, |t| t.active_page().map(|p| p.id)), Some(tab));
    let mut side_shows_the_task = true;
    ui(cx, window, |window, _| {
        side_shows_the_task = window.try_find("browser-task-side").is_some()
            && window
                .within("browser-task-side")
                .try_find(("task-url", 0usize))
                .is_some()
    });
    assert!(!side_shows_the_task);
}

fn many_tabs_shrink_and_list_the_rest_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let _world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    on.update(|cx| {
        term::shared(cx).update(cx, |t, cx| {
            for n in 0..30 {
                t.open_page(&format!("https://ij8nrifm.example/{n}"), cx);
            }
        })
    });
    pump(cx, &mut on);
    ui(&mut on, window, |_, _| {});
    let pages: Vec<u64> = terms(&mut on, |t| t.pages.iter().map(|p| p.id).collect());
    let chosen = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    let near = pages[pages.len() - 2];
    let other = pages[pages.len() - 3];
    ui(&mut on, window, |window, _| {
        assert!(window.try_find("scrollbar-term-tabs").is_none(), "{spot:?}");
        let strip = window.find("term-tabs").bounds();
        let open = window.find(("browser-tab", chosen as usize)).bounds();
        let close = window.find(("term-close", chosen as usize)).bounds();
        assert!(open.left() >= strip.left(), "{spot:?}");
        assert!(close.right() <= strip.right(), "{spot:?}");
        let one = window.find(("browser-tab", near as usize)).bounds();
        let two = window.find(("browser-tab", other as usize)).bounds();
        assert_eq!(one.size.width, two.size.width, "{spot:?}");
        assert!(one.size.width < open.size.width, "{spot:?}");
    });
    click(&mut on, window, "term-list");
    click(&mut on, window, ("term-list-tab", near as usize));
    pump(cx, &mut on);
    assert_eq!(
        terms(&mut on, |t| t.active_page().map(|p| p.id)),
        Some(near),
        "{spot:?}"
    );
    click(&mut on, window, "term-list");
    click(&mut on, window, ("term-list-close", near as usize));
    pump(cx, &mut on);
    assert_eq!(terms(&mut on, |t| t.pages.len()), 29, "{spot:?}");
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(&mut on, window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        let at = format!("{spot:?} {choice:?}");
        round_corners_show_what_is_around(&mut on, window, &at);
        click(&mut on, window, "term-list");
        round_corners_show_what_is_around(&mut on, window, &at);
        press(&mut on, window, "escape");
    }
}
every_shell_place!(
    every_shell_place_shrinks_many_tabs_and_lists_the_rest,
    many_tabs_shrink_and_list_the_rest_here
);

fn tabs_line_up_beside_the_page_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let _world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    for n in 0..2 {
        on.update(|cx| {
            term::shared(cx).update(cx, |t, cx| {
                t.open_page(&format!("https://ij8nrifm.example/{n}"), cx);
            })
        });
        pump(cx, &mut on);
    }
    on.update(|cx| term::shared(cx).update(cx, |t, cx| t.set_tabs_beside(true, cx)));
    pump(cx, &mut on);
    let pages: Vec<u64> = terms(&mut on, |t| t.pages.iter().map(|p| p.id).collect());
    ui(&mut on, window, |window, _| {
        let one = window.find(("browser-tab", pages[0] as usize)).bounds();
        let two = window.find(("browser-tab", pages[1] as usize)).bounds();
        assert_eq!(one.left(), two.left(), "{spot:?}");
        assert!(two.top() >= one.bottom(), "{spot:?}");
    });
    for choice in [
        malakt_mahoz::theme::Choice::Light,
        malakt_mahoz::theme::Choice::Dark,
    ] {
        ui(&mut on, window, |window, cx| {
            malakt_mahoz::theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(&mut on, window, &format!("{spot:?} {choice:?}"));
    }
    click(&mut on, window, ("browser-tab", pages[0] as usize));
    pump(cx, &mut on);
    assert_eq!(
        terms(&mut on, |t| t.active_page().map(|p| p.id)),
        Some(pages[0]),
        "{spot:?}"
    );
    click(&mut on, window, ("term-close", pages[0] as usize));
    pump(cx, &mut on);
    assert_eq!(terms(&mut on, |t| t.pages.len()), 1, "{spot:?}");
    assert_eq!(setting(cx, "browser.tab_beside").as_deref(), Some("1"));
}
every_shell_place!(
    every_shell_place_lines_the_tabs_up_beside_the_page,
    tabs_line_up_beside_the_page_here
);

fn switch_checked(cx: &mut TestAppContext, window: AnyWindowHandle) -> Option<bool> {
    let mut checked = None;
    ui(cx, window, |window, _| {
        checked = window.find("tabs-beside-switch").checked()
    });
    checked
}

#[gpui_kit::test]
fn the_vertical_tabs_switch_keeps_what_was_chosen_and_shows_changes_from_elsewhere(
    cx: &mut TestAppContext,
) {
    let _world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    open_browser_settings(cx, window, &view);
    assert_eq!(switch_checked(cx, window), Some(false));
    press(cx, window, "escape");
    assert_eq!(setting(cx, "browser.tab_beside"), None);
    open_browser_settings(cx, window, &view);
    click(cx, window, "tabs-beside-switch");
    assert_eq!(setting(cx, "browser.tab_beside").as_deref(), Some("1"));
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.set_tabs_beside(false, cx)));
    cx.run_until_parked();
    assert_eq!(switch_checked(cx, window), Some(false));
    press(cx, window, "escape");
    assert_eq!(setting(cx, "browser.tab_beside"), None);
}

#[gpui_kit::test]
fn vertical_tabs_come_back_after_a_restart(cx: &mut TestAppContext) {
    let mut store = Store::open_in_memory().unwrap();
    store.set_setting("browser.tab_beside", Some("1")).unwrap();
    let _world = start(cx, store);
    let (window, view) = open(cx);
    assert!(terms(cx, |t| t.tabs_beside));
    open_browser_settings(cx, window, &view);
    assert_eq!(switch_checked(cx, window), Some(true));
}

fn a_plus_follows_the_last_tab_of_the_column_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let _world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    for n in 0..30 {
        on.update(|cx| {
            term::shared(cx).update(cx, |t, cx| {
                t.open_page(&format!("https://ij8nrifm.example/{n}"), cx);
            })
        });
        pump(cx, &mut on);
    }
    on.update(|cx| term::shared(cx).update(cx, |t, cx| t.set_tabs_beside(true, cx)));
    pump(cx, &mut on);
    let last = terms(&mut on, |t| t.pages.last().map(|p| p.id)).expect("q7xk2mvp");
    ui(&mut on, window, |window, cx| {
        let delta = gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-4000.)));
        window.scroll("term-tabs", delta, cx);
    });
    ui(&mut on, window, |window, _| {
        let strip = window.find("term-tabs").bounds();
        let tab = window.find(("browser-tab", last as usize)).bounds();
        let plus = window.find("term-new-below").bounds();
        assert!(plus.top() >= tab.bottom(), "{spot:?}");
        assert!(plus.bottom() <= strip.bottom(), "{spot:?}");
        assert!(plus.left() <= tab.left(), "{spot:?}");
        assert!(plus.right() >= tab.right(), "{spot:?}");
        assert!(plus.size.height >= tab.size.height, "{spot:?}");
        assert!(tab.right() <= strip.right() - px(16.), "{spot:?}");
    });
    click(&mut on, window, "term-new-below");
    ui(&mut on, window, |window, _| {
        assert_eq!(window.find_all("popup-menu").len(), 1, "{spot:?}");
    });
    pick_menu_item(&mut on, window, "ブラウザ");
    pump(cx, &mut on);
    assert_eq!(terms(&mut on, |t| t.pages.len()), 31, "{spot:?}");
}
every_shell_place!(
    every_shell_place_keeps_a_plus_below_the_last_tab,
    a_plus_follows_the_last_tab_of_the_column_here
);

fn open_nth_page(cx: &mut TestAppContext, on: &mut TestAppContext, n: usize) -> usize {
    on.update(|cx| {
        term::shared(cx).update(cx, |t, cx| {
            t.open_page(&format!("https://ij8nrifm.example/{n}"), cx);
        })
    });
    pump(cx, on);
    terms(on, |t| t.pages.last().map(|p| p.id)).expect("q7xk2mvp") as usize
}

fn the_plus_below_the_tabs_is_as_wide_as_every_tab_card_here(
    cx: &mut TestAppContext,
    spot: ShellSpot,
) {
    let _world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let same_width = |on: &mut TestAppContext, tabs: &[ElementId], what: &str| {
        ui(on, window, |window, cx| {
            let delta = gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-4000.)));
            window.scroll("term-tabs", delta, cx);
        });
        ui(on, window, |window, _| {
            let plus = window.find("term-new-below").bounds();
            for tab in tabs {
                let card = window.find(tab.clone()).bounds();
                assert_eq!(
                    (plus.left(), plus.right()),
                    (card.left(), card.right()),
                    "{spot:?} {what} {tab:?}"
                );
            }
        });
    };
    let first = open_nth_page(cx, &mut on, 0);
    on.update(|cx| term::shared(cx).update(cx, |t, cx| t.set_tabs_beside(true, cx)));
    pump(cx, &mut on);
    same_width(&mut on, &[("browser-tab", first).into()], "one");
    on.update(|cx| term::shared(cx).update(cx, |t, cx| t.show_ai(cx)));
    pump(cx, &mut on);
    same_width(
        &mut on,
        &["term-tab-ai".into(), ("browser-tab", first).into()],
        "with the bot",
    );
    let mut last = first;
    for n in 1..30 {
        last = open_nth_page(cx, &mut on, n);
    }
    same_width(
        &mut on,
        &["term-tab-ai".into(), ("browser-tab", last).into()],
        "many",
    );
    for from_right in [false, true] {
        ui(&mut on, window, |window, cx| {
            let delta = gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-4000.)));
            window.scroll("term-tabs", delta, cx);
        });
        ui(&mut on, window, |window, cx| {
            let width = window.find("term-new-below").bounds().size.width;
            let x = if from_right { width - px(2.) } else { px(2.) };
            window.click_at("term-new-below", point(x, px(2.)), cx);
        });
        ui(&mut on, window, |window, _| {
            assert_eq!(
                window.find_all("popup-menu").len(),
                1,
                "{spot:?} {from_right}"
            );
        });
        pick_menu_item(&mut on, window, "ブラウザ");
        pump(cx, &mut on);
    }
    assert_eq!(terms(&mut on, |t| t.pages.len()), 32, "{spot:?}");
}
every_shell_place!(
    every_shell_place_keeps_the_plus_as_wide_as_the_tabs,
    the_plus_below_the_tabs_is_as_wide_as_every_tab_card_here
);

fn the_vertical_tabs_keep_inside_the_round_corners_here(cx: &mut TestAppContext, spot: ShellSpot) {
    use malakt_mahoz::theme::{self, Choice};
    let _world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    for n in 0..2 {
        on.update(|cx| {
            term::shared(cx).update(cx, |t, cx| {
                t.open_page(&format!("https://ij8nrifm.example/{n}"), cx);
            })
        });
        pump(cx, &mut on);
    }
    on.update(|cx| term::shared(cx).update(cx, |t, cx| t.set_tabs_beside(true, cx)));
    pump(cx, &mut on);
    for choice in [Choice::Light, Choice::Dark] {
        ui(&mut on, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(&mut on, window, &format!("{spot:?} {choice:?}"));
    }
}
every_shell_place!(
    every_shell_place_keeps_the_vertical_tabs_inside_the_round_corners,
    the_vertical_tabs_keep_inside_the_round_corners_here
);

fn a_page_shown_by_a_bot_stays_in_the_browser_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let _world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let place = cx.update(|cx| ai::shared(cx).read(cx).shell_place);
    let pages: Vec<u64> = (0..2)
        .map(|n| {
            let url = format!("https://q7xk2mvp.example/{n}");
            cx.update(|cx| {
                term::shared(cx).update(cx, |terms, cx| terms.open_page_behind(&url, cx))
            })
            .expect("q7xk2mvp")
        })
        .collect();
    pump(cx, &mut on);

    cx.update(|cx| {
        malakt_mahoz::ai_tools::run_view_tool(
            "browser",
            &json!({"action": "show", "tab": pages[1]}),
            None,
            cx,
        )
    })
    .unwrap();
    pump(cx, &mut on);

    assert_eq!(
        cx.update(|cx| ai::shared(cx).read(cx).shell_place),
        place,
        "{spot:?}"
    );
    assert_eq!(
        terms(cx, |t| t.active_page().map(|p| p.id)),
        Some(pages[1]),
        "{spot:?}"
    );
    assert!(
        visible(&mut on, window, ("browser-tab", pages[1] as usize)),
        "{spot:?}"
    );
}
every_shell_place!(
    every_shell_place_keeps_a_page_shown_by_a_bot_in_the_browser,
    a_page_shown_by_a_bot_stays_in_the_browser_here
);

fn an_approved_call_stays_on_its_page_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on) = (here.window, here.app);
    let world = here.world.as_ref().unwrap_or(&world);
    add_tab(&mut on, window, "ブラウザ");
    let approved = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(&mut on, window, "ij8nrifm.example/a", "enter");
    pump(cx, &mut on);
    let call = malakt_ai::ToolCall {
        id: "h5nq2bfa".into(),
        name: "call_page_tool".into(),
        args: json!({"name": "q7xk2mvp", "input": {"v": "w3nd8kfa"}}),
    };
    let conversation = format!("{spot:?}");
    on.update(|cx| browser::show_call(&conversation, &call, cx));
    add_tab(&mut on, window, "ブラウザ");
    let other = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(&mut on, window, "w3n8c5rd.example/b", "enter");
    pump(cx, &mut on);
    for tab in [approved, other] {
        *world.fake(tab).page_tool.borrow_mut() = Some(json!({"done": true, "result": "null"}));
    }
    let shown = browser::shown_call(&conversation, &call);
    let answer = Rc::new(RefCell::new(None));
    let slot = answer.clone();
    let args = call.args.clone();
    on.update(|cx| {
        cx.spawn(async move |cx| {
            *slot.borrow_mut() = Some(browser::call_page_tool(&args, shown, cx).await);
        })
        .detach();
    });
    for _ in 0..40 {
        pump(cx, &mut on);
        if answer.borrow().is_some() {
            break;
        }
        on.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    let told = answer.borrow_mut().take().expect("返事が届く").unwrap();
    let told: Value = serde_json::from_str(&told).unwrap();
    assert_eq!(told["tab"], approved, "{spot:?}");
    let started = |tab: u64| {
        let fake = world.fake(tab);
        let calls = fake.calls.borrow();
        calls.iter().any(|c| c.contains("__malaktWebMcp.start"))
    };
    assert!(started(approved), "{spot:?}");
    assert!(!started(other), "{spot:?}");
}
every_shell_place!(
    every_shell_place_calls_the_page_tool_on_the_approved_page,
    an_approved_call_stays_on_its_page_here
);

fn another_bot_leaves_the_page_here(cx: &mut TestAppContext, spot: ShellSpot) {
    let _world = start_for(cx, spot);
    let here = shell_place(cx, spot);
    let (window, mut on, _held) = (here.window, here.app, here.world);
    add_tab(&mut on, window, "ブラウザ");
    let tab = terms(&mut on, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    input_and_press(&mut on, window, "ij8nrifm.example/a", "enter");
    add_tab(&mut on, window, "ブラウザ");
    pump(cx, &mut on);
    on.update(|cx| {
        let bot = ("x9rt4kzd".into(), "h5nq2bfa".into());
        browser::note_bot(&json!({"tab": tab}), "{}", bot, cx)
    });
    pump(cx, &mut on);
    let answer = Rc::new(RefCell::new(None));
    let slot = answer.clone();
    cx.update(|cx| {
        cx.spawn(async move |cx| {
            let args = json!({"tabs": [tab]});
            *slot.borrow_mut() = Some(browser::finish_pages(&args, "m3vd8wpa", cx).await);
        })
        .detach();
    });
    for _ in 0..40 {
        pump(cx, &mut on);
        if answer.borrow().is_some() {
            break;
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    let told = answer.borrow_mut().take().expect("返事が届く").unwrap();
    let told: Value = serde_json::from_str(&told).unwrap();
    assert_eq!(
        told,
        json!({"closed": [], "kept": [{"tab": tab, "why": "ほかの bot が使っています"}]}),
        "{spot:?}"
    );
}
every_shell_place!(
    every_shell_place_keeps_a_page_another_bot_uses,
    another_bot_leaves_the_page_here
);

#[gpui_kit::test]
fn a_background_tab_stays_awake_until_its_page_tool_ends(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/a");
    let front = open_page(cx, window, "https://ij8nrifm.example/b");
    let fake = world.fake(tab);
    assert!(!fake.visible.get() && !fake.parked.get());
    *fake.page_tool.borrow_mut() = Some(json!({"done": false}));
    let answer = Rc::new(RefCell::new(None));
    let slot = answer.clone();
    cx.update(|cx| {
        cx.spawn(async move |cx| {
            let args = json!({"tab": tab, "name": "q7xk2mvp", "input": {}});
            *slot.borrow_mut() = Some(browser::call_page_tool(&args, None, cx).await);
        })
        .detach();
    });
    let advance = |cx: &mut TestAppContext| {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    };
    cx.run_until_parked();
    assert!(fake.parked.get());
    for _ in 0..60 {
        advance(cx);
    }
    assert!(answer.borrow().is_some(), "running");
    assert!(fake.parked.get());
    assert_eq!(terms(cx, |t| t.active), Some(front));
    *fake.page_tool.borrow_mut() = Some(json!({"done": true, "result": "null"}));
    advance(cx);
    advance(cx);
    assert!(!fake.visible.get() && !fake.parked.get());
}

#[gpui_kit::test]
fn a_tab_never_shown_reloads_without_coming_to_the_front(cx: &mut TestAppContext) {
    let (world, _window, _view) = start_with_chat(cx);
    let mut reveal = false;
    let (tab, back, reloaded) = cx.update(|cx| {
        let args = json!({"action": "open", "url": "https://ij8nrifm.example/a"});
        let opened = browser::run_tool(&args, &mut reveal, cx).unwrap();
        let tab = opened["tab"].as_u64().unwrap();
        let back = browser::run_tool(&json!({"action": "back", "tab": tab}), &mut reveal, cx);
        let reload = json!({"action": "reload", "tab": tab});
        (tab, back, browser::run_tool(&reload, &mut reveal, cx))
    });
    cx.run_until_parked();
    assert_eq!(
        back.unwrap_err(),
        format!("タブ {tab} には戻る先がありません")
    );
    reloaded.unwrap();
    assert!(!world.fake(tab).visible.get());
    assert_eq!(terms(cx, |t| t.active), None);
    assert!(!reveal);
}

fn item_menu(cx: &mut TestAppContext, window: AnyWindowHandle, at: usize, label: &str) {
    ui(cx, window, |window, cx| {
        window.click_with_options(
            ("download", at),
            ClickOptions::new().with_button(MouseButton::Right),
            cx,
        )
    });
    pick(cx, window, label);
}

#[gpui_kit::test]
fn several_downloads_finish_in_any_order_and_each_opens_its_own_file(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(downloads::DownloadDir(dir.path().to_owned())));
    let url = |name: &str| format!("https://ij8nrifm.example/{name}.zip");
    let path = |name: &str| dir.path().join(format!("{name}.zip"));
    let finish = |world: &World, name: &str, ok: bool| {
        if ok {
            std::fs::write(path(name), name).unwrap();
        }
        world.send(
            tab,
            Event::Download(Note::Finished {
                url: url(name),
                path: ok.then(|| path(name)),
                ok,
            }),
        );
    };
    for name in ["q7xk2mvp", "w3nq8tdz", "h6pv9sne"] {
        download(&world, tab, &url(name), &path(name), None);
    }
    finish(&world, "w3nq8tdz", true);
    cx.run_until_parked();
    let states = |cx: &mut TestAppContext| -> Vec<(String, bool)> {
        items(cx).iter().map(|i| (i.name(), i.running())).collect()
    };
    assert_eq!(
        states(cx),
        [
            ("h6pv9sne.zip".to_owned(), true),
            ("w3nq8tdz.zip".to_owned(), false),
            ("q7xk2mvp.zip".to_owned(), true),
        ]
    );
    finish(&world, "h6pv9sne", false);
    finish(&world, "q7xk2mvp", true);
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| downloads::shared(cx).read(cx).activity()),
        None
    );
    assert_eq!(cx.update(|cx| downloads::shared(cx).read(cx).unseen()), 3);
    assert!(matches!(
        items(cx)[0].state,
        downloads::State::Failed { .. }
    ));
    assert_eq!(items(cx)[1].state, downloads::State::Done);
    assert_eq!(items(cx)[2].state, downloads::State::Done);
    assert!(visible(cx, window, "open-downloads-count"));

    click(cx, window, "open-downloads");
    assert_eq!(cx.update(|cx| downloads::shared(cx).read(cx).unseen()), 0);
    assert!(!found(cx, window, "open-downloads-count"));
    item_menu(cx, window, 2, "開く");
    item_menu(cx, window, 1, "開く");
    assert_eq!(cx.opened_paths(), [path("q7xk2mvp"), path("w3nq8tdz")]);
    item_menu(cx, window, 0, "開く");
    assert_eq!(cx.opened_paths().len(), 2);
    press(cx, window, "escape");

    ui(cx, window, |window, cx| {
        let away = window.find("browser-url").bounds().center();
        window.pointer_move(away, None, cx);
        window.pointer_down(away, MouseButton::Left, cx);
        window.pointer_up(away, MouseButton::Left, cx);
    });
    assert!(!found(cx, window, "downloads"));
    click(cx, window, "open-downloads");
    for at in 0..3usize {
        assert!(visible(cx, window, ("download", at)));
    }
    click(cx, window, "downloads-folder");
    assert_eq!(cx.opened_paths().last(), Some(&dir.path().to_owned()));

    click(cx, window, "downloads-clear");
    assert!(items(cx).is_empty());
    assert!(path("q7xk2mvp").is_file() && path("w3nq8tdz").is_file());
    click(cx, window, "downloads-close");
    assert!(!found(cx, window, "open-downloads"));

    download(&world, tab, &url("m2vx8rjd"), &path("m2vx8rjd"), None);
    cx.run_until_parked();
    assert!(visible(cx, window, "open-downloads-count"));
    click(cx, window, "open-downloads");
    finish(&world, "m2vx8rjd", true);
    cx.run_until_parked();
    ui(cx, window, |_, _| {});
    assert_eq!(items(cx).len(), 1);
    assert_eq!(items(cx)[0].state, downloads::State::Done);
    assert!(visible(cx, window, ("download", 0usize)));
    item_menu(cx, window, 0, "開く");
    assert_eq!(cx.opened_paths().last(), Some(&path("m2vx8rjd")));
}

#[gpui_kit::test]
fn downloads_waiting_for_a_place_are_answered_one_at_a_time(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    let url = |name: &str| format!("https://ij8nrifm.example/{name}.zip");
    let path = |name: &str| dir.path().join(format!("{name}.zip"));
    let names = ["q7xk2mvp", "w3nq8tdz"];
    for name in names {
        world.send(
            tab,
            Event::Download(Note::Started {
                url: url(name),
                path: path(name),
                ask: true,
            }),
        );
    }
    cx.run_until_parked();
    assert!(items(cx).iter().all(|i| i.waiting));
    for name in names {
        std::fs::write(path(name), name).unwrap();
        world.send(
            tab,
            Event::Download(Note::Finished {
                url: url(name),
                path: Some(path(name)),
                ok: true,
            }),
        );
    }
    cx.run_until_parked();
    assert!(items(cx).iter().all(|i| i.running()));

    let chosen = dir.path().join("h6pv9sne.zip");
    choose_path(cx, Some(chosen.clone()));
    let now = items(cx);
    assert!(now[0].running() && now[0].waiting);
    assert_eq!(now[1].state, downloads::State::Done);
    assert_eq!(now[1].path, chosen);
    assert_eq!(std::fs::read_to_string(&chosen).unwrap(), "q7xk2mvp");
    assert!(!path("q7xk2mvp").exists());

    choose_path(cx, None);
    let now = items(cx);
    assert_eq!(now[0].state, downloads::State::Done);
    assert_eq!(now[0].path, path("w3nq8tdz"));
    assert_eq!(
        std::fs::read_to_string(path("w3nq8tdz")).unwrap(),
        "w3nq8tdz"
    );
    assert!(!cx.did_prompt_for_new_path());
    assert!(visible(cx, window, "open-downloads"));
}

#[gpui_kit::test]
fn closed_tabs_come_back_one_at_a_time_from_the_last_one_closed(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    open_shell(cx, window);
    let url = |name: &str| format!("https://ij8nrifm.example/{name}");
    let tabs: Vec<u64> = ["q7xk2mvp", "w3nq8tdz", "h6pv9sne", "m2vx8rjd"]
        .iter()
        .map(|name| open_page(cx, window, &url(name)))
        .collect();
    for at in [1, 3, 0] {
        cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(tabs[at]), cx)));
        ui(cx, window, |_, _| {});
        click(cx, window, ("term-close", tabs[at] as usize));
    }
    assert_eq!(terms(cx, |t| t.order()), [tabs[2]]);
    cx.update(|cx| term::shared(cx).update(cx, |t, cx| t.activate(Some(tabs[2]), cx)));
    ui(cx, window, |_, _| {});

    let mut active = tabs[2];
    let mut back = Vec::new();
    for _ in 0..4 {
        press_in_page(
            cx,
            &world,
            window,
            active,
            key("ctrl-shift-t", "cmd-shift-t"),
        );
        let (id, url) =
            terms(cx, |t| t.active_page().map(|p| (p.id, p.url.clone()))).expect("吾輩は猫である");
        active = id;
        back.push(url);
    }
    assert_eq!(
        back,
        [
            url("q7xk2mvp"),
            url("m2vx8rjd"),
            url("w3nq8tdz"),
            url("w3nq8tdz")
        ]
    );
    assert_eq!(terms(cx, |t| t.pages.len()), 4);
}

#[gpui_kit::test]
fn a_search_from_the_url_bar_goes_back_and_forward(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, _view) = open(cx);
    open_shell(cx, window);
    add_tab(cx, window, "ブラウザ");
    let tab = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    let search = "https://www.google.com/search?q=q7xk2mvp+w3nq8tdz";
    let page = "https://ij8nrifm.example/h6pv9sne";
    let loaded = |url: &str| Event::Load {
        done: true,
        url: url.into(),
    };
    input_and_press(cx, window, "q7xk2mvp w3nq8tdz", "enter");
    let fake = world.fake(tab);
    assert!(fake.calls.borrow().contains(&format!("load {search}")));
    world.send(tab, loaded(search));
    ui(cx, window, |_, _| {});

    click(cx, window, "browser-url");
    input_and_press(cx, window, page, "enter");
    assert!(fake.calls.borrow().contains(&format!("load {page}")));
    fake.history.set((true, false));
    world.send(tab, loaded(page));
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), page);

    click(cx, window, "browser-back");
    fake.history.set((false, true));
    move_page(&world, tab, search, loaded(search));
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), search);
    click(cx, window, "browser-forward");
    fake.history.set((true, false));
    move_page(&world, tab, page, loaded(page));
    ui(cx, window, |_, _| {});
    assert_eq!(bar(cx, window), page);
    let calls = fake.calls.borrow().clone();
    let steps: Vec<&String> = calls
        .iter()
        .filter(|c| ["back", "forward"].contains(&c.as_str()))
        .collect();
    assert_eq!(steps, ["back", "forward"], "{calls:?}");
}

static SHOWN_IN_FOLDER: Mutex<Vec<std::path::PathBuf>> = Mutex::new(Vec::new());

fn record_shown_in_folder(cx: &TestAppContext) {
    cx.update(|cx| {
        cx.set_global(malakt_mahoz::path_chip::PathOs {
            reveal: |path| {
                SHOWN_IN_FOLDER.lock().unwrap().push(path.to_owned());
                match path.extension().is_some_and(|e| e == "bad") {
                    true => Err("q7xk2mvp".into()),
                    false => Ok(()),
                }
            },
            open: |path, cx| cx.open_with_system(path),
        })
    });
}

fn shown_in_folder(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let shown = SHOWN_IN_FOLDER.lock().unwrap();
    shown
        .iter()
        .filter(|p| p.starts_with(dir))
        .cloned()
        .collect()
}

#[gpui_kit::test]
fn a_download_is_shown_in_its_folder_from_the_row_the_button_and_the_menu(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    record_shown_in_folder(cx);
    let tab = open_page(cx, window, "https://ij8nrifm.example/files");
    let dir = tempfile::tempdir().unwrap();
    let good = dir.path().join("q7xk2mvp.zip");
    let bad = dir.path().join("w3nq8tdz.bad");
    for (name, path) in [("q7xk2mvp", &good), ("w3nq8tdz", &bad)] {
        let url = format!("https://ij8nrifm.example/{name}");
        download(&world, tab, &url, path, Some(true));
    }
    cx.run_until_parked();
    click(cx, window, "open-downloads");

    click(cx, window, ("download", 1usize));
    ui(cx, window, |window, cx| {
        window.hover(("download", 1usize), cx)
    });
    click(cx, window, ("download-reveal", 1usize));
    item_menu(cx, window, 1, "フォルダで表示");
    assert_eq!(
        shown_in_folder(dir.path()),
        [good.clone(), good.clone(), good.clone()]
    );
    assert!(!found(cx, window, "downloads-error"));

    click(cx, window, ("download", 0usize));
    assert_eq!(shown_in_folder(dir.path()).last(), Some(&bad));
    assert!(visible(cx, window, "downloads-error"));
    click(cx, window, ("download", 1usize));
    assert!(!found(cx, window, "downloads-error"));
}

#[gpui_kit::test]
fn a_download_of_another_process_window_opens_and_shows_in_its_folder(
    a: &mut TestAppContext,
    b: &mut TestAppContext,
) {
    let _main = start(a, Store::open_in_memory().unwrap());
    let (_main_window, _) = open(a);
    let (child, window, _view) = start_child(a, b);
    record_shown_in_folder(a);
    let tab = page_in_child(a, b, window, "q7zt3wkp.example/f");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m2vx8rjd.zip");
    download(
        &child,
        tab,
        "https://q7zt3wkp.example/m2vx8rjd.zip",
        &path,
        Some(true),
    );
    ui_in(a, b, window, |_, _| {});
    ui_in(a, b, window, |window, cx| {
        window.click("open-downloads", cx)
    });
    for label in ["開く", "フォルダで表示"] {
        ui_in(a, b, window, |window, cx| {
            window.click_with_options(
                ("download", 0usize),
                ClickOptions::new().with_button(MouseButton::Right),
                cx,
            )
        });
        ui_in(a, b, window, |window, cx| {
            click_menu_item(window, label, cx)
        });
    }
    assert_eq!(a.opened_paths(), std::slice::from_ref(&path));
    assert_eq!(shown_in_folder(dir.path()), [path]);
}

#[gpui_kit::test]
fn a_page_that_never_finishes_loading_can_be_stopped_and_left(cx: &mut TestAppContext) {
    let (world, window, _view) = start_with_chat(cx);
    let url = "https://ij8nrifm.example/q7xk2mvp";
    let tab = open_page(cx, window, url);
    world.send(
        tab,
        Event::Load {
            done: false,
            url: url.into(),
        },
    );
    ui(cx, window, |_, _| {});
    assert!(!found(cx, window, "browser-reload"));
    click(cx, window, "browser-stop");
    assert!(!terms(cx, |t| t.page(tab).unwrap().loading));
    assert!(visible(cx, window, "browser-reload"));
    click(cx, window, "browser-url");
    input_and_press(cx, window, "ij8nrifm.example/w3nq8tdz", "enter");
    assert!(world
        .fake(tab)
        .calls
        .borrow()
        .contains(&"load https://ij8nrifm.example/w3nq8tdz".to_owned()));
}

#[gpui_kit::test]
fn a_pdf_that_is_never_finished_fails_and_the_next_one_is_saved(cx: &mut TestAppContext) {
    let (world, window, tab, fake, dir) = pdf_page(cx);
    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    input_and_press(cx, window, "q7xk2mvp", "enter");
    assert!(items(cx)[0].running());
    let unanswered = fake.pdf.borrow_mut().take().expect("吾輩は猫である");
    cx.executor().advance_clock(browser::PDF_WAIT);
    cx.run_until_parked();
    assert!(matches!(
        items(cx)[0].state,
        downloads::State::Failed { .. }
    ));
    unanswered(Ok(()));
    cx.run_until_parked();
    assert!(matches!(
        items(cx)[0].state,
        downloads::State::Failed { .. }
    ));

    press_in_page(cx, &world, window, tab, key("ctrl-p", "cmd-p"));
    input_and_press(cx, window, "w3nq8tdz", "enter");
    let saved = dir.path().join("w3nq8tdz.pdf");
    assert_eq!(last_pdf(&fake), format!("pdf {}", saved.display()));
    let done = fake.pdf.borrow_mut().take().expect("吾輩は猫である");
    write_pdf(&saved, 1, true);
    done(Ok(()));
    cx.run_until_parked();
    assert_eq!(items(cx)[0].state, downloads::State::Done);
}

#[gpui_kit::test]
fn a_bot_is_answered_when_the_page_never_returns_its_text(cx: &mut TestAppContext) {
    let (world, window, _view, pane) = start_chat(cx);
    world.call(
        "browser",
        json!({"action": "open", "url": "https://ij8nrifm.example/doc"}),
        "とそれは書",
    );
    say(cx, window, &pane, "人間中で一番");
    let opened: Value = serde_json::from_str(&world.last_result().0).unwrap();
    let tab = opened["tab"].as_u64().expect("タブが開く");
    world.fake(tab).hold_read.set(true);
    world.call("read_browser", json!({"tab": tab}), "という考も");
    ui(cx, window, |window, cx| {
        pane.update(cx, |pane, cx| pane.focus_input(window, cx));
        window.input("名前はまだ無い", cx);
        window.click("ai-send", cx);
    });
    for _ in 0..200 {
        cx.run_until_parked();
        if !cx.update(|cx| ai::shared(cx).read(cx).busy) {
            break;
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(5));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(!cx.update(|cx| ai::shared(cx).read(cx).busy));
    assert!(world.fake(tab).held_read.borrow().is_some());
    assert!(world.last_result().1);
}

#[gpui_kit::test]
fn a_typed_url_and_a_reopened_tab_keep_their_order_after_a_restart(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite3");
    let world = start(cx, Store::open(&path).unwrap());
    let (window, _view) = open(cx);
    open_shell(cx, window);
    add_tab(cx, window, "ブラウザ");
    input_and_press(cx, window, "ij8nrifm.example/a", "enter");
    add_tab(cx, window, "ブラウザ");
    input_and_press(cx, window, "ij8nrifm.example/b", "enter");
    let second = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    let first = terms(cx, |t| t.pages[0].id);
    click(cx, window, ("term-close", second as usize));
    assert_eq!(
        terms(cx, |t| t
            .pages
            .iter()
            .map(|p| p.url.clone())
            .collect::<Vec<_>>()),
        ["https://ij8nrifm.example/a"]
    );
    press_in_page(
        cx,
        &world,
        window,
        first,
        key("ctrl-shift-t", "cmd-shift-t"),
    );
    let before = terms(cx, |t| {
        t.pages.iter().map(|p| p.url.clone()).collect::<Vec<_>>()
    });
    assert_eq!(
        before,
        ["https://ij8nrifm.example/a", "https://ij8nrifm.example/b"]
    );

    let mut again = cx.new_app();
    std::mem::forget(again.clone());
    let _again = start(&mut again, Store::open(&path).unwrap());
    let after = terms(&mut again, |t| {
        t.pages.iter().map(|p| p.url.clone()).collect::<Vec<_>>()
    });
    assert_eq!(after, before);
}

#[gpui_kit::test]
fn a_find_stays_with_the_tab_it_was_typed_in_after_switching_away_and_back(
    cx: &mut TestAppContext,
) {
    let (world, window, _view) = start_with_chat(cx);
    let first = open_page(cx, window, "https://ij8nrifm.example/a");
    let second = open_page(cx, window, "https://ij8nrifm.example/b");
    click(cx, window, ("browser-tab", first as usize));
    ui(cx, window, |_, _| {});
    press_in_page(cx, &world, window, first, key("ctrl-f", "cmd-f"));
    input(cx, window, "書生");
    press(cx, window, "enter");
    assert!(world
        .fake(first)
        .calls
        .borrow()
        .iter()
        .any(|c| c == "find 書生 from top"));

    click(cx, window, ("browser-tab", second as usize));
    ui(cx, window, |_, _| {});
    click(cx, window, ("browser-tab", first as usize));
    ui(cx, window, |_, _| {});
    press(cx, window, "enter");
    assert!(visible(cx, window, "browser-find"));
    assert!(world
        .fake(first)
        .calls
        .borrow()
        .iter()
        .any(|c| c == "find 書生 next"));
    assert!(!world
        .fake(second)
        .calls
        .borrow()
        .iter()
        .any(|c| c.starts_with("find")));
}

#[gpui_kit::test]
fn tabs_zoom_and_the_active_tab_come_back_unchanged_after_a_lock_and_an_unlock(
    cx: &mut TestAppContext,
) {
    let (world, window, _view) = start_with_chat(cx);
    let first = open_page(cx, window, "https://ij8nrifm.example/a");
    world.send(first, Event::Zoom(Zoom::In));
    ui(cx, window, |_, _| {});
    let second = open_page(cx, window, "https://ij8nrifm.example/b");
    world.send(second, Event::Zoom(Zoom::In));
    world.send(second, Event::Zoom(Zoom::In));
    ui(cx, window, |_, _| {});
    click(cx, window, ("browser-tab", first as usize));
    ui(cx, window, |_, _| {});
    let zoom_first = terms(cx, |t| t.page(first).unwrap().zoom);
    let zoom_second = terms(cx, |t| t.page(second).unwrap().zoom);
    assert_eq!(zoom_first, 1.1);
    assert!(zoom_second > zoom_first);

    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            db.unlocked = false;
            cx.notify();
        })
    });
    ui(cx, window, |_, _| {});
    cx.update(|cx| {
        malakt_mahoz::db::shared(cx).update(cx, |db, cx| {
            db.unlocked = true;
            cx.notify();
        })
    });
    ui(cx, window, |_, _| {});

    assert_eq!(terms(cx, |t| t.pages.len()), 2);
    assert_eq!(terms(cx, |t| t.active_page().map(|p| p.id)), Some(first));
    assert_eq!(terms(cx, |t| t.page(first).unwrap().zoom), zoom_first);
    assert_eq!(terms(cx, |t| t.page(second).unwrap().zoom), zoom_second);
    assert_eq!(
        saved_tabs(cx).as_deref(),
        Some(r#"["https://ij8nrifm.example/a","https://ij8nrifm.example/b"]"#)
    );
}

#[gpui_kit::test]
fn a_closed_task_page_reopens_with_its_own_task_beside_it(cx: &mut TestAppContext) {
    let world = start(cx, Store::open_in_memory().unwrap());
    let (window, view) = open(cx);
    open_shell(cx, window);
    let first_task = task_with_url(cx, "q7xk2mvp", "https://ij8nrifm.example/1");
    let second_task = task_with_url(cx, "w3nq8tdz", "https://ij8nrifm.example/2");
    open_task(cx, window, &view, &first_task);
    click(cx, window, ("task-url", 0usize));
    let first = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    open_task(cx, window, &view, &second_task);
    click(cx, window, ("task-url", 0usize));
    let second = terms(cx, |t| t.active_page().map(|p| p.id)).expect("タブが開く");
    assert_eq!(
        terms(cx, |t| t.page(second).unwrap().task.clone()),
        Some(second_task.clone())
    );

    click(cx, window, ("term-close", second as usize));
    assert_eq!(terms(cx, |t| t.pages.len()), 1);
    press_in_page(
        cx,
        &world,
        window,
        first,
        key("ctrl-shift-t", "cmd-shift-t"),
    );

    let reopened = terms(cx, |t| {
        t.active_page().map(|p| (p.url.clone(), p.task.clone()))
    });
    assert_eq!(
        reopened,
        Some((
            "https://ij8nrifm.example/2".to_owned(),
            Some(second_task.clone())
        ))
    );
    assert_eq!(terms(cx, |t| t.pages.len()), 2);
    assert_eq!(
        terms(cx, |t| t.page(first).unwrap().task.clone()),
        Some(first_task.clone())
    );
}
