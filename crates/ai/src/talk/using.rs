use malakt_core::reactions;
use malakt_words::{mark, say};
use std::cell::Cell;
use std::collections::HashMap;

use serde_json::{json, Value};

use super::fitting::is_pool;
use super::{Ask, Halt, Line, Step, Talk};
use crate::api::ToolDef;
use crate::files::Shelf;
use crate::peers::{self, ASK_BOT};
use crate::permit::{self, Verdict};
use crate::provider::Wire;
use crate::tools::{self, MAX_CHOICES, MAX_CHOICE_CHARS, TERMINAL};
use crate::wire::{self, ToolCall, Turn};
use crate::{clip_tail, compact, toolbox, MAX_TOOL_OUTPUT_CHARS};

pub const REACT: &str = "react_to_message";
pub const CHOICE: &str = "ask_choice";
const SILENT: &str =
    mark!("bot が返事を書かずに終わりました。続きを頼んでも返事がありませんでした");
const DENIED: &str = "ユーザーが拒否しました";
const STOPPED: &str = "ユーザーが中止しました";
const INTERRUPTED: &str = "途中で新しい指示が来たので止めました";
const ALREADY_WORKING: &str = "You are already the worker: do the job with the tools.";
const STOPPED_SHOWN: &str = mark!("中止しました");
pub const CHOICES_LATER: &str = "If any of the requested work remains, do it with tools first without waiting for a choice. The choices appear as buttons under the text of the reply you write after reading the tool results. Write the text of the reply that answers the last message of the user (the answer for a question, the result for a task) and end the reply. There is no need to call ask_choice again. Do not list the choices again in the text.";
const CHOICES_SHOWN: &str = "Wait for the user to choose. Use no other tools and end the reply.";
pub const CHOICES_NEED_REPLY: &str = "(Not a message from the user but a notice from the app. The choices of ask_choice appear only right under the text of a reply. Write the text of the reply that answers the last message of the user and end the reply. The choices appear under it. Do not call tools and do not list the choices again in the text.)";

pub trait Tools: Sync {
    fn bot(&self) -> String;

    fn conversation(&self) -> String;

    fn all(&self) -> Vec<ToolDef>;

