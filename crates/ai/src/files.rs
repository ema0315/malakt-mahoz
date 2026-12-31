use malakt_words::say;
use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use serde_json::{json, Value};

pub const MAX_COPY_BYTES: u64 = 20 * 1024 * 1024;
pub const MAX_INLINE_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_INLINE_PARTS: usize = 50;
pub const MAX_TEXT_CHARS: usize = 100_000;
pub const IMAGE_EDGE: u32 = 2576;
pub const IMAGE_BYTES: usize = 3_700_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Image,
    Pdf,
    Text,
    Other,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Image => "image",
            Kind::Pdf => "pdf",
            Kind::Text => "text",
            Kind::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "image" => Kind::Image,
            "pdf" => Kind::Pdf,
            "text" => Kind::Text,
            _ => Kind::Other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePart {
    pub name: String,
    pub mime: String,
    pub kind: Kind,
    pub size: u64,
    pub hash: String,
    pub path: PathBuf,
    #[serde(skip)]
    pub data: Option<Arc<Vec<u8>>>,
    #[serde(skip)]
    pub text: Option<Arc<str>>,
    pub note: Option<String>,
}

impl FilePart {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "mime": self.mime,
            "kind": self.kind.as_str(),
            "size": self.size,
            "hash": self.hash,
            "path": self.path.to_string_lossy(),
        })
    }

    pub fn is_image(&self) -> bool {
        self.kind == Kind::Image
    }

    pub fn is_av(&self) -> bool {
        self.kind == Kind::Other
            && (self.mime.starts_with("video/") || self.mime.starts_with("audio/"))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub kind: Kind,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub text: Option<String>,
    pub note: Option<String>,
}

fn ext_of(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn mime_of(name: &str) -> &'static str {
    match ext_of(name).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "ico" => "image/x-icon",
        "heic" | "heif" => "image/heic",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "flac" => "audio/flac",
        "ogg" | "oga" => "audio/ogg",
        "opus" => "audio/opus",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "zip" => "application/zip",
        "gz" | "tgz" => "application/gzip",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "doc" => "application/msword",
        "xls" => "application/vnd.ms-excel",
        "ppt" => "application/vnd.ms-powerpoint",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "rtf" => "application/rtf",
        "csv" => "text/csv",
        "md" | "markdown" => "text/markdown",
        "html" | "htm" => "text/html",
        "json" => "application/json",
        "xml" => "application/xml",
        "txt" | "log" => "text/plain",
        _ => "application/octet-stream",
    }
}

pub(crate) fn image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"BM") && bytes.len() > 26 {
        Some("image/bmp")
    } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        Some("image/tiff")
    } else if bytes.starts_with(&[0, 0, 1, 0]) && bytes.len() > 22 {
        Some("image/x-icon")
    } else {
        None
    }
}

fn heif_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 12 || &bytes[4..8] != b"ftyp" {
        return None;
    }
    match &bytes[8..12] {
        b"heic" | b"heix" | b"heim" | b"heis" | b"mif1" | b"msf1" => Some("image/heic"),
        b"avif" | b"avis" => Some("image/avif"),
        _ => None,
    }
}

fn direct_image(mime: &str) -> bool {
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    )
}

pub fn prepare(name: &str, bytes: Vec<u8>) -> Result<Prepared, String> {
    if let Some(mime) = image_mime(&bytes) {
        return prepare_image(mime, bytes);
    }
    if let Some(mime) = heif_mime(&bytes) {
        return Ok(other(mime, bytes));
    }
    if bytes.starts_with(b"%PDF-") {
        return Ok(Prepared {
            kind: Kind::Pdf,
            mime: "application/pdf".into(),
            bytes,
            text: None,
            note: None,
        });
    }
    if bytes.starts_with(b"PK\x03\x04") {
        return Ok(prepare_zip(name, bytes));
    }
    if let Some(text) = decode_text(&bytes) {
        let mime = match mime_of(name) {
            m if m.starts_with("text/")
                || m == "application/json"
                || m == "application/xml"
                || m == "image/svg+xml"
                || m == "application/rtf" =>
            {
                m
            }
            _ => "text/plain",
        };
        let (text, note) = clip_text(text);
        return Ok(Prepared {
            kind: Kind::Text,
            mime: mime.into(),
            bytes,
            text: Some(text),
            note,
        });
    }
    Ok(other(mime_of(name), bytes))
}

fn other(mime: &str, bytes: Vec<u8>) -> Prepared {
    Prepared {
        kind: Kind::Other,
        mime: mime.into(),
        bytes,
        text: None,
        note: None,
    }
}

fn clip_text(text: String) -> (String, Option<String>) {
    let count = text.chars().count();
    if count <= MAX_TEXT_CHARS {
        return (text, None);
    }
    let head: String = text.chars().take(MAX_TEXT_CHARS).collect();
    (
        head,
        Some(format!(
            "全体は {count} 文字あり、先頭の {MAX_TEXT_CHARS} 文字だけを渡しています。続きはパスのファイルを読んでください"
        )),
    )
}

pub fn decode_text(bytes: &[u8]) -> Option<String> {
    if let Some((encoding, skip)) = encoding_rs::Encoding::for_bom(bytes) {
        let (text, had_errors) = encoding.decode_without_bom_handling(&bytes[skip..]);
        return (!had_errors).then(|| text.into_owned());
    }
    if bytes.iter().take(8192).any(|&b| b == 0) {
        return None;
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return looks_like_text(text).then(|| text.to_owned());
    }
    for encoding in [encoding_rs::SHIFT_JIS, encoding_rs::EUC_JP] {
        if let Some(text) = encoding.decode_without_bom_handling_and_without_replacement(bytes) {
            if looks_like_text(&text) {
                return Some(text.into_owned());
            }
        }
    }
    None
}

fn looks_like_text(text: &str) -> bool {
    let control = text
        .chars()
        .take(8192)
        .filter(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\u{c}'))
        .count();
    control * 100 <= text.chars().take(8192).count().max(1)
}

fn unreadable_image(why: &str) -> String {
    say!("画像として読めませんでした: {e}", e = why)
}

fn prepare_image(mime: &'static str, bytes: Vec<u8>) -> Result<Prepared, String> {
    let fail = |e: image::ImageError| unreadable_image(&e.to_string());
    let (width, height) = image::ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|e| unreadable_image(&e.to_string()))?
        .into_dimensions()
        .map_err(fail)?;
    let fits = width <= IMAGE_EDGE && height <= IMAGE_EDGE && bytes.len() <= IMAGE_BYTES;
    if direct_image(mime) && fits {
        return Ok(Prepared {
            kind: Kind::Image,
            mime: mime.into(),
            bytes,
            text: None,
            note: None,
        });
    }
    let mut picture = image::load_from_memory(&bytes).map_err(fail)?;
    let mut edge = IMAGE_EDGE;
    loop {
        if picture.width() > edge || picture.height() > edge {
            picture = picture.resize(edge, edge, image::imageops::FilterType::Triangle);
        }
        let (out_mime, out) = encode(&picture).map_err(fail)?;
        if out.len() <= IMAGE_BYTES || edge <= 256 {
            let note = (picture.width() != width || picture.height() != height).then(|| {
                format!(
                    "元の画像は {width}×{height} px で、{}×{} px に縮めて渡しています。元の大きさが要るときは元のファイルを使ってください",
                    picture.width(),
                    picture.height()
                )
            });
            return Ok(Prepared {
                kind: Kind::Image,
                mime: out_mime.into(),
                bytes: out,
                text: None,
                note,
            });
        }
        edge = edge * 3 / 4;
    }
}

