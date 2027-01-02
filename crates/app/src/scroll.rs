use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Weak};

use gpui_kit::base::ScrollBounce;
use gpui_kit::component::menu::{ContextMenu, ContextMenuExt, DropdownMenu, PopupMenu};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarHandle};
use gpui_kit::*;

pub fn bar<H: ScrollbarHandle + Clone>(name: &'static str, handle: &H) -> Div {
    overlay(name)
        .child(Scrollbar::vertical(handle).id(SharedString::from(format!("scrollbar-{name}"))))
}

pub fn area<H: ScrollbarHandle + Clone>(
    name: &'static str,
    handle: &H,
    list: impl IntoElement,
) -> ScrollBounce {
    ScrollBounce::new(
        SharedString::from(format!("scroll-area-{name}")),
        handle,
        list,
    )
}

pub struct Bar {
    name: &'static str,
    handle: ScrollHandle,
}

impl Bar {
    pub fn new(name: &'static str, handle: &ScrollHandle, cx: &mut App) -> Entity<Self> {
        let handle = handle.clone();
        cx.new(|_| Self { name, handle })
    }
}

impl Render for Bar {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        bar(self.name, &self.handle)
    }
}

pub fn bar_x<H: ScrollbarHandle + Clone>(name: &'static str, handle: &H) -> Div {
    overlay(name)
        .child(Scrollbar::horizontal(handle).id(SharedString::from(format!("scrollbar-{name}"))))
}

pub fn bar_on_dark<H: ScrollbarHandle + Clone>(name: &'static str, handle: &H) -> Div {
    overlay(name).child(
        Scrollbar::vertical(handle)
            .id(SharedString::from(format!("scrollbar-{name}")))
            .styles(|styles| {
                styles
                    .thumb(|thumb| thumb.bg(white().opacity(0.28)))
                    .thumb_hover(|thumb| thumb.bg(white().opacity(0.5)))
                    .thumb_active(|thumb| thumb.bg(white().opacity(0.6)))
            }),
    )
}

fn overlay(name: &'static str) -> Div {
    div()
        .absolute()
        .inset_0()
        .debug_selector(move || format!("scrollbar-{name}"))
}

