use malakt_core::Attachment;
use malakt_words::say;

pub const SCHEME: &str = "attachment";
const PREFIX: &str = crate::artifact::ATTACHMENTS.0;

pub const OPEN_IN_APP: &str = malakt_words::mark!("アプリで開く");

pub const OPEN_IN_APP_ICON: &str = "arrow-up-right";

const LOCKED_CSP: &str =
    "default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:; media-src data:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Image(&'static str),
    Pdf,
    Html,
    Text,
}

const IMAGES: [(&str, &str); 9] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("bmp", "image/bmp"),
    ("svg", "image/svg+xml"),
    ("ico", "image/x-icon"),
    ("avif", "image/avif"),
];

const TEXTS: [&str; 40] = [
    "txt", "log", "md", "markdown", "csv", "tsv", "json", "jsonl", "xml", "yaml", "yml", "toml",
    "ini", "cfg", "conf", "env", "rs", "py", "js", "mjs", "ts", "tsx", "jsx", "go", "sh", "ps1",
    "bat", "c", "h", "cpp", "hpp", "java", "kt", "swift", "rb", "php", "sql", "css", "diff",
    "patch",
];

fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    let ext = ext.to_lowercase();
    (!ext.is_empty() && (!stem.is_empty() || TEXTS.contains(&ext.as_str()))).then_some(ext)
}

pub fn shown_as(name: &str) -> Option<Shown> {
    let ext = extension(name)?;
    if let Some((_, mime)) = IMAGES.iter().find(|(e, _)| *e == ext) {
        return Some(Shown::Image(mime));
    }
    match ext.as_str() {
        "pdf" => Some(Shown::Pdf),
        "html" | "htm" => Some(Shown::Html),
        e if TEXTS.contains(&e) => Some(Shown::Text),
        _ => None,
    }
}

pub fn shows_inside(name: &str) -> bool {
    shown_as(name).is_some()
}

fn encode(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for byte in name.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn page_url(id: &str, name: &str) -> String {
    format!("{PREFIX}a{}/{}", id.to_ascii_lowercase(), encode(name))
}

fn rest_of(url: &str) -> Option<String> {
    let url = crate::artifact::canonical(url.trim());
    let head = url.get(..PREFIX.len())?;
    head.eq_ignore_ascii_case(PREFIX)
        .then(|| url[PREFIX.len()..].to_owned())
}

pub fn is_page(url: &str) -> bool {
    rest_of(url).is_some()
}

pub fn id_in(url: &str) -> Option<String> {
    let rest = rest_of(url)?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let id = rest[..end].strip_prefix(['a', 'A'])?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()))
        .then(|| id.to_ascii_lowercase())
}

pub fn name_in(url: &str) -> Option<String> {
    let rest = rest_of(url)?;
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    let (_, name) = path.split_once('/')?;
    let name = decode(name);
    (!name.is_empty()).then_some(name)
}

pub fn target(text: &str, find: impl FnOnce(&str) -> Option<Attachment>) -> Option<String> {
    let id = malakt_core::attachmentlink::id_of(text.trim())?;
    let attachment = find(id).filter(|a| shows_inside(&a.name))?;
    Some(page_url(&attachment.id, &attachment.name))
}

pub struct Reply {
    pub status: u16,
    pub content_type: &'static str,
    pub locked: bool,
    pub body: Vec<u8>,
}

fn message(status: u16, text: &str) -> Reply {
    Reply {
        status,
        content_type: "text/html; charset=utf-8",
        locked: true,
        body: format!(
            "<!doctype html><meta charset=\"utf-8\"><title>{title}</title>\
             <style>:root{{color-scheme:light dark}}body{{font:15px system-ui,sans-serif;display:grid;place-items:center;height:100vh;margin:0;opacity:.7}}</style>\
             <p>{text}</p>",
            title = say!("添付"),
            text = text.replace('&', "&amp;").replace('<', "&lt;")
        )
        .into_bytes(),
    }
}