fn encode(picture: &image::DynamicImage) -> Result<(&'static str, Vec<u8>), image::ImageError> {
    if picture.color().has_alpha() {
        let mut png = Vec::new();
        picture.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)?;
        if png.len() <= IMAGE_BYTES {
            return Ok(("image/png", png));
        }
    }
    let mut rgba = picture.to_rgba8();
    for pixel in rgba.pixels_mut() {
        let a = pixel[3] as u32;
        for c in 0..3 {
            pixel[c] = ((pixel[c] as u32 * a + 255 * (255 - a)) / 255) as u8;
        }
    }
    let rgb = image::DynamicImage::ImageRgba8(rgba).to_rgb8();
    let mut jpeg = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85);
    rgb.write_with_encoder(encoder)?;
    Ok(("image/jpeg", jpeg))
}

fn prepare_zip(name: &str, bytes: Vec<u8>) -> Prepared {
    let mime = mime_of(name);
    let Ok(mut zip) = zip::ZipArchive::new(Cursor::new(bytes.as_slice())) else {
        return other(mime, bytes);
    };
    let names: Vec<String> = zip.file_names().map(str::to_owned).collect();
    let has = |n: &str| names.iter().any(|x| x == n);
    let extracted = if has("word/document.xml") {
        Some((
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            docx_text(&mut zip),
        ))
    } else if has("xl/workbook.xml") {
        Some((
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            xlsx_text(&mut zip, &names),
        ))
    } else if names.iter().any(|n| n.starts_with("ppt/slides/slide")) {
        Some((
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            pptx_text(&mut zip, &names),
        ))
    } else if has("content.xml") && has("mimetype") {
        let mime = read_entry(&mut zip, "mimetype")
            .map(|m| String::from_utf8_lossy(&m).trim().to_owned())
            .unwrap_or_default();
        let mime: &'static str = match mime.as_str() {
            "application/vnd.oasis.opendocument.text" => "application/vnd.oasis.opendocument.text",
            "application/vnd.oasis.opendocument.spreadsheet" => {
                "application/vnd.oasis.opendocument.spreadsheet"
            }
            "application/vnd.oasis.opendocument.presentation" => {
                "application/vnd.oasis.opendocument.presentation"
            }
            _ => "application/zip",
        };
        Some((mime, odf_text(&mut zip)))
    } else {
        None
    };
    match extracted {
        Some((mime, Ok(text))) => {
            let (text, note) = clip_text(text);
            Prepared {
                kind: Kind::Text,
                mime: mime.into(),
                bytes,
                text: Some(text),
                note,
            }
        }
        Some((mime, Err(error))) => Prepared {
            note: Some(format!("文書から文字を取り出せませんでした: {error}")),
            ..other(mime, bytes)
        },
        None => {
            const MAX_NAMES: usize = 200;
            let mut list = names
                .iter()
                .take(MAX_NAMES)
                .map(|n| format!("- {n}"))
                .collect::<Vec<_>>()
                .join("\n");
            if names.len() > MAX_NAMES {
                list.push_str(&format!("\n（ほかに {} 件）", names.len() - MAX_NAMES));
            }
            Prepared {
                note: Some(format!(
                    "zip に入っているファイル（{} 件）:\n{list}",
                    names.len()
                )),
                ..other(mime, bytes)
            }
        }
    }
}

type Zip<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;

fn read_entry(zip: &mut Zip, name: &str) -> Result<Vec<u8>, String> {
    let entry = zip.by_name(name).map_err(|e| format!("{name}: {e}"))?;
    let mut out = Vec::new();
    entry
        .take(MAX_ENTRY_BYTES)
        .read_to_end(&mut out)
        .map_err(|e| format!("{name}: {e}"))?;
    Ok(out)
}

fn read_xml(zip: &mut Zip, name: &str) -> Result<String, String> {
    let bytes = read_entry(zip, name)?;
    String::from_utf8(bytes).map_err(|e| format!("{name}: {e}"))
}

fn xml_text(xml: &str, text: &[&str], breaks: &[&str], tabs: &[&str]) -> Result<String, String> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| e.to_string())?;
    let mut out = String::new();
    walk(doc.root(), text, breaks, tabs, &mut out);
    Ok(out.trim().to_owned())
}

fn walk(node: roxmltree::Node, text: &[&str], breaks: &[&str], tabs: &[&str], out: &mut String) {
    let name = node.tag_name().name();
    if node.is_element() && text.contains(&name) {
        out.push_str(node.text().unwrap_or_default());
    }
    if node.is_element() && tabs.contains(&name) {
        out.push('\t');
    }
    for child in node.children() {
        walk(child, text, breaks, tabs, out);
    }
    if node.is_element() && breaks.contains(&name) {
        out.push('\n');
    }
}

fn docx_text(zip: &mut Zip) -> Result<String, String> {
    let xml = read_xml(zip, "word/document.xml")?;
    xml_text(&xml, &["t"], &["p", "br"], &["tab"])
}

fn number_in(name: &str, prefix: &str) -> Option<u32> {
    name.strip_prefix(prefix)?
        .strip_suffix(".xml")?
        .parse()
        .ok()
}

fn pptx_text(zip: &mut Zip, names: &[String]) -> Result<String, String> {
    let mut slides: Vec<(u32, &String)> = names
        .iter()
        .filter_map(|n| number_in(n, "ppt/slides/slide").map(|k| (k, n)))
        .collect();
    slides.sort();
    let mut out = String::new();
    for (k, name) in slides {
        let xml = read_xml(zip, name)?;
        out.push_str(&format!("## スライド {k}\n"));
        out.push_str(&xml_text(&xml, &["t"], &["p"], &[])?);
        out.push_str("\n\n");
    }
    Ok(out.trim().to_owned())
}

