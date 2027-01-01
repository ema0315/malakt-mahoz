use std::borrow::Cow;
use std::ops::Range;

use serde_json::Value;

use super::{memo, skills_of, starts_message, table, turn_tokens, POOL_TOOL, WORK_MARK};
use crate::toolbox::{self, DELEGATE, READ_TOOLS};
use crate::tools::{NOTE_HEAD, WORKSPACE_SKILLS_HEAD};
use crate::wire::{from_app, strip_thinking, ToolCall, Turn};

const KEPT_CHARS: usize = 200;

const SHORT_CHARS: usize = 600;

const WHOLE_TOKENS: u64 = 16_000;

const READ_TOKENS: u64 = 2_000;

const TEXT_CHARS: usize = 120;

pub(super) const DID_MARK: &str = "\n⟦did⟧\n";

const DID_HEAD: &str = "\n\n(From the app: what was done for the request before this message)\n";

const PLACE_CHARS: usize = 200;

const ARG_CHARS: usize = 60;

const REPORT_CHARS: usize = 600;

const WHOLE_ARGS: [&str; 5] = ["command", "dir", "path", "url", "repository"];

fn answered(turns: &[Turn], ix: usize) -> bool {
    turns[..ix]
        .iter()
        .rev()
        .find(|turn| !matches!(turn, Turn::Files(_)))
        .is_some_and(|turn| matches!(turn, Turn::Assistant { calls, .. } if calls.is_empty()))
}

pub(super) fn request_start(turns: &[Turn]) -> usize {
    (1..turns.len())
        .rev()
        .find(|&ix| {
            let asks = match &turns[ix] {
                Turn::User(text) => !from_app(text),
                Turn::Files(_) => true,
                _ => false,
            };
            asks && starts_message(turns, ix) && answered(turns, ix)
        })
        .unwrap_or(0)
}

fn passed(turns: &[Turn], start: usize, whole: u64) -> Vec<usize> {
    let latest = turns
        .iter()
        .rposition(|turn| matches!(turn, Turn::Assistant { .. }))
        .unwrap_or(0);
    let results: Vec<(usize, u64)> = (start..turns.len())
        .filter(|&ix| matches!(turns[ix], Turn::Tool { .. }))
        .map(|ix| (ix, turn_tokens(&turns[ix])))
        .collect();
    let total: u64 = results.iter().map(|(_, size)| size).sum();
    let cut = total.saturating_sub(whole) / whole * whole;
    let mut before = 0;
    results
        .into_iter()
        .take_while(|&(ix, size)| {
            let passed = before < cut && ix < latest;
            before += size;
            passed
        })
        .map(|(ix, _)| ix)
        .collect()
}

fn brief(ix: usize, turn: &Turn) -> Option<Turn> {
    let Turn::Tool {
        id,
        name,
        output,
        is_error,
    } = turn
    else {
        return None;
    };
    let count = output.chars().count();
    if count <= SHORT_CHARS || name == READ_TOOLS || !skills_of(turn).is_empty() {
        return None;
    }
    let head: String = output.chars().take(KEPT_CHARS).collect();
    Some(Turn::Tool {
        id: id.clone(),
        name: name.clone(),
        output: format!(
            "（使い終わった結果なので省きました。全部（{count} 文字）は {POOL_TOOL} の n{ix} で読めます）\n{head}"
        ),
        is_error: *is_error,
    })
}

pub(super) fn without_work_logs(turns: &[Turn]) -> Cow<'_, [Turn]> {
    let mut out = Cow::Borrowed(turns);
    for (ix, turn) in turns.iter().enumerate() {
        let Turn::Tool { name, output, .. } = turn else {
            continue;
        };
        let Some(at) = output.find(WORK_MARK).filter(|_| name == DELEGATE) else {
            continue;
        };
        let report = format!(
            "{}\n（ツールの結果は {POOL_TOOL} の n{ix} で読めます）",
            &output[..at]
        );
        if let Turn::Tool { output, .. } = &mut out.to_mut()[ix] {
            *output = report;
        }
    }
    out
}

