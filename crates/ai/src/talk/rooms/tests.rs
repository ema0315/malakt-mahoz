use std::collections::BTreeMap;

use malakt_core::Store;

use super::*;
use crate::local::Lack;
use crate::permit;
use crate::provider::{Endpoint, Wire};
use crate::talk::{Line, Tools, REACT};

const CHAT: &str = "q7xk2mvp";
const BOT: &str = "b7m2q";
const FIRST: &str = "吾輩は猫である。";
const SECOND: &str = "名前はまだ無い。";
const THIRD: &str = "どこで生れたか";
const REPLY: &str = "とんと見当がつかぬ。";

#[derive(Default)]
struct World {
    answers: BTreeMap<String, VecDeque<Result<Value, String>>>,
    sent: Vec<Value>,
    ran: Vec<String>,
    halted: Vec<String>,
    began: Vec<usize>,
    awaits: bool,
    holds: bool,
    unrouted: bool,
    slow_route: bool,
    silent: bool,
    printed: Option<String>,
    made: Vec<Value>,
    offers: Vec<ToolDef>,
    lacks: Option<Vec<Lack>>,
    report: Option<String>,
    route: Option<Result<&'static str, String>>,
    unread_link: Option<String>,
    read: Vec<(Option<usize>, String)>,
    ended: Vec<Result<(), String>>,
    contexts: Vec<Option<(u64, Vec<u64>)>>,
}

#[derive(Default, Clone)]
struct Mock(Arc<(Mutex<World>, Condvar)>, Stopped);

impl Mock {
    fn with<T>(&self, act: impl FnOnce(&mut World) -> T) -> T {
        let done = act(&mut open(&self.0 .0));
        self.0 .1.notify_all();
        done
    }

    fn answers(&self, to: &str, answer: Value) {
        self.with(|world| {
            let answers = world.answers.entry(to.to_owned()).or_default();
            answers.push_back(Ok(answer));
        });
    }

    fn fails(&self, to: &str, why: &str) {
        self.with(|world| {
            let answers = world.answers.entry(to.to_owned()).or_default();
            answers.push_back(Err(why.to_owned()));
        });
    }

    fn sent(&self) -> Vec<String> {
        self.with(|world| world.sent.iter().map(Value::to_string).collect())
    }

    fn until_a_tool_runs(&self) {
        let within = Duration::from_secs(2);
        let idle = |world: &mut World| world.ran.is_empty();
        let woken = self.0 .1.wait_timeout_while(open(&self.0 .0), within, idle);
        assert!(!woken.unwrap().1.timed_out());
    }
}

fn endpoint() -> Endpoint {
    Endpoint {
        wire: Wire::Chat,
        url: "https://q7xk2mvp.example".into(),
        headers: Vec::new(),
        fallbacks: false,
        prefix_ttl: None,
        plan: false,
        speed: Default::default(),
    }
}

impl Line for Mock {
    fn endpoint(&self) -> Result<Endpoint, String> {
        Ok(endpoint())
    }

    fn send(&self, _: &Endpoint, body: &Value, write: &dyn Fn(&str)) -> Result<Value, String> {
        let messages = body["messages"].as_array().unwrap();
        let last = messages.iter().rev().find(|one| one["role"] == "user");
        let last = last.unwrap().to_string();
        let silent = self.with(|world| {
            world.sent.push(body.clone());
            world.silent
        });
        if !silent {
            write("m9z4q");
        }
        let mut world = open(&self.0 .0);
        loop {
            if self.1.rung() {
                return Err(String::new());
            }
            let ready = world
                .answers
                .iter_mut()
                .find(|(to, answers)| last.contains(to.as_str()) && !answers.is_empty());
            if let Some((_, answers)) = ready {
                return answers.pop_front().unwrap();
            }
            world = self.0 .1.wait(world).unwrap();
        }
    }

    fn fresh_artifacts(&self, _: &[Turn]) -> Option<String> {
        None
    }

    fn lacks(&self) -> Vec<Lack> {
        self.with(|world| world.lacks.clone().unwrap_or_default())
    }

    fn learn(&self, lack: Lack) -> bool {
        self.with(|world| world.lacks.as_mut().map(|lacks| lacks.push(lack)).is_some())
    }

    fn lack_notice(&self, _: Lack) -> Option<String> {
        Some(THIRD.into())
    }
}

struct Router(Result<&'static str, String>, Option<Mock>);

impl Line for Router {
    fn endpoint(&self) -> Result<Endpoint, String> {
        Ok(endpoint())
    }

    fn send(&self, _: &Endpoint, _: &Value, _: &dyn Fn(&str)) -> Result<Value, String> {
        if let Some(mock) = &self.1 {
            let mut world = open(&mock.0 .0);
            while world.slow_route {
                world = mock.0 .1.wait(world).unwrap();
            }
        }
        self.0.clone().map(|answer| reply(answer, &[]))
    }

    fn fresh_artifacts(&self, _: &[Turn]) -> Option<String> {
        None
    }
}

impl Tools for Mock {
    fn bot(&self) -> String {
        BOT.into()
    }

    fn conversation(&self) -> String {
        CHAT.into()
    }

    fn all(&self) -> Vec<ToolDef> {
        Vec::new()
    }

    fn permit<'a>(&self, call: &'a ToolCall) -> (permit::Run, permit::Call<'a>) {
        let asked = permit::Call {
            name: &call.name,
            args: &call.args,
            plugin_reads: None,
            borrows: call.name == tools::TERMINAL,
            relayed: false,
            always: call.name == tools::RUN_SHELL,
            ruled: None,
        };
        (permit::Run::default(), asked)
    }

    fn confirm(&self, _: &ToolCall) -> bool {
        unreachable!()
    }

    fn run(&self, call: &ToolCall) -> Result<String, String> {
        self.with(|world| world.ran.push(call.name.clone()));
        let mut world = open(&self.0 .0);
        while world.holds && call.name == tools::RUN_SHELL {
            world = self.0 .1.wait(world).unwrap();
        }
        Ok(world.printed.clone().unwrap_or_else(|| "w5t2hx8b".into()))
    }
}

impl Host for Mock {
    fn begin(&self, start: &Start) -> Result<Setup, String> {
        self.with(|world| {
            world.contexts.push(start.context.clone());
            world.began.push(world.halted.len());
        });
        Ok(Setup {
            model: "q7xk2mvp".into(),
            effort: Effort::Default,
            system: "y9fz3wqd".into(),
            note: String::new(),
            tools: self.with(|world| world.offers.clone()),
            plugins: Vec::new(),
            window: None,
            media: Media::None,
            chat_stream: ChatStream::Off,
            show_writing: true,
            line: Arc::new(Mock(self.0.clone(), start.stop.clone())),
            uses: Arc::new(self.clone()),
        })
    }

    fn coordinator(&self, _: &str, _: &str) -> Result<Coordinator, String> {
        let route = self.with(|world| world.route.clone());
        let slow = self.with(|world| world.slow_route).then(|| self.clone());
        Ok(Coordinator {
            model: "k3vn8rtc".into(),
            line: Arc::new(Router(route.unwrap_or(Ok("CONTINUE")), slow)),
        })
    }

    fn read(&self, _: &str, message: &Message) -> Result<Read, String> {
        self.with(|world| world.read.push((message.row, message.text.clone())));
        Ok(Read {
            words: message.text.clone(),
            failed: self
                .with(|world| world.unread_link.take())
                .into_iter()
                .collect(),
        })
    }

    fn asker(&self, bot: &str) -> Option<String> {
        Some(format!("{bot}-name"))
    }

    fn question(&self, _: &str, call: &ToolCall) -> (String, Option<String>) {
        (call.name.clone(), Some("p4r6t".into()))
    }

    fn made(&self, _: &str, _: &ToolCall, _: &str) -> Vec<Value> {
        self.with(|world| world.made.clone())
    }

    fn awaits_agents(&self, _: &str) -> bool {
        self.with(|world| world.awaits)
    }

    fn take_report(&self, _: &str, ended: bool) -> Option<String> {
        self.with(|world| {
            let report = world.report.take_if(|_| ended)?;
            world.awaits = false;
            Some(report)
        })
    }

    fn ended(&self, _: &str, done: Result<(), String>) {
        self.with(|world| world.ended.push(done));
    }

    fn routes(&self, _: &str, _: &str) -> bool {
        !self.with(|world| world.unrouted)
    }

    fn route_hold(&self) -> Duration {
        match self.with(|world| world.slow_route) {
            true => Duration::from_millis(10),
            false => Duration::from_secs(2),
        }
    }

    fn halted(&self, chat: &str) {
        self.with(|world| world.halted.push(chat.to_owned()));
    }
}

fn reply(text: &str, calls: &[(&str, Value)]) -> Value {
    let calls: Vec<Value> = calls
        .iter()
        .enumerate()
        .map(|(at, (name, args))| {
            json!({"id": format!("c{at}"), "function": {"name": name, "arguments": args.to_string()}})
        })
        .collect();
    let finish = match calls.is_empty() {
        true => "stop",
        false => "tool_calls",
    };
    json!({"choices": [{"finish_reason": finish,
        "message": {"content": text, "tool_calls": calls}}]})
}

fn rooms() -> (Rooms, Mock, Arc<Mutex<Store>>) {
    let store = Arc::new(Mutex::new(Store::open_in_memory().unwrap()));
    let mock = Mock::default();
    let shelf = Shelf::new("q7xk2mvp");
    let rooms = Rooms::new(store.clone(), shelf, Arc::new(mock.clone()));
    (rooms, mock, store)
}

fn message(text: &str) -> Message {
    Message {
        text: text.into(),
        ..Message::default()
    }
}

