use malakt_words::{mark, say, tell};
use std::collections::HashMap;

use gpui_kit::*;
use malakt_ai::{github, shell};
use malakt_core::bots::AiBot;
use malakt_link::host::Line;
use serde_json::{json, Value};

use super::{Remote, CLOSED};
use crate::ai::Output;
use crate::term::bot::{self, Gate};

pub(super) const NOT_YOURS: &str =
    "ユーザーが開いたターミナルは使えません。open で自分のターミナルを開いてください";

pub(super) const STOPPED: &str = mark!("止めました");
pub(super) const ENDED: &str = mark!("PC で止められました");
pub(super) const LOST: &str = mark!("PC との接続が切れて、結果を確認できません");

pub(super) type Key = (String, String);

pub(super) fn no_such_tool() -> &'static str {
    say!("このツールは PC にありません")
}

#[derive(Default)]
pub(super) struct Jobs {
    all: HashMap<Key, Job>,
    apps: HashMap<String, String>,
}

#[derive(Default)]
struct Job {
    done: Option<Result<Value, String>>,
    waiting: Vec<(Line, Value)>,
    running: Option<shell::Handle>,
    typing: Option<Task<()>>,
    stopped: bool,
}

impl Job {
    fn kill(&self) {
        if let Some(handle) = &self.running {
            let _ = handle.kill();
        }
    }

    fn answer(&mut self, done: &Result<Value, String>) {
        for (line, ask) in self.waiting.drain(..) {
            line.answer(&ask, done.clone());
        }
    }
}

fn key(line: &Line, ask: &Value) -> Option<Key> {
    let call = ask["call"].as_str().filter(|call| !call.is_empty())?;
    Some((line.device.clone(), call.to_owned()))
}

impl Jobs {
    fn stop(&mut self, key: &Key) {
        let Some(job) = self.all.get_mut(key) else {
            return;
        };
        job.stopped = true;
        job.kill();
        if job.typing.take().is_some() || job.done.is_some() {
            job.answer(&Err(tell(STOPPED).into()));
            self.all.remove(key);
        }
    }

    fn drop_where(&mut self, gone: impl Fn(&str, &Job) -> bool, why: &str) {
        self.all.retain(|(device, _), job| {
            let gone = gone(device, job);
            if gone {
                job.kill();
                job.answer(&Err(why.into()));
            }
            !gone
        });
    }

    pub fn met(&mut self, device: &str, app: Option<&str>) {
        let app = app.unwrap_or_default().to_owned();
        let before = self.apps.insert(device.to_owned(), app.clone());
        if before.is_some_and(|before| before != app) {
            self.drop_where(|of, _| of == device, tell(STOPPED));
        }
    }

    pub fn stop_all(&mut self) {
        self.drop_where(|_, _| true, tell(ENDED));
    }

    pub fn leave(&mut self, line: u64, why: &str) {
        for job in self.all.values_mut() {
            for (line, ask) in job.waiting.extract_if(.., |(at, _)| at.id == line) {
                line.answer(&ask, Err(why.into()));
            }
        }
    }

    pub fn forget_device(&mut self, device: &str) {
        self.apps.remove(device);
        self.drop_where(|of, _| of == device, tell(ENDED));
    }
}

fn speaker(ask: &Value) -> AiBot {
    let text = |key: &str| ask["bot"][key].as_str().unwrap_or_default().to_owned();
    let name = Some(text("name")).filter(|name| !name.is_empty());
    AiBot {
        id: text("id"),
        name: name.unwrap_or_else(|| "bot".to_owned()),
        instructions: String::new(),
        icon: None,
        color: None,
        motion: Default::default(),
        memory: String::new(),
        position: 0,
        created_at: 0,
        updated_at: 0,
        check_in: None,
        background: None,
        bubbles: None,
    }
}

impl Remote {
    fn is_new(&mut self, line: &Line, ask: &Value) -> Option<Key> {
        let Some(key) = key(line, ask) else {
            line.answer(ask, Err(say!("call が必要です").into()));
            return None;
        };
        if let Some(job) = self.jobs.all.get_mut(&key) {
            match &job.done {
                Some(done) => line.answer(ask, done.clone()),
                None => job.waiting.push((line.clone(), ask.clone())),
            }
            return None;
        }
        if ask["again"] == true {
            line.answer(ask, Err(tell(LOST).into()));
            return None;
        }
        Some(key)
    }

