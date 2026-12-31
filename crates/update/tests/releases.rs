use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;

use malakt_update::{
    check, latest, look, offer, prepare, stage, staged, Error, Looked, Running, Source,
};
use sha2::{Digest, Sha256};

const LINUX: &str = "malakt-mahoz-v0.2.0-linux-x86_64.tar.gz";

fn serve_on(listener: TcpListener, routes: HashMap<String, Vec<u8>>) {
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buffer) {
                    Ok(n) if n > 0 => request.extend_from_slice(&buffer[..n]),
                    _ => break,
                }
            }
            let head = String::from_utf8_lossy(&request);
            let path = head.split_whitespace().nth(1).unwrap_or("/");
            let (status, body) = match routes.get(path) {
                Some(body) => ("200 OK", body.clone()),
                None => ("404 Not Found", b"{}".to_vec()),
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
        }
    });
}

fn serve(routes: HashMap<String, Vec<u8>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    serve_on(listener, routes);
    base
}

fn tar_gz(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    for (path, data, mode) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(*mode);
        header.set_cksum();
        builder.append_data(&mut header, path, *data).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (path, data) in files {
        writer
            .start_file(*path, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn sha256(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn release_server(version: &str, archive: &str, data: Vec<u8>, sums: Option<String>) -> Source {
    let sums = sums.unwrap_or_else(|| {
        format!(
            "{}  other.tar.gz\n{}  {archive}\n",
            "0".repeat(64),
            sha256(&data)
        )
    });
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let base = format!("http://127.0.0.1:{port}");
    let downloads = format!("{base}/download/");
    let json = serde_json::json!({
        "tag_name": format!("v{version}"),
        "draft": false,
        "prerelease": false,
        "assets": [
            { "name": archive, "browser_download_url": format!("{downloads}v{version}/{archive}") },
            { "name": "SHA256SUMS", "browser_download_url": format!("{downloads}v{version}/SHA256SUMS") },
        ],
    });
    let mut routes = HashMap::new();
    routes.insert("/latest".to_owned(), json.to_string().into_bytes());
    routes.insert(format!("/download/v{version}/{archive}"), data);
    routes.insert(
        format!("/download/v{version}/SHA256SUMS"),
        sums.into_bytes(),
    );
    serve_on(listener, routes);
    Source {
        latest: format!("{base}/latest"),
        releases: String::new(),
        compare: String::new(),
        downloads,
        os: None,
    }
}

fn linux_archive() -> Vec<u8> {
    tar_gz(&[
        (
            "malakt-mahoz-v0.2.0-linux-x86_64/README.md",
            b"readme",
            0o644,
        ),
        (
            "malakt-mahoz-v0.2.0-linux-x86_64/malakt-mahoz",
            b"new binary",
            0o755,
        ),
    ])
}

#[test]
fn a_newer_release_is_downloaded_checked_and_unpacked() {
    let source = release_server("0.2.0", LINUX, linux_archive(), None);
    let release = latest(&source, "0.1.0", "linux-x86_64").unwrap().unwrap();
    assert_eq!(release.version, "0.2.0");
    assert_eq!(release.archive, LINUX);

    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("update");
    std::fs::create_dir_all(dir.join("payload/older")).unwrap();
    let got = stage(&release, &dir).unwrap();
    assert_eq!(got.version, "0.2.0");
    assert_eq!(std::fs::read(&got.payload).unwrap(), b"new binary");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&got.payload)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
    }
    let mut left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, ["payload", "ready.json"]);
    assert_eq!(std::fs::read_dir(dir.join("payload")).unwrap().count(), 1);
    assert_eq!(staged(&dir, "0.1.0"), Some(got));
}

#[test]
fn an_archive_larger_than_a_megabyte_is_downloaded_whole() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let binary: Vec<u8> = std::iter::repeat_with(|| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed.to_le_bytes()
    })
    .take(256 * 1024)
    .flatten()
    .collect();
    let data = tar_gz(&[(
        "malakt-mahoz-v0.2.0-linux-x86_64/malakt-mahoz",
        &binary,
        0o755,
    )]);
    assert!(data.len() > 2 * 1024 * 1024 - 1024);
    let source = release_server("0.2.0", LINUX, data, None);
    let release = latest(&source, "0.1.0", "linux-x86_64").unwrap().unwrap();
    let root = tempfile::tempdir().unwrap();
    let got = stage(&release, &root.path().join("update")).unwrap();
    assert!(std::fs::read(&got.payload).unwrap() == binary);
}