pub trait Menus: Sized {
    fn pop_menu(
        self,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> impl IntoElement
    where
        Self: DropdownMenu,
    {
        self.pop_menu_at(Anchor::TopLeft, f)
    }

    fn pop_menu_at(
        self,
        anchor: impl Into<Anchor>,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> impl IntoElement
    where
        Self: DropdownMenu,
    {
        self.dropdown_menu_with_anchor(anchor, move |menu, window, cx| {
            f(menu.scrollable(true), window, cx)
        })
    }

    #[track_caller]
    fn right_menu(
        self,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> ContextMenu<Self>
    where
        Self: ContextMenuExt,
    {
        self.context_menu(move |menu, window, cx| {
            crate::browser::note_menu(cx);
            f(menu.scrollable(true), window, cx)
        })
    }
}

impl<E> Menus for E {}

#[derive(Clone, Default)]
pub struct TermScroll(Rc<RefCell<TermView>>);

#[derive(Default)]
struct TermView {
    terminal: Weak<malakt_term::Terminal>,
    line: Pixels,
    bounds: Bounds<Pixels>,
}

impl TermScroll {
    pub fn set_terminal(&self, terminal: Option<Arc<malakt_term::Terminal>>) {
        self.0.borrow_mut().terminal = terminal.as_ref().map(Arc::downgrade).unwrap_or_default();
    }

    pub fn update(&self, bounds: Bounds<Pixels>, line: Pixels) {
        let mut view = self.0.borrow_mut();
        view.bounds = bounds;
        view.line = line;
    }

    fn lines(&self) -> Option<(usize, usize, Pixels)> {
        let view = self.0.borrow();
        let terminal = view.terminal.upgrade()?;
        if view.line <= px(0.) {
            return None;
        }
        let (offset, history) = terminal.scroll_lines();
        Some((offset, history, view.line))
    }
}

impl ScrollbarHandle for TermScroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.borrow().bounds
    }

    fn offset(&self) -> Point<Pixels> {
        match self.lines() {
            Some((offset, history, line)) => point(px(0.), -(line * (history - offset) as f32)),
            None => Point::default(),
        }
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let Some((_, history, line)) = self.lines() else {
            return;
        };
        let from_top = (f32::from(-offset.y) / f32::from(line)).round().max(0.) as usize;
        let back = history.saturating_sub(from_top.min(history));
        let terminal = self.0.borrow().terminal.upgrade();
        if let Some(terminal) = terminal {
            terminal.scroll_to(back);
        }
    }

    fn content_size(&self) -> Size<Pixels> {
        let bounds = self.0.borrow().bounds;
        let extra = match self.lines() {
            Some((_, history, line)) => line * history as f32,
            None => px(0.),
        };
        size(bounds.size.width, bounds.size.height + extra)
    }
}

#[cfg(test)]
mod tests {
    const SOURCES: &[(&str, &str)] = &[
        ("ai_settings.rs", include_str!("ai_settings.rs")),
        ("ai_view.rs", include_str!("ai_view.rs")),
        ("usage.rs", include_str!("usage.rs")),
        ("panes.rs", include_str!("panes.rs")),
        ("plugins.rs", include_str!("plugins.rs")),
        ("render.rs", include_str!("render.rs")),
        ("state.rs", include_str!("state.rs")),
        ("term.rs", include_str!("term.rs")),
        ("feel.rs", include_str!("feel.rs")),
        ("theme.rs", include_str!("theme.rs")),
        ("shortcuts.rs", include_str!("shortcuts.rs")),
        ("history_view.rs", include_str!("history_view.rs")),
        ("browser.rs", include_str!("browser.rs")),
        ("extensions.rs", include_str!("extensions.rs")),
        ("webview.rs", include_str!("webview.rs")),
        ("downloads_ui.rs", include_str!("downloads_ui.rs")),
        ("date_pick.rs", include_str!("date_pick.rs")),
        ("cell_menu.rs", include_str!("cell_menu.rs")),
        ("sync_window.rs", include_str!("sync_window.rs")),
        ("pomodoro.rs", include_str!("pomodoro.rs")),
        ("timing_view.rs", include_str!("timing_view.rs")),
        ("keys_help.rs", include_str!("keys_help.rs")),
        ("caldav_settings.rs", include_str!("caldav_settings.rs")),
        ("ai_pick.rs", include_str!("ai_pick.rs")),
        ("pane_pick.rs", include_str!("pane_pick.rs")),
        ("profile_menu.rs", include_str!("profile_menu.rs")),
        ("artifact_list.rs", include_str!("artifact_list.rs")),
        ("prefs_view.rs", include_str!("prefs_view.rs")),
        ("app_look_view.rs", include_str!("app_look_view.rs")),
        ("chats_pane.rs", include_str!("chats_pane.rs")),
        ("autoscroll.rs", include_str!("autoscroll.rs")),
        (
            "artifact_history_view.rs",
            include_str!("artifact_history_view.rs"),
        ),
        ("artifact_net_view.rs", include_str!("artifact_net_view.rs")),
    ];

    fn code(source: &str) -> Vec<(usize, &str)> {
        let body = source.split("#[cfg(test)]").next().unwrap_or(source);
        body.lines()
            .enumerate()
            .map(|(ix, line)| (ix + 1, line.split("//").next().unwrap_or("").trim()))
            .collect()
    }

    #[test]
    fn src_files_are_all_listed() {
        let listed: Vec<&str> = SOURCES.iter().map(|(name, _)| *name).collect();
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
        for entry in std::fs::read_dir(dir).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            if name == "scroll.rs" || !name.ends_with(".rs") {
                continue;
            }
            let text = std::fs::read_to_string(format!("{dir}/{name}")).unwrap();
            let draws = [
                "overflow_y_scroll",
                "overflow_x_scroll",
                "overflow_scroll",
                "track_scroll",
            ]
            .iter()
            .chain(["dropdown_menu", "context_menu", "PopupMenu::build"].iter())
            .any(|word| text.contains(word));
            assert!(
                !draws || listed.contains(&name.as_str()),
                "{name} 時は何という考もなかったから別段恐。scroll.rs の SOURCES 吾輩は"
            );
        }
    }

