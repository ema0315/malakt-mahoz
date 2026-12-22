use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Spec {
    pub program: String,
    pub args: Vec<String>,
    pub display: String,
    pub mark: String,
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
    pub stdin: Option<String>,
    pub keep_stdin: bool,
    pub background: bool,
    pub tells_start: bool,
}

impl Spec {
    pub fn shell(command: &str) -> Self {
        Shell::standard().spec(command)
    }

    pub fn direct(program: &str, args: Vec<String>) -> Self {
        let display = std::iter::once(program)
            .chain(args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ");
        Self {
            program: program.into(),
            args,
            display,
            ..Default::default()
        }
    }
}

const WSL_BACKGROUND: &str =
    "renice -n 10 -p $$ >/dev/null 2>&1\nionice -c 2 -n 7 -p $$ >/dev/null 2>&1\n";

const ENV_COMMAND: &str = "MALAKT_MAHOZ_COMMAND";

pub const WSL_STARTED: &str = "malakt-mahoz:wsl-started";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shell {
    PowerShell { program: String, legacy: bool },
    Cmd,
    Wsl { distro: String },
    Unix { program: String },
}

impl Shell {
    pub fn standard() -> Self {
        static STANDARD: std::sync::OnceLock<Shell> = std::sync::OnceLock::new();
        STANDARD
            .get_or_init(|| Self::standard_for(cfg!(windows), malakt_term::env_path::has))
            .clone()
    }

    fn standard_for(windows: bool, has: impl Fn(&str) -> bool) -> Self {
        if windows {
            if has("pwsh.exe") {
                Self::PowerShell {
                    program: "pwsh.exe".into(),
                    legacy: false,
                }
            } else {
                Self::PowerShell {
                    program: "powershell.exe".into(),
                    legacy: true,
                }
            }
        } else if has("bash") {
            Self::Unix {
                program: "bash".into(),
            }
        } else {
            Self::Unix {
                program: "sh".into(),
            }
        }
    }

    pub fn of_profile(profile: &malakt_term::Profile) -> Self {
        if profile.kind == malakt_term::profile::Kind::Wsl {
            return Self::Wsl {
                distro: profile.name.clone(),
            };
        }
        let stem = std::path::Path::new(&profile.program.replace('\\', "/"))
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        match stem.as_str() {
            "pwsh" => Self::PowerShell {
                program: profile.program.clone(),
                legacy: false,
            },
            "powershell" => Self::PowerShell {
                program: profile.program.clone(),
                legacy: true,
            },
            "cmd" => Self::Cmd,
            _ => Self::Unix {
                program: profile.program.clone(),
            },
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::PowerShell { legacy: false, .. } => "PowerShell 7".into(),
            Self::PowerShell { legacy: true, .. } => "Windows PowerShell 5.1".into(),
            Self::Cmd => "コマンドプロンプト（cmd.exe）".into(),
            Self::Wsl { distro } => format!("WSL の {distro}"),
            Self::Unix { program } => unix_name(program),
        }
    }

    pub fn program_spec(&self, program: &str, args: &[&str]) -> Spec {
        let Self::Wsl { distro } = self else {
            return Spec::direct(program, args.iter().map(|a| (*a).to_owned()).collect());
        };
        let command = std::iter::once(program)
            .chain(args.iter().copied())
            .collect::<Vec<_>>()
            .join(" ");
        Spec {
            program: "wsl.exe".into(),
            args: [
                "-d",
                distro,
                "--",
                "sh",
                "-c",
                &format!("echo {WSL_STARTED}; exec \"${{SHELL:-bash}}\" -lic \"${ENV_COMMAND}\""),
            ]
            .iter()
            .map(|a| (*a).to_owned())
            .collect(),
            display: command.clone(),
            mark: self.mark().into(),
            env: vec![(ENV_COMMAND.to_owned(), command)],
            tells_start: true,
            ..Default::default()
        }
    }

    pub fn background_spec(&self, command: &str) -> Spec {
        let mut spec = self.spec(command);
        spec.background = true;
        if let (Self::Wsl { .. }, Some(stdin)) = (self, spec.stdin.as_mut()) {
            stdin.insert_str(0, WSL_BACKGROUND);
        }
        spec
    }

    pub fn profile_id(&self) -> String {
        match self {
            Self::PowerShell { legacy: false, .. } => "pwsh".into(),
            Self::PowerShell { legacy: true, .. } => "powershell".into(),
            Self::Cmd => "cmd".into(),
            Self::Wsl { distro } => format!("wsl:{distro}"),
            Self::Unix { program } => unix_name(program),
        }
    }

    pub fn name(&self) -> String {
        match self {
            Self::PowerShell { legacy: false, .. } => "PowerShell".into(),
            Self::PowerShell { legacy: true, .. } => "Windows PowerShell".into(),
            Self::Cmd => "cmd".into(),
            Self::Wsl { distro } => distro.clone(),
            Self::Unix { program } => unix_name(program),
        }
    }

    pub fn prompt(&self, dir: &str) -> String {
        match self {
            Self::PowerShell { .. } => format!("PS {dir}>"),
            Self::Cmd => format!("{dir}>"),
            Self::Wsl { .. } | Self::Unix { .. } => format!("{dir} $"),
        }
    }

    pub fn guide(&self) -> String {
        match self {
            Self::PowerShell { legacy: false, .. } => {
                "PowerShell の書き方で書いてください。bash や cmd の書き方は使えません。".into()
            }
            Self::PowerShell { legacy: true, .. } => {
                "PowerShell の書き方で書いてください。bash や cmd の書き方は使えません。\
                 `&&` と `||` も使えないので、コマンドは `;` でつなぎ、前のコマンドの成功で分けるときは \
                 `if ($?) { ... }` を使ってください。"
                    .into()
            }
            Self::Cmd => "cmd の書き方で書いてください。コマンドは `&` や `&&` でつなぎ、`;` ではつなげません。\
                 sh や PowerShell の書き方は使えません。"
                .into(),
            Self::Wsl { .. } => "Linux の中のログインシェルです。bash の書き方で書いてください。\
                 PowerShell や cmd の書き方は使えません。Windows のファイルは /mnt/c/... で指します。"
                .into(),
            Self::Unix { program } => {
                let name = unix_name(program);
                match name.as_str() {
                    "bash" | "zsh" => format!(
                        "{name} の書き方で書いてください。PowerShell や cmd の書き方は使えません。"
                    ),
                    "sh" | "dash" => "POSIX の sh の書き方で書いてください。bash だけの書き方\
                         （`[[ ]]`、配列など）と、PowerShell や cmd の書き方は使えません。"
                        .into(),
                    _ => format!(
                        "{name} の書き方で書いてください。bash と書き方が違うところに気をつけてください。\
                         PowerShell や cmd の書き方は使えません。"
                    ),
                }
            }
        }
    }

    pub fn mark(&self) -> &'static str {
        match self {
            Self::PowerShell { .. } => "PS>",
            Self::Cmd => ">",
            Self::Wsl { .. } | Self::Unix { .. } => "$",
        }
    }

    pub fn is_wsl(&self) -> bool {
        matches!(self, Self::Wsl { .. })
    }

    pub fn spec(&self, command: &str) -> Spec {
        let (program, args, env, stdin) = match self {
            Self::PowerShell { program, .. } => {
                let args = [
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-OutputFormat",
                    "Text",
                    "-EncodedCommand",
                ]
                .iter()
                .map(|a| (*a).to_owned())
                .chain(std::iter::once(encode_powershell(&powershell_script(
                    command,
                ))))
                .collect();
                (program.clone(), args, Vec::new(), None)
            }
            Self::Cmd => (
                "cmd".to_owned(),
                vec!["/C".to_owned(), command.to_owned()],
                Vec::new(),
                None,
            ),
            Self::Wsl { distro } => (
                "wsl.exe".to_owned(),
                ["-d", distro, "--", "sh"]
                    .iter()
                    .map(|a| (*a).to_owned())
                    .collect(),
                vec![(ENV_COMMAND.to_owned(), command.to_owned())],
                Some(format!(
                    "echo {WSL_STARTED}\nexec \"${{SHELL:-bash}}\" -lic \"${ENV_COMMAND}\"\n"
                )),
            ),
            Self::Unix { program } => (
                program.clone(),
                vec!["-c".to_owned(), command.to_owned()],
                Vec::new(),
                None,
            ),
        };
        Spec {
            program,
            args,
            display: command.into(),
            mark: self.mark().into(),
            env,
            stdin,
            tells_start: self.is_wsl(),
            ..Default::default()
        }
    }
}

fn unix_name(program: &str) -> String {
    std::path::Path::new(program)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| program.to_owned())
}

fn powershell_script(command: &str) -> String {
    format!(
        "$ProgressPreference = 'SilentlyContinue'\n\
         try {{ $OutputEncoding = [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false }} catch {{ }}\n\
         {command}\n\
         if (-not $?) {{ if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}; exit 1 }}\n"
    )
}

