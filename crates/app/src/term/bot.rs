use malakt_words::say;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;
use malakt_ai::permit;
use malakt_ai::tools::{terminal_bare_enter, terminal_text};
use malakt_core::bots::AiBot;
use malakt_term::{Key, Terminal};
use serde_json::{json, Value};

use super::{Tab, Terms};

pub const TOOL: &str = malakt_ai::tools::TERMINAL;

const STEP: Duration = Duration::from_millis(100);
const TYPE_GAP: Duration = Duration::from_millis(200);
const SCREEN_CHARS: usize = 20_000;
const LINES: usize = 200;
const WAIT: f64 = 15.;
const IDLE: f64 = 2.;
const REPEATING: f64 = 20.;
const STILL_MOVING: &str = "画面はまだ動いています。途中の画面なので、最終の結果として扱わず、read に wait を渡して待ってください";
const PROMPT_WAIT: f64 = 5.;
const IDLE_LOOK: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy)]
struct Kept {
    bot: bool,
    lent: bool,
    hidden: bool,
    exited: bool,
}

impl Kept {
    fn may_release(self) -> bool {
        self.bot && !self.lent && self.hidden && !self.exited
    }
}

struct Quiet {
    id: u64,
    job: String,
    sent: Option<u64>,
    screen: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Lock,
    Open { tag: u64 },
}

impl Gate {
    fn told(self, id: u64) -> u64 {
        match self {
            Gate::Lock => id,
            Gate::Open { tag } => tag | id,
        }
    }
}

struct Typed {
    terminal: Arc<Terminal>,
    left: usize,
}

impl Typed {
    fn text(terminal: &Arc<Terminal>, text: &str) -> Self {
        terminal.input(text);
        Self::left(terminal, text)
    }

    fn left(terminal: &Arc<Terminal>, text: &str) -> Self {
        Self {
            terminal: terminal.clone(),
            left: text.chars().count(),
        }
    }

    async fn press(&mut self, key: &str, cx: &mut AsyncApp) -> Result<(), String> {
        cx.background_executor().timer(TYPE_GAP).await;
        press(&self.terminal, key)?;
        self.left = 0;
        Ok(())
    }
}

impl Drop for Typed {
    fn drop(&mut self) {
        for _ in 0..self.left {
            let _ = press(&self.terminal, "backspace");
        }
    }
}

impl Terms {
    pub fn open_for_bot(
        &mut self,
        bot: &AiBot,
        name: Option<&str>,
        shell: Option<&str>,
        dir: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Result<u64, String> {
        self.open_for_bot_with(bot, name, shell, dir, Gate::Lock, cx)
    }

    fn open_for_bot_with(
        &mut self,
        bot: &AiBot,
        name: Option<&str>,
        shell: Option<&str>,
        dir: Option<PathBuf>,
        gate: Gate,
        cx: &mut Context<Self>,
    ) -> Result<u64, String> {
        self.for_bot = Some(bot.id.clone());
        let opened = self.open_behind(shell, dir, gate, cx);
        self.for_bot = None;
        let id = opened?;
        let given = name.map(str::trim).filter(|name| !name.is_empty());
        let taken = self
            .tabs
            .iter()
            .filter(|tab| tab.bot_id.as_deref() == Some(bot.id.as_str()))
            .map(|tab| tab.bot_number);
        let number = free_number(&taken.collect::<Vec<_>>());
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
            tab.bot = Some(bot_label(given, &bot.name, number).into());
            tab.bot_id = Some(bot.id.clone().into());
            tab.bot_given = given.map(|name| name.to_owned().into());
            tab.bot_number = number;
        }
        self.watch_idle(cx);
        cx.notify();
        Ok(id)
    }

    fn kept(&self, tab: &Tab) -> Kept {
        Kept {
            bot: tab.bot.is_some(),
            lent: tab.lent,
            hidden: self.hidden.contains(&tab.id),
            exited: tab.exit.is_some(),
        }
    }