pub(super) fn without_old_results(turns: &[Turn]) -> Cow<'_, [Turn]> {
    let start = request_start(turns);
    let mut out = Cow::Borrowed(turns);
    let passed = passed(turns, start, WHOLE_TOKENS)
        .into_iter()
        .filter(|&ix| !matches!(&turns[ix], Turn::Tool { name, .. } if name == POOL_TOOL));
    for ix in (0..start).chain(passed) {
        if let Some(shorter) = brief(ix, &turns[ix]) {
            out.to_mut()[ix] = shorter;
        }
    }
    if let Cow::Owned(changed) = &mut out {
        strip_thinking(&mut changed[..start]);
    }
    out
}

fn clipped(value: &Value) -> Value {
    match value {
        Value::String(text) if text.chars().count() > TEXT_CHARS => {
            let head: String = text.chars().take(TEXT_CHARS).collect();
            Value::String(format!("{head}…"))
        }
        Value::Array(list) => Value::Array(list.iter().map(clipped).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| *key != "assignee_ids" || !map.contains_key("assignees"))
                .map(|(key, value)| (key.clone(), clipped(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

fn gist(turn: &Turn) -> Option<Turn> {
    let Turn::Tool {
        id,
        name,
        output,
        is_error: false,
    } = turn
    else {
        return None;
    };
    if name == READ_TOOLS || !skills_of(turn).is_empty() {
        return None;
    }
    let at = output.find(['{', '['])?;
    let (head, body) = output.split_at(at);
    let value: Value = serde_json::from_str(body).ok()?;
    let cut = format!(
        "{head}{}\n(text cut at …; call again if you need all of it)",
        table::packed(&clipped(&value))
    );
    (cut.len() < output.len()).then(|| Turn::Tool {
        id: id.clone(),
        name: name.clone(),
        output: cut,
        is_error: false,
    })
}

pub fn without_read_text(turns: &[Turn]) -> Cow<'_, [Turn]> {
    let mut out = Cow::Borrowed(turns);
    for ix in passed(turns, 0, READ_TOKENS) {
        if let Some(shorter) = gist(&turns[ix]) {
            out.to_mut()[ix] = shorter;
        }
    }
    out
}

const KEPT_CALLS: [&str; 2] = ["react_to_message", "ask_choice"];

fn done_requests(turns: &[Turn]) -> Vec<Range<usize>> {
    let mut done = Vec::new();
    let mut from = 0;
    let current = request_start(turns);
    for ix in 1..=current {
        if ix < current && !matches!(turns[ix], Turn::User(_) | Turn::Files(_)) {
            continue;
        }
        let goes_on = matches!(&turns[ix], Turn::User(text) if from_app(text));
        if ix < current && (goes_on || !(starts_message(turns, ix) && answered(turns, ix))) {
            continue;
        }
        done.push(from..ix);
        from = ix;
    }
    done
}

pub fn without_done_tools(turns: &[Turn]) -> Vec<Turn> {
    let mut out: Vec<Turn> = Vec::with_capacity(turns.len());
    let mut from = 0;
    for request in done_requests(turns) {
        from = request.end;
        out.extend(said_only(&turns[request]));
    }
    out.extend_from_slice(&turns[from..]);
    without_guides(&mut out);
    out
}

fn replied(request: &[Turn]) -> bool {
    matches!(
        request.last(),
        Some(Turn::Assistant { text, calls, .. }) if calls.is_empty() && !text.trim().is_empty()
    )
}

fn stays(request: &[Turn], call: &ToolCall) -> bool {
    KEPT_CALLS.contains(&call.name.as_str())
        || request.iter().any(|result| {
            matches!(result, Turn::Tool { id, .. } if *id == call.id)
                && !skills_of(result).is_empty()
        })
}

fn short(text: &str, max: usize) -> String {
    let line = text.trim().replace('\n', "; ");
    match line.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line,
    }
}

fn done_line(call: &ToolCall, error: Option<&str>) -> String {
    let call = toolbox::unwrap(call);
    let state = if error.is_some() { "failed" } else { "ok" };
    let mut line = format!("- {state} {}", call.name);
    for (key, value) in call.args.as_object().into_iter().flatten() {
        let max = match WHOLE_ARGS.contains(&key.as_str()) {
            true => PLACE_CHARS,
            false => ARG_CHARS,
        };
        let value = value
            .as_str()
            .map_or_else(|| value.to_string(), str::to_owned);
        line.push_str(&format!(" {key}={}", short(&value, max)));
    }
    if let Some(error) = error {
        let first = error.lines().next().unwrap_or_default();
        line.push_str(&format!(" -> {}", short(first, ARG_CHARS)));
    }
    line
}

fn done_lines(request: &[Turn]) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for turn in request {
        let Turn::Assistant { calls, .. } = turn else {
            continue;
        };
        for call in calls {
            let name = call.name.as_str();
            if name == READ_TOOLS || name == POOL_TOOL || stays(request, call) {
                continue;
            }
            let result = request.iter().find_map(|turn| match turn {
                Turn::Tool {
                    id,
                    output,
                    is_error,
                    ..
                } if *id == call.id => Some((output.as_str(), *is_error)),
                _ => None,
            });
            let (output, is_error) = result.unwrap_or_default();
            if name != DELEGATE {
                lines.push(done_line(call, is_error.then_some(output)));
                continue;
            }
            let (report, log) = output.split_once(WORK_MARK).unwrap_or((output, ""));
            lines.extend(worked_lines(log));
            lines.push(format!("- report: {}", short(report, REPORT_CHARS)));
        }
    }
    lines.dedup();
    lines
}

pub(super) fn noted(turns: &[Turn]) -> Vec<Turn> {
    let mut out = turns.to_vec();
    for range in done_requests(turns) {
        let request = &turns[range.clone()];
        if !replied(request) {
            continue;
        }
        let mut lines: Vec<String> = request
            .iter()
            .filter_map(|turn| match turn {
                Turn::Tool { output, .. } => output.split_once(WORK_MARK),
                _ => None,
            })
            .flat_map(|(_, log)| worked_lines(log))
            .collect();
        lines.dedup();
        tell_done(&mut out[range.end..], &lines);
    }
    out
}

fn worked_lines(log: &str) -> impl Iterator<Item = String> + '_ {
    let worked = log.rsplit_once(DID_MARK).map_or("", |(_, did)| did);
    let worked = worked.lines().take_while(|line| line.starts_with("- "));
    worked.map(str::to_owned)
}

fn tell_done(later: &mut [Turn], lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    let asked = later.iter_mut().find_map(|turn| match turn {
        Turn::User(text) if !from_app(text) => Some(text),
        _ => None,
    });
    if let Some(text) = asked {
        text.push_str(DID_HEAD);
        text.push_str(&lines.join("\n"));
    }
}

pub(super) fn done_log(worked: &[Turn]) -> String {
    match done_lines(worked) {
        lines if lines.is_empty() => String::new(),
        lines => format!("{DID_MARK}{}", lines.join("\n")),
    }
}

pub(super) fn quiet(turns: &[Turn]) -> Vec<Turn> {
    let mut out = turns.to_vec();
    for range in done_requests(turns) {
        let request = &turns[range.clone()];
        if !replied(request) {
            continue;
        }
        let mut gone = Vec::new();
        for ix in range.clone() {
            match &mut out[ix] {
                Turn::Assistant { calls, raw, .. } => {
                    let before = calls.len();
                    calls.retain(|call| {
                        let kept = stays(request, call);
                        if !kept {
                            gone.push(call.id.clone());
                        }
                        kept
                    });
                    if calls.len() != before {
                        *raw = None;
                    }
                }
                Turn::Tool { id, .. } if gone.contains(id) => out[ix] = blank(),
                Turn::User(_) | Turn::Files(_) | Turn::Tool { .. } => {}
            }
        }
        tell_done(&mut out[range.end..], &done_lines(request));
    }
    out
}

fn blank() -> Turn {
    Turn::Assistant {
        text: String::new(),
        calls: Vec::new(),
        raw: None,
    }
}

pub(super) fn is_blank(turn: &Turn) -> bool {
    matches!(
        turn,
        Turn::Assistant { text, calls, raw: None }
            if calls.is_empty() && memo::without(text).trim().is_empty() && !text.contains(memo::OPEN)
    )
}

pub fn without_told_guides(turns: &mut [Turn], system: &str) {
    let every = ["terminal", "ask_bot", "create_artifact"];
    let guides = crate::tools::guides_for(&every);
    let told = guides
        .iter()
        .filter(|(_, guide)| system.contains(guide.as_str()));
    for (_, guide) in told {
        for turn in turns.iter_mut() {
            if let Turn::User(text) = turn {
                *text = text.replace(&format!("{guide}\n\n"), "");
            }
        }
    }
}

fn without_guides(turns: &mut [Turn]) {
    let every = ["terminal", "ask_bot", "create_artifact"];
    let guides = crate::tools::guides_for(&every);
    for turn in turns {
        let Turn::User(text) = turn else { continue };
        for (_, guide) in &guides {
            if text.contains(guide.as_str()) {
                *text = text.replace(&format!("\n\n{guide}"), "");
            }
        }
    }
}

fn said_only(request: &[Turn]) -> Vec<Turn> {
    if !replied(request) {
        return request.to_vec();
    }
    let mut dropped = Vec::new();
    let mut out: Vec<Turn> = Vec::new();
    for turn in request {
        match turn {
            Turn::Assistant { text, calls, .. } => {
                let (kept, gone): (Vec<_>, Vec<_>) =
                    calls.iter().cloned().partition(|call| stays(request, call));
                dropped.extend(gone.into_iter().map(|call| call.id));
                match out.last_mut() {
                    Some(Turn::Assistant {
                        text: before,
                        calls: earlier,
                        raw,
                    }) if earlier.is_empty() => {
                        *before = [before.as_str(), text.as_str()]
                            .into_iter()
                            .filter(|t| !t.trim().is_empty())
                            .collect::<Vec<_>>()
                            .join("\n\n");
                        *earlier = kept;
                        *raw = None;
                    }
                    _ if kept.is_empty() && text.trim().is_empty() => {}
                    _ if kept.len() == calls.len() => out.push(turn.clone()),
                    _ => out.push(Turn::Assistant {
                        text: text.clone(),
                        calls: kept,
                        raw: None,
                    }),
                }
            }
            Turn::Tool { id, .. } if dropped.contains(id) => {}
            other => out.push(other.clone()),
        }
    }
    out
}

fn blocks(note: &str) -> Vec<String> {
    let mut blocks: Vec<String> = Vec::new();
    for line in note.lines() {
        match blocks.last_mut() {
            Some(block) if line.starts_with(['-', ' ']) => {
                block.push('\n');
                block.push_str(line);
            }
            _ => blocks.push(line.to_owned()),
        }
    }
    blocks
}

pub(super) fn without_repeated_notes(turns: &mut [Turn]) {
    let did: Vec<Option<String>> = turns.iter_mut().map(detach).collect();
    repeated_notes(turns);
    for (turn, did) in turns.iter_mut().zip(did) {
        if let (Turn::User(text), Some(did)) = (turn, did) {
            text.push_str(&did);
        }
    }
}

fn detach(turn: &mut Turn) -> Option<String> {
    let Turn::User(text) = turn else { return None };
    let at = text.find(DID_HEAD)?;
    Some(text.split_off(at))
}

fn repeated_notes(turns: &mut [Turn]) {
    let mut before: Vec<String> = Vec::new();
    for turn in &mut *turns {
        let Turn::User(text) = turn else { continue };
        let Some(at) = text.rfind(NOTE_HEAD) else {
            continue;
        };
        let note = &text[at + NOTE_HEAD.len()..];
        let (repeating, rest) =
            note.split_at(note.find(WORKSPACE_SKILLS_HEAD).unwrap_or(note.len()));
        let now = blocks(repeating);
        let fresh: Vec<&str> = now
            .iter()
            .enumerate()
            .filter(|(n, block)| *n == 0 || !before.contains(block))
            .map(|(_, block)| block.as_str())
            .collect();
        if fresh.len() < now.len() {
            let mut kept = format!("{}{NOTE_HEAD}{}", &text[..at], fresh.join("\n"));
            if !rest.is_empty() {
                kept.push('\n');
                kept.push_str(rest);
            }
            *text = kept;
        }
        before = now;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::compact::{fit_from, read_pool};
    use crate::tools::SCREEN_LIST_HEAD;
    use crate::wire::ToolCall;
    use crate::wire::CONTINUE;

    fn said(text: &str, calls: &[&str]) -> Turn {
        Turn::Assistant {
            text: text.into(),
            calls: calls
                .iter()
                .map(|id| ToolCall {
                    id: (*id).into(),
                    name: "get_task".into(),
                    args: json!({}),
                })
                .collect(),
            raw: None,
        }
    }

    fn result(id: &str, output: &str) -> Turn {
        Turn::Tool {
            id: id.into(),
            name: "get_task".into(),
            output: output.into(),
            is_error: false,
        }
    }

    fn output(turn: &Turn) -> &str {
        match turn {
            Turn::Tool { output, .. } => output,
            _ => panic!("{turn:?}"),
        }
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn a_rule_already_in_the_instructions_is_not_sent_again() {
        let guide = crate::tools::guides_for(&["terminal"]).remove(0).1;
        let mut turns = [Turn::User(format!("{guide}\n\nq7xk2mvp"))];
        without_told_guides(&mut turns, "zr4n8wdc");
        assert_eq!(turns[0], Turn::User(format!("{guide}\n\nq7xk2mvp")));
        without_told_guides(&mut turns, &format!("zr4n8wdc\n\n{guide}"));
        assert_eq!(turns[0], Turn::User("q7xk2mvp".into()));
    }

    #[test]
    fn a_read_result_keeps_ids_and_numbers_and_loses_only_long_text() {
        let body = json!({"id": "q7xk2mvp", "number": 4096, "start": null, "assignees": ["zr4n8wdc"], "assignee_ids": ["zr4n8wdc"], "body": "吾".repeat(TEXT_CHARS + 1)});
        let long = format!("exit 0\n{body}{}", " ".repeat(8_000 * 4));
        let turns = [
            Turn::User("q7xk2mvp".into()),
            said("", &["c1"]),
            result("c1", &long),
            said("", &["c2"]),
            result("c2", &long),
        ];
        let sent = without_read_text(&turns);
        let kept = output(&sent[2])
            .strip_prefix("exit 0\n")
            .and_then(|kept| kept.lines().next())
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(kept).unwrap(),
            json!({"id": "q7xk2mvp", "number": 4096, "assignees": ["zr4n8wdc"],
                "body": format!("{}…", "吾".repeat(TEXT_CHARS))})
        );
        assert_eq!(sent[4], turns[4]);
    }

    #[test]
    fn an_answered_request_keeps_only_what_was_said() {
        let asked = |text: &str| Turn::User(text.into());
        let result = |id: &str| Turn::Tool {
            id: id.into(),
            name: "list_tasks".into(),
            output: "q7xk2mvp".into(),
            is_error: false,
        };
        let turns = vec![
            asked("zr4n8wdc"),
            said("h5tq9bsm", &["c1"]),
            result("c1"),
            said("y3fj6ukd", &[]),
            asked("w8cn3rya"),
            said("", &["c2"]),
            result("c2"),
        ];
        assert_eq!(
            without_done_tools(&turns),
            [
                asked("zr4n8wdc"),
                Turn::Assistant {
                    text: "h5tq9bsm\n\ny3fj6ukd".into(),
                    calls: Vec::new(),
                    raw: None,
                },
                asked("w8cn3rya"),
                said("", &["c2"]),
                result("c2"),
            ]
        );
        assert_eq!(without_done_tools(&turns[..3]), turns[..3]);
        let mut attached = turns[..4].to_vec();
        attached.extend([Turn::Files(Vec::new()), asked("w8cn3rya")]);
        assert_eq!(
            without_done_tools(&attached)[1..],
            [
                Turn::Assistant {
                    text: "h5tq9bsm\n\ny3fj6ukd".into(),
                    calls: Vec::new(),
                    raw: None,
                },
                Turn::Files(Vec::new()),
                asked("w8cn3rya"),
            ]
        );
        let wordless = [
            asked("zr4n8wdc"),
            said("", &["c3"]),
            result("c3"),
            said("", &[]),
            asked("w8cn3rya"),
        ];
        assert_eq!(without_done_tools(&wordless), wordless);
    }

    #[test]
    fn a_newer_task_list_of_the_screen_is_added_without_rewriting_the_older_one() {
        let asked = |rows: &str| {
            Turn::User(format!(
                "q7xk2mvp{NOTE_HEAD}k3vn8rtc\n{SCREEN_LIST_HEAD}（1 件）:\n- {rows}\ny9fz3wqd"
            ))
        };
        let turns = [asked("t6rc1vbn"), said("", &[]), asked("w2hd5qpe")];
        let sent = fit_from(&turns, u64::MAX, 0).unwrap();
        assert_eq!(sent[0], turns[0]);
        let Turn::User(new) = &sent[2] else {
            panic!("{sent:?}")
        };
        assert!(new.contains("w2hd5qpe"), "{new}");
    }

    #[test]
    fn a_result_is_sent_whole_until_the_request_that_used_it_is_answered() {
        let long = "吾輩は猫である。".repeat(100);
        let mut turns = vec![
            Turn::User("q7xk2mvp".into()),
            said("", &["c1"]),
            result("c1", &long),
        ];
        assert_eq!(fit_from(&turns, u64::MAX, 0), None);
        turns.push(said("名前はまだ無い。", &[]));
        turns.push(Turn::User(CONTINUE.into()));
        assert_eq!(fit_from(&turns, u64::MAX, 0), None);
        turns.push(said("名前はまだ無い。", &[]));
        turns.push(Turn::User("k3vn8rtc".into()));
        turns.push(said("", &["c2"]));
        turns.push(result("c2", &long));
        let sent = fit_from(&turns, u64::MAX, 0).unwrap();
        assert!(output(&sent[2]).contains("n2 "), "{}", output(&sent[2]));
        assert!(output(&sent[2]).chars().count() < SHORT_CHARS);
        assert_eq!(output(&sent[8]), long);
        let read = read_pool(&turns, "", &json!({"from": 2})).unwrap();
        assert!(read.contains(&long));
    }

    #[test]
    fn a_long_tool_loop_keeps_the_latest_results_whole_and_moves_its_cut_in_steps() {
        let long = "猫".repeat(4_000);
        let mut turns = vec![Turn::User("q7xk2mvp".into())];
        let mut cuts = Vec::new();
        for n in 0..16 {
            let id = format!("c{n}");
            turns.push(said("", &[id.as_str()]));
            turns.push(result(&id, &long));
            let sent = without_old_results(&turns);
            assert_eq!(output(sent.last().unwrap()), long);
            cuts.push(
                sent.iter()
                    .filter(|turn| matches!(turn, Turn::Tool { .. }) && output_len(turn) < 600)
                    .count(),
            );
        }
        assert_eq!(cuts[..7], [0; 7]);
        assert!(cuts[15] > 0 && cuts[15] < 14);
        assert!(cuts.windows(2).all(|two| two[0] <= two[1]));
        assert!(cuts.windows(2).filter(|two| two[0] != two[1]).count() <= 3);
    }

    fn output_len(turn: &Turn) -> usize {
        output(turn).chars().count()
    }

    #[test]
    fn a_note_repeats_only_what_changed_and_earlier_messages_stay_as_they_were_sent() {
        let note = |time: &str, shell: &str| {
            Turn::User(format!(
                "q7xk2mvp{NOTE_HEAD}今は {time} です。\n{shell}\n覚えたこと:\n- w2hd5qpe"
            ))
        };
        let turns = vec![note("y9fz3wqd", "h3nd8wzr"), note("t8vs1h9d", "h3nd8wzr")];
        let sent = fit_from(&turns, u64::MAX, 0).unwrap();
        assert_eq!(sent[0], turns[0]);
        assert_eq!(
            sent[1],
            Turn::User(format!("q7xk2mvp{NOTE_HEAD}今は t8vs1h9d です。"))
        );
        let mut longer = turns.clone();
        longer.push(note("j2f6pn9s", "e5z8ga4t"));
        let again = fit_from(&longer, u64::MAX, 0).unwrap();
        assert_eq!(again[..2], sent[..]);
        assert_eq!(
            again[2],
            Turn::User(format!("q7xk2mvp{NOTE_HEAD}今は j2f6pn9s です。\ne5z8ga4t"))
        );
    }

    #[test]
    fn what_was_read_from_the_pool_for_this_request_is_not_left_out_to_be_read_again() {
        let mut turns = vec![Turn::User("q7xk2mvp".into())];
        for at in 0..4 {
            turns.push(Turn::Assistant {
                text: String::new(),
                calls: Vec::new(),
                raw: None,
            });
            turns.push(Turn::Tool {
                id: format!("c{at}"),
                name: POOL_TOOL.into(),
                output: "吾輩は猫である。".repeat(2_000),
                is_error: false,
            });
        }
        assert_eq!(without_old_results(&turns), turns.as_slice());
    }

    fn asked(text: &str) -> Turn {
        Turn::User(text.into())
    }

    fn replied_with(text: &str) -> Turn {
        Turn::Assistant {
            text: text.into(),
            calls: Vec::new(),
            raw: None,
        }
    }

    fn ran(command: &str) -> [Turn; 3] {
        [
            Turn::Assistant {
                text: String::new(),
                calls: vec![ToolCall {
                    id: "q7xk".into(),
                    name: crate::tools::TERMINAL.into(),
                    args: json!({"command": command}),
                }],
                raw: None,
            },
            Turn::Tool {
                id: "q7xk".into(),
                name: crate::tools::TERMINAL.into(),
                output: "名前はまだ無い。".repeat(400),
                is_error: false,
            },
            replied_with("zr4n8wdc"),
        ]
    }

    #[test]
    fn an_agent_keeps_the_calls_of_done_requests_and_is_told_the_delegated_work() {
        let did = "- ok terminal command=mv8d3h --zk";
        let mut turns = vec![asked("吾輩は猫である。")];
        turns.extend([
            Turn::Assistant {
                text: String::new(),
                calls: vec![ToolCall {
                    id: "q7xk".into(),
                    name: DELEGATE.into(),
                    args: json!({}),
                }],
                raw: None,
            },
            Turn::Tool {
                id: "q7xk".into(),
                name: DELEGATE.into(),
                output: format!("k3vn8rtc{WORK_MARK}{DID_MARK}{did}"),
                is_error: false,
            },
            replied_with("zr4n8wdc"),
        ]);
        turns.push(asked("名前はまだ無い。"));
        let mut told = turns.clone();
        told[4] = asked(&format!("名前はまだ無い。{DID_HEAD}{did}"));
        assert_eq!(noted(&turns), told);
    }

    #[test]
    fn a_short_word_about_the_last_request_arrives_with_the_talk_and_what_was_done() {
        let mut turns = vec![asked("吾輩は猫である。")];
        turns.extend(ran("mv8d3h --zk"));
        turns.push(asked("名前はまだ無い。"));
        let sent = crate::compact::fit_talk(&turns, crate::compact::AIM_TOKENS, 0);
        let did = format!("{DID_HEAD}- ok terminal command=mv8d3h --zk");
        assert_eq!(
            sent,
            [
                asked("吾輩は猫である。"),
                replied_with("zr4n8wdc"),
                asked(&format!("名前はまだ無い。{did}")),
            ]
        );
    }

    #[test]
    fn what_was_sent_before_is_sent_again_unchanged() {
        let mut turns = vec![asked("吾輩は猫である。")];
        turns.extend(ran("mv8d3h"));
        turns.push(asked("名前はまだ無い。"));
        let before = crate::compact::fit_talk(&turns, crate::compact::AIM_TOKENS, 0);
        turns.push(replied_with("p2w9hc"));
        turns.push(asked("どこで生れたか"));
        let after = crate::compact::fit_talk(&turns, crate::compact::AIM_TOKENS, 0);
        assert_eq!(after[..before.len()], before[..]);
    }

    #[test]
    fn past_the_room_the_older_talk_is_cut_in_one_block_and_then_stays() {
        let mut turns = Vec::new();
        let mut heads = Vec::new();
        for n in 0..60 {
            turns.push(asked(&format!("x{n} {}", "猫".repeat(200))));
            turns.push(replied_with(&"名".repeat(500)));
            turns.push(asked("名前はまだ無い。"));
            let sent = crate::compact::fit_talk(&turns, 20_000, 0);
            turns.pop();
            heads.push(sent[0].clone());
        }
        heads.dedup();
        assert!((2..=5).contains(&heads.len()), "{}", heads.len());
        let Turn::User(head) = heads.last().unwrap() else {
            panic!("no head");
        };
        assert!(head.contains(&"猫".repeat(200)));
        assert!(!head.contains(&"名".repeat(121)));
    }
}
