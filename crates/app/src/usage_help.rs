use std::path::Path;

use malakt_ai::shell::Shell;
use malakt_words::say;
use serde_json::{json, Value};

use crate::usage::Plan;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Help {
    pub why: Vec<String>,
    pub prompt: String,
}

impl Help {
    pub fn told(&self) -> Value {
        json!({"why": self.why.join(" "), "prompt": self.prompt})
    }
}

pub fn help(plan: Plan, file: &Path, shell: &Shell, experimental: bool) -> Option<Help> {
    match plan {
        Plan::ClaudeCode => Some(claude(file, shell, experimental)),
        Plan::CursorAgent => Some(grok(
            shell,
            say!("cursor-agent usage --json か agent-host usage --json").to_string(),
            malakt_ai::acp::unified_install(shell),
            "agent-host login",
        )),
        Plan::GrokBuild => Some(grok(
            shell,
            "grok usage --json".to_string(),
            "npm i -g @xai-official/grok@latest",
            "grok login",
        )),
        _ => None,
    }
}

fn claude(file: &Path, shell: &Shell, experimental: bool) -> Help {
    let mut file = file.display().to_string();
    if shell.is_wsl() {
        file = malakt_ai::in_wsl(&file).unwrap_or(file);
    }
    let prompt = [
        say!(
            "{shell} の Claude Code の statusline を設定して、使用量をファイルに書き出してください。",
            shell = shell.label()
        ),
        say!("・設定ファイル（~/.claude/settings.json）は、変える前にコピーを取ってください。").to_string(),
        say!("・statusLine の設定があれば、今の表示とほかの設定は変えずに、同じ標準入力の JSON を書き出しにも渡してください。なければ type を command にして追加してください。").to_string(),
        say!("・書き出すのは rate_limits の five_hour と seven_day の used_percentage と resets_at だけで、標準入力と同じ構造の JSON にしてください。ない枠は省いてください。").to_string(),
        say!("・書き出し先: {file}", file),
        say!("・同じフォルダの一時ファイルに書いてから、書き出し先に置き換えてください。フォルダがなければ作ってください。").to_string(),
        say!("・settings.json のコマンドに書くパスは / で区切ってください。").to_string(),
    ];
    let mut why = vec![say!("ターミナルの Claude Code の statusline が書き出した、60 秒以内の値を表示します。ACP の bot の返事では更新されません。").to_string()];
    if !experimental {
        why.push(
            say!("「実験的機能を有効にする」をオンにすると、設定なしで表示できます。").to_string(),
        );
    }
    Help {
        why,
        prompt: prompt.join("\n"),
    }
}

fn grok(shell: &Shell, command: String, install: &str, login: &str) -> Help {
    let place = shell.label();
    let prompt = [
        say!(
            "{shell} の Grok Build で、使用量を取得できるようにしてください。",
            shell = place
        ),
        say!(
            "・{command} が JSON で使用量を返すか確かめてください。",
            command
        ),
        say!(
            "・コマンドがないか対応していなければ、{install} で最新のバージョンを入れてください。",
            install
        ),
        say!(
            "・サインインしていなければ、{login} の手順を教えてください。",
            login
        ),
        say!(
            "・最後に {command} が使用量を返すことを確かめてください。",
            command
        ),
    ];
    Help {
        why: vec![say!(
            "{shell} の {command} が返す使用量を表示します。対応するバージョンの Grok Build にサインインすると取得できます。",
            shell = place,
            command
        )],
        prompt: prompt.join("\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bash() -> Shell {
        Shell::Unix {
            program: "bash".into(),
        }
    }

    #[test]
    fn only_the_plans_a_user_can_set_up_offer_help() {
        let file = Path::new("/q7xk2mvp/claude-statusline.json");
        for plan in [Plan::ClaudeCode, Plan::CursorAgent, Plan::GrokBuild] {
            assert!(help(plan, file, &bash(), false).is_some(), "{plan:?}");
        }
        for plan in [Plan::Cursor, Plan::ChatGpt, Plan::Go, Plan::Antigravity] {
            assert!(help(plan, file, &bash(), false).is_none(), "{plan:?}");
        }
    }

    #[test]
    fn the_claude_code_prompt_names_the_file_as_its_shell_reaches_it() {
        let file = Path::new(r"C:\q7xk2mvp\ai-files\claude-statusline.json");
        let prompt = |shell: &Shell| help(Plan::ClaudeCode, file, shell, false).unwrap().prompt;
        let wsl = Shell::Wsl {
            distro: "y9fz3wqd".into(),
        };
        assert!(prompt(&wsl).contains("/mnt/c/q7xk2mvp/ai-files/claude-statusline.json"));
        assert!(prompt(&bash()).contains(r"C:\q7xk2mvp\ai-files\claude-statusline.json"));
    }

    #[test]
    fn the_switch_is_suggested_only_while_it_is_off() {
        let file = Path::new("/q7xk2mvp/claude-statusline.json");
        let why = |on| help(Plan::ClaudeCode, file, &bash(), on).unwrap().why;
        assert_eq!(why(false).len(), why(true).len() + 1);
    }

    #[test]
    fn each_grok_build_is_asked_to_check_its_own_command() {
        let file = Path::new("/q7xk2mvp");
        let prompt = |plan| help(plan, file, &bash(), false).unwrap().prompt;
        assert!(prompt(Plan::CursorAgent).contains("agent-host login"));
        assert!(prompt(Plan::GrokBuild).contains("grok usage --json"));
        assert!(prompt(Plan::GrokBuild).contains("grok login"));
    }
}