pub fn reply(
    host: &str,
    read: impl FnOnce(&str) -> malakt_core::Result<(Attachment, Vec<u8>)>,
) -> Reply {
    let Some(id) = id_in(&format!("{PREFIX}{host}/")) else {
        return message(404, say!("添付が見つかりません"));
    };
    let (attachment, data) = match read(&id) {
        Ok(read) => read,
        Err(malakt_core::Error::NotFound(_)) => return message(404, say!("添付が見つかりません")),
        Err(error) => return message(500, &say!("添付を読めませんでした: {error}", error)),
    };
    let text = |content_type, locked| match malakt_ai::files::decode_text(&data) {
        Some(text) => Reply {
            status: 200,
            content_type,
            locked,
            body: text.into_bytes(),
        },
        None => message(
            415,
            &say!("「{name}」は文字として読めません", name = attachment.name),
        ),
    };
    match shown_as(&attachment.name) {
        Some(Shown::Image(mime)) => Reply {
            status: 200,
            content_type: mime,
            locked: mime == "image/svg+xml",
            body: data,
        },
        Some(Shown::Pdf) => Reply {
            status: 200,
            content_type: "application/pdf",
            locked: false,
            body: data,
        },
        Some(Shown::Html) => text("text/html; charset=utf-8", true),
        Some(Shown::Text) => text("text/plain; charset=utf-8", false),
        None => message(
            415,
            &say!("「{name}」はアプリ内では開けません", name = attachment.name),
        ),
    }
}

