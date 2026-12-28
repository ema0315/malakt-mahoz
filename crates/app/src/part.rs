use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::*;

pub const OWED: Duration = Duration::from_millis(500);

const NEARLY_ONE: f32 = 1. - 1. / 4096.;

thread_local! {
    static QUIET: Cell<u64> = const { Cell::new(0) };
    static QUIETED: std::cell::RefCell<std::collections::HashSet<EntityId>> = Default::default();
    static FULL: Cell<u64> = const { Cell::new(0) };
    static LIVE: Cell<bool> = const { Cell::new(false) };
    static ROWS_DRAWN: Cell<u64> = const { Cell::new(0) };
}

pub fn redraw_counts() -> (u64, u64) {
    (ROWS_DRAWN.with(Cell::get), FULL.with(Cell::get))
}

pub fn live_now_ms() -> i64 {
    LIVE.with(|live| live.set(true));
    malakt_core::now_ms()
}

pub fn quiet_redraw<T: 'static>(view: &Entity<T>, cx: &mut App) {
    QUIET.with(|quiet| quiet.set(quiet.get() + 1));
    QUIETED.with(|quieted| quieted.borrow_mut().insert(view.entity_id()));
    view.update(cx, |_, cx| cx.notify());
}

pub fn observe_shown<V: 'static, T: 'static, K: PartialEq + 'static>(
    view: &Entity<T>,
    shown: impl Fn(&T, &App) -> K + 'static,
    cx: &mut Context<V>,
) -> Subscription {
    let mut last = shown(view.read(cx), cx);
    cx.observe(view, move |_, view, cx| {
        let now = shown(view.read(cx), cx);
        if now != last {
            last = now;
            cx.notify();
        }
    })
}

pub type Draw<V> = fn(&mut V, &mut Window, &mut Context<V>) -> AnyElement;

pub struct Part<V: 'static> {
    owner: WeakEntity<V>,
    draw: Draw<V>,
}

impl<V: 'static> Render for Part<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let draw = self.draw;
        self.owner
            .update(cx, |owner, cx| draw(owner, window, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

pub type KeyedDraw<V> = fn(&mut V, u64, &mut Window, &mut Context<V>) -> AnyElement;

pub struct KeyedPart<V: 'static> {
    owner: WeakEntity<V>,
    draw: KeyedDraw<V>,
    key: u64,
}

impl<V: 'static> Render for KeyedPart<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (draw, key) = (self.draw, self.key);
        self.owner
            .update(cx, |owner, cx| draw(owner, key, window, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

pub struct Parts<V: 'static> {
    parts: Vec<Entity<Part<V>>>,
    keyed: HashMap<u64, Entity<KeyedPart<V>>>,
    keyed_placed: std::collections::HashSet<u64>,
    keyed_turn: bool,
    watching: HashMap<EntityId, (AnyWeakEntity, Subscription)>,
    local: Rc<Cell<bool>>,
    all: bool,
    reuse: bool,
    owed: Option<Task<()>>,
    turn: bool,
    placed: Vec<bool>,
    frames: u64,
    seen_quiet: u64,
    kept: bool,
}

impl<V: 'static> Default for Parts<V> {
    fn default() -> Self {
        Self {
            parts: Vec::new(),
            keyed: HashMap::new(),
            keyed_placed: Default::default(),
            keyed_turn: false,
            watching: HashMap::new(),
            local: Rc::new(Cell::new(false)),
            all: true,
            reuse: false,
            owed: None,
            turn: false,
            placed: Vec::new(),
            frames: 0,
            seen_quiet: QUIET.with(Cell::get),
            kept: false,
        }
    }
}

impl<V: 'static> Parts<V> {
    pub fn begin(&mut self, window: &Window, cx: &mut Context<V>) -> bool {
        let inside = window.redrawn_for_descendant(cx.entity_id());
        self.begin_inside(inside, true, cx)
    }

    pub fn begin_in(&mut self, host: EntityId, window: &Window, cx: &mut Context<V>) -> bool {
        let inside = window.redrawn_for_descendant(host);
        self.begin_inside(inside, false, cx)
    }

    fn begin_inside(&mut self, inside: bool, counted: bool, cx: &mut Context<V>) -> bool {
        self.frames += 1;
        let local = self.local.replace(false);
        let all = std::mem::take(&mut self.all);
        let quiet = QUIET.with(Cell::get);
        let quiet = std::mem::replace(&mut self.seen_quiet, quiet) != quiet;
        QUIETED.with(|quieted| quieted.borrow_mut().clear());
        let kept = std::mem::take(&mut self.kept);
        self.reuse = (local || quiet || inside || kept) && !all;
        self.placed.iter_mut().for_each(|p| *p = false);
        let placed = std::mem::take(&mut self.keyed_placed);
        self.keyed.retain(|key, _| placed.contains(key));
        if !self.reuse || local {
            self.keyed_turn = !self.keyed_turn;
        }
        if !self.reuse {
            self.owed = None;
            self.turn = !self.turn;
            if counted {
                FULL.with(|full| full.set(full.get() + 1));
            }
        } else if local && !inside && self.owed.is_none() {
            self.owed = Some(cx.spawn(async move |owner, cx| {
                cx.background_executor().timer(OWED).await;
                let _ = owner.update(cx, |_, cx| cx.notify());
            }));
        }
        self.reuse
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn reusing(&self) -> bool {
        self.reuse
    }

    pub fn placed(&self, ix: usize) -> bool {
        self.placed.get(ix).copied().unwrap_or(false)
    }

    pub fn redraw(&mut self) {
        self.all = true;
    }

    pub fn keep(&mut self) {
        self.kept = true;
    }

    pub fn get(&mut self, ix: usize, draw: Draw<V>, cx: &mut Context<V>) -> Entity<Part<V>> {
        while self.parts.len() <= ix {
            let owner = cx.entity().downgrade();
            let part = cx.new(|_| Part { owner, draw });
            self.watch(&part, cx);
            self.parts.push(part);
        }
        let part = self.parts[ix].clone();
        part.update(cx, |p, _| p.draw = draw);
        part
    }

    pub fn part_id(&self, ix: usize) -> Option<EntityId> {
        self.parts.get(ix).map(Entity::entity_id)
    }

    pub fn redraw_part(&self, ix: usize, cx: &mut Context<V>) {
        if let Some(part) = self.parts.get(ix) {
            part.update(cx, |_, cx| cx.notify());
        }
    }

    pub fn watch<T: 'static>(&mut self, view: &Entity<T>, cx: &mut Context<V>) {
        let id = view.entity_id();
        if self.watching.contains_key(&id) {
            return;
        }
        self.watching
            .retain(|_, (weak, _)| weak.upgrade().is_some());
        let local = self.local.clone();
        let sub = cx.observe(view, move |_, view, _| {
            if !QUIETED.with(|quieted| quieted.borrow().contains(&view.entity_id())) {
                local.set(true);
            }
        });
        self.watching.insert(id, (view.downgrade().into(), sub));
    }

    pub fn place(
        &mut self,
        ix: usize,
        draw: Draw<V>,
        style: StyleRefinement,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let part = self.get(ix, draw, cx);
        if self.placed.len() <= ix {
            self.placed.resize(ix + 1, false);
        }
        self.placed[ix] = true;
        self.view(part, style)
    }

    pub fn place_keyed(
        &mut self,
        key: u64,
        draw: KeyedDraw<V>,
        style: StyleRefinement,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let part = match self.keyed.get(&key) {
            Some(part) => part.clone(),
            None => {
                let owner = cx.entity().downgrade();
                let part = cx.new(|_| KeyedPart { owner, draw, key });
                self.keyed.insert(key, part.clone());
                part
            }
        };
        part.update(cx, |p, _| p.draw = draw);
        self.keyed_placed.insert(key);
        let mut frame = div();
        frame.style().refine(&style);
        frame
            .opacity(if self.keyed_turn { 1. } else { NEARLY_ONE })
            .child(part.cached(full()).keep_when_outer_redraws())
            .into_any_element()
    }

    pub fn view<T: Render>(&self, view: Entity<T>, style: StyleRefinement) -> AnyElement {
        let mut frame = div();
        frame.style().refine(&style);
        frame
            .opacity(if self.turn { 1. } else { NEARLY_ONE })
            .child(view.cached(full()))
            .into_any_element()
    }

    pub fn pane<T: Render>(&self, view: Entity<T>) -> AnyElement {
        div()
            .size_full()
            .opacity(if self.turn { 1. } else { NEARLY_ONE })
            .child(view.cached(full()).keep_when_outer_redraws())
            .into_any_element()
    }
}

