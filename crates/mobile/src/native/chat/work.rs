use super::hands::{held, Shared};
use super::host;
use crate::pc;
use anyhow::{ensure, Context, Result};
use malakt_ai::fence;
use malakt_ai::tools::{
    save_rule, INTO_FOLDER, MKDIR_ONLY, RUN_SHELL, SAVE_FOLDER, SLACK_FETCH, TERMINAL,
};
use malakt_core::{bots::AiBot, chats::files_shown, lock, now_ms, AgentRun, Store};
use malakt_screens::native::pcs::{self, choice};
use malakt_words::{mark, say, tell};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_secs(25);
const STEP: Duration = Duration::from_millis(150);
const PACE: Duration = Duration::from_millis(100);
pub(super) const SENT_ALREADY: &str = mark!("この発言は送信済みです");
pub(super) const REMOVED: &str = pc::UNLINKED;
const CALL: &str = "```malakt-tool";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Answer {
    Allow,
    Always,
    Deny,
}

struct Later {
    mark: String,
    text: String,
    files: Vec<Value>,
}

#[derive(Default)]
struct Work {
    revision: u64,
    turn: u64,
    running: bool,
    speaking: bool,
    talking: bool,
    before: String,
    text: String,
    steps: Vec<Value>,
    asks: Value,
    answer: Option<Answer>,
    always: BTreeSet<(String, String)>,
    open: bool,
    cut: bool,
    later: Vec<Later>,
    past: Vec<Value>,
    seen: usize,
}

static WORKS: Mutex<BTreeMap<String, Work>> = Mutex::new(BTreeMap::new());
static NEWS: Condvar = Condvar::new();

fn works() -> MutexGuard<'static, BTreeMap<String, Work>> {
    WORKS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn change<T>(chat: &str, change: impl FnOnce(&mut Work) -> T) -> T {
    let mut works = works();
    let work = works.entry(chat.to_owned()).or_default();
    work.revision += 1;
    let made = change(work);
    NEWS.notify_all();
    made
}

fn paused(
    works: MutexGuard<'static, BTreeMap<String, Work>>,
    pause: Duration,
) -> MutexGuard<'static, BTreeMap<String, Work>> {
    let waited = NEWS.wait_timeout(works, pause);
    waited.unwrap_or_else(PoisonError::into_inner).0
}

pub(crate) fn watch(chat: &str, after: u64) -> Value {
    let until = Instant::now() + POLL;
    if let Some(news) = host::watch(chat, after) {
        return news;
    }
    let mut works = works();
    let written = |works: &BTreeMap<String, Work>| {
        let work = works.get(chat);
        work.is_some_and(|work| work.revision > after && !work.text.is_empty())
    };
    if after > 0 && written(&works) {
        drop(works);
        std::thread::sleep(PACE);
        works = self::works();
    }
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let work = works.get(chat);
        if left.is_zero() || work.is_some_and(|work| work.revision > after) {
            return match work {
                Some(work) => json!({
                    "revision": work.revision,
                    "running": work.running || work.speaking,
                    "steps": work.steps,
                    "asks": work.asks,
                    "text": work.written(&written_words(&work.text)),
                    "rows": work.rows(),
                }),
                None => {
                    json!({"revision": 0, "running": false, "steps": [], "asks": null, "text": ""})
                }
            };
        }
        works = paused(works, left);
        drop(works);
        if let Some(news) = host::watch(chat, after) {
            return news;
        }
        works = self::works();
    }
}

fn words_before_call(text: &str) -> String {
    let words = text.split(CALL).next().unwrap_or_default();
    fence::without_empty(words).trim().to_owned()
}

fn written_words(text: &str) -> String {
    words_before_call(fence::settled(text))
}

impl Work {
    fn written(&self, now: &str) -> String {
        let parts = [self.before.as_str(), now];
        let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        parts.join("\n\n")
    }

    fn next_text(&mut self) {
        self.before = self.written(&words_before_call(&self.text));
        self.text.clear();
    }