    pub(super) fn begins(&mut self, line: &Line, ask: &Value) -> Option<Key> {
        let key = self.is_new(line, ask)?;
        self.jobs.all.insert(key.clone(), Job::default());
        self.wait(&key, line, ask.clone());
        Some(key)
    }

    pub(super) fn waits_for(&mut self, key: &Key, task: Task<()>) {
        if let Some(job) = self.jobs.all.get_mut(key) {
            job.typing = Some(task);
        }
    }

    pub(super) fn runs(&mut self, key: &Key, handle: shell::Handle) {
        if let Some(job) = self.jobs.all.get_mut(key) {
            job.running = Some(handle);
        }
    }

    pub(super) fn tells(&self, key: &Key, text: &str) {
        let Some(job) = self.jobs.all.get(key) else {
            return;
        };
        for (line, _) in &job.waiting {
            line.say(&json!({"event": "agent", "call": key.1, "text": text}));
        }
    }

    pub(super) fn tool(&mut self, line: &Line, ask: Value, cx: &mut Context<Self>) {
        let Some(key) = self.is_new(line, &ask) else {
            return;
        };
        let mut args = ask["args"].clone();
        let shell = ask["shell"].as_str().filter(|id| !id.is_empty());
        let shell = shell.map(str::to_owned);
        match ask["name"].as_str() {
            Some(malakt_ai::tools::RUN_SHELL) => {
                self.jobs.all.insert(key.clone(), Job::default());
                self.wait(&key, line, ask);
                self.run_shell(key, &args, shell.as_deref(), cx);
            }
            Some("gh") => {
                self.jobs.all.insert(key.clone(), Job::default());
                self.wait(&key, line, ask);
                self.run_gh(key, &args, cx);
            }
            Some(malakt_ai::tools::SLACK_FETCH) => {
                self.jobs.all.insert(key.clone(), Job::default());
                self.wait(&key, line, ask);
                let url = args["url"].as_str().unwrap_or_default().to_owned();
                let read = crate::ai::shared(cx).update(cx, |s, cx| s.read_slack(&url, cx));
                let at = key.clone();
                let reading = cx.spawn(async move |this, cx| {
                    let done = read.await;
                    let _ = this.update(cx, |this, _| this.finish(&at, done.map(Value::from)));
                });
                self.waits_for(&key, reading);
            }
            Some(bot::TOOL) => {
                let tag = self.launch;
                if args["action"] == "open" && args["shell"].is_null() {
                    args["shell"] = json!(shell);
                }
                if let Some(asked) = args["id"].as_u64().filter(|_| bot::uses_tab(&args)) {
                    let id = asked ^ tag;
                    if id > u64::from(u32::MAX) {
                        line.answer(&ask, Err(tell(CLOSED).into()));
                        return;
                    }
                    args["id"] = json!(id);
                }
                if bot::foreign(&args, cx).is_some() {
                    line.answer(&ask, Err(NOT_YOURS.into()));
                    return;
                }
                let speaker = speaker(&ask);
                let runs: Vec<malakt_core::AgentRun> =
                    serde_json::from_value(ask["runs"].clone()).unwrap_or_default();
                self.jobs.all.insert(key.clone(), Job::default());
                self.wait(&key, line, ask);
                let at = key.clone();
                let typing = cx.spawn(async move |this, cx| {
                    let done = bot::run(&args, &speaker, &runs, Gate::Open { tag }, cx).await;
                    let _ = this.update(cx, |this, _| this.finish(&at, done.map(Value::from)));
                });
                self.waits_for(&key, typing);
            }
            _ => line.answer(&ask, Err(no_such_tool().into())),
        }
    }

    fn wait(&mut self, key: &Key, line: &Line, ask: Value) {
        if let Some(job) = self.jobs.all.get_mut(key) {
            job.waiting.push((line.clone(), ask));
        }
    }

    pub(super) fn finish(&mut self, key: &Key, done: Result<Value, String>) {
        let Some(job) = self.jobs.all.get_mut(key) else {
            return;
        };
        job.running = None;
        job.typing = None;
        job.answer(&done);
        job.done = Some(done);
        if job.stopped {
            self.jobs.all.remove(key);
        }
    }

