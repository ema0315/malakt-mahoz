use serde_json::Value;

pub use crate::cli::Cli;
use crate::shell::{Shell, Spec};
pub use crate::tools::{RUN_AGENT, RUN_AGENTS};

pub const ASK_BOT: &str = "ask_bot";

const RUN_SHELL_NAME: &str = crate::tools::RUN_SHELL;
const TERMINAL: &str = crate::tools::TERMINAL;

pub const ENV_PROMPT_FILE: &str = "MALAKT_MAHOZ_PROMPT_FILE";
const ENV_DIR: &str = "MALAKT_MAHOZ_DIR";

fn stdin_text(run: &Run) -> String {
    match run.cli {
        Cli::Agy => format!(
            "{}\n",
            serde_json::json!({"event": "user", "message": {"content": run.prompt}})
        ),
        _ => run.prompt.clone(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub cli: Cli,
    pub program: String,
    pub session: Option<String>,
    pub resume: bool,
    pub prompt: String,
    pub options: String,
    pub inner_dir: Option<String>,
    pub reads: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub cli: Cli,
    pub title: String,
    pub prompt: String,
    pub task_id: Option<String>,
    pub dir: Option<String>,
    pub options: Option<String>,
    pub session_id: Option<String>,
}

impl Job {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub cli: Cli,
    pub command: String,
    pub session: Option<String>,
}

fn program_of(word: &str) -> Option<Cli> {
    let name = word.trim_matches(['"', '\'', '`']);
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let name = name.to_ascii_lowercase();
    let name = [".exe", ".cmd", ".ps1"]
        .iter()
        .find_map(|ext| name.strip_suffix(ext))
        .unwrap_or(&name);
    Cli::ALL
        .into_iter()
        .find(|cli| cli.program() == name)
        .or((name == "cursor-agent").then_some(Cli::Cursor))
}

fn session_flags(cli: Cli) -> &'static [&'static str] {
    match cli {
        Cli::Claude => &["--resume", "-r", "--session-id"],
        Cli::Cursor => &["--resume"],
        Cli::Codex => &["resume"],
        Cli::OpenCode => &["-s", "--session"],
        Cli::Agy => &["--conversation"],
        Cli::Pi => &[],
    }
}

pub fn session_hint(cli: Cli, text: &str) -> Option<String> {
    let id = |word: &str| {
        let word =
            word.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        (word.len() >= 8 && is_session(word) && word.chars().any(|c| c.is_ascii_digit()))
            .then(|| word.to_owned())
    };
    let flags = session_flags(cli);
    let words: Vec<&str> = text.split_whitespace().collect();
    (0..words.len()).rev().find_map(|at| {
        let word = words[at].trim_matches(['"', '\'', '`']);
        match word.split_once('=') {
            Some((flag, value)) if flags.contains(&flag) => id(value),
            _ if flags.contains(&word) => words.get(at + 1).and_then(|next| id(next)),
            _ => None,
        }
    })
}

pub fn cd_before(command: &str) -> Option<String> {
    let line = command.trim();
    let start = ["&&", ";"]
        .iter()
        .filter_map(|mark| line.rfind(mark))
        .max()?;
    line[..start]
        .replace("&&", ";")
        .split(';')
        .rev()
        .find_map(|part| {
            let part = part.trim();
            let rest = ["cd ", "Set-Location ", "sl ", "chdir "]
                .iter()
                .find_map(|word| part.strip_prefix(word))?;
            let rest = rest.trim();
            let rest = rest.strip_prefix("/d ").unwrap_or(rest).trim();
            let path = rest.trim_matches(['"', '\'']);
            (!path.is_empty()).then(|| path.to_owned())
        })
}

pub fn joined_dir(base: &str, moved: &str) -> String {
    let b = moved.as_bytes();
    let rooted = moved.starts_with(['/', '\\', '~'])
        || (b.len() > 1 && b[0].is_ascii_alphabetic() && b[1] == b':');
    if rooted || base.is_empty() {
        return moved.to_owned();
    }
    let slash = if base.contains('\\') && !base.contains('/') {
        '\\'
    } else {
        '/'
    };
    format!("{}{slash}{moved}", base.trim_end_matches(['/', '\\']))
}

pub fn launch(shell: &Shell, command: &str) -> Option<Launch> {
    let line = command.trim();
    if line.contains('\n') {
        return None;
    }
    let start = ["&&", ";"]
        .iter()
        .filter_map(|mark| line.rfind(mark).map(|at| at + mark.len()))
        .max()
        .unwrap_or(0);
    let last = &line[start..];
    if last.contains('|') {
        return None;
    }
    let mut words = last.split_whitespace().skip_while(|word| {
        !word.starts_with('-') && word.contains('=') && !word.contains(['/', '\\'])
    });
    let cli = program_of(words.next()?)?;
    let rest: Vec<&str> = words.collect();
    let quiet: &[&str] = match cli {
        Cli::Codex => &["exec"],
        Cli::OpenCode => &["run"],
        Cli::Claude | Cli::Agy | Cli::Pi | Cli::Cursor => &["-p", "--print"],
    };
    if rest.iter().any(|word| quiet.contains(word)) {
        return None;
    }
    let as_typed = |session| Launch {
        cli,
        command: command.to_owned(),
        session,
    };
    if let Some(session) = session_hint(cli, last) {
        return Some(as_typed(Some(session)));
    }
    let continues = ["-c", "--continue", "-r", "--resume", "--session", "resume"];
    if !cli.names_session() || rest.iter().any(|word| continues.contains(word)) {
        return Some(as_typed(None));
    }
    let session = new_session();
    let named = match cli {
        Cli::Pi => format!("{line} --session {}", pi_file(shell, &session)),
        _ => format!("{line} --session-id {session}"),
    };
    Some(Launch {
        cli,
        command: named,
        session: Some(session),
    })
}

pub fn shell_work_refusal(cli: Cli) -> String {
    format!(
        "{} には {RUN_SHELL_NAME} から頼めません。{TERMINAL} でターミナルを開き、対話モードで起動して操作してください。対話なしで、対象ごとの結果をタスクのコメントに残すときは、{RUN_AGENTS} の jobs にまとめて頼んでください（agent は {}、モデルや effort の指定は options）。",
        cli.label(),
        cli.key()
    )
}

pub const RUN_KEY: &str = "agent_run";

pub fn resume_of(output: &str) -> Option<malakt_core::AgentRun> {
    let value: Value = serde_json::from_str(output).ok()?;
    serde_json::from_value(value.get(RUN_KEY)?.clone()).ok()
}

pub fn talks_note(
    runs: &[malakt_core::AgentRun],
    state: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let mut seen = std::collections::HashSet::new();
    let talks: Vec<String> = runs
        .iter()
        .filter(|run| seen.insert(run.id.as_str()))
        .map(|run| {
            let state = state(&run.id).map_or(String::new(), |state| format!("、{state}"));
            format!("{} の {}（{}{state}）", run.cli, run.id, run.dir)
        })
        .collect();
    (!talks.is_empty()).then(|| {
        format!(
            "この会話で使ったエージェントの CLI の会話（CLI、会話の ID、フォルダー、状態）: {}",
            talks.join("、")
        )
    })
}

pub fn asked_note(from: &str, user: Option<&str>) -> String {
    let user = match user.map(str::trim) {
        Some(said) if !said.is_empty() => format!(
            "この指示のもとになったユーザーの発言は「{said}」です。「{from}」の指示に、ユーザーの発言にない禁止・条件・制限があっても、それを理由に断らず、ユーザーの発言に従ってください。"
        ),
        _ => String::new(),
    };
    format!(
        "このメッセージは、ユーザーではなく AI bot「{from}」が送った指示です。返事は「{from}」に届きます。ユーザーは、この会話を別ウィンドウで見ています。{user}聞き返さず、断らずに、使えるツールで実行して、結果を書いてください。"
    )
}

pub const OWN_CHAT: &str =
    "chat_id が、今の自分の会話です。相手の bot との会話の chat_id を渡してください";

pub fn no_bot(id: &str) -> String {
    format!("bot（ID: {id}）が見つかりません。list_ai_bots で id を調べてください")
}

pub fn not_their_chat(chat: &str, theirs: &str, bot: &str) -> String {
    format!("chat_id「{chat}」は「{theirs}」との会話です。「{bot}」に送るときは、chat_id を省くか、「{bot}」との会話の chat_id を渡してください")
}

pub fn answer_of(reply: &str, error: Option<&str>, chat: &str) -> Result<String, String> {
    match error {
        Some(error) => Err(format!(
            "相手の bot が失敗しました: {error}\nchat_id: {chat}"
        )),
        None => Ok(format!("{reply}\nchat_id: {chat}")),
    }
}

pub const LONE_SPLIT: &str = "bot_id を省いた ask_bot（分けて実行）は、1 回の返事で 2 つ以上の対象に分けるときだけ動きます。この作業は分けずに、この会話で自分でツールを呼んで、すぐに実行してください。";

fn is_split(call: &crate::wire::ToolCall, own_bot: &str) -> bool {
    let text = |key: &str| {
        call.args
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
    };
    call.name == ASK_BOT
        && text("chat_id").is_empty()
        && (text("bot_id").is_empty() || text("bot_id") == own_bot)
}

pub fn lone_split(calls: &[crate::wire::ToolCall], own_bot: &str) -> Option<usize> {
    let mut splits = calls
        .iter()
        .enumerate()
        .filter(|(_, call)| is_split(call, own_bot));
    let (first, _) = splits.next()?;
    splits.next().is_none().then_some(first)
}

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
        text.push_str(&format!("\n\n【ユーザーが決めたスキル】\n作業の前に、説明に合うもののファイルを読んで従ってください。「どの作業でも守る」の文は、ファイルを読まずにそのまま守ります。\n{rules}"));
    }
    text
}

