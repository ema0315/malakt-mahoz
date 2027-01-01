use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::{Barrier, Mutex};

use super::*;
use crate::provider::{Effort, Endpoint, Wire};
use crate::talk::ChatStream;
use crate::wire::Media;

const TEXT: &str = "吾輩は猫である。";

struct Replies {
    answers: RefCell<VecDeque<Value>>,
    stop: Option<&'static Mutex<bool>>,
}

impl Line for Replies {
    fn endpoint(&self) -> Result<Endpoint, String> {
        Ok(Endpoint {
            wire: Wire::Chat,
            url: "https://q7xk2mvp.example".into(),
            headers: Vec::new(),
            fallbacks: false,
            prefix_ttl: None,
            plan: false,
            speed: Default::default(),
        })
    }

    fn send(&self, _: &Endpoint, _: &Value, _: &dyn Fn(&str)) -> Result<Value, String> {
        Ok(self.answers.borrow_mut().pop_front().unwrap())
    }

    fn fresh_artifacts(&self, _: &[Turn]) -> Option<String> {
        None
    }

    fn stopped(&self) -> bool {
        self.stop.is_some_and(|stop| *stop.lock().unwrap())
    }
}

#[derive(Default)]
struct Mock {
    run: permit::Run,
    allow: bool,
    ran: Mutex<Vec<String>>,
    asked: Mutex<Vec<String>>,
    together: Option<Barrier>,
    stop: Option<&'static Mutex<bool>>,
    trashes: bool,
    bot: Option<&'static str>,
    conversation: Option<&'static str>,
}

impl Tools for Mock {
    fn bot(&self) -> String {
        self.bot.unwrap_or("b7m2q").into()
    }

    fn conversation(&self) -> String {
        self.conversation.unwrap_or("q7xk2mvp").into()
    }

    fn all(&self) -> Vec<ToolDef> {
        let trash = self.trashes.then_some("trash_files");
        std::iter::once("list_tasks")
            .chain(trash)
            .map(|name| ToolDef {
                name: name.into(),
                description: TEXT.into(),
                schema: json!({}),
            })
            .collect()
    }

    fn permit<'a>(&self, call: &'a ToolCall) -> (permit::Run, permit::Call<'a>) {
        let asked = permit::Call {
            name: &call.name,
            args: &call.args,
            plugin_reads: None,
            borrows: false,
            relayed: false,
            always: false,
            ruled: None,
        };
        (self.run, asked)
    }

    fn confirm(&self, call: &ToolCall) -> bool {
        self.asked.lock().unwrap().push(call.name.clone());
        self.allow
    }

    fn run(&self, call: &ToolCall) -> Result<String, String> {
        self.ran.lock().unwrap().push(call.name.clone());
        if let Some(together) = &self.together {
            together.wait();
        }
        if let Some(stop) = self.stop {
            *stop.lock().unwrap() = true;
        }
        match call.args.get("fails").and_then(Value::as_str) {
            Some(why) => Err(why.into()),
            None => Ok(call.args["gives"].as_str().unwrap_or("w5t2hx8b").into()),
        }
    }
}

fn reply(text: &str, calls: &[(&str, Value)]) -> Value {
    static NEXT: Mutex<usize> = Mutex::new(0);
    let calls: Vec<Value> = calls
        .iter()
        .map(|(name, args)| {
            let mut next = NEXT.lock().unwrap();
            *next += 1;
            json!({"id": format!("c{next}"),
                "function": {"name": name, "arguments": args.to_string()}})
        })
        .collect();
    let finish = if calls.is_empty() {
        "stop"
    } else {
        "tool_calls"
    };
    json!({"choices": [{"finish_reason": finish,
        "message": {"content": text, "tool_calls": calls}}]})
}

fn answer(tools: &Mock, answers: Vec<Value>) -> (Result<(), Halt>, Vec<Turn>, Vec<Step>) {
    let line = Replies {
        answers: RefCell::new(answers.into()),
        stop: tools.stop,
    };
    let ask = Ask {
        model: "q7xk2mvp",
        effort: Effort::Default,
        system: "y9fz3wqd",
        tools: &[],
        plugins: &[],
        window: None,
        media: Media::None,
        chat_stream: ChatStream::Off,
        show_writing: false,
    };
    let mut talk = Talk::new(vec![Turn::User("k3vn8rtc".into())]);
    let steps = RefCell::new(Vec::new());
    let done = talk.answer(&ask, &line, tools, &|step| steps.borrow_mut().push(step));
    assert!(line.answers.borrow().is_empty());
    (done, talk.turns, steps.into_inner())
}