    fn unsaid(&self, now: &str) -> Vec<Value> {
        let mut rows = Vec::new();
        if let Some(steps) = self.steps.get(self.seen..).filter(|new| !new.is_empty()) {
            rows.push(json!({"kind": "steps", "steps": steps}));
        }
        let text = self.written(now);
        if !text.trim().is_empty() {
            rows.push(json!({"kind": "bot", "text": text}));
        }
        rows
    }

    fn rows(&self) -> Vec<Value> {
        if self.past.is_empty() && self.later.is_empty() {
            return Vec::new();
        }
        let mut rows = self.past.clone();
        rows.extend(
            self.unsaid(&written_words(&self.text))
                .into_iter()
                .map(|mut row| {
                    row["writing"] = json!(row["kind"] == "bot");
                    row
                }),
        );
        rows.extend(self.later.iter().map(|one| {
            let acts = [act("now", "zap", say!("止めて送信")), act("cancel", "x", say!("キャンセル"; "queue"))];
            let wait = json!({"icon": "clock", "text": say!("送信待ち"), "acts": acts});
            json!({"kind": "me", "text": one.text, "mark": one.mark, "files": files_shown(&one.files), "wait": wait})
        }));
        rows
    }

    fn goes(&self, chat: &str) -> bool {
        self.open && super::turns().get(chat) == Some(&self.turn)
    }
}

fn act(id: &str, icon: &str, name: &str) -> Value {
    json!({"id": id, "icon": icon, "name": name})
}

pub(super) fn steer(chat: &str, mark: &str, text: &str, files: &[Value]) -> bool {
    change(chat, |work| {
        let goes = work.goes(chat);
        if goes {
            work.later.push(Later {
                mark: mark.to_owned(),
                text: text.to_owned(),
                files: files.to_vec(),
            });
        }
        goes
    })
}

pub(super) fn waits(chat: &str, mark: &str, act: &str) -> Result<bool> {
    change(chat, |work| {
        let at = work.later.iter().position(|one| one.mark == mark);
        let at = at.filter(|_| work.goes(chat)).context(tell(SENT_ALREADY))?;
        let chosen = work.later.remove(at);
        let now = act == "now";
        if now {
            work.later.insert(0, chosen);
            work.cut = true;
        }
        Ok(now)
    })
}

pub(super) struct Told {
    pub text: String,
    pub files: Vec<Value>,
}

pub(super) fn heard(turn: &super::Turn, ends: bool) -> Option<Vec<Told>> {
    change(&turn.chat, |work| {
        if work.turn != turn.number() {
            return None;
        }
        let told = std::mem::take(&mut work.later);
        if told.is_empty() {
            work.open &= !ends;
            return None;
        }
        let rows = work.unsaid(&words_before_call(&work.text));
        work.past.extend(rows);
        work.seen = work.steps.len();
        work.before.clear();
        work.text.clear();
        for one in &told {
            let row = json!({
                "kind": "me", "text": one.text, "mark": one.mark, "files": files_shown(&one.files),
            });
            work.past.push(row);
        }
        Some(told.into_iter().map(Later::told).collect())
    })
}

impl Later {
    fn told(self) -> Told {
        Told {
            text: self.text,
            files: self.files,
        }
    }
}

pub(super) fn left(turn: &super::Turn) -> Vec<Told> {
    change(&turn.chat, |work| {
        if work.turn != turn.number() {
            return Vec::new();
        }
        work.open = false;
        work.later.drain(..).map(Later::told).collect()
    })
}

pub(super) fn resumed(turn: &super::Turn) -> bool {
    change(&turn.chat, |work| {
        if work.turn != turn.number() || !std::mem::take(&mut work.cut) {
            return false;
        }
        let Some(next) = super::turns().get(&turn.chat).copied() else {
            return false;
        };
        turn.becomes(next);
        work.turn = next;
        true
    })
}

fn occupied(works: &BTreeMap<String, Work>, chat: &str) -> bool {
    works.get(chat).is_some_and(|work| {
        let going = super::turns().contains_key(chat);
        work.running && !work.steps.is_empty() || going && (work.running || work.speaking)
    })
}

pub(super) fn speaks(chat: &str) -> bool {
    host::speaks(chat) || occupied(&works(), chat)
}

