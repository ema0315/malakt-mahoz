use std::path::{Path, PathBuf};

use malakt_words::say;

use crate::{download, harm};

pub const MKDIR: &str = "Blocked by the app, nothing was run: folders are made with mkdir only. Write mkdir instead. To make a file with New-Item, pass -ItemType File.";

pub const TAKEN: &str = "Blocked by the app, nothing was run: a file is never overwritten, and this command would put a file where another one is. Use another name, or a folder that does not hold that name. -Force, /Y and -f do not change this.";

pub const UNCLEAR: &str = "Blocked by the app, nothing was run: a file is never overwritten, and the app cannot tell where this command puts files. Write each move, copy or rename with its source and destination spelled out, without variables, pipes or loops.";

pub const FOLDER: &str = "backup";

pub const KEPT_MS: i64 = 90 * 24 * 60 * 60 * 1000;

const LIST: &str = "list.txt";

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
    Some(malakt_core::home::base_dir().join("tmp").join(FOLDER))
}

fn earlier_root() -> Option<PathBuf> {
    crate::tools::save_dir().map(|folder| folder.join(FOLDER))
}

fn taken_at(name: &str) -> Option<i64> {
    let (stamp, again) = name.split_once('-').unwrap_or((name, "0"));
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    stamp
        .parse()
        .ok()
        .filter(|_| digits(stamp) && digits(again))
}

pub fn expire(root: &Path, now: i64) {
    let folder = |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir());
    if !folder(root) {
        return;
    }
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let old = entry
            .file_name()
            .to_str()
            .and_then(taken_at)
            .is_some_and(|at| now.saturating_sub(at) >= KEPT_MS);
        let path = entry.path();
        let listed = std::fs::symlink_metadata(path.join(LIST)).is_ok_and(|m| m.is_file());
        if old && folder(&path) && listed {
            let _ = std::fs::remove_dir_all(path);
        }
    }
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
}

impl Places<'_> {
    fn path(&self, here: &Path, word: &str) -> PathBuf {
        let word = word.trim_matches(',');
        if let Some(home) = self.home.as_ref().filter(|_| self.wsl.is_none()) {
            for mark in ["~", "$env:userprofile", "$home", "%userprofile%"] {
                let start = word.get(..mark.len());
                if !start.is_some_and(|start| start.eq_ignore_ascii_case(mark)) {
                    continue;
                }
                let rest = &word[mark.len()..];
                if rest.is_empty() || rest.starts_with(['/', '\\']) {
                    return home.join(rest.trim_start_matches(['/', '\\']));
                }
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

pub fn touched(line: &str, dir: &Path, wsl: Option<&str>) -> Vec<PathBuf> {
    let places = Places {
        wsl,
        home: dirs::home_dir(),
    };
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
                found.extend(places.existing(&here, &target).into_iter().map(through));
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
                        found.push(through(target));
                    } else if let Some(file) = source.file_name() {
                        let inside = target.join(file);
                        if inside.exists() {
                            found.push(through(inside));
                        }
                    }
                }
                if sources.is_empty() {
                    let target = places.path(&here, into);
                    if target.is_file() {
                        found.push(through(target));
                    }
                }
            }
            unsure |= piped && sources.is_empty();
            found.extend(sources);
        } else {
            let writes = WRITERS.contains(&name) || name == "sed";
            for word in &plain {
                let held = places.existing(&here, word).into_iter();
                found.extend(held.map(|path| if writes { through(path) } else { path }));
            }
            unsure |= piped && found.len() == before;
        }
    }
    unsure
}

fn through(path: PathBuf) -> PathBuf {
    let linked = std::fs::symlink_metadata(&path).is_ok_and(|held| held.is_symlink());
    match linked {
        true => std::fs::canonicalize(&path).unwrap_or(path),
        false => path,
    }
}

fn spelled_once(path: PathBuf) -> PathBuf {
    let folder = path
        .parent()
        .and_then(|parent| std::fs::canonicalize(parent).ok());
    match (folder, path.file_name()) {
        (Some(folder), Some(name)) => folder.join(name),
        _ => path,
    }
}

