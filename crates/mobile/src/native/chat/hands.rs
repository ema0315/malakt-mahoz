use super::{
    app_tools, attached, jobs, lock, media, now_ms, peers, reactions, services, usage,
    with_carried, work, Going, Values, STOPPED,
};
use crate::pc::DONE_ALREADY;
use crate::{data_tools, gh, manifest, plugins};
use anyhow::Result;
use malakt_ai::advice;
use malakt_ai::api::{self, ToolDef};
use malakt_ai::compact::POOL_TOOL;
use malakt_ai::peers::ASK_BOT;
use malakt_ai::permit::{self, GH};
use malakt_ai::provider::{Effort, Endpoint, Wire};
use malakt_ai::talk::{asked_to_see, Line, Step, ToolState, Tools, CHOICE, COMPACT, REACT};
use malakt_ai::tools::{RUN_SHELL, TERMINAL};
use malakt_ai::upkeep::Shown;
use malakt_ai::usage::Tokens;
use malakt_ai::wire::{ToolCall, Turn};
use malakt_core::{bots::AiBot, Actor, Error, Store, Task};
use malakt_words::say;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub(super) type Shared<'a> = Mutex<&'a mut Store>;

pub(super) fn held<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(in crate::native) struct Letter<'a> {
    pub values: &'a Values,
    pub endpoint: &'a Endpoint,
    pub body: &'a Value,
    pub model: &'a str,
    pub effort: Effort,
    pub turns: &'a [Turn],
    pub turn: Option<&'a Going>,
}

pub(in crate::native) trait Reach {
    fn endpoint(&self, v: &Values, model: &str, effort: Effort) -> Result<Endpoint> {
        services::destination(v, model, effort)
    }

    fn send(&self, letter: &Letter, says: &dyn Fn(&str)) -> Result<Value, String>;

    fn spent(&self, v: &Values, model: &str, tokens: Option<Tokens>) {
        usage::spent(None, v, model, tokens);
    }
}

fn defined(tool: &Value) -> Option<ToolDef> {
    let schema = tool.get("inputSchema").or_else(|| tool.get("input_schema"));
    Some(ToolDef {
        name: tool["name"].as_str()?.to_owned().into(),
        description: tool["description"].as_str()?.to_owned().into(),
        schema: schema?.clone(),
    })
}

pub(super) fn shared(names: &[&str]) -> Vec<Value> {
    let known = api::tools().iter().filter(|t| names.contains(&t.name));
    known
        .map(|t| json!({"name":t.name,"description":t.description,"inputSchema":t.schema}))
        .collect()
}

pub(super) const TALK: [&str; 5] = [REACT, CHOICE, ASK_BOT, POOL_TOOL, COMPACT];

#[derive(Default)]
struct Made {
    reacted: Vec<String>,
    jobs: Vec<Value>,
    goes: Vec<Value>,
    rows: Vec<(String, Value)>,
    account: Option<Value>,
    halted: Option<String>,
}

pub(super) struct Outcome {
    pub reacted: Vec<String>,
    pub jobs: Vec<Value>,
    pub goes: Vec<Value>,
    pub account: Option<Value>,
}

pub(super) struct Hands<'a, 's> {
    pub store: &'a Shared<'s>,
    pub turn: Going,
    pub bot: AiBot,
    pub values: Mutex<Values>,
    pub run: permit::Run,
    pub pc: Option<work::Runner>,
    pub peers: Option<peers::Peers>,
    pub routine: Mutex<Option<(String, String)>>,
    pub asker: String,
    all: Vec<ToolDef>,
    plugin_writes: BTreeSet<String>,
    made: Mutex<Made>,
    shown: Mutex<Shown>,
}

pub(super) struct Given {
    pub all: Vec<ToolDef>,
    pub plugin_writes: BTreeSet<String>,
}

fn names(tools: &[Value]) -> impl Iterator<Item = String> + '_ {
    let names = tools.iter().filter_map(|tool| tool["name"].as_str());
    names.map(str::to_owned)
}

impl Given {
    pub fn of(s: &Store, v: &Values, read_only: bool, pc: bool, peers: bool) -> Result<Self> {
        let reads = plugins::tools(s, true)?;
        let writes = plugins::write_tools(s)?;
        let github = gh::connected(s, v)?;
        let plugin_reads: BTreeSet<String> = names(&reads).collect();
        let fits = |tool: &Value| {
            let name = tool["name"].as_str().unwrap_or_default();
            if read_only {
                return permit::reads(name) || plugin_reads.contains(name);
            }
            match name {
                GH => github,
                ASK_BOT => peers,
                name if work::Runner::takes(name) => pc,
                _ => true,
            }
        };
        let all = super::every_tool(s)?;
        Ok(Self {
            all: all
                .iter()
                .filter(|tool| fits(tool))
                .filter_map(defined)
                .collect(),
            plugin_writes: names(&writes).collect(),
        })
    }

