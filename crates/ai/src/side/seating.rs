use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use malakt_core::Store;
use serde::{Deserialize, Serialize};

use super::{Side, Work};
use crate::agent::Cli;
use crate::agents_here::signs_script;
use crate::cursor;
use crate::shell::{self, Shell, Spec};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Around {
    pub setting: Shell,
    pub windows: Shell,
    pub wsl: Option<Shell>,
    pub fixed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seat {
    pub shell: Shell,
    pub own_tools: bool,
    pub other: Option<Shell>,
}

pub const OTHER_SIDE: &str = "malakt-mahoz:other-side";

pub const SIDES: &str = "ai.agent_sides";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub at: Work,
    pub ran: String,
    pub setting: String,
    pub work: Option<Work>,
    pub switched: bool,
    pub profile: Option<String>,
    pub usual: String,
    #[serde(default)]
    pub set_aside: bool,
}

pub type Sides = BTreeMap<String, Held>;

pub fn read_sides(saved: Option<&str>) -> Sides {
    let Some(saved) = saved else {
        return Sides::new();
    };
    serde_json::from_str(saved).unwrap_or_else(|error| {
        eprintln!("could not read where agents ran: {error}");
        Sides::new()
    })
}

pub const READY_FOR: Duration = Duration::from_secs(5 * 60);

pub fn of_shell(shell: &Shell) -> Side {
    match shell.is_wsl() {
        true => Side::Wsl,
        false => Side::Windows,
    }
}

impl Around {
    fn on(&self, side: Side, distro: Option<&str>) -> Option<Shell> {
        match side {
            Side::Windows => Some(self.windows.clone()),
            Side::Wsl => match distro {
                Some(distro) => Some(Shell::Wsl {
                    distro: distro.to_owned(),
                }),
                None if self.setting.is_wsl() => Some(self.setting.clone()),
                None => self.wsl.clone(),
            },
        }
    }
}

pub fn shell_for(work: Option<&Work>, around: &Around, ready: impl Fn(&Shell) -> bool) -> Shell {
    let setting = around.setting.clone();
    if matches!(setting, Shell::Unix { .. }) {
        return setting;
    }
    let wanted = work
        .filter(|_| !around.fixed)
        .and_then(|work| around.on(work.side, work.distro.as_deref()))
        .unwrap_or_else(|| setting.clone());
    let fallback = || match of_shell(&wanted) {
        Side::Wsl => around.windows.clone(),
        Side::Windows => setting.clone(),
    };
    match usable(&wanted, &setting, &ready) {
        true => wanted.clone(),
        false => fallback(),
    }
}

pub fn seat(work: Option<&Work>, around: &Around, ready: impl Fn(&Shell) -> bool) -> Seat {
    let shell = shell_for(work, around, &ready);
    if matches!(shell, Shell::Unix { .. }) {
        return Seat {
            shell,
            own_tools: false,
            other: None,
        };
    }
    let side = of_shell(&shell);
    let known = work.map(|work| work.side);
    let own_tools = match side {
        Side::Wsl => known != Some(Side::Windows),
        Side::Windows => known == Some(Side::Windows),
    };
    Seat {
        other: opposite(&shell, around, ready).filter(|_| !around.fixed),
        shell,
        own_tools,
    }
}

pub fn where_installed(
    seat: Seat,
    work: Option<&Work>,
    fixed: bool,
    spare: Option<&Shell>,
    ready: impl Fn(&Shell) -> bool,
) -> Seat {
    let windows = !matches!(seat.shell, Shell::Unix { .. }) && !seat.shell.is_wsl();
    match spare.filter(|spare| windows && !fixed && !ready(&seat.shell) && ready(spare)) {
        Some(spare) => Seat {
            shell: spare.clone(),
            own_tools: work.is_none_or(|work| work.side != Side::Windows),
            other: None,
        },
        None => seat,
    }
}

fn opposite(shell: &Shell, around: &Around, ready: impl Fn(&Shell) -> bool) -> Option<Shell> {
    let other = match of_shell(shell) {
        Side::Wsl => Some(around.windows.clone()),
        Side::Windows => around.on(Side::Wsl, None),
    };
    other.filter(|other| other != shell && ready(other))
}

fn usable(shell: &Shell, setting: &Shell, ready: impl Fn(&Shell) -> bool) -> bool {
    shell == setting && !setting.is_wsl() || ready(shell)
}