fn encode_powershell(script: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub trait Follow {
    fn line(&mut self, line: &str) -> bool;
    fn shown(&self) -> &str;
    fn done(&self) -> bool;
    fn take_writes(&mut self) -> Vec<String> {
        Vec::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Stdout(String),
    Stderr(String),
    Exit(Option<i32>),
}

#[derive(Debug, Clone, Default)]
pub struct Handle {
    run: Arc<std::sync::Mutex<Run>>,
    done: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    input: Arc<std::sync::Mutex<Option<std::sync::mpsc::Sender<String>>>>,
}

#[derive(Debug, Default)]
struct Run {
    tree: Option<Tree>,
    wsl_job: Option<WslJob>,
}

const ENV_WSL_JOB: &str = "MALAKT_MAHOZ_JOB";
const ENV_WSL_END_JOB: &str = "MALAKT_MAHOZ_END_JOB";

const WSL_END_JOB: &str = r#"t="MALAKT_MAHOZ_JOB=$MALAKT_MAHOZ_END_JOB"
p=
for d in /proc/[0-9]*; do
  if tr '\0' '\n' < "$d/environ" 2>/dev/null | grep -qxF -- "$t"; then p="$p ${d#/proc/}"; fi
done
[ -n "$p" ] || exit 0
kill -TERM $p 2>/dev/null
n=0
while [ $n -lt 30 ]; do
  left=
  for q in $p; do kill -0 "$q" 2>/dev/null && left="$left $q"; done
  [ -n "$left" ] || exit 0
  sleep 0.1
  n=$((n + 1))
done
kill -KILL $left 2>/dev/null
exit 0
"#;

static WSL_ENDING: std::sync::Mutex<usize> = std::sync::Mutex::new(0);
static WSL_ENDED: std::sync::Condvar = std::sync::Condvar::new();

pub const WSL_ENDING_WAIT: std::time::Duration = std::time::Duration::from_secs(7);
pub const WSL_END_WAIT: std::time::Duration = std::time::Duration::from_secs(5);
pub const WSL_EXIT_WAIT: std::time::Duration = std::time::Duration::from_secs(1);

pub fn wait_for_wsl_ends(timeout: std::time::Duration) -> bool {
    let ending = WSL_ENDING.lock().unwrap_or_else(|e| e.into_inner());
    let (ending, _) = WSL_ENDED
        .wait_timeout_while(ending, timeout, |left| *left > 0)
        .unwrap_or_else(|e| e.into_inner());
    *ending == 0
}

static WSL_LIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static WSL_STARTS: std::sync::Mutex<Vec<std::time::Instant>> = std::sync::Mutex::new(Vec::new());

pub const WSL_RECENT: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WslLoad {
    pub live: usize,
    pub recent: usize,
}

pub fn wsl_load() -> WslLoad {
    let now = std::time::Instant::now();
    let starts = WSL_STARTS.lock().unwrap_or_else(|e| e.into_inner());
    WslLoad {
        live: WSL_LIVE.load(Ordering::SeqCst),
        recent: starts
            .iter()
            .filter(|at| now.duration_since(**at) < WSL_RECENT)
            .count(),
    }
}

#[derive(Debug)]
struct WslSession;

impl WslSession {
    fn open() -> Self {
        let now = std::time::Instant::now();
        let mut starts = WSL_STARTS.lock().unwrap_or_else(|e| e.into_inner());
        starts.retain(|at| now.duration_since(*at) < WSL_RECENT);
        starts.push(now);
        WSL_LIVE.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for WslSession {
    fn drop(&mut self) {
        WSL_LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

const WSL_REFUSAL: &str = "Wsl/Service/";

pub const WSL_RETRY_WAITS: [std::time::Duration; 4] = [
    std::time::Duration::from_secs(1),
    std::time::Duration::from_secs(2),
    std::time::Duration::from_secs(4),
    std::time::Duration::from_secs(8),
];

fn wsl_refused<'a>(code: Option<i32>, mut lines: impl Iterator<Item = &'a str>) -> bool {
    code != Some(0) && lines.any(|line| line.replace('\0', "").contains(WSL_REFUSAL))
}

fn image_count(csv: &str, image: &str) -> usize {
    let head = format!("\"{}\"", image.to_ascii_lowercase());
    csv.lines()
        .filter(|line| line.trim().to_ascii_lowercase().starts_with(&head))
        .count()
}

fn running(image: &str) -> Option<usize> {
    if !cfg!(windows) {
        return None;
    }
    let mut command = Command::new("tasklist");
    command.args(["/FO", "CSV", "/NH", "/FI", &format!("IMAGENAME eq {image}")]);
    hide_window(&mut command, false);
    let output = command.stdin(Stdio::null()).output().ok()?;
    Some(image_count(&String::from_utf8_lossy(&output.stdout), image))
}

const WSL_REFUSAL_NOTE: &str = "WSL が新しい実行を受け付けませんでした。";

pub fn wsl_refusal_note_in(text: &str) -> Option<&str> {
    text.lines()
        .map(str::trim)
        .find(|line| line.starts_with(WSL_REFUSAL_NOTE))
}

pub fn wsl_refusal_note(tries: usize, load: WslLoad, system: Option<(usize, usize)>) -> String {
    let mut note = format!(
        "{WSL_REFUSAL_NOTE}{tries} 回試しました。\
         Windows と WSL の間の同時接続が多いと起き、減ると戻ります。\
         このアプリが動かしている WSL の実行は {} 個、直近 1 分に起こしたのは {} 個です。",
        load.live, load.recent
    );
    if let Some((wsl, host)) = system {
        note.push_str(&format!(
            "Windows 全体では wsl.exe が {wsl} 個、wslhost.exe が {host} 個です。"
        ));
    }
    note
}

fn refusal_note(tries: usize) -> String {
    wsl_refusal_note(
        tries,
        wsl_load(),
        running("wsl.exe").zip(running("wslhost.exe")),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WslJob {
    program: String,
    args: Vec<String>,
    tag: String,
}

impl WslJob {
    fn of(spec: &Spec) -> Option<Self> {
        let name = std::path::Path::new(&spec.program.replace('\\', "/"))
            .file_name()?
            .to_string_lossy()
            .to_ascii_lowercase();
        if name != "wsl.exe" && name != "wsl" {
            return None;
        }
        let end = spec.args.iter().position(|a| a == "--")?;
        let mut args = spec.args[..end].to_vec();
        args.extend(["--".to_owned(), "sh".to_owned()]);
        Some(Self {
            program: spec.program.clone(),
            args,
            tag: malakt_core::new_id(),
        })
    }

    fn tagged(&self, spec: &Spec) -> Spec {
        let mut spec = spec.clone();
        spec.env.push((ENV_WSL_JOB.to_owned(), self.tag.clone()));
        spec
    }

    fn end_spec(&self) -> Spec {
        Spec {
            program: self.program.clone(),
            args: self.args.clone(),
            display: String::new(),
            env: vec![(ENV_WSL_END_JOB.to_owned(), self.tag.clone())],
            stdin: Some(WSL_END_JOB.to_owned()),
            ..Default::default()
        }
    }

    fn end(&self) -> std::io::Result<std::process::ExitStatus> {
        let spec = self.end_spec();
        let mut command = command(&spec);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_window(&mut command, false);
        let mut child = command.spawn()?;
        let _session = WslSession::open();
        if let (Some(mut pipe), Some(script)) = (child.stdin.take(), spec.stdin.as_deref()) {
            pipe.write_all(script.as_bytes())?;
        }
        child.wait()
    }

    fn end_within(&self, wait: std::time::Duration) -> std::io::Result<()> {
        let (tx, rx) = std::sync::mpsc::channel();
        let job = self.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job.end());
        });
        match rx.recv_timeout(wait) {
            Ok(ended) => ended.map(|_| ()),
            Err(_) => Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("{} 秒待っても終わりませんでした", wait.as_secs()),
            )),
        }
    }
}

fn force(pid: u32) -> std::io::Result<()> {
    let mut killer = if cfg!(windows) {
        let mut c = Command::new("taskkill");
        c.args(["/PID", &pid.to_string(), "/T", "/F"]);
        c
    } else {
        let mut c = Command::new("kill");
        c.args(["-KILL", "--", &format!("-{pid}")]);
        c
    };
    hide_window(&mut killer, false);
    killer
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|_| ())
}

#[derive(Debug, Clone)]
struct Tree {
    pid: u32,
    #[cfg(windows)]
    job: Option<crate::job::Job>,
}

impl Tree {
    fn end(&self) -> std::io::Result<()> {
        #[cfg(windows)]
        if let Some(job) = &self.job {
            return job.end(self.pid);
        }
        force(self.pid)
    }
}

#[cfg(windows)]
fn launch(
    command: &mut Command,
    background: bool,
    wsl: bool,
) -> std::io::Result<(std::process::Child, Tree)> {
    use std::os::windows::process::CommandExt;
    if wsl {
        hide_window(command, background);
        let child = command.spawn()?;
        let pid = child.id();
        return Ok((child, Tree { pid, job: None }));
    }
    command.creation_flags(window_flags(background) | crate::job::CREATE_SUSPENDED);
    let mut child = command.spawn()?;
    let job = crate::job::Job::holding(&child)
        .inspect_err(|error| eprintln!("子のプロセスをまとめられませんでした: {error}"))
        .ok();
    if let Err(error) = crate::job::resume(&child) {
        child.kill()?;
        child.wait()?;
        return Err(error);
    }
    let pid = child.id();
    Ok((child, Tree { pid, job }))
}

#[cfg(not(windows))]
fn launch(
    command: &mut Command,
    _background: bool,
    _wsl: bool,
) -> std::io::Result<(std::process::Child, Tree)> {
    let child = command.spawn()?;
    let pid = child.id();
    Ok((child, Tree { pid }))
}

impl Handle {
    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }

    fn runs(&self, tree: Tree, wsl_job: Option<WslJob>) {
        let mut run = self.run.lock().unwrap_or_else(|e| e.into_inner());
        run.tree = Some(tree);
        run.wsl_job = wsl_job;
    }

    fn ended(&self) {
        let mut run = self.run.lock().unwrap_or_else(|e| e.into_inner());
        run.tree = None;
        run.wsl_job = None;
        *self.input.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn is_running(&self, pid: u32) -> bool {
        let run = self.run.lock().unwrap_or_else(|e| e.into_inner());
        run.tree.as_ref().is_some_and(|tree| tree.pid == pid)
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    pub fn write_line(&self, line: &str) -> std::io::Result<()> {
        let input = self.input.lock().unwrap_or_else(|e| e.into_inner());
        let Some(input) = input.as_ref() else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "標準入力を開いていません",
            ));
        };
        input.send(format!("{line}\n")).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::BrokenPipe, "標準入力が閉じています")
        })
    }

    fn keep_input(&self, mut pipe: std::process::ChildStdin, first: Option<String>) {
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        *self.input.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        std::thread::spawn(move || {
            for text in first.into_iter().chain(rx) {
                if pipe
                    .write_all(text.as_bytes())
                    .and_then(|()| pipe.flush())
                    .is_err()
                {
                    return;
                }
            }
        });
    }

    pub fn kill(&self) -> std::io::Result<()> {
        if self.is_done() {
            return Ok(());
        }
        self.stopped.store(true, Ordering::SeqCst);
        let (tree, job) = {
            let run = self.run.lock().unwrap_or_else(|e| e.into_inner());
            (run.tree.clone(), run.wsl_job.clone())
        };
        let Some(tree) = tree else {
            return Ok(());
        };
        let Some(job) = job else {
            return tree.end();
        };
        *WSL_ENDING.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        let handle = self.clone();
        std::thread::spawn(move || {
            if let Err(error) = job.end_within(WSL_END_WAIT) {
                eprintln!("WSL の中で動いていたプロセスを止められませんでした: {error}");
            }
            let until = std::time::Instant::now() + WSL_EXIT_WAIT;
            while handle.is_running(tree.pid) && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            if handle.is_running(tree.pid) {
                if let Err(error) = tree.end() {
                    eprintln!("wsl.exe を強制終了できませんでした: {error}");
                }
            }
            *WSL_ENDING.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
            WSL_ENDED.notify_all();
        });
        Ok(())
    }
}