    pub fn plugins(&self) -> Vec<String> {
        plugins_of(&self.all)
    }
}

fn plugins_of(all: &[ToolDef]) -> Vec<String> {
    let own = all.iter().map(|tool| tool.name.to_string());
    own.filter(|name| manifest::split_tool_name(name).is_some())
        .collect()
}

pub(super) fn label(store: &Shared, call: &ToolCall) -> String {
    match work::Runner::takes(&call.name) {
        true => work::said(&call.name, &call.args),
        false => app_tools::label(&held(store), &call.name, &call.args),
    }
}

pub(super) struct Seat {
    pub bot: AiBot,
    pub values: Values,
    pub run: permit::Run,
    pub pc: Option<work::Runner>,
    pub peers: Option<peers::Peers>,
    pub routine: Option<(String, String)>,
}

impl<'a, 's> Hands<'a, 's> {
    pub fn new(store: &'a Shared<'s>, turn: &Going, seat: Seat, given: Given) -> Self {
        let asker = seat.values.get(peers::ASKER).unwrap_or(&turn.chat);
        let shown = seat.values.get(super::upkeep::SHOWN);
        let shown: Option<Task> = shown.and_then(|task| serde_json::from_str(task).ok());
        Self {
            store,
            turn: turn.clone(),
            asker: asker.clone(),
            bot: seat.bot,
            values: Mutex::new(seat.values),
            run: seat.run,
            pc: seat.pc,
            peers: seat.peers,
            routine: Mutex::new(seat.routine),
            all: given.all,
            plugin_writes: given.plugin_writes,
            made: Mutex::default(),
            shown: Mutex::new(Shown::of(&shown)),
        }
    }

    pub fn halted(&self) -> Option<String> {
        held(&self.made).halted.clone()
    }

    pub fn moves(&self) -> Vec<Value> {
        let mut goes = std::mem::take(&mut held(&self.made).goes);
        goes.sort_by_key(|go| go["go"] != "lock");
        goes
    }

    pub fn outcome(&self) -> Outcome {
        let goes = self.moves();
        let made = std::mem::take(&mut *held(&self.made));
        Outcome {
            reacted: made.reacted,
            jobs: made.jobs,
            goes,
            account: made.account,
        }
    }

    pub fn label(&self, call: &ToolCall) -> String {
        label(self.store, call)
    }

    pub fn plugins(&self) -> Vec<String> {
        plugins_of(&self.all)
    }

    pub fn carry(&self, into: &mut Values) {
        let values = held(&self.values);
        for key in ["account", "github"] {
            if let Some(value) = values.get(key) {
                into.insert(key.into(), value.clone());
            }
        }
    }

    pub fn question(&self, call: &ToolCall) -> (String, Option<String>) {
        let (text, (_, pc)) = self.asked(call);
        (
            text,
            Some(pc).filter(|pc| !pc.is_empty()).map(str::to_owned),
        )
    }

    fn asked(&self, call: &ToolCall) -> (String, (&str, &str)) {
        let (name, args) = (call.name.as_str(), &call.args);
        let on_pc = self
            .pc
            .as_ref()
            .filter(|_| work::Runner::takes(name))
            .map(work::Runner::place);
        let text = match (on_pc, name) {
            (Some(_), _) if matches!(name, RUN_SHELL | TERMINAL) => {
                work::visible(&permit::explained(args, &work::words(name, args)))
            }
            (Some(_), _) => work::words(name, args),
            (None, GH) => {
                let line = gh::line(args).unwrap_or_default();
                work::visible(&permit::explained(args, &line))
            }
            _ => permit::question(&held(self.store), name, args, ""),
        };
        (text, on_pc.unwrap_or_default())
    }

    pub fn rows(&self, call: &str) -> Vec<Value> {
        let mut made = held(&self.made);
        let (own, rest) = std::mem::take(&mut made.rows)
            .into_iter()
            .partition(|(id, _)| id == call);
        made.rows = rest;
        let own: Vec<(String, Value)> = own;
        own.into_iter().map(|(_, row)| row).collect()
    }

    fn plugin_reads(&self, name: &str) -> Option<bool> {
        let own = manifest::split_tool_name(name).is_some();
        own.then(|| !self.plugin_writes.contains(name))
    }

    fn only_reads(&self, name: &str, args: &Value) -> bool {
        match name {
            GH => gh::words(args).is_ok_and(|words| gh::reads(&words)),
            _ => {
                permit::reads(name)
                    || app_tools::reads(name)
                    || data_tools::allowed(name, false)
                    || self.plugin_reads(name) == Some(true)
            }
        }
    }