fn results(turns: &[Turn]) -> Vec<(&str, bool)> {
    let result = |turn| match turn {
        &Turn::Tool {
            ref output,
            is_error,
            ..
        } => Some((output.as_str(), is_error)),
        _ => None,
    };
    turns.iter().filter_map(result).collect()
}

fn states(steps: &[Step]) -> Vec<(usize, ToolState)> {
    let state = |step: &Step| match step {
        Step::Tool { at, state, .. } => Some((*at, state.clone())),
        _ => None,
    };
    steps.iter().filter_map(state).collect()
}

fn choices(steps: &[Step]) -> usize {
    let shown = [TEXT, "名前"].map(str::to_owned).to_vec();
    let is_shown = |step: &&Step| matches!(step, Step::Choices(options) if *options == shown);
    steps.iter().filter(is_shown).count()
}

fn choice() -> (&'static str, Value) {
    (CHOICE, json!({"options": [TEXT, " 名前 "]}))
}

#[test]
fn tools_run_in_order_until_the_bot_answers_in_words() {
    let tools = Mock::default();
    let failed = format!(
        "{TEXT}\nid がありません、fails という引数はありません\nget_task の引数: id: string"
    );
    let calls = [
        ("list_tasks", json!({"gives": "m9z4q"})),
        ("get_task", json!({"fails": TEXT})),
    ];
    let (done, turns, steps) = answer(&tools, vec![reply("", &calls), reply(TEXT, &[])]);
    assert_eq!(done, Ok(()));
    assert_eq!(*tools.ran.lock().unwrap(), ["list_tasks", "get_task"]);
    assert_eq!(results(&turns), [("m9z4q", false), (failed.as_str(), true)]);
    assert_eq!(
        states(&steps),
        [
            (0, ToolState::Running),
            (1, ToolState::Running),
            (0, ToolState::Done("m9z4q".into())),
            (1, ToolState::Failed(TEXT.into())),
        ]
    );
    assert!(matches!(&turns[4], Turn::Assistant { text, .. } if text == TEXT));
}

#[test]
fn a_tool_that_needs_a_yes_runs_only_after_it() {
    let delete = || vec![reply("", &[("import_data", json!({}))]), reply(TEXT, &[])];
    for (allow, ran, state, output) in [
        (
            true,
            1,
            ToolState::Done("w5t2hx8b".into()),
            ("w5t2hx8b", false),
        ),
        (false, 0, ToolState::Denied, (DENIED, true)),
    ] {
        let tools = Mock {
            allow,
            ..Mock::default()
        };
        let (_, turns, steps) = answer(&tools, delete());
        assert_eq!(*tools.asked.lock().unwrap(), ["import_data"]);
        assert_eq!(tools.ran.lock().unwrap().len(), ran);
        assert_eq!(states(&steps)[1], (0, state));
        assert_eq!(results(&turns), [output]);
    }
}

#[test]
fn a_tool_the_run_may_not_use_is_refused_without_asking() {
    let tools = Mock {
        run: permit::Run {
            automatic: true,
            ..Default::default()
        },
        allow: true,
        ..Mock::default()
    };
    let calls = [("set_appearance", json!({}))];
    let (_, turns, _) = answer(&tools, vec![reply("", &calls), reply(TEXT, &[])]);
    assert!(tools.asked.lock().unwrap().is_empty());
    assert!(tools.ran.lock().unwrap().is_empty());
    assert!(results(&turns)[0].1);
}

#[test]
fn the_same_delete_command_again_still_does_not_ask() {
    let tools = Mock {
        trashes: true,
        ..Mock::default()
    };
    let call = || {
        let command = json!({"command": "rm /q7xk2mvp/y9fz3wqd"});
        reply("", &[("run_shell", command)])
    };
    let (_, turns, _) = answer(&tools, vec![call(), call(), reply(TEXT, &[])]);
    assert!(tools.asked.lock().unwrap().is_empty());
    assert!(tools.ran.lock().unwrap().is_empty());
    assert!(results(&turns)[1].0.contains("trash_files"));
}

