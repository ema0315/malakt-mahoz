//! 別のプロセスのウィンドウに置いたページ。
//!
//! ページの部品（OS のブラウザの部品）は、ページを見せているウィンドウのプロセスに置く。
//! 子のウィンドウがページを見せると、子が部品を作って親に知らせ（[`Cmd::Hosted`]）、
//! 親はそのページの部品を [`RemoteEngine`] にする。親（AI のツール、ほかのウィンドウの操作）が
//! ページを動かすと、[`Op`] にして子へ送り、子が自分の部品で動かして、答えを返す
//! （[`Cmd::EngineDone`]）。ページからの知らせ（読み込み、題名など）は、子が親へ回す
//! （[`Cmd::PageNote`]）。
//!
//! 親のウィンドウがそのページを見せると、ほかのウィンドウへ移すときと同じく部品を作り直し、
//! 子の部品は捨ててもらう（[`RemoteEngine`] を捨てると、子に知らせる）。
//!
//! [`Cmd::Hosted`]: crate::term::mirror::Cmd::Hosted
//! [`Cmd::EngineDone`]: crate::term::mirror::Cmd::EngineDone
//! [`Cmd::PageNote`]: crate::term::mirror::Cmd::PageNote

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

/// 子の部品で動かす操作。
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

/// 答えを待っている操作の、答えを渡す先。
enum Done {
    Text(Box<dyn Fn(String) + Send + 'static>),
    Found(Box<dyn Fn(bool) + Send + 'static>),
    Pdf(PdfDone),
}

/// 子に頼んで答えを待っている操作（親）。子が終わったら、待っているものを捨てる
/// （渡す先を捨てると、待っている側には届かなかったことが分かる）。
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

    /// 子から届いた答えを渡す。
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

    /// 終わった子に頼んでいたものを捨てる。
    pub(crate) fn forget_child(&self, child: u64) {
        self.waiting
            .lock()
            .unwrap()
            .retain(|_, (from, _)| *from != child);
    }
}

/// 子が見ているページの場所と、戻れるか・進めるか。子からの知らせのたびに新しくする。
#[derive(Default)]
pub(crate) struct Seen {
    pub url: Option<String>,
    pub history: (bool, bool),
}

/// 子のプロセスのウィンドウに置いたページの部品を、親から動かす口。
pub(crate) struct RemoteEngine {
    child: u64,
    page: u64,
    /// 子が部品を作った回。捨ててと頼むときに添えて、そのあとに作り直した部品を捨てさせない。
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
            Err("ページを開いているウィンドウが閉じられました".to_owned())
        }
    }
}

impl Drop for RemoteEngine {
    fn drop(&mut self) {
        // 子のウィンドウが先に閉じていれば、知らせる先もない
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
    // 置く・見せる・キーの入力先は、ページを見せている子のウィンドウが決める
    fn place(&self, _bounds: Bounds<Pixels>) -> Result<(), String> {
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
        // メニューの後ろに出す画像は、ページを見せている子のウィンドウが撮る
        Err("このページは別のウィンドウで開いています".to_owned())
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

/// 子で、親から頼まれた操作を自分の部品で動かす。答えは `parent` へ返す。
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

/// ページからの知らせのうち、親へ回すもの（ページの様子とタブの操作）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Note {
    Load { done: bool, url: String },
    Title { title: String },
    Moved,
    NewTab { url: String },
    Popup { url: String },
    WindowHint { hint: WindowHint },
    External { url: String },
    Focused,
    Data { from: String, asked: String },
    Download { note: crate::downloads::Note },
}

impl Note {
    /// 親へ回す知らせなら、その形にする。キー・拡大・マウス・画像は、ページを見せている
    /// ウィンドウ（子）で扱う。
    pub(crate) fn of(event: &Event) -> Option<Self> {
        Some(match event.clone() {
            Event::Load { done, url } => Self::Load { done, url },
            Event::Title(title) => Self::Title { title },
            Event::Moved => Self::Moved,
            Event::NewTab(url) => Self::NewTab { url },
            Event::Popup(url) => Self::Popup { url },
            Event::WindowHint(hint) => Self::WindowHint { hint },
            Event::External(url) => Self::External { url },
            Event::Focused => Self::Focused,
            Event::Data { from, asked } => Self::Data { from, asked },
            Event::Download(note) => Self::Download { note },
            Event::Pointer(_)
            | Event::Snapshot { .. }
            | Event::Zoom(_)
            | Event::Lock
            | Event::Key(_)
            | Event::Found { .. }
            | Event::PdfSaved { .. } => return None,
        })
    }

    pub(crate) fn event(self) -> Event {
        match self {
            Self::Load { done, url } => Event::Load { done, url },
            Self::Title { title } => Event::Title(title),
            Self::Moved => Event::Moved,
            Self::NewTab { url } => Event::NewTab(url),
            Self::Popup { url } => Event::Popup(url),
            Self::WindowHint { hint } => Event::WindowHint(hint),
            Self::External { url } => Event::External(url),
            Self::Focused => Event::Focused,
            Self::Data { from, asked } => Event::Data { from, asked },
            Self::Download { note } => Event::Download(note),
        }
    }
}
