//! ペインの配置。画面を縦横に何度でも分け、キーで移動・入れ替え・幅の変更・拡大ができる。
//! 画面には依存せず、割合だけで持つ。

/// ペインの番号。配置の中で重ならない。
pub type PaneId = u32;

/// 向き。分ける側、移る先、広げる側に使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    fn horizontal(self) -> bool {
        matches!(self, Dir::Left | Dir::Right)
    }
}

/// ペインの場所。全体を 1 とした割合。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Debug, Clone, PartialEq)]
enum Node {
    Leaf(PaneId),
    /// `horizontal` なら左右、そうでなければ上下に分ける。`ratio` は 1 つ目の取り分。
    Split {
        horizontal: bool,
        ratio: f32,
        a: Box<Node>,
        b: Box<Node>,
    },
    /// 同じ場所に重ねたペイン（タブ）。出すのは `shown` 番目だけ。2 つ以上を持つ。
    Tabs {
        panes: Vec<PaneId>,
        shown: usize,
    },
}

/// 1 つ目の取り分の範囲。どのペインも見えなくならない幅を残す。
const MIN_RATIO: f32 = 0.1;

/// ペインの配置と、今のペイン。
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    root: Node,
    focus: PaneId,
    zoomed: bool,
    next: PaneId,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            root: Node::Leaf(0),
            focus: 0,
            zoomed: false,
            next: 1,
        }
    }
}

impl Layout {
    pub fn focus(&self) -> PaneId {
        self.focus
    }

    pub fn zoomed(&self) -> bool {
        self.zoomed
    }

    /// 置いてあるペイン。左上から順。
    pub fn panes(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        leaves(&self.root, &mut out);
        out
    }

    /// 今のペインにする。ないペインなら何もしない。
    pub fn set_focus(&mut self, id: PaneId) {
        if self.panes().contains(&id) {
            self.focus = id;
            show(&mut self.root, id);
        }
    }

    /// 今のペインと同じ場所に、新しいペインをタブとして重ね、そこへ移る。
    pub fn add_tab(&mut self) -> PaneId {
        let new = self.next;
        self.next += 1;
        let focus = self.focus;
        replace(&mut self.root, focus, |old| match old {
            Node::Tabs { mut panes, shown } => {
                panes.insert(shown + 1, new);
                Node::Tabs {
                    panes,
                    shown: shown + 1,
                }
            }
            _ => Node::Tabs {
                panes: vec![focus, new],
                shown: 1,
            },
        });
        self.focus = new;
        new
    }

    /// ペイン `id` を、`target` のタブの前（`after` ならうしろ）へ移し、そこへ移る。
    /// `target` がタブを重ねていなければ、そこにタブを作る。動かしたら `true`。
    pub fn move_tab(&mut self, id: PaneId, target: PaneId, after: bool) -> bool {
        let panes = self.panes();
        if id == target || !panes.contains(&id) || !panes.contains(&target) {
            return false;
        }
        remove(&mut self.root, id);
        replace(&mut self.root, target, |old| {
            let mut panes = match old {
                Node::Tabs { panes, .. } => panes,
                _ => vec![target],
            };
            let at = panes.iter().position(|p| *p == target).unwrap_or(0);
            let at = if after { at + 1 } else { at };
            panes.insert(at, id);
            Node::Tabs { panes, shown: at }
        });
        self.focus = id;
        self.zoomed = false;
        true
    }

    /// `id` と同じ場所に重ねてあるペイン（`id` を含む、タブの順）。重ねていなければ空。
    pub fn tabs(&self, id: PaneId) -> Vec<PaneId> {
        fn find(node: &Node, id: PaneId) -> Vec<PaneId> {
            match node {
                Node::Leaf(_) => Vec::new(),
                Node::Tabs { panes, .. } if panes.contains(&id) => panes.clone(),
                Node::Tabs { .. } => Vec::new(),
                Node::Split { a, b, .. } => {
                    let found = find(a, id);
                    if found.is_empty() {
                        find(b, id)
                    } else {
                        found
                    }
                }
            }
        }
        find(&self.root, id)
    }

    /// 今のペインのタブの、次（`step` が負なら前）へ移る。重ねていなければそのまま。
    pub fn tab_step(&mut self, step: i32) {
        let tabs = self.tabs(self.focus);
        if let Some(at) = tabs.iter().position(|p| *p == self.focus) {
            let to = tabs[(at as i32 + step).rem_euclid(tabs.len() as i32) as usize];
            self.set_focus(to);
        }
    }

    /// 今のペインを分け、新しいペインを右（または下）に置いて、そこへ移る。
    pub fn split(&mut self, dir: Dir) -> PaneId {
        let new = self.next;
        self.next += 1;
        let focus = self.focus;
        replace(&mut self.root, focus, |old| {
            let (a, b) = match dir {
                Dir::Right | Dir::Down => (old, Node::Leaf(new)),
                Dir::Left | Dir::Up => (Node::Leaf(new), old),
            };
            Node::Split {
                horizontal: dir.horizontal(),
                ratio: 0.5,
                a: Box::new(a),
                b: Box::new(b),
            }
        });
        // 同じ向きに並んでいるペインは、新しいペインも入れて同じ幅（高さ）に分け直す
        if let Some(path) = path_to(&self.root, new) {
            self.even_run(&path[..path.len() - 1]);
        }
        self.focus = new;
        self.zoomed = false;
        new
    }

    /// `path` の境界と、同じ向きに続けて並んでいるペインを、同じ幅（上下なら高さ）にする。
    /// `path` は `borders` が返した境界の道順。
    pub fn even_out(&mut self, path: &[bool]) {
        self.even_run(path);
    }

    /// すべての境界を、同じ向きに並ぶペインが同じ幅（高さ）になるように置き直す。
    pub fn even_all(&mut self) {
        even_everywhere(&mut self.root);
    }

    /// どの境界も、同じ向きに並ぶペインを同じ幅（高さ）に分けているか。
    pub fn is_even(&self) -> bool {
        let mut copy = self.root.clone();
        even_everywhere(&mut copy);
        same_ratios(&copy, &self.root)
    }

    /// `path` の分割を含む、同じ向きの分割の続き（いちばん上から）を同じ幅に分ける。
    fn even_run(&mut self, path: &[bool]) {
        let top = run_top(&self.root, path);
        if let Some(node) = node_at_mut(&mut self.root, &path[..top]) {
            if let Node::Split { horizontal, .. } = node {
                let horizontal = *horizontal;
                even(node, horizontal);
            }
        }
    }

    /// ペインを閉じる。最後の 1 つは閉じない。閉じたら `true`。
    pub fn close(&mut self, id: PaneId) -> bool {
        let panes = self.panes();
        let Some(at) = panes.iter().position(|p| *p == id) else {
            return false;
        };
        if panes.len() == 1 {
            return false;
        }
        // 同じ幅に並んでいたら、閉じたあとも残りを同じ幅にする。手で動かした幅はそのまま
        let run = path_to(&self.root, id).and_then(|path| {
            let parent = path.get(..path.len().checked_sub(1)?)?.to_vec();
            let top = run_top(&self.root, &parent);
            let node = node_at(&self.root, &parent[..top])?;
            let Node::Split { horizontal, .. } = node else {
                return None;
            };
            let mut copy = node.clone();
            even(&mut copy, *horizontal);
            same_ratios(&copy, node).then(|| (parent[..top].to_vec(), *horizontal))
        });
        remove(&mut self.root, id);
        if let Some((top, horizontal)) = run {
            if let Some(node @ Node::Split { .. }) = node_at_mut(&mut self.root, &top) {
                even(node, horizontal);
            }
        }
        if self.focus == id {
            self.focus = panes[if at == 0 { 1 } else { at - 1 }];
        }
        show(&mut self.root, self.focus);
        self.zoomed = false;
        true
    }