#[cfg(windows)]
fn window_flags(background: bool) -> u32 {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    if background {
        CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
    } else {
        CREATE_NO_WINDOW
    }
}

#[cfg(windows)]
fn hide_window(command: &mut Command, background: bool) {
    use std::os::windows::process::CommandExt;
    command.creation_flags(window_flags(background));
}

#[cfg(not(windows))]
fn hide_window(_: &mut Command, _: bool) {}

#[cfg(windows)]
fn lower_io(child: &std::process::Child) {
    use std::os::windows::io::AsRawHandle;
    const PROCESS_IO_PRIORITY: u32 = 33;
    const IO_PRIORITY_LOW: u32 = 1;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtSetInformationProcess(
            process: *mut std::ffi::c_void,
            class: u32,
            info: *const std::ffi::c_void,
            len: u32,
        ) -> i32;
    }
    let low = IO_PRIORITY_LOW;
    let _ = unsafe {
        NtSetInformationProcess(
            child.as_raw_handle(),
            PROCESS_IO_PRIORITY,
            (&raw const low).cast(),
            4,
        )
    };
}

#[cfg(not(windows))]
fn lower_io(_: &std::process::Child) {}

#[cfg(unix)]
fn lower_self() {
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
    }
    #[cfg(target_os = "linux")]
    unsafe {
        const IOPRIO_WHO_PROCESS: libc::c_long = 1;
        const IOPRIO_BEST_EFFORT_LOWEST: libc::c_long = (2 << 13) | 7;
        libc::syscall(
            libc::SYS_ioprio_set,
            IOPRIO_WHO_PROCESS,
            0 as libc::c_long,
            IOPRIO_BEST_EFFORT_LOWEST,
        );
    }
    #[cfg(target_os = "macos")]
    unsafe {
        const IOPOL_TYPE_DISK: libc::c_int = 0;
        const IOPOL_SCOPE_PROCESS: libc::c_int = 0;
        const IOPOL_UTILITY: libc::c_int = 4;
        unsafe extern "C" {
            fn setiopolicy_np(
                iotype: libc::c_int,
                scope: libc::c_int,
                policy: libc::c_int,
            ) -> libc::c_int;
        }
        setiopolicy_np(IOPOL_TYPE_DISK, IOPOL_SCOPE_PROCESS, IOPOL_UTILITY);
    }
}

#[cfg(windows)]
fn oem_code_page() -> u32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        safe fn GetOEMCP() -> u32;
    }
    GetOEMCP()
}

#[cfg(not(windows))]
fn oem_code_page() -> u32 {
    65001
}

fn decode(line: &[u8], code_page: u32) -> String {
    if let Ok(text) = std::str::from_utf8(line) {
        return text.to_owned();
    }
    let label = match code_page {
        932 => "shift_jis".to_owned(),
        936 => "gbk".to_owned(),
        949 => "euc-kr".to_owned(),
        950 => "big5".to_owned(),
        874 | 1250..=1258 => format!("windows-{code_page}"),
        866 => "ibm866".to_owned(),
        _ => return String::from_utf8_lossy(line).into_owned(),
    };
    match encoding_rs::Encoding::for_label(label.as_bytes()) {
        Some(encoding) => encoding.decode(line).0.into_owned(),
        None => String::from_utf8_lossy(line).into_owned(),
    }
}

fn pump(reader: impl Read, mut emit: impl FnMut(String)) {
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                let text = decode(&line, oem_code_page());
                emit(text.trim_end_matches(['\n', '\r']).to_owned());
            }
        }
    }
}

fn find_program(
    name: &str,
    dirs: &[PathBuf],
    exts: &[String],
    exists: impl Fn(&std::path::Path) -> bool,
) -> Option<PathBuf> {
    if name.contains(['/', '\\']) {
        return None;
    }
    let has_ext = std::path::Path::new(name).extension().is_some();
    dirs.iter().find_map(|dir| {
        if has_ext && exists(&dir.join(name)) {
            return Some(dir.join(name));
        }
        exts.iter()
            .map(|ext| dir.join(format!("{name}{ext}")))
            .find(|path| exists(path))
    })
}

fn program_path(program: &str, path: Option<&std::ffi::OsStr>) -> PathBuf {
    if !cfg!(windows) {
        return program.into();
    }
    let dirs: Vec<PathBuf> = path
        .map(|path| std::env::split_paths(path).collect())
        .unwrap_or_default();
    find_program(program, &dirs, &path_exts(), |path| path.is_file())
        .unwrap_or_else(|| program.into())
}

fn path_exts() -> Vec<String> {
    std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
        .split(';')
        .filter(|ext| !ext.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn installed(program: &str) -> bool {
    let Some(path) = malakt_term::env_path::fresh().or_else(|| std::env::var_os("PATH")) else {
        return false;
    };
    let dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    let exts = if cfg!(windows) {
        path_exts()
    } else {
        vec![String::new()]
    };
    find_program(program, &dirs, &exts, |path| path.is_file()).is_some()
}

fn add_args(command: &mut Command, spec: &Spec) {
    #[cfg(windows)]
    if let [flag, line] = spec.args.as_slice() {
        if spec.program == "cmd" && flag == "/C" {
            use std::os::windows::process::CommandExt;
            command.raw_arg(format!("/S /C \"{line}\""));
            return;
        }
    }
    command.args(&spec.args);
}

fn wslenv(spec: &Spec) -> Option<String> {
    let program = spec.program.to_ascii_lowercase();
    if spec.env.is_empty() || !(program == "wsl.exe" || program == "wsl") {
        return None;
    }
    let mut names: Vec<String> = std::env::var("WSLENV")
        .ok()
        .filter(|v| !v.is_empty())
        .into_iter()
        .collect();
    for (name, value) in &spec.env {
        let is_path = std::path::Path::new(value).is_absolute() && !value.contains('\n');
        let text = name == ENV_COMMAND;
        names.push(if is_path && !text {
            format!("{name}/p")
        } else {
            name.clone()
        });
    }
    Some(names.join(":"))
}

fn command(spec: &Spec) -> Command {
    let fresh = malakt_term::env_path::fresh();
    let path = fresh.clone().or_else(|| std::env::var_os("PATH"));
    let mut command = Command::new(program_path(&spec.program, path.as_deref()));
    add_args(&mut command, spec);
    if let Some(fresh) = fresh {
        command.env("PATH", fresh);
    }
    if let Some(wslenv) = wslenv(spec) {
        command.env("WSLENV", wslenv);
        command.env("WSL_UTF8", "1");
    }
    command.envs(spec.env.iter().map(|(k, v)| (k, v)));
    if let Some(cwd) = &spec.cwd {
        command.current_dir(cwd);
    }
    command
}

type Sink = Arc<dyn Fn(Event) + Send + Sync>;

fn start(spec: &Spec, handle: &Handle, sink: Sink) -> std::io::Result<()> {
    let wsl_job = WslJob::of(spec);
    let tagged = wsl_job.as_ref().map(|job| job.tagged(spec));
    let spec = tagged.as_ref().unwrap_or(spec);
    let mut command = command(spec);
    command
        .stdin(if spec.stdin.is_some() || spec.keep_stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
        if spec.background {
            unsafe {
                command.pre_exec(|| {
                    lower_self();
                    Ok(())
                });
            }
        }
    }
    let (mut child, tree) = launch(&mut command, spec.background, wsl_job.is_some())?;
    let session = wsl_job.is_some().then(WslSession::open);
    if spec.background {
        lower_io(&child);
    }
    match (spec.keep_stdin, spec.stdin.clone(), child.stdin.take()) {
        (true, first, Some(pipe)) => handle.keep_input(pipe, first.map(|text| format!("{text}\n"))),
        (false, Some(text), Some(mut pipe)) => {
            std::thread::spawn(move || {
                let _ = pipe.write_all(text.as_bytes());
            });
        }
        _ => {}
    }
    handle.runs(tree, wsl_job);
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let handle = handle.clone();
    std::thread::spawn(move || {
        let out = stdout.map(|pipe| {
            let sink = sink.clone();
            std::thread::spawn(move || pump(pipe, |line| sink(Event::Stdout(line))))
        });
        if let Some(pipe) = stderr {
            pump(pipe, |line| sink(Event::Stderr(line)));
        }
        if let Some(out) = out {
            let _ = out.join();
        }
        let code = child.wait().ok().and_then(|status| status.code());
        handle.ended();
        drop(session);
        sink(Event::Exit(code));
    });
    Ok(())
}

struct Gate {
    spec: Spec,
    handle: Handle,
    on_event: Sink,
    waits: Vec<std::time::Duration>,
    state: std::sync::Mutex<Held>,
}

#[derive(Default)]
struct Held {
    open: bool,
    events: Vec<Event>,
    tries: usize,
}

impl Gate {
    fn sink(self: &Arc<Self>) -> Sink {
        let gate = self.clone();
        Arc::new(move |event| gate.take(event))
    }

    fn finish(&self, held: &mut Held, exit: Event) {
        for event in held.events.drain(..) {
            (self.on_event)(event);
        }
        self.handle.done.store(true, Ordering::SeqCst);
        (self.on_event)(exit);
    }

    fn take(self: &Arc<Self>, event: Event) {
        let mut held = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if held.open {
            if matches!(event, Event::Exit(_)) {
                self.handle.done.store(true, Ordering::SeqCst);
            }
            (self.on_event)(event);
            return;
        }
        match event {
            Event::Stdout(line) if line.trim() == WSL_STARTED => {
                held.open = true;
                for event in held.events.drain(..) {
                    (self.on_event)(event);
                }
            }
            Event::Exit(code) => {
                let refused = wsl_refused(
                    code,
                    held.events.iter().filter_map(|event| match event {
                        Event::Stdout(line) | Event::Stderr(line) => Some(line.as_str()),
                        Event::Exit(_) => None,
                    }),
                );
                let wait = self.waits.get(held.tries).copied();
                match wait.filter(|_| refused && !self.handle.is_stopped()) {
                    Some(wait) => {
                        held.tries += 1;
                        held.events.clear();
                        let gate = self.clone();
                        std::thread::spawn(move || gate.again(wait));
                    }
                    None => {
                        if refused {
                            let note = refusal_note(held.tries + 1);
                            held.events.push(Event::Stderr(note));
                        }
                        self.finish(&mut held, Event::Exit(code));
                    }
                }
            }
            event => held.events.push(event),
        }
    }

    fn again(self: Arc<Self>, wait: std::time::Duration) {
        let until = std::time::Instant::now() + wait;
        while !self.handle.is_stopped() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(20).min(wait));
        }
        let mut failed = None;
        if !self.handle.is_stopped() {
            match start(&self.spec, &self.handle, self.sink()) {
                Ok(()) => {
                    if self.handle.is_stopped() {
                        let _ = self.handle.kill();
                    }
                    return;
                }
                Err(error) => failed = Some(error),
            }
        }
        let mut held = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(error) = failed {
            held.events
                .push(Event::Stderr(format!("起動できませんでした: {error}")));
        }
        self.finish(&mut held, Event::Exit(None));
    }
}