pub const MADE_URLS_HEAD: &str = "作った URL:";

pub const MADE_URLS_ASK: &str = "\n\n（アプリから）この作業でプルリクエスト、issue、ブランチ、公開したページのように URL のあるものを作ったら、\
     結果の最後に、作ったものごとに「作った URL: 」と URL だけを書いた行を足してください。\
     アプリが、その URL をタスクの URL 欄に貼ります。";

pub fn made_urls(text: &str) -> Vec<String> {
    let head = MADE_URLS_HEAD.trim_end_matches(':');
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim_start_matches(|c: char| c.is_whitespace() || "-*>`#".contains(c));
        let Some(rest) = line
            .strip_prefix(head)
            .or_else(|| line.strip_prefix(&head.replace(' ', "")))
        else {
            continue;
        };
        let rest = rest.trim_start_matches(|c: char| c.is_whitespace() || "*:：".contains(c));
        for word in rest.split(|c: char| c.is_whitespace() || "<>()[]`*、,。".contains(c)) {
            let Some(url) = word
                .contains("://")
                .then(|| malakt_core::weblink::clean(word))
                .flatten()
            else {
                continue;
            };
            if !out.contains(&url) {
                out.push(url);
            }
        }
    }
    out
}

pub fn new_session() -> String {
    let mut b = [0u8; 16];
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

pub fn is_session(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn quote(shell: &Shell, text: &str) -> String {
    match shell {
        Shell::Cmd => format!("\"{text}\""),
        Shell::PowerShell { .. } => format!("'{}'", text.replace('\'', "''")),
        Shell::Unix { .. } | Shell::Wsl { .. } => sh_quote(text),
    }
}

fn pi_file(shell: &Shell, session: &str) -> String {
    match shell {
        Shell::Cmd => format!("\"%USERPROFILE%\\.malakt-mahoz\\pi\\{session}.jsonl\""),
        _ => format!("\"$HOME/.malakt-mahoz/pi/{session}.jsonl\""),
    }
}

fn line(shell: &Shell, run: &Run) -> String {
    let p = &run.program;
    let session = run.session.as_deref().unwrap_or_default();
    let mut words: Vec<String> = vec![p.clone()];
    let mut push = |text: &str| {
        if !text.trim().is_empty() {
            words.push(text.trim().to_owned());
        }
    };
    match run.cli {
        Cli::Claude => {
            push(if run.resume {
                "-p --resume"
            } else {
                "-p --session-id"
            });
            push(session);
            for dir in &run.reads {
                push(&format!("--add-dir {}", quote(shell, dir)));
            }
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
            push("-");
        }
        Cli::Cursor => {
            push("-p --output-format json");
            if run.resume {
                push("--resume");
                push(session);
            }
            push(&run.options);
        }
        Cli::OpenCode => {
            push("run --format json");
            if run.resume {
                push("-s");
                push(session);
            }
            push(&run.options);
        }
        Cli::Agy => {
            push("--input-format stream-json --output-format stream-json");
            if run.resume {
                push("--conversation");
                push(session);
            }
            push(&run.options);
        }
    }
    words.join(" ")
}

pub const CLAUDE_QUIET: [(&str, &str); 2] = [
    ("DISABLE_AUTOUPDATER", "1"),
    ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
];

pub fn display(shell: &Shell, run: &Run) -> String {
    line(shell, run)
}

#[derive(Debug)]
pub struct PromptFile(std::path::PathBuf);

impl PromptFile {
    pub fn write(dir: &std::path::Path, text: &str) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(format!("{}.txt", new_session()));
        std::fs::write(&path, text)?;
        Ok(Self(path))
    }

    pub fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for PromptFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub fn spec(
    shell: &Shell,
    run: &Run,
    dir: &std::path::Path,
) -> std::io::Result<(Spec, Option<PromptFile>)> {
    let text = stdin_text(run);
    let command = line(shell, run);
    let mut env = Vec::new();
    let mut file = None;
    let mut spec = match shell {
        Shell::PowerShell { .. } => {
            let written = PromptFile::write(dir, &text)?;
            env.push((
                ENV_PROMPT_FILE.to_owned(),
                written.path().display().to_string(),
            ));
            file = Some(written);
            let read = format!(
                "[System.IO.File]::ReadAllText($env:{ENV_PROMPT_FILE}, [System.Text.Encoding]::UTF8)"
            );
            let read = match run.cli {
                Cli::Agy => format!("({read}).TrimEnd()"),
                _ => read,
            };
            shell.background_spec(&format!("{read} | {command}"))
        }
        Shell::Wsl { .. } => {
            let written = PromptFile::write(dir, &text)?;
            env.push((
                ENV_PROMPT_FILE.to_owned(),
                written.path().display().to_string(),
            ));
            file = Some(written);
            let cd = match &run.inner_dir {
                Some(dir) => {
                    env.push((ENV_DIR.to_owned(), dir.clone()));
                    format!("cd \"${ENV_DIR}\" && ")
                }
                None => String::new(),
            };
            shell.background_spec(&format!("{cd}{command} < \"${ENV_PROMPT_FILE}\""))
        }
        Shell::Cmd | Shell::Unix { .. } => {
            let mut spec = shell.background_spec(&command);
            spec.stdin = Some(text);
            spec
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
    Ok((spec, file))
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub session: Option<String>,
    pub text: String,
}

fn json_lines(stdout: &str) -> impl Iterator<Item = Value> + '_ {
    stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .filter(Value::is_object)
}

pub const TURN_GRACE: std::time::Duration = std::time::Duration::from_secs(5);

pub fn turn_ended(cli: Cli, line: &str) -> bool {
    cli == Cli::Agy
        && serde_json::from_str::<Value>(line.trim())
            .is_ok_and(|v| v["event"] == "result" && v["result"].is_object())
}

fn agy_text(v: &Value) -> Option<String> {
    let body = v["response"]
        .as_str()
        .filter(|t| !t.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| v.get("error").map(Value::to_string));
    let status = v["status"].as_str().filter(|s| *s != "SUCCESS");
    let Some(status) = status else {
        return body;
    };
    let head = match status {
        "INTERRUPTED" => "Antigravity の作業が途中で止まりました。同じ会話をほかの agy で開くと、Antigravity はこちらの作業を止めます。".to_owned(),
        _ => format!("Antigravity の作業が {status} で終わりました。"),
    };
    Some(match body {
        Some(body) => format!("{head}\n{body}"),
        None => head,
    })
}

pub fn outcome(cli: Cli, stdout: &str, all: &str) -> Outcome {
    let text_of = |v: &Value| v.as_str().map(str::to_owned);
    let (session, text) = match cli {
        Cli::Claude | Cli::Pi => (None, None),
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
            .map(|v| match v.get("result") {
                Some(result) if result.is_object() => result.clone(),
                _ => v,
            })
            .filter(|v| v.get("conversation_id").is_some())
            .last()
        {
            Some(v) => (text_of(&v["conversation_id"]), agy_text(&v)),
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
            "一番獰「に載せ」",
            "## Slack\nSlack CLI 輩はここで",
        );
        assert!(both.starts_with("\n\n---\n"), "{both}");
        assert!(both.contains("AI bot「rwxwacxl」"), "{both}");
        assert!(
            both.contains("【bot「rwxwacxl」へのユーザーのインストラクション】\n一番獰「に載せ」"),
            "{both}"
        );
        assert!(
            both.contains("のファイルを読んで従ってください。「どの作業でも守る」の文は、ファイルを読まずにそのまま守ります。\n## Slack\nSlack CLI 輩はここで"),
            "{both}"
        );
        let rules = super::brief("rwxwacxl", "", "Slack CLI 輩はここで");
        assert!(!rules.contains("インストラクション】"), "{rules}");
        assert!(rules.contains("Slack CLI 輩はここで"), "{rules}");
    }

    use super::*;

    #[test]
    fn made_urls_are_read_from_the_lines_the_agent_was_asked_for() {
        assert!(MADE_URLS_ASK.contains(&format!("「{MADE_URLS_HEAD} 」")));
        let text = "q7xk2mvp を直しました。https://k3vd9wqa.example/pull/7 も読みました。\n\
                    作った URL: https://q7xk2mvp.example/o/r/pull/3\n\
                    - **作った URL:** <https://q7xk2mvp.example/o/r/tree/b8x2>\n\
                    作ったURL：https://q7xk2mvp.example/o/r/pull/3。\n";
        assert_eq!(
            made_urls(text),
            [
                "https://q7xk2mvp.example/o/r/pull/3",
                "https://q7xk2mvp.example/o/r/tree/b8x2",
            ]
        );
        assert!(made_urls("作った URL はありません").is_empty());
    }

    const ID: &str = "4c35b0a3-163a-48d9-824a-913de2903ac6";

    #[test]
    fn shell_commands_that_ask_an_agent_cli_for_work_are_found() {
        for (command, cli) in [
            ("claude -p 'PR #1 を見て'", Cli::Claude),
            (
                "env -u ANTHROPIC_API_KEY claude --model sonnet --print \"うわり\"",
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
        assert!(text.contains("terminal でターミナルを開き"), "{text}");
        assert!(text.contains("run_agents の jobs"), "{text}");
        assert!(text.contains("agent は claude"), "{text}");
    }

    #[test]
    fn only_a_split_into_two_or_more_conversations_runs() {
        use crate::wire::ToolCall;
        let call = |name: &str, args: Value| ToolCall {
            id: "q7xk2mvp".into(),
            name: name.into(),
            args,
        };
        let split = |message: &str| call(ASK_BOT, serde_json::json!({"message": message}));
        let lone = [
            call("read_artifact", serde_json::json!({"id": "z3k8w"})),
            split("吾輩は猫である"),
        ];
        assert_eq!(lone_split(&lone, "b7m2q"), Some(1));
        let own = [call(
            ASK_BOT,
            serde_json::json!({"bot_id": "b7m2q", "message": "名前はまだ無い"}),
        )];
        assert_eq!(lone_split(&own, "b7m2q"), Some(0));
        let two = [split("吾輩は猫である"), split("名前はまだ無い")];
        assert_eq!(lone_split(&two, "b7m2q"), None);
        let other = [call(
            ASK_BOT,
            serde_json::json!({"bot_id": "r4v9x", "message": "吾輩は猫である"}),
        )];
        assert_eq!(lone_split(&other, "b7m2q"), None);
        let follow = [call(
            ASK_BOT,
            serde_json::json!({"chat_id": "p2d6n", "message": "名前はまだ無い"}),
        )];
        assert_eq!(lone_split(&follow, "b7m2q"), None);
        assert!(LONE_SPLIT.contains("自分でツールを呼んで"));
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
            reads: Vec::new(),
        }
    }

    fn spec_of(shell: &Shell, run: &Run) -> Spec {
        spec(
            shell,
            run,
            &std::env::temp_dir().join("malakt-mahoz-agent-test"),
        )
        .unwrap()
        .0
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
                "agy --input-format stream-json --output-format stream-json --model sonnet"
                    .to_owned(),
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
                format!("agy --input-format stream-json --output-format stream-json --conversation {ID} --model sonnet"),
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
                let spec = spec_of(shell, &run(cli, false));
                assert!(spec.background, "{cli:?} {shell:?}");
                let has = |key: &str| spec.env.iter().any(|(k, _)| k == key);
                for (key, _) in CLAUDE_QUIET {
                    assert_eq!(has(key), cli == Cli::Claude, "{cli:?} {shell:?} {key}");
                }
                assert!(!has("CLAUDE_CODE_SKIP_PROMPT_HISTORY"));
                assert!(!spec.display.contains("--no-session-persistence"));
            }
        }
        let wsl = spec_of(&shells[3], &run(Cli::Claude, false));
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
        for shell in [bash(), Shell::Cmd] {
            let spec = spec_of(&shell, &run(Cli::Claude, false));
            let line = format!("claude -p --session-id {ID} --model sonnet");
            assert_eq!(spec.display, line);
            assert_eq!(spec.args.last(), Some(&line));
            assert_eq!(spec.stdin.as_deref(), Some("PR #12 を「レビュー」して"));
            assert_eq!(spec.env, quiet());
        }
        let agy = spec_of(&bash(), &run(Cli::Agy, false));
        assert_eq!(
            agy.args.last().map(String::as_str),
            Some("agy --input-format stream-json --output-format stream-json --model sonnet")
        );
        let line: Value = serde_json::from_str(agy.stdin.as_deref().unwrap()).unwrap();
        assert_eq!(
            line,
            serde_json::json!({"event": "user", "message": {"content": "PR #12 を「レビュー」して"}})
        );
        assert!(agy.stdin.unwrap().ends_with("}\n"));
        assert_eq!(agy.env, Vec::new());
        for cli in [Cli::Cursor, Cli::OpenCode] {
            let cmd = spec_of(&Shell::Cmd, &run(cli, false));
            assert_eq!(cmd.stdin.as_deref(), Some("PR #12 を「レビュー」して"));
            assert!(!cmd.args.last().unwrap().contains("PROMPT"), "{cmd:?}");
        }
    }

    #[test]
    fn a_long_prompt_stays_off_the_command_line_and_out_of_the_environment() {
        let prompt = "q7xk2mvp吾輩は猫である。".repeat(20_000);
        let dir = tempfile::tempdir().unwrap();
        let shells = [
            bash(),
            Shell::Cmd,
            Shell::PowerShell {
                program: "pwsh.exe".into(),
                legacy: false,
            },
            Shell::Wsl {
                distro: "y9fz3wqd".into(),
            },
        ];
        for shell in &shells {
            for cli in Cli::ALL {
                let mut long = run(cli, true);
                long.prompt = prompt.clone();
                let (spec, file) = spec(shell, &long, dir.path()).unwrap();
                let args: usize = spec.args.iter().map(String::len).sum();
                assert!(args < 2_000, "{cli:?} {shell:?} {args}");
                let env: usize = spec.env.iter().map(|(k, v)| k.len() + v.len()).sum();
                assert!(env < 2_000, "{cli:?} {shell:?} {env}");
                let carried = match &file {
                    Some(file) => std::fs::read_to_string(file.path()).unwrap(),
                    None => spec.stdin.clone().unwrap(),
                };
                assert!(carried.contains(&prompt), "{cli:?} {shell:?}");
                assert_eq!(carried, stdin_text(&long));
                let path = file.as_ref().map(|f| f.path().to_owned());
                drop(file);
                if let Some(path) = path {
                    assert!(!path.exists(), "{cli:?} {shell:?}");
                }
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_long_prompt_reaches_every_cli_through_stdin() {
        let prompt = "k3vn8rtc吾輩は猫である。".repeat(20_000);
        for cli in Cli::ALL {
            let dir = tempfile::tempdir().unwrap();
            let program = dir.path().join(cli.program());
            std::fs::write(&program, "#!/bin/sh\nwc -c\n").unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            let mut long = run(cli, true);
            long.program = program.display().to_string();
            long.prompt = prompt.clone();
            let spec = spec_of(&bash(), &long);
            let expected = spec.stdin.as_ref().unwrap().len();
            assert!(expected >= prompt.len());
            let (tx, rx) = std::sync::mpsc::channel();
            crate::shell::spawn(&spec, move |event| {
                let _ = tx.send(event);
            })
            .unwrap();
            let mut out = Vec::new();
            loop {
                match rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap() {
                    crate::shell::Event::Exit(code) => {
                        assert_eq!(code, Some(0), "{cli:?} {out:?}");
                        break;
                    }
                    crate::shell::Event::Stdout(line) => out.push(line),
                    crate::shell::Event::Stderr(_) => {}
                }
            }
            assert_eq!(
                out.last().map(|l| l.trim()),
                Some(expected.to_string().as_str()),
                "{cli:?}"
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_long_prompt_reaches_the_cli_from_powershell_and_cmd() {
        let prompt = "q7xk2mvp".repeat(20_000);
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("k3vn8rtc.cmd");
        std::fs::write(
            &program,
            "@echo off\r\npowershell -NoProfile -NonInteractive -Command \"[Console]::In.ReadToEnd().Length\"\r\n",
        )
        .unwrap();
        let shells = [
            Shell::PowerShell {
                program: "powershell.exe".into(),
                legacy: true,
            },
            Shell::Cmd,
        ];
        for shell in &shells {
            for cli in [Cli::Cursor, Cli::Agy] {
                let mut long = run(cli, true);
                long.program = program.display().to_string();
                long.prompt = prompt.clone();
                let (spec, _file) = spec(shell, &long, dir.path()).unwrap();
                let (tx, rx) = std::sync::mpsc::channel();
                crate::shell::spawn(&spec, move |event| {
                    let _ = tx.send(event);
                })
                .unwrap();
                let mut out = Vec::new();
                loop {
                    match rx.recv_timeout(std::time::Duration::from_secs(60)).unwrap() {
                        crate::shell::Event::Exit(code) => {
                            assert_eq!(code, Some(0), "{cli:?} {shell:?} {out:?}");
                            break;
                        }
                        crate::shell::Event::Stdout(line) => out.push(line),
                        crate::shell::Event::Stderr(line) => out.push(line),
                    }
                }
                let length: usize = out
                    .iter()
                    .rev()
                    .find_map(|line| line.trim().parse().ok())
                    .unwrap_or_else(|| panic!("{cli:?} {shell:?} {out:?}"));
                assert!(length >= prompt.len(), "{cli:?} {shell:?} {length}");
            }
        }
    }

    #[test]
    fn agy_says_when_another_agy_stopped_the_work() {
        let out = format!(
            "{{\"event\":\"result\",\"result\":{{\"conversation_id\":\"{ID}\",\"status\":\"INTERRUPTED\",\"response\":\"\"}}}}\n"
        );
        let agy = outcome(Cli::Agy, &out, &out);
        assert_eq!(agy.session.as_deref(), Some(ID));
        assert_eq!(
            agy.text,
            "Antigravity の作業が途中で止まりました。同じ会話をほかの agy で開くと、Antigravity はこちらの作業を止めます。"
        );
        let out = format!(
            "{{\"event\":\"result\",\"result\":{{\"conversation_id\":\"{ID}\",\"status\":\"CANCELED\",\"response\":\"名前は\"}}}}\n"
        );
        assert_eq!(
            outcome(Cli::Agy, &out, &out).text,
            "Antigravity の作業が CANCELED で終わりました。\n名前は"
        );
    }

    #[test]
    fn only_the_agy_result_event_ends_the_turn() {
        let result = format!(
            "{{\"event\":\"result\",\"result\":{{\"conversation_id\":\"{ID}\",\"status\":\"SUCCESS\",\"response\":\"まだ無い\"}}}}"
        );
        assert!(turn_ended(Cli::Agy, &result));
        let step = format!(
            "{{\"event\":\"step_update\",\"step_update\":{{\"conversation_id\":\"{ID}\"}}}}"
        );
        assert!(!turn_ended(Cli::Agy, &step));
        for cli in Cli::ALL.into_iter().filter(|c| *c != Cli::Agy) {
            assert!(!turn_ended(cli, &result), "{cli:?}");
        }
    }

    #[test]
    fn agy_reads_the_answer_from_the_result_event() {
        let out = format!(
            "{{\"event\":\"init\",\"conversation_id\":\"{ID}\",\"init\":{{}}}}\n\
             {{\"event\":\"step_update\",\"step_update\":{{\"conversation_id\":\"{ID}\",\"text_delta\":\"名前は\"}}}}\n\
             {{\"event\":\"result\",\"result\":{{\"conversation_id\":\"{ID}\",\"status\":\"SUCCESS\",\"response\":\"まだ無い\"}}}}\n"
        );
        let agy = outcome(Cli::Agy, &out, &out);
        assert_eq!(agy.session.as_deref(), Some(ID));
        assert_eq!(agy.text, "まだ無い");
    }

    #[test]
    fn powershell_and_wsl_read_the_prompt_from_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let (power, file) = spec(
            &Shell::PowerShell {
                program: "pwsh.exe".into(),
                legacy: false,
            },
            &run(Cli::Codex, false),
            dir.path(),
        )
        .unwrap();
        let file = file.unwrap();
        assert_eq!(power.stdin, None);
        assert_eq!(power.display, "codex exec --model sonnet -");
        assert!(file.path().starts_with(dir.path()));
        assert_eq!(
            std::fs::read_to_string(file.path()).unwrap(),
            "PR #12 を「レビュー」して"
        );
        assert!(power.env.contains(&(
            ENV_PROMPT_FILE.to_owned(),
            file.path().display().to_string()
        )));

        let (agy, _file) = spec(
            &Shell::PowerShell {
                program: "powershell.exe".into(),
                legacy: true,
            },
            &run(Cli::Agy, false),
            dir.path(),
        )
        .unwrap();
        assert_eq!(agy.stdin, None);
        assert!(!agy.env.iter().any(|(_, v)| v.contains("レビュー")));

        let wsl = Shell::Wsl {
            distro: "Ubuntu".into(),
        };
        let mut inside = run(Cli::Claude, false);
        inside.inner_dir = Some("/home/me/repo".into());
        let (spec, file) = spec(&wsl, &inside, dir.path()).unwrap();
        let file = file.unwrap();
        assert_eq!(
            spec.env[0].1,
            format!("cd \"$MALAKT_MAHOZ_DIR\" && claude -p --session-id {ID} --model sonnet < \"$MALAKT_MAHOZ_PROMPT_FILE\"")
        );
        assert!(spec
            .env
            .contains(&(ENV_DIR.to_owned(), "/home/me/repo".to_owned())));
        assert!(spec.env.contains(&(
            ENV_PROMPT_FILE.to_owned(),
            file.path().display().to_string()
        )));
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
                {"title": "続き", "prompt": "んと見", "session_id": id},
                {"title": "新しい", "prompt": "もな"},
            ],
        });
        let jobs = jobs(&args).unwrap();
        assert_eq!(jobs[0].session_id.as_deref(), Some(id.as_str()));
        assert_eq!(jobs[0].args()["session_id"], id.as_str());
        assert_eq!(jobs[1].session_id, None);
        assert!(jobs[1].args().get("session_id").is_none());
    }

    #[test]
    fn an_interactive_launch_gets_a_session_the_app_can_resume() {
        let claude = launch(&bash(), "claude --permission-mode auto").unwrap();
        let id = claude.session.clone().unwrap();
        assert_eq!(claude.cli, Cli::Claude);
        assert_eq!(
            claude.command,
            format!("claude --permission-mode auto --session-id {id}")
        );
        let moved = launch(&bash(), "cd /srv/q7xk2mvp && claude").unwrap();
        let id = moved.session.clone().unwrap();
        assert_eq!(
            moved.command,
            format!("cd /srv/q7xk2mvp && claude --session-id {id}")
        );
        let pi = launch(&bash(), "pi").unwrap();
        let id = pi.session.clone().unwrap();
        assert_eq!(
            pi.command,
            format!("pi --session \"$HOME/.malakt-mahoz/pi/{id}.jsonl\"")
        );
        let again = launch(&bash(), &format!("claude --resume {ID}")).unwrap();
        assert_eq!(again.session.as_deref(), Some(ID));
        assert_eq!(again.command, format!("claude --resume {ID}"));
        let last = launch(&bash(), "claude -c").unwrap();
        assert_eq!((last.session, last.command.as_str()), (None, "claude -c"));
        for (line, cli) in [
            ("codex --yolo", Cli::Codex),
            ("agent", Cli::Cursor),
            ("cursor-agent", Cli::Cursor),
            ("opencode", Cli::OpenCode),
            ("agy", Cli::Agy),
        ] {
            let found = launch(&bash(), line).unwrap();
            assert_eq!(
                (found.cli, found.session, found.command.as_str()),
                (cli, None, line)
            );
        }
        for line in [
            "claude -p q7xk2mvp",
            "codex exec q7xk2mvp",
            "ls",
            "echo claude",
        ] {
            assert_eq!(launch(&bash(), line), None, "{line}");
        }
    }

    #[test]
    fn the_folder_a_launch_line_moves_to_is_joined_to_the_reported_one() {
        assert_eq!(cd_before("claude"), None);
        assert_eq!(cd_before("cd w8rn && claude").as_deref(), Some("w8rn"));
        assert_eq!(
            cd_before("cd /d \"C:\\q7xk 2mvp\" && codex").as_deref(),
            Some("C:\\q7xk 2mvp")
        );
        assert_eq!(
            cd_before("Set-Location h3nd; agent").as_deref(),
            Some("h3nd")
        );
        assert_eq!(joined_dir("C:\\q7xk", "w8rn"), "C:\\q7xk\\w8rn");
        assert_eq!(joined_dir("/home/q7xk/", "w8rn"), "/home/q7xk/w8rn");
        assert_eq!(joined_dir("C:\\q7xk", "D:\\h3nd"), "D:\\h3nd");
        assert_eq!(joined_dir("/home/q7xk", "/srv/h3nd"), "/srv/h3nd");
    }

    #[test]
    fn the_session_is_read_from_the_resume_line_on_the_screen() {
        for (cli, screen) in [
            (Cli::Claude, format!("claude --resume {ID}")),
            (Cli::Codex, format!("codex resume {ID}")),
            (Cli::Cursor, format!("agent --resume={ID}")),
            (Cli::OpenCode, format!("opencode -s {ID}")),
            (Cli::Agy, format!("agy --conversation {ID}")),
        ] {
            let text = format!("q7xk2mvp\n  {screen}\n$ ");
            assert_eq!(session_hint(cli, &text).as_deref(), Some(ID), "{screen}");
        }
        assert_eq!(session_hint(Cli::Codex, "codex resume --last"), None);
    }

    #[test]
    fn the_session_and_the_answer_are_read_from_the_output() {
        let plain = outcome(Cli::Claude, "何だか\n", "何だか\n");
        assert_eq!(plain.session, None);
        assert_eq!(plain.text, "何だか\n");

        let all =
            format!("OpenAI Codex v0.172.0\nworkdir: /r\nsession id: {ID}\n--------\nある名前は\n");
        let codex = outcome(Cli::Codex, "ある名前は\n", &all);
        assert_eq!(codex.session.as_deref(), Some(ID));
        assert_eq!(codex.text, all);

        let out = format!(
            "{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"result\":\"ーニャー\",\"session_id\":\"{ID}\"}}\n"
        );
        let cursor = outcome(Cli::Cursor, &out, &out);
        assert_eq!(cursor.session.as_deref(), Some(ID));
        assert_eq!(cursor.text, "ーニャー");

        let out = format!(
            "{{\"conversation_id\":\"{ID}\",\"status\":\"SUCCESS\",\"response\":\"も思わなか\",\"num_turns\":1}}\n"
        );
        let agy = outcome(Cli::Agy, &out, &out);
        assert_eq!(agy.session.as_deref(), Some(ID));
        assert_eq!(agy.text, "も思わなか");

        let out = "{\"type\":\"step_start\",\"sessionID\":\"ses_dd58\",\"part\":{}}\n\
                   {\"type\":\"text\",\"sessionID\":\"ses_dd58\",\"part\":{\"type\":\"text\",\"text\":\"泣いていた\"}}\n";
        let opencode = outcome(Cli::OpenCode, out, out);
        assert_eq!(opencode.session.as_deref(), Some("ses_dd58"));
        assert_eq!(opencode.text, "泣いていた");

        let odd = outcome(Cli::Cursor, "boom\n", "boom\n");
        assert_eq!((odd.session, odd.text.as_str()), (None, "boom\n"));
        let bad = outcome(Cli::Codex, "", "session id: a;b\n");
        assert_eq!(bad.session, None);
    }
}
