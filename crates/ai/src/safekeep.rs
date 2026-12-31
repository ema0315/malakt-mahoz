#[cfg(feature = "desktop")]
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
#[cfg(feature = "desktop")]
use std::sync::{Mutex, PoisonError};

use malakt_words::say;

use crate::harm;

pub const MKDIR: &str = "Blocked by the app, nothing was run: folders are made with mkdir only. Write mkdir instead. To make a file with New-Item, pass -ItemType File.";

pub const TAKEN: &str = "Blocked by the app, nothing was run: a file is never overwritten, and this command would put a file where another one is. Use another name, or a folder that does not hold that name. -Force, /Y and -f do not change this.";

pub const UNCLEAR: &str = "Blocked by the app, nothing was run: a file is never overwritten, and the app cannot tell where this command puts files. Write each move, copy or rename with its source and destination spelled out, without variables, pipes or loops.";

pub const FOLDER: &str = "backup";

const DELETERS: [&str; 10] = [
    "rm",
    "rmdir",
    "del",
    "erase",
    "rd",
    "ri",
    "remove-item",
    "shred",
    "unlink",
    "truncate",
];
const MOVERS: [&str; 6] = ["mv", "move", "mi", "move-item", "cp", "copy"];
const COPIERS: [&str; 4] = ["cpi", "copy-item", "xcopy", "install"];
const RENAMERS: [&str; 5] = ["ren", "rename", "rni", "rename-item", "robocopy"];
const WRITERS: [&str; 7] = [
    "tee",
    "set-content",
    "sc",
    "out-file",
    "add-content",
    "clear-content",
    "new-item",
];
const INSIDE: [&str; 9] = [
    "sh",
    "bash",
    "zsh",
    "pwsh",
    "powershell",
    "cmd",
    "wsl",
    "eval",
    "iex",
];
const SCRIPTS: [&str; 6] = ["python", "python3", "node", "perl", "ruby", "deno"];

pub fn root() -> Option<PathBuf> {
    crate::tools::save_dir().map(|folder| folder.join(FOLDER))
}

pub fn makes_folder_without_mkdir(line: &str) -> bool {
    if line.to_lowercase().contains("::createdirectory(") {
        return true;
    }
    harm::parts(line).iter().any(|words| {
        let Some(at) = harm::first_program(words) else {
            return false;
        };
        let name = harm::program(&words[at]);
        if INSIDE.contains(&name.as_str()) {
            let inner = words[at + 1..]
                .iter()
                .filter(|w| !w.starts_with('-') && !w.eq_ignore_ascii_case("/c"))
                .cloned()
                .collect::<Vec<_>>()
                .join(" ");
            return !inner.is_empty() && makes_folder_without_mkdir(&inner);
        }
        if name != "new-item" && name != "ni" {
            return false;
        }
        let args: Vec<String> = words[at + 1..].iter().map(|a| a.to_lowercase()).collect();
        let kind = args
            .iter()
            .position(|a| a.starts_with("-it") || a.starts_with("-ty"))
            .and_then(|i| args.get(i + 1));
        if let Some(kind) = kind {
            return kind.starts_with('d') || kind == "container";
        }
        if args.iter().any(|a| a.starts_with("-va")) {
            return false;
        }
        let named = args.iter().rev().find(|a| !a.starts_with('-'));
        named.is_some_and(|path| {
            let last = path.trim_end_matches(['/', '\\']);
            !last
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(last)
                .contains('.')
        })
    })
}

struct Places<'a> {
    wsl: Option<&'a str>,
    home: Option<PathBuf>,
    inside: Option<String>,
}

fn after_home<'w>(word: &'w str, marks: &[&str]) -> Option<&'w str> {
    marks.iter().find_map(|mark| {
        let start = word.get(..mark.len())?;
        if !start.eq_ignore_ascii_case(mark) {
            return None;
        }
        let rest = &word[mark.len()..];
        (rest.is_empty() || rest.starts_with(['/', '\\'])).then_some(rest)
    })
}