pub fn spawn(
    spec: &Spec,
    on_event: impl Fn(Event) + Send + Sync + 'static,
) -> std::io::Result<Handle> {
    spawn_retrying(spec, on_event, &WSL_RETRY_WAITS)
}

fn spawn_retrying(
    spec: &Spec,
    on_event: impl Fn(Event) + Send + Sync + 'static,
    waits: &[std::time::Duration],
) -> std::io::Result<Handle> {
    let handle = Handle::default();
    let on_event: Sink = Arc::new(on_event);
    let sink: Sink = if spec.tells_start {
        Arc::new(Gate {
            spec: spec.clone(),
            handle: handle.clone(),
            on_event,
            waits: waits.to_vec(),
            state: std::sync::Mutex::default(),
        })
        .sink()
    } else {
        let done = handle.done.clone();
        Arc::new(move |event| {
            if matches!(event, Event::Exit(_)) {
                done.store(true, Ordering::SeqCst);
            }
            on_event(event);
        })
    };
    start(spec, &handle, sink)?;
    Ok(handle)
}

pub const SAID_KEPT: usize = 20;
pub const ENDED_WAIT: std::time::Duration = std::time::Duration::from_secs(2);
pub const NOT_FOUND_CODE: i32 = 127;

fn ended_within(
    child: &mut std::process::Child,
    wait: std::time::Duration,
) -> Option<std::process::ExitStatus> {
    let until = std::time::Instant::now() + wait;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if std::time::Instant::now() < until => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => return None,
        }
    }
}

fn ended_text(said: &[String], read: &[String]) -> String {
    said.iter()
        .chain(read)
        .map(|line| line.replace('\0', ""))
        .map(|line| line.trim().to_owned())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

struct Ended {
    kind: std::io::ErrorKind,
    text: String,
    refused: bool,
}

pub fn converse(
    spec: &Spec,
    lines: &[String],
    until: impl Fn(&[String]) -> bool,
    timeout: std::time::Duration,
) -> std::io::Result<Vec<String>> {
    converse_retrying(spec, lines, until, timeout, &WSL_RETRY_WAITS)
}

fn converse_retrying(
    spec: &Spec,
    lines: &[String],
    until: impl Fn(&[String]) -> bool,
    timeout: std::time::Duration,
    waits: &[std::time::Duration],
) -> std::io::Result<Vec<String>> {
    let mut tries = 0;
    loop {
        let ended = match converse_once(spec, lines, &until, timeout)? {
            Ok(read) => return Ok(read),
            Err(ended) => ended,
        };
        if !ended.refused {
            return Err(std::io::Error::new(ended.kind, ended.text));
        }
        match waits.get(tries) {
            Some(wait) => std::thread::sleep(*wait),
            None => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::ConnectionRefused,
                    format!("{}\n{}", ended.text, refusal_note(tries + 1)),
                ))
            }
        }
        tries += 1;
    }
}

fn converse_once(
    spec: &Spec,
    lines: &[String],
    until: &dyn Fn(&[String]) -> bool,
    timeout: std::time::Duration,
) -> std::io::Result<Result<Vec<String>, Ended>> {
    let wsl_job = WslJob::of(spec);
    let tagged = wsl_job.as_ref().map(|job| job.tagged(spec));
    let tells_start = spec.tells_start;
    let spec = tagged.as_ref().unwrap_or(spec);
    let mut command = command(spec);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let (mut child, tree) = launch(&mut command, true, wsl_job.is_some())?;
    let _session = wsl_job.is_some().then(WslSession::open);
    let handle = Handle::default();
    handle.runs(tree, wsl_job);
    let said = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let said_done = child.stderr.take().map(|err| {
        let said = said.clone();
        let (done, said_done) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            pump(err, |line| {
                let mut said = said.lock().unwrap_or_else(|e| e.into_inner());
                said.push(line);
                if said.len() > SAID_KEPT {
                    said.remove(0);
                }
            });
            drop(done);
        });
        said_done
    });
    let mut stdin = child.stdin.take();
    if let Some(pipe) = stdin.as_mut() {
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        if pipe
            .write_all(text.as_bytes())
            .and_then(|()| pipe.flush())
            .is_err()
        {
            stdin = None;
        }
    }
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || pump(out, |line| drop(tx.send(line))));
    }
    let deadline = std::time::Instant::now() + timeout;
    let mut read = Vec::new();
    let mut early = Vec::new();
    let mut started = !tells_start;
    let ended = loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match rx.recv_timeout(left) {
            Ok(line) if !started => {
                if line.trim() == WSL_STARTED {
                    started = true;
                } else {
                    early.push(line);
                }
            }
            Ok(line) => {
                read.push(line);
                if until(&read) {
                    break None;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                break Some(std::io::ErrorKind::TimedOut)
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                break Some(std::io::ErrorKind::UnexpectedEof)
            }
        }
    };
    drop(stdin);
    let status = match ended_within(&mut child, ENDED_WAIT) {
        Some(status) => status,
        None => {
            handle.kill()?;
            child.wait()?
        }
    };
    handle.ended();
    handle.done.store(true, Ordering::SeqCst);
    let Some(kind) = ended else {
        return Ok(Ok(read));
    };
    let eof = kind == std::io::ErrorKind::UnexpectedEof;
    let code = status.code();
    if let Some(said_done) = said_done {
        let _ = said_done.recv_timeout(ENDED_WAIT);
    }
    let said = said.lock().unwrap_or_else(|e| e.into_inner()).clone();
    early.extend(read);
    let text = ended_text(&said, &early);
    let refused = eof && !started && wsl_refused(code, text.lines());
    let kind = if eof && code == Some(NOT_FOUND_CODE) {
        std::io::ErrorKind::NotFound
    } else {
        kind
    };
    Ok(Err(Ended {
        kind,
        text,
        refused,
    }))
}

pub const PACED_MAX: usize = 2048;
pub const PACED_EVERY: std::time::Duration = std::time::Duration::from_millis(16);

pub fn spawn_paced(
    spec: &Spec,
    mut on_batch: impl FnMut(Vec<Event>) -> bool + Send + 'static,
) -> std::io::Result<Handle> {
    let (tx, rx) = std::sync::mpsc::sync_channel::<Event>(PACED_MAX);
    let handle = spawn(spec, move |event| {
        let _ = tx.send(event);
    })?;
    std::thread::spawn(move || {
        let mut last: Option<std::time::Instant> = None;
        while let Ok(first) = rx.recv() {
            if let Some(wait) = last.and_then(|at| PACED_EVERY.checked_sub(at.elapsed())) {
                std::thread::sleep(wait);
            }
            let mut batch = vec![first];
            while batch.len() < PACED_MAX {
                match rx.try_recv() {
                    Ok(event) => batch.push(event),
                    Err(_) => break,
                }
            }
            let exited = batch.iter().any(|event| matches!(event, Event::Exit(_)));
            if !on_batch(batch) || exited {
                return;
            }
            last = Some(std::time::Instant::now());
        }
    });
    Ok(handle)
}

