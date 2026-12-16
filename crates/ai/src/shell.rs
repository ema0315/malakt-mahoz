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
    pub background: bool,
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
                &format!("exec \"${{SHELL:-bash}}\" -lic \"${ENV_COMMAND}\""),
            ]
            .iter()
            .map(|a| (*a).to_owned())
            .collect(),
            display: command.clone(),
            mark: self.mark().into(),
            env: vec![(ENV_COMMAND.to_owned(), command)],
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
                    "exec \"${{SHELL:-bash}}\" -lic \"${ENV_COMMAND}\"\n"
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Stdout(String),
    Stderr(String),
    Exit(Option<i32>),
}

#[derive(Debug, Clone)]
pub struct Handle {
    pid: u32,
    done: Arc<AtomicBool>,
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

pub const WSL_ENDING_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

pub fn wait_for_wsl_ends(timeout: std::time::Duration) -> bool {
    let ending = WSL_ENDING.lock().unwrap_or_else(|e| e.into_inner());
    let (ending, _) = WSL_ENDED
        .wait_timeout_while(ending, timeout, |left| *left > 0)
        .unwrap_or_else(|e| e.into_inner());
    *ending == 0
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
        let fresh = malakt_term::env_path::fresh();
        let path = fresh.clone().or_else(|| std::env::var_os("PATH"));
        let mut command = Command::new(program_path(&spec.program, path.as_deref()));
        command.args(&spec.args);
        if let Some(fresh) = fresh {
            command.env("PATH", fresh);
        }
        if let Some(wslenv) = wslenv(&spec) {
            command.env("WSLENV", wslenv);
        }
        command
            .envs(spec.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_window(&mut command, false);
        let mut child = command.spawn()?;
        if let (Some(mut pipe), Some(script)) = (child.stdin.take(), spec.stdin.as_deref()) {
            pipe.write_all(script.as_bytes())?;
        }
        child.wait()
    }
}

impl Handle {
    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::SeqCst)
    }

    pub fn kill(&self) -> std::io::Result<()> {
        if self.done.load(Ordering::SeqCst) {
            return Ok(());
        }
        if let Some(job) = self.wsl_job.clone() {
            *WSL_ENDING.lock().unwrap_or_else(|e| e.into_inner()) += 1;
            std::thread::spawn(move || {
                if let Err(error) = job.end() {
                    eprintln!("WSL の中で動いていたプロセスを止められませんでした: {error}");
                }
                *WSL_ENDING.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
                WSL_ENDED.notify_all();
            });
        }
        let mut killer = if cfg!(windows) {
            let mut c = Command::new("taskkill");
            c.args(["/PID", &self.pid.to_string(), "/T", "/F"]);
            c
        } else {
            let mut c = Command::new("kill");
            c.args(["-KILL", "--", &format!("-{}", self.pid)]);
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
}

#[cfg(windows)]
fn hide_window(command: &mut Command, background: bool) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    command.creation_flags(if background {
        CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
    } else {
        CREATE_NO_WINDOW
    });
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

pub fn spawn(
    spec: &Spec,
    on_event: impl Fn(Event) + Send + Sync + 'static,
) -> std::io::Result<Handle> {
    let wsl_job = WslJob::of(spec);
    let tagged = wsl_job.as_ref().map(|job| job.tagged(spec));
    let spec = tagged.as_ref().unwrap_or(spec);
    let fresh = malakt_term::env_path::fresh();
    let path = fresh.clone().or_else(|| std::env::var_os("PATH"));
    let mut command = Command::new(program_path(&spec.program, path.as_deref()));
    add_args(&mut command, spec);
    if let Some(fresh) = fresh {
        command.env("PATH", fresh);
    }
    if let Some(wslenv) = wslenv(spec) {
        command.env("WSLENV", wslenv);
    }
    command
        .envs(spec.env.iter().map(|(k, v)| (k, v)))
        .stdin(if spec.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(cwd) = &spec.cwd {
        command.current_dir(cwd);
    }
    hide_window(&mut command, spec.background);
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
    let mut child = command.spawn()?;
    if spec.background {
        lower_io(&child);
    }
    if let (Some(text), Some(mut pipe)) = (spec.stdin.clone(), child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = pipe.write_all(text.as_bytes());
        });
    }
    let handle = Handle {
        pid: child.id(),
        done: Arc::new(AtomicBool::new(false)),
        wsl_job,
    };
    let on_event = Arc::new(on_event);
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let done = handle.done.clone();
    std::thread::spawn(move || {
        let out = stdout.map(|pipe| {
            let on_event = on_event.clone();
            std::thread::spawn(move || pump(pipe, |line| on_event(Event::Stdout(line))))
        });
        if let Some(pipe) = stderr {
            pump(pipe, |line| on_event(Event::Stderr(line)));
        }
        if let Some(out) = out {
            let _ = out.join();
        }
        let code = child.wait().ok().and_then(|status| status.code());
        done.store(true, Ordering::SeqCst);
        on_event(Event::Exit(code));
    });
    Ok(handle)
}