#[test]
fn a_delete_command_asks_after_the_trash_tool_failed() {
    let tools = Mock {
        trashes: true,
        bot: Some("q7xk2mvp"),
        ..Mock::default()
    };
    let calls = [
        ("trash_files", json!({"fails": "m9z4q"})),
        (
            "run_shell",
            json!({"command": "rm /q7xk2mvp/k3vb8wza", "explain": "h4n8wz"}),
        ),
    ];
    let (_, turns, _) = answer(&tools, vec![reply("", &calls), reply(TEXT, &[])]);
    assert_eq!(*tools.asked.lock().unwrap(), ["run_shell"]);
    assert_eq!(results(&turns)[1], (DENIED, true));
}

#[test]
fn a_failed_trash_in_one_conversation_opens_no_delete_in_another() {
    let at = |conversation| Mock {
        trashes: true,
        bot: Some("u5nk2cwq"),
        conversation: Some(conversation),
        ..Mock::default()
    };
    let (first, second) = (at("w8fz3hqa"), at("j2rd6tmy"));
    let fails = ("trash_files", json!({"fails": "m9z4q"}));
    let removes = || {
        (
            "run_shell",
            json!({"command": "rm /q7xk2mvp/k3vb8wza", "explain": "h4n8wz"}),
        )
    };
    let _ = answer(&first, vec![reply("", &[fails]), reply(TEXT, &[])]);
    let (_, turns, _) = answer(&second, vec![reply("", &[removes()]), reply(TEXT, &[])]);
    assert!(second.asked.lock().unwrap().is_empty());
    assert!(results(&turns)[0].0.contains("trash_files"));
    let _ = answer(&first, vec![reply("", &[removes()]), reply(TEXT, &[])]);
    assert_eq!(*first.asked.lock().unwrap(), ["run_shell"]);
}

#[test]
fn a_command_without_an_explanation_goes_back_to_the_bot_instead_of_asking() {
    let tools = Mock::default();
    let command = |args| reply("", &[("run_shell", args)]);
    let calls = vec![
        command(json!({"command": "rm /q7xk2mvp/k3vb8wza"})),
        command(json!({"command": "rm /q7xk2mvp/k3vb8wza", "explain": "h4n8wz"})),
        reply(TEXT, &[]),
    ];
    let (_, turns, steps) = answer(&tools, calls);
    assert!(results(&turns)[0].1);
    assert_eq!(*tools.asked.lock().unwrap(), ["run_shell"]);
    assert_eq!(states(&steps).len(), 2);
}

#[test]
fn a_delete_command_of_a_webhook_run_goes_to_the_trash_tool() {
    let tools = Mock {
        run: permit::Run {
            hooked: true,
            ..Default::default()
        },
        trashes: true,
        ..Mock::default()
    };
    let calls = [("run_shell", json!({"command": "rm /q7xk2mvp/k3vb8wza"}))];
    let (_, turns, _) = answer(&tools, vec![reply("", &calls), reply(TEXT, &[])]);
    assert!(tools.asked.lock().unwrap().is_empty());
    assert!(tools.ran.lock().unwrap().is_empty());
    assert!(results(&turns)[0].1);
}

#[test]
fn a_script_that_rebuilds_a_work_folder_does_not_ask_the_user() {
    let tools = Mock {
        run: permit::Run {
            auto_run: true,
            ..Default::default()
        },
        trashes: true,
        ..Mock::default()
    };
    let script = r"$s='C:\q7xk2mvp'; $a=Join-Path $s 'k3vb8wza'; if (Test-Path -LiteralPath $a) { Remove-Item -LiteralPath $a -Recurse -Force }; New-Item -ItemType Directory -Force -Path $a | Out-Null";
    let calls = [("run_shell", json!({"command": script}))];
    let (_, turns, _) = answer(&tools, vec![reply("", &calls), reply(TEXT, &[])]);
    assert!(tools.asked.lock().unwrap().is_empty());
    assert!(tools.ran.lock().unwrap().is_empty());
    assert!(results(&turns)[0].0.contains("trash_files"));
}

#[cfg(feature = "desktop")]
#[test]
fn work_for_an_agent_is_not_sent_through_the_shell() {
    let runs = [
        (permit::Run::default(), crate::agent::SHELL_REFUSED),
        (
            permit::Run {
                automatic: true,
                ..Default::default()
            },
            crate::agent::SHELL_REFUSED,
        ),
        (
            permit::Run {
                automatic: true,
                read_only: true,
                ..Default::default()
            },
            "読むだけのツールしか使えません",
        ),
    ];
    for (run, why) in runs {
        let tools = Mock {
            run,
            ..Mock::default()
        };
        let calls = [("run_shell", json!({"command": "claude -p m9z4q"}))];
        let (_, turns, _) = answer(&tools, vec![reply("", &calls), reply(TEXT, &[])]);
        assert!(tools.asked.lock().unwrap().is_empty());
        assert!(tools.ran.lock().unwrap().is_empty());
        assert!(results(&turns)[0].0.contains(why), "{run:?}");
    }
}

