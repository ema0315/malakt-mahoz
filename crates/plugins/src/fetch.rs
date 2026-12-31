use malakt_words::say;
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use url::{Host, Url};

use crate::discover::{read_with, Assets, ORIGIN};
use crate::manifest::{Manifest, FILE};

pub const MAX_FILE: u64 = 32 * 1024 * 1024;
const MAX_ALL: u64 = 48 * 1024 * 1024;
const MAX_LIST: u64 = 16 * 1024 * 1024;
const MAX_MOVES: usize = 5;
const JSON: &str = "application/vnd.github+json";
const SHA: &str = "application/vnd.github.sha";
const ANY: &str = "*/*";

#[derive(Debug, Clone, Default)]
pub struct Reply {
    pub status: u16,
    pub location: Option<String>,
    pub body: Vec<u8>,
}

pub type Send<'a> = &'a dyn Fn(&Url, &str, u64) -> Result<Reply, String>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    pub url: String,
    #[serde(default)]
    pub version: Option<String>,
    pub revision: String,
    #[serde(default)]
    pub landed: Option<String>,
    pub hash: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
}

impl Origin {
    pub fn same_place(&self, other: &Origin) -> bool {
        let key = |origin: &Origin| Place::of(&origin.url).map(|place| place.key());
        matches!((key(self), key(other)), (Ok(a), Ok(b)) if a == b)
    }

    pub fn short_revision(&self) -> &str {
        self.revision.get(..12).unwrap_or(&self.revision)
    }

