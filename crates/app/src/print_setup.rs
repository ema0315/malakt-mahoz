use malakt_words::say;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const SETTING: &str = "browser.print";

pub const PER_SHEET: [u8; 6] = [1, 2, 4, 6, 9, 16];

pub const N_UP: bool = cfg!(not(target_os = "macos"));

pub const HEADER_FOOTER: bool = cfg!(not(target_os = "linux"));

pub const SCALE: std::ops::RangeInclusive<u16> = 10..=200;

pub const MAX_MARGIN_MM: f32 = 100.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Paper {
    A3,
    #[default]
    A4,
    A5,
    B4,
    B5,
    Letter,
    Legal,
    Tabloid,
}

impl Paper {
    pub const ALL: [Paper; 8] = [
        Paper::A3,
        Paper::A4,
        Paper::A5,
        Paper::B4,
        Paper::B5,
        Paper::Letter,
        Paper::Legal,
        Paper::Tabloid,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Paper::A3 => "A3",
            Paper::A4 => "A4",
            Paper::A5 => "A5",
            Paper::B4 => "B4",
            Paper::B5 => "B5",
            Paper::Letter => say!("レター"),
            Paper::Legal => say!("リーガル"),
            Paper::Tabloid => say!("タブロイド"),
        }
    }

    pub fn mm(self) -> (f32, f32) {
        match self {
            Paper::A3 => (297., 420.),
            Paper::A4 => (210., 297.),
            Paper::A5 => (148., 210.),
            Paper::B4 => (257., 364.),
            Paper::B5 => (182., 257.),
            Paper::Letter => (215.9, 279.4),
            Paper::Legal => (215.9, 355.6),
            Paper::Tabloid => (279.4, 431.8),
        }
    }

    pub fn pwg(self) -> &'static str {
        match self {
            Paper::A3 => "iso_a3",
            Paper::A4 => "iso_a4",
            Paper::A5 => "iso_a5",
            Paper::B4 => "jis_b4",
            Paper::B5 => "jis_b5",
            Paper::Letter => "na_letter",
            Paper::Legal => "na_legal",
            Paper::Tabloid => "na_ledger",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Margins {
    #[default]
    Default,
    None,
    Minimum,
    Custom,
}

impl Margins {
    pub const ALL: [Margins; 4] = [
        Margins::Default,
        Margins::None,
        Margins::Minimum,
        Margins::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Margins::Default => say!("標準"),
            Margins::None => say!("なし"),
            Margins::Minimum => say!("最小"),
            Margins::Custom => say!("カスタム"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edges {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Edges {
    pub const fn all(mm: f32) -> Self {
        Edges {
            top: mm,
            right: mm,
            bottom: mm,
            left: mm,
        }
    }

    pub fn get(&self, side: Side) -> f32 {
        match side {
            Side::Top => self.top,
            Side::Right => self.right,
            Side::Bottom => self.bottom,
            Side::Left => self.left,
        }
    }

    pub fn set(&mut self, side: Side, mm: f32) {
        match side {
            Side::Top => self.top = mm,
            Side::Right => self.right = mm,
            Side::Bottom => self.bottom = mm,
            Side::Left => self.left = mm,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];

    pub fn key(self) -> &'static str {
        match self {
            Side::Top => "top",
            Side::Right => "right",
            Side::Bottom => "bottom",
            Side::Left => "left",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Side::Top => say!("上"; "edge"),
            Side::Right => say!("右"),
            Side::Bottom => say!("下"; "edge"),
            Side::Left => say!("左"),
        }
    }
}

pub const DEFAULT_MARGIN_MM: f32 = 10.;
pub const MINIMUM_MARGIN_MM: f32 = 4.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pages {
    #[default]
    All,
    Odd,
    Even,
    Custom,
}

impl Pages {
    pub const ALL: [Pages; 4] = [Pages::All, Pages::Odd, Pages::Even, Pages::Custom];

    pub fn label(self) -> &'static str {
        match self {
            Pages::All => say!("すべて"),
            Pages::Odd => say!("奇数ページのみ"),
            Pages::Even => say!("偶数ページのみ"),
            Pages::Custom => say!("カスタム"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PrintSetup {
    pub paper: Paper,
    pub landscape: bool,
    pub margins: Margins,
    pub custom_margins: Edges,
    pub scale: Option<u16>,
    pub pages: Pages,
    pub ranges: String,
    pub per_sheet: u8,
    pub header_footer: bool,
    pub backgrounds: bool,
    pub more: bool,
}

impl Default for PrintSetup {
    fn default() -> Self {
        PrintSetup {
            paper: Paper::default(),
            landscape: false,
            margins: Margins::default(),
            custom_margins: Edges::all(DEFAULT_MARGIN_MM),
            scale: None,
            pages: Pages::default(),
            ranges: String::new(),
            per_sheet: 1,
            header_footer: false,
            backgrounds: false,
            more: false,
        }
    }
}

impl PrintSetup {
    pub fn paper_mm(&self) -> (f32, f32) {
        let (w, h) = self.paper.mm();
        if self.landscape {
            (h, w)
        } else {
            (w, h)
        }
    }

    pub fn margins_mm(&self) -> Edges {
        match self.margins {
            Margins::Default => Edges::all(DEFAULT_MARGIN_MM),
            Margins::None => Edges::all(0.),
            Margins::Minimum => Edges::all(MINIMUM_MARGIN_MM),
            Margins::Custom => self.custom_margins,
        }
    }

    pub fn scale_factor(&self) -> f64 {
        f64::from(self.scale.unwrap_or(100)) / 100.
    }

    pub fn per_sheet(&self) -> u8 {
        if N_UP && PER_SHEET.contains(&self.per_sheet) {
            self.per_sheet
        } else {
            1
        }
    }

    pub fn check(&self) -> Result<(), String> {
        if self.pages == Pages::Custom {
            parse_ranges(&self.ranges)?;
        }
        if let Some(scale) = self.scale {
            if !SCALE.contains(&scale) {
                return Err(say!(
                    "倍率は {start}〜{end}% で書いてください",
                    start = SCALE.start(),
                    end = SCALE.end()
                ));
            }
        }
        if self.margins == Margins::Custom {
            let (w, h) = self.paper_mm();
            let m = self.custom_margins;
            let sides = [m.top, m.right, m.bottom, m.left];
            if sides
                .iter()
                .any(|mm| !mm.is_finite() || *mm < 0. || *mm > MAX_MARGIN_MM)
            {
                return Err(say!(
                    "余白は 0〜{max} mm で書いてください",
                    max = MAX_MARGIN_MM
                ));
            }
            if m.left + m.right >= w || m.top + m.bottom >= h {
                return Err(say!("余白が用紙より大きくなっています").to_owned());
            }
        }
        Ok(())
    }

    pub fn selected(&self, count: u32) -> Result<Vec<u32>, String> {
        let pages: Vec<u32> = match self.pages {
            Pages::All => (1..=count).collect(),
            Pages::Odd => (1..=count).step_by(2).collect(),
            Pages::Even => (2..=count).step_by(2).collect(),
            Pages::Custom => {
                let mut pages = Vec::new();
                for (first, last) in parse_ranges(&self.ranges)? {
                    let last = last.unwrap_or(count);
                    if first > count || last > count {
                        return Err(say!(
                            "ページの範囲「{text}」が、ページの数（{count} ページ）を超えています",
                            text = self.ranges.trim(),
                            count
                        ));
                    }
                    pages.extend(first..=last);
                }
                pages
            }
        };
        if pages.is_empty() {
            return Err(say!("印刷するページがありません").to_owned());
        }
        Ok(pages)
    }

    pub fn every_page(&self) -> bool {
        self.pages == Pages::All
    }
}

pub fn parse_ranges(text: &str) -> Result<Vec<(u32, Option<u32>)>, String> {
    if text.trim().is_empty() {
        return Err(say!("ページの範囲を書いてください（例: 1-5, 8, 11-13）").to_owned());
    }
    let wrong = || {
        say!(
            "ページの範囲「{text}」を読めません（例: 1-5, 8, 11-13）",
            text = text.trim()
        )
    };
    let normalized: String = text
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            '－' | 'ー' | '〜' | '~' | '–' | '—' => '-',
            '、' | '，' => ',',
            c => c,
        })
        .collect();
    let mut ranges = Vec::new();
    for part in normalized
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|p| !p.is_empty())
    {
        let number = |s: &str| s.trim().parse::<u32>().ok().filter(|n| *n > 0);
        let range = match part.split_once('-') {
            None => {
                let n = number(part).ok_or_else(wrong)?;
                (n, Some(n))
            }
            Some((first, "")) => (number(first).ok_or_else(wrong)?, None),
            Some((first, last)) => {
                let (first, last) = (
                    number(first).ok_or_else(wrong)?,
                    number(last).ok_or_else(wrong)?,
                );
                if last < first {
                    return Err(wrong());
                }
                (first, Some(last))
            }
        };
        ranges.push(range);
    }
    if ranges.is_empty() {
        return Err(wrong());
    }
    Ok(ranges)
}

pub fn ranges_text(pages: &[u32]) -> String {
    let mut parts = Vec::new();
    let mut i = 0;
    while i < pages.len() {
        let first = pages[i];
        let mut last = first;
        while i + 1 < pages.len() && pages[i + 1] == last + 1 {
            i += 1;
            last = pages[i];
        }
        parts.push(if first == last {
            first.to_string()
        } else {
            format!("{first}-{last}")
        });
        i += 1;
    }
    parts.join(",")
}

pub fn page_count(path: &Path) -> Result<u32, String> {
    let doc = lopdf::Document::load(path)
        .map_err(|e| say!("{path} を読めません: {e}", path = path.display(), e))?;
    Ok(doc.get_pages().len() as u32)
}

pub fn finish(path: &Path, setup: &PrintSetup, select: bool) -> Result<(), String> {
    let result = (|| {
        let mut doc =
            lopdf::Document::load(path).map_err(|e| say!("保存した PDF を読めません: {e}", e))?;
        let missing = unembedded_fonts(&doc);
        if !missing.is_empty() {
            return Err(say!(
                "PDF にフォントを埋め込めませんでした: {fonts}",
                fonts = missing.join(say!("、"))
            ));
        }
        if select && !setup.every_page() {
            let count = doc.get_pages().len() as u32;
            let keep = setup.selected(count)?;
            let drop: Vec<u32> = (1..=count).filter(|p| !keep.contains(p)).collect();
            if !drop.is_empty() {
                doc.delete_pages(&drop);
                doc.prune_objects();
                doc.save(path)
                    .map_err(|e| say!("PDF を書き込めませんでした: {e}", e))?;
            }
        }
        Ok(())
    })();
    if let Err(failed) = &result {
        if let Err(e) = std::fs::remove_file(path) {
            return Err(say!(
                "{failed}（{path} を消せませんでした: {e}）",
                failed,
                path = path.display(),
                e
            ));
        }
    }
    result
}

pub fn discard(path: &Path) {
    let _ = std::fs::remove_file(path);
}

pub fn unembedded_fonts(doc: &lopdf::Document) -> Vec<String> {
    use lopdf::Object;

    let resolve = |object: &Object| -> Option<Object> {
        match object {
            Object::Reference(id) => doc.get_object(*id).ok().cloned(),
            other => Some(other.clone()),
        }
    };
    let dict_of = |object: &Object| resolve(object).and_then(|o| o.as_dict().ok().cloned());
    let embedded = |font: &lopdf::Dictionary| {
        font.get(b"FontDescriptor")
            .ok()
            .and_then(dict_of)
            .is_some_and(|d| d.has(b"FontFile") || d.has(b"FontFile2") || d.has(b"FontFile3"))
    };
    let mut missing = Vec::new();
    for object in doc.objects.values() {
        let Ok(font) = object.as_dict() else {
            continue;
        };
        if !font
            .get(b"Type")
            .and_then(|t| t.as_name())
            .is_ok_and(|t| t == b"Font")
        {
            continue;
        }
        let subtype = font
            .get(b"Subtype")
            .and_then(|t| t.as_name())
            .unwrap_or(b"");
        let ok = match subtype {
            b"Type3" => true,
            b"Type0" => font
                .get(b"DescendantFonts")
                .ok()
                .and_then(resolve)
                .and_then(|a| a.as_array().ok().cloned())
                .is_some_and(|fonts| {
                    !fonts.is_empty()
                        && fonts
                            .iter()
                            .all(|f| dict_of(f).is_some_and(|d| embedded(&d)))
                }),
            b"CIDFontType0" | b"CIDFontType2" => true,
            _ => embedded(font),
        };
        if !ok {
            let name = font
                .get(b"BaseFont")
                .and_then(|n| n.as_name())
                .map(|n| String::from_utf8_lossy(n).into_owned())
                .unwrap_or_else(|_| say!("名前のないフォント").to_owned());
            if !missing.contains(&name) {
                missing.push(name);
            }
        }
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_pdf(path: &std::path::Path, pages: usize, embedded: bool) {
        use lopdf::{dictionary, Document, Object, Stream};
        let mut doc = Document::with_version("1.7");
        let pages_id = doc.new_object_id();
        let mut font = dictionary! {
            "Type" => "Font",
            "Subtype" => "TrueType",
            "BaseFont" => "Helvetica",
        };
        if embedded {
            let file = doc.add_object(Stream::new(dictionary! {}, b"font".to_vec()));
            let descriptor = doc.add_object(dictionary! {
                "Type" => "FontDescriptor",
                "FontName" => "Helvetica",
                "FontFile2" => file,
            });
            font.set("FontDescriptor", descriptor);
        }
        let font = doc.add_object(font);
        let resources = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
        let kids: Vec<Object> = (0..pages)
            .map(|i| {
                let content = doc.add_object(Stream::new(
                    dictionary! {},
                    format!("BT /F1 12 Tf 72 720 Td ({}) Tj ET", i + 1).into_bytes(),
                ));
                doc.add_object(dictionary! {
                    "Type" => "Page",
                    "Parent" => pages_id,
                    "Contents" => content,
                })
                .into()
            })
            .collect();
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => kids,
                "Count" => pages as i64,
                "Resources" => resources,
                "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
            }),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        doc.save(path).unwrap();
    }

    #[test]
    fn a_pdf_without_embedded_fonts_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.pdf");
        write_pdf(&path, 1, false);
        let e = finish(&path, &PrintSetup::default(), false).unwrap_err();
        assert!(e.contains("Helvetica"), "{e}");
        assert!(!path.exists(), "あったばか PDF 時ばかりは");
        write_pdf(&path, 1, true);
        finish(&path, &PrintSetup::default(), false).unwrap();
        assert!(path.exists());
    }

    #[test]
    fn pages_are_chosen_after_saving() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.pdf");
        write_pdf(&path, 5, true);
        let setup = PrintSetup {
            pages: Pages::Even,
            ..Default::default()
        };
        finish(&path, &setup, true).unwrap();
        assert_eq!(page_count(&path).unwrap(), 2);
        write_pdf(&path, 2, true);
        let setup = PrintSetup {
            pages: Pages::Custom,
            ranges: "1-4".into(),
            ..Default::default()
        };
        assert!(finish(&path, &setup, true).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn page_ranges_read_like_chrome() {
        assert_eq!(
            parse_ranges("1-5, 8, 11-13").unwrap(),
            vec![(1, Some(5)), (8, Some(8)), (11, Some(13))]
        );
        assert_eq!(parse_ranges("３－").unwrap(), vec![(3, None)]);
        assert_eq!(
            parse_ranges("2、4").unwrap(),
            vec![(2, Some(2)), (4, Some(4))]
        );
        assert!(parse_ranges("").is_err());
        assert!(parse_ranges("0").is_err());
        assert!(parse_ranges("5-2").is_err());
        assert!(parse_ranges("a").is_err());
    }

    #[test]
    fn the_chosen_pages_follow_the_count() {
        let mut setup = PrintSetup::default();
        assert_eq!(setup.selected(3).unwrap(), vec![1, 2, 3]);
        setup.pages = Pages::Odd;
        assert_eq!(setup.selected(5).unwrap(), vec![1, 3, 5]);
        setup.pages = Pages::Even;
        assert_eq!(setup.selected(5).unwrap(), vec![2, 4]);
        assert!(setup.selected(1).is_err(), "めじめした所でニ");
        setup.pages = Pages::Custom;
        setup.ranges = "2-".into();
        assert_eq!(setup.selected(4).unwrap(), vec![2, 3, 4]);
        setup.ranges = "1-9".into();
        let error = setup.selected(4).unwrap_err();
        assert!(error.contains("4 ページ"), "{error}");
    }

    #[test]
    fn ranges_are_written_back_compactly() {
        assert_eq!(ranges_text(&[1, 2, 3, 5, 7, 8]), "1-3,5,7-8");
        assert_eq!(ranges_text(&[1, 3, 5]), "1,3,5");
    }

    #[test]
    fn settings_out_of_range_are_refused() {
        let mut setup = PrintSetup {
            scale: Some(5),
            ..PrintSetup::default()
        };
        assert!(setup.check().is_err());
        setup.scale = Some(150);
        assert!(setup.check().is_ok());
        setup.margins = Margins::Custom;
        setup.custom_margins = Edges::all(110.);
        assert!(setup.check().is_err());
        setup.custom_margins = Edges::all(5.);
        assert!(setup.check().is_ok());
        setup.landscape = true;
        assert_eq!(setup.paper_mm(), (297., 210.));
    }

    #[test]
    fn old_or_partial_settings_still_load() {
        let setup: PrintSetup =
            serde_json::from_str(r#"{"paper":"B5","backgrounds":true}"#).unwrap();
        assert_eq!(setup.paper, Paper::B5);
        assert!(setup.backgrounds);
        assert_eq!(setup.per_sheet(), 1);
    }

    #[test]
    fn each_paper_has_its_print_name() {
        let names: Vec<&str> = Paper::ALL.iter().map(|p| p.pwg()).collect();
        assert_eq!(
            names,
            [
                "iso_a3",
                "iso_a4",
                "iso_a5",
                "jis_b4",
                "jis_b5",
                "na_letter",
                "na_legal",
                "na_ledger"
            ]
        );
    }

    #[test]
    fn margins_follow_the_chosen_kind() {
        let mut setup = PrintSetup::default();
        assert_eq!(setup.margins_mm(), Edges::all(DEFAULT_MARGIN_MM));
        setup.margins = Margins::None;
        assert_eq!(setup.margins_mm(), Edges::all(0.));
        setup.margins = Margins::Minimum;
        assert_eq!(setup.margins_mm(), Edges::all(MINIMUM_MARGIN_MM));
        setup.margins = Margins::Custom;
        for (n, side) in Side::ALL.into_iter().enumerate() {
            setup.custom_margins.set(side, n as f32 + 1.);
        }
        assert_eq!(
            setup.margins_mm(),
            Edges {
                top: 1.,
                right: 2.,
                bottom: 3.,
                left: 4.
            }
        );
        let read: Vec<f32> = Side::ALL
            .iter()
            .map(|side| setup.margins_mm().get(*side))
            .collect();
        assert_eq!(read, [1., 2., 3., 4.]);
    }

    #[test]
    fn the_scale_is_a_factor_of_one_hundred_percent() {
        let mut setup = PrintSetup::default();
        assert_eq!(setup.scale_factor(), 1.);
        setup.scale = Some(150);
        assert_eq!(setup.scale_factor(), 1.5);
        setup.scale = Some(50);
        assert_eq!(setup.scale_factor(), 0.5);
    }

    #[test]
    fn composite_fonts_count_by_their_descendants() {
        use lopdf::{dictionary, Document, Object, Stream};
        let mut doc = Document::with_version("1.7");
        let file = doc.add_object(Stream::new(dictionary! {}, b"font".to_vec()));
        let descriptor = doc.add_object(dictionary! {
            "Type" => "FontDescriptor",
            "FontName" => "x7k2q9mv",
            "FontFile2" => file,
        });
        let embedded = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "CIDFontType2",
            "BaseFont" => "x7k2q9mv",
            "FontDescriptor" => descriptor,
        });
        doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type0",
            "BaseFont" => "x7k2q9mv",
            "DescendantFonts" => vec![Object::from(embedded)],
        });
        assert!(unembedded_fonts(&doc).is_empty());
        let bare = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "CIDFontType2",
            "BaseFont" => "r3pz8wkd",
        });
        doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type0",
            "BaseFont" => "r3pz8wkd",
            "DescendantFonts" => vec![Object::from(bare)],
        });
        assert_eq!(unembedded_fonts(&doc), ["r3pz8wkd"]);
    }
}
