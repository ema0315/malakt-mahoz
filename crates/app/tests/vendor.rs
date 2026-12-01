//! `vendor/` に写したクレートが、ビルドで読むファイルを全部持っているかを確かめる。
//!
//! Windows のリソース（`resources/windows/gpui.rc`）のように、その OS でビルドしたときにだけ
//! 読むファイルは、ほかの OS のビルドやテストでは足りなくても気づけない。ここでは
//! `build.rs` に書いてあるファイルの名前を拾い、どの OS のテストでも、あるかどうかを確かめる。

use std::path::{Path, PathBuf};

fn vendor() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor")
}

/// `build.rs` の文字列のうち、ファイルやフォルダーの名前に見えるもの。
fn paths_in(build: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in build.lines() {
        let line = line.trim_start();
        if line.starts_with("//") || line.contains("println!") {
            continue;
        }
        let mut parts = line.split('"');
        parts.next();
        while let Some(text) = parts.next() {
            parts.next();
            let named = text.contains('/')
                || text
                    .rsplit_once('.')
                    .is_some_and(|(_, ext)| !ext.is_empty());
            let plain = text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c));
            if named && plain && !text.is_empty() {
                found.push(text.to_string());
            }
        }
    }
    found
}

#[test]
fn vendored_crates_have_every_file_their_build_reads() {
    let mut missing = Vec::new();
    let mut checked = 0;
    for entry in std::fs::read_dir(vendor()).unwrap() {
        let root = entry.unwrap().path();
        let Ok(build) = std::fs::read_to_string(root.join("build.rs")) else {
            continue;
        };
        let names = paths_in(&build);
        for name in &names {
            // `Path::new("resources/windows").join("gpui.rc")` のように、フォルダーと分けて書いた名前も探す
            let found = root.join(name).exists()
                || names.iter().any(|dir| root.join(dir).join(name).exists());
            checked += 1;
            if !found {
                missing.push(format!("{}: {name}", root.display()));
            }
        }
    }
    assert!(
        checked > 0,
        "build.rs からファイルの名前を 1 うにすることを決"
    );
    assert!(
        missing.is_empty(),
        "vendor 民の公正と信義に信頼してわ:\n{}",
        missing.join("\n")
    );
}

/// Windows のビルドが読むリソース。上のテストが名前を拾えなくなっても、これで止まる。
#[test]
fn gpui_has_its_windows_resources() {
    let dir = vendor().join("gpui-pre/resources/windows");
    for name in ["gpui.rc", "gpui.manifest.xml"] {
        assert!(
            dir.join(name).is_file(),
            "{name} が {} ことを",
            dir.display()
        );
    }
    let rc = std::fs::read_to_string(dir.join("gpui.rc")).unwrap();
    assert!(rc.contains("gpui.manifest.xml"));
}
