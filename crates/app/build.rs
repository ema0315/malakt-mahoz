//! Windows では、実行ファイルにアイコンを埋め込み、メインスレッドのスタックを 8MB にする。
//! どの OS でも、コミットと push の前の確認（`.githooks`）をリポジトリに入れる。

use std::path::Path;
use std::process::Command;

/// コミットと push の前の確認を、クローンしたままのリポジトリにも入れる。
///
/// フックは `git config core.hooksPath .githooks` をした所でしか走らない。新しくクローンした所
/// （作業のたびに作り直す環境など）では入っていないので、書式も clippy もテストも通さずに
/// コミットできてしまう。ビルドのたびに確かめ、入っていなければ入れる。
/// すでに別の場所を指しているとき（ユーザーやマシン全体の設定を含む）は変えない。git がない、リポジトリでない（配布されたソース）
/// ときは何もしない。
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
    // 画面はメインスレッドで描く。macOS と Linux のメインスレッドは 8MB だが、Windows は
    // 1MB しかなく、デバッグビルドで設定の画面を開くとあふれる。ほかの OS と同じにする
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