fn say(rooms: &Rooms, text: &str) -> Sent {
    rooms.say(CHAT, BOT, message(text), None).unwrap()
}

fn until_in(rooms: &Rooms, chat: &str, is: impl Fn(&ChatState) -> bool) -> ChatState {
    let mut after = None;
    loop {
        let state = rooms.watch(chat, after, Duration::from_secs(2)).unwrap();
        let state = state.unwrap_or_else(|| panic!("{:?}", rooms.state(chat)));
        if is(&state) {
            return state;
        }
        after = Some(state.version);
    }
}

fn until(rooms: &Rooms, is: impl Fn(&ChatState) -> bool) -> ChatState {
    until_in(rooms, CHAT, is)
}

fn thinking(rooms: &Rooms) {
    say(rooms, FIRST);
    until(rooms, |state| state.writing == "m9z4q");
}

fn follow(rooms: &Rooms, text: &str) -> u64 {
    let id = say(rooms, text).id.unwrap();
    waits(rooms, id, WaitState::Queued);
    id
}

fn wait_of(state: &ChatState, id: u64) -> Option<&RowWait> {
    let row = state.rows.iter().find(|row| row.id == Some(id));
    row.and_then(|row| row.wait.as_ref())
}

fn waits(rooms: &Rooms, id: u64, wait: WaitState) -> ChatState {
    until(rooms, |state| {
        wait_of(state, id).is_some_and(|own| own.state == wait)
    })
}

fn ended(rooms: &Rooms) -> ChatState {
    until(rooms, |state| !state.running && rooms.running().is_empty());
    rooms.state(CHAT).unwrap()
}

fn texts(state: &ChatState) -> Vec<(&str, &str)> {
    let rows = state.rows.iter();
    rows.map(|row| (row.kind, row.text.as_str())).collect()
}

fn saved(store: &Mutex<Store>, chat: &str) -> Value {
    chats::load(&open(store), chat).unwrap().unwrap()
}

#[test]
fn an_answer_is_watched_while_written_and_saved_when_it_ends() {
    let (rooms, mock, store) = rooms();
    let marked = Message {
        mark: Some("m2c7yd".into()),
        ..message(FIRST)
    };
    let sent = rooms.say(CHAT, BOT, marked, None).unwrap();
    assert_eq!(sent.state, SentAs::Started);
    let state = until(&rooms, |state| state.writing == "m9z4q");
    assert!(state.running);
    assert!(!rooms.rests(CHAT));
    assert_eq!(state.rows[0].mark.as_deref(), Some("m2c7yd"));
    assert_eq!(state.rows[0].id, sent.id);
    mock.answers(FIRST, reply(REPLY, &[]));
    let state = ended(&rooms);
    assert!(rooms.rests(CHAT));
    assert_eq!(texts(&state), [("user", FIRST), ("bot", REPLY)]);
    assert_eq!(state.writing, "");
    let chat = saved(&store, CHAT);
    assert_eq!(
        (&chat["bot"], &chat["items"][1]["t"]),
        (&json!(BOT), &json!(REPLY))
    );
    assert_eq!(chat["turns"].as_array().unwrap().len(), 2);
    let index = chats::index(&open(&store)).unwrap();
    assert_eq!(
        (
            index.chats[0].title.as_str(),
            index.chats[0].preview.as_str()
        ),
        (FIRST, REPLY)
    );
}

#[test]
fn a_model_without_tools_is_asked_again_and_its_limit_is_told_in_the_room() {
    let (rooms, mock, _) = rooms();
    mock.with(|world| world.lacks = Some(Vec::new()));
    mock.fails(FIRST, "k3v8 does not support tools");
    mock.answers(FIRST, reply(REPLY, &[]));
    say(&rooms, FIRST);
    let state = ended(&rooms);
    assert_eq!(state.rows.last().unwrap().text, REPLY);
    assert_eq!(mock.sent().len(), 2);
    assert_eq!(mock.lacks(), [Lack::Tools]);
}

#[test]
fn watching_from_the_newest_version_waits_for_a_change() {
    let (rooms, mock, _) = rooms();
    say(&rooms, FIRST);
    mock.answers(FIRST, reply(REPLY, &[]));
    let state = ended(&rooms);
    let after = Some(state.version);
    assert_eq!(rooms.watch(CHAT, after, Duration::ZERO).unwrap(), None);
    rooms.react(CHAT, 1, "👍").unwrap();
    let newer = rooms.watch(CHAT, after, Duration::ZERO).unwrap().unwrap();
    assert!(newer.version > state.version);
    assert_eq!(newer.rows[1].reactions, ["👍"]);
}

#[test]
fn a_reopened_chat_goes_on_from_what_was_saved() {
    let (rooms, mock, store) = rooms();
    say(&rooms, FIRST);
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    let reopened = Rooms::new(store, Shelf::new("q7xk2mvp"), Arc::new(mock.clone()));
    assert_eq!(
        texts(&reopened.state(CHAT).unwrap()),
        [("user", FIRST), ("bot", REPLY)]
    );
    mock.answers(SECOND, reply(REPLY, &[]));
    say(&reopened, SECOND);
    assert_eq!(ended(&reopened).rows.len(), 4);
    let last = mock.sent().pop().unwrap();
    assert!(last.contains(FIRST) && last.contains(REPLY) && last.contains(SECOND));
}

#[test]
fn a_chat_changed_elsewhere_is_read_again_before_the_next_message() {
    let (rooms, mock, store) = rooms();
    say(&rooms, FIRST);
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    chats::react(&mut open(&store), CHAT, 1, "🎉").unwrap();
    mock.answers(SECOND, reply(REPLY, &[]));
    say(&rooms, SECOND);
    assert_eq!(ended(&rooms).rows[1].reactions, ["🎉"]);
    assert!(mock.sent().pop().unwrap().contains("🎉"));
    assert_eq!(saved(&store, CHAT)["notes"], Value::Null);
}

#[test]
fn a_reaction_put_elsewhere_during_an_answer_stays() {
    let (rooms, mock, store) = rooms();
    say(&rooms, FIRST);
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    say(&rooms, SECOND);
    until(&rooms, |state| state.writing == "m9z4q");
    chats::react(&mut open(&store), CHAT, 1, "🎉").unwrap();
    mock.answers(SECOND, reply(REPLY, &[]));
    assert_eq!(ended(&rooms).rows[1].reactions, ["🎉"]);
    let kept = saved(&store, CHAT);
    assert_eq!(kept["notes"], json!([{"at": 1, "emoji": "🎉"}]));
    assert_eq!(kept["items"].as_array().unwrap().len(), 4);
}

#[test]
fn the_same_reaction_put_here_and_elsewhere_during_an_answer_is_told_once() {
    let (rooms, mock, store) = rooms();
    say(&rooms, FIRST);
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    say(&rooms, SECOND);
    until(&rooms, |state| state.writing == "m9z4q");
    chats::react(&mut open(&store), CHAT, 1, "🎉").unwrap();
    rooms.react(CHAT, 1, "🎉").unwrap();
    mock.answers(SECOND, reply(REPLY, &[]));
    assert_eq!(ended(&rooms).rows[1].reactions, ["🎉"]);
    let kept = saved(&store, CHAT);
    assert_eq!(kept["notes"], json!([{"at": 1, "emoji": "🎉"}]));
}

fn saved_at_once_with_its_reaction(mock: &Mock, rooms: &Rooms, store: &Mutex<Store>, text: &str) {
    let sent = say(rooms, text);
    assert!(sent.id.is_some());
    let items = saved(store, CHAT)["items"].as_array().unwrap().clone();
    let at = items.iter().position(|item| item["t"] == text).unwrap();
    chats::react(&mut open(store), CHAT, at, "🎉").unwrap();
    mock.answers(FIRST, reply(REPLY, &[]));
    mock.answers(text, reply(REPLY, &[]));
    ended(rooms);
    let kept = saved(store, CHAT);
    let items = kept["items"].as_array().unwrap();
    let said = items.iter().find(|item| item["t"] == text).unwrap();
    assert!(said["r"].to_string().contains("🎉"), "{kept}");
}

#[test]
fn a_message_being_routed_during_an_answer_is_saved_at_once() {
    let (rooms, mock, store) = rooms();
    thinking(&rooms);
    saved_at_once_with_its_reaction(&mock, &rooms, &store, SECOND);
}

#[test]
fn a_queued_message_during_an_answer_is_saved_at_once() {
    let (rooms, mock, store) = rooms();
    mock.with(|world| world.unrouted = true);
    thinking(&rooms);
    saved_at_once_with_its_reaction(&mock, &rooms, &store, SECOND);
}

#[test]
fn a_question_about_progress_during_an_answer_is_saved_at_once() {
    let (rooms, mock, store) = rooms();
    mock.with(|world| world.route = Some(Ok(REPLY)));
    thinking(&rooms);
    saved_at_once_with_its_reaction(&mock, &rooms, &store, "進捗は？");
}

#[test]
fn a_change_made_elsewhere_finds_its_message_among_ones_said_in_the_same_millisecond() {
    let first = json!({"k": "user", "t": FIRST, "at": 1});
    let second = json!({"k": "user", "t": SECOND, "at": 1});
    let reply = json!({"k": "assistant", "t": REPLY, "at": 1});
    let rows = [first.clone(), reply, second.clone()];
    assert_eq!(seat_of(&rows, &[first, second], 1), Some(2));
}

#[test]
fn a_change_made_elsewhere_to_one_of_two_equal_messages_stays_on_its_row() {
    let same = json!({"k": "user", "t": FIRST, "at": 1});
    let edited = json!({"k": "user", "t": SECOND, "at": 1});
    let olds = [same.clone(), same.clone()];
    let rows = [edited, same];
    assert_eq!(seat_of(&rows, &olds, 0), Some(0));
    assert_eq!(seat_of(&rows, &olds, 1), Some(1));
}

