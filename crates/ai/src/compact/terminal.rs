use std::borrow::Cow;
use std::collections::HashMap;

use serde_json::{json, Value};

use crate::tools::TERMINAL;
use crate::wire::Turn;
use crate::MAX_TOOL_OUTPUT_CHARS;

pub fn clip_terminal_output(output: String) -> String {
    if output.chars().count() <= MAX_TOOL_OUTPUT_CHARS {
        return output;
    }
    if let Ok(mut report) = serde_json::from_str::<Value>(&output) {
        if let Some(Value::String(text)) = report.get_mut("screen").map(Value::take) {
            report["truncated"] = json!(true);
            report["screen"] = json!("");
            if let Some(mut room) =
                MAX_TOOL_OUTPUT_CHARS.checked_sub(report.to_string().chars().count())
            {
                let mut start = text.len();
                for (ix, c) in text.char_indices().rev() {
                    let cost = match c {
                        '\n' | '\r' | '\t' | '\u{08}' | '\u{0c}' | '"' | '\\' => 2,
                        '\0'..='\u{1f}' => 6,
                        _ => 1,
                    };
                    if cost > room {
                        break;
                    }
                    room -= cost;
                    start = ix;
                }
                report["screen"] = json!(&text[start..]);
                return report.to_string();
            }
        }
    }
    crate::clip_tail(&output, MAX_TOOL_OUTPUT_CHARS)
}

fn overlap(before: &str, now: &str) -> (usize, usize) {
    if before.is_empty() || now.is_empty() {
        return (0, 0);
    }
    let old: Vec<_> = before.split('\n').collect();
    let new: Vec<_> = now.split('\n').collect();
    let same = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    for n in (same + 1..=old.len().min(new.len())).rev() {
        let scroll = old.len() - n;
        if old[scroll..] == new[..n] {
            return (scroll, n);
        }
    }
    (0, same)
}

fn delta(before: &Value, now: &Value) -> Option<String> {
    if now["full_screen"] == true
        || now["run"] != before["run"]
        || now["tui"] != before["tui"]
        || now["resume"] != before["resume"]
    {
        return None;
    }
    let text = now["screen"].as_str()?;
    let (scroll, skip) = overlap(before["screen"].as_str()?, text);
    if skip == 0 {
        return None;
    }
    let mut report = now.clone();
    report["screen"] = json!(text.splitn(skip + 1, '\n').nth(skip).unwrap_or_default());
    report["screen_skip"] = json!(skip);
    if scroll != 0 {
        report["screen_scroll"] = json!(scroll);
    }
    if report["agent_run"] == before["agent_run"] {
        report.as_object_mut()?.remove("agent_run");
    }
    Some(report.to_string())
}

