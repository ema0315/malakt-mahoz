use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

type Routes = Arc<Mutex<HashMap<String, (String, Vec<u8>)>>>;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn site_file(name: &str) -> Vec<u8> {
    std::fs::read(repo().join("site/static").join(name)).unwrap()
}

fn served_content_type(path: &str) -> String {
    let headers = String::from_utf8(site_file("_headers")).unwrap();
    let mut current = "";
    for line in headers.lines() {
        if !line.starts_with(char::is_whitespace) {
            current = line.trim();
        } else if current == path {
            if let Some(value) = line.trim().strip_prefix("Content-Type:") {
                return value.trim().to_owned();
            }
        }
    }
    panic!("site/static/_headers に {path} の Content-Type がありません");
}

fn serve() -> (String, Routes) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes: Routes = Arc::default();
    for script in ["install.sh", "install.ps1"] {
        let path = format!("/{script}");
        let content_type = served_content_type(&path);
        routes
            .lock()
            .unwrap()
            .insert(path, (content_type, site_file(script)));
    }
    let shared = routes.clone();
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
            let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
            let found = shared.lock().unwrap().get(&path).cloned();
            let (status, content_type, body) = match found {
                Some((content_type, body)) => ("200 OK", content_type, body),
                None => (
                    "404 Not Found",
                    "text/plain".to_owned(),
                    b"not found".to_vec(),
                ),
            };
            let written = write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            )
            .and_then(|()| stream.write_all(&body));
            if written.is_err() {
                continue;
            }
        }
    });
    (base, routes)
}

fn binary_of(version: &str) -> Vec<u8> {
    format!("malakt-mahoz {version}").into_bytes()
}

fn tar_gz(files: &[(String, Vec<u8>, u32)]) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    for (path, data, mode) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(*mode);
        header.set_cksum();
        builder
            .append_data(&mut header, path, data.as_slice())
            .unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

