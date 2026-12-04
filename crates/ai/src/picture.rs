use std::path::Path;

const MAX_SOURCE_BYTES: u64 = 20 * 1024 * 1024;
pub const FIT_PX: [u32; 3] = [256, 160, 96];

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn shrink_file_to(path: &Path, px: u32) -> Result<Vec<u8>, String> {
    let name = file_name(path);
    let size = std::fs::metadata(path)
        .map_err(|error| format!("画像 {name} を読めませんでした。{error}"))?
        .len();
    if size > MAX_SOURCE_BYTES {
        return Err(format!(
            "画像 {name} が大きすぎます（{} MB まで）。",
            MAX_SOURCE_BYTES / 1024 / 1024
        ));
    }
    let bytes =
        std::fs::read(path).map_err(|error| format!("画像 {name} を読めませんでした。{error}"))?;
    shrink_to(&bytes, px).map_err(|error| {
        format!("画像 {name} を開けませんでした（PNG・JPEG・SVG を選んでください）。{error}")
    })
}

pub fn fit_file(path: &Path) -> Result<Vec<u8>, String> {
    for px in FIT_PX {
        let png = shrink_file_to(path, px)?;
        if png.len() <= malakt_core::icon::MAX_CUSTOM_ICON_BYTES {
            return Ok(png);
        }
    }
    Err(format!(
        "画像 {} が大きすぎて取り込めませんでした。",
        file_name(path)
    ))
}

pub fn check_svg(bytes: &[u8]) -> Result<(), String> {
    resvg::usvg::Tree::from_data(bytes, &resvg::usvg::Options::default())
        .map(|_| ())
        .map_err(|error| format!("SVG を読めませんでした。{error}"))
}

pub fn keep(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if malakt_core::icon::is_svg(bytes) {
        check_svg(bytes)?;
        return Ok(bytes.to_vec());
    }
    let format = image::guess_format(bytes).map_err(|error| error.to_string())?;
    if matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg) {
        return Ok(bytes.to_vec());
    }
    let decoded =
        image::load_from_memory_with_format(bytes, format).map_err(|error| error.to_string())?;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(decoded.into_rgba8())
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok(png.into_inner())
}

pub fn keep_file(path: &Path) -> Result<Vec<u8>, String> {
    let name = file_name(path);
    let bytes =
        std::fs::read(path).map_err(|error| format!("画像 {name} を読めませんでした。{error}"))?;
    keep(&bytes).map_err(|error| format!("画像 {name} を開けませんでした。{error}"))
}

pub fn shrink_to(bytes: &[u8], px: u32) -> Result<Vec<u8>, String> {
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let is_svg = text
        .iter()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|&b| b == b'<');
    if is_svg {
        return shrink_svg(bytes, px);
    }
    let decoded = image::load_from_memory(bytes).map_err(|error| error.to_string())?;
    let small = if decoded.width() > px || decoded.height() > px {
        decoded.resize(px, px, image::imageops::FilterType::Lanczos3)
    } else {
        decoded
    };
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(small.into_rgba8())
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|error| error.to_string())?;
    Ok(png.into_inner())
}

fn shrink_svg(bytes: &[u8], px: u32) -> Result<Vec<u8>, String> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default())
        .map_err(|error| error.to_string())?;
    let size = tree.size();
    let scale = px as f32 / size.width().max(size.height());
    let width = ((size.width() * scale).round() as u32).clamp(1, px);
    let height = ((size.height() * scale).round() as u32).clamp(1, px);
    let mut pixmap =
        tiny_skia::Pixmap::new(width, height).ok_or("画像の大きさが正しくありません")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#f9c"/></svg>"##;

    fn size_of(png: &[u8]) -> (u32, u32) {
        let picture = image::load_from_memory_with_format(png, image::ImageFormat::Png).unwrap();
        (picture.width(), picture.height())
    }

    #[test]
    fn an_svg_file_becomes_a_png_that_fits_the_largest_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp.svg");
        std::fs::write(&path, SVG).unwrap();
        let png = fit_file(&path).unwrap();
        assert_eq!(size_of(&png), (256, 128));
        assert_eq!(size_of(&shrink_file_to(&path, 96).unwrap()), (96, 48));
    }

    #[test]
    fn a_png_smaller_than_the_size_keeps_its_size() {
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::new(30, 10))
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        assert_eq!(size_of(&shrink_to(&bytes, 96).unwrap()), (30, 10));
    }
}