#[test]
fn a_follow_up_is_read_right_after_the_tools() {
    let (rooms, mock, _) = rooms();
    thinking(&rooms);
    let id = follow(&rooms, SECOND);
    let acts = [WaitingAct::Now, WaitingAct::Parallel, WaitingAct::Cancel];
    assert_eq!(wait_of(&rooms.state(CHAT).unwrap(), id).unwrap().acts, acts);
    mock.answers(FIRST, reply("", &[("list_tasks", json!({}))]));
    mock.answers(SECOND, reply(REPLY, &[]));
    let state = ended(&rooms);
    let kinds: Vec<_> = state.rows.iter().map(|row| row.kind).collect();
    assert_eq!(kinds, ["user", "steps", "user", "bot"]);
    assert_eq!(state.rows[1].steps[0].state, StepState::Done);
    assert_eq!(wait_of(&state, id), None);
    let sent = mock.sent();
    assert_eq!(sent.len(), 2);
    assert!(sent[1].contains("w5t2hx8b") && sent[1].contains(SECOND));
}

#[test]
fn a_waiting_message_stays_below_the_rows_added_after_it() {
    let (rooms, mock, store) = rooms();
    thinking(&rooms);
    follow(&rooms, SECOND);
    rooms.show_row(CHAT, "w5t2hx8b", json!({"k": "notice", "t": THIRD}));
    let state = rooms.state(CHAT).unwrap();
    let shown: Vec<_> = texts(&state).iter().map(|(_, text)| *text).collect();
    assert_eq!(shown, [FIRST, THIRD, SECOND]);
    mock.answers(FIRST, reply(REPLY, &[]));
    mock.answers(SECOND, reply(REPLY, &[]));
    ended(&rooms);
    let kept = saved(&store, CHAT);
    assert_eq!(kept["items"][1]["t"], THIRD);
}

#[test]
fn a_waiting_message_is_rewritten_by_id_after_rows_are_added_above_it() {
    let (rooms, mock, store) = rooms();
    thinking(&rooms);
    let id = follow(&rooms, SECOND);
    rooms.show_row(CHAT, "w5t2hx8b", json!({"k": "notice", "t": THIRD}));
    rooms.edit_said(CHAT, id, "h3nd8wzr").unwrap();
    let state = rooms.state(CHAT).unwrap();
    let shown: Vec<_> = texts(&state).iter().map(|(_, text)| *text).collect();
    assert_eq!(shown, [FIRST, THIRD, "h3nd8wzr"]);
    mock.answers(FIRST, reply(REPLY, &[]));
    mock.answers("h3nd8wzr", reply(REPLY, &[]));
    ended(&rooms);
    assert_eq!(saved(&store, CHAT)["items"][1]["t"], THIRD);
}

#[test]
fn a_message_already_sent_is_not_taken_back_and_is_rewritten_in_its_own_row() {
    let (rooms, mock, store) = rooms();
    thinking(&rooms);
    let id = follow(&rooms, SECOND);
    mock.answers(FIRST, reply(REPLY, &[]));
    mock.answers(SECOND, reply(REPLY, &[]));
    ended(&rooms);
    assert!(rooms.waiting(CHAT, id, WaitingAct::Cancel).is_err());
    assert!(rooms.waiting(CHAT, id, WaitingAct::Now).is_err());
    rooms.edit_said(CHAT, id, "h3nd8wzr").unwrap();
    let kept = saved(&store, CHAT);
    let items = kept["items"].as_array().unwrap();
    let said: Vec<_> = items.iter().filter(|item| item["k"] == "user").collect();
    assert_eq!(said[0]["t"], FIRST);
    assert_eq!(said[1]["t"], "h3nd8wzr");
}

#[test]
fn a_reaction_put_elsewhere_stays_on_a_message_that_moved_down() {
    let (rooms, mock, store) = rooms();
    thinking(&rooms);
    follow(&rooms, SECOND);
    chats::react(&mut open(&store), CHAT, 1, "🎉").unwrap();
    rooms.show_row(CHAT, "w5t2hx8b", json!({"k": "notice", "t": THIRD}));
    mock.answers(FIRST, reply(REPLY, &[]));
    mock.answers(SECOND, reply(REPLY, &[]));
    ended(&rooms);
    let kept = saved(&store, CHAT);
    let items = kept["items"].as_array().unwrap();
    let moved = items.iter().find(|item| item["t"] == SECOND).unwrap();
    assert!(moved["r"].to_string().contains("🎉"), "{kept}");
}

#[test]
fn a_follow_up_is_read_while_a_command_still_runs_and_the_result_follows() {
    let (rooms, mock, _) = rooms();
    mock.with(|world| world.holds = true);
    thinking(&rooms);
    let command = json!({"command": "q7xk2mvp"});
    mock.answers(FIRST, reply("", &[(tools::RUN_SHELL, command)]));
    mock.answers(SECOND, reply(REPLY, &[]));
    mock.answers("w5t2hx8b", reply(THIRD, &[]));
    mock.until_a_tool_runs();
    say(&rooms, SECOND);
    until(&rooms, |state| texts(state).contains(&("bot", REPLY)));
    let read = mock.sent()[1].clone();
    assert!(read.contains(crate::talk::STILL_RUNNING) && read.contains(SECOND));
    assert!(!read.contains("w5t2hx8b"));
    let steps = |state: &ChatState| -> Vec<StepState> {
        let rows = state.rows.iter().flat_map(|row| &row.steps);
        rows.map(|step| step.state).collect()
    };
    assert_eq!(steps(&rooms.state(CHAT).unwrap()), [StepState::Running]);
    mock.with(|world| world.holds = false);
    let state = ended(&rooms);
    assert_eq!(steps(&state), [StepState::Done]);
    assert_eq!(texts(&state).last(), Some(&("bot", THIRD)));
}

#[test]
fn a_long_result_of_a_command_that_ran_behind_is_cut_to_the_tool_limit() {
    let (rooms, mock, _) = rooms();
    let printed = "w5t2hx8b".repeat(crate::MAX_TOOL_OUTPUT_CHARS / 4);
    mock.with(|world| {
        world.holds = true;
        world.printed = Some(printed);
    });
    thinking(&rooms);
    let command = json!({"command": "q7xk2mvp"});
    mock.answers(FIRST, reply("", &[(tools::RUN_SHELL, command)]));
    mock.answers(SECOND, reply(REPLY, &[]));
    mock.answers("w5t2hx8b", reply(THIRD, &[]));
    mock.until_a_tool_runs();
    say(&rooms, SECOND);
    until(&rooms, |state| texts(state).contains(&("bot", REPLY)));
    mock.with(|world| world.holds = false);
    ended(&rooms);
    let told = mock.sent().last().unwrap().matches("w5t2hx8b").count();
    assert!(
        (1..=crate::MAX_TOOL_OUTPUT_CHARS / 8).contains(&told),
        "{told}"
    );
}

#[test]
fn follow_ups_left_at_the_end_are_answered_one_by_one() {
    let (rooms, mock, _) = rooms();
    thinking(&rooms);
    follow(&rooms, SECOND);
    follow(&rooms, THIRD);
    for text in [FIRST, SECOND, THIRD] {
        mock.answers(text, reply(REPLY, &[]));
    }
    let state = ended(&rooms);
    assert_eq!(state.rows.iter().filter(|row| row.kind == "bot").count(), 3);
    assert_eq!(mock.sent().len(), 3);
}

#[test]
fn steering_an_idle_chat_sends_nothing() {
    let (rooms, mock, _) = rooms();
    say(&rooms, FIRST);
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    let sent = rooms.steer(CHAT, message(SECOND), false).unwrap();
    assert_eq!((sent.state, sent.id), (SentAs::Idle, None));
    assert_eq!(rooms.state(CHAT).unwrap().rows.len(), 2);
}

#[test]
fn stopping_ends_a_silent_answer_and_the_next_message_tells_what_was_not_read() {
    let (rooms, mock, store) = rooms();
    thinking(&rooms);
    let id = follow(&rooms, SECOND);
    rooms.stop(CHAT);
    let state = ended(&rooms);
    assert_eq!(
        texts(&state),
        [
            ("user", FIRST),
            ("user", SECOND),
            ("bot", "m9z4q"),
            ("notice", "中止しました。")
        ]
    );
    assert_eq!(wait_of(&state, id).unwrap().state, WaitState::Unread);
    assert_eq!(saved(&store, CHAT)["items"][1]["un"], true);
    assert_eq!(mock.with(|world| world.halted.clone()), [CHAT]);
    mock.answers(THIRD, reply(REPLY, &[]));
    say(&rooms, THIRD);
    let state = ended(&rooms);
    assert_eq!(wait_of(&state, id), None);
    let last = mock.sent().pop().unwrap();
    assert!(last.contains(queue::STOPPED_NOTE));
    assert!(last.contains(&queue::unread_note(SECOND)));
}

#[test]
fn a_stop_and_a_rewrite_are_told_after_the_screen_saves_the_chat() {
    let (rooms, mock, store) = rooms();
    thinking(&rooms);
    rooms.edit(CHAT, 0, SECOND).unwrap();
    rooms.stop(CHAT);
    ended(&rooms);
    let mut chat = saved(&store, CHAT);
    chat["ai"] = "k4wq8zn2".into();
    chats::save(&mut open(&store), CHAT, &chat).unwrap();
    mock.answers(THIRD, reply(REPLY, &[]));
    say(&rooms, THIRD);
    ended(&rooms);
    let last = mock.sent().pop().unwrap();
    assert!(last.contains(queue::STOPPED_NOTE));
    assert!(last.contains(&format!("「{FIRST}」を「{SECOND}」に書き直しました")));
    assert_eq!(saved(&store, CHAT)["ai"], "k4wq8zn2");
}

