use malakt_words::say;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::os::{runs, MINIMUM};
use crate::{
    commit_of, lock, newer, parse, staged, tag_in, title, write_from, write_ready, Error, Lock,
    Release, Running, Source, Staged,
};

const SUMS: &str = "SHA256SUMS";
const MAX_ARCHIVE: u64 = 512 * 1024 * 1024;
pub(crate) const COMPANIONS: [&str; 3] = ["malakt.exe", "malakt", "malakt-mahoz.com"];
const PAYLOADS: [&str; 3] = ["Malakt Mahoz.app", "malakt-mahoz.exe", "malakt-mahoz"];

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .user_agent(concat!("malakt-mahoz/", env!("CARGO_PKG_VERSION")))
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

fn get(url: &str, timeout: Duration) -> Result<ureq::http::Response<ureq::Body>, Error> {
    agent(timeout)
        .get(url)
        .header("accept", "application/vnd.github+json")
        .call()
        .map_err(|e| Error::Offline(say!("{url} に接続できませんでした: {e}", url, e)))
}

fn text(url: &str) -> Result<(u16, String), Error> {
    let mut response = get(url, Duration::from_secs(30))?;
    let status = response.status().as_u16();
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|e| Error::Offline(say!("{url} の返事を読めませんでした: {e}", url, e)))?;
    Ok((status, body))
}

fn extension(platform: &str) -> &'static str {
    match platform.split('-').next() {
        Some("windows") => "zip",
        Some("ios") => "ipa",
        _ => "tar.gz",
    }
}

