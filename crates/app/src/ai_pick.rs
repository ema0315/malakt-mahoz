use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::provider::Access;
use malakt_ai::shelf::shelve;
use malakt_ai::Provider;
use malakt_words::{mark, say};

use crate::ai::Session;
use crate::feel::{self, Lit};
use crate::press::button;
use crate::render::app_icon;

const fn px(value: f32) -> Pixels {
    gpui_kit::px(value * crate::UI_SCALE)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Service,
    Model,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Head(SharedString),
    ModelsOf(Provider),
    Service(Provider),
    Model {
        provider: Provider,
        id: SharedString,
    },
    Typed(SharedString),
    Add,
}

impl Entry {
    fn selectable(&self) -> bool {
        !matches!(self, Entry::Head(_) | Entry::ModelsOf(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerEvent {
    Added,
    Picked,
    Unset(Provider),
}

const HEAD_PRESETS: &str = mark!("おすすめ");

pub fn model_groups(session: &Session, query: &str) -> Vec<(SharedString, Vec<SharedString>)> {
    let query = query.trim().to_lowercase();
    let matches = |m: &str| {
        query.is_empty()
            || m.to_lowercase().contains(&query)
            || session.model_label(m).to_lowercase().contains(&query)
    };
    let presets: Vec<SharedString> = session
        .recommended_models()
        .into_iter()
        .filter(|m| matches(m))
        .collect();
    if session.provider.is_agent() {
        return agent_groups(session, matches);
    }
    let mut rest: Vec<SharedString> = Vec::new();
    let mut seen: std::collections::HashSet<&SharedString> = presets.iter().collect();
    let current = SharedString::from(session.model().to_owned());
    for m in session.listed.iter().chain(std::iter::once(&current)) {
        if !m.is_empty() && !seen.contains(m) && matches(m) {
            seen.insert(m);
            rest.push(m.clone());
        }
    }
    rest.sort();
    let mut groups: Vec<(SharedString, Vec<SharedString>)> = Vec::new();
    if !presets.is_empty() {
        groups.push((malakt_words::tell(HEAD_PRESETS).into(), presets));
    }
    for m in rest {
        let family: SharedString = m
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect::<String>()
            .into();
        match groups
            .iter_mut()
            .skip_while(|(g, _)| g == malakt_words::tell(HEAD_PRESETS))
            .find(|(g, _)| *g == family)
        {
            Some((_, names)) => names.push(m),
            None => groups.push((family, vec![m])),
        }
    }
    groups
}

fn agent_groups(
    session: &Session,
    matches: impl Fn(&str) -> bool,
) -> Vec<(SharedString, Vec<SharedString>)> {
    let current = SharedString::from(session.model().to_owned());
    let missing = (!current.is_empty() && !session.listed.contains(&current)).then_some(current);
    let mut groups: Vec<(SharedString, Vec<SharedString>)> = Vec::new();
    for id in session.listed.iter().cloned().chain(missing) {
        if !matches(&id) {
            continue;
        }
        let group: SharedString = match id.split_once('/') {
            Some((maker, _)) => maker.to_owned().into(),
            None => session.provider.label().into(),
        };
        match groups.iter_mut().find(|(name, _)| *name == group) {
            Some((_, models)) => models.push(id),
            None => groups.push((group, vec![id])),
        }
    }
    groups
}

pub fn refresh(id: &'static str, busy: bool, again: impl Fn(&mut App) + 'static) -> AnyElement {
    if busy {
        return div()
            .id(SharedString::from(format!("{id}-busy")))
            .size_6()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(Spinner::new().small())
            .test_support()
            .into_any_element();
    }
    feel::gloss(
        button(id)
            .icon(app_icon("refresh-cw"))
            .ghost()
            .small()
            .tooltip(say!("モデル一覧を更新"))
            .on_click(move |_, _, cx| again(cx)),
    )
    .into_any_element()
}

pub fn fault_line(id: &'static str, fault: SharedString, cx: &App) -> AnyElement {
    div()
        .id(id)
        .px_3()
        .py_2()
        .text_xs()
        .text_color(cx.theme().danger)
        .child(SharedString::from(malakt_ai::brief(&fault).to_owned()))
        .test_support()
        .into_any_element()
}

pub fn services(session: &Session) -> Vec<Provider> {
    let mut services = session.providers();
    services.sort_by_key(|p| Access::ALL.iter().position(|access| *access == p.access()));
    services
}

pub fn service_groups(
    session: &Session,
    set: impl Fn(&Provider) -> bool,
    hit: impl Fn(&Provider) -> bool,
) -> Vec<(SharedString, Vec<Provider>)> {
    let mut services = services(session);
    services.retain(hit);
    shelve(services, |p| SharedString::from(p.access().group()), set)
}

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
            let hit = |p: &Provider| {
                let access = p.access();
                format!("{} {} {}", p.label(), access.badge(), access.group())
                    .to_lowercase()
                    .contains(&query)
                    || p.as_str().contains(&query)
                    || p.compat()
                        .is_some_and(|c| c.base.to_lowercase().contains(&query))
            };
            for (group, services) in service_groups(session, |p| session.is_set(*p), hit) {
                out.push(Entry::Head(group));
                out.extend(services.into_iter().map(Entry::Service));
            }
            if !query.is_empty() {
                for p in providers {
                    let known = session.recommended_models_of(p);
                    let mut models: Vec<SharedString> = Vec::new();
                    for m in known.into_iter().chain(session.listed_models_of(p)) {
                        let found = m.to_lowercase().contains(&query)
                            || session.model_label(&m).to_lowercase().contains(&query);
                        if found && !models.contains(&m) {
                            models.push(m);
                        }
                    }
                    if !models.is_empty() {
                        out.push(Entry::ModelsOf(p));
                        out.extend(
                            models
                                .into_iter()
                                .map(|id| Entry::Model { provider: p, id }),
                        );
                    }
                }
            }
            if !session.guest {
                out.push(Entry::Add);
            }
        }
    }
    out
}

pub struct AiPicker {
    session: Entity<Session>,
    input: Entity<InputState>,
    open: Option<Kind>,
    cursor: usize,
    aimed: Option<Entry>,
    scroll: UniformListScrollHandle,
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
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(mark!("検索")));
        let subscriptions =
            vec![
                cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::PressEnter { .. } => this.confirm(window, cx),
                        InputEvent::Change => {
                            this.aim(this.first_row(cx), cx);
                            this.reveal(this.cursor);
                            cx.notify();
                        }
                        _ => {}
                    }
                }),
                cx.observe(&session, |this, _, cx| this.follow(cx)),
            ];
        Self {
            session,
            input,
            open: None,
            cursor: 0,
            aimed: None,
            scroll: UniformListScrollHandle::new(),
            name,
            _subscriptions: subscriptions,
        }
    }

    pub fn open(&self) -> Option<Kind> {
        self.open
    }

    pub fn set_session(&mut self, session: Entity<Session>, cx: &mut Context<Self>) {
        if self.session == session {
            return;
        }
        self._subscriptions.truncate(1);
        self._subscriptions
            .push(cx.observe(&session, |this, _, cx| this.follow(cx)));
        self.session = session;
        self.open = None;
        self.cursor = 0;
        self.aimed = None;
        cx.notify();
    }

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

    fn aim(&mut self, ix: usize, cx: &App) {
        self.cursor = ix;
        self.aimed = self.rows(cx).get(ix).cloned();
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        if let Some(aimed) = &self.aimed {
            let moved = self.rows(cx).iter().position(|row| row == aimed);
            self.cursor = moved.unwrap_or(self.cursor);
        }
        cx.notify();
    }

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

    pub fn show(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        self.open = Some(kind);
        self.input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        self.session.update(cx, |s, cx| match kind {
            Kind::Model => s.want_models(cx),
            Kind::Service => s.want_saved_models(cx),
        });
        self.aim(self.first_row(cx), cx);
        self.reveal(self.cursor);
        cx.notify();
    }

    fn reveal(&self, ix: usize) {
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
    }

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
        self.aim(at, cx);
        self.reveal(at);
        cx.notify();
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        if let Some(row) = rows.get(self.cursor).filter(|row| row.selectable()) {
            self.pick(row.clone(), window, cx);
        }
    }

    fn pick(&mut self, row: Entry, window: &mut Window, cx: &mut Context<Self>) {
        let service = match &row {
            Entry::Service(p) | Entry::Model { provider: p, .. } => Some(*p),
            _ => None,
        };
        if let Some(unset) = service.filter(|p| !self.session.read(cx).is_set(*p)) {
            self.input.update(cx, |s, cx| s.set_value("", window, cx));
            self.close(cx);
            cx.emit(PickerEvent::Unset(unset));
            return;
        }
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
            Entry::Head(_) | Entry::ModelsOf(_) => false,
        });
        self.input.update(cx, |s, cx| s.set_value("", window, cx));
        self.close(cx);
        if added {
            cx.emit(PickerEvent::Added);
        }
        if service.is_some() {
            cx.emit(PickerEvent::Picked);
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
            Entry::Head(_) | Entry::ModelsOf(_) => {
                let title = match entry {
                    Entry::ModelsOf(p) => service_name(*p, true).into_any_element(),
                    Entry::Head(text) => text.clone().into_any_element(),
                    _ => return div().into_any_element(),
                };
                return div()
                    .w_full()
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .px_2()
                    .pb_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(title)
                    .into_any_element();
            }
            Entry::Service(p) => {
                let host = p.compat().filter(|c| c.is_custom()).map(|c| {
                    if c.is_agent() {
                        return SharedString::from(
                            malakt_ai::acp::command_words(c.base)
                                .into_iter()
                                .next()
                                .unwrap_or_default(),
                        );
                    }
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
                Some(say!("この ID を使う").into()),
                None,
            ),
            Entry::Add => (
                false,
                Some("plus"),
                say!("サービスを追加").into(),
                None,
                None,
            ),
        };
        let active = self.cursor == ix;
        let badge = match entry {
            Entry::Service(p) => Some(p.access()),
            _ => None,
        };
        let chosen = entry.clone();
        let abilities = match entry {
            Entry::Model { provider, id } if *provider == session.provider => {
                session.model_abilities(id)
            }
            _ => Vec::new(),
        };
        let tip: Option<SharedString> = match (tip, abilities.is_empty()) {
            (Some(tip), false) => {
                let names: Vec<&str> = abilities.iter().map(|(_, name)| *name).collect();
                Some(
                    say!(
                        "{tip}（{names}）",
                        tip,
                        names = names.join(say!("・"; "list"))
                    )
                    .into(),
                )
            }
            (tip, _) => tip,
        };
        div()
            .id((self.name, ix))
            .w_full()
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
            .when_some(badge, |d, access| d.child(access_badge(access, true)))
            .when_some(tip, |d, tip| {
                d.tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
            })
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.cursor != ix {
                    this.aim(ix, cx);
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

const PILL_NAMES_FROM: Pixels = px(360.);

pub fn pill_names_fit(room: Pixels) -> bool {
    room >= PILL_NAMES_FROM
}

pub fn access_badge(access: Access, named: bool) -> AnyElement {
    div()
        .id(access.icon())
        .aria_label(access.group())
        .flex()
        .flex_row()
        .flex_none()
        .items_center()
        .gap_1()
        .p_0p5()
        .when(named, |d| d.px_1())
        .rounded(px(4.))
        .bg(rgb(access.color()))
        .text_color(white())
        .text_xs()
        .line_height(px(12.))
        .child(app_icon(access.icon()).size_3().text_color(white()))
        .when(named, |d| {
            d.child(div().id("access-name").child(access.badge()).test_support())
        })
        .when(!named, |d| {
            d.tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(access.group()).build(window, cx)
            })
        })
        .test_support()
        .into_any_element()
}

pub fn service_name(provider: Provider, named: bool) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1p5()
        .min_w_0()
        .child(div().min_w_0().truncate().child(provider.label()))
        .child(access_badge(provider.access(), named))
}

