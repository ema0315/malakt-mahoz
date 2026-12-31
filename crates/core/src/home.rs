use malakt_words::say;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const APP_NAME: &str = "Malakt Mahoz";
pub const APP_ID: &str = "io.github.ema0315.malakt-mahoz";
pub const ENV: &str = "MALAKT_MAHOZ_PROFILE";
pub const ENV_DATA: &str = "MALAKT_MAHOZ_DATA";
pub const ENV_DB: &str = "MALAKT_MAHOZ_DB";
pub const ARG: &str = "--profile";
pub const DATA_FILE: &str = "data.sqlite3";
pub const FRONT: &str = "front";

const DATA_DIR: &str = "malakt-mahoz";
const DIR: &str = "profiles";
const OPEN: &str = "open-";
const ASKED: &str = ".asked";

pub const APP_BINARY: &str = "malakt-mahoz";
pub const TERMINAL_BINARY: &str = "malakt";
pub const OPEN_APP: &str = "app";

const APP_COMMANDS: &[&str] = &[
    "mcp",
    "api",
    "language",
    "workspaces",
    "people",
    "tasks",
    "task",
    "call",
    "redeem",
    "ticket",
];

const TERMINAL_COMMANDS: &[&str] = &[
    "add",
    "list",
    "show",
    "done",
    "-p",
    "prefix",
    "stop",
    "update",
    "version",
    "--version",
    "-V",
    "--help",
    "-h",
    "help",
];

pub fn runs_in_app(command: &str) -> bool {
    APP_COMMANDS.contains(&command)
}

pub fn runs_in_terminal(command: &str) -> bool {
    TERMINAL_COMMANDS.contains(&command)
}

pub fn beside_this(name: &str) -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let exe = exe.canonicalize().unwrap_or(exe);
    Ok(exe.with_file_name(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
}

pub fn hand_to(name: &str, args: &[String]) -> Result<std::convert::Infallible, String> {
    let failed = |e: std::io::Error| say!("{name} を起動できませんでした: {e}", name, e);
    let mut command = std::process::Command::new(beside_this(name).map_err(failed)?);
    command.args(args);
    #[cfg(unix)]
    {
        Err(failed(std::os::unix::process::CommandExt::exec(
            &mut command,
        )))
    }
    #[cfg(not(unix))]
    {
        let status = command.status().map_err(failed)?;
        std::process::exit(status.code().unwrap_or(1))
    }
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

pub fn current_id() -> String {
    std::env::var(ENV)
        .ok()
        .filter(|id| valid_id(id))
        .unwrap_or_default()
}

pub fn take_arg(args: &mut Vec<String>) -> Result<Option<String>, String> {
    let Some(at) = args.iter().position(|a| a == ARG) else {
        return Ok(None);
    };
    if at + 1 >= args.len() {
        return Err(say!("{ARG} のあとにプロファイルの ID がありません", ARG));
    }
    let id = args.remove(at + 1);
    args.remove(at);
    if !id.is_empty() && !valid_id(&id) {
        return Err(say!("プロファイルの ID「{id}」が正しくありません", id));
    }
    Ok(Some(id))
}

fn usual_base() -> PathBuf {
    if let Some(dir) = std::env::var_os(ENV_DATA).filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(DATA_DIR)
}

pub fn usual_database() -> PathBuf {
    database_in(&usual_base(), &current_id())
}

pub fn base_dir() -> PathBuf {
    if std::env::var_os(ENV_DATA).is_some_and(|d| !d.is_empty()) {
        return usual_base();
    }
    if let Some(db) = std::env::var_os(ENV_DB).filter(|d| !d.is_empty()) {
        if let Some(parent) = Path::new(&db).parent() {
            return parent.to_owned();
        }
    }
    usual_base()
}

pub const SYNC_LINK: &str = "malakt-mahoz://sync";

pub fn ask_open(dir: &Path, url: &str) -> std::io::Result<()> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let name = format!("{OPEN}{now:020}-{count:020}-{}", std::process::id());
    let writing = dir.join(format!("{name}.writing"));
    std::fs::write(&writing, url)?;
    std::fs::rename(writing, dir.join(format!("{name}{ASKED}")))?;
    std::fs::write(dir.join(FRONT), now.to_string())
}

pub fn take_opens(dir: &Path) -> Vec<String> {
    let mut asked: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with(OPEN) && name.ends_with(ASKED)
        })
        .map(|entry| entry.path())
        .collect();
    asked.sort();
    asked
        .into_iter()
        .filter_map(|path| {
            let url = std::fs::read_to_string(&path).ok()?;
            std::fs::remove_file(path).ok()?;
            Some(url)
        })
        .collect()
}

pub fn dir_in(base: &Path, id: &str) -> PathBuf {
    if id.is_empty() {
        base.to_owned()
    } else {
        base.join(DIR).join(id)
    }
}

