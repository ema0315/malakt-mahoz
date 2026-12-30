#![cfg(unix)]

#[path = "common/executable.rs"]
mod executable;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const NAVIGATION: &str = r#"enum NavigationTest {
    func tests() {
            ("q7xk2m", first), ("w8dk3r", second), ("k92cvb", { [self] in try await third("r7a5s4") }),
    }

    private func first() async throws {
        await tap("m5zx82-add")
    }

    private func second() async throws {
        await tap("h74ma9-open")
    }

    private func third(_ name: String) async throws {
        await tap(name)
    }
}
"#;

const FINGERS: &str = "final class FingerTest: XCTestCase {
    @MainActor
    func testQ7xk() {
    }

    @MainActor
    func testW8dk() {
    }

    @MainActor
    func testK92c() {
    }
}
";

struct Phone(tempfile::TempDir);

impl Phone {
    fn new() -> Self {
        let phone = Self(tempfile::tempdir().unwrap());
        phone.write("crates/mobile/tests/NavigationTest.swift", NAVIGATION);
        phone.write("crates/mobile/tests/FingerTest.swift", FINGERS);
        phone.write("crates/mobile/ios/Bots.swift", &"\n".repeat(40));
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for name in ["scripts/phone-tests.mjs", "crates/mobile/ios/phone-test.sh"] {
            phone.write(name, &std::fs::read_to_string(root.join(name)).unwrap());
        }
        phone.git(&["init", "-q"]);
        phone.commit();
        phone
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let file = self.path(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap()
    }

    fn git(&self, args: &[&str]) {
        let mut git = self.command("git");
        git.args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@q7xk2mvp.example",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ]);
        assert!(git.args(args).status().unwrap().success());
    }

    fn commit_nothing(&self) {
        self.git(&["commit", "-q", "--allow-empty", "-m", "q7xk2m"]);
    }

    fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "q7xk2m"]);
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        for key in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"] {
            command.env_remove(key);
        }
        command
            .current_dir(self.0.path())
            .env("MALAKT_FAILED_TESTS", self.path("kept/failed-tests"));
        command
    }

    fn record(&self, run: usize, kind: &str, log: &str) {
        self.write("log", log);
        let done = self
            .command("node")
            .args(["scripts/phone-tests.mjs", "record", &run.to_string(), kind])
            .arg("log")
            .output()
            .unwrap();
        assert!(done.status.success());
    }

    fn chosen(&self) -> [String; 2] {
        let done = self
            .command("node")
            .args(["scripts/phone-tests.mjs", "first", "order", "HEAD~1"])
            .status()
            .unwrap();
        assert!(done.success());
        [self.read("order/navigation"), self.read("order/fingers")]
    }

    fn tested(&self, phase: &str, env: &[(&str, &str)]) -> Output {
        for name in ["simulator-test.sh", "finger-test.sh"] {
            let file = format!("crates/mobile/ios/{name}");
            let script = self.path(&file);
            std::fs::create_dir_all(script.parent().unwrap()).unwrap();
            executable::write(
                &script,
                r#"echo "${0##*/} ${*:2}|$MALAKT_ONLY|$MALAKT_PART" >> crates/ran
case "$0 $*" in
*finger-test.sh*) printf "Test Case '-[Fingers.FingerTest %s]' started.\n" "$2" > fingers.log; if [ "$2" = testW8dk ]; then mkdir finger-shots; : > finger-shots/flaw-1.png; exit 1; fi ;;
*) echo "Test q7xk2m" > navigation.log; : > navigation-errors.log ;;
esac"#,
            );
        }
        std::fs::create_dir_all(self.path("target/phone-tests/taken")).unwrap();
        std::fs::create_dir_all(self.path("phone-results")).unwrap();
        self.command("bash")
            .args(["crates/mobile/ios/phone-test.sh", "27", phase])
            .env("MALAKT_LANE_GAP", "0")
            .envs(env.iter().copied())
            .output()
            .unwrap()
    }

    fn ran(&self) -> Vec<String> {
        let mut ran: Vec<_> = self.read("crates/ran").lines().map(str::to_owned).collect();
        ran.sort();
        ran
    }
}

#[test]
fn phone_tests_that_failed_in_the_last_ten_runs_come_first_and_repeat() {
    let phone = Phone::new();
    phone.commit_nothing();
    let flaw = |name: &str| format!("Test {name}\nNavigation test flaw: touch m5zx82\n");
    phone.record(1, "navigation", &flaw("q7xk2m"));
    phone.record(2, "navigation", &flaw("w8dk3r"));
    phone.record(
        2,
        "fingers",
        "Test Case '-[Fingers.FingerTest testQ7xk]' started.\nTest Case '-[Fingers.FingerTest testQ7xk]' passed (1.0 seconds).\nTest Case '-[Fingers.FingerTest testW8dk]' started.\n",
    );
    for run in 3..=10 {
        phone.record(run, "navigation", "Test k92cvb\n");
    }
    assert_eq!(
        phone.chosen(),
        ["w8dk3r;q7xk2m;w8dk3r;q7xk2m;w8dk3r;q7xk2m", "testW8dk"]
    );
    phone.record(11, "navigation", "Test k92cvb\n");
    assert_eq!(phone.chosen(), ["w8dk3r;w8dk3r;w8dk3r", "testW8dk"]);
}