    pub fn shown_version(&self) -> String {
        match &self.version {
            Some(version) if *version != self.revision => {
                format!("{version} ({})", self.short_revision())
            }
            _ => self.short_revision().to_owned(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Fetched {
    pub manifest: Manifest,
    pub assets: Assets,
    pub files: Vec<(String, Vec<u8>)>,
    pub origin: Origin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    Gist {
        id: String,
        revision: Option<String>,
        file: Option<String>,
    },
    Repo {
        owner: String,
        repo: String,
        reference: String,
        path: Vec<String>,
    },
    File(Url),
}

fn is_revision(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn slug(file: &str) -> String {
    let part = |c: char| match c.is_ascii_alphanumeric() || c == '_' {
        true => c.to_ascii_lowercase(),
        false => '-',
    };
    file.chars().map(part).collect()
}

fn allowed(url: &Url) -> Result<(), String> {
    if url.scheme() != "https" {
        return Err(say!("https の URL だけを使えます: {url}", url));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(say!("ユーザー名やパスワードの入った URL は使えません").into());
    }
    let public = match url.host() {
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            let inside = ["localhost", "local", "internal", "home.arpa"];
            name.contains('.')
                && !inside
                    .iter()
                    .any(|end| name == *end || name.ends_with(&format!(".{end}")))
        }
        _ => false,
    };
    if !public {
        return Err(say!(
            "インターネットのホストではありません: {host}",
            host = url.host_str().unwrap_or_default()
        ));
    }
    Ok(())
}

impl Place {
    fn of(text: &str) -> Result<Place, String> {
        let url =
            Url::parse(text.trim()).map_err(|_| say!("URL を確認してください: {text}", text))?;
        allowed(&url)?;
        let wrong = || say!("プラグインのファイルの URL を確認してください: {url}", url);
        let parts: Vec<String> = url
            .path_segments()
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .map(|part| percent_decode_str(part).decode_utf8_lossy().into_owned())
            .collect();
        let words: Vec<&str> = parts.iter().map(String::as_str).collect();
        let owned = |list: &[&str]| list.iter().map(|part| (*part).to_owned()).collect();
        let repo = |owner: &str, repo: &str, reference: &str, path: Vec<String>| Place::Repo {
            owner: owner.to_owned(),
            repo: repo.trim_end_matches(".git").to_owned(),
            reference: reference.to_owned(),
            path,
        };
        let under = |folder: &[&str]| {
            let mut path: Vec<String> = owned(folder);
            path.push(FILE.to_owned());
            path
        };
        Ok(match url.host_str().unwrap_or_default() {
            "gist.github.com" => {
                let (id, revision) = match words[..] {
                    [_, id, revision] if is_revision(revision) => (id, Some(revision.to_owned())),
                    [_, id] | [id] => (id, None),
                    _ => return Err(wrong()),
                };
                let file = url.fragment().and_then(|f| f.strip_prefix("file-"));
                Place::Gist {
                    id: id.to_owned(),
                    revision,
                    file: file.map(str::to_owned),
                }
            }
            "gist.githubusercontent.com" => {
                let (id, revision, file) = match words[..] {
                    [_, id, "raw", revision, file] => (id, Some(revision), Some(file)),
                    [_, id, "raw", last] if is_revision(last) => (id, Some(last), None),
                    [_, id, "raw", file] => (id, None, Some(file)),
                    [_, id, "raw"] => (id, None, None),
                    _ => return Err(wrong()),
                };
                Place::Gist {
                    id: id.to_owned(),
                    revision: revision.map(str::to_owned),
                    file: file.map(slug),
                }
            }
            "github.com" => match &words[..] {
                [owner, name] => repo(owner, name, "HEAD", under(&[])),
                [owner, name, "tree", reference, folder @ ..] => {
                    repo(owner, name, reference, under(folder))
                }
                [owner, name, "commit", reference] => repo(owner, name, reference, under(&[])),
                [owner, name, "releases", "tag", tag] => repo(owner, name, tag, under(&[])),
                [owner, name, "blob" | "raw", reference, path @ ..] if !path.is_empty() => {
                    repo(owner, name, reference, owned(path))
                }
                _ => Place::File(url),
            },
            "raw.githubusercontent.com" => match &words[..] {
                [owner, name, "refs", "heads" | "tags", reference, path @ ..]
                    if !path.is_empty() =>
                {
                    repo(owner, name, reference, owned(path))
                }
                [owner, name, reference, path @ ..] if !path.is_empty() => {
                    repo(owner, name, reference, owned(path))
                }
                _ => return Err(wrong()),
            },
            _ => Place::File(url),
        })
    }

    fn key(&self) -> String {
        match self {
            Place::Gist { id, .. } => format!("gist {id}"),
            Place::Repo {
                owner, repo, path, ..
            } => format!(
                "repo {} {} {}",
                owner.to_ascii_lowercase(),
                repo.to_ascii_lowercase(),
                path.join("/")
            ),
            Place::File(url) => format!("file {url}"),
        }
    }
}

fn address(host: &str, parts: &[&str]) -> Result<Url, String> {
    let mut url = Url::parse(&format!("https://{host}/")).map_err(|e| e.to_string())?;
    url.path_segments_mut()
        .map_err(|()| host.to_owned())?
        .clear()
        .extend(parts);
    Ok(url)
}

fn get(send: Send, from: &Url, accept: &str, max: u64) -> Result<(Vec<u8>, Url), String> {
    let mut url = from.clone();
    for _ in 0..=MAX_MOVES {
        allowed(&url)?;
        let reply = send(&url, accept, max)?;
        match (reply.status, reply.location) {
            (301 | 302 | 303 | 307 | 308, Some(to)) => {
                url = url
                    .join(&to)
                    .map_err(|_| say!("転送先の URL が正しくありません: {to}", to))?;
            }
            (200, _) if reply.body.len() as u64 > max => {
                return Err(say!("ファイルが大きすぎます: {url}", url));
            }
            (200, _) => return Ok((reply.body, url)),
            (404, _) => return Err(say!("見つかりません: {url}", url)),
            (403 | 429, _) if url.host_str() == Some("api.github.com") => {
                return Err(
                    say!("GitHub の取得の回数の上限です。時間をおいて試してください").into(),
                );
            }
            (status, _) => {
                return Err(say!(
                    "{url} を取得できませんでした: HTTP {status}",
                    url,
                    status
                ))
            }
        }
    }
    Err(say!("転送が多すぎます: {from}", from))
}

fn sha256(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

type Reach<'a> = Box<dyn Fn(&str) -> Result<Vec<u8>, String> + 'a>;

struct Opened<'a> {
    first: String,
    revision: String,
    landed: Option<String>,
    reach: Reach<'a>,
}

fn open_gist<'a>(
    send: Send<'a>,
    id: &str,
    revision: Option<&str>,
    file: Option<&str>,
) -> Result<Opened<'a>, String> {
    let mut parts = vec!["gists", id];
    parts.extend(revision);
    let (body, _) = get(send, &address("api.github.com", &parts)?, JSON, MAX_LIST)?;
    let gist: Value =
        serde_json::from_slice(&body).map_err(|e| say!("gist の情報を読めませんでした: {e}", e))?;
    let revision = match revision {
        Some(revision) => revision.to_owned(),
        None => gist["history"][0]["version"]
            .as_str()
            .filter(|text| is_revision(text))
            .ok_or(say!("gist のリビジョンを読めませんでした"))?
            .to_owned(),
    };
    let files = gist["files"].as_object().cloned().unwrap_or_default();
    let names: Vec<&String> = files.keys().collect();
    let tomls: Vec<&String> = names
        .iter()
        .copied()
        .filter(|name| name.ends_with(".toml"))
        .collect();
    let first = match (file, &tomls[..], &names[..]) {
        (Some(file), ..) => names.iter().copied().find(|name| slug(name) == file),
        (None, [one], _) | (None, [], [one]) => Some(*one),
        _ => names.iter().copied().find(|name| *name == FILE),
    };
    let first = first
        .ok_or(say!(
            "gist のプラグインのファイルが決まりません。ファイルの URL を指定してください"
        ))?
        .clone();
    let reach = move |name: &str| {
        let url = files
            .get(name)
            .and_then(|file| file["raw_url"].as_str())
            .and_then(|url| Url::parse(url).ok())
            .filter(|url| url.host_str() == Some("gist.githubusercontent.com"))
            .ok_or_else(|| say!("gist に {name} がありません", name))?;
        get(send, &url, ANY, MAX_FILE).map(|(body, _)| body)
    };
    Ok(Opened {
        first,
        revision,
        landed: None,
        reach: Box::new(reach),
    })
}

fn open_repo<'a>(
    send: Send<'a>,
    owner: String,
    repo: String,
    reference: &str,
    mut path: Vec<String>,
) -> Result<Opened<'a>, String> {
    let url = address(
        "api.github.com",
        &["repos", &owner, &repo, "commits", reference],
    )?;
    let (body, _) = get(send, &url, SHA, 1024)?;
    let revision = String::from_utf8_lossy(&body).trim().to_owned();
    if !is_revision(&revision) {
        return Err(say!(
            "GitHub のコミットを読めませんでした: {reference}",
            reference
        ));
    }
    let first = path.pop().unwrap_or_else(|| FILE.to_owned());
    let commit = revision.clone();
    let reach = move |name: &str| {
        let mut parts = vec![owner.as_str(), &repo, &commit];
        parts.extend(path.iter().map(String::as_str));
        parts.extend(name.split('/'));
        let url = address("raw.githubusercontent.com", &parts)?;
        get(send, &url, ANY, MAX_FILE).map(|(body, _)| body)
    };
    Ok(Opened {
        first,
        revision,
        landed: None,
        reach: Box::new(reach),
    })
}