pub fn database_in(base: &Path, id: &str) -> PathBuf {
    dir_in(base, id).join(DATA_FILE)
}

pub fn databases_in(base: &Path) -> Vec<PathBuf> {
    let profiles = std::fs::read_dir(base.join(DIR)).into_iter().flatten();
    let mut found: Vec<PathBuf> = profiles
        .flatten()
        .map(|dir| dir.path().join(DATA_FILE))
        .chain([base.join(DATA_FILE)])
        .filter(|db| db.exists())
        .collect();
    found.sort();
    found
}

pub fn never_used(base: &Path, db: &Path) -> bool {
    !db.exists() && !database_in(base, "").exists()
}

pub fn key_service_of(id: &str) -> String {
    if id.is_empty() {
        "malakt-mahoz".to_owned()
    } else {
        format!("malakt-mahoz.{id}")
    }
}

pub fn choose(args: &mut Vec<String>) -> Result<String, String> {
    if let Some(id) = take_arg(args)? {
        std::env::set_var(ENV_DATA, base_dir());
        std::env::remove_var(ENV_DB);
        std::env::set_var(ENV, id);
    }
    Ok(current_id())
}

pub fn database_path() -> PathBuf {
    if let Some(path) = std::env::var_os(ENV_DB) {
        return PathBuf::from(path);
    }
    let base = base_dir();
    let id = current_id();
    let dir = dir_in(&base, &id);
    let _ = std::fs::create_dir_all(&dir);
    let moved_here = id.is_empty() && std::env::var_os(ENV_DATA).is_none();
    if let Some(old) = dirs::data_dir()
        .map(|old| old.join(DATA_DIR))
        .filter(|_| moved_here)
    {
        if let Err(error) = move_database(&old, &dir) {
            let said = say!(
                "データベースを {old} から {new} へ移せませんでした: {error}",
                old = old.display(),
                new = dir.display(),
                error
            );
            eprintln!("{said}");
            return old.join(DATA_FILE);
        }
    }
    dir.join(DATA_FILE)
}

pub fn move_database(old: &Path, new: &Path) -> std::io::Result<()> {
    if old == new || !old.join(DATA_FILE).exists() || new.join(DATA_FILE).exists() {
        return Ok(());
    }
    let names = [
        format!("{DATA_FILE}-wal"),
        format!("{DATA_FILE}-shm"),
        DATA_FILE.to_owned(),
    ];
    let mut moved: Vec<&String> = Vec::new();
    for name in &names {
        let from = old.join(name);
        if !from.exists() {
            continue;
        }
        let result = std::fs::rename(&from, new.join(name)).or_else(|_| {
            std::fs::copy(&from, new.join(name)).and_then(|_| std::fs::remove_file(&from))
        });
        if let Err(error) = result {
            for name in moved {
                let _ = std::fs::rename(new.join(name), old.join(name));
            }
            let _ = std::fs::remove_file(new.join(name));
            return Err(error);
        }
        moved.push(name);
    }
    Ok(())
}

pub fn running_file(db: &Path) -> PathBuf {
    let mut name = db.file_name().unwrap_or_default().to_os_string();
    name.push(".running");
    db.with_file_name(name)
}

pub fn held(db: &Path) -> bool {
    let Ok(file) = File::open(running_file(db)) else {
        return false;
    };
    matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
}

