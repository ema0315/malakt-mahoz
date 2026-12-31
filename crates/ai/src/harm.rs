use serde_json::Value;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Harm {
    #[default]
    None,
    Lasting,
    System,
}

const DELETERS: [&str; 16] = [
    "rm",
    "rmdir",
    "unlink",
    "shred",
    "srm",
    "del",
    "erase",
    "rd",
    "remove-item",
    "ri",
    "truncate",
    "clear-content",
    "clear-recyclebin",
    "wipefs",
    "format",
    "diskpart",
];
const WINDOWS_FLAGGED: [&str; 5] = ["del", "erase", "rd", "rmdir", "format"];
const MOVERS: [&str; 7] = [
    "mv",
    "move",
    "ren",
    "rename",
    "move-item",
    "rename-item",
    "mi",
];
const COPIERS: [&str; 6] = ["cp", "copy", "copy-item", "xcopy", "install", "ln"];
const WRITERS: [&str; 4] = ["tee", "set-content", "out-file", "add-content"];
const BEFORE: [&str; 10] = [
    "sudo", "doas", "env", "nohup", "time", "nice", "command", "exec", "xargs", "timeout",
];
const SHELLS: [&str; 7] = ["sh", "bash", "zsh", "fish", "pwsh", "powershell", "cmd"];
const RUNS_TEXT: [&str; 3] = ["eval", "iex", "invoke-expression"];
const SCRIPTS: [&str; 6] = ["python", "python3", "node", "perl", "ruby", "deno"];
const SCRIPT_DELETES: [&str; 8] = [
    "rmtree",
    "os.remove",
    "unlink",
    "rmsync",
    "rmdir",
    "rm_rf",
    "fileutils.rm",
    "file.delete",
];
const PAGE_WORDS: [&str; 11] = [
    "delete", "remove", "clear", "destroy", "discard", "erase", "trash", "drop", "purge", "wipe",
    "reset",
];
const PAGE_KEYS: [&str; 6] = ["action", "op", "operation", "type", "command", "mode"];

#[derive(Debug, Clone, Copy)]
pub struct Places<'a> {
    pub home: Option<&'a str>,
    pub scratch: Option<&'a str>,
}

const FILE_DELETERS: [&str; 8] = [
    "rm",
    "rmdir",
    "unlink",
    "del",
    "erase",
    "rd",
    "remove-item",
    "ri",
];

pub(crate) fn first_program(words: &[String]) -> Option<usize> {
    words.iter().position(|word| {
        let skipped = BEFORE.contains(&program(word).as_str())
            || word.starts_with('-')
            || word.contains('=')
            || word
                .chars()
                .all(|c| c.is_ascii_digit() || "smhd.".contains(c))
                && word.contains(|c: char| c.is_ascii_digit());
        !skipped
    })
}

pub struct Started {
    pub program: String,
    pub at: usize,
    pub words: Vec<String>,
}

pub fn started(line: &str) -> Vec<Started> {
    let parts = parts(line).into_iter();
    parts
        .filter_map(|words| {
            let at = first_program(&words)?;
            let program = program(&words[at]);
            Some(Started { program, at, words })
        })
        .collect()
}

pub fn deletes_files(line: &str) -> bool {
    parts(line).iter().any(|words| {
        let Some(start) = first_program(words) else {
            return false;
        };
        let name = program(&words[start]);
        if SHELLS.contains(&name.as_str()) {
            let inner: Vec<&str> = words[start + 1..]
                .iter()
                .map(String::as_str)
                .filter(|w| !w.starts_with('-') && !matches!(*w, "/c" | "/k"))
                .collect();
            return deletes_files(&inner.join(" "));
        }
        FILE_DELETERS.contains(&name.as_str())
    })
}

pub fn command(line: &str, places: Places) -> Harm {
    command_in(None, line, places)
}

pub fn command_in(dir: Option<&str>, line: &str, places: Places) -> Harm {
    let written_out = !line.contains(['{', '`']) && !line.contains("$(");
    let places = Places {
        scratch: places.scratch.filter(|_| written_out),
        ..places
    };
    weigh(line, dir.map(plain), places, 0)
}