#[test]
fn checking_stages_once_and_then_reuses_what_is_there() {
    let source = release_server("0.2.0", LINUX, linux_archive(), None);
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("update");
    let first = check(&source, "0.1.0", "linux-x86_64", None, &dir)
        .unwrap()
        .unwrap();
    assert_eq!(first.version, "0.2.0");
    let marker = std::fs::metadata(dir.join("ready.json"))
        .unwrap()
        .modified()
        .unwrap();
    let second = check(&source, "0.1.0", "linux-x86_64", None, &dir).unwrap();
    assert_eq!(second, Some(first));
    assert_eq!(
        std::fs::metadata(dir.join("ready.json"))
            .unwrap()
            .modified()
            .unwrap(),
        marker
    );
    let other = root.path().join("other");
    assert_eq!(
        check(&source, "0.1.0", "linux-x86_64", Some("0.2.0"), &other),
        Ok(None)
    );
    assert!(!other.exists());
}

#[test]
fn another_process_downloading_is_left_alone() {
    let source = release_server("0.2.0", LINUX, linux_archive(), None);
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("update");
    let held = std::fs::File::create(dir.with_extension("lock")).unwrap();
    held.lock().unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("archive"), b"half").unwrap();
    assert_eq!(
        check(&source, "0.1.0", "linux-x86_64", None, &dir),
        Ok(None)
    );
    assert_eq!(std::fs::read(dir.join("archive")).unwrap(), b"half");
    drop(held);
    let got = check(&source, "0.1.0", "linux-x86_64", None, &dir)
        .unwrap()
        .unwrap();
    assert_eq!(std::fs::read(&got.payload).unwrap(), b"new binary");
    assert!(!dir.join("archive").exists());
}

#[test]
fn the_same_or_an_older_release_is_ignored() {
    let source = release_server("0.2.0", LINUX, linux_archive(), None);
    assert_eq!(latest(&source, "0.2.0", "linux-x86_64"), Ok(None));
    assert_eq!(latest(&source, "0.3.0", "linux-x86_64"), Ok(None));
    assert_eq!(latest(&source, "0.1.0", "macos-aarch64"), Ok(None));
}

#[test]
fn looking_tells_why_there_is_nothing_to_install() {
    let source = release_server("0.2.0", LINUX, linux_archive(), None);
    let found = |current, platform| look(&source, current, platform).unwrap();
    assert!(matches!(found("0.1.0", "linux-x86_64"), Looked::Newer(_)));
    assert_eq!(found("0.2.0", "linux-x86_64"), Looked::Newest);
    let missing = Looked::NoFile("0.2.0".into());
    assert_eq!(found("0.1.0", "macos-aarch64"), missing);
}

#[test]
fn an_older_version_already_downloaded_is_replaced_by_the_release() {
    let source = release_server("0.2.0", LINUX, linux_archive(), None);
    let release = latest(&source, "0.1.0", "linux-x86_64").unwrap().unwrap();
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("update");
    let ready = r#"{"version":"0.1.5","payload":"malakt-mahoz"}"#;
    std::fs::create_dir_all(dir.join("payload")).unwrap();
    std::fs::write(dir.join("payload/malakt-mahoz"), "x7pq").unwrap();
    std::fs::write(dir.join("ready.json"), ready).unwrap();
    let got = prepare(&release, "0.1.0", &dir).unwrap().unwrap();
    assert_eq!(got.version, "0.2.0");
    assert_eq!(std::fs::read(got.payload).unwrap(), b"new binary");
}

