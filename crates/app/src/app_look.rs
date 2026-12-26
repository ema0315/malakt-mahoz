use malakt_words::say;
use std::collections::HashMap;

use gpui_kit::base::TestSupportExt;
use gpui_kit::*;
use malakt_core::settings::{APP_ICON as ICON, APP_NAME as NAME, NAME_HIDDEN};
use malakt_core::Store;

const COLOR: &str = "app.icon_color";
const CHANGED: &str = "app_look.changed";
pub const HIDDEN_TITLE: &str = "-";
pub const TILE_RGB: (u8, u8, u8) = (0x17, 0x22, 0x3b);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppLook {
    pub hidden: bool,
    pub name: Option<String>,
    pub icon: Option<String>,
    pub color: Option<String>,
}

impl Global for AppLook {}

impl AppLook {
    pub fn read(store: &Store) -> malakt_core::Result<Self> {
        Ok(AppLook {
            hidden: NAME_HIDDEN.read(store)?,
            name: store
                .setting(NAME)?
                .map(|name| name.trim().to_owned())
                .filter(|name| !name.is_empty()),
            icon: store.setting(ICON)?,
            color: store.setting(ICON)?.and(store.setting(COLOR)?),
        })
    }

    pub fn name(&self) -> &str {
        self.name.as_deref().unwrap_or(crate::APP_NAME)
    }

    pub fn header_name(&self) -> Option<String> {
        if self.hidden {
            return None;
        }
        Some(match &self.name {
            Some(name) => name.clone(),
            None => crate::APP_NAME.to_uppercase(),
        })
    }

    pub fn main_title(&self, profile: Option<&str>) -> String {
        match (self.hidden, profile) {
            (true, Some(profile)) => profile.to_owned(),
            (true, None) => HIDDEN_TITLE.to_owned(),
            (false, Some(profile)) => format!("{} - {profile}", self.name()),
            (false, None) => self.name().to_owned(),
        }
    }

    pub fn titled(&self, label: &str) -> String {
        if self.hidden {
            label.to_owned()
        } else {
            format!("{label} - {}", self.name())
        }
    }

    pub fn changed_icon(&self) -> bool {
        self.icon.is_some()
    }
}

#[derive(Default)]
struct Titles(HashMap<WindowId, Title>);

