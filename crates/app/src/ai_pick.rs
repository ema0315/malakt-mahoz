//! サービスとモデルを、検索して選ぶ一覧。
//!
//! チャットの入力欄の下のボタンからはポップオーバーで、設定の「サービス」の行からはその場に出す。
//! どちらも同じ中身（上に検索欄、見出しで分けた一覧）で、↑↓ と Enter でも選べる。

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::Provider;

use crate::ai::{KeyState, Session};
use crate::feel::{self, Lit};
use crate::render::app_icon;

/// 参照する寸法を、画面全体の拡大率に合わせる。
const fn px(value: f32) -> Pixels {
    gpui_kit::px(value * crate::UI_SCALE)
}

/// 何を選ぶ一覧か。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// サービス。検索すると、サービスごとのモデルも出る。
    Service,
    /// 今のサービスのモデル。
    Model,
}

/// 一覧の 1 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// 見出し。選べない。
    Head(SharedString),
    Service(Provider),
    Model {
        provider: Provider,
        id: SharedString,
    },
    /// 一覧にないモデルの ID を、入力したまま使う。
    Typed(SharedString),
    /// サービスを足す。
    Add,
}

impl Entry {
    fn selectable(&self) -> bool {
        !matches!(self, Entry::Head(_))
    }
}

/// 一覧から起きたこと。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerEvent {
    /// サービスを足した。名前と URL を入れる所を開く。
    Added,
}

/// はじめからあるサービスの見出し。
const HEAD_SERVICES: &str = "サービス";
/// OpenAI の API と同じ形で呼ぶサービスの見出し。
const HEAD_COMPAT: &str = "OpenAI 互換";
/// ユーザーが足したサービスの見出し。
const HEAD_CUSTOM: &str = "追加したサービス";
const HEAD_PRESETS: &str = "おすすめ";

/// 検索の言葉に合う、今のサービスのモデル。おすすめを先に、残りは名前の頭でまとめる。
pub fn model_groups(session: &Session, query: &str) -> Vec<(SharedString, Vec<SharedString>)> {
    let query = query.trim().to_lowercase();
    // ID でも、画面に出す名前（「haiku 5.5」など）でも探せる
    let matches = |m: &str| {
        query.is_empty()
            || m.to_lowercase().contains(&query)
            || session.model_label(m).to_lowercase().contains(&query)
    };
    let presets: Vec<SharedString> = session
        .provider
        .models()
        .iter()
        .filter(|m| matches(m))
        .map(|m| SharedString::from(*m))
        .collect();
    let mut rest: Vec<SharedString> = Vec::new();
    let current = SharedString::from(session.model().to_owned());
    for m in session.listed.iter().chain(std::iter::once(&current)) {
        if !m.is_empty() && matches(m) && !presets.contains(m) && !rest.contains(m) {
            rest.push(m.clone());
        }
    }
    rest.sort();
    let mut groups: Vec<(SharedString, Vec<SharedString>)> = Vec::new();
    if !presets.is_empty() {
        groups.push((HEAD_PRESETS.into(), presets));
    }
    for m in rest {
        // 「glm-5.3」なら「glm」。同じ頭のモデルを 1 つにまとめる
        let family: SharedString = m
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect::<String>()
            .into();
        match groups
            .iter_mut()
            .skip_while(|(g, _)| g == HEAD_PRESETS)
            .find(|(g, _)| *g == family)
        {
            Some((_, names)) => names.push(m),
            None => groups.push((family, vec![m])),
        }
    }
    groups
}