#[test]
fn checking_again_swaps_an_older_fetched_version_for_the_newest() {
    let source = release_server("0.2.0", LINUX, linux_archive(), None);
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("update");
    let ready = r#"{"version":"0.1.5","payload":"malakt-mahoz"}"#;
    std::fs::create_dir_all(dir.join("payload")).unwrap();
    std::fs::write(dir.join("payload/malakt-mahoz"), "x7pq").unwrap();
    std::fs::write(dir.join("ready.json"), ready).unwrap();
    let offline = Source {
        latest: "http://127.0.0.1:9/latest".into(),
        ..source.clone()
    };
    let held = check(&offline, "0.1.0", "linux-x86_64", None, &dir)
        .unwrap()
        .unwrap();
    assert_eq!(held.version, "0.1.5");

    let got = check(&source, "0.1.0", "linux-x86_64", None, &dir)
        .unwrap()
        .unwrap();
    assert_eq!(got.version, "0.2.0");
    assert_eq!(std::fs::read(&got.payload).unwrap(), b"new binary");
    assert_eq!(staged(&dir, "0.1.0"), Some(got));
    assert!(!dir.with_extension("next").exists());
}

#[test]
fn a_release_that_needs_a_newer_os_is_left_alone() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let assets = [LINUX, "SHA256SUMS", "minimum-os"].map(
        |name| serde_json::json!({ "name": name, "browser_download_url": format!("{base}/{name}") }),
    );
    let json = serde_json::json!({ "tag_name": "v0.2.0", "assets": assets });
    serve_on(
        listener,
        HashMap::from([
            ("/latest".to_owned(), json.to_string().into_bytes()),
            (
                "/minimum-os".to_owned(),
                b"linux-x86_64 2.43\nmacos-aarch64 27.3.1\n".to_vec(),
            ),
        ]),
    );
    let on = |os: &str| {
        let source = Source {
            latest: format!("{base}/latest"),
            releases: String::new(),
            compare: String::new(),
            downloads: format!("{base}/"),
            os: Some(os.into()),
        };
        latest(&source, "0.1.0", "linux-x86_64").unwrap()
    };
    assert_eq!(on("2.42"), None);
    assert_eq!(on("2.43").unwrap().version, "0.2.0");
}

#[test]
fn no_release_yet_is_not_an_error() {
    let base = serve(HashMap::new());
    let source = Source {
        latest: format!("{base}/latest"),
        releases: String::new(),
        compare: String::new(),
        downloads: format!("{base}/download/"),
        os: None,
    };
    assert_eq!(latest(&source, "0.1.0", "linux-x86_64"), Ok(None));
}

#[test]
fn being_offline_is_quiet() {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let source = Source {
        latest: format!("http://127.0.0.1:{port}/latest"),
        releases: String::new(),
        compare: String::new(),
        downloads: format!("http://127.0.0.1:{port}/download/"),
        os: None,
    };
    assert!(matches!(
        latest(&source, "0.1.0", "linux-x86_64"),
        Err(Error::Offline(_))
    ));
}