#[cfg(feature = "desktop")]
fn asked_home(distro: &str) -> Option<String> {
    static HELD: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
    let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(home) = held.get(distro) {
        return Some(home.clone());
    }
    let shell = crate::shell::Shell::Wsl {
        distro: distro.to_owned(),
    };
    let spec = shell.spec("printf '%s' \"$HOME\"");
    let Ok((Some(0), out, _)) = crate::shell::run(&spec) else {
        return None;
    };
    let home = out.trim().to_owned();
    if !home.starts_with('/') {
        return None;
    }
    held.insert(distro.to_owned(), home.clone());
    Some(home)
}

#[cfg(not(feature = "desktop"))]
fn asked_home(_: &str) -> Option<String> {
    None
}

impl<'a> Places<'a> {
    fn of(wsl: Option<&'a str>, line: &str) -> Self {
        let homeward = line.contains('~') || line.contains("$HOME");
        Self {
            wsl,
            home: dirs::home_dir(),
            inside: wsl.filter(|_| homeward).and_then(asked_home),
        }
    }

    fn lost(&self, word: &str) -> bool {
        self.wsl.is_some() && self.inside.is_none() && after_home(word, &["~"]).is_some()
    }

    fn path(&self, here: &Path, word: &str) -> PathBuf {
        let word = word.trim_matches(',');
        let homed = self
            .inside
            .as_ref()
            .and_then(|home| after_home(word, &["~", "$HOME"]).map(|rest| format!("{home}{rest}")));
        let word = homed.as_deref().unwrap_or(word);
        if let Some(home) = self.home.as_ref().filter(|_| self.wsl.is_none()) {
            let marks = ["~", "$env:userprofile", "$home", "%userprofile%"];
            if let Some(rest) = after_home(word, &marks) {
                return home.join(rest.trim_start_matches(['/', '\\']));
            }
        }
        if let Some(distro) = self.wsl {
            if word.starts_with('/') {
                let host = crate::files::from_wsl(word, cfg!(windows));
                if host.as_os_str() != word || !cfg!(windows) {
                    return host;
                }
                let inside = word.replace('/', "\\");
                return PathBuf::from(format!(r"\\wsl.localhost\{distro}{inside}"));
            }
        }
        if let Some(drive) = from_git_bash(word).filter(|_| cfg!(windows) && self.wsl.is_none()) {
            return PathBuf::from(drive);
        }
        here.join(crate::files::from_wsl(word, cfg!(windows)))
    }

    fn existing(&self, here: &Path, word: &str) -> Vec<PathBuf> {
        if word.is_empty() || word.starts_with('-') {
            return Vec::new();
        }
        let path = self.path(here, word);
        if std::fs::symlink_metadata(&path).is_ok() {
            return vec![path];
        }
        if word.contains(',') {
            return word
                .split(',')
                .flat_map(|one| self.existing(here, one))
                .collect();
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else {
            return Vec::new();
        };
        if !name.contains(['*', '?']) {
            return Vec::new();
        }
        let name: Vec<char> = name.chars().collect();
        let folder = path.parent().unwrap_or(here);
        std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| {
                let found = entry.file_name().to_string_lossy().to_lowercase();
                matches(&name, &found.chars().collect::<Vec<_>>())
            })
            .map(|entry| entry.path())
            .collect()
    }
}

fn matches(pattern: &[char], name: &[char]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some(('*', rest)) => (0..=name.len()).any(|at| matches(rest, &name[at..])),
        Some((first, rest)) => name
            .split_first()
            .is_some_and(|(c, left)| (*first == '?' || first == c) && matches(rest, left)),
    }
}

pub fn resolve(dir: &Path, word: &str, wsl: Option<&str>) -> PathBuf {
    Places::of(wsl, word).path(dir, word)
}

fn from_git_bash(word: &str) -> Option<String> {
    let rest = word.strip_prefix('/')?;
    let mut letters = rest.chars();
    let drive = letters.next().filter(char::is_ascii_alphabetic)?;
    let tail = letters.as_str();
    tail.starts_with('/')
        .then(|| format!("{}:{tail}", drive.to_ascii_uppercase()))
}