#[derive(Clone)]
enum Title {
    Main,
    Own(SharedString),
    Fixed(&'static str),
}

impl Global for Titles {}

pub fn init(cx: &mut App) {
    let look = AppLook::read(&crate::db::shared(cx).read(cx).store).unwrap_or_default();
    cx.set_global(look);
    crate::ipc::on_note(CHANGED, |_, _, cx| follow(cx), cx);
    cx.observe(&crate::db::shared(cx), |db, cx| {
        let saved = AppLook::read(&db.read(cx).store);
        if saved.is_ok_and(|saved| saved != *current(cx)) {
            follow(cx);
        }
    })
    .detach();
}

pub fn current(cx: &App) -> &AppLook {
    cx.try_global::<AppLook>().unwrap_or(&NONE)
}

static NONE: AppLook = AppLook {
    hidden: false,
    name: None,
    icon: None,
    color: None,
};

pub fn main_title(cx: &App) -> String {
    current(cx).main_title(crate::profile_label())
}

pub fn window_title(name: &str, cx: &App) -> String {
    current(cx).titled(name)
}

pub fn titled_window(handle: AnyWindowHandle, label: Option<&str>, cx: &mut App) {
    cx.default_global::<Titles>().0.insert(
        handle.window_id(),
        label.map_or(Title::Main, |l| Title::Own(l.to_owned().into())),
    );
}

pub fn fixed_title(handle: AnyWindowHandle, ja: &'static str, cx: &mut App) {
    cx.default_global::<Titles>()
        .0
        .insert(handle.window_id(), Title::Fixed(ja));
}

pub fn set_title(window: &mut Window, label: &str, cx: &mut App) {
    let title = window_title(label, cx);
    window.set_window_title(&title);
    titled_window(window.window_handle(), Some(label), cx);
}

pub(crate) fn retitle_all(cx: &mut App) {
    let open: Vec<AnyWindowHandle> = cx.windows();
    let titles = cx.default_global::<Titles>();
    titles
        .0
        .retain(|id, _| open.iter().any(|w| w.window_id() == *id));
    let labels = titles.0.clone();
    for handle in open {
        let Some(label) = labels.get(&handle.window_id()) else {
            continue;
        };
        let title = match label {
            Title::Own(label) => window_title(label, cx),
            Title::Fixed(ja) => window_title(malakt_words::tell(ja), cx),
            Title::Main => main_title(cx),
        };
        if let Err(error) = handle.update(cx, |_, window, _| window.set_window_title(&title)) {
            eprintln!(
                "{}",
                say!("ウィンドウの名前を変えられませんでした: {error}", error)
            );
        }
    }
}

fn save(
    cx: &mut App,
    write: impl FnOnce(&mut Store) -> malakt_core::Result<()>,
) -> Result<(), String> {
    let look = crate::db::shared(cx)
        .update(cx, |db, _| {
            write(&mut db.store)?;
            AppLook::read(&db.store)
        })
        .map_err(|error| error.to_string())?;
    install(look, cx);
    crate::ipc::send_note(None, CHANGED, serde_json::Value::Null, cx);
    Ok(())
}

fn install(look: AppLook, cx: &mut App) {
    let icon_changed = current(cx).icon != look.icon || current(cx).color != look.color;
    cx.set_global(look);
    cx.refresh_windows();
    cx.defer(move |cx| {
        retitle_all(cx);
        if icon_changed {
            crate::profile_icon::apply_all(cx);
        }
    });
}

fn follow(cx: &mut App) {
    match AppLook::read(&crate::db::shared(cx).read(cx).store) {
        Ok(look) => install(look, cx),
        Err(error) => eprintln!(
            "{}",
            say!("アプリ名とアイコンを読めませんでした: {error}", error)
        ),
    }
}

pub fn set_hidden(hidden: bool, cx: &mut App) -> Result<(), String> {
    save(cx, |store| NAME_HIDDEN.write(store, hidden))
}

pub fn set_name(name: Option<&str>, cx: &mut App) -> Result<(), String> {
    let name = name.map(str::trim).filter(|name| !name.is_empty());
    save(cx, |store| store.set_setting(NAME, name))
}

pub fn set_icon(icon: Option<&str>, color: Option<&str>, cx: &mut App) -> Result<(), String> {
    if let Some(icon) = icon {
        if !is_choosable(icon) {
            return Err(say!(
                "アイコン「{icon}」はありません。find_icons で探してください",
                icon
            ));
        }
    }
    if let Some(color) = color {
        if !malakt_core::WORKSPACE_COLORS.contains(&color) {
            return Err(say!(
                "色「{color}」はありません。{colors} から選んでください",
                color,
                colors = malakt_core::WORKSPACE_COLORS.join(" / ")
            ));
        }
    }
    let color = icon.and(color);
    save(cx, |store| {
        if let Some(icon) = icon.filter(|icon| malakt_core::icon::is_custom(icon)) {
            if store.custom_icon(icon)?.is_none() {
                return Err(malakt_core::Error::Invalid(say!(
                    "アイコンの画像 {icon} がありません",
                    icon
                )));
            }
        }
        store.set_setting(ICON, icon)?;
        store.set_setting(COLOR, color)
    })
}

pub fn add_image_file(path: &std::path::Path, cx: &mut App) -> Result<String, String> {
    let png = malakt_ai::picture::fit_file(path)?;
    crate::db::shared(cx)
        .update(cx, |db, _| db.store.add_custom_icon(&png))
        .map_err(|error| error.to_string())
}

pub fn is_choosable(icon: &str) -> bool {
    malakt_core::icon::is_custom(icon) || glyph_svg(icon).is_some()
}

fn glyph_svg(icon: &str) -> Option<Vec<u8>> {
    if icon.starts_with("emoji-") {
        return None;
    }
    crate::state::icon_svg(icon)
        .map(<[u8]>::to_vec)
        .or_else(|| crate::icons::svg(icon))
}

pub fn tile_rgb(color: Option<&str>) -> (u8, u8, u8) {
    match color {
        Some(_) => crate::profiles::color_rgb(color),
        None => TILE_RGB,
    }
}

pub fn tile_color(color: Option<&str>) -> Hsla {
    let (r, g, b) = tile_rgb(color);
    gpui_kit::rgb((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)).into()
}

pub fn base_image(look: &AppLook, store: &Store, size: u32) -> Option<image::RgbaImage> {
    let icon = look.icon.as_deref()?;
    if malakt_core::icon::is_custom(icon) {
        let bytes = store.custom_icon(icon).ok()??;
        let picture = crate::icons::pixels_of(&bytes, size)?;
        return Some(fit_picture(&picture, size));
    }
    glyph_tile(&glyph_svg(icon)?, tile_rgb(look.color.as_deref()), size)
}

fn fit_picture(picture: &image::RgbaImage, size: u32) -> image::RgbaImage {
    use image::imageops::FilterType;
    let see_through = picture.pixels().any(|p| p.0[3] < 255);
    if see_through {
        let (w, h) = picture.dimensions();
        let scale = size as f32 / w.max(h) as f32;
        let (sw, sh) = (
            ((w as f32 * scale).round() as u32).clamp(1, size),
            ((h as f32 * scale).round() as u32).clamp(1, size),
        );
        let small = image::imageops::resize(picture, sw, sh, FilterType::Lanczos3);
        let mut out = image::RgbaImage::new(size, size);
        image::imageops::overlay(
            &mut out,
            &small,
            i64::from((size - sw) / 2),
            i64::from((size - sh) / 2),
        );
        return out;
    }
    let (w, h) = picture.dimensions();
    let side = w.min(h);
    let square =
        image::imageops::crop_imm(picture, (w - side) / 2, (h - side) / 2, side, side).to_image();
    let mut out = image::imageops::resize(&square, size, size, FilterType::Lanczos3);
    round_corners(&mut out);
    out
}

fn corner(size: u32) -> f32 {
    size as f32 * 0.22
}

fn round_corners(image: &mut image::RgbaImage) {
    let size = image.width() as f32;
    let r = corner(image.width());
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        let dx = (r - px).max(px - (size - r)).max(0.);
        let dy = (r - py).max(py - (size - r)).max(0.);
        let outside = (dx * dx + dy * dy).sqrt() - r;
        let keep = (0.5 - outside).clamp(0., 1.);
        pixel.0[3] = (f32::from(pixel.0[3]) * keep).round() as u8;
    }
}