pub fn run(spec: &Spec) -> std::io::Result<(Option<i32>, String, String)> {
    let (tx, rx) = std::sync::mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    spawn(spec, move |event| {
        let _ = tx.lock().map(|tx| tx.send(event));
    })?;
    let (mut stdout, mut all) = (String::new(), String::new());
    loop {
        match rx.recv() {
            Ok(Event::Stdout(line)) => {
                stdout.push_str(&line);
                stdout.push('\n');
                all.push_str(&line);
                all.push('\n');
            }
            Ok(Event::Stderr(line)) => {
                all.push_str(&line);
                all.push('\n');
            }
            Ok(Event::Exit(code)) => return Ok((code, stdout, all)),
            Err(_) => {
                return Err(std::io::Error::other(
                    "コマンドの終わりを受け取れませんでした",
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(
        id: &str,
        name: &str,
        kind: malakt_term::profile::Kind,
        program: &str,
    ) -> malakt_term::Profile {
        malakt_term::Profile {
            id: id.into(),
            name: name.into(),
            kind,
            program: program.into(),
            args: Vec::new(),
        }
    }

    #[cfg(unix)]
    #[test]
    fn paced_output_waits_for_the_receiver() {
        use std::time::{Duration, Instant};
        let (tx, rx) = std::sync::mpsc::sync_channel::<(Instant, Vec<Event>)>(0);
        let handle = spawn_paced(&Spec::shell("yes q7xk2mvp"), move |batch| {
            tx.send((Instant::now(), batch)).is_ok()
        })
        .unwrap();
        let mut got = Vec::new();
        for _ in 0..8 {
            got.push(rx.recv_timeout(Duration::from_secs(10)).unwrap());
            std::thread::sleep(Duration::from_millis(40));
        }
        assert!(!handle.is_done());
        for (_, batch) in &got {
            assert!(
                !batch.is_empty() && batch.len() <= PACED_MAX,
                "{}",
                batch.len()
            );
            assert!(batch.iter().all(|e| *e == Event::Stdout("q7xk2mvp".into())));
        }
        for pair in got.windows(2) {
            assert!(
                pair[1].0 - pair[0].0 >= PACED_EVERY,
                "{:?}",
                pair[1].0 - pair[0].0
            );
        }
        handle.kill().unwrap();
        let exited = std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(10)).ok())
            .take(1000)
            .any(|(_, batch)| batch.iter().any(|e| matches!(e, Event::Exit(_))));
        assert!(exited);
        assert!(handle.is_done());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn background_commands_run_at_a_lower_priority() {
        let check =
            "nice; sh -c nice; cut -d' ' -f19 /proc/self/stat; ionice -p $$ 2>/dev/null || true";
        let lower = Shell::Unix {
            program: "sh".into(),
        }
        .background_spec(check);
        assert!(lower.background);
        let (code, out, all) = run(&lower).unwrap();
        assert_eq!(code, Some(0), "{all}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(&lines[..3], ["10", "10", "10"], "{out}");
        if let Some(io) = lines.get(3) {
            assert_eq!(*io, "best-effort: prio 7", "{out}");
        }
        let normal = Shell::Unix {
            program: "sh".into(),
        }
        .spec("nice");
        assert!(!normal.background);
        assert_eq!(run(&normal).unwrap().1.trim(), "0");
    }

    #[test]
    fn the_standard_shell_is_powershell_on_windows_and_bash_elsewhere() {
        let pwsh = Shell::standard_for(true, |name| name == "pwsh.exe");
        assert_eq!(pwsh.label(), "PowerShell 7");
        let legacy = Shell::standard_for(true, |_| false);
        assert_eq!(legacy.label(), "Windows PowerShell 5.1");
        assert!(legacy.guide().contains("`&&`"));
        assert_eq!(
            Shell::standard_for(false, |name| name == "bash").label(),
            "bash"
        );
        assert_eq!(Shell::standard_for(false, |_| false).label(), "sh");
    }

    #[test]
    fn a_terminal_tab_maps_to_the_same_shell() {
        use malakt_term::profile::Kind;
        let wsl = Shell::of_profile(&profile("wsl:Ubuntu", "Ubuntu", Kind::Wsl, "wsl.exe"));
        assert_eq!(
            wsl,
            Shell::Wsl {
                distro: "Ubuntu".into()
            }
        );
        assert_eq!(wsl.label(), "WSL の Ubuntu");
        assert!(wsl.guide().contains("bash の書き方"));
        assert_eq!(
            Shell::of_profile(&profile("pwsh", "PowerShell", Kind::Shell, "pwsh.exe")).label(),
            "PowerShell 7"
        );
        assert_eq!(
            Shell::of_profile(&profile(
                "powershell",
                "Windows PowerShell",
                Kind::Shell,
                r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"
            ))
            .label(),
            "Windows PowerShell 5.1"
        );
        assert_eq!(
            Shell::of_profile(&profile(
                "cmd",
                "コマンドプロンプト",
                Kind::Shell,
                "cmd.exe"
            )),
            Shell::Cmd
        );
        let zsh = Shell::of_profile(&profile("zsh", "zsh", Kind::Shell, "/bin/zsh"));
        assert_eq!(zsh.label(), "zsh");
        assert_eq!(zsh.mark(), "$");
        let fish = Shell::of_profile(&profile("fish", "fish", Kind::Shell, "/usr/bin/fish"));
        assert!(fish.guide().contains("bash と書き方が違う"));
    }

    #[test]
    fn each_shell_is_started_in_its_own_way() {
        let pwsh = Shell::PowerShell {
            program: "pwsh.exe".into(),
            legacy: false,
        }
        .spec("echo \"a b\"");
        assert_eq!(pwsh.program, "pwsh.exe");
        assert_eq!(pwsh.display, "echo \"a b\"");
        assert_eq!(&pwsh.args[pwsh.args.len() - 2], "-EncodedCommand");
        assert!(pwsh.args.contains(&"-NoProfile".to_owned()));

        let cmd = Shell::Cmd.spec("echo a& echo b");
        assert_eq!(
            (cmd.program.as_str(), cmd.args.as_slice()),
            ("cmd", &["/C".to_owned(), "echo a& echo b".to_owned()][..])
        );

        let wsl = Shell::Wsl {
            distro: "Ubuntu".into(),
        }
        .spec("ls 'a b' | wc -l");
        assert_eq!(wsl.program, "wsl.exe");
        assert_eq!(wsl.args, ["-d", "Ubuntu", "--", "sh"]);
        assert_eq!(
            wsl.env,
            [(ENV_COMMAND.to_owned(), "ls 'a b' | wc -l".to_owned())]
        );
        assert_eq!(
            wsl.stdin.as_deref(),
            Some(
                "echo malakt-mahoz:wsl-started\nexec \"${SHELL:-bash}\" -lic \"$MALAKT_MAHOZ_COMMAND\"\n"
            )
        );
        assert!(wsl.tells_start);
        assert!(!Shell::Cmd.spec("x").tells_start);
        assert_eq!(wslenv(&Shell::Cmd.spec("x")), None);

        let codex = Shell::Wsl {
            distro: "Ubuntu".into(),
        }
        .program_spec("codex", &["app-server"]);
        assert_eq!(codex.program, "wsl.exe");
        assert_eq!(
            codex.args,
            [
                "-d",
                "Ubuntu",
                "--",
                "sh",
                "-c",
                "echo malakt-mahoz:wsl-started; exec \"${SHELL:-bash}\" -lic \"$MALAKT_MAHOZ_COMMAND\""
            ]
        );
        assert!(codex.tells_start);
        assert_eq!(
            codex.env,
            [(ENV_COMMAND.to_owned(), "codex app-server".to_owned())]
        );
        assert_eq!(codex.stdin, None);
        let native = Shell::PowerShell {
            program: "pwsh".into(),
            legacy: false,
        }
        .program_spec("codex", &["app-server"]);
        assert_eq!(
            (native.program.as_str(), native.args.as_slice()),
            ("codex", &["app-server".to_owned()][..])
        );

        let bash = Shell::Unix {
            program: "bash".into(),
        }
        .spec("echo $HOME");
        assert_eq!(bash.args, ["-c", "echo $HOME"]);
    }

    #[test]
    fn powershell_scripts_are_encoded_as_utf16_base64() {
        assert_eq!(encode_powershell("dir"), "ZABpAHIA");
        assert_eq!(encode_powershell("a"), "YQA=");
        assert_eq!(encode_powershell("ab"), "YQBiAA==");
        assert_eq!(encode_powershell(""), "");
        let script = powershell_script("gh pr list");
        assert!(script.contains("\ngh pr list\n"));
        assert!(script.contains("exit $LASTEXITCODE"));
    }

    #[test]
    fn a_program_is_found_with_the_extensions_of_the_path() {
        let dirs = [PathBuf::from("a"), PathBuf::from("b")];
        let exts = [".EXE".to_owned(), ".CMD".to_owned()];
        let found = |name: &str, files: &[&str]| {
            let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
            find_program(name, &dirs, &exts, |path| files.iter().any(|f| f == path))
        };
        assert_eq!(
            found("gh", &["b/gh.CMD"]),
            Some(PathBuf::from("b").join("gh.CMD"))
        );
        assert_eq!(
            found("gh", &["a/gh.CMD", "b/gh.EXE"]),
            Some(PathBuf::from("a").join("gh.CMD"))
        );
        assert_eq!(
            found("gh.exe", &["b/gh.exe"]),
            Some(PathBuf::from("b").join("gh.exe"))
        );
        assert_eq!(found("gh", &[]), None);
        assert_eq!(found("./gh", &["a/gh.EXE"]), None);
    }

    #[test]
    fn an_installed_program_is_found_on_the_path() {
        let probe = if cfg!(windows) { "cmd" } else { "sh" };
        assert!(installed(probe));
        assert!(!installed("q7xk2mvp-y9fz3wqd"));
    }
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn collect(spec: &Spec) -> (Handle, mpsc::Receiver<Event>) {
        let (tx, rx) = mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        let handle = spawn(spec, move |event| {
            let _ = tx.lock().unwrap().send(event);
        })
        .unwrap();
        (handle, rx)
    }

    fn wait_exit(rx: &mpsc::Receiver<Event>) -> (Vec<Event>, Option<i32>) {
        let mut events = Vec::new();
        loop {
            match rx
                .recv_timeout(Duration::from_secs(120))
                .expect("ったばかり")
            {
                Event::Exit(code) => return (events, code),
                other => events.push(other),
            }
        }
    }

    #[test]
    fn output_and_exit_code_are_delivered() {
        let command = if cfg!(windows) {
            "echo out; [Console]::Error.WriteLine('err'); exit 3"
        } else {
            "echo out; echo err >&2; exit 3"
        };
        let (_, rx) = collect(&Spec::shell(command));
        let (events, code) = wait_exit(&rx);
        assert_eq!(code, Some(3));
        assert!(events.contains(&Event::Stdout("out".into())));
        assert!(events
            .iter()
            .any(|e| matches!(e, Event::Stderr(s) if s.trim() == "err")));
    }

    #[test]
    fn a_running_command_can_be_killed_with_its_children() {
        let command = if cfg!(windows) {
            "ping -n 60 127.0.0.1"
        } else {
            "sleep 60 & sleep 60"
        };
        let started = Instant::now();
        let (handle, rx) = collect(&Spec::shell(command));
        std::thread::sleep(Duration::from_millis(300));
        handle.kill().unwrap();
        let (_, code) = wait_exit(&rx);
        assert!(started.elapsed() < Duration::from_secs(20));
        assert_ne!(code, Some(0));
        handle.kill().unwrap();
    }

    #[test]
    fn a_stop_ends_what_a_finished_command_left_running() {
        let spec = if cfg!(windows) {
            Shell::Cmd.spec("start /b ping -n 60 127.0.0.1")
        } else {
            Spec::shell("echo q7xk2mvp; sleep 60 &")
        };
        let (handle, rx) = collect(&spec);
        let first = rx.recv_timeout(Duration::from_secs(120)).unwrap();
        assert!(matches!(first, Event::Stdout(_)), "{first:?}");
        std::thread::sleep(Duration::from_millis(300));
        assert!(!handle.is_done());
        let stopped = Instant::now();
        handle.kill().unwrap();
        wait_exit(&rx);
        assert!(stopped.elapsed() < Duration::from_secs(20));
        assert!(handle.is_done());
    }

    #[cfg(windows)]
    #[test]
    fn a_stop_leaves_an_app_that_the_command_opened_and_let_go() {
        let open = "powershell -NoProfile -Command \"(Start-Process charmap -WindowStyle Hidden -PassThru).Id\"";
        let (handle, rx) = collect(&Shell::Cmd.spec(&format!("{open} & ping -n 60 127.0.0.1")));
        let mut lines = std::iter::from_fn(|| rx.recv_timeout(Duration::from_secs(120)).ok());
        let app: u32 = lines
            .find_map(|event| match event {
                Event::Stdout(line) => line.trim().parse().ok(),
                _ => None,
            })
            .unwrap();
        assert!(
            lines.any(|event| matches!(event, Event::Stdout(line) if line.contains("127.0.0.1")))
        );
        let stopped = Instant::now();
        handle.kill().unwrap();
        let (_, code) = wait_exit(&rx);
        assert!(stopped.elapsed() < Duration::from_secs(20));
        assert_ne!(code, Some(0));
        let list = Command::new("tasklist")
            .args(["/NH", "/FI", &format!("PID eq {app}")])
            .output()
            .unwrap();
        let list = String::from_utf8_lossy(&list.stdout).into_owned();
        assert!(list.contains("charmap.exe"), "{list}");
        force(app).unwrap();
    }

    #[test]
    fn a_program_left_open_by_a_command_keeps_running_after_the_command_ends() {
        let dir = tempfile::tempdir().unwrap();
        let note = dir.path().join("q7xk2mvp");
        let command = if cfg!(windows) {
            format!(
                "Start-Process -WindowStyle Hidden cmd '/c ping -n 3 127.0.0.1 >NUL & echo q7xk2mvp>\"{}\"'",
                note.display()
            )
        } else {
            format!(
                "(sleep 2; echo q7xk2mvp > '{}') >/dev/null 2>&1 &",
                note.display()
            )
        };
        let (handle, rx) = collect(&Spec::shell(&command));
        let (events, code) = wait_exit(&rx);
        assert_eq!(code, Some(0), "{events:?}");
        handle.kill().unwrap();
        let until = Instant::now() + Duration::from_secs(120);
        while !std::fs::read_to_string(&note).is_ok_and(|text| text.trim() == "q7xk2mvp") {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    #[ignore]
    fn stress_a_stop_at_any_moment_ends_the_whole_command() {
        let git_bash = "C:\\Program Files\\Git\\bin\\bash.exe";
        let runs: Vec<_> = (0..40u64)
            .map(|n| {
                let spec = match n % 4 {
                    0 => Spec::direct(
                        git_bash,
                        vec!["-c".into(), "sleep 40 & sleep 40; echo q7xk2mvp".into()],
                    ),
                    _ => Spec::shell("ping -n 40 127.0.0.1"),
                };
                std::thread::spawn(move || {
                    let (handle, rx) = collect(&spec);
                    std::thread::sleep(Duration::from_millis(n * 100));
                    let stopped = Instant::now();
                    handle.kill().unwrap();
                    let asked = stopped.elapsed();
                    let (_, code) = wait_exit(&rx);
                    (n, spec.program, asked, stopped.elapsed(), code)
                })
            })
            .collect();
        let ended: Vec<_> = runs.into_iter().map(|run| run.join().unwrap()).collect();
        for run in &ended {
            println!("{run:?}");
        }
        let late = ended.iter().filter(|run| run.3 > Duration::from_secs(15));
        assert_eq!(late.count(), 0);
    }

    #[test]
    fn a_wsl_run_carries_a_job_tag_that_its_stop_ends_inside_the_distribution() {
        let spec = Shell::Wsl {
            distro: "q7xk2mvp".into(),
        }
        .spec("echo q7xk2mvp");
        let job = WslJob::of(&spec).unwrap();
        let tagged = job.tagged(&spec);
        assert!(tagged
            .env
            .contains(&(ENV_WSL_JOB.to_owned(), job.tag.clone())));
        assert!(wslenv(&tagged)
            .unwrap()
            .split(':')
            .any(|name| name == ENV_WSL_JOB));
        let end = job.end_spec();
        assert_eq!(end.program, "wsl.exe");
        assert_eq!(end.args, ["-d", "q7xk2mvp", "--", "sh"]);
        assert_eq!(end.env, [(ENV_WSL_END_JOB.to_owned(), job.tag.clone())]);
        assert_eq!(end.stdin.as_deref(), Some(WSL_END_JOB));
        let codex = Shell::Wsl {
            distro: "q7xk2mvp".into(),
        }
        .program_spec("codex", &["app-server"]);
        assert_eq!(
            WslJob::of(&codex).unwrap().args,
            ["-d", "q7xk2mvp", "--", "sh"]
        );
        assert_ne!(WslJob::of(&codex).unwrap().tag, job.tag);
        assert_eq!(WslJob::of(&Spec::shell("echo q7xk2mvp")), None);
    }

    #[test]
    fn a_refusal_note_tells_the_tries_and_how_many_wsl_runs_there_are() {
        let load = WslLoad { live: 2, recent: 5 };
        let note = wsl_refusal_note(3, load, None);
        assert!(note.starts_with("WSL が新しい実行を受け付けませんでした。3 回試しました。"));
        assert!(note.ends_with(
            "このアプリが動かしている WSL の実行は 2 個、直近 1 分に起こしたのは 5 個です。"
        ));
        assert!(wsl_refusal_note(3, load, Some((7, 9)))
            .ends_with("Windows 全体では wsl.exe が 7 個、wslhost.exe が 9 個です。"));
        assert_eq!(
            wsl_refusal_note_in(&format!("猫である\n{note}\n")),
            Some(note.as_str())
        );
        assert_eq!(wsl_refusal_note_in("猫である"), None);
        let listed = "\"wsl.exe\",\"4205\",\"Console\",\"1\",\"9,580 K\"\r\n\"WSL.EXE\",\"6361\",\"Console\",\"1\",\"9,584 K\"\r\n";
        assert_eq!(image_count(listed, "wsl.exe"), 2);
        assert_eq!(image_count(listed, "wslhost.exe"), 0);
    }

    #[cfg(target_os = "linux")]
    mod wsl_job {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        const LEAVE_BEHIND: &str = "setsid sleep 600 </dev/null >/dev/null 2>&1 & echo $!; wait";

        const FAKE_WSL: &str = r#"#!/bin/sh
if [ -n "$MALAKT_MAHOZ_END_JOB" ]; then
  echo "end $$" >> "$0.log"
else
  echo "run $$" >> "$0.log"
  left=$(cat "$0.refuse" 2>/dev/null || echo 0)
  if [ "$left" -gt 0 ]; then
    echo $((left - 1)) > "$0.refuse"
    echo "猫である"
    echo "Error code: Wsl/Service/q7xk2mvp"
    exit 255
  fi
fi
while [ "$1" != -- ]; do shift; done
shift
exec "$@"
"#;

        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

        fn one() -> std::sync::MutexGuard<'static, ()> {
            ONE.lock().unwrap_or_else(|e| e.into_inner())
        }

        fn ubuntu() -> Shell {
            Shell::Wsl {
                distro: "q7xk2mvp".into(),
            }
        }

        fn fake_wsl(dir: &std::path::Path, mut spec: Spec) -> Spec {
            let program = dir.join("wsl.exe");
            if !program.exists() {
                std::fs::write(&program, FAKE_WSL).unwrap();
                std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
            spec.program = program.display().to_string();
            spec
        }

        fn refuses(dir: &std::path::Path, times: usize) {
            std::fs::write(dir.join("wsl.exe.refuse"), times.to_string()).unwrap();
        }

        fn started(dir: &std::path::Path, kind: &str) -> Vec<String> {
            std::fs::read_to_string(dir.join("wsl.exe.log"))
                .unwrap_or_default()
                .lines()
                .filter_map(|line| line.strip_prefix(kind)?.strip_prefix(' '))
                .map(str::to_owned)
                .collect()
        }

        fn alive(pid: &str) -> bool {
            std::path::Path::new(&format!("/proc/{pid}")).exists()
                && !std::fs::read_to_string(format!("/proc/{pid}/stat"))
                    .unwrap_or_default()
                    .contains(") Z ")
        }

        fn ends(pid: &str) -> bool {
            let until = Instant::now() + Duration::from_secs(15);
            while alive(pid) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(50));
            }
            !alive(pid)
        }

        fn nothing_is_left(dir: &std::path::Path) {
            assert!(wait_for_wsl_ends(Duration::from_secs(30)));
            for pid in started(dir, "run").iter().chain(&started(dir, "end")) {
                assert!(ends(pid), "吾輩は猫である {pid}");
            }
            assert_eq!(wsl_load().live, 0);
        }

        fn collect_soon(spec: &Spec, waits: &[Duration]) -> (Handle, mpsc::Receiver<Event>) {
            let (tx, rx) = mpsc::channel();
            let tx = std::sync::Mutex::new(tx);
            let handle = spawn_retrying(
                spec,
                move |event| {
                    let _ = tx.lock().map(|tx| tx.send(event));
                },
                waits,
            )
            .unwrap();
            (handle, rx)
        }

        fn said(events: &[Event], text: &str) -> bool {
            events.iter().any(|event| match event {
                Event::Stdout(line) | Event::Stderr(line) => line.contains(text),
                Event::Exit(_) => false,
            })
        }

        const SOON: Duration = Duration::from_millis(10);

        #[test]
        fn stopping_a_wsl_run_ends_what_it_started_in_another_session() {
            let _one = one();
            let dir = tempfile::tempdir().unwrap();
            let (handle, rx) = collect(&fake_wsl(dir.path(), ubuntu().spec(LEAVE_BEHIND)));
            let pid = loop {
                match rx.recv_timeout(Duration::from_secs(30)).unwrap() {
                    Event::Stdout(line) if !line.trim().is_empty() => break line.trim().to_owned(),
                    _ => {}
                }
            };
            assert!(alive(&pid));
            assert_eq!(wsl_load().live, 1);
            let wsl_pid: u32 = started(dir.path(), "run")[0].parse().unwrap();
            assert!(handle.is_running(wsl_pid));
            handle.kill().unwrap();
            assert!(wait_for_wsl_ends(Duration::from_secs(30)));
            assert!(!alive(&pid), "猫である {pid}");
            let (events, _) = wait_exit(&rx);
            assert!(!said(&events, WSL_STARTED));
            assert!(handle.is_done());
            assert!(!handle.is_running(wsl_pid));
            assert_eq!(started(dir.path(), "run").len(), 1);
            assert_eq!(started(dir.path(), "end").len(), 1);
            nothing_is_left(dir.path());
        }

        #[test]
        fn a_wsl_conversation_ends_what_it_started_once_it_has_its_answer() {
            let _one = one();
            let dir = tempfile::tempdir().unwrap();
            let words: Vec<&str> = LEAVE_BEHIND.split(' ').collect();
            let lines = converse(
                &fake_wsl(dir.path(), ubuntu().program_spec(words[0], &words[1..])),
                &[],
                |read| read.iter().any(|l| !l.trim().is_empty()),
                Duration::from_secs(30),
            )
            .unwrap();
            let pid = lines.iter().find(|l| !l.trim().is_empty()).unwrap().trim();
            assert!(ends(pid), "名前はまだ無い {pid}");
            assert_eq!(started(dir.path(), "end").len(), 1);
            nothing_is_left(dir.path());
        }

        #[test]
        fn a_wsl_conversation_that_ends_when_its_input_closes_starts_one_session() {
            let _one = one();
            let dir = tempfile::tempdir().unwrap();
            let spec = fake_wsl(
                dir.path(),
                ubuntu().program_spec("sh", &["-c", "'read a; echo \"w8dz $a\"; cat >/dev/null'"]),
            );
            for round in 1..=3 {
                let lines = converse(
                    &spec,
                    &["y9fz3wqd".to_owned()],
                    |read| !read.is_empty(),
                    Duration::from_secs(30),
                )
                .unwrap();
                assert_eq!(lines, ["w8dz y9fz3wqd"]);
                assert_eq!(started(dir.path(), "run").len(), round);
                assert_eq!(started(dir.path(), "end").len(), 0);
                nothing_is_left(dir.path());
            }
        }

        #[test]
        fn a_wsl_conversation_tells_a_missing_program_from_one_that_ended_and_keeps_what_it_said() {
            let _one = one();
            let dir = tempfile::tempdir().unwrap();
            let talk = |program: &str, args: &[&str]| {
                converse(
                    &fake_wsl(dir.path(), ubuntu().program_spec(program, args)),
                    &["y9fz3wqd".to_owned()],
                    |_| false,
                    Duration::from_secs(30),
                )
                .unwrap_err()
            };
            let missing = talk("malakt-mahoz-q7xk2mvp", &[]);
            assert_eq!(missing.kind(), std::io::ErrorKind::NotFound);
            assert!(
                missing.to_string().contains("malakt-mahoz-q7xk2mvp"),
                "{missing}"
            );
            let ended = talk("sh", &["-c", "'read a; echo \"w8dz $a\" >&2; exit 3'"]);
            assert_eq!(ended.kind(), std::io::ErrorKind::UnexpectedEof);
            assert!(ended.to_string().contains("w8dz y9fz3wqd"), "{ended}");
            assert!(!ended.to_string().contains(WSL_STARTED), "{ended}");
            assert_eq!(started(dir.path(), "run").len(), 2);
            nothing_is_left(dir.path());
        }

        #[test]
        fn a_refused_wsl_run_is_started_again_and_only_the_run_is_told() {
            let _one = one();
            let dir = tempfile::tempdir().unwrap();
            refuses(dir.path(), 2);
            let spec = fake_wsl(dir.path(), ubuntu().spec("echo w8dz"));
            let (handle, rx) = collect_soon(&spec, &[SOON; 4]);
            let (events, code) = wait_exit(&rx);
            assert_eq!(code, Some(0));
            assert!(events.contains(&Event::Stdout("w8dz".into())));
            assert!(!said(&events, "Wsl/Service"));
            assert!(!said(&events, "猫である"));
            assert!(handle.is_done());
            assert_eq!(started(dir.path(), "run").len(), 3);
            nothing_is_left(dir.path());
        }

        #[test]
        fn a_wsl_that_keeps_refusing_tells_what_it_said_and_how_many_runs_there_are() {
            let _one = one();
            let dir = tempfile::tempdir().unwrap();
            refuses(dir.path(), 9);
            let spec = fake_wsl(dir.path(), ubuntu().spec("echo w8dz"));
            let (handle, rx) = collect_soon(&spec, &[SOON; 2]);
            let (events, code) = wait_exit(&rx);
            assert_eq!(code, Some(255));
            assert!(events.contains(&Event::Stdout("Error code: Wsl/Service/q7xk2mvp".into())));
            assert!(!events.contains(&Event::Stdout("w8dz".into())));
            let note = wsl_refusal_note(3, WslLoad { live: 0, recent: 0 }, None);
            let head = note.split('。').next().unwrap();
            assert!(said(&events, head), "{events:?}");
            assert!(said(&events, "3 回試しました"), "{events:?}");
            assert!(said(&events, "WSL の実行は 0 個"), "{events:?}");
            assert!(handle.is_done());
            assert_eq!(started(dir.path(), "run").len(), 3);
            nothing_is_left(dir.path());
        }

        #[test]
        fn a_wsl_run_that_started_is_not_started_again() {
            let _one = one();
            let dir = tempfile::tempdir().unwrap();
            let spec = fake_wsl(
                dir.path(),
                ubuntu().spec("echo Wsl/Service/q7xk2mvp; exit 3"),
            );
            let (_, rx) = collect_soon(&spec, &[SOON; 4]);
            let (events, code) = wait_exit(&rx);
            assert_eq!(code, Some(3));
            assert!(events.contains(&Event::Stdout("Wsl/Service/q7xk2mvp".into())));
            assert!(!said(&events, "回試しました"));
            assert_eq!(started(dir.path(), "run").len(), 1);
            nothing_is_left(dir.path());
        }

        #[test]
        fn stopping_while_a_refused_wsl_run_waits_ends_it_without_another_start() {
            let _one = one();
            let dir = tempfile::tempdir().unwrap();
            refuses(dir.path(), 9);
            let spec = fake_wsl(dir.path(), ubuntu().spec("echo w8dz"));
            let (handle, rx) = collect_soon(&spec, &[Duration::from_secs(600)]);
            let run = loop {
                match started(dir.path(), "run").first() {
                    Some(pid) => break pid.clone(),
                    None => std::thread::sleep(Duration::from_millis(20)),
                }
            };
            assert!(ends(&run));
            std::thread::sleep(Duration::from_millis(300));
            assert!(!handle.is_done());
            handle.kill().unwrap();
            let (_, code) = wait_exit(&rx);
            assert_eq!(code, None);
            assert!(handle.is_done());
            assert_eq!(started(dir.path(), "run").len(), 1);
            nothing_is_left(dir.path());
        }

        #[test]
        fn a_refused_wsl_conversation_is_started_again() {
            let _one = one();
            let dir = tempfile::tempdir().unwrap();
            let spec = fake_wsl(
                dir.path(),
                ubuntu().program_spec("sh", &["-c", "'read a; echo \"w8dz $a\"; cat >/dev/null'"]),
            );
            let talk = |waits: &[Duration]| {
                converse_retrying(
                    &spec,
                    &["y9fz3wqd".to_owned()],
                    |read| !read.is_empty(),
                    Duration::from_secs(30),
                    waits,
                )
            };
            refuses(dir.path(), 1);
            assert_eq!(talk(&[SOON; 4]).unwrap(), ["w8dz y9fz3wqd"]);
            assert_eq!(started(dir.path(), "run").len(), 2);
            refuses(dir.path(), 9);
            let refused = talk(&[SOON]).unwrap_err();
            assert_eq!(refused.kind(), std::io::ErrorKind::ConnectionRefused);
            assert!(
                refused.to_string().contains("Wsl/Service/q7xk2mvp"),
                "{refused}"
            );
            assert!(refused.to_string().contains("2 回試しました"), "{refused}");
            assert_eq!(started(dir.path(), "run").len(), 4);
            nothing_is_left(dir.path());
        }

        #[test]
        fn wsl_runs_that_end_by_themselves_leave_no_session() {
            let _one = one();
            let dir = tempfile::tempdir().unwrap();
            let before = wsl_load().recent;
            for _ in 0..5 {
                let (code, out, _) =
                    run(&fake_wsl(dir.path(), ubuntu().spec("echo w8dz"))).unwrap();
                assert_eq!((code, out.trim()), (Some(0), "w8dz"));
            }
            assert_eq!(started(dir.path(), "run").len(), 5);
            assert_eq!(started(dir.path(), "end").len(), 0);
            assert!(wsl_load().recent >= before.min(1) + 4);
            nothing_is_left(dir.path());
        }
    }

    #[test]
    fn a_missing_program_fails_to_start() {
        let spec = Spec::direct("malakt-mahoz-no-such-program", vec!["a".into()]);
        assert_eq!(spec.display, "malakt-mahoz-no-such-program a");
        let error = spawn(&spec, |_| {}).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn output_in_the_windows_code_page_is_readable() {
        assert_eq!(decode("泣いていた".as_bytes(), 932), "泣いていた");
        let sjis = [0x8b, 0x83, 0x82, 0xa2, 0x82, 0xc4, 0x82, 0xa2, 0x82, 0xbd];
        assert_eq!(decode(&sjis, 932), "泣いていた");
        assert_eq!(decode(&[b'c', b'a', b'f', 0xe9], 1252), "café");
        assert_eq!(decode(&[b'o', b'k', 0xff], 437), "ok\u{fffd}");
        assert_eq!(decode(&[b'o', b'k', 0xff], 65001), "ok\u{fffd}");
    }

    #[test]
    fn text_is_fed_to_standard_input() {
        let mut spec = if cfg!(windows) {
            Spec::direct("findstr", vec!["a".into()])
        } else {
            Spec::direct("sh", Vec::new())
        };
        spec.stdin = Some(if cfg!(windows) {
            "abc\r\n".into()
        } else {
            "echo \"$MALAKT_TEST\" abc\n".into()
        });
        spec.env.push(("MALAKT_TEST".into(), "x y".into()));
        let (_, rx) = collect(&spec);
        let (events, code) = wait_exit(&rx);
        assert_eq!(code, Some(0));
        let line = if cfg!(windows) { "abc" } else { "x y abc" };
        assert!(events.contains(&Event::Stdout(line.into())), "{events:?}");
    }

    #[test]
    fn env_and_cwd_are_passed() {
        let dir = tempfile::tempdir().unwrap();
        let mut spec = Spec::shell(if cfg!(windows) {
            "echo $env:MALAKT_TEST; (Get-Location).Path"
        } else {
            "echo $MALAKT_TEST; pwd"
        });
        let value = "泣いていた";
        spec.env.push(("MALAKT_TEST".into(), value.into()));
        spec.cwd = Some(dir.path().to_owned());
        let (_, rx) = collect(&spec);
        let (events, code) = wait_exit(&rx);
        assert_eq!(code, Some(0));
        assert_eq!(events[0], Event::Stdout(value.into()));
        let name = dir
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        assert!(matches!(&events[1], Event::Stdout(s) if s.contains(&name)));
    }

    fn every_shell() -> [Shell; 5] {
        [
            Shell::PowerShell {
                program: "pwsh.exe".into(),
                legacy: false,
            },
            Shell::PowerShell {
                program: "powershell.exe".into(),
                legacy: true,
            },
            Shell::Cmd,
            Shell::Wsl {
                distro: "r4kz".into(),
            },
            Shell::Unix {
                program: "/usr/bin/zsh".into(),
            },
        ]
    }

    #[test]
    fn each_shell_has_its_names_prompt_and_mark() {
        let rows: Vec<(String, String, String, String, &str, bool)> = every_shell()
            .iter()
            .map(|s| {
                (
                    s.label(),
                    s.profile_id(),
                    s.name(),
                    s.prompt("w8"),
                    s.mark(),
                    s.is_wsl(),
                )
            })
            .collect();
        let row = |a: &str, b: &str, c: &str, d: &str, e, f| {
            (a.to_owned(), b.to_owned(), c.to_owned(), d.to_owned(), e, f)
        };
        assert_eq!(
            rows,
            [
                row("PowerShell 7", "pwsh", "PowerShell", "PS w8>", "PS>", false),
                row(
                    "Windows PowerShell 5.1",
                    "powershell",
                    "Windows PowerShell",
                    "PS w8>",
                    "PS>",
                    false
                ),
                row(
                    "コマンドプロンプト（cmd.exe）",
                    "cmd",
                    "cmd",
                    "w8>",
                    ">",
                    false
                ),
                row("WSL の r4kz", "wsl:r4kz", "r4kz", "w8 $", "$", true),
                row("zsh", "zsh", "zsh", "w8 $", "$", false),
            ]
        );
    }

    #[test]
    fn each_shell_tells_the_ai_how_to_write_commands() {
        assert!(Shell::Cmd
            .guide()
            .starts_with("cmd の書き方で書いてください。"));
        for program in ["bash", "/bin/zsh"] {
            let name = unix_name(program);
            assert_eq!(
                Shell::Unix {
                    program: program.into()
                }
                .guide(),
                format!(
                    "{name} の書き方で書いてください。PowerShell や cmd の書き方は使えません。"
                )
            );
        }
        for program in ["sh", "/usr/bin/dash"] {
            assert!(Shell::Unix {
                program: program.into()
            }
            .guide()
            .starts_with("POSIX の sh の書き方で書いてください。"));
        }
        assert!(!Shell::PowerShell {
            program: "pwsh.exe".into(),
            legacy: false
        }
        .guide()
        .contains("`&&`"));
    }

    #[test]
    fn background_commands_in_wsl_lower_their_priority_first() {
        let spec = Shell::Wsl {
            distro: "r4kz".into(),
        }
        .background_spec("ls");
        assert!(spec.background);
        assert!(spec.stdin.as_deref().unwrap().starts_with(WSL_BACKGROUND));
        let unix = Shell::Unix {
            program: "sh".into(),
        }
        .background_spec("ls");
        assert!(unix.background);
        assert_eq!(unix.stdin, None);
    }

    #[test]
    fn wsl_is_told_which_variables_to_carry_and_which_are_paths() {
        let mut spec = Shell::Wsl {
            distro: "r4kz".into(),
        }
        .spec("ls");
        let absolute = std::env::temp_dir().display().to_string();
        spec.env.push(("MALAKT_TEST_DIR".into(), absolute));
        spec.env.push(("MALAKT_TEST_TEXT".into(), "b6pw".into()));
        let mut want: Vec<String> = std::env::var("WSLENV")
            .ok()
            .filter(|v| !v.is_empty())
            .into_iter()
            .collect();
        want.extend([
            ENV_COMMAND.to_owned(),
            "MALAKT_TEST_DIR/p".to_owned(),
            "MALAKT_TEST_TEXT".to_owned(),
        ]);
        assert_eq!(wslenv(&spec), Some(want.join(":")));
    }

    #[test]
    fn only_wsl_is_asked_to_answer_in_utf8() {
        let asked = |shell: Shell| {
            command(&shell.spec("ls"))
                .get_envs()
                .any(|(name, value)| name == "WSL_UTF8" && value == Some("1".as_ref()))
        };
        assert!(asked(Shell::Wsl {
            distro: "r4kz".into()
        }));
        assert!(!asked(Shell::Unix {
            program: "bash".into()
        }));
    }

    #[test]
    fn chinese_and_korean_code_pages_are_read() {
        assert_eq!(decode(&[0xc8, 0xcb, 0xe9, 0x67], 936), "人間");
        assert_eq!(decode(b"ok", 949), "ok");
        assert_eq!(decode(b"ok", 950), "ok");
        assert_eq!(decode(&[b'o', b'k', 0x80], 866), "okА");
    }

    #[test]
    fn a_conversation_reads_answers_until_the_last_one_and_stops_the_program() {
        let command = if cfg!(windows) {
            "$a = [Console]::In.ReadLine(); $b = [Console]::In.ReadLine(); echo \"r4 $a\"; echo \"k8 $b\"; Start-Sleep 60"
        } else {
            "read a; read b; echo \"r4 $a\"; echo \"k8 $b\"; sleep 60"
        };
        let started = Instant::now();
        let lines = ["q7".to_owned(), "w2".to_owned()];
        let read = converse(
            &Spec::shell(command),
            &lines,
            |read| read.last().is_some_and(|line| line.starts_with("k8")),
            Duration::from_secs(30),
        )
        .unwrap();
        assert_eq!(read, ["r4 q7", "k8 w2"]);
        assert!(started.elapsed() < Duration::from_secs(25));
        let quiet = converse(
            &Spec::shell(if cfg!(windows) {
                "Start-Sleep 60"
            } else {
                "sleep 60"
            }),
            &[],
            |_| true,
            Duration::from_millis(500),
        )
        .unwrap_err();
        assert_eq!(quiet.kind(), std::io::ErrorKind::TimedOut);
    }

    #[test]
    fn running_collects_standard_output_apart_from_everything() {
        let command = if cfg!(windows) {
            "echo h3; [Console]::Error.WriteLine('q9')"
        } else {
            "echo h3; echo q9 >&2"
        };
        let (code, stdout, all) = run(&Spec::shell(command)).unwrap();
        assert_eq!(code, Some(0));
        assert_eq!(stdout, "h3\n");
        assert!(all.contains("h3\n") && all.contains("q9"), "{all}");
    }
}
