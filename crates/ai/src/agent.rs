//! コーディングエージェントの CLI（Claude Code・Antigravity・pi・Codex・Cursor・opencode）に作業を頼む。
//!
//! 結果を受け取るために、どれも対話なしのモード（`claude -p`、`codex exec` など）で動かす。
//! 会話の ID を控えておき、同じ ID で対話モード（`claude --resume <ID>` など）を開くと、
//! その会話をユーザーが続けられる。

use serde_json::Value;

use crate::shell::{Shell, Spec};

/// エージェントの CLI に作業を頼むツール。実行は画面の側（毎回、確認を出す）。
pub const RUN_AGENT: &str = "run_agent";

/// いくつもの作業を、エージェントの CLI に並列で頼むツール。実行は画面の側（最初に 1 回、確認を出す）。
pub const RUN_AGENTS: &str = "run_agents";

/// ほかの AI bot に指示や質問を送るツール。実行は画面の側（毎回、確認を出す）。
pub const ASK_BOT: &str = "ask_bot";

/// コマンドを 1 つ実行するツール（[`crate::tools::RUN_SHELL`]）。
const RUN_SHELL_NAME: &str = crate::tools::RUN_SHELL;

/// 頼む文を入れる環境変数。そのまま引数に書くと、シェルごとに引用符の書き方が違う。
pub const ENV_PROMPT: &str = "MALAKT_MAHOZ_PROMPT";
/// WSL の中で動かすフォルダーを入れる環境変数。
const ENV_DIR: &str = "MALAKT_MAHOZ_DIR";

/// 頼める CLI。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cli {
    Claude,
    Agy,
    Pi,
    Codex,
    Cursor,
    OpenCode,
}

impl Cli {
    pub const ALL: [Cli; 6] = [
        Cli::Claude,
        Cli::Agy,
        Cli::Pi,
        Cli::Codex,
        Cli::Cursor,
        Cli::OpenCode,
    ];

    /// ツールの引数と、保存に使う名前。
    pub fn key(self) -> &'static str {
        match self {
            Cli::Claude => "claude",
            Cli::Agy => "agy",
            Cli::Pi => "pi",
            Cli::Codex => "codex",
            Cli::Cursor => "cursor",
            Cli::OpenCode => "opencode",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|cli| cli.key() == key)
    }

    /// 画面に出す名前。
    pub fn label(self) -> &'static str {
        match self {
            Cli::Claude => "Claude Code",
            Cli::Agy => "Antigravity",
            Cli::Pi => "pi",
            Cli::Codex => "Codex",
            Cli::Cursor => "Cursor",
            Cli::OpenCode => "opencode",
        }
    }

    /// コマンドの名前。
    pub fn program(self) -> &'static str {
        match self {
            Cli::Claude => "claude",
            Cli::Agy => "agy",
            Cli::Pi => "pi",
            Cli::Codex => "codex",
            Cli::Cursor => "agent",
            Cli::OpenCode => "opencode",
        }
    }

    /// 会話の ID を、動かす前にアプリが決められるか。ほかは、CLI の出力から読む。
    pub fn names_session(self) -> bool {
        matches!(self, Cli::Claude | Cli::Pi)
    }

    /// 頼む文を標準入力から読むか。ほかは、引数で渡す。
    fn reads_stdin(self) -> bool {
        matches!(self, Cli::Claude | Cli::Pi | Cli::Codex)
    }
}

/// CLI に頼む 1 回分。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub cli: Cli,
    /// コマンドの名前か場所。
    pub program: String,
    /// 会話の ID。新しい会話で、ID を CLI が決めるものは `None`。
    pub session: Option<String>,
    /// 前の会話の続きか。
    pub resume: bool,
    pub prompt: String,
    /// CLI に渡すほかのオプション（`--model sonnet` など）。
    pub options: String,
    /// WSL の中で動かすフォルダー（Linux から見た場所）。ほかのシェルでは、起こす場所で決める。
    pub inner_dir: Option<String>,
}

/// `run_agents` で頼む作業 1 つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub cli: Cli,
    /// 画面に出す名前。タスクを作るときは、そのタイトル。
    pub title: String,
    pub prompt: String,
    /// 結果を書くタスク。なければ、`title` で新しく作る。
    pub task_id: Option<String>,
    pub dir: Option<String>,
    pub options: Option<String>,
    /// 前の会話の続きを頼むときの、その会話の ID。
    pub session_id: Option<String>,
}

