use malakt_words::say;
use std::collections::HashMap;

use gpui_kit::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ipc::{self, WinRef};
use crate::session::WindowState;
use crate::state::{MainView, TaskDrop};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Carried {
    Task {
        id: String,
        title: String,
    },
    Tab {
        name: String,
    },
    Workspace {
        id: String,
        name: String,
        #[serde(default)]
        icon: Option<String>,
        #[serde(default)]
        color: Option<String>,
    },
    Url {
        url: String,
    },
}

const CHIP_REACH: Size<Pixels> = size(px(340.), px(64.));

pub struct ChipLayer {
    shown: Option<(Carried, Point<Pixels>)>,
}

impl Render for ChipLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.shown {
            Some((carried, at)) => crate::render::carried_chip(carried, *at, cx),
            None => Empty.into_any_element(),
        }
    }
}

impl gpui_kit::base::RootPlugin for ChipLayer {}

fn chip_layer(window: &mut Window, cx: &mut Context<ChipLayer>) -> ChipLayer {
    let layer = cx.weak_entity();
    far(cx)
        .layers
        .insert(window.window_handle().window_id().as_u64(), layer);
    ChipLayer { shown: None }
}

pub fn chip_in(window: AnyWindowHandle, cx: &App) -> Option<(Carried, Point<Pixels>)> {
    cx.try_global::<Far>()?
        .layers
        .get(&window.window_id().as_u64())?
        .upgrade()?
        .read(cx)
        .shown
        .clone()
}

fn show_chip(chip: Option<(&Carried, Point<Pixels>)>, own: Option<&Window>, cx: &mut App) {
    for handle in cx.windows() {
        let Some(layer) = far(cx)
            .layers
            .get(&handle.window_id().as_u64())
            .and_then(|layer| layer.upgrade())
        else {
            continue;
        };
        let own = own.filter(|own| own.window_handle() == handle);
        let shown = chip.and_then(|(carried, screen)| {
            let (origin, viewport) = match own {
                Some(own) => (own.bounds().origin, own.viewport_size()),
                None => handle
                    .update(cx, |_, window, _| {
                        (window.bounds().origin, window.viewport_size())
                    })
                    .ok()?,
            };
            let at = screen - origin;
            Bounds::new(at, CHIP_REACH)
                .intersects(&Bounds::new(Point::default(), viewport))
                .then(|| (carried.clone(), at))
        });
        let changed = layer.update(cx, |layer, cx| {
            let changed = layer.shown != shown;
            if changed {
                layer.shown = shown;
                cx.notify();
            }
            changed
        });
        if changed {
            keep_the_window_drawn(handle, own, cx);
        }
    }
}

fn keep_the_window_drawn(handle: AnyWindowHandle, own: Option<&Window>, cx: &mut App) {
    let root = match own {
        Some(own) => own.root::<gpui_kit::base::Root>().flatten(),
        None => handle
            .update(cx, |root, _, _| {
                root.downcast::<gpui_kit::base::Root>().ok()
            })
            .ok()
            .flatten(),
    };
    let main = root.and_then(|root| root.read(cx).view().clone().downcast::<MainView>().ok());
    if let Some(main) = main {
        cx.defer(move |cx| main.update(cx, |main, _| main.parts.keep()));
    }
}

fn carry_chip(carried: &Carried, screen: Point<Pixels>, own: &Window, cx: &mut App) {
    far(cx).carrying = true;
    show_chip(Some((carried, screen)), Some(own), cx);
    if has_others(cx) {
        let body = json!({
            "carried": carried,
            "screen": [f32::from(screen.x), f32::from(screen.y)],
        });
        ipc::send_note(None, "far.chip", body, cx);
    }
}