fn open_file<'a>(send: Send<'a>, url: Url, version: Option<&str>) -> Result<Opened<'a>, String> {
    let (body, end) = get(send, &url, ANY, MAX_FILE)?;
    let revision = sha256(&body);
    if version.is_some_and(|version| !version.eq_ignore_ascii_case(&revision)) {
        return Err(say!(
            "中身が指定したバージョンと違います。今の SHA-256: {revision}",
            revision
        ));
    }
    let landed = (end.host_str() != url.host_str()).then(|| end.to_string());
    let reach = move |name: &str| match name {
        FILE => Ok(body.clone()),
        _ => Err(say!(
            "{name} を取得できません。この URL では 1 ファイルのプラグインだけを使えます",
            name
        )),
    };
    Ok(Opened {
        first: FILE.to_owned(),
        revision,
        landed,
        reach: Box::new(reach),
    })
}

pub fn safe_name(name: &str) -> Result<(), String> {
    let good = |part: &str| {
        let stem = part.split('.').next().unwrap_or_default();
        let stem = stem.trim_end().to_ascii_lowercase();
        let device = ["con", "prn", "aux", "nul"].contains(&stem.as_str())
            || (stem.len() == 4
                && (stem.starts_with("com") || stem.starts_with("lpt"))
                && stem.ends_with(|c: char| c.is_ascii_digit()));
        !part.is_empty()
            && !part.starts_with('.')
            && !part.ends_with(['.', ' '])
            && !part.contains(|c: char| c.is_control() || "\\:*?\"<>|".contains(c))
            && !device
    };
    match name.split('/').all(good) && !name.eq_ignore_ascii_case(ORIGIN) {
        true => Ok(()),
        false => Err(say!(
            "使えないファイル名です: {name}",
            name = name.escape_debug()
        )),
    }
}