pub type RowDraw<V> = fn(&mut V, usize, &mut Window, &mut Context<V>) -> AnyElement;

type Measured = (u64, Pixels, Vec<Bounds<Pixels>>);

pub struct Row<V: 'static> {
    owner: WeakEntity<V>,
    draw: RowDraw<V>,
    key: usize,
    live: bool,
}

impl<V: 'static> Render for Row<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (draw, key) = (self.draw, self.key);
        ROWS_DRAWN.with(|n| n.set(n.get() + 1));
        let outer = LIVE.with(|live| live.replace(false));
        let element = self
            .owner
            .update(cx, |owner, cx| draw(owner, key, window, cx))
            .unwrap_or_else(|_| div().into_any_element());
        self.live = LIVE.with(|live| live.replace(outer));
        element
    }
}

pub struct Rows<V: 'static> {
    rows: Vec<Entity<Row<V>>>,
    epoch: u64,
    all: bool,
    fresh: bool,
    seen_full: u64,
    shown: usize,
    measured: Rc<std::cell::RefCell<Measured>>,
    near: Option<Bounds<Pixels>>,
    scroll: Option<ScrollHandle>,
    offset: Pixels,
    last_viewport: Option<Bounds<Pixels>>,
    force: std::collections::HashSet<usize>,
    spaced: Vec<usize>,
    owner: Option<EntityId>,
    waking: Option<EntityId>,
    margin: f32,
    reads: bool,
    own: bool,
    end: Rc<Cell<Option<Option<Pixels>>>>,
}

impl<V: 'static> Default for Rows<V> {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            epoch: 0,
            all: true,
            fresh: true,
            seen_full: FULL.with(Cell::get),
            shown: 0,
            measured: Default::default(),
            near: None,
            scroll: None,
            offset: px(0.),
            last_viewport: None,
            force: Default::default(),
            spaced: Vec::new(),
            owner: None,
            waking: None,
            margin: 1.,
            reads: false,
            own: false,
            end: Default::default(),
        }
    }
}

