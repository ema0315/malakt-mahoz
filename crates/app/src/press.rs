//! 押したときの処理がないボタンを、コンパイルの時点で作れなくする。
//!
//! ボタンは `button(id)` で作る。できるのは [`Unpressed`] で、見た目（アイコン、ラベル、色、
//! 大きさ）は `Button` と同じように付けられるが、画面には置けない（`IntoElement` ではない）。
//! `on_click` か `pop_menu` / `pop_menu_at` を付けたときにはじめて置けるものになるので、
//! 押しても何も起きないボタンはビルドが通らない。
//!
//! `Button::new` を直接呼ぶことは clippy（`clippy.toml` の `disallowed-methods`）で止めている。

use gpui_kit::base::Disableable;
use gpui_kit::component::button::{Button, ButtonRounded, ButtonVariant, ButtonVariants};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Icon, Placement, Selectable, Sizable, Size};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, InteractiveElement, Interactivity,
    IntoElement, ParentElement, SharedString, StyleRefinement, Styled, Window,
};

use crate::scroll::Menus;

/// 押したときの処理がまだないボタン。
#[must_use = "on_click か pop_menu を付けないと、画面に置けない"]
/// 2 つ目は押せないボタンか（押せないボタンには、ガラスの反射を重ねない）。
pub struct Unpressed(Button, bool);

/// ボタンを作る。押したときの処理を付けるまで、画面には置けない。
pub fn button(id: impl Into<ElementId>) -> Unpressed {
    #[allow(clippy::disallowed_methods)] // ボタンはここでだけ作る
    Unpressed(Button::new(id), false)
}

impl Unpressed {
    /// 押したときの処理を付ける。
    pub fn on_click(
        self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Button {
        self.0.on_click(handler)
    }

    /// 押すと開くメニューを付ける（左上をそろえる）。
    pub fn pop_menu(
        self,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> AnyElement {
        self.pop_menu_at(gpui_kit::Anchor::TopLeft, f)
    }

    /// 押すと開くメニューを付ける。`anchor` の角をそろえる。
    /// ガラスのテーマでは、ほかのボタンと同じく反射を重ねる。
    pub fn pop_menu_at(
        self,
        anchor: impl Into<gpui_kit::Anchor>,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> AnyElement {
        let Unpressed(mut button, disabled) = self;
        match crate::feel::GlossFrame::take(!disabled, &mut button) {
            Some(frame) => frame.wrap_menu(Menus::pop_menu_at(button, anchor, f)),
            None => Menus::pop_menu_at(button, anchor, f).into_any_element(),
        }
    }

    /// 場所だけを取る、見えない押せないボタンにする。並びをそろえるために置く。
    pub fn placeholder(self) -> Button {
        self.0.invisible().disabled(true)
    }

    /// `Button` を組み立てる途中で、自分の手で変える（`Framed` などのため）。
    pub(crate) fn map_button(self, f: impl FnOnce(Button) -> Button) -> Self {
        Self(f(self.0), self.1)
    }

    pub fn when(self, condition: bool, then: impl FnOnce(Self) -> Self) -> Self {
        if condition {
            then(self)
        } else {
            self
        }
    }

    pub fn label(self, label: impl Into<SharedString>) -> Self {
        Self(self.0.label(label), self.1)
    }

    /// 読み上げとテストで使う名前。見えている文字が値だけのときに付ける。
    pub fn accessibility_label(self, label: impl Into<SharedString>) -> Self {
        Self(self.0.accessibility_label(label), self.1)
    }

    pub fn icon(self, icon: impl Into<Icon>) -> Self {
        Self(self.0.icon(icon.into()), self.1)
    }

    pub fn tooltip(self, tooltip: impl Into<SharedString>) -> Self {
        Self(self.0.tooltip(tooltip), self.1)
    }

    pub fn tooltip_placement(self, placement: Placement) -> Self {
        Self(self.0.tooltip_placement(placement), self.1)
    }

    pub fn outline(self) -> Self {
        Self(self.0.outline(), self.1)
    }

    pub fn rounded(self, rounded: impl Into<ButtonRounded>) -> Self {
        Self(self.0.rounded(rounded), self.1)
    }

    pub fn loading(self, loading: bool) -> Self {
        Self(self.0.loading(loading), self.1)
    }

    pub fn dropdown_caret(self, dropdown_caret: bool) -> Self {
        Self(self.0.dropdown_caret(dropdown_caret), self.1)
    }
}

impl Styled for Unpressed {
    fn style(&mut self) -> &mut StyleRefinement {
        self.0.style()
    }
}

impl ParentElement for Unpressed {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.0.extend(elements)
    }
}

impl InteractiveElement for Unpressed {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.0.interactivity()
    }
}

impl Sizable for Unpressed {
    fn with_size(self, size: impl Into<Size>) -> Self {
        Self(self.0.with_size(size), self.1)
    }
}

impl ButtonVariants for Unpressed {
    fn with_variant(self, variant: ButtonVariant) -> Self {
        Self(self.0.with_variant(variant), self.1)
    }
}

impl Disableable for Unpressed {
    fn disabled(self, disabled: bool) -> Self {
        Self(self.0.disabled(disabled), disabled)
    }
}

impl Selectable for Unpressed {
    fn selected(self, selected: bool) -> Self {
        Self(self.0.selected(selected), self.1)
    }

    fn is_selected(&self) -> bool {
        self.0.is_selected()
    }
}