fn archive_name(version: &str, platform: &str) -> String {
    format!("malakt-mahoz-v{version}-{platform}.{}", extension(platform))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Looked {
    Newer(Release),
    Newest,
    NoRelease,
    NeedsNewerOs(String),
    NoFile(String),
}

fn asset_url(source: &Source, release: &serde_json::Value, name: &str) -> Option<String> {
    release["assets"]
        .as_array()?
        .iter()
        .find(|asset| asset["name"] == name)?["browser_download_url"]
        .as_str()
        .filter(|url| url.starts_with(&source.downloads))
        .map(str::to_owned)
}

fn os_is_enough(
    source: &Source,
    release: &serde_json::Value,
    platform: &str,
) -> Result<bool, Error> {
    let Some(url) = asset_url(source, release, MINIMUM) else {
        return Ok(true);
    };
    let (status, minimums) = text(&url)?;
    if !(200..300).contains(&status) {
        return Err(Error::Offline(say!(
            "{url} が {status} を返しました",
            url,
            status
        )));
    }
    Ok(runs(&minimums, platform, source.os.as_deref()))
}

fn json(url: &str) -> Result<Option<serde_json::Value>, Error> {
    let (status, body) = text(url)?;
    if status == 404 {
        return Ok(None);
    }
    if !(200..300).contains(&status) {
        return Err(Error::Offline(say!(
            "{url} が {status} を返しました",
            url,
            status
        )));
    }
    serde_json::from_str(&body)
        .map(Some)
        .map_err(|e| Error::Offline(say!("{url} の返事が読めません: {e}", url, e)))
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Order {
    Ahead,
    Same,
    Other,
}

fn order(source: &Source, from: &str, to: &str) -> Result<Order, Error> {
    let url = format!("{}{from}...{to}?per_page=1", source.compare);
    Ok(
        match json(&url)?.as_ref().and_then(|v| v["status"].as_str()) {
            Some("ahead") => Order::Ahead,
            Some("identical") => Order::Same,
            _ => Order::Other,
        },
    )
}

fn early(source: &Source, running: &Running, platform: &str) -> Result<Option<Release>, Error> {
    let Some(list) = json(&source.releases)? else {
        return Ok(None);
    };
    let archive = archive_name_early(platform);
    let sums = format!("{archive}.sha256");
    let found = list.as_array().into_iter().flatten().filter_map(|release| {
        if release["draft"] == true || release["prerelease"] != true {
            return None;
        }
        let (name, count) = release["tag_name"].as_str()?.rsplit_once(".rc-")?;
        let order = (parse(name.split_once('-')?.0), count.parse::<u32>().ok()?);
        let commit = commit_of(release["target_commitish"].as_str()?)?;
        Some((
            order,
            release,
            commit,
            asset_url(source, release, &archive)?,
            asset_url(source, release, &sums)?,
        ))
    });
    let found = found.max_by_key(|(order, ..)| *order);
    let Some((_, release, commit, archive_url, sums_url)) = found else {
        return Ok(None);
    };
    if running.commit.as_deref() == Some(commit)
        || order(source, &running.position(), commit)? != Order::Ahead
        || !os_is_enough(source, release, platform)?
    {
        return Ok(None);
    }
    Ok(Some(Release {
        version: commit.to_owned(),
        archive,
        archive_url,
        sums_url,
    }))
}

pub fn look_from(source: &Source, running: &Running, platform: &str) -> Result<Looked, Error> {
    let looked = look(source, &running.version, platform)?;
    let (Looked::Newer(release), Some(commit)) = (&looked, &running.commit) else {
        return Ok(looked);
    };
    let tag = format!("v{}", release.version);
    Ok(match order(source, commit, &tag)? {
        Order::Ahead | Order::Same => looked,
        Order::Other => Looked::Newest,
    })
}

pub fn look(source: &Source, current: &str, platform: &str) -> Result<Looked, Error> {
    let (status, body) = text(&source.latest)?;
    if status == 404 {
        return Ok(Looked::NoRelease);
    }
    if !(200..300).contains(&status) {
        return Err(Error::Offline(say!(
            "{url} が {status} を返しました",
            url = source.latest,
            status
        )));
    }
    let value: serde_json::Value = serde_json::from_str(&body).map_err(|e| {
        Error::Offline(say!(
            "{url} の返事が読めません: {e}",
            url = source.latest,
            e
        ))
    })?;
    if value["draft"] == true || value["prerelease"] == true {
        return Ok(Looked::NoRelease);
    }
    let Some(tag) = value["tag_name"].as_str() else {
        return Ok(Looked::NoRelease);
    };
    let version = tag.strip_prefix('v').unwrap_or(tag);
    if !newer(version, current) {
        return Ok(Looked::Newest);
    }
    let archive = archive_name(version, platform);
    let url_of = |name: &str| asset_url(source, &value, name);
    if !os_is_enough(source, &value, platform)? {
        return Ok(Looked::NeedsNewerOs(version.to_owned()));
    }
    Ok(match (url_of(&archive), url_of(SUMS)) {
        (Some(archive_url), Some(sums_url)) => Looked::Newer(Release {
            version: version.to_owned(),
            archive,
            archive_url,
            sums_url,
        }),
        _ => Looked::NoFile(version.to_owned()),
    })
}

fn archive_name_early(platform: &str) -> String {
    format!("malakt-mahoz-early-{platform}.{}", extension(platform))
}

pub fn latest(source: &Source, current: &str, platform: &str) -> Result<Option<Release>, Error> {
    Ok(match look(source, current, platform)? {
        Looked::Newer(release) => Some(release),
        _ => None,
    })
}

fn hold(dir: &Path) -> Result<Option<Lock>, Error> {
    lock(dir).map_err(|e| {
        Error::Failed(say!(
            "新しいバージョンを置く場所（{dir}）を使えませんでした: {e}",
            dir = dir.display(),
            e
        ))
    })
}

fn stage_from(release: &Release, running: &Running, dir: &Path) -> Result<Staged, Error> {
    let staged = stage(release, dir)?;
    if let Err(e) = write_from(dir, &running.position(), tag_in(&release.archive_url)) {
        let _ = std::fs::remove_dir_all(dir);
        return Err(Error::Failed(say!(
            "{version} を入れる準備ができませんでした。{what}: {e}",
            version = title(&release.version),
            what = say!("{place} に目印を書けませんでした", place = dir.display()),
            e
        )));
    }
    Ok(staged)
}

pub fn prepare(
    release: &Release,
    running: impl Into<Running>,
    dir: &Path,
) -> Result<Option<Staged>, Error> {
    let running = running.into();
    let Some(_lock) = hold(dir)? else {
        return Ok(None);
    };
    match staged(dir, running.clone()) {
        Some(found) if found.version == release.version => Ok(Some(found)),
        _ => stage_from(release, &running, dir).map(Some),
    }
}

pub fn offer(
    source: &Source,
    running: &Running,
    platform: &str,
    skipped: Option<&str>,
) -> Result<Option<Release>, Error> {
    let wanted = |release: &Release| skipped != Some(release.version.as_str());
    let early = if running.early {
        early(source, running, platform)?.filter(wanted)
    } else {
        None
    };
    let release = match look_from(source, running, platform)? {
        Looked::Newer(release) => Some(release).filter(wanted),
        _ => None,
    };
    let (Some(early), Some(release)) = (&early, &release) else {
        return Ok(early.or(release));
    };
    let tag = format!("v{}", release.version);
    Ok(Some(match order(source, &early.version, &tag)? {
        Order::Ahead | Order::Same => release.clone(),
        Order::Other => early.clone(),
    }))
}

pub fn check(
    source: &Source,
    running: impl Into<Running>,
    platform: &str,
    skipped: Option<&str>,
    dir: &Path,
) -> Result<Option<Staged>, Error> {
    let running = running.into();
    let Some(_lock) = hold(dir)? else {
        return Ok(None);
    };
    let held = staged(dir, running.clone());
    let newest = offer(source, &running, platform, skipped);
    let Some(held) = held else {
        return newest?
            .map(|release| stage_from(&release, &running, dir))
            .transpose();
    };
    match newest {
        Ok(Some(release)) if release.version != held.version => {
            match stage_over(&release, &running, dir) {
                Err(Error::Offline(_)) => Ok(Some(held)),
                staged => staged.map(Some),
            }
        }
        Ok(_) | Err(Error::Offline(_)) => Ok(Some(held)),
        Err(error) => Err(error),
    }
}

fn stage_over(release: &Release, running: &Running, dir: &Path) -> Result<Staged, Error> {
    let next = dir.with_extension("next");
    let staged = stage_from(release, running, &next)?;
    std::fs::remove_dir_all(dir)
        .and_then(|()| std::fs::rename(&next, dir))
        .map_err(|e| {
            Error::Failed(say!(
                "{version} を入れる準備ができませんでした。{what}: {e}",
                version = title(&release.version),
                what = say!("{place} に置けませんでした", place = dir.display()),
                e
            ))
        })?;
    Ok(Staged {
        payload: dir
            .join("payload")
            .join(staged.payload.file_name().unwrap_or_default()),
        dir: dir.to_owned(),
        ..staged
    })
}

fn expected_hash(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.split_once(char::is_whitespace)?;
        let file = file.trim_start().trim_start_matches('*');
        (file == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

fn download(url: &str, to: &Path) -> Result<String, Error> {
    let mut response = get(url, Duration::from_secs(30 * 60))?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(Error::Offline(say!(
            "{url} が {status} を返しました",
            url,
            status
        )));
    }
    let disk = |e: std::io::Error| {
        Error::Failed(say!(
            "新しいバージョンを {path} に保存できませんでした: {e}",
            path = to.display(),
            e
        ))
    };
    let mut file = std::fs::File::create(to).map_err(disk)?;
    let mut reader = response
        .body_mut()
        .with_config()
        .limit(MAX_ARCHIVE)
        .reader();
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = reader
            .read(&mut buffer)
            .map_err(|e| Error::Offline(say!("{url} を最後まで読めませんでした: {e}", url, e)))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        file.write_all(&buffer[..n]).map_err(disk)?;
    }
    file.flush().map_err(disk)?;
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn unpack(archive: &Path, name: &str, into: &Path) -> Result<(), String> {
    let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    if name.ends_with(".zip") {
        zip::ZipArchive::new(file)
            .and_then(|mut zip| zip.extract(into))
            .map_err(|e| e.to_string())
    } else {
        tar::Archive::new(flate2::read::GzDecoder::new(file))
            .unpack(into)
            .map_err(|e| e.to_string())
    }
}

fn find_payload(unpacked: &Path) -> Option<PathBuf> {
    let tops = std::fs::read_dir(unpacked).ok()?;
    tops.flatten().find_map(|top| {
        PAYLOADS
            .iter()
            .map(|name| top.path().join(name))
            .find(|path| path.exists())
    })
}

pub fn stage(release: &Release, dir: &Path) -> Result<Staged, Error> {
    let result = stage_into(release, dir);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(dir);
    }
    result
}

fn stage_into(release: &Release, dir: &Path) -> Result<Staged, Error> {
    let place = dir.display();
    let disk = |what: String, e: std::io::Error| {
        Error::Failed(say!(
            "{version} を入れる準備ができませんでした。{what}: {e}",
            version = title(&release.version),
            what,
            e
        ))
    };
    if dir.exists() {
        std::fs::remove_dir_all(dir)
            .map_err(|e| disk(say!("{place} を空にできませんでした", place), e))?;
    }
    std::fs::create_dir_all(dir).map_err(|e| disk(say!("{place} を作れませんでした", place), e))?;

    let (status, sums) = text(&release.sums_url)?;
    if !(200..300).contains(&status) {
        return Err(Error::Offline(say!(
            "{url} が {status} を返しました",
            url = release.sums_url,
            status
        )));
    }
    let expected = expected_hash(&sums, &release.archive).ok_or_else(|| {
        Error::Failed(say!(
            "{version} の {sums} に {file} のハッシュがありません。",
            version = title(&release.version),
            sums = SUMS,
            file = release.archive
        ))
    })?;
    let archive = dir.join("archive");
    let actual = download(&release.archive_url, &archive)?;
    if actual != expected {
        return Err(Error::Failed(say!(
            "{version} の {file} が {sums} と合いません。更新を取りやめました。",
            version = title(&release.version),
            file = release.archive,
            sums = SUMS
        )));
    }

    let unpacked = dir.join("unpacked");
    unpack(&archive, &release.archive, &unpacked).map_err(|e| {
        Error::Failed(say!(
            "{version} の {file} を取り出せませんでした: {e}",
            version = title(&release.version),
            file = release.archive,
            e
        ))
    })?;
    let found = find_payload(&unpacked).ok_or_else(|| {
        Error::Failed(say!(
            "{version} の {file} にアプリが入っていません。",
            version = title(&release.version),
            file = release.archive
        ))
    })?;
    let name = found
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_owned();
    let payload = dir.join("payload").join(&name);
    std::fs::create_dir_all(dir.join("payload"))
        .map_err(|e| disk(say!("{place} に置けませんでした", place), e))?;
    for name in COMPANIONS {
        let beside = found.with_file_name(name);
        if beside.is_file() {
            std::fs::rename(&beside, payload.with_file_name(name))
                .map_err(|e| disk(say!("{place} に置けませんでした", place), e))?;
        }
    }
    std::fs::rename(&found, &payload)
        .map_err(|e| disk(say!("{place} に置けませんでした", place), e))?;
    std::fs::remove_file(&archive)
        .map_err(|e| disk(say!("{place} のアーカイブを消せませんでした", place), e))?;
    std::fs::remove_dir_all(&unpacked)
        .map_err(|e| disk(say!("{place} を片付けられませんでした", place), e))?;
    write_ready(dir, &release.version, &name)
        .map_err(|e| disk(say!("{place} に目印を書けませんでした", place), e))?;
    Ok(Staged {
        version: release.version.clone(),
        dir: dir.to_owned(),
        payload,
    })
}

#[cfg(test)]
mod tests {
    use super::expected_hash;

    #[test]
    fn hashes_are_read_from_either_sha256sum_format() {
        let hash = "A".repeat(64);
        let sums = format!("{hash} *a.zip\n{}  b.tar.gz\nshort  c\n", "b".repeat(64));
        assert_eq!(expected_hash(&sums, "a.zip"), Some("a".repeat(64)));
        assert_eq!(expected_hash(&sums, "b.tar.gz"), Some("b".repeat(64)));
        assert_eq!(expected_hash(&sums, "c"), None);
        assert_eq!(expected_hash(&sums, "d"), None);
    }
}
