use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::safekeep;
use crate::shell::Shell;

pub const HOOK_ARG: &str = "claude-hook";

const COMMANDS: [&str; 2] = ["Bash", "PowerShell"];
const EDITS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

const UNREAD: &str =
    "Blocked by the app: the app could not read this tool call, so nothing was run.";

fn refused(input: &str, wsl: Option<&str>, root: Option<&Path>) -> Option<String> {
    let Ok(event) = serde_json::from_str::<Value>(input.trim().trim_start_matches('\u{feff}'))
    else {
        return Some(UNREAD.to_owned());
    };
    let tool = event["tool_name"].as_str().unwrap_or_default();
    let cwd = event["cwd"].as_str().filter(|dir| !dir.is_empty());
    let dir = match cwd {
        Some(dir) => safekeep::resolve(Path::new(""), dir, wsl),
        None => std::env::current_dir().unwrap_or_default(),
    };
    let given = &event["tool_input"];
    if COMMANDS.contains(&tool) {
        return match given["command"].as_str() {
            Some(line) => safekeep::before(line, &dir, wsl, root).err(),
            None => Some(UNREAD.to_owned()),
        };
    }
    if EDITS.contains(&tool) {
        let file = given["file_path"]
            .as_str()
            .or_else(|| given["notebook_path"].as_str());
        return match file {
            Some(file) => safekeep::before_edit(&safekeep::resolve(&dir, file, wsl), root).err(),
            None => Some(UNREAD.to_owned()),
        };
    }
    None
}

pub fn answer(input: &str, wsl: Option<&str>, root: Option<&Path>) -> Option<String> {
    let why = refused(input, wsl, root)?;
    let said = json!({"hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": why,
    }});
    Some(said.to_string())
}

pub fn run(wsl: Option<&str>) -> std::io::Result<()> {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    let root = safekeep::root();
    match answer(&input, wsl, root.as_deref()) {
        Some(said) => std::io::stdout().write_all(said.as_bytes()),
        None => Ok(()),
    }
}

fn single(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

fn hook(program: &str, wsl: Option<&str>, windows: bool) -> Value {
    let (shell, command) = match (wsl, windows) {
        (Some(distro), _) => {
            let program = malakt_term::drop::wsl_path(program);
            let line = format!("{} {HOOK_ARG} {}", single(&program), single(distro));
            ("bash", line)
        }
        (None, true) => {
            let program = program.replace('\'', "''");
            let line = format!("& '{program}' {HOOK_ARG} | Write-Output");
            ("powershell", line)
        }
        (None, false) => ("bash", format!("{} {HOOK_ARG}", single(program))),
    };
    let tools: Vec<&str> = COMMANDS.into_iter().chain(EDITS).collect();
    json!({"hooks": {"PreToolUse": [{
        "matcher": tools.join("|"),
        "hooks": [{"type": "command", "shell": shell, "command": command}],
    }]}})
}

fn write(dir: &Path, program: &Path, wsl: Option<&str>) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let name = match wsl {
        Some(distro) => format!("claude-hooks-{distro}.json"),
        None => "claude-hooks.json".to_owned(),
    };
    let file = dir.join(name);
    let text = hook(&program.to_string_lossy(), wsl, cfg!(windows)).to_string();
    if !std::fs::read_to_string(&file).is_ok_and(|held| held == text) {
        std::fs::write(&file, text)?;
    }
    Ok(file)
}

pub fn flag(shell: &Shell) -> Result<String, String> {
    let wsl = match shell {
        Shell::Wsl { distro } => Some(distro.as_str()),
        _ => None,
    };
    let dir = std::env::temp_dir().join("malakt-mahoz-agent");
    let file = std::env::current_exe()
        .and_then(|program| write(&dir, &program, wsl))
        .map_err(|e| {
            malakt_words::say!("{path} を作れませんでした: {e}", path = dir.display(), e)
        })?;
    let mut path = file.display().to_string();
    if wsl.is_some() {
        path = malakt_term::drop::wsl_path(&path);
    }
    Ok(format!("--settings {}", crate::agent::quote(shell, &path)))
}