pub(super) fn nudge() {
    let _works = works();
    NEWS.notify_all();
}

pub(super) fn sits(turn: &super::Turn) {
    change(&turn.chat, |work| work.turn = turn.number());
}

pub(super) fn ends(chat: &str) {
    while speaks(chat) {
        drop(paused(works(), STEP));
    }
}

pub(super) struct Speaking(super::Turn);

impl Speaking {
    pub fn begin(turn: &super::Turn) -> Self {
        change(&turn.chat, |work| {
            work.turn = turn.number();
            work.speaking = true;
            work.talking = false;
            work.before.clear();
            work.text.clear();
            work.steps.clear();
            work.asks = Value::Null;
            work.answer = None;
            work.open = true;
            work.cut = false;
            work.later.clear();
            work.past.clear();
            work.seen = 0;
        });
        Self(turn.clone())
    }
}

impl Drop for Speaking {
    fn drop(&mut self) {
        change(&self.0.chat, |work| {
            if work.turn == self.0.number() {
                work.speaking = false;
                work.asks = Value::Null;
                work.open = false;
                work.before.clear();
                work.text.clear();
                work.later.clear();
                work.past.clear();
            }
        });
    }
}

pub(super) fn write(turn: &super::Turn, part: Option<&str>) {
    change(&turn.chat, |work| {
        if work.turn != turn.number() {
            return;
        }
        match part {
            Some(part) => work.text.push_str(part),
            None => work.next_text(),
        }
    });
}

pub(super) fn step(turn: &super::Turn, at: Option<usize>, row: &Value) -> usize {
    change(&turn.chat, |work| {
        if work.turn != turn.number() {
            return 0;
        }
        match at.and_then(|at| work.steps.get_mut(at)) {
            Some(step) => *step = row.clone(),
            None if at.is_none() => work.steps.push(row.clone()),
            None => {}
        }
        at.unwrap_or(work.steps.len() - 1)
    })
}

pub(super) fn permitted(
    turn: &super::Turn,
    at: &str,
    (place, name): (&str, &str),
    tool: &str,
    text: &str,
    once: bool,
) -> bool {
    let pc = Some(name).filter(|name| !name.is_empty());
    if let Some(answer) = host::confirm(at, turn, (tool, text, pc), once) {
        return answer;
    }
    let always = (place.to_owned(), tool.to_owned());
    let mut works = works();
    let mut mine = None;
    let answer = loop {
        if !turn.going() {
            break Answer::Deny;
        }
        let work = works.entry(at.to_owned()).or_default();
        if mine.is_some() {
            if let Some(answer) = work.answer.take() {
                break answer;
            }
        } else if !once && work.always.contains(&always) {
            return true;
        } else if work.asks.is_null() && work.answer.is_none() {
            work.revision += 1;
            let id = work.revision;
            work.asks = json!({"id": id, "tool": tool, "text": text, "pc": name});
            mine = Some(id);
            NEWS.notify_all();
        }
        works = paused(works, STEP);
    };
    let work = works.entry(at.to_owned()).or_default();
    if mine.is_some_and(|id| work.asks.is_null() || work.asks["id"] == id) {
        work.asks = Value::Null;
        work.answer = None;
    }
    if answer == Answer::Always {
        work.always.insert(always);
    }
    work.revision += 1;
    NEWS.notify_all();
    answer != Answer::Deny
}

pub(crate) fn decide(chat: &str, ask: u64, answer: Answer) -> Result<()> {
    if let Some(done) = host::decide(chat, ask, answer) {
        return done;
    }
    change(chat, |work| {
        ensure!(work.asks["id"] == ask, say!("確認は終わっています"));
        work.asks = Value::Null;
        work.answer = Some(answer);
        Ok(())
    })
}

pub(crate) fn busy() -> bool {
    works()
        .values()
        .any(|work| work.talking || work.running && work.asks.is_null())
}

pub(super) struct Talking<'a>(&'a super::Turn);

impl<'a> Talking<'a> {
    pub fn begin(turn: &'a super::Turn) -> Self {
        let talking = Self(turn);
        talking.change(|work| {
            work.talking = true;
            work.next_text();
        });
        talking
    }