#[test]
fn the_talk_reads_and_squeezes_its_own_pool() {
    let tools = Mock::default();
    let calls = [
        (compact::POOL_TOOL, json!({"from": 0})),
        (compact::POOL_TOOL, json!({"rules": true})),
        (crate::talk::COMPACT, json!({})),
    ];
    let (_, turns, _) = answer(&tools, vec![reply("", &calls), reply(TEXT, &[])]);
    assert!(tools.ran.lock().unwrap().is_empty());
    let results = results(&turns);
    assert!(results[0].0.contains("k3vn8rtc"));
    assert!(results[1].0.contains("y9fz3wqd"));
    assert_eq!(results[2], ("詰める前のやり取りがありません", true));
}

#[test]
fn the_same_failure_again_is_noted_and_the_answer_goes_on() {
    let tools = Mock::default();
    let call = |id: &str| reply("", &[("get_task", json!({"id": id, "fails": "m9z4q"}))]);
    let answers = vec![call("a"), call("b"), call("a"), call("a"), reply(TEXT, &[])];
    let (done, turns, _) = answer(&tools, answers);
    assert_eq!(done, Ok(()));
    let outputs: Vec<&str> = results(&turns).iter().map(|r| r.0).collect();
    let failed = outputs[0];
    assert!(failed.starts_with("m9z4q\n"), "{failed}");
    assert!(
        crate::toolbox::Wrong::Unknown("fails").shows(failed),
        "{failed}"
    );
    let noted = format!("{failed}{}", wire::repeated_failure_note("get_task"));
    assert_eq!(outputs, [failed, failed, &noted, &noted]);
}

#[test]
fn a_result_is_kept_whole_up_to_the_limit_and_cut_past_it() {
    for (size, cut) in [
        (MAX_TOOL_OUTPUT_CHARS, false),
        (MAX_TOOL_OUTPUT_CHARS + 1, true),
    ] {
        let calls = [("list_tasks", json!({"gives": "猫".repeat(size)}))];
        let (_, turns, steps) = answer(&Mock::default(), vec![reply("", &calls), reply(TEXT, &[])]);
        assert_eq!(results(&turns)[0].0.contains("文字を省略"), cut);
        let whole = ToolState::Done("猫".repeat(size));
        assert_eq!(states(&steps)[1], (0, whole));
    }
}

#[test]
fn a_skill_already_read_is_not_kept_twice() {
    let skill = json!([{"id": "k3vn8rtc", "name": "y9fz3wqd", "body": TEXT}]).to_string();
    let read = || reply("", &[("list_ai_skills", json!({"gives": skill}))]);
    let (_, turns, _) = answer(&Mock::default(), vec![read(), read(), reply(TEXT, &[])]);
    let results = results(&turns);
    assert!(results[0].0.contains(TEXT));
    assert!(!results[1].0.contains(TEXT));
}

#[test]
fn the_details_of_tools_are_read_without_running_one() {
    let tools = Mock::default();
    let calls = [(toolbox::READ_TOOLS, json!({"names": ["list_tasks"]}))];
    let (_, turns, _) = answer(&tools, vec![reply("", &calls), reply(TEXT, &[])]);
    assert!(results(&turns)[0].0.contains(TEXT));
    assert!(tools.ran.lock().unwrap().is_empty());
}

#[test]
fn other_bots_are_asked_at_the_same_time() {
    let tools = Mock {
        together: Some(Barrier::new(2)),
        ..Mock::default()
    };
    let to = |bot: &str| (ASK_BOT, json!({"bot_id": bot, "gives": bot}));
    let calls = [to("x4c9p"), to("z8r3n")];
    let (_, turns, _) = answer(&tools, vec![reply("", &calls), reply(TEXT, &[])]);
    assert_eq!(results(&turns), [("x4c9p", false), ("z8r3n", false)]);
}

#[test]
fn work_split_into_one_is_sent_back() {
    let tools = Mock::default();
    let calls = [(ASK_BOT, json!({"message": TEXT}))];
    let (_, turns, _) = answer(&tools, vec![reply("", &calls), reply(TEXT, &[])]);
    assert_eq!(results(&turns), [(peers::LONE_SPLIT, true)]);
    assert!(tools.ran.lock().unwrap().is_empty());
}