impl Render for AiPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let rows = std::rc::Rc::new(self.rows(cx));
        let session = self.session.read(cx);
        let asks = self.open == Some(Kind::Model)
            && (session.provider.is_agent() || session.provider == Provider::Local);
        let busy = session.models_loading();
        let fault = session.models_fault().filter(|_| asks && !busy);
        let foot = (rows.last() == Some(&Entry::Add)).then(|| {
            let ix = rows.len() - 1;
            self.row(ix, &rows[ix], cx)
        });
        let count = rows.len() - usize::from(foot.is_some());
        let measured = rows.iter().position(Entry::selectable);
        let shown = rows.clone();
        let list = uniform_list(
            (self.name, 10_000usize),
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|ix| this.row(ix, &shown[ix], cx))
                    .collect::<Vec<_>>()
            }),
        )
        .with_width_from_item(measured)
        .with_sizing_behavior(ListSizingBehavior::Infer)
        .max_h(px(320.))
        .track_scroll(&self.scroll)
        .p_1();
        div()
            .flex()
            .flex_col()
            .w_full()
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                let down = match e.keystroke.key.as_str() {
                    "down" => true,
                    "up" => false,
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
                            .aria_label(say!("検索"))
                            .small()
                            .appearance(false)
                            .prefix(
                                app_icon("search")
                                    .size_3p5()
                                    .text_color(theme.muted_foreground),
                            )
                            .flex_1(),
                    )
                    .when(asks, |d| {
                        let session = self.session.clone();
                        d.child(refresh("ai-pick-refresh", busy, move |cx| {
                            session.update(cx, |s, cx| s.fetch_models(cx))
                        }))
                    }),
            )
            .children(fault.map(|fault| fault_line("ai-pick-fault", fault, cx)))
            .child(
                div()
                    .relative()
                    .child(crate::scroll::area("ai-pick", &self.scroll, list))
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

#[cfg(test)]
mod tests {
    use super::{pill_names_fit, px};

    #[test]
    fn the_kind_is_named_from_the_width_that_fits_it() {
        assert!(!pill_names_fit(px(359.)));
        assert!(pill_names_fit(px(360.)));
    }
}
