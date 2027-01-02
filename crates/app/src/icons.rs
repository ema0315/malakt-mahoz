use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::{App, RenderImage};
pub use malakt_ai::picture::{center_drawing, shrink_file_to, shrink_to};
pub use malakt_core::glyph::{all, katakana, pick, search, svg, Category, Entry};

pub const CUSTOM_ICON_PX: u32 = 96;

pub fn shrink_file(path: &std::path::Path) -> Result<Vec<u8>, String> {
    shrink_file_to(path, CUSTOM_ICON_PX)
}

pub fn shrink(bytes: &[u8]) -> Result<Vec<u8>, String> {
    shrink_to(bytes, CUSTOM_ICON_PX)
}

pub const CUSTOM_IMAGE_PX: u32 = 256;

pub fn custom_image(name: &str, cx: &App) -> Option<Arc<RenderImage>> {
    load_picture(name, CUSTOM_IMAGE_PX, true, cx)
}

pub fn pixels_of(bytes: &[u8], px: u32) -> Option<image::RgbaImage> {
    if malakt_core::icon::is_svg(bytes) {
        let png = shrink_to(bytes, px).ok()?;
        return image::load_from_memory_with_format(&png, image::ImageFormat::Png)
            .ok()
            .map(|picture| picture.into_rgba8());
    }
    image::load_from_memory(bytes)
        .ok()
        .map(|picture| picture.into_rgba8())
}

fn fitted(picture: image::RgbaImage, px: u32) -> image::RgbaImage {
    let (w, h) = picture.dimensions();
    let long = w.max(h);
    if long <= px {
        return picture;
    }
    let side = |n: u32| (u64::from(n) * u64::from(px) / u64::from(long)).max(1) as u32;
    image::imageops::thumbnail(&picture, side(w), side(h))
}

fn squared(picture: image::RgbaImage) -> image::RgbaImage {
    let (w, h) = picture.dimensions();
    if w == h || picture.pixels().all(|p| p.0[3] == 255) {
        return picture;
    }
    let side = w.max(h);
    let mut out = image::RgbaImage::new(side, side);
    image::imageops::overlay(
        &mut out,
        &picture,
        i64::from((side - w) / 2),
        i64::from((side - h) / 2),
    );
    out
}

type Pictures = Mutex<HashMap<(String, u32, bool), Arc<RenderImage>>>;

pub fn custom_picture(name: &str, px: u32, cx: &App) -> Option<Arc<RenderImage>> {
    load_picture(name, px, false, cx)
}

fn load_picture(name: &str, px: u32, centered: bool, cx: &App) -> Option<Arc<RenderImage>> {
    static LOADED: OnceLock<Pictures> = OnceLock::new();
    let loaded = LOADED.get_or_init(Default::default);
    let key = (name.to_owned(), px, centered);
    if let Some(image) = loaded.lock().ok()?.get(&key) {
        return Some(image.clone());
    }
    let bytes = crate::db::shared(cx)
        .read(cx)
        .store
        .custom_icon(name)
        .ok()??;
    let mut pixels = fitted(pixels_of(&bytes, px)?, px);
    if centered {
        pixels = center_drawing(squared(pixels));
    }
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]));
    loaded.lock().ok()?.insert(key, image.clone());
    Some(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_size(png: &[u8]) -> (u32, u32) {
        let image = image::load_from_memory(png).unwrap();
        (image.width(), image.height())
    }

    #[test]
    fn images_are_shrunk_to_small_pngs() {
        let big = image::RgbaImage::from_pixel(400, 200, image::Rgba([200, 40, 40, 255]));
        let mut source = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(big)
            .write_to(&mut source, image::ImageFormat::Png)
            .unwrap();
        let png = shrink(source.get_ref()).unwrap();
        assert_eq!(png_size(&png), (CUSTOM_ICON_PX, CUSTOM_ICON_PX / 2));
        assert!(png.len() <= malakt_core::icon::MAX_CUSTOM_ICON_BYTES);

        let small = image::RgbImage::from_pixel(20, 30, image::Rgb([0, 0, 0]));
        let mut source = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(small)
            .write_to(&mut source, image::ImageFormat::Jpeg)
            .unwrap();
        assert_eq!(png_size(&shrink(source.get_ref()).unwrap()), (20, 30));

        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 20"><rect width="10" height="20" fill="#3366ff"/></svg>"##;
        let png = shrink(svg).unwrap();
        assert_eq!(png_size(&png), (CUSTOM_ICON_PX / 2, CUSTOM_ICON_PX));
        let pixel = *image::load_from_memory(&png)
            .unwrap()
            .into_rgba8()
            .get_pixel(5, 5);
        assert_eq!(pixel.0, [0x33, 0x66, 0xff, 0xff]);

        assert!(shrink(b"lorem ipsum").is_err());
        assert!(shrink(b"<p>lorem</p>").is_err());
    }

    #[test]
    fn a_large_picture_is_fitted_and_a_transparent_oblong_one_is_padded_to_a_square() {
        let ink = image::Rgba([0x21, 0x21, 0x26, 0xff]);
        let big = image::RgbaImage::from_pixel(400, 200, ink);
        assert_eq!(fitted(big, 100).dimensions(), (100, 50));
        let small = image::RgbaImage::from_pixel(20, 30, ink);
        assert_eq!(fitted(small.clone(), 100), small);

        let mut wide = image::RgbaImage::from_pixel(4, 2, ink);
        wide.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
        let padded = squared(wide);
        assert_eq!(padded.dimensions(), (4, 4));
        assert_eq!(padded.get_pixel(0, 0).0[3], 0);
        assert_eq!(*padded.get_pixel(0, 2), ink);
        assert_eq!(padded.get_pixel(0, 3).0[3], 0);

        let photo = image::RgbaImage::from_pixel(4, 2, ink);
        assert_eq!(squared(photo.clone()), photo);
    }

    #[test]
    fn round_icons_center_the_drawing_and_keep_its_size() {
        let ink = image::Rgba([0x21, 0x21, 0x26, 0xff]);
        let mut low = image::RgbaImage::new(10, 10);
        for y in 3..10 {
            for x in 2..8 {
                low.put_pixel(x, y, ink);
            }
        }
        let centered = center_drawing(low);
        let rows: Vec<u32> = (0..10)
            .filter(|&y| (0..10).any(|x| centered.get_pixel(x, y).0[3] > 0))
            .collect();
        let columns: Vec<u32> = (0..10)
            .filter(|&x| (0..10).any(|y| centered.get_pixel(x, y).0[3] > 0))
            .collect();
        assert_eq!(rows, (2..9).collect::<Vec<_>>());
        assert_eq!(columns, (2..8).collect::<Vec<_>>());
        assert_eq!(*centered.get_pixel(4, 4), ink);

        let photo = image::RgbaImage::from_pixel(10, 10, ink);
        assert_eq!(center_drawing(photo.clone()), photo);
    }
}