pub fn touched(line: &str, dir: &Path, wsl: Option<&str>) -> Vec<PathBuf> {
    let places = Places::of(wsl, line);
    let mut found = Vec::new();
    let unsure = walk(&places, line, dir.to_path_buf(), &mut found, 0);
    if unsure {
        let mut named = Vec::new();
        for words in harm::parts(line) {
            let moves = harm::first_program(&words)
                .is_some_and(|at| ["cd", "set-location"].contains(&&*harm::program(&words[at])));
            if !moves {
                for word in &words {
                    named.extend(places.existing(dir, word));
                }
            }
        }
        if named.is_empty() {
            named.extend(
                std::fs::read_dir(dir)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| path.is_file()),
            );
        }
        found.extend(named);
    }
    let mut seen = std::collections::HashSet::new();
    found.retain(|path| seen.insert(path.clone()));
    found
}

fn walk(
    places: &Places,
    line: &str,
    mut here: PathBuf,
    found: &mut Vec<PathBuf>,
    depth: u8,
) -> bool {
    let piped = line.contains(['|', '$']);
    let mut unsure = false;
    for words in harm::parts(line) {
        let mut rest = Vec::new();
        let mut words = words.into_iter();
        while let Some(word) = words.next() {
            if word != ">" {
                rest.push(word);
            } else if let Some(target) = words.next() {
                found.extend(places.existing(&here, &target));
            }
        }
        let Some(at) = harm::first_program(&rest) else {
            continue;
        };
        let name = harm::program(&rest[at]);
        let name = name.as_str();
        let args = &rest[at + 1..];
        let plain: Vec<&String> = args
            .iter()
            .filter(|a| !a.starts_with('-') && !(a.starts_with('/') && a.len() == 2))
            .collect();
        if ["cd", "chdir", "pushd", "set-location"].contains(&name) {
            if let Some(to) = plain.first() {
                here = places.path(&here, to);
            }
            continue;
        }
        if INSIDE.contains(&name) {
            if depth < 3 {
                let inner: Vec<&str> = plain.iter().map(|a| a.as_str()).collect();
                unsure |= walk(places, &inner.join(" "), here.clone(), found, depth + 1);
            }
            continue;
        }
        let renames = RENAMERS.contains(&name) && name != "robocopy";
        let carries = MOVERS.contains(&name) || COPIERS.contains(&name) || renames;
        let changes = carries
            || DELETERS.contains(&name)
            || WRITERS.contains(&name)
            || name == "robocopy"
            || (name == "sed" && args.iter().any(|a| a.starts_with("-i")))
            || (SCRIPTS.contains(&name) && line.to_lowercase().contains("remove"));
        if !changes {
            continue;
        }
        let before = found.len();
        if carries {
            let flagged = args
                .iter()
                .position(|a| {
                    let a = a.to_lowercase();
                    a.starts_with("-des") || a.starts_with("-newn")
                })
                .and_then(|i| args.get(i + 1));
            let into = flagged.or_else(|| plain.last().filter(|_| plain.len() > 1).copied());
            let sources: Vec<PathBuf> = plain
                .iter()
                .filter(|a| Some(**a) != into)
                .flat_map(|a| places.existing(&here, a))
                .collect();
            if let Some(into) = into {
                for source in &sources {
                    let from = source.parent().unwrap_or(&here);
                    let target = places.path(if renames { from } else { &here }, into);
                    if target.is_file() {
                        found.push(target);
                    } else if let Some(file) = source.file_name() {
                        let inside = target.join(file);
                        if inside.exists() {
                            found.push(inside);
                        }
                    }
                }
                if sources.is_empty() {
                    let target = places.path(&here, into);
                    if target.is_file() {
                        found.push(target);
                    }
                }
            }
            unsure |= piped && sources.is_empty();
            found.extend(sources);
        } else {
            for word in &plain {
                found.extend(places.existing(&here, word));
            }
            unsure |= piped && found.len() == before;
        }
    }
    unsure
}

