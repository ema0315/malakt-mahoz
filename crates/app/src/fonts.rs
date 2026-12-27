use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::base::RootPlugin;
use gpui_kit::component::Theme;
use gpui_kit::{
    font, px, App, Context, Div, Empty, FontFallbacks, Global, Hsla, IntoElement, Render,
    SharedString, Stateful, Styled, TextRun, Window,
};

use crate::theme::{DEFAULT_FONT, SYMBOL_FONT};

const COVER_CACHE: usize = 8192;

#[derive(Debug, Clone, PartialEq)]
pub struct Chain {
    pub families: Rc<[SharedString]>,
    pub primary: SharedString,
    pub fallbacks: Option<FontFallbacks>,
}

impl Chain {
    pub fn new(families: &[String], installed: impl Fn(&str) -> bool) -> Self {
        let families: Rc<[SharedString]> = families
            .iter()
            .map(|name| SharedString::from(name.clone()))
            .collect();
        let primary = families
            .iter()
            .find(|name| installed(name))
            .or(families.first())
            .cloned()
            .unwrap_or_else(|| DEFAULT_FONT.into());
        let rest: Vec<String> = families
            .iter()
            .filter(|name| **name != primary)
            .map(ToString::to_string)
            .collect();
        Chain {
            fallbacks: (!rest.is_empty()).then(|| FontFallbacks::from_fonts(rest)),
            primary,
            families,
        }
    }
}

pub struct Fonts {
    pub ui: Chain,
    pub mono: Chain,
    stock_mono: SharedString,
    installed: RefCell<Option<Rc<HashSet<String>>>>,
    covers: RefCell<HashMap<(SharedString, char), bool>>,
}

impl Global for Fonts {}

pub fn default_mono(cx: &App) -> Vec<String> {
    let stock = cx
        .try_global::<Fonts>()
        .map(|fonts| fonts.stock_mono.clone())
        .unwrap_or_else(|| Theme::global(cx).mono_font_family.clone());
    let mut list = vec![stock.to_string()];
    if stock != SYMBOL_FONT {
        list.push(SYMBOL_FONT.to_owned());
    }
    list.extend(script_fonts());
    list
}

fn script_fonts() -> impl Iterator<Item = String> {
    let fonts = malakt_words::script_fonts(malakt_words::shown());
    fonts.iter().map(|name| (*name).to_owned())
}

pub fn default_ui() -> Vec<String> {
    script_fonts().chain([DEFAULT_FONT.to_owned()]).collect()
}

pub fn ui_list(cx: &App) -> Vec<String> {
    let fonts = crate::theme::look(cx).fonts;
    if fonts.is_empty() {
        default_ui()
    } else {
        fonts
    }
}

pub fn mono_list(cx: &App) -> Vec<String> {
    crate::theme::mono_fonts(cx).unwrap_or_else(|| default_mono(cx))
}

pub(crate) fn init(cx: &mut App) {
    if !cx.has_global::<Fonts>() {
        let stock = Theme::global(cx).mono_font_family.clone();
        let chain = |name: &str| Chain::new(&[name.to_owned()], |_| true);
        cx.set_global(Fonts {
            ui: chain(DEFAULT_FONT),
            mono: chain(&stock),
            stock_mono: stock,
            installed: RefCell::default(),
            covers: RefCell::default(),
        });
    }
    gpui_kit::base::Root::register_plugin::<FallbackPlugin>(cx, |_, _| FallbackPlugin);
}

pub(crate) fn refresh(cx: &mut App) {
    if !cx.has_global::<Fonts>() {
        init(cx);
    }
    let (ui, mono) = (ui_list(cx), mono_list(cx));
    let check = |list: &[String], standard: &[String], cx: &App| {
        if list == standard && list.len() == 1 {
            Chain::new(list, |_| true)
        } else {
            let names = installed(cx);
            Chain::new(list, |name| names.is_empty() || names.contains(name))
        }
    };
    let ui = check(&ui, &default_ui(), cx);
    let mono = check(&mono, &default_mono(cx), cx);
    let (sans, code) = (ui.primary.clone(), mono.primary.clone());
    {
        let fonts = cx.global_mut::<Fonts>();
        fonts.ui = ui;
        fonts.mono = mono;
    }
    let theme = Theme::global(cx);
    if theme.font_family != sans || theme.mono_font_family != code {
        Theme::update(cx, |theme| {
            theme.font_family = sans;
            theme.mono_font_family = code;
        });
    }
}

pub(crate) fn forget_installed(cx: &App) {
    if let Some(fonts) = cx.try_global::<Fonts>() {
        fonts.installed.replace(None);
        fonts.covers.borrow_mut().clear();
    }
}