fn glyph_tile(svg: &[u8], (r, g, b): (u8, u8, u8), size: u32) -> Option<image::RgbaImage> {
    use resvg::{tiny_skia, usvg};
    let mut pixmap = tiny_skia::Pixmap::new(size, size)?;
    pixmap.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
    let svg = String::from_utf8_lossy(svg).replace("currentColor", "#ffffff");
    let tree = usvg::Tree::from_data(svg.as_bytes(), &usvg::Options::default()).ok()?;
    let s = size as f32;
    let glyph = s * 0.58;
    let scale = glyph / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale)
            .post_translate((s - glyph) / 2., (s - glyph) / 2.),
        &mut pixmap.as_mut(),
    );
    let mut out = image::RgbaImage::new(size, size);
    for (dst, src) in out.pixels_mut().zip(pixmap.pixels()) {
        let c = src.demultiply();
        dst.0 = [c.red(), c.green(), c.blue(), c.alpha()];
    }
    round_corners(&mut out);
    Some(out)
}

pub fn icon_element(icon: Option<&str>, color: Option<&str>, size: Pixels, cx: &App) -> AnyElement {
    use gpui_kit::component::Icon;
    let Some(icon) = icon else {
        return img(standard_image())
            .size(size)
            .flex_none()
            .object_fit(ObjectFit::Contain)
            .into_any_element();
    };
    if malakt_core::icon::is_custom(icon) {
        if let Some(image) = crate::icons::custom_image(icon, cx) {
            return img(image)
                .size(size)
                .flex_none()
                .rounded(size * 0.22)
                .object_fit(ObjectFit::Cover)
                .into_any_element();
        }
    }
    div()
        .size(size)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(size * 0.22)
        .bg(tile_color(color))
        .child(
            Icon::default()
                .path(crate::state::icon_path(icon))
                .size(size * 0.6)
                .text_color(gpui_kit::white()),
        )
        .into_any_element()
}

fn standard_image() -> std::sync::Arc<RenderImage> {
    static IMAGE: std::sync::OnceLock<std::sync::Arc<RenderImage>> = std::sync::OnceLock::new();
    IMAGE
        .get_or_init(|| {
            let mut pixels =
                crate::profiles::standard_icon(128).unwrap_or_else(|| image::RgbaImage::new(1, 1));
            for pixel in pixels.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            std::sync::Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
        })
        .clone()
}

