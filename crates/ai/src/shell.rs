use malakt_words::{mark, say, tell};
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

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Shell {
    PowerShell { program: String, legacy: bool },
    Cmd,
    Wsl { distro: String },
    Unix { program: String },
}

pub const PS_GUIDE: &str = "Write PowerShell syntax. bash and cmd syntax cannot be used.";
pub const CMD_GUIDE: &str = "Write cmd syntax. Join commands with `&` or `&&`; `;` cannot join them. sh and PowerShell syntax cannot be used.";
pub const WSL_GUIDE: &str = "This is a login shell inside Linux. Write bash syntax. PowerShell and cmd syntax cannot be used. Point to Windows files as /mnt/c/....";
pub const SH_GUIDE: &str = "Write POSIX sh syntax. bash-only syntax (`[[ ]]`, arrays and so on) and PowerShell and cmd syntax cannot be used.";

pub fn syntax_only(name: &str) -> String {
    format!("Write {name} syntax. PowerShell and cmd syntax cannot be used.")
}

pub fn unlike_bash(name: &str) -> String {
    format!("Write {name} syntax. Mind where it differs from bash. PowerShell and cmd syntax cannot be used.")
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

    pub fn of_id(id: &str) -> Self {
        match id {
            "pwsh" => Self::PowerShell {
                program: "pwsh.exe".into(),
                legacy: false,
            },
            "powershell" => Self::PowerShell {
                program: "powershell.exe".into(),
                legacy: true,
            },
            "cmd" => Self::Cmd,
            _ => match id.strip_prefix("wsl:") {
                Some(distro) => Self::Wsl {
                    distro: distro.to_owned(),
                },
                None => Self::Unix {
                    program: id.to_owned(),
                },
            },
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
            Self::Cmd => say!("コマンドプロンプト（cmd.exe）").into(),
            Self::Wsl { distro } => say!("WSL の {distro}", distro),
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
                "--exec",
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
            Self::PowerShell { legacy: false, .. } => PS_GUIDE.into(),
            Self::PowerShell { legacy: true, .. } => format!(
                "{PS_GUIDE} `&&` and `||` cannot be used either: join commands with `;`, and when the next command depends on the success of the previous one use `if ($?) {{ ... }}`."
            ),
            Self::Cmd => CMD_GUIDE.into(),
            Self::Wsl { .. } => WSL_GUIDE.into(),
            Self::Unix { program } => {
                let name = unix_name(program);
                match name.as_str() {
                    "bash" | "zsh" => syntax_only(&name),
                    "sh" | "dash" => SH_GUIDE.into(),
                    _ => unlike_bash(&name),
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

const CARRIES: [&str; 8] = [
    "move-item",
    "mi",
    "mv",
    "move",
    "copy-item",
    "cpi",
    "cp",
    "copy",
];

const PS_KEEP_NAMES: &str = r#"& {
    foreach ($verb in 'Move', 'Copy') {
        $real = Get-Command -CommandType Cmdlet "Microsoft.PowerShell.Management\$verb-Item"
        $proxy = [System.Management.Automation.ProxyCommand]::Create([System.Management.Automation.CommandMetadata]::new($real))
        $guard = 'if ($Destination -match ''[\\/]$'' -and -not (Test-Path -LiteralPath $Destination -PathType Container) -and @(if ($LiteralPath) { Test-Path -LiteralPath $LiteralPath -PathType Leaf } else { Test-Path -Path $Path -PathType Leaf }) -contains $true) { $malaktLeft = $true; $PSCmdlet.WriteError([System.Management.Automation.ErrorRecord]::new([System.IO.DirectoryNotFoundException]::new("The folder $Destination does not exist, so the file was left where it was. Make the folder with mkdir first."), ''MissingFolder'', ''ObjectNotFound'', $Destination)) } else { $steppablePipeline.Process($_) }'
        $last = 'if ($MyInvocation.ExpectingInput -or -not $malaktLeft) { $steppablePipeline.End() }'
        Set-Item "function:global:$verb-Item" ([scriptblock]::Create($proxy.Replace('$steppablePipeline.Process($_)', $guard).Replace('$steppablePipeline.End()', $last)))
    }
}
"#;

fn powershell_script(command: &str) -> String {
    let carries = crate::harm::parts(command)
        .iter()
        .flatten()
        .any(|word| CARRIES.contains(&crate::harm::program(word).as_str()));
    let guard = if carries { PS_KEEP_NAMES } else { "" };
    format!(
        "$ProgressPreference = 'SilentlyContinue'\n\
         try {{ $OutputEncoding = [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false) }} catch {{ }}\n\
         {guard}{command}\n\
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
    fn doing(&self) -> Option<&str> {
        None
    }
    fn take_writes(&mut self) -> Vec<String> {
        Vec::new()
    }
    fn patience(&self) -> Option<std::time::Duration> {
        None
    }
    fn give_up(&mut self) {}
    fn take_quota(&mut self) -> Option<serde_json::Value> {
        None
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
    via: Via,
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

const WSL_END_JOB: &str = r#"t=$(printf 'MALAKT_MAHOZ_JOB=%s\n' $MALAKT_MAHOZ_END_JOB)
p=
for d in /proc/[0-9]*; do
  if tr '\0' '\n' 2>/dev/null < "$d/environ" | grep -qxF -- "$t"; then p="$p ${d#/proc/}"; fi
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
pub struct WslSession(());

impl WslSession {
    pub fn open() -> Self {
        let now = std::time::Instant::now();
        let mut starts = WSL_STARTS.lock().unwrap_or_else(|e| e.into_inner());
        starts.retain(|at| now.duration_since(*at) < WSL_RECENT);
        starts.push(now);
        WSL_LIVE.fetch_add(1, Ordering::SeqCst);
        Self(())
    }
}

impl Drop for WslSession {
    fn drop(&mut self) {
        WSL_LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

pub const WSL_QUERIES: usize = 2;
pub const WSL_QUERY_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

struct Slots {
    taken: std::sync::Mutex<usize>,
    freed: std::sync::Condvar,
}

impl Slots {
    const fn new() -> Self {
        Self {
            taken: std::sync::Mutex::new(0),
            freed: std::sync::Condvar::new(),
        }
    }

    fn enter(&self, most: usize, wait: std::time::Duration) -> Turn<'_> {
        let taken = self.taken.lock().unwrap_or_else(|e| e.into_inner());
        let (mut taken, _) = self
            .freed
            .wait_timeout_while(taken, wait, |taken| *taken >= most)
            .unwrap_or_else(|e| e.into_inner());
        *taken += 1;
        Turn(self)
    }

    #[cfg(test)]
    fn taken(&self) -> usize {
        *self.taken.lock().unwrap()
    }
}

pub struct Turn<'a>(&'a Slots);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.0.taken.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        self.0.freed.notify_one();
    }
}

static WSL_QUERYING: Slots = Slots::new();

fn is_wsl_program(program: &str) -> bool {
    let name = std::path::Path::new(&program.replace('\\', "/"))
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase());
    matches!(name.as_deref(), Some("wsl.exe" | "wsl"))
}

pub fn wsl_turn(program: &str) -> Option<Turn<'static>> {
    is_wsl_program(program).then(|| WSL_QUERYING.enter(WSL_QUERIES, WSL_QUERY_WAIT))
}

type Ending = Arc<std::sync::OnceLock<Result<(), (std::io::ErrorKind, String)>>>;
type Target = (String, Vec<String>);

struct Batches {
    waiting: std::sync::Mutex<Vec<(Target, Vec<String>, Ending)>>,
    turn: std::sync::Mutex<()>,
}

impl Batches {
    const fn new() -> Self {
        Self {
            waiting: std::sync::Mutex::new(Vec::new()),
            turn: std::sync::Mutex::new(()),
        }
    }

    fn join(&self, target: Target, tag: String) -> Ending {
        let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, tags, ending)) = waiting.iter_mut().find(|(have, ..)| *have == target) {
            tags.push(tag);
            return ending.clone();
        }
        let ending = Ending::default();
        waiting.push((target, vec![tag], ending.clone()));
        ending
    }

    fn lead(
        &self,
        ending: &Ending,
        end: impl FnOnce(&Target, &[String]) -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        if ending.get().is_none() {
            let batch = {
                let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
                let at = waiting
                    .iter()
                    .position(|(_, _, have)| Arc::ptr_eq(have, ending));
                at.map(|at| waiting.remove(at))
            };
            if let Some((target, tags, _)) = batch {
                let ended = end(&target, &tags).map_err(|e| (e.kind(), e.to_string()));
                let _ = ending.set(ended);
            }
        }
        match ending.get() {
            Some(Err((kind, text))) => Err(std::io::Error::new(*kind, text.clone())),
            _ => Ok(()),
        }
    }
}

static WSL_BATCHES: Batches = Batches::new();

const ENV_WSL_IDLE_JOBS: &str = "MALAKT_MAHOZ_IDLE_JOBS";
const WSL_IDLE_MARK: &str = "malakt-mahoz:idle ";
const WSL_AT_MARK: &str = "malakt-mahoz:at ";

const WSL_IDLE: &str = r#"up=$(cut -d. -f1 /proc/uptime)
hz=$(getconf CLK_TCK)
born() {
  s=$(cat "/proc/$1/stat" 2>/dev/null) || return 1
  set -- ${s##*\) }
  echo "${20}"
}
for pair in $MALAKT_MAHOZ_IDLE_JOBS; do
  j=${pair%:*}
  sent=${pair##*:}
  marked=
  p=
  first=
  for d in /proc/[0-9]*; do
    tr '\0' '\n' 2>/dev/null < "$d/environ" | grep -qxF -- "MALAKT_MAHOZ_JOB=$j" || continue
    q=${d#/proc/}
    b=$(born "$q") || continue
    marked="$marked $q"
    if [ -z "$p" ] || [ "$b" -lt "$first" ]; then p=$q; first=$b; fi
  done
  [ -n "$p" ] || continue
  case "$(cat "/proc/$p/comm" 2>/dev/null)" in
    bash|zsh|fish) stty -a < "/proc/$p/fd/0" 2>/dev/null | tr ' ' '\n' | grep -qx icanon && continue ;;
    sh|dash|ksh) ;;
    *) continue ;;
  esac
  grep -qsE "^State:[[:space:]]+S" "/proc/$p/status" || continue
  children=$(grep -lsE "^PPid:[[:space:]]+$p\$" /proc/[0-9]*/status | cut -d/ -f3)
  others=
  busy=
  for q in $marked $children; do
    [ "$q" = "$p" ] && continue
    others=1
    [ "$sent" = - ] && continue
    b=$(born "$q") || continue
    [ $((up - b / hz)) -gt $((sent + 1)) ] || busy=1
  done
  [ -z "$busy" ] || continue
  if [ -n "$others" ]; then
    s=$(cat "/proc/$p/stat" 2>/dev/null) || continue
    set -- ${s##*\) }
    [ "$3" = "$6" ] || continue
  fi
  echo "malakt-mahoz:idle $j"
  echo "malakt-mahoz:at $j $(readlink "/proc/$p/cwd")"
done
exit 0
"#;

pub fn wsl_terminal_env(tag: &str) -> (String, String) {
    (ENV_WSL_JOB.to_owned(), tag.to_owned())
}

fn wsl_idle_spec(distro: &str, jobs: &[(String, Option<u64>)]) -> Spec {
    let pairs: Vec<String> = jobs
        .iter()
        .map(|(tag, sent)| match sent {
            Some(sent) => format!("{tag}:{sent}"),
            None => format!("{tag}:-"),
        })
        .collect();
    Spec {
        program: "wsl.exe".into(),
        args: ["-d", distro, "--", "sh"]
            .iter()
            .map(|a| (*a).to_owned())
            .collect(),
        env: vec![(ENV_WSL_IDLE_JOBS.to_owned(), pairs.join(" "))],
        stdin: Some(WSL_IDLE.to_owned()),
        ..Default::default()
    }
}

fn parse_idle(output: &str) -> Vec<String> {
    output
        .lines()
        .filter_map(|line| line.trim().strip_prefix(WSL_IDLE_MARK))
        .map(str::to_owned)
        .collect()
}

fn parse_folders(output: &str) -> Vec<(String, String)> {
    output
        .lines()
        .filter_map(|line| line.trim_end_matches('\r').strip_prefix(WSL_AT_MARK))
        .filter_map(|told| told.split_once(' '))
        .filter(|(_, folder)| folder.starts_with('/'))
        .map(|(tag, folder)| (tag.to_owned(), folder.to_owned()))
        .collect()
}

pub fn wsl_folders(distro: &str, tags: &[String]) -> std::io::Result<Vec<(String, String)>> {
    let jobs: Vec<(String, Option<u64>)> = tags.iter().map(|tag| (tag.clone(), None)).collect();
    let (_, stdout, _) = run(&wsl_idle_spec(distro, &jobs))?;
    Ok(parse_folders(&stdout))
}

pub fn wsl_idle(distro: &str, jobs: &[(String, Option<u64>)]) -> std::io::Result<Vec<String>> {
    let (_, stdout, _) = run(&wsl_idle_spec(distro, jobs))?;
    Ok(parse_idle(&stdout))
}

const WSL_REFUSAL: &str = "Wsl/Service/";

const WSL_NO_DISTRO: &str = "Wsl/Service/WSL_E_DISTRO_NOT_FOUND";

pub const WSL_RETRY_WAITS: [std::time::Duration; 4] = [
    std::time::Duration::from_secs(1),
    std::time::Duration::from_secs(2),
    std::time::Duration::from_secs(4),
    std::time::Duration::from_secs(8),
];

fn wsl_refused<'a>(code: Option<i32>, mut lines: impl Iterator<Item = &'a str>) -> bool {
    code != Some(0)
        && lines.any(|line| {
            let line = line.replace('\0', "");
            line.contains(WSL_REFUSAL) && !line.contains(WSL_NO_DISTRO)
        })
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

const WSL_REFUSAL_NOTE: &str = mark!("WSL が新しい実行を受け付けませんでした。");

pub fn wsl_refusal_note_in(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|line| {
        [WSL_REFUSAL_NOTE, tell(WSL_REFUSAL_NOTE)]
            .iter()
            .any(|note| line.starts_with(note))
    })
}

pub fn wsl_refusal_tries(text: &str) -> Option<usize> {
    wsl_refusal_note_in(text)?
        .split(|c: char| !c.is_ascii_digit())
        .find_map(|number| number.parse().ok())
}

pub fn wsl_refusal_note(tries: usize, load: WslLoad, system: Option<(usize, usize)>) -> String {
    let mut note = say!("{note}{tries} 回試しました。\
         Windows と WSL の間の同時接続が多いと起き、減ると戻ります。\
         このアプリが動かしている WSL の実行は {live} 個、直近 1 分に起こしたのは {recent} 個です。", note = tell(WSL_REFUSAL_NOTE), live = load.live, recent = load.recent, tries);
    if let Some((wsl, host)) = system {
        note.push_str(&say!(
            "Windows 全体では wsl.exe が {wsl} 個、wslhost.exe が {host} 個です。",
            wsl,
            host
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
pub(crate) struct WslJob {
    program: String,
    args: Vec<String>,
    tag: String,
}

impl WslJob {
    fn of(spec: &Spec) -> Option<Self> {
        if !is_wsl_program(&spec.program) {
            return None;
        }
        let end = spec
            .args
            .iter()
            .position(|a| ["--", "--exec", "-e"].iter().any(|end| a == end))?;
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

    fn end(&self) -> std::io::Result<()> {
        let target = (self.program.clone(), self.args.clone());
        let ending = WSL_BATCHES.join(target, self.tag.clone());
        WSL_BATCHES.lead(&ending, |(program, args), tags| {
            Self {
                program: program.clone(),
                args: args.clone(),
                tag: tags.join(" "),
            }
            .end_now()
        })
    }

    fn end_now(&self) -> std::io::Result<()> {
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
        if ended_within(&mut child, WSL_END_WAIT).is_none() {
            child.kill()?;
            child.wait()?;
        }
        Ok(())
    }

    fn end_within(&self, via: &Via, wait: std::time::Duration) -> std::io::Result<()> {
        let (tx, rx) = std::sync::mpsc::channel();
        let (via, job) = (via.clone(), self.clone());
        std::thread::spawn(move || {
            let _ = tx.send(via.0.end_wsl(&job));
        });
        match rx.recv_timeout(wait) {
            Ok(ended) => ended,
            Err(_) => Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                say!(
                    "{seconds} 秒待っても終わりませんでした",
                    seconds = wait.as_secs()
                ),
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
pub(crate) struct Tree {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Way {
    input: bool,
    background: bool,
    lower: bool,
    wsl: bool,
}

pub(crate) struct Started {
    input: Option<Box<dyn Write + Send>>,
    out: Option<Box<dyn Read + Send>>,
    err: Option<Box<dyn Read + Send>>,
    process: Box<dyn Process>,
    tree: Tree,
}

pub(crate) trait Process: Send {
    fn wait(&mut self) -> std::io::Result<Option<i32>>;
    fn try_wait(&mut self) -> std::io::Result<Option<Option<i32>>>;
}

impl Process for std::process::Child {
    fn wait(&mut self) -> std::io::Result<Option<i32>> {
        std::process::Child::wait(self).map(|status| status.code())
    }

    fn try_wait(&mut self) -> std::io::Result<Option<Option<i32>>> {
        std::process::Child::try_wait(self).map(|ended| ended.map(|status| status.code()))
    }
}

pub(crate) trait Launch: std::fmt::Debug + Send + Sync {
    fn launch(&self, spec: &Spec, way: Way) -> std::io::Result<Started>;
    fn end(&self, tree: &Tree) -> std::io::Result<()>;
    fn end_wsl(&self, job: &WslJob) -> std::io::Result<()>;
}

#[derive(Debug, Clone)]
pub(crate) struct Via(Arc<dyn Launch>);

impl Default for Via {
    fn default() -> Self {
        Self(Arc::new(System))
    }
}

#[derive(Debug)]
struct System;

impl Launch for System {
    fn launch(&self, spec: &Spec, way: Way) -> std::io::Result<Started> {
        let mut command = command(spec);
        command
            .stdin(if way.input {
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
            if way.lower {
                unsafe {
                    command.pre_exec(|| {
                        lower_self();
                        Ok(())
                    });
                }
            }
        }
        let (mut child, tree) = launch(&mut command, way.background, way.wsl)?;
        if way.lower {
            lower_io(&child);
        }
        Ok(Started {
            input: child.stdin.take().map(|pipe| Box::new(pipe) as _),
            out: child.stdout.take().map(|pipe| Box::new(pipe) as _),
            err: child.stderr.take().map(|pipe| Box::new(pipe) as _),
            process: Box::new(child),
            tree,
        })
    }

    fn end(&self, tree: &Tree) -> std::io::Result<()> {
        tree.end()
    }

    fn end_wsl(&self, job: &WslJob) -> std::io::Result<()> {
        job.end()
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
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.done, &other.done)
    }

    fn via(via: &Via) -> Self {
        Self {
            via: via.clone(),
            ..Self::default()
        }
    }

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

    pub fn is_running(&self, pid: u32) -> bool {
        let run = self.run.lock().unwrap_or_else(|e| e.into_inner());
        run.tree.as_ref().is_some_and(|tree| tree.pid == pid)
    }

    pub fn was_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    pub fn write_line(&self, line: &str) -> std::io::Result<()> {
        let input = self.input.lock().unwrap_or_else(|e| e.into_inner());
        let Some(input) = input.as_ref() else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                say!("標準入力を開いていません"),
            ));
        };
        input.send(format!("{line}\n")).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                say!("標準入力が閉じています"),
            )
        })
    }

    fn keep_input(&self, mut pipe: Box<dyn Write + Send>, first: Option<String>) {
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
            return self.via.0.end(&tree);
        };
        *WSL_ENDING.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        let handle = self.clone();
        std::thread::spawn(move || {
            if let Err(error) = job.end_within(&handle.via, WSL_END_WAIT) {
                eprintln!("WSL の中で動いていたプロセスを止められませんでした: {error}");
            }
            let until = std::time::Instant::now() + WSL_EXIT_WAIT;
            while handle.is_running(tree.pid) && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            if handle.is_running(tree.pid) {
                if let Err(error) = handle.via.0.end(&tree) {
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
    let given = spec.env.iter().find(|(name, _)| name == "WSLENV");
    let mut names: Vec<String> = given
        .map(|(_, value)| value.clone())
        .or_else(|| std::env::var("WSLENV").ok())
        .filter(|v| !v.is_empty())
        .into_iter()
        .collect();
    let listed: Vec<String> = given
        .into_iter()
        .flat_map(|(_, value)| value.split(':'))
        .map(|one| one.split('/').next().unwrap_or_default().to_owned())
        .collect();
    for (name, value) in &spec.env {
        if name == "WSLENV" || listed.contains(name) {
            continue;
        }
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

pub fn command_of(program: &str, args: &[&str]) -> Command {
    let fresh = malakt_term::env_path::fresh();
    let path = fresh.clone().or_else(|| std::env::var_os("PATH"));
    let mut command = Command::new(program_path(program, path.as_deref()));
    command.args(args);
    if let Some(fresh) = fresh {
        command.env("PATH", fresh);
    }
    hide_window(&mut command, false);
    command
}

fn command(spec: &Spec) -> Command {
    let fresh = malakt_term::env_path::fresh();
    let path = fresh.clone().or_else(|| std::env::var_os("PATH"));
    let mut command = Command::new(program_path(&spec.program, path.as_deref()));
    add_args(&mut command, spec);
    if let Some(fresh) = fresh {
        command.env("PATH", fresh);
    }
    command.envs(spec.env.iter().map(|(k, v)| (k, v)));
    if let Some(wslenv) = wslenv(spec) {
        command.env("WSLENV", wslenv);
        command.env("WSL_UTF8", "1");
    }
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
    let way = Way {
        input: spec.stdin.is_some() || spec.keep_stdin,
        background: spec.background,
        lower: spec.background,
        wsl: wsl_job.is_some(),
    };
    let Started {
        input,
        out,
        err,
        mut process,
        tree,
    } = handle.via.0.launch(spec, way)?;
    let session = wsl_job.is_some().then(WslSession::open);
    match (spec.keep_stdin, spec.stdin.clone(), input) {
        (true, first, Some(pipe)) => handle.keep_input(pipe, first.map(|text| format!("{text}\n"))),
        (false, Some(text), Some(mut pipe)) => {
            std::thread::spawn(move || {
                let _ = pipe.write_all(text.as_bytes());
            });
        }
        _ => {}
    }
    handle.runs(tree, wsl_job);
    let handle = handle.clone();
    std::thread::spawn(move || {
        let out = out.map(|pipe| {
            let sink = sink.clone();
            std::thread::spawn(move || pump(pipe, |line| sink(Event::Stdout(line))))
        });
        if let Some(pipe) = err {
            pump(pipe, |line| sink(Event::Stderr(line)));
        }
        if let Some(out) = out {
            let _ = out.join();
        }
        let code = process.wait().ok().flatten();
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
                .push(Event::Stderr(say!("起動できませんでした: {error}", error)));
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

pub fn spawn_retrying(
    spec: &Spec,
    on_event: impl Fn(Event) + Send + Sync + 'static,
    waits: &[std::time::Duration],
) -> std::io::Result<Handle> {
    spawn_via(&Via::default(), spec, on_event, waits)
}

pub(crate) fn spawn_via(
    via: &Via,
    spec: &Spec,
    on_event: impl Fn(Event) + Send + Sync + 'static,
    waits: &[std::time::Duration],
) -> std::io::Result<Handle> {
    let handle = Handle::via(via);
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

fn ended_within(process: &mut dyn Process, wait: std::time::Duration) -> Option<Option<i32>> {
    let until = std::time::Instant::now() + wait;
    loop {
        match process.try_wait() {
            Ok(Some(code)) => return Some(code),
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

pub fn converse_retrying(
    spec: &Spec,
    lines: &[String],
    until: impl Fn(&[String]) -> bool,
    timeout: std::time::Duration,
    waits: &[std::time::Duration],
) -> std::io::Result<Vec<String>> {
    converse_via(&Via::default(), spec, lines, until, timeout, waits)
}

fn converse_via(
    via: &Via,
    spec: &Spec,
    lines: &[String],
    until: impl Fn(&[String]) -> bool,
    timeout: std::time::Duration,
    waits: &[std::time::Duration],
) -> std::io::Result<Vec<String>> {
    let _turn = wsl_turn(&spec.program);
    let mut tries = 0;
    loop {
        let ended = match converse_once(via, spec, lines, &until, timeout)? {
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
    via: &Via,
    spec: &Spec,
    lines: &[String],
    until: &dyn Fn(&[String]) -> bool,
    timeout: std::time::Duration,
) -> std::io::Result<Result<Vec<String>, Ended>> {
    let wsl_job = WslJob::of(spec);
    let tagged = wsl_job.as_ref().map(|job| job.tagged(spec));
    let tells_start = spec.tells_start;
    let spec = tagged.as_ref().unwrap_or(spec);
    let way = Way {
        input: true,
        background: true,
        lower: false,
        wsl: wsl_job.is_some(),
    };
    let Started {
        input: mut stdin,
        out,
        err,
        mut process,
        tree,
    } = via.0.launch(spec, way)?;
    let _session = wsl_job.is_some().then(WslSession::open);
    let handle = Handle::via(via);
    handle.runs(tree, wsl_job);
    let said = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let said_done = err.map(|err| {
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
    if let Some(out) = out {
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
    let code = match ended_within(process.as_mut(), ENDED_WAIT) {
        Some(code) => code,
        None => {
            handle.kill()?;
            process.wait()?
        }
    };
    handle.ended();
    handle.done.store(true, Ordering::SeqCst);
    let Some(kind) = ended else {
        return Ok(Ok(read));
    };
    let eof = kind == std::io::ErrorKind::UnexpectedEof;
    if let Some(said_done) = said_done {
        let _ = said_done.recv_timeout(ENDED_WAIT);
    }
    let said = said.lock().unwrap_or_else(|e| e.into_inner()).clone();
    early.extend(read);
    let text = ended_text(&said, &early);
    let refused = eof && !started && wsl_refused(code, text.lines());
    let kind = if eof && code == Some(NOT_FOUND_CODE) {
        std::io::ErrorKind::NotFound
    } else if eof && !started && text.contains(WSL_NO_DISTRO) {
        std::io::ErrorKind::ConnectionRefused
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

#[derive(Debug, Clone)]
pub struct Voice(std::sync::mpsc::SyncSender<Event>);

impl Voice {
    pub fn channel() -> (Self, std::sync::mpsc::Receiver<Event>) {
        let (tx, rx) = std::sync::mpsc::sync_channel(PACED_MAX);
        (Self(tx), rx)
    }

    pub fn hear(&self, line: &str) {
        drop(self.0.send(Event::Stdout(line.to_owned())));
    }
}

pub fn spawn_paced(
    spec: &Spec,
    on_batch: impl FnMut(Vec<Event>) -> bool + Send + 'static,
) -> std::io::Result<Handle> {
    spawn_paced_heard(spec, on_batch).map(|(handle, _)| handle)
}

pub fn spawn_paced_heard(
    spec: &Spec,
    on_batch: impl FnMut(Vec<Event>) -> bool + Send + 'static,
) -> std::io::Result<(Handle, Voice)> {
    paced_via(&Via::default(), spec, on_batch)
}

fn paced_via(
    via: &Via,
    spec: &Spec,
    mut on_batch: impl FnMut(Vec<Event>) -> bool + Send + 'static,
) -> std::io::Result<(Handle, Voice)> {
    let (tx, rx) = std::sync::mpsc::sync_channel::<Event>(PACED_MAX);
    let voice = Voice(tx.clone());
    let sink = move |event| drop(tx.send(event));
    let handle = spawn_via(via, spec, sink, &WSL_RETRY_WAITS)?;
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
    Ok((handle, voice))
}

pub fn run(spec: &Spec) -> std::io::Result<(Option<i32>, String, String)> {
    run_via(&Via::default(), spec)
}

fn run_via(via: &Via, spec: &Spec) -> std::io::Result<(Option<i32>, String, String)> {
    let _turn = wsl_turn(&spec.program);
    let (tx, rx) = std::sync::mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    let sink = move |event| drop(tx.lock().map(|tx| tx.send(event)));
    spawn_via(via, spec, sink, &WSL_RETRY_WAITS)?;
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
                return Err(std::io::Error::other(say!(
                    "コマンドの終わりを受け取れませんでした"
                )))
            }
        }
    }
}

const QUIET_LIMIT: std::time::Duration = std::time::Duration::from_secs(15);

pub fn quiet_stdout(spec: &Spec) -> Option<String> {
    let _turn = wsl_turn(&spec.program);
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = spawn(spec, move |event| {
        let _ = tx.send(event);
    })
    .ok()?;
    let until = std::time::Instant::now() + QUIET_LIMIT;
    let mut stdout = String::new();
    loop {
        match rx.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
            Ok(Event::Stdout(line)) => {
                stdout.push_str(&line);
                stdout.push('\n');
            }
            Ok(Event::Stderr(_)) => {}
            Ok(Event::Exit(Some(0))) => return Some(stdout),
            Ok(Event::Exit(_)) => return None,
            Err(_) => {
                let _ = handle.kill();
                return None;
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod fake;

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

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
        assert_eq!(wsl.guide(), WSL_GUIDE);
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
        assert_eq!(fish.guide(), unlike_bash("fish"));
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
                "--exec",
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
        assert!(script.contains("[System.Text.UTF8Encoding]::new($false)"));
        assert!(!script.contains("New-Object"));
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
    fn wsl_queries_take_turns_and_never_wait_for_ever() {
        let slots = Slots::new();
        let one = slots.enter(2, std::time::Duration::ZERO);
        let two = slots.enter(2, std::time::Duration::ZERO);
        assert_eq!(slots.taken(), 2);
        let late = slots.enter(2, std::time::Duration::ZERO);
        assert_eq!(slots.taken(), 3);
        drop((one, two, late));
        assert_eq!(slots.taken(), 0);
        assert!(is_wsl_program("C:\\Windows\\System32\\WSL.EXE"));
        assert!(!is_wsl_program("gh"));
    }

    #[test]
    fn stops_that_wait_together_are_ended_by_one_wsl_run_for_each_distribution() {
        let batches = Batches::new();
        let target = |distro: &str| ("wsl.exe".to_owned(), vec![distro.to_owned()]);
        let one = batches.join(target("q7xk2mvp"), "a".into());
        let two = batches.join(target("q7xk2mvp"), "b".into());
        let other = batches.join(target("k3vn8rtc"), "c".into());
        let mut ran = Vec::new();
        for ending in [&one, &two, &other] {
            batches
                .lead(ending, |(_, args), tags| {
                    ran.push((args[0].clone(), tags.join(" ")));
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(
            ran,
            [
                ("q7xk2mvp".to_owned(), "a b".to_owned()),
                ("k3vn8rtc".to_owned(), "c".to_owned())
            ]
        );
    }

    #[test]
    fn idle_wsl_terminals_are_asked_for_together_and_read_by_their_tag() {
        let spec = wsl_idle_spec("q7xk2mvp", &[("a".into(), Some(12)), ("b".into(), None)]);
        assert_eq!(spec.args, ["-d", "q7xk2mvp", "--", "sh"]);
        assert_eq!(
            spec.env,
            [(ENV_WSL_IDLE_JOBS.to_owned(), "a:12 b:-".to_owned())]
        );
        assert_eq!(parse_idle("malakt-mahoz:idle b\r\nq7xk2mvp\n"), ["b"]);
        assert_eq!(
            parse_folders(
                "malakt-mahoz:idle b\nmalakt-mahoz:at b /q7xk2mvp/h3 nd\r\nmalakt-mahoz:at a \n"
            ),
            [("b".to_owned(), "/q7xk2mvp/h3 nd".to_owned())]
        );
    }

    #[test]
    fn a_wsl_refusal_is_found_in_both_languages() {
        let load = WslLoad { live: 1, recent: 4 };
        let ja = wsl_refusal_note(3, load, Some((7, 9)));
        malakt_words::within(malakt_words::Lang::En, || {
            let en = wsl_refusal_note(3, load, Some((7, 9)));
            assert!(en.is_ascii() && en.contains("1 WSL process and"), "{en}");
            assert_eq!(wsl_refusal_note_in(&en), Some(en.as_str()));
            assert_eq!(wsl_refusal_note_in(&ja), Some(ja.as_str()));
        });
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

    #[test]
    fn output_in_the_windows_code_page_is_readable() {
        assert_eq!(decode("泣いていた".as_bytes(), 932), "泣いていた");
        let sjis = [0x8b, 0x83, 0x82, 0xa2, 0x82, 0xc4, 0x82, 0xa2, 0x82, 0xbd];
        assert_eq!(decode(&sjis, 932), "泣いていた");
        assert_eq!(decode(&[b'c', b'a', b'f', 0xe9], 1252), "café");
        assert_eq!(decode(&[b'o', b'k', 0xff], 437), "ok\u{fffd}");
        assert_eq!(decode(&[b'o', b'k', 0xff], 65001), "ok\u{fffd}");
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
        assert_eq!(Shell::Cmd.guide(), CMD_GUIDE);
        for program in ["bash", "/bin/zsh"] {
            let name = unix_name(program);
            assert_eq!(
                Shell::Unix {
                    program: program.into()
                }
                .guide(),
                syntax_only(&name)
            );
        }
        for program in ["sh", "/usr/bin/dash"] {
            assert!(Shell::Unix {
                program: program.into()
            }
            .guide()
            .starts_with(SH_GUIDE));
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

    const LONG: Duration = Duration::from_secs(2);
    const NOW: Duration = Duration::ZERO;

    fn collect(
        fake: &Arc<Fake>,
        spec: &Spec,
        waits: &[Duration],
    ) -> (Handle, mpsc::Receiver<Event>) {
        let (tx, rx) = mpsc::channel();
        let handle =
            spawn_via(&fake.via(), spec, move |event| drop(tx.send(event)), waits).unwrap();
        (handle, rx)
    }

    fn wait_exit(rx: &mpsc::Receiver<Event>) -> (Vec<Event>, Option<i32>) {
        let mut events = Vec::new();
        loop {
            match rx.recv_timeout(LONG).unwrap() {
                Event::Exit(code) => return (events, code),
                other => events.push(other),
            }
        }
    }

    fn told_after(events: &[Event], tries: usize) -> bool {
        events.iter().any(
            |event| matches!(event, Event::Stderr(line) if wsl_refusal_tries(line) == Some(tries)),
        )
    }

    fn wsl(command: &str) -> Spec {
        Shell::Wsl {
            distro: "q7xk2mvp".into(),
        }
        .spec(command)
    }

    fn refusing(times: usize) -> Arc<Fake> {
        Fake::new(move |mut io| {
            if io.round <= times {
                io.say("猫である");
                io.say("Error code: Wsl/Service/q7xk2mvp");
                return Some(255);
            }
            io.say(WSL_STARTED);
            io.say("w8dz");
            Some(0)
        })
    }

    #[test]
    fn output_and_exit_code_are_delivered() {
        let fake = Fake::new(|mut io| {
            io.say("h3nd8wzr\r");
            io.warn("y9fz3wqd");
            Some(3)
        });
        let (handle, rx) = collect(&fake, &Spec::shell("q7xk2mvp"), &[]);
        let (events, code) = wait_exit(&rx);
        assert_eq!(code, Some(3));
        assert_eq!(events.len(), 2);
        assert!(events.contains(&Event::Stdout("h3nd8wzr".into())));
        assert!(events.contains(&Event::Stderr("y9fz3wqd".into())));
        assert!(handle.is_done());
        assert!(!handle.is_running(1));
    }

    #[test]
    fn a_stop_ends_the_tree_of_a_running_command_once() {
        let fake = Fake::new(|mut io| {
            io.say("h3nd8wzr");
            io.wait_for_a_stop();
            None
        });
        let (handle, rx) = collect(&fake, &Spec::shell("q7xk2mvp"), &[]);
        assert_eq!(
            rx.recv_timeout(LONG).unwrap(),
            Event::Stdout("h3nd8wzr".into())
        );
        assert!(!handle.is_done());
        assert!(handle.is_running(1));
        handle.kill().unwrap();
        assert_eq!(wait_exit(&rx), (Vec::new(), None));
        assert!(handle.is_done());
        handle.kill().unwrap();
        assert_eq!(fake.ended(), [1]);
        assert_eq!(fake.wsl_ended(), 0);
    }

    #[test]
    fn paced_output_comes_in_order_in_batches_that_keep_the_limit() {
        for count in [PACED_MAX - 1, PACED_MAX, PACED_MAX + 1] {
            let fake = Fake::new(move |mut io| {
                (0..count).for_each(|n| io.say(&n.to_string()));
                Some(0)
            });
            let (tx, rx) = mpsc::sync_channel::<(Instant, Vec<Event>)>(0);
            paced_via(&fake.via(), &Spec::shell("q7xk2mvp"), move |batch| {
                tx.send((Instant::now(), batch)).is_ok()
            })
            .unwrap();
            let got: Vec<_> = rx.iter().collect();
            assert!(got.iter().all(|(_, batch)| batch.len() <= PACED_MAX));
            for pair in got.windows(2) {
                assert!(pair[1].0 - pair[0].0 >= PACED_EVERY);
            }
            let all: Vec<Event> = got.into_iter().flat_map(|(_, batch)| batch).collect();
            let want: Vec<Event> = (0..count)
                .map(|n| Event::Stdout(n.to_string()))
                .chain([Event::Exit(Some(0))])
                .collect();
            assert!(all == want, "{count}");
        }
    }

    #[test]
    fn paced_output_stops_when_nobody_receives_it() {
        let fake = Fake::new(|mut io| {
            while io.says("q7xk2mvp") {}
            None
        });
        let (tx, rx) = mpsc::channel();
        let (handle, _) = paced_via(&fake.via(), &Spec::shell("yes"), move |batch| {
            tx.send(batch.len()).unwrap();
            false
        })
        .unwrap();
        assert!(rx.recv_timeout(LONG).unwrap() >= 1);
        assert!(rx.recv_timeout(LONG).is_err());
        handle.kill().unwrap();
        assert_eq!(fake.ended().len(), 1);
    }

    #[test]
    fn only_background_commands_are_started_at_a_lower_priority() {
        let fake = Fake::new(|_| Some(0));
        let sh = Shell::Unix {
            program: "sh".into(),
        };
        run_via(&fake.via(), &sh.spec("ls")).unwrap();
        run_via(&fake.via(), &sh.background_spec("ls")).unwrap();
        let plain = Way {
            input: false,
            background: false,
            lower: false,
            wsl: false,
        };
        let lower = Way {
            background: true,
            lower: true,
            ..plain
        };
        assert_eq!(fake.ways(), [plain, lower]);
    }

    #[test]
    fn text_is_fed_to_standard_input_which_then_closes() {
        for text in ["y9fz3wqd".to_owned(), "吾輩は猫である。".repeat(20_000)] {
            let fake = Fake::new(|mut io| {
                let read = io.read_all();
                io.say(&read);
                Some(0)
            });
            let mut spec = Spec::direct("q7xk2mvp", Vec::new());
            spec.stdin = Some(text.clone());
            let (_, out, _) = run_via(&fake.via(), &spec).unwrap();
            assert!(out == text + "\n");
        }
    }

    #[test]
    fn a_kept_input_takes_lines_until_the_command_ends() {
        let fake = Fake::new(|mut io| {
            for _ in 0..2 {
                let line = io.read();
                io.say(&format!("w8dz {line}"));
            }
            Some(0)
        });
        let mut spec = Spec::direct("q7xk2mvp", Vec::new());
        spec.stdin = Some("r4kz".into());
        spec.keep_stdin = true;
        let (handle, rx) = collect(&fake, &spec, &[]);
        assert_eq!(
            rx.recv_timeout(LONG).unwrap(),
            Event::Stdout("w8dz r4kz".into())
        );
        handle.write_line("t6ub").unwrap();
        let (events, _) = wait_exit(&rx);
        assert_eq!(events, [Event::Stdout("w8dz t6ub".into())]);
        assert_eq!(
            handle.write_line("m2vt").unwrap_err().kind(),
            std::io::ErrorKind::BrokenPipe
        );
    }

    #[test]
    fn env_and_cwd_are_set_on_the_command() {
        let mut spec = Spec::direct("q7xk2mvp", vec!["y9fz3wqd".into()]);
        spec.env.push(("MALAKT_TEST".into(), "泣いていた".into()));
        spec.cwd = Some("h3nd8wzr".into());
        let command = command(&spec);
        assert!(command
            .get_envs()
            .any(|(name, value)| name == "MALAKT_TEST" && value == Some("泣いていた".as_ref())));
        assert_eq!(command.get_current_dir(), Some("h3nd8wzr".as_ref()));
        assert!(command.get_args().eq(["y9fz3wqd"]));
        assert_eq!(spec.display, "q7xk2mvp y9fz3wqd");
    }

    #[test]
    fn running_collects_standard_output_apart_from_everything() {
        let fake = Fake::new(|mut io| {
            io.say("h3");
            io.warn("q9");
            Some(0)
        });
        let (code, out, all) = run_via(&fake.via(), &Spec::shell("ls")).unwrap();
        assert_eq!((code, out.as_str()), (Some(0), "h3\n"));
        assert!(all == "h3\nq9\n" || all == "q9\nh3\n", "{all}");
    }

    #[test]
    fn a_refusal_is_told_by_its_text_and_a_failing_exit_code() {
        let refused = |code, line: &str| wsl_refused(code, [line].into_iter());
        assert!(refused(Some(255), "Error code: Wsl/Service/q7xk2mvp"));
        assert!(refused(Some(1), "W\0s\0l\0/\0S\0e\0r\0v\0i\0c\0e\0/\0"));
        assert!(refused(None, "Wsl/Service/"));
        assert!(!refused(Some(0), "Wsl/Service/q7xk2mvp"));
        assert!(!refused(Some(255), "Wsl/Service"));
        let missing = "Error code: Wsl/Service/WSL_E_DISTRO_NOT_FOUND";
        assert!(!refused(Some(255), missing));
        let wide: String = missing.chars().flat_map(|c| [c, '\0']).collect();
        assert!(!refused(Some(255), &wide));
    }

    #[test]
    fn a_wsl_run_in_a_missing_distro_ends_without_starting_again() {
        let missing = "Error code: Wsl/Service/WSL_E_DISTRO_NOT_FOUND";
        let absent = || {
            Fake::new(move |mut io| {
                io.say(missing);
                Some(255)
            })
        };
        let fake = absent();
        let ended = talk(&fake, &wsl("ls"), |_| false, LONG, &[NOW]).unwrap_err();
        assert_eq!(ended.kind(), std::io::ErrorKind::ConnectionRefused);
        assert_eq!(ended.to_string(), missing);
        assert_eq!(fake.started(), 1);

        let fake = absent();
        let (_handle, rx) = collect(&fake, &wsl("ls"), &[NOW]);
        let (events, code) = wait_exit(&rx);
        assert_eq!(events, [Event::Stdout(missing.into())]);
        assert_eq!(code, Some(255));
        assert_eq!(fake.started(), 1);
    }

    #[test]
    fn a_refused_wsl_run_is_started_again_as_often_as_there_are_waits() {
        let fake = refusing(2);
        let (handle, rx) = collect(&fake, &wsl("echo w8dz"), &[NOW; 2]);
        assert_eq!(
            wait_exit(&rx),
            (vec![Event::Stdout("w8dz".into())], Some(0))
        );
        assert!(handle.is_done());
        assert_eq!(fake.started(), 3);

        let fake = refusing(3);
        let (handle, rx) = collect(&fake, &wsl("echo w8dz"), &[NOW; 2]);
        let (events, code) = wait_exit(&rx);
        assert_eq!(code, Some(255));
        assert!(events.contains(&Event::Stdout("Error code: Wsl/Service/q7xk2mvp".into())));
        assert!(told_after(&events, 3), "{events:?}");
        assert!(handle.is_done());
        assert_eq!(fake.started(), 3);
    }

    #[test]
    fn a_wsl_run_that_started_is_not_started_again() {
        let fake = Fake::new(|mut io| {
            io.say(WSL_STARTED);
            io.say("Wsl/Service/q7xk2mvp");
            Some(3)
        });
        let (_, rx) = collect(&fake, &wsl("echo w8dz"), &[NOW; 2]);
        assert_eq!(
            wait_exit(&rx),
            (vec![Event::Stdout("Wsl/Service/q7xk2mvp".into())], Some(3))
        );
        assert_eq!(fake.started(), 1);
    }

    #[test]
    fn stopping_while_a_refused_wsl_run_waits_ends_it_without_another_start() {
        let fake = refusing(9);
        let (handle, rx) = collect(&fake, &wsl("echo w8dz"), &[Duration::from_secs(600)]);
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        assert!(!handle.is_done());
        handle.kill().unwrap();
        assert_eq!(wait_exit(&rx).1, None);
        assert!(handle.is_done());
        assert_eq!(fake.started(), 1);
    }

    #[test]
    fn stopping_a_wsl_run_ends_its_job_inside_the_distribution() {
        let fake = Fake::new(|mut io| {
            io.say(WSL_STARTED);
            io.say("h3nd8wzr");
            io.wait_for_a_stop();
            Some(143)
        });
        let (handle, rx) = collect(&fake, &wsl("sleep 60"), &[]);
        assert_eq!(
            rx.recv_timeout(LONG).unwrap(),
            Event::Stdout("h3nd8wzr".into())
        );
        handle.kill().unwrap();
        assert_eq!(wait_exit(&rx), (Vec::new(), Some(143)));
        assert_eq!(fake.wsl_ended(), 1);
        assert_eq!(fake.ended(), [0; 0]);
        assert!(fake.ways()[0].wsl);
    }

    fn talk(
        fake: &Arc<Fake>,
        spec: &Spec,
        until: impl Fn(&[String]) -> bool,
        timeout: Duration,
        waits: &[Duration],
    ) -> std::io::Result<Vec<String>> {
        let lines = ["q7".to_owned(), "w2".to_owned()];
        converse_via(&fake.via(), spec, &lines, until, timeout, waits)
    }

    #[test]
    fn a_conversation_reads_answers_until_the_last_one_and_closes_the_input() {
        let fake = Fake::new(|mut io| {
            let (a, b) = (io.read(), io.read());
            io.say(&format!("r4 {a}"));
            io.say(&format!("k8 {b}"));
            io.wait_for_the_input_to_close();
            Some(0)
        });
        let last = |read: &[String]| read.last().is_some_and(|line| line.starts_with("k8"));
        let read = talk(&fake, &Spec::shell("ls"), last, LONG, &[]).unwrap();
        assert_eq!(read, ["r4 q7", "k8 w2"]);
        assert_eq!(fake.ended(), [0; 0]);
    }

    #[test]
    fn a_conversation_without_an_answer_times_out() {
        let fake = Fake::new(|mut io| {
            io.wait_for_the_input_to_close();
            Some(0)
        });
        let wait = Duration::from_millis(50);
        let quiet = talk(&fake, &Spec::shell("ls"), |_| true, wait, &[]).unwrap_err();
        assert_eq!(quiet.kind(), std::io::ErrorKind::TimedOut);
    }

    #[test]
    fn a_conversation_tells_a_missing_program_from_one_that_ended_and_keeps_what_it_said() {
        use std::io::ErrorKind::{NotFound, UnexpectedEof};
        for (code, kind) in [
            (NOT_FOUND_CODE - 1, UnexpectedEof),
            (NOT_FOUND_CODE, NotFound),
            (NOT_FOUND_CODE + 1, UnexpectedEof),
        ] {
            let fake = Fake::new(move |mut io| {
                io.say(WSL_STARTED);
                io.warn("w8dz");
                Some(code)
            });
            let ended = talk(&fake, &wsl("ls"), |_| false, LONG, &[NOW]).unwrap_err();
            assert_eq!((ended.kind(), ended.to_string().as_str()), (kind, "w8dz"));
            assert_eq!(fake.started(), 1);
        }
    }

    #[test]
    fn a_refused_wsl_conversation_is_started_again_as_often_as_there_are_waits() {
        let any = |read: &[String]| !read.is_empty();
        let fake = refusing(1);
        assert_eq!(
            talk(&fake, &wsl("ls"), any, LONG, &[NOW]).unwrap(),
            ["w8dz"]
        );
        assert_eq!(fake.started(), 2);

        let fake = refusing(2);
        let refused = talk(&fake, &wsl("ls"), any, LONG, &[NOW]).unwrap_err();
        assert_eq!(refused.kind(), std::io::ErrorKind::ConnectionRefused);
        let text = refused.to_string();
        assert!(text.contains("Wsl/Service/q7xk2mvp"), "{text}");
        assert_eq!(wsl_refusal_tries(&text), Some(2), "{text}");
        assert_eq!(fake.started(), 2);
    }

    #[test]
    fn a_shell_unlike_bash_is_named_in_its_guide() {
        assert!(unlike_bash("fish").contains("fish syntax"));
    }
}
