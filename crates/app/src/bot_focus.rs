use gpui_kit::{AnyWindowHandle, App, AppContext, Context, Entity, Global, Window};
use malakt_core::panes::PaneId;
use malakt_core::Id;
use malakt_words::say;

use crate::ai::Session;
use crate::ai_view::{AiPane, PaneMode};
use crate::{ipc, MainView};

const OPEN_BOT: &str = "bot_focus.open";
const SHOW_CHAT: &str = "bot_focus.chat";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub window: AnyWindowHandle,
    pub bot: Option<Id>,
    pub pane: Option<PaneId>,
}

#[derive(Default)]
pub struct BotFocus {
    seen: Vec<Seen>,
    talked: Option<Seen>,
}

impl BotFocus {
    pub fn current(&self, cx: &App) -> Option<&Seen> {
        let open = cx.windows();
        self.seen
            .iter()
            .find(|s| s.bot.is_some() && open.contains(&s.window))
    }

    fn windows(&self) -> impl Iterator<Item = AnyWindowHandle> + '_ {
        self.seen.iter().map(|s| s.window)
    }

    fn note(&mut self, seen: Seen, active: bool) -> bool {
        let follows = self
            .talked
            .as_ref()
            .is_none_or(|talked| active || talked.window == seen.window);
        if seen.bot.is_some() && follows {
            self.talked = Some(seen.clone());
        }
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

    fn differs(&self, seen: &Seen, active: bool) -> bool {
        match self.seen.iter().position(|s| s.window == seen.window) {
            Some(at) => self.seen[at] != *seen || (active && at != 0),
            None => true,
        }
    }
}

struct Shared(Entity<BotFocus>);

impl Global for Shared {}

pub fn shared(cx: &mut App) -> Entity<BotFocus> {
    if let Some(shared) = cx.try_global::<Shared>() {
        return shared.0.clone();
    }
    let focus = cx.new(|_| BotFocus::default());
    cx.set_global(Shared(focus.clone()));
    focus
}

pub fn shown(cx: &App) -> Option<Id> {
    let focus = cx.try_global::<Shared>()?.0.read(cx);
    focus.current(cx).and_then(|s| s.bot.clone())
}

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
            f.seen.retain(|s| open.contains(&s.window));
            if f.note(seen, active) {
                cx.notify();
            }
        })
    });
}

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

pub fn of_chat_window(chat: &AiPane, cx: &App) -> (Option<Id>, Option<PaneId>) {
    match chat.panes() {
        Some(panes) => of_main(panes.read(cx), cx),
        None => {
            let bot = crate::ai::shared(cx).read(cx).current_bot(cx).ok();
            (bot.map(|b| b.id), None)
        }
    }
}

#[derive(Clone)]
enum Host {
    Tasks(Entity<MainView>),
    Chat(Entity<AiPane>, Option<Entity<MainView>>),
}

fn host_in(handle: AnyWindowHandle, cx: &mut App) -> Option<Host> {
    handle
        .update(cx, |root, _, cx| {
            let root = root.downcast::<gpui_kit::base::Root>().ok()?;
            let main = root.read(cx).view().clone().downcast::<MainView>().ok()?;
            let Some(chat) = main.read(cx).hosted.clone() else {
                return Some(Host::Tasks(main));
            };
            if chat.read(cx).mode != PaneMode::ChatWindow {
                return None;
            }
            let panes = chat.read(cx).panes();
            Some(Host::Chat(chat, panes))
        })
        .ok()
        .flatten()
}

pub(crate) fn pane_with(panes: &MainView, bot: &str, cx: &App) -> Option<PaneId> {
    let focus = panes.layout.focus();
    let mut all = panes.layout.panes();
    all.sort_by_key(|p| *p != focus);
    all.into_iter()
        .find(|p| panes.pane_bot(*p, cx).is_some_and(|b| b.id == bot))
}