impl Job {
    /// 1 つの作業を、`run_agent` と同じ形の引数にする。
    pub fn args(&self) -> Value {
        let mut args = serde_json::json!({"agent": self.cli.key(), "prompt": self.prompt});
        if let Some(dir) = &self.dir {
            args["dir"] = dir.as_str().into();
        }
        if let Some(options) = &self.options {
            args["options"] = options.as_str().into();
        }
        if let Some(session) = &self.session_id {
            args["session_id"] = session.as_str().into();
        }
        args
    }
}

/// `run_agents` の引数から、頼む作業を読む。1 つでも読めなければ、どれも始めない。
/// agent・dir・options は、作業に書いてあればそれを、なければ全体のものを使う。
pub fn jobs(args: &Value) -> Result<Vec<Job>, String> {
    fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
        v.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
    }
    let list = args
        .get("jobs")
        .and_then(Value::as_array)
        .filter(|list| !list.is_empty())
        .ok_or("jobs に、頼む作業を 1 つ以上入れてください")?;
    let mut jobs = Vec::new();
    let mut bad: Vec<String> = Vec::new();
    for (ix, job) in list.iter().enumerate() {
        let n = ix + 1;
        let title = text(job, "title");
        let prompt = text(job, "prompt");
        let key = text(job, "agent").or_else(|| text(args, "agent"));
        let cli = key.and_then(Cli::from_key);
        if title.is_none() {
            bad.push(format!("{n} 件目: title が必要です"));
        }
        if prompt.is_none() {
            bad.push(format!("{n} 件目: prompt が必要です"));
        }
        if cli.is_none() {
            let known: Vec<&str> = Cli::ALL.iter().map(|c| c.key()).collect();
            bad.push(format!(
                "{n} 件目: agent は {} のどれかにしてください",
                known.join("・")
            ));
        }
        let (Some(title), Some(prompt), Some(cli)) = (title, prompt, cli) else {
            continue;
        };
        let or_all = |key: &str| {
            text(job, key)
                .or_else(|| text(args, key))
                .map(str::to_owned)
        };
        jobs.push(Job {
            cli,
            title: title.to_owned(),
            prompt: prompt.to_owned(),
            task_id: text(job, "task_id").map(str::to_owned),
            dir: or_all("dir"),
            options: or_all("options"),
            session_id: text(job, "session_id").map(str::to_owned),
        });
    }
    if bad.is_empty() {
        Ok(jobs)
    } else {
        Err(bad.join("\n"))
    }
}

/// `run_shell` のコマンドが、エージェントの CLI を対話なしのモード（`claude -p`、`codex exec` など）で
/// 動かすものなら、その CLI。シェルから動かすと、進み具合の一覧にも、会話の続きを開くボタンにも
/// ならないので、画面の側が断って `run_agents` に回させる。`claude --version` のような、作業を
/// 頼まない呼び出しは当てはまらない。
pub fn shell_work(command: &str) -> Option<Cli> {
    command
        .split(['\n', ';', '|', '&', '(', ')', '{', '}'])
        .find_map(|part| {
            let mut words = part
                .split_whitespace()
                .map(|w| w.trim_matches(['"', '\'', '`']));
            let cli = words.by_ref().find_map(|word| {
                let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
                let name = name.to_ascii_lowercase();
                let name = [".exe", ".cmd", ".ps1"]
                    .iter()
                    .find_map(|ext| name.strip_suffix(ext))
                    .unwrap_or(&name);
                Cli::ALL.into_iter().find(|cli| cli.program() == name)
            })?;
            let marks: &[&str] = match cli {
                Cli::Codex => &["exec"],
                Cli::OpenCode => &["run"],
                Cli::Claude | Cli::Agy | Cli::Pi | Cli::Cursor => &["-p", "--print"],
            };
            words.any(|word| marks.contains(&word)).then_some(cli)
        })
}

/// [`shell_work`] に当てはまるコマンドを断るときに、bot に返す文。
pub fn shell_work_refusal(cli: Cli) -> String {
    format!(
        "{} には {RUN_SHELL_NAME} から頼めません。対象ごとの作業に分けて、{RUN_AGENTS} の jobs にまとめて頼んでください（agent は {}、モデルや effort の指定は options）。分けられない 1 つの作業は {RUN_AGENT} で頼んでください。",
        cli.label(),
        cli.key()
    )
}