pub struct AppClosed(#[allow(dead_code)] File);

pub fn while_app_closed(db: &Path) -> std::io::Result<Option<AppClosed>> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(running_file(db))?;
    match file.try_lock_shared() {
        Ok(()) => Ok(Some(AppClosed(file))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_command_is_run_by_one_of_the_two_programs() {
        for command in APP_COMMANDS {
            assert!(runs_in_app(command) && !runs_in_terminal(command));
        }
        for command in TERMINAL_COMMANDS {
            assert!(runs_in_terminal(command) && !runs_in_app(command));
        }
        assert!(!runs_in_app(OPEN_APP) && !runs_in_terminal(OPEN_APP));
    }

    #[test]
    fn what_was_asked_to_open_is_handed_over_once() {
        let dir = tempfile::tempdir().unwrap();
        assert!(take_opens(dir.path()).is_empty());
        for url in ["malakt-mahoz://task/w4n8", "malakt-mahoz://pomodoro"] {
            ask_open(dir.path(), url).unwrap();
        }
        assert!(dir.path().join(FRONT).exists());
        assert_eq!(
            take_opens(dir.path()),
            ["malakt-mahoz://task/w4n8", "malakt-mahoz://pomodoro"]
        );
        assert!(take_opens(dir.path()).is_empty());
    }

    #[test]
    fn what_is_still_being_written_is_left_until_it_is_whole() {
        let dir = tempfile::tempdir().unwrap();
        let writing = dir.path().join("open-q7xk2mvp.writing");
        std::fs::write(&writing, "malakt-mahoz://ta").unwrap();
        assert!(take_opens(dir.path()).is_empty());
        std::fs::write(&writing, "malakt-mahoz://task/w4n8").unwrap();
        std::fs::rename(writing, dir.path().join("open-q7xk2mvp.asked")).unwrap();
        assert_eq!(take_opens(dir.path()), ["malakt-mahoz://task/w4n8"]);
    }

    #[test]
    fn every_link_asked_while_being_taken_arrives_whole_and_once() {
        let dir = tempfile::tempdir().unwrap();
        let asked: Vec<String> = (0..200)
            .map(|n| format!("malakt-mahoz://task/w4n8{n}"))
            .collect();
        let mut taken = Vec::new();
        std::thread::scope(|scope| {
            let asking = scope.spawn(|| {
                for url in &asked {
                    ask_open(dir.path(), url).unwrap();
                }
            });
            while !asking.is_finished() {
                taken.extend(take_opens(dir.path()));
            }
        });
        taken.extend(take_opens(dir.path()));
        let mut expected = asked;
        expected.sort();
        taken.sort();
        assert_eq!(taken, expected);
    }

    #[test]
    fn the_app_waits_to_start_while_someone_relies_on_it_being_closed() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join(DATA_FILE);
        let closed = while_app_closed(&db).unwrap();
        assert!(closed.is_some());
        assert!(!held(&db));
        let app = File::open(running_file(&db)).unwrap();
        assert!(app.try_lock().is_err());
        drop(closed);
        app.try_lock().unwrap();
        assert!(held(&db));
        assert!(while_app_closed(&db).unwrap().is_none());
    }

    #[test]
    fn only_the_first_database_on_the_computer_counts_as_never_used() {
        let base = tempfile::tempdir().unwrap();
        let usual = database_in(base.path(), "");
        let other = database_in(base.path(), "k9");
        assert!(never_used(base.path(), &usual));
        assert!(never_used(base.path(), &other));
        std::fs::write(&usual, "").unwrap();
        assert!(!never_used(base.path(), &usual));
        assert!(!never_used(base.path(), &other));
    }

    #[test]
    fn the_databases_of_all_profiles_are_listed() {
        let base = tempfile::tempdir().unwrap();
        assert!(databases_in(base.path()).is_empty());
        let mut made = ["", "k9", "w4n8"].map(|id| database_in(base.path(), id));
        for db in &made {
            std::fs::create_dir_all(db.parent().unwrap()).unwrap();
            std::fs::write(db, "").unwrap();
        }
        std::fs::create_dir_all(dir_in(base.path(), "z3")).unwrap();
        made.sort();
        assert_eq!(databases_in(base.path()), made);
    }

    #[test]
    fn a_profile_has_its_own_database_and_keys() {
        let base = Path::new("base");
        assert_eq!(database_in(base, ""), base.join(DATA_FILE));
        assert_eq!(
            database_in(base, "k9"),
            base.join(DIR).join("k9").join(DATA_FILE)
        );
        assert_eq!(key_service_of("k9"), "malakt-mahoz.k9");
        let mut args = vec!["add".to_owned(), ARG.to_owned(), "k9".to_owned()];
        assert_eq!(take_arg(&mut args), Ok(Some("k9".to_owned())));
        assert_eq!(args, ["add"]);
    }

    #[test]
    fn the_usual_database_is_a_data_file() {
        assert!(usual_database().ends_with(DATA_FILE));
    }

    #[test]
    fn the_old_database_moves_only_where_there_is_none_yet() {
        let dir = tempfile::tempdir().unwrap();
        let [old, new] = ["q7xk2m", "t4hz9w"].map(|name| dir.path().join(name));
        for (folder, text) in [(&old, "w4n9zt"), (&new, "m5zx82")] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join(DATA_FILE), text).unwrap();
        }
        let read = |folder: &Path| std::fs::read_to_string(folder.join(DATA_FILE)).ok();
        move_database(&old, &new).unwrap();
        assert_eq!(read(&old).as_deref(), Some("w4n9zt"));
        assert_eq!(read(&new).as_deref(), Some("m5zx82"));
        std::fs::remove_file(new.join(DATA_FILE)).unwrap();
        move_database(&old, &new).unwrap();
        assert_eq!(read(&old), None);
        assert_eq!(read(&new).as_deref(), Some("w4n9zt"));
    }

    #[test]
    fn an_empty_profile_id_names_the_usual_profile() {
        let mut args = vec![ARG.to_owned(), String::new()];
        assert_eq!(take_arg(&mut args), Ok(Some(String::new())));
        assert!(args.is_empty());
    }
}