    pub(super) fn watch_idle(&mut self, cx: &mut Context<Self>) {
        let wanted = |tab: &Tab| tab.bot.is_some() && tab.job.is_some() && tab.exit.is_none();
        if self.idle_watch.is_some() || !self.tabs.iter().any(wanted) {
            return;
        }
        self.idle_watch = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(IDLE_LOOK).await;
            let Ok(Some(asked)) = this.update(cx, |this, _| this.quiet_tabs()) else {
                break;
            };
            for (distro, quiet) in asked {
                let jobs: Vec<(String, Option<u64>)> = quiet
                    .iter()
                    .map(|tab| (tab.job.clone(), tab.sent))
                    .collect();
                let idle = cx
                    .background_executor()
                    .spawn(async move { malakt_ai::shell::wsl_idle(&distro, &jobs) })
                    .await;
                let released = match idle {
                    Ok(idle) => this.update(cx, |this, cx| this.release(&quiet, &idle, cx)),
                    Err(error) => {
                        eprintln!("WSL のターミナルを調べられませんでした: {error}");
                        continue;
                    }
                };
                if released.is_err() {
                    return;
                }
            }
        }));
    }

    fn quiet_tabs(&mut self) -> Option<std::collections::BTreeMap<String, Vec<Quiet>>> {
        let mut asked = std::collections::BTreeMap::<String, Vec<Quiet>>::new();
        let mut left = false;
        let kept: Vec<Kept> = self.tabs.iter().map(|tab| self.kept(tab)).collect();
        for (tab, kept) in self.tabs.iter_mut().zip(kept) {
            let Some(job) = tab.job.clone().filter(|_| kept.bot && !kept.exited) else {
                continue;
            };
            left = true;
            let screen = tab.terminal.check();
            if tab.quiet.replace(screen) == Some(screen) && kept.may_release() {
                asked
                    .entry(tab.profile.name.clone())
                    .or_default()
                    .push(Quiet {
                        id: tab.id,
                        job,
                        sent: tab.terminal.sent_ago(),
                        screen,
                    });
            }
        }
        if !left {
            self.idle_watch = None;
        }
        left.then_some(asked)
    }

    fn release(&mut self, quiet: &[Quiet], idle: &[String], cx: &mut Context<Self>) {
        for asked in quiet.iter().filter(|asked| idle.contains(&asked.job)) {
            let may = self.tab(asked.id).is_some_and(|tab| {
                self.kept(tab).may_release() && tab.terminal.check() == asked.screen
            });
            let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == asked.id) else {
                continue;
            };
            if !may {
                continue;
            }
            tab.exit = Some(Some(0));
            tab.load = None;
            tab.terminal.set_exited();
            tab.terminal.kill();
            cx.notify();
        }
    }

    pub(super) fn open_behind(
        &mut self,
        shell: Option<&str>,
        dir: Option<PathBuf>,
        gate: Gate,
        cx: &mut Context<Self>,
    ) -> Result<u64, String> {
        let (active, focus) = (self.active, self.focus_wanted);
        let shown = self.error.take();
        let opened = match gate {
            Gate::Lock => self.open_tab(shell, false, None, dir, cx),
            Gate::Open { .. } => self.open_unguarded(shell, false, None, dir, cx),
        };
        let failed = std::mem::replace(&mut self.error, shown);
        let Some(id) = opened else {
            return Err(match failed {
                Some(text) => text.to_string(),
                None => say!("ロック中は、ターミナルを開けません").to_owned(),
            });
        };
        self.hidden.push(id);
        self.active = active;
        self.focus_wanted = active.is_some() && focus;
        cx.notify();
        Ok(id)
    }

    pub fn lend(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
            tab.lent = true;
            cx.notify();
        }
    }

    pub(super) fn rename_bot_tabs(&mut self, cx: &mut Context<Self>) {
        if self.is_mirror() || self.tabs.iter().all(|tab| tab.bot_id.is_none()) {
            return;
        }
        let Ok(bots) = self.db.read(cx).store.ai_bots() else {
            return;
        };
        let mut renamed = false;
        for tab in &mut self.tabs {
            let Some(bot) = bots
                .iter()
                .find(|bot| tab.bot_id.as_deref() == Some(bot.id.as_str()))
            else {
                continue;
            };
            let label = bot_label(tab.bot_given.as_deref(), &bot.name, tab.bot_number);
            if tab.bot.as_deref() != Some(label.as_str()) {
                tab.bot = Some(label.into());
                renamed = true;
            }
        }
        if renamed {
            cx.notify();
        }
    }

    pub fn last_bot_tab(&self) -> Option<u64> {
        self.tabs
            .iter()
            .rev()
            .find(|tab| tab.bot.is_some())
            .map(|tab| tab.id)
    }
}

fn bot_label(given: Option<&str>, bot: &str, number: u32) -> String {
    match given {
        Some(given) => format!("{given}（{bot}#{number}）"),
        None => format!("{bot}#{number}"),
    }
}

fn free_number(taken: &[u32]) -> u32 {
    (1..)
        .find(|number| !taken.contains(number))
        .unwrap_or_default()
}

pub fn row_tab(args: &Value, output: Option<&str>, cx: &mut App) -> Option<u64> {
    let id = match output {
        Some(output) => serde_json::from_str::<Value>(output)
            .ok()?
            .get("id")?
            .as_u64()?,
        None if uses_tab(args) => id_arg(args).ok()?,
        None => return None,
    };
    let launch = super::shared(cx).read(cx).launch;
    Some(launch | id)
}

fn tab_in(row: u64, launch: u64) -> Option<u64> {
    let (stamp, id) = (row & !u64::from(u32::MAX), row & u64::from(u32::MAX));
    (stamp == 0 || stamp == launch).then_some(id)
}

fn tab_name(id: u64, cx: &App) -> Option<SharedString> {
    let terms = cx.try_global::<super::SharedTerms>()?.0.read(cx);
    terms.tab(id).map(Tab::label)
}

fn action(args: &Value) -> &str {
    args.get("action").and_then(Value::as_str).unwrap_or("")
}

fn text_arg<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

fn id_arg(args: &Value) -> Result<u64, String> {
    match args.get("id") {
        Some(value) => value
            .as_u64()
            .ok_or_else(|| format!("id が正しくありません: {value}")),
        None => Err("id が必要です。list で調べて渡してください".into()),
    }
}

fn seconds(args: &Value, key: &str, standard: f64) -> Result<f64, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(standard),
        Some(value) => value
            .as_f64()
            .filter(|n| *n >= 0.)
            .ok_or_else(|| format!("{key} は秒数です: {value}")),
    }
}

fn keys_arg(args: &Value) -> Result<Vec<&str>, String> {
    match args.get("keys") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(list)) => list
            .iter()
            .map(|key| {
                key.as_str()
                    .ok_or_else(|| format!("keys は文字列の配列です: {key}"))
            })
            .collect(),
        Some(other) => Err(format!("keys は文字列の配列です: {other}")),
    }
}

pub fn uses_tab(args: &Value) -> bool {
    matches!(action(args), "send" | "read" | "close")
}

fn typed(args: &Value) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(text) = terminal_text(args) {
        parts.push(text.to_owned());
    }
    if let Ok(keys) = keys_arg(args) {
        parts.extend(keys.iter().map(|key| format!("[{key}]")));
    }
    if terminal_bare_enter(args) {
        parts.push("[enter]".into());
    }
    parts.join(" ")
}

