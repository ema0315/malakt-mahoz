use std::collections::BTreeSet;
use std::path::Path;
use std::{env, fs};

const SCREENS: [&str; 2] = ["ios", "android/src/main/kotlin/app/malakt/mobile"];

fn could_be_an_icon(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_lowercase())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn main() {
    let root = env::var("CARGO_MANIFEST_DIR").unwrap();
    let mut names = BTreeSet::new();
    for folder in SCREENS {
        println!("cargo:rerun-if-changed={folder}");
        for file in fs::read_dir(Path::new(&root).join(folder)).unwrap() {
            let path = file.unwrap().path();
            if !path.extension().is_some_and(|e| e == "swift" || e == "kt") {
                continue;
            }
            let text = fs::read_to_string(path).unwrap();
            names.extend(
                text.split('"')
                    .filter(|part| could_be_an_icon(part))
                    .map(str::to_owned),
            );
        }
    }
    let out = env::var("OUT_DIR").unwrap();
    fs::write(
        Path::new(&out).join("words.rs"),
        format!("&{names:?}").replace('{', "[").replace('}', "]"),
    )
    .unwrap();
}