fn xlsx_text(zip: &mut Zip, names: &[String]) -> Result<String, String> {
    let shared: Vec<String> = if names.iter().any(|n| n == "xl/sharedStrings.xml") {
        let xml = read_xml(zip, "xl/sharedStrings.xml")?;
        let doc = roxmltree::Document::parse(&xml).map_err(|e| e.to_string())?;
        doc.root_element()
            .children()
            .filter(|n| n.has_tag_name("si") || n.tag_name().name() == "si")
            .map(|si| {
                si.descendants()
                    .filter(|n| n.tag_name().name() == "t")
                    .filter_map(|n| n.text())
                    .collect()
            })
            .collect()
    } else {
        Vec::new()
    };
    let workbook = read_xml(zip, "xl/workbook.xml")?;
    let workbook = roxmltree::Document::parse(&workbook).map_err(|e| e.to_string())?;
    let titles: Vec<String> = workbook
        .descendants()
        .filter(|n| n.tag_name().name() == "sheet")
        .map(|n| n.attribute("name").unwrap_or_default().to_owned())
        .collect();
    let mut sheets: Vec<(u32, &String)> = names
        .iter()
        .filter_map(|n| number_in(n, "xl/worksheets/sheet").map(|k| (k, n)))
        .collect();
    sheets.sort();
    let mut out = String::new();
    for (ix, (k, name)) in sheets.into_iter().enumerate() {
        let xml = read_xml(zip, name)?;
        let doc = roxmltree::Document::parse(&xml).map_err(|e| e.to_string())?;
        let title = titles
            .get(ix)
            .cloned()
            .unwrap_or_else(|| format!("シート {k}"));
        out.push_str(&format!("## {title}\n"));
        for row in doc.descendants().filter(|n| n.tag_name().name() == "row") {
            let cells: Vec<String> = row
                .children()
                .filter(|n| n.tag_name().name() == "c")
                .map(|c| {
                    let value = c
                        .children()
                        .find(|n| n.tag_name().name() == "v")
                        .and_then(|v| v.text())
                        .unwrap_or_default();
                    match c.attribute("t") {
                        Some("s") => value
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| shared.get(i).cloned())
                            .unwrap_or_default(),
                        Some("inlineStr") => c
                            .descendants()
                            .filter(|n| n.tag_name().name() == "t")
                            .filter_map(|n| n.text())
                            .collect(),
                        _ => value.to_owned(),
                    }
                })
                .collect();
            if cells.iter().any(|c| !c.is_empty()) {
                out.push_str(&cells.join("\t"));
                out.push('\n');
            }
        }
        out.push('\n');
    }
    Ok(out.trim().to_owned())
}

fn odf_text(zip: &mut Zip) -> Result<String, String> {
    let xml = read_xml(zip, "content.xml")?;
    let doc = roxmltree::Document::parse(&xml).map_err(|e| e.to_string())?;
    let mut out = String::new();
    odf_walk(doc.root(), &mut out);
    Ok(out.trim().to_owned())
}

fn odf_walk(node: roxmltree::Node, out: &mut String) {
    if node.is_text() {
        out.push_str(node.text().unwrap_or_default());
        return;
    }
    let name = node.tag_name().name();
    match name {
        "tab" => out.push('\t'),
        "s" => out.push(' '),
        "line-break" => out.push('\n'),
        _ => {}
    }
    for child in node.children() {
        odf_walk(child, out);
    }
    match name {
        "p" | "h" => {
            let in_cell = node
                .ancestors()
                .skip(1)
                .any(|a| a.tag_name().name() == "table-cell");
            if !in_cell {
                out.push('\n');
            }
        }
        "table-cell" => out.push('\t'),
        "table-row" => {
            if out.ends_with('\t') {
                out.pop();
            }
            out.push('\n');
        }
        _ => {}
    }
}

#[derive(Debug, Clone)]
pub struct Shelf {
    pub dir: PathBuf,
}

impl Shelf {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn folder(&self, hash: &str) -> PathBuf {
        self.dir.join(&hash[..hash.len().min(16)])
    }

    pub fn put(&self, name: &str, bytes: Vec<u8>) -> Result<FilePart, String> {
        let size = bytes.len() as u64;
        let name = malakt_core::attachment::clean_name(name);
        let prepared = prepare(&name, bytes)?;
        let hash = malakt_core::attachment::hash_of(&prepared.bytes);
        let name = match prepared.mime.as_str() {
            "image/jpeg" if !matches!(ext_of(&name).as_str(), "jpg" | "jpeg") => {
                format!("{}.jpg", stem(&name))
            }
            "image/png" if ext_of(&name) != "png" => format!("{}.png", stem(&name)),
            _ => name,
        };
        let folder = self.folder(&hash);
        let path = folder.join(&name);
        if !path.exists() {
            std::fs::create_dir_all(&folder)
                .and_then(|()| std::fs::write(&path, &prepared.bytes))
                .map_err(|e| {
                    say!(
                        "{path} に保存できませんでした: {e}",
                        path = path.display(),
                        e
                    )
                })?;
        }
        Ok(part_of(name, size, hash, path, prepared))
    }

    pub fn put_path(&self, path: &Path) -> Result<FilePart, String> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".into());
        let meta = std::fs::metadata(path)
            .map_err(|e| say!("「{name}」を読めませんでした: {e}", name, e))?;
        if meta.is_dir() {
            return Err(say!("「{name}」はフォルダなので添えられません", name));
        }
        if meta.len() <= MAX_COPY_BYTES {
            let bytes = std::fs::read(path)
                .map_err(|e| say!("「{name}」を読めませんでした: {e}", name, e))?;
            return self
                .put(&name, bytes)
                .map_err(|e| say!("「{name}」を添えられませんでした: {e}", name, e));
        }
        let mut head = vec![0; 16];
        let n = std::fs::File::open(path)
            .and_then(|mut f| f.read(&mut head))
            .map_err(|e| say!("「{name}」を読めませんでした: {e}", name, e))?;
        head.truncate(n);
        let mime = image_mime(&head)
            .or_else(|| heif_mime(&head))
            .or_else(|| head.starts_with(b"%PDF-").then_some("application/pdf"))
            .unwrap_or_else(|| mime_of(&name));
        Ok(FilePart {
            name,
            mime: mime.into(),
            kind: Kind::Other,
            size: meta.len(),
            hash: String::new(),
            path: path.to_path_buf(),
            data: None,
            text: None,
            note: Some(format!(
                "{} MB を超えるので、中身は元の場所のまま渡しています",
                MAX_COPY_BYTES / 1024 / 1024
            )),
        })
    }

    pub fn view(&self, path: &Path, pages: Option<&str>) -> Result<String, String> {
        let part = self.put_path(path)?;
        if part.mime == "application/pdf" {
            return self.view_pdf(part, pages);
        }
        if pages.is_some() {
            return Err(say!("pages は PDF でだけ指定できます").into());
        }
        if !(part.is_image() && part.data.is_some() || part.is_av()) {
            return Err(say!(
                "「{name}」は開けません。開けるのは画像・PDF・動画・音声です",
                name = part.name
            ));
        }
        Ok(part.to_json().to_string())
    }

    pub fn view_bytes(&self, name: &str, bytes: Vec<u8>) -> Result<String, String> {
        Ok(self.put(name, bytes)?.to_json().to_string())
    }

    fn view_pdf(&self, part: FilePart, pages: Option<&str>) -> Result<String, String> {
        if pages.is_none() && part.data.is_some() {
            return Ok(part.to_json().to_string());
        }
        let bytes = std::fs::read(&part.path)
            .map_err(|e| say!("「{name}」を読めませんでした: {e}", name = part.name, e))?;
        let read = crate::pdf::read_pages(&part.name, bytes, self, pages, Default::default())?;
        let mut files = Vec::new();
        if !read.text.is_empty() {
            let name = format!("{}-{}.txt", stem(&part.name), pages.unwrap_or("text"));
            files.push(self.put(&name, read.text.into_bytes())?.to_json());
        }
        files.extend(read.pages.iter().map(FilePart::to_json));
        if files.is_empty() {
            return Err(say!(
                "「{name}」の PDF を読めませんでした",
                name = part.name
            ));
        }
        Ok(json!({ "files": files, "note": read.note }).to_string())
    }

    pub fn viewed(&self, output: &str) -> Vec<FilePart> {
        let Ok(output) = serde_json::from_str::<Value>(output) else {
            return Vec::new();
        };
        let files = output["files"].as_array().cloned();
        files
            .unwrap_or_else(|| vec![output])
            .iter()
            .map(|file| self.load(file))
            .filter(|p| p.data.is_some() || p.text.is_some() || p.is_av())
            .collect()
    }

    pub fn load(&self, v: &Value) -> FilePart {
        let text = |key: &str| v[key].as_str().unwrap_or_default().to_owned();
        let name = text("name");
        let hash = text("hash");
        let mut path = PathBuf::from(text("path"));
        if let Some(file) = path
            .file_name()
            .filter(|_| !hash.is_empty() && !path.is_file())
        {
            let kept = self.dir.join(&hash[..hash.len().min(16)]).join(file);
            if kept.is_file() {
                path = kept;
            }
        }
        let mut part = FilePart {
            name: name.clone(),
            mime: text("mime"),
            kind: Kind::parse(&text("kind")),
            size: v["size"].as_u64().unwrap_or(0),
            hash: hash.clone(),
            path: path.clone(),
            data: None,
            text: None,
            note: None,
        };
        if hash.is_empty() {
            if !path.exists() {
                part.note = Some("元の場所にファイルがなくなっています".into());
            }
            return part;
        }
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) => {
                part.kind = Kind::Other;
                part.note = Some(format!("{} を読めませんでした: {e}", path.display()));
                return part;
            }
        };
        match prepare(&name, bytes) {
            Ok(prepared) => {
                let size = part.size;
                part_of(name, size, hash, path, prepared)
            }
            Err(error) => {
                part.kind = Kind::Other;
                part.note = Some(error);
                part
            }
        }
    }
}