pub fn foreign(args: &Value, cx: &App) -> Option<(u64, SharedString)> {
    if !uses_tab(args) {
        return None;
    }
    let id = id_arg(args).ok()?;
    let terms = cx.try_global::<super::SharedTerms>()?.0.read(cx);
    let tab = terms.tab(id)?;
    (tab.bot.is_none() && !tab.lent).then(|| (id, tab.label()))
}

pub fn confirmation_text(args: &Value, cx: &App) -> String {
    let lent = foreign(args, cx).map(|(_, label)| label);
    let named = id_arg(args)
        .ok()
        .filter(|_| lent.is_none())
        .and_then(|id| tab_name(id, cx));
    permit::terminal_question(args, &typed(args), lent.as_deref(), named.as_deref())
}

pub fn summary(args: &Value) -> String {
    summary_of(args, None)
}

pub fn summary_in(args: &Value, cx: &App) -> String {
    let name = id_arg(args).ok().and_then(|id| tab_name(id, cx));
    summary_of(args, name.as_deref())
}

fn summary_of(args: &Value, name: Option<&str>) -> String {
    let id = args.get("id").and_then(Value::as_u64).unwrap_or_default();
    let id = name.map_or_else(|| id.to_string(), str::to_owned);
    match action(args) {
        "open" => match text_arg(args, "command").or(text_arg(args, "name")) {
            Some(what) => say!("ターミナルを開く: {what}", what),
            None => say!("ターミナルを開く"; "log").to_owned(),
        },
        "send" => say!("ターミナル {id} に入力: {text}", id, text = typed(args)),
        "read" => say!("ターミナル {id} を読む", id),
        "close" => say!("ターミナル {id} を閉じる", id),
        _ => say!("ターミナルの一覧を取得").to_owned(),
    }
}

pub fn opened_summary(args: &Value, output: &str) -> Option<String> {
    if action(args) != "open" {
        return None;
    }
    let row = serde_json::from_str::<Value>(output).ok()?;
    let id = row.get("id")?.as_u64()?;
    let id = row
        .get("name")
        .and_then(Value::as_str)
        .map_or_else(|| id.to_string(), str::to_owned);
    Some(match text_arg(args, "command").or(text_arg(args, "name")) {
        Some(what) => say!("ターミナル {id} を開く: {what}", id, what),
        None => say!("ターミナル {id} を開く", id),
    })
}

pub fn summary_tab(summary: &str) -> Option<Option<u64>> {
    let rest = summary
        .strip_prefix("ターミナル")
        .or_else(|| summary.strip_prefix("Terminal"))?;
    Some(
        rest.trim_start()
            .split([' ', ':'])
            .next()
            .and_then(|id| id.parse().ok()),
    )
}

pub fn pick(tab: Option<u64>, cx: &mut App) {
    let terms = super::shared(cx);
    let id = {
        let terms = terms.read(cx);
        tab.and_then(|row| tab_in(row, terms.launch))
            .filter(|id| terms.tab(*id).is_some())
            .or_else(|| terms.last_bot_tab())
    };
    if let Some(id) = id {
        terms.update(cx, |terms, cx| terms.activate(Some(id), cx));
    }
}

pub fn open_in(session: &str, cx: &App) -> Option<u64> {
    let terms = cx.try_global::<super::SharedTerms>()?.0.read(cx);
    terms
        .tabs
        .iter()
        .find(|tab| tab.exit.is_none() && tab.resume.as_ref().is_some_and(|run| run.id == session))
        .map(|tab| tab.id)
}

fn busy_text(session: &str, tab: u64) -> String {
    format!(
        "会話 {session} は、ターミナル {tab} で開いています。同じ会話は 2 か所で開けません。ターミナル {tab} に send で頼んでください"
    )
}

pub fn busy(session: &str, cx: &App) -> Option<String> {
    open_in(session, cx).map(|tab| busy_text(session, tab))
}