const DISCARDS: [&str; 7] = [
    "checkout", "clean", "reset", "restore", "rm", "stash", "switch",
];

#[derive(Debug, PartialEq, Eq)]
struct Discard {
    at: Vec<String>,
    ignored: bool,
}

fn discard(args: &[String]) -> Option<Discard> {
    let mut at = Vec::new();
    let mut args = args.iter();
    let verb = loop {
        let arg = args.next()?;
        if arg == "-C" {
            at.push(args.next()?.clone());
        } else if arg == "-c" {
            args.next()?;
        } else if !arg.starts_with('-') {
            break arg.as_str();
        }
    };
    let ignored = verb == "clean"
        && args.any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains(['x', 'X']));
    DISCARDS.contains(&verb).then_some(Discard { at, ignored })
}

fn listed(status: &str) -> Vec<&str> {
    let mut entries = status.split('\0');
    let mut paths = Vec::new();
    while let Some(entry) = entries.next() {
        let Some((state, path)) = entry.split_at_checked(3) else {
            continue;
        };
        paths.push(path);
        if state.starts_with(['R', 'C']) {
            paths.extend(entries.next());
        }
    }
    paths
}

fn git(dir: &Path, wsl: Option<&str>, args: &[&str]) -> std::io::Result<Option<String>> {
    let mut command = match wsl {
        Some(distro) => {
            let mut command = std::process::Command::new("wsl.exe");
            command.args(["-d", distro, "--cd"]).arg(dir);
            command.args(["--exec", "git"]);
            command
        }
        None => {
            let mut command = std::process::Command::new("git");
            command.current_dir(dir);
            command
        }
    };
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    let out = command.args(args).output()?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    Ok(out.status.success().then_some(text))
}

fn changed(dir: &Path, wsl: Option<&str>, ignored: bool) -> std::io::Result<Vec<PathBuf>> {
    let Ok(Some(up)) = git(dir, wsl, &["rev-parse", "--show-cdup"]) else {
        return Ok(Vec::new());
    };
    let root = dir.join(up.trim());
    let mut args = vec!["status", "--porcelain", "-z", "--untracked-files=all"];
    if ignored {
        args.push("--ignored");
    }
    let Some(status) = git(dir, wsl, &args)? else {
        return Err(std::io::Error::other("git status"));
    };
    Ok(listed(&status)
        .into_iter()
        .map(|path| root.join(path))
        .collect())
}

fn discarded(
    places: &Places,
    line: &str,
    mut here: PathBuf,
    depth: u8,
) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for words in harm::parts(line) {
        let Some(at) = harm::first_program(&words) else {
            continue;
        };
        let name = harm::program(&words[at]);
        let args = &words[at + 1..];
        let plain: Vec<&str> = args
            .iter()
            .filter(|a| !a.starts_with('-'))
            .map(String::as_str)
            .collect();
        if ["cd", "chdir", "pushd", "set-location"].contains(&name.as_str()) {
            if let Some(to) = plain.first() {
                here = places.path(&here, to);
            }
        } else if INSIDE.contains(&name.as_str()) && depth < 3 {
            found.extend(discarded(
                places,
                &plain.join(" "),
                here.clone(),
                depth + 1,
            )?);
        } else if name == "git" {
            if let Some(discard) = discard(args) {
                let dir = discard
                    .at
                    .iter()
                    .fold(here.clone(), |dir, to| places.path(&dir, to));
                found.extend(changed(&dir, places.wsl, discard.ignored)?);
            }
        }
    }
    Ok(found)
}