    /// 今のペインを画面いっぱいに出す / 戻す。
    pub fn toggle_zoom(&mut self) {
        self.zoomed = !self.zoomed && self.panes().len() > 1;
    }

    /// 次（`step` が負なら前）のペインへ移る。
    pub fn focus_step(&mut self, step: i32) {
        let panes = self.panes();
        let at = panes.iter().position(|p| *p == self.focus).unwrap_or(0) as i32;
        self.focus = panes[(at + step).rem_euclid(panes.len() as i32) as usize];
        show(&mut self.root, self.focus);
    }

    /// その向きの隣のペイン。
    pub fn neighbor(&self, dir: Dir) -> Option<PaneId> {
        let rects = self.rects();
        let from = rects.iter().find(|(id, _)| *id == self.focus)?.1;
        let eps = 1e-4;
        let (cx, cy) = (from.x + from.w / 2., from.y + from.h / 2.);
        rects
            .iter()
            .filter(|(id, r)| {
                *id != self.focus
                    && match dir {
                        Dir::Left => (r.x + r.w - from.x).abs() < eps,
                        Dir::Right => (r.x - (from.x + from.w)).abs() < eps,
                        Dir::Up => (r.y + r.h - from.y).abs() < eps,
                        Dir::Down => (r.y - (from.y + from.h)).abs() < eps,
                    }
                    && if dir.horizontal() {
                        r.y < from.y + from.h - eps && r.y + r.h > from.y + eps
                    } else {
                        r.x < from.x + from.w - eps && r.x + r.w > from.x + eps
                    }
            })
            // いくつも接しているときは、今のペインの真ん中にいちばん近いもの
            .min_by(|(_, a), (_, b)| {
                let distance = |r: &Rect| {
                    if dir.horizontal() {
                        (r.y + r.h / 2. - cy).abs()
                    } else {
                        (r.x + r.w / 2. - cx).abs()
                    }
                };
                distance(a).total_cmp(&distance(b))
            })
            .map(|(id, _)| *id)
    }

    /// その向きの隣へ移る。隣がなければそのまま。
    pub fn focus_dir(&mut self, dir: Dir) {
        if let Some(id) = self.neighbor(dir) {
            self.focus = id;
        }
    }

    /// その向きの隣と場所を入れ替える。今のペインは同じものを指したまま動く。
    pub fn swap_dir(&mut self, dir: Dir) {
        if let Some(other) = self.neighbor(dir) {
            let focus = self.focus;
            relabel(&mut self.root, &|id| {
                if id == focus {
                    other
                } else if id == other {
                    focus
                } else {
                    id
                }
            });
        }
    }

    /// 今のペインの、その向きの境界を `amount`（全体を 1 とした割合）だけ動かす。
    pub fn resize(&mut self, dir: Dir, amount: f32) {
        let focus = self.focus;
        resize(&mut self.root, focus, dir, amount);
    }

    /// 今のペインを広げる（`amount` が負なら縮める）。右か下の境界を動かし、なければ左か上の境界を動かす。
    pub fn grow(&mut self, horizontal: bool, amount: f32) {
        let (near, far) = if horizontal {
            (Dir::Right, Dir::Left)
        } else {
            (Dir::Down, Dir::Up)
        };
        let before = self.root.clone();
        self.resize(near, amount);
        if self.root == before {
            self.resize(far, amount);
        }
    }

    /// 境界をドラッグした。`path` は `borders` が返した境界の道順。
    pub fn set_ratio(&mut self, path: &[bool], ratio: f32) {
        let mut node = &mut self.root;
        for second in path {
            let Node::Split { a, b, .. } = node else {
                return;
            };
            node = if *second { b } else { a };
        }
        if let Node::Split { ratio: r, .. } = node {
            *r = ratio.clamp(MIN_RATIO, 1. - MIN_RATIO);
        }
    }

    /// それぞれのペインの場所。拡大しているときは、今のペインだけが全体を占める。
    pub fn rects(&self) -> Vec<(PaneId, Rect)> {
        let all = Rect {
            x: 0.,
            y: 0.,
            w: 1.,
            h: 1.,
        };
        let mut out = Vec::new();
        place(&self.root, all, &mut out);
        out
    }

    /// 画面に出すペインと場所。
    pub fn visible(&self) -> Vec<(PaneId, Rect)> {
        if self.zoomed {
            vec![(
                self.focus,
                Rect {
                    x: 0.,
                    y: 0.,
                    w: 1.,
                    h: 1.,
                },
            )]
        } else {
            self.rects()
        }
    }

    /// 境界の一覧。道順、左右に分ける境界か、分けている範囲、1 つ目の取り分。
    pub fn borders(&self) -> Vec<(Vec<bool>, bool, Rect, f32)> {
        let mut out = Vec::new();
        if !self.zoomed {
            let all = Rect {
                x: 0.,
                y: 0.,
                w: 1.,
                h: 1.,
            };
            borders(&self.root, all, &mut Vec::new(), &mut out);
        }
        out
    }

    /// 保存する形。`h(0.5,0,v(0.3,1,2))@1` のように書く。
    pub fn encode(&self) -> String {
        let mut out = String::new();
        encode(&self.root, &mut out);
        format!("{out}@{}", self.focus)
    }

    /// 保存した形から戻す。読めないときや、同じ番号が 2 度出るときは `None`。
    pub fn decode(text: &str) -> Option<Self> {
        let (tree, focus) = text.rsplit_once('@')?;
        let mut rest = tree;
        let root = decode(&mut rest)?;
        if !rest.is_empty() {
            return None;
        }
        let mut panes = Vec::new();
        leaves(&root, &mut panes);
        let mut unique = panes.clone();
        unique.sort_unstable();
        unique.dedup();
        let focus: PaneId = focus.parse().ok()?;
        if unique.len() != panes.len() || !panes.contains(&focus) {
            return None;
        }
        let mut layout = Self {
            root,
            focus,
            zoomed: false,
            next: unique.last()? + 1,
        };
        show(&mut layout.root, focus);
        Some(layout)
    }
}

/// ペインのキー（Ctrl+B のあとに押すキー）でできること。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Split(Dir),
    Focus(Dir),
    FocusNext,
    FocusPrev,
    Swap(Dir),
    Zoom,
    Close,
    Duplicate,
    /// 今のペインにタブを足す。
    Tab,
    TabNext,
    TabPrev,
    ResizeMode,
    /// すべてのペインを、同じ向きに並ぶものどうし同じ幅（高さ）にする。
    Even,
    Presets,
    PopOut,
    Help,
}

/// キーの割り当て。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Keys {
    #[default]
    Herdr,
    Tmux,
}

impl Keys {
    pub const ALL: [Keys; 2] = [Keys::Herdr, Keys::Tmux];