    fn claim(&self) -> Result<()> {
        let mut routine = held(&self.routine);
        let Some((id, due)) = routine.as_ref() else {
            return Ok(());
        };
        let now = malakt_core::view::now();
        let took = lock::write_while_unlocked(&mut held(self.store), |s| {
            s.finish_due_routine(id, due, &now)
        })?;
        if !took && *due <= now {
            held(&self.made).halted = Some(malakt_words::tell(DONE_ALREADY).into());
            anyhow::bail!(malakt_words::tell(DONE_ALREADY));
        }
        *routine = None;
        Ok(())
    }

    fn write(&self, act: impl FnOnce(&mut Store) -> Result<Value>) -> Result<Value> {
        let actor = Actor::ai(&self.bot.name, None).by_bot(&self.bot.id, &self.bot.name);
        let mut s = held(self.store);
        let made = lock::write_while_unlocked(&mut s, |s| {
            s.acting(actor, act)
                .map_err(|why| Error::Invalid(why.to_string()))
        })?;
        Ok(made)
    }

    fn paying(&self) -> Values {
        let mut values = held(&self.values).clone();
        values.insert(usage::PAYING.into(), self.turn.chat.clone());
        values
    }

    fn github(&self, args: &Value) -> Result<Value> {
        let mut values = held(&self.values).clone();
        values.insert("id".into(), self.turn.chat.clone());
        let input = args["input"].as_str().unwrap_or_default();
        let words = gh::words(args)?;
        let path = held(self.store).path().map(ToOwned::to_owned);
        let told = match path {
            Some(path) => gh::run(&Store::open(path)?, &words, input, &values)?,
            None => gh::run(&held(self.store), &words, input, &values)?,
        };
        if let Some(account) = &told.account {
            let mut values = held(&self.values);
            for (key, from) in [("account", "account"), ("github", "secret")] {
                let text = account[from].as_str().unwrap_or_default();
                values.insert(key.into(), text.to_owned());
            }
            held(&self.made).account = Some(account.clone());
        }
        Ok(gh::told(&told))
    }

    fn make_media(&self, name: &str, args: &Value, keep: &dyn Fn(Value)) -> Result<String, String> {
        let dir = attached::dir(&held(self.store)).map_err(|why| why.to_string())?;
        let values = self.paying();
        let made = media::make(name, args, &values, &dir, &media::web())?;
        keep(media::row(&made.file));
        usage::spent(None, &media::billed(&values), &made.model, made.tokens);
        Ok(json!({"path": made.file["path"], "model": made.model, "shown": true}).to_string())
    }

    fn use_tool(&self, name: &str, args: &Value) -> Result<Value> {
        if name == GH {
            return self.github(args);
        }
        if name == jobs::CHECK {
            return jobs::check_now(&held(self.store), &held(&self.values));
        }
        if let Some(reads) = self.plugin_reads(name) {
            return match reads {
                true => plugins::invoke(&mut held(self.store), name, args, true),
                false => self.write(|s| plugins::invoke(s, name, args, false)),
            };
        }
        if app_tools::reads(name) {
            let mut now = app_tools::read(&held(self.store), name, args)?;
            if name == "get_ai_settings" {
                let values = held(&self.values);
                for key in ["provider", "model", "effort"] {
                    now[key] = json!(values.get(key));
                }
            }
            return Ok(now);
        }
        if app_tools::writes(name) {
            let made = self.write(|s| app_tools::write(s, name, args))?;
            if made["go"].is_object() {
                held(&self.made).goes.push(made["go"].clone());
            }
            return Ok(made);
        }
        if data_tools::allowed(name, false) {
            return held(self.store).read_only(|s| data_tools::execute(s, name, args))?;
        }
        anyhow::ensure!(
            data_tools::allowed(name, true),
            "「{name}」というツールはありません"
        );
        let tracked = held(&self.values).contains_key(super::upkeep::TRACKS);
        let made = self.write(|s| {
            let id = args["id"]
                .as_str()
                .filter(|_| tracked && name == "update_task");
            let before = id.and_then(|id| s.task(id).ok());
            let made =
                held(&self.shown).write(s, name, args, |s| data_tools::execute(s, name, args))?;
            if let Some(before) = before {
                let after = s.task(&before.id)?;
                super::remember(s, before, after);
            }
            Ok(made)
        })?;
        let task = match name {
            "create_task" => Some(&made["id"]),
            "add_comment" => Some(&args["task_id"]),
            _ => None,
        };
        if let Some(task) = task {
            let job = json!({"id": task, "comment": name == "add_comment"});
            held(&self.made).jobs.push(job);
        }
        Ok(made)
    }
}

impl Tools for Hands<'_, '_> {
    fn bot(&self) -> String {
        self.bot.id.clone()
    }

    fn conversation(&self) -> String {
        self.turn.chat.clone()
    }

