use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::{App, RenderImage};
pub use malakt_ai::picture::{shrink_file_to, shrink_to};

static DATA: &str = include_str!("../assets/icons/lucide.tsv");

static EMOJI: &[u8] = include_bytes!("../assets/icons/emoji.tsv.gz");

const SVG_HEAD: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#;

const EMOJI_HEAD: &str =
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Nature,
    Food,
    Travel,
    Activity,
    Object,
}

impl Category {
    pub const ALL: [Category; 5] = [
        Category::Nature,
        Category::Food,
        Category::Travel,
        Category::Activity,
        Category::Object,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Nature => "動物・自然",
            Category::Food => "食べ物・飲み物",
            Category::Travel => "乗り物・場所",
            Category::Activity => "趣味・スポーツ",
            Category::Object => "もの",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Category::Nature => "paw-print",
            Category::Food => "utensils",
            Category::Travel => "car",
            Category::Activity => "trophy",
            Category::Object => "lightbulb",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Category::Nature => "nature",
            Category::Food => "food",
            Category::Travel => "travel",
            Category::Activity => "activity",
            Category::Object => "object",
        }
    }

    fn words(self) -> &'static [&'static str] {
        match self {
            Category::Nature => &[
                "animal", "animals", "pet", "bird", "fish", "insect", "plant", "plants", "tree",
                "flower", "forest", "garden",
            ],
            Category::Food => &[
                "food",
                "drink",
                "beverage",
                "fruit",
                "vegetable",
                "meal",
                "restaurant",
                "cooking",
                "kitchen",
            ],
            Category::Travel => &[
                "transportation",
                "transport",
                "vehicle",
                "travel",
                "trip",
                "flight",
                "journey",
                "building",
                "buildings",
                "city",
                "map",
            ],
            Category::Activity => &[
                "sport",
                "sports",
                "game",
                "games",
                "gaming",
                "music",
                "hobby",
                "toy",
                "party",
                "celebration",
                "art",
                "movie",
            ],
            Category::Object => &[
                "tool",
                "tools",
                "device",
                "office",
                "stationery",
                "clothing",
                "clothes",
                "furniture",
                "household",
                "hardware",
            ],
        }
    }
}

pub struct Entry {
    pub name: &'static str,
    category: Option<&'static str>,
    tags: &'static str,
    body: &'static str,
}

impl Entry {
    fn is_in(&self, category: Category) -> bool {
        match self.category {
            Some(key) => key == category.key(),
            None => self
                .tags
                .split(' ')
                .any(|tag| category.words().contains(&tag)),
        }
    }
}

pub(crate) fn katakana(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'ぁ'..='ゖ' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
            _ => c,
        })
        .collect()
}

fn emoji_data() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| {
        let mut text = String::new();
        flate2::read::GzDecoder::new(EMOJI)
            .read_to_string(&mut text)
            .expect("同梱の絵文字アイコンのデータを展開できません");
        katakana(&text)
    })
}

pub fn all() -> &'static [Entry] {
    static ALL: OnceLock<Vec<Entry>> = OnceLock::new();
    ALL.get_or_init(|| {
        let lucide = DATA.lines().filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            Some(Entry {
                name: parts.next()?,
                category: None,
                tags: parts.next()?,
                body: parts.next()?,
            })
        });
        let emoji = emoji_data().lines().filter_map(|line| {
            let mut parts = line.splitn(4, '\t');
            Some(Entry {
                name: parts.next()?,
                category: Some(parts.next()?),
                tags: parts.next()?,
                body: parts.next()?,
            })
        });
        lucide.chain(emoji).collect()
    })
}

fn by_name() -> &'static HashMap<&'static str, &'static Entry> {
    static MAP: OnceLock<HashMap<&'static str, &'static Entry>> = OnceLock::new();
    MAP.get_or_init(|| all().iter().map(|entry| (entry.name, entry)).collect())
}

pub fn svg(name: &str) -> Option<Vec<u8>> {
    let entry = by_name().get(name)?;
    let head = if entry.category.is_some() {
        EMOJI_HEAD
    } else {
        SVG_HEAD
    };
    Some(format!("{head}{}</svg>", entry.body).into_bytes())
}