pub fn fetch(send: Send, url: &str, version: &str) -> Result<Fetched, String> {
    let url = url.trim();
    let version = Some(version.trim()).filter(|version| !version.is_empty());
    let opened = match Place::of(url)? {
        Place::Gist { id, revision, file } => {
            if version.is_some_and(|version| !is_revision(version)) {
                return Err(say!("gist のバージョンは 40 文字のリビジョンにしてください").into());
            }
            let revision = version.map(str::to_owned).or(revision);
            open_gist(send, &id, revision.as_deref(), file.as_deref())?
        }
        Place::Repo {
            owner,
            repo,
            reference,
            path,
        } => open_repo(send, owner, repo, version.unwrap_or(&reference), path)?,
        Place::File(url) => open_file(send, url, version)?,
    };
    let files = std::cell::RefCell::new(Vec::<(String, Vec<u8>)>::new());
    let read = read_with(&|name, _| {
        safe_name(name)?;
        let there = if name == FILE { &opened.first } else { name };
        let body = (opened.reach)(there)?;
        let mut files = files.borrow_mut();
        let sum: u64 = files.iter().map(|(_, body)| body.len() as u64).sum();
        if sum + body.len() as u64 > MAX_ALL {
            return Err(say!("プラグインが大きすぎます").into());
        }
        files.push((name.to_owned(), body.clone()));
        Ok(body)
    })?;
    Ok(Fetched {
        origin: Origin {
            url: url.to_owned(),
            version: version.map(str::to_owned),
            revision: opened.revision,
            landed: opened.landed,
            hash: read.hash,
            left: Vec::new(),
        },
        manifest: read.manifest,
        assets: read.assets,
        files: files.into_inner(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    const REV: &str = "0a1b2c3d4e5f60718293a4b5c6d7e8f901234567";
    const OLD: &str = "76543210f9e8d7c6b5a4392817060f5e4d3c2b1a";
    const TOML: &str = "id = \"q7xk2mvp\"\nname = \"t4hz9w\"\nversion = \"1\"\napi = 1\nwasm_base64 = \"AGFzbQ==\"\n";

    struct Net {
        pages: HashMap<String, Reply>,
        asked: RefCell<Vec<String>>,
    }

    impl Net {
        fn new(pages: &[(&str, &str)]) -> Net {
            let page = |(url, body): &(&str, &str)| {
                let reply = match body.strip_prefix("-> ") {
                    Some(to) => Reply {
                        status: 302,
                        location: Some(to.to_owned()),
                        body: Vec::new(),
                    },
                    None => Reply {
                        status: 200,
                        location: None,
                        body: body.as_bytes().to_vec(),
                    },
                };
                ((*url).to_owned(), reply)
            };
            Net {
                pages: pages.iter().map(page).collect(),
                asked: RefCell::default(),
            }
        }

        fn fetch(&self, url: &str, version: &str) -> Result<Fetched, String> {
            let send = |url: &Url, _: &str, _: u64| {
                self.asked.borrow_mut().push(url.to_string());
                Ok(self
                    .pages
                    .get(url.as_str())
                    .cloned()
                    .unwrap_or_else(|| Reply {
                        status: 404,
                        ..Default::default()
                    }))
            };
            fetch(&send, url, version)
        }
    }

    fn gist(file: &str, raw: &str) -> String {
        serde_json::json!({
            "history": [{"version": REV}],
            "files": {file: {"raw_url": raw}, "n4rj9w.md": {"raw_url": raw}},
        })
        .to_string()
    }

    #[test]
    fn a_gist_is_fetched_at_its_latest_or_the_given_revision() {
        let new = "https://gist.githubusercontent.com/k3vn/7c2e/raw/b1/w5c8hz.toml";
        let old = "https://gist.githubusercontent.com/k3vn/7c2e/raw/b0/w5c8hz.toml";
        let older = TOML.replace("version = \"1\"", "version = \"0\"");
        let net = Net::new(&[
            (
                "https://api.github.com/gists/7c2e",
                &gist("w5c8hz.toml", new),
            ),
            (
                &format!("https://api.github.com/gists/7c2e/{OLD}"),
                &gist("w5c8hz.toml", old),
            ),
            (new, TOML),
            (old, &older),
        ]);
        let latest = net.fetch("https://gist.github.com/k3vn/7c2e", "").unwrap();
        assert_eq!(latest.origin.revision, REV);
        assert_eq!(latest.origin.version, None);
        assert_eq!(latest.origin.shown_version(), "0a1b2c3d4e5f");
        assert_eq!(latest.manifest.version, "1");
        assert_eq!(latest.files, [(FILE.to_owned(), TOML.into())]);
        let fixed = net.fetch("https://gist.github.com/k3vn/7c2e", OLD).unwrap();
        assert_eq!(fixed.origin.revision, OLD);
        assert_eq!(fixed.manifest.version, "0");
        assert!(latest.origin.same_place(&fixed.origin));
        let linked = format!("https://gist.github.com/k3vn/7c2e/{OLD}#file-w5c8hz-toml");
        assert_eq!(net.fetch(&linked, "").unwrap().manifest.version, "0");
        assert!(net
            .fetch("https://gist.github.com/k3vn/7c2e", "v1")
            .is_err());
    }

    #[test]
    fn a_repository_is_fetched_at_the_commit_of_the_tag_with_its_files() {
        let raw = format!("https://raw.githubusercontent.com/k3vn/w5c8hz/{REV}/n4%20rj");
        let two = TOML.replace("wasm_base64 = \"AGFzbQ==\"", "wasm = \"b/k9.wasm\"");
        let net = Net::new(&[
            ("https://api.github.com/repos/k3vn/w5c8hz/commits/v1", REV),
            ("https://api.github.com/repos/k3vn/w5c8hz/commits/main", REV),
            (&format!("{raw}/plugin.toml"), &two),
            (&format!("{raw}/b/k9.wasm"), "\0asm"),
            (&format!("{raw}/one.toml"), TOML),
        ]);
        let folder = "https://github.com/k3vn/w5c8hz/tree/main/n4%20rj";
        let tagged = net.fetch(folder, "v1").unwrap();
        assert_eq!(tagged.origin.revision, REV);
        assert_eq!(tagged.origin.version.as_deref(), Some("v1"));
        assert_eq!(tagged.origin.shown_version(), "v1 (0a1b2c3d4e5f)");
        assert_eq!(tagged.files[1], ("b/k9.wasm".to_owned(), b"\0asm".to_vec()));
        let one = "https://github.com/k3vn/w5c8hz/blob/main/n4%20rj/one.toml";
        assert_eq!(net.fetch(one, "").unwrap().files[0].0, FILE);
    }

    #[test]
    fn a_plain_file_is_fixed_by_its_sum() {
        let url = "https://q7xk2mvp.example/w5c8hz.toml";
        let net = Net::new(&[(url, TOML)]);
        let sum = sha256(TOML.as_bytes());
        assert_eq!(net.fetch(url, &sum).unwrap().origin.revision, sum);
        assert!(net.fetch(url, REV).unwrap_err().contains(&sum));
    }

    #[test]
    fn only_https_hosts_on_the_internet_are_asked_even_after_a_move() {
        let from = "https://q7xk2mvp.example/a.toml";
        for to in [
            "http://k3vn8rtc.example/a.toml",
            "https://127.0.0.1/a.toml",
            "https://[::1]/a.toml",
            "https://localhost/a.toml",
            "https://w5c8hz.local/a.toml",
            "https://w5c8hz/a.toml",
            "https://k3vn@k3vn8rtc.example/a.toml",
            "file:///a.toml",
        ] {
            let net = Net::new(&[(from, &format!("-> {to}")), (to, TOML)]);
            assert!(net.fetch(to, "").is_err(), "{to}");
            assert!(net.asked.borrow().is_empty(), "{to}");
            assert!(net.fetch(from, "").is_err(), "{to}");
            assert_eq!(*net.asked.borrow(), [from], "{to}");
        }
        let to = "https://k3vn8rtc.example/a.toml";
        let net = Net::new(&[(from, &format!("-> {to}")), (to, TOML)]);
        let moved = net.fetch(from, "").unwrap();
        assert_eq!(moved.origin.landed.as_deref(), Some(to));
        let net = Net::new(&[(from, &format!("-> {from}"))]);
        assert!(net.fetch(from, "").is_err());
        assert_eq!(net.asked.borrow().len(), MAX_MOVES + 1);
    }

    #[test]
    fn a_reply_larger_than_the_limit_is_refused() {
        let url = Url::parse("https://q7xk2mvp.example/a.toml").unwrap();
        let send = |_: &Url, _: &str, _: u64| {
            Ok(Reply {
                status: 200,
                body: vec![0; 8],
                ..Default::default()
            })
        };
        assert!(get(&send, &url, ANY, 8).is_ok());
        assert!(get(&send, &url, ANY, 7).is_err());
    }

    #[test]
    fn names_that_leave_the_folder_or_name_a_device_are_refused() {
        for good in ["plugin.wasm", "n4/k9.wasm", "吾輩.png"] {
            assert!(safe_name(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "../k9",
            "/k9",
            "n4//k9",
            "n4/..",
            "n4\\k9",
            "c:k9",
            "k9.",
            "nul.wasm",
            "COM1",
            "k9\u{1b}",
            ".k9",
            "source.json",
        ] {
            assert!(safe_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn names_with_hidden_characters_are_refused_and_not_repeated() {
        let url = "https://q7xk2mvp.example/a.toml";
        let toml = TOML.replace("t4hz9w", "t4\\u001b[2J\\u202ehz9w");
        let error = Net::new(&[(url, &toml)]).fetch(url, "").unwrap_err();
        assert!(malakt_words::is_plain_text(&error), "{error:?}");
    }

    #[test]
    fn a_raw_gist_url_names_a_revision_or_a_file() {
        let of = |last: &str| {
            Place::of(&format!(
                "https://gist.githubusercontent.com/k3vn/7c2e/raw/{last}"
            ))
            .unwrap()
        };
        let gist = |revision: Option<&str>, file: Option<&str>| Place::Gist {
            id: "7c2e".into(),
            revision: revision.map(str::to_owned),
            file: file.map(str::to_owned),
        };
        assert_eq!(of(REV), gist(Some(REV), None));
        assert_eq!(of("w5c8hz.toml"), gist(None, Some("w5c8hz-toml")));
        assert_eq!(of(&REV[1..]), gist(None, Some(&REV[1..])));
    }
}