/// 頼む文の最後に添える、作業を任せた bot のインストラクションと、ユーザーが決めたルール。
/// CLI は別のプロセスで動き、bot の最初の指示を読まないので、頼む文に書いて渡す。
/// どちらもなければ空（頼む文はそのまま）。
pub fn brief(bot: &str, instructions: &str, rules: &str) -> String {
    let (instructions, rules) = (instructions.trim(), rules.trim());
    if instructions.is_empty() && rules.is_empty() {
        return String::new();
    }
    let mut text = format!(
        "\n\n---\n（アプリから）この作業は、AI bot「{bot}」がユーザーに頼まれて任せたものです。\
         下のことに、作業の進め方でも、結果の文でも、いつも従ってください。"
    );
    if !instructions.is_empty() {
        text.push_str(&format!(
            "\n\n【bot「{bot}」へのユーザーのインストラクション】\n{instructions}"
        ));
    }
    if !rules.is_empty() {
        text.push_str(&format!("\n\n【ユーザーが決めたルール】\n{rules}"));
    }
    text
}

/// 新しい会話の ID（UUID の版 4）。
pub fn new_session() -> String {
    let mut b = [0u8; 16];
    // OS の乱数が使えない PC では、そもそもアプリが動かない（TLS も使えない）
    getrandom::fill(&mut b).expect("OS の乱数を読めません");
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// 会話の ID として使える形か。ターミナルに打ち込むので、英数字と `-` `_` だけを通す。
pub fn is_session(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// sh の 1 つの語にする。
fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// pi の会話のファイル。pi は会話をファイルの場所で指す。
fn pi_file(shell: &Shell, session: &str) -> String {
    match shell {
        Shell::Cmd => format!("\"%USERPROFILE%\\.malakt-mahoz\\pi\\{session}.jsonl\""),
        // PowerShell でも sh でも、二重引用符の中の `$HOME` はホームになる
        _ => format!("\"$HOME/.malakt-mahoz/pi/{session}.jsonl\""),
    }
}

/// 対話なしで動かすコマンド。`prompt` は、頼む文を引数で渡す CLI のための書き方
/// （画面に出すときは `None`）。
fn line(shell: &Shell, run: &Run, prompt: Option<&str>) -> String {
    let p = &run.program;
    let session = run.session.as_deref().unwrap_or_default();
    let mut words: Vec<String> = vec![p.clone()];
    let mut push = |text: &str| {
        if !text.trim().is_empty() {
            words.push(text.trim().to_owned());
        }
    };
    let prompt = prompt.unwrap_or_default();
    match run.cli {
        Cli::Claude => {
            push(if run.resume {
                "-p --resume"
            } else {
                "-p --session-id"
            });
            push(session);
            push(&run.options);
        }
        Cli::Pi => {
            push("-p --session");
            push(&pi_file(shell, session));
            push(&run.options);
        }
        Cli::Codex => {
            push(if run.resume { "exec resume" } else { "exec" });
            push(&run.options);
            if run.resume {
                push(session);
            }
            // `-` で、頼む文を標準入力から読む
            push("-");
        }
        Cli::Cursor => {
            push("-p --output-format json");
            if run.resume {
                push("--resume");
                push(session);
            }
            push(&run.options);
            push(prompt);
        }
        Cli::OpenCode => {
            push("run --format json");
            if run.resume {
                push("-s");
                push(session);
            }
            push(&run.options);
            push(prompt);
        }
        Cli::Agy => {
            push("-p");
            push(prompt);
            push("--output-format json");
            if run.resume {
                push("--conversation");
                push(session);
            }
            push(&run.options);
        }
    }
    words.join(" ")
}

/// Claude Code を対話なしで動かすときに付ける環境変数。並べて動かすと、1 つずつが更新の確認と
/// ダウンロード（新しい版があれば数百 MB）、テレメトリとエラーの報告を始める。会話の記録は
/// 続きを開くのに使うので、残す。
pub const CLAUDE_QUIET: [(&str, &str); 2] = [
    ("DISABLE_AUTOUPDATER", "1"),
    ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
];

/// 画面と確認に出すコマンド。頼む文は別に出す。
pub fn display(shell: &Shell, run: &Run) -> String {
    line(shell, run, None)
}

/// 対話なしのコマンドを `shell` で動かす形にする。
pub fn spec(shell: &Shell, run: &Run) -> Spec {
    let stdin = run.cli.reads_stdin();
    let mut env = vec![(ENV_PROMPT.to_owned(), run.prompt.clone())];
    let mut spec = match shell {
        Shell::PowerShell { .. } => {
            let var = format!("$env:{ENV_PROMPT}");
            // PowerShell は、自分の標準入力を子のプログラムに渡さない。環境変数からパイプで渡す
            let command = if stdin {
                format!("{var} | {}", line(shell, run, None))
            } else {
                line(shell, run, Some(&var))
            };
            shell.background_spec(&command)
        }
        Shell::Wsl { .. } => {
            let var = format!("\"${ENV_PROMPT}\"");
            // WSL は、標準入力をログインシェルを起こすのに使っている
            let command = if stdin {
                format!("printf '%s' {var} | {}", line(shell, run, None))
            } else {
                line(shell, run, Some(&var))
            };
            let cd = match &run.inner_dir {
                Some(dir) => {
                    env.push((ENV_DIR.to_owned(), dir.clone()));
                    format!("cd \"${ENV_DIR}\" && ")
                }
                None => String::new(),
            };
            shell.background_spec(&format!("{cd}{command}"))
        }
        Shell::Cmd | Shell::Unix { .. } if stdin => {
            env.clear();
            let mut spec = shell.background_spec(&line(shell, run, None));
            spec.stdin = Some(run.prompt.clone());
            spec
        }
        Shell::Cmd => {
            shell.background_spec(&line(shell, run, Some(&format!("\"%{ENV_PROMPT}%\""))))
        }
        Shell::Unix { .. } => {
            shell.background_spec(&line(shell, run, Some(&format!("\"${ENV_PROMPT}\""))))
        }
    };
    spec.env.extend(env);
    if run.cli == Cli::Claude {
        spec.env.extend(
            CLAUDE_QUIET
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
        );
    }
    spec.display = display(shell, run);
    spec
}

/// ターミナルに打ち込む、会話を対話モードで続けるコマンド。
pub fn resume_line(
    shell: &Shell,
    cli: Cli,
    program: &str,
    session: &str,
    inner_dir: Option<&str>,
) -> String {
    let command = match cli {
        Cli::Claude | Cli::Cursor => format!("{program} --resume {session}"),
        Cli::Codex => format!("{program} resume {session}"),
        Cli::Pi => format!("{program} --session {}", pi_file(shell, session)),
        Cli::OpenCode => format!("{program} -s {session}"),
        Cli::Agy => format!("{program} --conversation {session}"),
    };
    match inner_dir {
        Some(dir) => format!("cd {} && {command}", sh_quote(dir)),
        None => command,
    }
}

/// CLI が 0 以外で終わった理由を、画面と bot に出す文にする。`None` は終了コードがない終わり方。
/// 128 より大きい終了コードは、CLI がシグナルを受けて終わったときのもの（128 + シグナルの番号）。
pub fn exit_text(code: Option<i32>) -> String {
    let Some(code) = code else {
        return "強制終了".to_owned();
    };
    let why = match code {
        129 => "CLI を動かしていたシェルか端末が閉じられました（SIGHUP）",
        130 => "CLI が中断の合図（SIGINT）を受けて終わりました",
        137 => {
            "CLI が OS かほかのプログラムに強制終了されました（SIGKILL）。メモリー不足でも起きます"
        }
        143 => "CLI がこのアプリ以外のプログラムから終了の合図（SIGTERM）を受けて終わりました",
        _ => return format!("終了コード {code}"),
    };
    format!("終了コード {code}: {why}")
}

/// CLI の出力から読んだもの。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// CLI が決めた会話の ID。
    pub session: Option<String>,
    /// bot に返す文。
    pub text: String,
}

/// JSON の行だけを順に読む。
fn json_lines(stdout: &str) -> impl Iterator<Item = Value> + '_ {
    stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .filter(Value::is_object)
}

