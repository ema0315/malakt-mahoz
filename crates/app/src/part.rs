//! 画面の一部を、そこだけ描き直せるようにする入れ物。
//!
//! gpui は、描き直しを頼まれた view と、その外側の view を全部作り直す。1 つの view が画面を全部
//! 描いていると、ボタンのホバーや動くアイコンのような小さな動きでも、画面全体を作り直すことになる。
//!
//! [`Part`] は、持ち主の view の描く関数の 1 つを、別の view として描く。外側の画面では
//! `cached` で置くので、外側を作り直すときも、描き直しを頼まれていない部分は前の絵をそのまま使う。
//! 部分の中の動き（ホバーの色の移り変わり、開くアニメーション）は、その部分の中だけを作り直す。
//!
//! 前の絵を使ってよいのは、持ち主の中の view（部分、[`Parts::watch`] で見ている view、チャット）
//! だけが描き直しを頼んだとき（`Window::redrawn_for_descendant`）と、持ち主が見張っているものが
//! 持ち主の画面に関わらない形で変わったとき（[`Parts::keep`]）。持ち主が変わったとき
//! （`cx.notify()`、[`Parts::redraw`]）や、ほかのもの（持ち主が見張っていないデータ）が変わって
//! 描き直すときは、今までどおり全部を作り直す。
//! 部分が読んだデータ（view ではない entity）が変わったら、gpui がその部分を描き直す
//! （`vendor/gpui-pre/redraw-reads.patch`）。前の絵を使った回のあとで全部を作り直す予約
//! （[`OWED`]）は、持ち主の外の view が頼んだ回だけにする。
//!
//! 時計の数字や書きかけの返事のように、変わるのがその view の中だけと分かっているものは、
//! [`quiet_redraw`] で描き直す。外側の画面は前の絵を使い、あとで全部を作り直すこともしない。

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::*;

/// 前の絵を使ったあと、全部を作り直すまでの時間。部分の動きと重なって変わったものが、
/// 画面に出るまでの遅れは、長くてもこれだけ。
pub const OWED: Duration = Duration::from_millis(500);

/// 1 より 1/4096 だけ小さい数。色の濃さの差は 8 ビットで 0.07 段で、見た目は 1 と変わらない。
/// 外側の不透明度（開く動きの途中など）に掛けても、1 を掛けたときと必ず違う数になる大きさにする
/// （1 のすぐ下の数では、掛けた結果が丸められて同じになり、描き直さないことがあった）。
const NEARLY_ONE: f32 = 1. - 1. / 4096.;

thread_local! {
    /// [`quiet_redraw`] で描き直しを頼んだ回数。
    static QUIET: Cell<u64> = const { Cell::new(0) };
    /// [`quiet_redraw`] で描き直しを頼んだ view。見ている持ち主は、前の絵を使ったあとの予約をしない。
    static QUIETED: std::cell::RefCell<std::collections::HashSet<EntityId>> = Default::default();
    /// [`Parts`] の持ち主が、全部を作り直した回数。
    static FULL: Cell<u64> = const { Cell::new(0) };
    /// 描いている行が、今の時刻で変わるものを描いた（[`live_now_ms`]）。
    static LIVE: Cell<bool> = const { Cell::new(false) };
    /// [`Rows`] の行を描いた回数。
    static ROWS_DRAWN: Cell<u64> = const { Cell::new(0) };
}

/// [`Rows`] の行を描いた回数と、[`Parts`] の持ち主が全部を作り直した回数。テストで、描き直す
/// 範囲が広がっていない（かくかくしない）ことを確かめる。
pub fn redraw_counts() -> (u64, u64) {
    (ROWS_DRAWN.with(Cell::get), FULL.with(Cell::get))
}

/// 今の時刻（ミリ秒）。実行中の経過時間のような、時計が進むと変わるものを描くときに使う。
/// [`Rows`] の行の中で呼ぶと、その行は時計が進むたびに描き直す行になる（[`Rows::live`]）。
pub fn live_now_ms() -> i64 {
    LIVE.with(|live| live.set(true));
    malakt_core::now_ms()
}

/// `view` だけを描き直す。変わるのが `view` の中だけと分かっているとき（時計の数字、書きかけの
/// 返事）に使う。外側の画面は、ほかの部分の前の絵を使い、あとで全部を作り直すこともしない。
pub fn quiet_redraw<T: 'static>(view: &Entity<T>, cx: &mut App) {
    QUIET.with(|quiet| quiet.set(quiet.get() + 1));
    QUIETED.with(|quieted| quieted.borrow_mut().insert(view.entity_id()));
    view.update(cx, |_, cx| cx.notify());
}