/// 一覧に出す行。
pub fn entries(kind: Kind, query: &str, session: &Session) -> Vec<Entry> {
    let typed = query.trim();
    let query = typed.to_lowercase();
    let mut out = Vec::new();
    match kind {
        Kind::Model => {
            let mut exact = false;
            for (group, models) in model_groups(session, &query) {
                out.push(Entry::Head(group));
                for id in models {
                    exact |= id.as_ref() == typed;
                    out.push(Entry::Model {
                        provider: session.provider,
                        id,
                    });
                }
            }
            if !typed.is_empty() && !exact {
                out.push(Entry::Typed(typed.to_owned().into()));
            }
        }
        Kind::Service => {
            let providers = session.providers();
            // 名前でも、設定の名前（openrouter）でも、URL でも探せる
            let hit = |p: &Provider| {
                query.is_empty()
                    || p.label().to_lowercase().contains(&query)
                    || p.as_str().contains(&query)
                    || p.compat()
                        .is_some_and(|c| c.base.to_lowercase().contains(&query))
            };
            let head_of = |p: &Provider| match p.compat() {
                None => HEAD_SERVICES,
                Some(c) if c.is_custom() => HEAD_CUSTOM,
                Some(_) => HEAD_COMPAT,
            };
            for head in [HEAD_SERVICES, HEAD_COMPAT, HEAD_CUSTOM] {
                let group: Vec<Provider> = providers
                    .iter()
                    .copied()
                    .filter(|p| head_of(p) == head && hit(p))
                    .collect();
                if !group.is_empty() {
                    out.push(Entry::Head(head.into()));
                    out.extend(group.into_iter().map(Entry::Service));
                }
            }
            // 検索したときは、サービスをまたいでモデルも探す
            if !query.is_empty() {
                for p in providers {
                    let known = p.models().iter().map(|m| SharedString::from(*m));
                    let listed: &[SharedString] = if p == session.provider {
                        &session.listed
                    } else {
                        &[]
                    };
                    let mut models: Vec<SharedString> = Vec::new();
                    for m in known.chain(listed.iter().cloned()) {
                        let found = m.to_lowercase().contains(&query)
                            || session.model_label(&m).to_lowercase().contains(&query);
                        if found && !models.contains(&m) {
                            models.push(m);
                        }
                    }
                    if !models.is_empty() {
                        out.push(Entry::Head(p.label().into()));
                        out.extend(
                            models
                                .into_iter()
                                .map(|id| Entry::Model { provider: p, id }),
                        );
                    }
                }
            }
            // サービスを足すのは、設定を持つ右のチャットと設定の画面でだけ
            if !session.guest {
                out.push(Entry::Add);
            }
        }
    }
    out
}

