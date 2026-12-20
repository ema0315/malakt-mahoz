use anyhow::{bail, ensure, Context, Result};
use malakt_core::Store;
use rustix::{
    fs::{fcntl_setfl, OFlags},
    process::{kill_process_group, Pid, Signal},
};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Read, Write},
    os::unix::process::CommandExt,
    process::Command,
    thread,
    time::{Duration, Instant},
};

pub(crate) fn run(s: &Store, line: &str, input: &str) -> Result<Value> {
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
    ensure!(input.len() <= 4096, "シェルへの入力は 4 KB までです");
    let (stdin, mut sender) = io::pipe()?;
    sender.write_all(input.as_bytes())?;
    drop(sender);
    let mut child = Command::new(sh)
        .args(["-c", line])
        .env_clear()
        .env("PATH", path)
        .env("HOME", &dir)
        .env("TMPDIR", &dir)
        .current_dir(dir)
        .process_group(0)
        .stdin(stdin)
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
                        return Ok(json!({"output":output}));
                    }
                }
                Ok(n) => {
                    if data.len() + n > 200_000 {
                        bail!("出力は 200 KB までです")
                    }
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
        run(&store, "printf 'v9hyr2' > k94wzx", "").unwrap();
        assert_eq!(
            run(&store, "cat k94wzx | tr a-z A-Z", "").unwrap()["output"],
            "V9HYR2"
        );
        assert_eq!(
            run(&store, "tr a-z A-Z", "btp5an").unwrap()["output"],
            "BTP5AN"
        );
        assert!(dir.path().join("h2mc47.shell/k94wzx").exists());
    }
}
