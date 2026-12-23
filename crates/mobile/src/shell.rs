use anyhow::{ensure, Context, Result};
use malakt_core::Store;
use rustix::{
    fs::{fcntl_setfl, OFlags},
    process::{kill_process_group, Pid, Signal},
};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Read},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn about(s: &Store, task: Option<&str>) -> Result<Vec<(&'static str, String)>> {
    let Some(task) = task.map(|id| s.task(id)).transpose()? else {
        return Ok(Vec::new());
    };
    let workspace = task.workspace_id.map(|id| s.workspace(&id)).transpose()?;
    Ok(vec![
        ("MALAKT_TASK_ID", task.id),
        ("MALAKT_TASK_TITLE", task.title),
        (
            "MALAKT_WORKSPACE",
            workspace.map(|w| w.name).unwrap_or_default(),
        ),
    ])
}

pub(crate) fn run(s: &Store, line: &str, task: Option<&str>) -> Result<Value> {
    ensure!(
        !line.trim().is_empty() && line.len() <= 16384,
        "コマンドの長さを確認してください"
    );
    let dir = s
        .path()
        .context("プロファイルを開いてください")?
        .with_extension("shell");
    fs::create_dir_all(&dir)?;
    let (mut read, write) = io::pipe()?;
    fcntl_setfl(&read, OFlags::NONBLOCK)?;
    let (sh, path) = if cfg!(target_os = "android") {
        ("/system/bin/sh", "/system/bin")
    } else {
        ("/bin/sh", "/usr/bin:/bin")
    };
    let mut child = Command::new(sh)
        .args(["-c", line])
        .env_clear()
        .env("PATH", path)
        .env("HOME", &dir)
        .env("TMPDIR", &dir)
        .envs(about(s, task)?)
        .current_dir(dir)
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(write.try_clone()?)
        .stderr(write)
        .spawn()?;
    let group = Pid::from_child(&child);
    let mut capture = || -> Result<Value> {
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut data = Vec::new();
        let mut bytes = [0; 8192];
        loop {
            ensure!(Instant::now() < deadline, "実行時間が15秒を超えました");
            match read.read(&mut bytes) {
                Ok(0) => {
                    if let Some(status) = child.try_wait()? {
                        let mut output = String::from_utf8_lossy(&data).into_owned();
                        if !status.success() {
                            output.push_str(&format!("\n{status}"));
                        }
                        return Ok(json!({"output":crate::tui::render(output)}));
                    }
                }
                Ok(n) => {
                    data.extend_from_slice(&bytes[..n]);
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
                Err(e) => return Err(e.into()),
            }
            thread::sleep(Duration::from_millis(12));
        }
    };
    let result = capture();
    if result.is_err() {
        let _ = kill_process_group(group, Signal::KILL);
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_commands_pipe_files_under_the_open_profile() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("h2mc47.sqlite3")).unwrap();
        let run = |store: &Store, line: &str| run(store, line, None);
        run(&store, "printf 'v9hyr2' > k94wzx").unwrap();
        assert_eq!(
            run(&store, "cat k94wzx | tr a-z A-Z").unwrap()["output"],
            "V9HYR2"
        );
        assert_eq!(
            run(&store, "printf btp5an | tr a-z A-Z").unwrap()["output"],
            "BTP5AN"
        );
        assert!(dir.path().join("h2mc47.shell/k94wzx").exists());
        let large = "f8jm2y".repeat(100_000);
        std::fs::write(dir.path().join("h2mc47.shell/q7xk2m"), &large).unwrap();
        assert_eq!(run(&store, "cat q7xk2m").unwrap()["output"], large);
    }

    #[test]
    fn a_command_opened_from_a_task_knows_the_task() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path().join("q7xk2m.sqlite3")).unwrap();
        let space = store.create_workspace(None, "t4hz9w").unwrap();
        let draft = malakt_core::TaskDraft::titled("吾輩は猫である。");
        let task = store.create_task(Some(&space.id), &draft).unwrap();
        let line = r#"printf "$MALAKT_TASK_ID|$MALAKT_TASK_TITLE|$MALAKT_WORKSPACE""#;
        assert_eq!(
            run(&store, line, Some(&task.id)).unwrap()["output"],
            format!("{}|吾輩は猫である。|t4hz9w", task.id)
        );
        assert_eq!(run(&store, line, None).unwrap()["output"], "||");
    }
}