pub fn ai_note(runs: &[malakt_core::AgentRun], cx: &App) -> Option<String> {
    let terms = cx.try_global::<super::SharedTerms>()?.0.read(cx);
    let rows: Vec<String> = terms
        .tabs
        .iter()
        .filter(|tab| tab.bot.is_some() || tab.lent)
        .map(|tab| format!("{}「{}」", tab.id, tab.label()))
        .collect();
    let mut lines = Vec::new();
    if !rows.is_empty() {
        lines.push(format!(
            "{TOOL} で使えるターミナル（id と名前）: {}",
            rows.join("、")
        ));
    }
    lines.extend(malakt_ai::agent::talks_note(runs, |session| {
        Some(match open_in(session, cx) {
            Some(tab) => format!(
                "ターミナル {tab} で開いている（名前は {name}）",
                name = terms.tab(tab).map(Tab::label).unwrap_or_default()
            ),
            None => "閉じている".to_owned(),
        })
    }));
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn tab_json(tab: &Tab, gate: Gate) -> Value {
    let mut row = json!({
        "id": gate.told(tab.id),
        "name": tab.label(),
        "shell": tab.shell,
        "opened_by": if tab.bot.is_some() { "bot" } else { "user" },
    });
    if tab.bot.is_none() {
        row["lent"] = json!(tab.lent);
    }
    if let Some(code) = tab.exit {
        row["exited"] = json!(code);
    }
    if let Some(run) = &tab.resume {
        row["resume"] = json!({"agent": run.cli, "session": run.id});
        row[malakt_ai::agent::RUN_KEY] = json!(run);
    }
    row
}

fn parse_key(name: &str) -> (String, bool, bool, bool) {
    let lower = name.trim().to_lowercase();
    let mut parts: Vec<&str> = lower.split('+').collect();
    let last = parts.pop().unwrap_or_default();
    let last = if last.is_empty() && lower.ends_with('+') {
        "+"
    } else {
        last
    };
    let has = |names: &[&str]| parts.iter().any(|part| names.contains(part));
    let key = match last {
        "esc" => "escape",
        "return" => "enter",
        "del" => "delete",
        "pgup" => "pageup",
        "pgdn" | "pgdown" => "pagedown",
        other => other,
    };
    (
        key.to_owned(),
        has(&["ctrl", "control"]),
        has(&["alt", "option", "meta"]),
        has(&["shift"]),
    )
}

pub(super) fn press(terminal: &Terminal, name: &str) -> Result<(), String> {
    let (key, ctrl, alt, shift) = parse_key(name);
    let sent = terminal.key(&Key {
        name: &key,
        ctrl,
        alt,
        shift,
    });
    if sent {
        return Ok(());
    }
    if ctrl || alt {
        return Err(format!("キー {name} は送れません"));
    }
    match key.as_str() {
        "space" => terminal.input(" "),
        one if one.chars().count() == 1 => {
            let c = one.chars().next().unwrap_or_default();
            let c = if shift { c.to_ascii_uppercase() } else { c };
            terminal.input(&c.to_string());
        }
        _ => return Err(format!("キー {name} は送れません")),
    }
    Ok(())
}

fn ticks(seconds: f64) -> u64 {
    (seconds / STEP.as_secs_f64()).ceil() as u64
}

struct Watch {
    most: u64,
    quiet: u64,
    repeating: u64,
    spent: u64,
    still: u64,
    stale: u64,
    last: u64,
    seen: HashSet<u64>,
}

impl Watch {
    fn new(wait: f64, idle: f64, check: u64, words: u64) -> Self {
        let quiet = ticks(idle).max(1);
        Self {
            most: ticks(wait),
            quiet,
            repeating: quiet.max(ticks(REPEATING)),
            spent: 0,
            still: 0,
            stale: 0,
            last: check,
            seen: HashSet::from([words]),
        }
    }

    fn settled(&self) -> Option<bool> {
        if self.still >= self.quiet {
            Some(false)
        } else if self.stale >= self.repeating {
            Some(true)
        } else {
            (self.spent >= self.most).then_some(self.most > 0)
        }
    }

    fn look(&mut self, check: u64, words: u64) {
        self.spent += 1;
        if check == self.last {
            self.still += 1;
        } else {
            self.still = 0;
            self.last = check;
        }
        if self.seen.insert(words) {
            self.stale = 0;
        } else {
            self.stale += 1;
        }
    }
}

async fn settle(terminal: &Terminal, wait: f64, idle: f64, cx: &mut AsyncApp) -> bool {
    let mut watch = Watch::new(wait, idle, terminal.check(), terminal.words());
    loop {
        if terminal.exited() {
            return false;
        }
        if let Some(changing) = watch.settled() {
            return changing;
        }
        cx.background_executor().timer(STEP).await;
        watch.look(terminal.check(), terminal.words());
    }
}

fn screen(terminal: &Terminal, lines: usize) -> (String, bool) {
    let text = terminal.tail(lines);
    let total = text.chars().count();
    if total <= SCREEN_CHARS {
        return (text, false);
    }
    (text.chars().skip(total - SCREEN_CHARS).collect(), true)
}

fn find(id: u64, gate: Gate, cx: &mut AsyncApp) -> Result<Arc<Terminal>, String> {
    cx.update(|cx| {
        super::shared(cx)
            .read(cx)
            .tab(id)
            .map(|tab| tab.terminal.clone())
            .ok_or_else(|| {
                let id = gate.told(id);
                format!("ターミナル {id} はありません。list で開いているターミナルを調べてください")
            })
    })
}

async fn guarded(id: u64, text: &str, cx: &mut AsyncApp) -> Result<Option<String>, String> {
    let at = cx.update(|cx| {
        let terms = super::shared(cx);
        let tab = terms.read(cx).tab(id)?;
        let shell = malakt_ai::shell::Shell::of_profile(&tab.profile);
        let lags = cfg!(windows) && !tab.profile.program.to_ascii_lowercase().contains("cmd");
        let reported = tab.terminal.reported_dir().map(PathBuf::from);
        let own = tab.terminal.own_dir();
        let dir = match lags || matches!(shell, malakt_ai::shell::Shell::Wsl { .. }) {
            true => reported.or(own),
            false => own.or(reported),
        };
        let dir = dir.or_else(|| tab.options.cwd.clone()).unwrap_or_default();
        Some((shell, dir, tab.agent.is_some() || tab.resume.is_some()))
    });
    let Some((shell, dir, to_agent)) = at else {
        return Ok(None);
    };
    let (line, told) = (text.to_owned(), malakt_words::held());
    let kept = cx
        .background_executor()
        .spawn(async move {
            told.run(|| {
                let wsl = match &shell {
                    malakt_ai::shell::Shell::Wsl { distro } => Some(distro.as_str()),
                    _ => None,
                };
                let root = malakt_ai::safekeep::root();
                let root = root.as_deref();
                malakt_ai::safekeep::before_typed(&line, &dir, wsl, root, to_agent)
            })
        })
        .await?;
    Ok(kept.map(|folder| malakt_ai::safekeep::note(&folder)))
}

fn with_copies(report: String, copies: Option<String>) -> Result<String, String> {
    let Some(copies) = copies else {
        return Ok(report);
    };
    let mut out: Value = serde_json::from_str(&report).map_err(|e| e.to_string())?;
    out["copies"] = json!(copies);
    Ok(out.to_string())
}

fn launched(id: u64, line: &str, relaunch: bool, cx: &mut AsyncApp) -> Result<String, String> {
    let shell = cx.update(|cx| {
        let tab = super::shared(cx).read(cx).tab(id);
        tab.map(|tab| malakt_ai::shell::Shell::of_profile(&tab.profile))
    });
    let line = named(id, line, relaunch, cx);
    match shell {
        Some(shell) => malakt_ai::claude_hook::hooked_line(&shell, &line),
        None => Ok(line),
    }
}

fn named(id: u64, line: &str, relaunch: bool, cx: &mut AsyncApp) -> String {
    cx.update(|cx| {
        super::shared(cx).update(cx, |terms, _| {
            let Some(tab) = terms.tabs.iter_mut().find(|tab| tab.id == id) else {
                return line.to_owned();
            };
            if tab.agent.is_some() && !relaunch {
                return line.to_owned();
            }
            let shell = malakt_ai::shell::Shell::of_profile(&tab.profile);
            let Some(launch) = malakt_ai::agent::launch(&shell, line) else {
                return line.to_owned();
            };
            tab.agent = Some(launch.cli);
            tab.agent_dir = None;
            tab.agent_cd = malakt_ai::agent::cd_before(line);
            if let Some(session) = &launch.session {
                tab.resume = Some(run_of(tab, launch.cli, session));
            }
            launch.command
        })
    })
}

fn run_of(tab: &Tab, cli: malakt_ai::agent::Cli, session: &str) -> malakt_core::AgentRun {
    let opened = tab
        .options
        .cwd
        .as_ref()
        .map(|dir| dir.to_string_lossy().into_owned())
        .unwrap_or_default();
    let wsl = tab.profile.kind == malakt_term::profile::Kind::Wsl;
    let (dir, inner) = match tab.agent_dir.clone() {
        Some(inner) if wsl => (opened, Some(inner)),
        Some(dir) => (dir, None),
        None => (opened, None),
    };
    malakt_core::AgentRun {
        cli: cli.key().to_owned(),
        id: session.to_owned(),
        shell: tab.profile.id.clone(),
        dir,
        inner,
    }
}

fn started_in(tab: &Tab) -> Option<String> {
    let moved = |base: String| match &tab.agent_cd {
        Some(moved) => malakt_ai::agent::joined_dir(&base, moved),
        None => base,
    };
    if tab.profile.kind == malakt_term::profile::Kind::Wsl {
        return tab.terminal.reported_dir().map(moved);
    }
    let program = tab.profile.program.to_ascii_lowercase();
    let lags = cfg!(windows) && !program.contains("cmd");
    match tab.terminal.own_dir() {
        Some(dir) if lags => Some(moved(dir.to_string_lossy().into_owned())),
        Some(dir) => Some(dir.to_string_lossy().into_owned()),
        None => tab.terminal.reported_dir().map(moved),
    }
}

fn resumed(args: &Value) -> bool {
    text_arg(args, "resume").is_some()
}

fn note_session(
    id: u64,
    screen: &str,
    args: &Value,
    gate: Gate,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    let told = text_arg(args, "session");
    if told.is_some_and(|session| !malakt_ai::agent::is_session(session)) {
        return Err("session は会話の ID です".into());
    }
    cx.update(|cx| {
        super::shared(cx).update(cx, |terms, _| {
            let Some(tab) = terms.tabs.iter_mut().find(|tab| tab.id == id) else {
                return Ok(());
            };
            if let Some(cli) = tab.agent.filter(|_| tab.agent_dir.is_none()) {
                if let Some(dir) = started_in(tab) {
                    tab.agent_dir = Some(dir);
                    let named = tab.resume.as_ref().filter(|_| !resumed(args));
                    if let Some(session) = named.map(|run| run.id.clone()) {
                        tab.resume = Some(run_of(tab, cli, &session));
                    }
                }
            }
            let Some(cli) = tab.agent else {
                return match told {
                    Some(_) => Err(format!(
                        "ターミナル {} では、エージェントの CLI を起動していません",
                        gate.told(id)
                    )),
                    None => Ok(()),
                };
            };
            if let Some(session) = told {
                tab.resume = Some(run_of(tab, cli, session));
            } else if tab.resume.is_some() {
                return Ok(());
            } else if let Some(session) = malakt_ai::agent::session_hint(cli, screen) {
                tab.resume = Some(run_of(tab, cli, &session));
                tab.agent = None;
            }
            Ok(())
        })
    })
}

async fn report(
    id: u64,
    terminal: &Terminal,
    args: &Value,
    waits: (f64, f64),
    gate: Gate,
    cx: &mut AsyncApp,
) -> Result<String, String> {
    let wait = seconds(args, "wait", waits.0)?;
    let idle = seconds(args, "idle", waits.1)?;
    let lines = match args.get("lines") {
        None | Some(Value::Null) => LINES,
        Some(value) => value
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("lines は行数です: {value}"))? as usize,
    };
    let changing = settle(terminal, wait, idle, cx).await;
    let (text, cut) = screen(terminal, lines);
    note_session(id, &text, args, gate, cx)?;
    let mut out = cx.update(|cx| match super::shared(cx).read(cx).tab(id) {
        Some(tab) => {
            let mut row = tab_json(tab, gate);
            if tab.resume.is_none() {
                if let Some(cli) = tab.agent {
                    row["tui"] = json!(cli.key());
                }
            }
            if tab.run > 0 {
                row["run"] = json!(tab.run);
            }
            row
        }
        None => json!({"id": gate.told(id), "closed": true}),
    });
    out["screen"] = json!(text);
    if (out.get("resume").is_some() || out.get("tui").is_some())
        && (action(args) == "open" || args["lines"].is_number())
    {
        out["full_screen"] = json!(true);
    }
    if changing {
        out["changing"] = json!(true);
        out["note"] = json!(STILL_MOVING);
    }
    if cut {
        out["truncated"] = json!(true);
    }
    Ok(out.to_string())
}