    fn all(&self) -> Vec<ToolDef> {
        self.all.clone()
    }

    fn permit<'a>(&self, call: &'a ToolCall) -> (permit::Run, permit::Call<'a>) {
        let on = malakt_core::settings::AUTO_RUN.read(&held(self.store));
        let run = permit::Run {
            auto_run: on.unwrap_or_default(),
            ..self.run
        };
        let plugin_reads = match call.name.as_str() {
            GH => Some(self.only_reads(GH, &call.args)),
            name => self.plugin_reads(name),
        };
        let call = permit::Call {
            name: &call.name,
            args: &call.args,
            plugin_reads,
            borrows: false,
            relayed: false,
            always: false,
            ruled: malakt_core::autonomy::Autonomy::load(&held(self.store))
                .unwrap_or_default()
                .ruled(&call.name, &call.args),
        };
        (run, call)
    }

    fn confirm(&self, call: &ToolCall) -> bool {
        let (mut text, place) = self.asked(call);
        let new = self.surprise(call);
        if !new.is_empty() {
            text = format!("{}\n{text}", advice::told(&new));
        }
        let (_, asked) = self.permit(call);
        let once = permit::must_ask(&asked) || !new.is_empty();
        work::permitted(&self.turn, &self.asker, place, &call.name, &text, once)
    }

    fn surprise(&self, call: &ToolCall) -> Vec<String> {
        let (run, asked) = self.permit(call);
        if !(run.hooked || run.automatic || run.instructed) {
            return Vec::new();
        }
        let expected = [&self.turn.chat, &self.asker]
            .into_iter()
            .map(|chat| held(self.store).expected_in(chat).unwrap_or_default())
            .find(|expected| !expected.is_empty())
            .unwrap_or_default();
        advice::surprise(&expected, &call.name, &call.args, asked.plugin_reads)
    }

    fn learn(&self, operations: &[String]) {
        let mut chats = vec![&self.turn.chat, &self.asker];
        chats.dedup();
        for chat in chats {
            let learnt = held(self.store).learn_in(chat, operations);
            if let Err(why) = learnt {
                held(&self.made).halted = Some(why.to_string());
            }
        }
    }

    fn run(&self, call: &ToolCall) -> Result<String, String> {
        let (name, args) = (call.name.as_str(), &call.args);
        if name == REACT {
            let emoji = args["emoji"].as_str().unwrap_or_default().trim();
            if !reactions::is_reaction(emoji) {
                return Err(reactions::unknown(emoji));
            }
            held(&self.made).reacted.push(emoji.to_owned());
            return Ok(json!({"reacted": emoji}).to_string());
        }
        if !self.all.iter().any(|tool| tool.name == name) {
            return Err(format!("「{name}」というツールはありません"));
        }
        let open = lock::allows_outside(&held(self.store), now_ms() / 1000);
        if !open.map_err(|why| why.to_string())? {
            return Err(say!("ロック中です").into());
        }
        if !self.only_reads(name, args) {
            self.claim().map_err(|why| why.to_string())?;
        }
        let keep = |row: Value| held(&self.made).rows.push((call.id.clone(), row));
        if let Some(peers) = self.peers.as_ref().filter(|_| name == ASK_BOT) {
            return peers.ask(self.store, &self.turn, args, &keep);
        }
        if let Some(pc) = self.pc.as_ref().filter(|_| work::Runner::takes(name)) {
            return pc.run(self.store, name, args, &keep);
        }
        if media::makes(name) {
            return self.make_media(name, args, &keep);
        }
        self.use_tool(name, args)
            .map(|made| made.to_string())
            .map_err(|why| why.to_string())
    }
}

struct Slot {
    row: usize,
    step: usize,
    since: i64,
}

pub(super) struct Log<'a> {
    turn: &'a Going,
    model: &'a str,
    rows: RefCell<Vec<Value>>,
    slots: RefCell<HashMap<usize, Slot>>,
    apart: Cell<bool>,
    shown: Cell<bool>,
    says_whole: bool,
    paid: Cell<Option<Tokens>>,
}

impl<'a> Log<'a> {
    pub fn new(turn: &'a Going, model: &'a str, says_whole: bool) -> Self {
        Self {
            turn,
            model,
            rows: RefCell::default(),
            slots: RefCell::default(),
            apart: Cell::new(true),
            shown: Cell::new(says_whole),
            says_whole,
            paid: Cell::new(None),
        }
    }

    pub fn push(&self, row: Value) {
        self.rows.borrow_mut().push(row);
    }

    pub fn any(&self, is: impl Fn(&Value) -> bool) -> bool {
        self.rows.borrow().iter().any(is)
    }

    pub fn told(&self, told: &[work::Told]) {
        self.rows.borrow_mut().extend(super::said_by_user(told));
        self.apart.set(true);
    }

