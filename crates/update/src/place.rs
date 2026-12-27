use malakt_words::say;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::fetch::COMPANIONS;
use crate::{lock, still_staged, Staged};

const BUNDLE_BINARY: &str = "Contents/MacOS/malakt-mahoz";
const OLD: [&str; 3] = [".old", ".old2", ".old3"];

fn bundle_of(exe: &Path) -> Option<&Path> {
    let bundle = exe.parent()?.parent()?.parent()?;
    let inside = exe.strip_prefix(bundle).ok()?;
    (inside == Path::new(BUNDLE_BINARY) && bundle.extension().is_some_and(|e| e == "app"))
        .then_some(bundle)
}

fn pair(staged: &Staged, exe: &Path) -> (PathBuf, PathBuf) {
    if !staged.payload.is_dir() {
        return (staged.payload.clone(), exe.to_owned());
    }
    match bundle_of(exe) {
        Some(bundle) => (staged.payload.clone(), bundle.to_owned()),
        None => (staged.payload.join(BUNDLE_BINARY), exe.to_owned()),
    }
}

fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(suffix);
    path.with_file_name(name)
}

fn remove(path: &Path) -> std::io::Result<()> {
    let result = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(error) => Err(error),
    };
    match result {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(from)?;
    if meta.is_symlink() {
        #[cfg(unix)]
        return std::os::unix::fs::symlink(std::fs::read_link(from)?, to);
        #[cfg(not(unix))]
        return std::fs::copy(from, to).map(|_| ());
    }
    if meta.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_all(&entry.path(), &to.join(entry.file_name()))?;
        }
        return Ok(());
    }
    std::fs::copy(from, to).map(|_| ())
}

fn bring(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to).or_else(|_| copy_all(from, to))
}

fn set_aside(path: &Path) -> Result<PathBuf, std::io::Error> {
    let mut last = None;
    for suffix in OLD {
        let old = beside(path, suffix);
        match remove(&old) {
            Ok(()) => return Ok(old),
            Err(error) => last = Some(error),
        }
    }
    Err(last.unwrap_or_else(|| std::io::ErrorKind::NotFound.into()))
}

fn replace(new: &Path, current: &Path) -> Result<(), String> {
    let path = current.display();
    let fail = |what: String, error: std::io::Error| format!("{what}: {error}");
    let incoming = beside(current, ".new");
    remove(&incoming).map_err(|e| {
        fail(
            say!("{path} の隣の古い一時ファイルを消せませんでした", path),
            e,
        )
    })?;
    let outgoing = set_aside(current).map_err(|e| {
        fail(
            say!("{path} の隣の前のバージョンを消せませんでした", path),
            e,
        )
    })?;
    if let Err(error) = bring(new, &incoming) {
        let _ = remove(&incoming);
        return Err(fail(
            say!("{path} の隣に新しいバージョンを置けませんでした", path),
            error,
        ));
    }
    match std::fs::rename(current, &outgoing) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && is_companion(current) => {}
        Err(error) => {
            let _ = remove(&incoming);
            return Err(fail(say!("{path} を退けられませんでした", path), error));
        }
        Ok(()) => {}
    }
    if let Err(error) = std::fs::rename(&incoming, current) {
        let _ = std::fs::rename(&outgoing, current);
        let _ = remove(&incoming);
        return Err(fail(
            say!("{path} に新しいバージョンを置けませんでした", path),
            error,
        ));
    }
    let _ = remove(&outgoing);
    Ok(())
}

fn is_companion(path: &Path) -> bool {
    COMPANIONS
        .iter()
        .any(|name| path.file_name().is_some_and(|n| n == *name))
}

pub fn install(staged: &Staged, exe: &Path) -> Result<(), String> {
    place(staged, exe).map(|_| ())
}

pub fn place(staged: &Staged, exe: &Path) -> Result<bool, String> {
    let (new, current) = pair(staged, exe);
    let lock = lock(&staged.dir).map_err(|e| {
        say!(
            "v{version} に更新できませんでした。新しいバージョンを置いた場所（{dir}）を使えませんでした: {e}",
            version = staged.version,
            dir = staged.dir.display(),
            e
        )
    })?;
    let Some(_lock) = lock else {
        return Ok(false);
    };
    if !still_staged(staged) {
        return Ok(false);
    }
    clear_leftovers(exe);
    let fail = |why: String| {
        say!(
            "v{version} に更新できませんでした。{why}",
            version = staged.version,
            why
        )
    };
    for name in COMPANIONS {
        let new = new.with_file_name(name);
        if new.is_file() && !staged.payload.is_dir() {
            replace(&new, &current.with_file_name(name)).map_err(fail)?;
        }
    }
    replace(&new, &current).map_err(fail)?;
    let _ = std::fs::remove_dir_all(&staged.dir);
    Ok(true)
}