fn asked_session(line: &str) -> Option<String> {
    let shell = malakt_ai::shell::Shell::Unix {
        program: "sh".into(),
    };
    let launch = malakt_ai::agent::launch(&shell, line)?;
    line.contains(launch.session.as_deref()?)
        .then_some(launch.session)
        .flatten()
}

fn free(line: &str, tab: Option<u64>, gate: Gate, cx: &mut AsyncApp) -> Result<(), String> {
    let Some(session) = asked_session(line) else {
        return Ok(());
    };
    match cx.update(|cx| open_in(&session, cx)) {
        Some(open) if Some(open) != tab => Err(busy_text(&session, gate.told(open))),
        _ => Ok(()),
    }
}

fn unknown_session(session: &str) -> String {
    format!(
        "会話 {session} は、このチャットで起動していないので resume で開けません。open の command に CLI の再開のコマンド（agy なら agy --conversation {session}）を書いて開いてください"
    )
}

async fn resume(
    args: &Value,
    session: &str,
    bot: &AiBot,
    runs: &[malakt_core::AgentRun],
    gate: Gate,
    cx: &mut AsyncApp,
) -> Result<String, String> {
    if let Some(id) = cx.update(|cx| open_in(session, cx)) {
        let terminal = find(id, gate, cx)?;
        let text = report(id, &terminal, args, (0., IDLE), gate, cx).await?;
        let mut out: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        out["already_open"] = json!(true);
        return Ok(out.to_string());
    }
    let Some(run) = runs.iter().find(|run| run.id == session) else {
        return Err(unknown_session(session));
    };
    let Some(cli) = malakt_ai::agent::Cli::from_key(&run.cli) else {
        return Err(format!("エージェントの CLI が分かりません: {}", run.cli));
    };
    let dir = std::path::PathBuf::from(&run.dir);
    if !dir.is_dir() {
        return Err(say!(
            "フォルダー {dir} が見つかりません",
            dir = dir.display()
        ));
    }
    let program = cx.update(|cx| crate::ai::shared(cx).read(cx).agent_program.clone());
    let program = program.unwrap_or_else(|| cli.program().to_owned());
    let terms = cx.update(|cx| super::shared(cx));
    let (id, line) = terms.update(cx, |terms, cx| {
        if terms.profiles.is_none() {
            terms.profiles = Some(malakt_term::profile::detect());
        }
        let known = terms.profiles().iter().any(|p| p.id == run.shell);
        let name = text_arg(args, "name").or(Some(cli.label()));
        let id = terms.open_for_bot_with(
            bot,
            name,
            known.then_some(run.shell.as_str()),
            Some(dir),
            gate,
            cx,
        )?;
        let tab = terms
            .tabs
            .iter_mut()
            .find(|tab| tab.id == id)
            .ok_or(say!("ターミナルを開けませんでした"))?;
        tab.agent = Some(cli);
        tab.resume = Some(run.clone());
        let shell = malakt_ai::shell::Shell::of_profile(&tab.profile);
        let line =
            malakt_ai::agent::resume_line(&shell, cli, &program, &run.id, run.inner.as_deref());
        let line = malakt_ai::claude_hook::hooked_line(&shell, &line)?;
        Ok::<_, String>((id, line))
    })?;
    let terminal = find(id, gate, cx)?;
    for _ in 0..ticks(PROMPT_WAIT) {
        if terminal.exited() || !terminal.tail(1).is_empty() {
            break;
        }
        cx.background_executor().timer(STEP).await;
    }
    terminal.input(&format!("{line}\r"));
    report(id, &terminal, args, (WAIT, IDLE), gate, cx).await
}