fn weigh(line: &str, mut here: Option<String>, places: Places, depth: u8) -> Harm {
    let mut worst = Harm::None;
    if line.to_lowercase().contains("::delete(") {
        worst = Harm::Lasting;
    }
    for part in parts(line) {
        worst = worst.max(one(&part, &mut here, places, depth));
    }
    worst
}

fn one(words: &[String], here: &mut Option<String>, places: Places, depth: u8) -> Harm {
    let home = places.home;
    let at = |path: &str| under(here.as_deref(), path);
    let touches = |path: &str| {
        if system_path(&at(path), home) {
            Harm::System
        } else {
            Harm::None
        }
    };
    let mut worst = Harm::None;
    let mut rest: Vec<String> = Vec::new();
    let mut words_left = words.iter().map(String::as_str);
    while let Some(word) = words_left.next() {
        if word == ">" {
            if let Some(target) = words_left.next() {
                worst = worst.max(touches(target));
            }
        } else {
            rest.push(word.to_owned());
        }
    }
    let Some(start) = first_program(&rest) else {
        return worst;
    };
    let name = program(&rest[start]);
    let args: Vec<&str> = rest[start + 1..].iter().map(String::as_str).collect();
    let args = args.as_slice();
    let lower: Vec<String> = args.iter().map(|a| a.to_lowercase()).collect();
    let has = |flag: &str| lower.iter().any(|a| a == flag);
    let windows = WINDOWS_FLAGGED.contains(&name.as_str());
    let mut ended = false;
    let targets: Vec<&str> = args
        .iter()
        .copied()
        .filter(|a| {
            if !ended && *a == "--" {
                ended = true;
                return false;
            }
            ended || !(a.starts_with('-') || (windows && a.starts_with('/') && a.len() <= 4))
        })
        .collect();
    let each = |list: Vec<&str>| list.into_iter().map(&touches).max().unwrap_or(Harm::None);
    let found = match name.as_str() {
        "cd" | "chdir" | "pushd" | "set-location" => {
            if let Some(to) = targets.first() {
                *here = Some(at(to));
            }
            Harm::None
        }
        "wsl" => {
            let from = lower
                .iter()
                .position(|a| a == "--" || a == "-e" || a == "--exec")
                .map_or(0, |i| i + 1);
            nested(&args[from.min(args.len())..], here.clone(), places, depth)
        }
        shell if SHELLS.contains(&shell) => {
            let from = lower.iter().position(|a| {
                matches!(a.as_str(), "/c" | "/k" | "-command")
                    || (a.starts_with('-') && !a.starts_with("--") && a.ends_with('c'))
            });
            from.map_or(Harm::None, |i| {
                nested(&args[i + 1..], here.clone(), places, depth)
            })
        }
        text if RUNS_TEXT.contains(&text) => nested(args, here.clone(), places, depth),
        script if SCRIPTS.contains(&script) => {
            let code = lower.join(" ");
            if SCRIPT_DELETES.iter().any(|d| code.contains(d)) {
                Harm::Lasting
            } else {
                Harm::None
            }
        }
        "find" => {
            let runs = args
                .iter()
                .position(|a| matches!(*a, "-exec" | "-execdir" | "-ok"));
            let deletes = has("-delete")
                || runs
                    .and_then(|i| args.get(i + 1))
                    .is_some_and(|p| DELETERS.contains(&program(p).as_str()));
            if deletes {
                let roots = args.iter().copied().take_while(|a| !a.starts_with('-'));
                each(roots.collect()).max(Harm::Lasting)
            } else {
                Harm::None
            }
        }
        "git" => {
            let dry = has("-n") || has("--dry-run");
            let lost = (has("clean") && !dry)
                || (has("reset") && has("--hard"))
                || (has("checkout") && has("--"))
                || (has("restore") && !has("--staged"))
                || (has("stash") && (has("drop") || has("clear")));
            if lost {
                Harm::Lasting
            } else {
                Harm::None
            }
        }
        "gh" if has("delete") => Harm::Lasting,
        "rsync" if lower.iter().any(|a| a.starts_with("--delete")) => Harm::Lasting,
        "robocopy" if has("/mir") || has("/purge") => Harm::Lasting,
        "dd" => args
            .iter()
            .find_map(|a| a.strip_prefix("of="))
            .map_or(Harm::None, |to| touches(to).max(Harm::Lasting)),
        deleter if DELETERS.contains(&deleter) || deleter.starts_with("mkfs") => {
            let fed = words.iter().any(|word| program(word) == "xargs");
            let only_scratch = !fed
                && !targets.is_empty()
                && targets
                    .iter()
                    .all(|path| scratch_path(path, places.scratch));
            match each(targets.clone()) {
                Harm::None if only_scratch => Harm::None,
                found => found.max(Harm::Lasting),
            }
        }
        mover if MOVERS.contains(&mover) => each(targets.clone()),
        copier if COPIERS.contains(&copier) => each(targets.last().copied().into_iter().collect()),
        writer if WRITERS.contains(&writer) => each(targets.clone()),
        _ => Harm::None,
    };
    worst.max(found)
}

