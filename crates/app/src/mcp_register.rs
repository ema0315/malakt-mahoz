use malakt_words::say;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use malakt_term::profile::Kind;
use malakt_term::Profile;

use serde_json::{json, Value};

use crate::mcp::{ENV_BIN, NAME};

const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Line {
    pub program: String,
    pub args: Vec<String>,
    pub stdin: Option<String>,
    pub env: Vec<(String, String)>,
}

const ENV_RUN: &str = "MALAKT_MAHOZ_RUN";

pub fn wsl_sh(profile: &Profile, script: String, env: Vec<(String, String)>) -> Line {
    let mut args = profile.args.clone();
    args.extend(["--".to_owned(), "sh".to_owned()]);
    Line {
        program: profile.program.clone(),
        args,
        stdin: Some(script),
        env,
    }
}

pub fn wsl_login(profile: &Profile, command: String) -> Line {
    let script = format!("exec \"${{SHELL:-bash}}\" -lic \"${ENV_RUN}\"\n");
    wsl_sh(profile, script, vec![(ENV_RUN.to_owned(), command)])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Steps {
    pub exists: Line,
    pub get: Line,
    pub needle: Option<String>,
    pub remove: Line,
    pub add: Line,
    pub kept: Option<Line>,
}

fn line(program: &str, head: &[&str], tail: &[&str]) -> Line {
    Line {
        program: program.to_owned(),
        args: head.iter().chain(tail).map(|a| (*a).to_owned()).collect(),
        ..Line::default()
    }
}

pub fn steps(agent: Agent, profile: &Profile, exe: &str, windows: bool) -> Steps {
    steps_with(agent, profile, exe, windows, "-lic")
}

impl Agent {
    pub const ALL: [Agent; 2] = [Agent::Claude, Agent::Codex];

    fn program(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
        }
    }

    fn keeps_its_settings(self) -> bool {
        self == Agent::Codex
    }

    fn scope(self) -> &'static [&'static str] {
        match self {
            Agent::Claude => &["--scope", "user"],
            Agent::Codex => &[],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
        }
    }
}

pub fn steps_with(agent: Agent, profile: &Profile, exe: &str, windows: bool, flag: &str) -> Steps {
    let program = agent.program();
    let scope = agent.scope();
    if profile.kind == Kind::Wsl || !windows {
        let exists = format!("command -v {program} >/dev/null 2>&1");
        let exe = if profile.kind == Kind::Wsl {
            WSL_COMMAND.to_owned()
        } else {
            format!("${ENV_BIN}")
        };
        let scoped = scope.iter().map(|a| format!(" {a}")).collect::<String>();
        let get = format!(
            "{program} mcp get {NAME} 2>/dev/null | grep -qF -e \"{exe}\" -e \"(disabled\""
        );
        let remove = format!("{program} mcp remove{scoped} {NAME}");
        let add = format!("{program} mcp add{scoped} {NAME} -- \"{exe}\" mcp");
        let wrap = |command: String| -> Line {
            if profile.kind == Kind::Wsl {
                wsl_login(profile, command)
            } else {
                line(&profile.program, &[flag, &command], &[])
            }
        };
        let kept = agent
            .keeps_its_settings()
            .then(|| wrap(format!("{program} mcp get {NAME} --json 2>/dev/null")));
        Steps {
            exists: wrap(exists),
            get: wrap(get),
            needle: None,
            remove: wrap(remove),
            add: wrap(add),
            kept,
        }
    } else {
        let cmd = ["/d", "/c"];
        let with = |tail: &[&'static str]| -> Vec<&'static str> {
            let mut args = vec![program, "mcp"];
            args.extend_from_slice(tail);
            args
        };
        let mut remove = vec!["remove"];
        remove.extend_from_slice(scope);
        remove.push(NAME);
        let mut add = vec![program, "mcp", "add"];
        add.extend_from_slice(scope);
        add.extend([NAME, "--", exe, "mcp"]);
        let kept = agent
            .keeps_its_settings()
            .then(|| line("cmd.exe", &cmd, &with(&["get", NAME, "--json"])));
        Steps {
            exists: line("cmd.exe", &cmd, &["where", program]),
            get: line("cmd.exe", &cmd, &with(&["get", NAME])),
            needle: Some(exe.to_owned()),
            remove: line("cmd.exe", &cmd, &with(&remove)),
            add: line("cmd.exe", &cmd, &add),
            kept,
        }
    }
}

pub struct Output {
    pub ok: bool,
    pub text: String,
}

pub fn run(line: &Line, env: &[(String, String)]) -> Result<Output, String> {
    let _turn = malakt_ai::shell::wsl_turn(&line.program);
    let mut command = Command::new(&line.program);
    command
        .args(&line.args)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .envs(line.env.iter().map(|(k, v)| (k, v)))
        .stdin(if line.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    if !line.env.is_empty() {
        let mut names: Vec<&str> = env
            .iter()
            .filter(|(name, _)| name == "WSLENV")
            .map(|(_, value)| value.as_str())
            .collect();
        names.extend(line.env.iter().map(|(name, _)| name.as_str()));
        command.env("WSLENV", names.join(":"));
    }
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    if let (Some(script), Some(mut pipe)) = (line.stdin.clone(), child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = pipe.write_all(script.as_bytes());
        });
    }
    let readers: Vec<_> = [
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .map(|mut pipe| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        })
    })
    .collect();
    let started = Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break status,
            None if started.elapsed() > TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(say!(
                    "{n} 秒待っても終わりませんでした",
                    n = TIMEOUT.as_secs()
                ));
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let text = readers
        .into_iter()
        .filter_map(|reader| reader.join().ok())
        .collect::<Vec<_>>()
        .join("\n");
    Ok(Output {
        ok: status.success(),
        text,
    })
}