#[test]
fn an_unread_message_saved_elsewhere_is_told_with_the_next_message() {
    let (rooms, mock, store) = rooms();
    mock.answers(FIRST, reply(REPLY, &[]));
    say(&rooms, FIRST);
    ended(&rooms);
    let mut chat = saved(&store, CHAT);
    let items = chat["items"].as_array_mut().unwrap();
    items.push(json!({"k": "user", "t": SECOND, "un": true}));
    let at = items.len() - 1;
    chats::save(&mut open(&store), CHAT, &chat).unwrap();
    rooms.react(CHAT, 0, "👍").unwrap();
    assert_eq!(saved(&store, CHAT)["items"][at]["un"], true);
    mock.answers(THIRD, reply(REPLY, &[]));
    say(&rooms, THIRD);
    ended(&rooms);
    let last = mock.sent().pop().unwrap();
    assert!(last.contains(&queue::unread_note(SECOND)));
    assert!(saved(&store, CHAT)["items"][at]["un"].is_null());
}

#[test]
fn an_unread_message_told_elsewhere_is_not_told_again() {
    let (rooms, mock, store) = rooms();
    thinking(&rooms);
    follow(&rooms, SECOND);
    rooms.stop(CHAT);
    ended(&rooms);
    let mut chat = saved(&store, CHAT);
    chat["items"][1].as_object_mut().unwrap().remove("un");
    chats::save(&mut open(&store), CHAT, &chat).unwrap();
    mock.answers(THIRD, reply(REPLY, &[]));
    say(&rooms, THIRD);
    ended(&rooms);
    let last = mock.sent().pop().unwrap();
    assert!(!last.contains(&queue::unread_note(SECOND)));
}

fn tells_only_the_rewrite_made_elsewhere(sent_at: Option<i64>) {
    let (rooms, mock, store) = rooms();
    let mut row = json!({"k": "user", "t": SECOND, "un": true});
    if let Some(at) = sent_at {
        row["at"] = at.into();
    }
    let files = json!({"k": "files", "f": [{"name": "h3nd8w.txt"}], "at": 1});
    let mut chat = json!({"id": CHAT, "bot": BOT, "items": [files, row], "turns": []});
    chats::save(&mut open(&store), CHAT, &chat).unwrap();
    rooms.state(CHAT).unwrap();
    chat["items"][1]["t"] = REPLY.into();
    chat["items"][1]["ed"] = true.into();
    chats::save(&mut open(&store), CHAT, &chat).unwrap();
    mock.answers(THIRD, reply(FIRST, &[]));
    say(&rooms, THIRD);
    ended(&rooms);
    let last = mock.sent().pop().unwrap();
    assert!(last.contains(&queue::unread_note(REPLY)));
    assert!(!last.contains(&queue::unread_note(SECOND)));
}

#[test]
fn an_unread_message_with_a_file_rewritten_elsewhere_is_told_only_as_rewritten() {
    tells_only_the_rewrite_made_elsewhere(None);
}

#[test]
fn an_unread_message_rewritten_elsewhere_is_told_only_as_rewritten() {
    tells_only_the_rewrite_made_elsewhere(Some(1));
}

#[test]
fn a_rewrite_is_read_with_the_row_of_its_message_among_equal_messages() {
    let (rooms, mock, _) = rooms();
    mock.answers(FIRST, reply(REPLY, &[]));
    say(&rooms, FIRST);
    ended(&rooms);
    mock.answers(FIRST, reply(REPLY, &[]));
    say(&rooms, FIRST);
    ended(&rooms);
    mock.answers(THIRD, reply(REPLY, &[]));
    rooms.edit(CHAT, 2, THIRD).unwrap();
    ended(&rooms);
    let read = mock.with(|world| world.read.clone());
    let rows = [(0, FIRST), (2, FIRST), (2, THIRD)];
    assert_eq!(read, rows.map(|(row, text)| (Some(row), text.to_owned())));
}

#[test]
fn a_stop_word_stops_and_stays_in_the_chat() {
    let (rooms, _, _) = rooms();
    thinking(&rooms);
    let sent = say(&rooms, "ストップ");
    assert_eq!((sent.state, sent.id), (SentAs::Stopped, None));
    assert_eq!(texts(&ended(&rooms))[1], ("user", "ストップ"));
}

#[test]
fn a_stop_word_during_routing_leaves_the_routed_message_unread() {
    let (rooms, mock, _) = rooms();
    mock.with(|world| world.slow_route = true);
    thinking(&rooms);
    let id = say(&rooms, SECOND).id.unwrap();
    say(&rooms, "ストップ");
    let state = ended(&rooms);
    assert_eq!(wait_of(&state, id).unwrap().state, WaitState::Unread);
    mock.with(|world| world.slow_route = false);
}

#[test]
fn steering_now_stops_and_answers_the_new_message_before_the_waiting_ones() {
    let (rooms, mock, _) = rooms();
    thinking(&rooms);
    follow(&rooms, SECOND);
    let sent = rooms.steer(CHAT, message(THIRD), true).unwrap();
    assert_eq!(sent.state, SentAs::Started);
    mock.answers(THIRD, reply(REPLY, &[]));
    mock.answers(SECOND, reply(REPLY, &[]));
    let state = ended(&rooms);
    let kinds: Vec<_> = state.rows.iter().map(|row| row.kind).collect();
    assert_eq!(kinds, ["user", "bot", "user", "bot", "user", "bot"]);
    let sent = mock.sent();
    assert!(sent[1].contains(crate::route::REDIRECT_NOTE));
    assert!(!sent[1].contains(queue::STOPPED_NOTE));
    assert!(sent[1].contains(THIRD) && !sent[1].contains(SECOND));
    assert!(sent[2].contains(SECOND));
}

#[test]
fn a_waiting_message_is_sent_now_or_cancelled() {
    let (rooms, mock, _) = rooms();
    thinking(&rooms);
    let second = follow(&rooms, SECOND);
    let third = follow(&rooms, THIRD);
    rooms.waiting(CHAT, second, WaitingAct::Cancel).unwrap();
    assert!(rooms.waiting(CHAT, second, WaitingAct::Cancel).is_err());
    rooms.waiting(CHAT, third, WaitingAct::Now).unwrap();
    mock.answers(THIRD, reply(REPLY, &[]));
    let state = ended(&rooms);
    assert_eq!(state.rows[1].kind, "notice");
    assert_eq!(state.rows.last().unwrap().text, REPLY);
    assert_eq!(mock.sent().len(), 2);
}

#[test]
fn another_request_runs_in_parallel_as_a_thread_and_does_not_wait() {
    let (rooms, mock, store) = rooms();
    mock.with(|world| world.route = Some(Ok("NEW")));
    thinking(&rooms);
    let id = say(&rooms, SECOND).id.unwrap();
    let state = waits(&rooms, id, WaitState::Parallel);
    let wait = wait_of(&state, id).unwrap();
    assert_eq!(
        (wait.title.as_deref(), wait.done),
        (Some(SECOND), Some(false))
    );
    let branch = wait.chat.clone().unwrap();
    mock.answers(SECOND, reply(REPLY, &[]));
    let state = until(&rooms, |state| {
        wait_of(state, id).unwrap().done == Some(true)
    });
    assert!(state.running);
    let own = rooms.state(&branch).unwrap();
    assert_eq!(texts(&own), [("user", SECOND), ("bot", REPLY)]);
    let threads = chats::threads(&open(&store)).unwrap();
    let of = ThreadOf {
        chat: CHAT.into(),
        at: 1,
        root: None,
    };
    assert_eq!((&threads[0].id, &threads[0].of), (&branch, &of));
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
}

#[test]
fn every_message_to_a_parallel_chat_is_shown() {
    let (rooms, mock, _) = rooms();
    thinking(&rooms);
    follow(&rooms, SECOND);
    let id = follow(&rooms, THIRD);
    rooms.waiting(CHAT, id, WaitingAct::Parallel).unwrap();
    let state = waits(&rooms, id, WaitState::Parallel);
    let branch = wait_of(&state, id).unwrap().chat.clone().unwrap();
    until_in(&rooms, &branch, |state| state.writing == "m9z4q");
    for text in ["薄暗いじめじめした所", "記憶している"] {
        let sent = rooms.say(&branch, BOT, message(text), None).unwrap();
        until_in(&rooms, &branch, |state| {
            wait_of(state, sent.id.unwrap()).is_some_and(|own| own.state == WaitState::Queued)
        });
    }
    let state = rooms.state(&branch).unwrap();
    let said = [THIRD, "薄暗いじめじめした所", "記憶している"];
    assert_eq!(texts(&state), said.map(|text| ("user", text)));
    mock.answers(FIRST, reply(REPLY, &[]));
}

#[test]
fn deleting_a_chat_ends_the_parallel_requests_of_its_threads() {
    let (rooms, mock, _) = rooms();
    say(&rooms, FIRST);
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    let of = ThreadOf {
        chat: CHAT.into(),
        at: 1,
        root: None,
    };
    let thread = "t4hz9w";
    rooms.say(thread, BOT, message(SECOND), Some(of)).unwrap();
    until_in(&rooms, thread, |state| !state.writing.is_empty());
    mock.with(|world| world.route = Some(Ok("NEW")));
    let id = rooms.say(thread, BOT, message(THIRD), None).unwrap().id;
    until_in(&rooms, thread, |state| {
        wait_of(state, id.unwrap()).is_some_and(|own| own.state == WaitState::Parallel)
    });
    assert_eq!(rooms.running().len(), 2);
    rooms.delete_chat(CHAT).unwrap();
    assert!(rooms.running().is_empty());
}

