//! ウィンドウごとのプロセスをつなぐ。
//!
//! 親のプロセス（最初に起動したもの）が、bot の会話やターミナルのような「動いているもの」を持つ。
//! 別のプロセスで開いたウィンドウ（子）は、その写しを持って画面に出し、操作は親に送る。
//! 画面を描くのはそれぞれのプロセスの UI スレッドなので、重いウィンドウがほかのウィンドウを待たせない。
//!
//! - 持ち主（親）: [`share`] で、`key` の名前を付けて共有する。変わるたびに、変わった項目だけを子に送る。
//! - 写し（子）: [`mirror`] で、同じ型の entity を写しにする。届いた項目を [`Shared::take`] で入れる。
//!   操作は [`call`] で親に送り、親の entity で [`Shared::run`] が動く。
//!
//! 送るのは項目の名前と JSON の中身。前に送ったものと同じ項目は送らない。

pub mod host;
pub mod wire;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::*;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};

pub use wire::{Inbox, Msg, Peer};

/// プロセスをまたいで指せるウィンドウ。`proc` はウィンドウを持つプロセス（親は 0）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
pub struct WinRef {
    pub proc: u64,
    pub window: u64,
}

/// プロセスをまたいで指せる view（ペインの中身など）。`proc` は view を持つプロセス（親は 0）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
pub struct ViewRef {
    pub proc: u64,
    pub entity: u64,
}

/// このプロセスの番号。親は 0、子は親が決めた番号。
pub fn here(cx: &App) -> u64 {
    cx.try_global::<Ipc>().map_or(0, |state| state.me)
}

/// このプロセスのウィンドウを、ほかのプロセスからも指せる形にする。
pub fn win_ref(handle: AnyWindowHandle, cx: &App) -> WinRef {
    WinRef {
        proc: here(cx),
        window: handle.window_id().as_u64(),
    }
}

/// このプロセスの view を、ほかのプロセスからも指せる形にする。
pub fn view_ref(entity: EntityId, cx: &App) -> ViewRef {
    ViewRef {
        proc: here(cx),
        entity: entity.as_u64(),
    }
}

/// ウィンドウへの頼み。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
pub enum WinOp {
    /// 手前に出す
    Activate,
    /// 閉じる
    Close,
    /// メインのウィンドウと一緒に最小化する。自分で最小化してあるウィンドウは、そのまま
    Tuck,
    /// [`WinOp::Tuck`] で最小化したウィンドウを戻す
    Untuck,
}

/// ウィンドウを手前に出す・閉じる。このプロセスのウィンドウならすぐ動かし、ほかのプロセスの
/// ウィンドウなら、そのプロセスに頼む。ウィンドウがもうなければ `false`。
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
    let ask = serde_json::json!({ "window": r, "op": op });
    let state = ipc(cx);
    if state.parent.is_some() {
        // 子からは、親に頼む（親が、そのウィンドウを持つプロセスに回す）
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

/// ほかのプロセスで開いているウィンドウ。
pub fn remote_windows(cx: &App) -> Vec<WinRef> {
    cx.try_global::<Ipc>()
        .map(|state| state.remote_windows.iter().copied().collect())
        .unwrap_or_default()
}

/// ウィンドウへの頼みを、このプロセスで動かす。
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

/// `r` がこのプロセスのウィンドウなら、その handle。閉じていれば `None`。
pub fn local_window(r: WinRef, cx: &App) -> Option<AnyWindowHandle> {
    (r.proc == here(cx))
        .then(|| {
            cx.windows()
                .into_iter()
                .find(|w| w.window_id().as_u64() == r.window)
        })
        .flatten()
}

/// 写しにできるもの。持ち主と写しは同じ型。
pub trait Shared: Sized + 'static {
    /// 写しから持ち主に送る操作。
    type Cmd: Serialize + DeserializeOwned + 'static;

    /// 写しの画面が読む項目。名前ごとの中身。`only` があれば、その名前の項目だけでよい
    /// （[`mark_fields`] で、変わった項目を知らせたとき）。
    fn shown(&self, only: Option<&HashSet<String>>, cx: &App) -> Map<String, Value>;

    /// 持ち主から届いた項目を、写しに入れる。届くのは前と変わった項目だけ。描き直しが要れば
    /// `cx.notify()` などをここで呼ぶ。[`Shared::lists`] の項目は、[`take_list`] で入れる。
    fn take(&mut self, fields: Map<String, Value>, cx: &mut Context<Self>);

    /// 後ろに足していく一覧の項目（会話の発言など）。前と同じ先頭は送らず、変わったところから
    /// 後ろだけを送る。
    fn lists() -> &'static [&'static str] {
        &[]
    }

    /// 写しから届いた操作を、持ち主で動かす。
    fn run(&mut self, cmd: Self::Cmd, cx: &mut Context<Self>);

    /// 持ち主から届いた、項目では表せない知らせを写しに入れる。
    fn take_event(&mut self, _event: Value, _cx: &mut Context<Self>) {}
}