    pub fn into_rows(self) -> Vec<Value> {
        self.rows.into_inner()
    }

    pub fn tell(&self, step: Step, hands: &Hands, reach: &dyn Reach) {
        match step {
            Step::Sending => {
                self.shown.set(self.says_whole);
                if self.apart.take() {
                    work::write(self.turn, None);
                }
            }
            Step::Writing(text) => {
                self.shown.set(true);
                work::write(self.turn, Some(&text));
            }
            Step::Said { text, joined } => {
                if !self.shown.get() {
                    work::write(self.turn, Some(&text));
                }
                let mut rows = self.rows.borrow_mut();
                let last = rows.last_mut();
                match last.filter(|row| joined && row["k"] == "assistant") {
                    Some(row) => {
                        let before = row["t"].as_str().unwrap_or_default();
                        row["t"] = json!(format!("{before}{text}"));
                        row["at"] = json!(now_ms());
                    }
                    None => rows
                        .push(json!({"k":"assistant","t":text,"at":now_ms(),"model":self.model})),
                }
            }
            Step::Notice(why) => {
                self.apart.set(true);
                self.push(json!({"k":"notice","t":why}));
            }
            Step::Failed(why) => {
                self.apart.set(true);
                self.push(json!({"k":"error","t":malakt_ai::brief(&why)}));
            }
            Step::Used(tokens) => {
                if let Some(before) = self.paid.replace(Some(tokens)) {
                    reach.spent(&hands.paying(), self.model, Some(before));
                }
            }
            Step::Context { used, parts } => {
                usage::sized(used, parts);
                reach.spent(&hands.paying(), self.model, self.paid.take());
            }
            Step::Choices(options) => {
                self.apart.set(true);
                self.push(json!({"k":"choices","c":options}));
            }
            Step::Tool { at, call, state } => {
                self.apart.set(true);
                self.tool(at, &call, state, hands);
            }
            Step::Title(_) => {}
        }
    }

    fn tool(&self, at: usize, call: &ToolCall, state: ToolState, hands: &Hands) {
        let (now, why) = match &state {
            ToolState::Running => ("running", None),
            ToolState::Done(_) => ("done", None),
            ToolState::Denied => ("denied", None),
            ToolState::Failed(why) => ("failed", Some(why)),
        };
        if state == ToolState::Running {
            let row = json!({"k":"tool","t":hands.label(call),"s":now,"d":why});
            let slot = Slot {
                row: self.rows.borrow().len(),
                step: work::step(self.turn, None, &row),
                since: now_ms(),
            };
            self.push(row);
            self.slots.borrow_mut().insert(at, slot);
            return;
        }
        if let Some(slot) = self.slots.borrow_mut().remove(&at) {
            if let Some(row) = self.rows.borrow_mut().get_mut(slot.row) {
                row["s"] = json!(now);
                row["d"] = json!(why);
                row["span"] = json!([slot.since, now_ms()]);
                if let ToolState::Done(output) = &state {
                    if let Some((said, tab)) = work::named_row(&call.name, &call.args, output) {
                        row["t"] = said.into();
                        row["tab"] = tab.into();
                    }
                }
                work::step(self.turn, Some(slot.step), row);
            }
        }
        self.rows.borrow_mut().extend(hands.rows(&call.id));
    }
}

pub(super) fn asked_by_user(s: &mut Store, told: &[work::Told]) -> Result<Vec<Turn>> {
    let mut turns = Vec::new();
    for one in told {
        let asked = with_carried(s, &one.text)?;
        turns.extend(attached::turns(s, &asked, &one.files));
    }
    Ok(turns)
}

pub(super) struct Speech<'a, 's> {
    pub reach: &'a dyn Reach,
    pub hands: &'a Hands<'a, 's>,
    pub log: &'a Log<'a>,
    pub model: &'a str,
    pub effort: Effort,
    pub turns: RefCell<Vec<Turn>>,
}

impl Speech<'_, '_> {
    pub fn hears(&self, told: &[work::Told]) -> Result<Vec<Turn>> {
        self.log.told(told);
        let turns = asked_by_user(&mut held(self.hands.store), told)?;
        self.turns.borrow_mut().extend(turns.iter().cloned());
        Ok(turns)
    }
}

impl Line for Speech<'_, '_> {
    fn service(&self) -> String {
        super::line::service(&held(&self.hands.values))
    }

    fn seer(&self) -> Option<String> {
        super::line::seer(&held(&self.hands.values), self.model)
    }

