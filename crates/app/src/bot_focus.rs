//! どのウィンドウのどのペインで、どの bot を見ているか。
//!
//! 左のメニューの bot の選択中の印は、フォーカスのあるペインの bot に付ける。ウィンドウが
//! いくつあっても、最後に手前に出したウィンドウから順に見て、フォーカスのあるペインが bot を
//! 出している最初のウィンドウのもの。タスクの一覧のペインにフォーカスがあるウィンドウは飛ばす。
//!
//! 左のメニューで bot を押したとき、その bot がもうどこかのペイン（どのウィンドウでも、隠れた
//! タブでも）に出ていれば、そのペインとウィンドウを手前に出すだけにする。どこにも出ていないときだけ、
//! 選択中の印のペインで、その bot に替える。ブラウザで、開いているタブに切り替えるのと同じ。

use gpui_kit::{AnyWindowHandle, App, AppContext, Context, Entity, Global, Window};
use malakt_core::panes::PaneId;
use malakt_core::Id;

use crate::ai_view::{AiPane, PaneMode};
use crate::MainView;

/// ウィンドウで見ているもの。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub window: AnyWindowHandle,
    /// フォーカスのあるペインが出している bot。タスクの一覧やターミナルなら `None`。
    pub bot: Option<Id>,
    /// そのペイン。右のチャットや、分けていない bots のウィンドウのチャットなら `None`。
    pub pane: Option<PaneId>,
}

/// ウィンドウごとに見ているもの。前ほど、最近手前に出したウィンドウ。
#[derive(Default)]
pub struct BotFocus {
    seen: Vec<Seen>,
}

impl BotFocus {
    /// 左のメニューで選択中にする bot と、それを出している場所。開いているウィンドウのものだけ。
    pub fn current(&self, cx: &App) -> Option<&Seen> {
        let open = cx.windows();
        self.seen
            .iter()
            .find(|s| s.bot.is_some() && open.contains(&s.window))
    }

    /// ウィンドウの並び。最近手前に出したウィンドウから。
    fn windows(&self) -> impl Iterator<Item = AnyWindowHandle> + '_ {
        self.seen.iter().map(|s| s.window)
    }

    /// 描いたウィンドウで見ているものを覚える。手前のウィンドウは、並びのいちばん前へ移す。
    /// 変わったら `true`。
    fn note(&mut self, seen: Seen, active: bool) -> bool {
        let at = self.seen.iter().position(|s| s.window == seen.window);
        match at {
            Some(at) if self.seen[at] == seen && (!active || at == 0) => false,
            Some(at) if !active => {
                self.seen[at] = seen;
                true
            }
            Some(at) => {
                self.seen.remove(at);
                self.seen.insert(0, seen);
                true
            }
            None if active => {
                self.seen.insert(0, seen);
                true
            }
            None => {
                self.seen.push(seen);
                true
            }
        }
    }

    /// まだ覚えていない、または変わったか。描くたびに呼ぶので、書き換えずに比べるだけ。
    fn differs(&self, seen: &Seen, active: bool) -> bool {
        match self.seen.iter().position(|s| s.window == seen.window) {
            Some(at) => self.seen[at] != *seen || (active && at != 0),
            None => true,
        }
    }
}

struct Shared(Entity<BotFocus>);

impl Global for Shared {}

/// アプリに 1 つの、見ているものの記録。最初に使うときに作る。
pub fn shared(cx: &mut App) -> Entity<BotFocus> {
    if let Some(shared) = cx.try_global::<Shared>() {
        return shared.0.clone();
    }
    let focus = cx.new(|_| BotFocus::default());
    cx.set_global(Shared(focus.clone()));
    focus
}

/// 左のメニューで選択中にする bot。
pub fn shown(cx: &App) -> Option<Id> {
    let focus = cx.try_global::<Shared>()?.0.read(cx);
    focus.current(cx).and_then(|s| s.bot.clone())
}

/// 描いたウィンドウで見ているものを伝える。変わったときだけ、描き終わってから書き換える。
pub fn report<T: 'static>(
    bot: Option<Id>,
    pane: Option<PaneId>,
    window: &Window,
    cx: &mut Context<T>,
) {
    let seen = Seen {
        window: window.window_handle(),
        bot,
        pane,
    };
    let active = window.is_window_active();
    let focus = shared(cx);
    if !focus.read(cx).differs(&seen, active) {
        return;
    }
    cx.defer(move |cx| {
        let open = cx.windows();
        focus.update(cx, |f, cx| {
            // 閉じたウィンドウは忘れる
            f.seen.retain(|s| open.contains(&s.window));
            if f.note(seen, active) {
                cx.notify();
            }
        })
    });
}

/// タスクの画面のウィンドウで見ているもの。フォーカスのあるペインの bot、なければ右のチャットの bot。
pub fn of_main(view: &MainView, cx: &App) -> (Option<Id>, Option<PaneId>) {
    let pane = view.layout.focus();
    if let Some(bot) = view.pane_bot(pane, cx) {
        return (Some(bot.id), Some(pane));
    }
    if view.ai_docked(cx) {
        let bot = crate::ai::shared(cx).read(cx).current_bot(cx).ok();
        return (bot.map(|b| b.id), None);
    }
    (None, Some(pane))
}

/// bots のウィンドウで見ているもの。分けていれば、フォーカスのあるペインの bot。
pub fn of_chat_window(chat: &AiPane, cx: &App) -> (Option<Id>, Option<PaneId>) {
    match chat.panes() {
        Some(panes) => of_main(panes.read(cx), cx),
        None => {
            let bot = crate::ai::shared(cx).read(cx).current_bot(cx).ok();
            (bot.map(|b| b.id), None)
        }
    }
}