pub fn seated(
    held: Option<&Held>,
    work: Option<&Work>,
    around: &Around,
    ready: impl Fn(&Shell) -> bool,
) -> (Seat, bool) {
    let again = held
        .filter(|_| !around.fixed && !matches!(around.setting, Shell::Unix { .. }))
        .filter(|held| !held.set_aside)
        .filter(|held| held.switched && held.work.as_ref() == work)
        .filter(|held| held.setting == around.setting.profile_id())
        .and_then(|held| around.on(held.at.side, held.at.distro.as_deref()))
        .filter(|shell| usable(shell, &around.setting, &ready));
    match again {
        Some(shell) => {
            let seat = Seat {
                other: opposite(&shell, around, &ready),
                shell,
                own_tools: true,
            };
            (seat, true)
        }
        None => (seat(work, around, ready), false),
    }
}

pub fn held(
    shell: &Shell,
    around: &Around,
    work: Option<&Work>,
    switched: bool,
    (profile, usual): (Option<&str>, &Shell),
) -> Option<Held> {
    if matches!(shell, Shell::Unix { .. }) {
        return None;
    }
    let distro = match shell {
        Shell::Wsl { distro } => Some(distro.clone()),
        _ => None,
    };
    Some(Held {
        at: Work {
            side: of_shell(shell),
            distro,
        },
        ran: shell.profile_id(),
        setting: around.setting.profile_id(),
        work: work.cloned(),
        switched,
        profile: profile.map(str::to_owned),
        usual: usual.profile_id(),
        set_aside: false,
    })
}

pub fn launched(held: Option<&Held>, profile: Option<&str>) -> Option<String> {
    held.filter(|held| !held.set_aside)
        .filter(|held| held.profile.as_deref() == profile && held.ran != held.usual)
        .map(|held| held.ran.clone())
}

pub fn resumed(turn: &Shell, ran: Shell, ready: impl Fn(&Shell) -> bool) -> Option<Shell> {
    let unix = |shell: &Shell| matches!(shell, Shell::Unix { .. });
    (!unix(turn) && !unix(&ran) && usable(&ran, turn, ready)).then_some(ran)
}

fn name_of(side: Side) -> &'static str {
    match side {
        Side::Windows => "Windows",
        Side::Wsl => "WSL",
    }
}

pub fn note(shell: &Shell, other: &Shell) -> String {
    format!(
        "(From the app: you are running on {}. Only if this job cannot be done here because its files or tools are on {}, reply with exactly `{OTHER_SIDE}` and nothing else.)\n\n",
        name_of(of_shell(shell)),
        name_of(of_shell(other)),
    )
}

pub fn asks_other(reply: &str) -> bool {
    reply.trim().trim_matches('`') == OTHER_SIDE
}

pub fn may_ask_other(shown: &str) -> bool {
    let shown = shown.trim().trim_start_matches('`');
    !shown.is_empty() && (OTHER_SIDE.starts_with(shown) || asks_other(shown))
}

pub fn localize(text: &str, roots: &[String]) -> String {
    let mut text = text.to_owned();
    for root in roots.iter().filter(|root| !root.is_empty()) {
        let inside = malakt_term::drop::wsl_path(root);
        let escaped = root.replace('\\', r"\\");
        for root in [escaped.as_str(), root.as_str()] {
            let mut out = String::new();
            let mut rest = text.as_str();
            while let Some(at) = rest.find(root) {
                let before = &rest[..at];
                out.push_str(before);
                out.push_str(&inside);
                rest = &rest[at + root.len()..];
                let end = path_end(before, rest);
                out.push_str(&rest[..end].replace(r"\\", "/").replace('\\', "/"));
                rest = &rest[end..];
            }
            out.push_str(rest);
            text = out;
        }
    }
    text
}