    pub(super) fn stop_tool(&mut self, line: &Line, ask: &Value) {
        if let Some(key) = key(line, ask) {
            self.jobs.stop(&key);
        }
    }

    pub(super) fn took(&mut self, line: &Line, ask: &Value) {
        if let Some(key) = key(line, ask) {
            if self
                .jobs
                .all
                .get(&key)
                .is_some_and(|job| job.done.is_some())
            {
                self.jobs.all.remove(&key);
            }
        }
    }

    fn run_shell(&mut self, key: Key, args: &Value, shell: Option<&str>, cx: &mut Context<Self>) {
        let Some(command) = args["command"].as_str().filter(|c| !c.trim().is_empty()) else {
            self.finish(&key, Err(say!("command が必要です").into()));
            return;
        };
        let shell = crate::term::profile_shell(shell, cx);
        let wanted = args["dir"].as_str().map(str::trim).unwrap_or_default();
        let inside = Some(wanted)
            .filter(|dir| shell.is_wsl() && dir.starts_with(['/', '~']))
            .map(|dir| format!("cd {} && {command}", quoted(dir)));
        let dir = match wanted {
            "" => dirs::home_dir().unwrap_or_default(),
            _ if inside.is_some() => dirs::home_dir().unwrap_or_default(),
            dir => malakt_ai::tools::expand_dir(dir),
        };
        if !dir.is_dir() {
            let text = say!("フォルダー {dir} が見つかりません", dir = dir.display());
            self.finish(&key, Err(text));
            return;
        }
        let line = inside.unwrap_or_else(|| command.to_owned());
        let told = malakt_words::held();
        cx.spawn(async move |this, cx| {
            let asked = (line.clone(), dir.clone(), shell.clone());
            let kept =
                cx.background_executor()
                    .spawn(async move {
                        told.run(|| crate::term::keep_first(&asked.0, &asked.1, &asked.2))
                    })
                    .await;
            let _ = this.update(cx, |this, cx| {
                this.start_shell(key, shell.spec(&line), dir, kept, cx)
            });
        })
        .detach();
    }

    fn start_shell(
        &mut self,
        key: Key,
        mut spec: shell::Spec,
        dir: std::path::PathBuf,
        kept: Result<Option<std::path::PathBuf>, String>,
        cx: &mut Context<Self>,
    ) {
        match self.jobs.all.get(&key) {
            None => return,
            Some(job) if job.stopped => {
                self.finish(&key, Err(tell(STOPPED).into()));
                return;
            }
            Some(_) => {}
        }
        let kept = match kept {
            Ok(kept) => kept,
            Err(why) => {
                self.finish(&key, Err(why));
                return;
            }
        };
        spec.cwd = Some(dir);
        spec.env.extend(crate::mcp::shell_env());
        let (tx, rx) = async_channel::bounded::<Vec<shell::Event>>(1);
        let handle = match shell::spawn_paced(&spec, move |batch| tx.send_blocking(batch).is_ok()) {
            Ok(handle) => handle,
            Err(e) => {
                self.finish(&key, Err(say!("コマンドを起動できませんでした: {e}", e)));
                return;
            }
        };
        self.runs(&key, handle);
        cx.spawn(async move |this, cx| {
            let done = cx
                .background_executor()
                .spawn(async move {
                    let mut output = Output::default();
                    while let Ok(events) = rx.recv().await {
                        for event in events {
                            match event {
                                shell::Event::Stdout(line) => output.push(&line, true),
                                shell::Event::Stderr(line) => output.push(&line, false),
                                shell::Event::Exit(code) => output.code = code,
                            }
                        }
                    }
                    let output = output.finish();
                    let mut text = tail(&output.all).to_string();
                    if let Some(folder) = kept {
                        text.push('\n');
                        text.push_str(&malakt_ai::safekeep::note(&folder));
                    }
                    json!({"code": output.code, "output": text})
                })
                .await;
            let _ = this.update(cx, |this, _| this.finish(&key, Ok(done)));
        })
        .detach();
    }