const JAPANESE: &[(&str, &str)] = &[
    ("家", "house"),
    ("いえ", "house"),
    ("ホーム", "house"),
    ("建物", "building"),
    ("ビル", "building"),
    ("会社", "building briefcase"),
    ("仕事", "briefcase work"),
    ("しごと", "briefcase work"),
    ("学校", "school graduation"),
    ("勉強", "book graduation pencil"),
    ("本", "book"),
    ("読書", "book"),
    ("ノート", "notebook"),
    ("メモ", "note sticky"),
    ("書類", "file document"),
    ("ファイル", "file"),
    ("フォルダ", "folder"),
    ("音楽", "music"),
    ("おんがく", "music"),
    ("マイク", "mic"),
    ("映画", "film clapperboard"),
    ("動画", "video"),
    ("写真", "camera image"),
    ("カメラ", "camera"),
    ("絵", "palette brush image"),
    ("デザイン", "palette pen-tool brush"),
    ("ゲーム", "gamepad dice joystick"),
    ("スポーツ", "dumbbell trophy bike volleyball"),
    ("運動", "dumbbell bike activity"),
    ("健康", "heart-pulse activity stethoscope"),
    ("病院", "hospital stethoscope"),
    ("薬", "pill"),
    ("食べ物", "utensils pizza apple"),
    ("料理", "cooking utensils chef"),
    ("ごはん", "utensils soup"),
    ("コーヒー", "coffee"),
    ("お酒", "beer wine"),
    ("買い物", "shopping"),
    ("かいもの", "shopping"),
    ("お金", "money wallet coins yen"),
    ("かね", "money wallet coins yen"),
    ("銀行", "landmark piggy-bank"),
    ("旅行", "plane luggage map"),
    ("りょこう", "plane luggage map"),
    ("飛行機", "plane"),
    ("車", "car"),
    ("くるま", "car"),
    ("電車", "train"),
    ("自転車", "bike"),
    ("船", "ship sailboat"),
    ("地図", "map"),
    ("場所", "map-pin"),
    ("引っ越し", "truck house package"),
    ("荷物", "package box"),
    ("箱", "box package"),
    ("プレゼント", "gift"),
    ("誕生日", "cake gift party"),
    ("イベント", "calendar ticket party"),
    ("祭", "party tent"),
    ("予定", "calendar"),
    ("カレンダー", "calendar"),
    ("時間", "clock timer"),
    ("時計", "clock watch"),
    ("メール", "mail"),
    ("電話", "phone"),
    ("チャット", "message"),
    ("会話", "message speech"),
    ("人", "user"),
    ("ひと", "user"),
    ("家族", "users baby"),
    ("チーム", "users"),
    ("友達", "users handshake"),
    ("子供", "baby"),
    ("犬", "dog"),
    ("猫", "cat"),
    ("動物", "animal"),
    ("鳥", "bird"),
    ("魚", "fish"),
    ("花", "flower"),
    ("木", "tree"),
    ("植物", "plant leaf sprout"),
    ("自然", "nature"),
    ("山", "mountain"),
    ("海", "waves"),
    ("天気", "weather"),
    ("太陽", "sun"),
    ("月", "moon"),
    ("星", "star"),
    ("雨", "rain umbrella"),
    ("雪", "snow"),
    ("火", "flame"),
    ("水", "droplet"),
    ("ハート", "heart"),
    ("好き", "heart star"),
    ("旗", "flag"),
    ("目標", "target goal flag"),
    ("アイデア", "lightbulb"),
    ("電球", "lightbulb"),
    ("ロケット", "rocket"),
    ("コード", "code"),
    ("開発", "code terminal bug git"),
    ("プログラム", "code terminal"),
    ("バグ", "bug"),
    ("パソコン", "laptop monitor computer"),
    ("スマホ", "smartphone"),
    ("サーバー", "server database"),
    ("データ", "database chart"),
    ("グラフ", "chart"),
    ("設定", "settings"),
    ("道具", "tool wrench hammer"),
    ("工具", "wrench hammer"),
    ("修理", "wrench hammer"),
    ("掃除", "brush trash spray"),
    ("ゴミ", "trash"),
    ("洗濯", "washing shirt"),
    ("服", "shirt"),
    ("鍵", "key lock"),
    ("安全", "shield lock"),
    ("法律", "scale gavel"),
    ("科学", "flask atom microscope"),
    ("実験", "flask test-tube"),
    ("宇宙", "rocket orbit satellite"),
    ("ニュース", "newspaper"),
    ("ラジオ", "radio"),
    ("テレビ", "tv"),
    ("ライブ", "mic music ticket"),
    ("会場", "ticket tent map-pin"),
    ("チケット", "ticket"),
    ("王冠", "crown"),
    ("賞", "trophy award medal"),
    ("チェック", "check"),
    ("リスト", "list"),
    ("タスク", "list-todo check"),
];

pub fn search(
    query: &str,
    category: Option<Category>,
    first: &[&'static str],
    limit: usize,
) -> Vec<&'static str> {
    let query = query.trim().to_lowercase();
    let within = |entry: &&Entry| category.is_none_or(|category| entry.is_in(category));
    if query.is_empty() {
        let rest = all().iter().filter(within).map(|entry| entry.name);
        if category.is_some() {
            let (emoji, lucide): (Vec<_>, Vec<_>) =
                rest.partition(|name| name.starts_with("emoji-"));
            return emoji.into_iter().chain(lucide).take(limit).collect();
        }
        let rest = rest.filter(|name| !first.contains(name));
        return first.iter().copied().chain(rest).take(limit).collect();
    }
    let words: Vec<Vec<String>> = query
        .split_whitespace()
        .map(|word| {
            let mut terms = vec![katakana(word)];
            for (japanese, english) in JAPANESE {
                if japanese.contains(word) || word.contains(japanese) {
                    terms.extend(english.split(' ').map(str::to_owned));
                }
            }
            terms
        })
        .collect();
    let matches = |entry: &&Entry| {
        words.iter().all(|terms| {
            terms.iter().any(|term| {
                entry.name.contains(term.as_str()) || entry.tags.contains(term.as_str())
            })
        })
    };
    let (mut named, mut tagged) = (Vec::new(), Vec::new());
    for entry in all().iter().filter(within).filter(matches) {
        let in_name = words
            .iter()
            .all(|terms| terms.iter().any(|term| entry.name.contains(term.as_str())));
        if in_name {
            named.push(entry.name);
        } else {
            tagged.push(entry.name);
        }
    }
    named.into_iter().chain(tagged).take(limit).collect()
}