    fn see(&self, seer: &str, asked: &[Turn]) -> Result<(Wire, Value), String> {
        let values = held(&self.hands.values).clone();
        let endpoint = self
            .reach
            .endpoint(&values, seer, Effort::Default)
            .map_err(|why| why.to_string())?;
        let body = asked_to_see(seer, &endpoint, asked);
        let open = lock::allows_outside(&held(self.hands.store), now_ms() / 1000);
        if !open.map_err(|why| why.to_string())? {
            return Err(say!("ロック中です").into());
        }
        let letter = Letter {
            values: &values,
            endpoint: &endpoint,
            body: &body,
            model: seer,
            effort: Effort::Default,
            turns: asked,
            turn: Some(&self.hands.turn),
        };
        let said = self.reach.send(&letter, &|_| {})?;
        let tokens = malakt_ai::usage::tokens(endpoint.wire, &said);
        self.reach.spent(&values, seer, tokens);
        Ok((endpoint.wire, said))
    }

    fn endpoint(&self) -> Result<Endpoint, String> {
        let mut endpoint = self
            .reach
            .endpoint(&held(&self.hands.values), self.model, self.effort)
            .map_err(|why| why.to_string())?;
        if endpoint.plan {
            let speed = super::agent::speed(&held(self.hands.store), self.model);
            endpoint.speed = speed.map_err(|why| why.to_string())?;
        }
        Ok(endpoint)
    }

    fn send(
        &self,
        endpoint: &Endpoint,
        body: &Value,
        on_text: &dyn Fn(&str),
    ) -> Result<Value, String> {
        let open = lock::allows_outside(&held(self.hands.store), now_ms() / 1000);
        if !open.map_err(|why| why.to_string())? {
            return Err(say!("ロック中です").into());
        }
        let values = held(&self.hands.values).clone();
        let letter = Letter {
            values: &values,
            endpoint,
            body,
            model: self.model,
            effort: self.effort,
            turns: &self.turns.borrow(),
            turn: Some(&self.hands.turn),
        };
        let sent = self.reach.send(&letter, on_text);
        match self.hands.turn.going() {
            true => sent,
            false => Err(malakt_words::tell(STOPPED).into()),
        }
    }

    fn fresh_artifacts(&self, turns: &[Turn]) -> Option<String> {
        malakt_ai::fresh::note(&held(self.hands.store), turns)
    }

    fn stopped(&self) -> bool {
        !self.hands.turn.going() || self.hands.halted().is_some()
    }