    fn run_gh(&mut self, key: Key, args: &Value, cx: &mut Context<Self>) {
        let words: Vec<String> = match serde_json::from_value(args["args"].clone()) {
            Ok(words) => words,
            Err(e) => {
                self.finish(&key, Err(say!("gh の引数を読めませんでした: {e}", e)));
                return;
            }
        };
        let input = args["input"].as_str().unwrap_or_default().to_owned();
        let columns = args["columns"].as_u64().unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let wsl = match cfg!(windows) {
                true => cx.background_executor().spawn(async { gh_in_wsl() }).await,
                false => false,
            };
            let mut spec = github::command_for_phone(words, &input, columns, wsl, &opener(wsl));
            spec.cwd = dirs::home_dir();
            let started = this.update(cx, |this, _| this.start_gh(&key, &spec));
            let Ok(Some(rx)) = started else {
                return;
            };
            let mut output = Output::default();
            while let Ok(events) = rx.recv().await {
                for event in events {
                    match event {
                        shell::Event::Stdout(line) => output.push(&line, true),
                        shell::Event::Stderr(line) => output.push(&line, false),
                        shell::Event::Exit(code) => output.code = code,
                    }
                }
                let text = github::split_links(&tail(&output.all)).0;
                let _ = this.update(cx, |this, _| this.tells(&key, &text));
            }
            let output = output.finish();
            let (text, links) = github::split_links(&output.all);
            let done = json!({"code": output.code, "output": tail(&text), "links": links});
            let _ = this.update(cx, |this, _| this.finish(&key, Ok(done)));
        })
        .detach();
    }

    fn start_gh(&mut self, key: &Key, spec: &shell::Spec) -> Option<Batches> {
        if self.jobs.all.get(key)?.stopped {
            self.finish(key, Err(tell(STOPPED).into()));
            return None;
        }
        let (tx, rx) = async_channel::bounded(1);
        match shell::spawn_paced(spec, move |batch| tx.send_blocking(batch).is_ok()) {
            Ok(handle) => {
                self.runs(key, handle);
                Some(rx)
            }
            Err(e) => {
                self.finish(key, Err(say!("PC の gh を起動できませんでした: {e}", e)));
                None
            }
        }
    }
}

type Batches = async_channel::Receiver<Vec<shell::Event>>;

fn opener(wsl: bool) -> String {
    let own = std::env::current_exe()
        .ok()
        .filter(|_| cfg!(windows) && !wsl);
    own.map_or_else(|| "echo".into(), |exe| format!("'{}'", exe.display()))
}

fn gh_in_wsl() -> bool {
    static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if let Some(found) = FOUND.get() {
        return *found;
    }
    let signed = github::whoami(true)
        .into_iter()
        .find(|spec| malakt_ai::github::read_login(std::slice::from_ref(spec)).is_some());
    match signed {
        Some(spec) => *FOUND.get_or_init(|| spec.program == "wsl.exe"),
        None => !shell::installed("gh"),
    }
}

fn quoted(dir: &str) -> String {
    let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
    match dir.strip_prefix('~') {
        Some("") => "~".to_owned(),
        Some(rest) if rest.starts_with('/') => format!("~/{}", quote(&rest[1..])),
        _ => quote(dir),
    }
}

const TAIL: usize = 60_000;

fn tail(text: &str) -> String {
    if text.len() <= TAIL {
        return text.to_owned();
    }
    let from = text.ceil_char_boundary(text.len() - TAIL);
    let dropped = text[..from].chars().count();
    format!("（長いので前の {dropped} 文字を省略）\n{}", &text[from..])
}

#[cfg(test)]
mod tests {
    use super::{quoted, tail, TAIL};

    #[test]
    fn a_long_output_keeps_its_end() {
        assert_eq!(tail("q7xk2mvp"), "q7xk2mvp");
        let kept = tail(&"猫".repeat(TAIL));
        assert!(kept.starts_with("（長いので前の "));
        assert!(kept.ends_with('猫'));
        assert!(kept.len() < TAIL + 100);
    }

    #[test]
    fn a_folder_inside_wsl_is_quoted() {
        assert_eq!(quoted("/srv/q7 xk"), "'/srv/q7 xk'");
        assert_eq!(quoted("~"), "~");
        assert_eq!(quoted("~/q7'xk"), "~/'q7'\\''xk'");
    }
}