    pub fn says(&self, text: &str) {
        if !self.0.is_in_room() {
            self.change(|work| work.text = text.to_owned());
        }
    }

    fn change(&self, act: impl FnOnce(&mut Work)) {
        change(&self.0.chat, |work| {
            if work.turn == self.0.number() {
                act(work);
            }
        });
    }
}

impl Drop for Talking<'_> {
    fn drop(&mut self) {
        self.change(|work| work.talking = false);
        pc::settle(busy());
    }
}

pub(super) fn runs_note(values: &super::Values, before: &[Value]) -> Option<String> {
    let given = |key: &str| values.get(key).is_some_and(|text| !text.is_empty());
    let on = given("pc") && given("pcSecret");
    on.then(|| malakt_ai::cli::talks_note(&runs_in(before, &values["pc"]), |_| None))?
}

pub(super) struct Runner {
    turn: super::Turn,
    pc: pcs::Pc,
    shell: String,
    secret: String,
    bot: (String, String),
    runs: Mutex<Vec<AgentRun>>,
}

fn runs_in(items: &[Value], pc: &str) -> Vec<AgentRun> {
    let jobs = |item: &Value| item["jobs"].as_array().cloned().unwrap_or_default();
    items
        .iter()
        .flat_map(|item| [vec![item.clone()], jobs(item)].concat())
        .filter(|item| item["pc"].as_str().is_none_or(|at| at == pc))
        .filter_map(|item| serde_json::from_value(item["run"].clone()).ok())
        .collect()
}

impl Runner {
    pub fn new(
        s: &Store,
        turn: &super::Turn,
        bot: &AiBot,
        values: &super::Values,
        before: &[Value],
    ) -> Result<Option<Self>> {
        let text = |key: &str| values.get(key).map(String::as_str).unwrap_or_default();
        let (id, secret) = (text("pc"), text("pcSecret"));
        if id.is_empty() || secret.is_empty() {
            return Ok(None);
        }
        let Some(pc) = pcs::saved(s)?.into_iter().find(|pc| pc.id == id) else {
            return Ok(None);
        };
        change(&turn.chat, |work| {
            work.turn = turn.number();
            work.running = true;
        });
        Ok(Some(Self {
            turn: turn.clone(),
            pc,
            shell: text("pcShell").to_owned(),
            secret: secret.to_owned(),
            bot: (bot.id.clone(), bot.name.clone()),
            runs: Mutex::new(runs_in(before, id)),
        }))
    }

    pub fn takes(name: &str) -> bool {
        matches!(name, RUN_SHELL | TERMINAL | SLACK_FETCH)
    }

    pub fn guide(&self) -> String {
        let folder = format!("PC のドキュメントのフォルダーの {SAVE_FOLDER}");
        format!(
            "{RUN_SHELL}・{TERMINAL}・{SLACK_FETCH} は、ユーザーの PC「{}」で動きます。\n{MKDIR_ONLY} {INTO_FOLDER}\n{}",
            self.pc.name,
            save_rule(&folder)
        )
    }

    pub fn place(&self) -> (&str, &str) {
        (&self.pc.id, &self.pc.name)
    }

    fn known(&self, store: &Shared) -> bool {
        pcs::registered(&held(store), &self.pc.id)
    }

    pub fn run(
        &self,
        store: &Shared,
        name: &str,
        args: &Value,
        keep: &dyn Fn(Value),
    ) -> Result<String, String> {
        if !self.known(store) {
            return Err(tell(REMOVED).into());
        }
        let open = lock::allows_outside(&held(store), now_ms() / 1000);
        if !open.map_err(|why| why.to_string())? {
            return Err(say!("ロック中です").into());
        }
        let runs = held(&self.runs).clone();
        let caller = pc::Caller {
            pc: &self.pc,
            shell: &self.shell,
            secret: &self.secret,
            bot: &self.bot.0,
            name: &self.bot.1,
            runs: &runs,
        };
        let going = || self.turn.going() && self.known(store);
        let ran = pc::tool(&caller, name, args, &going);
        let known = self.known(store);
        if !known {
            pc::close(&self.pc.id);
        }
        let output = ran.map_err(|why| match known {
            true => why.to_string(),
            false => tell(REMOVED).to_owned(),
        })?;
        let output = match output {
            Value::String(text) => text,
            other => other.to_string(),
        };
        let run = malakt_ai::cli::resume_of(&output);
        let mut runs = held(&self.runs);
        if let Some(run) = run.filter(|run| runs.iter().all(|had| had.id != run.id)) {
            keep(json!({"k": "agent", "run": run, "pc": self.pc.id}));
            runs.push(run);
        }
        Ok(output)
    }

