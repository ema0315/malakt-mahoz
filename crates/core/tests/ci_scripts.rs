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
    std::fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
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
    fn new(published: &[&str]) -> Self {
        let release = Self {
            repo: tempfile::tempdir().unwrap(),
            bin: tempfile::tempdir().unwrap(),
        };
        let tags = published.join(" ");
        fake_command(
            release.bin.path(),
            "gh",
            &format!("for tag in {tags}; do [ \"$3\" = \"$tag\" ] && exit 0; done\nexit 1"),
        );
        release.git(&["init", "-q", "-b", "main"]);
        release
    }

    fn git(&self, args: &[&str]) {
        let out = clean("git")
            .current_dir(self.repo.path())
            .args(["-c", "user.name=t", "-c", "user.email=t@q7xk2mvp.example"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn commit(&self, version: &str, dependency: &str) {
        std::fs::write(
            self.repo.path().join("Cargo.toml"),
            format!(
                "[workspace.package]\nversion = \"{version}\"\n\n[workspace.dependencies]\n{dependency} = \"1\"\n"
            ),
        )
        .unwrap();
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "c"]);
    }

    fn decide(&self, event: &str) -> String {
        let output = self.repo.path().join("output");
        std::fs::write(&output, "").unwrap();
        let out = clean("sh")
            .arg(script("release-decision.sh"))
            .current_dir(self.repo.path())
            .env("PATH", path_with(self.bin.path()))
            .env("EVENT", event)
            .env("GITHUB_OUTPUT", &output)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        std::fs::read_to_string(&output).unwrap()
    }
}

#[test]
fn a_push_that_changes_the_version_releases_it() {
    let release = Release::new(&["v0.1.0"]);
    release.commit("0.1.0", "k3vd");
    release.commit("0.1.1", "k3vd");
    assert_eq!(release.decide("push"), "version=0.1.1\nrelease=true\n");
}

#[test]
fn a_push_that_keeps_the_version_does_not_release() {
    let release = Release::new(&[]);
    release.commit("0.1.0", "k3vd");
    release.commit("0.1.0", "w8pz");
    assert_eq!(release.decide("push"), "version=0.1.0\nrelease=false\n");
}

#[test]
fn a_published_version_is_not_released_again() {
    let release = Release::new(&["v0.1.0", "v0.1.1"]);
    release.commit("0.1.0", "k3vd");
    release.commit("0.1.1", "k3vd");
    assert_eq!(release.decide("push"), "version=0.1.1\nrelease=false\n");
}

#[test]
fn a_manual_run_releases_the_unpublished_version() {
    let release = Release::new(&[]);
    release.commit("0.1.0", "k3vd");
    release.commit("0.1.0", "w8pz");
    assert_eq!(
        release.decide("workflow_dispatch"),
        "version=0.1.0\nrelease=true\n"
    );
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
    let release = Release::new(&[]);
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
    release.commit("0.1.0", "k3vd");

    checkout_and_restore();
    assert!(!old("q7xk") && !built("q7xk").exists());
    assert!(!old("q7xk-w8pz") && !built("q7xk-w8pz").exists());

    checkout_and_restore();
    assert!(old("q7xk") && built("q7xk").exists());
    assert!(old("q7xk-w8pz") && built("q7xk-w8pz").exists());

    std::fs::write(source("q7xk"), "w8pz").unwrap();
    release.commit("0.1.0", "k3vd");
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
    assert!(setup.contains("        save-if: ${{ github.ref == 'refs/heads/main' }}\n"));
    let (before, _) = setup.split_once("Swatinem/rust-cache").unwrap();
    assert!(before.contains("git ls-tree HEAD vendor/ > target/vendor-key/rust-toolchain\n"));
    let job = |name: &str| {
        let workflow = checked_out(script(&format!("../.github/workflows/{name}")));
        let (_, rest) = workflow.split_once("\n  test:\n").unwrap();
        rest.to_string()
    };
    let (main, stack) = (job("ci.yml"), job("stack-ci.yml"));
    assert!(stack.contains("      - uses: ./.github/actions/setup\n"));
    assert!(!stack.contains("cache-prefix"));
    assert!(main.contains("cache-prefix: ${{ matrix.cache || 'v0-rust' }}\n"));
    assert!(main.contains("{ os: ubuntu-latest, name: linux-x86_64 }\n"));
    for run in [
        "cargo build --workspace --locked",
        "cargo check -p malakt-mobile --locked",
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
  *git/ref/heads/stack*)
    call=$*
    name=${call#*git/ref/heads/}
    git rev-parse "origin/${name%% *}" ;;
  *"pulls?state=open&base="*) echo "$OPEN_PULLS" ;;
  *"--jq .head.ref") echo q7xk2mvp ;;
  *"--jq .title") echo w8pz ;;