fn find(bot: &str, cx: &mut App) -> Option<(AnyWindowHandle, Host, Option<PaneId>)> {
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

fn bring(
    handle: AnyWindowHandle,
    host: Host,
    pane: Option<PaneId>,
    put: Option<&str>,
    cx: &mut App,
) {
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

fn chat_host(cx: &mut App) -> Option<(AnyWindowHandle, Host)> {
    let current = cx
        .try_global::<Shared>()
        .and_then(|s| s.0.read(cx).current(cx).map(|seen| seen.window));
    current
        .into_iter()
        .chain(cx.windows())
        .find_map(|window| host_in(window, cx).map(|host| (window, host)))
}

fn show_chat(window: AnyWindowHandle, host: Host, cx: &mut App) {
    let _ = window.update(cx, |_, window, cx| {
        window.activate_window();
        match host {
            Host::Tasks(main) => main.update(cx, |m, cx| m.show_chat_input(window, cx)),
            Host::Chat(chat, _) => chat.update(cx, |c, cx| c.focus_input(window, cx)),
        }
    });
}

fn talked_pane(cx: &mut App) -> Option<(AnyWindowHandle, Host, PaneId, Entity<Session>)> {
    let seen = cx.try_global::<Shared>()?.0.read(cx).talked.clone()?;
    let pane = seen.pane?;
    if !cx.windows().contains(&seen.window) {
        return None;
    }
    let host = host_in(seen.window, cx)?;
    let panes = match &host {
        Host::Tasks(main) => main,
        Host::Chat(_, panes) => panes.as_ref()?,
    }
    .read(cx);
    if !panes.layout.panes().contains(&pane) {
        return None;
    }
    let session = panes.pane_talk(pane, cx)?.read(cx).session().clone();
    Some((seen.window, host, pane, session))
}

pub fn say_to_chat(text: String, cx: &mut App) {
    let (found, pane, session) = match talked_pane(cx) {
        Some((window, host, pane, session)) => (Some((window, host)), Some(pane), session),
        None => (chat_host(cx), None, crate::ai::shared(cx)),
    };
    let panes = found.as_ref().and_then(|(_, host)| match host {
        Host::Tasks(main) => Some(main.clone()),
        Host::Chat(_, panes) => panes.clone(),
    });
    let here = panes.map(|main| main.read(cx).ai_place());
    let place = [here, crate::browser::ai_place(cx)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n");
    session.update(cx, |s, cx| {
        if !s.send_alone(&text, place, cx) {
            if let Some(why) = s.send_blocked(&text, cx) {
                s.set_error(Some(why.into()), cx);
            }
        }
    });
    match found {
        Some((window, host)) => match pane {
            Some(pane) => bring(window, host, Some(pane), None, cx),
            None => show_chat(window, host, cx),
        },
        None => {
            ipc::send_note(Some(0), SHOW_CHAT, serde_json::Value::Null, cx);
        }
    }
}

pub fn open_bot(bot: &str, from: AnyWindowHandle, cx: &mut App) {
    if let Some((handle, host, pane)) = find(bot, cx) {
        bring(handle, host, pane, None, cx);
        return;
    }
    if ask_bots_window_elsewhere(bot, cx) {
        return;
    }
    let current = cx
        .try_global::<Shared>()
        .and_then(|s| s.0.read(cx).current(cx).cloned());
    if let Some(seen) = current {
        if let Some(host) = host_in(seen.window, cx) {
            let pane = seen.pane.filter(|_| !matches!(host, Host::Chat(_, None)));
            bring(seen.window, host, pane, Some(bot), cx);
            return;
        }
    }
    if let Some(host) = host_in(from, cx) {
        bring(from, host, None, Some(bot), cx);
    }
}

fn ask_bots_window_elsewhere(bot: &str, cx: &mut App) -> bool {
    let here = ipc::here(cx);
    let chat = crate::ai::shared(cx).read(cx).chat_window;
    let Some(window) = chat.filter(|window| window.proc != here) else {
        return false;
    };
    ipc::window_op(window, ipc::WinOp::Activate, cx)
        && ipc::send_note(Some(window.proc), OPEN_BOT, bot.into(), cx)
}

pub(crate) fn serve(cx: &mut App) {
    ipc::on_note(
        SHOW_CHAT,
        |_, _, cx| {
            if let Some((window, host)) = chat_host(cx) {
                show_chat(window, host, cx);
            }
        },
        cx,
    );
    ipc::on_note(
        OPEN_BOT,
        |body, _, cx| {
            let Some(bot) = body.as_str() else {
                eprintln!(
                    "{}",
                    say!("別のウィンドウから届いた、手前に出すペインを読めませんでした")
                );
                return;
            };
            let chat = crate::ai::shared(cx).read(cx).chat_window;
            if let Some(handle) = chat.and_then(|window| ipc::local_window(window, cx)) {
                open_bot(bot, handle, cx);
            }
        },
        cx,
    );
}
