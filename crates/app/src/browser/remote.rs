use malakt_words::say;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use gpui_kit::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{Engine, Event, PdfDone, Shot, WindowHint};
use crate::ipc::{Msg, Peer};
use crate::term::mirror::{Cmd, KEY};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    Load {
        url: String,
    },
    Back,
    Forward,
    Reload,
    Stop,
    Read {
        req: u64,
    },
    Eval {
        script: String,
        req: u64,
    },
    ClearData,
    Zoom {
        factor: f64,
    },
    PrintTitle {
        req: u64,
    },
    Print,
    SavePdf {
        path: PathBuf,
        setup: Box<crate::print_setup::PrintSetup>,
        pages: Option<Vec<u32>>,
        req: u64,
    },
    Find {
        query: String,
        backwards: bool,
        again: bool,
        req: u64,
    },
}

enum Done {
    Text(Box<dyn Fn(String) + Send + 'static>),
    Found(Box<dyn Fn(bool) + Send + 'static>),
    Pdf(PdfDone),
}

#[derive(Default)]
pub(crate) struct Calls {
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, (u64, Done)>>,
}

impl Calls {
    fn wait(&self, child: u64, done: Done) -> u64 {
        let req = self.next.fetch_add(1, Ordering::SeqCst) + 1;
        self.waiting.lock().unwrap().insert(req, (child, done));
        req
    }

    pub(crate) fn answer(&self, req: u64, value: Value) {
        let Some((_, done)) = self.waiting.lock().unwrap().remove(&req) else {
            return;
        };
        match done {
            Done::Text(done) => done(value.as_str().unwrap_or_default().to_owned()),
            Done::Found(done) => done(value.as_bool().unwrap_or(false)),
            Done::Pdf(done) => done(match value.get("err").and_then(Value::as_str) {
                Some(error) => Err(error.to_owned()),
                None => Ok(()),
            }),
        }
    }

    pub(crate) fn forget_child(&self, child: u64) {
        self.waiting
            .lock()
            .unwrap()
            .retain(|_, (from, _)| *from != child);
    }
}

#[derive(Default)]
pub(crate) struct Seen {
    pub url: Option<String>,
    pub history: (bool, bool),
}

pub(crate) struct RemoteEngine {
    child: u64,
    page: u64,
    gen: u64,
    peer: Peer,
    calls: Arc<Calls>,
    pub(crate) seen: Rc<RefCell<Seen>>,
}

impl RemoteEngine {
    pub(crate) fn new(child: u64, page: u64, gen: u64, peer: Peer, calls: Arc<Calls>) -> Self {
        Self {
            child,
            page,
            gen,
            peer,
            calls,
            seen: Default::default(),
        }
    }

    fn send(&self, op: Op) -> Result<(), String> {
        let op = serde_json::to_value(&op).map_err(|e| e.to_string())?;
        if self.peer.send(Msg::Event {
            key: KEY.to_owned(),
            event: json!({"page": self.page, "engine": op}),
        }) {
            Ok(())
        } else {
            Err(say!("ページを開いているウィンドウが閉じられました").to_owned())
        }
    }
}

impl Drop for RemoteEngine {
    fn drop(&mut self) {
        self.peer.send(Msg::Event {
            key: KEY.to_owned(),
            event: json!({"page": self.page, "release": self.gen}),
        });
    }
}

impl Engine for RemoteEngine {
    fn load(&self, url: &str) -> Result<(), String> {
        self.send(Op::Load {
            url: url.to_owned(),
        })
    }
    fn back(&self) -> Result<(), String> {
        self.send(Op::Back)
    }
    fn forward(&self) -> Result<(), String> {
        self.send(Op::Forward)
    }
    fn reload(&self) -> Result<(), String> {
        self.send(Op::Reload)
    }
    fn stop(&self) -> Result<(), String> {
        self.send(Op::Stop)
    }
    fn place(&self, _bounds: Bounds<Pixels>) -> Result<(), String> {
        Ok(())
    }
    fn round(&self, _corners: Corners<Pixels>) -> Result<(), String> {
        Ok(())
    }
    fn show(&self, _visible: bool) -> Result<(), String> {
        Ok(())
    }
    fn focus(&self) -> Result<(), String> {
        Ok(())
    }
    fn focus_parent(&self) -> Result<(), String> {
        Ok(())
    }
    fn move_into(&self, _window: &mut Window) -> Result<(), String> {
        Ok(())
    }
    fn url(&self) -> Option<String> {
        self.seen.borrow().url.clone()
    }
    fn history(&self) -> (bool, bool) {
        self.seen.borrow().history
    }
    fn read(&self, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String> {
        let req = self.calls.wait(self.child, Done::Text(done));
        self.send(Op::Read { req })
    }
    fn eval(&self, script: &str, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String> {
        let req = self.calls.wait(self.child, Done::Text(done));
        self.send(Op::Eval {
            script: script.to_owned(),
            req,
        })
    }
    fn clear_data(&self) -> Result<(), String> {
        self.send(Op::ClearData)
    }
    fn snapshot(&self, _done: Shot) -> Result<(), String> {
        Err(say!("このページは別のウィンドウで開いています").to_owned())
    }
    fn zoom(&self, factor: f64) -> Result<(), String> {
        self.send(Op::Zoom { factor })
    }
    fn print_title(&self, done: Box<dyn Fn(String) + Send + 'static>) -> Result<(), String> {
        let req = self.calls.wait(self.child, Done::Text(done));
        self.send(Op::PrintTitle { req })
    }
    fn print(&self) -> Result<(), String> {
        self.send(Op::Print)
    }
    fn save_pdf(
        &self,
        path: &std::path::Path,
        setup: &crate::print_setup::PrintSetup,
        pages: Option<&[u32]>,
        done: PdfDone,
    ) -> Result<(), String> {
        let req = self.calls.wait(self.child, Done::Pdf(done));
        self.send(Op::SavePdf {
            path: path.to_owned(),
            setup: Box::new(setup.clone()),
            pages: pages.map(<[u32]>::to_vec),
            req,
        })
    }
    fn find(
        &self,
        query: &str,
        backwards: bool,
        again: bool,
        done: Box<dyn Fn(bool) + Send + 'static>,
    ) -> Result<(), String> {
        let req = self.calls.wait(self.child, Done::Found(done));
        self.send(Op::Find {
            query: query.to_owned(),
            backwards,
            again,
            req,
        })
    }
}

pub(crate) fn run(engine: &Rc<dyn Engine>, op: Op, parent: Option<Peer>) -> Result<(), String> {
    let reply = move |req: u64, value: Value| {
        let Some(parent) = &parent else {
            return;
        };
        match serde_json::to_value(Cmd::EngineDone { req, value }) {
            Ok(cmd) => {
                parent.send(Msg::Call {
                    key: KEY.to_owned(),
                    cmd,
                });
            }
            Err(error) => eprintln!("ページの操作の答えを送れる形にできませんでした: {error}"),
        }
    };
    match op {
        Op::Load { url } => engine.load(&url),
        Op::Back => engine.back(),
        Op::Forward => engine.forward(),
        Op::Reload => engine.reload(),
        Op::Stop => engine.stop(),
        Op::Read { req } => engine.read(Box::new(move |text| reply(req, Value::String(text)))),
        Op::Eval { script, req } => engine.eval(
            &script,
            Box::new(move |text| reply(req, Value::String(text))),
        ),
        Op::ClearData => engine.clear_data(),
        Op::Zoom { factor } => engine.zoom(factor),
        Op::PrintTitle { req } => {
            engine.print_title(Box::new(move |text| reply(req, Value::String(text))))
        }
        Op::Print => engine.print(),
        Op::SavePdf {
            path,
            setup,
            pages,
            req,
        } => engine.save_pdf(
            &path,
            &setup,
            pages.as_deref(),
            Box::new(move |result| {
                reply(
                    req,
                    match result {
                        Ok(()) => json!({"ok": true}),
                        Err(error) => json!({"err": error}),
                    },
                )
            }),
        ),
        Op::Find {
            query,
            backwards,
            again,
            req,
        } => engine.find(
            &query,
            backwards,
            again,
            Box::new(move |found| reply(req, Value::Bool(found))),
        ),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Note {
    Load { done: bool, url: String },
    Title { title: String },
    Icon { url: String },
    Moved,
    NewTab { url: String },
    Closed,
    Popup { url: String },
    WindowHint { hint: WindowHint },
    External { url: String },
    FollowLink { url: String },
    LinkTab { url: Option<String> },
    Focused,
    Data { from: String, asked: String },
    Notice { title: String, body: String },
    Download { note: crate::downloads::Note },
}

impl Note {
    pub(crate) fn of(event: &Event) -> Option<Self> {
        Some(match event.clone() {
            Event::Load { done, url } => Self::Load { done, url },
            Event::Title(title) => Self::Title { title },
            Event::Icon(url) => Self::Icon { url },
            Event::Moved => Self::Moved,
            Event::NewTab(url) => Self::NewTab { url },
            Event::Closed => Self::Closed,
            Event::Popup(url) => Self::Popup { url },
            Event::WindowHint(hint) => Self::WindowHint { hint },
            Event::External(url) => Self::External { url },
            Event::FollowLink(url) => Self::FollowLink { url },
            Event::LinkTab(url) => Self::LinkTab { url },
            Event::Focused => Self::Focused,
            Event::Data { from, asked } => Self::Data { from, asked },
            Event::Notice { title, body } => Self::Notice { title, body },
            Event::Download(note) => Self::Download { note },
            Event::Pointer(_)
            | Event::Opened { .. }
            | Event::Snapshot { .. }
            | Event::Zoom(_)
            | Event::Lock
            | Event::Translate
            | Event::EditPage
            | Event::Key(_)
            | Event::Found { .. }
            | Event::PdfSaved { .. } => return None,
        })
    }

    pub(crate) fn event(self) -> Event {
        match self {
            Self::Load { done, url } => Event::Load { done, url },
            Self::Title { title } => Event::Title(title),
            Self::Icon { url } => Event::Icon(url),
            Self::Moved => Event::Moved,
            Self::NewTab { url } => Event::NewTab(url),
            Self::Closed => Event::Closed,
            Self::Popup { url } => Event::Popup(url),
            Self::WindowHint { hint } => Event::WindowHint(hint),
            Self::External { url } => Event::External(url),
            Self::FollowLink { url } => Event::FollowLink(url),
            Self::LinkTab { url } => Event::LinkTab(url),
            Self::Focused => Event::Focused,
            Self::Data { from, asked } => Event::Data { from, asked },
            Self::Notice { title, body } => Event::Notice { title, body },
            Self::Download { note } => Event::Download(note),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    use gpui_kit::Bounds;
    use serde_json::{json, Value};

    use super::{run, Calls, Note, Op, RemoteEngine};
    use crate::browser::{Engine, Event, WindowHint, Zoom};
    use crate::ipc::wire::{pair, Inbox};
    use crate::ipc::Msg;
    use crate::print_setup::PrintSetup;
    use crate::term::mirror::{Cmd, KEY};

    fn events(inbox: &Inbox) -> Vec<Value> {
        std::iter::from_fn(|| inbox.0.try_recv().ok())
            .filter_map(|msg| match msg {
                Msg::Event { key, event } if key == KEY => Some(event),
                _ => None,
            })
            .collect()
    }

    fn calls_back(inbox: &Inbox) -> Vec<Value> {
        std::iter::from_fn(|| inbox.0.try_recv().ok())
            .filter_map(|msg| match msg {
                Msg::Call { key, cmd } if key == KEY => Some(cmd),
                _ => None,
            })
            .collect()
    }

    #[::core::prelude::v1::test]
    fn page_operations_go_to_the_window_that_shows_the_page() {
        let ((peer, _back), (_other, inbox)) = pair();
        let engine = RemoteEngine::new(7, 3, 1, peer, Arc::new(Calls::default()));
        engine.forward().unwrap();
        engine.stop().unwrap();
        engine.clear_data().unwrap();
        engine.zoom(1.5).unwrap();
        engine.print().unwrap();
        engine.place(Bounds::default()).unwrap();
        engine.show(true).unwrap();
        engine.focus().unwrap();
        engine.focus_parent().unwrap();
        assert_eq!(
            engine.snapshot(Box::new(|_| {})),
            Err("このページは別のウィンドウで開いています".to_owned())
        );
        let sent = events(&inbox);
        assert!(sent.iter().all(|event| event["page"] == 3));
        let ops: Vec<Value> = sent.iter().map(|event| event["engine"].clone()).collect();
        assert_eq!(
            ops,
            [
                json!({"op": "forward"}),
                json!({"op": "stop"}),
                json!({"op": "clear_data"}),
                json!({"op": "zoom", "factor": 1.5}),
                json!({"op": "print"}),
            ]
        );
        drop(engine);
        assert_eq!(events(&inbox), [json!({"page": 3, "release": 1})]);
    }

    #[::core::prelude::v1::test]
    fn answers_from_the_other_window_reach_the_one_that_asked() {
        let ((peer, _back), (_other, inbox)) = pair();
        let calls = Arc::new(Calls::default());
        let engine = RemoteEngine::new(7, 3, 1, peer, calls.clone());
        let got = Arc::new(Mutex::new(Vec::<String>::new()));
        let keep = |got: &Arc<Mutex<Vec<String>>>| {
            let got = got.clone();
            move |text: String| got.lock().unwrap().push(text)
        };
        engine.eval("q7xk2mvp", Box::new(keep(&got))).unwrap();
        engine.print_title(Box::new(keep(&got))).unwrap();
        let found = got.clone();
        engine
            .find(
                "猫",
                false,
                true,
                Box::new(move |hit| found.lock().unwrap().push(hit.to_string())),
            )
            .unwrap();
        let saved = got.clone();
        engine
            .save_pdf(
                std::path::Path::new("/d/q7xk2mvp.pdf"),
                &PrintSetup::default(),
                Some(&[1, 2]),
                Box::new(move |result| saved.lock().unwrap().push(format!("{result:?}"))),
            )
            .unwrap();
        let reqs: Vec<u64> = events(&inbox)
            .iter()
            .map(|event| event["engine"]["req"].as_u64().unwrap())
            .collect();
        assert_eq!(reqs, [1, 2, 3, 4]);
        calls.answer(1, json!("ij8nrifm"));
        calls.answer(2, json!("吾輩は猫である"));
        calls.answer(3, json!(true));
        calls.answer(4, json!({"ok": true}));
        assert_eq!(
            *got.lock().unwrap(),
            ["ij8nrifm", "吾輩は猫である", "true", "Ok(())"]
        );
        engine.eval("q7xk2mvp", Box::new(keep(&got))).unwrap();
        calls.forget_child(7);
        calls.answer(5, json!("w3zt5bqd"));
        assert_eq!(got.lock().unwrap().len(), 4);
    }

    #[::core::prelude::v1::test]
    fn the_window_that_shows_the_page_sends_each_answer_back() {
        let ((peer, _back), (_other, inbox)) = pair();
        let ((parent, _up), (_owner, answers)) = pair();
        let calls = Arc::new(Calls::default());
        let engine: Rc<dyn Engine> = Rc::new(RemoteEngine::new(7, 3, 1, peer, calls.clone()));
        let ops = [
            Op::Read { req: 41 },
            Op::Eval {
                script: "q7xk2mvp".into(),
                req: 42,
            },
            Op::PrintTitle { req: 43 },
            Op::SavePdf {
                path: "/d/q7xk2mvp.pdf".into(),
                setup: Box::default(),
                pages: None,
                req: 44,
            },
            Op::Find {
                query: "猫".into(),
                backwards: true,
                again: false,
                req: 45,
            },
        ];
        for op in ops {
            run(&engine, op, Some(parent.clone())).unwrap();
        }
        assert_eq!(events(&inbox).len(), 5);
        calls.answer(1, json!("ij8nrifm"));
        calls.answer(2, json!("w3zt5bqd"));
        calls.answer(3, json!("吾輩は猫である"));
        calls.answer(4, json!({"ok": true}));
        calls.answer(5, json!(false));
        let done =
            |req: u64, value: Value| serde_json::to_value(Cmd::EngineDone { req, value }).unwrap();
        assert_eq!(
            calls_back(&answers),
            [
                done(41, json!("ij8nrifm")),
                done(42, json!("w3zt5bqd")),
                done(43, json!("吾輩は猫である")),
                done(44, json!({"ok": true})),
                done(45, json!(false)),
            ]
        );
    }

    fn through_json(event: Event) -> Option<Event> {
        let note = Note::of(&event)?;
        let text = serde_json::to_string(&note).unwrap();
        Some(serde_json::from_str::<Note>(&text).unwrap().event())
    }

    #[test]
    fn page_events_reach_the_other_window_unchanged() {
        let url = "https://ij8nrifm.example/q7xk2mvp".to_owned();
        for event in [
            Event::Load {
                done: true,
                url: url.clone(),
            },
            Event::Title("吾輩は猫である".into()),
            Event::Moved,
            Event::NewTab(url.clone()),
            Event::Popup(url.clone()),
            Event::WindowHint(WindowHint::Menu(Some(url.clone()))),
            Event::External(url.clone()),
            Event::FollowLink(url.clone()),
            Event::LinkTab(Some(url.clone())),
            Event::LinkTab(None),
            Event::Focused,
            Event::Data {
                from: url.clone(),
                asked: "q7xk2mvp".into(),
            },
            Event::Notice {
                title: "w8dz".into(),
                body: "c6ni".into(),
            },
            Event::Download(crate::downloads::Note::Progress {
                url: url.clone(),
                received: 10,
                total: Some(20),
            }),
        ] {
            assert_eq!(through_json(event.clone()), Some(event));
        }
    }

    #[test]
    fn events_of_this_window_stay_here() {
        for event in [
            Event::Pointer(true),
            Event::Zoom(Zoom::In),
            Event::Lock,
            Event::Key("ctrl-r".into()),
            Event::Found {
                turn: 1,
                found: true,
            },
        ] {
            assert_eq!(Note::of(&event), None);
        }
    }
}