pub fn pick(words: &[&str]) -> Option<&'static str> {
    let words: Vec<String> = words
        .iter()
        .map(|word| {
            word.trim()
                .trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
                .replace([' ', '_'], "-")
        })
        .filter(|word| !word.is_empty())
        .collect();
    let exact = words.iter().find_map(|word| {
        let emoji = format!("emoji-{word}");
        let lucide = by_name().get(word.as_str());
        lucide
            .or_else(|| by_name().get(emoji.as_str()))
            .map(|entry| entry.name)
    });
    exact.or_else(|| {
        words
            .iter()
            .find_map(|word| search(word, None, &[], 1).into_iter().next())
    })
}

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
    let mut pixels = pixels_of(&bytes, px)?;
    if centered {
        pixels = center_drawing(pixels);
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

    #[test]
    fn every_icon_is_a_valid_svg_with_a_short_name() {
        assert!(all().len() > 2900);
        assert_eq!(all().len(), by_name().len(), "しかしその当時は何と");
        for entry in all() {
            assert!(entry.name.len() <= 40, "{}", entry.name);
            assert!(
                entry
                    .name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                "{}",
                entry.name
            );
            assert!(entry.body.starts_with('<'), "{}", entry.name);
        }
        let house = String::from_utf8(svg("house").unwrap()).unwrap();
        assert!(house.starts_with("<svg") && house.ends_with("</svg>"));
        assert!(svg("no-such-icon").is_none());
    }

    #[test]
    fn search_finds_by_name_tag_and_japanese() {
        let first = ["folder", "rocket"];
        assert_eq!(
            search("", None, &first, 3),
            ["folder", "rocket", "a-arrow-down"]
        );
        assert_eq!(search("rocket", None, &first, 10)[0], "rocket");
        assert!(search("home", None, &first, 200).contains(&"house"));
        assert!(search("音楽", None, &first, 200).contains(&"music"));
        assert!(search("猫", None, &first, 200).contains(&"cat"));
        let both = search("calendar check", None, &first, 200);
        assert!(both.contains(&"calendar-check"));
        assert!(!both.contains(&"calendar"));
        assert!(search("zzzzqqq", None, &first, 10).is_empty());
        assert!(search("ぺんぎん", None, &first, 200).contains(&"emoji-penguin"));
        assert!(search("ペンギン", None, &first, 200).contains(&"emoji-penguin"));
        assert!(search("penguin", None, &first, 200).contains(&"emoji-penguin"));
        assert_eq!(search("a", None, &first, 5).len(), 5);
    }

    #[test]
    fn pick_takes_the_first_word_that_has_an_icon() {
        assert_eq!(pick(&["cat", "dog"]), Some("cat"));
        assert_eq!(pick(&["penguin", "bird"]), Some("emoji-penguin"));
        assert_eq!(pick(&["zzzzqqq", " Rocket. "]), Some("rocket"));
        assert_eq!(pick(&["zzzzqqq", "takeoff"]), Some("plane-takeoff"));
        assert_eq!(pick(&["zzzzqqq"]), None);
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn categories_narrow_the_list() {
        let first = ["folder", "rocket"];
        for category in Category::ALL {
            let found = search("", Some(category), &first, 10_000);
            assert!(found.len() > 80, "{category:?}: {}", found.len());
            assert!(svg(category.icon()).is_some(), "{category:?}");
        }
        let nature = search("", Some(Category::Nature), &first, 10_000);
        assert!(nature.contains(&"cat") && nature.contains(&"emoji-elephant"));
        assert_eq!(nature[0], "emoji-monkey-face");
        assert!(
            nature.iter().position(|n| *n == "emoji-cat") < nature.iter().position(|n| *n == "cat")
        );
        assert!(!nature.contains(&"folder") && !nature.contains(&"emoji-pizza"));
        assert!(search("pizza", Some(Category::Food), &first, 100).contains(&"emoji-pizza"));
        assert!(search("pizza", Some(Category::Nature), &first, 100).is_empty());
        let svg = String::from_utf8(svg("emoji-penguin").unwrap()).unwrap();
        assert!(svg.contains(r#"viewBox="0 0 32 32""#) && svg.ends_with("</svg>"));
    }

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