    fn permit<'a>(&self, call: &'a ToolCall) -> (permit::Run, permit::Call<'a>);

    fn confirm(&self, call: &ToolCall) -> bool;

    fn surprise(&self, _call: &ToolCall) -> Vec<String> {
        Vec::new()
    }

    fn learn(&self, _operations: &[String]) {}

    fn run(&self, call: &ToolCall) -> Result<String, String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolState {
    Running,
    Done(String),
    Denied,
    Failed(String),
}

enum Fault {
    Denied,
    Failed(String),
    Unexplained,
}

type Outcome = Result<String, Fault>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Used {
    Asked,
    Reacted,
    Tools,
}

#[derive(Default)]
struct Choices {
    later: Option<Vec<String>>,
    nudged: bool,
}

impl Talk {
    pub fn answer(
        &mut self,
        ask: &Ask,
        line: &dyn Line,
        tools: &dyn Tools,
        tell: &dyn Fn(Step),
    ) -> Result<(), Halt> {
        let after_words = Cell::new(false);
        let replied = Cell::new(false);
        let tell = |step: Step| {
            match &step {
                Step::Said { .. } | Step::Notice(_) => replied.set(true),
                _ => {}
            }
            match &step {
                Step::Said { .. } => after_words.set(true),
                Step::Notice(_) | Step::Failed(_) | Step::Tool { .. } | Step::Choices(_) => {
                    after_words.set(false)
                }
                Step::Sending
                | Step::Writing(_)
                | Step::Used(_)
                | Step::Context { .. }
                | Step::Title(_) => {}
            }
            tell(step);
        };
        let show = |options: &[String]| {
            let fits = after_words.get();
            if fits {
                tell(Step::Choices(options.to_vec()));
            }
            fits
        };
        let roomy = toolbox::roomy(ask.model, ask.window);
        let mut alone = (self.alone && runs_an_agent(line))
            .then(|| toolbox::alone(ask.tools, tools.all()))
            .flatten();
        if let Some(alone) = alone.as_mut().filter(|_| roomy) {
            toolbox::detailed(alone, &tools.all());
        }
        self.lean |= alone.is_some();
        let agent = runs_an_agent(line);
        self.shared = roomy && !agent && ask.tools.iter().any(|t| t.name == toolbox::DELEGATE);
        let light = match alone {
            Some(_) => None,
            None if self.shared => Some(toolbox::shared(ask.tools, tools.all(), ask.system)),
            None if roomy => toolbox::talking_in_detail(ask.tools, tools.all()),
            None => toolbox::talking(ask.tools, tools.all()),
        };
        let system = light.as_ref().map(|light| {
            let given: Vec<&str> = light.iter().map(|tool| tool.name.as_ref()).collect();
            match self.shared {
                true => with_guides(ask.system, &given),
                false => tools::talk_lines(ask.system, &given),
            }
        });
        let offered = alone.or(light);
        let talking = Ask {
            system: system.as_deref().unwrap_or(ask.system),
            tools: offered.as_deref().unwrap_or(ask.tools),
            ..*ask
        };
        let handing = match self.shared {
            true => &talking,
            false => ask,
        };
        let mut choices = Choices::default();
        let mut urged = false;
        loop {
            let replied_before = replied.replace(false);
            let calls = match self.round(&talking, line, &tell) {
                Ok(answer) => answer.calls,
                Err(Halt::Failed(why)) if line.awaits() => {
                    tell(Step::Failed(why));
                    if self.hears(line)? {
                        continue;
                    }
                    return Ok(());
                }
                Err(halt) => return Err(halt),
            };
            if calls.is_empty() {
                if self.hears(line)? {
                    continue;
                }
                let done = replied.get() || (replied_before && !agent) || self.reacting();
                let Some(options) = choices.later.take() else {
                    if done {
                        return Ok(());
                    }
                    if std::mem::replace(&mut urged, true) {
                        return Err(Halt::Failed(malakt_words::tell(SILENT).into()));
                    }
                    self.urge(agent);
                    continue;
                };
                if show(&options) {
                    return Ok(());
                }
                if std::mem::replace(&mut choices.nudged, true) {
                    return match done {
                        true => Ok(()),
                        false => Err(Halt::Failed(malakt_words::tell(SILENT).into())),
                    };
                }
                choices.later = Some(options);
                self.turns.push(Turn::User(CHOICES_NEED_REPLY.into()));
                continue;
            }
            let read = self.turns.len() - 1;
            line.checkpoint(&self.turns[..read], self.squeezed);
            let used = self.use_tools(&calls, handing, line, tools, &tell, &show, &mut choices)?;
            line.checkpoint(&self.turns, self.squeezed);
            let ends = match used {
                Used::Asked => true,
                Used::Reacted | Used::Tools => {
                    let steered = line.steered();
                    let ends = used == Used::Reacted && steered.is_empty();
                    self.turns.extend(steered);
                    ends
                }
            };
            if ends && !self.hears(line)? {
                return Ok(());
            }
        }
    }

    fn reacting(&self) -> bool {
        let asked = self.turns.iter().rev().find_map(|turn| match turn {
            Turn::User(text) if !wire::from_app(text) && text != CHOICES_NEED_REPLY => Some(text),
            _ => None,
        });
        asked.is_some_and(|text| text.contains(reactions::TURN))
    }

    fn urge(&mut self, agent: bool) {
        if matches!(
            self.turns.last(),
            Some(Turn::Assistant { text, calls, .. }) if calls.is_empty() && text.trim().is_empty()
        ) {
            self.turns.pop();
        }
        if agent {
            self.squeezed = self.squeezed.max(compact::squeeze_point(&self.turns));
        }
        self.turns.push(Turn::User(wire::ANSWER_NOW.into()));
    }

    fn hears(&mut self, line: &dyn Line) -> Result<bool, Halt> {
        if !line.awaits() {
            return Ok(false);
        }
        let heard = line.awaited();
        if line.stopped() {
            return Err(Halt::Stopped);
        }
        let goes_on = !heard.is_empty();
        self.turns.extend(heard);
        Ok(goes_on)
    }

    pub(super) fn work(
        &mut self,
        calls: &[ToolCall],
        ask: &Ask,
        line: &dyn Line,
        tools: &dyn Tools,
        tell: &dyn Fn(Step),
    ) -> Result<(), Halt> {
        let none = &mut Choices::default();
        self.use_tools(calls, ask, line, tools, tell, &|_| false, none)
            .map(|_| ())
    }

    #[allow(clippy::too_many_arguments)]
    fn use_tools(
        &mut self,
        calls: &[ToolCall],
        ask: &Ask,
        line: &dyn Line,
        tools: &dyn Tools,
        tell: &dyn Fn(Step),
        show: &dyn Fn(&[String]) -> bool,
        choices: &mut Choices,
    ) -> Result<Used, Halt> {
        let alone = calls.iter().all(|call| !is_shown(call));
        let state = |at: usize, state: ToolState| {
            if is_shown(&calls[at]) {
                tell(Step::Tool {
                    at,
                    call: calls[at].clone(),
                    state,
                });
            }
        };
        let lone = peers::lone_split(calls, &tools.bot());
        let peers = |at: &usize| calls[*at].name == ASK_BOT && lone != Some(*at);
        let several = calls.iter().filter(|call| call.name == ASK_BOT).count() > 1;
        let mut viewed = Vec::new();
        let mut waits = false;
        let mut only_reacted = true;
        let mut heard = Vec::new();
        let stopped = Cell::new(false);
        let is_stopped = || {
            stopped.set(stopped.get() || line.stopped());
            stopped.get()
        };
        let bounced: Vec<bool> = calls.iter().map(|call| bounces(tools, call)).collect();
        if !is_stopped() {
            (0..calls.len())
                .filter(|at| !bounced[*at])
                .for_each(|at| state(at, ToolState::Running));
        }
        std::thread::scope(|scope| {
            let mut asked = HashMap::new();
            if several && !is_stopped() {
                for at in (0..calls.len()).filter(peers) {
                    asked.insert(at, scope.spawn(move || attempt(tools, &calls[at])));
                }
            }
            let mut order: Vec<usize> = (0..calls.len()).collect();
            if order.len() > 1 {
                order.sort_by_cached_key(|at| !tools.surprise(&calls[*at]).is_empty());
            }
            for at in order {
                let call = &calls[at];
                let asked = asked.remove(&at);
                let done = if is_stopped() && asked.is_none() {
                    Err(Fault::Failed(STOPPED.into()))
                } else if call.name == CHOICE {
                    options(&call.args).map_err(Fault::Failed).map(|options| {
                        let shown = alone && show(&options);
                        waits |= shown;
                        let (key, next) = match shown {
                            true => ("shown", CHOICES_SHOWN),
                            false => ("later", CHOICES_LATER),
                        };
                        let output = json!({key: options, "next": next}).to_string();
                        choices.later = (!shown).then_some(options);
                        output
                    })
                } else if call.name == toolbox::DELEGATE && self.fork.is_some() {
                    Err(Fault::Failed(ALREADY_WORKING.into()))
                } else if call.name == toolbox::DELEGATE {
                    tell(Step::Title(job_title(&call.args)));
                    let worked = self.delegate(call, ask, line, tools, tell);
                    tell(Step::Title(None));
                    heard.extend(worked.heard);
                    worked.output.map_err(Fault::Failed)
                } else if lone == Some(at) {
                    Err(Fault::Failed(peers::LONE_SPLIT.into()))
                } else if is_pool(&call.name) {
                    allow(tools, call)
                        .and_then(|()| self.use_pool(&call.name, &call.args).map_err(Fault::Failed))
                } else {
                    match asked {
                        Some(asked) => asked
                            .join()
                            .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                        None => attempt(tools, call),
                    }
                };
                only_reacted &= call.name == REACT && done.is_ok();
                let stopped = done.is_err() && is_stopped();
                let shown = match &done {
                    Ok(output) => Some(ToolState::Done(output.clone())),
                    Err(_) if stopped => {
                        Some(ToolState::Failed(malakt_words::tell(STOPPED_SHOWN).into()))
                    }
                    Err(Fault::Denied) => Some(ToolState::Denied),
                    Err(Fault::Failed(e)) => {
                        Some(ToolState::Failed(tools::shown_failure(&call.name, e)))
                    }
                    Err(Fault::Unexplained) => None,
                };
                if let Some(shown) = shown {
                    if bounced[at] {
                        state(at, ToolState::Running);
                    }
                    state(at, shown);
                }
                let done = done.map_err(|fault| match fault {
                    _ if stopped => STOPPED.to_owned(),
                    Fault::Denied => DENIED.to_owned(),
                    Fault::Unexplained => permit::explain_first(),
                    Fault::Failed(e) => match toolbox::mismatch(&call.name, &call.args) {
                        Some(how) => format!("{e}\n{how}"),
                        None => e,
                    },
                });
                if call.name == tools::VIEW_IMAGE {
                    let shown = done.as_ref().ok();
                    viewed.extend(shown.into_iter().flat_map(|o| Shelf::new("").viewed(o)));
                }
                let done = match call.name == toolbox::READ_TOOLS {
                    true => done.map(|read| toolbox::without_told(read, ask.system)),
                    false => done,
                };
                self.keep_result(call, done);
            }
        });
        if !viewed.is_empty() {
            self.turns.push(Turn::Files(viewed));
        }
        self.turns.extend(heard);
        if is_stopped() {
            return Err(Halt::Stopped);
        }
        Ok(if waits {
            Used::Asked
        } else if only_reacted && choices.later.is_none() {
            Used::Reacted
        } else {
            Used::Tools
        })
    }

    fn keep_result(&mut self, call: &ToolCall, done: Result<String, String>) {
        let is_error = done.is_err();
        let output = match done {
            Ok(output) | Err(output) if call.name == toolbox::DELEGATE => output,
            Ok(output) if call.name == TERMINAL => compact::clip_terminal_output(output),
            Ok(output) => {
                let output = compact::skills_once(&self.skills_held, &call.name, output);
                clip_tail(&output, MAX_TOOL_OUTPUT_CHARS)
            }
            Err(error) => {
                let mut error = clip_tail(&error, MAX_TOOL_OUTPUT_CHARS);
                if error != STOPPED && wire::failed_the_same_before(&self.turns, call, &error) {
                    error.push_str(&wire::repeated_failure_note(&call.name));
                }
                error
            }
        };
        self.turns.push(Turn::Tool {
            id: call.id.clone(),
            name: call.name.clone(),
            output,
            is_error,
        });
    }
}

pub fn interrupted(turns: &mut [Turn]) {
    let made = turns.iter_mut().rev();
    for turn in made.take_while(|turn| !matches!(turn, Turn::User(_))) {
        let Turn::Tool {
            output, is_error, ..
        } = turn
        else {
            continue;
        };
        if let Some(rest) = output.strip_prefix(STOPPED).filter(|_| *is_error) {
            *output = format!("{INTERRUPTED}{rest}");
        }
    }
}

fn with_guides(system: &str, given: &[&str]) -> String {
    let mut system = system.to_owned();
    tools::add_guides(&mut system, given);
    system
}

fn runs_an_agent(line: &dyn Line) -> bool {
    line.endpoint()
        .is_ok_and(|endpoint| endpoint.wire == Wire::Cursor)
}

fn job_title(args: &Value) -> Option<String> {
    let title = args["title"].as_str()?.trim();
    (!title.is_empty()).then(|| crate::tools::head_line(title))
}

fn is_shown(call: &ToolCall) -> bool {
    call.name != REACT && call.name != CHOICE && call.name != toolbox::DELEGATE
}

type TrashFailed = std::collections::BTreeSet<(String, String)>;

static TRASH_FAILED: std::sync::Mutex<TrashFailed> = std::sync::Mutex::new(TrashFailed::new());

fn trash_failed() -> std::sync::MutexGuard<'static, TrashFailed> {
    TRASH_FAILED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn trash_instead(tools: &dyn Tools, call: &ToolCall) -> Option<String> {
    let command = call.args["command"].as_str()?;
    let deletes = call.name == tools::RUN_SHELL
        && crate::harm::deletes_files(command)
        && permit::loses(&call.name, &call.args);
    if !deletes || !tools.all().iter().any(|t| t.name == tools::TRASH_FILES) {
        return None;
    }
    (!trash_failed().remove(&(tools.bot(), tools.conversation()))).then(|| {
        format!(
            "このコマンドは実行していません。同じコマンドをもう一度呼んでも実行しません。ファイルの削除は {} に絶対パスを渡してください。expected に消える見込みのファイル数を渡せば、確認なしでごみ箱へ移せます。上書きで足りるときは消さないでください。",
            tools::TRASH_FILES
        )
    })
}

fn attempt(tools: &dyn Tools, call: &ToolCall) -> Outcome {
    if call.name == toolbox::READ_TOOLS {
        return toolbox::read(&tools.all(), &call.args).map_err(Fault::Failed);
    }
    allow(tools, call)?;
    let done = tools.run(call);
    if call.name == tools::TRASH_FILES {
        match done {
            Ok(_) => trash_failed().remove(&(tools.bot(), tools.conversation())),
            Err(_) => trash_failed().insert((tools.bot(), tools.conversation())),
        };
    }
    done.map_err(Fault::Failed)
}

fn bounces(tools: &dyn Tools, call: &ToolCall) -> bool {
    permit::unexplained(&call.name, &call.args) && {
        let (run, asked) = tools.permit(call);
        permit::judge(run, asked) == Verdict::Ask
    }
}

fn allow(tools: &dyn Tools, call: &ToolCall) -> Result<(), Fault> {
    let (run, asked) = tools.permit(call);
    #[cfg(feature = "desktop")]
    if let Some(cli) = (call.name == tools::RUN_SHELL && !run.read_only)
        .then(|| call.args["command"].as_str())
        .flatten()
        .and_then(crate::agent::shell_work)
    {
        return Err(Fault::Failed(crate::agent::shell_work_refusal(cli)));
    }
    let verdict = permit::judge(run, asked);
    let watched = !run.instructed;
    let refused = matches!(verdict, Verdict::Refuse(_));
    if !refused && watched && asked.ruled.is_none() {
        if let Some(why) = trash_instead(tools, call) {
            return Err(Fault::Failed(why));
        }
    }
    match verdict {
        Verdict::Refuse(why) => Err(Fault::Failed(why.into())),
        Verdict::Ask if permit::unexplained(&call.name, &call.args) => Err(Fault::Unexplained),
        Verdict::Ask if !tools.confirm(call) => Err(Fault::Denied),
        Verdict::Run => unsurprised(tools, call),
        Verdict::Ask => Ok(()),
    }
}

fn unsurprised(tools: &dyn Tools, call: &ToolCall) -> Result<(), Fault> {
    let new = tools.surprise(call);
    if new.is_empty() {
        return Ok(());
    }
    if !tools.confirm(call) {
        return Err(Fault::Denied);
    }
    tools.learn(&new);
    Ok(())
}

pub fn options(args: &Value) -> Result<Vec<String>, String> {
    let options: Vec<String> = args["options"]
        .as_array()
        .ok_or("options が必要です")?
        .iter()
        .map(|option| option.as_str().map(|o| o.trim().to_owned()))
        .collect::<Option<Vec<_>>>()
        .ok_or("options は文字の配列です")?
        .into_iter()
        .filter(|option| !option.is_empty())
        .collect();
    if !(2..=MAX_CHOICES).contains(&options.len()) {
        return Err(say!(
            "選択肢は 2〜{max} 個にしてください",
            max = MAX_CHOICES
        ));
    }
    match options
        .iter()
        .find(|option| option.chars().count() > MAX_CHOICE_CHARS)
    {
        Some(long) => Err(say!(
            "選択肢は 1 つ {max} 文字までにしてください: {long}",
            max = MAX_CHOICE_CHARS,
            long
        )),
        None => Ok(options),
    }
}

#[cfg(test)]
mod tests;
