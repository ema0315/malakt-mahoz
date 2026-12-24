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