#[test]
fn drafts_prereleases_and_files_from_elsewhere_are_ignored() {
    let asset =
        |name: &str, url: &str| serde_json::json!({ "name": name, "browser_download_url": url });
    let check = |json: serde_json::Value| {
        let mut routes = HashMap::new();
        routes.insert("/latest".to_owned(), json.to_string().into_bytes());
        let base = serve(routes);
        let source = Source {
            latest: format!("{base}/latest"),
            releases: String::new(),
            compare: String::new(),
            downloads: "https://releases.example/download/".into(),
            os: None,
        };
        latest(&source, "0.1.0", "linux-x86_64").unwrap()
    };
    let good = [
        asset(LINUX, "https://releases.example/download/v0.2.0/a.tar.gz"),
        asset(
            "SHA256SUMS",
            "https://releases.example/download/v0.2.0/SHA256SUMS",
        ),
    ];
    assert!(check(serde_json::json!({ "tag_name": "v0.2.0", "assets": good })).is_some());
    assert!(
        check(serde_json::json!({ "tag_name": "v0.2.0", "prerelease": true, "assets": good }))
            .is_none()
    );
    assert!(
        check(serde_json::json!({ "tag_name": "v0.2.0", "draft": true, "assets": good })).is_none()
    );
    let elsewhere = [
        asset(LINUX, "https://evil.example/a.tar.gz"),
        asset(
            "SHA256SUMS",
            "https://releases.example/download/v0.2.0/SHA256SUMS",
        ),
    ];
    assert!(check(serde_json::json!({ "tag_name": "v0.2.0", "assets": elsewhere })).is_none());
    assert!(
        check(serde_json::json!({ "tag_name": "v0.2.0", "assets": [good[0].clone()] })).is_none()
    );
}

#[test]
fn an_archive_that_does_not_match_its_hash_is_thrown_away() {
    let wrong = format!("{}  {LINUX}\n", "a".repeat(64));
    let source = release_server("0.2.0", LINUX, linux_archive(), Some(wrong));
    let release = latest(&source, "0.1.0", "linux-x86_64").unwrap().unwrap();
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("update");
    let Err(Error::Failed(text)) = stage(&release, &dir) else {
        panic!("ャー泣いていた事だけは記憶し");
    };
    assert!(text.contains("v0.2.0") && text.contains(LINUX) && text.contains("SHA256SUMS"));
    assert!(!dir.exists());

    let missing = format!("{}  other.tar.gz\n", "a".repeat(64));
    let source = release_server("0.2.0", LINUX, linux_archive(), Some(missing));
    let release = latest(&source, "0.1.0", "linux-x86_64").unwrap().unwrap();
    assert!(matches!(stage(&release, &dir), Err(Error::Failed(_))));
    assert!(!dir.exists());
}

#[test]
fn an_archive_without_the_app_is_refused() {
    let data = tar_gz(&[(
        "malakt-mahoz-v0.2.0-linux-x86_64/README.md",
        b"readme",
        0o644,
    )]);
    let source = release_server("0.2.0", LINUX, data, None);
    let release = latest(&source, "0.1.0", "linux-x86_64").unwrap().unwrap();
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("update");
    let Err(Error::Failed(text)) = stage(&release, &dir) else {
        panic!("くとそれは書生という人");
    };
    assert!(text.contains("アプリが入っていません"));
    assert!(!dir.exists());

    let source = release_server("0.2.0", LINUX, b"not a tarball".to_vec(), None);
    let release = latest(&source, "0.1.0", "linux-x86_64").unwrap().unwrap();
    assert!(matches!(stage(&release, &dir), Err(Error::Failed(_))));
    assert!(!dir.exists());
}