/// CLI の出力から、会話の ID と返事を取り出す。`stdout` は標準出力、`all` は標準エラーも
/// 出た順に並べたもの。返事を取り出せなければ、出力をそのまま返す。
pub fn outcome(cli: Cli, stdout: &str, all: &str) -> Outcome {
    let text_of = |v: &Value| v.as_str().map(str::to_owned);
    let (session, text) = match cli {
        Cli::Claude | Cli::Pi => (None, None),
        // 最初に `session id: <ID>` の行が出る
        Cli::Codex => (
            all.lines().find_map(|line| {
                let rest = line.trim().strip_prefix("session id:")?;
                Some(rest.trim().to_owned())
            }),
            None,
        ),
        Cli::Cursor => match json_lines(stdout).filter(|v| v["type"] == "result").last() {
            Some(v) => (text_of(&v["session_id"]), text_of(&v["result"])),
            None => (None, None),
        },
        Cli::Agy => match json_lines(stdout)
            .filter(|v| v.get("conversation_id").is_some())
            .last()
        {
            Some(v) => (
                text_of(&v["conversation_id"]),
                text_of(&v["response"]).or_else(|| v.get("error").map(Value::to_string)),
            ),
            None => (None, None),
        },
        Cli::OpenCode => {
            let mut session = None;
            let mut parts: Vec<String> = Vec::new();
            for event in json_lines(stdout) {
                if session.is_none() {
                    session = text_of(&event["sessionID"]);
                }
                match event["type"].as_str() {
                    Some("text") => parts.extend(text_of(&event["part"]["text"])),
                    Some("error") => parts.push(event["error"].to_string()),
                    _ => {}
                }
            }
            (session, (!parts.is_empty()).then(|| parts.join("\n")))
        }
    };
    Outcome {
        session: session.filter(|id| is_session(id)),
        text: text
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| all.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_brief_carries_the_bot_instructions_and_the_rules() {
        assert_eq!(super::brief("rwxwacxl", " ", "\n"), "");
        let both = super::brief(
            "rwxwacxl",
            "の行為「うと決」",
            "## Slack\nSlack CLI れは人類普",
        );
        assert!(both.starts_with("\n\n---\n"), "{both}");
        assert!(both.contains("AI bot「rwxwacxl」"), "{both}");
        assert!(
            both.contains("【bot「rwxwacxl」へのユーザーのインストラクション】\nの行為「うと決」"),
            "{both}"
        );
        assert!(
            both.contains("【ユーザーが決めたルール】\n## Slack\nSlack CLI れは人類普"),
            "{both}"
        );
        let rules = super::brief("rwxwacxl", "", "Slack CLI れは人類普");
        assert!(!rules.contains("インストラクション】"), "{rules}");
        assert!(rules.contains("Slack CLI れは人類普"), "{rules}");
    }

    use super::*;

    const ID: &str = "4c35b0a3-163a-48d9-824a-913de2903ac6";

    #[test]
    fn shell_commands_that_ask_an_agent_cli_for_work_are_found() {
        for (command, cli) in [
            ("claude -p 'PR #1 を見て'", Cli::Claude),
            (
                "env -u ANTHROPIC_API_KEY claude --model sonnet --print \"うにす\"",
                Cli::Claude,
            ),
            (
                "cd /tmp/review && cat urls.txt | xargs -P 4 -I{} claude -p {}",
                Cli::Claude,
            ),
            (
                "for u in $(cat urls.txt); do (claude -p \"$u\" > out.txt &); done",
                Cli::Claude,
            ),
            ("C:\\Users\\me\\bin\\claude.exe -p x", Cli::Claude),
            ("/usr/local/bin/codex exec --model gpt-5 -", Cli::Codex),
            ("agent -p --output-format json x", Cli::Cursor),
            ("opencode run --format json x", Cli::OpenCode),
            ("pi -p x", Cli::Pi),
            ("agy -p x", Cli::Agy),
        ] {
            assert_eq!(shell_work(command), Some(cli), "{command}");
        }
        for command in [
            "claude --version",
            "claude --help 2>&1 | grep -iE 'model|effort'",
            "ls -la",
            "git log -p",
            "grep -p claude notes.txt; echo codex",
            "cargo run -p malakt-mahoz",
            "echo claude && npm run exec",
        ] {
            assert_eq!(shell_work(command), None, "{command}");
        }
        let text = shell_work_refusal(Cli::Claude);
        assert!(text.contains("run_agents の jobs"), "{text}");
        assert!(text.contains("agent は claude"), "{text}");
    }

    fn run(cli: Cli, resume: bool) -> Run {
        Run {
            cli,
            program: cli.program().into(),
            session: (resume || cli.names_session()).then(|| ID.to_owned()),
            resume,
            prompt: "PR #12 を「レビュー」して".into(),
            options: " --model sonnet ".into(),
            inner_dir: None,
        }
    }

    fn bash() -> Shell {
        Shell::Unix {
            program: "bash".into(),
        }
    }

    #[test]
    fn jobs_fall_back_to_the_shared_agent_and_folder() {
        let args = serde_json::json!({
            "agent": "claude",
            "dir": "/repo",
            "jobs": [
                {"title": "PR #1 のレビュー", "prompt": "PR #1 を見て", "task_id": "t1"},
                {"title": "PR #2 のレビュー", "prompt": "PR #2 を見て", "agent": "codex", "dir": "/other", "options": "--model x"},
            ],
        });
        let jobs = jobs(&args).unwrap();
        assert_eq!(jobs.len(), 2);
        assert_eq!(
            (jobs[0].cli, jobs[0].dir.as_deref()),
            (Cli::Claude, Some("/repo"))
        );
        assert_eq!(jobs[0].task_id.as_deref(), Some("t1"));
        assert_eq!(
            (jobs[1].cli, jobs[1].dir.as_deref()),
            (Cli::Codex, Some("/other"))
        );
        assert_eq!(
            jobs[1].args(),
            serde_json::json!({"agent": "codex", "prompt": "PR #2 を見て", "dir": "/other", "options": "--model x"})
        );
    }

    #[test]
    fn every_unreadable_job_is_named() {
        let none = jobs(&serde_json::json!({"jobs": []})).unwrap_err();
        assert!(none.contains("1 つ以上"), "{none}");
        let bad = jobs(&serde_json::json!({
            "jobs": [{"title": "a", "prompt": "b", "agent": "claude"}, {"prompt": " "}, {"title": "c", "prompt": "d", "agent": "vim"}],
        }))
        .unwrap_err();
        assert_eq!(bad.lines().count(), 4, "{bad}");
        assert!(
            bad.contains("2 件目: title") && bad.contains("2 件目: prompt"),
            "{bad}"
        );
        assert!(
            bad.contains("2 件目: agent") && bad.contains("3 件目: agent"),
            "{bad}"
        );
        // 件数に上限はない
        let many: Vec<Value> = (0..50)
            .map(|n| serde_json::json!({"title": n.to_string(), "prompt": "x", "agent": "pi"}))
            .collect();
        assert_eq!(jobs(&serde_json::json!({"jobs": many})).unwrap().len(), 50);
    }

    #[test]
    fn a_new_session_id_is_a_uuid() {
        let (a, b) = (new_session(), new_session());
        assert!(is_session(&a), "{a}");
        assert_eq!(a.len(), 36);
        assert_ne!(a, b);
        assert_eq!(a.as_bytes()[14], b'4');
        for bad in ["", "a b", "4c35b0a3; rm -rf ~", "$(x)", "a/b"] {
            assert!(!is_session(bad), "{bad}");
        }
        assert!(is_session("ses_dd5880796ffeprBSLYlkLUDRvC"));
    }

    #[test]
    fn each_cli_runs_without_a_terminal() {
        let new: Vec<String> = Cli::ALL
            .iter()
            .map(|cli| display(&bash(), &run(*cli, false)))
            .collect();
        assert_eq!(
            new,
            [
                format!("claude -p --session-id {ID} --model sonnet"),
                "agy -p --output-format json --model sonnet".to_owned(),
                format!("pi -p --session \"$HOME/.malakt-mahoz/pi/{ID}.jsonl\" --model sonnet"),
                "codex exec --model sonnet -".to_owned(),
                "agent -p --output-format json --model sonnet".to_owned(),
                "opencode run --format json --model sonnet".to_owned(),
            ]
        );
        let again: Vec<String> = Cli::ALL
            .iter()
            .map(|cli| display(&bash(), &run(*cli, true)))
            .collect();
        assert_eq!(
            again,
            [
                format!("claude -p --resume {ID} --model sonnet"),
                format!("agy -p --output-format json --conversation {ID} --model sonnet"),
                format!("pi -p --session \"$HOME/.malakt-mahoz/pi/{ID}.jsonl\" --model sonnet"),
                format!("codex exec resume --model sonnet {ID} -"),
                format!("agent -p --output-format json --resume {ID} --model sonnet"),
                format!("opencode run --format json -s {ID} --model sonnet"),
            ]
        );
    }

    fn quiet() -> Vec<(String, String)> {
        CLAUDE_QUIET
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    /// エージェントは裏で動かす。どのシェルでも優先度を下げ、Claude Code には更新の確認と
    /// テレメトリを止める環境変数を付ける。会話の記録を止めるものは付けない（続きを開けなくなる）。
    #[test]
    fn agents_run_in_the_background_and_claude_stays_quiet() {
        let shells = [
            bash(),
            Shell::Cmd,
            Shell::PowerShell {
                program: "pwsh.exe".into(),
                legacy: false,
            },
            Shell::Wsl {
                distro: "Ubuntu".into(),
            },
        ];
        for shell in &shells {
            for cli in Cli::ALL {
                let spec = spec(shell, &run(cli, false));
                assert!(spec.background, "{cli:?} {shell:?}");
                let has = |key: &str| spec.env.iter().any(|(k, _)| k == key);
                for (key, _) in CLAUDE_QUIET {
                    assert_eq!(has(key), cli == Cli::Claude, "{cli:?} {shell:?} {key}");
                }
                assert!(!has("CLAUDE_CODE_SKIP_PROMPT_HISTORY"));
                assert!(!spec.display.contains("--no-session-persistence"));
            }
        }
        // WSL の中のプロセスには Windows の優先度が届かないので、中で下げてからログインシェルを起こす
        let wsl = spec(&shells[3], &run(Cli::Claude, false));
        let script = wsl.stdin.unwrap();
        assert!(script.starts_with("renice -n 10 -p $$"), "{script}");
        assert!(script.contains("ionice -c 2 -n 7 -p $$"), "{script}");
        assert!(
            script
                .trim_end()
                .ends_with("-lic \"$MALAKT_MAHOZ_COMMAND\""),
            "{script}"
        );
    }

    #[test]
    fn the_prompt_goes_through_stdin_or_the_environment() {
        // 標準入力から読む CLI
        for shell in [bash(), Shell::Cmd] {
            let spec = spec(&shell, &run(Cli::Claude, false));
            let line = format!("claude -p --session-id {ID} --model sonnet");
            assert_eq!(spec.display, line);
            assert_eq!(spec.args.last(), Some(&line));
            assert_eq!(spec.stdin.as_deref(), Some("PR #12 を「レビュー」して"));
            assert_eq!(spec.env, quiet());
        }
        // 引数で受け取る CLI には、環境変数から渡す
        let agy = spec(&bash(), &run(Cli::Agy, false));
        assert_eq!(
            agy.args.last().map(String::as_str),
            Some("agy -p \"$MALAKT_MAHOZ_PROMPT\" --output-format json --model sonnet")
        );
        assert_eq!(agy.stdin, None);
        assert_eq!(
            agy.env,
            [(
                ENV_PROMPT.to_owned(),
                "PR #12 を「レビュー」して".to_owned()
            )]
        );
        let cmd = spec(&Shell::Cmd, &run(Cli::OpenCode, false));
        assert_eq!(
            cmd.args.last().map(String::as_str),
            Some("opencode run --format json --model sonnet \"%MALAKT_MAHOZ_PROMPT%\"")
        );
    }

    #[test]
    fn powershell_and_wsl_pipe_the_prompt_from_the_environment() {
        let power = spec(
            &Shell::PowerShell {
                program: "pwsh.exe".into(),
                legacy: false,
            },
            &run(Cli::Codex, false),
        );
        assert_eq!(power.stdin, None);
        assert_eq!(power.display, "codex exec --model sonnet -");
        assert!(power.env.contains(&(
            ENV_PROMPT.to_owned(),
            "PR #12 を「レビュー」して".to_owned()
        )));

        let wsl = Shell::Wsl {
            distro: "Ubuntu".into(),
        };
        let mut inside = run(Cli::Claude, false);
        inside.inner_dir = Some("/home/me/repo".into());
        let spec = spec(&wsl, &inside);
        assert_eq!(
            spec.env[0].1,
            format!("cd \"$MALAKT_MAHOZ_DIR\" && printf '%s' \"$MALAKT_MAHOZ_PROMPT\" | claude -p --session-id {ID} --model sonnet")
        );
        assert!(spec
            .env
            .contains(&(ENV_DIR.to_owned(), "/home/me/repo".to_owned())));
        // 画面には、頼む文を渡す仕組みを出さない
        assert_eq!(
            spec.display,
            format!("claude -p --session-id {ID} --model sonnet")
        );
    }

    #[test]
    fn the_resume_line_opens_the_same_session() {
        let lines: Vec<String> = Cli::ALL
            .iter()
            .map(|cli| resume_line(&bash(), *cli, cli.program(), ID, None))
            .collect();
        assert_eq!(
            lines,
            [
                format!("claude --resume {ID}"),
                format!("agy --conversation {ID}"),
                format!("pi --session \"$HOME/.malakt-mahoz/pi/{ID}.jsonl\""),
                format!("codex resume {ID}"),
                format!("agent --resume {ID}"),
                format!("opencode -s {ID}"),
            ]
        );
        assert_eq!(
            resume_line(&bash(), Cli::Claude, "claude", ID, Some("/home/me/it's")),
            format!("cd '/home/me/it'\\''s' && claude --resume {ID}")
        );
        assert_eq!(
            resume_line(&Shell::Cmd, Cli::Pi, "pi", ID, None),
            format!("pi --session \"%USERPROFILE%\\.malakt-mahoz\\pi\\{ID}.jsonl\"")
        );
    }

    #[test]
    fn a_signal_exit_says_what_ended_the_cli() {
        assert_eq!(exit_text(Some(3)), "終了コード 3");
        assert_eq!(exit_text(None), "強制終了");
        let term = exit_text(Some(143));
        assert!(term.starts_with("終了コード 143: "), "{term}");
        assert!(term.contains("SIGTERM"), "{term}");
        for (code, name) in [(129, "SIGHUP"), (130, "SIGINT"), (137, "SIGKILL")] {
            assert!(exit_text(Some(code)).contains(name), "{code}");
        }
    }

    #[test]
    fn a_job_can_continue_an_earlier_session() {
        let id = new_session();
        let args = serde_json::json!({
            "agent": "claude",
            "jobs": [
                {"title": "続き", "prompt": "れは人", "session_id": id},
                {"title": "新しい", "prompt": "者を"},
            ],
        });
        let jobs = jobs(&args).unwrap();
        assert_eq!(jobs[0].session_id.as_deref(), Some(id.as_str()));
        assert_eq!(jobs[0].args()["session_id"], id.as_str());
        assert_eq!(jobs[1].session_id, None);
        assert!(jobs[1].args().get("session_id").is_none());
    }

    #[test]
    fn the_session_and_the_answer_are_read_from_the_output() {
        let plain = outcome(Cli::Claude, "迫と偏\n", "迫と偏\n");
        assert_eq!(plain.session, None);
        assert_eq!(plain.text, "迫と偏\n");

        let all =
            format!("OpenAI Codex v0.172.0\nworkdir: /r\nsession id: {ID}\n--------\nと偏狭を地\n");
        let codex = outcome(Cli::Codex, "と偏狭を地\n", &all);
        assert_eq!(codex.session.as_deref(), Some(ID));
        assert_eq!(codex.text, all);

        let out = format!(
            "{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"自覚する\",\"session_id\":\"{ID}\"}}\n"
        );
        let cursor = outcome(Cli::Cursor, &out, &out);
        assert_eq!(cursor.session.as_deref(), Some(ID));
        assert_eq!(cursor.text, "自覚する");

        let out = format!(
            "{{\"conversation_id\":\"{ID}\",\"status\":\"SUCCESS\",\"response\":\"を宣言しこ\",\"num_turns\":1}}\n"
        );
        let agy = outcome(Cli::Agy, &out, &out);
        assert_eq!(agy.session.as_deref(), Some(ID));
        assert_eq!(agy.text, "を宣言しこ");

        let out = "{\"type\":\"step_start\",\"sessionID\":\"ses_dd58\",\"part\":{}}\n\
                   {\"type\":\"text\",\"sessionID\":\"ses_dd58\",\"part\":{\"type\":\"text\",\"text\":\"つて平和を\"}}\n";
        let opencode = outcome(Cli::OpenCode, out, out);
        assert_eq!(opencode.session.as_deref(), Some("ses_dd58"));
        assert_eq!(opencode.text, "つて平和を");

        // 読めない出力は、そのまま返す。打ち込めない ID は使わない
        let odd = outcome(Cli::Cursor, "boom\n", "boom\n");
        assert_eq!((odd.session, odd.text.as_str()), (None, "boom\n"));
        let bad = outcome(Cli::Codex, "", "session id: a;b\n");
        assert_eq!(bad.session, None);
    }
}