esac"#,
        );
        std::fs::write(stack.settings(), SETTINGS).unwrap();
        stack.git(".", &["init", "-q", "-b", "main", "work"]);
        let config = stack.root.path().join("work/.git/config");
        let config = std::fs::OpenOptions::new().append(true).open(config);
        config.unwrap().write_all(REMOTE.as_bytes()).unwrap();
        let origin = stack.root.path().join("origin");
        std::fs::create_dir_all(origin.join("objects/info")).unwrap();
        std::fs::create_dir_all(origin.join("refs/heads")).unwrap();
        for (file, text) in [
            ("HEAD", "ref: refs/heads/main\n"),
            ("config", "[core]\n\tbare = true\n"),
            ("objects/info/alternates", "../../work/.git/objects\n"),
        ] {
            std::fs::write(origin.join(file), text).unwrap();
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
        let log = self.root.path().join("calls");
        std::fs::write(&log, "").unwrap();
        let out = self
            .clean("sh")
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
        self.git(
            "origin",
            &[
                "for-each-ref",
                "--format=%(refname:short)",
                "refs/heads/stack*",
            ],
        )
        .lines()
        .map(str::to_owned)
        .collect()
    }

    fn started_by_landing(&self) -> Vec<String> {
        self.run("stack-land.sh", &[])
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
    assert!(workflow.contains("\non:\n  push:\n    branches: ['stack-*']\n\n"));
    assert!(workflow.contains("  cancel-in-progress: true\n"));
    assert_eq!(workflow.matches("runs-on: ").count(), 1);
    assert!(workflow.contains("    runs-on: ubuntu-latest\n"));
    let runs: Vec<_> = workflow
        .lines()
        .filter_map(|line| line.strip_prefix("      - run: "))
        .collect();
    assert_eq!(
        runs,
        [
            "cargo test --workspace --locked --no-run",
            "cargo test --workspace --locked --no-fail-fast --lib --bins",
            "cargo build --workspace --locked",
            "cargo check -p malakt-mobile --locked",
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
fn landing_a_new_version_starts_the_release() {
    let stack = Stack::new();
    stack.put_on_the_stack("Cargo.toml", "[workspace.package]\nversion = \"0.1.1\"\n");
    assert_eq!(stack.started_by_landing(), ["ci.yml", "release.yml"]);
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
    let calls = stack.run("stack.sh", &["7"]);
    let head = stack.tip("q7xk2mvp");
    stack.git(
        "origin",
        &["merge-base", "--is-ancestor", FIRST, "q7xk2mvp"],
    );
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
    let calls = stack.run("stack.sh", &["7"]);
    assert_eq!(stack.tip("q7xk2mvp"), stack.head());
    assert!(calls.iter().any(|call| call.contains("pulls/7/merge")));
}

#[test]
fn only_a_commit_that_takes_in_another_branch_skips_the_checks() {
    let stack = Stack::new();
    stack.commit(".githooks/checked", "#!/bin/sh\nexit 1\n");
    stack.commit(".githooks/compile", "#!/bin/sh\nexit 1\n");
    stack.git("work", &["checkout", "-q", "-b", "other"]);
    stack.commit("k3vd", "k3vd");
    stack.git("work", &["checkout", "-q", "main"]);
    stack.commit("m4tr", "m4tr");
    let passes = || {
        stack
            .clean("sh")
            .arg(script("../.githooks/pre-commit"))
            .current_dir(stack.root.path().join("work"))
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(!passes());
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
fn the_desktop_and_phone_runs_both_ask_for_a_job_that_got_no_mac() {
    for name in ["ci.yml", "ios.yml"] {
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
    let calls = stack.run("stack.sh", &["7"]);
    stack.git(
        "origin",
        &["merge-base", "--is-ancestor", "main", "q7xk2mvp"],
    );
    stack.git(
        "origin",
        &["merge-base", "--is-ancestor", FIRST, "q7xk2mvp"],
    );
    assert!(calls.iter().any(|call| call.contains("merge_method=merge")));
}