    pub fn label(self) -> &'static str {
        match self {
            Keys::Herdr => "herdr",
            Keys::Tmux => "tmux",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Keys::Herdr => "herdr",
            Keys::Tmux => "tmux",
        }
    }

    pub fn from_code(code: &str) -> Self {
        if code == "tmux" {
            Keys::Tmux
        } else {
            Keys::Herdr
        }
    }

    /// キー、できること、一覧に出す説明。一覧に出す順。
    pub fn bindings(self) -> Vec<(&'static str, Action, &'static str)> {
        use Action::*;
        let mut keys = match self {
            Keys::Herdr => vec![
                ("v", Split(Dir::Right), "右に分割"),
                ("-", Split(Dir::Down), "下に分割"),
                ("h", Focus(Dir::Left), "左のペインへ"),
                ("j", Focus(Dir::Down), "下のペインへ"),
                ("k", Focus(Dir::Up), "上のペインへ"),
                ("l", Focus(Dir::Right), "右のペインへ"),
                ("Tab", FocusNext, "次のペインへ"),
                ("Shift+Tab", FocusPrev, "前のペインへ"),
                ("H", Swap(Dir::Left), "左のペインと入れ替え"),
                ("J", Swap(Dir::Down), "下のペインと入れ替え"),
                ("K", Swap(Dir::Up), "上のペインと入れ替え"),
                ("L", Swap(Dir::Right), "右のペインと入れ替え"),
                ("z", Zoom, "ペインを拡大表示 / 戻す（Esc でも戻る）"),
                ("x", Close, "ペインを閉じる"),
                ("d", Duplicate, "ペインを複製（右に）"),
                ("t", Tab, "タブを追加"),
                ("n", TabNext, "次のタブへ"),
                ("p", TabPrev, "前のタブへ"),
                (
                    "r",
                    ResizeMode,
                    "リサイズモード（hjkl・矢印、Esc / Enter で終了）",
                ),
                ("=", Even, "幅を均等にする"),
                ("b", Presets, "配置のプリセット"),
                ("w", PopOut, "ペインを別ウィンドウに出す"),
                ("?", Help, "この一覧"),
            ],
            Keys::Tmux => vec![
                ("%", Split(Dir::Right), "右に分割"),
                ("\"", Split(Dir::Down), "下に分割"),
                ("o", FocusNext, "次のペインへ"),
                (";", FocusPrev, "前のペインへ"),
                ("{", Swap(Dir::Left), "前のペインと入れ替え"),
                ("}", Swap(Dir::Right), "次のペインと入れ替え"),
                ("z", Zoom, "ペインを拡大表示 / 戻す（Esc でも戻る）"),
                ("x", Close, "ペインを閉じる"),
                ("d", Duplicate, "ペインを複製（右に）"),
                ("c", Tab, "タブを追加"),
                ("n", TabNext, "次のタブへ"),
                ("p", TabPrev, "前のタブへ"),
                (
                    "r",
                    ResizeMode,
                    "リサイズモード（矢印・hjkl、Esc / Enter で終了）",
                ),
                ("E", Even, "幅を均等にする"),
                ("b", Presets, "配置のプリセット"),
                ("!", PopOut, "ペインを別ウィンドウに出す"),
                ("?", Help, "この一覧"),
            ],
        };
        keys.extend([
            ("←", Focus(Dir::Left), "左のペインへ"),
            ("↓", Focus(Dir::Down), "下のペインへ"),
            ("↑", Focus(Dir::Up), "上のペインへ"),
            ("→", Focus(Dir::Right), "右のペインへ"),
        ]);
        keys
    }

    /// Ctrl+B のあとに押したキーでできること。`key` は打った文字か、`Tab`・`←` などのキーの名前。
    pub fn action(self, key: &str, shift: bool) -> Option<Action> {
        let key = if key == "Tab" && shift {
            "Shift+Tab"
        } else {
            key
        };
        self.bindings()
            .into_iter()
            .find(|(k, _, _)| *k == key)
            .map(|(_, action, _)| action)
    }

    /// 一覧に出す行。同じことをするキーは 1 行にまとめる（`h / ←`）。
    pub fn help(self) -> Vec<(String, &'static str)> {
        let mut out: Vec<(String, Action, &'static str)> = Vec::new();
        for (key, action, about) in self.bindings() {
            match out.iter_mut().find(|(_, a, _)| *a == action) {
                Some((keys, _, _)) => {
                    keys.push_str(" / ");
                    keys.push_str(key);
                }
                None => out.push((key.to_owned(), action, about)),
            }
        }
        out.into_iter()
            .map(|(keys, _, about)| (keys, about))
            .collect()
    }
}

/// リサイズモードのキー。広げる向き（右か下）と、動かす量（px）。Shift で大きく動く。
pub fn resize_step(key: &str, shift: bool) -> Option<(bool, f32)> {
    let step = if shift { 80. } else { 20. };
    match key {
        "l" | "L" | "→" => Some((true, step)),
        "h" | "H" | "←" => Some((true, -step)),
        "j" | "J" | "↓" => Some((false, step)),
        "k" | "K" | "↑" => Some((false, -step)),
        _ => None,
    }
}

/// 最初から入っている配置。名前と、保存する形。
pub const PRESETS: [(&str, &str); 5] = [
    ("1 画面", "0@0"),
    ("左右に 2 つ", "h(0.5000,0,1)@0"),
    ("上下に 2 つ", "v(0.5000,0,1)@0"),
    ("左に 1 つ、右に 2 つ", "h(0.5000,0,v(0.5000,1,2))@0"),
    ("4 つ", "h(0.5000,v(0.5000,0,2),v(0.5000,1,3))@0"),
];

fn leaves(node: &Node, out: &mut Vec<PaneId>) {
    match node {
        Node::Leaf(id) => out.push(*id),
        Node::Tabs { panes, .. } => out.extend(panes),
        Node::Split { a, b, .. } => {
            leaves(a, out);
            leaves(b, out);
        }
    }
}

/// `id` のある場所（1 つのペインか、重ねたタブの全体）を置き換える。
fn replace(node: &mut Node, id: PaneId, with: impl FnOnce(Node) -> Node + Copy) -> bool {
    match node {
        Node::Split { a, b, .. } => replace(a, id, with) || replace(b, id, with),
        _ if contains(node, id) => {
            *node = with(node.clone());
            true
        }
        _ => false,
    }
}

fn remove(node: &mut Node, id: PaneId) {
    match node {
        Node::Leaf(_) => {}
        Node::Tabs { panes, shown } => {
            if let Some(at) = panes.iter().position(|p| *p == id) {
                panes.remove(at);
                if *shown > at || *shown >= panes.len() {
                    *shown = shown.saturating_sub(1);
                }
                // 1 つだけ残ったら、ふつうのペインに戻す
                if let [last] = panes[..] {
                    *node = Node::Leaf(last);
                }
            }
        }
        Node::Split { a, b, .. } => {
            if **a == Node::Leaf(id) {
                *node = (**b).clone();
            } else if **b == Node::Leaf(id) {
                *node = (**a).clone();
            } else {
                remove(a, id);
                remove(b, id);
            }
        }
    }
}