#[test]
fn a_parallel_request_of_a_thread_tells_its_result_to_the_thread() {
    let (rooms, mock, _) = rooms();
    say(&rooms, FIRST);
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    let of = ThreadOf {
        chat: CHAT.into(),
        at: 1,
        root: None,
    };
    let thread = "t4hz9w";
    rooms.say(thread, BOT, message(SECOND), Some(of)).unwrap();
    until_in(&rooms, thread, |state| !state.writing.is_empty());
    assert!(mock.sent()[1].contains(crate::tools::THREAD_ROOT_HEAD));
    mock.with(|world| world.route = Some(Ok("NEW")));
    rooms.say(thread, BOT, message(THIRD), None).unwrap();
    mock.answers(THIRD, reply("薄暗いじめじめした所", &[]));
    until_in(&rooms, thread, |_| {
        rooms
            .items(thread)
            .unwrap()
            .iter()
            .any(|item| item["k"] == "thread")
    });
    mock.answers(SECOND, reply(REPLY, &[]));
    until_in(&rooms, thread, |state| !state.running);
    mock.answers("記憶している", reply(REPLY, &[]));
    rooms
        .say(thread, BOT, message("記憶している"), None)
        .unwrap();
    until_in(&rooms, thread, |state| !state.running);
    let last = mock.sent().pop().unwrap();
    assert!(last.contains("並列の別の会話") && last.contains("薄暗いじめじめした所"));
}

#[test]
fn a_parallel_request_goes_back_to_the_line_and_leaves_no_chat() {
    let (rooms, mock, store) = rooms();
    thinking(&rooms);
    let id = follow(&rooms, SECOND);
    rooms.waiting(CHAT, id, WaitingAct::Parallel).unwrap();
    let state = waits(&rooms, id, WaitState::Parallel);
    let branch = wait_of(&state, id).unwrap().chat.clone().unwrap();
    rooms.waiting(CHAT, id, WaitingAct::Back).unwrap();
    waits(&rooms, id, WaitState::Queued);
    assert!(rooms.state(&branch).is_err());
    assert_eq!(mock.with(|world| world.halted.clone()), [branch]);
    mock.answers(FIRST, reply(REPLY, &[]));
    mock.answers(SECOND, reply(REPLY, &[]));
    ended(&rooms);
    assert!(chats::threads(&open(&store)).unwrap().is_empty());
}

#[test]
fn a_message_that_could_not_be_routed_waits_as_a_follow_up() {
    let (rooms, mock, _) = rooms();
    mock.with(|world| world.route = Some(Err("m9z4q".into())));
    thinking(&rooms);
    follow(&rooms, SECOND);
    rooms.stop(CHAT);
    ended(&rooms);
}

#[test]
fn a_message_stops_showing_as_routing_while_a_slow_judgement_goes_on() {
    let (rooms, mock, _) = rooms();
    mock.with(|world| world.slow_route = true);
    thinking(&rooms);
    follow(&rooms, SECOND);
    mock.with(|world| world.slow_route = false);
    rooms.stop(CHAT);
    ended(&rooms);
}

#[test]
fn a_message_does_not_wait_for_its_judgement_after_the_answer_ends() {
    let (rooms, mock, _) = rooms();
    mock.with(|world| world.slow_route = true);
    thinking(&rooms);
    let id = say(&rooms, SECOND).id.unwrap();
    mock.answers(FIRST, reply(REPLY, &[]));
    mock.answers(SECOND, reply(THIRD, &[]));
    let state = until(&rooms, |state| texts(state).contains(&("bot", THIRD)));
    assert!(wait_of(&state, id).is_none());
    mock.with(|world| world.slow_route = false);
    ended(&rooms);
}

#[test]
fn a_tool_waits_for_the_answer_and_always_is_not_asked_again() {
    let (rooms, mock, _) = rooms();
    let delete = || reply("", &[("import_data", json!({"id": "x5"}))]);
    mock.answers(FIRST, delete());
    say(&rooms, FIRST);
    let ask = until(&rooms, |state| state.ask.is_some()).ask.unwrap();
    assert_eq!(
        (ask.tool.as_str(), ask.pc.as_deref()),
        ("import_data", Some("p4r6t"))
    );
    rooms.decide(CHAT, ask.id, Decision::Deny).unwrap();
    assert!(rooms.decide(CHAT, ask.id, Decision::Allow).is_err());
    let state = until(&rooms, |state| {
        state.rows.last().unwrap().kind == "steps" && state.ask.is_none()
    });
    assert!(mock.with(|world| world.ran.is_empty()));
    assert_eq!(state.rows[1].steps.len(), 1);
    mock.answers(FIRST, delete());
    let ask = until(&rooms, |state| state.ask.is_some()).ask.unwrap();
    rooms.decide(CHAT, ask.id, Decision::Always).unwrap();
    mock.answers(FIRST, delete());
    mock.answers(FIRST, reply(REPLY, &[]));
    let state = ended(&rooms);
    let steps: Vec<_> = state.rows[1].steps.iter().map(|step| step.state).collect();
    assert_eq!(steps, [StepState::Denied, StepState::Done, StepState::Done]);
    assert_eq!(mock.with(|world| world.ran.len()), 2);
}

#[test]
fn a_call_that_widens_what_runs_alone_is_asked_even_after_always() {
    let (rooms, mock, _) = rooms();
    let widen = || reply("", &[("set_auto_rules", json!({"level": "auto"}))]);
    mock.answers(FIRST, widen());
    say(&rooms, FIRST);
    let first = until(&rooms, |state| state.ask.is_some()).ask.unwrap();
    rooms.decide(CHAT, first.id, Decision::Always).unwrap();
    mock.answers(FIRST, widen());
    let second = until(&rooms, |state| {
        state.ask.as_ref().is_some_and(|ask| ask.id != first.id)
    });
    rooms
        .decide(CHAT, second.ask.unwrap().id, Decision::Deny)
        .unwrap();
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    assert_eq!(mock.with(|world| world.ran.len()), 1);
}

#[test]
fn a_terminal_the_user_opened_is_asked_even_after_always() {
    let (rooms, mock, _) = rooms();
    let send = || {
        reply(
            "",
            &[(
                tools::TERMINAL,
                json!({"action": "send", "id": 7, "explain": "h4n8wz"}),
            )],
        )
    };
    mock.answers(FIRST, send());
    say(&rooms, FIRST);
    let first = until(&rooms, |state| state.ask.is_some()).ask.unwrap();
    rooms.decide(CHAT, first.id, Decision::Always).unwrap();
    mock.answers(FIRST, send());
    let second = until(&rooms, |state| {
        state.ask.as_ref().is_some_and(|ask| ask.id != first.id)
    });
    rooms
        .decide(CHAT, second.ask.unwrap().id, Decision::Deny)
        .unwrap();
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    assert_eq!(mock.with(|world| world.ran.len()), 1);
}

#[test]
fn what_was_said_and_done_is_saved_while_the_answer_goes_on() {
    let (rooms, mock, store) = rooms();
    say(&rooms, FIRST);
    mock.answers(FIRST, reply(SECOND, &[("list_tasks", json!({}))]));
    until(&rooms, |state| {
        state.running && state.rows.len() == 3 && state.writing == "m9z4q"
    });
    let kept = saved(&store, CHAT);
    assert_eq!(kept["items"][1]["t"], SECOND);
    assert_eq!(kept["items"][2]["s"], "done");
    assert_eq!(kept["turns"].as_array().unwrap().len(), 3);
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
}

#[test]
fn a_parallel_request_asks_on_the_chat_it_came_from() {
    let (rooms, mock, _) = rooms();
    mock.with(|world| world.route = Some(Ok("NEW")));
    thinking(&rooms);
    let id = say(&rooms, SECOND).id.unwrap();
    let state = waits(&rooms, id, WaitState::Parallel);
    let branch = wait_of(&state, id).unwrap().chat.clone().unwrap();
    let delete = || reply("", &[("import_data", json!({"id": "x5"}))]);
    mock.answers(SECOND, delete());
    let ask = until(&rooms, |state| state.ask.is_some()).ask.unwrap();
    assert_eq!(ask.text, "b7m2q-name: import_data");
    assert_eq!(rooms.state(&branch).unwrap().ask, None);
    mock.answers(FIRST, reply(REPLY, &[]));
    let state = until(&rooms, |state| !state.running);
    assert_eq!(state.ask.unwrap().id, ask.id);
    rooms.decide(CHAT, ask.id, Decision::Always).unwrap();
    mock.answers(SECOND, delete());
    mock.answers(SECOND, reply(REPLY, &[]));
    let state = until(&rooms, |state| {
        wait_of(state, id).unwrap().done == Some(true)
    });
    assert_eq!(state.ask, None);
    assert_eq!(mock.with(|world| world.ran.len()), 2);
}

#[test]
fn a_parallel_request_put_back_takes_away_its_question() {
    let (rooms, mock, _) = rooms();
    mock.with(|world| world.route = Some(Ok("NEW")));
    thinking(&rooms);
    let id = say(&rooms, SECOND).id.unwrap();
    waits(&rooms, id, WaitState::Parallel);
    mock.answers(SECOND, reply("", &[("import_data", json!({"id": "x5"}))]));
    until(&rooms, |state| state.ask.is_some());
    rooms.waiting(CHAT, id, WaitingAct::Back).unwrap();
    until(&rooms, |state| state.ask.is_none());
    assert!(mock.with(|world| world.ran.is_empty()));
    rooms.stop(CHAT);
}