pub fn register(steps: &Steps, env: &[(String, String)]) -> Result<bool, String> {
    register_with(steps, |line| run(line, env))
}

fn register_with(
    steps: &Steps,
    mut run: impl FnMut(&Line) -> Result<Output, String>,
) -> Result<bool, String> {
    if !run(&steps.exists).is_ok_and(|out| out.ok) {
        return Ok(false);
    }
    let found = run(&steps.get)?;
    let same = match &steps.needle {
        Some(needle) => found.text.contains(needle.as_str()),
        None => found.ok,
    };
    if same {
        return Ok(false);
    }
    let mut add = steps.add.clone();
    if let Some(kept) = steps.kept.as_ref().and_then(|line| run(line).ok()) {
        if let Some(server) = kept.ok.then(|| server_json(&kept.text)).flatten() {
            if !replaceable(&server) {
                return Ok(false);
            }
            let pairs: Vec<String> = server["transport"]["env"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(name, value)| Some(format!("{name}={}", value.as_str()?)))
                .collect();
            add = with_env(&add, &pairs);
        }
    }
    let _ = run(&steps.remove);
    let added = run(&add)?;
    if added.ok {
        Ok(true)
    } else {
        let reason = added
            .text
            .trim()
            .lines()
            .last()
            .unwrap_or_default()
            .to_owned();
        Err(reason)
    }
}

fn replaceable(server: &Value) -> bool {
    let none = |value: &Value| {
        value.is_null()
            || value.as_array().is_some_and(Vec::is_empty)
            || value.as_object().is_some_and(serde_json::Map::is_empty)
    };
    let transport = &server["transport"];
    server["enabled"] == Value::Bool(true)
        && transport["type"] == "stdio"
        && [
            &server["enabled_tools"],
            &server["disabled_tools"],
            &server["startup_timeout_sec"],
            &server["tool_timeout_sec"],
            &transport["cwd"],
            &transport["env_vars"],
        ]
        .into_iter()
        .all(none)
}

fn server_json(text: &str) -> Option<Value> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    serde_json::from_str(text.get(start..=end)?).ok()
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn with_env(add: &Line, pairs: &[String]) -> Line {
    let mut add = add.clone();
    if pairs.is_empty() {
        return add;
    }
    let flags: Vec<String> = pairs
        .iter()
        .flat_map(|pair| ["--env".to_owned(), pair.clone()])
        .collect();
    let in_shell = |command: &mut String| {
        let quoted: Vec<String> = flags.iter().map(|f| shell_quote(f)).collect();
        *command = command.replacen(" -- ", &format!(" {} -- ", quoted.join(" ")), 1);
    };
    if let Some((_, command)) = add.env.iter_mut().find(|(name, _)| name == ENV_RUN) {
        in_shell(command);
    } else if add.program == "cmd.exe" {
        if let Some(at) = add.args.iter().position(|a| a == "--") {
            add.args.splice(at..at, flags.iter().cloned());
        }
    } else if let Some(command) = add.args.last_mut() {
        in_shell(command);
    }
    add
}

