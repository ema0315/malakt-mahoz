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

fn main() {
    install_hooks();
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
