use gpui_kit::base::TestSupportExt;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use malakt_ai::provider::Access;
use malakt_ai::seat;
use malakt_ai::shelf::{by_access, shelve};
use malakt_ai::Provider;
use malakt_words::{mark, say};

use crate::ai::Session;
use crate::feel::{self, Lit};
use crate::press::button;
use crate::render::{app_icon, chip};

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
    Resend,
    Unset(Provider),
}

pub fn short_model(service: &str, label: &str) -> SharedString {
    let shortened = label.split_once('/').and_then(|(maker, name)| {
        let rest = maker.trim().strip_prefix(service)?.strip_prefix(' ')?;
        Some(format!("{} / {}", rest.trim(), name.trim()))
    });
    shortened.unwrap_or_else(|| label.to_owned()).into()
}

pub fn model_groups(session: &Session, query: &str) -> Vec<(SharedString, Vec<SharedString>)> {
    let query = query.trim().to_lowercase();
    let matches = |m: &str| {
        query.is_empty()
            || m.to_lowercase().contains(&query)
            || session.model_label(m).to_lowercase().contains(&query)
    };
    seat::model_groups(session.provider, session.model(), &session.listed, matches)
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
    by_access(&mut services, &[]);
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
                    let mut models: Vec<SharedString> = Vec::new();
                    for m in known_models(session, p) {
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

const NARROWEST: Pixels = px(280.);
const HINT_WIDEST: Pixels = px(120.);

fn known_models(session: &Session, provider: Provider) -> impl Iterator<Item = SharedString> {
    let recommended = session.recommended_models_of(provider);
    recommended
        .into_iter()
        .chain(session.listed_models_of(provider))
}

fn service_hint(provider: Provider) -> Option<SharedString> {
    let service = provider.compat().filter(|c| c.is_custom())?;
    let host = if service.is_agent() {
        SharedString::from(
            malakt_ai::acp::command_words(service.base)
                .into_iter()
                .next()
                .unwrap_or_default(),
        )
    } else {
        let rest = service
            .base
            .split_once("://")
            .map_or(service.base, |(_, rest)| rest);
        SharedString::from(rest.split('/').next().unwrap_or_default().to_owned())
    };
    Some(host).filter(|h| !h.is_empty())
}

fn text_width(text: &str, size: f32, window: &mut Window) -> Pixels {
    if text.is_empty() {
        return Pixels::ZERO;
    }
    let text = SharedString::from(text.replace('\n', " "));
    let run = window.text_style().to_run(text.len());
    let size = rems(size).to_pixels(window.rem_size());
    window
        .text_system()
        .shape_line(text, size, &[run], None)
        .width
}

fn badge_width(access: Access, window: &mut Window) -> Pixels {
    rems(1.5).to_pixels(window.rem_size()) + text_width(access.badge(), 0.75, window)
}

fn row_width(entry: &Entry, session: &Session, window: &mut Window) -> Pixels {
    let rem = window.rem_size();
    let row = |label: &str, window: &mut Window| {
        rems(3.).to_pixels(rem) + text_width(label, 0.875, window)
    };
    match entry {
        Entry::Head(title) => rems(1.5).to_pixels(rem) + text_width(title, 0.75, window),
        Entry::ModelsOf(p) => {
            rems(1.875).to_pixels(rem)
                + text_width(p.label(), 0.75, window)
                + badge_width(p.access(), window)
        }
        Entry::Model { provider, id } => {
            let abilities = if *provider == session.provider {
                session.model_abilities(id).len()
            } else {
                0
            };
            let label = session.model_label(id);
            let label = short_model(provider.label(), &label);
            row(&label, window) + rems(1.375).to_pixels(rem) * abilities as f32
        }
        Entry::Service(p) => {
            let hint = service_hint(*p).map_or(Pixels::ZERO, |hint| {
                rems(0.5).to_pixels(rem) + text_width(&hint, 0.75, window).min(HINT_WIDEST)
            });
            row(p.label(), window)
                + hint
                + rems(0.5).to_pixels(rem)
                + badge_width(p.access(), window)
        }
        Entry::Typed(_) | Entry::Add => row(say!("サービスを追加"), window),
    }
}

pub struct AiPicker {
    session: Entity<Session>,
    input: Entity<InputState>,
    open: Option<Kind>,
    cursor: usize,
    aimed: Option<Entry>,
    on_service: bool,
    resends: bool,
    scroll: UniformListScrollHandle,
    name: &'static str,
    whole: bool,
    widest: Pixels,
    unmeasured: bool,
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
            on_service: false,
            resends: false,
            scroll: UniformListScrollHandle::new(),
            name,
            whole: false,
            widest: Pixels::ZERO,
            unmeasured: true,
            _subscriptions: subscriptions,
        }
    }

    pub fn whole(mut self) -> Self {
        self.whole = true;
        self
    }

    fn width(&mut self, window: &mut Window, cx: &App) -> Pixels {
        if let Some(kind) = self.open.filter(|_| self.unmeasured) {
            let session = self.session.read(cx);
            let mut all = entries(kind, "", session);
            if kind == Kind::Service {
                for provider in session.providers() {
                    all.push(Entry::ModelsOf(provider));
                    all.extend(
                        known_models(session, provider).map(|id| Entry::Model { provider, id }),
                    );
                }
            }
            let frame = rems(0.75).to_pixels(window.rem_size());
            if kind == Kind::Model {
                let provider = session.provider;
                let line = rems(3.875).to_pixels(window.rem_size())
                    + text_width(say!("サービス"), 0.875, window)
                    + text_width(provider.label(), 0.875, window)
                    + badge_width(provider.access(), window);
                self.widest = self.widest.max(line);
            }
            for entry in &all {
                self.widest = self.widest.max(row_width(entry, session, window) + frame);
            }
            self.unmeasured = false;
        }
        let room = window.viewport_size().width - rems(1.).to_pixels(window.rem_size());
        self.widest.max(NARROWEST).min(room)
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
        self.resends = false;
        self.widest = Pixels::ZERO;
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
        self.on_service = false;
        self.aimed = self.rows(cx).get(ix).cloned();
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        self.unmeasured = true;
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
        self.unmeasured = true;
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

    pub fn show_to_resend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Kind::Model, window, cx);
        self.resends = true;
    }

    fn reveal(&self, ix: usize) {
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
    }

    pub fn hide(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if self.open == Some(kind) {
            self.close(cx);
        }
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.widest = Pixels::ZERO;
        self.resends = false;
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
        let has_service = self.whole && self.open == Some(Kind::Model);
        if self.on_service {
            let next = match down {
                true => rows.iter().position(Entry::selectable),
                false => rows.iter().rposition(Entry::selectable),
            };
            if let Some(at) = next {
                self.aim(at, cx);
                self.reveal(at);
                cx.notify();
            }
            return;
        }
        let end = match down {
            true => rows.iter().rposition(Entry::selectable),
            false => rows.iter().position(Entry::selectable),
        };
        if has_service && end.is_none_or(|end| end == self.cursor) {
            self.on_service = true;
            cx.notify();
            return;
        }
        if end.is_none() {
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
        if self.on_service {
            self.show(Kind::Service, window, cx);
            return;
        }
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
        let asks = |p: &Provider| {
            let session = self.session.read(cx);
            session.asks_setup(*p, session.shell_beside(*p).as_deref())
        };
        if let Some(unset) = service.filter(asks) {
            self.input.update(cx, |s, cx| s.set_value("", window, cx));
            self.close(cx);
            cx.emit(PickerEvent::Unset(unset));
            return;
        }
        let resends = self.resends && matches!(row, Entry::Model { .. } | Entry::Typed(_));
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
        if self.whole && matches!(row, Entry::Service(_)) {
            self.show(Kind::Model, window, cx);
        } else {
            self.close(cx);
        }
        if added {
            cx.emit(PickerEvent::Added);
        }
        if service.is_some() {
            cx.emit(PickerEvent::Picked);
        }
        if resends {
            cx.emit(PickerEvent::Resend);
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
            Entry::Service(p) => (
                *p == session.provider,
                None,
                if session.signed_out.contains(p) {
                    say!("{name}・要サインイン", name = p.label()).into()
                } else {
                    p.label().into()
                },
                service_hint(*p),
                p.compat()
                    .map(|c| c.base.into())
                    .filter(|b: &SharedString| !b.is_empty()),
            ),
            Entry::Model { provider, id } => (
                *provider == session.provider && id.as_ref() == session.model(),
                None,
                if self.whole {
                    short_model(provider.label(), &session.model_label(id))
                } else {
                    session.model_label(id)
                },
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
        let active = !self.on_service && self.cursor == ix;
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
                        .max_w(HINT_WIDEST)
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

impl AiPicker {
    fn service_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let provider = self.session.read(cx).provider;
        div()
            .p_1()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .id("ai-pick-service")
                    .aria_label(provider.full_label())
                    .aria_selected(self.on_service)
                    .when(self.on_service, |d| d.bg(theme.accent))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(feel::md())
                    .text_sm()
                    .cursor_pointer()
                    .lit(theme.muted, cx)
                    .active(|s| s.opacity(0.6))
                    .child(
                        div()
                            .flex_1()
                            .text_color(theme.muted_foreground)
                            .child(say!("サービス")),
                    )
                    .child(service_name(provider, true))
                    .child(
                        app_icon("chevron-right")
                            .size_3p5()
                            .text_color(theme.muted_foreground),
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.show(Kind::Service, window, cx)
                    }))
                    .test_support(),
            )
            .into_any_element()
    }

    fn model_settings(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let session = self.session.read(cx);
        let efforts = session.effort_choices();
        let shown = session.effort_label();
        let controls = session.model_controls();
        if efforts.is_empty() && controls.is_empty() {
            return None;
        }
        let values = session.model_values(session.model());
        let title = |text: SharedString| {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text)
        };
        let line = || div().flex().flex_row().flex_wrap().gap_1();
        let mut settings = div()
            .flex()
            .flex_col()
            .gap_1()
            .px_3()
            .py_2()
            .border_t_1()
            .border_color(theme.border);
        if !efforts.is_empty() {
            let mut chips = line();
            for e in efforts {
                let id = SharedString::from(format!("ai-pick-effort-{}", e.as_str()));
                chips = chips.child(
                    chip(id, e.label(), e.label() == shown, cx)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.session.update(cx, |s, cx| s.set_effort(e, cx));
                        }))
                        .test_support(),
                );
            }
            settings = settings
                .child(title(say!("考える深さ").into()))
                .child(chips);
        }
        for (ix, control) in controls.iter().enumerate().filter(|(_, c)| !c.switch) {
            let current = malakt_ai::cursor::param_value(&values, &control.id).unwrap_or_default();
            let mut chips = line();
            for (cix, choice) in control.choices.iter().enumerate() {
                let label = Some(malakt_ai::cursor::value_label(control, &choice.value))
                    .filter(|l| !l.is_empty())
                    .unwrap_or_else(|| choice.label.clone());
                let (id, value) = (control.id.clone(), choice.value.clone());
                chips = chips.child(
                    chip(
                        ("ai-pick-param", ix * 16 + cix),
                        label,
                        choice.value == current,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.session
                            .update(cx, |s, cx| s.set_model_param(&id, &value, cx));
                    }))
                    .test_support(),
                );
            }
            settings = settings
                .child(title(control.label.clone().into()))
                .child(chips);
        }
        for (ix, control) in controls.iter().enumerate().filter(|(_, c)| c.switch) {
            let current = malakt_ai::cursor::param_value(&values, &control.id).unwrap_or_default();
            let Some(other) = control.choices.iter().find(|c| c.value != current) else {
                continue;
            };
            let (id, value) = (control.id.clone(), other.value.clone());
            let session = self.session.clone();
            let pressed = session.clone();
            let (label_id, label_value) = (id.clone(), value.clone());
            let row = SharedString::from(format!("ai-pick-switch-{id}"));
            settings = settings.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .pt_1()
                    .text_sm()
                    .child(
                        div()
                            .id(("ai-pick-switch-label", ix))
                            .flex_1()
                            .cursor_pointer()
                            .child(control.label.clone())
                            .on_click(move |_, _, cx| {
                                pressed.update(cx, |s, cx| {
                                    s.set_model_param(&label_id, &label_value, cx)
                                });
                            }),
                    )
                    .child(
                        div()
                            .id(row)
                            .child(
                                Switch::new(("ai-pick-knob", ix))
                                    .accessibility_label(control.label.clone())
                                    .checked(malakt_ai::cursor::is_on(current))
                                    .on_click(move |_, _, cx| {
                                        session
                                            .update(cx, |s, cx| s.set_model_param(&id, &value, cx));
                                    }),
                            )
                            .test_support(),
                    ),
            );
        }
        Some(settings.into_any_element())
    }

    fn step_effort(&mut self, right: bool, cx: &mut Context<Self>) -> bool {
        if !self.whole || self.open != Some(Kind::Model) || !self.input.read(cx).value().is_empty()
        {
            return false;
        }
        let session = self.session.read(cx);
        let efforts = session.effort_choices();
        if efforts.is_empty() {
            return false;
        }
        let shown = session.effort_label();
        let at = efforts.iter().position(|e| e.label() == shown).unwrap_or(0);
        let next = if right {
            (at + 1).min(efforts.len() - 1)
        } else {
            at.saturating_sub(1)
        };
        let effort = efforts[next];
        self.session.update(cx, |s, cx| s.set_effort(effort, cx));
        true
    }
}