pub fn clear_leftovers(exe: &Path) {
    let companions = COMPANIONS.map(|name| exe.with_file_name(name));
    let paths = [Some(exe), bundle_of(exe)].into_iter().flatten();
    for path in paths.chain(companions.iter().map(PathBuf::as_path)) {
        for suffix in OLD.into_iter().chain([".new"]) {
            let _ = remove(&beside(path, suffix));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn staged(root: &Path, payload: &str) -> Staged {
        let dir = root.join("update");
        std::fs::create_dir_all(dir.join("payload")).unwrap();
        crate::write_ready(&dir, "0.2.0", payload).unwrap();
        Staged {
            version: "0.2.0".into(),
            payload: dir.join("payload").join(payload),
            dir,
        }
    }

    #[test]
    fn the_binary_is_replaced_and_nothing_is_left_behind() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("malakt-mahoz");
        std::fs::write(&exe, b"old").unwrap();
        let staged = staged(root.path(), "malakt-mahoz");
        std::fs::write(&staged.payload, b"new").unwrap();

        install(&staged, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert!(!staged.dir.exists());
        let names: Vec<_> = std::fs::read_dir(&bin)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["malakt-mahoz"]);
    }

    #[cfg(unix)]
    #[test]
    fn the_new_binary_stays_executable() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let exe = root.path().join("malakt-mahoz");
        std::fs::write(&exe, b"old").unwrap();
        let staged = staged(root.path(), "malakt-mahoz");
        std::fs::write(&staged.payload, b"new").unwrap();
        std::fs::set_permissions(&staged.payload, std::fs::Permissions::from_mode(0o755)).unwrap();
        install(&staged, &exe).unwrap();
        let mode = std::fs::metadata(&exe).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
    }

    #[test]
    fn the_whole_app_bundle_is_replaced() {
        let root = tempfile::tempdir().unwrap();
        let bundle = root.path().join("Applications/Malakt Mahoz.app");
        let exe = bundle.join(BUNDLE_BINARY);
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(bundle.join("Contents/Info.plist"), b"old plist").unwrap();
        std::fs::write(bundle.join("Contents/gone-in-the-new-version"), b"x").unwrap();
        let staged = staged(root.path(), "Malakt Mahoz.app");
        std::fs::create_dir_all(staged.payload.join("Contents/MacOS")).unwrap();
        std::fs::write(staged.payload.join(BUNDLE_BINARY), b"new").unwrap();
        std::fs::write(staged.payload.join("Contents/Info.plist"), b"new plist").unwrap();

        install(&staged, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(
            std::fs::read(bundle.join("Contents/Info.plist")).unwrap(),
            b"new plist"
        );
        assert!(!bundle.join("Contents/gone-in-the-new-version").exists());
        assert_eq!(
            std::fs::read_dir(root.path().join("Applications"))
                .unwrap()
                .count(),
            1
        );
    }

    #[test]
    fn a_bare_binary_takes_the_binary_out_of_the_bundle() {
        let root = tempfile::tempdir().unwrap();
        let exe = root.path().join("malakt-mahoz");
        std::fs::write(&exe, b"old").unwrap();
        let staged = staged(root.path(), "Malakt Mahoz.app");
        std::fs::create_dir_all(staged.payload.join("Contents/MacOS")).unwrap();
        std::fs::write(staged.payload.join(BUNDLE_BINARY), b"new").unwrap();
        install(&staged, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
    }

    #[test]
    fn the_terminal_command_is_replaced_together_and_added_when_missing() {
        let root = tempfile::tempdir().unwrap();
        let exe = root.path().join("malakt-mahoz.exe");
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(root.path().join("malakt.exe"), b"old terminal").unwrap();
        let staged = staged(root.path(), "malakt-mahoz.exe");
        std::fs::write(&staged.payload, b"new").unwrap();
        std::fs::write(staged.payload.with_file_name("malakt.exe"), b"new terminal").unwrap();
        std::fs::write(staged.payload.with_file_name("malakt"), b"new bridge").unwrap();
        std::fs::write(
            staged.payload.with_file_name("malakt-mahoz.com"),
            b"new alias",
        )
        .unwrap();
        install(&staged, &exe).unwrap();
        let mut found: Vec<_> = std::fs::read_dir(root.path())
            .unwrap()
            .flatten()
            .filter(|f| f.path().is_file() && f.file_name() != "update.lock")
            .map(|f| {
                (
                    f.file_name().into_string().unwrap(),
                    std::fs::read_to_string(f.path()).unwrap(),
                )
            })
            .collect();
        found.sort();
        let want = [
            ("malakt", "new bridge"),
            ("malakt-mahoz.com", "new alias"),
            ("malakt-mahoz.exe", "new"),
            ("malakt.exe", "new terminal"),
        ];
        assert_eq!(found, want.map(|(n, b)| (n.to_owned(), b.to_owned())));
    }

    #[test]
    fn a_failed_install_keeps_the_current_version() {
        let root = tempfile::tempdir().unwrap();
        let exe = root.path().join("malakt-mahoz");
        std::fs::write(&exe, b"old").unwrap();
        let staged = staged(root.path(), "malakt-mahoz");
        std::fs::write(&staged.payload, b"new").unwrap();
        let moved = root.path().join("elsewhere");
        std::fs::rename(&exe, &moved).unwrap();
        let error = install(&staged, &exe).unwrap_err();
        assert!(error.contains("v0.2.0") && error.contains("malakt-mahoz"));
        assert!(!root.path().join(".malakt-mahoz.new").exists());
        assert!(!exe.exists());
        assert_eq!(std::fs::read(&moved).unwrap(), b"old");
    }

    #[test]
    fn an_update_another_process_already_installed_is_not_installed_twice() {
        let root = tempfile::tempdir().unwrap();
        let exe = root.path().join("malakt-mahoz");
        std::fs::write(&exe, b"new").unwrap();
        let staged = staged(root.path(), "malakt-mahoz");
        std::fs::remove_dir_all(&staged.dir).unwrap();
        install(&staged, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(
            std::fs::read_dir(root.path())
                .unwrap()
                .filter(|e| e.as_ref().unwrap().file_name() != "update.lock")
                .count(),
            1
        );
    }

    #[test]
    fn installing_waits_out_another_process_using_the_staging_dir() {
        let root = tempfile::tempdir().unwrap();
        let exe = root.path().join("malakt-mahoz");
        std::fs::write(&exe, b"old").unwrap();
        let staged = staged(root.path(), "malakt-mahoz");
        std::fs::write(&staged.payload, b"new").unwrap();
        let incoming = root.path().join(".malakt-mahoz.new");
        std::fs::write(&incoming, b"k4vz").unwrap();
        let held = lock(&staged.dir).unwrap().unwrap();
        install(&staged, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        assert_eq!(std::fs::read(&incoming).unwrap(), b"k4vz");
        assert_eq!(std::fs::read(&staged.payload).unwrap(), b"new");
        drop(held);
        install(&staged, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert!(!incoming.exists());
    }

    #[test]
    fn leftovers_beside_the_binary_and_the_bundle_are_cleared() {
        let root = tempfile::tempdir().unwrap();
        let bundle = root.path().join("Malakt Mahoz.app");
        let exe = bundle.join(BUNDLE_BINARY);
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"now").unwrap();
        let old_bundle = root.path().join(".Malakt Mahoz.app.old");
        std::fs::create_dir_all(old_bundle.join("Contents")).unwrap();
        let old_exe = exe.with_file_name(".malakt-mahoz.old");
        std::fs::write(&old_exe, b"before").unwrap();
        clear_leftovers(&exe);
        assert!(!old_bundle.exists() && !old_exe.exists());
        assert_eq!(std::fs::read(&exe).unwrap(), b"now");
    }

    #[test]
    fn copying_a_bundle_copies_every_file_inside_it() {
        let root = tempfile::tempdir().unwrap();
        let from = root.path().join("q7xk.app");
        std::fs::create_dir_all(from.join("Contents/MacOS")).unwrap();
        std::fs::create_dir_all(from.join("Contents/Resources")).unwrap();
        std::fs::write(from.join("Contents/MacOS/malakt-mahoz"), b"r4tn").unwrap();
        std::fs::write(from.join("Contents/Resources/h2mv"), b"z3pk").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("MacOS/malakt-mahoz", from.join("Contents/b8wd")).unwrap();
        let to = root.path().join("y6qe.app");

        copy_all(&from, &to).unwrap();
        assert_eq!(
            std::fs::read(to.join("Contents/MacOS/malakt-mahoz")).unwrap(),
            b"r4tn"
        );
        assert_eq!(
            std::fs::read(to.join("Contents/Resources/h2mv")).unwrap(),
            b"z3pk"
        );
        #[cfg(unix)]
        assert_eq!(
            std::fs::read_link(to.join("Contents/b8wd")).unwrap(),
            Path::new("MacOS/malakt-mahoz")
        );
        assert!(from.join("Contents/MacOS/malakt-mahoz").exists());
    }

    #[test]
    fn leftovers_are_named_with_a_dot_beside_the_original() {
        let path = Path::new("/q7xk/r4tn");
        assert_eq!(beside(path, ".new"), Path::new("/q7xk/.r4tn.new"));
        assert_eq!(beside(path, ".old"), Path::new("/q7xk/.r4tn.old"));
    }
}
