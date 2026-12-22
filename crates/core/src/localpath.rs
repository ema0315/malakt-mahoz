use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kinds {
    pub windows: bool,
    pub posix: bool,
    pub home: bool,
}

impl Kinds {
    pub fn on(windows: bool, distro: Option<&str>) -> Self {
        if windows {
            Self {
                windows: true,
                posix: distro.is_some(),
                home: false,
            }
        } else {
            Self {
                windows: false,
                posix: true,
                home: true,
            }
        }
    }
}

pub const PREFIX: &str = "malakt-mahoz://ref/path/";

const POSIX_ROOTS: &[&str] = &[
    "Applications",
    "Library",
    "Users",
    "Volumes",
    "etc",
    "home",
    "media",
    "mnt",
    "opt",
    "private",
    "root",
    "srv",
    "tmp",
    "usr",
    "var",
];

const STOPS: &str = "<>\"'`|*?、。，．「」『』（）()[]{}【】";

fn bad_char(c: char) -> bool {
    c.is_control() || "<>\"|*?".contains(c)
}

fn is_drive(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() > 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn is_unc(text: &str) -> bool {
    let Some(rest) = text.strip_prefix(r"\\") else {
        return false;
    };
    let mut parts = rest.split('\\');
    matches!(
        (parts.next(), parts.next()),
        (Some(host), Some(share)) if !host.is_empty() && !share.is_empty()
    )
}

fn is_posix(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('/') else {
        return false;
    };
    let root = rest.split('/').next().unwrap_or_default();
    POSIX_ROOTS.contains(&root)
}

fn is_home(text: &str) -> bool {
    text.strip_prefix("~/").is_some_and(|rest| !rest.is_empty())
}

fn unquoted(text: &str) -> &str {
    let text = text.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = text.strip_prefix(quote).and_then(|t| t.strip_suffix(quote)) {
            return inner;
        }
    }
    text
}

pub fn path_of(text: &str, kinds: Kinds) -> Option<&str> {
    let text = unquoted(text);
    if text.is_empty() || text.contains("://") || text.chars().any(bad_char) {
        return None;
    }
    let ok = (kinds.windows && (is_drive(text) || is_unc(text)))
        || (kinds.posix && is_posix(text))
        || (kinds.home && is_home(text));
    ok.then_some(text)
}

fn starts_here(text: &str, at: usize, kinds: Kinds) -> bool {
    let before = text[..at].chars().next_back();
    let rest = &text[at..];
    let glued = |c: char| c.is_ascii_alphanumeric() || "/\\:.~-_".contains(c);
    if before.is_some_and(glued) {
        return false;
    }
    (kinds.windows && (is_drive(rest) || rest.starts_with(r"\\")))
        || (kinds.posix && rest.starts_with('/'))
        || (kinds.home && rest.starts_with("~/"))
}

fn cut_before_words(path: &str) -> &str {
    let last = path.rfind(['\\', '/']).map_or(0, |at| at + 1);
    let name = &path[last..];
    let mut chars = name.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c != '.' {
            continue;
        }
        let ext_start = at + 1;
        let mut ext_end = ext_start;
        while let Some(&(i, c)) = chars.peek() {
            if c.is_ascii_alphanumeric() {
                ext_end = i + c.len_utf8();
                chars.next();
            } else {
                break;
            }
        }
        let after = name[ext_end..].chars().next();
        if ext_end > ext_start && after.is_some_and(|c| !c.is_ascii()) {
            return &path[..last + ext_end];
        }
    }
    path
}

pub fn find(text: &str, kinds: Kinds) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let c = text[at..].chars().next().unwrap_or_default();
        if !starts_here(text, at, kinds) {
            at += c.len_utf8();
            continue;
        }
        let end = text[at..]
            .find(|c: char| c.is_whitespace() || STOPS.contains(c))
            .map_or(text.len(), |n| at + n);
        let written = text[at..end].trim_end_matches(['.', ',', ':', ';', '!']);
        let written = cut_before_words(written).trim_end_matches(['\\', '/']);
        match path_of(written, kinds) {
            Some(path) if path.len() == written.len() => {
                found.push(at..at + written.len());
                at += written.len().max(1);
            }
            _ => at = end.max(at + c.len_utf8()),
        }
    }
    found
}