#[test]
fn phone_tests_related_to_the_change_come_first() {
    let phone = Phone::new();
    let mut screen = vec![String::new(); 40];
    screen[20] = "Button(\"m5zx82-add\")".into();
    phone.write("crates/mobile/ios/Bots.swift", &screen.join("\n"));
    phone.write(
        "crates/mobile/tests/NavigationTest.swift",
        &NAVIGATION.replace("tap(name)", "tap(name, 20)"),
    );
    phone.write(
        "crates/mobile/tests/FingerTest.swift",
        &FINGERS.replace("testK92c() {\n", "testK92c() {\n        up()\n"),
    );
    phone.commit();
    assert_eq!(phone.chosen(), ["k92cvb;q7xk2m", "testK92c"]);
}

#[test]
fn every_phone_test_runs_once_after_one_that_failed() {
    let phone = Phone::new();
    phone.write("target/phone-tests/order/navigation", "q7xk2m;q7xk2m");
    phone.write("target/phone-tests/order/fingers", "testW8dk");
    let first = phone.tested("first", &[]);
    assert!(!first.status.success());
    assert!(String::from_utf8_lossy(&first.stdout).contains("\n::error::落ちたテスト: testW8dk\n"));
    phone.tested("rest", &[]);
    for log in ["chosen", "finger-testW8dk", "fingers-2", "navigation-0"] {
        assert!(phone.path(&format!("phone-results/{log}.log")).exists());
    }
    assert!(phone
        .path("phone-results/finger-testW8dk-flaw-1.png")
        .exists());
    assert_eq!(
        phone.read("crates/ran").lines().collect::<Vec<_>>(),
        [
            "simulator-test.sh navigation|q7xk2m;q7xk2m|",
            "finger-test.sh testW8dk||",
            "finger-test.sh testQ7xk testK92c||",
            "simulator-test.sh navigation||0/1",
        ]
    );
}

#[test]
fn two_simulators_share_every_phone_test() {
    let phone = Phone::new();
    let two = [("MALAKT_SIMULATORS", "2")];
    phone.tested("first", &two);
    let fingers = [
        "finger-test.sh testK92c||",
        "finger-test.sh testQ7xk testW8dk||",
    ];
    assert_eq!(phone.ran(), fingers);
    phone.tested("rest", &two);
    assert_eq!(
        phone.ran(),
        [
            fingers[0],
            fingers[1],
            "simulator-test.sh navigation||0/4",
            "simulator-test.sh navigation||1/4",
            "simulator-test.sh navigation||2/4",
            "simulator-test.sh navigation||3/4",
        ]
    );
}

#[test]
fn chosen_phone_tests_repeat_without_the_others() {
    let phone = Phone::new();
    let only = [("MALAKT_ONLY", "q7xk2m;testQ7xk"), ("MALAKT_TIMES", "2")];
    assert!(phone.tested("first", &only).status.success());
    assert_eq!(
        phone.ran(),
        [
            "finger-test.sh testQ7xk||",
            "finger-test.sh testQ7xk||",
            "simulator-test.sh navigation|q7xk2m;q7xk2m|",
        ]
    );
}

#[test]
fn chosen_phone_tests_never_pass_on_main() {
    let workflow = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/ios.yml"),
    )
    .unwrap();
    let (device, phone) = workflow.split_once("\n  ios:\n").unwrap();
    assert!(device.contains(
        "\n  ios-device:\n    needs: ios\n    if: ${{ !cancelled() && !inputs.only }}\n"
    ));
    assert!(phone.contains(
        "        if: inputs.only && github.ref == 'refs/heads/main'\n        run: exit 1\n"
    ));
}

#[test]
fn phone_tests_in_english_leave_out_the_fingers_and_the_chosen_ones() {
    let phone = Phone::new();
    phone.write("target/phone-tests/order/navigation", "q7xk2m");
    let english = [("MALAKT_ENGLISH", "1")];
    assert!(phone.tested("first", &english).status.success());
    assert!(!phone.path("crates/ran").exists());
    phone.tested("rest", &english);
    assert_eq!(phone.ran(), ["simulator-test.sh navigation||0/1"]);
}

#[test]
fn a_phone_test_that_counts_what_the_others_did_is_not_chosen_alone() {
    let phone = Phone::new();
    phone.commit_nothing();
    let log = "Test pressed settings\nNavigation test flaw: q7xk2m\n";
    phone.record(1, "navigation", log);
    assert_eq!(phone.chosen(), ["", ""]);
}

#[test]
fn finger_tests_that_need_a_prepared_app_run_on_it_one_at_a_time() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
    let tests = read("crates/mobile/tests/FingerTest.swift");
    let finger = read("crates/mobile/ios/finger-test.sh");
    let phone = read("crates/mobile/ios/phone-test.sh");
    let prepared: Vec<&str> = finger
        .lines()
        .filter_map(|line| line.split_once("case \"$name\" in ")?.1.split_once(')'))
        .flat_map(|(names, _)| names.split('|').map(str::trim))
        .collect();
    for test in tests.split("    func test").skip(1) {
        if !test.contains("launchEnvironment[\"MALAKT_FINGER_") {
            continue;
        }
        let name = format!("test{}", test.split('(').next().unwrap());
        assert!(prepared.contains(&name.as_str()), "{name}");
        assert!(phone.contains(&format!("={name}\n")), "{name}");
    }
}

#[test]
fn every_simulator_is_started_before_the_build() {
    let phone = Phone::new();
    let done = phone.tested("boot", &[("MALAKT_SIMULATORS", "2")]);
    assert!(done.status.success(), "{done:?}");
    assert_eq!(
        phone.ran(),
        ["simulator-test.sh boot||", "simulator-test.sh boot||"]
    );
}