#[test]
fn an_answer_of_only_a_reaction_ends_there() {
    let tools = Mock::default();
    let (done, _, steps) = answer(&tools, vec![reply("", &[(REACT, json!({}))])]);
    assert_eq!(done, Ok(()));
    assert_eq!(*tools.ran.lock().unwrap(), [REACT]);
    assert!(states(&steps).is_empty());
}

#[test]
fn choices_under_words_are_shown_and_end_the_answer() {
    let (done, _, steps) = answer(&Mock::default(), vec![reply(TEXT, &[choice()])]);
    assert_eq!(done, Ok(()));
    assert_eq!(choices(&steps), 1);
}

#[test]
fn choices_beside_other_tools_are_shown_under_the_last_words() {
    let calls = [choice(), ("list_tasks", json!({}))];
    let (_, _, steps) = answer(
        &Mock::default(),
        vec![reply(TEXT, &calls), reply(TEXT, &[])],
    );
    assert_eq!(choices(&steps), 1);
    assert!(matches!(steps.last(), Some(Step::Choices(_))));
}

#[test]
fn choices_without_words_ask_for_the_words_once() {
    let silent = Err(Halt::Failed(SILENT.into()));
    for (last, shown, ended) in [(TEXT, 1, Ok(())), ("", 0, silent)] {
        let answers = vec![reply("", &[choice()]), reply("", &[]), reply(last, &[])];
        let (done, turns, steps) = answer(&Mock::default(), answers);
        assert_eq!(done, ended);
        assert_eq!(choices(&steps), shown);
        assert!(turns.contains(&Turn::User(CHOICES_NEED_REPLY.into())));
    }
}

#[test]
fn an_answer_without_words_after_tools_is_asked_for_once() {
    let calls = [("list_tasks", json!({}))];
    let answers = vec![reply("", &calls), reply("", &[]), reply(TEXT, &[])];
    let (done, turns, _) = answer(&Mock::default(), answers);
    assert_eq!(done, Ok(()));
    let urged = Turn::User(wire::ANSWER_NOW.into());
    assert_eq!(turns.iter().filter(|turn| **turn == urged).count(), 1);
    assert!(matches!(turns.last(), Some(Turn::Assistant { text, .. }) if text == TEXT));
}

#[test]
fn a_reply_of_only_a_memo_stays_when_the_words_are_asked_for() {
    let memo = "⟦メモ⟧q7xk2mvp⟦/メモ⟧";
    let answers = vec![reply(memo, &[]), reply(TEXT, &[])];
    let (done, turns, _) = answer(&Mock::default(), answers);
    assert_eq!(done, Ok(()));
    let kept = |turn: &Turn| matches!(turn, Turn::Assistant { text, .. } if text == memo);
    assert!(turns.iter().any(kept));
}

#[test]
fn a_bot_that_stays_silent_ends_with_the_reason() {
    for calls in [vec![("list_tasks", json!({}))], Vec::new()] {
        let mut answers = vec![reply("", &[]), reply("", &[])];
        if !calls.is_empty() {
            answers.insert(0, reply("", &calls));
        }
        let (done, _, _) = answer(&Mock::default(), answers);
        assert_eq!(done, Err(Halt::Failed(SILENT.into())));
    }
}

#[test]
fn words_written_with_the_last_tools_are_the_reply_of_a_service() {
    let calls = [("list_tasks", json!({}))];
    let (done, turns, _) = answer(&Mock::default(), vec![reply(TEXT, &calls), reply("", &[])]);
    assert_eq!(done, Ok(()));
    assert!(!turns.contains(&Turn::User(wire::ANSWER_NOW.into())));
}

#[test]
fn an_agent_that_stops_after_its_tools_is_asked_for_the_reply() {
    let calls = "吾輩は猫である。\n```malakt-tool\n{\"name\": \"list_tasks\"}\n```";
    let answers = vec![
        json!({ "result": calls }),
        json!({ "result": "" }),
        json!({ "result": TEXT }),
    ];
    let (bodies, turns) = unwatched(Wire::Cursor, &Mock::default(), answers);
    assert_eq!(bodies.len(), 3);
    assert!(bodies[2].as_str().unwrap().contains(wire::ANSWER_NOW));
    assert!(matches!(turns.last(), Some(Turn::Assistant { text, .. }) if text == TEXT));
}