pub async fn run(
    args: &Value,
    bot: &AiBot,
    runs: &[malakt_core::AgentRun],
    gate: Gate,
    cx: &mut AsyncApp,
) -> Result<String, String> {
    let terms = cx.update(|cx| super::shared(cx));
    match action(args) {
        "list" => Ok(terms.read_with(cx, |terms, _| {
            let rows = terms.tabs.iter().map(|tab| tab_json(tab, gate));
            json!({"terminals": rows.collect::<Vec<_>>()}).to_string()
        })),
        "open" => {
            if let Some(session) = text_arg(args, "resume") {
                return resume(args, session, bot, runs, gate, cx).await;
            }
            if let Some(command) = text_arg(args, "command") {
                free(command, None, gate, cx)?;
            }
            let shell = text_arg(args, "shell");
            let dir = match text_arg(args, "dir") {
                Some(text) => {
                    let dir = malakt_ai::tools::expand_dir(text);
                    if !dir.is_dir() {
                        return Err(say!(
                            "フォルダー {dir} が見つかりません",
                            dir = dir.display()
                        ));
                    }
                    Some(dir)
                }
                None => None,
            };
            let named = text_arg(args, "name").map(str::trim);
            let open = terms.read_with(cx, |terms, _| {
                terms
                    .tabs
                    .iter()
                    .find(|tab| {
                        tab.exit.is_none()
                            && tab.bot_id.as_deref() == Some(bot.id.as_str())
                            && named.is_some()
                            && tab.bot_given.as_deref() == named
                    })
                    .map(|tab| tab.id)
            });
            if let Some(id) = open {
                let terminal = find(id, gate, cx)?;
                let mut copies = None;
                if let Some(command) = text_arg(args, "command") {
                    free(command, Some(id), gate, cx)?;
                    copies = guarded(id, command, cx).await?;
                    let mut typed = Typed::text(&terminal, &launched(id, command, false, cx)?);
                    typed.press("enter", cx).await?;
                }
                let text = report(id, &terminal, args, (WAIT, IDLE), gate, cx).await?;
                let mut out: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
                out["already_open"] = json!(true);
                return with_copies(out.to_string(), copies);
            }
            let id = terms.update(cx, |terms, cx| {
                if terms.profiles.is_none() {
                    terms.profiles = Some(malakt_term::profile::detect());
                }
                if let Some(shell) = shell {
                    if !terms.profiles().iter().any(|p| p.id == shell) {
                        let ids: Vec<_> = terms.profiles().iter().map(|p| p.id.clone()).collect();
                        return Err(format!(
                            "shell は {} のどれかです: {shell}",
                            ids.join(" / ")
                        ));
                    }
                }
                terms.open_for_bot_with(bot, text_arg(args, "name"), shell, dir, gate, cx)
            })?;
            if let Some(group) = text_arg(args, "group") {
                terms.update(cx, |terms, cx| {
                    terms.group_tabs(vec![id], Some(group.to_owned()), cx)
                });
            }
            let terminal = find(id, gate, cx)?;
            let mut copies = None;
            if let Some(command) = text_arg(args, "command") {
                for _ in 0..ticks(PROMPT_WAIT) {
                    if terminal.exited() || !terminal.tail(1).is_empty() {
                        break;
                    }
                    cx.background_executor().timer(STEP).await;
                }
                copies = guarded(id, command, cx).await?;
                let command = launched(id, command, true, cx)?;
                terminal.input(&format!("{command}\r"));
            }
            let text = report(id, &terminal, args, (WAIT, IDLE), gate, cx).await?;
            with_copies(text, copies)
        }
        "send" => {
            let id = id_arg(args)?;
            let mut keys = keys_arg(args)?;
            let text = terminal_text(args);
            if terminal_bare_enter(args) {
                keys.push("enter");
            }
            if text.is_none() && keys.is_empty() {
                return Err(
                    "send には text（入力する文字）か keys（[\"enter\"] のような配列）が必要です"
                        .into(),
                );
            }
            let terminal = find(id, gate, cx)?;
            if terminal.exited() {
                let id = gate.told(id);
                return Err(format!("ターミナル {id} のシェルは終わっています"));
            }
            let mut typed = Typed::left(&terminal, "");
            let mut copies = None;
            if let Some(text) = text {
                free(text, Some(id), gate, cx)?;
                copies = guarded(id, text, cx).await?;
                let enter = args.get("enter").and_then(Value::as_bool) != Some(false);
                typed = if text.contains('\n') {
                    terminal.paste(text);
                    Typed::left(&terminal, text)
                } else if enter {
                    Typed::text(&terminal, &launched(id, text, false, cx)?)
                } else {
                    Typed::text(&terminal, text)
                };
                if enter {
                    typed.press("enter", cx).await?;
                }
            }
            for key in &keys {
                typed.press(key, cx).await?;
            }
            typed.left = 0;
            let text = report(id, &terminal, args, (WAIT, IDLE), gate, cx).await?;
            with_copies(text, copies)
        }
        "read" => {
            let id = id_arg(args)?;
            let terminal = find(id, gate, cx)?;
            report(id, &terminal, args, (0., IDLE), gate, cx).await
        }
        "close" => {
            let id = id_arg(args)?;
            find(id, gate, cx)?;
            let name = cx.update(|cx| tab_name(id, cx)).unwrap_or_default();
            terms.update(cx, |terms, cx| terms.end(id, cx));
            Ok(json!({"closed": gate.told(id), "name": name.as_ref()}).to_string())
        }
        other => Err(format!("action が正しくありません: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        bot_label, free_number, opened_summary, parse_key, summary, summary_of, summary_tab,
        tab_in, ticks, unknown_session, Kept, Watch,
    };
    use serde_json::json;

    #[test]
    fn the_number_of_a_new_terminal_is_the_smallest_one_not_in_use() {
        assert_eq!(free_number(&[]), 1);
        assert_eq!(free_number(&[1]), 2);
        assert_eq!(free_number(&[2]), 1);
        assert_eq!(free_number(&[3, 1]), 2);
        assert_eq!(free_number(&[2, 1]), 3);
    }

    #[test]
    fn a_session_from_outside_the_chat_is_opened_with_a_command() {
        assert!(unknown_session("q7xk2mvp").contains("agy --conversation q7xk2mvp"));
    }

    #[test]
    fn the_name_of_a_bot_terminal_carries_its_number() {
        assert_eq!(bot_label(None, "q7xk2mvp", 1), "q7xk2mvp#1");
        assert_eq!(
            bot_label(Some("h3nd8wzr"), "q7xk2mvp", 2),
            "h3nd8wzr（q7xk2mvp#2）"
        );
    }

    #[test]
    fn a_row_opens_only_a_terminal_of_the_same_launch() {
        let (now, before) = (3 << 32, 5 << 32);
        assert_eq!(tab_in(now | 4, now), Some(4));
        assert_eq!(tab_in(before | 4, now), None);
        assert_eq!(tab_in(4, now), Some(4));
    }

    #[test]
    fn the_row_of_a_terminal_call_says_the_name_of_the_terminal() {
        let send = summary_of(
            &json!({"action": "send", "id": 7, "text": "h3nd8wzr"}),
            Some("q7xk2mvp#1"),
        );
        assert_eq!(send, "ターミナル q7xk2mvp#1 に入力: h3nd8wzr");
        let args = json!({"action": "open"});
        let output = json!({"id": 4, "name": "q7xk2mvp#2"}).to_string();
        assert_eq!(
            opened_summary(&args, &output).unwrap(),
            "ターミナル q7xk2mvp#2 を開く"
        );
    }

    #[test]
    fn only_a_running_bot_terminal_in_the_background_is_released() {
        let kept = Kept {
            bot: true,
            lent: false,
            hidden: true,
            exited: false,
        };
        assert!(kept.may_release());
        assert!(!Kept { bot: false, ..kept }.may_release());
        assert!(!Kept { lent: true, ..kept }.may_release());
        assert!(!Kept {
            hidden: false,
            ..kept
        }
        .may_release());
        assert!(!Kept {
            exited: true,
            ..kept
        }
        .may_release());
    }

    #[test]
    fn key_names_are_read_with_their_modifiers() {
        assert_eq!(parse_key("Ctrl+C"), ("c".into(), true, false, false));
        assert_eq!(parse_key("shift+tab"), ("tab".into(), false, false, true));
        assert_eq!(parse_key("esc"), ("escape".into(), false, false, false));
        assert_eq!(
            parse_key("alt+return"),
            ("enter".into(), false, true, false)
        );
        assert_eq!(parse_key("+"), ("+".into(), false, false, false));
    }

    #[test]
    fn the_row_of_a_terminal_call_names_its_tab() {
        let send =
            summary(&json!({"action": "send", "id": 7, "text": "q7xk2mvp", "keys": ["esc"]}));
        assert_eq!(send, "ターミナル 7 に入力: q7xk2mvp [esc]");
        assert_eq!(summary_tab(&send), Some(Some(7)));
        let open = summary(&json!({"action": "open", "command": "q7xk2mvp"}));
        assert_eq!(open, "ターミナルを開く: q7xk2mvp");
        assert_eq!(summary_tab(&open), Some(None));
        assert_eq!(
            summary_tab(&summary(&json!({"action": "read", "id": 12}))),
            Some(Some(12))
        );
        assert_eq!(summary_tab("コマンドを実行: ls"), None);
        let args = json!({"action": "open", "command": "q7xk2mvp"});
        let done = opened_summary(&args, &json!({"id": 4, "screen": ""}).to_string()).unwrap();
        assert_eq!(done, "ターミナル 4 を開く: q7xk2mvp");
        assert_eq!(summary_tab(&done), Some(Some(4)));
        assert_eq!(
            opened_summary(&json!({"action": "read", "id": 4}), "{\"id\":4}"),
            None
        );
    }

    #[test]
    fn the_english_row_of_a_terminal_call_names_its_tab_too() {
        use malakt_words::{within, Lang};
        let rows = within(Lang::En, || {
            [
                summary(&json!({"action": "send", "id": 7, "text": "q7xk2mvp"})),
                summary(&json!({"action": "close", "id": 12})),
                summary(&json!({"action": "open", "command": "q7xk2mvp"})),
            ]
        });
        assert_eq!(rows[0], "Terminal 7: type q7xk2mvp");
        let tabs = rows.map(|row| summary_tab(&row));
        assert_eq!(tabs, [Some(Some(7)), Some(Some(12)), Some(None)]);
    }

    #[test]
    fn opening_and_typing_are_confirmed_and_reading_is_not() {
        for (action, asks) in [
            ("open", true),
            ("send", true),
            ("read", false),
            ("list", false),
            ("close", false),
        ] {
            assert_eq!(
                malakt_ai::permit::asks(super::TOOL, &json!({"action": action})),
                asks,
                "{action}"
            );
        }
    }

    #[test]
    fn an_empty_text_to_send_presses_enter() {
        let row = |args| summary_of(&args, None);
        assert_eq!(
            row(json!({"action": "send", "id": 7, "text": ""})),
            "ターミナル 7 に入力: [enter]"
        );
        assert_eq!(
            row(json!({"action": "send", "id": 7, "enter": true})),
            "ターミナル 7 に入力: [enter]"
        );
        assert_eq!(
            row(json!({"action": "send", "id": 7, "text": "", "enter": false})),
            "ターミナル 7 に入力: "
        );
        assert_eq!(
            row(json!({"action": "send", "id": 7, "command": "q7xk2mvp"})),
            "ターミナル 7 に入力: q7xk2mvp"
        );
    }

    #[test]
    fn waiting_is_counted_in_steps() {
        assert_eq!(ticks(0.), 0);
        assert_eq!(ticks(0.25), 3);
        assert_eq!(ticks(2.), 20);
    }

    fn until(watch: &mut Watch, screen: impl Fn(u64) -> (u64, u64)) -> (u64, bool) {
        loop {
            if let Some(changing) = watch.settled() {
                return (watch.spent, changing);
            }
            let (check, words) = screen(watch.spent);
            watch.look(check, words);
        }
    }

    #[test]
    fn a_still_screen_is_settled_after_the_idle_time() {
        let mut watch = Watch::new(600., 2., 7, 7);
        assert_eq!(until(&mut watch, |_| (7, 7)), (20, false));
    }

    #[test]
    fn a_screen_that_only_repeats_itself_does_not_hold_a_long_wait() {
        let mut watch = Watch::new(600., 2., 0, 0);
        assert_eq!(until(&mut watch, |at| (at % 4 + 1, at % 4)), (204, true));
    }

    #[test]
    fn a_screen_with_new_words_is_waited_for_to_the_end() {
        let mut watch = Watch::new(30., 2., 0, 0);
        assert_eq!(until(&mut watch, |at| (at + 1, at + 1)), (300, true));
    }
}