/// 持ち主の画面の中に置いた `view` が変わったとき、持ち主が `view` から読んで出しているもの
/// （`shown`）が変わったときだけ、持ち主に描き直しを頼む。それ以外の変化は `view` の中だけのことで、
/// `view` が自分で描き直す（持ち主の画面のほかの部分は前の絵を使う）。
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

/// 持ち主の描く関数。
pub type Draw<V> = fn(&mut V, &mut Window, &mut Context<V>) -> AnyElement;

/// 持ち主 `V` の画面の一部。描くときは、持ち主の [`Draw`] を呼ぶ。
pub struct Part<V: 'static> {
    owner: WeakEntity<V>,
    draw: Draw<V>,
}

impl<V: 'static> Render for Part<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let draw = self.draw;
        // 持ち主がもうなければ、描くものもない（ウィンドウを閉じている途中）
        self.owner
            .update(cx, |owner, cx| draw(owner, window, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

/// 持ち主が持つ部分の一覧。最初に描くときに作る。
pub struct Parts<V: 'static> {
    parts: Vec<Entity<Part<V>>>,
    /// 部分と、見ている view の描き直しの頼みを聞く。
    watching: HashMap<EntityId, (AnyWeakEntity, Subscription)>,
    /// 前に描いてから、部分か見ている view が描き直しを頼んだ。
    local: Rc<Cell<bool>>,
    /// 前に描いてから、持ち主が変わった。
    all: bool,
    /// 今の回は、描き直しを頼まれていない部分の前の絵を使う。
    reuse: bool,
    /// 前の絵を使ったあとの、全部を作り直す予約。
    owed: Option<Task<()>>,
    /// 全部を作り直すたびに入れ替える。部分の入れ物の不透明度を 1 と [`NEARLY_ONE`] で
    /// 入れ替えると、gpui は前の絵を使わずに描き直す（前の絵を使うかは、置いた場所・
    /// 切り抜き・文字の形・不透明度が前と同じかで決まる）。
    turn: bool,
    /// 今の回に置いた部分の番号。
    placed: Vec<bool>,
    /// 持ち主を描いた回数。
    frames: u64,
    /// 前に描いたときの [`QUIET`]。
    seen_quiet: u64,
    /// 持ち主が見張っているものが変わったが、持ち主の画面には関わらない（[`Parts::keep`]）。
    kept: bool,
}

impl<V: 'static> Default for Parts<V> {
    fn default() -> Self {
        Self {
            parts: Vec::new(),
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
    /// 持ち主の描き始めに呼ぶ。今の回に前の絵を使うかを決める。
    /// 部分か見ている view が頼んだ描き直しで使うときは、[`OWED`] のあとに全部を作り直す予約をする。
    pub fn begin(&mut self, window: &Window, cx: &mut Context<V>) -> bool {
        self.frames += 1;
        let local = self.local.replace(false);
        let all = std::mem::take(&mut self.all);
        let quiet = QUIET.with(Cell::get);
        let quiet = std::mem::replace(&mut self.seen_quiet, quiet) != quiet;
        // 描き直しの頼みは、描き始める前に全部届いている
        QUIETED.with(|quieted| quieted.borrow_mut().clear());
        // 持ち主の中の view（書きかけの返事、チャット、ペイン）だけが描き直しを頼んだ回。
        // 持ち主は頼まれていないので、変わったのはその view の中だけ
        let inside = window.redrawn_for_descendant(cx.entity_id());
        let kept = std::mem::take(&mut self.kept);
        self.reuse = (local || quiet || inside || kept) && !all;
        self.placed.iter_mut().for_each(|p| *p = false);
        if !self.reuse {
            // 全部を作り直すので、予約はいらない
            self.owed = None;
            self.turn = !self.turn;
            FULL.with(|full| full.set(full.get() + 1));
        } else if local && !inside && self.owed.is_none() {
            self.owed = Some(cx.spawn(async move |owner, cx| {
                cx.background_executor().timer(OWED).await;
                // 持ち主がもうなければ、描き直す先もない
                let _ = owner.update(cx, |_, cx| cx.notify());
            }));
        }
        self.reuse
    }

    /// 持ち主を描いた回数（画面を描き直したか、テストで確かめる）。
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// 今の回に、前の絵を使うか。
    pub fn reusing(&self) -> bool {
        self.reuse
    }

    /// `ix` 番目の部分を、今の回に置いたか。置かなかった部分の絵は、画面にない。
    pub fn placed(&self, ix: usize) -> bool {
        self.placed.get(ix).copied().unwrap_or(false)
    }

    /// 持ち主の中身が変わった。次の回は全部を作り直す（持ち主の `observe_self` から呼ぶ）。
    pub fn redraw(&mut self) {
        self.all = true;
    }

    /// 持ち主が読んでいるもの（共有の会話など）が変わったが、持ち主の画面に出すものは変わって
    /// いない。gpui は、描くときに読んだものが変わるとウィンドウを描き直すが、次の回は部分の
    /// 前の絵を使う。
    pub fn keep(&mut self) {
        self.kept = true;
    }

    /// `ix` 番目の部分。まだなければ作る。`ix` は持ち主の中で決まった番号にする。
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

    /// `view` が自分で描き直しを頼んだときも、ほかの部分の前の絵を使う。
    /// 持ち主の画面の中に置いた view（チャット、ペイン）に使う。
    pub fn watch<T: 'static>(&mut self, view: &Entity<T>, cx: &mut Context<V>) {
        let id = view.entity_id();
        if self.watching.contains_key(&id) {
            return;
        }
        // もうない view の見張りは捨てる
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

    /// 部分を、`style` の大きさの入れ物として置く。前の絵を使う回で、描き直しを頼まれて
    /// いなければ、前の絵を使う。部分の中身は、入れ物いっぱいに描く（`size_full`）。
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

    /// 持ち主の画面の中に置く view を、`style` の大きさの入れ物として置く。
    /// 前の絵を使う回で、描き直しを頼まれていなければ、前の絵を使う。
    pub fn view<T: Render>(&self, view: Entity<T>, style: StyleRefinement) -> AnyElement {
        let mut frame = div();
        frame.style().refine(&style);
        frame
            .opacity(if self.turn { 1. } else { NEARLY_ONE })
            .child(view.cached(full()))
            .into_any_element()
    }
}

/// 持ち主の描く関数。どの行を描くかの番号を受け取る（チャットの発言の番号など）。
pub type RowDraw<V> = fn(&mut V, usize, &mut Window, &mut Context<V>) -> AnyElement;

/// [`Rows`] が前の回に測ったもの: `epoch`、そのときのスクロールの位置、行ごとの位置と大きさ。
type Measured = (u64, Pixels, Vec<Bounds<Pixels>>);

/// 持ち主 `V` の一覧の 1 行。
pub struct Row<V: 'static> {
    owner: WeakEntity<V>,
    draw: RowDraw<V>,
    key: usize,
    /// 最後に描いたときに、今の時刻で変わるものを描いたか。
    live: bool,
}

impl<V: 'static> Render for Row<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (draw, key) = (self.draw, self.key);
        ROWS_DRAWN.with(|n| n.set(n.get() + 1));
        let outer = LIVE.with(|live| live.replace(false));
        // 持ち主がもうなければ、描くものもない（ウィンドウを閉じている途中）
        let element = self
            .owner
            .update(cx, |owner, cx| draw(owner, key, window, cx))
            .unwrap_or_else(|_| div().into_any_element());
        self.live = LIVE.with(|live| live.replace(outer));
        element
    }
}