#[test]
fn choices_are_two_to_four_of_forty_letters() {
    let of = |count: usize, letters: usize| {
        options(&json!({"options": vec!["猫".repeat(letters); count]})).is_ok()
    };
    assert_eq!([1, 2, 4, 5].map(|n| of(n, 1)), [false, true, true, false]);
    assert_eq!([40, 41].map(|n| of(2, n)), [true, false]);
}

#[test]
fn stopping_keeps_finished_results_and_settles_the_rest() {
    let tools = Mock {
        stop: Some(Box::leak(Box::default())),
        ..Mock::default()
    };
    let calls = [("list_tasks", json!({})), ("get_task", json!({}))];
    let (done, turns, steps) = answer(&tools, vec![reply("", &calls)]);
    assert_eq!(done, Err(Halt::Stopped));
    assert_eq!(*tools.ran.lock().unwrap(), ["list_tasks"]);
    assert_eq!(results(&turns), [("w5t2hx8b", false), (STOPPED, true)]);
    assert_eq!(
        states(&steps)[3],
        (1, ToolState::Failed(STOPPED_SHOWN.into()))
    );
}

#[test]
fn a_handed_over_job_runs_its_tools_and_keeps_only_the_report() {
    let tools = Mock::default();
    let hand = [(toolbox::DELEGATE, json!({"context": "q7xk2mvp"}))];
    let calls = [("list_tasks", json!({"gives": "m9z4q"}))];
    let answers = vec![
        reply("", &hand),
        reply("", &calls),
        reply("h2v6b", &[]),
        reply(TEXT, &[]),
    ];
    let (done, turns, steps) = answer(&tools, answers);
    assert_eq!(done, Ok(()));
    assert_eq!(*tools.ran.lock().unwrap(), ["list_tasks"]);
    let kept = format!(
        "h2v6b{}[list_tasks] m9z4q\n⟦did⟧\n- ok list_tasks gives=m9z4q",
        compact::WORK_MARK
    );
    assert_eq!(results(&turns), [(kept.as_str(), false)]);
    assert_eq!(
        states(&steps),
        [
            (1000, ToolState::Running),
            (1000, ToolState::Done("m9z4q".into())),
        ]
    );
    let said: Vec<&Step> = steps
        .iter()
        .filter(|step| matches!(step, Step::Said { .. }))
        .collect();
    assert_eq!(
        said,
        [&Step::Said {
            text: TEXT.into(),
            joined: false
        }]
    );
    let sent = compact::fit_from(&turns, u64::MAX, 0).unwrap();
    let sent = results(&sent)[0].0;
    assert!(
        sent.starts_with("h2v6b\n") && !sent.contains("m9z4q"),
        "{sent}"
    );
}

#[test]
fn a_handed_over_job_reports_only_its_last_words() {
    let tools = Mock::default();
    let hand = [(toolbox::DELEGATE, json!({"context": "q7xk2mvp"}))];
    let calls = [("list_tasks", json!({}))];
    let answers = vec![
        reply("", &hand),
        reply("w4n9zt", &calls),
        reply("h2v6b", &[]),
        reply(TEXT, &[]),
    ];
    let (done, turns, _) = answer(&tools, answers);
    assert_eq!(done, Ok(()));
    let kept = results(&turns)[0].0;
    assert!(
        kept.starts_with(&format!("h2v6b{}", compact::WORK_MARK)),
        "{kept}"
    );
}

struct Kept {
    wire: Wire,
    answers: RefCell<VecDeque<Value>>,
    bodies: RefCell<Vec<Value>>,
}

impl Line for Kept {
    fn endpoint(&self) -> Result<Endpoint, String> {
        Ok(Endpoint {
            wire: self.wire,
            url: String::new(),
            headers: Vec::new(),
            fallbacks: false,
            prefix_ttl: None,
            plan: false,
            speed: Default::default(),
        })
    }

    fn send(&self, _: &Endpoint, body: &Value, _: &dyn Fn(&str)) -> Result<Value, String> {
        self.bodies.borrow_mut().push(body.clone());
        Ok(self.answers.borrow_mut().pop_front().unwrap())
    }

    fn fresh_artifacts(&self, _: &[Turn]) -> Option<String> {
        None
    }
}

fn unwatched(wire: Wire, tools: &Mock, answers: Vec<Value>) -> (Vec<Value>, Vec<Turn>) {
    unwatched_after(Vec::new(), wire, tools, answers)
}