#[test]
fn windows_zips_and_mac_bundles_are_unpacked() {
    let name = "malakt-mahoz-v0.2.0-windows-x86_64.zip";
    let data = zipped(&[
        ("malakt-mahoz-v0.2.0-windows-x86_64/LICENSE", b"license"),
        (
            "malakt-mahoz-v0.2.0-windows-x86_64/malakt-mahoz.exe",
            b"new exe",
        ),
        (
            "malakt-mahoz-v0.2.0-windows-x86_64/malakt.exe",
            b"new terminal",
        ),
        ("malakt-mahoz-v0.2.0-windows-x86_64/malakt", b"new bridge"),
    ]);
    let source = release_server("0.2.0", name, data, None);
    let release = latest(&source, "0.1.0", "windows-x86_64").unwrap().unwrap();
    let root = tempfile::tempdir().unwrap();
    let got = stage(&release, &root.path().join("win")).unwrap();
    assert!(got.payload.ends_with("payload/malakt-mahoz.exe"));
    assert_eq!(std::fs::read(&got.payload).unwrap(), b"new exe");
    for (name, body) in [
        ("malakt.exe", &b"new terminal"[..]),
        ("malakt", b"new bridge"),
    ] {
        assert_eq!(
            std::fs::read(got.payload.with_file_name(name)).unwrap(),
            body
        );
    }

    let name = "malakt-mahoz-v0.2.0-macos-aarch64.tar.gz";
    let top = "malakt-mahoz-v0.2.0-macos-aarch64/Malakt Mahoz.app/Contents";
    let data = tar_gz(&[
        (&format!("{top}/Info.plist"), b"plist", 0o644),
        (&format!("{top}/MacOS/malakt-mahoz"), b"new mac", 0o755),
    ]);
    let source = release_server("0.2.0", name, data, None);
    let release = latest(&source, "0.1.0", "macos-aarch64").unwrap().unwrap();
    let got = stage(&release, &root.path().join("mac")).unwrap();
    assert!(got.payload.ends_with("payload/Malakt Mahoz.app"));
    assert_eq!(
        std::fs::read(got.payload.join("Contents/MacOS/malakt-mahoz")).unwrap(),
        b"new mac"
    );
}

const EARLY: &str = "malakt-mahoz-early-linux-x86_64.tar.gz";
const HERE: &str = "1111111111111111111111111111111111111111";
const NEXT: &str = "2222222222222222222222222222222222222222";

struct Published {
    release: &'static str,
    early: &'static str,
    compared: &'static [(&'static str, &'static str, &'static str)],
}

fn published(published: Published) -> Source {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let downloads = format!("{base}/download/");
    let asset = |tag: &str, name: &str| serde_json::json!({ "name": name, "browser_download_url": format!("{downloads}{tag}/{name}") });
    let tag = format!("v{}", published.release);
    let normal = format!("malakt-mahoz-v{}-linux-x86_64.tar.gz", published.release);
    let early_tag = format!("v{}-linux.rc-3", published.release);
    let latest = serde_json::json!({
        "tag_name": tag,
        "assets": [asset(&tag, &normal), asset(&tag, "SHA256SUMS")],
    });
    let list = serde_json::json!([
        latest,
        {
            "tag_name": early_tag,
            "target_commitish": published.early,
            "prerelease": true,
            "assets": [asset(&early_tag, EARLY), asset(&early_tag, &format!("{EARLY}.sha256"))],
        },
    ]);
    let mut routes = HashMap::new();
    routes.insert("/latest".to_owned(), latest.to_string().into_bytes());
    routes.insert("/releases".to_owned(), list.to_string().into_bytes());
    for (from, to, status) in published.compared {
        routes.insert(
            format!("/compare/{from}...{to}?per_page=1"),
            serde_json::json!({ "status": status })
                .to_string()
                .into_bytes(),
        );
    }
    for (tag, name) in [(&tag, normal.as_str()), (&early_tag, EARLY)] {
        let sums = if name == EARLY {
            format!("{EARLY}.sha256")
        } else {
            "SHA256SUMS".to_owned()
        };
        routes.insert(format!("/download/{tag}/{name}"), linux_archive());
        routes.insert(
            format!("/download/{tag}/{sums}"),
            format!("{}  {name}\n", sha256(&linux_archive())).into_bytes(),
        );
    }
    serve_on(listener, routes);
    Source {
        latest: format!("{base}/latest"),
        releases: format!("{base}/releases"),
        compare: format!("{base}/compare/"),
        downloads,
        os: None,
    }
}

fn running(version: &str, commit: Option<&str>, early: bool) -> Running {
    Running {
        version: version.into(),
        commit: commit.map(str::to_owned),
        early,
    }
}