pub fn header_mark(cx: &App) -> Option<AnyElement> {
    let look = current(cx);
    if !look.changed_icon() && look.hidden {
        return None;
    }
    let mark = look
        .changed_icon()
        .then(|| icon_element(look.icon.as_deref(), look.color.as_deref(), px(20.), cx));
    let name = look.header_name();
    let label = name.clone().unwrap_or_else(|| look.name().to_owned());
    Some(
        div()
            .id("app-mark")
            .aria_label(label)
            .flex()
            .flex_shrink(1.)
            .items_center()
            .gap_2()
            .min_w_0()
            .children(mark)
            .children(name.map(|name| {
                div()
                    .min_w_0()
                    .max_w(px(360.))
                    .truncate()
                    .font_weight(FontWeight::BOLD)
                    .child(name)
            }))
            .test_support()
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::{base_image, is_choosable, AppLook, COLOR, HIDDEN_TITLE, ICON, NAME, TILE_RGB};
    use malakt_core::settings::NAME_HIDDEN;
    use malakt_core::Store;

    #[test]
    fn the_look_is_saved_in_the_settings_and_read_back() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(AppLook::read(&store).unwrap(), AppLook::default());
        NAME_HIDDEN.write(&mut store, true).unwrap();
        store.set_setting(NAME, Some("  q7xk2mvp  ")).unwrap();
        store.set_setting(ICON, Some("rocket")).unwrap();
        store.set_setting(COLOR, Some("blue")).unwrap();
        assert_eq!(
            AppLook::read(&store).unwrap(),
            AppLook {
                hidden: true,
                name: Some("q7xk2mvp".into()),
                icon: Some("rocket".into()),
                color: Some("blue".into()),
            }
        );
        store.set_setting(ICON, None).unwrap();
        assert_eq!(AppLook::read(&store).unwrap().color, None);
    }

    #[test]
    fn the_names_follow_the_look() {
        let plain = AppLook::default();
        assert_eq!(plain.header_name().as_deref(), Some("MALAKT MAHOZ"));
        assert_eq!(plain.main_title(None), "Malakt Mahoz");
        assert_eq!(
            plain.main_title(Some("z5mq8tkw")),
            "Malakt Mahoz - z5mq8tkw"
        );
        assert_eq!(plain.titled("bots"), "bots - Malakt Mahoz");

        let named = AppLook {
            name: Some("q7xk2mvp".into()),
            ..AppLook::default()
        };
        assert_eq!(named.header_name().as_deref(), Some("q7xk2mvp"));
        assert_eq!(named.main_title(None), "q7xk2mvp");
        assert_eq!(named.titled("bots"), "bots - q7xk2mvp");

        let hidden = AppLook {
            hidden: true,
            ..named
        };
        assert_eq!(hidden.header_name(), None);
        assert_eq!(hidden.main_title(None), HIDDEN_TITLE);
        assert_eq!(hidden.main_title(Some("z5mq8tkw")), "z5mq8tkw");
        assert_eq!(hidden.titled("bots"), "bots");
    }

    #[test]
    fn an_icon_name_draws_a_rounded_tile() {
        let store = Store::open_in_memory().unwrap();
        assert!(base_image(&AppLook::default(), &store, 64).is_none());
        let look = AppLook {
            icon: Some("rocket".into()),
            color: Some("red".into()),
            ..AppLook::default()
        };
        let image = base_image(&look, &store, 64).unwrap();
        assert_eq!(image.dimensions(), (64, 64));
        assert_eq!(image.get_pixel(0, 0).0[3], 0);
        assert_eq!(image.get_pixel(32, 2).0, [0xe5, 0x48, 0x4d, 255]);
        let navy = AppLook {
            color: None,
            ..look
        };
        let (r, g, b) = TILE_RGB;
        assert_eq!(
            base_image(&navy, &store, 64).unwrap().get_pixel(32, 2).0,
            [r, g, b, 255]
        );
        assert!(is_choosable("rocket"));
    }

    #[test]
    fn an_added_picture_fills_the_icon() {
        let mut store = Store::open_in_memory().unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(40, 20, image::Rgba([10, 200, 30, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let icon = store.add_custom_icon(png.get_ref()).unwrap();
        let look = AppLook {
            icon: Some(icon),
            ..AppLook::default()
        };
        let image = base_image(&look, &store, 64).unwrap();
        assert_eq!(image.dimensions(), (64, 64));
        assert_eq!(image.get_pixel(0, 0).0[3], 0);
        assert_eq!(image.get_pixel(32, 1).0, [10, 200, 30, 255]);

        let mut logo = image::RgbaImage::new(40, 20);
        logo.put_pixel(20, 10, image::Rgba([10, 200, 30, 255]));
        let mut png = std::io::Cursor::new(Vec::new());
        logo.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let icon = store.add_custom_icon(png.get_ref()).unwrap();
        let look = AppLook {
            icon: Some(icon),
            ..AppLook::default()
        };
        let image = base_image(&look, &store, 64).unwrap();
        assert_eq!(image.get_pixel(32, 1).0[3], 0);
    }
}