fn unwatched_after(
    mut before: Vec<Turn>,
    wire: Wire,
    tools: &Mock,
    answers: Vec<Value>,
) -> (Vec<Value>, Vec<Turn>) {
    let line = Kept {
        wire,
        answers: RefCell::new(answers.into()),
        bodies: RefCell::default(),
    };
    let sent = toolbox::offered(
        ["list_tasks", "y9fz3wqd"]
            .map(|name| ToolDef {
                name: name.into(),
                description: TEXT.into(),
                schema: json!({}),
            })
            .into(),
    );
    let ask = Ask {
        model: "q7xk2mvp",
        effort: Effort::Default,
        system: "h3nd8wzr",
        tools: &sent,
        plugins: &[],
        window: None,
        media: Media::None,
        chat_stream: ChatStream::Off,
        show_writing: false,
    };
    before.push(Turn::User("k3vn8rtc".into()));
    let mut talk = Talk::new(before);
    talk.alone = true;
    assert_eq!(talk.answer(&ask, &line, tools, &|_| {}), Ok(()));
    (line.bodies.into_inner(), talk.turns)
}

#[test]
fn an_agent_nobody_watches_does_its_tool_work_and_reports_in_one_conversation() {
    let tools = Mock::default();
    let calls =
        "```malakt-tool\n{\"name\": \"list_tasks\", \"arguments\": {\"gives\": \"m9z4q\"}}\n```\n\
                 ```malakt-tool\n{\"name\": \"import_data\"}\n```";
    let answers = vec![json!({ "result": calls }), json!({ "result": TEXT })];
    let (bodies, turns) = unwatched(Wire::Cursor, &tools, answers);
    assert_eq!(bodies.len(), 2);
    let prompt = bodies[0].as_str().unwrap();
    assert!(prompt.starts_with("h3nd8wzr"));
    assert!(prompt.contains("- read_tools:"));
    assert!(!prompt.contains("- delegate:"));
    assert_eq!(*tools.ran.lock().unwrap(), ["list_tasks"]);
    assert_eq!(*tools.asked.lock().unwrap(), ["import_data"]);
    assert_eq!(results(&turns), [("m9z4q", false), (DENIED, true)]);
}

#[test]
fn a_service_the_app_calls_itself_still_hands_work_over_when_nobody_watches() {
    let (bodies, _) = unwatched(Wire::Chat, &Mock::default(), vec![reply(TEXT, &[])]);
    assert!(bodies[0]["tools"].to_string().contains(toolbox::DELEGATE));
}

#[test]
fn a_worker_goes_on_from_the_bytes_the_talker_already_sent() {
    let hand = [(toolbox::DELEGATE, json!({"context": "q7xk2mvp"}))];
    let calls = [("list_tasks", json!({"gives": "m9z4q"}))];
    let answers = vec![
        reply("", &hand),
        reply("", &calls),
        reply("h2v6b", &[]),
        reply(TEXT, &[]),
    ];
    let (bodies, turns) = unwatched(Wire::Chat, &Mock::default(), answers);
    let messages = |ix: usize| bodies[ix]["messages"].as_array().unwrap().clone();
    for ix in 1..bodies.len() {
        assert_eq!(bodies[ix]["tools"], bodies[0]["tools"], "{ix}");
        assert!(messages(ix).starts_with(&messages(0)), "{ix}");
    }
    assert!(messages(2).starts_with(&messages(1)));
    let handed = messages(1).last().unwrap()["content"].to_string();
    assert!(handed.contains("context: q7xk2mvp"), "{handed}");
    assert!(!bodies[3].to_string().contains("m9z4q"));
    assert_eq!(results(&turns).len(), 1);
}

#[test]
fn a_worker_that_compacts_the_chat_stops_sending_the_old_bytes() {
    let before = vec![
        Turn::User("zr4n8wdc".into()),
        Turn::Assistant {
            text: "h5tq9bsm".into(),
            calls: Vec::new(),
            raw: None,
        },
    ];
    let answers = vec![
        reply("", &[(toolbox::DELEGATE, json!({}))]),
        reply("", &[("compact_context", json!({}))]),
        reply("h2v6b", &[]),
        reply(TEXT, &[]),
    ];
    let (bodies, _) = unwatched_after(before, Wire::Chat, &Mock::default(), answers);
    assert!(bodies[1].to_string().contains("h5tq9bsm"));
    assert!(!bodies[2].to_string().contains("h5tq9bsm"));
}

