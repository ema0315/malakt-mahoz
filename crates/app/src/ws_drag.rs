use malakt_core::act::Act;
use malakt_words::say;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use gpui_kit::*;
use malakt_core::{Id, Workspace};

use crate::ai_view::AiPane;
use crate::state::{DropTarget, MainView};

const SLOP: f32 = 6.;
const OPEN_AFTER: Duration = Duration::from_millis(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    Before,
    Into,
    After,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spot {
    Row(Id, Zone),
    End,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub parent: Option<Id>,
    pub index: usize,
}

pub fn zone(frac: f32, can_nest: bool) -> Zone {
    if can_nest {
        if frac < 0.25 {
            Zone::Before
        } else if frac > 0.75 {
            Zone::After
        } else {
            Zone::Into
        }
    } else if frac < 0.5 {
        Zone::Before
    } else {
        Zone::After
    }
}

pub fn inside(workspaces: &[Workspace], top: &str, id: &str) -> bool {
    let parents: HashMap<&str, Option<&str>> = workspaces
        .iter()
        .map(|w| (w.id.as_str(), w.parent_id.as_deref()))
        .collect();
    let mut at = Some(id);
    for _ in 0..=workspaces.len() {
        match at {
            Some(now) if now == top => return true,
            Some(now) => at = parents.get(now).copied().flatten(),
            None => return false,
        }
    }
    false
}

pub fn root<'a>(workspaces: &'a [Workspace], id: &'a str) -> &'a str {
    let mut at = id;
    for _ in 0..workspaces.len() {
        match workspaces
            .iter()
            .find(|w| w.id == at)
            .and_then(|w| w.parent_id.as_deref())
        {
            Some(parent) => at = parent,
            None => break,
        }
    }
    at
}

pub fn expanded(workspaces: &[Workspace], collapsed: &HashSet<Id>, id: &str) -> bool {
    !collapsed.contains(id)
        && workspaces
            .iter()
            .any(|w| w.parent_id.as_deref() == Some(id))
}

pub fn plan(
    workspaces: &[Workspace],
    collapsed: &HashSet<Id>,
    dragged: &str,
    spot: &Spot,
) -> Option<Place> {
    let me = workspaces.iter().find(|w| w.id == dragged)?;
    let key = |w: &Workspace| (w.position, w.id.clone());
    let slot = |parent: Option<&str>, before: Option<&Workspace>| {
        workspaces
            .iter()
            .filter(|w| w.parent_id.as_deref() == parent && w.id != dragged)
            .filter(|w| before.is_none_or(|b| key(w) < key(b)))
            .count()
    };
    let place = match spot {
        Spot::End => Place {
            parent: None,
            index: slot(None, None),
        },
        Spot::Row(id, zone) => {
            let target = workspaces.iter().find(|w| &w.id == id)?;
            let parent = target.parent_id.as_deref();
            match zone {
                Zone::Before => Place {
                    parent: parent.map(str::to_owned),
                    index: slot(parent, Some(target)),
                },
                Zone::After if expanded(workspaces, collapsed, id) => Place {
                    parent: Some(id.clone()),
                    index: 0,
                },
                Zone::After => Place {
                    parent: parent.map(str::to_owned),
                    index: slot(parent, Some(target)) + usize::from(target.id != dragged),
                },
                Zone::Into => Place {
                    parent: Some(id.clone()),
                    index: slot(Some(id), None),
                },
            }
        }
    };
    if let Some(parent) = &place.parent {
        if inside(workspaces, dragged, parent) {
            return None;
        }
    }
    let now = Place {
        parent: me.parent_id.clone(),
        index: slot(me.parent_id.as_deref(), Some(me)),
    };
    (place != now).then_some(place)
}

#[derive(Default)]
pub struct Rows {
    rows: RefCell<Vec<(Id, Bounds<Pixels>)>>,
    end: RefCell<Option<Bounds<Pixels>>>,
}

impl Rows {
    pub fn begin(&self) {
        self.rows.borrow_mut().clear();
        self.end.borrow_mut().take();
    }

    pub fn mark(self: &std::rc::Rc<Self>, id: Id) -> impl IntoElement {
        let rows = self.clone();
        canvas(
            move |bounds, window, _| {
                let bounds = bounds.intersect(&window.content_mask().bounds);
                rows.rows.borrow_mut().push((id, bounds));
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    pub fn mark_end(self: &std::rc::Rc<Self>) -> impl IntoElement {
        let rows = self.clone();
        canvas(
            move |bounds, window, _| {
                let bounds = bounds.intersect(&window.content_mask().bounds);
                *rows.end.borrow_mut() = Some(bounds);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    fn at(&self, at: Point<Pixels>) -> Option<Option<(Id, f32)>> {
        let rows = self.rows.borrow();
        let near = rows.iter().find(|(_, b)| {
            at.x >= b.left() - px(48.)
                && at.x <= b.right()
                && at.y >= b.top() - px(2.)
                && at.y <= b.bottom() + px(2.)
        });
        if let Some((id, b)) = near {
            let height = f32::from(b.size.height).max(1.);
            let frac = (f32::from(at.y - b.top()) / height).clamp(0., 1.);
            return Some(Some((id.clone(), frac)));
        }
        self.end.borrow().filter(|b| b.contains(&at)).map(|_| None)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WsDrag {
    pub id: Id,
    pub start: Point<Pixels>,
    pub at: Point<Pixels>,
    pub moved: bool,
    pub over: Option<Spot>,
    pub wait: usize,
    pub chat: Option<WeakEntity<AiPane>>,
    pub far: Option<(crate::ipc::WinRef, Point<Pixels>)>,
}

impl MainView {
    pub fn start_ws_drag(&mut self, id: &str, at: Point<Pixels>, cx: &mut Context<Self>) {
        if self.workspace_naming.is_some() {
            return;
        }
        self.ws_drag = Some(WsDrag {
            id: id.to_owned(),
            start: at,
            at,
            moved: false,
            over: None,
            wait: 0,
            chat: None,
            far: None,
        });
        cx.notify();
    }

    pub fn dragging_ws(&self) -> bool {
        self.ws_dropped || self.ws_drag.as_ref().is_some_and(|d| d.moved)
    }

    pub fn drag_ws_at(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        let screen = window.bounds().origin + at;
        let far = match self.ws_drag.as_ref().filter(|d| d.moved) {
            Some(_) => crate::far_drag::remote_at(screen, window, cx),
            None => None,
        };
        let moved = self.ws_drag.as_ref().filter(|d| d.moved);
        if let Some(id) = moved.map(|d| d.id.clone()) {
            let carried = self.ws_carried(&id);
            crate::far_drag::over(far, screen, &carried, window, cx);
            if let Some(drag) = self.ws_drag.as_mut() {
                drag.far = far.map(|far| (far, screen));
            }
        }
        let chat = far
            .is_none()
            .then(|| crate::drops::hit(&me, at, window, cx))
            .flatten()
            .and_then(|hit| hit.zone)
            .and_then(|(_, target)| match target {
                DropTarget::Chat(pane) => Some(pane),
                _ => None,
            });
        let spot = match (&chat, far) {
            (None, None) => self.ws_rows.at(at),
            _ => None,
        };
        let waiting = self.ws_drag.as_ref().is_some_and(|d| !d.moved);
        self.drag_ws_to(at, spot, cx);
        let started = self.ws_drag.as_ref().filter(|d| waiting && d.moved);
        if let Some(id) = started.map(|d| d.id.clone()) {
            let carried = self.ws_carried(&id);
            crate::far_drag::over(None, screen, &carried, window, cx);
        }
        self.drag_ws_chat(chat, cx);
    }

    pub(crate) fn ws_carried(&self, id: &Id) -> crate::far_drag::Carried {
        let ws = self.workspaces.iter().find(|w| w.id == *id);
        crate::far_drag::Carried::Workspace {
            id: id.to_string(),
            name: self.workspace_name(Some(id)).to_string(),
            icon: ws.and_then(|w| w.icon.clone()),
            color: ws.and_then(|w| w.color.clone()),
        }
    }

    pub fn drag_ws_chat(&mut self, chat: Option<WeakEntity<AiPane>>, cx: &mut Context<Self>) {
        let Some(drag) = self.ws_drag.as_mut().filter(|d| d.moved) else {
            return;
        };
        if drag.chat == chat {
            return;
        }
        let old = std::mem::replace(&mut drag.chat, chat.clone());
        crate::ai_view::show_drop_over(old, chat, cx);
        cx.notify();
    }

    pub fn drag_ws_to(
        &mut self,
        at: Point<Pixels>,
        under: Option<Option<(Id, f32)>>,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.ws_drag.as_mut() else {
            return;
        };
        let (dx, dy) = (
            f32::from(at.x - drag.start.x),
            f32::from(at.y - drag.start.y),
        );
        if !drag.moved && dx.abs().max(dy.abs()) <= SLOP {
            return;
        }
        if !drag.moved {
            crate::far_drag::begin(cx);
            cx.notify();
        }
        drag.moved = true;
        drag.at = at;
        let dragged = drag.id.clone();
        let spot = under.map(|row| match row {
            None => Spot::End,
            Some((id, frac)) => {
                let can_nest = !inside(&self.workspaces, &dragged, &id);
                Spot::Row(id, zone(frac, can_nest))
            }
        });
        let spot = spot.filter(|s| plan(&self.workspaces, &self.collapsed, &dragged, s).is_some());
        let Some(drag) = self.ws_drag.as_mut() else {
            return;
        };
        if drag.over != spot {
            cx.notify();
            drag.over = spot.clone();
            drag.wait += 1;
            if let Some(Spot::Row(id, Zone::Into)) = &spot {
                if self.collapsed.contains(id) {
                    let (id, wait) = (id.clone(), drag.wait);
                    cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(OPEN_AFTER).await;
                        let _ = this.update(cx, |this, cx| {
                            if this.ws_drag.as_ref().is_some_and(|d| d.wait == wait) {
                                this.toggle_collapsed(&id, cx);
                            }
                        });
                    })
                    .detach();
                }
            }
        }
    }

    pub fn cancel_ws_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let drag = self.ws_drag.take();
        let moved = drag.as_ref().is_some_and(|d| d.moved);
        crate::ai_view::show_drop_over(drag.and_then(|d| d.chat), None, cx);
        if moved {
            crate::far_drag::end(cx);
            self.suppress_ws_click(cx);
        }
        cx.notify();
        moved
    }

    fn suppress_ws_click(&mut self, cx: &mut Context<Self>) {
        self.ws_dropped = true;
        let me = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = me.update(cx, |this, _| this.ws_dropped = false);
        });
    }

    pub fn finish_ws_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.ws_drag.take() else {
            return;
        };
        cx.notify();
        crate::ai_view::show_drop_over(drag.chat.clone(), None, cx);
        if !drag.moved {
            return;
        }
        self.suppress_ws_click(cx);
        if let Some((far, screen)) = drag.far {
            let carried = self.ws_carried(&drag.id);
            if !crate::far_drag::drop(far, screen, &carried, None, cx) {
                let name = self.workspace_name(Some(&drag.id));
                self.error =
                    Some(say!("「{name}」をほかのウィンドウに移せませんでした。", name).into());
            }
            return;
        }
        crate::far_drag::end(cx);
        if let Some(pane) = drag.chat {
            let name = self.workspace_name(Some(&drag.id));
            let added = pane.update(cx, |pane, cx| {
                pane.attach_workspace(&drag.id, name.clone(), cx)
            });
            if added.is_err() {
                self.error = Some(
                    say!(
                        "「{name}」を AI bot に添えられませんでした。bot の画面が閉じています。",
                        name
                    )
                    .into(),
                );
            }
            return;
        }
        let Some(spot) = drag.over else {
            return;
        };
        let Some(place) = plan(&self.workspaces, &self.collapsed, &drag.id, &spot) else {
            return;
        };
        let done = self.act(
            Act::PlaceWorkspace {
                id: drag.id.clone(),
                parent: place.parent.clone(),
                at: place.index,
            },
            cx,
        );
        if done.is_some() {
            if let Some(parent) = &place.parent {
                if self.collapsed.remove(parent) {
                    self.tree = crate::state::build_tree(&self.workspaces, &self.collapsed);
                }
            }
            self.ws_landed = Some((drag.id, self.ws_landed.as_ref().map_or(1, |(_, n)| n + 1)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{expanded, inside, plan, root, zone, Place, Spot, Zone};
    use malakt_core::Workspace;
    use std::collections::HashSet;

    fn ws(id: &str, parent: Option<&str>, position: i64) -> Workspace {
        Workspace {
            id: id.into(),
            parent_id: parent.map(Into::into),
            name: id.into(),
            date: None,
            icon: None,
            color: None,
            time_basis: None,
            position,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn sample() -> Vec<Workspace> {
        vec![
            ws("A", None, 0),
            ws("A1", Some("A"), 0),
            ws("A2", Some("A"), 1),
            ws("B", None, 1),
            ws("C", None, 2),
        ]
    }

    fn row(id: &str, zone: Zone) -> Spot {
        Spot::Row(id.into(), zone)
    }

    fn at(parent: Option<&str>, index: usize) -> Option<Place> {
        Some(Place {
            parent: parent.map(Into::into),
            index,
        })
    }

    #[test]
    fn zones_split_the_row() {
        assert_eq!(zone(0.1, true), Zone::Before);
        assert_eq!(zone(0.5, true), Zone::Into);
        assert_eq!(zone(0.9, true), Zone::After);
        assert_eq!(zone(0.4, false), Zone::Before);
        assert_eq!(zone(0.6, false), Zone::After);
    }

    #[test]
    fn reorders_among_siblings() {
        let all = sample();
        let open = HashSet::new();
        assert_eq!(plan(&all, &open, "C", &row("A", Zone::Before)), at(None, 0));
        assert_eq!(plan(&all, &open, "A", &row("C", Zone::After)), at(None, 2));
        assert_eq!(plan(&all, &open, "A", &row("C", Zone::Before)), at(None, 1));
        assert_eq!(plan(&all, &open, "A", &Spot::End), at(None, 2));
        assert_eq!(
            plan(&all, &open, "A2", &row("A1", Zone::Before)),
            at(Some("A"), 0)
        );
    }

    #[test]
    fn nests_and_unnests() {
        let all = sample();
        let open = HashSet::new();
        assert_eq!(
            plan(&all, &open, "C", &row("B", Zone::Into)),
            at(Some("B"), 0)
        );
        assert_eq!(
            plan(&all, &open, "C", &row("A", Zone::Into)),
            at(Some("A"), 2)
        );
        assert_eq!(
            plan(&all, &open, "C", &row("A", Zone::After)),
            at(Some("A"), 0)
        );
        let closed: HashSet<String> = ["A".to_string()].into();
        assert_eq!(
            plan(&all, &closed, "C", &row("A", Zone::After)),
            at(None, 1)
        );
        assert_eq!(plan(&all, &open, "A1", &row("B", Zone::After)), at(None, 2));
        assert_eq!(plan(&all, &open, "A1", &Spot::End), at(None, 3));
        assert_eq!(
            plan(&all, &open, "B", &row("A2", Zone::Before)),
            at(Some("A"), 1)
        );
    }

    #[test]
    fn refuses_itself_descendants_and_no_change() {
        let all = sample();
        let open = HashSet::new();
        assert_eq!(plan(&all, &open, "A", &row("A", Zone::Into)), None);
        assert_eq!(plan(&all, &open, "A", &row("A1", Zone::Into)), None);
        assert_eq!(plan(&all, &open, "A", &row("A2", Zone::After)), None);
        assert_eq!(plan(&all, &open, "A", &row("A", Zone::Before)), None);
        assert_eq!(
            plan(&all, &open, "B", &row("A2", Zone::After)),
            at(Some("A"), 2)
        );
        assert_eq!(plan(&all, &open, "B", &row("B", Zone::After)), None);
        assert_eq!(plan(&all, &open, "C", &row("B", Zone::After)), None);
        assert_eq!(plan(&all, &open, "C", &Spot::End), None);
        assert_eq!(plan(&all, &open, "A2", &row("A", Zone::Into)), None);
        assert_eq!(plan(&all, &open, "missing", &Spot::End), None);
    }

    #[test]
    fn knows_descendants_and_open_rows() {
        let all = sample();
        assert!(inside(&all, "A", "A"));
        assert!(inside(&all, "A", "A2"));
        assert!(!inside(&all, "A1", "A"));
        assert!(!inside(&all, "B", "C"));
        assert!(expanded(&all, &HashSet::new(), "A"));
        assert!(!expanded(&all, &["A".to_string()].into(), "A"));
        assert!(!expanded(&all, &HashSet::new(), "B"));
    }

    #[test]
    fn root_is_the_top_ancestor() {
        let all = sample();
        assert_eq!(root(&all, "A2"), "A");
        assert_eq!(root(&all, "B"), "B");
        assert_eq!(root(&all, "q7xk2mvp"), "q7xk2mvp");
    }
}