    fn steered(&self) -> Vec<Turn> {
        let Some(told) = work::heard(&self.hands.turn, false) else {
            return Vec::new();
        };
        self.hears(&told).unwrap_or_else(|_| {
            let text = |one: &work::Told| Turn::User(one.text.clone());
            told.iter().map(text).collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{open, respond};
    use super::*;
    use std::io::Write;

    fn store() -> (tempfile::TempDir, Store, String) {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("p9w6")).unwrap();
        let bot = s.create_ai_bot("j3v7hd", "").unwrap().id;
        (dir, s, bot)
    }

    fn does(s: &mut Store, bot: &str, request: Value) -> (Value, Vec<String>) {
        let original = open(s, bot, None, None, None).unwrap();
        let mut values: Values = serde_json::from_value(original["values"].clone()).unwrap();
        values.insert("model".into(), "u29xnc".into());
        values.insert("message".into(), "wp5x3n".into());
        let mut told = Vec::new();
        let mut turn = 0;
        let done = respond(s, original, values, |_, body| {
            turn += 1;
            if turn == 1 {
                return Ok(request.to_string());
            }
            let all = body["messages"].as_array().unwrap().iter();
            let results = all.filter(|message| message["role"] == "tool");
            told = results
                .map(|message| message["content"].as_str().unwrap().to_owned())
                .collect();
            Ok("k27bz".into())
        })
        .unwrap();
        (done, told)
    }

    fn made(s: &mut Store, bot: &str, name: &str, args: Value) -> Value {
        let (_, told) = does(s, bot, json!({"tool":name,"args":args}));
        serde_json::from_str(&told[0]).unwrap()
    }

    #[test]
    fn a_bot_turns_off_a_skill_in_a_folder() {
        let home = tempfile::tempdir().unwrap();
        let skill = home.path().join(".agents/skills/q7xk2m");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "吾輩は猫である。").unwrap();
        let (_dir, mut s, bot) = store();
        let homes = [malakt_core::folders::Home::at(home.path())];
        s.put_folder_skills(malakt_core::folders::read(&homes));
        let args = json!({"id": "folder:q7xk2m", "enabled": false});
        does(&mut s, &bot, json!({"tool":"update_ai_skill","args":args}));
        assert!(!s.folder_skill("folder:q7xk2m").unwrap().skill.enabled);
    }

    #[test]
    fn each_call_of_one_answer_runs_and_is_told_to_the_bot() {
        let (_dir, mut s, bot) = store();
        let request = json!({"changes":[
            {"tool":"create_task","args":{"title":"吾輩は猫である。"}},
            {"tool":"create_task","args":{"title":"名前はまだ無い。"}}
        ]});
        let (done, told) = does(&mut s, &bot, request);
        assert_eq!(s.all_tasks().unwrap().len(), 2);
        assert_eq!(done["jobs"].as_array().unwrap().len(), 2);
        assert_eq!(told.len(), 2);
        for at in [1, 2] {
            assert_eq!(done["history"][at]["s"], "done");
        }
    }

    #[test]
    fn a_lock_comes_before_the_moves() {
        let (_dir, mut s, bot) = store();
        let request = json!({"changes":[
            {"tool":"open_dialog","args":{"name":"notices"}},
            {"tool":"lock","args":{"action":"lock_now"}}
        ]});
        let (done, _) = does(&mut s, &bot, request);
        let goes = done["goes"].as_array().unwrap();
        let goes: Vec<_> = goes.iter().map(|go| go["go"].as_str().unwrap()).collect();
        assert_eq!(goes, ["lock", "dialog"]);
    }

    #[test]
    fn a_change_keeps_what_another_window_changed() {
        let (dir, mut s, bot) = store();
        let ws = s.create_workspace(None, "n6x2pb").unwrap().id;
        let mut other = Store::open(dir.path().join("p9w6")).unwrap();
        let mut edited = other.task_defaults(&ws).unwrap();
        edited.description = "名前はまだ無い。".into();
        other.set_task_defaults(&edited).unwrap();
        let args = json!({"id":ws,"priority":"high"});
        let change = json!({"tool":"update_workspace_settings","args":args});
        does(&mut s, &bot, change);
        let saved = s.task_defaults(&ws).unwrap();
        assert_eq!(saved.description, "名前はまだ無い。");
        let high = malakt_core::view::Priority::High.value();
        assert_eq!(saved.priority, Some(high));
    }

    #[test]
    fn a_bot_sets_the_repeat_the_ticket_and_the_timers() {
        let (_dir, mut s, bot) = store();
        let task = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
        let request = json!({"changes":[
            {"tool":"set_repeat","args":{"task_id":task,"repeat":{"unit":"week","time":"09:00"},"ai_instruction":"名前はまだ無い。"}},
            {"tool":"issue_ticket","args":{"task_id":task}},
            {"tool":"timer","args":{"action":"set","seconds":59}},
            {"tool":"timer","args":{"action":"start"}},
            {"tool":"pomodoro","args":{"action":"start"}}
        ]});
        let (done, told) = does(&mut s, &bot, request);
        let ticket: Value = serde_json::from_str(&told[1]).unwrap();
        let secret = ticket["ticket"].as_str().unwrap();
        assert_eq!(s.ticket_task(secret).unwrap().id, task);
        assert!(!done["history"].to_string().contains(secret));
        assert_eq!(s.repeat(&task).unwrap().unwrap().ai, "名前はまだ無い。");
        assert_eq!(s.timer_state().unwrap().length, 59);
        assert!(s.timer_state().unwrap().since.is_some());
        assert!(s.pomodoro_timer().unwrap().since.is_some());
    }

    #[test]
    fn a_bot_moves_links_and_assigns_a_task_and_comments_on_it() {
        let (_dir, mut s, bot) = store();
        let mut run = |name: &str, args: Value| made(&mut s, &bot, name, args);
        let a = run("create_workspace", json!({"name":"a0dq87"}));
        let b = run("create_workspace", json!({"name":"h3n07f"}));
        let person = json!({"name":"r1b3ze","workspace_id":a["id"]});
        let p = run("create_person", person);
        let t = run("create_task", json!({"title":"吾輩は猫である。"}));
        let id = t["id"].as_str().unwrap();
        for (name, args) in [
            ("move_task", json!({"id":id,"workspace_id":a["id"]})),
            (
                "link_task",
                json!({"id":id,"workspace_id":b["id"],"linked":true}),
            ),
            (
                "set_assignee",
                json!({"task_id":id,"person":p["id"],"roles":["R"]}),
            ),
            (
                "set_assignee_done",
                json!({"task_id":id,"person":p["id"],"done":true}),
            ),
            (
                "add_comment",
                json!({"task_id":id,"body":"名前はまだ無い。"}),
            ),
        ] {
            run(name, args);
        }
        let task = s.task(id).unwrap();
        assert_eq!(task.workspace_id.as_deref(), a["id"].as_str());
        assert!(task.is_in(b["id"].as_str().unwrap()));
        assert_eq!(task.assignee_ids[0], p["id"]);
        assert!(task.assignee_done[0].is_some());
        let comment = &s.comments(id).unwrap()[0];
        assert_eq!(comment.body, "名前はまだ無い。");
        assert_eq!(comment.actor.bot_id(), Some(bot.as_str()));
    }

    #[test]
    fn a_markdown_artifact_uses_the_frame_and_its_part_can_be_edited() {
        let (_dir, mut s, bot) = store();
        let frame = s
            .create_artifact(
                None,
                "y0xv3e",
                malakt_core::artifact::Kind::Html,
                "<article><malakt-slot></malakt-slot></article>",
            )
            .unwrap();
        let args = json!({"title":"t84svl","content":"吾輩は猫である。","kind":"markdown"});
        let file = made(&mut s, &bot, "create_artifact", args);
        assert_eq!(file["frame"]["id"], frame.id);
        let id = file["part"]["id"].as_str().unwrap();
        let args = json!({"id":id,"content":"名前はまだ無い。"});
        made(&mut s, &bot, "update_artifact", args);
        assert_eq!(s.artifact(id).unwrap().body, "名前はまだ無い。");
    }

    #[test]
    fn a_plugin_that_writes_changes_the_tasks() {
        let (dir, mut s, bot) = store();
        let file = dir.path().join("zuy49n.zip");
        let mut archive = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        archive.start_file("plugin.toml", options).unwrap();
        archive
            .write_all(
                br#"id="x8we3f"
name="p7a2b4"
version="1.0.0"
api=1
permissions=["write"]
[[tools]]
name="o94aks"
description="u52mwp"
[tools.input]
type="object"
[tools.input.properties]"#,
            )
            .unwrap();
        archive.start_file("plugin.wasm", options).unwrap();
        let request = json!({"name":"create_task","args":{"title":"名前はまだ無い。"}}).to_string();
        let stores = request
            .bytes()
            .enumerate()
            .map(|(i, b)| {
                format!("(call $store (i64.add (local.get $p) (i64.const {i})) (i32.const {b}))")
            })
            .collect::<String>();
        let wasm = wat::parse_str(format!(
            r#"(module
            (import "extism:host/env" "alloc" (func $alloc (param i64) (result i64)))
            (import "extism:host/env" "store_u8" (func $store (param i64 i32)))
            (import "extism:host/user" "call_tool" (func $call (param i64) (result i64)))
            (func (export "tool") (result i32) (local $p i64)
              (local.set $p (call $alloc (i64.const {})))
              {stores}
              (drop (call $call (local.get $p)))
              (i32.const 0)))"#,
            request.len()
        ))
        .unwrap();
        archive.write_all(&wasm).unwrap();
        archive.finish().unwrap();
        let installed = crate::plugins::manage(
            &mut s,
            "install",
            Values::from([("path".into(), file.to_string_lossy().to_string())]),
        )
        .unwrap();
        let hash = installed["packages"][1]["id"].as_str().unwrap();
        crate::plugins::manage(
            &mut s,
            "enable",
            Values::from([("id".into(), hash.to_owned())]),
        )
        .unwrap();
        let request = json!({"tool":"x8we3f__o94aks","args":{}});
        let (done, _) = does(&mut s, &bot, request);
        assert_eq!(done["history"][1]["s"], "done");
        let tasks = s.all_tasks().unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].title, "名前はまだ無い。");
    }

    #[test]
    fn a_tool_of_the_app_is_only_a_read_and_a_change_is_asked_about_by_its_words() {
        let (_dir, mut s, bot) = store();
        let task = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
        let turn = super::super::Turn::begin("m3kq9zt");
        let v = Values::new();
        let given = Given::of(&s, &v, false, false, false).unwrap();
        assert!(given.plugins().is_empty());
        let seat = Seat {
            bot: s.ai_bot(&bot).unwrap(),
            values: v,
            run: Default::default(),
            pc: None,
            peers: None,
            routine: None,
        };
        let store: Shared = Mutex::new(&mut s);
        let hands = Hands::new(&store, &turn, seat, given);
        assert!(hands.only_reads("find_icons", &json!({})));
        assert!(!hands.only_reads("delete_task", &json!({})));
        let call = ToolCall {
            id: "w4n9zt".into(),
            name: "delete_task".into(),
            args: json!({"id": task}),
        };
        let (text, pc) = hands.question(&call);
        assert!(text.contains("吾輩は猫である。"), "{text}");
        assert_eq!(pc, None);
    }

    #[test]
    fn a_tool_of_a_plugin_that_does_not_write_is_only_a_read() {
        let (_dir, mut s, bot) = store();
        let turn = super::super::Turn::begin("b8nq3vzt");
        let v = Values::new();
        let given = Given::of(&s, &v, false, false, false).unwrap();
        let seat = Seat {
            bot: s.ai_bot(&bot).unwrap(),
            values: v,
            run: Default::default(),
            pc: None,
            peers: None,
            routine: None,
        };
        let store: Shared = Mutex::new(&mut s);
        let hands = Hands::new(&store, &turn, seat, given);
        assert!(hands.only_reads("q7xk2mvp__checklist", &json!({})));
    }
}
