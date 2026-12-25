use super::{
    app_tools, attached, jobs, lock, now_ms, peers, reactions, services, usage, with_carried, work,
    Going, Values, STOPPED,
};
use crate::{data_tools, gh, manifest, plugins};
use anyhow::Result;
use malakt_ai::api::{self, ToolDef};
use malakt_ai::compact::POOL_TOOL;
use malakt_ai::peers::ASK_BOT;
use malakt_ai::permit::{self, GH};
use malakt_ai::provider::{Effort, Endpoint};
use malakt_ai::talk::{Line, Step, ToolState, Tools, CHOICE, COMPACT, REACT};
use malakt_ai::usage::Tokens;
use malakt_ai::wire::{ToolCall, Turn};
use malakt_core::{bots::AiBot, Actor, Error, Store};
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
    pub turn: &'a Going,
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
        let own = self.all.iter().map(|tool| tool.name.to_string());
        own.filter(|name| manifest::split_tool_name(name).is_some())
            .collect()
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
    pub fn new(store: &'a Shared<'s>, turn: &'a Going, seat: Seat, given: Given) -> Self {
        let asker = seat.values.get(peers::ASKER).unwrap_or(&turn.chat);
        Self {
            store,
            turn,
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
        }
    }

    pub fn halted(&self) -> Option<String> {
        held(&self.made).halted.clone()
    }

    pub fn outcome(self) -> Outcome {
        let mut made = self
            .made
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner);
        made.goes.sort_by_key(|go| go["go"] != "lock");
        Outcome {
            reacted: made.reacted,
            jobs: made.jobs,
            goes: made.goes,
            account: made.account,
        }
    }

    pub fn label(&self, call: &ToolCall) -> String {
        match work::Runner::takes(&call.name) {
            true => work::said(&call.name, &call.args),
            false => app_tools::label(&held(self.store), &call.name, &call.args),
        }
    }

    fn rows(&self, call: &str) -> Vec<Value> {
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
            held(&self.made).halted = Some(DONE_ALREADY.into());
            anyhow::bail!(DONE_ALREADY);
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

    fn github(&self, args: &Value) -> Result<Value> {
        let mut values = held(&self.values).clone();
        values.insert("id".into(), self.turn.chat.clone());
        let input = args["input"].as_str().unwrap_or_default();
        let told = gh::run(&held(self.store), &gh::words(args)?, input, &values)?;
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
        let made = self.write(|s| data_tools::execute(s, name, args))?;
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

const DONE_ALREADY: &str = "このルーティンは、すでに実行されています";

impl Tools for Hands<'_, '_> {
    fn bot(&self) -> String {
        self.bot.id.clone()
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
        };
        (run, call)
    }

    fn confirm(&self, call: &ToolCall) -> bool {
        let (name, args) = (call.name.as_str(), &call.args);
        let on_pc = self
            .pc
            .as_ref()
            .filter(|_| work::Runner::takes(name))
            .map(work::Runner::place);
        let text = match (on_pc, name) {
            (Some(_), _) => work::words(name, args),
            (None, GH) => work::visible(&gh::line(args).unwrap_or_default()),
            _ => permit::question(&held(self.store), name, args, ""),
        };
        work::permitted(
            self.turn,
            &self.asker,
            on_pc.unwrap_or_default(),
            name,
            &text,
        )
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
        if !self.only_reads(name, args) {
            self.claim().map_err(|why| why.to_string())?;
        }
        let keep = |row: Value| held(&self.made).rows.push((call.id.clone(), row));
        if let Some(peers) = self.peers.as_ref().filter(|_| name == ASK_BOT) {
            return peers.ask(self.store, self.turn, args, &keep);
        }
        if let Some(pc) = self.pc.as_ref().filter(|_| work::Runner::takes(name)) {
            return pc.run(self.store, name, args, &keep);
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
        work::logged(self.turn, self.rows.borrow().len());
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
            Step::Used(tokens) => self.paid.set(Some(tokens)),
            Step::Context { used, parts } => {
                usage::sized(used, parts);
                reach.spent(&held(&hands.values), self.model, self.paid.take());
            }
            Step::Choices(options) => {
                self.apart.set(true);
                self.push(json!({"k":"choices","c":options}));
            }
            Step::Tool { at, call, state } => {
                self.apart.set(true);
                self.tool(at, &call, state, hands);
            }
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
    fn endpoint(&self) -> Result<Endpoint, String> {
        self.reach
            .endpoint(&held(&self.hands.values), self.model, self.effort)
            .map_err(|why| why.to_string())
    }

    fn send(
        &self,
        endpoint: &Endpoint,
        body: &Value,
        on_text: &dyn Fn(&str),
    ) -> Result<Value, String> {
        let open = lock::allows_outside(&held(self.hands.store), now_ms() / 1000);
        if !open.map_err(|why| why.to_string())? {
            return Err("ロック中です".into());
        }
        let values = held(&self.hands.values).clone();
        let letter = Letter {
            values: &values,
            endpoint,
            body,
            model: self.model,
            effort: self.effort,
            turns: &self.turns.borrow(),
            turn: Some(self.hands.turn),
        };
        let sent = self.reach.send(&letter, on_text);
        match self.hands.turn.going() {
            true => sent,
            false => Err(STOPPED.into()),
        }
    }

    fn fresh_artifacts(&self, turns: &[Turn]) -> Option<String> {
        malakt_ai::fresh::note(&held(self.hands.store), turns)
    }

    fn stopped(&self) -> bool {
        !self.hands.turn.going() || self.hands.halted().is_some()
    }

    fn steered(&self) -> Vec<Turn> {
        let Some(told) = work::heard(self.hands.turn, false, None) else {
            return Vec::new();
        };
        self.hears(&told).unwrap_or_else(|_| {
            let text = |one: &work::Told| Turn::User(one.text.clone());
            told.iter().map(text).collect()
        })
    }
}