pub fn merge_cursor(file: &Path, exe: &str) -> Result<bool, String> {
    let shown = file.display();
    let mut root = match std::fs::read_to_string(file) {
        Ok(text) if text.trim().is_empty() => json!({}),
        Ok(text) => serde_json::from_str::<Value>(&text)
            .map_err(|e| say!("{shown} を読めません（{e}）", shown, e))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(say!("{shown} を読めません（{e}）", shown, e)),
    };
    let key = root
        .pointer(&format!("/mcpServers/{NAME}/env/{}", crate::mcp::ENV_KEY))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let wanted =
        crate::mcp::config_json(Path::new(exe), None, key.as_deref())["mcpServers"][NAME].clone();
    let Some(top) = root.as_object_mut() else {
        return Err(say!("{shown} の形が違います", shown));
    };
    let servers = top.entry("mcpServers").or_insert_with(|| json!({}));
    let Some(servers) = servers.as_object_mut() else {
        return Err(say!("{shown} の mcpServers の形が違います", shown));
    };
    if servers.get(NAME) == Some(&wanted) {
        return Ok(false);
    }
    servers.insert(NAME.to_owned(), wanted);
    let text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())? + "\n";
    std::fs::write(file, text).map_err(|e| say!("{shown} に書けません（{e}）", shown, e))?;
    Ok(true)
}

fn cursor_probe(profile: &Profile) -> Line {
    let command = format!(
        "test -d ~/.cursor && printf '{MARK}%s\\n{MARK}%s\\n' \"$(wslpath -w ~/.cursor)\" \"{WSL_COMMAND}\""
    );
    wsl_sh(profile, command + "\n", Vec::new())
}

pub const WSL_COMMAND: &str = "$HOME/.malakt-mahoz/bin/malakt-mahoz";

const WSL_COMMAND_BODY: &str = r##"if [ "$#" -ne 1 ] || [ "$1" != mcp ]; then exec "$exe" "$@"; fi
f=$(mktemp "${TMPDIR:-/tmp}/malakt-mahoz-mcp.XXXXXX") || exec "$exe" "$@"
k=taskkill.exe
command -v "$k" >/dev/null 2>&1 || k=/mnt/c/Windows/System32/taskkill.exe
stop() {
  pid=$(cat "$f" 2>/dev/null)
  rm -f "$f"
  [ -n "$pid" ] && "$k" /F /FI "PID eq $pid" /FI "IMAGENAME eq ${exe##*/}" >/dev/null 2>&1
  return 0
}
trap 'stop; exit 0' HUP INT TERM
exec 3<&0
{ cat <&3 3<&-; exec >&-; sleep 1; stop; } 2>/dev/null | MALAKT_MAHOZ_PID_FILE="$f" WSLENV="${WSLENV:+$WSLENV:}MALAKT_MAHOZ_PID_FILE/p" "$exe" mcp 3<&- &
wait $!
rm -f "$f"
"##;

pub fn command_script() -> String {
    let head = r##"[ -n "$MALAKT_MAHOZ_BIN" ] || exit 0
d="$HOME/.malakt-mahoz/bin"; f="$d/@NAME@"
mkdir -p "$d" || exit 1
q=$(printf '%s' "$MALAKT_MAHOZ_BIN" | sed "s/'/'\"'\"'/g")
{ printf "#!/bin/sh\n# @NAME@\nexe='%s'\n" "$q"; cat <<'MALAKT_MAHOZ_BODY'
"##;
    let tail = r##"MALAKT_MAHOZ_BODY
} > "$f.new" && chmod +x "$f.new" || exit 1
if cmp -s "$f.new" "$f"; then rm -f "$f.new"; else mv -f "$f.new" "$f"; fi
l="$HOME/.local/bin/@NAME@"
[ -d "$HOME/.local/bin" ] || exit 0
if [ -e "$l" ] && ! grep -q '^# @NAME@$' "$l"; then exit 0; fi
cp "$f" "$l.new" || exit 1
if cmp -s "$l.new" "$l"; then rm -f "$l.new"; else mv -f "$l.new" "$l"; fi
"##;
    format!("{head}{WSL_COMMAND_BODY}{tail}").replace("@NAME@", NAME)
}