fn exact_destination(flag: &str) -> bool {
    flag == "--no-target-directory"
        || (flag.len() < 6
            && flag.starts_with('-')
            && !flag.starts_with("--")
            && flag.contains('T'))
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
        if held || !self.taken.insert(spelled_once(target)) {
            return Err(TAKEN);
        }
        Ok(())
    }

    fn merge(&mut self, source: &Path, target: PathBuf) -> Result<(), &'static str> {
        if source.is_dir() && target.is_dir() {
            for entry in std::fs::read_dir(source).into_iter().flatten().flatten() {
                self.merge(&entry.path(), target.join(entry.file_name()))?;
            }
            return Ok(());
        }
        self.put(source, target)
    }
}

pub fn overwrites(line: &str, dir: &Path, wsl: Option<&str>) -> Option<&'static str> {
    let places = Places {
        wsl,
        home: dirs::home_dir(),
    };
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
            for saved in download::saved_to(name, &args) {
                let target = places.path(&here, &saved);
                plan.put(&target.join("\0"), target.clone())?;
            }
        } else if MOVERS.contains(&name) || COPIERS.contains(&name) || RENAMERS.contains(&name) {
            let renames = ["ren", "rename", "rni", "rename-item"].contains(&name);
            let fed = words.iter().any(|w| harm::program(w) == "xargs");
            let exact = ["cp", "mv", "install"].contains(&name)
                && args.iter().any(|a| exact_destination(a));
            let named: Vec<String> = args
                .iter()
                .filter(|a| !exact || !exact_destination(a))
                .cloned()
                .collect();
            let flagged = after(
                &named,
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
            if unknown(into) || sources.iter().any(|s| unknown(s)) {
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
                        && !exact
                        && (target.is_dir()
                            || plan.folders.contains(&target)
                            || into.ends_with(['/', '\\']));
                    let target = match source.file_name().filter(|_| folder) {
                        Some(file) => target.join(file),
                        None => target,
                    };
                    match exact {
                        true => plan.merge(&source, target)?,
                        false => plan.put(&source, target)?,
                    }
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
    std::fs::write(folder.join(LIST), &list)?;
    for (at, path) in paths.iter().enumerate() {
        let name = path.file_name().map_or_else(
            || "root".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        let slot = folder.join(at.to_string());
        std::fs::create_dir(&slot)?;
        copy(path, &slot.join(&name), root)?;
        list.push_str(&format!("{at}/{name}\t{}\n", path.display()));
        std::fs::write(folder.join(LIST), &list)?;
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
    let paths = touched(line, dir, wsl);
    let kept = match root {
        Some(root) => keep(&paths, root),
        None if paths.is_empty() => Ok(None),
        None => Err(std::io::ErrorKind::NotFound.into()),
    };
    kept.map_err(|e| {
        say!(
            "変える前のコピーを取れなかったので、コマンドは実行していません: {e}",
            e
        )
    })
}

pub fn note(folder: &Path) -> String {
    noted(folder, earlier_root().filter(|old| old.is_dir()).as_deref())
}

fn noted(folder: &Path, earlier: Option<&Path>) -> String {
    let mut note = format!(
        "Copies of the files as they were are in {} and its list.txt names where each came from. To undo, copy them back.",
        folder.display()
    );
    if let Some(earlier) = earlier {
        note.push_str(&format!(
            " Older copies are in the folders under {}, each with its own list.txt.",
            earlier.display()
        ));
    }
    note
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
    fn every_file_of_a_removed_folder_can_be_brought_back() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("k3vb8wza");
        let folder = dir.path().join("q7xk2mvp");
        std::fs::create_dir_all(folder.join("h3nd8wzr")).unwrap();
        std::fs::write(folder.join("y9fz3wqd"), "w8r").unwrap();
        std::fs::write(folder.join("h3nd8wzr/吾輩は猫である"), "k3v").unwrap();
        let kept = keep(std::slice::from_ref(&folder), &root).unwrap().unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        let read =
            |name: &str| std::fs::read_to_string(kept.join("0/q7xk2mvp").join(name)).unwrap();
        assert_eq!(read("y9fz3wqd"), "w8r");
        assert_eq!(read("h3nd8wzr/吾輩は猫である"), "k3v");
    }

    #[test]
    fn a_copy_is_removed_three_months_after_it_was_taken_and_not_before() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("k3vb8wza");
        let file = dir.path().join("q7xk2mvp");
        std::fs::write(&file, "w8r").unwrap();
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1);
        let held = std::fs::File::options().write(true).open(&file).unwrap();
        held.set_modified(old).unwrap();
        let before = malakt_core::now_ms();
        let kept = keep(std::slice::from_ref(&file), &root).unwrap().unwrap();
        let after = malakt_core::now_ms();
        let three_months = 90 * 24 * 60 * 60 * 1000;
        expire(&root, before + three_months - 1);
        assert!(kept.join("0/q7xk2mvp").is_file());
        expire(&root, after + three_months);
        assert!(!kept.exists());
        assert_eq!(std::fs::read_to_string(file).unwrap(), "w8r");
    }

    #[test]
    fn only_copy_folders_of_the_app_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("k3vb8wza");
        let listed = [root.join("1"), root.join("1-2"), root.join("y9")];
        for folder in listed.iter().chain([&dir.path().join("2")]) {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("list.txt"), "").unwrap();
        }
        std::fs::create_dir(root.join("3")).unwrap();
        std::fs::write(root.join("4"), "").unwrap();
        expire(&root, 4 + KEPT_MS);
        assert!(!listed[0].exists());
        assert!(!listed[1].exists());
        for left in [
            listed[2].clone(),
            dir.path().join("2"),
            root.join("3"),
            root.join("4"),
        ] {
            assert!(left.exists(), "{}", left.display());
        }
    }

    #[cfg(unix)]
    #[test]
    fn removing_old_copies_does_not_follow_links_out_of_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("q7x");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("list.txt"), "w8r").unwrap();
        let root = dir.path().join("k3v");
        std::fs::create_dir_all(root.join("1")).unwrap();
        std::fs::write(root.join("1/list.txt"), "").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("1/y9")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("2")).unwrap();
        std::os::unix::fs::symlink(&root, dir.path().join("j5n")).unwrap();
        expire(&dir.path().join("j5n"), 2 + KEPT_MS);
        assert!(root.join("1").exists());
        expire(&root, 2 + KEPT_MS);
        assert!(!root.join("1").exists());
        assert!(root.join("2").exists());
        assert_eq!(
            std::fs::read_to_string(outside.join("list.txt")).unwrap(),
            "w8r"
        );
    }

    #[test]
    fn the_bot_is_told_where_the_earlier_copies_are_too() {
        let note = noted(Path::new("q7xk2mvp"), Some(Path::new("k3vb8wza")));
        assert!(
            note.contains("q7xk2mvp") && note.contains("k3vb8wza"),
            "{note}"
        );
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
    fn an_exact_destination_and_a_second_spelling_do_not_hide_an_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["q7x", "w8r", "k3v"] {
            std::fs::create_dir(dir.path().join(folder)).unwrap();
        }
        for name in ["q7x/y9", "w8r/y9", "z42", "j5n"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let why = |line: &str| overwrites(line, dir.path(), None);
        for line in ["cp -rT q7x w8r", "cp z42 y9; cp j5n k3v/../y9"] {
            assert_eq!(why(line), Some(TAKEN), "{line}");
        }
        assert_eq!(why("cp -rT q7x k3v"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_written_through_a_link_is_the_one_copied() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("q7x");
        std::fs::write(&file, "w8r").unwrap();
        std::os::unix::fs::symlink(&file, dir.path().join("k3v")).unwrap();
        let real = std::fs::canonicalize(&file).unwrap();
        assert_eq!(touched("echo y9 > k3v", dir.path(), None), [real]);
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
        let mut both = [at("q7x.pdf"), at("w8r.pdf")];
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

    #[test]
    fn a_download_by_wget_onto_a_file_that_is_there_does_not_run() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("q7x.pdf"), "k3v8").unwrap();
        let run = |name: &str| {
            let line = format!("wget -O {name} https://q7xk2mvp.example");
            before(&line, dir.path(), None, None)
        };
        assert!(run("q7x.pdf").is_err());
        assert_eq!(run("w8r.pdf"), Ok(None));
    }

    #[test]
    fn a_download_onto_a_file_that_is_there_is_stopped_however_the_output_is_written() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("k3v")).unwrap();
        for name in ["q7x.pdf", "k3v/j5n.pdf"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let why = |line: &str| overwrites(line, dir.path(), None);
        for line in [
            "curl -o q7x.pdf https://q7xk2mvp.example",
            "curl -oq7x.pdf https://q7xk2mvp.example",
            "curl -sSLo q7x.pdf https://q7xk2mvp.example",
            "curl -sLoq7x.pdf https://q7xk2mvp.example",
            "curl --output q7x.pdf https://q7xk2mvp.example",
            "curl --output=q7x.pdf https://q7xk2mvp.example",
            "curl --output='q7x.pdf' https://q7xk2mvp.example",
            "curl -O https://q7xk2mvp.example/w8r/q7x.pdf?y9=1",
            "curl https://q7xk2mvp.example/q7x.pdf -sO",
            "curl -O q7xk2mvp.example/q7x.pdf",
            "curl --remote-name https://q7xk2mvp.example/q7x.pdf",
            "curl --remote-name-all https://q7xk2mvp.example/y9 https://q7xk2mvp.example/q7x.pdf",
            "curl -H 'Accept: w8r/y9' -O https://q7xk2mvp.example/q7x.pdf",
            "curl -o y9 https://q7xk2mvp.example -O https://q7xk2mvp.example/q7x.pdf",
            "curl -o y9 https://q7xk2mvp.example --next -o q7x.pdf https://q7xk2mvp.example",
            "curl --output-dir k3v -O https://q7xk2mvp.example/j5n.pdf",
            "curl --output-dir=k3v/ -o j5n.pdf https://q7xk2mvp.example",
            "wget -O q7x.pdf https://q7xk2mvp.example",
            "wget -Oq7x.pdf https://q7xk2mvp.example",
            "wget -qO q7x.pdf https://q7xk2mvp.example",
            "wget -qOq7x.pdf https://q7xk2mvp.example",
            "wget --output-document q7x.pdf https://q7xk2mvp.example",
            "wget --output-document=q7x.pdf https://q7xk2mvp.example",
            "wget --output-doc=q7x.pdf https://q7xk2mvp.example",
            "wget -e output_document=q7x.pdf https://q7xk2mvp.example",
            "wget --execute=output_document=q7x.pdf https://q7xk2mvp.example",
        ] {
            assert_eq!(why(line), Some(TAKEN), "{line}");
        }
        for line in [
            "curl -o w8r.pdf https://q7xk2mvp.example/q7x.pdf",
            "curl --output=w8r.pdf https://q7xk2mvp.example/q7x.pdf",
            "curl -o - https://q7xk2mvp.example/q7x.pdf",
            "curl https://q7xk2mvp.example/q7x.pdf",
            "curl -O https://q7xk2mvp.example/w8r.pdf",
            "curl -e https://q7xk2mvp.example/q7x.pdf -O https://q7xk2mvp.example/w8r.pdf",
            "curl --no-clobber -O https://q7xk2mvp.example/q7x.pdf",
            "curl --output-dir k3v -O https://q7xk2mvp.example/q7x.pdf",
            "curl --output-dir=k3v -o q7x.pdf https://q7xk2mvp.example",
            "wget --output-document=w8r.pdf https://q7xk2mvp.example/q7x.pdf",
            "wget -qO- https://q7xk2mvp.example/q7x.pdf",
            "wget https://q7xk2mvp.example/q7x.pdf",
            "wget -P k3v https://q7xk2mvp.example/j5n.pdf",
            "wget -o w8r.log https://q7xk2mvp.example/q7x.pdf",
        ] {
            assert_eq!(why(line), None, "{line}");
        }
    }

    #[test]
    fn an_empty_output_folder_or_a_file_named_as_the_separator_is_still_the_output() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["q7x.pdf", "--next"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        for line in [
            "curl --output-dir '' -o q7x.pdf https://q7xk2mvp.example",
            "curl -o --next https://q7xk2mvp.example",
            "curl --output --next https://q7xk2mvp.example",
        ] {
            assert_eq!(overwrites(line, dir.path(), None), Some(TAKEN), "{line}");
        }
    }
}
