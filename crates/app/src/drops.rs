//! ドラッグしたタスクを落とせる場所の台帳。
//!
//! マウスのボタンを押している間、マウスの動きは押し始めたウィンドウにだけ届く。
//! ほかのウィンドウやほかのペイン、詳細の上では、落とし先の要素にマウスの動きが届かないので、
//! 落とせる場所は描いたときの位置で覚えておき、マウスの画面上の位置から探す。

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gpui_kit::{
    canvas, AnyWindowHandle, App, Bounds, Global, IntoElement, Pixels, Point, Styled, WeakEntity,
    Window,
};

use crate::state::{DropTarget, MainView};

/// 重なったときに、どの面を先に見るか。
pub const PANE: u8 = 0;
pub const ROOT: u8 = 1;
pub const CHAT: u8 = 2;

struct Zone {
    bounds: Bounds<Pixels>,
    /// 落としたものを受け取る画面。
    owner: WeakEntity<MainView>,
    /// `None` は、下にある場所を隠すだけの面（詳細、ダイアログ）。
    target: Option<DropTarget>,
    /// ほかの画面から来たドラッグだけを受ける。
    others_only: bool,
    /// 画面の中の、どの部分が描いたか（[`Surface::begin_part`]）。大きいほど上にある。
    rank: u8,
}

/// 1 つの画面（ウィンドウのタスクの画面、ペイン、AI bot のウィンドウ）が描いた、落とせる場所。
#[derive(Default)]
pub struct Surface {
    zones: RefCell<Vec<Zone>>,
    layer: Cell<u8>,
    /// 今描いている部分。このあとに作る場所に付く。
    rank: Cell<u8>,
}

/// 画面を部分に分けて描くとき（[`crate::part`]）の、部分ごとの重なりの順。
pub const RANK_SIDE: u8 = 1;
pub const RANK_PAGE: u8 = 2;
pub const RANK_PANEL: u8 = 3;
pub const RANK_SHELL: u8 = 4;

impl Surface {
    /// 描き始め。前に描いた場所を忘れる。
    pub fn begin(&self, layer: u8) {
        self.zones.borrow_mut().clear();
        self.layer.set(layer);
        self.rank.set(0);
    }

    /// 画面の部分（`rank`）の描き始め。その部分が前に描いた場所だけを忘れる。
    /// 描き直さなかった部分の場所は残る（前の絵をそのまま使っている）。
    pub fn begin_part(&self, layer: u8, rank: u8) {
        self.zones.borrow_mut().retain(|z| z.rank != rank);
        self.layer.set(layer);
        self.rank.set(rank);
    }

    /// 画面の部分（`rank`）の場所を忘れる。その部分を今の回は置いていない。
    pub fn forget(&self, rank: u8) {
        self.zones.borrow_mut().retain(|z| z.rank != rank);
    }

    /// もう描かれていない画面の場所を忘れる。
    pub fn clear(&self) {
        self.zones.borrow_mut().clear();
    }

    /// 親の要素いっぱいに重ねて、その位置を落とせる場所として覚える。親は `relative` か `absolute` にしておく。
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
                // スクロールで隠れている分は、落とせる場所にしない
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

    /// この画面の中で、いちばん上に描かれた場所。
    fn at(&self, at: Point<Pixels>) -> Option<Found> {
        let zones = self.zones.borrow();
        // 上の部分から、その中ではあとに描いたものから見る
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
    /// ウィンドウのタスクの画面かペインなら、その画面。
    view: Option<WeakEntity<MainView>>,
}

#[derive(Default)]
struct Registry(Vec<Entry>);

impl Global for Registry {}

/// 画面を作ったときに、その画面が描く場所を台帳に載せる。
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

/// マウスの下にあるもの。
pub struct Hit {
    /// マウスの下のウィンドウが、ドラッグを始めたウィンドウではない。
    pub other_window: bool,
    /// そのウィンドウのタスクの画面と、その中でのマウスの位置。
    pub root: Option<WeakEntity<MainView>>,
    pub at: Point<Pixels>,
    /// 落とせる場所と、受け取る画面。
    pub zone: Option<(WeakEntity<MainView>, DropTarget)>,
}

/// `window`（ドラッグを始めたウィンドウ）の中の位置 `at` から、マウスの下の落とせる場所を探す。
/// `from` はドラッグを始めた画面。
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
    // 押しているウィンドウはいちばん手前にあるので、先に見る
    let mut windows = vec![(own, own_bounds)];
    for entry in &entries {
        if windows.iter().any(|(w, _)| *w == entry.window) {
            continue;
        }
        // 閉じている途中のウィンドウには落とせない
        if let Ok(bounds) = entry.window.update(cx, |_, window, _| window.bounds()) {
            windows.push((entry.window, bounds));
        }
    }
    // OS が重なりの順を教えてくれるなら、手前のウィンドウから見る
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

/// ウィンドウ `under` の中の位置 `at` にある、落とせる場所。ほかのプロセスのウィンドウから
/// ドラッグされてきたものは、`from` を `None` にして探す（どの場所もほかの画面からの場所になる）。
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

    /// 部分を描き直すときは、その部分の場所だけを忘れる。前の絵を使った部分の場所は残る。
    #[::core::prelude::v1::test]
    fn a_redrawn_part_forgets_only_its_own_zones() {
        let surface = Surface::default();
        surface.begin(ROOT);
        zone(&surface, RANK_PAGE, 1);
        zone(&surface, RANK_PANEL, 2);
        surface.begin_part(ROOT, RANK_PAGE);
        assert_eq!(surface.zones.borrow().len(), 1);
        assert_eq!(found(&surface), Some(DropTarget::Row(2)));
        // 全部を描き直す回は、全部を忘れる
        surface.begin(ROOT);
        assert!(surface.zones.borrow().is_empty());
    }

    /// 重なった場所は、上の部分（詳細は一覧の上）のものを選ぶ。部分を描いた順にはよらない。
    #[::core::prelude::v1::test]
    fn the_upper_part_wins_whatever_order_it_was_drawn_in() {
        let surface = Surface::default();
        surface.begin(ROOT);
        zone(&surface, RANK_PANEL, 2);
        // 一覧だけを描き直すと、一覧の場所は詳細の場所よりあとに入る
        zone(&surface, RANK_PAGE, 1);
        assert_eq!(found(&surface), Some(DropTarget::Row(2)));
        // 同じ部分の中では、あとに描いたもの
        zone(&surface, RANK_PANEL, 3);
        assert_eq!(found(&surface), Some(DropTarget::Row(3)));
    }
}