#[test]
fn a_link_that_could_not_be_read_is_shown_and_the_answer_goes_on() {
    let (rooms, mock, _) = rooms();
    mock.with(|world| world.unread_link = Some("z8c1r".into()));
    mock.answers(FIRST, reply(REPLY, &[]));
    say(&rooms, FIRST);
    assert_eq!(
        texts(&ended(&rooms)),
        [("user", FIRST), ("error", "z8c1r"), ("bot", REPLY)]
    );
}

#[test]
fn the_next_answer_begins_with_the_size_of_the_context() {
    let (rooms, mock, _) = rooms();
    for text in [FIRST, SECOND] {
        mock.answers(text, reply(REPLY, &[]));
        say(&rooms, text);
        ended(&rooms);
    }
    let used = rooms.0.rooms.lock().unwrap()[CHAT].context.clone();
    let begun = mock.with(|world| world.contexts.clone());
    assert_eq!(begun[0], None);
    assert!(begun[1].is_some() && used.is_some());
}

#[test]
fn stopping_takes_away_the_question() {
    let (rooms, mock, _) = rooms();
    mock.answers(FIRST, reply("", &[("import_data", json!({"id": "x5"}))]));
    say(&rooms, FIRST);
    until(&rooms, |state| state.ask.is_some());
    rooms.stop(CHAT);
    let state = ended(&rooms);
    assert_eq!(state.ask, None);
    assert_eq!(state.rows[1].steps[0].state, StepState::Failed);
    assert!(mock.with(|world| world.ran.is_empty()));
}

#[test]
fn an_answer_waits_for_the_agents_and_reads_what_comes_first() {
    let (rooms, mock, _) = rooms();
    mock.with(|world| world.awaits = true);
    mock.answers(FIRST, reply(REPLY, &[]));
    say(&rooms, FIRST);
    until(&rooms, |state| state.rows.len() == 2);
    mock.answers(SECOND, reply(REPLY, &[]));
    let sent = loop {
        let awaiting = open(&rooms.0.rooms)[CHAT].doing() == Bot::AwaitingAgents;
        if awaiting {
            break say(&rooms, SECOND);
        }
        std::thread::yield_now();
    };
    assert_eq!(sent.state, SentAs::Queued);
    until(&rooms, |state| state.rows.len() == 4);
    mock.answers("w8k3n", reply(REPLY, &[]));
    mock.with(|world| world.report = Some("w8k3n".into()));
    rooms.poke();
    assert_eq!(ended(&rooms).rows.len(), 5);
    assert_eq!(mock.sent().len(), 3);
}

#[test]
fn a_failed_answer_is_shown_and_the_chat_can_go_on() {
    let (rooms, mock, store) = rooms();
    mock.fails(FIRST, "m9z4q\ny9fz3wqd");
    say(&rooms, FIRST);
    let state = ended(&rooms);
    assert_eq!(texts(&state).last(), Some(&("error", "m9z4q")));
    assert_eq!(saved(&store, CHAT)["items"][2]["k"], "error");
    mock.answers(SECOND, reply(REPLY, &[]));
    say(&rooms, SECOND);
    assert_eq!(texts(&ended(&rooms)).last(), Some(&("bot", REPLY)));
}

#[test]
fn a_rewritten_message_is_answered_again() {
    let (rooms, mock, store) = rooms();
    say(&rooms, FIRST);
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    mock.answers(SECOND, reply(REPLY, &[]));
    rooms.edit(CHAT, 0, SECOND).unwrap();
    let state = ended(&rooms);
    let rows = [("user", SECOND), ("bot", REPLY), ("bot", REPLY)];
    assert_eq!(texts(&state), rows);
    assert!(mock.sent()[1].contains(crate::tools::REWRITTEN_HEAD));
    assert_eq!(saved(&store, CHAT)["items"][0]["ed"], true);
}

#[test]
fn two_messages_rewritten_during_an_answer_are_both_told() {
    let (rooms, mock, _) = rooms();
    for text in [FIRST, SECOND] {
        say(&rooms, text);
        mock.answers(text, reply(REPLY, &[]));
        ended(&rooms);
    }
    say(&rooms, THIRD);
    until(&rooms, |state| state.writing == "m9z4q");
    rooms.edit(CHAT, 0, SECOND).unwrap();
    rooms.edit(CHAT, 2, "薄暗いじめじめした所").unwrap();
    mock.answers(THIRD, reply(REPLY, &[]));
    mock.answers(SECOND, reply(REPLY, &[]));
    mock.answers("薄暗いじめじめした所", reply(REPLY, &[]));
    ended(&rooms);
    assert_eq!(mock.sent().len(), 5);
}

#[test]
fn a_waiting_message_is_read_as_rewritten() {
    let (rooms, mock, _) = rooms();
    thinking(&rooms);
    follow(&rooms, SECOND);
    rooms.edit(CHAT, 1, THIRD).unwrap();
    mock.answers(FIRST, reply(REPLY, &[]));
    mock.answers(THIRD, reply(REPLY, &[]));
    ended(&rooms);
    assert!(!mock.sent()[1].contains(SECOND));
}

#[test]
fn reactions_are_told_when_the_screen_asks_for_an_answer() {
    let (rooms, mock, _) = rooms();
    say(&rooms, FIRST);
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    assert!(!rooms.answer_reactions(CHAT, "").unwrap());
    rooms.react(CHAT, 1, "🤔").unwrap();
    mock.answers("リアクションの知らせ", reply(REPLY, &[]));
    assert!(rooms.answer_reactions(CHAT, "").unwrap());
    assert_eq!(ended(&rooms).rows.len(), 3);
    assert!(mock.sent()[1].contains("🤔"));
    assert!(!rooms.answer_reactions(CHAT, "").unwrap());
}

#[test]
fn the_bot_reacts_to_the_message_it_read() {
    let (rooms, mock, _) = rooms();
    mock.answers(FIRST, reply("", &[(REACT, json!({"emoji": "👍"}))]));
    say(&rooms, FIRST);
    let state = ended(&rooms);
    assert_eq!(state.rows.len(), 1);
    assert_eq!(state.rows[0].bot_reactions, ["👍"]);
}

#[test]
fn a_deleted_chat_does_not_come_back_when_its_answer_ends() {
    let (rooms, _, store) = rooms();
    thinking(&rooms);
    rooms.delete_chat(CHAT).unwrap();
    assert!(rooms.running().is_empty());
    assert!(rooms.state(CHAT).is_err());
    assert_eq!(chats::load(&open(&store), CHAT).unwrap(), None);
    assert!(chats::index(&open(&store)).unwrap().chats.is_empty());
}

#[test]
fn the_states_are_written_as_the_api_defines_them() {
    let (rooms, mock, _) = rooms();
    let file = FilePart {
        name: "m2c7yd.png".into(),
        mime: "image/png".into(),
        kind: crate::files::Kind::Image,
        size: 7,
        hash: "k3vn8rtc".into(),
        path: "q7xk2mvp/m2c7yd.png".into(),
        data: None,
        text: None,
        note: None,
    };
    let with_file = Message {
        files: vec![file],
        ..message(FIRST)
    };
    mock.answers(FIRST, reply(REPLY, &[]));
    rooms.say(CHAT, BOT, with_file, None).unwrap();
    let state = serde_json::to_value(ended(&rooms)).unwrap();
    let file = json!({"name": "m2c7yd.png", "path": "q7xk2mvp/m2c7yd.png", "hash": "k3vn8rtc",
        "mime": "image/png", "kind": "image", "size": 7});
    assert_eq!(
        state["rows"][0],
        json!({"kind": "user", "at": 1, "text": FIRST, "id": 1, "files": [file]})
    );
    assert_eq!(
        state["rows"][1],
        json!({"kind": "bot", "at": 2, "text": REPLY})
    );
    assert_eq!(
        (&state["running"], &state["ask"]),
        (&json!(false), &Value::Null)
    );
    assert_eq!(
        json!([
            SentAs::Idle,
            WaitingAct::Now,
            WaitState::Unread,
            Decision::Always
        ]),
        json!(["idle", "now", "unread", "always"])
    );
}

#[test]
fn an_answer_is_halted_before_the_one_that_takes_its_place_begins() {
    let (rooms, mock, _) = rooms();
    thinking(&rooms);
    let id = follow(&rooms, SECOND);
    mock.answers(SECOND, reply(REPLY, &[]));
    mock.answers(THIRD, reply(REPLY, &[]));
    rooms.waiting(CHAT, id, WaitingAct::Now).unwrap();
    ended(&rooms);
    assert_eq!(mock.with(|world| world.began.clone()), [0, 1]);
}

#[test]
fn a_row_shown_by_a_tool_changes_in_place_and_ends_when_the_answer_is_stopped() {
    let (rooms, _, store) = rooms();
    let row = |state: &str| {
        json!({"k": "agents", "id": "w5t2hx8b", "jobs": [
            {"t": SECOND, "s": state, "d": null, "span": [1, null]},
        ]})
    };
    rooms.show_row(CHAT, "w5t2hx8b", row("waiting"));
    thinking(&rooms);
    rooms.show_row(CHAT, "w5t2hx8b", row("waiting"));
    rooms.show_row(CHAT, "w5t2hx8b", row("running"));
    assert_eq!(rooms.items(CHAT).unwrap()[1..], [row("running")]);
    rooms.stop(CHAT);
    ended(&rooms);
    let shown = rooms.items(CHAT).unwrap();
    let job = &shown[1]["jobs"][0];
    assert_eq!(
        (&job["s"], &job["d"]),
        (&json!("failed"), &json!("中止しました"))
    );
    assert!(job["span"][1].is_i64());
    assert_eq!(saved(&store, CHAT)["items"][1], shown[1]);
}