/// ウィンドウの中の、ペインを持つ画面。
#[derive(Clone)]
enum Host {
    /// タスクの画面のウィンドウ。
    Tasks(Entity<MainView>),
    /// bots のウィンドウ。分けていればそのペイン。
    Chat(Entity<AiPane>, Option<Entity<MainView>>),
}

fn host_in(handle: AnyWindowHandle, cx: &mut App) -> Option<Host> {
    handle
        .update(cx, |root, _, cx| {
            let root = root.downcast::<gpui_kit::base::Root>().ok()?;
            let view = root.read(cx).view().clone();
            match view.clone().downcast::<MainView>() {
                Ok(main) => Some(Host::Tasks(main)),
                Err(_) => {
                    let chat = view.downcast::<AiPane>().ok()?;
                    if chat.read(cx).mode != PaneMode::ChatWindow {
                        return None;
                    }
                    let panes = chat.read(cx).panes();
                    Some(Host::Chat(chat, panes))
                }
            }
        })
        .ok()
        .flatten()
}

/// ペインを持つ画面の中で、`bot` を出しているペイン。フォーカスのあるペインから見る。
fn pane_with(panes: &MainView, bot: &str, cx: &App) -> Option<PaneId> {
    let focus = panes.layout.focus();
    let mut all = panes.layout.panes();
    all.sort_by_key(|p| *p != focus);
    all.into_iter()
        .find(|p| panes.pane_bot(*p, cx).is_some_and(|b| b.id == bot))
}

/// `bot` を出している場所。
fn find(bot: &str, cx: &mut App) -> Option<(AnyWindowHandle, Host, Option<PaneId>)> {
    // 最近手前に出したウィンドウから見る
    let mut windows: Vec<AnyWindowHandle> = cx
        .try_global::<Shared>()
        .map(|s| s.0.read(cx).windows().collect())
        .unwrap_or_default();
    for handle in cx.windows() {
        if !windows.contains(&handle) {
            windows.push(handle);
        }
    }
    let shared_bot = crate::ai::shared(cx)
        .read(cx)
        .current_bot(cx)
        .ok()
        .map(|b| b.id);
    let chat_shows = shared_bot.as_deref() == Some(bot);
    for handle in windows {
        let Some(host) = host_in(handle, cx) else {
            continue;
        };
        let spot = match &host {
            Host::Tasks(main) => {
                let main = main.read(cx);
                match pane_with(main, bot, cx) {
                    Some(pane) => Some(Some(pane)),
                    None => (chat_shows && main.ai_docked(cx)).then_some(None),
                }
            }
            Host::Chat(_, Some(panes)) => pane_with(panes.read(cx), bot, cx).map(Some),
            Host::Chat(_, None) => chat_shows.then_some(None),
        };
        if let Some(pane) = spot {
            return Some((handle, host, pane));
        }
    }
    None
}

/// `host` のペイン `pane`（`None` ならチャット）を手前に出し、入力欄にフォーカスを移す。
/// `put` があれば、先にそのペインに bot `put` を出す。
fn bring(
    handle: AnyWindowHandle,
    host: Host,
    pane: Option<PaneId>,
    put: Option<&str>,
    cx: &mut App,
) {
    // 閉じたあとのウィンドウなら、出す先がない
    let _ = handle.update(cx, |_, window, cx| {
        window.activate_window();
        match (host, pane) {
            (Host::Tasks(main), Some(pane)) => main.update(cx, |m, cx| {
                m.focus_pane(pane, cx);
                if let Some(bot) = put {
                    m.put_bot_in_pane(pane, bot, window, cx);
                }
                m.focus_pane_input(pane, None, window, cx);
            }),
            (Host::Tasks(main), None) => main.update(cx, |m, cx| {
                if let Some(bot) = put {
                    m.ai_session.update(cx, |s, cx| s.set_bot(bot, cx));
                }
                m.show_chat_input(window, cx);
            }),
            (Host::Chat(chat, Some(panes)), Some(pane)) => panes.update(cx, |p, cx| {
                p.focus_pane(pane, cx);
                if let Some(bot) = put {
                    p.put_bot_in_pane(pane, bot, window, cx);
                }
                p.focus_pane_input(pane, Some(&chat), window, cx);
            }),
            (Host::Chat(chat, _), _) => {
                if let Some(bot) = put {
                    crate::ai::shared(cx).update(cx, |s, cx| s.set_bot(bot, cx));
                }
                chat.update(cx, |c, cx| c.focus_input(window, cx));
            }
        }
    });
}

/// 左のメニューで bot を押した。出ているペインがあればそこへ移り、なければ選択中のペインで
/// その bot に替える。選択中のペインもなければ、`from` のウィンドウのチャットで開く。
pub fn open_bot(bot: &str, from: AnyWindowHandle, cx: &mut App) {
    if let Some((handle, host, pane)) = find(bot, cx) {
        bring(handle, host, pane, None, cx);
        return;
    }
    let current = cx
        .try_global::<Shared>()
        .and_then(|s| s.0.read(cx).current(cx).cloned());
    if let Some(seen) = current {
        if let Some(host) = host_in(seen.window, cx) {
            // 分けたペインのウィンドウなのに、ペインがなくなっていたら、チャットで開く
            let pane = seen.pane.filter(|_| !matches!(host, Host::Chat(_, None)));
            bring(seen.window, host, pane, Some(bot), cx);
            return;
        }
    }
    if let Some(host @ Host::Tasks(_)) = host_in(from, cx) {
        bring(from, host, None, Some(bot), cx);
    }
}