type Shown = Rc<dyn Fn(Option<&HashSet<String>>, &App) -> Option<Map<String, Value>>>;
type Run = Rc<dyn Fn(Value, &mut App) -> Result<(), String>>;
type Take = Rc<dyn Fn(Map<String, Value>, &mut App) -> bool>;
type TakeEvent = Rc<dyn Fn(Value, &mut App) -> bool>;
type Maker = Rc<dyn Fn(&str, &mut App) -> bool>;
type Handler = Rc<dyn Fn(Value, Option<u64>, &mut App)>;
type OnReady = Box<dyn FnOnce(&mut App)>;
type OnChildGone = Rc<dyn Fn(u64, &mut App)>;
type NoteHandler = Rc<dyn Fn(Value, u64, &mut App)>;

/// 持ち主として共有しているもの。
struct Owned {
    /// 共有している entity。
    id: EntityId,
    entity: AnyWeakEntity,
    shown: Shown,
    run: Run,
    /// 子に最後に送った項目。次は、これと違う項目だけを送る。
    last: Map<String, Value>,
    /// 一覧の項目の名前（[`Shared::lists`]）。
    lists: &'static [&'static str],
    _subscriptions: Vec<Subscription>,
}

/// 写し。
struct Mirror {
    take: Take,
    event: TakeEvent,
    /// 持ち主がなくなるまで、写しを持っておく（[`hold`]）。
    held: Option<AnyEntity>,
}

/// つながっている子。
struct Child {
    id: u64,
    peer: Peer,
}

/// このプロセスの、ほかのプロセスとのつながり。
#[derive(Default)]
struct Ipc {
    /// このプロセスの番号（[`here`]）。
    me: u64,
    owned: HashMap<String, Owned>,
    children: Vec<Child>,
    next_child: u64,
    parent: Option<Peer>,
    mirrors: HashMap<String, Mirror>,
    makers: Vec<(String, Maker)>,
    /// 写しができる前に届いた項目。写しができたら入れる。
    waiting: HashMap<String, Map<String, Value>>,
    /// 写しができる前に届いた知らせ。
    waiting_events: HashMap<String, Vec<Value>>,
    /// 変わって、まだ子に送っていないもの。`None` は全部の項目、`Some` はその名前の項目だけ。
    dirty: HashMap<String, Option<HashSet<String>>>,
    flushing: bool,
    /// 子のウィンドウの様子を受け取る（親）。
    on_window: Option<Handler>,
    /// 親からの頼みを受け取る（子）。
    on_ask: Option<Handler>,
    /// 親から全部を受け取り終えた（子）。
    ready: bool,
    /// ほかのプロセスで開いているウィンドウ。親は子から知らせを受けて持ち、子には親が配る。
    remote_windows: HashSet<WinRef>,
    /// メインのウィンドウと一緒に最小化した、このプロセスのウィンドウ（[`WinOp::Tuck`]）。
    tucked: HashSet<WinRef>,
    on_ready: Vec<OnReady>,
    /// 子が終わったときに呼ぶもの（親）。
    on_child_gone: Vec<OnChildGone>,
    /// 今動かしている操作を送ってきた子（親）。
    calling: Option<u64>,
    /// プロセスの間の知らせ（[`send_note`]）を、名前ごとに受け取るもの。
    notes: HashMap<String, NoteHandler>,
}

impl Global for Ipc {}

fn ipc(cx: &mut App) -> &mut Ipc {
    cx.default_global::<Ipc>()
}