pub(super) fn shorten(turns: &mut Cow<'_, [Turn]>) {
    let mut previous = HashMap::<u64, Value>::new();
    for ix in 0..turns.len() {
        let Turn::Tool {
            name,
            output,
            is_error: false,
            ..
        } = &turns[ix]
        else {
            continue;
        };
        if name != TERMINAL {
            continue;
        }
        let Ok(report) = serde_json::from_str::<Value>(output) else {
            previous.clear();
            continue;
        };
        if let Some(id) = report["closed"].as_u64() {
            previous.remove(&id);
        }
        let Some(id) = report["id"].as_u64() else {
            continue;
        };
        if !report["resume"]["session"].is_string() && !report["tui"].is_string() {
            previous.remove(&id);
            continue;
        }
        let shorter = previous.get(&id).and_then(|before| delta(before, &report));
        previous.insert(id, report);
        if let Some(shorter) = shorter.filter(|s| super::tokens_of(s) < super::tokens_of(output)) {
            if let Turn::Tool { output, .. } = &mut turns.to_mut()[ix] {
                *output = shorter;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compact::{fit_from, turns_tokens};

    fn result(id: &str, value: Value) -> Turn {
        Turn::Tool {
            id: id.to_owned(),
            name: TERMINAL.to_owned(),
            output: value.to_string(),
            is_error: false,
        }
    }

    fn report(turn: &Turn) -> Value {
        let Turn::Tool { output, .. } = turn else {
            panic!("{turn:?}")
        };
        serde_json::from_str(output).unwrap()
    }

    fn frame(screen: &str) -> Value {
        json!({
            "id": 3,
            "resume": {"agent": "k3vn8rtc", "session": "y9fz3wqd"},
            "agent_run": {"id":"y9fz3wqd", "cli":"k3vn8rtc", "dir":"q7xk2mvp"},
            "screen":screen
        })
    }

    #[test]
    fn repeated_reads_send_only_new_rows_and_keep_the_saved_screen() {
        let one = "吾輩は猫である。".repeat(16);
        let two = "名前はまだ無い。".repeat(12);
        let previous = format!("{one}\n{two}");
        let mut changed = frame(&format!("{previous}\n名前はまだ無い。"));
        changed["changing"] = json!(true);
        let original = vec![
            result("q7xk2mvp", frame(&previous)),
            result("y9fz3wqd", changed.clone()),
            result("h3nd8wzr", changed.clone()),
            result(
                "w2hd5qpe",
                frame(&format!("{two}\n名前はまだ無い。\n吾輩は猫である。")),
            ),
        ];
        let sent = fit_from(&original, turns_tokens(&original) / 2, 0).unwrap();
        assert_eq!(sent[0], original[0]);
        assert_eq!(report(&original[1]), changed);
        let next = report(&sent[1]);
        assert_eq!(next["screen_skip"], 2);
        assert_eq!(next["screen"], "名前はまだ無い。");
        assert_eq!(next["changing"], true);
        assert_eq!(next["resume"], changed["resume"]);
        assert!(next.get("agent_run").is_none());
        let still = report(&sent[2]);
        assert_eq!(still["screen_skip"], 3);
        assert_eq!(still["screen"], "");
        let scrolled = report(&sent[3]);
        assert_eq!(scrolled["screen_scroll"], 1);
        assert_eq!(scrolled["screen_skip"], 2);
        assert_eq!(scrolled["screen"], "吾輩は猫である。");
        assert_eq!(fit_from(&original[..2], u64::MAX, 0).unwrap(), sent[..2]);
        assert!(turns_tokens(&sent) < turns_tokens(&original) / 2);
    }

    #[test]
    fn only_the_same_live_tui_reuses_lines_and_a_requested_refresh_is_complete() {
        let screen = "吾輩は猫である。".repeat(64);
        let pending = json!({"id":3,"tui":"k3vn8rtc","screen":screen});
        let mut refresh = pending.clone();
        refresh["full_screen"] = json!(true);
        let mut restarted = pending.clone();
        restarted["run"] = json!(1);
        let mut other = frame(&screen);
        other["resume"]["session"] = json!("t8vs1h9d");
        let plain = json!({"id":3,"screen":screen});
        let turns = vec![
            result("t1", pending.clone()),
            result("t2", json!({"id":4,"tui":"k3vn8rtc","screen":screen})),
            result("t3", pending.clone()),
            result("t4", refresh),
            result("t5", restarted),
            result("t6", frame(&screen)),
            result("t7", other.clone()),
            result("t8", json!({"closed":3})),
            result("t9", other),
            result("t10", plain.clone()),
            result("t11", plain),
        ];
        let mut expected = turns.clone();
        expected[2] = result(
            "t3",
            json!({"id":3,"tui":"k3vn8rtc","screen":"","screen_skip":1}),
        );
        assert_eq!(fit_from(&turns, u64::MAX, 0).unwrap(), expected);
    }

    #[test]
    fn after_compaction_the_first_retained_screen_is_a_new_baseline() {
        let screen = "名前はまだ無い。".repeat(256);
        let turns = vec![
            Turn::User("吾輩は猫である。".into()),
            result("t1", frame(&screen)),
            Turn::User("名前はまだ無い。".into()),
            result("t2", frame(&screen)),
            result("t3", frame(&screen)),
        ];
        let sent = fit_from(&turns, 12_000, 2).unwrap();
        assert_eq!(sent[sent.len() - 2], turns[3]);
        assert_eq!(report(&sent[sent.len() - 1])["screen_skip"], 1);
        let mut long = turns.clone();
        long[0] = Turn::User("吾輩は猫である。".repeat(1500));
        let auto = fit_from(&long, 6000, 0).unwrap();
        assert_eq!(auto[auto.len() - 2], turns[3]);
        assert_eq!(report(&auto[auto.len() - 1])["screen_skip"], 1);
    }

    #[test]
    fn the_tool_limit_keeps_the_session_and_the_latest_prompt_as_json() {
        let screen = format!(
            "{}\n名前はまだ無い。",
            "\"吾輩は猫である。\"\n".repeat(1900)
        );
        let long = frame(&screen);
        let clipped = clip_terminal_output(long.to_string());
        assert!(clipped.chars().count() <= MAX_TOOL_OUTPUT_CHARS);
        let read: Value = serde_json::from_str(&clipped).unwrap();
        assert_eq!(read["truncated"], true);
        assert_eq!(read["resume"], long["resume"]);
        assert!(clipped.chars().count() >= MAX_TOOL_OUTPUT_CHARS - 1);
        assert!(read["screen"]
            .as_str()
            .unwrap()
            .ends_with("名前はまだ無い。"));
        let short = frame("吾輩は猫である。").to_string();
        assert_eq!(clip_terminal_output(short.clone()), short);
    }
}
