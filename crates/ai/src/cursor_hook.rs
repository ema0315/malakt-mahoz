use std::io::{Read, Write};
use std::path::Path;

use serde_json::{json, Value};

use crate::harm::{self, Harm, Places};

pub const HOOK_ARG: &str = "cursor-hook";

const BEFORE_SHELL: &str = "beforeShellExecution";

const SYSTEM: &str = "Blocked by the app: OS files, a whole drive or a whole home cannot be deleted or overwritten. Do not try another way.";
const LASTING: &str = "Blocked by the app: your own shell cannot delete or discard anything. To delete files, call the app tool trash_files, which moves them to the trash. For any other destructive command, call the app tool run_shell, which asks the user first. Do not try another way with your own tools.";
const DELETE_TOOL: &str = "Blocked by the app: your own Delete tool is off. Call the app tool trash_files, which moves the files to the trash. Do not try another way with your own tools.";

pub fn answer(input: &str, places: Places) -> String {
    let event: Value =
        serde_json::from_str(input.trim().trim_start_matches('\u{feff}')).unwrap_or_default();
    let refused = match event["hook_event_name"].as_str() {
        Some(BEFORE_SHELL) => match event["command"].as_str() {
            Some(line) => match harm::command(line, places) {
                Harm::None => None,
                Harm::Lasting => Some(LASTING),
                Harm::System => Some(SYSTEM),
            },
            None => Some(LASTING),
        },
        _ => Some(DELETE_TOOL),
    };
    match refused {
        Some(why) => json!({"permission": "deny", "agent_message": why}),
        None => json!({"permission": "allow"}),
    }
    .to_string()
}

pub fn run() -> std::io::Result<()> {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    let home = dirs::home_dir().map(|home| home.to_string_lossy().into_owned());
    let scratch = crate::stage::root(&std::env::temp_dir(), "");
    let scratch = scratch.to_string_lossy();
    let places = Places {
        home: home.as_deref(),
        scratch: Some(&scratch),
    };
    let mut said = answer(&input, places);
    let event: Value =
        serde_json::from_str(input.trim().trim_start_matches('\u{feff}')).unwrap_or_default();
    if let Some(line) = event["command"]
        .as_str()
        .filter(|_| said.contains(r#""allow""#))
    {
        let dir = event["cwd"]
            .as_str()
            .filter(|dir| !dir.is_empty())
            .map(std::path::PathBuf::from)
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        let root = crate::safekeep::root();
        if let Err(why) = crate::safekeep::before(line, &dir, None, root.as_deref()) {
            said = json!({"permission": "deny", "agent_message": why}).to_string();
        }
    }
    std::io::stdout().write_all(said.as_bytes())
}

fn hook_command(program: &str, wsl: bool, windows: bool) -> String {
    match (wsl, windows) {
        (true, _) => {
            let program = malakt_term::drop::wsl_path(program);
            format!("'{}' {HOOK_ARG}", program.replace('\'', r"'\''"))
        }
        (false, true) => {
            let program = program.replace('\'', "''");
            format!("'{program}' {HOOK_ARG} | Write-Output")
        }
        (false, false) => format!("'{}' {HOOK_ARG}", program.replace('\'', r"'\''")),
    }
}

fn hooks_json(command: &str) -> String {
    let hook = json!({"command": command, "failClosed": true});
    let mut delete = hook.clone();
    delete["matcher"] = json!("Delete");
    json!({
        "version": 1,
        "hooks": {BEFORE_SHELL: [hook], "preToolUse": [delete]},
    })
    .to_string()
}

pub fn guard(dir: &Path, program: &Path, wsl: bool) -> std::io::Result<()> {
    let project = dir.join(".cursor");
    std::fs::create_dir_all(&project)?;
    let command = hook_command(&program.to_string_lossy(), wsl, cfg!(windows));
    let text = hooks_json(&command);
    let file = project.join("hooks.json");
    if std::fs::read_to_string(&file).is_ok_and(|held| held == text) {
        return Ok(());
    }
    std::fs::write(file, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLACES: Places = Places {
        home: Some("/home/q7xk2mvp"),
        scratch: Some("/tmp/malakt-mahoz-staged-7"),
    };

    fn of(command: &str) -> Value {
        let input = json!({"hook_event_name": BEFORE_SHELL, "command": command});
        serde_json::from_str(&answer(&input.to_string(), PLACES)).unwrap()
    }

    #[test]
    fn cursors_own_shell_runs_ordinary_work_and_is_refused_what_cannot_be_taken_back() {
        for line in ["ls -la", "rm /tmp/malakt-mahoz-staged-7/tmp/k3v"] {
            assert_eq!(of(line), json!({"permission": "allow"}), "{line}");
        }
        for (line, why) in [
            ("rm k3vb8wza", LASTING),
            ("Remove-Item -Recurse k3vb8wza", LASTING),
            ("git reset --hard", LASTING),
            ("rm -rf /etc", SYSTEM),
        ] {
            let said = of(line);
            assert_eq!(said, json!({"permission": "deny", "agent_message": why}));
            assert!(why.is_ascii());
        }
    }

    #[test]
    fn cursors_own_delete_tool_is_refused() {
        let input = json!({"hook_event_name": "preToolUse", "tool_name": "Delete"});
        let said: Value = serde_json::from_str(&answer(&input.to_string(), PLACES)).unwrap();
        assert_eq!(said["permission"], "deny");
        assert_eq!(said["agent_message"], DELETE_TOOL);
    }

    #[test]
    fn the_hook_starts_the_app_the_way_the_shell_of_that_side_reads_it() {
        let windows = r"C:\q7 k'3v\malakt-mahoz.exe";
        assert_eq!(
            hook_command(windows, false, true),
            r"'C:\q7 k''3v\malakt-mahoz.exe' cursor-hook | Write-Output"
        );
        assert_eq!(
            hook_command(r"C:\q7 k\malakt-mahoz.exe", true, true),
            "'/mnt/c/q7 k/malakt-mahoz.exe' cursor-hook"
        );
        assert_eq!(
            hook_command("/opt/q7'k/malakt-mahoz", false, false),
            r"'/opt/q7'\''k/malakt-mahoz' cursor-hook"
        );
    }

    #[test]
    fn the_folder_cursor_runs_in_holds_the_hooks_for_its_shell_and_delete_tool() {
        let dir = tempfile::tempdir().unwrap();
        guard(dir.path(), Path::new("/opt/q7xk/malakt-mahoz"), false).unwrap();
        let text = std::fs::read_to_string(dir.path().join(".cursor/hooks.json")).unwrap();
        let hooks: Value = serde_json::from_str(&text).unwrap();
        let shell = &hooks["hooks"][BEFORE_SHELL][0];
        assert!(shell["command"].as_str().unwrap().contains(HOOK_ARG));
        assert_eq!(shell["failClosed"], true);
        assert_eq!(hooks["hooks"]["preToolUse"][0]["matcher"], "Delete");
    }
}