fn stem(name: &str) -> &str {
    name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name)
}

fn part_of(name: String, size: u64, hash: String, path: PathBuf, prepared: Prepared) -> FilePart {
    let data = matches!(prepared.kind, Kind::Image | Kind::Pdf).then(|| Arc::new(prepared.bytes));
    FilePart {
        name,
        mime: prepared.mime,
        kind: prepared.kind,
        size,
        hash,
        path,
        data,
        text: prepared.text.map(Arc::from),
        note: prepared.note,
    }
}

pub fn size_label(size: u64) -> String {
    const K: f64 = 1024.;
    let s = size as f64;
    if s < K {
        format!("{size} B")
    } else if s < K * K {
        format!("{:.1} KB", s / K)
    } else if s < K * K * K {
        format!("{:.1} MB", s / K / K)
    } else {
        format!("{:.1} GB", s / K / K / K)
    }
}

pub fn inline_flags<'a>(groups: impl DoubleEndedIterator<Item = &'a [FilePart]>) -> Vec<Vec<bool>> {
    inline_flags_where(groups, |_| true)
}

pub fn inline_flags_where<'a>(
    groups: impl DoubleEndedIterator<Item = &'a [FilePart]>,
    allow: impl Fn(&FilePart) -> bool,
) -> Vec<Vec<bool>> {
    let mut out: Vec<Vec<bool>> = Vec::new();
    let (mut bytes, mut parts) = (0usize, 0usize);
    for group in groups.rev() {
        let mut flags = vec![false; group.len()];
        for (ix, part) in group.iter().enumerate().rev() {
            let Some(data) = part.data.as_ref().filter(|_| allow(part)) else {
                continue;
            };
            if parts < MAX_INLINE_PARTS && bytes + data.len() <= MAX_INLINE_BYTES {
                bytes += data.len();
                parts += 1;
                flags[ix] = true;
            }
        }
        out.push(flags);
    }
    out.reverse();
    out
}

pub fn describe(parts: &[FilePart], inline: &[bool], text_below: bool) -> String {
    let mut out = String::from("[添えたファイル]\n");
    for (ix, part) in parts.iter().enumerate() {
        let sent = inline.get(ix).copied().unwrap_or(false);
        let how = match part.kind {
            Kind::Image if sent => "画像として添付しています",
            Kind::Pdf if sent => "PDF として添付しています",
            Kind::Pdf if part.text.is_some() => {
                "PDF から取り出した文字を下に続けています"
            }
            Kind::Image | Kind::Pdf => {
                "中身はこのリクエストに入っていません。要るときはパスのファイルを読んでください"
            }
            Kind::Text if text_below => "文字にした中身を下に続けています",
            Kind::Text => "文字にした中身を文書として添付しています",
            Kind::Other if sent => "中身を添付しています",
            Kind::Other if part.text.is_some() => "抜き出したコマを画像として続けて渡しています",
            Kind::Other => {
                "この形式は直接は渡せません。中身が要るときは、シェルのコマンド（変換や文字起こしのツールなど）でパスのファイルを読んでください"
            }
        };
        out.push_str(&format!(
            "- 「{}」（{}、{}）: {how}。パス: {}\n",
            part.name,
            part.mime,
            size_label(part.size),
            part.path.display()
        ));
        if let Some(note) = &part.note {
            out.push_str(&format!("  補足: {note}\n"));
        }
    }
    if text_below {
        for part in parts.iter().filter(|p| p.text.is_some()) {
            out.push_str(&format!(
                "\n[「{}」の中身]\n{}\n",
                part.name,
                part.text.as_deref().unwrap_or_default()
            ));
        }
    }
    out
}

const AS_IMAGE: &str = "）: 画像として添付しています。パス: ";
const UNSEEN: &str = "）: このモデルは画像を受け付けないので、画像は見えていません。パス: ";

#[derive(Debug, Clone, PartialEq)]
pub struct SentImage {
    pub path: PathBuf,
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

pub fn sent_images(text: &str) -> Vec<SentImage> {
    let mut sent: Vec<SentImage> = Vec::new();
    for line in text.lines().filter(|line| line.starts_with("- 「")) {
        let Some((_, path)) = line.split_once(AS_IMAGE) else {
            continue;
        };
        let path = from_wsl(path, cfg!(windows));
        if sent.len() >= MAX_INLINE_PARTS || sent.iter().any(|image| image.path == path) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Some(mime) = image_mime(&bytes) else {
            continue;
        };
        let hash = malakt_core::attachment::hash_of(&bytes);
        let kept = path.parent().and_then(Path::file_name);
        if kept.is_some_and(|folder| folder.to_str() == hash.get(..16)) {
            sent.push(SentImage { path, mime, bytes });
        }
    }
    sent
}

pub fn without_sent_images(text: &str) -> String {
    text.replace(AS_IMAGE, UNSEEN)
}

pub fn refuses_images(error: &str) -> bool {
    error.to_lowercase().contains("support image")
        || crate::local::lacking(error) == Some(crate::local::Lack::Images)
}

pub fn from_wsl(path: &str, windows: bool) -> PathBuf {
    if let Some(rest) = path.strip_prefix("/mnt/").filter(|_| windows) {
        let (letter, inside) = rest.split_once('/').unwrap_or((rest, ""));
        if letter.len() == 1 {
            return PathBuf::from(format!("{letter}:\\{}", inside.replace('/', "\\")));
        }
    }
    PathBuf::from(path)
}

pub struct Message<'a> {
    pub files: &'a [FilePart],
    pub inline: &'a [bool],
    pub text: &'a str,
}

pub fn user_text(message: &Message, text_below: bool) -> String {
    if message.files.is_empty() {
        return message.text.to_owned();
    }
    let note = describe(message.files, message.inline, text_below);
    format!("{note}\n{}", message.text)
}