/// サービスとモデルを選ぶ一覧。
pub struct AiPicker {
    session: Entity<Session>,
    input: Entity<InputState>,
    /// 開いている一覧。
    open: Option<Kind>,
    /// ↑↓ で選んでいる行（`entries` の位置）。
    cursor: usize,
    scroll: ScrollHandle,
    /// 行の ID の頭。同じ画面に 2 つ出しても重ならないようにする。
    name: &'static str,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PickerEvent> for AiPicker {}

impl AiPicker {
    pub fn new(
        session: Entity<Session>,
        name: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("検索"));
        let subscriptions =
            vec![
                cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::PressEnter { .. } => this.confirm(window, cx),
                        InputEvent::Change => {
                            this.cursor = this.first_row(cx);
                            this.scroll.scroll_to_item(this.cursor);
                            cx.notify();
                        }
                        _ => {}
                    }
                }),
                // モデルの一覧が届いたら、出し直す
                cx.observe(&session, |_, _, cx| cx.notify()),
            ];
        Self {
            session,
            input,
            open: None,
            cursor: 0,
            scroll: ScrollHandle::new(),
            name,
            _subscriptions: subscriptions,
        }
    }

    pub fn open(&self) -> Option<Kind> {
        self.open
    }

    /// 選ぶ先の会話を替える（ペインに出す会話を替えたとき）。開いていた一覧は閉じる。
    pub fn set_session(&mut self, session: Entity<Session>, cx: &mut Context<Self>) {
        if self.session == session {
            return;
        }
        // 前の会話の見張りを外して、新しい会話のモデルの一覧が届いたら出し直す
        self._subscriptions.truncate(1);
        self._subscriptions
            .push(cx.observe(&session, |_, _, cx| cx.notify()));
        self.session = session;
        self.open = None;
        self.cursor = 0;
        cx.notify();
    }

    /// 検索欄。ポップオーバーが開くときに、ここにフォーカスを移す。
    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }

    fn rows(&self, cx: &App) -> Vec<Entry> {
        let Some(kind) = self.open else {
            return Vec::new();
        };
        let query = self.input.read(cx).value().to_string();
        entries(kind, &query, self.session.read(cx))
    }

    /// 開いたときと検索したときに選んでおく行。検索していなければ今の値、していれば先頭。
    fn first_row(&self, cx: &App) -> usize {
        let rows = self.rows(cx);
        let session = self.session.read(cx);
        let searching = !self.input.read(cx).value().trim().is_empty();
        let current = rows.iter().position(|row| match row {
            Entry::Service(p) => *p == session.provider,
            Entry::Model { provider, id } => {
                *provider == session.provider && id.as_ref() == session.model()
            }
            _ => false,
        });
        current
            .filter(|_| !searching)
            .or_else(|| rows.iter().position(Entry::selectable))
            .unwrap_or(0)
    }

    /// 一覧を開く。検索欄を空にして、そこに書けるようにする。
    pub fn show(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        self.open = Some(kind);
        self.input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        if kind == Kind::Model {
            self.session.update(cx, |s, cx| {
                // ローカル AI は、開くたびに読み直す（入れたばかりのモデルも出す）
                let local = s.provider == Provider::Local && !s.local_searching;
                if local || (s.listed.is_empty() && matches!(s.key, KeyState::Present { .. })) {
                    s.fetch_models(cx);
                }
            });
        }
        self.cursor = self.first_row(cx);
        self.scroll.scroll_to_item(self.cursor);
        cx.notify();
    }

    /// `kind` の一覧を閉じる。ほかの一覧に開き直したあとなら、何もしない。
    pub fn hide(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if self.open == Some(kind) {
            self.close(cx);
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            cx.notify();
        }
    }

    pub fn toggle(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if self.open == Some(kind) {
            self.close(cx);
        } else {
            self.show(kind, window, cx);
        }
    }

    /// ↑↓ で、選べる行を 1 つ動く。端では反対の端へ回る。
    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        let count = rows.len();
        if !rows.iter().any(Entry::selectable) {
            return;
        }
        let mut at = self.cursor.min(count - 1);
        loop {
            at = if down {
                (at + 1) % count
            } else {
                (at + count - 1) % count
            };
            if rows[at].selectable() {
                break;
            }
        }
        self.cursor = at;
        self.scroll.scroll_to_item(at);
        cx.notify();
    }

    /// Enter で、選んでいる行を選ぶ。
    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        if let Some(row) = rows.get(self.cursor).filter(|row| row.selectable()) {
            self.pick(row.clone(), window, cx);
        }
    }

    fn pick(&mut self, row: Entry, window: &mut Window, cx: &mut Context<Self>) {
        let added = self.session.update(cx, |s, cx| match &row {
            Entry::Service(p) => {
                s.set_provider(*p, cx);
                false
            }
            Entry::Model { provider, id } => {
                s.set_provider_model(*provider, id, cx);
                false
            }
            Entry::Typed(id) => {
                s.set_model(id, cx);
                false
            }
            Entry::Add => s.add_custom(cx).is_some(),
            Entry::Head(_) => false,
        });
        self.input.update(cx, |s, cx| s.set_value("", window, cx));
        self.close(cx);
        if added {
            cx.emit(PickerEvent::Added);
        }
    }

    fn row(&self, ix: usize, entry: &Entry, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let session = self.session.read(cx);
        let (checked, icon, label, hint, tip): (
            bool,
            Option<&'static str>,
            SharedString,
            Option<SharedString>,
            Option<SharedString>,
        ) = match entry {
            Entry::Head(text) => {
                return div()
                    .px_2()
                    .pt_2()
                    .pb_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(text.clone())
                    .into_any_element()
            }
            Entry::Service(p) => {
                // 足したサービスは、どこへ送るかを横に出す
                let host = p.compat().filter(|c| c.is_custom()).map(|c| {
                    let rest = c.base.split_once("://").map_or(c.base, |(_, rest)| rest);
                    SharedString::from(rest.split('/').next().unwrap_or_default().to_owned())
                });
                (
                    *p == session.provider,
                    None,
                    p.label().into(),
                    host.filter(|h| !h.is_empty()),
                    p.compat()
                        .map(|c| c.base.into())
                        .filter(|b: &SharedString| !b.is_empty()),
                )
            }
            Entry::Model { provider, id } => (
                *provider == session.provider && id.as_ref() == session.model(),
                None,
                session.model_label(id),
                None,
                Some(id.clone()),
            ),
            Entry::Typed(id) => (
                false,
                Some("pen"),
                id.clone(),
                Some("この ID を使う".into()),
                None,
            ),
            Entry::Add => (false, Some("plus"), "サービスを追加".into(), None, None),
        };
        let active = self.cursor == ix;
        let chosen = entry.clone();
        // ローカル AI のモデルは、ツールと画像を使えるかを印で出す
        let abilities = match entry {
            Entry::Model { provider, id } if *provider == session.provider => {
                session.model_abilities(id)
            }
            _ => Vec::new(),
        };
        let tip: Option<SharedString> = match (tip, abilities.is_empty()) {
            (Some(tip), false) => {
                let names: Vec<&str> = abilities.iter().map(|(_, name)| *name).collect();
                Some(format!("{tip}（{}）", names.join("・")).into())
            }
            (tip, _) => tip,
        };
        div()
            .id((self.name, ix))
            .flex()
            .flex_row()
            .flex_none()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(feel::md())
            .items_center()
            .text_sm()
            .cursor_pointer()
            .when(active, |d| d.bg(theme.accent))
            .lit(theme.muted, cx)
            .active(|s| s.opacity(0.6))
            .child(
                div()
                    .w_4()
                    .flex_none()
                    .when(checked, |d| d.child(app_icon("check").size_4()))
                    .when_some(icon, |d, icon| {
                        d.child(app_icon(icon).size_4().text_color(theme.muted_foreground))
                    }),
            )
            .child(div().flex_1().min_w_0().truncate().child(label))
            .children(
                abilities
                    .into_iter()
                    .map(|(icon, _)| app_icon(icon).size_3p5().text_color(theme.muted_foreground)),
            )
            .when_some(hint, |d, hint| {
                d.child(
                    div()
                        .flex_none()
                        .max_w(px(120.))
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(hint),
                )
            })
            .when_some(tip, |d, tip| {
                d.tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
            })
            // マウスを乗せた行を、↑↓ の続きの場所にする
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.cursor != ix {
                    this.cursor = ix;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.pick(chosen.clone(), window, cx)
            }))
            .test_support()
            .into_any_element()
    }
}

