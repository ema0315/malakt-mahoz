use malakt_words::say;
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
        .map_err(|error| say!("画像 {name} を読めませんでした。{error}", name, error))?
        .len();
    if size > MAX_SOURCE_BYTES {
        return Err(say!(
            "画像 {name} が大きすぎます（{max} MB まで）。",
            name,
            max = MAX_SOURCE_BYTES / 1024 / 1024
        ));
    }
    let bytes = std::fs::read(path)
        .map_err(|error| say!("画像 {name} を読めませんでした。{error}", name, error))?;
    shrink_to(&bytes, px).map_err(|error| {
        say!(
            "画像 {name} を開けませんでした（PNG・JPEG・SVG を選んでください）。{error}",
            name,
            error
        )
    })
}

pub fn fit_file(path: &Path) -> Result<Vec<u8>, String> {
    for px in FIT_PX {
        let png = shrink_file_to(path, px)?;
        if png.len() <= malakt_core::icon::MAX_CUSTOM_ICON_BYTES {
            return Ok(png);
        }
    }
    Err(say!(
        "画像 {name} が大きすぎて取り込めませんでした。",
        name = file_name(path)
    ))
}

pub fn check_svg(bytes: &[u8]) -> Result<(), String> {
    resvg::usvg::Tree::from_data(bytes, &resvg::usvg::Options::default())
        .map(|_| ())
        .map_err(|error| say!("SVG を読めませんでした。{error}", error))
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
    let bytes = std::fs::read(path)
        .map_err(|error| say!("画像 {name} を読めませんでした。{error}", name, error))?;
    keep(&bytes).map_err(|error| say!("画像 {name} を開けませんでした。{error}", name, error))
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

pub fn photo(path: &Path, px: u32) -> Result<Vec<u8>, String> {
    let name = file_name(path);
    let bytes = std::fs::read(path)
        .map_err(|error| say!("画像 {name} を読めませんでした。{error}", name, error))?;
    let decoded = image::load_from_memory(&bytes)
        .map_err(|error| say!("画像 {name} を開けませんでした。{error}", name, error))?;
    let small = if decoded.width() > px {
        decoded.resize(px, u32::MAX, image::imageops::FilterType::Triangle)
    } else {
        decoded
    };
    let mut jpeg = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(small.into_rgb8())
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .map_err(|error| error.to_string())?;
    Ok(jpeg.into_inner())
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
        tiny_skia::Pixmap::new(width, height).ok_or(say!("画像の大きさが正しくありません"))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().map_err(|error| error.to_string())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    pub path: String,
    pub fill: bool,
    pub stroke: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    pub width: f32,
    pub height: f32,
    pub shapes: Vec<Shape>,
}

pub fn outline(svg: &[u8]) -> Result<Outline, String> {
    use resvg::usvg;
    let tree =
        usvg::Tree::from_data(svg, &usvg::Options::default()).map_err(|error| error.to_string())?;
    let mut shapes = Vec::new();
    trace(tree.root(), &mut shapes);
    Ok(Outline {
        width: tree.size().width(),
        height: tree.size().height(),
        shapes,
    })
}

fn trace(group: &resvg::usvg::Group, shapes: &mut Vec<Shape>) {
    use resvg::usvg::Node;
    for node in group.children() {
        match node {
            Node::Group(inner) => trace(inner, shapes),
            Node::Path(path) => {
                let to_page = path.abs_transform();
                let Some(data) = path.data().clone().transform(to_page) else {
                    continue;
                };
                shapes.push(Shape {
                    path: path_text(&data),
                    fill: path.fill().is_some(),
                    stroke: path
                        .stroke()
                        .map(|stroke| stroke.width().get() * to_page.get_scale().0),
                });
            }
            Node::Image(_) | Node::Text(_) => {}
        }
    }
}

fn path_text(path: &resvg::tiny_skia::Path) -> String {
    use resvg::tiny_skia::{PathSegment, Point};
    let at = |point: Point| {
        let short = |v: f32| (v * 1000.).round() / 1000.;
        format!("{} {}", short(point.x), short(point.y))
    };
    let steps: Vec<String> = path
        .segments()
        .map(|segment| match segment {
            PathSegment::MoveTo(to) => format!("M {}", at(to)),
            PathSegment::LineTo(to) => format!("L {}", at(to)),
            PathSegment::QuadTo(by, to) => format!("Q {} {}", at(by), at(to)),
            PathSegment::CubicTo(a, b, to) => format!("C {} {} {}", at(a), at(b), at(to)),
            PathSegment::Close => "Z".to_owned(),
        })
        .collect();
    steps.join(" ")
}

const SEEN_ALPHA: u8 = 16;

pub fn center_drawing(pixels: image::RgbaImage) -> image::RgbaImage {
    let (width, height) = pixels.dimensions();
    let seen = pixels
        .enumerate_pixels()
        .filter(|(_, _, pixel)| pixel.0[3] >= SEEN_ALPHA)
        .fold(None, |edges: Option<(u32, u32, u32, u32)>, (x, y, _)| {
            Some(match edges {
                None => (x, y, x, y),
                Some((left, top, right, bottom)) => {
                    (left.min(x), top.min(y), right.max(x), bottom.max(y))
                }
            })
        });
    let Some((left, top, right, bottom)) = seen else {
        return pixels;
    };
    let shift = |before: u32, after: u32| (i64::from(after) - i64::from(before)) / 2;
    let dx = shift(left, width - 1 - right);
    let dy = shift(top, height - 1 - bottom);
    if dx == 0 && dy == 0 {
        return pixels;
    }
    let mut centered = image::RgbaImage::new(width, height);
    for (x, y, pixel) in pixels.enumerate_pixels() {
        let (to_x, to_y) = (i64::from(x) + dx, i64::from(y) + dy);
        if (0..i64::from(width)).contains(&to_x) && (0..i64::from(height)).contains(&to_y) {
            centered.put_pixel(to_x as u32, to_y as u32, *pixel);
        }
    }
    centered
}

pub fn badge_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let svg;
    let source = if malakt_core::icon::is_svg(bytes) {
        svg = shrink_svg(bytes, 96).ok()?;
        svg.as_slice()
    } else {
        bytes
    };
    let mut reader = image::ImageReader::new(std::io::Cursor::new(source))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    let drawing = if decoded.width() > 96 || decoded.height() > 96 {
        decoded.resize(96, 96, image::imageops::FilterType::Lanczos3)
    } else {
        decoded
    };
    let mut png = std::io::Cursor::new(Vec::new());
    center_drawing(drawing.into_rgba8())
        .write_to(&mut png, image::ImageFormat::Png)
        .ok()?;
    Some(png.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#f9c"/></svg>"##;

    #[test]
    fn badge_centers_the_visible_part_of_an_svg_without_changing_the_canvas() {
        let left = SVG.replace("rect width=\"40\"", "rect width=\"10\"");
        let png = badge_png(left.as_bytes()).unwrap();
        assert_eq!(size_of(&png), (96, 48));
        let badge = image::load_from_memory(&png).unwrap().into_rgba8();
        assert_eq!(badge.get_pixel(10, 24).0[3], 0);
        assert_eq!(badge.get_pixel(48, 24).0[3], 255);
    }

    #[test]
    fn an_icon_becomes_outlines_that_a_native_canvas_can_draw() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><g transform="translate(1 2)"><path d="M3 4h5v6z"/></g><circle cx="12" cy="12" r="3" fill="currentColor" stroke="none"/></svg>"#;
        let outline = outline(svg).unwrap();
        assert_eq!((outline.width, outline.height), (24., 24.));
        assert_eq!(
            outline.shapes[0],
            Shape {
                path: "M 4 6 L 9 6 L 9 12 Z".into(),
                fill: false,
                stroke: Some(2.),
            }
        );
        let dot = &outline.shapes[1];
        assert!(dot.fill && dot.stroke.is_none());
        assert!(dot.path.starts_with("M 15 12"), "{}", dot.path);
    }

    #[test]
    fn a_drawing_is_moved_to_the_middle_of_its_canvas_from_any_side() {
        let dot = image::Rgba([0, 0, 0, 255]);
        let drawn = |left: u32, top: u32| {
            image::RgbaImage::from_fn(10, 10, |x, y| {
                if (left..left + 2).contains(&x) && (top..top + 2).contains(&y) {
                    dot
                } else {
                    image::Rgba([0, 0, 0, 0])
                }
            })
        };
        for (left, top) in [(4, 0), (8, 6), (0, 4)] {
            assert_eq!(
                center_drawing(drawn(left, top)),
                drawn(4, 4),
                "{left} {top}"
            );
        }
    }

    #[test]
    fn a_badge_of_a_large_png_fits_the_badge_size() {
        let badge = |width: u32, height: u32| {
            let mut bytes = Vec::new();
            image::DynamicImage::ImageRgba8(image::RgbaImage::new(width, height))
                .write_to(
                    &mut std::io::Cursor::new(&mut bytes),
                    image::ImageFormat::Png,
                )
                .unwrap();
            size_of(&badge_png(&bytes).unwrap())
        };
        assert_eq!(badge(800, 400), (96, 48));
        assert_eq!(badge(200, 50), (96, 24));
    }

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

    fn png_of(width: u32, height: u32) -> Vec<u8> {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(width, height, image::Rgba([9, 9, 9, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        png.into_inner()
    }

    #[test]
    fn a_small_picture_keeps_its_size_as_a_badge() {
        let badge = badge_png(&png_of(10, 10)).unwrap();
        let badge = image::load_from_memory(&badge).unwrap();
        assert_eq!((badge.width(), badge.height()), (10, 10));
    }

    #[test]
    fn a_photo_wider_than_asked_is_narrowed() {
        let path = std::env::temp_dir().join(format!("{}.png", malakt_core::new_id()));
        std::fs::write(&path, png_of(40, 20)).unwrap();
        let jpeg = photo(&path, 10);
        std::fs::remove_file(&path).unwrap();
        let small = image::load_from_memory(&jpeg.unwrap()).unwrap();
        assert_eq!((small.width(), small.height()), (10, 5));
    }
}
