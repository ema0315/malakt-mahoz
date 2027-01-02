#[path = "common/executable.rs"]
mod executable;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

const HOOK_GIT_ENV: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
];

fn script(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts")
        .join(name)
}

fn checked_out(file: impl AsRef<Path>) -> String {
    std::fs::read_to_string(file).unwrap().replace("\r\n", "\n")
}

fn clean(program: &str) -> Command {
    let mut command = Command::new(program);
    for key in HOOK_GIT_ENV {
        command.env_remove(key);
    }
    command
}

fn fake_command(bin: &Path, name: &str, body: &str) {
    let file = bin.join(name);
    executable::write(&file, format!("#!/bin/sh\n{body}\n"));
}

fn path_with(bin: &Path) -> std::ffi::OsString {
    let mut dirs = vec![bin.to_path_buf()];
    dirs.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    std::env::join_paths(dirs).unwrap()
}

struct Release {
    repo: tempfile::TempDir,
    bin: tempfile::TempDir,
}

impl Release {
    fn new() -> Self {
        let release = Self {
            repo: tempfile::tempdir().unwrap(),
            bin: tempfile::tempdir().unwrap(),
        };
        fake_command(
            release.bin.path(),
            "gh",
            r#"case "$*" in
  *releases?per_page=*) echo "$RELEASES" ;;
  *"-X DELETE"*) echo "$*" >> "${0%/*}/deleted" ;;
  *workflows/ci.yml/runs*) echo "$CI" ;;
  *workflows/mobile.yml/runs*) echo "$MOBILE" ;;
  *workflows/ios.yml/runs*) echo "$IOS" ;;
  *runs/27/artifacts*) echo 17 ;;
  *runs/*/artifacts*) ;;
  *issues*labels=機能*) echo "$FEATURES" ;;
  *issues*labels=改善*) echo 17 ;;
  *) exit 1 ;;
esac"#,
        );
        std::fs::write(release.settings(), SETTINGS).unwrap();
        release.git(&["init", "-q", "--template=", "-b", "main"]);
        let config = release.repo.path().join(".git/config");
        let config = std::fs::OpenOptions::new().append(true).open(config);
        config
            .unwrap()
            .write_all(b"[remote \"origin\"]\n\turl = .\n")
            .unwrap();
        release
    }

    fn settings(&self) -> PathBuf {
        self.bin.path().join("settings")
    }

    fn clean(&self, program: &str) -> Command {
        let mut command = clean(program);
        command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.settings());
        command
    }

    fn write(&self, path: &str, body: &str) {
        let file = self.repo.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, body).unwrap();
    }

    fn git(&self, args: &[&str]) -> String {
        let out = self
            .clean("git")
            .current_dir(self.repo.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn commit(&self, path: &str, title: &str) -> String {
        self.write(path, title);
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", title]);
        let head = self.repo.path().join(".git/refs/heads/main");
        std::fs::read_to_string(head).unwrap().trim().to_owned()
    }

    fn script(&self, name: &str, args: &[&str], env: &[(&str, &str)]) -> String {
        let out = self
            .clean("sh")
            .arg(script(name))
            .args(args)
            .current_dir(self.repo.path())
            .env("PATH", path_with(self.bin.path()))
            .env("GITHUB_REPOSITORY", "q7xk2mvp/zr8w3n")
            .env("FEATURES", "7")
            .env("MALAKT_MONTH", "202612")
            .envs(env.iter().copied())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn version(&self, which: &str) -> String {
        self.script("version.sh", &[which], &[])
    }

    fn decide(&self, switch: &str, [ci, mobile, ios]: [&str; 3]) -> String {
        let output = self.bin.path().join("output");
        std::fs::write(&output, "").unwrap();
        let env = [
            ("GITHUB_OUTPUT", output.to_str().unwrap()),
            ("AUTO_RELEASE", switch),
            ("CI", ci),
            ("MOBILE", mobile),
            ("IOS", ios),
        ];
        self.script("release-decision.sh", &[], &env);
        std::fs::read_to_string(&output).unwrap()
    }
}

#[test]
fn the_first_release_is_the_first_of_its_month() {
    let release = Release::new();
    release.commit("k3vd", "k3vd (#7)");
    release.git(&["tag", "v0.1.0-rc.7"]);
    assert_eq!(release.version("next"), "2.0.20261201");
    assert_eq!(release.version("current"), "2.0.20261200");
}

#[test]
fn the_release_after_a_change_of_the_major_number_starts_at_a_middle_of_zero() {
    let release = Release::new();
    release.commit("k3vd", "k3vd (#7)");
    release.git(&["tag", "v1.2.20270103"]);
    release.commit("k3vd", "w8pz (#7)");
    assert_eq!(release.version("next"), "2.0.20270104");
}

#[test]
fn the_middle_number_goes_up_for_a_feature_and_stays_for_an_improvement() {
    let release = Release::new();
    release.commit("k3vd", "k3vd (#7)");
    release.git(&["tag", "v2.4.20261209"]);
    release.commit("k3vd", "w8pz (#17)");
    assert_eq!(release.version("next"), "2.4.20261210");
    release.git(&["tag", "v2.4.20261210"]);
    release.commit("k3vd", "m4tr (#7)");
    assert_eq!(release.version("next"), "2.5.20261211");
    assert_eq!(release.version("current"), "2.4.20261210");
}

#[test]
fn the_count_starts_over_in_a_new_month() {
    let release = Release::new();
    release.commit("k3vd", "k3vd");
    release.git(&["tag", "v2.4.20261131"]);
    release.commit("k3vd", "w8pz (#17)");
    assert_eq!(release.version("next"), "2.4.20261201");
}

#[test]
fn a_release_build_gets_its_version_in_the_manifest_and_the_lock_file() {
    let release = Release::new();
    let file = |name: &str| release.repo.path().join(name);
    std::fs::write(
        file("Cargo.toml"),
        "[workspace.package]\nversion = \"0.1.0\"\n\n[workspace.dependencies.k3vd]\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(
        file("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"k3vd\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"malakt-core\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    release.script("version.sh", &["write", "1.4.20261209"], &[]);
    assert_eq!(
        std::fs::read_to_string(file("Cargo.toml")).unwrap(),
        "[workspace.package]\nversion = \"1.4.20261209\"\n\n[workspace.dependencies.k3vd]\nversion = \"0.1.0\"\n"
    );
    assert_eq!(
        std::fs::read_to_string(file("Cargo.lock")).unwrap(),
        "version = 4\n\n[[package]]\nname = \"k3vd\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"malakt-core\"\nversion = \"1.4.20261209\"\n"
    );
}

#[test]
fn the_version_of_an_msi_keeps_the_order_of_the_releases() {
    let release = Release::new();
    for (version, msi) in [
        ("1.0.20261201", "1.0.1101"),
        ("1.0.20261207", "1.0.1107"),
        ("1.1.20261208", "1.1.1108"),
        ("1.2.20261299", "1.2.1199"),
        ("1.2.20270100", "1.2.1200"),
    ] {
        assert_eq!(release.script("version.sh", &["msi", version], &[]), msi);
    }
}

#[test]
fn a_release_build_for_the_phone_shows_the_number_being_released() {
    let release = Release::new();
    release.commit("k3vd", "k3vd (#7)");
    release.git(&["tag", "v1.4.20261209"]);
    let shown = release.script(
        "version.sh",
        &["current"],
        &[("MALAKT_VERSION", "1.4.20261210")],
    );
    assert_eq!(shown, "1.4.20261210");
}

#[cfg(unix)]
struct Phone {
    place: tempfile::TempDir,
}

#[cfg(unix)]
impl Phone {
    fn new(appex_type: &str) -> Phone {
        use std::os::unix::fs::PermissionsExt;
        let phone = Phone {
            place: tempfile::tempdir().unwrap(),
        };
        let app = phone.place.path().join("Malakt.app");
        let appex = app.join("PlugIns/MalaktActivity.appex");
        std::fs::create_dir_all(&appex).unwrap();
        let built = |plist: &str| {
            checked_out(script(plist))
                .replace("@VERSION@", "1.4.20261208")
                .replace("@BUILD@", "20261208")
                .replace("@LEAST@", "16.0")
        };
        let spread = built("../crates/mobile/ios/Info.plist").replace("</key><", "</key>\n\t<");
        std::fs::write(app.join("Info.plist"), spread).unwrap();
        let small = built("../crates/mobile/ios/activity/Info.plist").replace("XPC!", appex_type);
        std::fs::write(appex.join("Info.plist"), small).unwrap();
        for program in [app.join("Malakt"), appex.join("MalaktActivity")] {
            std::fs::write(&program, "k3vd").unwrap();
            std::fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).unwrap();
        }
        phone
    }

    fn pack(&self) -> bool {
        clean("sh")
            .arg(script("ipa.sh"))
            .arg("1.4.20261209")
            .arg(self.place.path().join("Malakt.app"))
            .env("MALAKT_DIST", self.place.path())
            .status()
            .unwrap()
            .success()
    }

    fn ipa(&self) -> PathBuf {
        self.place
            .path()
            .join("malakt-mahoz-v1.4.20261209-ios-arm64.ipa")
    }
}

#[cfg(unix)]
#[test]
fn the_phone_app_is_released_as_an_ipa_that_can_be_signed_later() {
    use std::os::unix::fs::PermissionsExt;
    let phone = Phone::new("XPC!");
    assert!(phone.pack());
    let unpacked = clean("unzip")
        .arg("-q")
        .arg(phone.ipa())
        .arg("-d")
        .arg(phone.place.path())
        .status()
        .unwrap();
    assert!(unpacked.success());
    let app = phone.place.path().join("Payload/Malakt.app");
    let binary = app.join("Malakt");
    assert_eq!(std::fs::read_to_string(&binary).unwrap(), "k3vd");
    assert_eq!(
        std::fs::metadata(&binary).unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert_eq!(
        std::fs::read_to_string(app.join("version")).unwrap(),
        "1.4.20261209\n"
    );
    let main = std::fs::read_to_string(app.join("Info.plist")).unwrap();
    for pair in [
        "<key>CFBundleShortVersionString</key>\n\t<string>1.4.20261209</string>",
        "<key>CFBundleVersion</key>\n\t<string>20261209</string>",
        "<key>CFBundlePackageType</key>\n\t<string>APPL</string>",
    ] {
        assert!(main.contains(pair), "{pair}");
    }
    let appex =
        std::fs::read_to_string(app.join("PlugIns/MalaktActivity.appex/Info.plist")).unwrap();
    for pair in [
        "<key>CFBundleShortVersionString</key><string>1.4.20261209</string>",
        "<key>CFBundleVersion</key><string>20261209</string>",
        "<key>CFBundlePackageType</key><string>XPC!</string>",
        "<key>CFBundleInfoDictionaryVersion</key><string>6.0</string>",
    ] {
        assert!(appex.contains(pair), "{pair}");
    }
}

#[cfg(unix)]
#[test]
fn an_ipa_that_the_phone_would_refuse_to_install_is_not_made() {
    let phone = Phone::new("1.4.20261209");
    assert!(!phone.pack());
    assert!(!phone.ipa().exists());
}

#[test]
fn a_release_waits_for_the_phone_app_and_goes_out_without_it_when_it_fails() {
    let workflow = checked_out(script("../.github/workflows/release.yml"));
    let (_, job) = workflow.split_once("\n  iphone:\n").unwrap();
    let (job, publish) = job.split_once("\n  publish:\n").unwrap();
    assert!(job.contains("      MALAKT_VERSION: ${{ needs.check.outputs.version }}\n"));
    assert!(job.contains(
        "    runs-on: ${{ fromJSON(needs.check.outputs.phone && '\"ubuntu-latest\"' || '[\"self-hosted\",\"macOS\"]') }}\n"
    ));
    assert!(job.contains("          clean: ${{ !!needs.check.outputs.phone }}\n"));
    assert!(job.contains("          phone: device\n"));
    assert!(!job.contains("DEVELOPER_DIR"));
    assert!(job.contains("          run-id: ${{ needs.check.outputs.phone }}\n"));
    assert!(job.contains("scripts/ipa.sh"));
    assert!(publish.contains(
        "    needs: [check, build, iphone, android]\n    if: ${{ !cancelled() && needs.build.result == 'success' }}\n"
    ));
    assert!(publish
        .contains("      - if: needs.iphone.result != 'success'\n        run: echo \"::error::"));
}

#[test]
fn a_release_updates_the_site_as_soon_as_it_is_published() {
    let workflow = checked_out(script("../.github/workflows/release.yml"));
    let (_, publish) = workflow.split_once("\n  publish:\n").unwrap();
    let (publish, _) = publish.split_once("\n  next:\n").unwrap();
    let (_, after) = publish.split_once("gh release create").unwrap();
    assert!(after.contains("          app-id: ${{ secrets.SITE_APP_ID }}\n"));
    assert!(after.contains("          private-key: ${{ secrets.SITE_APP_KEY }}\n"));
    let (_, named) = after.split_once("          repositories: ").unwrap();
    let (site, rest) = named.split_once('\n').unwrap();
    assert!(rest.starts_with("          permission-actions: write\n"));
    assert!(after.contains(&format!("{site}/actions/workflows/deploy.yml/dispatches")));
}

#[test]
fn a_release_builds_the_mac_app_on_the_own_mac_and_keeps_its_build() {
    let workflow = checked_out(script("../.github/workflows/release.yml"));
    let (_, job) = workflow.split_once("\n  build:\n").unwrap();
    let (job, _) = job.split_once("\n  iphone:\n").unwrap();
    assert!(
        job.contains("          - { os: [self-hosted, macOS], name: macos-aarch64, own: true }\n")
    );
    assert!(job.contains("          clean: ${{ !matrix.own }}\n"));
}

#[test]
fn a_release_waits_for_the_signed_android_app_and_goes_out_without_it_when_it_fails() {
    let workflow = checked_out(script("../.github/workflows/release.yml"));
    let (_, job) = workflow.split_once("\n  android:\n").unwrap();
    let (job, publish) = job.split_once("\n  publish:\n").unwrap();
    assert!(job.contains("    runs-on: ubuntu-24.04\n"));
    assert!(job.contains("      MALAKT_VERSION: ${{ needs.check.outputs.version }}\n"));
    assert!(job.contains(
        "          sh scripts/version.sh write \"$MALAKT_VERSION\"\n          sh crates/mobile/android/build.sh release\n"
    ));
    assert!(job.contains("scripts/apk.sh \"$MALAKT_VERSION\" target/malakt-unsigned.apk\n"));
    assert!(publish
        .contains("      - if: needs.android.result != 'success'\n        run: echo \"::error::"));
}

#[cfg(unix)]
#[test]
fn a_release_build_leaves_the_unsigned_android_app_of_its_version() {
    let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let place = tempfile::tempdir().unwrap();
    let root = place.path();
    for file in ["crates/mobile/android/build.sh", "scripts/version.sh"] {
        std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        executable::copy(ours.join(file), root.join(file));
    }
    std::fs::create_dir_all(root.join("crates/mobile/gh")).unwrap();
    std::fs::create_dir_all(root.join("crates/app/assets/icon")).unwrap();
    std::fs::write(root.join("crates/app/assets/icon/icon.png"), "k3vd").unwrap();
    let ndk = root.join("ndk/toolchains/llvm/prebuilt/linux-x86_64/bin");
    std::fs::create_dir_all(&ndk).unwrap();
    fake_command(&ndk, "llvm-strip", "exit 0");
    let bin = tempfile::tempdir().unwrap();
    fake_command(bin.path(), "uname", "echo Linux");
    fake_command(bin.path(), "cargo", "exit 0");
    fake_command(
        bin.path(),
        "go",
        "echo w8pz > ../../../target/gh/arm64-v8a.so",
    );
    fake_command(
        bin.path(),
        "gradle",
        "made=target/mobile-android/build/outputs/apk/release\nmkdir -p $made\necho \"$@\" > $made/Malakt-release-unsigned.apk",
    );
    let built = clean("sh")
        .arg(root.join("crates/mobile/android/build.sh"))
        .arg("release")
        .env("PATH", path_with(bin.path()))
        .env("ANDROID_HOME", root)
        .env("ANDROID_NDK_HOME", root.join("ndk"))
        .env("MALAKT_VERSION", "1.4.20261209")
        .status()
        .unwrap();
    assert!(built.success());
    assert_eq!(
        std::fs::read_to_string(root.join("target/malakt-unsigned.apk")).unwrap(),
        "-p crates/mobile/android -Pabi=arm64-v8a -PappVersion=1.4.20261209 assembleRelease\n"
    );
}

#[cfg(unix)]
#[test]
fn the_android_app_is_signed_with_the_kept_key() {
    let place = tempfile::tempdir().unwrap();
    let signer = place.path().join("apksigner");
    executable::write(&signer, "#!/bin/sh\n[ \"$1\" = sign ] || exit 0\ncat \"$3\" > \"$9\"\nprintf ' %s ' \"$ANDROID_KEY_PASSWORD\" >> \"$9\"\ncat \"${10}\" >> \"$9\"\n");
    let app = place.path().join("unsigned.apk");
    std::fs::write(&app, "w8pz").unwrap();
    let signed = clean("sh")
        .arg(script("apk.sh"))
        .arg("1.4.20261209")
        .arg(&app)
        .env("MALAKT_DIST", place.path())
        .env("BUILD_TOOLS", place.path())
        .env("ANDROID_KEY", "azN2ZA==\r\n")
        .env("ANDROID_KEY_PASSWORD", "q7xk\r\n")
        .status()
        .unwrap();
    assert!(signed.success());
    assert_eq!(
        std::fs::read_to_string(
            place
                .path()
                .join("malakt-mahoz-v1.4.20261209-android-arm64.apk")
        )
        .unwrap(),
        "k3vd q7xk w8pz"
    );
}

#[test]
fn an_early_tag_leaves_the_version_numbers_alone() {
    let release = Release::new();
    release.commit("k3vd", "k3vd (#17)");
    release.git(&["tag", "v2.4.20261209"]);
    let head = release.commit("k3vd", "w8pz (#17)");
    release.git(&["tag", &format!("early-{head}")]);
    assert_eq!(release.version("last"), "2.4.20261209");
    assert_eq!(release.version("next"), "2.4.20261210");
    assert_eq!(release.version("current"), "2.4.20261209");
}

#[test]
fn a_version_that_is_only_held_for_a_build_leaves_the_numbers_alone() {
    let release = Release::new();
    release.commit("k3vd", "k3vd (#7)");
    release.git(&["tag", "v2.4.20261209"]);
    let head = release.commit("k3vd", "w8pz (#17)");
    release.script(
        "release-tag.sh",
        &["hold", "2.4.20261210"],
        &[("GITHUB_SHA", &head)],
    );
    assert_eq!(release.git(&["rev-parse", "v2.4.20261210"]), head);
    assert_eq!(release.version("last"), "2.4.20261209");
    assert_eq!(release.version("next"), "2.4.20261210");
    release.script("release-tag.sh", &["done", "2.4.20261210"], &[]);
    assert_eq!(release.version("last"), "2.4.20261210");
}

fn tidies_a_held_tag(releases: &str, tags: &str, deleted: &str) {
    let release = Release::new();
    release.commit("k3vd", "k3vd (#7)");
    release.git(&["tag", "v1.4.20261209"]);
    let head = release.commit("k3vd", "w8pz (#17)");
    release.script(
        "release-tag.sh",
        &["hold", "1.4.20261210"],
        &[("GITHUB_SHA", &head)],
    );
    release.script("release-tag.sh", &["tidy"], &[("RELEASES", releases)]);
    assert_eq!(release.git(&["tag"]), tags);
    let calls = std::fs::read_to_string(release.bin.path().join("deleted"));
    assert_eq!(calls.unwrap_or_default(), deleted);
}

#[test]
fn a_held_tag_without_a_release_is_removed() {
    tidies_a_held_tag("", "v1.4.20261209", "");
}

#[test]
fn a_held_tag_is_removed_with_the_draft_of_its_release() {
    tidies_a_held_tag(
        "true 27",
        "v1.4.20261209",
        "api -X DELETE repos/q7xk2mvp/zr8w3n/releases/27\n",
    );
}

#[test]
fn a_held_tag_is_kept_when_its_release_was_published() {
    tidies_a_held_tag("false 27", "v1.4.20261209\nv1.4.20261210", "");
}

#[test]
fn a_release_holds_its_tag_before_the_build_and_publishes_from_it() {
    let workflow = checked_out(script("../.github/workflows/release.yml"));
    let (check, rest) = workflow.split_once("\n  build:\n").unwrap();
    let (_, decided) = check.split_once("release-tag.sh tidy").unwrap();
    let (_, decided) = decided.split_once("release-decision.sh").unwrap();
    assert!(decided.contains("release-tag.sh hold \"$VERSION\""));
    assert!(rest.contains("--verify-tag --title"));
    assert!(!rest.contains("--target"));
}

#[test]
fn release_notes_start_at_the_last_release_not_at_an_early_tag() {
    let workflow = checked_out(script("../.github/workflows/release.yml"));
    assert!(workflow.contains("set -- --notes-start-tag \"v$last\""));
    assert!(workflow.contains("--generate-notes \"$@\"\n"));
}

#[test]
fn each_tested_os_runs_clippy_after_its_test_build() {
    let workflow = checked_out(script("../.github/workflows/ci.yml"));
    let (_, test) = workflow.split_once("\n  test:\n").unwrap();
    let (test, _) = test.split_once("\n  bench:\n").unwrap();
    assert!(test.contains(
        "cargo build --workspace --locked --tests --examples --keep-going\n      - name: clippy を実行する\n        timeout-minutes: 20\n        run: mise run clippy\n"
    ));
}

#[test]
fn each_tested_os_asks_for_its_early_build_only_from_main() {
    let workflow = checked_out(script("../.github/workflows/ci.yml"));
    let (_, test) = workflow.split_once("\n  test:\n").unwrap();
    let (test, _) = test.split_once("\n  bench:\n").unwrap();
    let (_, after) = test
        .split_once("run: HOME=\"$MAC_HOME\" sh scripts/mac-load.sh mise run test\n")
        .unwrap();
    assert!(after.contains("        if: github.ref == 'refs/heads/main' && matrix.part != 2\n"));
    assert!(after.contains("endswith(\\\" 2/2\\\")"));
    assert!(after.contains("if [ \"$other\" != success ]; then exit 0; fi\n"));
    assert!(after.contains("actions/workflows/early.yml/dispatches"));
}

#[test]
fn the_own_mac_runs_half_as_many_tests_at_once_as_it_has_cores() {
    let workflow = checked_out(script("../.github/workflows/ci.yml"));
    let (before, _) = workflow
        .split_once("      - name: ホームを分けてテストを実行する\n")
        .unwrap();
    let (_, step) = before.rsplit_once("      - name: ").unwrap();
    assert!(step.contains("        if: matrix.own\n"));
    assert!(step.contains(
        "echo \"RUST_TEST_THREADS=$(($(sysctl -n hw.physicalcpu) / 2))\" >> \"$GITHUB_ENV\"\n"
    ));
}

#[test]
fn the_iphone_early_build_is_asked_for_only_after_its_tests_on_main() {
    let workflow = checked_out(script("../.github/workflows/ios.yml"));
    let (_, early) = workflow.split_once("\n  early:\n").unwrap();
    let (early, _) = early.split_once("\n  release:\n").unwrap();
    assert!(early.contains("    needs: [ios-device, ios]\n"));
    assert!(early.contains("github.ref == 'refs/heads/main'"));
    assert!(early.contains("inputs[os]=ios-arm64"));
}

#[test]
fn the_iphone_device_build_runs_after_the_tests_even_when_they_failed() {
    let workflow = checked_out(script("../.github/workflows/ios.yml"));
    let (_, device) = workflow.split_once("\n  ios-device:\n").unwrap();
    assert!(device.starts_with("    needs: ios\n    if: ${{ !cancelled() && !inputs.only }}\n"));
    let (_, phone) = workflow.split_once("\n  ios:\n").unwrap();
    assert!(phone.starts_with("    runs-on: [self-hosted, macOS]\n"));
}

#[test]
fn early_builds_read_the_release_cache_and_keep_only_the_newest_waiting() {
    let early = checked_out(script("../.github/workflows/early.yml"));
    let release = checked_out(script("../.github/workflows/release.yml"));
    assert!(early.contains("\n  build:\n") && release.contains("\n  build:\n"));
    assert!(early.contains("          save-cache: 'false'\n"));
    assert!(early.contains("mise run dist"));
    assert!(early
        .contains("      group: early-build-${{ inputs.os }}\n      cancel-in-progress: false\n"));
    assert!(early
        .contains("      group: early-wait-${{ inputs.os }}\n      cancel-in-progress: true\n"));
    assert!(!early.contains("\n  push:"));
}

#[cfg(unix)]
struct Early {
    place: tempfile::TempDir,
}

#[cfg(unix)]
impl Early {
    fn new() -> Self {
        let early = Self {
            place: tempfile::tempdir().unwrap(),
        };
        fake_command(
            early.place.path(),
            "gh",
            r#"echo "$*" >> calls
case "$*" in
  *"--json assets --jq .assets | length"*) echo "$ASSETS" ;;
  *"--json assets"*) echo minimum-os ;;
  *"dist/minimum-os") [ -z "$TAKEN" ] ;;
  "release view "*) [ -f made ] ;;
  "release create "*) [ -z "$REFUSED" ] && touch made ;;
  *early.yml/runs*) echo "$NEWEST" ;;
esac"#,
        );
        fake_command(
            early.place.path(),
            "git",
            r#"case "$1" in
  ls-remote) cat tags 2>/dev/null || true ;;
  merge-base) exit 1 ;;
  diff) [ -z "$REFUSED" ] ;;
esac"#,
        );
        early
    }

    fn run(&self, args: &[&str], env: &[(&str, &str)]) {
        let done = clean("sh")
            .arg(script("early.sh"))
            .args(args)
            .current_dir(self.place.path())
            .env("PATH", path_with(self.place.path()))
            .env("GITHUB_REPOSITORY", "q7xk2mvp/zr8w3n")
            .envs(env.iter().copied())
            .output()
            .unwrap();
        assert!(
            done.status.success(),
            "{}",
            String::from_utf8_lossy(&done.stderr)
        );
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.place.path().join("calls")).unwrap_or_default()
    }
}

#[cfg(unix)]
#[test]
fn an_early_build_is_a_prerelease_of_its_commit_with_the_hash_uploaded_last() {
    let early = Early::new();
    let dist = early.place.path().join("dist");
    std::fs::create_dir_all(&dist).unwrap();
    std::fs::create_dir_all(early.place.path().join("packaging")).unwrap();
    std::fs::write(early.place.path().join("packaging/minimum-os"), "k3vd").unwrap();
    std::fs::write(
        dist.join("malakt-mahoz-v1.4.20261209-linux-x86_64.tar.gz"),
        "k3vd",
    )
    .unwrap();
    early.run(&["pack", "1.4.20261209", "linux-x86_64"], &[]);
    let sum = std::fs::read_to_string(dist.join("malakt-mahoz-early-linux-x86_64.tar.gz.sha256"))
        .unwrap();
    assert_eq!(
        sum,
        "0a1740c6d6f2c60e20556328f879f7f65bdaa2e5fc13cded7666b4aad7230081  malakt-mahoz-early-linux-x86_64.tar.gz\n"
    );
    early.run(
        &["publish", "0123456789abcdef", "linux-x86_64"],
        &[("MALAKT_MONTH", "202612")],
    );
    assert_eq!(
        early.calls(),
        "release view v2.0.20261201-linux.rc-1\n\
         release create v2.0.20261201-linux.rc-1 --target 0123456789abcdef --prerelease --latest=false --title v2.0.20261201-linux.rc-1 --notes \n\
         release upload v2.0.20261201-linux.rc-1 dist/malakt-mahoz-early-linux-x86_64.tar.gz --clobber\n\
         release upload v2.0.20261201-linux.rc-1 dist/minimum-os\n\
         release upload v2.0.20261201-linux.rc-1 dist/malakt-mahoz-early-linux-x86_64.tar.gz.sha256 --clobber\n"
    );
}

#[cfg(unix)]
#[test]
fn an_early_build_goes_on_when_another_os_already_put_the_shared_file() {
    let early = Early::new();
    let dist = early.place.path().join("dist");
    std::fs::create_dir_all(&dist).unwrap();
    std::fs::write(dist.join("malakt-mahoz-early-windows-x86_64.zip"), "k3vd").unwrap();
    early.run(
        &["publish", "0123456789abcdef", "windows-x86_64"],
        &[("TAKEN", "1")],
    );
    assert!(early
        .calls()
        .ends_with("dist/malakt-mahoz-early-windows-x86_64.zip.sha256 --clobber\n"));
}

#[cfg(unix)]
#[test]
fn an_early_build_for_windows_also_puts_the_installer() {
    let early = Early::new();
    let dist = early.place.path().join("dist");
    std::fs::create_dir_all(&dist).unwrap();
    std::fs::write(dist.join("malakt-mahoz-early-windows-x86_64.zip"), "k3vd").unwrap();
    std::fs::write(dist.join("malakt-mahoz-early-windows-x86_64.msi"), "k3vd").unwrap();
    early.run(&["publish", "0123456789abcdef", "windows-x86_64"], &[]);
    assert!(early.calls().contains(
        "dist/malakt-mahoz-early-windows-x86_64.msi dist/malakt-mahoz-early-windows-x86_64.msi.sha256 --clobber\n"
    ));
}

#[cfg(unix)]
#[test]
fn an_early_tag_counts_up_per_os_and_keeps_the_number_of_its_commit() {
    for (commit, tag) in [("k3vd", "rc-3"), ("w8pz", "rc-2")] {
        let early = Early::new();
        let dist = early.place.path().join("dist");
        std::fs::create_dir_all(&dist).unwrap();
        std::fs::write(dist.join("malakt-mahoz-early-macos-aarch64.tar.gz"), "k3vd").unwrap();
        std::fs::write(
            early.place.path().join("tags"),
            "q7xk\trefs/tags/v2.0.20261201-macos.rc-1\n\
             w8pz\trefs/tags/v2.0.20261201-macos.rc-2\n\
             zr8w\trefs/tags/v2.0.20261201-linux.rc-7\n",
        )
        .unwrap();
        early.run(
            &["publish", commit, "macos-aarch64"],
            &[("MALAKT_MONTH", "202612")],
        );
        assert!(early
            .calls()
            .starts_with(&format!("release view v2.0.20261201-macos.{tag}\n")));
    }
}

#[test]
fn a_shell_variable_before_japanese_text_is_braced_for_the_old_bash_of_the_mac() {
    let mut found = Vec::new();
    for folder in ["../scripts", "../.github/workflows", "../.githooks"] {
        for file in std::fs::read_dir(script(folder)).unwrap() {
            let path = file.unwrap().path();
            let text = checked_out(&path);
            for after in text.split('$').skip(1) {
                let name = after.len()
                    - after
                        .trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
                        .len();
                if name > 0 && after[name..].starts_with(|c: char| !c.is_ascii()) {
                    found.push(format!("{}: ${}", path.display(), &after[..name]));
                }
            }
        }
    }
    assert_eq!(found, Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn an_early_release_is_made_before_its_build_and_skipped_when_main_changed_its_workflows() {
    for (refused, output) in [("", "tag=v2.0.20261201-linux.rc-1\n"), ("1", "")] {
        let early = Early::new();
        let file = early.place.path().join("output");
        std::fs::write(&file, "").unwrap();
        early.run(
            &["open", "0123456789abcdef", "linux-x86_64"],
            &[
                ("MALAKT_MONTH", "202612"),
                ("REFUSED", refused),
                ("GITHUB_OUTPUT", file.to_str().unwrap()),
            ],
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), output);
    }
}

#[cfg(unix)]
#[test]
fn only_an_early_release_without_files_is_removed() {
    for (assets, removed) in [("0", true), ("3", false)] {
        let early = Early::new();
        early.run(&["close", "k3vd"], &[("ASSETS", assets)]);
        assert_eq!(
            early
                .calls()
                .contains("release delete k3vd --yes --cleanup-tag"),
            removed
        );
    }
}

#[cfg(unix)]
#[test]
fn a_build_that_gave_up_the_mac_is_asked_again_only_while_it_is_the_newest() {
    for (newest, asked) in [("27", true), ("28", false)] {
        let early = Early::new();
        early.run(
            &["again", "0123456789abcdef", "macos-aarch64"],
            &[("GITHUB_RUN_ID", "27"), ("NEWEST", newest)],
        );
        assert_eq!(early.calls().contains("early.yml/dispatches"), asked);
    }
}

#[cfg(unix)]
fn built_while(job: &str) -> (String, bool) {
    let place = tempfile::tempdir().unwrap();
    fake_command(
        place.path(),
        "curl",
        r#"for last; do :; done
case "$last" in
  *status=queued*) echo '{"workflow_runs":[{"id":17,"path":".github/workflows/k3vd.yml"}]}' ;;
  *status=in_progress*) echo '{"workflow_runs":[]}' ;;
  *runs/17/jobs*) echo "{\"jobs\":[$JOB]}" ;;
esac"#,
    );
    let output = place.path().join("output");
    std::fs::write(&output, "").unwrap();
    let done = clean("bash")
        .arg(script("mac-turn.sh"))
        .args(["run", "sh", "-c", "sleep 1; touch built"])
        .current_dir(place.path())
        .env("PATH", path_with(place.path()))
        .env("GITHUB_REPOSITORY", "q7xk2mvp/zr8w3n")
        .env("GITHUB_OUTPUT", &output)
        .env("GH_TOKEN", "k3vd")
        .env("JOB", job)
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    (
        std::fs::read_to_string(&output).unwrap(),
        place.path().join("built").exists(),
    )
}

#[cfg(unix)]
#[test]
fn an_early_build_stops_when_another_job_waits_for_the_mac() {
    let waiting = r#"{"id":7,"status":"queued","labels":["self-hosted","macOS"]}"#;
    assert_eq!(built_while(waiting), ("yielded=true\n".to_owned(), false));
}

#[cfg(unix)]
#[test]
fn an_early_build_goes_on_while_only_other_runners_are_waited_for() {
    let elsewhere = r#"{"id":7,"status":"queued","labels":["ubuntu-latest"]}"#;
    assert_eq!(built_while(elsewhere), (String::new(), true));
}

const PHONE_PATHS: &str = "on:\n  push:\n    paths:\n      - crates/mobile/**\n      - Cargo.lock\n  workflow_dispatch:\n";

fn tested_on_phones() -> (Release, String) {
    let release = Release::new();
    release.write(".github/workflows/mobile.yml", PHONE_PATHS);
    release.write(".github/workflows/ios.yml", PHONE_PATHS);
    let phone = release.commit("crates/mobile/k3vd", "k3vd");
    (release, format!("success {phone}"))
}

fn decided_after_every_ci_passed(switch: &str, released: Option<&str>) -> String {
    let (release, phone) = tested_on_phones();
    let head = format!("success {}", release.commit("crates/app/w8pz", "w8pz"));
    if let Some(tag) = released {
        release.git(&["tag", tag]);
    }
    release.decide(switch, [&head, &phone, &phone])
}

#[test]
fn main_is_released_when_every_ci_passed() {
    assert_eq!(
        decided_after_every_ci_passed("on", None),
        "version=2.0.20261201\nrelease=true\n"
    );
}

fn decided_with_the_phone_run(run: &str) -> String {
    let (release, phone) = tested_on_phones();
    let head = format!("success {}", release.commit("crates/app/w8pz", "w8pz"));
    release.decide("on", [&head, &phone, &format!("{phone} {run}")])
}

#[test]
fn a_release_uses_the_phone_app_that_ci_built_while_it_is_kept() {
    assert_eq!(
        decided_with_the_phone_run("27"),
        "version=2.0.20261201\nphone=27\nrelease=true\n"
    );
}

#[test]
fn a_release_builds_the_phone_app_again_when_the_ci_one_is_gone() {
    assert_eq!(
        decided_with_the_phone_run("28"),
        "version=2.0.20261201\nrelease=true\n"
    );
}

#[test]
fn a_phone_app_tried_in_english_is_not_released() {
    let workflow = checked_out(script("../.github/workflows/ios.yml"));
    assert!(workflow.contains(
        "          name: ${{ inputs.english && 'ios-arm64-english' || 'ios-arm64-unsigned' }}\n"
    ));
}

#[test]
fn main_is_not_released_while_the_switch_is_off() {
    assert_eq!(
        decided_after_every_ci_passed("off", None),
        "version=2.0.20261201\nrelease=false\n"
    );
}

#[test]
fn main_is_not_released_twice() {
    assert_eq!(
        decided_after_every_ci_passed("on", Some("v2.0.20261201")),
        "release=false\n"
    );
}

fn decided_when_a_ci_ended_with(outcome: &str) -> String {
    let (release, phone) = tested_on_phones();
    let head = release.commit("crates/app/w8pz", "w8pz");
    let passed = format!("success {head}");
    let stopped = format!("{outcome} {head}");
    release.decide("on", [&passed, &phone, &stopped])
}

#[test]
fn main_is_not_released_when_a_ci_failed() {
    assert_eq!(decided_when_a_ci_ended_with("failure"), "release=false\n");
}

#[test]
fn main_is_not_released_when_a_ci_was_cancelled() {
    assert_eq!(decided_when_a_ci_ended_with("cancelled"), "release=false\n");
}

#[test]
fn main_is_not_released_while_a_ci_has_no_conclusion() {
    assert_eq!(decided_when_a_ci_ended_with("null"), "release=false\n");
}

fn decided_with_a_partial_run(runs: impl Fn(&str, &str) -> [String; 2]) -> String {
    let (release, phone) = tested_on_phones();
    let head = release.commit("crates/app/w8pz", "w8pz");
    let [mobile, ios] = runs(&head, &phone);
    release.decide("on", [&format!("success {head}"), &mobile, &ios])
}

macro_rules! only_runs_of_every_phone_test_decide_a_release {
    ($($name:ident: $partial:literal,)*) => {
        mod only_runs_of_every_phone_test_decide_a_release {
            $(mod $name {
                use super::super::decided_with_a_partial_run;

                fn partial(outcome: &str, head: &str) -> String {
                    format!("{outcome} {head} 28 workflow_dispatch {}", $partial)
                }

                fn after_a_failed_full_run(head: &str) -> String {
                    let partial = partial("success", head);
                    format!("{partial}\nfailure {head} 27 workflow_dispatch k3vd")
                }

                fn after_a_passed_full_run(outcome: &str) -> String {
                    decided_with_a_partial_run(|head, phone| {
                        let partial = partial(outcome, head);
                        let runs = format!("{partial}\n{phone} 27 push {}", $partial);
                        [runs.clone(), runs]
                    })
                }

                const RELEASED: &str = "version=2.0.20261201\nphone=27\nrelease=true\n";

                #[test]
                fn a_failed_full_run_on_ios_stops_it() {
                    let decided = decided_with_a_partial_run(|head, phone| {
                        [phone.to_owned(), after_a_failed_full_run(head)]
                    });
                    assert_eq!(decided, "release=false\n");
                }

                #[test]
                fn a_failed_full_run_on_android_stops_it() {
                    let decided = decided_with_a_partial_run(|head, phone| {
                        [after_a_failed_full_run(head), phone.to_owned()]
                    });
                    assert_eq!(decided, "release=false\n");
                }

                #[test]
                fn a_partial_run_alone_does_not_release() {
                    let decided = decided_with_a_partial_run(|head, phone| {
                        [phone.to_owned(), partial("success", head)]
                    });
                    assert_eq!(decided, "release=false\n");
                }

                #[test]
                fn a_passed_partial_run_leaves_the_full_run_to_decide() {
                    assert_eq!(after_a_passed_full_run("success"), RELEASED);
                }

                #[test]
                fn a_failed_partial_run_leaves_the_full_run_to_decide() {
                    assert_eq!(after_a_passed_full_run("failure"), RELEASED);
                }

                #[test]
                fn a_cancelled_partial_run_leaves_the_full_run_to_decide() {
                    assert_eq!(after_a_passed_full_run("cancelled"), RELEASED);
                }

                #[test]
                fn an_unfinished_partial_run_leaves_the_full_run_to_decide() {
                    assert_eq!(after_a_passed_full_run("null"), RELEASED);
                }
            })*
        }
    };
}

only_runs_of_every_phone_test_decide_a_release! {
    english: "英語の画面",
    chosen: "選んだテスト",
}

#[test]
fn partial_phone_runs_are_named_apart_and_do_not_stop_a_full_run() {
    for (name, title, group) in [
        (
            "ios.yml",
            "inputs.only && '選んだテスト' || inputs.english && '英語の画面' || ''",
            "ios-${{ github.ref }}${{ (inputs.only || inputs.english) && '-partial' || '' }}",
        ),
        (
            "mobile.yml",
            "inputs.english && '英語の画面' || ''",
            "mobile-${{ github.ref }}${{ inputs.english && '-partial' || '' }}",
        ),
    ] {
        let workflow = checked_out(script(&format!("../.github/workflows/{name}")));
        assert!(
            workflow.contains(&format!("\nrun-name: ${{{{ {title} }}}}\n")),
            "{name}"
        );
        assert!(
            workflow.contains(&format!("\n  group: {group}\n")),
            "{name}"
        );
    }
}

#[test]
fn main_is_not_released_before_its_newest_commit_is_tested() {
    let (release, phone) = tested_on_phones();
    release.commit("crates/app/w8pz", "w8pz");
    assert_eq!(
        release.decide("on", [&phone, &phone, &phone]),
        "release=false\n"
    );
}

#[test]
fn main_is_not_released_when_the_phone_changed_after_its_last_ci() {
    let (release, phone) = tested_on_phones();
    let head = release.commit("crates/mobile/w8pz", "w8pz");
    let passed = format!("success {head}");
    assert_eq!(
        release.decide("on", [&passed, &passed, &phone]),
        "release=false\n"
    );
}

#[test]
fn every_ci_asks_for_a_release_only_after_all_of_its_jobs_passed() {
    for (name, jobs) in [
        ("ci.yml", "lint, test, bench"),
        ("mobile.yml", "android-device, android"),
        ("ios.yml", "ios-device, ios"),
    ] {
        let workflow = checked_out(script(&format!("../.github/workflows/{name}")));
        let (_, job) = workflow.split_once("\n  release:\n").unwrap();
        assert!(job.contains(&format!(
            "    needs: [{jobs}]\n    if: github.ref == 'refs/heads/main'\n"
        )));
        assert!(job.contains("workflows/release.yml/dispatches"));
    }
}

#[test]
fn the_phone_screens_run_in_english_only_when_asked_and_never_release() {
    for name in ["mobile.yml", "ios.yml"] {
        let workflow = checked_out(script(&format!("../.github/workflows/{name}")));
        let (jobs, release) = workflow.split_once("\n  release:\n").unwrap();
        assert!(jobs.contains("      english:\n"));
        let asked = match name {
            "ios.yml" => "        if: inputs.english\n        run: echo \"MALAKT_ENGLISH=1\"",
            _ => "app.malakt.mobile --locales ${{ inputs.english && 'en-US' || 'ja-JP' }}\n",
        };
        assert_eq!(jobs.matches(asked).count(), 1, "{name}");
        assert!(release.contains("      - if: ${{ !inputs.english }}\n"));
    }
}

#[test]
fn every_part_of_the_android_tests_has_its_own_job() {
    let workflow = checked_out(script("../.github/workflows/mobile.yml"));
    let test = checked_out(script("../crates/mobile/android/test.sh"));
    let parts: usize = test
        .split_once("-e numShards ")
        .and_then(|(_, rest)| rest.split_once(' '))
        .and_then(|(parts, _)| parts.parse().ok())
        .unwrap();
    let jobs: Vec<_> = (0..parts).map(|part| part.to_string()).collect();
    assert!(workflow.contains(&format!("        part: [{}]\n", jobs.join(", "))));
}

#[test]
fn only_the_pinned_rust_toolchain_is_kept() {
    let repo = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    std::fs::write(
        repo.path().join("rust-toolchain.toml"),
        "[toolchain]\r\nchannel = \"1.100.0\"\r\n",
    )
    .unwrap();
    let log = repo.path().join("calls");
    fake_command(
        bin.path(),
        "mise",
        "echo \"$*\" >> \"$MISE_LOG\"\nif [ \"$*\" = \"exec -- rustup toolchain list --quiet\" ]; then\n  printf 'stable-x86_64-pc-windows-msvc\\r\\n1.100.0-x86_64-pc-windows-msvc\\r\\n'\nfi",
    );
    let out = clean("sh")
        .arg(script("pin-rust.sh"))
        .current_dir(repo.path())
        .env("PATH", path_with(bin.path()))
        .env("MISE_LOG", &log)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "exec -- rustup default 1.100.0\n\
         exec -- rustup toolchain list --quiet\n\
         exec -- rustup toolchain uninstall stable-x86_64-pc-windows-msvc\n\
         exec -- rustup toolchain list\n"
    );
}

#[test]
fn only_changed_vendored_crates_are_built_again() {
    let release = Release::new();
    let root = release.repo.path();
    let kept = release.bin.path().join("kept");
    let source = |name: &str| root.join("vendor").join(name).join("k3vd.rs");
    let built = |name: &str| root.join("target/debug/build").join(name);
    let old = |name: &str| {
        let age = std::fs::metadata(source(name)).unwrap().modified().unwrap();
        age.elapsed().unwrap() > std::time::Duration::from_secs(365 * 24 * 60 * 60)
    };
    let checkout_and_restore = || {
        for name in ["q7xk", "q7xk-w8pz"] {
            let text = std::fs::read(source(name)).unwrap();
            std::fs::write(source(name), text).unwrap();
            std::fs::create_dir_all(built(name)).unwrap();
        }
        let out = clean("sh")
            .arg(script("vendor-cache.sh"))
            .current_dir(root)
            .env("MALAKT_VENDOR_CACHE", &kept)
            .env_remove("CARGO_TARGET_DIR")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    for name in ["q7xk", "q7xk-w8pz"] {
        std::fs::create_dir_all(source(name).parent().unwrap()).unwrap();
        std::fs::write(source(name), "k3vd").unwrap();
    }
    std::fs::write(root.join(".gitignore"), "target\n").unwrap();
    release.commit("k3vd", "k3vd");

    checkout_and_restore();
    assert!(!old("q7xk") && !built("q7xk").exists());
    assert!(!old("q7xk-w8pz") && !built("q7xk-w8pz").exists());

    checkout_and_restore();
    assert!(old("q7xk") && built("q7xk").exists());
    assert!(old("q7xk-w8pz") && built("q7xk-w8pz").exists());

    std::fs::write(source("q7xk"), "w8pz").unwrap();
    release.commit("k3vd", "w8pz");
    checkout_and_restore();
    assert!(!old("q7xk") && !built("q7xk").exists());
    assert!(old("q7xk-w8pz") && built("q7xk-w8pz").exists());
}

#[test]
fn a_benchmark_that_fails_fails_its_job() {
    let workflow = checked_out(script("../.github/workflows/ci.yml"));
    let (_, bench) = workflow.split_once("\n  bench:\n").unwrap();
    assert!(bench.contains(
        "        shell: bash\n        run: cargo bench -p malakt-core --locked --bench store -- "
    ));
}

#[test]
fn only_main_saves_the_build_cache_that_the_stack_restores() {
    let setup = checked_out(script("../.github/actions/setup/action.yml"));
    assert!(setup.contains(
        "        save-if: ${{ github.ref == 'refs/heads/main' && inputs.save-cache == 'true' }}\n"
    ));
    let (before, _) = setup.split_once("Swatinem/rust-cache").unwrap();
    assert!(before.contains("git ls-tree HEAD vendor/ > target/vendor-key/rust-toolchain\n"));
    assert!(before.contains(
        "if [ \"$RUNNER_OS\" = Linux ]; then\n          grep -e 'cargo .*-p malakt-mobile' .github/workflows/ci.yml >> target/vendor-key/rust-toolchain\n"
    ));
    let job = |name: &str| {
        let workflow = checked_out(script(&format!("../.github/workflows/{name}")));
        let (_, rest) = workflow.split_once("\n  test:\n").unwrap();
        rest.to_string()
    };
    let (main, stack) = (job("ci.yml"), job("stack-ci.yml"));
    assert!(stack.contains("      - uses: ./.github/actions/setup\n"));
    assert!(!stack.contains("cache-prefix"));
    assert!(main.contains("cache-prefix: ${{ matrix.cache || 'v0-rust' }}\n"));
    assert!(main.contains("{ os: ubuntu-latest, name: linux-x86_64, part: 1 }\n"));
    assert!(main.contains("save-cache: ${{ matrix.part != 2 }}\n"));
    for run in [
        "cargo build --workspace --locked --tests --examples --keep-going",
        "cargo build --workspace --locked",
        "cargo check -p malakt-mobile --locked",
        "cargo test -p malakt-mobile --lib --locked",
    ] {
        assert!(main.contains(run) && stack.contains(run), "{run}");
    }
}

const FIRST: &str = "stack-0a1b2c3d";

const SETTINGS: &str = "[user]
\tname = t
\temail = t@q7xk2mvp.example
[maintenance]
\tauto = false
[gc]
\tauto = 0
[receive]
\tautogc = false
[core]
\tfsync = none
\tfscache = true
";

const REMOTE: &str = "[remote \"origin\"]
\turl = ../origin
\tfetch = +refs/heads/*:refs/remotes/origin/*
";

struct Stack {
    root: tempfile::TempDir,
    bin: tempfile::TempDir,
}

impl Stack {
    fn new() -> Self {
        let stack = Self {
            root: tempfile::tempdir().unwrap(),
            bin: tempfile::tempdir().unwrap(),
        };
        fake_command(
            stack.bin.path(),
            "gh",
            r#"echo "$*" >> "$GH_LOG"
case "$*" in
  *"-F return_run_details=true"*)
    if [ -f ../broken ]; then rm ../broken; exit 1; fi
    echo 5 ;;
  *"actions/runs/5 --jq .head_sha")
    if [ -f ../behind ]; then cat ../behind; rm ../behind; else cat ../origin/refs/heads/main; fi ;;
  *git/ref/heads/stack*)
    call=$*
    name=${call#*git/ref/heads/}
    git rev-parse "origin/${name%% *}" ;;
  *"pulls?state=open&base="*) echo "$OPEN_PULLS" ;;
  *"-X PATCH"*pulls*)
    read -r tip < ../origin/refs/heads/main
    printf '%s\trefs/heads/main\n' "$tip" >> "$GH_LOG" ;;
  */check-runs*)
    call=$*
    sha=${call#*commits/}
    sha=${sha%%/*}
    case "${PASSED-$sha}" in *"$sha"*) echo 1 ;; *) echo 0 ;; esac ;;
  *"--jq .head.ref") echo q7xk2mvp ;;
  *"--jq .title") echo w8pz ;;
esac"#,
        );
        std::fs::write(stack.settings(), SETTINGS).unwrap();
        for dir in [
            "work/.git/objects",
            "work/.git/refs/heads",
            "origin/objects/info",
            "origin/refs/heads",
        ] {
            std::fs::create_dir_all(stack.root.path().join(dir)).unwrap();
        }
        let work = format!("[core]\n\tbare = false\n\tfilemode = false\n{REMOTE}");
        for (file, text) in [
            ("work/.git/HEAD", "ref: refs/heads/main\n"),
            ("work/.git/config", work.as_str()),
            ("origin/HEAD", "ref: refs/heads/main\n"),
            ("origin/config", "[core]\n\tbare = true\n"),
            (
                "origin/objects/info/alternates",
                "../../work/.git/objects\n",
            ),
        ] {
            std::fs::write(stack.root.path().join(file), text).unwrap();
        }
        stack.commit("Cargo.toml", "[workspace.package]\nversion = \"0.1.0\"\n");
        stack.publish("main");
        stack.publish(FIRST);
        stack
    }

    fn settings(&self) -> PathBuf {
        self.root.path().join("settings")
    }

    fn clean(&self, program: &str) -> Command {
        let mut command = clean(program);
        command
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.settings());
        command
    }

    fn head(&self) -> String {
        let git = self.root.path().join("work/.git");
        let read = |file: &str| {
            let text = std::fs::read_to_string(git.join(file)).unwrap();
            text.trim().to_owned()
        };
        let head = read("HEAD");
        head.strip_prefix("ref: ").map(read).unwrap_or(head)
    }

    fn publish(&self, branch: &str) {
        for refs in ["origin/refs/heads", "work/.git/refs/remotes/origin"] {
            let refs = self.root.path().join(refs);
            std::fs::create_dir_all(&refs).unwrap();
            std::fs::write(refs.join(branch), format!("{}\n", self.head())).unwrap();
        }
    }

    fn unpublish(&self, branch: &str) {
        for refs in ["origin/refs/heads", "work/.git/refs/remotes/origin"] {
            std::fs::remove_file(self.root.path().join(refs).join(branch)).unwrap();
        }
    }

    fn git(&self, dir: &str, args: &[&str]) -> String {
        let out = self
            .clean("git")
            .current_dir(self.root.path().join(dir))
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn commit(&self, path: &str, body: &str) {
        let file = self.root.path().join("work").join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, body).unwrap();
        self.git("work", &["add", "-A"]);
        self.git("work", &["commit", "-q", "-m", path]);
    }

    fn put_on_the_stack(&self, path: &str, body: &str) {
        self.commit(path, body);
        self.publish(FIRST);
    }

    fn tip(&self, branch: &str) -> String {
        let tip = self.root.path().join("origin/refs/heads").join(branch);
        std::fs::read_to_string(tip).unwrap().trim().to_owned()
    }

    fn run(&self, name: &str, args: &[&str]) -> Vec<String> {
        self.run_passing(name, args, None)
    }

    fn run_passing(&self, name: &str, args: &[&str], passed: Option<&str>) -> Vec<String> {
        let log = self.root.path().join("calls");
        std::fs::write(&log, "").unwrap();
        let mut command = self.clean("sh");
        command.env_remove("PASSED");
        if let Some(passed) = passed {
            command.env("PASSED", passed);
        }
        let out = command
            .arg(script(name))
            .args(args)
            .current_dir(self.root.path().join("work"))
            .env("PATH", path_with(self.bin.path()))
            .env("GH_LOG", &log)
            .env("GITHUB_REPOSITORY", "q7xk2mvp/zr8w3n")
            .env("MALAKT_REPO", "q7xk2mvp/zr8w3n")
            .env("MALAKT_STACK_WAIT", "0")
            .env("OPEN_PULLS", "8")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn stacks(&self) -> Vec<String> {
        let refs = std::fs::read_dir(self.root.path().join("origin/refs/heads")).unwrap();
        let names = refs.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut stacks: Vec<_> = names.filter(|name| name.starts_with("stack")).collect();
        stacks.sort();
        stacks
    }

    fn started_by_landing(&self) -> Vec<String> {
        Self::started(&self.run("stack-land.sh", &[]))
    }

    fn started(calls: &[String]) -> Vec<String> {
        calls
            .iter()
            .filter(|call| call.contains("/dispatches"))
            .map(|call| {
                let (_, rest) = call.split_once("workflows/").unwrap();
                rest.split_once('/').unwrap().0.to_owned()
            })
            .collect()
    }
}

#[test]
fn everything_on_the_stack_lands_on_main_at_once_and_starts_the_ci() {
    let stack = Stack::new();
    stack.commit("crates/app/k3vd", "k3vd");
    stack.put_on_the_stack("crates/app/w8pz", "w8pz");
    assert_eq!(stack.started_by_landing(), ["ci.yml"]);
    assert_eq!(stack.tip("main"), stack.head());
}

#[test]
fn a_ci_that_started_on_the_previous_main_is_cancelled_and_started_again() {
    let stack = Stack::new();
    let before = stack.tip("main");
    stack.put_on_the_stack("crates/app/k3vd", "k3vd");
    std::fs::write(stack.root.path().join("behind"), before).unwrap();
    let calls = stack.run("stack-land.sh", &[]);
    assert_eq!(Stack::started(&calls), ["ci.yml", "ci.yml"]);
    let cancel = "api -X POST repos/q7xk2mvp/zr8w3n/actions/runs/5/cancel";
    assert!(calls.iter().any(|call| call == cancel), "{calls:?}");
}

#[test]
fn a_ci_that_github_failed_to_start_is_asked_for_again() {
    let stack = Stack::new();
    stack.put_on_the_stack("crates/mobile/k3vd", "k3vd");
    std::fs::write(stack.root.path().join("broken"), "").unwrap();
    assert_eq!(
        stack.started_by_landing(),
        ["ci.yml", "ci.yml", "mobile.yml", "ios.yml"]
    );
}

fn crates_the_phone_app_is_made_of() -> std::collections::BTreeSet<String> {
    let mut found = std::collections::BTreeSet::new();
    let mut left = vec!["mobile".to_owned(), "home-icons".to_owned()];
    while let Some(name) = left.pop() {
        if !found.insert(name.clone()) {
            continue;
        }
        let manifest = checked_out(script(&format!("../crates/{name}/Cargo.toml")));
        let used = manifest
            .lines()
            .take_while(|line| *line != "[dev-dependencies]")
            .filter(|line| !line.contains("optional = true"))
            .filter_map(|line| line.strip_prefix("malakt-")?.split(['.', ' ']).next());
        left.extend(used.map(str::to_owned));
    }
    found
}

#[test]
fn a_change_in_anything_the_phone_app_is_made_of_runs_the_phone_ci() {
    let land = checked_out(script("stack-land.sh"));
    let (_, watched) = land.split_once("phone=\"").unwrap();
    let watched: Vec<&str> = watched.split('"').next().unwrap().split(' ').collect();
    let crates = crates_the_phone_app_is_made_of();
    assert!(crates.contains("plugins") && crates.contains("caldav"));
    for name in crates {
        let path = format!("crates/{name}");
        assert!(watched.contains(&path.as_str()), "{path}");
    }
    for name in ["mobile.yml", "ios.yml"] {
        let workflow = checked_out(script(&format!("../.github/workflows/{name}")));
        let (_, paths) = workflow.split_once("    paths:\n").unwrap();
        let paths: Vec<&str> = paths
            .lines()
            .map_while(|line| line.strip_prefix("      - "))
            .map(|path| path.trim_end_matches("/**"))
            .collect();
        let own = format!(".github/workflows/{name}");
        assert_eq!(paths, [watched.clone(), vec![own.as_str()]].concat());
    }
}

#[test]
fn landing_replaces_the_stack_with_one_under_a_new_name() {
    let stack = Stack::new();
    stack.put_on_the_stack("crates/app/k3vd", "k3vd");
    let calls = stack.run("stack-land.sh", &[]);
    let left = stack.stacks();
    assert_eq!(left.len(), 1, "{left:?}");
    let id = left[0].strip_prefix("stack-").unwrap();
    assert!(id.len() == 8 && id.chars().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(left[0], FIRST);
    assert_eq!(stack.tip(&left[0]), stack.tip("main"));
    assert!(calls.contains(&format!(
        "api -X PATCH repos/q7xk2mvp/zr8w3n/pulls/8 -f base={} --jq .number",
        left[0]
    )));
}

#[test]
fn landing_replaces_a_stack_without_an_id() {
    let stack = Stack::new();
    stack.publish("stack");
    stack.unpublish(FIRST);
    assert!(stack.started_by_landing().is_empty());
    let left = stack.stacks();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].starts_with("stack-"));
}

#[test]
fn landing_again_takes_in_a_stack_that_was_left_behind() {
    let stack = Stack::new();
    stack.put_on_the_stack("crates/app/k3vd", "k3vd");
    stack.git("work", &["checkout", "-q", "-b", "other", "HEAD~1"]);
    stack.commit("crates/app/w8pz", "w8pz");
    stack.publish("stack-4e5f6a7b");
    stack.run("stack-land.sh", &[]);
    assert_eq!(stack.stacks().len(), 1);
    assert_eq!(
        stack.git("origin", &["grep", "", "main", "--", "crates/app"]),
        "main:crates/app/k3vd:k3vd\nmain:crates/app/w8pz:w8pz"
    );
}

#[test]
fn every_merge_into_the_stack_builds_and_tests_once_on_linux() {
    let workflow = checked_out(script("../.github/workflows/stack-ci.yml"));
    assert!(
        workflow.contains("\non:\n  push:\n    branches: ['stack-*']\n  workflow_dispatch:\n\n")
    );
    assert!(!workflow.contains("\nconcurrency:\n"));
    assert_eq!(workflow.matches("runs-on: ").count(), 2);
    assert_eq!(workflow.matches("    runs-on: ubuntu-latest\n").count(), 2);
    let runs: Vec<_> = workflow
        .lines()
        .filter_map(|line| line.strip_prefix("      - run: "))
        .collect();
    assert_eq!(
        runs,
        [
            "cargo build --workspace --locked --tests --examples --keep-going",
            "cargo test --workspace --locked --no-fail-fast --lib --bins --test places --test mobile_labels --test mobile_parity --test mobile_tools --test mobile_settings --test layers --test no_comments",
            "cargo build --workspace --locked",
            "cargo check -p malakt-mobile --locked",
            "cargo test -p malakt-mobile --lib --locked",
        ]
    );
}

#[test]
fn landing_a_phone_change_starts_the_phone_tests() {
    let stack = Stack::new();
    stack.put_on_the_stack("crates/mobile/k3vd", "k3vd");
    assert_eq!(
        stack.started_by_landing(),
        ["ci.yml", "mobile.yml", "ios.yml"]
    );
}

#[test]
fn the_stack_lands_only_when_it_is_started_by_hand() {
    let workflow = checked_out(script("../.github/workflows/stack.yml"));
    let (_, rest) = workflow.split_once("\non:\n").unwrap();
    let triggers: Vec<_> = rest
        .lines()
        .take_while(|line| line.is_empty() || line.starts_with(' '))
        .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
        .collect();
    assert_eq!(triggers, ["  workflow_dispatch:"]);
    let (_, land) = workflow.split_once("\n  land:\n").unwrap();
    let (land, retry) = land.split_once("\n  retry:\n").unwrap();
    assert!(land.contains("    if: ${{ !inputs.after }}\n"));
    assert!(land.contains("scripts/stack-land.sh"));
    assert!(!retry.contains("scripts/stack-land.sh"));
}

#[test]
fn the_stack_lands_when_its_ci_passed() {
    let workflow = checked_out(script("../.github/workflows/stack-ci.yml"));
    let (test, land) = workflow.split_once("\n  land:\n").unwrap();
    assert!(test.contains("    name: ビルドと単体テスト\n"));
    assert!(test.contains("      group: stack-ci\n      cancel-in-progress: true\n"));
    assert!(land.contains("    needs: test\n"));
    assert!(!land.contains("    if:"));
    assert!(land.contains("      group: stack\n      cancel-in-progress: false\n"));
    assert!(land.contains("        run: sh scripts/stack-land.sh \"$GITHUB_SHA\"\n"));
}

fn stacked_twice() -> (Stack, String, String) {
    let stack = Stack::new();
    stack.put_on_the_stack("crates/app/k3vd", "k3vd");
    let first = stack.head();
    stack.put_on_the_stack("crates/app/w8pz", "w8pz");
    let second = stack.head();
    (stack, first, second)
}

fn carried_over(stack: &Stack, calls: &[String], main: &str, next: &str) {
    let left = stack.stacks();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(stack.tip("main"), main);
    assert_eq!(stack.tip(&left[0]), next);
    assert_eq!(Stack::started(calls), ["ci.yml", "stack-ci.yml"]);
    assert!(calls.contains(&format!(
        "api -X POST repos/q7xk2mvp/zr8w3n/actions/workflows/stack-ci.yml/dispatches -f ref={}",
        left[0]
    )));
}

#[test]
fn landing_by_hand_stops_at_the_last_commit_that_passed() {
    let (stack, first, second) = stacked_twice();
    let calls = stack.run_passing("stack-land.sh", &[], Some(&first));
    carried_over(&stack, &calls, &first, &second);
}

#[test]
fn a_passed_run_lands_its_commit_and_carries_over_what_was_stacked_after_it() {
    let (stack, first, second) = stacked_twice();
    let calls = stack.run_passing("stack-land.sh", &[&first], Some(""));
    carried_over(&stack, &calls, &first, &second);
}

#[test]
fn the_next_stack_takes_the_pull_requests_before_main_moves() {
    let (stack, first, _) = stacked_twice();
    let main = stack.tip("main");
    let calls = stack.run("stack-land.sh", &[&first]);
    assert!(calls.contains(&format!("{main}\trefs/heads/main")));
}

#[test]
fn a_stack_whose_ci_did_not_pass_stays_where_it_is() {
    let (stack, _, second) = stacked_twice();
    let main = stack.tip("main");
    let calls = stack.run_passing("stack-land.sh", &[], Some(""));
    assert!(Stack::started(&calls).is_empty());
    assert_eq!(stack.tip("main"), main);
    assert_eq!(stack.tip(FIRST), second);
    assert_eq!(stack.stacks(), [FIRST]);
}

#[test]
fn a_run_for_a_commit_already_on_main_lands_nothing() {
    let (stack, first, second) = stacked_twice();
    stack.publish("main");
    let calls = stack.run("stack-land.sh", &[&first]);
    assert!(Stack::started(&calls).is_empty());
    assert_eq!(stack.tip("main"), second);
    assert_eq!(stack.stacks(), [FIRST]);
}

#[test]
fn a_stack_without_the_newest_main_is_tested_again_before_it_lands() {
    let stack = Stack::new();
    stack.put_on_the_stack("crates/app/k3vd", "k3vd");
    let tested = stack.head();
    stack.git("work", &["checkout", "-q", "-b", "other", "HEAD~1"]);
    stack.commit("crates/app/w8pz", "w8pz");
    stack.publish("main");
    let main = stack.head();
    let calls = stack.run("stack-land.sh", &[&tested]);
    assert_eq!(stack.tip("main"), main);
    assert_eq!(Stack::started(&calls), ["stack-ci.yml"]);
    let left = stack.stacks();
    assert_eq!(
        stack.git("origin", &["grep", "", &left[0], "--", "crates/app"]),
        format!(
            "{0}:crates/app/k3vd:k3vd\n{0}:crates/app/w8pz:w8pz",
            left[0]
        )
    );
}

#[test]
fn an_empty_stack_starts_nothing() {
    let stack = Stack::new();
    assert!(stack.started_by_landing().is_empty());
}

#[test]
fn stacking_takes_in_the_stack_and_squashes_the_pull_request_into_it() {
    let stack = Stack::new();
    stack.put_on_the_stack("crates/app/k3vd", "k3vd");
    stack.git("work", &["checkout", "-q", "-b", "q7xk2mvp", "HEAD~1"]);
    stack.commit("crates/app/w8pz", "w8pz");
    let calls = stack.run("stack.sh", &["7", "改善"]);
    let head = stack.tip("q7xk2mvp");
    stack.git(
        "origin",
        &["merge-base", "--is-ancestor", FIRST, "q7xk2mvp"],
    );
    assert!(calls.contains(
        &"api -X PUT repos/q7xk2mvp/zr8w3n/issues/7/labels -f labels[]=改善 --jq .[].name"
            .to_owned()
    ));
    assert!(calls.contains(&format!(
        "api -X PATCH repos/q7xk2mvp/zr8w3n/pulls/7 -f base={FIRST} --jq .number"
    )));
    assert!(calls.contains(&format!(
        "api -X PUT repos/q7xk2mvp/zr8w3n/pulls/7/merge -f merge_method=squash -f sha={head} -f commit_title=w8pz (#7) -f commit_message= --jq .message"
    )));
}

#[test]
fn stacking_does_not_run_the_checks_before_a_push() {
    let stack = Stack::new();
    stack.git("work", &["checkout", "-q", "-b", "q7xk2mvp"]);
    stack.commit("crates/app/w8pz", "w8pz");
    let hooks = tempfile::tempdir().unwrap();
    fake_command(hooks.path(), "pre-push", "exit 1");
    stack.git(
        "work",
        &["config", "core.hooksPath", hooks.path().to_str().unwrap()],
    );
    let calls = stack.run("stack.sh", &["7", "修正"]);
    assert_eq!(stack.tip("q7xk2mvp"), stack.head());
    assert!(calls.iter().any(|call| call.contains("labels[]=修正")));
    assert!(calls.iter().any(|call| call.contains("pulls/7/merge")));
}

#[test]
fn only_a_commit_that_takes_in_another_branch_skips_the_checks() {
    let stack = Stack::new();
    stack.commit(".githooks/compile", "#!/bin/sh\nexit 1\n");
    stack.git("work", &["checkout", "-q", "-b", "other"]);
    stack.commit("k3vd", "k3vd");
    stack.git("work", &["checkout", "-q", "main"]);
    let work = stack.root.path().join("work");
    std::fs::write(work.join("m4tr"), "m4tr").unwrap();
    stack.git("work", &["add", "m4tr"]);
    let passes = || {
        stack
            .clean("sh")
            .arg(script("../.githooks/pre-commit"))
            .current_dir(&work)
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(!passes());
    stack.git("work", &["commit", "-q", "-m", "m4tr"]);
    stack.git("work", &["merge", "-q", "--no-ff", "--no-commit", "other"]);
    assert!(passes());
}

#[test]
fn builds_for_a_real_phone_are_optimized() {
    let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bin = tempfile::tempdir().unwrap();
    fake_command(bin.path(), "cargo", "echo \"$@\"\nexit 1\n");
    let cargo = |phone: &str, kind: &str| {
        let made = Command::new("sh")
            .arg(ours.join(format!("crates/mobile/{phone}/build.sh")))
            .arg(kind)
            .env("PATH", path_with(bin.path()))
            .env("ANDROID_HOME", bin.path())
            .env("ANDROID_NDK_HOME", bin.path())
            .output()
            .unwrap();
        String::from_utf8(made.stdout).unwrap()
    };
    for (phone, kind, profile) in [
        ("ios", "device", "phone"),
        ("ios", "simulator", "dev"),
        ("android", "device", "phone"),
        ("android", "release", "phone"),
        ("android", "emulator", "dev"),
    ] {
        let asked = cargo(phone, kind);
        assert!(
            asked.contains(&format!("--profile {profile} ")),
            "{phone} {kind}: {asked}"
        );
    }
    let build = checked_out(ours.join("crates/mobile/ios/build.sh"));
    let device = build
        .lines()
        .find(|line| line.trim_start().starts_with("device)"))
        .unwrap();
    assert!(device.contains("speed=-O "), "{device}");
}

fn reruns_after(annotation: &str, latest: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    let log = dir.path().join("reruns");
    std::fs::write(&log, "").unwrap();
    fake_command(
        bin.path(),
        "gh",
        r#"case "$*" in
  *rerun*) echo "$*" >> "$GH_LOG" ;;
  *annotations*) echo "$ANNOTATION" ;;
  *jobs*) echo 42 ;;
  *run_attempt*) echo 1 ;;
  *workflow_id*) echo 5 ;;
  *workflows/5/runs*branch=main*) echo "$LATEST" ;;
esac"#,
    );
    let out = clean("sh")
        .arg(script("mac-retry.sh"))
        .current_dir(dir.path())
        .env("PATH", path_with(bin.path()))
        .env("GH_LOG", &log)
        .env("ANNOTATION", annotation)
        .env("GITHUB_REPOSITORY", "q7xk2mvp/zr8w3n")
        .env("RUN_ID", "7")
        .env("LATEST", latest)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::read_to_string(&log).unwrap()
}

#[cfg(unix)]
#[test]
fn a_phone_build_that_fails_reports_its_errors_on_the_run() {
    let build = "echo 'q7xk2m.swift:3:5: error: k92cvb'; echo 'w5hk8d'; exit 4";
    let ran = clean("sh")
        .arg(script("../crates/mobile/ios/report.sh"))
        .args(["sh", "-c", build])
        .output()
        .unwrap();
    assert_eq!(ran.status.code(), Some(4));
    assert_eq!(
        String::from_utf8(ran.stdout).unwrap(),
        "q7xk2m.swift:3:5: error: k92cvb\nw5hk8d\n::error::q7xk2m.swift:3:5: error: k92cvb\n"
    );
}

#[test]
fn the_phone_records_are_kept_without_saving_a_build_cache() {
    let workflow = checked_out(script("../.github/workflows/ios.yml"));
    let (_, job) = workflow.split_once("\n  ios:\n").unwrap();
    let (job, _) = job.split_once("\n  next:\n").unwrap();
    assert!(job.contains("          path: phone-results\n          if-no-files-found: error\n"));
    assert!(!workflow.contains("rust-cache"));
    assert!(!workflow.contains("actions/cache"));
}

#[test]
fn only_main_and_manual_runs_reach_the_own_mac() {
    let mut own = Vec::new();
    for file in std::fs::read_dir(script("../.github/workflows")).unwrap() {
        let file = file.unwrap();
        let workflow = checked_out(file.path());
        if !workflow.contains("self-hosted") {
            continue;
        }
        own.push(file.file_name().into_string().unwrap());
        let (_, rest) = workflow.split_once("\non:\n").unwrap();
        let triggers: Vec<_> = rest
            .lines()
            .take_while(|line| line.is_empty() || line.starts_with(' '))
            .filter(|line| line.starts_with("  ") && !line.starts_with("   "))
            .collect();
        if ["early.yml", "release.yml"].contains(&own.last().unwrap().as_str()) {
            assert_eq!(triggers, ["  workflow_dispatch:"]);
        } else {
            assert_eq!(triggers, ["  push:", "  workflow_dispatch:"]);
            assert!(rest.starts_with("  push:\n    branches: [main]\n"));
        }
    }
    own.sort();
    assert_eq!(own, ["ci.yml", "early.yml", "ios.yml", "release.yml"]);
}

#[test]
fn the_own_mac_is_checked_before_anything_is_installed_or_removed() {
    let setup = checked_out(script("../.github/actions/setup/action.yml"));
    let (before, _) = setup.split_once("jdx/mise-action").unwrap();
    assert!(before.contains("scripts/mac-runner.sh"));
    let runner = checked_out(script("mac-runner.sh"));
    let (checks, changes) = runner
        .split_once("if [ \"$missing\" != 0 ]; then exit 1; fi\n")
        .unwrap();
    assert!(!checks.contains("GITHUB_ENV"));
    assert!(changes.contains("git clean -ffdxq -e /target\n"));
    for home in ["CARGO_HOME", "RUSTUP_HOME", "MISE_DATA_DIR", "GOPATH"] {
        assert!(changes.contains(&format!("\n{home}=$kept/")), "{home}");
    }
}

#[test]
fn phone_tests_that_failed_in_english_are_remembered_apart() {
    let runner = checked_out(script("mac-runner.sh"));
    assert!(runner
        .contains("\nMALAKT_FAILED_TESTS=$kept/failed-phone-tests${MALAKT_ENGLISH:+-english}\n"));
}

#[cfg(unix)]
#[test]
fn the_own_mac_stays_awake_until_the_job_ends() {
    let bin = tempfile::tempdir().unwrap();
    let told = bin.path().join("told");
    fake_command(
        bin.path(),
        "ps",
        r#"case "$*" in
  "-o comm= -p 4207") echo /k3vd/bin/Runner.Worker ;;
  "-o comm= -p "*) echo /bin/bash ;;
  "-o ppid= -p "*) echo "  4207" ;;
esac"#,
    );
    fake_command(
        bin.path(),
        "caffeinate",
        r#"echo "$*" >"$TOLD.new" && mv "$TOLD.new" "$TOLD""#,
    );
    let ran = clean("sh")
        .arg(script("mac-awake.sh"))
        .env("PATH", path_with(bin.path()))
        .env("TOLD", &told)
        .status()
        .unwrap();
    assert!(ran.success());
    for _ in 0..200 {
        if told.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(std::fs::read_to_string(told).unwrap(), "-ims -w 4207\n");
}

#[cfg(unix)]
#[test]
fn phone_failures_show_only_the_app_in_the_simulator_of_the_ci() {
    let bin = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let reports = home.path().join("Library/Logs/DiagnosticReports");
    std::fs::create_dir_all(&reports).unwrap();
    for (name, device) in [("k3vd", "Q7XK-2MVP"), ("m4tr", "W8PZ-5HKD")] {
        let path = format!(r"\/Devices\/{device}\/data\/Malakt.app\/Malakt");
        std::fs::write(reports.join(format!("Malakt-{name}.ips")), path).unwrap();
    }
    fake_command(
        bin.path(),
        "xcrun",
        r#"echo '{"devices":{"k3vd.iOS-27-3":[{"name":"iPhone 17e","udid":"Q7XK-2MVP"}]}}'"#,
    );
    fake_command(
        bin.path(),
        "pgrep",
        r#"grep -- "$2" <<END | cut -d ' ' -f 1
31 /Devices/Q7XK-2MVP/data/Malakt.app/Malakt
32 /Devices/W8PZ-5HKD/data/Malakt.app/Malakt
END"#,
    );
    let ran = clean("bash")
        .args(["-euo", "pipefail", "-c", r#". "$0"; running; crashes"#])
        .arg(script("../crates/mobile/ios/simulator.sh"))
        .arg("27")
        .env("PATH", path_with(bin.path()))
        .env("HOME", home.path())
        .env_remove("RUNNER_ENVIRONMENT")
        .output()
        .unwrap();
    let kept = reports.join("Malakt-k3vd.ips");
    assert_eq!(
        String::from_utf8(ran.stdout).unwrap(),
        format!("31\n{}\n", kept.display())
    );
}

#[cfg(unix)]
#[test]
fn a_simulator_started_before_the_build_is_not_erased_again() {
    let room = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    let ios = room.path().join("crates/mobile/ios");
    std::fs::create_dir_all(&ios).unwrap();
    for name in ["simulator.sh", "simulator-test.sh", "least"] {
        executable::copy(script("../crates/mobile/ios").join(name), ios.join(name));
    }
    fake_command(bin.path(), "defaults", ":");
    fake_command(
        bin.path(),
        "xcrun",
        r#"case "$*" in
  *"list devices"*) echo '{"devices":{"x.iOS-27-3":[{"name":"malakt-ci-27","udid":"m5zx82"}]}}' ;;
  "simctl shutdown"*|"simctl erase"*|"simctl boot"*) echo "$2" >> told ;;
esac"#,
    );
    let ran = |phase: &str, booted: &str| {
        let _ = std::fs::remove_file(room.path().join("told"));
        let done = clean("bash")
            .args(["crates/mobile/ios/simulator-test.sh", "27", phase])
            .current_dir(room.path())
            .env("PATH", path_with(bin.path()))
            .env("RUNNER_ENVIRONMENT", "self-hosted")
            .env("GITHUB_ENV", room.path().join("env"))
            .env("MALAKT_BOOTED", booted)
            .env("MALAKT_BUSY", "1")
            .env_remove("MALAKT_LANE")
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
        checked_out(room.path().join("told"))
    };
    assert_eq!(ran("boot", ""), "shutdown\nerase\nboot\n");
    assert_eq!(ran("prepare", "1"), "bootstatus\n");
    assert_eq!(ran("prepare", ""), "shutdown\nerase\nbootstatus\n");
}

#[cfg(unix)]
#[test]
fn a_simulator_older_than_the_app_supports_is_not_used() {
    let bin = tempfile::tempdir().unwrap();
    let phone = |name: &str, udid: &str| format!(r#"[{{"name":"{name}","udid":"{udid}"}}]"#);
    let runtime = |version: &str| {
        format!(
            r#"{{"platform":"iOS","version":"{version}","identifier":"k3vd-{version}","supportedDeviceTypes":[{{"productFamily":"iPhone","name":"iPhone 17e","identifier":"m4tr"}}]}}"#
        )
    };
    let runtimes = ["27.10", "27.3", "27.2", "28.0"].map(runtime).join(",");
    let picked = |name: &str, own: &str, devices: String| {
        fake_command(
            bin.path(),
            "xcrun",
            &format!(
                r#"case "$*" in
  *"list devices"*) echo '{{"devices":{{{devices}}}}}' ;;
  *"list runtimes"*) echo '{{"runtimes":[{runtimes}]}}' ;;
  *create*) shift; echo "$*" ;;
esac"#
            ),
        );
        let ran = clean("bash")
            .args(["-euo", "pipefail", "-c", r#". "$0"; echo "$device""#])
            .arg(script("../crates/mobile/ios/simulator.sh"))
            .arg("27")
            .env("PATH", path_with(bin.path()))
            .env("RUNNER_ENVIRONMENT", own)
            .output()
            .unwrap();
        assert!(ran.status.success(), "{name}: {ran:?}");
        String::from_utf8(ran.stdout).unwrap().trim().to_owned()
    };
    let both = |name: &str| {
        let (old, new) = (phone(name, "Q7XK-2MVP"), phone(name, "W8PZ-5HKD"));
        format!(r#""q.iOS-27-2":{old},"q.iOS-27-3":{new}"#)
    };
    let own = "malakt-ci-27";
    assert_eq!(picked("own", "self-hosted", both(own)), "W8PZ-5HKD");
    assert_eq!(picked("hosted", "", both("iPhone 17e")), "W8PZ-5HKD");
    let old = format!(r#""q.iOS-27-2":{}"#, phone(own, "Q7XK-2MVP"));
    assert_eq!(
        picked("old", "self-hosted", old),
        "create malakt-ci-27 m4tr k3vd-27.10"
    );
}

#[cfg(unix)]
#[test]
fn the_own_mac_needs_a_simulator_the_app_supports() {
    let bin = tempfile::tempdir().unwrap();
    let room = tempfile::tempdir().unwrap();
    let ios = room.path().join("crates/mobile/ios");
    std::fs::create_dir_all(&ios).unwrap();
    std::fs::copy(script("../crates/mobile/ios/least"), ios.join("least")).unwrap();
    for (name, body) in [
        ("uname", "echo q7xk2m"),
        ("launchctl", "echo Aqua"),
        ("xcode-select", "echo /k3vd"),
        ("xcodebuild", "echo Xcode 27.3"),
        ("df", r"printf 'k3vd\n1 2 3 90\n'"),
    ] {
        fake_command(bin.path(), name, body);
    }
    for (version, missing) in [("27.2", true), ("27.3", false)] {
        fake_command(
            bin.path(),
            "xcrun",
            &format!(r#"echo '{{"runtimes":[{{"platform":"iOS","version":"{version}"}}]}}'"#),
        );
        let ran = clean("sh")
            .arg(script("mac-runner.sh"))
            .arg("27")
            .env("PATH", path_with(bin.path()))
            .env("RUNNER_TOOL_CACHE", room.path())
            .env("GITHUB_WORKSPACE", room.path())
            .output()
            .unwrap();
        assert!(!ran.status.success());
        let told = String::from_utf8(ran.stdout).unwrap();
        assert!(told.contains("Apple シリコン"), "{told}");
        assert_eq!(
            told.contains("シミュレーターがありません"),
            missing,
            "{told}"
        );
    }
}

#[cfg(unix)]
#[test]
fn the_tests_on_the_own_mac_log_how_busy_it_is_and_keep_their_result() {
    let bin = tempfile::tempdir().unwrap();
    let room = tempfile::tempdir().unwrap();
    let logged = room.path().join("logged");
    for (name, body) in [
        (
            "pmset",
            r#"case "$*" in
*ps) echo "Now drawing from 'AC Power'" ;;
*) echo " lowpowermode         0" ;;
esac"#,
        ),
        ("notifyutil", "echo com.apple.system.thermalpressurelevel 2"),
        ("sysctl", "echo 4"),
        ("id", "echo q7xk2m"),
        ("ps", "printf 'q7xk2m 300.0\\nw8pz5h 41.5\\nroot 9.0\\n'"),
        ("sleep", r#": >"$LOGGED"; exec /bin/sleep 9"#),
    ] {
        fake_command(bin.path(), name, body);
    }
    let ran = clean("sh")
        .arg(script("mac-load.sh"))
        .args([
            "sh",
            "-c",
            r#"until [ -e "$LOGGED" ]; do /bin/sleep 0.01; done; exit 7"#,
        ])
        .env("PATH", path_with(bin.path()))
        .env("LOGGED", &logged)
        .output()
        .unwrap();
    assert_eq!(ran.status.code(), Some(7));
    let told = String::from_utf8(ran.stdout).unwrap();
    assert!(
        told.ends_with("空き CPU 12%、ほかのユーザー 50%、熱 2、電源 AC Power、低電力 0\n"),
        "{told}"
    );
}

#[cfg(unix)]
#[test]
fn a_job_waiting_for_the_own_mac_does_not_run_again() {
    let retry = checked_out(script("mac-retry.sh"));
    let (_, rest) = retry.split_once("--jq '.jobs[]").unwrap();
    let (filter, _) = rest.split_once('\'').unwrap();
    let jobs = r#"{"jobs":[
        {"id":3,"conclusion":"cancelled","runner_name":"","labels":["self-hosted","macOS"]},
        {"id":7,"conclusion":"cancelled","runner_name":"","labels":["macos-26"]},
        {"id":8,"conclusion":"cancelled","runner_name":"k3vd","labels":["macos-26"]}]}"#;
    let picked = clean("jq")
        .args(["-n", "--argjson", "all", jobs])
        .arg(format!("$all | .jobs[]{filter}"))
        .output()
        .unwrap();
    assert_eq!(String::from_utf8(picked.stdout).unwrap(), "7\n");
}

#[cfg(unix)]
#[test]
fn phone_screens_after_one_that_ended_the_app_are_still_tested() {
    let room = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    let ios = room.path().join("crates/mobile/ios");
    std::fs::create_dir_all(&ios).unwrap();
    std::fs::create_dir_all(room.path().join("data/tmp")).unwrap();
    for name in ["simulator.sh", "simulator-test.sh", "least"] {
        executable::copy(script("../crates/mobile/ios").join(name), ios.join(name));
    }
    fake_command(
        bin.path(),
        "app",
        r#"if [ "$SIMCTL_CHILD_MALAKT_NAVIGATION_FROM" = 0 ]; then
  printf 'Test q7xk2m\nTook 0.10 q7xk2m\nTest k92cvb\n'
  exit 5
fi
printf 'Test w5hk8d\nTook 0.10 w5hk8d\nNavigation times: %s\n' "$SIMCTL_CHILD_MALAKT_NAVIGATION_FROM""#,
    );
    fake_command(
        bin.path(),
        "xcrun",
        r#"case "$*" in
  *"list devices"*) echo '{"devices":{"x.iOS-27-3":[{"name":"iPhone","udid":"m5zx82"}]}}' ;;
  *get_app_container*) echo "$PWD/data" ;;
  *"simctl launch"*) app > navigation.log 2> navigation-errors.log & echo "app: $!" ;;
esac"#,
    );
    let ran = clean("bash")
        .args(["crates/mobile/ios/simulator-test.sh", "27", "navigation"])
        .current_dir(room.path())
        .env("PATH", path_with(bin.path()))
        .env("GITHUB_RUN_ID", "1")
        .env("GITHUB_RUN_ATTEMPT", "1")
        .env_remove("RUNNER_ENVIRONMENT")
        .output()
        .unwrap();
    assert!(!ran.status.success());
    assert_eq!(
        checked_out(room.path().join("navigation.log")),
        "Test q7xk2m\nTook 0.10 q7xk2m\nTest k92cvb\nNavigation test flaw: k92cvb: the app ended\nTest w5hk8d\nTook 0.10 w5hk8d\nNavigation times: 2\n"
    );
}

#[test]
fn a_job_that_got_no_mac_runs_again() {
    assert_eq!(
        reruns_after(
            "The job was not acquired by Runner of type hosted even after multiple attempts",
            "7"
        ),
        "api -X POST repos/q7xk2mvp/zr8w3n/actions/jobs/42/rerun\n"
    );
}

#[test]
fn the_desktop_phone_and_release_runs_ask_for_a_job_that_got_no_mac() {
    for name in ["ci.yml", "ios.yml", "release.yml"] {
        let workflow = checked_out(script(&format!("../.github/workflows/{name}")));
        let (_, next) = workflow.split_once("\n  next:\n").unwrap();
        assert!(next.contains("    if: always()"), "{name}");
        assert!(next.contains("      actions: write\n"), "{name}");
        assert!(
            next.contains(
                r#"workflows/stack.yml/dispatches" -f ref=main -f "inputs[after]=$GITHUB_RUN_ID""#
            ),
            "{name}"
        );
    }
}

#[test]
fn a_job_cancelled_by_a_person_does_not_run_again() {
    assert_eq!(reruns_after("The run was canceled by @q7xk2mvp.", "7"), "");
}

#[test]
fn an_older_run_does_not_run_again() {
    assert_eq!(
        reruns_after(
            "The job was not acquired by Runner of type hosted even after multiple attempts",
            "8"
        ),
        ""
    );
}

#[test]
fn stacking_takes_in_changes_that_went_straight_to_main() {
    let stack = Stack::new();
    stack.put_on_the_stack("crates/app/k3vd", "k3vd");
    stack.git("work", &["checkout", "-q", "-b", "direct", "origin/main"]);
    stack.commit("crates/app/m4tr", "m4tr");
    stack.publish("main");
    stack.git("work", &["checkout", "-q", "-b", "q7xk2mvp", "HEAD~1"]);
    stack.commit("crates/app/w8pz", "w8pz");
    let calls = stack.run("stack.sh", &["7", "機能"]);
    stack.git(
        "origin",
        &["merge-base", "--is-ancestor", "main", "q7xk2mvp"],
    );
    stack.git(
        "origin",
        &["merge-base", "--is-ancestor", FIRST, "q7xk2mvp"],
    );
    assert!(calls.iter().any(|call| call.contains("labels[]=機能")));
    assert!(calls.iter().any(|call| call.contains("merge_method=merge")));
}

fn pictures_taken_after(refused_roots: &str) -> (String, Option<String>) {
    let dir = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    fake_command(bin.path(), "timeout", "shift\n\"$@\"");
    fake_command(
        bin.path(),
        "adb",
        r#"case "$*" in
  root)
    echo x >> roots
    [ "$(grep -c x roots)" -gt "$REFUSED" ] || { echo "unable to connect for root: closed" >&2; exit 1; } ;;
  "shell id -u") echo 0 ;;
  "exec-out ls "*) echo screen-q7xk2mvp.jpg; echo zr8w3n.db ;;
  "exec-out cat "*/screen-q7xk2mvp.jpg) echo k92cvb ;;
esac"#,
    );
    let out = clean("sh")
        .arg(script("../crates/mobile/android/pictures.sh"))
        .current_dir(dir.path())
        .env("PATH", path_with(bin.path()))
        .env("REFUSED", refused_roots)
        .env("MALAKT_PICTURE_WAIT", "0")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (
        String::from_utf8(out.stdout).unwrap(),
        std::fs::read_to_string(dir.path().join("android-q7xk2mvp.jpg")).ok(),
    )
}

#[test]
fn phone_pictures_are_taken_after_a_refused_connection_is_tried_again() {
    assert_eq!(
        pictures_taken_after("1"),
        (String::new(), Some("k92cvb\n".to_owned()))
    );
}

#[test]
fn phone_pictures_that_cannot_be_taken_leave_a_warning_and_do_not_fail_the_run() {
    let (said, picture) = pictures_taken_after("5");
    assert!(said.starts_with("::warning::"), "{said}");
    assert_eq!(picture, None);
}