/// `id` のある場所（1 つのペインか、重ねたタブの全体）までの道順。`false` は 1 つ目、`true` は 2 つ目。
fn path_to(node: &Node, id: PaneId) -> Option<Vec<bool>> {
    match node {
        Node::Split { a, b, .. } => {
            for (second, child) in [(false, a), (true, b)] {
                if let Some(mut rest) = path_to(child, id) {
                    rest.insert(0, second);
                    return Some(rest);
                }
            }
            None
        }
        _ => contains(node, id).then(Vec::new),
    }
}

fn node_at<'a>(mut node: &'a Node, path: &[bool]) -> Option<&'a Node> {
    for second in path {
        let Node::Split { a, b, .. } = node else {
            return None;
        };
        node = if *second { b } else { a };
    }
    Some(node)
}

fn node_at_mut<'a>(mut node: &'a mut Node, path: &[bool]) -> Option<&'a mut Node> {
    for second in path {
        let Node::Split { a, b, .. } = node else {
            return None;
        };
        node = if *second { b } else { a };
    }
    Some(node)
}

/// `path` の分割から上へ、同じ向きの分割が続くいちばん上の深さ。
fn run_top(root: &Node, path: &[bool]) -> usize {
    let Some(Node::Split { horizontal, .. }) = node_at(root, path) else {
        return path.len();
    };
    let mut top = path.len();
    while top > 0 {
        match node_at(root, &path[..top - 1]) {
            Some(Node::Split { horizontal: h, .. }) if h == horizontal => top -= 1,
            _ => break,
        }
    }
    top
}

/// 同じ向きの分割をたどって並ぶ、ペイン（または違う向きのまとまり）の数。
fn units(node: &Node, horizontal: bool) -> usize {
    match node {
        Node::Split {
            horizontal: h,
            a,
            b,
            ..
        } if *h == horizontal => units(a, horizontal) + units(b, horizontal),
        _ => 1,
    }
}

/// 同じ向きの分割の続きを、並ぶものが同じ幅になる割合にする。違う向きの分割の中は変えない。
fn even(node: &mut Node, horizontal: bool) {
    if let Node::Split {
        horizontal: h,
        ratio,
        a,
        b,
    } = node
    {
        if *h != horizontal {
            return;
        }
        let (na, nb) = (units(a, horizontal), units(b, horizontal));
        *ratio = na as f32 / (na + nb) as f32;
        even(a, horizontal);
        even(b, horizontal);
    }
}

/// どの分割も、同じ向きの続きを同じ幅にする。
fn even_everywhere(node: &mut Node) {
    if let Node::Split { horizontal, .. } = node {
        let horizontal = *horizontal;
        even(node, horizontal);
    }
    walk_runs(node);
}

/// 同じ向きの続きの中にある、違う向きのまとまりを同じ幅にする。
fn walk_runs(node: &mut Node) {
    let Node::Split {
        horizontal, a, b, ..
    } = node
    else {
        return;
    };
    let horizontal = *horizontal;
    for child in [a, b] {
        match &**child {
            Node::Split { horizontal: h, .. } if *h == horizontal => walk_runs(child),
            Node::Split { .. } => even_everywhere(child),
            _ => {}
        }
    }
}

/// 2 つの配置の割合が同じか（保存の桁で丸めた差は同じと見る）。
fn same_ratios(x: &Node, y: &Node) -> bool {
    match (x, y) {
        (
            Node::Split {
                ratio: r1,
                a: a1,
                b: b1,
                ..
            },
            Node::Split {
                ratio: r2,
                a: a2,
                b: b2,
                ..
            },
        ) => (r1 - r2).abs() < 0.001 && same_ratios(a1, a2) && same_ratios(b1, b2),
        _ => true,
    }
}

fn relabel(node: &mut Node, f: &impl Fn(PaneId) -> PaneId) {
    match node {
        Node::Leaf(id) => *id = f(*id),
        Node::Tabs { panes, .. } => panes.iter_mut().for_each(|id| *id = f(*id)),
        Node::Split { a, b, .. } => {
            relabel(a, f);
            relabel(b, f);
        }
    }
}

fn contains(node: &Node, id: PaneId) -> bool {
    match node {
        Node::Leaf(leaf) => *leaf == id,
        Node::Tabs { panes, .. } => panes.contains(&id),
        Node::Split { a, b, .. } => contains(a, id) || contains(b, id),
    }
}

/// 重ねたタブの中に `id` があれば、それを出す。
fn show(node: &mut Node, id: PaneId) {
    match node {
        Node::Leaf(_) => {}
        Node::Tabs { panes, shown } => {
            if let Some(at) = panes.iter().position(|p| *p == id) {
                *shown = at;
            }
        }
        Node::Split { a, b, .. } => {
            show(a, id);
            show(b, id);
        }
    }
}

/// `id` にいちばん近い、その向きに境界を持つ分割の割合を動かす。動かせたら `true`。
fn resize(node: &mut Node, id: PaneId, dir: Dir, amount: f32) -> bool {
    let Node::Split {
        horizontal,
        ratio,
        a,
        b,
    } = node
    else {
        return false;
    };
    let in_a = contains(a, id);
    if !in_a && !contains(b, id) {
        return false;
    }
    if resize(if in_a { a } else { b }, id, dir, amount) {
        return true;
    }
    // 右・下の境界は 1 つ目の側、左・上の境界は 2 つ目の側にいるときに持っている
    let owns = *horizontal == dir.horizontal() && in_a == matches!(dir, Dir::Right | Dir::Down);
    if owns {
        let sign = if matches!(dir, Dir::Right | Dir::Down) {
            1.
        } else {
            -1.
        };
        *ratio = (*ratio + sign * amount).clamp(MIN_RATIO, 1. - MIN_RATIO);
    }
    owns
}

fn halves(horizontal: bool, ratio: f32, r: Rect) -> (Rect, Rect) {
    if horizontal {
        let w = r.w * ratio;
        (
            Rect { w, ..r },
            Rect {
                x: r.x + w,
                w: r.w - w,
                ..r
            },
        )
    } else {
        let h = r.h * ratio;
        (
            Rect { h, ..r },
            Rect {
                y: r.y + h,
                h: r.h - h,
                ..r
            },
        )
    }
}

fn place(node: &Node, r: Rect, out: &mut Vec<(PaneId, Rect)>) {
    match node {
        Node::Leaf(id) => out.push((*id, r)),
        Node::Tabs { panes, shown } => out.push((panes[*shown], r)),
        Node::Split {
            horizontal,
            ratio,
            a,
            b,
        } => {
            let (ra, rb) = halves(*horizontal, *ratio, r);
            place(a, ra, out);
            place(b, rb, out);
        }
    }
}

fn borders(
    node: &Node,
    r: Rect,
    path: &mut Vec<bool>,
    out: &mut Vec<(Vec<bool>, bool, Rect, f32)>,
) {
    if let Node::Split {
        horizontal,
        ratio,
        a,
        b,
    } = node
    {
        out.push((path.clone(), *horizontal, r, *ratio));
        let (ra, rb) = halves(*horizontal, *ratio, r);
        path.push(false);
        borders(a, ra, path, out);
        path.pop();
        path.push(true);
        borders(b, rb, path, out);
        path.pop();
    }
}