/// 持ち主の画面の中の、高さのそろわない行の一覧（チャットの発言）。行は中身の高さで置き、
/// 描き直すのは、描き直しを頼まれた行（ホバー、時計が進んだ行）だけ。持ち主が変わったとき
/// （`cx.notify()`、[`Rows::redraw`]）と、外側の画面を全部作り直したときは、全部の行を描き直す。
/// 行が描くものは、変わったら持ち主か行が描き直しを頼むものだけにする。
///
/// 見えている所（[`Rows::begin`] のスクロール）から 1 画面分より遠い行は、前に測った高さの
/// 空きだけを置く。スクロールで動いた行は gpui が作り直すので、長い会話で一番下へ送り続けても、
/// 作り直すのは見えている近くの行だけになる。
pub struct Rows<V: 'static> {
    rows: Vec<Entity<Row<V>>>,
    /// 全部の行を描き直すたびに変える。
    epoch: u64,
    all: bool,
    /// 前に描いたときの [`FULL`]。
    seen_full: u64,
    /// 今の回に置いた行の数。
    shown: usize,
    /// 前の回に置いた行（空きを含む）の、ウィンドウの中の位置と大きさと、そのときの `epoch` と
    /// スクロールの位置。
    measured: Rc<std::cell::RefCell<Measured>>,
    /// 今の回に、遠い行の代わりに空きを置くときの、見えている所。
    near: Option<Bounds<Pixels>>,
    /// 行を入れたスクロール。測ったあとにスクロールしたぶん、行の位置をずらして考える。
    scroll: Option<ScrollHandle>,
    /// 今の回のスクロールの位置。
    offset: Pixels,
    /// 前の回の見えている所。幅が変わったら、行の高さも変わるので全部を置く。
    last_viewport: Option<Bounds<Pixels>>,
    /// 遠くても次に置く行（中身が変わった行。置いて高さを測り直す）。
    force: std::collections::HashSet<usize>,
}