    #[test]
    fn every_scroll_has_a_bar() {
        let mut missing = Vec::new();
        for (name, source) in SOURCES {
            let lines = code(source);
            for (at, (number, line)) in lines.iter().enumerate() {
                let bare = [
                    ".overflow_y_scroll()",
                    ".overflow_x_scroll()",
                    ".overflow_scroll()",
                ]
                .iter()
                .any(|call| line.contains(call));
                if !bare {
                    continue;
                }
                let near = &lines[at.saturating_sub(2)..(at + 3).min(lines.len())];
                let tracked = near.iter().find_map(|(_, l)| handle_of(l));
                match tracked {
                    Some(handle) if has_bar(source, &handle) => {}
                    _ => missing.push(format!("{name}:{number}")),
                }
            }
        }
        assert!(
            missing.is_empty(),
            "ーニャー泣いていた事だけは記憶（overflow_y_scrollbar() か scroll::bar を使う）: {missing:?}"
        );
    }

    #[test]
    fn every_tracked_list_has_a_bar() {
        let mut missing = Vec::new();
        for (name, source) in SOURCES {
            for (number, line) in code(source) {
                if let Some(handle) = handle_of(line) {
                    if !has_bar(source, &handle) {
                        missing.push(format!("{name}:{number} {handle}"));
                    }
                }
            }
        }
        assert!(missing.is_empty(), "のを見たしかもあと: {missing:?}");
    }

    #[test]
    fn every_list_takes_the_wheel_from_the_page_behind_it() {
        let mut missing = Vec::new();
        for (name, source) in SOURCES {
            let lines = code(source);
            for (at, (number, line)) in lines.iter().enumerate() {
                if !line.contains("uniform_list(") && !line.contains("virtual_list(") {
                    continue;
                }
                let handle = lines[at..].iter().find_map(|(_, l)| handle_of(l));
                if !handle.is_some_and(|handle| has_area(source, &handle)) {
                    missing.push(format!("{name}:{number}"));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "吾輩は猫である（scroll::area を使う）: {missing:?}"
        );
    }

    #[test]
    fn every_menu_scrolls() {
        let mut missing = Vec::new();
        for (name, source) in SOURCES {
            let lines = code(source);
            for (at, (number, line)) in lines.iter().enumerate() {
                if line.contains(".dropdown_menu") || line.contains(".context_menu(") {
                    missing.push(format!("{name}:{number}"));
                }
                if line.contains("PopupMenu::build(") {
                    let near = &lines[at..(at + 3).min(lines.len())];
                    if !near.iter().any(|(_, l)| l.contains(".scrollable(true)")) {
                        missing.push(format!("{name}:{number}"));
                    }
                }
            }
        }
        assert!(
            missing.is_empty(),
            "いた事だけは記憶している（scroll::Menus の pop_menu / pop_menu_at / right_menu を使う）: {missing:?}"
        );
    }

    fn handle_of(line: &str) -> Option<String> {
        let rest = line.split(".track_scroll(").nth(1)?;
        let handle = rest.split(')').next()?.trim().trim_start_matches('&');
        Some(handle.to_owned())
    }

    fn has_area(source: &str, handle: &str) -> bool {
        source.match_indices("scroll::area(").any(|(at, _)| {
            let call = &source[at..source.floor_char_boundary(at + 160)];
            call.contains(&format!("&{handle},"))
        })
    }

    fn has_bar(source: &str, handle: &str) -> bool {
        let needle = format!("&{handle})");
        let placed = source.match_indices(&needle).any(|(at, _)| {
            let before = &source[source.floor_char_boundary(at.saturating_sub(120))..at];
            before.contains("vertical_scrollbar(") || before.contains("scroll::bar")
        });
        let field = handle.rsplit('.').next().unwrap_or(handle);
        let viewed = source.match_indices(&format!("&{field}, ")).any(|(at, _)| {
            let before = &source[source.floor_char_boundary(at.saturating_sub(80))..at];
            before.contains("scroll::Bar::new(")
        });
        placed || viewed
    }
}
