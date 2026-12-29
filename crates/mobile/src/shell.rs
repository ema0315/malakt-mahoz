use anyhow::{ensure, Context, Result};
use malakt_core::Store;
use malakt_words::say;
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

fn said(data: &[u8], failed: Option<&str>) -> Value {
    let mut output = String::from_utf8_lossy(data).into_owned();
    if let Some(status) = failed {
        output.push_str(&format!("\n{status}"));
    }
    json!({"output": malakt_screens::tui::render(output)})
}

pub fn run(s: &Store, line: &str, task: Option<&str>) -> Result<Value> {
    ensure!(
        !line.trim().is_empty() && line.len() <= 16384,
        say!("コマンドの長さを確認してください")
    );
    let dir = s
        .path()
        .context(say!("プロファイルを開いてください"))?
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
            ensure!(
                Instant::now() < deadline,
                say!("実行時間が15秒を超えました")
            );
            match read.read(&mut bytes) {
                Ok(0) => {
                    if let Some(status) = child.try_wait()? {
                        let failed = (!status.success()).then(|| status.to_string());
                        return Ok(said(&data, failed.as_deref()));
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
    fn what_a_command_said_is_followed_by_how_it_failed() {
        let large = "f8jm2y".repeat(100_000);
        assert_eq!(said(large.as_bytes(), None)["output"], large);
        assert_eq!(said(b"v9hyr2", None)["output"], "v9hyr2");
        assert_eq!(
            said(b"v9hyr2", Some("exit status: 3"))["output"],
            "v9hyr2\nexit status: 3"
        );
    }

    #[test]
    fn a_command_opened_from_a_task_is_told_the_task() {
        let mut store = Store::open_in_memory().unwrap();
        let space = store.create_workspace(None, "t4hz9w").unwrap();
        let draft = malakt_core::TaskDraft::titled("吾輩は猫である。");
        let task = store.create_task(Some(&space.id), &draft).unwrap();
        assert_eq!(
            about(&store, Some(&task.id)).unwrap(),
            [
                ("MALAKT_TASK_ID", task.id.clone()),
                ("MALAKT_TASK_TITLE", "吾輩は猫である。".to_owned()),
                ("MALAKT_WORKSPACE", "t4hz9w".to_owned()),
            ]
        );
        assert!(about(&store, None).unwrap().is_empty());
    }

    #[test]
    fn a_command_line_is_taken_up_to_its_limit() {
        let store = Store::open_in_memory().unwrap();
        let told = |line: &str| run(&store, line, None).unwrap_err().to_string();
        let length = "コマンドの長さを確認してください";
        assert_eq!(told(" "), length);
        assert_eq!(told(&"a".repeat(16385)), length);
        assert_eq!(told(&"a".repeat(16384)), "プロファイルを開いてください");
        assert_eq!(told("a"), "プロファイルを開いてください");
    }
}