impl<V: 'static> Rows<V> {
    pub fn keep_the_end_in_view(&self) {
        self.end.set(Some(None));
    }

    pub fn let_the_end_go(&self) {
        self.end.set(None);
    }

    pub fn begin(&mut self, scroll: Option<&ScrollHandle>) {
        self.scroll = scroll.cloned();
        self.begin_at(
            scroll.map(ScrollHandle::bounds),
            scroll.map_or(px(0.), |s| s.offset().y),
        );
    }

    fn begin_at(&mut self, viewport: Option<Bounds<Pixels>>, offset: Pixels) {
        self.offset = offset;
        let full = FULL.with(Cell::get);
        let full = std::mem::replace(&mut self.seen_full, full) != full;
        if std::mem::take(&mut self.all) || (full && !self.own) {
            self.epoch += 1;
        }
        self.shown = 0;
        self.spaced.clear();
        let viewport = viewport.filter(|v| v.size.width > px(0.) && v.size.height > px(0.));
        let last = std::mem::replace(&mut self.last_viewport, viewport);
        let same_width = last
            .zip(viewport)
            .is_some_and(|(a, b)| a.size.width == b.size.width);
        let fresh = std::mem::take(&mut self.fresh);
        self.near = viewport.filter(|_| same_width && !fresh);
    }

    pub fn redraw(&mut self) {
        self.all = true;
    }

    pub fn redraw_every_row(&mut self) {
        self.all = true;
        self.fresh = true;
    }

    pub fn keep_through_full_redraws(&mut self) {
        self.own = true;
    }

    pub fn redraw_on_reads(&mut self) {
        self.reads = true;
    }

    pub fn keep_near(&mut self, viewports: f32) {
        self.margin = viewports;
    }

    pub fn wake(&mut self, view: Option<EntityId>) {
        self.waking = view;
    }

    pub fn redraw_keys(&self, redrawn: impl Fn(usize) -> bool, cx: &mut App) {
        for row in &self.rows[..self.shown.min(self.rows.len())] {
            if redrawn(row.read(cx).key) {
                row.update(cx, |_, cx| cx.notify());
            }
        }
    }

    pub fn spacers(&self) -> usize {
        self.spaced.len()
    }

    pub fn tops(&self, cx: &App) -> Vec<(usize, Pixels, Pixels)> {
        self.content_tops(cx).unwrap_or_default()
    }

    pub fn redraw_from(&mut self, item: usize, cx: &mut App) {
        let shown = self.shown.min(self.rows.len());
        let keys: Vec<usize> = self.rows[..shown]
            .iter()
            .map(|row| row.read(cx).key)
            .collect();
        let from = keys.iter().rposition(|&key| key <= item).unwrap_or(0);
        for ix in from..shown {
            self.force.insert(ix);
            self.rows[ix].update(cx, |_, cx| cx.notify());
        }
    }

    pub fn place(
        &mut self,
        ix: usize,
        key: usize,
        draw: RowDraw<V>,
        cx: &mut Context<V>,
    ) -> AnyElement {
        self.owner = Some(cx.entity_id());
        if let Some(space) = self.far(ix, key, cx) {
            self.shown = self.shown.max(ix + 1);
            self.spaced.push(ix);
            return space;
        }
        self.force.remove(&ix);
        let owner = cx.entity().downgrade();
        let fresh = |cx: &mut Context<V>| {
            cx.new(|_| Row {
                owner: owner.clone(),
                draw,
                key,
                live: false,
            })
        };
        if self.rows.len() <= ix {
            self.rows.resize_with(ix + 1, || fresh(cx));
        } else if self.rows[ix].read(cx).key != key {
            self.rows[ix] = fresh(cx);
        } else {
            self.rows[ix].update(cx, |row, _| row.draw = draw);
        }
        self.shown = self.shown.max(ix + 1);
        let mut style = StyleRefinement::default();
        style.size.width = Some(relative(1.).into());
        let mut row = self.rows[ix].clone().cached(style).fit(self.epoch);
        if self.own {
            row = row.keep_through_faint_fades();
        }
        if self.reads {
            row.redraw_on_reads().into_any_element()
        } else {
            row.into_any_element()
        }
    }

    fn far(&self, ix: usize, key: usize, cx: &App) -> Option<AnyElement> {
        let near = self.near?;
        if self.force.contains(&ix) || self.rows.get(ix)?.read(cx).key != key {
            return None;
        }
        let measured = self.measured.borrow();
        let bounds = *measured.2.get(ix)?;
        let moved = self.offset - measured.1;
        let (top, bottom) = (bounds.top() + moved, bounds.bottom() + moved);
        let margin = near.size.height * self.margin;
        let far = bottom < near.top() - margin || top > near.bottom() + margin;
        far.then(|| div().into_any_element())
    }

    pub fn list(&self, rows: Vec<AnyElement>) -> Div {
        let measured = self.measured.clone();
        let (epoch, scroll, offset) = (self.epoch, self.scroll.clone(), self.offset);
        let owner = self.waking.or(self.owner);
        let end = self.end.clone();
        let before = self.measured.borrow().2.clone();
        let spaced =
            |ix: &usize| self.spaced.binary_search(ix).is_ok() && before.get(*ix).is_some();
        let mut children = Vec::new();
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut rows = rows.into_iter().enumerate().peekable();
        while let Some((ix, row)) = rows.next() {
            if !spaced(&ix) {
                children.push(row);
                runs.push((ix, ix));
                continue;
            }
            let mut end = ix;
            while let Some((next, _)) = rows.next_if(|(next, _)| spaced(next)) {
                end = next;
            }
            let height = before[end].bottom() - before[ix].top();
            children.push(div().w_full().h(height).into_any_element());
            runs.push((ix, end));
        }
        let spaces: Vec<usize> = runs
            .iter()
            .enumerate()
            .filter(|(_, (ix, _))| spaced(ix))
            .map(|(child, _)| child)
            .collect();
        div()
            .flex()
            .flex_col()
            .w_full()
            .children(children)
            .on_children_prepainted(move |bounds, _, cx| {
                if let Some((scroll, kept)) = scroll.as_ref().zip(end.get()) {
                    let now = scroll.offset().y;
                    if now + scroll.max_offset().y <= px(4.) {
                        end.set(Some(Some(now)));
                    } else if kept.is_none_or(|kept| (now - kept).abs() < px(0.5)) {
                        scroll.scroll_to_bottom();
                        if let Some(owner) = owner {
                            cx.defer(move |cx| cx.notify(owner));
                        }
                    } else {
                        end.set(None);
                    }
                }
                let at = scroll.as_ref().map_or(offset, |s| s.offset().y);
                let seen = scroll
                    .as_ref()
                    .map(ScrollHandle::bounds)
                    .is_some_and(|seen| {
                        spaces
                            .iter()
                            .filter_map(|child| bounds.get(*child))
                            .any(|space| space.bottom() > seen.top() && space.top() < seen.bottom())
                    });
                if let Some(owner) = owner.filter(|_| seen) {
                    cx.defer(move |cx| cx.notify(owner));
                }
                let mut each = Vec::with_capacity(before.len().max(bounds.len()));
                for (child, (start, end)) in bounds.iter().zip(&runs) {
                    if start == end {
                        each.push(*child);
                        continue;
                    }
                    let moved = child.origin - before[*start].origin;
                    each.extend(before[*start..=*end].iter().map(|row| {
                        let mut row = *row;
                        row.origin += moved;
                        row
                    }));
                }
                *measured.borrow_mut() = (epoch, at, each)
            })
    }

    fn content_tops(&self, cx: &App) -> Option<Vec<(usize, Pixels, Pixels)>> {
        let viewport = self.last_viewport?;
        let measured = self.measured.borrow();
        let origin = viewport.top() + measured.1;
        Some(
            measured
                .2
                .iter()
                .zip(&self.rows)
                .map(|(bounds, row)| {
                    (
                        row.read(cx).key,
                        bounds.top() - origin,
                        bounds.bottom() - origin,
                    )
                })
                .collect(),
        )
    }

    pub fn anchor(&self, offset: Pixels, cx: &App) -> Option<(usize, Pixels)> {
        let seen = -offset;
        self.content_tops(cx)?
            .into_iter()
            .find(|(_, _, bottom)| *bottom > seen)
            .map(|(key, top, _)| (key, seen - top))
    }

    pub fn offset_of(&self, key: usize, below: Pixels, cx: &App) -> Option<Pixels> {
        self.content_tops(cx)?
            .into_iter()
            .find(|(k, _, _)| *k == key)
            .map(|(_, top, _)| -(top + below))
    }

    pub fn live(&self, cx: &App) -> Vec<Entity<Row<V>>> {
        self.rows[..self.shown.min(self.rows.len())]
            .iter()
            .filter(|row| row.read(cx).live)
            .cloned()
            .collect()
    }
}