fn changes(line: &str, dir: &Path, wsl: Option<&str>) -> Result<Vec<PathBuf>, String> {
    let places = Places::of(wsl, line);
    let mut paths = touched(line, dir, wsl);
    let thrown = discarded(&places, line, dir.to_path_buf(), 0).map_err(not_kept)?;
    for path in thrown {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    Ok(paths)
}

fn not_kept(e: std::io::Error) -> String {
    say!(
        "変える前のコピーを取れなかったので、コマンドは実行していません: {e}",
        e
    )
}

fn spare(path: &Path) -> bool {
    let scratch = crate::stage::root(&std::env::temp_dir(), "");
    let text = path.to_string_lossy();
    harm::scratch_path(&text, Some(&scratch.to_string_lossy()))
        || path == Path::new("/dev/null")
        || path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("nul"))
}

struct Plan {
    taken: std::collections::HashSet<PathBuf>,
    folders: std::collections::HashSet<PathBuf>,
}

impl Plan {
    fn put(&mut self, source: &Path, target: PathBuf) -> Result<(), &'static str> {
        if spare(&target) {
            return Ok(());
        }
        let itself = std::fs::canonicalize(source)
            .ok()
            .is_some_and(|from| std::fs::canonicalize(&target).ok() == Some(from));
        let held = std::fs::symlink_metadata(&target).is_ok() && !itself;
        if held || !self.taken.insert(target) {
            return Err(TAKEN);
        }
        Ok(())
    }
}

pub fn overwrites(line: &str, dir: &Path, wsl: Option<&str>) -> Option<&'static str> {
    let places = Places::of(wsl, line);
    let mut plan = Plan {
        taken: Default::default(),
        folders: Default::default(),
    };
    check(&places, &mut plan, line, dir.to_path_buf(), 0).err()
}

fn after<'a>(args: &'a [String], flags: &[&str]) -> Option<&'a String> {
    args.iter()
        .position(|a| flags.iter().any(|flag| a.eq_ignore_ascii_case(flag)))
        .and_then(|i| args.get(i + 1))
}

fn check(
    places: &Places,
    plan: &mut Plan,
    line: &str,
    mut here: PathBuf,
    depth: u8,
) -> Result<(), &'static str> {
    for words in harm::parts(line) {
        let Some(at) = harm::first_program(&words) else {
            continue;
        };
        let name = harm::program(&words[at]);
        let name = name.as_str();
        let args: Vec<String> = words[at + 1..]
            .iter()
            .take_while(|a| *a != ">")
            .cloned()
            .collect();
        let plain: Vec<&String> = args
            .iter()
            .filter(|a| !a.starts_with('-') && !(a.starts_with('/') && a.len() == 2))
            .collect();
        if ["cd", "chdir", "pushd", "set-location"].contains(&name) {
            if let Some(to) = plain.first() {
                here = places.path(&here, to);
            }
        } else if ["mkdir", "md"].contains(&name) {
            for folder in &plain {
                plan.folders.insert(places.path(&here, folder));
            }
        } else if INSIDE.contains(&name) {
            if depth < 3 {
                let inner: Vec<&str> = plain.iter().map(|a| a.as_str()).collect();
                check(places, plan, &inner.join(" "), here.clone(), depth + 1)?;
            }
        } else if name == "find" {
            let carries = args.iter().any(|a| {
                let a = harm::program(a);
                MOVERS.contains(&a.as_str())
            });
            if carries {
                return Err(UNCLEAR);
            }
        } else if [
            "curl",
            "wget",
            "iwr",
            "irm",
            "invoke-webrequest",
            "invoke-restmethod",
        ]
        .contains(&name)
        {
            let flags: &[&str] = match name {
                "curl" => &["-o", "--output"],
                "wget" => &["-O", "--output-document"],
                _ => &["-outfile"],
            };
            let saved = args
                .iter()
                .position(|a| flags.contains(&a.as_str()) || a.eq_ignore_ascii_case("-outfile"))
                .and_then(|i| args.get(i + 1));
            if let Some(saved) = saved.filter(|s| *s != "-") {
                let target = places.path(&here, saved);
                plan.put(&target.join("\0"), target.clone())?;
            }
        } else if MOVERS.contains(&name) || COPIERS.contains(&name) || RENAMERS.contains(&name) {
            let renames = ["ren", "rename", "rni", "rename-item"].contains(&name);
            let fed = words.iter().any(|w| harm::program(w) == "xargs");
            let flagged = after(
                &args,
                &["-destination", "-newname", "-t", "--target-directory"],
            );
            let into = flagged.or_else(|| plain.last().filter(|_| plain.len() > 1).copied());
            let sources: Vec<&&String> = plain.iter().filter(|a| Some(**a) != into).collect();
            let Some(into) = into.filter(|_| !fed && !sources.is_empty()) else {
                return Err(UNCLEAR);
            };
            let unknown = |word: &str| {
                let path = places.path(&here, word);
                path.to_string_lossy().contains(['$', '%', '`'])
            };
            if unknown(into) || sources.iter().any(|s| unknown(s) || places.lost(s)) {
                return Err(UNCLEAR);
            }
            if places.lost(into) {
                return Err(UNCLEAR);
            }
            for word in sources {
                let inside = word.ends_with("/.") || word.ends_with("\\.");
                let word = match inside {
                    true => format!("{}*", &word[..word.len() - 1]),
                    false => word.to_string(),
                };
                let mut found = places.existing(&here, &word);
                if found.is_empty() {
                    found.push(places.path(&here, &word));
                }
                for source in found {
                    let from = source.parent().unwrap_or(&here).to_path_buf();
                    let target = places.path(if renames { &from } else { &here }, into);
                    let folder = !renames
                        && (target.is_dir()
                            || plan.folders.contains(&target)
                            || into.ends_with(['/', '\\']));
                    let target = match source.file_name().filter(|_| folder) {
                        Some(file) => target.join(file),
                        None => target,
                    };
                    plan.put(&source, target)?;
                }
            }
        }
    }
    Ok(())
}