fn fetched(source: &Source, running: Running) -> Option<String> {
    let root = tempfile::tempdir().unwrap();
    check(
        source,
        running,
        "linux-x86_64",
        None,
        &root.path().join("update"),
    )
    .unwrap()
    .map(|staged| staged.version)
}

#[test]
fn an_early_build_later_on_main_is_fetched_only_when_asked_for() {
    let source = published(Published {
        release: "0.1.0",
        early: NEXT,
        compared: &[("v0.1.0", NEXT, "ahead"), (HERE, NEXT, "ahead")],
    });
    assert_eq!(fetched(&source, running("0.1.0", None, false)), None);
    assert_eq!(
        fetched(&source, running("0.1.0", None, true)).as_deref(),
        Some(NEXT)
    );
    assert_eq!(
        fetched(&source, running("0.1.0", Some(HERE), true)).as_deref(),
        Some(NEXT)
    );
    assert_eq!(fetched(&source, running("0.1.0", Some(NEXT), true)), None);
}

#[test]
fn a_release_holding_the_early_build_is_fetched_instead_of_it() {
    for (status, expected) in [("identical", "0.2.0"), ("ahead", "0.2.0"), ("behind", NEXT)] {
        let compared: &'static [(&str, &str, &str)] = Box::leak(Box::new([
            (HERE, NEXT, "ahead"),
            (HERE, "v0.2.0", "ahead"),
            (NEXT, "v0.2.0", status),
        ]));
        let source = published(Published {
            release: "0.2.0",
            early: NEXT,
            compared,
        });
        assert_eq!(
            fetched(&source, running("0.1.0", Some(HERE), true)).as_deref(),
            Some(expected),
            "{status}"
        );
    }
}

#[test]
fn an_early_build_not_later_on_main_is_left_alone() {
    let source = published(Published {
        release: "0.1.0",
        early: NEXT,
        compared: &[("v0.1.0", NEXT, "behind")],
    });
    assert_eq!(fetched(&source, running("0.1.0", None, true)), None);
}

#[test]
fn an_early_build_returns_to_releases_once_one_catches_up() {
    for (status, expected) in [
        ("behind", None),
        ("diverged", None),
        ("identical", Some("0.2.0")),
        ("ahead", Some("0.2.0")),
    ] {
        let compared: &'static [(&str, &str, &str)] =
            Box::leak(Box::new([(HERE, "v0.2.0", status)]));
        let source = published(Published {
            release: "0.2.0",
            early: HERE,
            compared,
        });
        assert_eq!(
            fetched(&source, running("0.1.0", Some(HERE), false)).as_deref(),
            expected,
            "{status}"
        );
    }
}

#[test]
fn a_fetched_early_build_is_dropped_once_it_is_no_longer_wanted() {
    let source = published(Published {
        release: "0.1.0",
        early: NEXT,
        compared: &[("v0.1.0", NEXT, "ahead")],
    });
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("update");
    let asked = running("0.1.0", None, true);
    check(&source, asked.clone(), "linux-x86_64", None, &dir)
        .unwrap()
        .unwrap();
    assert_eq!(staged(&dir, asked).unwrap().version, NEXT);
    assert_eq!(staged(&dir, running("0.1.0", None, false)), None);
    assert!(!dir.exists());
}