pub fn messages_user(message: &Message) -> Value {
    let mut blocks = Vec::new();
    for (part, &inline) in message.files.iter().zip(message.inline) {
        match (part.kind, &part.data, &part.text) {
            (Kind::Image, Some(data), _) if inline => blocks.push(json!({
                "type": "image",
                "source": {"type": "base64", "media_type": part.mime, "data": base64(data)},
            })),
            (Kind::Pdf, Some(data), _) if inline => blocks.push(json!({
                "type": "document",
                "source": {"type": "base64", "media_type": "application/pdf", "data": base64(data)},
                "title": part.name,
            })),
            (Kind::Text | Kind::Pdf, _, Some(text)) => blocks.push(json!({
                "type": "document",
                "source": {"type": "text", "media_type": "text/plain", "data": &**text},
                "title": part.name,
            })),
            _ => {}
        }
    }
    blocks.push(json!({"type": "text", "text": user_text(message, false)}));
    Value::Array(blocks)
}

pub fn chat_user(message: &Message) -> Value {
    if message.files.is_empty() {
        return Value::String(message.text.to_owned());
    }
    let mut parts = vec![json!({"type": "text", "text": user_text(message, true)})];
    for (part, &inline) in message.files.iter().zip(message.inline) {
        match (part.kind, &part.data) {
            (Kind::Image, Some(data)) if inline => parts.push(json!({
                "type": "image_url",
                "image_url": {"url": data_url(&part.mime, data)},
            })),
            (Kind::Other, Some(data)) if inline && part.mime.starts_with("video/") => {
                parts.push(json!({
                    "type": "video_url",
                    "video_url": {"url": data_url(&part.mime, data)},
                }))
            }
            (Kind::Other, Some(data)) if inline => parts.push(json!({
                "type": "input_audio",
                "input_audio": {
                    "data": base64(data),
                    "format": if part.mime == "audio/wav" { "wav" } else { "mp3" },
                },
            })),
            (Kind::Pdf, Some(data)) if inline => parts.push(json!({
                "type": "file",
                "file": {"filename": part.name, "file_data": data_url(&part.mime, data)},
            })),
            _ => {}
        }
    }
    Value::Array(parts)
}

pub fn responses_user(message: &Message) -> Value {
    if message.files.is_empty() {
        return Value::String(message.text.to_owned());
    }
    let mut parts = vec![json!({"type": "input_text", "text": user_text(message, true)})];
    for (part, &inline) in message.files.iter().zip(message.inline) {
        match (part.kind, &part.data) {
            (Kind::Image, Some(data)) if inline => parts.push(json!({
                "type": "input_image",
                "image_url": data_url(&part.mime, data),
            })),
            (Kind::Pdf, Some(data)) if inline => parts.push(json!({
                "type": "input_file",
                "filename": part.name,
                "file_data": data_url(&part.mime, data),
            })),
            _ => {}
        }
    }
    Value::Array(parts)
}

pub fn gemini_user(message: &Message) -> Vec<Value> {
    let text = if message.files.is_empty() {
        message.text.to_owned()
    } else {
        user_text(message, true)
    };
    let mut parts = vec![json!({"text": text})];
    for (part, &inline) in message.files.iter().zip(message.inline) {
        match (part.kind, &part.data) {
            (Kind::Image | Kind::Pdf | Kind::Other, Some(data)) if inline => parts.push(json!({
                "inlineData": {"mimeType": part.mime, "data": base64(data)},
            })),
            _ => {}
        }
    }
    parts
}

