use std::path::Path;
use std::process::Command;

fn install_hooks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    println!(
        "cargo:rerun-if-changed={}",
        root.join(".git/config").display()
    );
    if !root.join(".git").exists() || !root.join(".githooks/pre-commit").exists() {
        return;
    }
    let git = |args: &[&str]| Command::new("git").arg("-C").arg(&root).args(args).output();
    let set = git(&["config", "--get", "core.hooksPath"])
        .is_ok_and(|out| out.status.success() && !out.stdout.trim_ascii().is_empty());
    if set {
        return;
    }
    match git(&["config", "--local", "core.hooksPath", ".githooks"]) {
        Ok(out) if out.status.success() => {}
        Ok(out) => println!(
            "cargo:warning=コミットの前の確認（.githooks）を入れられませんでした: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        Err(error) => {
            println!("cargo:warning=コミットの前の確認（.githooks）を入れられませんでした: {error}")
        }
    }
}

fn link_translation() {
    println!("cargo:rerun-if-changed=macos/Translate.swift");
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        _ => "x86_64",
    };
    let out = std::env::var("OUT_DIR").unwrap();
    let xcrun = |args: &[&str]| {
        let found = Command::new("xcrun").args(args).output().unwrap();
        assert!(found.status.success(), "xcrun {args:?}");
        String::from_utf8(found.stdout).unwrap().trim().to_owned()
    };
    let sdk = xcrun(&["--sdk", "macosx", "--show-sdk-path"]);
    let swiftc = xcrun(&["--find", "swiftc"]);
    let built = Command::new(&swiftc)
        .args(["-emit-library", "-static", "-parse-as-library", "-O"])
        .args(["-swift-version", "5", "-module-name", "MalaktTranslate"])
        .args(["-target", &format!("{arch}-apple-macosx11.0"), "-sdk", &sdk])
        .arg("-o")
        .arg(format!("{out}/libmalakt_translate.a"))
        .arg("macos/Translate.swift")
        .status()
        .unwrap();
    assert!(built.success(), "Translate.swift をビルドできませんでした");
    let toolchain = Path::new(&swiftc).parent().unwrap().parent().unwrap();
    println!("cargo:rustc-link-search=native={out}");
    println!("cargo:rustc-link-search=native={sdk}/usr/lib/swift");
    println!(
        "cargo:rustc-link-search=native={}/lib/swift/macosx",
        toolchain.display()
    );
    println!("cargo:rustc-link-lib=static=malakt_translate");
    println!("cargo:rustc-link-arg=-Wl,-weak_framework,Translation");
    println!("cargo:rustc-link-arg=-Wl,-weak_framework,_Translation_SwiftUI");
    println!("cargo:rustc-link-arg=-Wl,-weak-lswift_Concurrency");
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}

fn main() {
    install_hooks();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        link_translation();
    }
    println!("cargo:rerun-if-changed=assets/icon/icon.rc");
    println!("cargo:rerun-if-changed=assets/icon/icon.ico");
    println!("cargo:rerun-if-changed=assets/icon/app.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
            Ok("msvc") => println!("cargo:rustc-link-arg-bins=/STACK:8388608"),
            _ => println!("cargo:rustc-link-arg-bins=-Wl,--stack,8388608"),
        }
    }
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile(
            "assets/icon/icon.rc",
            embed_resource::ParamsIncludeDirs(["assets/icon"]),
        )
        .manifest_optional()
        .unwrap();
    }
}
