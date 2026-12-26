use malakt_words::say;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::RenderImage;

const PIXELS: f32 = 16_000_000.;
const MAX_WIDTH: f32 = 1240.;

pub fn temp_path() -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "malakt-mahoz-print-preview-{}-{n}.pdf",
        std::process::id()
    ))
}

pub fn render(path: &Path) -> Result<Vec<Arc<RenderImage>>, String> {
    let bytes =
        std::fs::read(path).map_err(|e| say!("プレビューの PDF を読めませんでした: {e}", e))?;
    std::panic::catch_unwind(move || render_bytes(bytes))
        .unwrap_or_else(|_| Err(say!("プレビューを描けませんでした").to_owned()))
}

fn render_bytes(bytes: Vec<u8>) -> Result<Vec<Arc<RenderImage>>, String> {
    use hayro::hayro_interpret::InterpreterSettings;
    use hayro::vello_cpu::color::palette::css::WHITE;
    use hayro::vello_cpu::peniko::ImageAlphaType;
    use hayro::{PixmapSettings, RenderCache, RenderSettings};

    let pdf = hayro::hayro_syntax::Pdf::new(bytes).map_err(|e| {
        say!(
            "プレビューの PDF を開けませんでした: {e}",
            e = format!("{e:?}")
        )
    })?;
    let pages = pdf.pages();
    if pages.is_empty() {
        return Err(say!("印刷するページがありません").to_owned());
    }
    let area: f32 = pages
        .iter()
        .map(|page| {
            let (width, height) = page.render_dimensions();
            width * height
        })
        .sum();
    let widest = pages
        .iter()
        .map(|page| page.render_dimensions().0)
        .fold(1., f32::max);
    let scale = (PIXELS / area.max(1.)).sqrt().min(MAX_WIDTH / widest);
    let interpreter = InterpreterSettings::default();
    let settings = RenderSettings::default();
    let pixmap = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(pages.len());
    let drawn: Vec<Vec<(usize, Result<image::RgbaImage, String>)>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|first| {
                let (pages, interpreter, settings, pixmap) =
                    (&pages, &interpreter, &settings, &pixmap);
                scope.spawn(move || {
                    let cache = RenderCache::new();
                    (first..pages.len())
                        .step_by(threads)
                        .map(|at| {
                            let drawn =
                                hayro::render(&pages[at], &cache, interpreter, settings, pixmap);
                            let (width, height) =
                                (u32::from(drawn.width()), u32::from(drawn.height()));
                            let mut pixels = drawn.take_rgba8(ImageAlphaType::Alpha);
                            for pixel in pixels.as_chunks_mut::<4>().0 {
                                pixel.swap(0, 2);
                                pixel[3] = 255;
                            }
                            let frame = image::RgbaImage::from_raw(width, height, pixels)
                                .ok_or_else(|| {
                                    say!("プレビューの画像の大きさが合いません").to_owned()
                                });
                            (at, frame)
                        })
                        .collect()
                })
            })
            .collect();
        workers
            .into_iter()
            .map(|worker| {
                worker.join().unwrap_or_else(|_| {
                    vec![(0, Err(say!("プレビューを描けませんでした").to_owned()))]
                })
            })
            .collect()
    });
    let mut frames: Vec<(usize, Result<image::RgbaImage, String>)> =
        drawn.into_iter().flatten().collect();
    frames.sort_by_key(|(at, _)| *at);
    frames
        .into_iter()
        .map(|(_, frame)| {
            frame.map(|frame| Arc::new(RenderImage::new(vec![image::Frame::new(frame)])))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_pdf(path: &Path, sizes: &[(i64, i64)]) {
        use lopdf::{dictionary, Document, Object, Stream};
        let mut doc = Document::with_version("1.7");
        let pages_id = doc.new_object_id();
        let kids: Vec<Object> = sizes
            .iter()
            .map(|&(width, height)| {
                let content = doc.add_object(Stream::new(
                    dictionary! {},
                    format!("0 0 0 rg 0 {} 100 100 re f", height - 100).into_bytes(),
                ));
                doc.add_object(dictionary! {
                    "Type" => "Page",
                    "Parent" => pages_id,
                    "Contents" => content,
                    "MediaBox" => vec![0.into(), 0.into(), width.into(), height.into()],
                })
                .into()
            })
            .collect();
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => kids,
                "Count" => sizes.len() as i64,
            }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        doc.save(path).unwrap();
    }

    #[test]
    fn every_page_becomes_an_image() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.pdf");
        write_pdf(&path, &[(595, 842), (842, 595)]);
        let images = render(&path).unwrap();
        assert_eq!(images.len(), 2);
        let first = images[0].size(0);
        let second = images[1].size(0);
        assert!(first.height > first.width, "縦");
        assert!(second.width > second.height, "横");
        assert!(first.width.0 as f32 <= MAX_WIDTH + 1.);
        let bytes = images[0].as_bytes(0).unwrap();
        let at = |x: usize, y: usize| {
            let i = (y * first.width.0 as usize + x) * 4;
            [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
        };
        assert_eq!(at(5, 5), [0, 0, 0, 255]);
        let (w, h) = (first.width.0 as usize, first.height.0 as usize);
        assert_eq!(at(w / 2, h / 2), [255, 255, 255, 255]);
    }

    #[test]
    fn many_pages_are_drawn_smaller() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("many.pdf");
        write_pdf(&path, &vec![(595, 842); 60]);
        let images = render(&path).unwrap();
        assert_eq!(images.len(), 60);
        let total: f32 = images
            .iter()
            .map(|image| {
                let size = image.size(0);
                size.width.0 as f32 * size.height.0 as f32
            })
            .sum();
        assert!(total <= PIXELS * 1.01, "{total}");
    }

    #[test]
    fn a_broken_pdf_is_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.pdf");
        std::fs::write(&path, b"not a pdf").unwrap();
        assert!(render(&path).is_err());
        assert!(render(&dir.path().join("none.pdf")).is_err());
    }
}
