use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{
    anchored, deferred, div, px, ClickEvent, Context, DismissEvent, Div, ElementId, Entity,
    Focusable, InteractiveElement, MouseButton, MouseDownEvent, ParentElement, Styled,
    Subscription, Window,
};

use crate::press::Unpressed;
use crate::state::MainView;

pub struct CellMenu {
    key: ElementId,
    menu: Entity<PopupMenu>,
    _dismiss: Subscription,
}

const SHUT: Duration = Duration::from_millis(400);

type Build = Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

impl MainView {
    pub(crate) fn cell_menu(
        &self,
        key: impl Into<ElementId>,
        trigger: Unpressed,
        build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = key.into();
        let open = self.cell_menu.as_ref().filter(|menu| menu.key == key);
        let build: Build = Rc::new(build);
        let shut_key = key.clone();
        let trigger = trigger.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            this.toggle_cell_menu(key.clone(), build.clone(), window, cx)
        }));
        let mut cell = div().relative().flex().max_w_full().child(trigger);
        if let Some(open) = open {
            let shut = shut_key;
            cell = cell
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, _, _| {
                        this.cell_menu_shut = Some((shut.clone(), Instant::now()));
                    }),
                )
                .child(
                    div().absolute().top_full().left_0().child(
                        deferred(
                            anchored()
                                .snap_to_window_with_margin(px(8.))
                                .child(div().pt_1().child(open.menu.clone())),
                        )
                        .with_priority(2),
                    ),
                );
        }
        cell
    }

    pub fn cell_menu_open(&self) -> bool {
        self.cell_menu.is_some()
    }

    fn toggle_cell_menu(
        &mut self,
        key: ElementId,
        build: Build,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((shut, at)) = self.cell_menu_shut.take() {
            if shut == key && at.elapsed() < SHUT {
                return;
            }
        }
        if self.cell_menu.take().is_some_and(|menu| menu.key == key) {
            cx.notify();
            return;
        }
        let before = window.focused(cx);
        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
            build(menu.scrollable(true), window, cx)
        });
        let dismiss = cx.subscribe_in(&menu, window, {
            move |this, menu, _: &DismissEvent, window, cx| {
                if menu.focus_handle(cx).contains_focused(window, cx) {
                    match &before {
                        Some(before) => before.focus(window, cx),
                        None => this.focus.focus(window, cx),
                    }
                }
                this.cell_menu = None;
                cx.notify();
            }
        });
        menu.focus_handle(cx).focus(window, cx);
        self.cell_menu = Some(CellMenu {
            key,
            menu,
            _dismiss: dismiss,
        });
        cx.notify();
    }
}