fn copy(from: &Path, to: &Path, skip: &Path) -> std::io::Result<()> {
    let kind = std::fs::symlink_metadata(from)?.file_type();
    if kind.is_file() {
        std::fs::copy(from, to)?;
    } else if kind.is_dir() && from != skip {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()), skip)?;
        }
    }
    Ok(())
}

pub fn keep(paths: &[PathBuf], root: &Path) -> std::io::Result<Option<PathBuf>> {
    let paths: Vec<&PathBuf> = paths
        .iter()
        .filter(|path| !path.starts_with(root))
        .filter(|path| std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file() || m.is_dir()))
        .collect();
    if paths.is_empty() {
        return Ok(None);
    }
    std::fs::create_dir_all(root)?;
    let stamp = malakt_core::now_ms();
    let mut folder = root.join(stamp.to_string());
    let mut again = 0;
    while let Err(error) = std::fs::create_dir(&folder) {
        if error.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(error);
        }
        again += 1;
        folder = root.join(format!("{stamp}-{again}"));
    }
    let mut list = String::new();
    for (at, path) in paths.iter().enumerate() {
        let name = path.file_name().map_or_else(
            || "root".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        let slot = folder.join(at.to_string());
        std::fs::create_dir(&slot)?;
        copy(path, &slot.join(&name), root)?;
        list.push_str(&format!("{at}/{name}\t{}\n", path.display()));
        std::fs::write(folder.join("list.txt"), &list)?;
    }
    Ok(Some(folder))
}

pub fn before(
    line: &str,
    dir: &Path,
    wsl: Option<&str>,
    root: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    if let Some(why) = overwrites(line, dir, wsl) {
        return Err(why.to_owned());
    }
    if makes_folder_without_mkdir(line) {
        return Err(MKDIR.to_owned());
    }
    kept_in(&changes(line, dir, wsl)?, root)
}

pub fn before_edit(file: &Path, root: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let linked = std::fs::symlink_metadata(file).is_ok_and(|held| held.is_symlink());
    let real = match linked {
        true => std::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf()),
        false => file.to_path_buf(),
    };
    let paths = match std::fs::symlink_metadata(&real) {
        Ok(_) => vec![real],
        Err(_) => Vec::new(),
    };
    kept_in(&paths, root)
}