impl<V: 'static> Default for Rows<V> {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            epoch: 0,
            all: true,
            seen_full: FULL.with(Cell::get),
            shown: 0,
            measured: Default::default(),
            near: None,
            scroll: None,
            offset: px(0.),
            last_viewport: None,
            force: Default::default(),
        }
    }
}

impl<V: 'static> Rows<V> {
    /// 持ち主の描き始めに呼ぶ。`scroll` は行を入れたスクロール。`None` なら全部の行を置く。
    pub fn begin(&mut self, scroll: Option<&ScrollHandle>) {
        self.scroll = scroll.cloned();
        self.begin_at(
            scroll.map(ScrollHandle::bounds),
            scroll.map_or(px(0.), |s| s.offset().y),
        );
    }

    /// `viewport` は見えている所（スクロールの入れ物の位置と大きさ）、`offset` はスクロールの位置。
    fn begin_at(&mut self, viewport: Option<Bounds<Pixels>>, offset: Pixels) {
        self.offset = offset;
        let full = FULL.with(Cell::get);
        let full = std::mem::replace(&mut self.seen_full, full) != full;
        if std::mem::take(&mut self.all) || full {
            self.epoch += 1;
        }
        self.shown = 0;
        let viewport = viewport.filter(|v| v.size.width > px(0.) && v.size.height > px(0.));
        let last = std::mem::replace(&mut self.last_viewport, viewport);
        // 前の回に測った高さが今も正しいときだけ、遠い行を空きにする
        let same_width = last
            .zip(viewport)
            .is_some_and(|(a, b)| a.size.width == b.size.width);
        let fresh = self.measured.borrow().0 == self.epoch;
        // 測ったあとにスクロールしても（大きく飛んでも）、見えるところへ来た行は描く
        self.near = viewport.filter(|_| same_width && fresh);
    }

    /// 持ち主の中身が変わった。次の回は全部の行を描き直す（持ち主の `observe_self` から呼ぶ）。
    pub fn redraw(&mut self) {
        self.all = true;
    }

    /// `key` が `item` 以上の行と、`item` を含む行（`item` 以下でいちばん大きい `key` の行）だけを
    /// 描き直す。持ち主の中身のうち、後ろの方だけが変わったとき（チャットに発言が増えた、最後の
    /// ツールの行が終わった）に使う。ほかの行は前の絵を使う。
    pub fn redraw_from(&mut self, item: usize, cx: &mut App) {
        let shown = self.shown.min(self.rows.len());
        let keys: Vec<usize> = self.rows[..shown]
            .iter()
            .map(|row| row.read(cx).key)
            .collect();
        let from = keys.iter().rposition(|&key| key <= item).unwrap_or(0);
        for ix in from..shown {
            // 遠くて空きにしている行も、次は置いて高さを測り直す
            self.force.insert(ix);
            self.rows[ix].update(cx, |_, cx| cx.notify());
        }
    }

    /// `ix` 番目の行を、`key` を渡す `draw` で描いて置く。
    pub fn place(
        &mut self,
        ix: usize,
        key: usize,
        draw: RowDraw<V>,
        cx: &mut Context<V>,
    ) -> AnyElement {
        if let Some(space) = self.far(ix, key, cx) {
            self.shown = self.shown.max(ix + 1);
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
            // 別の行を描くので、前の絵は使えない
            self.rows[ix] = fresh(cx);
        } else {
            self.rows[ix].update(cx, |row, _| row.draw = draw);
        }
        self.shown = self.shown.max(ix + 1);
        let mut style = StyleRefinement::default();
        style.size.width = Some(relative(1.).into());
        self.rows[ix]
            .clone()
            .cached(style)
            .fit(self.epoch)
            .into_any_element()
    }

    /// `ix` 番目の行が、見えている所から 1 画面分より遠ければ、前に測った高さの空き。
    fn far(&self, ix: usize, key: usize, cx: &App) -> Option<AnyElement> {
        let near = self.near?;
        if self.force.contains(&ix) || self.rows.get(ix)?.read(cx).key != key {
            return None;
        }
        let measured = self.measured.borrow();
        let bounds = *measured.2.get(ix)?;
        // 測ったときから今の回までに、スクロールで動いたぶん
        let moved = self.offset - measured.1;
        let (top, bottom) = (bounds.top() + moved, bounds.bottom() + moved);
        let margin = near.size.height;
        let far = bottom < near.top() - margin || top > near.bottom() + margin;
        far.then(|| div().w_full().h(bounds.size.height).into_any_element())
    }

    /// 置いた行を並べる入れ物。行の位置と大きさを測り、次の回に遠い行を空きにするのに使う。
    pub fn list(&self, rows: Vec<AnyElement>) -> Div {
        let measured = self.measured.clone();
        let (epoch, scroll, offset) = (self.epoch, self.scroll.clone(), self.offset);
        div()
            .flex()
            .flex_col()
            .w_full()
            .children(rows)
            .on_children_prepainted(move |bounds, _, _| {
                // 置いたときのスクロールの位置（描いている間に一番下へ送ったぶんも入る）
                let at = scroll.as_ref().map_or(offset, |s| s.offset().y);
                *measured.borrow_mut() = (epoch, at, bounds)
            })
    }

    /// 最後に描いたときに、今の時刻で変わるもの（[`live_now_ms`]）を描いた行。
    pub fn live(&self, cx: &App) -> Vec<Entity<Row<V>>> {
        self.rows[..self.shown.min(self.rows.len())]
            .iter()
            .filter(|row| row.read(cx).live)
            .cloned()
            .collect()
    }
}

