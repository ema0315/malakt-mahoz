pub mod host;
pub mod queue;
pub mod wire;

use malakt_words::say;
use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::*;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};

pub use wire::{Inbox, Msg, Peer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
pub struct WinRef {
    pub proc: u64,
    pub window: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
pub struct ViewRef {
    pub proc: u64,
    pub entity: u64,
}

pub fn here(cx: &App) -> u64 {
    cx.try_global::<Ipc>().map_or(0, |state| state.me)
}

pub fn win_ref(handle: AnyWindowHandle, cx: &App) -> WinRef {
    WinRef {
        proc: here(cx),
        window: handle.window_id().as_u64(),
    }
}

pub fn view_ref(entity: EntityId, cx: &App) -> ViewRef {
    ViewRef {
        proc: here(cx),
        entity: entity.as_u64(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
pub enum WinOp {
    Activate,
    Close,
    Tuck,
    Untuck,
}

pub fn window_op(r: WinRef, op: WinOp, cx: &mut App) -> bool {
    if r.proc == here(cx) {
        let Some(handle) = local_window(r, cx) else {
            return false;
        };
        let untuck = op == WinOp::Untuck && ipc(cx).tucked.remove(&r);
        let tucked = handle.update(cx, |_, window, _| match op {
            WinOp::Activate => {
                window.activate_window();
                false
            }
            WinOp::Close => {
                window.remove_window();
                false
            }
            WinOp::Tuck => {
                let open = !crate::is_minimized(window);
                if open {
                    window.minimize_window();
                }
                open
            }
            WinOp::Untuck => {
                if untuck {
                    window.activate_window();
                }
                false
            }
        });
        let Ok(tucked) = tucked else {
            return false;
        };
        if tucked {
            ipc(cx).tucked.insert(r);
        }
        return true;
    }
    if matches!(op, WinOp::Activate | WinOp::Untuck) {
        allow_foreground();
    }
    let ask = serde_json::json!({ "window": r, "op": op });
    let state = ipc(cx);
    if state.parent.is_some() {
        return state.remote_windows.contains(&r)
            && state
                .parent
                .as_ref()
                .is_some_and(|p| p.send(Msg::Window(ask)));
    }
    state.remote_windows.contains(&r)
        && state
            .children
            .iter()
            .find(|c| c.id == r.proc)
            .is_some_and(|c| c.peer.send(Msg::Ask(ask)))
}

pub fn allow_foreground() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

pub fn window_opened(handle: AnyWindowHandle, cx: &mut App) {
    if is_child(cx) {
        let opened = win_ref(handle, cx);
        tell_parent(serde_json::json!({ "opened": opened }), cx);
    } else {
        broadcast_windows(cx);
    }
}

pub fn watch_windows(cx: &mut App) {
    cx.on_window_closed(|cx, closed| {
        if is_child(cx) {
            let closed = WinRef {
                proc: here(cx),
                window: closed.as_u64(),
            };
            tell_parent(serde_json::json!({ "closed_window": closed }), cx);
        } else {
            broadcast_windows(cx);
        }
    })
    .detach();
}

pub fn remote_windows(cx: &App) -> Vec<WinRef> {
    cx.try_global::<Ipc>()
        .map(|state| state.remote_windows.iter().copied().collect())
        .unwrap_or_default()
}

fn run_window_op(ask: &Value, cx: &mut App) -> bool {
    let (Some(r), Some(op)) = (
        ask.get("window")
            .and_then(|v| serde_json::from_value::<WinRef>(v.clone()).ok()),
        ask.get("op")
            .and_then(|v| serde_json::from_value::<WinOp>(v.clone()).ok()),
    ) else {
        return false;
    };
    window_op(r, op, cx)
}

pub fn local_window(r: WinRef, cx: &App) -> Option<AnyWindowHandle> {
    (r.proc == here(cx))
        .then(|| {
            cx.windows()
                .into_iter()
                .find(|w| w.window_id().as_u64() == r.window)
        })
        .flatten()
}

pub trait Shared: Sized + 'static {
    type Cmd: Serialize + DeserializeOwned + 'static;

    fn shown(&self, only: Option<&HashSet<String>>, cx: &App) -> Map<String, Value>;

    fn take(&mut self, fields: Map<String, Value>, cx: &mut Context<Self>);

    fn lists(&self, _only: Option<&HashSet<String>>, _send: &mut Lists<'_>) {}

    fn run(&mut self, cmd: Self::Cmd, cx: &mut Context<Self>);

    fn take_event(&mut self, _event: Value, _cx: &mut Context<Self>) {}

    fn fell_behind(&mut self, _cx: &mut Context<Self>) {}
}

type Shown = Rc<dyn Fn(Option<&HashSet<String>>, &App) -> Option<Map<String, Value>>>;
type ShownLists = Rc<dyn Fn(Option<&HashSet<String>>, &mut Lists<'_>, &App)>;
type Run = Rc<dyn Fn(Value, &mut App) -> Result<(), String>>;
type Take = Rc<dyn Fn(Map<String, Value>, &mut App) -> bool>;
type TakeEvent = Rc<dyn Fn(Value, &mut App) -> bool>;
type FellBehind = Rc<dyn Fn(&mut App)>;
type Maker = Rc<dyn Fn(&str, &mut App) -> bool>;
type Handler = Rc<dyn Fn(Value, Option<u64>, &mut App)>;
type OnReady = Box<dyn FnOnce(&mut App)>;
type OnChildGone = Rc<dyn Fn(u64, &mut App)>;
type NoteHandler = Rc<dyn Fn(Value, u64, &mut App)>;

struct Owned {
    id: EntityId,
    entity: AnyWeakEntity,
    shown: Shown,
    lists: ShownLists,
    run: Run,
    last: Map<String, Value>,
    sent: SentLists,
    _subscriptions: Vec<Subscription>,
}

struct Mirror {
    take: Take,
    event: TakeEvent,
    fell_behind: FellBehind,
    held: Option<AnyEntity>,
}

struct Child {
    id: u64,
    peer: Peer,
}

#[derive(Default)]
struct Ipc {
    me: u64,
    owned: HashMap<String, Owned>,
    children: Vec<Child>,
    next_child: u64,
    parent: Option<Peer>,
    mirrors: HashMap<String, Mirror>,
    makers: Vec<(String, Maker)>,
    waiting: HashMap<String, Map<String, Value>>,
    waiting_events: HashMap<String, Vec<Value>>,
    dirty: HashMap<String, Option<HashSet<String>>>,
    flushing: bool,
    on_window: Option<Handler>,
    on_ask: Option<Handler>,
    ready: bool,
    remote_windows: HashSet<WinRef>,
    tucked: HashSet<WinRef>,
    on_ready: Vec<OnReady>,
    on_child_gone: Vec<OnChildGone>,
    calling: Option<u64>,
    notes: HashMap<String, NoteHandler>,
    listening: Vec<Task<()>>,
}

impl Global for Ipc {}

fn ipc(cx: &mut App) -> &mut Ipc {
    cx.default_global::<Ipc>()
}

pub fn is_child(cx: &App) -> bool {
    cx.try_global::<Ipc>()
        .is_some_and(|state| state.parent.is_some())
}

pub fn child_count(cx: &App) -> usize {
    cx.try_global::<Ipc>()
        .map_or(0, |state| state.children.len())
}

pub fn share<T: Shared>(key: impl Into<String>, entity: &Entity<T>, cx: &mut App) {
    let key = key.into();
    let weak = entity.downgrade();
    let shown: Shown = Rc::new({
        let weak = weak.clone();
        move |only: Option<&HashSet<String>>, cx: &App| {
            weak.upgrade().map(|e| e.read(cx).shown(only, cx))
        }
    });
    let lists: ShownLists = Rc::new({
        let weak = weak.clone();
        move |only: Option<&HashSet<String>>, send: &mut Lists<'_>, cx: &App| {
            if let Some(e) = weak.upgrade() {
                e.read(cx).lists(only, send);
            }
        }
    });
    let run: Run = Rc::new({
        let weak = weak.clone();
        move |cmd: Value, cx: &mut App| {
            let cmd: T::Cmd = serde_json::from_value(cmd).map_err(|e| e.to_string())?;
            weak.update(cx, |this, cx| this.run(cmd, cx))
                .map_err(|_| say!("操作する相手がもうありません").to_owned())
        }
    });
    let changed = cx.observe(entity, {
        let key = key.clone();
        move |_, cx| mark(&key, cx)
    });
    let id = entity.entity_id();
    let released = cx.observe_release(entity, {
        let key = key.clone();
        move |_, cx| {
            if ipc(cx).owned.get(&key).is_some_and(|owned| owned.id == id) {
                forget(&key, cx);
            }
        }
    });
    let owned = Owned {
        id,
        entity: entity.downgrade().into(),
        shown,
        lists,
        run,
        last: Map::new(),
        sent: SentLists::default(),
        _subscriptions: vec![changed, released],
    };
    ipc(cx).owned.insert(key.clone(), owned);
    mark(&key, cx);
}

pub fn owned<T: 'static>(key: &str, cx: &mut App) -> Option<Entity<T>> {
    ipc(cx)
        .owned
        .get(key)
        .and_then(|o| o.entity.upgrade())
        .and_then(|e| e.downcast::<T>().ok())
}

pub fn forget(key: &str, cx: &mut App) {
    let state = ipc(cx);
    if state.owned.remove(key).is_some() {
        state.dirty.remove(key);
        for child in &state.children {
            child.peer.send(Msg::Gone {
                key: key.to_owned(),
            });
        }
    }
}

pub fn send_event(key: &str, event: Value, cx: &mut App) {
    flush(cx);
    for child in &ipc(cx).children {
        child.peer.send(Msg::Event {
            key: key.to_owned(),
            event: event.clone(),
        });
    }
}

pub fn send_event_to(id: u64, key: &str, event: Value, cx: &mut App) -> bool {
    flush(cx);
    ipc(cx)
        .children
        .iter()
        .find(|child| child.id == id)
        .is_some_and(|child| {
            child.peer.send(Msg::Event {
                key: key.to_owned(),
                event,
            })
        })
}

pub fn caller(cx: &App) -> Option<u64> {
    cx.try_global::<Ipc>().and_then(|state| state.calling)
}

pub fn child_peer(id: u64, cx: &App) -> Option<Peer> {
    cx.try_global::<Ipc>()?
        .children
        .iter()
        .find(|child| child.id == id)
        .map(|child| child.peer.clone())
}

pub fn parent_peer(cx: &App) -> Option<Peer> {
    cx.try_global::<Ipc>()?.parent.clone()
}

pub fn mark(key: &str, cx: &mut App) {
    let state = ipc(cx);
    if state.children.is_empty() {
        return;
    }
    state.dirty.insert(key.to_owned(), None);
    schedule_flush(cx);
}

pub fn mark_fields(key: &str, fields: &[&str], cx: &mut App) {
    let state = ipc(cx);
    if state.children.is_empty() {
        return;
    }
    match state.dirty.entry(key.to_owned()) {
        std::collections::hash_map::Entry::Occupied(mut e) => {
            if let Some(names) = e.get_mut() {
                names.extend(fields.iter().map(|f| (*f).to_owned()));
            }
        }
        std::collections::hash_map::Entry::Vacant(e) => {
            e.insert(Some(fields.iter().map(|f| (*f).to_owned()).collect()));
        }
    }
    schedule_flush(cx);
}

fn schedule_flush(cx: &mut App) {
    let state = ipc(cx);
    if !state.flushing {
        state.flushing = true;
        cx.defer(|cx| {
            ipc(cx).flushing = false;
            flush(cx);
        });
    }
}

pub(crate) fn flush(cx: &mut App) {
    let dirty: Vec<(String, Option<HashSet<String>>)> = ipc(cx).dirty.drain().collect();
    for (key, only) in dirty {
        let Some((shown, lists)) = ipc(cx)
            .owned
            .get(&key)
            .map(|o| (o.shown.clone(), o.lists.clone()))
        else {
            continue;
        };
        let Some(now) = shown(only.as_ref(), cx) else {
            continue;
        };
        let Some(mut sent) = ipc(cx)
            .owned
            .get_mut(&key)
            .map(|o| std::mem::take(&mut o.sent))
        else {
            continue;
        };
        let mut changed = Map::new();
        lists(
            only.as_ref(),
            &mut Lists {
                sent: &mut sent,
                whole: false,
                out: &mut changed,
            },
            cx,
        );
        let state = ipc(cx);
        let Some(owned) = state.owned.get_mut(&key) else {
            continue;
        };
        owned.sent = sent;
        changed.extend(changed_fields(&owned.last, &now));
        if changed.is_empty() {
            continue;
        }
        owned.last.extend(now);
        for child in &state.children {
            child.peer.send(Msg::State {
                key: key.clone(),
                fields: changed.clone(),
            });
        }
    }
}

fn changed_fields(last: &Map<String, Value>, now: &Map<String, Value>) -> Map<String, Value> {
    now.iter()
        .filter(|(name, value)| last.get(*name) != Some(*value))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

#[derive(Default)]
struct SentLists(HashMap<&'static str, Box<dyn Any>>);

pub struct Lists<'a> {
    sent: &'a mut SentLists,
    whole: bool,
    out: &'a mut Map<String, Value>,
}

impl Lists<'_> {
    pub fn put<T>(&mut self, name: &'static str, now: &[T])
    where
        T: Clone + PartialEq + Serialize + 'static,
    {
        let before = self
            .sent
            .0
            .get_mut(name)
            .and_then(|list| list.downcast_mut::<Vec<T>>());
        let value = match before {
            Some(before) if !self.whole => {
                let was = before.len();
                let at = before.iter().zip(now).take_while(|(a, b)| a == b).count();
                if at == was && at == now.len() {
                    return;
                }
                serde_json::to_value(&now[at..]).map(|tail| {
                    before.truncate(at);
                    before.extend_from_slice(&now[at..]);
                    serde_json::json!({ "was": was, "at": at, "tail": tail })
                })
            }
            before => {
                let first = before.is_none();
                serde_json::to_value(now).inspect(|_| {
                    if first {
                        self.sent.0.insert(name, Box::new(now.to_vec()));
                    }
                })
            }
        };
        match value {
            Ok(value) => {
                self.out.insert(name.to_owned(), value);
            }
            Err(error) => eprintln!(
                "{}",
                say!(
                    "一覧「{name}」を別のウィンドウに送れる形にできませんでした: {error}",
                    name,
                    error
                )
            ),
        }
    }
}

fn whole(key: &str, cx: &mut App) -> Option<Map<String, Value>> {
    let (shown, lists) = ipc(cx)
        .owned
        .get(key)
        .map(|o| (o.shown.clone(), o.lists.clone()))?;
    let mut fields = shown(None, cx)?;
    let mut sent = std::mem::take(&mut ipc(cx).owned.get_mut(key)?.sent);
    if ipc(cx).children.is_empty() {
        sent = SentLists::default();
    }
    let mut all = Map::new();
    lists(
        None,
        &mut Lists {
            sent: &mut sent,
            whole: true,
            out: &mut all,
        },
        cx,
    );
    let owned = ipc(cx).owned.get_mut(key)?;
    owned.sent = sent;
    owned.last = fields.clone();
    fields.extend(all);
    Some(fields)
}

pub fn ask_again(key: &str, cx: &mut App) -> bool {
    ipc(cx).parent.as_ref().is_some_and(|p| {
        p.send(Msg::Resend {
            key: key.to_owned(),
        })
    })
}

pub fn take_list<T: DeserializeOwned>(list: &mut Vec<T>, value: Value) -> bool {
    match value {
        Value::Array(_) => match serde_json::from_value(value) {
            Ok(all) => {
                *list = all;
                true
            }
            Err(error) => {
                eprintln!(
                    "{}",
                    say!("別のウィンドウの一覧を読めませんでした: {error}", error)
                );
                false
            }
        },
        Value::Object(mut splice) => {
            let at = splice.get("at").and_then(Value::as_u64).unwrap_or(0) as usize;
            let was = splice.get("was").and_then(Value::as_u64);
            let tail = splice.remove("tail").unwrap_or(Value::Array(Vec::new()));
            match serde_json::from_value::<Vec<T>>(tail) {
                Ok(tail) if at <= list.len() && was.is_none_or(|was| was == list.len() as u64) => {
                    list.truncate(at);
                    list.extend(tail);
                    true
                }
                Ok(_) => {
                    eprintln!(
                        "{}",
                        say!("別のウィンドウの一覧の、変わった位置が合いません")
                    );
                    false
                }
                Err(error) => {
                    eprintln!(
                        "{}",
                        say!("別のウィンドウの一覧を読めませんでした: {error}", error)
                    );
                    false
                }
            }
        }
        _ => false,
    }
}

pub fn reserve_child_id(cx: &mut App) -> u64 {
    let state = ipc(cx);
    state.next_child += 1;
    state.next_child
}

pub fn add_child(peer: Peer, inbox: Inbox, cx: &mut App) -> u64 {
    let id = reserve_child_id(cx);
    add_child_as(id, peer, inbox, cx);
    id
}

pub fn add_child_as(id: u64, peer: Peer, inbox: Inbox, cx: &mut App) {
    flush(cx);
    let keys: Vec<String> = ipc(cx).owned.keys().cloned().collect();
    for key in keys {
        if let Some(fields) = whole(&key, cx) {
            peer.send(Msg::State { key, fields });
        }
    }
    peer.send(Msg::Ready);
    let state = ipc(cx);
    state.children.push(Child { id, peer });
    broadcast_windows(cx);
    let task = cx.spawn(async move |cx| {
        while let Ok(msg) = inbox.0.recv().await {
            cx.update(|cx| from_child(id, msg, cx));
        }
        cx.update(|cx| remove_child(id, cx));
    });
    ipc(cx).listening.push(task);
}

pub fn close(cx: &mut App) {
    let state = ipc(cx);
    state.children.clear();
    state.parent = None;
}

fn broadcast_windows(cx: &mut App) {
    let me = here(cx);
    let parent_windows: Vec<WinRef> = cx
        .windows()
        .into_iter()
        .map(|w| WinRef {
            proc: me,
            window: w.window_id().as_u64(),
        })
        .collect();
    let state = ipc(cx);
    let all: Vec<WinRef> = state
        .remote_windows
        .iter()
        .copied()
        .chain(parent_windows)
        .collect();
    for child in &state.children {
        child
            .peer
            .send(Msg::Ask(serde_json::json!({ "windows": all })));
    }
}

pub fn on_child_gone(f: impl Fn(u64, &mut App) + 'static, cx: &mut App) {
    ipc(cx).on_child_gone.push(Rc::new(f));
}

fn remove_child(id: u64, cx: &mut App) {
    let state = ipc(cx);
    state.children.retain(|c| c.id != id);
    state.remote_windows.retain(|w| w.proc != id);
    broadcast_windows(cx);
    for f in ipc(cx).on_child_gone.clone() {
        f(id, cx);
    }
    if let Some(handler) = ipc(cx).on_window.clone() {
        handler(serde_json::json!({ "closed": true }), Some(id), cx);
    }
}

fn from_child(id: u64, msg: Msg, cx: &mut App) {
    match msg {
        Msg::Call { key, cmd } => {
            let Some(run) = ipc(cx).owned.get(&key).map(|o| o.run.clone()) else {
                eprintln!(
                    "{}",
                    say!(
                        "別のウィンドウからの操作の相手（{key}）がもうありません",
                        key
                    )
                );
                return;
            };
            let before = ipc(cx).calling.replace(id);
            let ran = run(cmd, cx);
            ipc(cx).calling = before;
            if let Err(error) = ran {
                eprintln!(
                    "{}",
                    say!(
                        "別のウィンドウからの操作（{key}）を受け付けられませんでした: {error}",
                        key,
                        error
                    )
                );
            }
        }
        Msg::Resend { key } => {
            flush(cx);
            let Some(peer) = child_peer(id, cx) else {
                return;
            };
            if let Some(fields) = whole(&key, cx) {
                peer.send(Msg::State { key, fields });
            }
        }
        Msg::Window(note) => {
            if note.get("note").is_some() {
                route_note(note, cx);
                return;
            }
            if note.get("op").is_some() {
                run_window_op(&note, cx);
                return;
            }
            if let Some(r) = note
                .get("opened")
                .and_then(|v| serde_json::from_value::<WinRef>(v.clone()).ok())
            {
                ipc(cx).remote_windows.insert(r);
                broadcast_windows(cx);
            }
            if let Some(r) = note
                .get("closed_window")
                .and_then(|v| serde_json::from_value::<WinRef>(v.clone()).ok())
            {
                ipc(cx).remote_windows.remove(&r);
                broadcast_windows(cx);
            }
            if let Some(handler) = ipc(cx).on_window.clone() {
                handler(note, Some(id), cx);
            }
        }
        other => eprintln!(
            "{}",
            say!(
                "子のプロセスから、思わないメッセージが届きました: {other}",
                other = format!("{other:?}")
            )
        ),
    }
}

pub fn on_window(handler: impl Fn(Value, Option<u64>, &mut App) + 'static, cx: &mut App) {
    ipc(cx).on_window = Some(Rc::new(handler));
}

pub fn ask_child(id: u64, ask: Value, cx: &mut App) -> bool {
    ipc(cx)
        .children
        .iter()
        .find(|c| c.id == id)
        .is_some_and(|c| c.peer.send(Msg::Ask(ask)))
}

pub fn attach_parent(
    peer: Peer,
    inbox: Inbox,
    me: u64,
    on_gone: impl FnOnce(&mut App) + 'static,
    cx: &mut App,
) {
    let state = ipc(cx);
    state.parent = Some(peer);
    state.me = me;
    let task = cx.spawn(async move |cx| {
        while let Ok(msg) = inbox.0.recv().await {
            cx.update(|cx| from_parent(msg, cx));
        }
        cx.update(on_gone);
    });
    ipc(cx).listening.push(task);
}

pub fn when_ready(f: impl FnOnce(&mut App) + 'static, cx: &mut App) {
    if ipc(cx).ready {
        f(cx);
    } else {
        ipc(cx).on_ready.push(Box::new(f));
    }
}

pub fn on_ask(handler: impl Fn(Value, Option<u64>, &mut App) + 'static, cx: &mut App) {
    ipc(cx).on_ask = Some(Rc::new(handler));
}

pub fn send_note(to: Option<u64>, topic: &str, body: Value, cx: &mut App) -> bool {
    let from = here(cx);
    if to == Some(from) {
        return false;
    }
    route_note(
        serde_json::json!({ "note": topic, "to": to, "from": from, "body": body }),
        cx,
    )
}

pub fn on_note(topic: &str, handler: impl Fn(Value, u64, &mut App) + 'static, cx: &mut App) {
    ipc(cx).notes.insert(topic.to_owned(), Rc::new(handler));
}

fn route_note(note: Value, cx: &mut App) -> bool {
    let me = here(cx);
    let from = note.get("from").and_then(Value::as_u64).unwrap_or(0);
    let to = note.get("to").and_then(Value::as_u64);
    if let Some(parent) = ipc(cx).parent.clone() {
        return from == me && parent.send(Msg::Window(note));
    }
    let mut sent = false;
    for child in &ipc(cx).children {
        if child.id != from && to.is_none_or(|to| to == child.id) {
            sent |= child.peer.send(Msg::Ask(note.clone()));
        }
    }
    if from != me && to.is_none_or(|to| to == me) {
        dispatch_note(note, cx);
        sent = true;
    }
    sent
}

fn dispatch_note(note: Value, cx: &mut App) {
    let topic = note.get("note").and_then(Value::as_str).unwrap_or_default();
    let from = note.get("from").and_then(Value::as_u64).unwrap_or(0);
    let Some(handler) = ipc(cx).notes.get(topic).cloned() else {
        eprintln!(
            "{}",
            say!(
                "ほかのウィンドウから、受け取り手のない知らせが届きました: {topic}",
                topic
            )
        );
        return;
    };
    let body = note.get("body").cloned().unwrap_or(Value::Null);
    handler(body, from, cx);
}

pub fn tell_parent(note: Value, cx: &mut App) -> bool {
    ipc(cx)
        .parent
        .as_ref()
        .is_some_and(|p| p.send(Msg::Window(note)))
}

fn from_parent(msg: Msg, cx: &mut App) {
    match msg {
        Msg::State { key, fields } => take_state(key, fields, cx),
        Msg::Event { key, event } => {
            let mirror = ipc(cx).mirrors.get(&key).map(|m| m.event.clone());
            let taken = match mirror {
                Some(event_fn) => event_fn(event.clone(), cx),
                None => {
                    make(&key, cx) && {
                        let mirror = ipc(cx).mirrors.get(&key).map(|m| m.event.clone());
                        mirror.is_some_and(|f| f(event.clone(), cx))
                    }
                }
            };
            if !taken {
                ipc(cx).waiting_events.entry(key).or_default().push(event);
            }
        }
        Msg::Gone { key } => {
            ipc(cx).mirrors.remove(&key);
            ipc(cx).waiting.remove(&key);
            ipc(cx).waiting_events.remove(&key);
        }
        Msg::Stale { key } => {
            ask_again(&key, cx);
            let hook = ipc(cx).mirrors.get(&key).map(|m| m.fell_behind.clone());
            if let Some(hook) = hook {
                hook(cx);
            }
        }
        Msg::Ready => {
            let state = ipc(cx);
            state.ready = true;
            let ready = std::mem::take(&mut state.on_ready);
            for f in ready {
                f(cx);
            }
        }
        Msg::Ask(ask) => {
            if ask.get("note").is_some() {
                dispatch_note(ask, cx);
                return;
            }
            if ask.get("op").is_some() {
                run_window_op(&ask, cx);
                return;
            }
            if let Some(windows) = ask
                .get("windows")
                .and_then(|v| serde_json::from_value::<Vec<WinRef>>(v.clone()).ok())
            {
                let me = here(cx);
                ipc(cx).remote_windows = windows.into_iter().filter(|w| w.proc != me).collect();
                return;
            }
            if let Some(handler) = ipc(cx).on_ask.clone() {
                handler(ask, None, cx);
            }
        }
        other => eprintln!(
            "{}",
            say!(
                "親のプロセスから、思わないメッセージが届きました: {other}",
                other = format!("{other:?}")
            )
        ),
    }
}

fn take_state(key: String, fields: Map<String, Value>, cx: &mut App) {
    if !ipc(cx).mirrors.contains_key(&key) {
        make(&key, cx);
    }
    let take = ipc(cx).mirrors.get(&key).map(|m| m.take.clone());
    let taken = match take {
        Some(take) => take(fields.clone(), cx),
        None => false,
    };
    if !taken {
        let waiting = ipc(cx).waiting.entry(key).or_default();
        waiting.extend(fields);
    }
}

fn make(key: &str, cx: &mut App) -> bool {
    let maker = ipc(cx)
        .makers
        .iter()
        .find(|(prefix, _)| key.starts_with(prefix.as_str()))
        .map(|(_, maker)| maker.clone());
    maker.is_some_and(|maker| maker(key, cx))
}

pub fn make_mirrors(
    prefix: impl Into<String>,
    maker: impl Fn(&str, &mut App) -> bool + 'static,
    cx: &mut App,
) {
    ipc(cx).makers.push((prefix.into(), Rc::new(maker)));
}

pub fn mirror<T: Shared>(key: impl Into<String>, entity: &Entity<T>, cx: &mut App) {
    add_mirror(key.into(), entity, None, cx);
}

pub fn hold<T: Shared>(key: impl Into<String>, entity: &Entity<T>, cx: &mut App) {
    add_mirror(key.into(), entity, Some(entity.clone().into_any()), cx);
}

pub fn held<T: Shared>(key: &str, cx: &mut App) -> Option<Entity<T>> {
    let found = |cx: &mut App| {
        ipc(cx)
            .mirrors
            .get(key)
            .and_then(|m| m.held.clone())
            .and_then(|e| e.downcast::<T>().ok())
    };
    if let Some(entity) = found(cx) {
        return Some(entity);
    }
    make(key, cx);
    found(cx)
}

fn add_mirror<T: Shared>(key: String, entity: &Entity<T>, held: Option<AnyEntity>, cx: &mut App) {
    let weak = entity.downgrade();
    let take: Take = Rc::new({
        let weak = weak.clone();
        move |fields, cx| weak.update(cx, |this, cx| this.take(fields, cx)).is_ok()
    });
    let fell_behind: FellBehind = Rc::new({
        let weak = weak.clone();
        move |cx: &mut App| {
            let _ = weak.update(cx, |this, cx| this.fell_behind(cx));
        }
    });
    let event: TakeEvent = Rc::new(move |event, cx| {
        weak.update(cx, |this, cx| this.take_event(event, cx))
            .is_ok()
    });
    let state = ipc(cx);
    state.mirrors.insert(
        key.clone(),
        Mirror {
            take,
            event,
            fell_behind,
            held,
        },
    );
    let waiting = state.waiting.remove(&key);
    let events = state.waiting_events.remove(&key).unwrap_or_default();
    if let Some(fields) = waiting {
        take_state(key.clone(), fields, cx);
    }
    for event in events {
        let mirror = ipc(cx).mirrors.get(&key).map(|m| m.event.clone());
        if let Some(f) = mirror {
            f(event, cx);
        }
    }
}

pub fn call<C: Serialize>(key: &str, cmd: &C, cx: &mut App) -> bool {
    let cmd = match serde_json::to_value(cmd) {
        Ok(cmd) => cmd,
        Err(error) => {
            eprintln!(
                "{}",
                say!(
                    "別のウィンドウへの操作（{key}）を送れる形にできませんでした: {error}",
                    key,
                    error
                )
            );
            return false;
        }
    };
    ipc(cx).parent.as_ref().is_some_and(|p| {
        p.send(Msg::Call {
            key: key.to_owned(),
            cmd,
        })
    })
}

pub fn field<V: DeserializeOwned>(fields: &Map<String, Value>, name: &str) -> Option<V> {
    let value = fields.get(name)?;
    match serde_json::from_value(value.clone()) {
        Ok(v) => Some(v),
        Err(error) => {
            eprintln!(
                "{}",
                say!(
                    "別のウィンドウの項目「{name}」を読めませんでした: {error}",
                    name,
                    error
                )
            );
            None
        }
    }
}