pub fn converse(
    spec: &Spec,
    lines: &[String],
    until: impl Fn(&[String]) -> bool,
    timeout: std::time::Duration,
) -> std::io::Result<Vec<String>> {
    let wsl_job = WslJob::of(spec);
    let tagged = wsl_job.as_ref().map(|job| job.tagged(spec));
    let spec = tagged.as_ref().unwrap_or(spec);
    let fresh = malakt_term::env_path::fresh();
    let path = fresh.clone().or_else(|| std::env::var_os("PATH"));
    let mut command = Command::new(program_path(&spec.program, path.as_deref()));
    add_args(&mut command, spec);
    if let Some(fresh) = fresh {
        command.env("PATH", fresh);
    }
    if let Some(wslenv) = wslenv(spec) {
        command.env("WSLENV", wslenv);
    }
    command
        .envs(spec.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(cwd) = &spec.cwd {
        command.current_dir(cwd);
    }
    hide_window(&mut command, true);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command.spawn()?;
    let handle = Handle {
        pid: child.id(),
        done: Arc::new(AtomicBool::new(false)),
        wsl_job,
    };
    let mut stdin = child.stdin.take();
    if let Some(pipe) = stdin.as_mut() {
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        pipe.write_all(text.as_bytes())?;
        pipe.flush()?;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(out) = child.stdout.take() {
        std::thread::spawn(move || pump(out, |line| drop(tx.send(line))));
    }
    let deadline = std::time::Instant::now() + timeout;
    let mut read = Vec::new();
    let ended = loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match rx.recv_timeout(left) {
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
    handle.kill()?;
    child.wait()?;
    match ended {
        None => Ok(read),
        Some(kind) => Err(std::io::Error::new(kind, read.join("\n"))),
    }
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
        assert!(wsl
            .stdin
            .unwrap()
            .contains("-lic \"$MALAKT_MAHOZ_COMMAND\""));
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
                "exec \"${SHELL:-bash}\" -lic \"$MALAKT_MAHOZ_COMMAND\""
            ]
        );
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

    #[cfg(target_os = "linux")]
    mod wsl_job {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        const LEAVE_BEHIND: &str = "setsid sleep 600 </dev/null >/dev/null 2>&1 & echo $!; wait";

        fn fake_wsl(dir: &std::path::Path, mut spec: Spec) -> Spec {
            let program = dir.join("wsl.exe");
            std::fs::write(
                &program,
                "#!/bin/sh\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n",
            )
            .unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            spec.program = program.display().to_string();
            spec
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

        #[test]
        fn stopping_a_wsl_run_ends_what_it_started_in_another_session() {
            let dir = tempfile::tempdir().unwrap();
            let wsl = Shell::Wsl {
                distro: "q7xk2mvp".into(),
            };
            let (handle, rx) = collect(&fake_wsl(dir.path(), wsl.spec(LEAVE_BEHIND)));
            let pid = loop {
                match rx.recv_timeout(Duration::from_secs(30)).unwrap() {
                    Event::Stdout(line) if !line.trim().is_empty() => break line.trim().to_owned(),
                    _ => {}
                }
            };
            assert!(alive(&pid));
            handle.kill().unwrap();
            assert!(wait_for_wsl_ends(Duration::from_secs(30)));
            assert!(!alive(&pid), "猫である {pid}");
            wait_exit(&rx);
        }

        #[test]
        fn a_wsl_conversation_ends_what_it_started_once_it_has_its_answer() {
            let dir = tempfile::tempdir().unwrap();
            let wsl = Shell::Wsl {
                distro: "q7xk2mvp".into(),
            };
            let words: Vec<&str> = LEAVE_BEHIND.split(' ').collect();
            let lines = converse(
                &fake_wsl(dir.path(), wsl.program_spec(words[0], &words[1..])),
                &[],
                |read| read.iter().any(|l| !l.trim().is_empty()),
                Duration::from_secs(30),
            )
            .unwrap();
            let pid = lines.iter().find(|l| !l.trim().is_empty()).unwrap().trim();
            assert!(ends(pid), "名前はまだ無い {pid}");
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