impl Render for AiPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let rows = self.rows(cx);
        let mut list = div()
            .id((self.name, 10_000usize))
            .flex()
            .flex_col()
            .max_h(px(320.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p_1();
        // 「サービスを追加」は、一覧をスクロールしても下に出したままにする
        let mut foot = None;
        for (ix, entry) in rows.iter().enumerate() {
            let row = self.row(ix, entry, cx);
            if *entry == Entry::Add {
                foot = Some(row);
            } else {
                list = list.child(row);
            }
        }
        div()
            .flex()
            .flex_col()
            .w_full()
            // ↑↓ は一覧を動く。検索欄の先頭・末尾へは動かさない
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                let down = match e.keystroke.key.as_str() {
                    "down" => true,
                    "up" => false,
                    // Esc は、この一覧だけを閉じる
                    "escape" => {
                        this.close(cx);
                        cx.stop_propagation();
                        return;
                    }
                    _ => return,
                };
                this.step(down, cx);
                crate::caret::cancel(cx);
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .p_1()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        Input::new(&self.input)
                            .id(self.name)
                            .aria_label("検索")
                            .small()
                            .appearance(false)
                            .prefix(
                                app_icon("search")
                                    .size_3p5()
                                    .text_color(theme.muted_foreground),
                            )
                            .flex_1(),
                    ),
            )
            .child(
                div()
                    .relative()
                    .child(list)
                    .child(crate::scroll::bar("ai-pick", &self.scroll)),
            )
            .when_some(foot, |d, foot| {
                d.child(
                    div()
                        .p_1()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(foot),
                )
            })
    }
}
