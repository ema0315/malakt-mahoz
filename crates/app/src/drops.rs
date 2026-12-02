use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gpui_kit::{
    canvas, AnyWindowHandle, App, Bounds, Global, IntoElement, Pixels, Point, Styled, WeakEntity,
    Window,
};

use crate::state::{DropTarget, MainView};

pub const PANE: u8 = 0;
pub const ROOT: u8 = 1;
pub const CHAT: u8 = 2;

struct Zone {
    bounds: Bounds<Pixels>,
    owner: WeakEntity<MainView>,
    target: Option<DropTarget>,
    others_only: bool,
    rank: u8,
}

#[derive(Default)]
pub struct Surface {
    zones: RefCell<Vec<Zone>>,
    layer: Cell<u8>,
    rank: Cell<u8>,
}

pub const RANK_SIDE: u8 = 1;
pub const RANK_PAGE: u8 = 2;
pub const RANK_PANEL: u8 = 3;
pub const RANK_SHELL: u8 = 4;

impl Surface {
    pub fn begin(&self, layer: u8) {
        self.zones.borrow_mut().clear();
        self.layer.set(layer);
        self.rank.set(0);
    }

    pub fn begin_part(&self, layer: u8, rank: u8) {
        self.zones.borrow_mut().retain(|z| z.rank != rank);
        self.layer.set(layer);
        self.rank.set(rank);
    }

    pub fn forget(&self, rank: u8) {
        self.zones.borrow_mut().retain(|z| z.rank != rank);
    }

    pub fn clear(&self) {
        self.zones.borrow_mut().clear();
    }