#[test]
fn a_look_brings_the_rows_again_only_after_they_changed() {
    let (rooms, mock, _) = rooms();
    say(&rooms, FIRST);
    until(&rooms, |state| state.writing == "m9z4q");
    let look = rooms.look(CHAT, None).unwrap();
    assert!(look.since.is_some());
    let scene = look.scene.unwrap();
    assert_eq!(scene.items[0]["t"], FIRST);
    let same = rooms.look(CHAT, Some(scene.drawn)).unwrap();
    assert_eq!((same.scene, same.writing.as_str()), (None, "m9z4q"));
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    let look = rooms.look(CHAT, Some(scene.drawn)).unwrap();
    assert_eq!((look.since, look.scene.unwrap().items.len()), (None, 2));
}

#[test]
fn a_look_names_the_parallel_chat_and_the_chat_it_came_from() {
    let (rooms, _, _) = rooms();
    thinking(&rooms);
    let id = follow(&rooms, SECOND);
    rooms.waiting(CHAT, id, WaitingAct::Parallel).unwrap();
    let scene = rooms.look(CHAT, None).unwrap().scene.unwrap();
    let waits = &scene.waits[0];
    assert_eq!((waits.said.id, waits.last), (id, 1));
    assert_eq!(waits.wait, Wait::Parallel { done: false });
    let own = &waits.branch.as_ref().unwrap().chat;
    assert_eq!(rooms.origin(own).as_deref(), Some(CHAT));
    assert_eq!(rooms.origin(CHAT), None);
}

#[test]
fn rows_the_screen_saved_beside_a_parallel_request_stay() {
    let (rooms, mock, store) = rooms();
    mock.with(|world| world.route = Some(Ok("NEW")));
    thinking(&rooms);
    let id = say(&rooms, SECOND).id.unwrap();
    waits(&rooms, id, WaitState::Parallel);
    mock.answers(FIRST, reply(REPLY, &[]));
    until(&rooms, |state| {
        state.rows.iter().any(|row| row.text == REPLY) && rooms.running().len() == 1
    });
    let mut chat = saved(&store, CHAT);
    let row = json!({"k": "notice", "t": THIRD});
    chat["items"].as_array_mut().unwrap().push(row.clone());
    chats::save(&mut open(&store), CHAT, &chat).unwrap();
    rooms.reread(CHAT).unwrap();
    assert_eq!(rooms.items(CHAT).unwrap().last(), Some(&row));
    mock.answers(SECOND, reply(REPLY, &[]));
    let state = until(&rooms, |state| {
        wait_of(state, id).unwrap().done == Some(true)
    });
    assert_eq!(state.rows.last().unwrap().text, THIRD);
}

#[test]
fn a_weak_handle_does_not_keep_the_rooms() {
    let (rooms, _, _) = rooms();
    let weak = rooms.weak();
    assert!(weak.get().is_some());
    drop(rooms);
    assert!(weak.get().is_none());
}

fn errand(may_pass: bool) -> Message {
    let errand = Errand {
        shown: Some("h3nq8w".into()),
        asked: None,
        title: "r5tz1c".into(),
        task: Some("t4hz9w".into()),
        may_pass,
        unlisted: false,
        hooked: false,
    };
    Message {
        errand: Some(errand),
        ..message(FIRST)
    }
}

#[test]
fn an_errand_shows_its_name_for_the_request_and_is_listed_only_when_it_ends() {
    let (rooms, mock, store) = rooms();
    rooms.say(CHAT, BOT, errand(false), None).unwrap();
    until(&rooms, |state| state.writing == "m9z4q");
    assert!(chats::load(&open(&store), CHAT).unwrap().is_none());
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    let items = saved(&store, CHAT)["items"].clone();
    assert_eq!(
        (&items[0]["k"], &items[0]["t"]),
        (&json!("notice"), &json!("h3nq8w"))
    );
    assert_eq!(items[1]["t"], REPLY);
    let index = chats::index(&open(&store)).unwrap();
    let row = &index.chats[0];
    assert_eq!(
        (row.title.as_str(), row.comment.as_deref()),
        ("r5tz1c", Some("t4hz9w"))
    );
}

#[test]
fn an_errand_passed_over_is_kept_only_when_it_was_asked_by_name() {
    for (may_pass, kept) in [(true, false), (false, true)] {
        let (rooms, mock, store) = rooms();
        mock.answers(FIRST, reply("NONE", &[]));
        rooms.say(CHAT, BOT, errand(may_pass), None).unwrap();
        until(&rooms, |state| !state.running);
        let found = chats::load(&open(&store), CHAT).unwrap();
        assert_eq!(found.is_some(), kept);
    }
}

#[test]
fn leaving_a_running_chat_halts_it_and_keeps_what_was_saved() {
    let (rooms, mock, store) = rooms();
    say(&rooms, FIRST);
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    let before = saved(&store, CHAT);
    rooms.say(CHAT, BOT, errand(false), None).unwrap();
    rooms.leave(CHAT);
    assert!(rooms.running().is_empty());
    assert_eq!(mock.with(|world| world.halted.clone()), [CHAT]);
    assert_eq!(saved(&store, CHAT), before);
    assert_eq!(rooms.state(CHAT).unwrap().rows.len(), 2);
}

#[test]
fn a_chat_asked_by_a_bot_is_told_by_whom_and_asks_on_the_chat_of_that_bot() {
    let (rooms, mock, _) = rooms();
    let own = "n6gx4d";
    say(&rooms, FIRST);
    let asked = AskedBy {
        name: "b7m2q".into(),
        note: "h3nq8w".into(),
        chat: Some(CHAT.into()),
    };
    let sent = Message {
        errand: Some(Errand {
            asked: Some(asked),
            title: "r5tz1c".into(),
            ..Errand::default()
        }),
        ..message(SECOND)
    };
    mock.answers(SECOND, reply("", &[("import_data", json!({}))]));
    rooms.say(own, BOT, sent, None).unwrap();
    let state = until(&rooms, |state| state.ask.is_some());
    let ask = state.ask.unwrap();
    assert_eq!(ask.text, format!("{BOT}-name: import_data"));
    let items = rooms.items(own).unwrap();
    assert_eq!(
        (&items[0]["t"], &items[0]["from"]),
        (&json!(SECOND), &json!("b7m2q"))
    );
    assert!(mock.sent().iter().any(|sent| sent.contains("h3nq8w")));
    rooms.decide(CHAT, ask.id, Decision::Deny).unwrap();
    until(&rooms, |state| state.ask.is_none());
}

#[test]
fn a_chat_asked_by_a_bot_goes_on_asking_on_the_chat_of_that_bot_while_it_runs() {
    let (rooms, mock, _) = rooms();
    let own = "n6gx4d";
    say(&rooms, FIRST);
    let asked = AskedBy {
        name: "b7m2q".into(),
        note: "h3nq8w".into(),
        chat: Some(CHAT.into()),
    };
    let sent = Message {
        errand: Some(Errand {
            asked: Some(asked),
            ..Errand::default()
        }),
        ..message(SECOND)
    };
    mock.answers(SECOND, reply(REPLY, &[]));
    rooms.say(own, BOT, sent, None).unwrap();
    until_in(&rooms, own, |state| !state.running);
    let delete = || reply("", &[("import_data", json!({}))]);
    mock.answers(SECOND, delete());
    rooms.say(own, BOT, message(SECOND), None).unwrap();
    let ask = until(&rooms, |state| state.ask.is_some()).ask.unwrap();
    assert_eq!(rooms.state(own).unwrap().ask, None);
    rooms.decide(CHAT, ask.id, Decision::Deny).unwrap();
    mock.answers(SECOND, reply(REPLY, &[]));
    until_in(&rooms, own, |state| !state.running);

    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    mock.answers(SECOND, delete());
    rooms.say(own, BOT, message(SECOND), None).unwrap();
    until_in(&rooms, own, |state| state.ask.is_some());
    assert_eq!(rooms.state(CHAT).unwrap().ask, None);
}

#[test]
fn a_hooked_request_runs_its_commands_without_asking_and_is_saved_while_it_works() {
    let (rooms, mock, store) = rooms();
    let sent = Message {
        errand: Some(Errand {
            asked: Some(AskedBy {
                name: "b7m2q".into(),
                ..AskedBy::default()
            }),
            title: "r5tz1c".into(),
            hooked: true,
            ..Errand::default()
        }),
        ..message(FIRST)
    };
    mock.with(|world| world.holds = true);
    let command = json!({"command": "h3nq8w"});
    mock.answers(FIRST, reply("", &[(tools::RUN_SHELL, command)]));
    rooms.say(CHAT, BOT, sent, None).unwrap();
    mock.until_a_tool_runs();
    assert_eq!(rooms.state(CHAT).unwrap().ask, None);
    let items = saved(&store, CHAT)["items"].clone();
    assert_eq!(
        (&items[0]["t"], &items[0]["from"]),
        (&json!(FIRST), &json!("b7m2q"))
    );
    assert_eq!(chats::index(&open(&store)).unwrap().chats[0].title, FIRST);
    mock.answers(FIRST, reply(REPLY, &[]));
    mock.with(|world| world.holds = false);
    ended(&rooms);
    assert_eq!(mock.with(|world| world.ran.len()), 1);
}

#[test]
fn an_unlisted_errand_tells_how_it_ended_and_leaves_no_chat() {
    let (rooms, mock, store) = rooms();
    let unlisted = || {
        let mut message = errand(false);
        message.errand.as_mut().unwrap().unlisted = true;
        message
    };
    rooms.say(CHAT, BOT, unlisted(), None).unwrap();
    mock.answers(FIRST, reply(REPLY, &[]));
    ended(&rooms);
    assert_eq!(mock.with(|world| world.ended.clone()), [Ok(())]);
    assert_eq!(rooms.items(CHAT).unwrap()[1]["t"], REPLY);
    assert!(chats::load(&open(&store), CHAT).unwrap().is_none());
    rooms.leave(CHAT);

    rooms.say(CHAT, BOT, unlisted(), None).unwrap();
    mock.fails(FIRST, "h3nq8w\nr5tz1c");
    ended(&rooms);
    let told = mock.with(|world| world.ended.pop()).unwrap();
    assert_eq!(told, Err("h3nq8w\nr5tz1c".to_owned()));
    assert!(chats::load(&open(&store), CHAT).unwrap().is_none());
}