/// このプロセスが、親につながった子か。
pub fn is_child(cx: &App) -> bool {
    cx.try_global::<Ipc>()
        .is_some_and(|state| state.parent.is_some())
}

/// つながっている子の数（親）。
pub fn child_count(cx: &App) -> usize {
    cx.try_global::<Ipc>()
        .map_or(0, |state| state.children.len())
}

/// `entity` を `key` の名前で共有する（持ち主）。変わるたびに、変わった項目を子に送る。
/// `entity` がなくなったら、子の写しにも知らせる。同じ `key` で共有し直すと、前のものと入れ替える。
pub fn share<T: Shared>(key: impl Into<String>, entity: &Entity<T>, cx: &mut App) {
    let key = key.into();
    let weak = entity.downgrade();
    let shown: Shown = Rc::new({
        let weak = weak.clone();
        move |only: Option<&HashSet<String>>, cx: &App| {
            weak.upgrade().map(|e| e.read(cx).shown(only, cx))
        }
    });
    let run: Run = Rc::new({
        let weak = weak.clone();
        move |cmd: Value, cx: &mut App| {
            let cmd: T::Cmd = serde_json::from_value(cmd).map_err(|e| e.to_string())?;
            weak.update(cx, |this, cx| this.run(cmd, cx))
                .map_err(|_| "操作する相手がもうありません".to_owned())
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
            // 同じ名前で共有し直したものは、前のものが消えても消さない
            if ipc(cx).owned.get(&key).is_some_and(|owned| owned.id == id) {
                forget(&key, cx);
            }
        }
    });
    let owned = Owned {
        id,
        entity: entity.downgrade().into(),
        shown,
        run,
        last: Map::new(),
        lists: T::lists(),
        _subscriptions: vec![changed, released],
    };
    ipc(cx).owned.insert(key.clone(), owned);
    mark(&key, cx);
}

/// `key` の名前で共有しているもの（持ち主）。
pub fn owned<T: 'static>(key: &str, cx: &mut App) -> Option<Entity<T>> {
    ipc(cx)
        .owned
        .get(key)
        .and_then(|o| o.entity.upgrade())
        .and_then(|e| e.downcast::<T>().ok())
}

/// `key` の共有をやめる。子の写しには、なくなったと知らせる。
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

/// 共有している `key` のものに、項目では表せない知らせを子へ送る（書きかけの返事が伸びた、など）。
pub fn send_event(key: &str, event: Value, cx: &mut App) {
    // 先に、たまっている項目を送る。知らせが項目より先に着くと、古い項目の上に入ってしまう
    flush(cx);
    for child in &ipc(cx).children {
        child.peer.send(Msg::Event {
            key: key.to_owned(),
            event: event.clone(),
        });
    }
}

/// 共有している `key` のものに、項目では表せない知らせを、子 `id` にだけ送る。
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

/// 今動かしている操作（[`Shared::run`]）を送ってきた子の番号（親）。子からの操作でなければ `None`。
pub fn caller(cx: &App) -> Option<u64> {
    cx.try_global::<Ipc>().and_then(|state| state.calling)
}

/// 子 `id` へ送る口（親）。画面のスレッドの外（シェルの出力を読むスレッドなど）から送るのに使う。
pub fn child_peer(id: u64, cx: &App) -> Option<Peer> {
    cx.try_global::<Ipc>()?
        .children
        .iter()
        .find(|child| child.id == id)
        .map(|child| child.peer.clone())
}

/// 親へ送る口（子）。画面のスレッドの外から送るのに使う。
pub fn parent_peer(cx: &App) -> Option<Peer> {
    cx.try_global::<Ipc>()?.parent.clone()
}

/// 変わったので、次にまとめて子に送る（持ち主）。共有した entity の notify では自動で呼ばれる。
/// notify しない変化（書きかけの返事が伸びた、など）は、[`mark_fields`] で知らせる。
pub fn mark(key: &str, cx: &mut App) {
    let state = ipc(cx);
    if state.children.is_empty() {
        return;
    }
    state.dirty.insert(key.to_owned(), None);
    schedule_flush(cx);
}

/// `fields` の項目だけが変わったので、次にまとめて子に送る（持ち主）。ほかの項目は作り直さない。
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
        // 同じ回の中の変更は、まとめて 1 回で送る
        cx.defer(|cx| {
            ipc(cx).flushing = false;
            flush(cx);
        });
    }
}