pub fn install_command(profile: &Profile, env: &[(String, String)]) -> Result<(), String> {
    if profile.kind != Kind::Wsl {
        return Ok(());
    }
    let out = run(&wsl_sh(profile, command_script(), Vec::new()), env)?;
    if out.ok {
        Ok(())
    } else {
        Err(out
            .text
            .trim()
            .lines()
            .last()
            .unwrap_or_default()
            .to_owned())
    }
}

const MARK: &str = "malakt-mahoz:";

fn parse_probe(text: &str) -> Option<(PathBuf, String)> {
    let mut found = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix(MARK))
        .filter(|value| !value.is_empty());
    Some((PathBuf::from(found.next()?), found.next()?.to_owned()))
}

pub fn register_cursor(
    profile: &Profile,
    exe: &str,
    env: &[(String, String)],
    home: Option<&Path>,
) -> Result<Option<bool>, String> {
    let (dir, exe) = if profile.kind == Kind::Wsl {
        let Some(found) = run(&cursor_probe(profile), env)
            .ok()
            .and_then(|out| parse_probe(&out.text))
        else {
            return Ok(None);
        };
        found
    } else {
        let Some(home) = home else {
            return Ok(None);
        };
        (home.join(".cursor"), exe.to_owned())
    };
    if !dir.is_dir() {
        return Ok(None);
    }
    merge_cursor(&dir.join("mcp.json"), &exe).map(Some)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Agent {
    Claude,
    Codex,
}

pub fn command(agent: Agent, shell: &str, style: malakt_term::PathStyle) -> String {
    use malakt_term::PathStyle;
    let exe = match (style, shell) {
        (PathStyle::Windows, "cmd") => format!("\"%{ENV_BIN}%\""),
        (PathStyle::Windows, _) => format!("\"$env:{ENV_BIN}\""),
        (PathStyle::Wsl, _) => format!("\"{WSL_COMMAND}\""),
        (PathStyle::Posix, _) => format!("\"${ENV_BIN}\""),
    };
    match agent {
        Agent::Claude => format!("claude mcp add --scope user {NAME} -- {exe} mcp"),
        Agent::Codex => format!("codex mcp add {NAME} -- {exe} mcp"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wsl() -> Profile {
        Profile {
            id: "wsl:Ubuntu".into(),
            name: "Ubuntu".into(),
            kind: Kind::Wsl,
            program: "wsl.exe".into(),
            args: vec!["-d".into(), "Ubuntu".into()],
        }
    }

    fn shell(program: &str) -> Profile {
        Profile {
            id: program.into(),
            name: program.into(),
            kind: Kind::Shell,
            program: program.into(),
            args: Vec::new(),
        }
    }

    #[test]
    fn wsl_runs_inside_the_distribution_with_the_translated_path() {
        let steps = steps(Agent::Claude, &wsl(), r"C:\Apps\malakt-mahoz.exe", true);
        assert_eq!(steps.add.program, "wsl.exe");
        assert_eq!(steps.add.args, ["-d", "Ubuntu", "--", "sh"]);
        assert_eq!(
            steps.add.stdin.as_deref(),
            Some("exec \"${SHELL:-bash}\" -lic \"$MALAKT_MAHOZ_RUN\"\n")
        );
        assert_eq!(
            steps.add.env,
            [(
                "MALAKT_MAHOZ_RUN".to_owned(),
                "claude mcp add --scope user malakt-mahoz -- \"$HOME/.malakt-mahoz/bin/malakt-mahoz\" mcp"
                    .to_owned()
            )]
        );
        assert_eq!(steps.needle, None);
    }

    #[test]
    fn windows_shells_register_the_exe_itself() {
        let exe = r"C:\Program Files\Malakt Mahoz\malakt-mahoz.exe";
        let steps = steps(Agent::Claude, &shell("pwsh.exe"), exe, true);
        assert_eq!(steps.add.program, "cmd.exe");
        assert_eq!(
            steps.add.args,
            [
                "/d",
                "/c",
                "claude",
                "mcp",
                "add",
                "--scope",
                "user",
                "malakt-mahoz",
                "--",
                exe,
                "mcp"
            ]
        );
        assert_eq!(steps.needle.as_deref(), Some(exe));
    }

    #[test]
    fn codex_is_registered_through_the_watcher_in_wsl_and_directly_elsewhere() {
        let steps = steps(Agent::Codex, &wsl(), r"C:\Apps\malakt-mahoz.exe", true);
        assert_eq!(steps.add.program, "wsl.exe");
        assert_eq!(
            steps.add.env,
            [(
                "MALAKT_MAHOZ_RUN".to_owned(),
                "codex mcp add malakt-mahoz -- \"$HOME/.malakt-mahoz/bin/malakt-mahoz\" mcp"
                    .to_owned()
            )]
        );
        assert_eq!(
            steps.exists.env[0].1,
            "command -v codex >/dev/null 2>&1".to_owned()
        );
        let exe = r"C:\Program Files\Malakt Mahoz\malakt-mahoz.exe";
        let native = super::steps(Agent::Codex, &shell("pwsh.exe"), exe, true);
        assert_eq!(native.exists.args, ["/d", "/c", "where", "codex"]);
        assert_eq!(
            native.add.args,
            [
                "/d",
                "/c",
                "codex",
                "mcp",
                "add",
                "malakt-mahoz",
                "--",
                exe,
                "mcp"
            ]
        );
        assert_eq!(
            native.remove.args,
            ["/d", "/c", "codex", "mcp", "remove", "malakt-mahoz"]
        );
        assert_eq!(native.needle.as_deref(), Some(exe));
        let pairs = ["MALAKT_MAHOZ_KEY=mmak_q7xk2mvp".to_owned()];
        assert_eq!(
            with_env(&native.add, &pairs).args,
            [
                "/d",
                "/c",
                "codex",
                "mcp",
                "add",
                "malakt-mahoz",
                "--env",
                "MALAKT_MAHOZ_KEY=mmak_q7xk2mvp",
                "--",
                exe,
                "mcp"
            ]
        );
        assert_eq!(
            with_env(&steps.add, &pairs).env[0].1,
            "codex mcp add malakt-mahoz '--env' 'MALAKT_MAHOZ_KEY=mmak_q7xk2mvp' -- \"$HOME/.malakt-mahoz/bin/malakt-mahoz\" mcp"
        );
        assert_eq!(
            native.kept.unwrap().args,
            ["/d", "/c", "codex", "mcp", "get", "malakt-mahoz", "--json"]
        );
        assert_eq!(
            super::steps(Agent::Claude, &shell("pwsh.exe"), exe, true).kept,
            None
        );
        assert_eq!(Agent::ALL, [Agent::Claude, Agent::Codex]);
        assert_eq!(Agent::Codex.label(), "Codex");
    }

    #[test]
    fn cursor_gets_the_server_and_keeps_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let env = Vec::new();
        assert_eq!(
            register_cursor(&shell("sh"), "/apps/mm", &env, Some(home)),
            Ok(None)
        );
        assert!(!home.join(".cursor").exists());

        let file = home.join(".cursor").join("mcp.json");
        std::fs::create_dir(home.join(".cursor")).unwrap();
        assert_eq!(
            register_cursor(&shell("sh"), "/apps/mm", &env, Some(home)),
            Ok(Some(true))
        );
        let read =
            || serde_json::from_str::<Value>(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(
            read(),
            json!({"mcpServers": {"malakt-mahoz": {"type": "stdio", "command": "/apps/mm", "args": ["mcp"]}}})
        );
        assert_eq!(
            register_cursor(&shell("sh"), "/apps/mm", &env, Some(home)),
            Ok(Some(false))
        );

        std::fs::write(
            &file,
            r#"{"mcpServers": {"other": {"url": "https://ij8nrifm.example/mcp"}}, "extra": 1}"#,
        )
        .unwrap();
        assert_eq!(
            register_cursor(&shell("sh"), "/apps/two", &env, Some(home)),
            Ok(Some(true))
        );
        let after = read();
        assert_eq!(
            after["mcpServers"]["other"]["url"],
            "https://ij8nrifm.example/mcp"
        );
        assert_eq!(after["extra"], 1);
        assert_eq!(after["mcpServers"]["malakt-mahoz"]["command"], "/apps/two");

        let mut keyed = read();
        keyed["mcpServers"]["malakt-mahoz"]["env"] =
            json!({crate::mcp::ENV_KEY: "mmak_abc", "OTHER": "x"});
        std::fs::write(&file, keyed.to_string()).unwrap();
        assert!(merge_cursor(&file, "/apps/three").unwrap());
        let after = read();
        assert_eq!(
            after["mcpServers"]["malakt-mahoz"]["command"],
            "/apps/three"
        );
        assert_eq!(
            after["mcpServers"]["malakt-mahoz"]["env"],
            json!({crate::mcp::ENV_KEY: "mmak_abc"})
        );
        assert!(!merge_cursor(&file, "/apps/three").unwrap());
    }

    #[test]
    fn the_command_fits_the_shell() {
        use malakt_term::PathStyle;
        assert_eq!(
            command(Agent::Claude, "wsl:Ubuntu", PathStyle::Wsl),
            "claude mcp add --scope user malakt-mahoz -- \"$HOME/.malakt-mahoz/bin/malakt-mahoz\" mcp"
        );
        assert_eq!(
            command(Agent::Codex, "zsh", PathStyle::Posix),
            "codex mcp add malakt-mahoz -- \"$MALAKT_MAHOZ_BIN\" mcp"
        );
        assert_eq!(
            command(Agent::Claude, "pwsh", PathStyle::Windows),
            "claude mcp add --scope user malakt-mahoz -- \"$env:MALAKT_MAHOZ_BIN\" mcp"
        );
        assert_eq!(
            command(Agent::Codex, "cmd", PathStyle::Windows),
            "codex mcp add malakt-mahoz -- \"%MALAKT_MAHOZ_BIN%\" mcp"
        );
    }

    #[test]
    fn a_broken_cursor_file_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mcp.json");
        for broken in ["{ を捕え JSON めじめし", "[1, 2]", r#"{"mcpServers": 3}"#] {
            std::fs::write(&file, broken).unwrap();
            assert!(merge_cursor(&file, "/apps/mm").is_err());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);
        }
    }

    #[test]
    fn wsl_reports_where_cursor_keeps_its_settings() {
        let line = cursor_probe(&wsl());
        assert_eq!(line.program, "wsl.exe");
        assert_eq!(line.args, ["-d", "Ubuntu", "--", "sh"]);
        assert_eq!(
            line.stdin.as_deref(),
            Some("test -d ~/.cursor && printf 'malakt-mahoz:%s\\nmalakt-mahoz:%s\\n' \"$(wslpath -w ~/.cursor)\" \"$HOME/.malakt-mahoz/bin/malakt-mahoz\"\n")
        );
        let out = "bash: no job control in this shell\r\nmalakt-mahoz:\\\\wsl.localhost\\Ubuntu\\home\\me\\.cursor\r\nmalakt-mahoz:/mnt/c/Apps/malakt-mahoz.exe\r\n";
        assert_eq!(
            parse_probe(out),
            Some((
                PathBuf::from(r"\\wsl.localhost\Ubuntu\home\me\.cursor"),
                "/mnt/c/Apps/malakt-mahoz.exe".to_owned()
            ))
        );
        assert_eq!(parse_probe("bash: wslpath: command not found\n"), None);
    }

    #[derive(Default)]
    struct Fake {
        missing: bool,
        fails: bool,
        registered: Option<String>,
        kept: Option<String>,
        calls: Vec<&'static str>,
    }

    fn out(ok: bool, text: &str) -> Result<Output, String> {
        Ok(Output {
            ok,
            text: text.to_owned(),
        })
    }

    impl Fake {
        fn answer(&mut self, steps: &Steps, exe: &str, line: &Line) -> Result<Output, String> {
            if *line == steps.exists {
                return out(!self.missing, "");
            }
            if *line == steps.get {
                let found = self.registered.as_deref().unwrap_or_default();
                let ours = found.contains(exe) || found.contains("(disabled)");
                return out(ours, found);
            }
            if Some(line) == steps.kept.as_ref() {
                let kept = self.kept.as_deref();
                return out(kept.is_some(), kept.unwrap_or_default());
            }
            if *line == steps.remove {
                self.calls.push("remove");
                (self.registered, self.kept) = (None, None);
                return out(true, "");
            }
            self.calls.push("add");
            if self.fails {
                return out(false, "h3nd8wzr\nう人間中で一番獰\n");
            }
            let said = line.env.iter().map(|(_, command)| command);
            let said: Vec<&str> = line.args.iter().chain(said).map(String::as_str).collect();
            self.registered = Some(format!("{exe} {}", said.join(" ")));
            out(true, "")
        }

        fn register(&mut self, steps: &Steps, exe: &str) -> Result<bool, String> {
            register_with(steps, |line| self.answer(steps, exe, line))
        }
    }

    const ONE: &str = "/apps/one/malakt-mahoz";
    const TWO: &str = "/apps/two/malakt-mahoz";

    fn everywhere(agent: Agent, exe: &str) -> [Steps; 3] {
        [
            steps(agent, &shell("sh"), exe, false),
            steps(agent, &wsl(), exe, true),
            steps(agent, &shell("pwsh.exe"), exe, true),
        ]
    }

    fn by_hand(enabled: bool, disabled_tools: Value) -> Fake {
        let json = json!({
            "name": "malakt-mahoz",
            "enabled": enabled,
            "disabled_reason": null,
            "transport": {
                "type": "stdio",
                "command": "/mnt/c/q7xk2mvp/malakt-mahoz.exe",
                "args": ["mcp"],
                "env": {"MALAKT_MAHOZ_KEY": "mmak_q7xk2mvp", "MALAKT_MAHOZ_DATA": "/q7 x'k2"},
                "env_vars": [],
                "cwd": null
            },
            "enabled_tools": null,
            "disabled_tools": disabled_tools,
            "startup_timeout_sec": null,
            "tool_timeout_sec": null
        });
        Fake {
            registered: Some("command: /mnt/c/q7xk2mvp/malakt-mahoz.exe".into()),
            kept: Some(format!("no job control\n{json:#}\n")),
            ..Fake::default()
        }
    }

    #[test]
    fn an_agent_is_registered_once_and_again_when_the_app_moves() {
        for agent in Agent::ALL {
            for at in 0..3 {
                let mut fake = Fake::default();
                let first = &everywhere(agent, ONE)[at];
                assert_eq!(fake.register(first, ONE), Ok(true));
                assert_eq!(fake.register(first, ONE), Ok(false));
                assert_eq!(fake.calls, ["remove", "add"]);
                let moved = &everywhere(agent, TWO)[at];
                assert_eq!(fake.register(moved, TWO), Ok(true));
                assert!(fake.registered.unwrap().contains(TWO));
                assert_eq!(fake.calls, ["remove", "add", "remove", "add"]);
            }
        }
    }

    #[test]
    fn codex_registered_by_hand_is_moved_to_the_app_with_its_settings() {
        for (at, steps) in everywhere(Agent::Codex, ONE).iter().enumerate() {
            let mut fake = by_hand(true, Value::Null);
            assert_eq!(fake.register(steps, ONE), Ok(true));
            let added = fake.registered.clone().unwrap();
            let (key, data) = if at == 2 {
                (
                    "MALAKT_MAHOZ_KEY=mmak_q7xk2mvp",
                    "MALAKT_MAHOZ_DATA=/q7 x'k2",
                )
            } else {
                (
                    "'MALAKT_MAHOZ_KEY=mmak_q7xk2mvp'",
                    r"'MALAKT_MAHOZ_DATA=/q7 x'\''k2'",
                )
            };
            assert!(added.contains(key) && added.contains(data), "{added}");
            assert_eq!(fake.register(steps, ONE), Ok(false));
            assert_eq!(fake.calls, ["remove", "add"]);
        }
    }

    #[test]
    fn a_codex_server_the_app_cannot_carry_or_that_is_disabled_is_left_alone() {
        for steps in everywhere(Agent::Codex, ONE) {
            for mut fake in [
                by_hand(true, json!(["q7xk2mvp"])),
                by_hand(false, Value::Null),
            ] {
                let before = fake.registered.clone();
                assert_eq!(fake.register(&steps, ONE), Ok(false));
                assert_eq!(fake.registered, before);
                assert!(fake.calls.is_empty());
            }
        }
    }

    #[test]
    fn nothing_happens_without_the_agent() {
        for steps in everywhere(Agent::Claude, ONE) {
            let mut fake = Fake {
                missing: true,
                ..Fake::default()
            };
            assert_eq!(fake.register(&steps, ONE), Ok(false));
            assert!(fake.calls.is_empty());
        }
    }

    #[test]
    fn a_failed_registration_carries_the_last_line() {
        for steps in everywhere(Agent::Claude, ONE) {
            let mut fake = Fake {
                fails: true,
                ..Fake::default()
            };
            assert_eq!(
                fake.register(&steps, ONE),
                Err("う人間中で一番獰".to_owned())
            );
        }
    }
}