pub fn base64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub fn data_url(mime: &str, data: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64(data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_of_images_is_known_in_each_wording() {
        for said in [
            "q7xk2mvp does not support image input",
            "image input is not supported",
            "This model does not support vision",
        ] {
            assert!(refuses_images(said), "{said}");
        }
        assert!(!refuses_images("tool use is not supported"));
    }

    #[test]
    fn a_wsl_path_is_read_from_its_windows_drive() {
        assert_eq!(
            from_wsl("/mnt/c/q7 k/h4nd.png", true),
            PathBuf::from(r"c:\q7 k\h4nd.png")
        );
        assert_eq!(
            from_wsl("/mnt/c/h4nd.png", false),
            PathBuf::from("/mnt/c/h4nd.png")
        );
        assert_eq!(from_wsl("/mnt/q7xk", true), PathBuf::from("/mnt/q7xk"));
    }

    #[test]
    fn a_pdf_is_viewed_by_the_pages_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("h4nd.pdf");
        std::fs::write(&source, crate::pdf::sample::pdf(12)).unwrap();
        let shelf = Shelf::new(dir.path().join("shelf"));
        let whole = shelf.viewed(&shelf.view(&source, None).unwrap());
        assert_eq!(whole.len(), 1);
        let asked = shelf.viewed(&shelf.view(&source, Some("11-12")).unwrap());
        let names: Vec<&str> = asked.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["h4nd-11-12.txt", "h4nd-p11.jpg", "h4nd-p12.jpg"]);
        assert!(shelf.view(&source, Some("13")).is_err());
    }

    fn png(width: u32, height: u32, alpha: bool) -> Vec<u8> {
        let picture = if alpha {
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
                width,
                height,
                image::Rgba([10, 20, 30, 128]),
            ))
        } else {
            image::DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |x, y| {
                image::Rgb([(x % 256) as u8, (y % 256) as u8, ((x * y) % 256) as u8])
            }))
        };
        let mut out = Vec::new();
        picture
            .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut out);
        for (name, body) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut zip, body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        out.into_inner()
    }

    #[test]
    fn only_images_kept_on_the_shelf_are_sent_along_with_a_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(dir.path().join("shelf"));
        let image = shelf.put("q7xk2mvp.png", png(4, 4, false)).unwrap();
        let loose = dir.path().join("y9fz3wqd.png");
        std::fs::write(&loose, png(4, 4, false)).unwrap();
        let mut outside = image.clone();
        outside.path = loose;
        let parts = [image.clone(), outside];
        let text = describe(&parts, &[true, true], true);
        let sent = sent_images(&text);
        assert_eq!(sent.len(), 1);
        assert_eq!((&sent[0].path, sent[0].mime), (&image.path, "image/png"));
        assert_eq!(sent_images(&without_sent_images(&text)), []);
        assert_eq!(sent_images(&describe(&parts, &[false, false], true)), []);
    }

    #[test]
    fn small_images_pass_through_unchanged() {
        let bytes = png(10, 10, false);
        let prepared = prepare("a.png", bytes.clone()).unwrap();
        assert_eq!(prepared.kind, Kind::Image);
        assert_eq!(prepared.mime, "image/png");
        assert_eq!(prepared.bytes, bytes);
        assert_eq!(prepared.note, None);
    }

    #[test]
    fn the_kind_comes_from_the_content_not_the_name() {
        let prepared = prepare("写真.txt", png(4, 4, false)).unwrap();
        assert_eq!(prepared.kind, Kind::Image);
        let prepared = prepare("memo.png", "かりは何だ".as_bytes().to_vec()).unwrap();
        assert_eq!(prepared.kind, Kind::Text);
        assert_eq!(prepared.text.as_deref(), Some("かりは何だ"));
    }

    #[test]
    fn large_images_are_shrunk_to_the_long_edge() {
        let prepared = prepare("big.png", png(3000, 100, false)).unwrap();
        assert_eq!(prepared.kind, Kind::Image);
        let (w, h) = image::ImageReader::new(Cursor::new(&prepared.bytes))
            .with_guessed_format()
            .unwrap()
            .into_dimensions()
            .unwrap();
        assert_eq!(w, IMAGE_EDGE);
        assert!(h < 100);
        assert!(prepared.note.unwrap().contains("3000×100 "));
    }

    #[test]
    fn other_image_formats_become_png_or_jpeg() {
        let mut bmp = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::new(8, 8))
            .write_to(&mut Cursor::new(&mut bmp), image::ImageFormat::Bmp)
            .unwrap();
        let prepared = prepare("a.bmp", bmp).unwrap();
        assert_eq!(prepared.kind, Kind::Image);
        assert_eq!(prepared.mime, "image/jpeg");
        let mut tiff = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::new(8, 8))
            .write_to(&mut Cursor::new(&mut tiff), image::ImageFormat::Tiff)
            .unwrap();
        let prepared = prepare("a.tiff", tiff).unwrap();
        assert_eq!(prepared.mime, "image/png");
    }

    #[test]
    fn broken_images_are_an_error() {
        let mut bytes = png(10, 10, false);
        bytes.truncate(30);
        let error = prepare("a.png", bytes).unwrap_err();
        assert!(error.starts_with(&unreadable_image("")), "{error}");
    }

    #[test]
    fn pdfs_are_kept_as_pdf() {
        let prepared = prepare("x.bin", b"%PDF-1.7\n...".to_vec()).unwrap();
        assert_eq!(prepared.kind, Kind::Pdf);
        assert_eq!(prepared.mime, "application/pdf");
    }

    #[test]
    fn japanese_text_in_shift_jis_is_read() {
        let (bytes, _, _) = encoding_rs::SHIFT_JIS.encode("つかぬ何でも薄\n合計 1,200 深");
        let prepared = prepare("いう.csv", bytes.into_owned()).unwrap();
        assert_eq!(prepared.kind, Kind::Text);
        assert_eq!(prepared.mime, "text/csv");
        assert_eq!(
            prepared.text.as_deref(),
            Some("つかぬ何でも薄\n合計 1,200 深")
        );
    }

    #[test]
    fn long_text_is_clipped_with_a_note() {
        let text = "あ".repeat(MAX_TEXT_CHARS + 10);
        let prepared = prepare("a.txt", text.into_bytes()).unwrap();
        assert_eq!(prepared.text.unwrap().chars().count(), MAX_TEXT_CHARS);
        assert!(prepared.note.unwrap().contains("先頭の"));
    }

    #[test]
    fn binary_files_are_other() {
        let prepared = prepare("song.mp3", vec![0xFF, 0xFB, 0x90, 0, 0, 1, 2, 3]).unwrap();
        assert_eq!(prepared.kind, Kind::Other);
        assert_eq!(prepared.mime, "audio/mpeg");
        let heic = [&[0u8, 0, 0, 24][..], b"ftypheic", &[0; 8]].concat();
        let prepared = prepare("IMG_1.HEIC", heic).unwrap();
        assert_eq!(prepared.kind, Kind::Other);
        assert_eq!(prepared.mime, "image/heic");
    }

    #[test]
    fn word_documents_become_text() {
        let docx = zip_of(&[
            ("[Content_Types].xml", "<Types/>"),
            (
                "word/document.xml",
                r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
                <w:p><w:r><w:t>うのは</w:t></w:r></w:p>
                <w:p><w:r><w:t>当が:</w:t><w:tab/><w:t>かったから別</w:t></w:r></w:p>
                </w:body></w:document>"#,
            ),
        ]);
        let prepared = prepare("感じ.docx", docx).unwrap();
        assert_eq!(prepared.kind, Kind::Text);
        assert_eq!(
            prepared.text.as_deref(),
            Some("うのは\n当が:\tかったから別")
        );
    }

    #[test]
    fn spreadsheets_become_tab_separated_text() {
        let xlsx = zip_of(&[
            (
                "xl/workbook.xml",
                r#"<workbook><sheets><sheet name="どこ" sheetId="1"/></sheets></workbook>"#,
            ),
            (
                "xl/sharedStrings.xml",
                r#"<sst><si><t>たた</t></si><si><t>生と</t></si><si><r><t>決</t></r><r><t>輩は</t></r></si></sst>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet><sheetData>
                <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row>
                <row r="2"><c r="A2" t="s"><v>2</v></c><c r="B2"><v>1200</v></c></row>
                </sheetData></worksheet>"#,
            ),
        ]);
        let prepared = prepare("どこ.xlsx", xlsx).unwrap();
        assert_eq!(prepared.kind, Kind::Text);
        assert_eq!(
            prepared.text.as_deref(),
            Some("## どこ\nたた\t生と\n決輩は\t1200")
        );
    }

    #[test]
    fn slides_become_text_in_order() {
        let slide = |t: &str| {
            format!(
                r#"<p:sld xmlns:a="a" xmlns:p="p"><a:p><a:r><a:t>{t}</a:t></a:r></a:p></p:sld>"#
            )
        };
        let (s1, s2, s10) = (slide("れて"), slide("て煮"), slide("まとめ"));
        let pptx = zip_of(&[
            ("ppt/slides/slide10.xml", &s10),
            ("ppt/slides/slide2.xml", &s2),
            ("ppt/slides/slide1.xml", &s1),
        ]);
        let prepared = prepare("であ.pptx", pptx).unwrap();
        assert_eq!(
            prepared.text.as_deref(),
            Some("## スライド 1\nれて\n\n## スライド 2\nて煮\n\n## スライド 10\nまとめ")
        );
    }

    #[test]
    fn other_zips_list_their_files() {
        let prepared = prepare("a.zip", zip_of(&[("a/b.txt", "x"), ("c.png", "y")])).unwrap();
        assert_eq!(prepared.kind, Kind::Other);
        assert!(prepared.note.unwrap().contains("- a/b.txt\n- c.png"));
    }

    #[test]
    fn the_shelf_keeps_one_copy_of_each_file() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(dir.path());
        let a = shelf.put("a.txt", b"one".to_vec()).unwrap();
        let again = shelf.put("a.txt", b"one".to_vec()).unwrap();
        assert_eq!(a.path, again.path);
        assert_eq!(std::fs::read(&a.path).unwrap(), b"one");
        let b = shelf.put("b.txt", b"two".to_vec()).unwrap();
        assert_eq!(shelf.load(&a.to_json()).text.as_deref(), Some("one"));
        assert_eq!(shelf.load(&b.to_json()).text.as_deref(), Some("two"));
        assert!(a.path.exists());
        assert!(b.path.exists());
    }

    #[test]
    fn big_files_are_not_copied() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(dir.path().join("shelf"));
        let big = dir.path().join("movie.mp4");
        let file = std::fs::File::create(&big).unwrap();
        file.set_len(MAX_COPY_BYTES + 1).unwrap();
        let part = shelf.put_path(&big).unwrap();
        assert_eq!(part.path, big);
        assert_eq!(part.mime, "video/mp4");
        assert!(part.hash.is_empty());
        assert!(!dir.path().join("shelf").exists());
    }

    #[test]
    fn only_the_newest_media_fits_in_one_request() {
        let part = |n: usize| FilePart {
            name: "a.png".into(),
            mime: "image/png".into(),
            kind: Kind::Image,
            size: n as u64,
            hash: "h".into(),
            path: PathBuf::from("a.png"),
            data: Some(Arc::new(vec![0; n])),
            text: None,
            note: None,
        };
        let old = vec![part(MAX_INLINE_BYTES / 2 + 1)];
        let new = vec![part(MAX_INLINE_BYTES / 2), part(1)];
        let flags = inline_flags([old.as_slice(), new.as_slice()].into_iter());
        assert_eq!(flags, vec![vec![false], vec![true, true]]);
        let text = describe(&old, &flags[0], false);
        assert!(text.contains("このリクエストに入っていません"), "{text}");
    }

    fn encoded(format: image::ImageFormat) -> Vec<u8> {
        let mut out = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::new(6, 6))
            .write_to(&mut Cursor::new(&mut out), format)
            .unwrap();
        out
    }

    #[test]
    fn kinds_are_saved_by_name() {
        for kind in [Kind::Image, Kind::Pdf, Kind::Text, Kind::Other] {
            assert_eq!(Kind::parse(kind.as_str()), kind);
        }
        assert_eq!(
            [Kind::Image, Kind::Pdf, Kind::Text, Kind::Other].map(Kind::as_str),
            ["image", "pdf", "text", "other"]
        );
    }

    #[test]
    fn every_known_extension_has_its_type() {
        let rows = [
            ("a.png", "image/png"),
            ("a.JPG", "image/jpeg"),
            ("a.jpeg", "image/jpeg"),
            ("a.gif", "image/gif"),
            ("a.webp", "image/webp"),
            ("a.bmp", "image/bmp"),
            ("a.tif", "image/tiff"),
            ("a.tiff", "image/tiff"),
            ("a.ico", "image/x-icon"),
            ("a.heic", "image/heic"),
            ("a.heif", "image/heic"),
            ("a.avif", "image/avif"),
            ("a.svg", "image/svg+xml"),
            ("a.pdf", "application/pdf"),
            ("a.mp3", "audio/mpeg"),
            ("a.wav", "audio/wav"),
            ("a.m4a", "audio/mp4"),
            ("a.aac", "audio/aac"),
            ("a.flac", "audio/flac"),
            ("a.ogg", "audio/ogg"),
            ("a.oga", "audio/ogg"),
            ("a.opus", "audio/opus"),
            ("a.mp4", "video/mp4"),
            ("a.m4v", "video/mp4"),
            ("a.mov", "video/quicktime"),
            ("a.webm", "video/webm"),
            ("a.mkv", "video/x-matroska"),
            ("a.avi", "video/x-msvideo"),
            ("a.zip", "application/zip"),
            ("a.gz", "application/gzip"),
            ("a.tgz", "application/gzip"),
            ("a.7z", "application/x-7z-compressed"),
            ("a.rar", "application/vnd.rar"),
            ("a.doc", "application/msword"),
            ("a.xls", "application/vnd.ms-excel"),
            ("a.ppt", "application/vnd.ms-powerpoint"),
            (
                "a.docx",
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            ),
            (
                "a.xlsx",
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            ),
            (
                "a.pptx",
                "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            ),
            ("a.odt", "application/vnd.oasis.opendocument.text"),
            ("a.ods", "application/vnd.oasis.opendocument.spreadsheet"),
            ("a.odp", "application/vnd.oasis.opendocument.presentation"),
            ("a.rtf", "application/rtf"),
            ("a.csv", "text/csv"),
            ("a.md", "text/markdown"),
            ("a.markdown", "text/markdown"),
            ("a.html", "text/html"),
            ("a.htm", "text/html"),
            ("a.json", "application/json"),
            ("a.xml", "application/xml"),
            ("a.txt", "text/plain"),
            ("a.log", "text/plain"),
            ("a", "application/octet-stream"),
            ("a.q7xk", "application/octet-stream"),
        ];
        for (name, mime) in rows {
            assert_eq!(mime_of(name), mime, "{name}");
        }
    }

    #[test]
    fn jpeg_and_gif_pictures_pass_through_and_icons_become_png_or_jpeg() {
        for (format, mime) in [
            (image::ImageFormat::Jpeg, "image/jpeg"),
            (image::ImageFormat::Gif, "image/gif"),
        ] {
            let bytes = encoded(format);
            let prepared = prepare("a.bin", bytes.clone()).unwrap();
            assert_eq!((prepared.kind, prepared.mime.as_str()), (Kind::Image, mime));
            assert_eq!(prepared.bytes, bytes);
        }
        let mut ico = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::new(6, 6))
            .write_to(&mut Cursor::new(&mut ico), image::ImageFormat::Ico)
            .unwrap();
        let icon = prepare("a.ico", ico).unwrap();
        assert_eq!(icon.kind, Kind::Image);
        assert!(["image/png", "image/jpeg"].contains(&icon.mime.as_str()));
    }

    #[test]
    fn avif_pictures_are_kept_as_they_are() {
        let avif = [&[0u8, 0, 0, 24][..], b"ftypavif", &[0; 8]].concat();
        let prepared = prepare("a.avif", avif).unwrap();
        assert_eq!(
            (prepared.kind, prepared.mime.as_str()),
            (Kind::Other, "image/avif")
        );
    }

    #[test]
    fn text_with_a_byte_order_mark_is_read() {
        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend("ニャーニャ".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(decode_text(&utf16).as_deref(), Some("ニャーニャ"));
        let mut utf8 = vec![0xEF, 0xBB, 0xBF];
        utf8.extend("それは".as_bytes());
        assert_eq!(decode_text(&utf8).as_deref(), Some("それは"));
        let (euc, _, _) = encoding_rs::EUC_JP.encode("吾輩は猫である");
        assert_eq!(decode_text(&euc).as_deref(), Some("吾輩は猫である"));
    }

    #[test]
    fn text_files_keep_their_text_type() {
        for (name, mime) in [
            ("a.json", "application/json"),
            ("a.svg", "image/svg+xml"),
            ("a.md", "text/markdown"),
            ("a.bin", "text/plain"),
        ] {
            let prepared = prepare(name, b"{}".to_vec()).unwrap();
            assert_eq!(
                (prepared.kind, prepared.mime.as_str()),
                (Kind::Text, mime),
                "{name}"
            );
        }
    }

    fn odf(mime: &str, body: &str) -> Vec<u8> {
        let content = format!(
            r#"<office:document-content xmlns:office="o" xmlns:text="t" xmlns:table="b"><office:body>{body}</office:body></office:document-content>"#
        );
        zip_of(&[("mimetype", mime), ("content.xml", &content)])
    }

    #[test]
    fn open_document_text_becomes_text() {
        let odt = odf(
            "application/vnd.oasis.opendocument.text",
            r#"<text:h>る名前は</text:h><text:p>から別<text:s/>を<text:tab/>々を捕<text:line-break/>時ばか</text:p>"#,
        );
        let prepared = prepare("a.odt", odt).unwrap();
        assert_eq!(prepared.kind, Kind::Text);
        assert_eq!(prepared.mime, "application/vnd.oasis.opendocument.text");
        assert_eq!(
            prepared.text.as_deref(),
            Some("る名前は\nから別 を\t々を捕\n時ばか")
        );
    }

    #[test]
    fn open_document_spreadsheets_become_tab_separated_rows() {
        let ods = odf(
            "application/vnd.oasis.opendocument.spreadsheet",
            r#"<table:table><table:table-row><table:table-cell><text:p>で一番</text:p></table:table-cell><table:table-cell><text:p>中で一番獰</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><text:p>えて</text:p></table:table-cell></table:table-row></table:table>"#,
        );
        let prepared = prepare("a.ods", ods).unwrap();
        assert_eq!(
            prepared.mime,
            "application/vnd.oasis.opendocument.spreadsheet"
        );
        assert_eq!(prepared.text.as_deref(), Some("で一番\t中で一番獰\nえて"));
        let odp = odf(
            "application/vnd.oasis.opendocument.presentation",
            "<text:p>所でニャ</text:p>",
        );
        let prepared = prepare("a.odp", odp).unwrap();
        assert_eq!(
            prepared.mime,
            "application/vnd.oasis.opendocument.presentation"
        );
        assert_eq!(prepared.text.as_deref(), Some("所でニャ"));
    }

    #[test]
    fn spreadsheet_cells_with_inline_text_and_sheets_without_names_are_read() {
        let xlsx = zip_of(&[
            ("xl/workbook.xml", "<workbook><sheets/></workbook>"),
            (
                "xl/worksheets/sheet3.xml",
                r#"<worksheet><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>もあと</t></is></c><c r="B1"><v>7</v></c></row></sheetData></worksheet>"#,
            ),
        ]);
        let prepared = prepare("a.xlsx", xlsx).unwrap();
        assert_eq!(prepared.text.as_deref(), Some("## シート 3\nもあと\t7"));
    }

    #[test]
    fn the_shelf_names_converted_pictures_by_their_new_type() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(dir.path());
        let mut bmp = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::new(8, 8))
            .write_to(&mut Cursor::new(&mut bmp), image::ImageFormat::Bmp)
            .unwrap();
        let part = shelf.put("v4ke.bmp", bmp.clone()).unwrap();
        assert_eq!(part.name, "v4ke.jpg");
        assert_eq!(part.mime, "image/jpeg");
        assert!(part.is_image());
        assert_eq!(part.size, bmp.len() as u64);
        assert!(part.path.ends_with("v4ke.jpg"));
        assert!(part.path.starts_with(dir.path()));
        let mut rgba = Vec::new();
        image::DynamicImage::ImageRgba8(image::RgbaImage::new(8, 8))
            .write_to(&mut Cursor::new(&mut rgba), image::ImageFormat::Tiff)
            .unwrap();
        assert_eq!(shelf.put("b2nw.tiff", rgba).unwrap().name, "b2nw.png");
        let text = shelf.put("c8hp.txt", b"t".to_vec()).unwrap();
        assert!(!text.is_image());
        assert_eq!(text.data, None);
        assert_eq!(text.text.as_deref(), Some("t"));
    }

    #[test]
    fn a_small_file_is_copied_onto_the_shelf_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(dir.path().join("shelf"));
        let source = dir.path().join("q3vd.txt");
        std::fs::write(&source, "ニャーニャ").unwrap();
        let part = shelf.put_path(&source).unwrap();
        assert_eq!(part.name, "q3vd.txt");
        assert_ne!(part.path, source);
        assert!(part.path.starts_with(dir.path().join("shelf")));
        assert_eq!(std::fs::read_to_string(&part.path).unwrap(), "ニャーニャ");
        let loaded = shelf.load(&part.to_json());
        assert_eq!(loaded.name, part.name);
        assert_eq!(loaded.kind, Kind::Text);
        assert_eq!(loaded.size, part.size);
        assert_eq!(loaded.text.as_deref(), Some("ニャーニャ"));
    }

    #[test]
    fn a_big_file_left_in_place_is_read_back_by_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let shelf = Shelf::new(dir.path().join("shelf"));
        let big = dir.path().join("y6tq.mp4");
        std::fs::File::create(&big)
            .unwrap()
            .set_len(MAX_COPY_BYTES + 1)
            .unwrap();
        let part = shelf.put_path(&big).unwrap();
        let loaded = shelf.load(&part.to_json());
        assert_eq!(loaded.path, big);
        assert_eq!(loaded.mime, "video/mp4");
        assert_eq!(loaded.size, MAX_COPY_BYTES + 1);
        assert_eq!(loaded.note, None);
    }

    #[test]
    fn sizes_are_shown_in_the_largest_whole_unit() {
        assert_eq!(size_label(512), "512 B");
        assert_eq!(size_label(1536), "1.5 KB");
        assert_eq!(size_label(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(size_label(3 * 1024 * 1024 * 1024), "3.0 GB");
    }

    #[test]
    fn the_description_says_how_each_file_was_sent() {
        let part = |name: &str, kind: Kind, text: Option<&str>, note: Option<&str>| FilePart {
            name: name.into(),
            mime: "m/t".into(),
            kind,
            size: 10,
            hash: "h".into(),
            path: PathBuf::from(name),
            data: None,
            text: text.map(Arc::from),
            note: note.map(str::to_owned),
        };
        let parts = [
            part("a.png", Kind::Image, None, None),
            part("b.pdf", Kind::Pdf, None, None),
            part("c.txt", Kind::Text, Some("は何という"), None),
            part("d.bin", Kind::Other, None, Some("でも薄暗いじめ")),
        ];
        let below = describe(&parts, &[true, true, false, false], true);
        assert_eq!(
            below,
            format!(
                "[添えたファイル]\n\
                 - 「a.png」（m/t、10 B）: 画像として添付しています。パス: {}\n\
                 - 「b.pdf」（m/t、10 B）: PDF として添付しています。パス: {}\n\
                 - 「c.txt」（m/t、10 B）: 文字にした中身を下に続けています。パス: {}\n\
                 - 「d.bin」（m/t、10 B）: この形式は直接は渡せません。中身が要るときは、シェルのコマンド（変換や文字起こしのツールなど）でパスのファイルを読んでください。パス: {}\n  補足: でも薄暗いじめ\n\
                 \n[「c.txt」の中身]\nは何という\n",
                PathBuf::from("a.png").display(),
                PathBuf::from("b.pdf").display(),
                PathBuf::from("c.txt").display(),
                PathBuf::from("d.bin").display(),
            )
        );
        let attached = describe(&parts[2..3], &[false], false);
        assert!(attached.contains("文字にした中身を文書として添付しています"));
        assert!(!attached.contains("は何という"));
    }

    #[test]
    fn data_urls_carry_the_type_and_base64() {
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(data_url("image/png", b"ab"), "data:image/png;base64,YWI=");
    }

    #[test]
    fn only_allowed_media_counts_toward_one_request() {
        let part = |name: &str| FilePart {
            name: name.into(),
            mime: "image/png".into(),
            kind: Kind::Image,
            size: 1,
            hash: "h".into(),
            path: PathBuf::from(name),
            data: Some(Arc::new(vec![0])),
            text: None,
            note: None,
        };
        let group = vec![part("a.png"), part("b.png")];
        let flags = inline_flags_where([group.as_slice()].into_iter(), |p| p.name == "b.png");
        assert_eq!(flags, vec![vec![false, true]]);
    }
}