pub fn csp(reply: &Reply) -> Option<&'static str> {
    reply.locked.then_some(LOCKED_CSP)
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_core::{Store, TaskDraft};

    #[test]
    fn page_places_are_written_and_read_the_same_on_every_os() {
        let url = page_url("01M97PP0K1", "吾輩は猫.pdf");
        assert_eq!(
            url,
            "attachment://a01m97pp0k1/%E5%90%BE%E8%BC%A9%E3%81%AF%E7%8C%AB.pdf"
        );
        assert!(is_page(&url));
        assert_eq!(id_in(&url).as_deref(), Some("01m97pp0k1"));
        assert_eq!(name_in(&url).as_deref(), Some("吾輩は猫.pdf"));
        let spaced = page_url("01m97pp0k1", "q7 xk2mvp.txt");
        assert_eq!(spaced, "attachment://a01m97pp0k1/q7%20xk2mvp.txt");
        assert_eq!(name_in(&spaced).as_deref(), Some("q7 xk2mvp.txt"));
        let windows = "http://attachment.a01m97pp0k1/q7xk2mvp.png";
        assert!(is_page(windows));
        assert_eq!(id_in(windows).as_deref(), Some("01m97pp0k1"));
        assert_eq!(name_in(windows).as_deref(), Some("q7xk2mvp.png"));
        assert_eq!(
            crate::artifact::canonical(windows),
            "attachment://a01m97pp0k1/q7xk2mvp.png"
        );
        let engine = crate::artifact::for_engine("attachment://a01m97pp0k1/q7xk2mvp.png");
        if cfg!(windows) {
            assert_eq!(engine, windows);
        } else {
            assert_eq!(engine, "attachment://a01m97pp0k1/q7xk2mvp.png");
        }
        assert!(!is_page("https://attachment.example/"));
        assert!(!is_page(&crate::artifact::page_url("q7xk2mvp")));
    }

    #[test]
    fn pictures_pdfs_and_text_show_inside_and_other_files_do_not() {
        assert_eq!(shown_as("q7xk2mvp.PNG"), Some(Shown::Image("image/png")));
        assert_eq!(shown_as("q7xk2mvp.jpeg"), Some(Shown::Image("image/jpeg")));
        assert_eq!(
            shown_as("q7xk2mvp.svg"),
            Some(Shown::Image("image/svg+xml"))
        );
        assert_eq!(shown_as("q7xk2mvp.pdf"), Some(Shown::Pdf));
        assert_eq!(shown_as("q7xk2mvp.htm"), Some(Shown::Html));
        assert_eq!(shown_as("q7xk2mvp.md"), Some(Shown::Text));
        assert_eq!(shown_as("q7xk2mvp.csv"), Some(Shown::Text));
        assert_eq!(shown_as("q7xk2mvp.zip"), None);
        assert_eq!(shown_as("q7xk2mvp.docx"), None);
        assert_eq!(shown_as("q7xk2mvp.mp4"), None);
        assert_eq!(shown_as("q7xk2mvp"), None);
        assert!(shows_inside("q7xk2mvp.txt"));
        assert!(!shows_inside("q7xk2mvp.xlsx"));
    }

    fn store_with(name: &str, data: &[u8]) -> (Store, Attachment) {
        let mut store = Store::open_in_memory().unwrap();
        let task = store
            .create_task(None, &TaskDraft::titled("名前はまだ無い"))
            .unwrap();
        let attachment = store.add_attachment(&task.id, None, name, data).unwrap();
        (store, attachment)
    }

    fn served(store: &Store, attachment: &Attachment) -> Reply {
        reply(&format!("a{}", attachment.id), |id| {
            Ok((store.attachment(id)?, store.attachment_data(id)?))
        })
    }

    #[test]
    fn a_link_to_a_file_that_shows_inside_becomes_its_page() {
        let (store, pdf) = store_with("q7xk2mvp.pdf", b"%PDF-1.4");
        let (other, zip) = store_with("q7xk2mvp.zip", b"PK\x03\x04");
        let link = malakt_core::attachmentlink::url(&pdf.id);
        assert_eq!(
            target(&link, |id| store.attachment(id).ok()),
            Some(page_url(&pdf.id, "q7xk2mvp.pdf"))
        );
        let link = malakt_core::attachmentlink::url(&zip.id);
        assert_eq!(target(&link, |id| other.attachment(id).ok()), None);
        assert_eq!(
            target("https://q7xk2mvp.example/", |id| store.attachment(id).ok()),
            None
        );
    }

    #[test]
    fn each_kind_is_served_with_its_own_type() {
        let picture = [0x89, b'P', b'N', b'G', 1, 2, 3];
        let (store, png) = store_with("q7xk2mvp.png", &picture);
        let reply = served(&store, &png);
        assert_eq!(
            (reply.status, reply.content_type, reply.locked),
            (200, "image/png", false)
        );
        assert_eq!(reply.body, picture);
        assert_eq!(csp(&reply), None);

        let (store, pdf) = store_with("q7xk2mvp.pdf", b"%PDF-1.4 q7xk2mvp");
        let reply = served(&store, &pdf);
        assert_eq!((reply.status, reply.content_type), (200, "application/pdf"));
        assert_eq!(reply.body, b"%PDF-1.4 q7xk2mvp");

        let sjis = [
            0x8C, 0xE1, 0x94, 0x79, 0x82, 0xCD, 0x94, 0x4C, 0x82, 0xC5, 0x82, 0xA0, 0x82, 0xE9,
            0x81, 0x42, 0x96, 0xBC, 0x91, 0x4F, 0x82, 0xCD, 0x82, 0xDC, 0x82, 0xBE, 0x96, 0xB3,
            0x82, 0xA2, 0x81, 0x42,
        ];
        let (store, text) = store_with("q7xk2mvp.txt", &sjis);
        let reply = served(&store, &text);
        assert_eq!(
            (reply.status, reply.content_type),
            (200, "text/plain; charset=utf-8")
        );
        assert_eq!(
            String::from_utf8(reply.body).unwrap(),
            "吾輩は猫である。名前はまだ無い。"
        );

        let (store, html) = store_with("q7xk2mvp.html", "<p>どこで生れたか</p>".as_bytes());
        let reply = served(&store, &html);
        assert_eq!(
            (reply.status, reply.content_type),
            (200, "text/html; charset=utf-8")
        );
        assert_eq!(csp(&reply), Some(LOCKED_CSP));
        assert_eq!(reply.body, "<p>どこで生れたか</p>".as_bytes());

        let (store, svg) = store_with(
            "q7xk2mvp.svg",
            b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        );
        assert_eq!(csp(&served(&store, &svg)), Some(LOCKED_CSP));
    }

    #[test]
    fn a_missing_attachment_shows_a_page_that_says_so() {
        let (store, _) = store_with("q7xk2mvp.txt", b"q7xk2mvp");
        let reply = reply("aq7xk2mvp", |id| {
            Ok((store.attachment(id)?, store.attachment_data(id)?))
        });
        assert_eq!(reply.status, 404);
        assert!(String::from_utf8(reply.body)
            .unwrap()
            .contains("添付が見つかりません"));
    }
}