pub fn full() -> StyleRefinement {
    let mut style = StyleRefinement::default();
    style.size.width = Some(relative(1.).into());
    style.size.height = Some(relative(1.).into());
    style
}

#[cfg(test)]
mod tests {
    use super::{full, Parts, Rows, OWED};
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{
        canvas, div, px, AnyElement, AppContext, Context, IntoElement, ParentElement, Render,
        Styled, Subscription, TestAppContext, Window, WindowHandle,
    };
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::rc::Rc;

    struct Owner {
        parts: Parts<Owner>,
        drawn: Rc<Cell<usize>>,
        moving: bool,
        _subs: Vec<Subscription>,
    }

    fn draw_part(owner: &mut Owner, window: &mut Window, _: &mut Context<Owner>) -> AnyElement {
        owner.drawn.set(owner.drawn.get() + 1);
        if owner.moving {
            window.request_animation_frame();
        }
        div().size_full().into_any_element()
    }

    impl Render for Owner {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.parts.begin(window, cx);
            let part = self.parts.place(0, draw_part, full(), cx);
            div().size_full().child(part)
        }
    }

    fn open(cx: &mut TestAppContext) -> (WindowHandle<Owner>, Rc<Cell<usize>>) {
        let drawn = Rc::new(Cell::new(0));
        let window = cx.add_window({
            let drawn = drawn.clone();
            move |_, cx| Owner {
                parts: Parts::default(),
                drawn,
                moving: false,
                _subs: vec![cx.observe_self(|this: &mut Owner, _| this.parts.redraw())],
            }
        });
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .unwrap();
        (window, drawn)
    }

    fn next_frame(cx: &mut TestAppContext, window: WindowHandle<Owner>) {
        cx.update_window(window.into(), |_, window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        })
        .unwrap();
    }

    fn reusing(cx: &mut TestAppContext, window: WindowHandle<Owner>) -> bool {
        window.update(cx, |o, _, _| o.parts.reusing()).unwrap()
    }

    fn start_moving(cx: &mut TestAppContext, window: WindowHandle<Owner>) {
        window
            .update(cx, |o, _, cx| {
                o.moving = true;
                cx.notify();
            })
            .unwrap();
        assert!(!reusing(cx, window));
        next_frame(cx, window);
        assert!(reusing(cx, window));
    }

    #[gpui_kit::test]
    fn a_moving_part_draws_only_itself(cx: &mut TestAppContext) {
        let (window, drawn) = open(cx);
        start_moving(cx, window);
        let before = drawn.get();
        for _ in 0..5 {
            next_frame(cx, window);
            assert!(reusing(cx, window));
        }
        assert_eq!(drawn.get(), before + 5);
    }

    #[gpui_kit::test]
    fn an_owner_change_redraws_every_part(cx: &mut TestAppContext) {
        let (window, drawn) = open(cx);
        let before = drawn.get();
        window.update(cx, |_, _, cx| cx.notify()).unwrap();
        next_frame(cx, window);
        assert!(drawn.get() > before);
        assert!(!reusing(cx, window));
    }

    #[gpui_kit::test]
    fn a_changed_model_redraws_the_parts_that_read_it(cx: &mut TestAppContext) {
        struct Reader {
            parts: Parts<Reader>,
            model: gpui_kit::Entity<u32>,
            seen: Rc<RefCell<Vec<(usize, u32)>>>,
            moving: bool,
        }
        fn moving(r: &mut Reader, window: &mut Window, _: &mut Context<Reader>) -> AnyElement {
            r.seen.borrow_mut().push((0, 0));
            if r.moving {
                window.request_animation_frame();
            }
            div().size_full().into_any_element()
        }
        fn reading(r: &mut Reader, _: &mut Window, cx: &mut Context<Reader>) -> AnyElement {
            let value = *r.model.read(cx);
            r.seen.borrow_mut().push((1, value));
            div().size_full().into_any_element()
        }
        fn idle(r: &mut Reader, _: &mut Window, _: &mut Context<Reader>) -> AnyElement {
            r.seen.borrow_mut().push((2, 0));
            div().size_full().into_any_element()
        }
        impl Render for Reader {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                self.parts.begin(window, cx);
                let a = self.parts.place(0, moving, full(), cx);
                let b = self.parts.place(1, reading, full(), cx);
                let c = self.parts.place(2, idle, full(), cx);
                div().size_full().child(a).child(b).child(c)
            }
        }
        let seen: Rc<RefCell<Vec<(usize, u32)>>> = Default::default();
        let model = cx.new(|_| 0u32);
        let window = cx.add_window({
            let (seen, model) = (seen.clone(), model.clone());
            move |_, _| Reader {
                parts: Parts::default(),
                model,
                seen,
                moving: false,
            }
        });
        let frame = |cx: &mut TestAppContext| {
            cx.update_window(window.into(), |_, window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            })
            .unwrap();
        };
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .unwrap();
        window
            .update(cx, |r, _, cx| {
                r.moving = true;
                cx.notify();
            })
            .unwrap();
        frame(cx);
        seen.borrow_mut().clear();
        model.update(cx, |value, cx| {
            *value = 7;
            cx.notify();
        });
        frame(cx);
        assert!(window.update(cx, |r, _, _| r.parts.reusing()).unwrap());
        let drawn = seen.borrow().clone();
        assert!(
            drawn.contains(&(1, 7)),
            "というのは時々我々を捕えて煮て食: {drawn:?}"
        );
        assert!(
            !drawn.iter().any(|(ix, _)| *ix == 2),
            "だかフワフワした感じがあ: {drawn:?}"
        );
        window.update(cx, |r, _, _| r.moving = false).unwrap();
        frame(cx);
        seen.borrow_mut().clear();
        cx.executor().advance_clock(OWED * 2);
        cx.run_until_parked();
        frame(cx);
        assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
    }

    #[gpui_kit::test]
    fn a_quiet_redraw_draws_only_that_view(cx: &mut TestAppContext) {
        let (window, drawn) = open(cx);
        let part = window
            .update(cx, |o, _, cx| o.parts.get(0, draw_part, cx))
            .unwrap();
        let frame = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            cx.simulate_window_frame(window.into());
        };
        frame(cx);
        let frames = window.update(cx, |o, _, _| o.parts.frames()).unwrap();
        let before = drawn.get();
        cx.update(|cx| super::quiet_redraw(&part, cx));
        frame(cx);
        assert!(reusing(cx, window));
        assert_eq!(drawn.get(), before + 1);
        cx.executor().advance_clock(OWED * 2);
        frame(cx);
        assert_eq!(
            window.update(cx, |o, _, _| o.parts.frames()).unwrap(),
            frames + 1
        );
    }

    struct Block {
        rows: Rows<Block>,
    }

    fn draw_block(_: &mut Block, key: usize, _: &mut Window, _: &mut Context<Block>) -> AnyElement {
        div()
            .w_full()
            .h(px(10.))
            .bg(gpui_kit::rgb(0x102030 + key as u32))
            .into_any_element()
    }

    impl Render for Block {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut rows = std::mem::take(&mut self.rows);
            rows.begin(None);
            let list = (0..3)
                .map(|key| rows.place(key, key, draw_block, cx))
                .collect::<Vec<_>>();
            let list = rows.list(list);
            self.rows = rows;
            div().size_full().child(list)
        }
    }

    struct Above {
        lines: usize,
        block: gpui_kit::Entity<Block>,
    }

    impl Render for Above {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let lines = (0..self.lines).map(|_| {
                div()
                    .absolute()
                    .top_0()
                    .size(px(4.))
                    .bg(gpui_kit::rgb(0xff0000))
            });
            div()
                .size_full()
                .children(lines)
                .child(self.block.clone().cached(full()))
        }
    }

    #[gpui_kit::test]
    fn kept_rows_paint_their_own_picture_after_the_view_around_them_was_reused(
        cx: &mut TestAppContext,
    ) {
        let block = cx.new(|_| Block {
            rows: Rows::default(),
        });
        let window = cx.add_window({
            let block = block.clone();
            move |_, _| Above { lines: 1, block }
        });
        let painted = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                format!("{:?}", window.painted_quads())
            })
            .unwrap()
        };
        painted(cx);
        window
            .update(cx, |above, _, cx| {
                above.lines = 3;
                cx.notify();
            })
            .unwrap();
        let reused = painted(cx);
        block.update(cx, |_, cx| cx.notify());
        assert_eq!(painted(cx), reused);
    }

    struct Hollow {
        rows: Rows<Hollow>,
    }

    fn draw_hollow(
        _: &mut Hollow,
        key: usize,
        _: &mut Window,
        _: &mut Context<Hollow>,
    ) -> AnyElement {
        div()
            .w_full()
            .h(px(10.))
            .rounded(px(4.))
            .overflow_hidden()
            .children((key == 1).then(|| div().size_full().bg(gpui_kit::rgb(0x102030))))
            .into_any_element()
    }

    impl Render for Hollow {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut rows = std::mem::take(&mut self.rows);
            rows.begin(None);
            let list = (0..3)
                .map(|key| rows.place(key, key, draw_hollow, cx))
                .collect::<Vec<_>>();
            let list = rows.list(list);
            self.rows = rows;
            div().size_full().child(list)
        }
    }

    #[gpui_kit::test]
    fn kept_rows_with_empty_round_corners_do_not_pile_up(cx: &mut TestAppContext) {
        let window = cx.add_window(|_, _| Hollow {
            rows: Rows::default(),
        });
        let kept = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                window.round_clips()
            })
            .unwrap()
        };
        assert_eq!(kept(cx), 1);
        let drawn = super::redraw_counts().0;
        for _ in 0..4 {
            window.update(cx, |_, _, cx| cx.notify()).unwrap();
            assert_eq!(kept(cx), 1);
        }
        assert_eq!(super::redraw_counts().0, drawn);
    }

    struct Inner;

    impl Render for Inner {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().bg(gpui_kit::rgb(0x102030))
        }
    }

    struct Middle {
        inner: gpui_kit::Entity<Inner>,
    }

    impl Render for Middle {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.inner.clone().cached(full()))
        }
    }

    struct Titled {
        middle: gpui_kit::Entity<Middle>,
    }

    impl Render for Titled {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child("q7xk2mvp")
                .child(self.middle.clone().cached(full()))
        }
    }

    #[gpui_kit::test]
    fn a_cached_view_is_reused_inside_a_reused_view_that_follows_text(cx: &mut TestAppContext) {
        let inner = cx.new(|_| Inner);
        let middle = cx.new(|_| Middle { inner });
        let window = cx.add_window({
            let middle = middle.clone();
            move |_, _| Titled { middle }
        });
        let painted = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            cx.update_window(window.into(), |_, window, cx| {
                window.draw(cx).clear(cx);
                format!("{:?}", window.painted_quads())
            })
            .unwrap()
        };
        let first = painted(cx);
        window.update(cx, |_, _, cx| cx.notify()).unwrap();
        assert_eq!(painted(cx), first);
        middle.update(cx, |_, cx| cx.notify());
        assert_eq!(painted(cx), first);
    }

    struct List {
        rows: Rows<List>,
        heights: Vec<f32>,
        live: usize,
        viewport: Option<gpui_kit::Bounds<gpui_kit::Pixels>>,
        offset: gpui_kit::Pixels,
        drawn: Rc<RefCell<Vec<usize>>>,
        placed: Rc<RefCell<HashMap<usize, (f32, f32)>>>,
        _subs: Vec<Subscription>,
    }

    fn draw_row(list: &mut List, key: usize, _: &mut Window, _: &mut Context<List>) -> AnyElement {
        list.drawn.borrow_mut().push(key);
        if key == list.live {
            super::live_now_ms();
        }
        let placed = list.placed.clone();
        div()
            .w_full()
            .h(px(list.heights[key]))
            .child(
                canvas(
                    move |bounds, _, _| {
                        placed.borrow_mut().insert(
                            key,
                            (f32::from(bounds.top()), f32::from(bounds.size.height)),
                        );
                    },
                    |_, _, _, _| (),
                )
                .size_full(),
            )
            .into_any_element()
    }

    impl Render for List {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut rows = std::mem::take(&mut self.rows);
            rows.begin_at(self.viewport, self.offset);
            let list = (0..self.heights.len())
                .map(|key| rows.place(key, key, draw_row, cx))
                .collect::<Vec<_>>();
            let list = rows.list(list);
            self.rows = rows;
            div().size_full().child(div().mt(self.offset).child(list))
        }
    }

    type Drawn = Rc<RefCell<Vec<usize>>>;
    type Placed = Rc<RefCell<HashMap<usize, (f32, f32)>>>;

    fn open_list(cx: &mut TestAppContext) -> (WindowHandle<List>, Drawn, Placed) {
        let drawn: Drawn = Default::default();
        let placed: Placed = Default::default();
        let window = cx.add_window({
            let (drawn, placed) = (drawn.clone(), placed.clone());
            move |_, cx| List {
                rows: Rows::default(),
                heights: vec![10., 30., 20.],
                live: 1,
                viewport: None,
                offset: px(0.),
                drawn,
                placed,
                _subs: vec![cx.observe_self(|this: &mut List, _| this.rows.redraw())],
            }
        });
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .unwrap();
        (window, drawn, placed)
    }

    fn next_list_frame(cx: &mut TestAppContext, window: WindowHandle<List>) {
        cx.update_window(window.into(), |_, window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn rows_fit_their_contents_and_redraw_alone(cx: &mut TestAppContext) {
        let (window, drawn, placed) = open_list(cx);
        let tops = |placed: &Placed| {
            let placed = placed.borrow();
            (0..3).map(|key| placed[&key]).collect::<Vec<_>>()
        };
        assert_eq!(tops(&placed), vec![(0., 10.), (10., 30.), (40., 20.)]);

        let live = window.update(cx, |l, _, cx| l.rows.live(cx)).unwrap();
        assert_eq!(live.len(), 1);
        drawn.borrow_mut().clear();
        cx.update(|cx| super::quiet_redraw(&live[0], cx));
        next_list_frame(cx, window);
        assert_eq!(*drawn.borrow(), vec![1]);
        assert_eq!(tops(&placed), vec![(0., 10.), (10., 30.), (40., 20.)]);

        drawn.borrow_mut().clear();
        window
            .update(cx, |l, _, cx| {
                l.heights[0] = 25.;
                cx.notify();
            })
            .unwrap();
        next_list_frame(cx, window);
        assert_eq!(*drawn.borrow(), vec![0, 1, 2]);
        assert_eq!(tops(&placed), vec![(0., 25.), (25., 30.), (55., 20.)]);
    }

    #[gpui_kit::test]
    fn a_changed_model_redraws_only_the_rows_that_read_it(cx: &mut TestAppContext) {
        struct Readers {
            rows: Rows<Readers>,
            models: Vec<gpui_kit::Entity<u32>>,
            seen: Rc<RefCell<Vec<(usize, u32)>>>,
        }
        fn reading(
            r: &mut Readers,
            key: usize,
            _: &mut Window,
            cx: &mut Context<Readers>,
        ) -> AnyElement {
            let value = *r.models[key].read(cx);
            r.seen.borrow_mut().push((key, value));
            div().w_full().h(px(10.)).into_any_element()
        }
        impl Render for Readers {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let mut rows = std::mem::take(&mut self.rows);
                rows.redraw_on_reads();
                rows.begin(None);
                let list = (0..self.models.len())
                    .map(|key| rows.place(key, key, reading, cx))
                    .collect::<Vec<_>>();
                let list = rows.list(list);
                self.rows = rows;
                div().size_full().child(list)
            }
        }
        let seen: Rc<RefCell<Vec<(usize, u32)>>> = Default::default();
        let models: Vec<_> = (0..3).map(|_| cx.new(|_| 0u32)).collect();
        let window = cx.add_window({
            let (seen, models) = (seen.clone(), models.clone());
            move |_, _| Readers {
                rows: Rows::default(),
                models,
                seen,
            }
        });
        let frame = |cx: &mut TestAppContext| {
            cx.update_window(window.into(), |_, window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            })
            .unwrap();
        };
        cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
            .unwrap();
        frame(cx);
        seen.borrow_mut().clear();
        models[1].update(cx, |value, cx| {
            *value = 7;
            cx.notify();
        });
        frame(cx);
        assert_eq!(*seen.borrow(), vec![(1, 7)]);
        frame(cx);
        assert_eq!(*seen.borrow(), vec![(1, 7)]);

        seen.borrow_mut().clear();
        window
            .update(cx, |r, _, cx| r.rows.redraw_keys(|key| key != 1, cx))
            .unwrap();
        frame(cx);
        assert_eq!(*seen.borrow(), vec![(0, 0), (2, 0)]);
    }

    #[gpui_kit::test]
    fn a_scroll_offset_turns_into_a_row_and_back(cx: &mut TestAppContext) {
        let (window, _, _) = open_list(cx);
        let anchor = window
            .update(cx, |l, _, cx| l.rows.anchor(px(-15.), cx))
            .unwrap();
        assert_eq!(anchor, None);
        window
            .update(cx, |l, _, cx| {
                l.viewport = Some(gpui_kit::Bounds::new(
                    gpui_kit::point(px(0.), px(0.)),
                    gpui_kit::size(px(100.), px(10.)),
                ));
                cx.notify();
            })
            .unwrap();
        next_list_frame(cx, window);
        let (anchor, back, gone) = window
            .update(cx, |l, _, cx| {
                (
                    l.rows.anchor(px(-15.), cx),
                    l.rows.offset_of(1, px(5.), cx),
                    l.rows.offset_of(7, px(5.), cx),
                )
            })
            .unwrap();
        assert_eq!(anchor, Some((1, px(5.))));
        assert_eq!(back, Some(px(-15.)));
        assert_eq!(gone, None);
    }

    #[gpui_kit::test]
    fn redraw_from_redraws_only_the_rows_after(cx: &mut TestAppContext) {
        let (window, drawn, _) = open_list(cx);
        drawn.borrow_mut().clear();
        window
            .update(cx, |l, _, cx| l.rows.redraw_from(1, cx))
            .unwrap();
        next_list_frame(cx, window);
        assert_eq!(*drawn.borrow(), vec![1, 2]);
    }

    #[gpui_kit::test]
    fn far_rows_keep_their_height_without_drawing(cx: &mut TestAppContext) {
        let (window, drawn, placed) = open_list(cx);
        let viewport = |top: f32| {
            Some(gpui_kit::Bounds::new(
                gpui_kit::point(px(0.), px(top)),
                gpui_kit::size(px(100.), px(10.)),
            ))
        };
        window
            .update(cx, |l, _, cx| {
                l.heights = vec![10.; 12];
                l.live = usize::MAX;
                l.viewport = viewport(0.);
                cx.notify();
            })
            .unwrap();
        next_list_frame(cx, window);
        let tops = |placed: &Placed| {
            let placed = placed.borrow();
            let mut tops: Vec<(usize, (f32, f32))> = placed.iter().map(|(k, v)| (*k, *v)).collect();
            tops.sort_by_key(|(k, _)| *k);
            tops
        };
        assert_eq!(tops(&placed).len(), 12);
        drawn.borrow_mut().clear();
        placed.borrow_mut().clear();
        let rows = window
            .update(cx, |l, _, cx| {
                l.rows.redraw_from(0, cx);
                l.rows.live(cx).len()
            })
            .unwrap();
        assert_eq!(rows, 0);
        next_list_frame(cx, window);
        assert_eq!(drawn.borrow().len(), 12);
        drawn.borrow_mut().clear();
        window
            .update(cx, |l, _, cx| {
                l.viewport = viewport(0.);
                cx.notify();
            })
            .unwrap();
        next_list_frame(cx, window);
        drawn.borrow_mut().clear();
        placed.borrow_mut().clear();
        window
            .update(cx, |l, _, cx| {
                for row in l.rows.rows.clone() {
                    row.update(cx, |_, cx| cx.notify());
                }
            })
            .unwrap();
        next_list_frame(cx, window);
        assert_eq!(*drawn.borrow(), vec![0, 1, 2]);
        let bottom = window
            .update(cx, |l, _, _| *l.rows.measured.borrow().2.last().unwrap())
            .unwrap();
        assert_eq!(f32::from(bottom.top()), 110.);
        assert_eq!(f32::from(bottom.size.height), 10.);

        drawn.borrow_mut().clear();
        window
            .update(cx, |l, _, cx| {
                l.viewport = viewport(100.);
                for row in l.rows.rows.clone() {
                    row.update(cx, |_, cx| cx.notify());
                }
            })
            .unwrap();
        next_list_frame(cx, window);
        assert_eq!(*drawn.borrow(), vec![8, 9, 10, 11]);
        assert_eq!(placed.borrow()[&11], (110., 10.));

        drawn.borrow_mut().clear();
        window
            .update(cx, |l, _, cx| {
                l.offset = px(100.);
                for row in l.rows.rows.clone() {
                    row.update(cx, |_, cx| cx.notify());
                }
            })
            .unwrap();
        next_list_frame(cx, window);
        assert_eq!(*drawn.borrow(), vec![0, 1, 2]);
    }

    #[gpui_kit::test]
    fn an_owner_change_draws_only_the_rows_near_the_viewport(cx: &mut TestAppContext) {
        let (window, drawn, _) = open_list(cx);
        let viewport = Some(gpui_kit::Bounds::new(
            gpui_kit::point(px(0.), px(0.)),
            gpui_kit::size(px(100.), px(10.)),
        ));
        drawn.borrow_mut().clear();
        window
            .update(cx, |l, _, cx| {
                l.heights = vec![10.; 12];
                l.viewport = viewport;
                cx.notify();
            })
            .unwrap();
        next_list_frame(cx, window);
        assert_eq!(drawn.borrow().len(), 12);

        drawn.borrow_mut().clear();
        window.update(cx, |_, _, cx| cx.notify()).unwrap();
        next_list_frame(cx, window);
        assert_eq!(*drawn.borrow(), vec![0, 1, 2]);
        let bottom = window
            .update(cx, |l, _, _| *l.rows.measured.borrow().2.last().unwrap())
            .unwrap();
        assert_eq!(f32::from(bottom.top()), 110.);

        drawn.borrow_mut().clear();
        window
            .update(cx, |l, _, cx| {
                l.viewport = viewport.map(|v| v + gpui_kit::point(px(0.), px(100.)));
                cx.notify();
            })
            .unwrap();
        next_list_frame(cx, window);
        assert_eq!(*drawn.borrow(), vec![8, 9, 10, 11]);

        drawn.borrow_mut().clear();
        window
            .update(cx, |l, _, cx| {
                l.rows.redraw_every_row();
                cx.notify();
            })
            .unwrap();
        next_list_frame(cx, window);
        assert_eq!(drawn.borrow().len(), 12);
    }

    #[gpui_kit::test]
    fn far_rows_keep_each_place_while_they_share_one_space(cx: &mut TestAppContext) {
        let (window, drawn, _) = open_list(cx);
        let viewport = Some(gpui_kit::Bounds::new(
            gpui_kit::point(px(0.), px(0.)),
            gpui_kit::size(px(100.), px(10.)),
        ));
        window
            .update(cx, |l, _, cx| {
                l.heights = (0..12).map(|n| 10. + n as f32).collect();
                l.viewport = viewport;
                cx.notify();
            })
            .unwrap();
        next_list_frame(cx, window);
        let places = |cx: &mut TestAppContext| {
            window
                .update(cx, |l, _, _| {
                    let measured = l.rows.measured.borrow();
                    measured
                        .2
                        .iter()
                        .map(|row| (f32::from(row.top()), f32::from(row.size.height)))
                        .collect::<Vec<_>>()
                })
                .unwrap()
        };
        let all = places(cx);
        assert_eq!(all.len(), 12);
        for _ in 0..3 {
            drawn.borrow_mut().clear();
            window.update(cx, |_, _, cx| cx.notify()).unwrap();
            next_list_frame(cx, window);
            assert_eq!(*drawn.borrow(), vec![0, 1]);
            assert_eq!(places(cx), all);
        }
    }
}