fn path_end(before: &str, after: &str) -> usize {
    let closing = match before.chars().next_back() {
        Some(quote @ ('"' | '\'' | '`')) => Some(quote),
        Some('\u{300c}') => Some('\u{300d}'),
        _ => None,
    };
    let quoted = closing.and_then(|closing| {
        let end = after.find([closing, '\n'])?;
        after[end..].starts_with(closing).then_some(end)
    });
    match quoted {
        Some(end) if before.ends_with(r#"\""#) && after[..end].ends_with('\\') => end - 1,
        Some(end) => end,
        None => after
            .find(|c: char| c.is_whitespace() || "\"'`)]>\u{ff09}\u{300d}".contains(c))
            .unwrap_or(after.len()),
    }
}

fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

pub fn program_spec(shell: &Shell, programs: &[&str], args: &[String]) -> Spec {
    let first = programs.first().copied().unwrap_or_default();
    if !shell.is_wsl() {
        return Spec::direct(first, args.to_vec());
    }
    let found: Vec<String> = programs
        .iter()
        .map(|program| format!("command -v {}", quote(program)))
        .collect();
    let program = format!("\"$({})\"", found.join(" || "));
    let args: Vec<String> = args.iter().map(|arg| quote(arg)).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    shell.program_spec(&program, &args)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Need {
    pub programs: Vec<String>,
    pub signs: Option<String>,
}

impl Need {
    pub fn agent(id: &str, command: &str) -> Self {
        Self {
            programs: crate::acp::programs(command),
            signs: signs_script(id),
        }
    }

    pub fn cursor(keyed: bool) -> Self {
        Self {
            programs: vec!["cursor-agent".to_owned(), "agent".to_owned()],
            signs: signs_script("acp-cursor").filter(|_| !keyed),
        }
    }

    pub fn cli(cli: Cli) -> Self {
        let program = match cli {
            Cli::Cursor => return Self::cursor(false),
            cli => cli.program(),
        };
        Self {
            programs: vec![program.to_owned()],
            signs: signs_script(&format!("acp-{}", cli.key())),
        }
    }

    fn script(&self) -> String {
        let programs: Vec<String> = self.programs.iter().map(|p| quote(p)).collect();
        let found = format!(
            "f=; for p in {}; do case \"$(command -v \"$p\" 2>/dev/null)\" in \"\"|/mnt/[a-z]/*) ;; *) f=1;; esac; done; [ -n \"$f\" ]",
            programs.join(" ")
        );
        match &self.signs {
            Some(signs) => format!("{found} && {{ {signs}; }}"),
            None => found,
        }
    }
}

type Known = Mutex<Option<HashMap<(String, Need), (Instant, bool)>>>;

static READY: Known = Mutex::new(None);

fn remembered(distro: &str, need: &Need, ask: impl FnOnce() -> Option<bool>) -> bool {
    let key = (distro.to_owned(), need.clone());
    let held = READY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default()
        .get(&key)
        .filter(|(at, _)| at.elapsed() < READY_FOR)
        .map(|(_, ready)| *ready);
    if let Some(ready) = held {
        return ready;
    }
    let Some(ready) = ask() else {
        return false;
    };
    READY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default()
        .insert(key, (Instant::now(), ready));
    ready
}

pub fn ready(shell: &Shell, need: &Need) -> bool {
    let Shell::Wsl { distro } = shell else {
        return need
            .programs
            .iter()
            .any(|program| shell::installed(program));
    };
    remembered(distro, need, || {
        match shell::run(&shell.spec(&need.script())) {
            Ok((code, _, _)) => code.map(|code| code == 0),
            Err(error) => {
                eprintln!("could not check {}: {error}", shell.name());
                None
            }
        }
    })
}

pub fn cursor_ready(shell: &Shell, need: &Need) -> bool {
    if shell.is_wsl() {
        return ready(shell, need);
    }
    let windows = cfg!(windows);
    let versions = cursor::cli_versions_dir(windows, |name| std::env::var(name).ok());
    cursor::cli_here(
        shell::installed,
        versions.as_deref(),
        cursor::cli_launcher(windows),
    )
}

pub fn read_held(store: &Store, chat: &str) -> Option<Held> {
    read_all(store).remove(chat)
}

pub fn read_all(store: &Store) -> Sides {
    match store.setting(SIDES) {
        Ok(saved) => read_sides(saved.as_deref()),
        Err(error) => {
            eprintln!("could not read where agents ran: {error}");
            Sides::new()
        }
    }
}

pub fn set_aside(store: &mut Store, chat: &str) -> malakt_core::Result<Sides> {
    let mut sides = read_all(store);
    if let Some(held) = sides.get_mut(chat).filter(|held| !held.set_aside) {
        held.set_aside = true;
        let saved = serde_json::to_string(&sides)?;
        store.set_setting(SIDES, Some(&saved))?;
    }
    Ok(sides)
}

pub fn keep(store: &mut Store, chat: &str, held: Held) -> malakt_core::Result<Sides> {
    let mut sides = read_all(store);
    if sides.get(chat) != Some(&held) {
        sides.insert(chat.to_owned(), held);
        let saved = serde_json::to_string(&sides)?;
        store.set_setting(SIDES, Some(&saved))?;
    }
    Ok(sides)
}

#[cfg(test)]
mod tests {
    use super::super::of_path;
    use super::*;

    fn wsl(distro: &str) -> Shell {
        Shell::Wsl {
            distro: distro.into(),
        }
    }

    fn around(setting: Shell) -> Around {
        Around {
            setting,
            windows: Shell::Cmd,
            wsl: Some(wsl("q7xk")),
            fixed: false,
        }
    }

    fn work(path: &str) -> Option<Work> {
        of_path(path)
    }

    #[test]
    fn an_agent_installed_only_in_wsl_is_started_there() {
        let windows = Shell::PowerShell {
            program: "q7xk2mvp".into(),
            legacy: false,
        };
        let wsl = Shell::Wsl {
            distro: "h3nd8wzr".into(),
        };
        let seat = || Seat {
            shell: windows.clone(),
            own_tools: false,
            other: None,
        };
        let moved = |fixed: bool, on_windows: bool, on_wsl: bool| {
            let ready = |shell: &Shell| match shell.is_wsl() {
                true => on_wsl,
                false => on_windows,
            };
            where_installed(seat(), None, fixed, Some(&wsl), ready).shell
        };
        assert_eq!(moved(false, false, true), wsl);
        assert_eq!(moved(false, true, true), windows);
        assert_eq!(moved(false, false, false), windows);
        assert_eq!(moved(true, false, true), windows);
    }

    #[test]
    fn the_work_folder_comes_before_the_setting_and_the_setting_before_nothing() {
        let all = |_: &Shell| true;
        let linux = seat(work("/home/q7xk/a").as_ref(), &around(Shell::Cmd), all);
        assert_eq!(
            (linux.shell, linux.own_tools, linux.other),
            (wsl("q7xk"), true, Some(Shell::Cmd))
        );
        let windows = seat(work(r"C:\q7xk").as_ref(), &around(wsl("zr4n")), all);
        assert_eq!(
            (windows.shell, windows.own_tools, windows.other),
            (Shell::Cmd, true, Some(wsl("zr4n")))
        );
        let unknown = seat(None, &around(Shell::Cmd), all);
        assert_eq!((unknown.shell, unknown.own_tools), (Shell::Cmd, false));
        let unknown = seat(None, &around(wsl("zr4n")), all);
        assert_eq!((unknown.shell, unknown.own_tools), (wsl("zr4n"), true));
    }

    #[test]
    fn a_chosen_shell_comes_before_the_work_folder_and_where_it_switched_to() {
        let all = |_: &Shell| true;
        let chosen = |setting: Shell| Around {
            fixed: true,
            ..around(setting)
        };
        let linux = work("/home/q7xk/a");
        let kept = after_switching(linux.as_ref(), Shell::Cmd, &wsl("q7xk"));
        let (picked, again) = seated(Some(&kept), linux.as_ref(), &chosen(Shell::Cmd), all);
        assert_eq!(
            (picked.shell, picked.other, again),
            (Shell::Cmd, None, false)
        );
        let picked = seat(work(r"C:\q7xk").as_ref(), &chosen(wsl("zr4n")), all);
        assert_eq!((picked.shell, picked.other), (wsl("zr4n"), None));
        let lost = seat(None, &chosen(wsl("zr4n")), |shell| !shell.is_wsl());
        assert_eq!(lost.shell, Shell::Cmd);
    }

    #[test]
    fn a_wsl_without_the_agent_leaves_it_on_windows() {
        let none = |shell: &Shell| !shell.is_wsl();
        let linux = work("/home/q7xk/a");
        for setting in [Shell::Cmd, wsl("zr4n")] {
            let seat = seat(linux.as_ref(), &around(setting), none);
            assert_eq!(
                (seat.shell, seat.own_tools, seat.other),
                (Shell::Cmd, false, None)
            );
        }
    }

    #[test]
    fn a_unix_shell_is_left_as_it_is() {
        let unix = Shell::Unix {
            program: "zsh".into(),
        };
        let seat = seat(work("/home/q7xk/a").as_ref(), &around(unix.clone()), |_| {
            true
        });
        assert_eq!(
            (seat.shell, seat.own_tools, seat.other),
            (unix, false, None)
        );
    }

    fn after_switching(work: Option<&Work>, setting: Shell, shell: &Shell) -> Held {
        held(
            shell,
            &around(setting.clone()),
            work,
            true,
            (None, &setting),
        )
        .unwrap()
    }

    #[test]
    fn a_talk_that_switched_sides_starts_there_again() {
        let all = |_: &Shell| true;
        let windows = work(r"C:\q7xk");
        let kept = after_switching(windows.as_ref(), Shell::Cmd, &wsl("q7xk"));
        let (again, held_to) = seated(Some(&kept), windows.as_ref(), &around(Shell::Cmd), all);
        assert_eq!(
            (again.shell, again.own_tools, again.other, held_to),
            (wsl("q7xk"), true, Some(Shell::Cmd), true)
        );
        let linux = after_switching(None, wsl("q7xk"), &Shell::Cmd);
        let (again, _) = seated(Some(&linux), None, &around(wsl("q7xk")), all);
        assert_eq!(again.shell, Shell::Cmd);
    }

    #[test]
    fn what_was_held_gives_way_to_a_new_folder_setting_or_a_lost_place() {
        let all = |_: &Shell| true;
        let windows = work(r"C:\q7xk");
        let kept = after_switching(windows.as_ref(), Shell::Cmd, &wsl("q7xk"));
        let shell_of = |held: Option<&Held>, work: Option<&Work>, setting: Shell| {
            let (seat, held_to) = seated(held, work, &around(setting), all);
            (seat.shell, held_to)
        };
        let moved = work("/home/q7xk/a");
        assert_eq!(
            shell_of(Some(&kept), moved.as_ref(), Shell::Cmd),
            (wsl("q7xk"), false)
        );
        assert_eq!(
            shell_of(Some(&kept), windows.as_ref(), wsl("zr4n")),
            (Shell::Cmd, false)
        );
        assert_eq!(
            shell_of(None, windows.as_ref(), Shell::Cmd),
            (Shell::Cmd, false)
        );
        let (lost, held_to) = seated(
            Some(&kept),
            windows.as_ref(),
            &around(Shell::Cmd),
            |shell| !shell.is_wsl(),
        );
        assert_eq!((lost.shell, held_to), (Shell::Cmd, false));
        let stayed = Held {
            switched: false,
            ..kept
        };
        assert_eq!(
            shell_of(Some(&stayed), windows.as_ref(), Shell::Cmd),
            (Shell::Cmd, false)
        );
    }

    #[test]
    fn lists_follow_the_side_it_ran_on_until_another_shell_is_chosen() {
        let kept = held(
            &wsl("q7xk"),
            &around(Shell::Cmd),
            None,
            false,
            (None, &Shell::Cmd),
        )
        .unwrap();
        assert_eq!(launched(Some(&kept), None), Some("wsl:q7xk".into()));
        assert_eq!(launched(Some(&kept), Some("zr4n")), None);
        assert_eq!(launched(None, None), None);
        let same = held(
            &Shell::Cmd,
            &around(Shell::Cmd),
            None,
            false,
            (None, &Shell::Cmd),
        );
        assert_eq!(launched(same.as_ref(), None), None);
        let unix = Shell::Unix {
            program: "zsh".into(),
        };
        assert_eq!(
            held(&unix, &around(unix.clone()), None, false, (None, &unix)),
            None
        );
        let saved = serde_json::to_string(&Sides::from([("q7xk".into(), kept)])).unwrap();
        assert_eq!(read_sides(Some(&saved)).len(), 1);
        assert!(read_sides(None).is_empty());
    }

    #[test]
    fn an_agent_talk_goes_on_where_it_ran_unless_that_place_is_gone() {
        let all = |_: &Shell| true;
        assert_eq!(resumed(&Shell::Cmd, wsl("q7xk"), all), Some(wsl("q7xk")));
        assert_eq!(resumed(&wsl("q7xk"), Shell::Cmd, all), Some(Shell::Cmd));
        assert_eq!(resumed(&Shell::Cmd, wsl("q7xk"), |_| false), None);
        let unix = Shell::Unix {
            program: "zsh".into(),
        };
        assert_eq!(resumed(&unix, unix.clone(), all), None);
    }

    #[test]
    fn only_a_reply_that_is_the_mark_alone_asks_for_the_other_side() {
        assert!(asks_other(&format!(" `{OTHER_SIDE}`\n")));
        assert!(!asks_other(&format!("q7xk {OTHER_SIDE}")));
        assert!(may_ask_other("malakt-mahoz:oth"));
        assert!(!may_ask_other("malakt-mahoz:q7xk"));
        assert!(!may_ask_other(""));
        assert!(note(&Shell::Cmd, &wsl("q7xk")).contains("running on Windows"));
    }

    #[test]
    fn paths_of_the_app_are_told_in_the_form_of_wsl() {
        let roots = [r"C:\q7xk\files".to_owned()];
        assert_eq!(
            localize(
                r#"C:\q7xk\files\zr4n\a.png と "C:\\q7xk\\files\\b.txt" と C:\h5tq"#,
                &roots
            ),
            r#"/mnt/c/q7xk/files/zr4n/a.png と "/mnt/c/q7xk/files/b.txt" と C:\h5tq"#
        );
    }

    #[test]
    fn a_quoted_path_with_spaces_is_told_in_the_form_of_wsl_to_its_end() {
        let roots = [r"C:\q7xk".to_owned()];
        let told = |text: &str| localize(text, &roots);
        assert_eq!(
            told(r#""C:\q7xk\zr4n w8cn\p5tj.txt" と C:\q7xk\a b\c"#),
            r#""/mnt/c/q7xk/zr4n w8cn/p5tj.txt" と /mnt/c/q7xk/a b\c"#
        );
        assert_eq!(
            told(r"「C:\q7xk\zr4n w8cn\p5tj.txt」"),
            "「/mnt/c/q7xk/zr4n w8cn/p5tj.txt」"
        );
        assert_eq!(
            told(r#""C:\q7xk" と "C:\q7xk\吾輩は猫""#),
            r#""/mnt/c/q7xk" と "/mnt/c/q7xk/吾輩は猫""#
        );
        assert_eq!(
            told(r#"\"C:\\q7xk\\zr4n w8cn\\p5tj\""#),
            r#"\"/mnt/c/q7xk/zr4n w8cn/p5tj\""#
        );
    }

    #[test]
    fn where_a_talk_ran_is_read_back_after_reopening_and_kept_apart_by_talk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk.db");
        let ran = |shell: &Shell| {
            held(shell, &around(Shell::Cmd), None, false, (None, &Shell::Cmd)).unwrap()
        };
        let mut here = Store::open(&path).unwrap();
        let mut there = Store::open(&path).unwrap();
        keep(&mut here, "zr4n", ran(&wsl("q7xk"))).unwrap();
        keep(&mut there, "w8cn", ran(&Shell::Cmd)).unwrap();
        let written = here.setting(SIDES).unwrap();
        keep(&mut here, "zr4n", ran(&wsl("q7xk"))).unwrap();
        assert_eq!(here.setting(SIDES).unwrap(), written);
        drop((here, there));
        let again = Store::open(&path).unwrap();
        assert_eq!(read_held(&again, "zr4n"), Some(ran(&wsl("q7xk"))));
        assert_eq!(read_held(&again, "w8cn"), Some(ran(&Shell::Cmd)));
        assert_eq!(read_held(&again, "p5tj"), None);
        assert_eq!(again.setting(SIDES).unwrap(), written);
        let mut again = again;
        set_aside(&mut again, "zr4n").unwrap();
        let aside = Held {
            set_aside: true,
            ..ran(&wsl("q7xk"))
        };
        assert_eq!(launched(Some(&aside), None), None);
        assert_eq!(read_held(&again, "zr4n"), Some(aside));
        assert_eq!(read_held(&again, "w8cn"), Some(ran(&Shell::Cmd)));
    }

    #[test]
    fn a_program_and_its_arguments_reach_wsl_quoted() {
        let args = ["-p".to_owned(), "q7xk[a=b]".to_owned()];
        let spec = program_spec(&wsl("zr4n"), &["cursor-agent", "agent"], &args);
        assert_eq!(spec.program, "wsl.exe");
        assert_eq!(
            spec.display,
            "\"$(command -v 'cursor-agent' || command -v 'agent')\" '-p' 'q7xk[a=b]'"
        );
        let spec = program_spec(&Shell::Cmd, &["q7xk"], &args);
        assert_eq!((spec.program.as_str(), spec.args), ("q7xk", args.to_vec()));
    }

    #[test]
    fn a_need_asks_for_a_linux_program_and_its_sign_in() {
        let script = Need::cli(Cli::Codex).script();
        assert!(script.contains("for p in 'codex';"));
        assert!(script.contains("/mnt/[a-z]/*) ;;"));
        assert!(script.contains("auth.json"));
        assert!(!Need::cursor(true).script().contains("&& {"));
    }

    #[test]
    fn what_was_found_out_is_not_asked_again() {
        let need = Need {
            programs: vec!["w8cn3rya".into()],
            signs: None,
        };
        assert!(!remembered("t6rc", &need, || None));
        assert!(remembered("t6rc", &need, || Some(true)));
        assert!(remembered("t6rc", &need, || Some(false)));
    }
}
