use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use gpui_kit::*;
use serde::{Deserialize, Serialize};
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System};

pub const AWAY_SECONDS: i64 = 10 * 60;
const ASK: &str = "idle.ask";
const ANSWER: &str = "idle.answer";
const ANSWER_STEP: Duration = Duration::from_millis(100);
const ANSWER_STEPS: u32 = 100;
const SHELLS: [&str; 11] = [
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "ksh",
    "tcsh",
    "csh",
    "nu",
    "pwsh",
    "powershell",
];
const CONSOLE_HOST: &str = "conhost";
const LINE_EDITORS: [&str; 3] = ["bash", "zsh", "fish"];
const PROMPT_MARKED: [&str; 3] = ["cmd", "powershell", "pwsh"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    Recent,
    Terminal,
    Bot,
    Draft,
    Download,
    Sync,
    Page,
    Unsure,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Shelled {
    Typing,
    Native {
        pid: Option<u32>,
        sent: Option<u64>,
        unprompted: bool,
    },
    Wsl {
        distro: String,
        job: String,
        sent: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Process {
    pid: u32,
    parent: Option<u32>,
    name: String,
    started: u64,
    computing: bool,
}

#[derive(Default)]
struct Answers(Vec<(u64, Option<Why>)>);

impl Global for Answers {}

fn program(name: &str) -> String {
    let name = name.trim_start_matches('-').to_ascii_lowercase();
    name.strip_suffix(".exe").unwrap_or(&name).to_owned()
}

fn at_prompt(
    shell: u32,
    sent: Option<u64>,
    unprompted: bool,
    now: u64,
    all: &[Process],
    in_front: impl Fn(u32) -> bool,
    reading: impl Fn(u32) -> bool,
) -> bool {
    let Some(root) = all.iter().find(|process| process.pid == shell) else {
        return false;
    };
    let name = program(&root.name);
    let known = name == "cmd" || SHELLS.contains(&name.as_str());
    let reads = LINE_EDITORS.contains(&name.as_str()) && reading(shell);
    let asking = unprompted && PROMPT_MARKED.contains(&name.as_str());
    if !known || root.computing || reads || asking {
        return false;
    }
    let mut children = all
        .iter()
        .filter(|child| {
            child.parent == Some(shell)
                && child.started >= root.started
                && program(&child.name) != CONSOLE_HOST
        })
        .peekable();
    if children.peek().is_none() {
        return true;
    }
    let resident = |child: &Process| {
        sent.is_none_or(|sent| now.saturating_sub(child.started) > sent.saturating_add(1))
    };
    children.all(resident) && in_front(shell)
}

fn same_group(told: &str) -> bool {
    let mut groups = told.split_whitespace();
    matches!((groups.next(), groups.next()), (Some(own), Some(front)) if own == front)
}

fn in_front(shell: u32) -> bool {
    let asked = || {
        std::process::Command::new("ps")
            .args(["-o", "pgid=,tpgid=", "-p", &shell.to_string()])
            .output()
    };
    cfg!(unix)
        && asked().is_ok_and(|told| {
            told.status.success() && same_group(&String::from_utf8_lossy(&told.stdout))
        })
}

fn cooked(told: &str) -> bool {
    told.split_whitespace().any(|mode| mode == "icanon")
}

fn line_mode(shell: u32) -> Option<bool> {
    let asked = std::process::Command::new("ps")
        .args(["-o", "tty=", "-p", &shell.to_string()])
        .output()
        .ok()?;
    let tty = String::from_utf8_lossy(&asked.stdout).trim().to_owned();
    let terminal = std::fs::File::open(format!("/dev/{tty}")).ok()?;
    let told = std::process::Command::new("stty")
        .arg("-a")
        .stdin(terminal)
        .output()
        .ok()?;
    told.status
        .success()
        .then(|| cooked(&String::from_utf8_lossy(&told.stdout)))
}

fn reading(shell: u32) -> bool {
    cfg!(unix) && line_mode(shell).unwrap_or(true)
}

fn runnable(told: &str) -> BTreeSet<u32> {
    told.lines()
        .filter_map(|line| {
            let (pid, state) = line.trim().split_once(' ')?;
            state
                .trim_start()
                .starts_with('R')
                .then(|| pid.parse().ok())?
        })
        .collect()
}

fn asked_runnable() -> Option<BTreeSet<u32>> {
    let told = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,state="])
        .output()
        .ok()?;
    told.status
        .success()
        .then(|| runnable(&String::from_utf8_lossy(&told.stdout)))
}

fn computing(pid: u32, status: ProcessStatus, asked: &Option<BTreeSet<u32>>) -> bool {
    if cfg!(target_os = "macos") {
        asked.as_ref().is_none_or(|pids| pids.contains(&pid))
    } else {
        cfg!(unix) && status == ProcessStatus::Run
    }
}

fn processes() -> Vec<Process> {
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, ProcessRefreshKind::new());
    let asked = cfg!(target_os = "macos").then(asked_runnable).flatten();
    system
        .processes()
        .values()
        .filter(|process| process.thread_kind().is_none())
        .filter(|process| process.status() != ProcessStatus::Zombie)
        .map(|process| Process {
            pid: process.pid().as_u32(),
            parent: process.parent().map(|parent| parent.as_u32()),
            name: process.name().to_string_lossy().into_owned(),
            started: process.start_time(),
            computing: computing(process.pid().as_u32(), process.status(), &asked),
        })
        .collect()
}

fn terminals(
    tabs: &[Shelled],
    now: u64,
    list: impl FnOnce() -> Vec<Process>,
    in_front: impl Fn(u32) -> bool,
    reading: impl Fn(u32) -> bool,
    wsl: impl Fn(&str, &[(String, Option<u64>)]) -> std::io::Result<Vec<String>>,
) -> Option<Why> {
    if tabs.contains(&Shelled::Typing) {
        return Some(Why::Draft);
    }
    let mut native = Vec::new();
    let mut jobs = BTreeMap::<&str, Vec<(String, Option<u64>)>>::new();
    for tab in tabs {
        match tab {
            Shelled::Typing => {}
            Shelled::Native {
                pid: Some(pid),
                sent,
                unprompted,
            } => native.push((*pid, *sent, *unprompted)),
            Shelled::Native { pid: None, .. } => return Some(Why::Unsure),
            Shelled::Wsl { distro, job, sent } => {
                jobs.entry(distro).or_default().push((job.clone(), *sent))
            }
        }
    }
    if !native.is_empty() {
        let all = list();
        let waiting = |(pid, sent, unprompted): &(u32, Option<u64>, bool)| {
            at_prompt(*pid, *sent, *unprompted, now, &all, &in_front, &reading)
        };
        if !native.iter().all(waiting) {
            return Some(Why::Terminal);
        }
    }
    for (distro, jobs) in jobs {
        let Ok(idle) = wsl(distro, &jobs) else {
            return Some(Why::Unsure);
        };
        if !jobs.iter().all(|(job, _)| idle.contains(job)) {
            return Some(Why::Terminal);
        }
    }
    None
}

fn recent(last_input: i64, now: i64) -> bool {
    now - last_input < AWAY_SECONDS
}

fn drafting(cx: &mut App) -> bool {
    cx.windows().into_iter().any(|window| {
        let view = crate::main_view_in(window, cx);
        view.is_some_and(|view| view.read(cx).has_draft(cx))
    })
}

fn here_now(cx: &mut App) -> Option<Why> {
    let db = crate::db::shared(cx).read(cx);
    let locked_away = !db.unlocked && !db.verifying;
    if !locked_away && recent(db.last_input, crate::db::unix_now()) {
        return Some(Why::Recent);
    }
    if crate::ai::shared(cx).read(cx).busy_anywhere(cx) {
        return Some(Why::Bot);
    }
    let downloads = crate::downloads::shared(cx);
    if downloads.read(cx).items.iter().any(|item| item.running()) {
        return Some(Why::Download);
    }
    let syncing = crate::caldav::shared(cx).read(cx).any_busy();
    if syncing || crate::remote::shared(cx).read(cx).moving() {
        return Some(Why::Sync);
    }
    drafting(cx).then_some(Why::Draft)
}

async fn elsewhere(cx: &mut AsyncApp) -> Option<Why> {
    let asked = cx.update(|cx| {
        cx.set_global(Answers::default());
        let asked = crate::ipc::child_count(cx);
        if asked > 0 {
            crate::ipc::send_note(None, ASK, serde_json::Value::Null, cx);
        }
        asked
    });
    for _ in 0..ANSWER_STEPS {
        let (busy, answered) = cx.update(|cx| {
            let answers = &cx.global::<Answers>().0;
            (answers.iter().find_map(|(_, why)| *why), answers.len())
        });
        if busy.is_some() || answered >= asked {
            return busy;
        }
        cx.background_executor().timer(ANSWER_STEP).await;
    }
    Some(Why::Unsure)
}

pub fn why_busy(cx: &mut App) -> Task<Option<Why>> {
    if let Some(why) = here_now(cx) {
        return Task::ready(Some(why));
    }
    cx.spawn(async move |cx| {
        if let Some(why) = elsewhere(cx).await {
            return Some(why);
        }
        if let Some(why) = crate::browser::busy_pages(cx).await {
            return Some(why);
        }
        let tabs = cx.update(|cx| crate::term::shared(cx).read(cx).shelled());
        let shells = cx
            .background_executor()
            .spawn(async move {
                let now = crate::db::unix_now().max(0) as u64;
                let wsl = malakt_ai::shell::wsl_idle;
                terminals(&tabs, now, processes, in_front, reading, wsl)
            })
            .await;
        shells.or_else(|| cx.update(here_now))
    })
}

fn answer(cx: &mut App) {
    cx.spawn(async move |cx| {
        let why = match cx.update(drafting) {
            true => Some(Why::Draft),
            false => crate::browser::busy_pages(cx).await,
        };
        cx.update(|cx| {
            let body = serde_json::json!({ "why": why });
            if !crate::ipc::send_note(Some(0), ANSWER, body, cx) {
                eprintln!(
                    "{}",
                    malakt_words::say!("作業中かどうかを、アプリに返せませんでした")
                );
            }
        });
    })
    .detach();
}

pub(crate) fn init(cx: &mut App) {
    crate::ipc::on_note(ASK, |_, _, cx| answer(cx), cx);
    crate::ipc::on_note(
        ANSWER,
        |body, from, cx| {
            let why = match serde_json::from_value::<Option<Why>>(body["why"].clone()) {
                Ok(why) => why,
                Err(_) => Some(Why::Unsure),
            };
            cx.default_global::<Answers>().0.push((from, why));
        },
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::{cooked, recent, runnable, same_group, terminals, why_busy, Process, Shelled, Why};

    const SHELL: u32 = 70;

    fn process(pid: u32, parent: u32, name: &str, started: u64) -> Process {
        Process {
            pid,
            parent: Some(parent),
            name: name.to_owned(),
            started,
            computing: false,
        }
    }

    const NOW: u64 = 100;

    fn judged(pid: Option<u32>, sent: Option<u64>, front: bool, all: Vec<Process>) -> Option<Why> {
        terminals(
            &[Shelled::Native {
                pid,
                sent,
                unprompted: false,
            }],
            NOW,
            || all,
            |_| front,
            |_| false,
            |_, _| unreachable!(),
        )
    }

    fn native(pid: Option<u32>, all: Vec<Process>) -> Option<Why> {
        judged(pid, Some(NOW), false, all)
    }

    #[test]
    fn a_shell_at_its_prompt_is_idle_on_every_os() {
        for name in ["zsh", "-bash", "pwsh.exe", "PowerShell.exe", "cmd.exe"] {
            let all = vec![process(SHELL, 1, name, 5)];
            assert_eq!(native(Some(SHELL), all), None, "{name}");
        }
    }

    #[test]
    fn a_windows_shell_without_a_new_prompt_is_working() {
        let judged = |name: &str, unprompted| {
            let all = vec![process(SHELL, 1, name, 5)];
            terminals(
                &[Shelled::Native {
                    pid: Some(SHELL),
                    sent: Some(NOW),
                    unprompted,
                }],
                NOW,
                || all,
                |_| unreachable!(),
                |_| false,
                |_, _| unreachable!(),
            )
        };
        for name in ["cmd.exe", "powershell.exe", "pwsh.exe"] {
            assert_eq!(judged(name, true), Some(Why::Terminal), "{name}");
            assert_eq!(judged(name, false), None, "{name}");
        }
        assert_eq!(judged("-zsh", true), None);
    }

    #[test]
    fn a_shell_that_started_something_is_working() {
        for name in [
            "ssh",
            "tmux: client",
            "claude",
            "node.exe",
            "bash",
            "wsl.exe",
        ] {
            let all = vec![process(SHELL, 1, "zsh", 5), process(71, SHELL, name, 5)];
            assert_eq!(native(Some(SHELL), all), Some(Why::Terminal), "{name}");
        }
    }

    #[test]
    fn a_console_host_and_an_older_process_with_a_reused_parent_id_are_not_its_work() {
        let all = vec![
            process(SHELL, 1, "cmd.exe", 5),
            process(71, SHELL, "conhost.exe", 6),
            process(72, SHELL, "q7xk2mvp.exe", 4),
        ];
        assert_eq!(native(Some(SHELL), all), None);
    }

    #[test]
    fn a_shell_that_cannot_be_told_to_be_waiting_is_working() {
        let replaced = vec![process(SHELL, 1, "ssh", 5)];
        assert_eq!(native(Some(SHELL), replaced), Some(Why::Terminal));
        let mut computing = process(SHELL, 1, "bash", 5);
        computing.computing = true;
        assert_eq!(native(Some(SHELL), vec![computing]), Some(Why::Terminal));
        assert_eq!(native(Some(SHELL), Vec::new()), Some(Why::Terminal));
        assert_eq!(native(None, Vec::new()), Some(Why::Unsure));
    }

    #[test]
    fn a_process_up_since_before_the_first_line_is_not_work_while_the_shell_is_in_front() {
        let shell = || process(SHELL, 1, "zsh", 5);
        let ask = |sent, front, started| {
            let all = vec![shell(), process(71, SHELL, "gitstatusd", started)];
            judged(Some(SHELL), sent, front, all)
        };
        assert_eq!(ask(Some(10), true, 88), None);
        assert_eq!(ask(Some(10), true, 89), Some(Why::Terminal));
        assert_eq!(ask(None, true, 99), None);
        assert_eq!(ask(Some(10), false, 5), Some(Why::Terminal));
        assert_eq!(ask(None, false, 5), Some(Why::Terminal));
    }

    #[test]
    fn only_processes_listed_as_runnable_are_computing() {
        let told = "  70 Ss\n  71 R+\n 812 R\n 904 S+\n";
        assert_eq!(runnable(told), [71, 812].into());
    }

    #[test]
    fn a_shell_is_in_front_when_its_group_holds_the_terminal() {
        assert!(same_group("  812   812\n"));
        assert!(!same_group("812 904"));
        assert!(!same_group("812 -1"));
        assert!(!same_group(""));
    }

    #[test]
    fn a_shell_reading_a_line_with_a_builtin_is_working() {
        let judged = |name: &str| {
            let all = vec![process(SHELL, 1, name, 5)];
            terminals(
                &[Shelled::Native {
                    pid: Some(SHELL),
                    sent: Some(NOW),
                    unprompted: false,
                }],
                NOW,
                || all,
                |_| unreachable!(),
                |_| true,
                |_, _| unreachable!(),
            )
        };
        assert_eq!(judged("-zsh"), Some(Why::Terminal));
        assert_eq!(judged("bash"), Some(Why::Terminal));
        assert_eq!(judged("dash"), None);
        assert!(cooked("speed 38400 baud; icanon echo"));
        assert!(!cooked("speed 38400 baud; -icanon echo"));
    }

    #[gpui_kit::test]
    fn a_picked_comment_is_something_not_yet_sent(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| crate::init(malakt_core::Store::open_in_memory().unwrap(), cx));
        cx.update(|cx| {
            crate::ai::shared(cx).update(cx, |session, cx| {
                assert!(!session.holds_picks());
                session.attach_comment("q7xk2mvp", "h3ndwzr".into(), cx);
                assert!(session.holds_picks());
            });
        });
    }

    fn wsl(job: &str) -> Shelled {
        Shelled::Wsl {
            distro: "q7xk2mvp".into(),
            job: job.into(),
            sent: Some(7),
        }
    }

    #[test]
    fn a_wsl_shell_is_idle_only_when_the_distribution_says_so() {
        let ask = |idle: &[&str]| {
            let idle: Vec<String> = idle.iter().map(|job| (*job).to_owned()).collect();
            terminals(
                &[wsl("a"), wsl("b")],
                NOW,
                || unreachable!(),
                |_| unreachable!(),
                |_| unreachable!(),
                move |distro, jobs| {
                    assert_eq!((distro, jobs.len()), ("q7xk2mvp", 2));
                    Ok(idle.clone())
                },
            )
        };
        assert_eq!(ask(&["a", "b"]), None);
        assert_eq!(ask(&["b"]), Some(Why::Terminal));
        let failed = terminals(
            &[wsl("a")],
            NOW,
            || unreachable!(),
            |_| unreachable!(),
            |_| unreachable!(),
            |_, _| Err(std::io::Error::other("x7pq")),
        );
        assert_eq!(failed, Some(Why::Unsure));
    }

    #[test]
    fn a_line_left_unsent_is_waited_for_without_looking_at_processes() {
        let quiet = Shelled::Native {
            pid: Some(SHELL),
            sent: None,
            unprompted: false,
        };
        let why = terminals(
            &[quiet, Shelled::Typing],
            NOW,
            || unreachable!(),
            |_| unreachable!(),
            |_| unreachable!(),
            |_, _| unreachable!(),
        );
        assert_eq!(why, Some(Why::Draft));
    }

    #[test]
    fn a_touch_within_ten_minutes_is_recent() {
        assert!(recent(1_000, 1_599));
        assert!(!recent(1_000, 1_600));
    }

    #[gpui_kit::test]
    async fn a_locked_app_does_not_wait_out_the_last_touch(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| crate::init(malakt_core::Store::open_in_memory().unwrap(), cx));
        let shared = cx.update(|cx| crate::db::shared(cx));
        cx.update(crate::db::note_input);
        cx.update(|cx| shared.update(cx, |db, _| db.unlocked = false));
        assert_eq!(cx.update(why_busy).await, None);
        cx.update(|cx| shared.update(cx, |db, _| db.verifying = true));
        assert_eq!(cx.update(why_busy).await, Some(Why::Recent));
        cx.update(|cx| shared.update(cx, |db, _| db.verifying = false));
        cx.update(|cx| crate::ai::shared(cx).update(cx, |session, _| session.busy = true));
        assert_eq!(cx.update(why_busy).await, Some(Why::Bot));
    }

    #[gpui_kit::test]
    async fn an_app_left_alone_with_nothing_running_is_idle(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| crate::init(malakt_core::Store::open_in_memory().unwrap(), cx));
        cx.update(|cx| {
            crate::db::shared(cx).update(cx, |db, _| db.last_input = 0);
        });
        let judged = cx.update(why_busy);
        assert_eq!(judged.await, None);
        cx.update(crate::db::note_input);
        let judged = cx.update(why_busy);
        assert_eq!(judged.await, Some(Why::Recent));
    }
}
