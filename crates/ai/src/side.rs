use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::agent::Cli;
use crate::agents_here::signs_script;
use crate::compact::used_paths;
use crate::shell::{self, Shell, Spec};
use crate::wire::Turn;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Windows,
    Wsl,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub side: Side,
    pub distro: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Around {
    pub setting: Shell,
    pub windows: Shell,
    pub wsl: Option<Shell>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seat {
    pub shell: Shell,
    pub own_tools: bool,
    pub other: Option<Shell>,
}

pub const OTHER_SIDE: &str = "malakt-mahoz:other-side";

pub const READY_FOR: Duration = Duration::from_secs(5 * 60);

const SHARES: [&str; 2] = [r"\\wsl$\", r"\\wsl.localhost\"];

fn shared_distro(path: &str) -> Option<&str> {
    SHARES.iter().find_map(|share| {
        let head = path.get(..share.len())?;
        let rest = head
            .eq_ignore_ascii_case(share)
            .then(|| &path[share.len()..])?;
        rest.split(['\\', '/'])
            .next()
            .filter(|name| !name.is_empty())
    })
}

pub fn of_path(path: &str) -> Option<Work> {
    let wsl = |distro: Option<&str>| {
        Some(Work {
            side: Side::Wsl,
            distro: distro.map(str::to_owned),
        })
    };
    if let Some(distro) = shared_distro(path) {
        return wsl(Some(distro));
    }
    if path.starts_with('/') && !path.starts_with("//") && path.len() > 1 {
        return wsl(None);
    }
    let windows = matches!(path.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
        || path.starts_with(r"\\");
    windows.then_some(Work {
        side: Side::Windows,
        distro: None,
    })
}

pub fn of_work(turns: &[Turn]) -> Option<Work> {
    used_paths(turns).iter().find_map(|path| of_path(path))
}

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
        .and_then(|work| around.on(work.side, work.distro.as_deref()))
        .unwrap_or_else(|| setting.clone());
    let fallback = || match of_shell(&wanted) {
        Side::Wsl => around.windows.clone(),
        Side::Windows => setting.clone(),
    };
    match wanted == setting && !setting.is_wsl() || ready(&wanted) {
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
    let other = match side {
        Side::Wsl => Some(around.windows.clone()),
        Side::Windows => around.on(Side::Wsl, None),
    };
    Seat {
        other: other.filter(|other| *other != shell && ready(other)),
        shell,
        own_tools,
    }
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
                out.push_str(&rest[..at]);
                out.push_str(&inside);
                rest = &rest[at + root.len()..];
                let end = rest
                    .find(|c: char| c.is_whitespace() || "\"'`)]>\u{ff09}\u{300d}".contains(c))
                    .unwrap_or(rest.len());
                out.push_str(&rest[..end].replace(r"\\", "/").replace('\\', "/"));
                rest = &rest[end..];
            }
            out.push_str(rest);
            text = out;
        }
    }
    text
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

#[cfg(test)]
mod tests {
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
        }
    }

    fn work(path: &str) -> Option<Work> {
        of_path(path)
    }

    #[test]
    fn a_path_tells_which_side_it_is_on() {
        let side = |path: &str| of_path(path).map(|w| (w.side, w.distro));
        let linux = Some((Side::Wsl, None));
        let windows = Some((Side::Windows, None));
        assert_eq!(side("/home/q7xk/zr4n"), linux);
        assert_eq!(side("//q7xk/zr4n"), None);
        assert_eq!(side("/"), None);
        assert_eq!(side(r"C:\q7xk"), windows);
        assert_eq!(side("c:/q7xk"), windows);
        assert_eq!(side("c:q7xk"), None);
        assert_eq!(side("crates/q7xk/a.rs"), None);
        assert_eq!(side("~/q7xk"), None);
        for share in [r"\\wsl$\zr4n\home", r"\\WSL.localhost\zr4n\home"] {
            assert_eq!(side(share), Some((Side::Wsl, Some("zr4n".into()))));
        }
        assert_eq!(side(r"\\wslq\zr4n"), windows);
    }

    #[test]
    fn the_newest_path_of_the_talk_decides_the_work_side() {
        let turns = [
            Turn::User(r"C:\q7xk\zr4n".into()),
            Turn::User(r"\\wsl$\h5tq\home と crates/w8cn/a.rs".into()),
        ];
        assert_eq!(of_work(&turns), of_path(r"\\wsl$\h5tq\home"));
        assert_eq!(of_work(&[]), None);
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