/// 変わったものを、子に送る。
pub(crate) fn flush(cx: &mut App) {
    let dirty: Vec<(String, Option<HashSet<String>>)> = ipc(cx).dirty.drain().collect();
    for (key, only) in dirty {
        let Some(shown) = ipc(cx).owned.get(&key).map(|o| o.shown.clone()) else {
            continue;
        };
        let Some(now) = shown(only.as_ref(), cx) else {
            continue;
        };
        let state = ipc(cx);
        let Some(owned) = state.owned.get_mut(&key) else {
            continue;
        };
        let changed = changed_fields(&owned.last, &now, owned.lists);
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

/// `now` のうち、`last` と違う項目。一覧の項目（`lists`）は、前と同じ先頭を除いた残りを
/// `{"at": 変わった位置, "tail": そこから後ろ}` で送る。
fn changed_fields(
    last: &Map<String, Value>,
    now: &Map<String, Value>,
    lists: &[&str],
) -> Map<String, Value> {
    now.iter()
        .filter(|(name, value)| last.get(*name) != Some(*value))
        .map(|(name, value)| {
            let spliced = match (lists.contains(&name.as_str()), last.get(name), value) {
                (true, Some(Value::Array(before)), Value::Array(after)) => {
                    let at = before.iter().zip(after).take_while(|(a, b)| a == b).count();
                    Some(serde_json::json!({ "at": at, "tail": after[at..] }))
                }
                _ => None,
            };
            (name.clone(), spliced.unwrap_or_else(|| value.clone()))
        })
        .collect()
}

/// 一覧の項目を写しに入れる。全部（配列）でも、変わったところから後ろ（[`changed_fields`]）でもよい。
/// 読めなければ `false`。
pub fn take_list<T: DeserializeOwned>(list: &mut Vec<T>, value: Value) -> bool {
    match value {
        Value::Array(_) => match serde_json::from_value(value) {
            Ok(all) => {
                *list = all;
                true
            }
            Err(error) => {
                eprintln!("別のウィンドウの一覧を読めませんでした: {error}");
                false
            }
        },
        Value::Object(mut splice) => {
            let at = splice.get("at").and_then(Value::as_u64).unwrap_or(0) as usize;
            let tail = splice.remove("tail").unwrap_or(Value::Array(Vec::new()));
            match serde_json::from_value::<Vec<T>>(tail) {
                Ok(tail) if at <= list.len() => {
                    list.truncate(at);
                    list.extend(tail);
                    true
                }
                Ok(_) => {
                    eprintln!("別のウィンドウの一覧の、変わった位置が合いません");
                    false
                }
                Err(error) => {
                    eprintln!("別のウィンドウの一覧を読めませんでした: {error}");
                    false
                }
            }
        }
        _ => false,
    }
}

/// 子の番号を 1 つ取る（親）。子のプロセスを起動するときに渡す。番号は 1 から（0 は親）。
pub fn reserve_child_id(cx: &mut App) -> u64 {
    let state = ipc(cx);
    state.next_child += 1;
    state.next_child
}

/// 子がつながった（親）。今あるものを全部送り、そのあとは子からの操作を受け取る。
/// 子とのつながりが切れたら、子を一覧から外す。子の番号を返す。
pub fn add_child(peer: Peer, inbox: Inbox, cx: &mut App) -> u64 {
    let id = reserve_child_id(cx);
    add_child_as(id, peer, inbox, cx);
    id
}

/// 番号 `id`（[`reserve_child_id`]）の子がつながった（親）。
pub fn add_child_as(id: u64, peer: Peer, inbox: Inbox, cx: &mut App) {
    // ほかの子に送っていない変更を先に送り、`last` を今の中身にそろえる
    flush(cx);
    let keys: Vec<String> = ipc(cx).owned.keys().cloned().collect();
    for key in keys {
        let Some(shown) = ipc(cx).owned.get(&key).map(|o| o.shown.clone()) else {
            continue;
        };
        if let Some(now) = shown(None, cx) {
            if let Some(owned) = ipc(cx).owned.get_mut(&key) {
                owned.last = now.clone();
            }
            peer.send(Msg::State { key, fields: now });
        }
    }
    peer.send(Msg::Ready);
    let state = ipc(cx);
    state.children.push(Child { id, peer });
    cx.spawn(async move |cx| {
        while let Ok(msg) = inbox.0.recv().await {
            cx.update(|cx| from_child(id, msg, cx));
        }
        // つながりが切れた（子が終わった）
        cx.update(|cx| remove_child(id, cx));
    })
    .detach();
}

/// つながりを全部切る。子は親がいなくなったと受け取り、親は子がいなくなったと受け取る。
/// アプリを閉じるときに呼ぶ（プロセスが終われば切れるが、先に切ると子がすぐ閉じられる）。
pub fn close(cx: &mut App) {
    let state = ipc(cx);
    state.children.clear();
    state.parent = None;
}

/// 子のプロセスで開いているウィンドウの一覧を、すべての子に配る（親）。子は、ほかの子や親の
/// ウィンドウを指して頼むときに、開いているかをこれで確かめる。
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

/// 子が終わったときに `f` を呼ぶ（親）。子のウィンドウを指していたものを外すのに使う。
pub fn on_child_gone(f: impl Fn(u64, &mut App) + 'static, cx: &mut App) {
    ipc(cx).on_child_gone.push(Rc::new(f));
}

/// 子を一覧から外す。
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

/// 子から届いたもの（親）。
fn from_child(id: u64, msg: Msg, cx: &mut App) {
    match msg {
        Msg::Call { key, cmd } => {
            let Some(run) = ipc(cx).owned.get(&key).map(|o| o.run.clone()) else {
                eprintln!("別のウィンドウからの操作の相手（{key}）がもうありません");
                return;
            };
            let before = ipc(cx).calling.replace(id);
            let ran = run(cmd, cx);
            ipc(cx).calling = before;
            if let Err(error) = ran {
                eprintln!("別のウィンドウからの操作（{key}）を受け付けられませんでした: {error}");
            }
        }
        Msg::Window(note) => {
            if note.get("note").is_some() {
                route_note(note, cx);
                return;
            }
            if note.get("op").is_some() {
                // 子からのウィンドウへの頼み。親のウィンドウなら動かし、ほかの子のものなら回す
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
        other => eprintln!("子のプロセスから、思わないメッセージが届きました: {other:?}"),
    }
}

/// 子のウィンドウの様子を受け取る（親）。子が終わったときは `{"closed": true}` が届く。
pub fn on_window(handler: impl Fn(Value, Option<u64>, &mut App) + 'static, cx: &mut App) {
    ipc(cx).on_window = Some(Rc::new(handler));
}

/// 子に頼む（親）。
pub fn ask_child(id: u64, ask: Value, cx: &mut App) -> bool {
    ipc(cx)
        .children
        .iter()
        .find(|c| c.id == id)
        .is_some_and(|c| c.peer.send(Msg::Ask(ask)))
}

/// 親につながった（子）。`me` は親が決めたこのプロセスの番号。親から届くものを受け取り、写しに入れる。
/// つながりが切れたら `on_gone` を呼ぶ（親が終わった。子も終わる）。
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
    cx.spawn(async move |cx| {
        while let Ok(msg) = inbox.0.recv().await {
            cx.update(|cx| from_parent(msg, cx));
        }
        cx.update(on_gone);
    })
    .detach();
}

/// 親から全部を受け取り終えたら `f` を呼ぶ（子）。もう受け取っていれば、すぐ呼ぶ。
pub fn when_ready(f: impl FnOnce(&mut App) + 'static, cx: &mut App) {
    if ipc(cx).ready {
        f(cx);
    } else {
        ipc(cx).on_ready.push(Box::new(f));
    }
}

/// 親からの頼みを受け取る（子）。
pub fn on_ask(handler: impl Fn(Value, Option<u64>, &mut App) + 'static, cx: &mut App) {
    ipc(cx).on_ask = Some(Rc::new(handler));
}

/// ほかのプロセスに、名前 `topic` の知らせを送る。`to` はプロセスの番号（親は 0）で、`None` なら
/// 自分のほかの全部のプロセス。子から子へは親が回す。受け取る側は [`on_note`] で受ける。
/// どこにも送れなければ `false`。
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

/// ほかのプロセスからの、名前 `topic` の知らせを受け取る。`handler` には中身と、送ったプロセスの番号が届く。
pub fn on_note(topic: &str, handler: impl Fn(Value, u64, &mut App) + 'static, cx: &mut App) {
    ipc(cx).notes.insert(topic.to_owned(), Rc::new(handler));
}

/// 知らせを宛先へ回す。子は自分の出したものを親へ送る。親は宛先の子へ回し、自分宛てなら受け取る。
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

/// 届いた知らせを、その名前の受け取り手に渡す。
fn dispatch_note(note: Value, cx: &mut App) {
    let topic = note.get("note").and_then(Value::as_str).unwrap_or_default();
    let from = note.get("from").and_then(Value::as_u64).unwrap_or(0);
    let Some(handler) = ipc(cx).notes.get(topic).cloned() else {
        eprintln!("ほかのウィンドウから、受け取り手のない知らせが届きました: {topic}");
        return;
    };
    let body = note.get("body").cloned().unwrap_or(Value::Null);
    handler(body, from, cx);
}

/// 親に、子のウィンドウの様子を知らせる（子）。
pub fn tell_parent(note: Value, cx: &mut App) -> bool {
    ipc(cx)
        .parent
        .as_ref()
        .is_some_and(|p| p.send(Msg::Window(note)))
}

/// 親から届いたもの（子）。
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
        other => eprintln!("親のプロセスから、思わないメッセージが届きました: {other:?}"),
    }
}

/// 届いた項目を写しに入れる。写しがまだなければ、作れるなら作り、作れなければ取っておく。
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
        // 写しがない（まだ作っていない、もう消えた）。作られたときに入れる
        let waiting = ipc(cx).waiting.entry(key).or_default();
        waiting.extend(fields);
    }
}