pub fn url(path: &str) -> String {
    let mut out = String::from(PREFIX);
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn of_url(url: &str) -> Option<String> {
    let encoded = url.strip_prefix(PREFIX)?;
    let mut bytes = Vec::with_capacity(encoded.len());
    let mut rest = encoded.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        if byte == b'%' {
            let hex = std::str::from_utf8(tail.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
            rest = &tail[2..];
        } else {
            bytes.push(byte);
            rest = tail;
        }
    }
    String::from_utf8(bytes)
        .ok()
        .filter(|path| !path.is_empty())
}

pub fn is_folder(path: &str) -> bool {
    let name = path
        .trim_end_matches(['\\', '/'])
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or_default();
    path.ends_with(['\\', '/']) || !name.trim_start_matches('.').contains('.')
}

pub fn local(
    path: &str,
    windows: bool,
    distro: Option<&str>,
    home: Option<&str>,
) -> Option<String> {
    if windows {
        if is_drive(path) || is_unc(path) {
            return Some(path.replace('/', "\\"));
        }
        let rest = path.strip_prefix('/')?;
        if let Some(mounted) = rest.strip_prefix("mnt/") {
            let mut parts = mounted.splitn(2, '/');
            let drive = parts.next().unwrap_or_default();
            if drive.len() == 1 && drive.chars().all(|c| c.is_ascii_alphabetic()) {
                let inner = parts.next().unwrap_or_default().replace('/', "\\");
                return Some(format!("{}:\\{inner}", drive.to_ascii_uppercase()));
            }
        }
        return distro
            .map(|distro| format!(r"\\wsl.localhost\{distro}\{}", rest.replace('/', "\\")));
    }
    if let Some(rest) = path.strip_prefix("~/") {
        return home.map(|home| format!("{}/{rest}", home.trim_end_matches('/')));
    }
    path.starts_with('/').then(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: Kinds = Kinds {
        windows: true,
        posix: true,
        home: false,
    };
    const UNIX: Kinds = Kinds {
        windows: false,
        posix: true,
        home: true,
    };

    fn found(text: &str, kinds: Kinds) -> Vec<&str> {
        find(text, kinds).into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn each_os_reads_the_paths_it_can_open() {
        assert_eq!(Kinds::on(true, Some("q7xk2mvp")), WINDOWS);
        assert!(!Kinds::on(true, None).posix);
        assert_eq!(Kinds::on(false, Some("q7xk2mvp")), UNIX);
    }

    #[test]
    fn a_whole_code_span_is_a_path_when_it_names_a_place_on_the_disk() {
        assert_eq!(
            path_of(r"C:\Users\q7xk2mvp\Downloads\k3vn8rtc.pdf", WINDOWS),
            Some(r"C:\Users\q7xk2mvp\Downloads\k3vn8rtc.pdf")
        );
        assert_eq!(
            path_of(r#""D:\q7xk2mvp folder\a.txt""#, WINDOWS),
            Some(r"D:\q7xk2mvp folder\a.txt")
        );
        assert_eq!(
            path_of(r"\\wsl.localhost\q7xk2mvp\home\k3vn8rtc", WINDOWS),
            Some(r"\\wsl.localhost\q7xk2mvp\home\k3vn8rtc")
        );
        assert_eq!(
            path_of("/home/q7xk2mvp/a.pdf", UNIX),
            Some("/home/q7xk2mvp/a.pdf")
        );
        assert_eq!(path_of("~/q7xk2mvp", UNIX), Some("~/q7xk2mvp"));
        assert_eq!(path_of("/v1/models", UNIX), None);
        assert_eq!(path_of("C:\\q7xk2mvp", UNIX), None);
        assert_eq!(path_of("~/q7xk2mvp", WINDOWS), None);
        assert_eq!(path_of("/tmp/*.log", UNIX), None);
        assert_eq!(path_of("q7xk2mvp/a.txt", UNIX), None);
    }

    #[test]
    fn a_path_in_a_sentence_ends_where_the_words_begin() {
        assert_eq!(
            found(r"吾輩は C:\Users\q7xk2mvp\k3vn8rtc.pdf である。", WINDOWS),
            [r"C:\Users\q7xk2mvp\k3vn8rtc.pdf"]
        );
        assert_eq!(
            found(r"吾輩はC:\q7xk2mvp\名前.pdfはまだ無い", WINDOWS),
            [r"C:\q7xk2mvp\名前.pdf"]
        );
        assert_eq!(
            found(
                "「/mnt/c/q7xk2mvp/k3vn8rtc」とんと /tmp/y9fz3wqd.txt.",
                WINDOWS
            ),
            ["/mnt/c/q7xk2mvp/k3vn8rtc", "/tmp/y9fz3wqd.txt"]
        );
        assert_eq!(
            found("~/q7xk2mvp 吾輩は and/or 猫である 1/2", UNIX),
            ["~/q7xk2mvp"]
        );
        assert_eq!(
            found(r"吾輩は C:\q7xk2mvp\ である", WINDOWS),
            [r"C:\q7xk2mvp"]
        );
        assert!(found("https://q7xk2mvp.example/home/a", UNIX).is_empty());
    }

    #[test]
    fn the_link_keeps_the_path_as_written() {
        let path = r"C:\Users\q7xk2mvp\名前 (1).pdf";
        let link = url(path);
        assert!(link.starts_with(PREFIX));
        assert!(!link.contains([' ', '(', ')', '\\']));
        assert_eq!(of_url(&link).as_deref(), Some(path));
        assert_eq!(of_url("malakt-mahoz://ref/task/q7xk2mvp"), None);
    }

    #[test]
    fn a_name_without_an_extension_is_a_folder() {
        assert!(is_folder(r"C:\Users\q7xk2mvp"));
        assert!(is_folder("/home/q7xk2mvp/k3vn8rtc/"));
        assert!(is_folder("/home/q7xk2mvp/.k3vn8rtc"));
        assert!(!is_folder(r"C:\q7xk2mvp\a.pdf"));
    }

    #[test]
    fn windows_opens_linux_paths_through_wsl() {
        assert_eq!(
            local("/mnt/c/Users/q7xk2mvp/a.pdf", true, None, None).as_deref(),
            Some(r"C:\Users\q7xk2mvp\a.pdf")
        );
        assert_eq!(
            local("/home/q7xk2mvp/a.pdf", true, Some("k3vn8rtc"), None).as_deref(),
            Some(r"\\wsl.localhost\k3vn8rtc\home\q7xk2mvp\a.pdf")
        );
        assert_eq!(local("/home/q7xk2mvp", true, None, None), None);
        assert_eq!(
            local("C:/q7xk2mvp/a.pdf", true, None, None).as_deref(),
            Some(r"C:\q7xk2mvp\a.pdf")
        );
    }

    #[test]
    fn macos_and_linux_open_their_own_paths() {
        assert_eq!(
            local("~/q7xk2mvp/a.pdf", false, None, Some("/home/k3vn8rtc")).as_deref(),
            Some("/home/k3vn8rtc/q7xk2mvp/a.pdf")
        );
        assert_eq!(
            local("/tmp/q7xk2mvp", false, Some("k3vn8rtc"), None).as_deref(),
            Some("/tmp/q7xk2mvp")
        );
    }

    #[test]
    fn a_path_does_not_start_inside_a_word_and_keeps_hidden_names_and_double_extensions() {
        assert!(found("q7xk2mvp/tmp/a.txt である", UNIX).is_empty());
        assert_eq!(
            found("猫は ~/.q7xk2mvp と /tmp/k3vn8rtc.tar.gz を", UNIX),
            ["~/.q7xk2mvp", "/tmp/k3vn8rtc.tar.gz"]
        );
    }
}