impl Render for AiPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = self.whole.then(|| self.width(window, cx));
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
        let model_view = self.whole && self.open == Some(Kind::Model);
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
            .id((self.name, 10_001usize))
            .flex()
            .flex_col()
            .w_full()
            .when_some(width, |d, width| d.w(width))
            .test_support()
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, _, cx| {
                let down = match e.keystroke.key.as_str() {
                    "down" => true,
                    "up" => false,
                    "escape" => {
                        this.close(cx);
                        cx.stop_propagation();
                        return;
                    }
                    side @ ("left" | "right") => {
                        if this.step_effort(side == "right", cx) {
                            crate::caret::cancel(cx);
                            cx.stop_propagation();
                        }
                        return;
                    }
                    _ => return,
                };
                this.step(down, cx);
                crate::caret::cancel(cx);
                cx.stop_propagation();
            }))
            .when(model_view, |d| d.child(self.service_row(cx)))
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
            .children(model_view.then(|| self.model_settings(cx)).flatten())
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
    use super::short_model;

    #[test]
    fn a_maker_that_starts_with_the_service_name_is_shortened() {
        for (service, label, shown) in [
            ("q7xk", "q7xk w8pt / y9fz", "w8pt / y9fz"),
            ("q7xk", "q7xk w8pt/y9fz", "w8pt / y9fz"),
            ("q7xk", "q7xk / y9fz", "q7xk / y9fz"),
            ("q7xk", "q7xkw8pt / y9fz", "q7xkw8pt / y9fz"),
            ("q7xk", "y9fz", "y9fz"),
        ] {
            assert_eq!(short_model(service, label).as_ref(), shown, "{label}");
        }
    }
}