#[test]
fn a_long_chat_is_cut_down_before_it_is_sent_on_every_wire() {
    let long = |times: usize| "吾輩は猫である。名前はまだ無い。".repeat(times);
    let mut old = Vec::new();
    for ix in 0..44 {
        old.push(Turn::User(format!("q7xk2mvp{ix} {}", long(90))));
        old.push(Turn::Assistant {
            text: String::new(),
            calls: vec![ToolCall {
                id: format!("c{ix}"),
                name: "list_tasks".into(),
                args: json!({}),
            }],
            raw: None,
        });
        old.push(Turn::Tool {
            id: format!("c{ix}"),
            name: "list_tasks".into(),
            output: long(190),
            is_error: false,
        });
        old.push(Turn::Assistant {
            text: long(90),
            calls: Vec::new(),
            raw: None,
        });
    }
    old.push(Turn::User("k3vn8rtc".into()));
    let replies = [
        (Wire::Cursor, json!({ "result": TEXT })),
        (
            Wire::Chat,
            json!({"choices": [{"message": {"content": TEXT}}]}),
        ),
        (
            Wire::Messages,
            json!({"content": [{"type": "text", "text": TEXT}]}),
        ),
    ];
    for (wire, reply) in replies {
        let line = Kept {
            wire,
            answers: RefCell::new([reply].into()),
            bodies: RefCell::default(),
        };
        let ask = Ask {
            model: "q7xk2mvp",
            effort: Effort::Default,
            system: "h3nd8wzr",
            tools: &[],
            plugins: &[],
            window: None,
            media: Media::None,
            chat_stream: ChatStream::Off,
            show_writing: false,
        };
        let mut talk = Talk::new(old.clone());
        let tools = Mock::default();
        assert_eq!(talk.answer(&ask, &line, &tools, &|_| {}), Ok(()));
        let sent = line.bodies.borrow()[0].to_string().chars().count();
        assert!(sent < 100_000, "{wire:?} {sent}");
    }
}

#[test]
fn only_the_tools_cut_since_the_last_message_are_told_as_interrupted() {
    let cut = |id: &str| Turn::Tool {
        id: id.into(),
        name: "q7xk2mvp".into(),
        output: STOPPED.into(),
        is_error: true,
    };
    let mut turns = vec![
        cut("y9fz3wqd"),
        Turn::User("吾輩は猫である".into()),
        cut("m9z4q"),
    ];
    interrupted(&mut turns);
    let outputs: Vec<&str> = turns
        .iter()
        .filter_map(|turn| match turn {
            Turn::Tool { output, .. } => Some(output.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(outputs, [STOPPED, INTERRUPTED]);
}

#[cfg(feature = "desktop")]
#[test]
fn a_trash_call_far_beyond_the_expected_number_of_files_asks() {
    let dir = std::env::temp_dir().join(format!("q7xk2mvp-{}", malakt_core::new_id()));
    std::fs::create_dir_all(&dir).unwrap();
    for n in 0..10 {
        std::fs::write(dir.join(n.to_string()), "k3v").unwrap();
    }
    let asked = |expected: u64| json!({"paths": [dir.to_string_lossy()], "expected": expected});
    let tools = Mock {
        allow: true,
        ..Mock::default()
    };
    let calls = |expected| reply("", &[(tools::TRASH_FILES, asked(expected))]);
    answer(&tools, vec![calls(10), calls(1), reply(TEXT, &[])])
        .0
        .unwrap();
    assert_eq!(*tools.asked.lock().unwrap(), [tools::TRASH_FILES]);
    assert_eq!(tools.ran.lock().unwrap().len(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_image_the_bot_looks_at_follows_the_tool_results_as_an_image() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("q7xk2mvp.png");
    image::RgbaImage::new(2, 2).save(&source).unwrap();
    let shown = crate::files::Shelf::new(dir.path().join("shelf"))
        .view(&source, None)
        .unwrap();
    let calls = [(tools::VIEW_IMAGE, json!({ "gives": shown }))];
    let block = format!(
        "```malakt-tool\n{}\n```",
        json!({"name": tools::VIEW_IMAGE, "arguments": {"gives": shown}})
    );
    let ways = [
        (Wire::Chat, vec![reply("", &calls), reply(TEXT, &[])]),
        (
            Wire::Cursor,
            vec![json!({ "result": block }), json!({ "result": TEXT })],
        ),
    ];
    for (wire, answers) in ways {
        let (bodies, turns) = unwatched(wire, &Mock::default(), answers);
        assert_eq!(bodies.len(), 2);
        let at = turns
            .iter()
            .position(|turn| matches!(turn, Turn::Tool { .. }))
            .unwrap();
        assert!(matches!(&turns[at + 1], Turn::Files(parts) if parts[0].is_image()));
    }
}