fn zipped(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (path, data) in files {
        writer
            .start_file(path.as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn archive_of(platform: &str, version: &str) -> (String, Vec<u8>) {
    let dir = format!("malakt-mahoz-v{version}-{platform}");
    let packaging = |name: &str| std::fs::read(repo().join("packaging").join(name)).unwrap();
    let license = (format!("{dir}/LICENSE"), b"license".to_vec(), 0o644);
    match platform {
        "linux-x86_64" => (
            format!("{dir}.tar.gz"),
            tar_gz(&[
                license,
                (format!("{dir}/malakt-mahoz"), binary_of(version), 0o755),
                (
                    format!("{dir}/malakt-mahoz.desktop"),
                    packaging("malakt-mahoz.desktop"),
                    0o644,
                ),
                (
                    format!("{dir}/io.github.ema0315.malakt-mahoz.png"),
                    b"png".to_vec(),
                    0o644,
                ),
                (format!("{dir}/install.sh"), packaging("install.sh"), 0o755),
            ]),
        ),
        "macos-aarch64" => (
            format!("{dir}.tar.gz"),
            tar_gz(&[
                license,
                (
                    format!("{dir}/Malakt Mahoz.app/Contents/MacOS/malakt-mahoz"),
                    binary_of(version),
                    0o755,
                ),
                (
                    format!("{dir}/Malakt Mahoz.app/Contents/Info.plist"),
                    packaging("Info.plist"),
                    0o644,
                ),
            ]),
        ),
        _ => (
            format!("{dir}.zip"),
            zipped(&[
                (format!("{dir}/LICENSE"), b"license".to_vec()),
                (format!("{dir}/malakt-mahoz.exe"), binary_of(version)),
            ]),
        ),
    }
}

fn publish(base: &str, routes: &Routes, platform: &str, version: &str) {
    let (archive, data) = archive_of(platform, version);
    let hash: String = Sha256::digest(&data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let sums = format!("{}  other.zip\n{hash}  {archive}\n", "0".repeat(64));
    let download = format!("/download/v{version}");
    let latest = serde_json::json!({
        "tag_name": format!("v{version}"),
        "name": format!("v{version}"),
        "body": "q7xk2mvp, z3rt8wna",
        "assets": [
            { "name": archive, "browser_download_url": format!("{base}{download}/{archive}") },
            { "name": "SHA256SUMS", "browser_download_url": format!("{base}{download}/SHA256SUMS") },
        ],
    });
    let json = "application/json".to_owned();
    let bytes = "application/octet-stream".to_owned();
    let mut routes = routes.lock().unwrap();
    routes.insert(
        "/latest".into(),
        (json, serde_json::to_vec_pretty(&latest).unwrap()),
    );
    routes.insert(format!("{download}/{archive}"), (bytes.clone(), data));
    routes.insert(format!("{download}/SHA256SUMS"), (bytes, sums.into_bytes()));
}

struct Machine {
    root: tempfile::TempDir,
    base: String,
}

impl Machine {
    fn new(base: &str) -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
            base: base.to_owned(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn install(&self) -> Output {
        let mut command = if cfg!(windows) {
            let mut command = Command::new("powershell");
            command
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command"])
                .arg(format!("irm {}/install.ps1 | iex", self.base))
                .env("LOCALAPPDATA", self.path("local"))
                .env("APPDATA", self.path("roaming"));
            command
        } else {
            let mut command = Command::new("sh");
            command
                .arg("-c")
                .arg(format!("curl -fsSL {}/install.sh | sh", self.base))
                .env("HOME", self.path("home"))
                .env("MALAKT_MAHOZ_APPS", self.path("apps"))
                .env_remove("XDG_DATA_HOME");
            command
        };
        for proxy in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
            "http_proxy",
            "https_proxy",
            "all_proxy",
        ] {
            command.env_remove(proxy);
        }
        command
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .env("MALAKT_MAHOZ_RELEASE_API", format!("{}/latest", self.base));
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        output
    }

    fn installed_dir(&self, platform: &str) -> PathBuf {
        match platform {
            "linux-x86_64" => self.path("home/.local/bin"),
            "macos-aarch64" => self.path("apps"),
            _ => self.path("local/Programs/Malakt Mahoz"),
        }
    }

    fn installed_binary(&self, platform: &str) -> PathBuf {
        let dir = self.installed_dir(platform);
        match platform {
            "linux-x86_64" => dir.join("malakt-mahoz"),
            "macos-aarch64" => dir.join("Malakt Mahoz.app/Contents/MacOS/malakt-mahoz"),
            _ => dir.join("malakt-mahoz.exe"),
        }
    }

    fn launcher(&self, platform: &str) -> PathBuf {
        match platform {
            "linux-x86_64" => {
                self.path("home/.local/share/applications/io.github.ema0315.malakt-mahoz.desktop")
            }
            "macos-aarch64" => self.path("apps/Malakt Mahoz.app/Contents/Info.plist"),
            _ => self.path("roaming/Microsoft/Windows/Start Menu/Programs/Malakt Mahoz.lnk"),
        }
    }

    fn names_in(&self, platform: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.installed_dir(platform))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

fn installed_name(platform: &str) -> &'static str {
    match platform {
        "linux-x86_64" => "malakt-mahoz",
        "macos-aarch64" => "Malakt Mahoz.app",
        _ => "malakt-mahoz.exe",
    }
}

#[test]
fn the_one_liner_installs_the_latest_release_with_a_launcher() {
    let Some(platform) = malakt_update::platform() else {
        return;
    };
    let (base, routes) = serve();
    publish(&base, &routes, platform, "0.2.0");
    let machine = Machine::new(&base);

    let output = machine.install();

    assert_eq!(
        std::fs::read(machine.installed_binary(platform)).unwrap(),
        binary_of("0.2.0")
    );
    assert!(machine.launcher(platform).is_file());
    assert_eq!(machine.names_in(platform), [installed_name(platform)]);
    assert!(String::from_utf8_lossy(&output.stdout).contains("v0.2.0"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(machine.installed_binary(platform))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111);
    }
}

#[test]
fn running_the_one_liner_again_replaces_it_with_the_newer_release() {
    let Some(platform) = malakt_update::platform() else {
        return;
    };
    let (base, routes) = serve();
    let machine = Machine::new(&base);
    publish(&base, &routes, platform, "0.2.0");
    machine.install();

    publish(&base, &routes, platform, "0.3.0");
    let output = machine.install();

    assert_eq!(
        std::fs::read(machine.installed_binary(platform)).unwrap(),
        binary_of("0.3.0")
    );
    assert_eq!(machine.names_in(platform), [installed_name(platform)]);
    assert!(String::from_utf8_lossy(&output.stdout).contains("v0.3.0"));
}