fn installed(cx: &App) -> Rc<HashSet<String>> {
    let Some(fonts) = cx.try_global::<Fonts>() else {
        return Rc::default();
    };
    if let Some(names) = fonts.installed.borrow().as_ref() {
        return names.clone();
    }
    let names: Rc<HashSet<String>> =
        Rc::new(cx.text_system().all_font_names().into_iter().collect());
    fonts.installed.replace(Some(names.clone()));
    names
}

pub fn is_installed(name: &str, cx: &App) -> bool {
    let names = installed(cx);
    names.is_empty() || names.contains(name)
}

pub fn ui(cx: &App) -> Chain {
    cx.try_global::<Fonts>().map_or_else(
        || Chain::new(&default_ui(), |_| true),
        |fonts| fonts.ui.clone(),
    )
}

pub fn mono(cx: &App) -> Chain {
    cx.try_global::<Fonts>().map_or_else(
        || {
            let stock = Theme::global(cx).mono_font_family.to_string();
            Chain::new(&[stock], |_| true)
        },
        |fonts| fonts.mono.clone(),
    )
}

pub fn pick(chain: &Chain, c: char, window: &Window, cx: &App) -> SharedString {
    if chain.families.len() > 1 {
        if let Some(found) = chain
            .families
            .iter()
            .find(|family| covers(family, c, window, cx))
        {
            return found.clone();
        }
    }
    chain.primary.clone()
}

fn covers(family: &SharedString, c: char, window: &Window, cx: &App) -> bool {
    let Some(fonts) = cx.try_global::<Fonts>() else {
        return false;
    };
    let key = (family.clone(), c);
    if let Some(known) = fonts.covers.borrow().get(&key) {
        return *known;
    }
    let found = is_installed(family, cx) && {
        let text = window.text_system();
        let mut buffer = [0; 4];
        let one = c.encode_utf8(&mut buffer);
        let mut only = font(family.clone());
        only.fallbacks = Some(FontFallbacks::default());
        let id = text.resolve_font(&only);
        let run = TextRun {
            len: one.len(),
            font: only,
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let layout = text.layout_line(SharedString::from(one.to_string()), px(16.), &[run], None);
        !layout.runs.is_empty()
            && layout
                .runs
                .iter()
                .all(|run| run.font_id == id && run.glyphs.iter().all(|glyph| glyph.id.0 != 0))
    };
    let mut known = fonts.covers.borrow_mut();
    if known.len() >= COVER_CACHE {
        known.clear();
    }
    known.insert(key, found);
    found
}

pub trait MonoFont: Styled + Sized {
    fn mono_font(mut self, cx: &App) -> Self {
        let chain = mono(cx);
        let style = self.text_style();
        style.font_family = Some(chain.primary);
        style.font_fallbacks = chain.fallbacks;
        self
    }
}

impl<T: Styled> MonoFont for T {}

struct FallbackPlugin;

impl Render for FallbackPlugin {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl RootPlugin for FallbackPlugin {
    fn style(&self, surface: &mut Stateful<Div>, _: &mut Window, cx: &mut App) {
        let chain = ui(cx);
        let style = surface.text_style();
        style.font_family = Some(chain.primary);
        style.font_fallbacks = chain.fallbacks;
    }
}

#[cfg(test)]
mod tests {
    use super::Chain;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn the_first_installed_font_leads_and_the_rest_keep_their_order() {
        let list = names(&["Missing", "Inter", "Noto Sans SC", "LINE Seed JP"]);
        let chain = Chain::new(&list, |name| name != "Missing");
        assert_eq!(chain.primary, "Inter");
        assert_eq!(
            chain.fallbacks.unwrap().fallback_list(),
            ["Missing", "Noto Sans SC", "LINE Seed JP"]
        );
        assert_eq!(chain.families.len(), 4);
    }

    #[gpui_kit::test]
    fn before_the_fonts_are_read_the_chains_follow_the_theme(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let stock = gpui_kit::component::Theme::global(cx)
                .mono_font_family
                .clone();
            assert_eq!(super::ui(cx).primary, super::DEFAULT_FONT);
            assert_eq!(super::mono(cx).primary, stock);
            assert_eq!(super::default_mono(cx)[0], stock.to_string());
        });
    }

    #[test]
    fn nothing_installed_keeps_the_first_font() {
        let chain = Chain::new(&names(&["A", "B"]), |_| false);
        assert_eq!(chain.primary, "A");
        let single = Chain::new(&names(&["A"]), |_| true);
        assert_eq!(single.fallbacks, None);
    }
}