/// 大きさを入れ物いっぱいにする形。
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
            // 部分の中の動き。部分だけを描き直す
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

    /// 次のコマを描く。頼まれた描き直しだけをする（`render_frame` と違い、全部は描き直さない）。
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
        // 持ち主が変わった回（テストでは update の終わりに描く）は、全部を作り直す
        assert!(!reusing(cx, window));
        // 次の回は部分が自分で頼んだ回。持ち主は頼まれていないので、前の絵を使う
        next_frame(cx, window);
        assert!(reusing(cx, window));
    }

    /// 部分の中の動きは、部分だけを描き直す。持ち主の画面は、ほかの部分の前の絵を使う。
    #[gpui_kit::test]
    fn a_moving_part_draws_only_itself(cx: &mut TestAppContext) {
        let (window, drawn) = open(cx);
        start_moving(cx, window);
        let before = drawn.get();
        for _ in 0..5 {
            next_frame(cx, window);
            // 部分が自分で頼んだ回は、前の絵を使ってよい回
            assert!(reusing(cx, window));
        }
        // 部分は動くたびに描き直す
        assert_eq!(drawn.get(), before + 5);
    }

    /// 持ち主が変わったら、全部を作り直す。
    #[gpui_kit::test]
    fn an_owner_change_redraws_every_part(cx: &mut TestAppContext) {
        let (window, drawn) = open(cx);
        let before = drawn.get();
        window.update(cx, |_, _, cx| cx.notify()).unwrap();
        next_frame(cx, window);
        assert!(drawn.get() > before);
        assert!(!reusing(cx, window));
    }

    /// 部分の中の動きと同じ回に、部分が読んでいるデータ（見張っている人のいないもの）が変わっても、
    /// そのデータを読んだ部分は描き直す。読んでいない部分は前の絵を使い、あとで全部を作り直す
    /// 予約もしない（前は 0.5 秒ごとに全部を作り直していて、bot が動く間かくかくした）。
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
        // 動く部分だけを描き直す回に、データが変わる
        model.update(cx, |value, cx| {
            *value = 7;
            cx.notify();
        });
        frame(cx);
        assert!(window.update(cx, |r, _, _| r.parts.reusing()).unwrap());
        let drawn = seen.borrow().clone();
        assert!(
            drawn.contains(&(1, 7)),
            "福利は国民がこれを享受するこれは: {drawn:?}"
        );
        assert!(
            !drawn.iter().any(|(ix, _)| *ix == 2),
            "を深く自覚するのであつて: {drawn:?}"
        );
        // 動きが止まったあとに、全部を作り直さない
        window.update(cx, |r, _, _| r.moving = false).unwrap();
        frame(cx);
        seen.borrow_mut().clear();
        cx.executor().advance_clock(OWED * 2);
        cx.run_until_parked();
        frame(cx);
        assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
    }

    /// 静かな描き直し（時計の数字など）は、その view だけを描き直し、あとで全部を作り直さない。
    #[gpui_kit::test]
    fn a_quiet_redraw_draws_only_that_view(cx: &mut TestAppContext) {
        let (window, drawn) = open(cx);
        let part = window
            .update(cx, |o, _, cx| o.parts.get(0, draw_part, cx))
            .unwrap();
        // 頼まれた描き直しだけをするコマ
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
        // 頼まれた描き直しではないので、全部を作り直す予約もない
        cx.executor().advance_clock(OWED * 2);
        frame(cx);
        assert_eq!(
            window.update(cx, |o, _, _| o.parts.frames()).unwrap(),
            frames + 1
        );
    }

    /// 高さのそろわない行の一覧。
    struct List {
        rows: Rows<List>,
        /// 行ごとの高さ。
        heights: Vec<f32>,
        /// 時計で変わるものを描く行。
        live: usize,
        /// 見えている所。`None` なら全部の行を置く。
        viewport: Option<gpui_kit::Bounds<gpui_kit::Pixels>>,
        /// スクロールの位置（下へ送ると負になる）。
        offset: gpui_kit::Pixels,
        /// 行を描いた回数。
        drawn: Rc<RefCell<Vec<usize>>>,
        /// 行の置かれた場所（上端と高さ）。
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
            // スクロールの代わりに、位置のぶん行を動かす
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

    /// 行は中身の高さで並び、描き直すのは頼まれた行だけ。ほかの行は前の絵と高さのまま。
    #[gpui_kit::test]
    fn rows_fit_their_contents_and_redraw_alone(cx: &mut TestAppContext) {
        let (window, drawn, placed) = open_list(cx);
        let tops = |placed: &Placed| {
            let placed = placed.borrow();
            (0..3).map(|key| placed[&key]).collect::<Vec<_>>()
        };
        assert_eq!(tops(&placed), vec![(0., 10.), (10., 30.), (40., 20.)]);

        // 時計で変わるものを描いた行だけが、時計の行
        let live = window.update(cx, |l, _, cx| l.rows.live(cx)).unwrap();
        assert_eq!(live.len(), 1);
        drawn.borrow_mut().clear();
        cx.update(|cx| super::quiet_redraw(&live[0], cx));
        next_list_frame(cx, window);
        assert_eq!(*drawn.borrow(), vec![1]);
        assert_eq!(tops(&placed), vec![(0., 10.), (10., 30.), (40., 20.)]);

        // 持ち主が変わったら、全部の行を描き直し、新しい高さで並べ直す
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

    /// 後ろの行だけが変わったら、その行から後ろだけを描き直す。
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

    /// 見えている所から遠い行は、前に測った高さの空きだけを置き、描き直さない。見えるところへ
    /// 動いたら、また描く。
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
        // 高さを測る回（全部を描き直す回は、全部の行を置く）
        next_list_frame(cx, window);
        let tops = |placed: &Placed| {
            let placed = placed.borrow();
            let mut tops: Vec<(usize, (f32, f32))> = placed.iter().map(|(k, v)| (*k, *v)).collect();
            tops.sort_by_key(|(k, _)| *k);
            tops
        };
        assert_eq!(tops(&placed).len(), 12);
        // 次の回は、見えている所（0〜10）と、その上下 1 画面分（〜20）の行だけを描く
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
        // 描き直しを頼んだ行は、遠くても置いて測り直す
        assert_eq!(drawn.borrow().len(), 12);
        drawn.borrow_mut().clear();
        window
            .update(cx, |l, _, cx| {
                l.viewport = viewport(0.);
                cx.notify();
            })
            .unwrap();
        // 持ち主が変わった回は全部を描き直すので、もう 1 回、頼まれていない回を描く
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
        // 空きは前の高さのまま。最後の行の位置は変わらない
        let bottom = window
            .update(cx, |l, _, _| *l.rows.measured.borrow().2.last().unwrap())
            .unwrap();
        assert_eq!(f32::from(bottom.top()), 110.);
        assert_eq!(f32::from(bottom.size.height), 10.);

        // 下へスクロールしたら、下の行を描く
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

        // 見えている所はそのままで、スクロールが一番上へ飛んだら、前に測った位置からずらして
        // 考えて、上の行を描く（空きのまま出さない）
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
}