fn kept_in(paths: &[PathBuf], root: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let kept = match root {
        Some(root) => keep(paths, root),
        None if paths.is_empty() => Ok(None),
        None => Err(std::io::ErrorKind::NotFound.into()),
    };
    kept.map_err(not_kept)
}

pub fn before_typed(
    line: &str,
    dir: &Path,
    wsl: Option<&str>,
    root: Option<&Path>,
    to_agent: bool,
) -> Result<Option<PathBuf>, String> {
    if !to_agent {
        return before(line, dir, wsl, root);
    }
    if overwrites(line, dir, wsl) == Some(TAKEN) {
        return Err(TAKEN.to_owned());
    }
    kept_in(&changes(line, dir, wsl)?, root)
}

pub fn note(folder: &Path) -> String {
    format!(
        "Copies of the files as they were are in {} and its list.txt names where each came from. To undo, copy them back.",
        folder.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_made_with_new_item_is_stopped_and_a_file_is_not() {
        for line in [
            "New-Item -ItemType Directory -Path 'q7xk2mvp'",
            "New-Item q7xk2mvp",
            "ni -Type d q7xk2mvp; echo k3v",
            "[System.IO.Directory]::CreateDirectory('q7xk2mvp')",
            "pwsh -Command \"New-Item q7xk2mvp\"",
        ] {
            assert!(makes_folder_without_mkdir(line), "{line}");
        }
        for line in [
            "mkdir q7xk2mvp",
            "New-Item q7xk2mvp.txt",
            "New-Item -ItemType File q7xk2mvp",
            "New-Item -Path q7xk2mvp -Value k3v",
        ] {
            assert!(!makes_folder_without_mkdir(line), "{line}");
        }
    }

    #[test]
    fn every_file_overwritten_by_moves_one_by_one_can_be_brought_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("k3vb8wza");
        let names = ["q7xk2mvp.pdf", "吾輩は 猫である.pdf"];
        for name in names {
            std::fs::write(dir.path().join(name), name).unwrap();
        }
        let line = format!("rm '{}' '{}'", names[0], names[1]);
        let kept = before(&line, dir.path(), None, Some(&root))
            .unwrap()
            .unwrap();
        for name in names {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let list = std::fs::read_to_string(kept.join("list.txt")).unwrap();
        for line in list.lines() {
            let (copy, original) = line.split_once('\t').unwrap();
            std::fs::copy(kept.join(copy), original).unwrap();
        }
        for name in names {
            assert_eq!(
                std::fs::read_to_string(dir.path().join(name)).unwrap(),
                name
            );
        }
    }

    #[test]
    fn a_command_that_would_put_a_file_where_another_is_does_not_run() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("k3v")).unwrap();
        for name in ["q7x.pdf", "w8r.pdf", "k3v/q7x.pdf"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let why = |line: &str| overwrites(line, dir.path(), None);
        for line in [
            "Move-Item q7x.pdf y9 -Force; Move-Item w8r.pdf y9 -Force",
            "mv -f q7x.pdf w8r.pdf",
            "copy /Y q7x.pdf k3v",
            "Copy-Item w8r.pdf -Destination q7x.pdf",
            "ren q7x.pdf w8r.pdf",
            "cp *.pdf y9",
            "curl -o q7x.pdf https://q7xk2mvp.example",
        ] {
            assert_eq!(why(line), Some(TAKEN), "{line}");
        }
        for line in [
            "Get-ChildItem *.pdf | Move-Item -Destination k3v",
            "foreach ($f in Get-ChildItem) { Move-Item $f k3v }",
        ] {
            assert_eq!(why(line), Some(UNCLEAR), "{line}");
        }
        for line in [
            "mkdir y9; mv q7x.pdf w8r.pdf y9",
            "mv q7x.pdf y9.pdf",
            "cp w8r.pdf k3v/",
            "Set-Content q7x.pdf k3v",
        ] {
            assert_eq!(why(line), None, "{line}");
        }
    }

    #[test]
    fn a_drive_as_git_bash_writes_it_is_read_and_other_paths_are_not() {
        assert_eq!(from_git_bash("/c/q7x/k3v").as_deref(), Some("C:/q7x/k3v"));
        for word in ["/etc/q7x", "q7x/c/k3v", "/c"] {
            assert_eq!(from_git_bash(word), None, "{word}");
        }
    }

    #[test]
    fn words_typed_to_an_agent_run_on_unless_they_would_overwrite_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("k3vb8wza");
        for name in ["q7x.pdf", "w8r.pdf"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let typed =
            |line: &str, to_agent| before_typed(line, dir.path(), None, Some(&root), to_agent);
        assert!(typed("install q7xk2mvp", true).is_ok());
        assert_eq!(typed("install q7xk2mvp", false), Err(UNCLEAR.to_owned()));
        for to_agent in [true, false] {
            assert_eq!(typed("mv q7x.pdf w8r.pdf", to_agent), Err(TAKEN.to_owned()));
        }
    }

    #[test]
    fn the_home_inside_wsl_is_read_as_the_folder_it_is() {
        let inside = |home: Option<&str>| Places {
            wsl: Some("zr4n"),
            home: None,
            inside: home.map(str::to_owned),
        };
        let known = inside(Some("/mnt/c/q7x"));
        for word in ["~/k3v", "$HOME/k3v"] {
            assert_eq!(
                known.path(Path::new("/w8r"), word),
                known.path(Path::new("/w8r"), "/mnt/c/q7x/k3v"),
                "{word}"
            );
            assert!(!known.lost(word), "{word}");
        }
        assert!(inside(None).lost("~/k3v"));
        assert!(!inside(None).lost("k3v~"));
    }

    #[test]
    fn the_git_commands_that_throw_changes_away_are_told_from_the_rest() {
        let of = |line: &str| {
            let words: Vec<String> = line.split(' ').map(str::to_owned).collect();
            discard(&words)
        };
        for line in [
            "checkout -- q7x",
            "reset --hard",
            "restore .",
            "stash",
            "switch -f k3v",
            "rm -f q7x",
        ] {
            assert_eq!(of(line).map(|d| d.ignored), Some(false), "{line}");
        }
        assert_eq!(of("clean -fdx").map(|d| d.ignored), Some(true));
        assert_eq!(of("-C k3v -c a=b clean -fd").unwrap().at, ["k3v"]);
        for line in ["status", "log --oneline", "commit -m reset", "-C k3v diff"] {
            assert_eq!(of(line), None, "{line}");
        }
    }

    #[test]
    fn every_path_of_the_status_of_git_is_read() {
        assert_eq!(
            listed(" M q7x\0?? 吾輩は 猫.txt\0R  w8r\0k3v\0"),
            ["q7x", "吾輩は 猫.txt", "w8r", "k3v"]
        );
    }

    #[test]
    fn what_a_command_changes_is_found_before_it_runs() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        std::fs::create_dir(at("k3v")).unwrap();
        for name in ["q7x.pdf", "w8r.pdf", "k3v/q7x.pdf"] {
            std::fs::write(at(name), "").unwrap();
        }
        let found = |line: &str| {
            let mut found = touched(line, dir.path(), None);
            found.sort();
            found
        };
        let mut both = vec![at("q7x.pdf"), at("w8r.pdf")];
        both.sort();
        for line in [
            "rm *.pdf",
            "Get-ChildItem *.pdf | Move-Item -Destination k3v",
            "foreach ($f in Get-ChildItem) { Remove-Item $f }",
        ] {
            let found = found(line);
            assert!(
                both.iter().all(|one| found.contains(one)),
                "{line}: {found:?}"
            );
        }
        assert!(found("cp q7x.pdf k3v").contains(&at("k3v").join("q7x.pdf")));
        assert_eq!(found("echo y9 > w8r.pdf"), [at("w8r.pdf")]);
        assert_eq!(found("cat q7x.pdf; ls"), Vec::<PathBuf>::new());
    }
}