fn put_chip_down(cx: &mut App) {
    far(cx).ghost_refused = false;
    if let Some(ghost) = far(cx).ghost.take() {
        ghost.close(cx);
    }
    if !std::mem::take(&mut far(cx).carrying) {
        return;
    }
    show_chip(None, None, cx);
    if has_others(cx) {
        ipc::send_note(None, "far.chip", json!({}), cx);
    }
}

fn take_chip(body: Value, cx: &mut App) {
    match serde_json::from_value::<Carried>(body["carried"].clone()) {
        Ok(carried) => show_chip(Some((&carried, screen_of(&body))), None, cx),
        Err(_) => show_chip(None, None, cx),
    }
}

fn screen_of(body: &Value) -> Point<Pixels> {
    match body["screen"].as_array().map(|xy| {
        xy.iter()
            .map(|v| v.as_f64().unwrap_or(0.) as f32)
            .collect::<Vec<_>>()
    }) {
        Some(xy) if xy.len() == 2 => point(px(xy[0]), px(xy[1])),
        _ => Point::default(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Place {
    window: WinRef,
    bounds: [f32; 4],
    active_at: u64,
}

impl Place {
    fn contains(&self, screen: Point<Pixels>) -> bool {
        let [x, y, w, h] = self.bounds;
        let (sx, sy) = (f32::from(screen.x), f32::from(screen.y));
        sx >= x && sx < x + w && sy >= y && sy < y + h
    }
}

#[derive(Default)]
struct Shown {
    views: Vec<WeakEntity<MainView>>,
    chat: Option<WeakEntity<crate::AiPane>>,
    tab: Option<WeakEntity<MainView>>,
}

#[derive(Default)]
struct Far {
    remote: Vec<Place>,
    active: HashMap<u64, u64>,
    watchers: HashMap<u64, Entity<Watcher>>,
    showing: Option<(WinRef, Carried)>,
    shown: Shown,
    layers: HashMap<u64, WeakEntity<ChipLayer>>,
    carrying: bool,
    ghost: Option<crate::drag_ghost::Ghost>,
    ghost_refused: bool,
}

impl Global for Far {}

struct Watcher;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn far(cx: &mut App) -> &mut Far {
    cx.default_global::<Far>()
}

pub fn init(cx: &mut App) {
    ipc::on_note("far.ask", |_, from, cx| answer(from, cx), cx);
    ipc::on_note("far.places", take_places, cx);
    ipc::on_note("far.drag", |body, _, cx| take_drag(body, cx), cx);
    ipc::on_note("far.chip", |body, _, cx| take_chip(body, cx), cx);
    gpui_kit::base::Root::register_plugin::<ChipLayer>(cx, chip_layer);
    cx.on_window_closed(|cx, closed| {
        let far = far(cx);
        far.active.remove(&closed.as_u64());
        far.watchers.remove(&closed.as_u64());
        far.layers.remove(&closed.as_u64());
    })
    .detach();
}

pub fn opened(handle: AnyWindowHandle, cx: &mut App) {
    let id = handle.window_id().as_u64();
    let watcher = cx.new(|_| Watcher);
    let watched = handle.update(cx, |_, window, cx| {
        if window.is_window_active() {
            far(cx).active.insert(id, now_ms());
        }
        watcher.update(cx, |_, cx| {
            cx.observe_window_activation(window, move |_, window, cx| {
                if window.is_window_active() {
                    far(cx).active.insert(id, now_ms());
                }
            })
            .detach();
        });
    });
    if watched.is_ok() {
        far(cx).watchers.insert(id, watcher);
    }
}

fn has_others(cx: &App) -> bool {
    ipc::is_child(cx) || ipc::child_count(cx) > 0
}

pub fn begin(cx: &mut App) {
    far(cx).remote.clear();
    if has_others(cx) {
        ipc::send_note(None, "far.ask", json!({}), cx);
    }
}

fn open_bounds(handle: AnyWindowHandle, cx: &mut App) -> Option<Bounds<Pixels>> {
    let bounds = handle.update(cx, |_, window, _| {
        (!crate::is_minimized(window)).then(|| window.bounds())
    });
    bounds.ok().flatten()
}

fn answer(to: u64, cx: &mut App) {
    let me = ipc::here(cx);
    let mut places = Vec::new();
    for handle in cx.windows() {
        let id = handle.window_id().as_u64();
        let Some(bounds) = open_bounds(handle, cx) else {
            continue;
        };
        places.push(Place {
            window: WinRef {
                proc: me,
                window: id,
            },
            bounds: [
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            ],
            active_at: far(cx).active.get(&id).copied().unwrap_or(0),
        });
    }
    ipc::send_note(Some(to), "far.places", json!(places), cx);
}

fn take_places(body: Value, from: u64, cx: &mut App) {
    match serde_json::from_value::<Vec<Place>>(body) {
        Ok(places) => {
            let far = far(cx);
            far.remote.retain(|p| p.window.proc != from);
            far.remote
                .extend(places.into_iter().filter(|p| p.window.proc == from));
        }
        Err(error) => eprintln!(
            "{}",
            say!("ほかのウィンドウの位置を読めませんでした: {error}", error)
        ),
    }
}

pub fn remote_at(screen: Point<Pixels>, own: &Window, cx: &mut App) -> Option<WinRef> {
    if far(cx).remote.is_empty() || own.bounds().contains(&screen) {
        return None;
    }
    let own = own.window_handle();
    let mut local: Option<u64> = None;
    let ghost = ghost_window(cx);
    for handle in cx.windows() {
        if Some(handle) == ghost || handle == own {
            continue;
        }
        let Some(bounds) = open_bounds(handle, cx) else {
            continue;
        };
        if !bounds.contains(&screen) {
            continue;
        }
        let at = far(cx)
            .active
            .get(&handle.window_id().as_u64())
            .copied()
            .unwrap_or(0);
        local = Some(local.map_or(at, |seen| seen.max(at)));
    }
    let remote = far(cx)
        .remote
        .iter()
        .filter(|p| p.contains(screen))
        .max_by_key(|p| p.active_at)
        .copied()?;
    match local {
        Some(local) if local >= remote.active_at => None,
        _ => Some(remote.window),
    }
}

pub fn ghost_window(cx: &App) -> Option<AnyWindowHandle> {
    Some(cx.try_global::<Far>()?.ghost.as_ref()?.window())
}

fn follow_with_ghost(
    carried: &Carried,
    screen: Point<Pixels>,
    window: &Window,
    cx: &mut App,
) -> bool {
    if far(cx).ghost.is_none() && !far(cx).ghost_refused {
        let ghost = crate::drag_ghost::Ghost::open(carried, screen, window, cx);
        far(cx).ghost_refused = ghost.is_none();
        far(cx).ghost = ghost;
    }
    let Some(ghost) = far(cx).ghost.take() else {
        return false;
    };
    ghost.follow(carried, screen - window.bounds().origin, window, cx);
    far(cx).ghost = Some(ghost);
    true
}

pub fn over(
    to: Option<WinRef>,
    screen: Point<Pixels>,
    carried: &Carried,
    window: &Window,
    cx: &mut App,
) {
    if !follow_with_ghost(carried, screen, window, cx) {
        carry_chip(carried, screen, window, cx);
    }
    let was = std::mem::replace(&mut far(cx).showing, to.map(|to| (to, carried.clone())));
    if let Some((was, shown)) = was.filter(|(was, _)| Some(*was) != to) {
        send(was, "leave", screen, &shown, None, cx);
    }
    if let Some(to) = to {
        send(to, "over", screen, carried, None, cx);
    }
}

pub fn drop(
    to: WinRef,
    screen: Point<Pixels>,
    carried: &Carried,
    state: Option<WindowState>,
    cx: &mut App,
) -> bool {
    far(cx).showing = None;
    put_chip_down(cx);
    send(to, "drop", screen, carried, state, cx)
}

pub fn end(cx: &mut App) {
    put_chip_down(cx);
    if let Some((was, shown)) = far(cx).showing.take() {
        send(was, "leave", Point::default(), &shown, None, cx);
    }
    far(cx).remote.clear();
}

fn send(
    to: WinRef,
    phase: &str,
    screen: Point<Pixels>,
    carried: &Carried,
    state: Option<WindowState>,
    cx: &mut App,
) -> bool {
    let body = json!({
        "window": to,
        "phase": phase,
        "screen": [f32::from(screen.x), f32::from(screen.y)],
        "carried": carried,
        "state": state,
    });
    ipc::send_note(Some(to.proc), "far.drag", body, cx)
}

fn take_drag(body: Value, cx: &mut App) {
    let window = ipc::field::<WinRef>(body.as_object().unwrap_or(&Default::default()), "window");
    let carried = serde_json::from_value::<Carried>(body["carried"].clone());
    let (Some(window), Ok(carried)) = (window, carried) else {
        eprintln!(
            "{}",
            say!("ほかのウィンドウから来たドラッグを読めませんでした")
        );
        return;
    };
    let phase = body["phase"].as_str().unwrap_or_default().to_owned();
    let screen = screen_of(&body);
    let state = serde_json::from_value::<Option<WindowState>>(body["state"].clone())
        .ok()
        .flatten();
    let handle = ipc::local_window(window, cx);
    match carried {
        Carried::Task { id, title } => task(handle, &phase, screen, id, title.into(), cx),
        Carried::Tab { name } => tab(handle, &phase, screen, name.into(), state, cx),
        Carried::Workspace { id, name, .. } => {
            workspace(handle, &phase, screen, id, name.into(), cx)
        }
        Carried::Url { url } => crate::url_drag::far(handle, &phase, screen, url, cx),
    }
}

fn inside(handle: AnyWindowHandle, screen: Point<Pixels>, cx: &mut App) -> Option<Point<Pixels>> {
    handle
        .update(cx, |_, window, _| screen - window.bounds().origin)
        .ok()
}

fn task(
    handle: Option<AnyWindowHandle>,
    phase: &str,
    screen: Point<Pixels>,
    id: String,
    title: SharedString,
    cx: &mut App,
) {
    let hit = handle
        .and_then(|handle| Some((handle, inside(handle, screen, cx)?)))
        .and_then(|(handle, at)| crate::drops::hit_window(None, handle, at, cx));
    let mut shows: Vec<(WeakEntity<MainView>, TaskDrop)> = Vec::new();
    let mut chat = None;
    let mut dropped = None;
    if phase != "leave" {
        if let Some(hit) = hit {
            let show = |over| TaskDrop {
                id: id.clone(),
                title: title.clone(),
                over,
            };
            if let Some((owner, target)) = hit.zone {
                if let crate::state::DropTarget::Chat(pane) = &target {
                    chat = Some(pane.clone());
                } else {
                    shows.push((owner.clone(), show(Some(target.clone()))));
                }
                dropped = Some((owner, target));
            }
            if let Some(root) = hit.root {
                if !shows.iter().any(|(view, _)| *view == root) {
                    shows.push((root, show(None)));
                }
            }
        }
    }
    if phase == "drop" {
        shows.clear();
        chat = None;
    }
    let old = std::mem::take(&mut far(cx).shown.views);
    for view in old {
        if !shows.iter().any(|(shown, _)| *shown == view) {
            show_drop(&view, None, cx);
        }
    }
    far(cx).shown.views = shows.iter().map(|(view, _)| view.clone()).collect();
    for (view, drop) in shows {
        show_drop(&view, Some(drop), cx);
    }
    let was = std::mem::replace(&mut far(cx).shown.chat, chat.clone());
    crate::ai_view::show_drop_over(was, chat, cx);
    if phase != "drop" {
        return;
    }
    let Some((owner, target)) = dropped else {
        return;
    };
    match target {
        crate::state::DropTarget::Chat(pane) => {
            let added = pane.update(cx, |pane, cx| pane.attach_task(&id, title.clone(), cx));
            if added.is_err() {
                not_attached(&title, cx);
            }
        }
        target => {
            let _ = owner.update(cx, |view, cx| view.drop_task(&id, title, target, cx));
        }
    }
    if let Some(handle) = handle {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
    }
}

fn not_attached(name: &str, cx: &mut App) {
    crate::ai::shared(cx).update(cx, |s, cx| {
        s.set_error(
            Some(
                say!(
                    "「{name}」を AI bot に添えられませんでした。bot の画面が閉じています。",
                    name
                )
                .into(),
            ),
            cx,
        );
    });
}

fn workspace(
    handle: Option<AnyWindowHandle>,
    phase: &str,
    screen: Point<Pixels>,
    id: String,
    name: SharedString,
    cx: &mut App,
) {
    let chat = handle
        .filter(|_| phase != "leave")
        .and_then(|handle| Some((handle, inside(handle, screen, cx)?)))
        .and_then(|(handle, at)| crate::drops::hit_window(None, handle, at, cx))
        .and_then(|hit| hit.zone)
        .and_then(|(_, target)| match target {
            crate::state::DropTarget::Chat(pane) => Some(pane),
            _ => None,
        });
    let shown = chat.clone().filter(|_| phase == "over");
    let was = std::mem::replace(&mut far(cx).shown.chat, shown.clone());
    crate::ai_view::show_drop_over(was, shown, cx);
    if phase != "drop" {
        return;
    }
    let Some(pane) = chat else {
        return;
    };
    let added = pane.update(cx, |pane, cx| pane.attach_workspace(&id, name.clone(), cx));
    if added.is_err() {
        not_attached(&name, cx);
    }
    if let Some(handle) = handle {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
    }
}

fn show_drop(view: &WeakEntity<MainView>, drop: Option<TaskDrop>, cx: &mut App) {
    let _ = view.update(cx, |view, cx| {
        if view.task_drop != drop {
            view.task_drop = drop;
            cx.notify();
        }
    });
}

fn tab(
    handle: Option<AnyWindowHandle>,
    phase: &str,
    screen: Point<Pixels>,
    name: SharedString,
    state: Option<WindowState>,
    cx: &mut App,
) {
    let host = handle.and_then(|handle| {
        let at = inside(handle, screen, cx)?;
        Some((handle, crate::pane_host_in(handle, cx)?, at))
    });
    let next = host
        .as_ref()
        .filter(|_| phase == "over")
        .map(|(_, host, _)| host.downgrade());
    if let Some(old) = std::mem::replace(&mut far(cx).shown.tab, next.clone()) {
        if Some(&old) != next.as_ref() {
            let _ = old.update(cx, |host, cx| host.clear_tab_guest(cx));
        }
    }
    match (phase, host) {
        ("over", Some((_, host, at))) => {
            host.update(cx, |host, cx| host.show_tab_guest(name, at, cx));
        }
        ("drop", Some((handle, host, at))) => {
            let Some(state) = state else {
                return;
            };
            let moved = handle.update(cx, |_, window, cx| {
                host.update(cx, |host, cx| host.adopt_tab(&state, at, window, cx));
                window.activate_window();
            });
            if moved.is_err() {
                open_new(state, cx);
            }
        }
        ("drop", None) => {
            if let Some(state) = state {
                open_new(state, cx);
            }
        }
        _ => {}
    }
}

fn open_new(state: WindowState, cx: &mut App) {
    if let Err(error) = crate::open_main_window_anywhere(Some(state), cx) {
        crate::ai::shared(cx).update(cx, |s, cx| {
            s.set_error(
                Some(say!("ウィンドウを開けませんでした: {error}", error).into()),
                cx,
            );
        });
    }
}