fn nested(args: &[&str], here: Option<String>, places: Places, depth: u8) -> Harm {
    if depth >= 3 {
        return Harm::Lasting;
    }
    weigh(&args.join(" "), here, places, depth + 1)
}

pub(crate) fn parts(line: &str) -> Vec<Vec<String>> {
    let mut parts = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if let Some(open) = quote {
            if c == open {
                quote = None;
            } else {
                word.get_or_insert_default().push(c);
            }
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            '\\' if chars.peek() == Some(&' ') => {
                word.get_or_insert_default().extend(chars.next());
            }
            ' ' | '\t' => words.extend(word.take()),
            '>' => {
                let stream = word.as_deref().is_some_and(|w| w == "1" || w == "2");
                if stream {
                    word = None;
                }
                words.extend(word.take());
                while chars.next_if(|n| *n == '>').is_some() {}
                let joined = chars.next_if_eq(&'&').is_some();
                let mut stream_only = joined && chars.next_if_eq(&'-').is_some();
                while joined && chars.next_if(char::is_ascii_digit).is_some() {
                    stream_only = true;
                }
                if !stream_only {
                    words.push(">".into());
                }
            }
            ';' | '&' | '|' | '\n' | '\r' | '(' | ')' | '{' | '}' | '`' => {
                words.extend(word.take());
                if !words.is_empty() {
                    parts.push(std::mem::take(&mut words));
                }
            }
            _ => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    if !words.is_empty() {
        parts.push(words);
    }
    parts
}

pub(crate) fn program(word: &str) -> String {
    let name = word
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(word)
        .to_lowercase();
    name.strip_suffix(".exe").map(str::to_owned).unwrap_or(name)
}

fn plain(path: &str) -> String {
    let mut text = path.replace('\\', "/").to_lowercase();
    for (from, to) in [
        ("${home}", "~"),
        ("$home", "~"),
        ("$env:userprofile", "~"),
        ("%userprofile%", "~"),
        ("$env:systemroot", "c:/windows"),
        ("$env:windir", "c:/windows"),
        ("%systemroot%", "c:/windows"),
        ("%windir%", "c:/windows"),
        ("$env:programfiles", "c:/program files"),
        ("%programfiles%", "c:/program files"),
        ("$env:programdata", "c:/programdata"),
        ("%programdata%", "c:/programdata"),
        ("$env:systemdrive", "c:"),
        ("%systemdrive%", "c:"),
    ] {
        text = text.replace(from, to);
    }
    if let Some(rest) = text.strip_prefix("/mnt/") {
        let (drive, inside) = rest.split_once('/').unwrap_or((rest, ""));
        if drive.len() == 1 {
            text = format!("{drive}:/{inside}");
        }
    }
    text
}

fn rooted(path: &str) -> bool {
    path.starts_with('/') || path.starts_with('~') || path.get(1..2) == Some(":")
}

fn under(here: Option<&str>, path: &str) -> String {
    let path = plain(path);
    match here {
        Some(here) if !rooted(&path) => format!("{}/{path}", here.trim_end_matches('/')),
        _ => path,
    }
}

fn tidy(path: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    for piece in path.split('/') {
        match piece {
            "" | "." => {}
            ".." => {
                kept.pop();
            }
            _ => kept.push(piece),
        }
    }
    while kept
        .last()
        .is_some_and(|last| matches!(*last, "*" | "*.*" | ".*" | "**"))
    {
        kept.pop();
    }
    let joined = kept.join("/");
    if path.starts_with('/') {
        format!("/{joined}")
    } else {
        joined
    }
}

fn resolved(path: &str) -> Option<String> {
    let path = std::path::Path::new(path);
    let real = std::fs::canonicalize(path.is_absolute().then_some(path)?).ok()?;
    let real = real.to_string_lossy().into_owned();
    Some(real.strip_prefix(r"\\?\").unwrap_or(&real).to_owned())
}

fn real_path(path: &str) -> Option<String> {
    resolved(path).map(|real| plain(&real))
}

fn cased(path: &str) -> String {
    if cfg!(windows) {
        plain(path)
    } else {
        path.to_owned()
    }
}

pub fn scratch_path(path: &str, scratch: Option<&str>) -> bool {
    let Some(scratch) = scratch else {
        return false;
    };
    let written = cased(path);
    if !rooted(&written) || written.contains(['$', '%']) {
        return false;
    }
    let (folders, name) = written.rsplit_once('/').unwrap_or(("", &written));
    let wild = |text: &str| text.contains(['*', '?', '[']);
    if wild(folders) {
        return false;
    }
    let roots = [
        Some(tidy(&cased(scratch))),
        resolved(scratch).map(|real| cased(&real)),
    ];
    let within = |path: &str| {
        roots.iter().flatten().any(|root| {
            path.strip_prefix(root.as_str()).is_some_and(|rest| {
                let (profile, inside) = rest.split_once('/').unwrap_or((rest, ""));
                (profile.is_empty() || profile.starts_with('-'))
                    && inside.split('/').next() == Some("tmp")
            })
        })
    };
    let followed = match path.rsplit_once(['/', '\\']) {
        Some((parent, _)) if wild(name) => parent,
        _ => path,
    };
    within(&tidy(&written)) && resolved(followed).is_none_or(|real| within(&tidy(&cased(&real))))
}

pub fn system_path(path: &str, home: Option<&str>) -> bool {
    let written = plain(path);
    if !rooted(&written) {
        return false;
    }
    let home = home.map(plain).map(|home| tidy(&home));
    let real = real_path(path);
    std::iter::once(written)
        .chain(real)
        .any(|path| guarded(&tidy(&path), home.as_deref()))
}

fn guarded(path: &str, home: Option<&str>) -> bool {
    let inside = |root: &str| {
        path.strip_prefix(root)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    if path == "~" || Some(path) == home {
        return true;
    }
    if path.get(1..2) == Some(":") {
        let rest = path[2..].trim_start_matches('/');
        let pieces: Vec<&str> = rest.split('/').collect();
        return match pieces[0] {
            "" => true,
            "windows" => pieces.get(1) != Some(&"temp") || pieces.len() < 3,
            "program files"
            | "program files (x86)"
            | "programdata"
            | "boot"
            | "efi"
            | "recovery"
            | "system volume information"
            | "$recycle.bin" => true,
            "users" => pieces.len() <= 2,
            _ => false,
        };
    }
    if matches!(
        path,
        "/" | "/home" | "/users" | "/mnt" | "/root" | "/opt" | "/applications" | "/usr/local"
    ) {
        return true;
    }
    let pieces: Vec<&str> = path.split('/').collect();
    if pieces.len() == 3 && matches!(pieces[1], "home" | "users") {
        return true;
    }
    let spared = [
        "/dev/null",
        "/dev/stdout",
        "/dev/stderr",
        "/dev/tty",
        "/dev/shm",
        "/var/tmp",
        "/var/folders",
        "/private/var/tmp",
        "/private/var/folders",
        "/usr/local",
    ];
    if spared.iter().any(|root| inside(root)) {
        return false;
    }
    [
        "/bin",
        "/sbin",
        "/boot",
        "/dev",
        "/etc",
        "/lib",
        "/lib32",
        "/lib64",
        "/proc",
        "/sys",
        "/usr",
        "/var",
        "/system",
        "/library",
        "/private/etc",
        "/private/var",
    ]
    .iter()
    .any(|root| inside(root))
}

fn words_of(text: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut after_lower = false;
    for c in text.chars() {
        if !c.is_alphanumeric() || (c.is_uppercase() && after_lower) {
            words.push(String::new());
        }
        after_lower = c.is_lowercase();
        if c.is_alphanumeric() {
            words
                .last_mut()
                .into_iter()
                .for_each(|w| w.extend(c.to_lowercase()));
        }
    }
    words.retain(|w| !w.is_empty());
    words
}

fn says_delete(text: &str) -> bool {
    text.contains("削除")
        || text.contains("消去")
        || words_of(text)
            .iter()
            .any(|w| PAGE_WORDS.contains(&w.as_str()))
}

pub fn page_tool(args: &Value) -> bool {
    let name = args.get("name").and_then(Value::as_str);
    name.is_some_and(says_delete)
        || PAGE_KEYS
            .iter()
            .filter_map(|key| args["input"].get(key).and_then(Value::as_str))
            .any(says_delete)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HOME: Option<&str> = Some("/home/q7xk2mvp");

    fn of(line: &str) -> Harm {
        let places = Places {
            home: HOME,
            scratch: Some("/tmp/malakt-mahoz-staged-7"),
        };
        command(line, places)
    }

    #[test]
    fn a_command_that_deletes_files_is_told_apart_from_other_losses() {
        for line in [
            "rm -rf /y9fz3wqd",
            "if (Test-Path -LiteralPath $a) { Remove-Item -LiteralPath $a -Recurse -Force }; New-Item $a",
            "sudo rm k3vb8wza",
            "cmd /c del /q k3vb8wza",
            "bash -lc 'rm k3vb8wza'",
        ] {
            assert!(deletes_files(line), "{line}");
        }
        for line in [
            "git reset --hard",
            "git rm k3vb8wza",
            "wsl -- rm k3vb8wza",
            "echo rm",
            "New-Item -ItemType Directory k3vb8wza",
        ] {
            assert!(!deletes_files(line), "{line}");
        }
    }

    #[test]
    fn the_temporary_files_of_the_app_are_removed_freely() {
        for line in [
            "rm /tmp/malakt-mahoz-staged-7/tmp/k3v",
            "rm -rf /tmp/malakt-mahoz-staged-7-q7x/tmp/*",
            "cd /tmp/y9 && rm -rf '/tmp/malakt-mahoz-staged-7/tmp/k 3v'",
        ] {
            assert_eq!(of(line), Harm::None, "{line}");
        }
        for line in [
            "rm /tmp/malakt-mahoz-staged-7/k3v /tmp/y9",
            "rm /tmp/malakt-mahoz-staged-77/k3v",
            "rm /tmp/malakt-mahoz-staged-7/../k3v",
            "rm /tmp/malakt-mahoz-staged-7/$q7x",
            "rm /tmp/malakt-mahoz-staged-7/{a,b}",
            "rm /tmp/malakt-mahoz-staged-7/*/k3v",
            "cd /tmp/malakt-mahoz-staged-7 && rm k3v",
            "rm -rf /tmp/malakt-mahoz-staged-7",
            "rm /tmp/malakt-mahoz-staged-7/k3v",
            "rm -rf /tmp/malakt-mahoz-staged-7/*",
            "rm -- /tmp/malakt-mahoz-staged-7/tmp/k3v -q7x",
            "q7x | xargs rm /tmp/malakt-mahoz-staged-7/k3v",
        ] {
            assert_eq!(of(line), Harm::Lasting, "{line}");
        }
    }

    #[test]
    fn a_command_that_removes_cannot_be_taken_back() {
        for line in [
            "rm k3vb8wza",
            "cd /home/q7xk2mvp/y9 && rm -rf k3vb8wza",
            "sudo -E rm k3vb8wza",
            "q7x | xargs rm",
            "bash -lc 'rm k3vb8wza'",
            "powershell -Command \"Remove-Item -Recurse k3vb8wza\"",
            "cmd /c del /q k3vb8wza",
            "find . -name q7x -delete",
            "find . -exec rm {} +",
            "git clean -fd",
            "git reset --hard",
            "gh repo delete q7x/k3v",
            "python3 -c 'import shutil; shutil.rmtree(\"k3v\")'",
            "rsync -a --delete a/ b/",
        ] {
            assert_eq!(of(line), Harm::Lasting, "{line}");
        }
        for line in [
            "ls -la",
            "echo rm",
            "grep -r 'rm -rf' .",
            "git clean -n",
            "git restore --staged k3v",
            "cat /etc/hosts",
            "cp /etc/hosts ./k3v",
            "q7x 2>&1 > /dev/null",
            "q7x > k3v",
        ] {
            assert_eq!(of(line), Harm::None, "{line}");
        }
    }

    #[test]
    fn the_system_and_a_whole_drive_or_home_are_not_touched() {
        for line in [
            "rm -rf /",
            "rm -rf /*",
            "rm -rf ~",
            "rm -rf ~/*",
            "rm -rf $HOME/",
            "rm -rf /home/q7xk2mvp",
            "rm /etc/k3v",
            "rm -rf /usr/../etc",
            "cd /etc && rm k3v",
            "mv /usr/bin/k3v .",
            "echo q > /etc/k3v",
            "Remove-Item -Recurse C:\\Windows\\System32",
            "rd /s /q C:\\",
            "del \"C:\\Program Files\\k3v\"",
            "rm -rf /mnt/c/Windows",
            "rm -rf /mnt/c/Users/q7xk2mvp",
            "wsl -- rm -rf /mnt/c",
        ] {
            assert_eq!(of(line), Harm::System, "{line}");
        }
        for line in [
            "rm -rf /home/q7xk2mvp/k3v",
            "rm -rf ~/k3v",
            "rm -rf /tmp/k3v",
            "rm /var/tmp/k3v",
            "rm -rf C:\\Users\\q7xk2mvp\\k3v",
            "rm /mnt/d/k3v",
        ] {
            assert_eq!(of(line), Harm::Lasting, "{line}");
        }
    }

    #[test]
    fn a_program_named_with_the_letters_of_a_duration_is_read() {
        assert_eq!(of("dd if=/dev/zero of=/dev/sda"), Harm::System);
        assert_eq!(of("sh -c 'rm k3vb8wza'"), Harm::Lasting);
        assert_eq!(of("timeout 5s rm k3vb8wza"), Harm::Lasting);
    }

    #[test]
    fn a_command_is_read_from_the_folder_it_runs_in() {
        let places = Places {
            home: HOME,
            scratch: None,
        };
        for line in ["rm hosts", "bash -c 'rm hosts'", "echo q > hosts"] {
            assert_eq!(
                command_in(Some("/etc"), line, places),
                Harm::System,
                "{line}"
            );
        }
    }

    #[cfg(unix)]
    fn link(to: &std::path::Path, at: &std::path::Path) {
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    #[cfg(windows)]
    fn link(to: &std::path::Path, at: &std::path::Path) {
        std::os::windows::fs::symlink_dir(to, at).unwrap();
    }

    #[test]
    fn the_temporary_folder_is_told_by_its_letter_case_and_links() {
        let root = std::env::temp_dir().join(format!("q7xk2mvp-{}", malakt_core::new_id()));
        std::fs::create_dir_all(root.join("tmp")).unwrap();
        std::fs::create_dir_all(root.join("k3v")).unwrap();
        link(&root.join("k3v"), &root.join("tmp").join("y9"));
        let text = root.to_string_lossy().into_owned();
        let within = |path: String| scratch_path(&path, Some(&text));
        assert!(within(format!("{text}/tmp/k3v")));
        assert!(within(format!("{text}/tmp/*")));
        let upper = format!("{}/tmp/k3v", text.to_uppercase());
        assert_eq!(within(upper), cfg!(windows));
        assert!(!within(format!("{text}/tmp/y9/*")));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_page_tool_is_told_by_its_name_or_action() {
        for args in [
            json!({"name": "delete_layer"}),
            json!({"name": "removeLayer"}),
            json!({"name": "clear-canvas"}),
            json!({"name": "レイヤーを削除"}),
            json!({"name": "layers", "input": {"action": "delete"}}),
        ] {
            assert!(page_tool(&args), "{args}");
        }
        for args in [
            json!({"name": "add_layer"}),
            json!({"name": "dropdown_list", "input": {"q7x": "delete"}}),
        ] {
            assert!(!page_tool(&args), "{args}");
        }
    }
}