#[test]
fn a_line_has_no_notice_about_what_a_model_lacks_unless_it_gives_one() {
    assert_eq!(Router(Ok("CONTINUE"), None).lack_notice(Lack::Tools), None);
}

#[test]
fn what_the_model_cannot_do_is_told_in_the_words_of_its_line() {
    let (rooms, mock, _) = rooms();
    mock.with(|world| {
        world.lacks = Some(Vec::new());
        world.offers = crate::tools::definitions();
    });
    mock.fails(FIRST, "k3v8 does not support tools");
    mock.answers(FIRST, reply(REPLY, &[]));
    say(&rooms, FIRST);
    ended(&rooms);
    let notice = json!({"k": "notice", "t": THIRD});
    assert!(rooms.items(CHAT).unwrap().contains(&notice));
}

#[test]
fn an_answer_tells_how_long_it_took() {
    let (rooms, mock, _) = rooms();
    mock.answers(FIRST, reply(REPLY, &[]));
    say(&rooms, FIRST);
    ended(&rooms);
    let elapsed = rooms.items(CHAT).unwrap()[1]["elapsed"].as_i64().unwrap();
    assert!(elapsed < 60_000);
}

#[test]
fn a_row_made_by_a_tool_is_added_to_the_chat() {
    let (rooms, mock, _) = rooms();
    let row = json!({"k": "notice", "t": THIRD, "run": {"id": "h3nq8w"}});
    mock.with(|world| world.made = vec![row.clone()]);
    mock.answers(FIRST, reply("", &[("list_tasks", json!({}))]));
    mock.answers(FIRST, reply(REPLY, &[]));
    say(&rooms, FIRST);
    ended(&rooms);
    assert!(rooms.items(CHAT).unwrap().contains(&row));
}

#[test]
fn an_answer_ends_once_no_agent_is_awaited() {
    let (rooms, mock, _) = rooms();
    mock.with(|world| world.awaits = true);
    mock.answers(FIRST, reply(REPLY, &[]));
    say(&rooms, FIRST);
    while open(&rooms.0.rooms)[CHAT].doing() != Bot::AwaitingAgents {
        std::thread::yield_now();
    }
    mock.with(|world| world.awaits = false);
    rooms.poke();
    assert_eq!(ended(&rooms).rows.len(), 2);
}

#[test]
fn a_question_is_answered_only_from_the_chat_that_shows_it() {
    let (rooms, mock, _) = rooms();
    let own = "n6gx4d";
    rooms.say(own, BOT, message(THIRD), None).unwrap();
    mock.answers(FIRST, reply("", &[("import_data", json!({}))]));
    say(&rooms, FIRST);
    let ask = until(&rooms, |state| state.ask.is_some()).ask.unwrap();
    assert!(rooms.decide(own, ask.id, Decision::Allow).is_err());
    rooms.stop(own);
    while open(&rooms.0.rooms)[own].run.is_some() || rooms.0.telling.load(Ordering::SeqCst) > 0 {
        std::thread::yield_now();
    }
    assert!(!rooms.working(&|_| false, &|_| 0));
    rooms.stop(CHAT);
    ended(&rooms);
}

#[test]
fn a_failed_answer_is_asked_again_without_another_message_of_the_user() {
    let (rooms, mock, _) = rooms();
    mock.fails(FIRST, "q7xk2mvp");
    say(&rooms, FIRST);
    ended(&rooms);
    mock.answers(FIRST, reply(REPLY, &[]));
    rooms.again(CHAT).unwrap();
    let state = ended(&rooms);
    assert_eq!(
        texts(&state),
        [
            ("user", FIRST),
            ("bot", "m9z4q"),
            ("error", "q7xk2mvp"),
            ("bot", REPLY)
        ]
    );
    assert!(mock
        .sent()
        .pop()
        .unwrap()
        .contains(crate::tools::AGAIN_NOTE.trim()));
    assert!(rooms.again(CHAT).is_err());
}

#[test]
fn a_question_about_progress_is_answered_while_the_work_goes_on() {
    let (rooms, mock, _) = rooms();
    mock.with(|world| world.route = Some(Ok(REPLY)));
    thinking(&rooms);
    say(&rooms, "今どんな感じ？");
    let state = until(&rooms, |state| texts(state).contains(&("bot", REPLY)));
    assert!(state.running);
    assert_eq!(wait_of(&state, 2), None);
    rooms.stop(CHAT);
    ended(&rooms);
}

#[test]
fn a_change_of_direction_interrupts_and_goes_on_with_the_new_message() {
    let (rooms, mock, _) = rooms();
    mock.with(|world| world.route = Some(Ok("REDIRECT")));
    thinking(&rooms);
    mock.answers(SECOND, reply(REPLY, &[]));
    say(&rooms, SECOND);
    until(&rooms, |state| texts(state).contains(&("bot", REPLY)));
    let state = ended(&rooms);
    assert!(state.rows.iter().all(|row| row.kind != "notice"));
    let sent = mock.sent();
    assert!(sent
        .last()
        .unwrap()
        .to_string()
        .contains(crate::route::REDIRECT_NOTE));
}

#[test]
fn an_interrupted_work_goes_on_counting_from_where_it_began() {
    let (rooms, _, _) = rooms();
    thinking(&rooms);
    let since = rooms.look(CHAT, None).unwrap().since;
    std::thread::sleep(Duration::from_millis(20));
    rooms.steer(CHAT, message(SECOND), true).unwrap();
    until(&rooms, |state| {
        texts(state).last() == Some(&("user", SECOND)) && state.writing == "m9z4q"
    });
    assert_eq!(rooms.look(CHAT, None).unwrap().since, since);
    rooms.stop(CHAT);
    ended(&rooms);
}

#[test]
fn the_same_failure_after_waiting_for_agents_is_shown_once() {
    let (rooms, mock, _store) = rooms();
    mock.with(|world| {
        world.silent = true;
        world.awaits = true;
        world.report = Some("w8k3n".into());
    });
    mock.fails(FIRST, "m3k9q");
    mock.fails("w8k3n", "m3k9q");
    say(&rooms, FIRST);
    let state = ended(&rooms);
    let errors = texts(&state)
        .into_iter()
        .filter(|(kind, _)| *kind == "error");
    assert_eq!(errors.count(), 1);
}

#[test]
fn a_message_sent_after_stopping_during_routing_is_answered_and_the_routed_one_waits_unread() {
    let (rooms, mock, _store) = rooms();
    mock.with(|world| world.slow_route = true);
    thinking(&rooms);
    let id = say(&rooms, SECOND).id.unwrap();
    rooms.stop(CHAT);
    let state = ended(&rooms);
    assert_eq!(wait_of(&state, id).unwrap().state, WaitState::Unread);
    mock.with(|world| world.slow_route = false);
    mock.answers(THIRD, reply(REPLY, &[]));
    say(&rooms, THIRD);
    let state = ended(&rooms);
    assert!(texts(&state).contains(&("bot", REPLY)));
}

#[test]
fn asking_again_and_failing_the_same_way_adds_a_row() {
    let (rooms, mock, _store) = rooms();
    mock.fails(FIRST, "m3k9q");
    mock.fails(FIRST, "m3k9q");
    say(&rooms, FIRST);
    ended(&rooms);
    rooms.again(CHAT).unwrap();
    let state = ended(&rooms);
    let errors = texts(&state)
        .into_iter()
        .filter(|(kind, _)| *kind == "error");
    assert_eq!(errors.count(), 2);
}

#[test]
fn a_rewritten_row_is_found_where_it_is_unless_its_words_moved() {
    let row = |text: &str| json!({"k": "user", "at": 4096, "t": text});
    let olds = [row(FIRST)];
    assert_eq!(seat_of(&[row(SECOND), row(FIRST)], &olds, 0), Some(1));
    assert_eq!(seat_of(&[row(SECOND)], &olds, 0), Some(0));
}

#[test]
fn the_list_of_chats_keeps_how_long_the_last_answer_took() {
    let (rooms, mock, store) = rooms();
    mock.answers(FIRST, reply(REPLY, &[]));
    say(&rooms, FIRST);
    ended(&rooms);
    let chat = saved(&store, CHAT);
    let elapsed = &chat["items"][1]["elapsed"];
    assert!(elapsed.is_i64());
    let index = chats::index(&open(&store)).unwrap();
    assert_eq!(index.chats[0].rest.get("elapsed"), Some(elapsed));
}

#[test]
fn a_follow_up_is_read_with_the_row_it_takes_after_the_tools() {
    let (rooms, mock, _) = rooms();
    mock.answers(FIRST, reply(REPLY, &[]));
    say(&rooms, FIRST);
    ended(&rooms);
    say(&rooms, SECOND);
    until(&rooms, |state| state.writing == "m9z4q");
    follow(&rooms, THIRD);
    mock.answers(SECOND, reply("", &[("list_tasks", json!({}))]));
    mock.answers(THIRD, reply(REPLY, &[]));
    ended(&rooms);
    let rows: Vec<Option<usize>> = mock.with(|world| {
        let read = world.read.iter().filter(|(_, text)| text == THIRD);
        read.map(|(row, _)| *row).collect()
    });
    assert_eq!(rows, [Some(4)]);
}
