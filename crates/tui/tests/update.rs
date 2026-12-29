use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use malakt_core::{door, home, Store};
use malakt_tui::update::Install;
use malakt_update::Source;

struct Desk {
    root: tempfile::TempDir,
}

impl Desk {
    fn new() -> Self {
        let desk = Self {
            root: tempfile::tempdir().unwrap(),
        };
        drop(Store::open(desk.db()).unwrap());
        std::fs::create_dir_all(desk.root.path().join("bin")).unwrap();
        std::fs::write(desk.app(), "old app").unwrap();
        std::fs::write(desk.command(), "old command").unwrap();
        let payload = desk.root.path().join("update/payload");
        std::fs::create_dir_all(&payload).unwrap();
        std::fs::write(payload.join("malakt-mahoz"), "new app").unwrap();
        std::fs::write(payload.join("malakt"), "new command").unwrap();
        std::fs::write(
            desk.root.path().join("update/ready.json"),
            r#"{"version":"0.2.0","payload":"malakt-mahoz"}"#,
        )
        .unwrap();
        desk
    }

    fn db(&self) -> PathBuf {
        self.root.path().join("q7.sqlite3")
    }

    fn app(&self) -> PathBuf {
        self.root.path().join("bin/malakt-mahoz")
    }

    fn command(&self) -> PathBuf {
        self.root.path().join("bin/malakt")
    }

    fn installed(&self) -> [String; 2] {
        [self.app(), self.command()].map(|path| std::fs::read_to_string(path).unwrap())
    }

    fn install(&self, current: &str) -> Install {
        Install {
            source: released(),
            platform: "linux-x86_64",
            current: current.into(),
            app: self.app(),
            dir: self.root.path().join("update"),
            databases: vec![self.db()],
        }
    }
}

fn released() -> Source {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let downloads = format!("{base}/download/");
    let assets = ["malakt-mahoz-v0.2.0-linux-x86_64.tar.gz", "SHA256SUMS"].map(|name| {
        serde_json::json!({ "name": name, "browser_download_url": format!("{downloads}{name}") })
    });
    let body = serde_json::json!({ "tag_name": "v0.2.0", "assets": assets }).to_string();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut request = [0; 4096];
            let _ = stream.read(&mut request);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    Source {
        latest: format!("{base}/latest"),
        releases: String::new(),
        compare: String::new(),
        downloads,
        os: None,
    }
}

fn never_asked(question: &str) -> Result<bool, String> {
    panic!("{question}");
}

fn door_of(db: &Path) -> PathBuf {
    db.with_extension("tui.json")
}

fn serving(db: &Path) -> Child {
    let child = Command::new(env!("CARGO_BIN_EXE_malakt"))
        .arg("serve")
        .env(home::ENV_DB, db)
        .spawn()
        .unwrap();
    let start = Instant::now();
    while door::knock(&door_of(db)).is_none() {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    }
    child
}

fn older_version_serving(db: &Path) {
    let listener = door::open(&door_of(db), "x7pq", 1).unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            let _ = BufReader::new(stream).read_line(&mut line);
            if line.contains("Stop") {
                return;
            }
        }
    });
}

fn starts_working_after_the_first_question(db: &Path) {
    let listener = door::open(&door_of(db), "x7pq", 1).unwrap();
    std::thread::spawn(move || {
        let mut working = false;
        for stream in listener.incoming().flatten() {
            let mut line = String::new();
            let _ = BufReader::new(&stream).read_line(&mut line);
            if line.contains("Stop") {
                return;
            }
            if line.contains("Busy") {
                let _ = door::say(&mut &stream, &working);
                working = true;
            }
        }
    });
}

#[test]
fn the_newest_version_is_left_as_it_is() {
    let desk = Desk::new();
    let done = desk.install("0.2.0").update(never_asked).unwrap();
    assert_eq!(done.as_deref(), Some("v0.2.0 は最新です"));
    assert_eq!(desk.installed(), ["old app", "old command"]);
}

#[test]
fn the_app_and_the_command_are_replaced_and_an_idle_background_ends() {
    let desk = Desk::new();
    let mut background = serving(&desk.db());
    let start = Instant::now();
    while !malakt_tui::quiet(&desk.db()) {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(10));
    }
    let done = desk.install("0.1.0").update(never_asked).unwrap();
    assert_eq!(done.as_deref(), Some("v0.2.0 に更新しました"));
    assert_eq!(desk.installed(), ["new app", "new command"]);
    assert!(background.wait().unwrap().success());
}

#[test]
fn nothing_is_replaced_while_the_app_is_open() {
    let desk = Desk::new();
    drop(home::while_app_closed(&desk.db()).unwrap());
    let app = std::fs::File::open(home::running_file(&desk.db())).unwrap();
    app.lock().unwrap();
    assert!(desk.install("0.1.0").update(never_asked).is_err());
    assert_eq!(desk.installed(), ["old app", "old command"]);
}

#[test]
fn a_background_that_may_be_working_ends_only_after_a_yes() {
    let desk = Desk::new();
    older_version_serving(&desk.db());
    let install = desk.install("0.1.0");
    assert_eq!(install.update(|_| Ok(false)).unwrap(), None);
    assert_eq!(desk.installed(), ["old app", "old command"]);
    assert!(door::knock(&door_of(&desk.db())).is_some());

    install.update(|_| Ok(true)).unwrap();
    assert_eq!(desk.installed(), ["new app", "new command"]);
    assert!(door::knock(&door_of(&desk.db())).is_none());
}

#[test]
fn work_that_starts_during_the_download_ends_only_after_a_yes() {
    let desk = Desk::new();
    starts_working_after_the_first_question(&desk.db());
    let mut asked = 0;
    let refused = desk.install("0.1.0").update(|_| {
        asked += 1;
        Ok(false)
    });
    assert_eq!((refused.unwrap(), asked), (None, 1));
    assert_eq!(desk.installed(), ["old app", "old command"]);
    assert!(door::knock(&door_of(&desk.db())).is_some());
}