    fn change(&self, made: impl FnOnce(&mut Work)) {
        change(&self.turn.chat, |work| {
            if work.turn == self.turn.number() {
                made(work);
            }
        });
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.change(|work| {
            work.running = false;
            work.asks = Value::Null;
        });
        pc::settle(busy());
    }
}

pub(super) fn visible(text: &str) -> String {
    let hides = |c: char| {
        (c.is_control() && !matches!(c, '\n' | '\t'))
            || matches!(c,
                '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
                | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
                | '\u{ffa0}' | '\u{fff0}'..='\u{fff8}' | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
    };
    text.chars().fold(String::new(), |mut shown, c| {
        if hides(c) {
            shown.push_str(&format!("\\u{:04x}", u32::from(c)));
        } else {
            shown.push(c);
        }
        shown
    })
}

pub(super) fn words(name: &str, args: &Value) -> String {
    visible(&malakt_words::built_in(|| match name {
        RUN_SHELL => command_words(args),
        _ => told(name, args),
    }))
}

pub(super) fn said(name: &str, args: &Value) -> String {
    visible(&told(name, args))
}

fn command_words(args: &Value) -> String {
    let text = |key: &str| args[key].as_str().unwrap_or_default().trim();
    let command = text("command");
    match text("dir") {
        "" => command.to_owned(),
        dir => say!("{command}\n（{dir}）", command, dir),
    }
}

fn told(name: &str, args: &Value) -> String {
    let text = |key: &str| Some(args[key].as_str()?.trim()).filter(|text| !text.is_empty());
    if name == RUN_SHELL {
        return say!(
            "コマンドを実行: {command}",
            command = text("command").unwrap_or_default()
        );
    }
    if name == SLACK_FETCH {
        return malakt_ai::tools::summary(name, args);
    }
    terminal_told(args, None)
}

pub(super) fn named_row(name: &str, args: &Value, output: &str) -> Option<(String, u64)> {
    if name != malakt_ai::tools::TERMINAL {
        return None;
    }
    let row: Value = serde_json::from_str(output).ok()?;
    let tab = row["id"].as_u64().or_else(|| row["closed"].as_u64())?;
    let said = visible(&terminal_told(args, Some(row["name"].as_str()?)));
    Some((said, tab))
}

fn terminal_told(args: &Value, name: Option<&str>) -> String {
    let given = args["id"].as_u64().unwrap_or_default() & u64::from(u32::MAX);
    let id = name.map_or_else(|| given.to_string(), str::to_owned);
    let text = |key: &str| Some(args[key].as_str()?.trim()).filter(|text| !text.is_empty());
    let opened = text("command").or(text("name")).or(text("resume"));
    match args["action"].as_str() {
        Some("open") => match (opened, name) {
            (Some(what), None) => say!("ターミナルを開く: {what}", what),
            (None, None) => say!("ターミナルを開く"; "log").to_owned(),
            (Some(what), Some(_)) => say!("ターミナル {id} を開く: {what}", id, what),
            (None, Some(_)) => say!("ターミナル {id} を開く", id),
        },
        Some("send") => {
            let keys = args["keys"].as_array().into_iter().flatten();
            let keys = keys.filter_map(Value::as_str).map(|key| format!("[{key}]"));
            let enter = malakt_ai::tools::terminal_bare_enter(args).then(|| "[enter]".to_owned());
            let typed: Vec<String> = malakt_ai::tools::terminal_text(args)
                .map(|typed| typed.trim().to_owned())
                .into_iter()
                .chain(keys)
                .chain(enter)
                .collect();
            say!("ターミナル {id} に入力: {text}", id, text = typed.join(" "))
        }
        Some("read") => say!("ターミナル {id} を読む", id),
        Some("close") => say!("ターミナル {id} を閉じる", id),
        _ => say!("ターミナルの一覧を取得").to_owned(),
    }
}

pub(super) fn shell_name(s: &Store) -> Result<Option<String>> {
    let on = choice(s)?;
    let pcs = pcs::saved(s)?;
    Ok(pcs
        .into_iter()
        .find(|pc| pc.id == on.pc)
        .map(|pc| match on.name.is_empty() {
            true => pc.name,
            false => format!("{}　{}", pc.name, on.name),
        }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_screens::native::pcs::{chosen, SHELL};

    #[test]
    fn the_row_of_a_finished_terminal_call_says_the_name_of_the_terminal() {
        let args = serde_json::json!({"action": "send", "id": 7, "text": "h3nd8wzr"});
        let output = serde_json::json!({"id": 7, "name": "q7xk2mvp#1"}).to_string();
        let (row, tab) = named_row(malakt_ai::tools::TERMINAL, &args, &output).unwrap();
        assert_eq!(row, "ターミナル q7xk2mvp#1 に入力: h3nd8wzr");
        assert_eq!(tab, 7);
    }

    #[test]
    fn a_tool_call_is_not_shown_as_an_answer() {
        assert_eq!(written_words(&format!("名前は\n{CALL}\n{{")), "名前は");
        assert_eq!(written_words(CALL), "");
        assert_eq!(written_words("\n名前は"), "名前は");
        assert_eq!(written_words("名前は\n```mal"), "名前は");
        assert_eq!(written_words("```rust"), "");
        assert_eq!(written_words("```rust\nls"), "```rust\nls");
    }

    #[test]
    fn the_words_beside_a_tool_call_stay_while_the_next_text_is_written() {
        let turn = super::super::Turn::begin("f5wq8r");
        let speaking = Speaking::begin(&turn);
        write(&turn, Some(&format!("名前は\n{CALL}\n{{")));
        assert_eq!(watch("f5wq8r", 0)["text"], "名前は");
        write(&turn, None);
        assert_eq!(watch("f5wq8r", 0)["text"], "名前は");
        write(&turn, Some("まだ無い。"));
        assert_eq!(watch("f5wq8r", 0)["text"], "名前は\n\nまだ無い。");
        drop(speaking);
        assert_eq!(watch("f5wq8r", 0)["text"], "");
    }

    #[test]
    fn the_code_at_the_end_of_the_words_stays_whole_after_a_follow_up_is_heard() {
        let turn = super::super::Turn::begin("k3v9mt");
        let speaking = Speaking::begin(&turn);
        write(&turn, Some("名前は`q7xk2m`"));
        assert!(steer("k3v9mt", "m9z4q", "まだ無い。", &[]));
        assert_eq!(watch("k3v9mt", 0)["rows"][0]["text"], "名前は`q7xk2m");
        assert_eq!(heard(&turn, false).unwrap().len(), 1);
        assert_eq!(watch("k3v9mt", 0)["rows"][0]["text"], "名前は`q7xk2m`");
        drop(speaking);
    }

    #[test]
    fn a_talk_of_an_ai_cli_belongs_to_the_pc_it_ran_on() {
        let run = json!({"cli": "codex", "id": "h4n8wz2k", "shell": "r8", "dir": "/q7xk2m"});
        let items = [json!({"k": "agent", "run": run, "pc": "t5vb8n"})];
        assert_eq!(runs_in(&items, "t5vb8n").len(), 1);
        assert!(runs_in(&items, "x3kd9w").is_empty());
    }

    #[test]
    fn what_a_command_hides_is_shown() {
        let args = json!({"command": "ls \u{1b}] ; rm q7\u{7}\n\techo \u{202e}猫"});
        let shown = "ls \\u001b] ; rm q7\\u0007\n\techo \\u202e猫";
        assert_eq!(words(RUN_SHELL, &args), shown);
        assert_eq!(said(RUN_SHELL, &args), format!("コマンドを実行: {shown}"));
        let args = json!({"command": "claude -p 猫\u{e0020}\u{e007e}\u{3164}\u{ad}"});
        let shown = "claude -p 猫\\ue0020\\ue007e\\u3164\\u00ad";
        assert_eq!(words(RUN_SHELL, &args), shown);
    }

    #[test]
    fn a_bot_uses_the_pc_and_the_shell_chosen_in_the_settings() {
        let mut s = Store::open_in_memory().unwrap();
        let bot = s.create_ai_bot("t6wy8k", "").unwrap().id;
        let row = |id: &str, added: i64| json!({"id": id, "name": "p7a2b4", "port": 1, "addresses": [], "added": added});
        let both = json!([row("n5c8vr", 2), row("h4n8wz", 1)]).to_string();
        s.set_setting("mobile.pcs", Some(&both)).unwrap();
        assert_eq!(chosen(&s).unwrap().unwrap()["text"], "自動");
        let kept = json!({"pc": "h4n8wz", "shell": "w8r3kd", "name": "m2c7yd"});
        s.set_setting(SHELL, Some(&kept.to_string())).unwrap();
        let original = super::super::open(&s, &bot, None, None, None).unwrap();
        assert_eq!(original["values"]["pc"], "h4n8wz");
        assert_eq!(original["values"]["pcShell"], "w8r3kd");
        let name = pcs::saved(&s).unwrap()[1].name.clone();
        assert_eq!(
            chosen(&s).unwrap().unwrap()["text"],
            format!("{name}　m2c7yd")
        );
        s.set_setting(SHELL, Some("off")).unwrap();
        let original = super::super::open(&s, &bot, None, None, None).unwrap();
        assert_eq!(original["values"]["pc"], "");
        assert_eq!(chosen(&s).unwrap().unwrap()["text"], "使わない");
        s.set_setting(SHELL, None).unwrap();
        assert_eq!(choice(&s).unwrap().pc, "n5c8vr");
        s.set_setting("mobile.pcs", None).unwrap();
        assert_eq!(chosen(&s).unwrap(), None);
    }

    #[test]
    fn a_way_to_send_a_waiting_message_is_told_with_its_icon_and_name() {
        assert_eq!(
            act("q7xk", "w4n9", "k3vn"),
            serde_json::json!({"id": "q7xk", "icon": "w4n9", "name": "k3vn"})
        );
    }

    fn on_screen(at: &str) -> Value {
        let until = Instant::now() + Duration::from_secs(2);
        let mut works = works();
        loop {
            match works.get(at) {
                Some(work) if !work.asks.is_null() => return work.asks.clone(),
                _ => assert!(Instant::now() < until, "確認が出ない"),
            }
            works = paused(works, STEP);
        }
    }

    #[test]
    fn a_second_question_waits_while_the_first_is_on_the_screen() {
        let at = "v8kq3mzt";
        let turn = super::super::Turn::begin(at);
        let ask = |tool: &'static str| {
            let (tell, told) = std::sync::mpsc::channel();
            let turn = turn.clone();
            std::thread::spawn(move || {
                tell.send(permitted(&turn, at, ("m3kq9z", ""), tool, "t4hz9w", true))
            });
            told
        };
        let first = ask("k3vn8rtc");
        let shown = on_screen(at);
        assert_eq!(shown["tool"], "k3vn8rtc");
        let second = ask("b8nq3vhd");
        assert!(second.recv_timeout(STEP * 3).is_err());
        assert_eq!(on_screen(at)["tool"], "k3vn8rtc");
        decide(at, shown["id"].as_u64().unwrap(), Answer::Allow).unwrap();
        assert_eq!(first.recv_timeout(Duration::from_secs(2)), Ok(true));
        let next = on_screen(at);
        assert_eq!(next["tool"], "b8nq3vhd");
        decide(at, next["id"].as_u64().unwrap(), Answer::Deny).unwrap();
        assert_eq!(second.recv_timeout(Duration::from_secs(2)), Ok(false));
    }
}