fn encode(node: &Node, out: &mut String) {
    match node {
        Node::Leaf(id) => out.push_str(&id.to_string()),
        // `t(1,0,3,4)` は、0・3・4 を重ねて 2 つ目（3）を出している
        Node::Tabs { panes, shown } => {
            out.push_str(&format!("t({shown}"));
            for id in panes {
                out.push_str(&format!(",{id}"));
            }
            out.push(')');
        }
        Node::Split {
            horizontal,
            ratio,
            a,
            b,
        } => {
            out.push_str(if *horizontal { "h(" } else { "v(" });
            out.push_str(&format!("{ratio:.4},"));
            encode(a, out);
            out.push(',');
            encode(b, out);
            out.push(')');
        }
    }
}

fn decode(rest: &mut &str) -> Option<Node> {
    let horizontal = match rest.as_bytes().first()? {
        b'h' => true,
        b'v' => false,
        b't' => {
            let inner = rest[1..].strip_prefix('(')?;
            let end = inner.find(')')?;
            let mut numbers = inner[..end].split(',');
            let shown: usize = numbers.next()?.parse().ok()?;
            let panes: Vec<PaneId> = numbers
                .map(|n| n.parse().ok())
                .collect::<Option<Vec<_>>>()?;
            if panes.len() < 2 || shown >= panes.len() {
                return None;
            }
            *rest = &inner[end + 1..];
            return Some(Node::Tabs { panes, shown });
        }
        _ => {
            let end = rest
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len());
            let id = rest[..end].parse().ok()?;
            *rest = &rest[end..];
            return Some(Node::Leaf(id));
        }
    };
    *rest = rest[1..].strip_prefix('(')?;
    let comma = rest.find(',')?;
    let ratio: f32 = rest[..comma].parse().ok()?;
    // 均等にすると 11 個以上並んだ所は MIN_RATIO より小さくなるので、0 と 1 の間ならどれも読む。
    if !(ratio > 0. && ratio < 1.) {
        return None;
    }
    *rest = &rest[comma + 1..];
    let a = decode(rest)?;
    *rest = rest.strip_prefix(',')?;
    let b = decode(rest)?;
    *rest = rest.strip_prefix(')')?;
    Some(Node::Split {
        horizontal,
        ratio,
        a: Box::new(a),
        b: Box::new(b),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0 | (1 / 2) の配置。
    fn three() -> Layout {
        let mut l = Layout::default();
        assert_eq!(l.split(Dir::Right), 1);
        assert_eq!(l.split(Dir::Down), 2);
        l
    }

    #[test]
    fn split_places_the_new_pane_and_moves_there() {
        let l = three();
        assert_eq!(l.panes(), [0, 1, 2]);
        assert_eq!(l.focus(), 2);
        let rects = l.rects();
        assert_eq!(
            rects[0].1,
            Rect {
                x: 0.,
                y: 0.,
                w: 0.5,
                h: 1.
            }
        );
        assert_eq!(
            rects[1].1,
            Rect {
                x: 0.5,
                y: 0.,
                w: 0.5,
                h: 0.5
            }
        );
        assert_eq!(
            rects[2].1,
            Rect {
                x: 0.5,
                y: 0.5,
                w: 0.5,
                h: 0.5
            }
        );
        // 左や上にも分けられる
        let mut l = Layout::default();
        l.split(Dir::Left);
        assert_eq!(l.panes(), [1, 0]);
    }

    #[test]
    fn focus_moves_by_direction_and_in_order() {
        let mut l = three();
        l.focus_dir(Dir::Up);
        assert_eq!(l.focus(), 1);
        l.focus_dir(Dir::Left);
        assert_eq!(l.focus(), 0);
        // 隣がなければ動かない
        l.focus_dir(Dir::Left);
        assert_eq!(l.focus(), 0);
        // 右に 2 つ接しているときは、真ん中に近いほう（同じなら上）
        l.focus_dir(Dir::Right);
        assert_eq!(l.focus(), 1);
        l.focus_step(1);
        assert_eq!(l.focus(), 2);
        l.focus_step(1);
        assert_eq!(l.focus(), 0);
        l.focus_step(-1);
        assert_eq!(l.focus(), 2);
        l.set_focus(99);
        assert_eq!(l.focus(), 2);
    }

    #[test]
    fn swap_keeps_the_focused_pane_and_moves_it() {
        let mut l = three();
        l.swap_dir(Dir::Up);
        assert_eq!(l.panes(), [0, 2, 1]);
        assert_eq!(l.focus(), 2);
        l.swap_dir(Dir::Left);
        assert_eq!(l.panes(), [2, 0, 1]);
        l.swap_dir(Dir::Left);
        assert_eq!(l.panes(), [2, 0, 1]);
    }

    #[test]
    fn close_gives_the_space_back_and_keeps_the_last_pane() {
        let mut l = three();
        assert!(l.close(2));
        assert_eq!((l.panes(), l.focus()), (vec![0, 1], 1));
        assert_eq!(
            l.rects()[1].1,
            Rect {
                x: 0.5,
                y: 0.,
                w: 0.5,
                h: 1.
            }
        );
        assert!(!l.close(7));
        assert!(l.close(0));
        assert_eq!((l.panes(), l.focus()), (vec![1], 1));
        assert!(!l.close(1));
        // 閉じたあとに分けても、番号は重ならない
        assert_eq!(l.split(Dir::Right), 3);
    }

    #[test]
    fn resize_moves_the_nearest_border_within_limits() {
        let mut l = three();
        // 2 の上の境界を上げる
        l.resize(Dir::Up, 0.2);
        assert_eq!(
            l.rects()[2].1,
            Rect {
                x: 0.5,
                y: 0.3,
                w: 0.5,
                h: 0.7
            }
        );
        // 2 の左の境界は、0 との境界
        l.resize(Dir::Left, 0.1);
        assert!((l.rects()[0].1.w - 0.4).abs() < 1e-6);
        // その向きに境界がなければ動かない
        let before = l.clone();
        l.resize(Dir::Right, 0.1);
        l.resize(Dir::Down, 0.1);
        assert_eq!(l, before);
        // 見えなくなるほどは縮まない
        l.resize(Dir::Left, 5.);
        assert!((l.rects()[0].1.w - 0.1).abs() < 1e-6);
        // 境界のドラッグでも同じ範囲に収まる
        let borders = l.borders();
        assert_eq!(borders.len(), 2);
        assert!(borders[0].1 && !borders[1].1);
        l.set_ratio(&borders[1].0, 0.99);
        assert!((l.rects()[1].1.h - 0.9).abs() < 1e-6);
    }

    #[test]
    fn zoom_shows_only_the_focused_pane() {
        let mut l = three();
        l.toggle_zoom();
        assert_eq!(
            l.visible(),
            [(
                2,
                Rect {
                    x: 0.,
                    y: 0.,
                    w: 1.,
                    h: 1.
                }
            )]
        );
        assert!(l.borders().is_empty());
        l.toggle_zoom();
        assert_eq!(l.visible().len(), 3);
        // 分けたり閉じたりすると、拡大は解ける
        l.toggle_zoom();
        l.split(Dir::Right);
        assert!(!l.zoomed());
        // 1 つだけのときは拡大しない
        let mut one = Layout::default();
        one.toggle_zoom();
        assert!(!one.zoomed());
    }

    #[test]
    fn keys_map_to_actions_in_both_schemes() {
        use Action::*;
        let h = Keys::Herdr;
        assert_eq!(h.action("v", false), Some(Split(Dir::Right)));
        assert_eq!(h.action("-", false), Some(Split(Dir::Down)));
        assert_eq!(h.action("?", true), Some(Help));
        assert_eq!(h.action("r", false), Some(ResizeMode));
        assert_eq!(h.action("←", false), Some(Focus(Dir::Left)));
        assert_eq!(h.action("Tab", true), Some(FocusPrev));
        assert_eq!(h.action("Tab", false), Some(FocusNext));
        assert_eq!(h.action("L", true), Some(Swap(Dir::Right)));
        assert_eq!(h.action("q", false), None);
        let t = Keys::Tmux;
        assert_eq!(t.action("%", true), Some(Split(Dir::Right)));
        assert_eq!(t.action("\"", true), Some(Split(Dir::Down)));
        assert_eq!(t.action("o", false), Some(FocusNext));
        assert_eq!(t.action("!", true), Some(PopOut));
        assert_eq!(t.action("v", false), None);
        // 一覧は、同じことをするキーを 1 行にまとめる
        let help = h.help();
        assert_eq!(help[2], ("h / ←".to_owned(), "左のペインへ"));
        assert_eq!(help.len(), h.bindings().len() - 4);
        assert_eq!(Keys::from_code(Keys::Tmux.code()), Keys::Tmux);
        assert_eq!(Keys::from_code("?"), Keys::Herdr);
        // リサイズモード
        assert_eq!(resize_step("j", false), Some((false, 20.)));
        assert_eq!(resize_step("←", true), Some((true, -80.)));
        assert_eq!(resize_step("x", false), None);
        // プリセットはどれも読める
        for (name, text) in PRESETS {
            assert!(Layout::decode(text).is_some(), "{name}");
        }
    }

    #[test]
    fn grow_uses_the_border_the_pane_has() {
        let mut l = three();
        // 2 は右にも下にも境界がないので、左と上の境界が動く
        l.grow(true, 0.1);
        assert!((l.rects()[2].1.w - 0.6).abs() < 1e-6);
        l.grow(false, -0.1);
        assert!((l.rects()[2].1.h - 0.4).abs() < 1e-6);
        // 0 は右の境界が動く
        l.set_focus(0);
        l.grow(true, 0.1);
        assert!((l.rects()[0].1.w - 0.5).abs() < 1e-6);
    }

    #[test]
    fn layout_round_trips_through_its_saved_form() {
        let mut l = three();
        l.resize(Dir::Up, 0.2);
        l.focus_dir(Dir::Left);
        let text = l.encode();
        assert_eq!(text, "h(0.5000,0,v(0.3000,1,2))@0");
        let back = Layout::decode(&text).unwrap();
        assert_eq!(back.rects(), l.rects());
        assert_eq!(back.focus(), 0);
        assert_eq!(back.clone().split(Dir::Right), 3);
        for broken in [
            "",
            "0",
            "h(0.5,0,1)",
            "h(0.5,0,0)@0",
            "h(2,0,1)@0",
            "h(0.5,0,1)@9",
            "x@0",
            "0@0junk",
            "h(0.5,0,1))@0",
        ] {
            assert_eq!(Layout::decode(broken), None, "{broken}");
        }
        assert_eq!(Layout::decode("0@0"), Some(Layout::default()));
    }

    /// 決まった手順で作る、いろいろな形の配置。
    fn 乱数の配置(seed: u32) -> Layout {
        let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(12_345);
        let mut next = move |n: u32| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 16) % n
        };
        let mut l = Layout::default();
        let panes = 2 + next(12);
        for _ in 1..panes {
            let all = l.panes();
            let at = all[next(all.len() as u32) as usize];
            l.set_focus(at);
            let dir = [Dir::Left, Dir::Right, Dir::Up, Dir::Down][next(4) as usize];
            l.split(dir);
            if next(3) == 0 {
                let all = l.panes();
                l.set_focus(all[next(all.len() as u32) as usize]);
                let amount = [0.1, 0.2, 0.3][next(3) as usize];
                l.resize(
                    [Dir::Left, Dir::Right, Dir::Up, Dir::Down][next(4) as usize],
                    amount,
                );
            }
        }
        l
    }

    /// 隣になれるペインと、今のペインの真ん中からの遠さ（別の書き方で確かめる）。
    fn 隣の候補(l: &Layout, dir: Dir) -> Vec<(PaneId, f32)> {
        let rects = l.rects();
        let Some((_, me)) = rects.iter().find(|(id, _)| *id == l.focus()) else {
            return Vec::new();
        };
        let (left, right, top, bottom) = (me.x, me.x + me.w, me.y, me.y + me.h);
        let mut out = Vec::new();
        for (id, r) in &rects {
            if *id == l.focus() {
                continue;
            }
            let (rl, rr, rt, rb) = (r.x, r.x + r.w, r.y, r.y + r.h);
            let touches = match dir {
                Dir::Left => (rr - left).abs() < 1e-4,
                Dir::Right => (rl - right).abs() < 1e-4,
                Dir::Up => (rb - top).abs() < 1e-4,
                Dir::Down => (rt - bottom).abs() < 1e-4,
            };
            let overlap = match dir {
                Dir::Left | Dir::Right => rt < bottom - 1e-4 && rb > top + 1e-4,
                Dir::Up | Dir::Down => rl < right - 1e-4 && rr > left + 1e-4,
            };
            if !(touches && overlap) {
                continue;
            }
            let gap = match dir {
                Dir::Left | Dir::Right => ((rt + rb) / 2. - (top + bottom) / 2.).abs(),
                Dir::Up | Dir::Down => ((rl + rr) / 2. - (left + right) / 2.).abs(),
            };
            out.push((*id, gap));
        }
        out
    }

    #[test]
    fn 隣のペインはどんな配置でも辺の接し方と真ん中の近さで決まる() {
        let mut found = [0usize; 4];
        for seed in 0..6000 {
            let mut l = 乱数の配置(seed);
            for pane in l.panes() {
                l.set_focus(pane);
                for (n, dir) in [Dir::Left, Dir::Right, Dir::Up, Dir::Down]
                    .into_iter()
                    .enumerate()
                {
                    let candidates = 隣の候補(&l, dir);
                    let got = l.neighbor(dir);
                    let note = format!("seed {seed} pane {pane} {dir:?}");
                    if candidates.is_empty() {
                        assert_eq!(got, None, "{note}");
                        continue;
                    }
                    found[n] += 1;
                    let best = candidates.iter().map(|c| c.1).fold(f32::MAX, f32::min);
                    let got = got.unwrap_or_else(|| panic!("{note}: 恒久の平"));
                    let gap = candidates.iter().find(|c| c.0 == got).map(|c| c.1);
                    // 同じ遠さのペインが並ぶときは、どちらでもよい
                    assert!(gap.is_some_and(|g| g - best < 1e-4), "{note}: {got}");
                }
            }
        }
        assert!(found.iter().all(|n| *n > 1000), "{found:?}");
    }

    #[test]
    fn 角だけが接しているペインは隣にならない() {
        // 右の列は上半分（1）と下半分を細かく分けたもの。左の列は上半分の中に細かく積む。
        // 分けると同じ高さに並び直すので、割合を書いた形から作る
        let l = Layout::decode(
            "h(0.5000,v(0.5000,v(0.5000,0,v(0.5000,5,v(0.5000,6,7))),4),v(0.5000,1,v(0.5000,2,3)))@7",
        )
        .unwrap();
        // 7 は、左の列の、上半分の底にある細いペイン
        assert_eq!(l.focus(), 7);
        // 右には、同じ高さの 1 がある。角だけが接している 2 は選ばない
        assert_eq!(l.neighbor(Dir::Right), Some(1));
        assert_eq!(l.neighbor(Dir::Left), None);
    }

    #[test]
    fn 先頭のペインを閉じたら次のペインに移り他は前のペインに移る() {
        let mut l = Layout::default();
        l.split(Dir::Right);
        l.split(Dir::Right);
        assert_eq!(l.panes(), [0, 1, 2]);
        l.set_focus(0);
        assert!(l.close(0));
        assert_eq!(l.focus(), 1);
        let mut l = Layout::default();
        l.split(Dir::Right);
        l.split(Dir::Right);
        l.set_focus(2);
        assert!(l.close(2));
        assert_eq!(l.focus(), 1);
        let mut l = Layout::default();
        l.split(Dir::Right);
        l.split(Dir::Right);
        l.set_focus(2);
        assert!(l.close(1));
        assert_eq!(l.focus(), 2);
    }

    #[test]
    fn 拡大は二つ以上あるときだけできる() {
        let mut l = Layout::default();
        l.toggle_zoom();
        assert!(!l.zoomed());
        l.split(Dir::Right);
        l.toggle_zoom();
        assert!(l.zoomed());
        l.toggle_zoom();
        assert!(!l.zoomed());
    }

    #[test]
    fn キー割り当ての名前() {
        assert_eq!(Keys::Herdr.label(), "herdr");
        assert_eq!(Keys::Tmux.label(), "tmux");
    }

    #[test]
    fn リサイズモードのキーは広げる向きと量を返す() {
        assert_eq!(resize_step("l", false), Some((true, 20.)));
        assert_eq!(resize_step("L", true), Some((true, 80.)));
        assert_eq!(resize_step("→", false), Some((true, 20.)));
        assert_eq!(resize_step("h", false), Some((true, -20.)));
        assert_eq!(resize_step("←", true), Some((true, -80.)));
        assert_eq!(resize_step("j", false), Some((false, 20.)));
        assert_eq!(resize_step("↓", true), Some((false, 80.)));
        assert_eq!(resize_step("k", false), Some((false, -20.)));
        assert_eq!(resize_step("K", true), Some((false, -80.)));
        assert_eq!(resize_step("↑", false), Some((false, -20.)));
        assert_eq!(resize_step("x", false), None);
    }

    #[test]
    fn 境界は動かしても範囲の外へは出ない() {
        let mut l = Layout::default();
        l.split(Dir::Right);
        l.set_focus(0);
        l.resize(Dir::Right, 0.9);
        let w = l.rects()[0].1.w;
        assert!((w - 0.9).abs() < 1e-6, "{w}");
        l.resize(Dir::Left, 0.9);
        l.resize(Dir::Right, -2.);
        let w = l.rects()[0].1.w;
        assert!((w - 0.1).abs() < 1e-6, "{w}");
    }

    #[test]
    fn 保存した割合は0と1の間だけ読む() {
        assert!(Layout::decode("h(0.9000,0,1)@0").is_some());
        assert!(Layout::decode("h(0.9500,0,1)@0").is_some());
        assert!(Layout::decode("h(0.0500,0,1)@0").is_some());
        for bad in ["0.0000", "1.0000", "-0.1000", "1.5000", "NaN", "inf"] {
            assert!(
                Layout::decode(&format!("h({bad},0,1)@0")).is_none(),
                "{bad}"
            );
        }
    }

    #[test]
    fn たくさん並べて均等にした配置も保存して読み直せる() {
        for n in [11, 20, 40] {
            for dir in [Dir::Right, Dir::Down] {
                let mut l = Layout::default();
                for _ in 1..n {
                    l.split(dir);
                }
                assert_eq!(l.panes().len(), n);
                assert!(l.is_even());
                let back = Layout::decode(&l.encode()).expect("し専制と隷");
                assert_eq!(back.panes(), l.panes());
                assert!(back.is_even());
                for ((ia, ra), (ib, rb)) in l.rects().iter().zip(back.rects().iter()) {
                    assert_eq!(ia, ib);
                    assert!((ra.x - rb.x).abs() < 1e-3 && (ra.w - rb.w).abs() < 1e-3);
                    assert!((ra.y - rb.y).abs() < 1e-3 && (ra.h - rb.h).abs() < 1e-3);
                }
            }
        }
    }

    #[test]
    fn tabs_stack_panes_in_one_place() {
        let mut l = three();
        // 2 にタブを足すと、同じ場所に 3 が重なり、3 が出る
        assert_eq!(l.add_tab(), 3);
        assert_eq!(l.focus(), 3);
        assert_eq!(l.panes(), [0, 1, 2, 3]);
        assert_eq!(l.tabs(3), [2, 3]);
        assert_eq!(l.tabs(2), [2, 3]);
        assert!(l.tabs(0).is_empty());
        let shown: Vec<PaneId> = l.rects().iter().map(|(id, _)| *id).collect();
        assert_eq!(shown, [0, 1, 3]);
        // 出しているタブのとなりに足す
        l.set_focus(2);
        assert_eq!(l.add_tab(), 4);
        assert_eq!(l.tabs(4), [2, 4, 3]);
        // タブを順に移ると、出すペインも替わる
        l.tab_step(1);
        assert_eq!(l.focus(), 3);
        l.tab_step(1);
        assert_eq!(l.focus(), 2);
        l.tab_step(-1);
        assert_eq!(l.focus(), 3);
        assert_eq!(l.rects().last().map(|(id, _)| *id), Some(3));
        // 隠れているタブへ移ると、それが出る
        l.set_focus(4);
        assert_eq!(l.rects().last().map(|(id, _)| *id), Some(4));
        // ペインを順に移るときも、隠れているタブが出る
        l.set_focus(1);
        l.focus_step(1);
        assert_eq!(l.focus(), 2);
        assert_eq!(l.rects().last().map(|(id, _)| *id), Some(2));
        // 重ねた場所ごと分けられる
        let rect = l.rects().last().unwrap().1;
        assert_eq!(l.split(Dir::Right), 5);
        assert_eq!(l.tabs(2), [2, 4, 3]);
        let now = l.rects();
        assert_eq!(now[2].0, 2);
        assert_eq!(now[2].1.w, rect.w / 2.);
    }

    #[test]
    fn closing_tabs_leaves_a_plain_pane() {
        let mut l = three();
        l.add_tab();
        l.add_tab();
        assert_eq!(l.tabs(2), [2, 3, 4]);
        // 出しているタブを閉じると、前のタブが出る
        assert!(l.close(4));
        assert_eq!(l.focus(), 3);
        assert_eq!(l.rects().last().map(|(id, _)| *id), Some(3));
        // 隠れているタブを閉じても、出しているタブはそのまま
        assert!(l.close(2));
        assert_eq!(l.focus(), 3);
        assert!(l.tabs(3).is_empty());
        assert_eq!(l.panes(), [0, 1, 3]);
        assert_eq!(l.encode(), "h(0.5000,0,v(0.5000,1,3))@3");
    }

    #[test]
    fn tabs_survive_save_and_load() {
        let mut l = three();
        l.add_tab();
        l.add_tab();
        l.set_focus(3);
        let text = l.encode();
        assert_eq!(text, "h(0.5000,0,v(0.5000,1,t(1,2,3,4)))@3");
        let back = Layout::decode(&text).unwrap();
        assert_eq!(back.encode(), text);
        assert_eq!(back.tabs(2), [2, 3, 4]);
        assert_eq!(back.rects(), l.rects());
        // 読んだあとに足すペインは、番号が重ならない
        let mut more = back.clone();
        assert_eq!(more.add_tab(), 5);
        // 今のペインが隠れているタブなら、それを出して読む
        let hidden = Layout::decode("t(0,0,1)@1").unwrap();
        assert_eq!(hidden.rects()[0].0, 1);
        // 1 つだけのタブ、出すタブがない、同じ番号が 2 度、は読まない
        for bad in [
            "t(0,1)@1",
            "t(2,0,1)@0",
            "t(0,1,1)@1",
            "t(0,0,1@0",
            "t(a,0,1)@0",
        ] {
            assert_eq!(Layout::decode(bad), None, "{bad}");
        }
    }

    #[test]
    fn tabs_move_within_and_between_places() {
        let mut l = three();
        l.add_tab();
        l.add_tab();
        assert_eq!(l.tabs(2), [2, 3, 4]);
        // 同じ場所の中で並べ替える
        assert!(l.move_tab(4, 2, false));
        assert_eq!(l.tabs(2), [4, 2, 3]);
        assert_eq!(l.focus(), 4);
        assert_eq!(l.rects().last().map(|(id, _)| *id), Some(4));
        assert!(l.move_tab(4, 3, true));
        assert_eq!(l.tabs(2), [2, 3, 4]);
        // 別のペインへ移すと、そこにタブができる
        assert!(l.move_tab(3, 0, true));
        assert_eq!(l.tabs(0), [0, 3]);
        assert_eq!(l.tabs(2), [2, 4]);
        assert_eq!(l.focus(), 3);
        assert_eq!(l.rects()[0].0, 3);
        // 重ねていないペインを移すと、その場所はなくなる
        assert!(l.move_tab(1, 2, false));
        assert_eq!(l.tabs(2), [1, 2, 4]);
        assert_eq!(l.rects().len(), 2);
        assert_eq!(l.panes(), [0, 3, 1, 2, 4]);
        // タブが 1 つ残った場所は、ふつうのペインに戻る
        assert!(l.move_tab(3, 4, true));
        assert!(l.tabs(0).is_empty());
        // 自分自身や、ないペインへは動かさない
        let before = l.clone();
        assert!(!l.move_tab(2, 2, true));
        assert!(!l.move_tab(2, 99, true));
        assert!(!l.move_tab(99, 2, true));
        assert_eq!(l, before);
        // 保存して読み直しても同じ
        assert_eq!(Layout::decode(&l.encode()).unwrap().encode(), l.encode());
    }

    fn widths(l: &Layout) -> Vec<f32> {
        l.rects().iter().map(|(_, r)| r.w).collect()
    }

    fn close_to(got: &[f32], want: &[f32]) -> bool {
        got.len() == want.len() && got.iter().zip(want).all(|(g, w)| (g - w).abs() < 0.0005)
    }

    #[test]
    fn 右に分けるたびに並んだペインは同じ幅になる() {
        let mut l = Layout::default();
        l.split(Dir::Right);
        assert!(close_to(&widths(&l), &[0.5, 0.5]));
        // 右のペインをさらに右に分けても、3 つとも同じ幅
        l.split(Dir::Right);
        assert!(close_to(&widths(&l), &[1. / 3., 1. / 3., 1. / 3.]));
        // 真ん中を分けても、左に分けても同じ
        l.set_focus(1);
        l.split(Dir::Left);
        assert!(close_to(&widths(&l), &[0.25; 4]));
        assert!(l.is_even());
        // 上下に分けたペインの幅は変えず、上下は同じ高さ
        l.set_focus(0);
        l.split(Dir::Down);
        assert!(close_to(&widths(&l), &[0.25; 5]));
        let heights: Vec<f32> = l.rects().iter().map(|(_, r)| r.h).collect();
        assert!(close_to(&heights, &[0.5, 0.5, 1., 1., 1.]));
    }

    #[test]
    fn 閉じたら残りも同じ幅になるが手で動かした幅は残る() {
        let mut l = Layout::default();
        l.split(Dir::Right);
        l.split(Dir::Right);
        l.split(Dir::Right);
        assert!(l.close(1));
        assert!(close_to(&widths(&l), &[1. / 3., 1. / 3., 1. / 3.]));
        // 境界を手で動かしたあとは、閉じても残りの割合を変えない
        let (path, ..) = l.borders()[0].clone();
        l.set_ratio(&path, 0.6);
        assert!(!l.is_even());
        let before = l.rects()[0].1.w;
        assert!(l.close(l.panes()[2]));
        assert!((l.rects()[0].1.w - before).abs() < 0.0005);
    }

    #[test]
    fn 境界から同じ向きの並びを均等に戻す() {
        // 左 | (真ん中 | 右) を手で動かしてから、真ん中の境界で戻す
        let mut l = Layout::default();
        l.split(Dir::Right);
        l.split(Dir::Right);
        l.split(Dir::Down);
        for (path, ..) in l.borders() {
            l.set_ratio(&path, 0.7);
        }
        let inner = l
            .borders()
            .into_iter()
            .find(|(path, horizontal, ..)| *horizontal && !path.is_empty())
            .unwrap()
            .0;
        l.even_out(&inner);
        assert!(close_to(&widths(&l), &[1. / 3., 1. / 3., 1. / 3., 1. / 3.]));
        // 上下の分割は、左右の並びに入らないので変わらない
        let heights: Vec<f32> = l.rects().iter().map(|(_, r)| r.h).collect();
        assert!(close_to(&heights, &[1., 1., 0.7, 0.3]));
        // 全部をそろえると、上下も同じ高さになる
        l.even_all();
        assert!(l.is_even());
        let heights: Vec<f32> = l.rects().iter().map(|(_, r)| r.h).collect();
        assert!(close_to(&heights, &[1., 1., 0.5, 0.5]));
        // 保存して読み直しても同じ幅
        let back = Layout::decode(&l.encode()).unwrap();
        assert!(close_to(&widths(&back), &widths(&l)));
        assert!(back.is_even());
    }

    #[test]
    fn 均等にするキー() {
        assert_eq!(Keys::Herdr.action("=", false), Some(Action::Even));
        assert_eq!(Keys::Tmux.action("E", true), Some(Action::Even));
    }

    #[test]
    fn 均等にするのはどんな配置でも全部のペインを残して同じ並びのまま() {
        for seed in 0..200 {
            let mut l = 乱数の配置(seed);
            let panes = l.panes();
            let focus = l.focus();
            l.even_all();
            assert_eq!(l.panes(), panes);
            assert_eq!(l.focus(), focus);
            assert!(l.is_even());
            // 面積の合計は 1 のまま
            let area: f32 = l.rects().iter().map(|(_, r)| r.w * r.h).sum();
            assert!((area - 1.).abs() < 0.001, "{seed}: {area}");
        }
    }
}