    pub fn mark(
        self: &Rc<Self>,
        owner: WeakEntity<MainView>,
        target: Option<DropTarget>,
        others_only: bool,
    ) -> impl IntoElement {
        let surface = self.clone();
        let rank = self.rank.get();
        canvas(
            move |bounds, window, _| {
                let bounds = bounds.intersect(&window.content_mask().bounds);
                surface.zones.borrow_mut().push(Zone {
                    bounds,
                    owner,
                    target,
                    others_only,
                    rank,
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    fn at(&self, at: Point<Pixels>) -> Option<Found> {
        let zones = self.zones.borrow();
        let zone = zones
            .iter()
            .enumerate()
            .filter(|(_, z)| z.bounds.contains(&at))
            .max_by_key(|(ix, z)| (z.rank, *ix))
            .map(|(_, z)| z)?;
        Some(Found {
            owner: zone.owner.clone(),
            target: zone.target.clone(),
            others_only: zone.others_only,
        })
    }
}

struct Found {
    owner: WeakEntity<MainView>,
    target: Option<DropTarget>,
    others_only: bool,
}

#[derive(Clone)]
struct Entry {
    window: AnyWindowHandle,
    surface: Weak<Surface>,
    view: Option<WeakEntity<MainView>>,
}

#[derive(Default)]
struct Registry(Vec<Entry>);

impl Global for Registry {}

pub fn register(
    surface: &Rc<Surface>,
    window: AnyWindowHandle,
    view: Option<WeakEntity<MainView>>,
    cx: &mut App,
) {
    let registry = cx.default_global::<Registry>();
    registry.0.retain(|e| e.surface.strong_count() > 0);
    registry.0.push(Entry {
        window,
        surface: Rc::downgrade(surface),
        view,
    });
}

pub struct Hit {
    pub other_window: bool,
    pub root: Option<WeakEntity<MainView>>,
    pub at: Point<Pixels>,
    pub zone: Option<(WeakEntity<MainView>, DropTarget)>,
}

pub fn hit(
    from: &WeakEntity<MainView>,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Hit> {
    let entries: Vec<Entry> = cx
        .try_global::<Registry>()?
        .0
        .iter()
        .filter(|e| e.surface.strong_count() > 0)
        .cloned()
        .collect();
    let own = window.window_handle();
    let own_bounds = window.bounds();
    let screen = at + own_bounds.origin;
    let mut windows = vec![(own, own_bounds)];
    for entry in &entries {
        if windows.iter().any(|(w, _)| *w == entry.window) {
            continue;
        }
        if let Ok(bounds) = entry.window.update(cx, |_, window, _| window.bounds()) {
            windows.push((entry.window, bounds));
        }
    }
    if let Some(stack) = cx.window_stack() {
        let place = |w: &AnyWindowHandle| stack.iter().position(|s| s == w).unwrap_or(usize::MAX);
        windows.sort_by_key(|(w, _)| place(w));
    }
    let (under, bounds) = windows.into_iter().find(|(_, b)| b.contains(&screen))?;
    let mut hit = hit_in(Some(from), under, screen - bounds.origin, entries);
    if let Some(hit) = hit.as_mut() {
        hit.other_window = under != own;
    }
    hit
}

pub fn hit_window(
    from: Option<&WeakEntity<MainView>>,
    under: AnyWindowHandle,
    at: Point<Pixels>,
    cx: &mut App,
) -> Option<Hit> {
    let entries: Vec<Entry> = cx
        .try_global::<Registry>()?
        .0
        .iter()
        .filter(|e| e.surface.strong_count() > 0)
        .cloned()
        .collect();
    let mut hit = hit_in(from, under, at, entries)?;
    hit.other_window = true;
    Some(hit)
}

fn hit_in(
    from: Option<&WeakEntity<MainView>>,
    under: AnyWindowHandle,
    at: Point<Pixels>,
    entries: Vec<Entry>,
) -> Option<Hit> {
    let mut surfaces: Vec<(Rc<Surface>, Option<WeakEntity<MainView>>)> = entries
        .into_iter()
        .filter(|e| e.window == under)
        .filter_map(|e| Some((e.surface.upgrade()?, e.view)))
        .collect();
    surfaces.sort_by_key(|(s, _)| std::cmp::Reverse(s.layer.get()));
    let root = surfaces
        .iter()
        .find(|(s, _)| s.layer.get() == ROOT)
        .and_then(|(_, view)| view.clone());
    let zone = surfaces
        .iter()
        .find_map(|(s, _)| s.at(at))
        .filter(|found| !(found.others_only && Some(&found.owner) == from))
        .and_then(|found| Some((found.owner, found.target?)));
    Some(Hit {
        other_window: false,
        root,
        at,
        zone,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px, size};

    fn zone(surface: &Surface, rank: u8, row: usize) {
        surface.rank.set(rank);
        surface.zones.borrow_mut().push(Zone {
            bounds: Bounds::new(point(px(0.), px(0.)), size(px(100.), px(100.))),
            owner: WeakEntity::new_invalid(),
            target: Some(DropTarget::Row(row)),
            others_only: false,
            rank,
        });
    }

    fn found(surface: &Surface) -> Option<DropTarget> {
        surface.at(point(px(10.), px(10.)))?.target
    }

    #[::core::prelude::v1::test]
    fn a_redrawn_part_forgets_only_its_own_zones() {
        let surface = Surface::default();
        surface.begin(ROOT);
        zone(&surface, RANK_PAGE, 1);
        zone(&surface, RANK_PANEL, 2);
        surface.begin_part(ROOT, RANK_PAGE);
        assert_eq!(surface.zones.borrow().len(), 1);
        assert_eq!(found(&surface), Some(DropTarget::Row(2)));
        surface.begin(ROOT);
        assert!(surface.zones.borrow().is_empty());
    }

    #[::core::prelude::v1::test]
    fn the_upper_part_wins_whatever_order_it_was_drawn_in() {
        let surface = Surface::default();
        surface.begin(ROOT);
        zone(&surface, RANK_PANEL, 2);
        zone(&surface, RANK_PAGE, 1);
        assert_eq!(found(&surface), Some(DropTarget::Row(2)));
        zone(&surface, RANK_PANEL, 3);
        assert_eq!(found(&surface), Some(DropTarget::Row(3)));
    }
}
