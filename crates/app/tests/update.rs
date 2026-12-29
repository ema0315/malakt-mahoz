use std::io::{Read, Write};

use gpui_kit::TestAppContext;
use malakt_core::Store;
use malakt_mahoz::update::{connect, menu_label, ready_version, shared, Updater};
use malakt_update::Source;

fn start(cx: &mut TestAppContext) {
    cx.update(|cx| malakt_mahoz::init(Store::open_in_memory().unwrap(), cx));
}

fn not_found_server() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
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
            let _ = stream.write_all(
                b"HTTP/1.1 404 Not Found\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}",
            );
        }
    });
    base
}

#[gpui_kit::test]
fn connecting_checks_the_releases_for_a_newer_version(cx: &mut TestAppContext) {
    start(cx);
    let base = not_found_server();
    let root = tempfile::tempdir().unwrap();
    let source = Source {
        latest: format!("{base}/latest"),
        releases: String::new(),
        compare: String::new(),
        downloads: format!("{base}/download/"),
        os: None,
    };
    cx.update(|cx| {
        connect(
            source,
            "linux-x86_64",
            root.path().join("malakt-mahoz"),
            root.path().join("update"),
            cx,
        )
    });
    cx.update(|cx| assert!(cx.global::<Updater>().available));
    cx.executor().allow_parking();
    for _ in 0..200 {
        cx.run_until_parked();
        if !cx.update(|cx| shared(cx).read(cx).running) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    cx.update(|cx| {
        assert!(!shared(cx).read(cx).running);
        assert_eq!(ready_version(cx), None);
        assert_eq!(menu_label(cx), Some("自動アップデートを無効にする"));
    });
}