#[test]
fn the_phone_is_offered_the_ipa_of_an_early_build_or_a_release() {
    let base = "http://127.0.0.1:9/download/";
    let asset = |tag: &str, name: &str| serde_json::json!({ "name": name, "browser_download_url": format!("{base}{tag}/{name}") });
    let release = "malakt-mahoz-v0.2.0-ios-arm64.ipa";
    let early = "malakt-mahoz-early-ios-arm64.ipa";
    let latest = serde_json::json!({
        "tag_name": "v0.2.0",
        "assets": [asset("v0.2.0", release), asset("v0.2.0", "SHA256SUMS")],
    });
    let list = serde_json::json!([{
        "tag_name": "v0.2.0-ios.rc-1",
        "target_commitish": NEXT,
        "prerelease": true,
        "assets": [asset("v0.2.0-ios.rc-1", early), asset("v0.2.0-ios.rc-1", &format!("{early}.sha256"))],
    }]);
    let mut routes = HashMap::new();
    routes.insert("/latest".to_owned(), latest.to_string().into_bytes());
    routes.insert("/releases".to_owned(), list.to_string().into_bytes());
    routes.insert(
        format!("/compare/v0.1.0...{NEXT}?per_page=1"),
        br#"{"status":"ahead"}"#.to_vec(),
    );
    let server = serve(routes);
    let source = Source {
        latest: format!("{server}/latest"),
        releases: format!("{server}/releases"),
        compare: format!("{server}/compare/"),
        downloads: base.to_owned(),
        os: None,
    };
    let offered = |early: bool| {
        offer(&source, &running("0.1.0", None, early), "ios-arm64", None)
            .unwrap()
            .map(|found| found.archive_url)
    };
    assert_eq!(offered(false), Some(format!("{base}v0.2.0/{release}")));
    assert_eq!(
        offered(true),
        Some(format!("{base}v0.2.0-ios.rc-1/{early}"))
    );
}

#[test]
fn the_early_build_with_the_highest_numbers_is_offered_whatever_the_list_order() {
    let base = "http://127.0.0.1:9/download/";
    let early = "malakt-mahoz-early-ios-arm64.ipa";
    let asset = |tag: &str, name: &str| serde_json::json!({ "name": name, "browser_download_url": format!("{base}{tag}/{name}") });
    let list: Vec<_> = [
        "v0.9.0-ios.rc-30",
        "v0.10.0-ios.rc-2",
        "v0.10.0-ios.rc-10",
        "v0.10.0-ios.rc-9",
    ]
    .into_iter()
    .map(|tag| {
        serde_json::json!({
            "tag_name": tag,
            "target_commitish": NEXT,
            "prerelease": true,
            "assets": [asset(tag, early), asset(tag, &format!("{early}.sha256"))],
        })
    })
    .collect();
    let mut routes = HashMap::new();
    routes.insert(
        "/releases".to_owned(),
        serde_json::json!(list).to_string().into_bytes(),
    );
    routes.insert(
        format!("/compare/v0.1.0...{NEXT}?per_page=1"),
        br#"{"status":"ahead"}"#.to_vec(),
    );
    let server = serve(routes);
    let source = Source {
        latest: format!("{server}/latest"),
        releases: format!("{server}/releases"),
        compare: format!("{server}/compare/"),
        downloads: base.to_owned(),
        os: None,
    };
    let offered = offer(&source, &running("0.1.0", None, true), "ios-arm64", None)
        .unwrap()
        .map(|found| found.archive_url);
    assert_eq!(offered, Some(format!("{base}v0.10.0-ios.rc-10/{early}")));
}

#[test]
fn an_old_early_build_reaches_the_newest_release_in_one_update() {
    let source = published(Published {
        release: "0.2.0",
        early: NEXT,
        compared: &[
            (HERE, NEXT, "ahead"),
            (HERE, "v0.2.0", "ahead"),
            (NEXT, "v0.2.0", "ahead"),
            ("v0.2.0", NEXT, "behind"),
        ],
    });
    let root = tempfile::tempdir().unwrap();
    let exe = root.path().join("malakt-mahoz");
    std::fs::write(&exe, b"old binary").unwrap();
    let dir = root.path().join("update");
    let got = check(
        &source,
        running("0.1.0", Some(HERE), true),
        "linux-x86_64",
        None,
        &dir,
    )
    .unwrap()
    .unwrap();
    assert_eq!(got.version, "0.2.0");
    malakt_update::install(&got, &exe).unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), b"new binary");
    let again = check(
        &source,
        running("0.2.0", None, true),
        "linux-x86_64",
        None,
        &dir,
    );
    assert_eq!(again, Ok(None));
}