pub fn hooked_line(shell: &Shell, line: &str) -> Result<String, String> {
    if !crate::agent::starts_claude(line) {
        return Ok(line.to_owned());
    }
    Ok(format!("{line} {}", flag(shell)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(tool: &str, cwd: &Path, input: Value) -> String {
        json!({"hook_event_name": "PreToolUse", "tool_name": tool, "cwd": cwd, "tool_input": input})
            .to_string()
    }

    fn copies(kept: &Path) -> Vec<(PathBuf, String)> {
        let mut found = Vec::new();
        for folder in std::fs::read_dir(kept).into_iter().flatten().flatten() {
            let list = std::fs::read_to_string(folder.path().join("list.txt")).unwrap();
            for line in list.lines() {
                let (copy, original) = line.split_once('\t').unwrap();
                let text = std::fs::read_to_string(folder.path().join(copy)).unwrap();
                found.push((PathBuf::from(original), text));
            }
        }
        found
    }

    #[test]
    fn claude_cannot_overwrite_files_by_moving_them_into_a_folder_that_is_not_there() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("k3vb8wza");
        let names = ["q7xk2mvp.pdf", "w8rn3kfa.pdf"];
        for name in names {
            std::fs::write(dir.path().join(name), name).unwrap();
        }
        let line = format!(
            "Move-Item {} y9 -Force; Move-Item {} y9 -Force",
            names[0], names[1]
        );
        for tool in COMMANDS {
            let input = call(tool, dir.path(), json!({"command": line}));
            let said = answer(&input, None, Some(&root)).unwrap();
            let said: Value = serde_json::from_str(&said).unwrap();
            assert_eq!(said["hookSpecificOutput"]["permissionDecision"], "deny");
        }
        for name in names {
            assert_eq!(
                std::fs::read_to_string(dir.path().join(name)).unwrap(),
                name
            );
        }
    }

    #[test]
    fn a_file_claude_writes_or_edits_is_copied_first_and_the_call_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("q7xk2mvp.txt");
        std::fs::write(&file, "k3v").unwrap();
        for (tool, key) in [
            ("Write", "file_path"),
            ("Edit", "file_path"),
            ("NotebookEdit", "notebook_path"),
        ] {
            let root = dir.path().join(tool);
            let input = call(tool, dir.path(), json!({ key: file }));
            assert_eq!(answer(&input, None, Some(&root)), None, "{tool}");
            assert_eq!(copies(&root), [(file.clone(), "k3v".to_owned())], "{tool}");
        }
    }

    #[test]
    fn a_new_file_needs_no_copy_and_a_file_that_cannot_be_copied_is_not_written() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("q7xk2mvp.txt");
        let new = call("Write", dir.path(), json!({"file_path": file}));
        assert_eq!(answer(&new, None, None), None);
        std::fs::write(&file, "k3v").unwrap();
        assert!(answer(&new, None, None).is_some());
    }

    #[test]
    fn the_hook_is_written_for_the_shell_of_the_side_claude_runs_on() {
        let line = |wsl, windows, program| {
            let hooks = hook(program, wsl, windows);
            let hook = &hooks["hooks"]["PreToolUse"][0]["hooks"][0];
            (
                hook["shell"].as_str().unwrap().to_owned(),
                hook["command"].as_str().unwrap().to_owned(),
            )
        };
        assert_eq!(
            line(None, true, r"C:\q7 k'3v\malakt-mahoz.exe").1,
            r"& 'C:\q7 k''3v\malakt-mahoz.exe' claude-hook | Write-Output"
        );
        assert_eq!(
            line(Some("zr4n"), true, r"C:\q7\malakt-mahoz.exe"),
            (
                "bash".to_owned(),
                "'/mnt/c/q7/malakt-mahoz.exe' claude-hook 'zr4n'".to_owned()
            )
        );
        assert_eq!(
            line(None, false, "/opt/q7'k/malakt-mahoz").1,
            r"'/opt/q7'\''k/malakt-mahoz' claude-hook"
        );
    }
}