/// `key` の写しを、登録された作り方で作る。作れたら `true`。
fn make(key: &str, cx: &mut App) -> bool {
    let maker = ipc(cx)
        .makers
        .iter()
        .find(|(prefix, _)| key.starts_with(prefix.as_str()))
        .map(|(_, maker)| maker.clone());
    maker.is_some_and(|maker| maker(key, cx))
}

/// 名前が `prefix` で始まる写しを、届いたときに作る（子）。`maker` は entity を作って [`mirror`] を呼ぶ。
pub fn make_mirrors(
    prefix: impl Into<String>,
    maker: impl Fn(&str, &mut App) -> bool + 'static,
    cx: &mut App,
) {
    ipc(cx).makers.push((prefix.into(), Rc::new(maker)));
}

/// `entity` を `key` の写しにする（子）。もう届いている項目があれば、すぐ入れる。
pub fn mirror<T: Shared>(key: impl Into<String>, entity: &Entity<T>, cx: &mut App) {
    add_mirror(key.into(), entity, None, cx);
}

/// `entity` を `key` の写しにし、持ち主がなくなる（[`forget`]）まで持っておく（子）。
pub fn hold<T: Shared>(key: impl Into<String>, entity: &Entity<T>, cx: &mut App) {
    add_mirror(key.into(), entity, Some(entity.clone().into_any()), cx);
}

/// [`hold`] で持っている `key` の写し。なければ、[`make_mirrors`] の作り方で作る。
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
    let event: TakeEvent = Rc::new(move |event, cx| {
        weak.update(cx, |this, cx| this.take_event(event, cx))
            .is_ok()
    });
    let state = ipc(cx);
    state
        .mirrors
        .insert(key.clone(), Mirror { take, event, held });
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

/// 写しから、持ち主へ操作を送る（子）。親とつながっていなければ `false`。
pub fn call<C: Serialize>(key: &str, cmd: &C, cx: &mut App) -> bool {
    let cmd = match serde_json::to_value(cmd) {
        Ok(cmd) => cmd,
        Err(error) => {
            eprintln!("別のウィンドウへの操作（{key}）を送れる形にできませんでした: {error}");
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

/// 項目を 1 つ、写しの値に読む。届いていない・読めない項目は `None`。
pub fn field<V: DeserializeOwned>(fields: &Map<String, Value>, name: &str) -> Option<V> {
    let value = fields.get(name)?;
    match serde_json::from_value(value.clone()) {
        Ok(v) => Some(v),
        Err(error) => {
            eprintln!("別のウィンドウの項目「{name}」を読めませんでした: {error}");
            None
        }
    }
}
