use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use hayro::hayro_interpret::font::GlyphRun;
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::{
    interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask,
};
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::{Affine, BezPath, Point, Rect};

use crate::files::{FilePart, Shelf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Limits {
    pub chars: usize,
    pub pages: usize,
    pub edge: u32,
    pub page_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            chars: 40_000,
            pages: 10,
            edge: 1100,
            page_bytes: crate::files::IMAGE_BYTES,
        }
    }
}

#[derive(Debug, Default)]
pub struct Read {
    pub text: String,
    pub pages: Vec<FilePart>,
    pub note: Option<String>,
}

type Reads = HashMap<(String, Limits), Arc<Read>>;

static KEPT: LazyLock<Mutex<Reads>> = LazyLock::new(Default::default);

pub fn read(part: &FilePart, limits: Limits) -> Arc<Read> {
    let kept = || KEPT.lock().unwrap_or_else(|e| e.into_inner());
    let key = (part.hash.clone(), limits);
    if let Some(read) = kept().get(&key) {
        return read.clone();
    }
    let read = Arc::new(match &part.data {
        Some(data) => {
            let data = data.clone();
            let part = part.clone();
            std::panic::catch_unwind(move || convert(&part, data.to_vec(), limits))
                .unwrap_or_default()
        }
        None => Read::default(),
    });
    kept().insert(key, read.clone());
    read
}

fn convert(part: &FilePart, data: Vec<u8>, limits: Limits) -> Read {
    let Ok(pdf) = Pdf::new(data) else {
        return Read::default();
    };
    let pages = pdf.pages();
    let mut text = String::new();
    let mut chars = 0;
    let mut cut = false;
    for (at, page) in pages.iter().enumerate() {
        let words = text_of(page);
        if words.trim().is_empty() {
            continue;
        }
        let block = format!("## {}\n{}\n", at + 1, words.trim());
        let left = limits.chars - chars;
        let count = block.chars().count();
        text.extend(block.chars().take(left));
        chars += count.min(left);
        if count > left {
            cut = true;
            break;
        }
    }
    let shelf = part.path.parent().and_then(|p| p.parent()).map(Shelf::new);
    let stem = part.name.rsplit_once('.').map_or(&*part.name, |(s, _)| s);
    let images: Vec<FilePart> = shelf
        .into_iter()
        .flat_map(|shelf| {
            pages
                .iter()
                .take(limits.pages)
                .enumerate()
                .filter_map(move |(at, page)| {
                    let jpeg = picture(page, limits)?;
                    shelf.put(&format!("{stem}-p{}.jpg", at + 1), jpeg).ok()
                })
        })
        .collect();
    let total = pages.len();
    let shown = images.len();
    let mut notes = Vec::new();
    if cut {
        notes.push(format!("文字は先頭の {} 文字だけです", limits.chars));
    }
    if shown < total {
        notes.push(format!(
            "ページの画像は {total} ページ中 {shown} ページです"
        ));
    }
    Read {
        text,
        pages: images,
        note: (!notes.is_empty()).then(|| {
            format!(
                "{}。残りが要るときはパスのファイルを読んでください",
                notes.join("。")
            )
        }),
    }
}

fn picture(page: &Page, limits: Limits) -> Option<Vec<u8>> {
    use hayro::vello_cpu::color::palette::css::WHITE;
    use hayro::vello_cpu::peniko::ImageAlphaType;
    use hayro::{PixmapSettings, RenderCache, RenderSettings};

    let (width, height) = page.render_dimensions();
    let scale = (limits.edge as f32 / width.max(height).max(1.)).min(2.);
    let drawn = hayro::render(
        page,
        &RenderCache::new(),
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    let (width, height) = (u32::from(drawn.width()), u32::from(drawn.height()));
    let pixels = drawn.take_rgba8(ImageAlphaType::Alpha);
    let frame = image::RgbaImage::from_raw(width, height, pixels)?;
    let mut jpeg = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80);
    image::DynamicImage::ImageRgba8(frame)
        .to_rgb8()
        .write_with_encoder(encoder)
        .ok()?;
    (jpeg.len() <= limits.page_bytes).then_some(jpeg)
}

fn text_of(page: &Page) -> String {
    let (width, height) = page.render_dimensions();
    let cache = InterpreterCache::new();
    let mut context = Context::new(
        Affine::IDENTITY,
        Rect::new(0., 0., f64::from(width), f64::from(height)),
        &cache,
        page.xref(),
        InterpreterSettings::default(),
    );
    let mut words = Words::default();
    interpret_page(page, &mut context, &mut words);
    words.text
}

#[derive(Default)]
struct Words {
    text: String,
    at: Option<Point>,
}

impl<'a> Device<'a> for Words {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}

    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, props: DrawProps<'a>, _: &DrawMode) {
        for glyph in run.glyphs() {
            let placed = props.transform * glyph.transform();
            let at = placed * Point::ZERO;
            let size = (placed * Point::new(0., 1000.) - at).hypot();
            if let Some(last) = self.at {
                if (at.y - last.y).abs() > size * 0.5 {
                    self.text.push('\n');
                } else if at.x - last.x > size * 2. {
                    self.text.push(' ');
                }
            }
            self.at = Some(at);
            match glyph.as_unicode() {
                Some(BfString::Char(c)) => self.text.push(c),
                Some(BfString::String(s)) => self.text.push_str(&s),
                None => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Kind;

    fn pdf(pages: usize) -> Vec<u8> {
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            String::new(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut kids = String::new();
        for at in 1..=pages {
            let id = objects.len() + 1;
            kids.push_str(&format!("{id} 0 R "));
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Resources << /Font << /F 3 0 R >> >> /Contents {} 0 R >>",
                id + 1
            ));
            let draw = format!("BT /F 12 Tf 10 50 Td (q7xk2mvp {at}) Tj ET");
            objects.push(format!(
                "<< /Length {} >>\nstream\n{draw}\nendstream",
                draw.len()
            ));
        }
        objects[1] = format!("<< /Type /Pages /Kids [{kids}] /Count {pages} >>");
        let mut out = "%PDF-1.4\n".to_owned();
        let mut at = Vec::new();
        for (ix, object) in objects.iter().enumerate() {
            at.push(out.len());
            out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", ix + 1));
        }
        let table = out.len();
        out.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1));
        for offset in &at {
            out.push_str(&format!("{offset:010} 00000 n \n"));
        }
        out.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{table}\n%%EOF",
            at.len() + 1
        ));
        out.into_bytes()
    }

    #[test]
    fn a_pdf_is_read_as_text_and_page_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let part = Shelf::new(dir.path()).put("h4nd.pdf", pdf(2)).unwrap();
        let read = read(&part, Limits::default());
        assert_eq!(read.text, "## 1\nq7xk2mvp 1\n## 2\nq7xk2mvp 2\n");
        assert_eq!(read.pages.len(), 2);
        assert_eq!(read.pages[0].kind, Kind::Image);
        assert_eq!(read.pages[0].name, "h4nd-p1.jpg");
        assert_eq!(read.note, None);
    }

    #[test]
    fn only_the_first_pages_are_pictured() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(dir.path());
        let part = shelf
            .put("z3pw.pdf", pdf(Limits::default().pages + 1))
            .unwrap();
        let read = read(&part, Limits::default());
        assert_eq!(read.pages.len(), Limits::default().pages);
        assert!(read
            .note
            .as_deref()
            .unwrap()
            .contains("11 ページ中 10 ページ"));
    }
}
