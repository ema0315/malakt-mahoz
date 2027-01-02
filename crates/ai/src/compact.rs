use malakt_words::mark;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use serde_json::Value;

pub use crate::context::{known_window, meter_text, short_count, tokens_of, ContextSize, Part};
use crate::files::{FilePart, Kind};
use crate::toolbox::DELEGATE;
use crate::wire::{from_app, strip_thinking, ToolCall, ToolDef, Turn};

mod memo;
mod places;
mod table;
mod terminal;
mod topic;
mod used;

pub use memo::{without as without_memo, CLOSE as MEMO_CLOSE, OPEN as MEMO_OPEN};
pub use topic::MARK as TOPIC_MARK;

pub use places::{remind, said_talk, used_before, used_paths};
pub use terminal::clip_terminal_output;
pub use used::without_told_guides;
pub use used::{without_done_tools, without_read_text};

pub fn work_log(worked: &[Turn]) -> String {
    used::done_log(worked) + &places::used_log(worked)
}

pub const FALLBACK_WINDOW: u64 = 200_000;

pub const POOL_TOKENS: u64 = 10_000_000;

pub const POOL_TOOL: &str = "read_context_pool";

pub const TOO_LONG: &str =
    mark!("会話を短くまとめても、モデルが一度に読める量に収まりませんでした。新しい会話で続けてください。");

pub const WORK_MARK: &str = "\n\n⟦作業の記録⟧\n";

const SUMMARY_HEAD: &str = "（アプリから: 会話が長いので、ここより前のやり取りは話題ごとの見出しと番号だけにしました。元の全文はコンテキストプールにあります。この後ろにある会話は原文なので、そこで分かることは検索せずに答えてください。ユーザーがここより前の話に触れたら、read_context_pool で番号を指定して読むか、言葉で検索してから答えてください。ユーザーの最新の発言の全文はこの後ろにあるので、前の話に触れない依頼では読まずに、すぐ実行してください。）";

const SKILLS_KEPT: &str = "この会話で読んだスキルです。続けて従ってください。";

const RULES_CUT: &str = "(From the app: the instructions are long, so the rest from here was left out. The rest can be read with rules of read_context_pool.)";

const RULES_PERCENT: u64 = 15;

const SINGLE_TOPICS: usize = 10;

const ROOM_PERCENT: u64 = 80;

pub const AIM_TOKENS: u64 = 100_000;

const PAST_TOKENS: u64 = 10_000;

const RECENT_TOKENS: u64 = 20_000;

pub const TALK_TOKENS: u64 = PAST_TOKENS + RECENT_TOKENS;

pub const FIXED_TOKENS: u64 = 20_000;

const PAST_REPLY_CHARS: usize = 120;

const ROOM_STEP: u64 = 4_096;

const AIM_STEP: u64 = 1_024;

const MAX_ATTEMPTS: usize = 4;

const POOL_HITS: usize = 20;

const POOL_READ_CHARS: usize = 20_000;

static LEARNED: LazyLock<Mutex<HashMap<String, Learned>>> = LazyLock::new(Default::default);

fn file_tokens(part: &FilePart) -> u64 {
    match part.kind {
        Kind::Image => 1_600,
        Kind::Pdf => (part.size / 40).max(1_000),
        Kind::Text => part
            .text
            .as_deref()
            .map_or(part.size.div_ceil(3), tokens_of),
        Kind::Other => 50,
    }
}

pub fn turn_tokens(turn: &Turn) -> u64 {
    match turn {
        Turn::User(text) => tokens_of(text) + 4,
        Turn::Files(parts) => parts.iter().map(file_tokens).sum(),
        Turn::Assistant { text, calls, .. } => {
            tokens_of(text)
                + calls
                    .iter()
                    .map(|c| tokens_of(&c.name) + tokens_of(&c.args.to_string()) + 8)
                    .sum::<u64>()
                + 4
        }
        Turn::Tool { name, output, .. } => tokens_of(name) + tokens_of(output) + 8,
    }
}

pub fn turns_tokens(turns: &[Turn]) -> u64 {
    turns.iter().map(turn_tokens).sum()
}

pub fn fixed_tokens(system: &str, tools: &[ToolDef]) -> u64 {
    tokens_of(system) + tool_tokens(tools)
}

pub fn room(window: u64, fixed: u64) -> u64 {
    (window * ROOM_PERCENT / 100).saturating_sub(fixed)
}

pub fn aimed_room(window: u64, fixed: u64, turns: &[Turn]) -> u64 {
    let turns = used::without_old_results(turns);
    let current = turns_tokens(&turns[last_exchange(&turns)..]);
    let needed = (current + current / 8).next_multiple_of(AIM_STEP);
    AIM_TOKENS
        .saturating_sub(fixed)
        .max(needed)
        .min(room(window, fixed))
}

fn clip(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let head: String = text.chars().take(max).collect();
    format!(
        "{head}\n（長いので残りの {} 文字を省きました）",
        count - max
    )
}

fn names(parts: &[FilePart]) -> String {
    parts
        .iter()
        .map(|p| p.name.as_str())
        .collect::<Vec<_>>()
        .join("、")
}

fn shrink(value: &Value, max: usize) -> Value {
    match value {
        Value::String(text) if text.chars().count() > max => Value::String(clip(text, max)),
        Value::Array(list) => Value::Array(list.iter().map(|v| shrink(v, max)).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), shrink(v, max)))
                .collect(),
        ),
        other => other.clone(),
    }
}

pub fn elide(turn: &Turn) -> Turn {
    match turn {
        Turn::User(text) => Turn::User(clip(text, 4_000)),
        Turn::Files(parts) => Turn::User(format!(
            "（前に添えたファイル: {}。中身は省きました）",
            names(parts)
        )),
        Turn::Assistant { text, calls, .. } => Turn::Assistant {
            text: clip(&memo::without(text), 2_000),
            calls: calls
                .iter()
                .map(|c| ToolCall {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    args: shrink(&c.args, 300),
                })
                .collect(),
            raw: None,
        },
        Turn::Tool { .. } if !skills_of(turn).is_empty() => turn.clone(),
        Turn::Tool {
            id,
            name,
            output,
            is_error,
        } => {
            let count = output.chars().count();
            let output = if count > 600 {
                let head: String = output.chars().take(300).collect();
                format!("（古いツールの結果なので省きました。元は {count} 文字で、{POOL_TOOL} で読めます）\n{head}")
            } else {
                output.clone()
            };
            Turn::Tool {
                id: id.clone(),
                name: name.clone(),
                output,
                is_error: *is_error,
            }
        }
    }
}

fn aged(turn: &Turn) -> Turn {
    match turn {
        Turn::User(_) => turn.clone(),
        Turn::Assistant { text, .. } => {
            let mut old = elide(turn);
            if let Turn::Assistant { text: said, .. } = &mut old {
                *said = memo::without(text).into_owned();
            }
            old
        }
        Turn::Files(_) | Turn::Tool { .. } => elide(turn),
    }
}

fn starts_message(turns: &[Turn], ix: usize) -> bool {
    match &turns[ix] {
        Turn::Assistant { .. } => true,
        Turn::Files(_) => ix == 0 || !matches!(turns[ix - 1], Turn::Tool { .. }),
        Turn::User(_) => ix == 0 || !matches!(turns[ix - 1], Turn::Files(_)),
        Turn::Tool { .. } => false,
    }
}

fn title(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or_default().trim();
    let head: String = line.chars().take(40).collect();
    if line.chars().count() > 40 {
        format!("{head}…")
    } else {
        head
    }
}

fn topics(turns: &[Turn]) -> Vec<(usize, usize, String)> {
    let mut found: Vec<(usize, usize, String)> = Vec::new();
    for (ix, turn) in turns.iter().enumerate() {
        let starts = match turn {
            Turn::User(_) => ix == 0 || !matches!(turns[ix - 1], Turn::Files(_)),
            Turn::Files(_) => true,
            _ => ix == 0,
        };
        if starts {
            if let Some(last) = found.last_mut() {
                last.1 = ix - 1;
            }
            let text = turns[ix..]
                .iter()
                .find_map(|t| match t {
                    Turn::User(text) => Some(title(text)),
                    Turn::Assistant { text, .. } if !text.trim().is_empty() => Some(title(text)),
                    _ => None,
                })
                .unwrap_or_default();
            found.push((ix, ix, text));
        }
    }
    if let Some(last) = found.last_mut() {
        last.1 = turns.len() - 1;
    }
    found
}

fn index_lines(found: &[(usize, usize, String)], chunk: usize) -> Vec<String> {
    let single = found.len().saturating_sub(SINGLE_TOPICS);
    let mut lines: Vec<String> = found[..single]
        .chunks(chunk)
        .map(|group| {
            let (first, last) = (&group[0], &group[group.len() - 1]);
            let more = if group.len() > 1 {
                format!(" ほか {} 件", group.len() - 1)
            } else {
                String::new()
            };
            format!("n{}–n{} {}{more}", first.0, last.1, first.2)
        })
        .collect();
    lines.extend(
        found[single..]
            .iter()
            .map(|(a, b, text)| format!("n{a}–n{b} {text}")),
    );
    lines
}

fn digest_of(turns: &[Turn], found: &[(usize, usize, String)], room: u64, skills: u64) -> String {
    let mut chunk = 1;
    let mut lines = index_lines(found, chunk);
    while tokens_of(&lines.join("\n")) > room && chunk < found.len() {
        chunk *= 2;
        lines = index_lines(found, chunk);
    }
    while lines.len() > 1 && tokens_of(&lines.join("\n")) > room {
        lines.remove(0);
    }
    let mut out = format!("{SUMMARY_HEAD}\n{}", lines.join("\n"));
    out.push_str(&kept_skills(turns, skills));
    out
}

fn asked(turn: &Turn) -> bool {
    matches!(turn, Turn::User(text) if !from_app(text))
}

fn digest(turns: &[Turn], room: u64, skills: u64, current: bool) -> String {
    let mut out = digest_of(turns, &topics(turns), room, skills);
    if let Some(ix) = turns.iter().rposition(asked).filter(|_| current) {
        if let Turn::User(text) = &turns[ix] {
            out.push_str(&format!(
                "\n\n今の依頼（n{ix}）:\n{}",
                clip(text.trim(), 4_000)
            ));
        }
    }
    out
}

pub fn fit_rules(system: &str, window: u64) -> Option<String> {
    let at = system
        .find(&format!("\n\n{}", crate::tools::SKILLS_HEAD))
        .unwrap_or(system.len());
    let (words, skills) = system.split_at(at);
    let room = window * RULES_PERCENT / 100;
    if tokens_of(words) <= room {
        return None;
    }
    let mut used = 0;
    let kept: String = words
        .chars()
        .take_while(|c| {
            used += if c.is_ascii() { 1 } else { 4 };
            used <= room * 4
        })
        .collect();
    Some(format!("{kept}\n{RULES_CUT}{skills}"))
}

pub type HeldSkill = Value;

fn same_skill(a: &Value, b: &Value) -> bool {
    a["id"] == b["id"] && a["file"] == b["file"]
}

fn skills_of(turn: &Turn) -> Vec<Value> {
    let whole = |v: &Value| {
        v["id"].is_string()
            && (v["body"].is_string() || v["file"].is_string())
            && v["read"].is_null()
    };
    let found = match turn {
        Turn::Tool {
            name,
            output,
            is_error: false,
            ..
        } if matches!(
            name.as_str(),
            "list_ai_skills" | "list_ai_rules" | crate::toolbox::USE_TOOL
        ) && (output.contains("\"body\"") || output.contains("\"file\"")) =>
        {
            serde_json::from_str(output).unwrap_or_default()
        }
        Turn::User(text) if text.starts_with(SUMMARY_HEAD) => text
            .split_once(SKILLS_KEPT)
            .and_then(|(_, rest)| rest.trim_start().lines().next())
            .and_then(|line| serde_json::from_str(line).ok())
            .unwrap_or_default(),
        _ => Value::Null,
    };
    match found {
        Value::Array(all) => all.into_iter().filter(whole).collect(),
        one if whole(&one) => vec![one],
        _ => Vec::new(),
    }
}

pub fn skills_in(turns: &[Turn]) -> Vec<HeldSkill> {
    let mut held: Vec<Value> = Vec::new();
    for skill in turns.iter().flat_map(skills_of) {
        held.retain(|have| !same_skill(have, &skill));
        held.push(skill);
    }
    held
}

pub fn skills_once(held: &[HeldSkill], name: &str, output: String) -> String {
    let turn = Turn::Tool {
        id: String::new(),
        name: name.to_owned(),
        output,
        is_error: false,
    };
    let known = |skill: &Value| {
        held.iter().any(|have| {
            same_skill(have, skill)
                && have["body"] == skill["body"]
                && have["text"] == skill["text"]
        })
    };
    let again = skills_of(&turn).iter().any(known);
    let Turn::Tool { output, .. } = turn else {
        return String::new();
    };
    if !again {
        return output;
    }
    let told = |skill: Value| match known(&skill) {
        true => serde_json::json!({
            "id": skill["id"],
            "name": skill["name"],
            "file": skill["file"],
            "read": "この会話で前に読んだ中身と同じです。それに従ってください",
        }),
        false => skill,
    };
    match serde_json::from_str(&output) {
        Ok(Value::Array(all)) => Value::Array(all.into_iter().map(told).collect()).to_string(),
        Ok(one) => told(one).to_string(),
        Err(_) => output,
    }
}

fn kept_skills(turns: &[Turn], room: u64) -> String {
    let mut used = 0;
    let (mut kept, mut left) = (Vec::new(), Vec::new());
    for skill in skills_in(turns).into_iter().rev() {
        let size = tokens_of(&skill.to_string());
        if used + size <= room {
            used += size;
            kept.push(skill);
        } else {
            let name = skill["name"].as_str().or(skill["id"].as_str());
            left.push(name.unwrap_or_default().to_owned());
        }
    }
    kept.reverse();
    let mut out = String::new();
    if !kept.is_empty() {
        out.push_str(&format!("\n\n{SKILLS_KEPT}\n{}", Value::Array(kept)));
    }
    if !left.is_empty() {
        out.push_str(&format!(
            "\n\n読んだスキル「{}」は、要るときに list_ai_skills で読み直してください。",
            left.join("」「")
        ));
    }
    out
}

fn join_users(turns: Vec<Turn>) -> Vec<Turn> {
    let mut out: Vec<Turn> = Vec::with_capacity(turns.len());
    for turn in turns {
        if let (Some(Turn::User(before)), Turn::User(text)) = (out.last_mut(), &turn) {
            before.push_str("\n\n");
            before.push_str(text);
            continue;
        }
        out.push(turn);
    }
    out
}

pub fn fit(turns: &[Turn], room: u64) -> Option<Vec<Turn>> {
    fit_past(turns, room, 0)
}

fn fit_past(turns: &[Turn], room: u64, squeezed: usize) -> Option<Vec<Turn>> {
    let sizes: Vec<u64> = turns.iter().map(turn_tokens).collect();
    let total: u64 = sizes.iter().sum();
    if total <= room {
        return None;
    }
    let mut cum = vec![0u64];
    for size in &sizes {
        cum.push(cum.last().copied().unwrap_or(0) + size);
    }
    let bounds: Vec<usize> = (1..turns.len())
        .filter(|&ix| starts_message(turns, ix))
        .collect();
    let last = *bounds.last()?;
    let step = (room / 8).max(1);
    let mut marks: Vec<usize> = Vec::new();
    let mut next = step;
    for &bound in &bounds {
        if cum[bound] >= next {
            marks.push(bound);
            next = (cum[bound] / step + 1) * step;
        }
    }
    let recent = room / 2;
    let keep = marks
        .iter()
        .copied()
        .find(|&m| total - cum[m] <= recent)
        .unwrap_or(last);
    let current = last_exchange(turns);
    let keep = match total - cum[current] + room / 10 <= room {
        true => keep.min(current),
        false => keep,
    };
    let keep = keep.max(squeezed);
    let elided: Vec<Turn> = turns[..keep].iter().map(aged).collect();
    let mut elided_cum = vec![0u64];
    for turn in &elided {
        elided_cum.push(elided_cum.last().copied().unwrap_or(0) + turn_tokens(turn));
    }
    let tail = total - cum[keep];
    let summary_room = (room / 10).max(1);
    let skills_room = room / 4;
    let noted = memo::latest(turns).map_or(0, tokens_of);
    let related = topic::related(&turns[..keep], turns, room / 4);
    let written = tokens_of(&digest(&turns[..keep], summary_room, 0, false));
    let fits = |from: usize| {
        let skills = || tokens_of(&kept_skills(&turns[..from], skills_room));
        let summary = if from > 0 {
            written.max(summary_room) + skills() + noted
        } else {
            0
        };
        let back: u64 = related
            .iter()
            .filter(|range| range.start >= squeezed && range.end <= from)
            .map(|range| elided_cum[range.end] - elided_cum[range.start])
            .sum();
        elided_cum[keep] - elided_cum[from] + tail + summary + back <= room
    };
    let from = std::iter::once(0)
        .chain(marks.iter().copied().filter(|&m| m <= keep))
        .map(|m| m.max(squeezed))
        .find(|&m| fits(m))
        .unwrap_or(keep);
    let mut out: Vec<Turn> = Vec::new();
    if from > 0 {
        let current = !turns[from..].iter().any(asked);
        out.push(Turn::User(digest(
            &turns[..from],
            summary_room,
            skills_room,
            current,
        )));
    }
    let back = |range: &std::ops::Range<usize>| range.start >= squeezed && range.end <= from;
    for range in related.into_iter().filter(back) {
        out.extend_from_slice(&elided[range]);
    }
    out.extend(elided[from..].iter().cloned());
    out.extend(turns[keep..].iter().cloned());
    let mut out = join_users(out);
    strip_thinking(&mut out);
    Some(out)
}

pub fn squeeze_point(turns: &[Turn]) -> usize {
    (1..turns.len())
        .rev()
        .find(|&ix| {
            starts_message(turns, ix) && (asked(&turns[ix]) || matches!(turns[ix], Turn::Files(_)))
        })
        .unwrap_or(0)
}

fn last_exchange(turns: &[Turn]) -> usize {
    squeeze_point(&turns[..squeeze_point(turns)])
}

pub fn workspace_skills_told(turns: &[Turn]) -> Option<&str> {
    turns.iter().rev().find_map(|turn| {
        let Turn::User(text) = turn else { return None };
        let told = &text[text.rfind(crate::tools::WORKSPACE_SKILLS_HEAD)?..];
        Some(told.split("\n\n").next().unwrap_or(told))
    })
}

pub fn fit_talk(turns: &[Turn], room: u64, squeezed: usize) -> Vec<Turn> {
    let quiet = used::quiet(turns);
    let mut sent = fitted(&quiet, room, squeezed, true, false).unwrap_or(quiet);
    sent.retain(|turn| !used::is_blank(turn));
    sent
}

pub fn fit_agent(turns: &[Turn], room: u64, squeezed: usize, talking: bool) -> Option<Vec<Turn>> {
    match talking {
        true => {
            let noted = used::noted(turns);
            Some(fitted(&noted, room, squeezed, true, true).unwrap_or(noted))
        }
        false => fitted(turns, room, squeezed, false, true),
    }
}

fn share(tokens: u64, room: u64) -> u64 {
    tokens.min(room * tokens / AIM_TOKENS)
}

fn chunk_point(turns: &[Turn], room: u64) -> usize {
    let mut cum = vec![0u64];
    for turn in turns {
        cum.push(cum.last().copied().unwrap_or(0) + turn_tokens(turn));
    }
    let bounds: Vec<usize> = (1..turns.len())
        .filter(|&ix| {
            matches!(turns[ix], Turn::User(_) | Turn::Files(_)) && starts_message(turns, ix)
        })
        .collect();
    let (past, recent) = (share(PAST_TOKENS, room), share(RECENT_TOKENS, room));
    let mut from = 0;
    for &ix in &bounds {
        let held = if from > 0 { past } else { 0 };
        if held + cum[ix] - cum[from] > room {
            from = bounds
                .iter()
                .copied()
                .find(|&at| cum[ix] - cum[at] <= recent)
                .unwrap_or(ix);
        }
    }
    from
}

fn past_talk(turns: &[Turn], room: u64) -> String {
    let mut lines: Vec<(bool, u64, String)> = Vec::new();
    for (ix, turn) in turns.iter().enumerate() {
        let (user, text) = match turn {
            Turn::User(text) => (
                true,
                text.split_once(crate::tools::NOTE_HEAD)
                    .map_or(text.as_str(), |(words, _)| words)
                    .to_owned(),
            ),
            Turn::Assistant { text, .. } => (
                false,
                clip(
                    &memo::without(text).replace(TOPIC_MARK, ""),
                    PAST_REPLY_CHARS,
                ),
            ),
            Turn::Files(parts) => (true, format!("添えたファイル: {}", names(parts))),
            Turn::Tool { .. } => continue,
        };
        if text.trim().is_empty() {
            continue;
        }
        let who = if matches!(turn, Turn::Assistant { .. }) {
            "bot"
        } else {
            "user"
        };
        let line = format!("n{ix} {who}: {}", text.trim());
        lines.push((user, tokens_of(&line), line));
    }
    let mut over = lines.iter().map(|l| l.1).sum::<u64>().saturating_sub(room);
    for keeps_user in [false, true] {
        lines.retain(|(user, size, _)| {
            let drop = over > 0 && *user == keeps_user;
            if drop {
                over = over.saturating_sub(*size);
            }
            !drop
        });
    }
    let lines: Vec<String> = lines.into_iter().map(|l| l.2).collect();
    lines.join("\n")
}

fn chunked(turns: &[Turn], room: u64, squeezed: usize) -> Option<Vec<Turn>> {
    let from = chunk_point(turns, room - room % ROOM_STEP);
    if from <= squeezed {
        return shortened(turns, room, squeezed);
    }
    let mut head = format!(
        "{SUMMARY_HEAD}\n{}",
        past_talk(&turns[..from], share(PAST_TOKENS, room))
    );
    head.push_str(&kept_skills(&turns[..from], share(PAST_TOKENS, room)));
    let mut tail = Cow::Borrowed(&turns[from..]);
    terminal::shorten(&mut tail);
    let mut sent = vec![Turn::User(head)];
    sent.extend(tail.into_owned());
    let mut sent = join_users(sent);
    strip_thinking(&mut sent);
    match turns_tokens(&sent) > room {
        true => shortened(turns, room, from),
        false => Some(sent),
    }
}

pub fn continued(head: &[Turn], turns: &[Turn], from: usize) -> Vec<Turn> {
    let read = without_read_text(turns);
    let reports = used::without_work_logs(&read);
    let packed = table::packed_results(&reports);
    let old = used::without_old_results(&packed);
    let mut tail = Cow::Borrowed(&old[from.min(old.len())..]);
    terminal::shorten(&mut tail);
    head.iter().chain(tail.iter()).cloned().collect()
}

pub fn fit_from(turns: &[Turn], room: u64, squeezed: usize) -> Option<Vec<Turn>> {
    fitted(turns, room, squeezed, false, false)
}

fn fitted(
    turns: &[Turn],
    room: u64,
    squeezed: usize,
    talking: bool,
    whole: bool,
) -> Option<Vec<Turn>> {
    let reports = used::without_work_logs(turns);
    let packed = table::packed_results(&reports);
    let old = match whole {
        true => Cow::Borrowed(packed.as_ref()),
        false => used::without_old_results(&packed),
    };
    let room = room.saturating_sub(guide_tokens(turns));
    let short = match talking {
        true => chunked(&old, room, squeezed),
        false => shortened(&old, room, squeezed),
    };
    let mut sent = match short {
        Some(sent) => sent,
        None => old.to_vec(),
    };
    let told = workspace_skills_told(turns);
    if let Some(told) = told.filter(|told| workspace_skills_told(&sent) != Some(told)) {
        let first = sent.iter_mut().find_map(|turn| match turn {
            Turn::User(text) => Some(text),
            _ => None,
        });
        match first {
            Some(text) => text.push_str(&format!("\n\n{told}")),
            None => sent.insert(0, Turn::User(told.to_owned())),
        }
    }
    used::without_repeated_notes(&mut sent);
    memo::keep(turns, &mut sent);
    keep_guides(turns, &mut sent);
    (sent != turns).then_some(sent)
}

fn used_tools(turns: &[Turn]) -> Vec<String> {
    let mut used = Vec::new();
    for turn in turns {
        let Turn::Assistant { calls, .. } = turn else {
            continue;
        };
        for call in calls {
            if call.name == crate::toolbox::READ_TOOLS {
                used.extend(crate::toolbox::asked_names(&call.args["names"]));
            } else {
                used.push(crate::toolbox::unwrap(call).name);
            }
        }
    }
    used
}

fn guide_tokens(turns: &[Turn]) -> u64 {
    let used = used_tools(turns);
    let used: Vec<&str> = used.iter().map(String::as_str).collect();
    let guides = crate::tools::guides_for(&used).into_iter();
    guides.map(|(_, guide)| tokens_of(&guide)).sum()
}

fn keep_guides(turns: &[Turn], sent: &mut Vec<Turn>) {
    let used = used_tools(turns);
    let used: Vec<&str> = used.iter().map(String::as_str).collect();
    let lost: Vec<String> = crate::tools::guides_for(&used)
        .into_iter()
        .filter(|(head, _)| {
            !sent.iter().any(|turn| match turn {
                Turn::Tool { name, output, .. } => {
                    name == crate::toolbox::READ_TOOLS && output.contains(head)
                }
                _ => false,
            })
        })
        .map(|(_, guide)| guide)
        .collect();
    if lost.is_empty() {
        return;
    }
    let lost = lost.join("\n\n");
    let first = sent.iter_mut().find_map(|turn| match turn {
        Turn::User(text) => Some(text),
        _ => None,
    });
    match first {
        Some(text) if text.starts_with(SUMMARY_HEAD) => {
            let head = SUMMARY_HEAD.len();
            let at = text[head..].find("\n\n").map_or(text.len(), |at| head + at);
            text.insert_str(at, &format!("\n\n{lost}"));
        }
        Some(text) => text.insert_str(0, &format!("{lost}\n\n")),
        None => sent.insert(0, Turn::User(lost)),
    }
}

fn shortened(turns: &[Turn], room: u64, squeezed: usize) -> Option<Vec<Turn>> {
    let squeezed = squeezed.min(turns.len());
    let sent = newest(turns, room, squeezed)?;
    if turns_tokens(&sent) > room {
        if let Some(view) = topic::view(turns, squeezed, room) {
            let mut view = Cow::Owned(view);
            terminal::shorten(&mut view);
            if turns_tokens(&view) <= room {
                return Some(view.into_owned());
            }
        }
    }
    Some(sent)
}

fn newest(turns: &[Turn], room: u64, squeezed: usize) -> Option<Vec<Turn>> {
    let head =
        (squeezed > 0).then(|| digest(&turns[..squeezed], (room / 10).max(1), room / 4, false));
    let mut tail = Cow::Borrowed(&turns[squeezed..]);
    terminal::shorten(&mut tail);
    if squeezed == 0 && matches!(tail, Cow::Borrowed(_)) {
        return fit(turns, room);
    }
    if head.as_deref().map_or(0, tokens_of) + turns_tokens(&tail) > room {
        let mut fitted = Cow::Owned(fit_past(turns, room, squeezed)?);
        terminal::shorten(&mut fitted);
        return Some(fitted.into_owned());
    }
    let Some(head) = head else {
        return Some(tail.into_owned());
    };
    let mut out = vec![Turn::User(head)];
    out.extend(tail.into_owned());
    let mut out = join_users(out);
    strip_thinking(&mut out);
    Some(out)
}

pub fn is_overflow(error: &str) -> bool {
    let e = error.to_lowercase();
    [
        "context window",
        "context_window",
        "context length",
        "context_length",
        "context limit",
        "context size",
        "prompt is too long",
        "maximum prompt length",
        "exceeds the maximum number of tokens",
        "input is too long",
        "too many tokens",
        "request_too_large",
        "request too large",
    ]
    .iter()
    .any(|w| e.contains(w))
}

fn numbers(text: &str) -> Vec<u64> {
    text.replace(',', "")
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse().ok())
        .filter(|n| *n >= 1_000)
        .collect()
}

fn told(error: &str) -> (Option<u64>, Option<u64>) {
    if let Some((before, after)) = error.rsplit_once('>') {
        if let Some(window) = numbers(after).first() {
            return (Some(*window), numbers(before).into_iter().max());
        }
    }
    let found = numbers(error);
    match found.as_slice() {
        [] => (None, None),
        [one] => (Some(*one), None),
        [a, b, ..] => (Some((*a).min(*b)), Some((*a).max(*b))),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Learned {
    window: Option<u64>,
    budget: u64,
}

pub fn learned_window(model: &str) -> Option<u64> {
    let map = LEARNED.lock().unwrap_or_else(|e| e.into_inner());
    map.get(model).and_then(|l| l.window)
}

pub fn learned_budget(model: &str) -> Option<u64> {
    let map = LEARNED.lock().unwrap_or_else(|e| e.into_inner());
    map.get(model).map(|l| l.budget)
}

pub fn learn(model: &str, error: &str, sent: u64) {
    let (window, input) = told(error);
    let before = learned_budget(model);
    let scaled = match (window, input) {
        (Some(window), Some(input)) if input > window => sent * window / input * 95 / 100,
        _ => sent * 85 / 100,
    };
    let budget = before
        .map_or(scaled, |b| scaled.min(b * 3 / 4))
        .min(sent * 95 / 100)
        .max(1_000);
    let window = window.or_else(|| learned_window(model));
    let mut map = LEARNED.lock().unwrap_or_else(|e| e.into_inner());
    map.insert(model.to_owned(), Learned { window, budget });
}

pub fn retries_left(attempt: usize) -> bool {
    attempt < MAX_ATTEMPTS
}

fn tool_size(tool: &ToolDef) -> u64 {
    tokens_of(&tool.name) + tokens_of(&tool.description) + tokens_of(&tool.schema.to_string())
}

fn tool_tokens(tools: &[ToolDef]) -> u64 {
    tools.iter().map(tool_size).sum()
}

pub fn parts(system: &str, tools: &[ToolDef], plugins: &[String], turns: &[Turn]) -> Vec<u64> {
    let mut sizes = [0u64; Part::ALL.len()];
    let mut add = |part: Part, size: u64| sizes[part as usize] += size;
    let rules = system
        .find(&format!("\n\n{}", crate::tools::SKILLS_HEAD))
        .map_or(0, |at| tokens_of(&system[at..]));
    add(Part::Skills, rules);
    add(Part::System, tokens_of(system).saturating_sub(rules));
    let listed: u64 = tools
        .iter()
        .filter(|t| t.name == crate::toolbox::READ_TOOLS)
        .flat_map(|t| t.description.lines())
        .filter(|line| {
            line.split_once(": ")
                .is_some_and(|(name, _)| plugins.iter().any(|p| p == name))
        })
        .map(|line| tokens_of(line) + 1)
        .sum();
    let is_plugin = |t: &&ToolDef| plugins.iter().any(|p| *p == t.name);
    let plugin: u64 = tools.iter().filter(is_plugin).map(tool_size).sum();
    let own = tool_tokens(tools) - plugin;
    add(Part::Tools, own.saturating_sub(listed));
    add(Part::Plugins, plugin + listed.min(own));
    for (ix, turn) in turns.iter().enumerate() {
        match turn {
            Turn::User(text) => {
                let whole = turn_tokens(turn);
                let note = text
                    .find(crate::tools::NOTE_HEAD)
                    .map_or(0, |at| tokens_of(&text[at..]));
                let index = text
                    .strip_prefix(SUMMARY_HEAD)
                    .filter(|_| ix == 0)
                    .map_or(0, |rest| {
                        let index = rest.split_once("\n\n").map_or(rest, |(index, _)| index);
                        tokens_of(SUMMARY_HEAD) + tokens_of(index)
                    });
                add(Part::Notes, note);
                add(Part::Index, index);
                add(Part::Talk, whole.saturating_sub(note + index));
            }
            Turn::Files(_) => add(Part::Files, turn_tokens(turn)),
            Turn::Assistant { .. } => add(Part::Talk, turn_tokens(turn)),
            Turn::Tool { .. } => add(Part::Results, turn_tokens(turn)),
        }
    }
    sizes.to_vec()
}

pub fn shrink_pool(turns: &mut [Turn]) -> bool {
    let mut total = turns_tokens(turns);
    let mut changed = false;
    for turn in turns.iter_mut() {
        if total <= POOL_TOKENS {
            break;
        }
        let before = turn_tokens(turn);
        let after = elide(turn);
        let size = turn_tokens(&after);
        if size < before {
            total -= before - size;
            *turn = after;
            changed = true;
        }
    }
    changed
}

fn role(turn: &Turn) -> &'static str {
    match turn {
        Turn::User(_) | Turn::Files(_) => "user",
        Turn::Assistant { .. } => "assistant",
        Turn::Tool { .. } => "tool",
    }
}

fn plain(turn: &Turn) -> String {
    match turn {
        Turn::User(text) => text.clone(),
        Turn::Files(parts) => format!("添えたファイル: {}", names(parts)),
        Turn::Assistant { text, calls, .. } => {
            let mut out = text.clone();
            for call in calls {
                out.push_str(&format!("\nツール {} {}", call.name, call.args));
            }
            out
        }
        Turn::Tool { name, output, .. } => format!("ツール {name} の結果\n{output}"),
    }
}

fn in_range(turn: &Turn, ix: usize, alone: bool) -> String {
    match turn {
        Turn::Tool { name, .. } if !alone && name == POOL_TOOL => {
            "（前に読んだ中身の写しなので省きました）".to_owned()
        }
        Turn::Tool { name, output, .. } if !alone && name == DELEGATE => {
            match output.split_once(WORK_MARK) {
                Some((report, _)) => format!(
                    "ツール {name} の結果\n{report}\n（作業の記録は from と to を {ix} にすると読めます）"
                ),
                None => plain(turn),
            }
        }
        _ => plain(turn),
    }
}

fn latest(turns: &[Turn]) -> (usize, usize) {
    let last = turns.len().saturating_sub(1);
    let mut left = POOL_READ_CHARS;
    let fits = turns.iter().enumerate().rev().take_while(|(ix, turn)| {
        let count = in_range(turn, *ix, false).chars().count();
        let fits = count <= left;
        left = left.saturating_sub(count);
        fits
    });
    (turns.len().saturating_sub(fits.count().max(1)), last)
}

pub fn read_pool(turns: &[Turn], rules: &str, args: &Value) -> Result<String, String> {
    if args.get("rules").and_then(Value::as_bool) == Some(true) {
        let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let total = rules.chars().count();
        let text: String = rules.chars().skip(offset).take(POOL_READ_CHARS).collect();
        return Ok(
            serde_json::json!({"rules_chars": total, "offset": offset, "text": text}).to_string(),
        );
    }
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|q| !q.is_empty());
    let number = |key: &str| {
        let value = args.get(key)?;
        let told = value
            .as_u64()
            .or_else(|| value.as_str()?.trim().parse().ok())?;
        usize::try_from(told).ok()
    };
    let range = match (number("from"), number("to")) {
        (None, None) if query.is_none() => Some(latest(turns)),
        (None, None) => None,
        (from, to) => {
            let from = from.or(to).unwrap_or_default();
            Some((from, to.unwrap_or(from)))
        }
    };
    if let Some((from, to)) = range {
        let last = turns.len().saturating_sub(1);
        let (from, to) = (from.min(to).min(last), from.max(to).min(last));
        let mut items: Vec<Value> = Vec::new();
        let mut left = POOL_READ_CHARS;
        let mut skipped = number("offset").unwrap_or(0);
        let mut next = None;
        let alone = from == to && args.get("brief").and_then(Value::as_bool) != Some(true);
        let after = |ix: usize, offset: usize| {
            let mut after = serde_json::json!({"from": ix, "to": to, "offset": offset});
            if ix == to && !alone {
                after["brief"] = true.into();
            }
            after
        };
        for (ix, turn) in turns.iter().enumerate().take(to + 1).skip(from) {
            let text = in_range(turn, ix, alone);
            let rest: String = text.chars().skip(skipped).collect();
            let count = rest.chars().count();
            if left == 0 {
                next = Some(after(ix, 0));
                break;
            }
            let shown: String = rest.chars().take(left).collect();
            items.push(serde_json::json!({"n": ix, "role": role(turn), "text": shown}));
            if count > left {
                next = Some(after(ix, skipped + left));
                break;
            }
            left -= count;
            skipped = 0;
        }
        let mut told = serde_json::json!({"total": turns.len(), "turns": items});
        if let Some(next) = next {
            told["next"] = next;
        }
        return Ok(told.to_string());
    }
    let query = query.unwrap_or_default();
    let needle = query.to_lowercase();
    let mut hits: Vec<Value> = Vec::new();
    if let Some(at) = rules.to_lowercase().find(&needle) {
        let offset = rules.to_lowercase()[..at].chars().count();
        hits.push(serde_json::json!({"rules_offset": offset}));
    }
    for (ix, turn) in turns.iter().enumerate() {
        if matches!(turn, Turn::Tool { name, .. } if name == POOL_TOOL) {
            continue;
        }
        let text = plain(turn);
        let lower = text.to_lowercase();
        let Some(at) = lower.find(&needle) else {
            continue;
        };
        let start = lower[..at].chars().count().saturating_sub(150);
        let snippet: String = text
            .chars()
            .skip(start)
            .take(needle.chars().count() + 300)
            .collect();
        hits.push(serde_json::json!({"n": ix, "role": role(turn), "text": snippet}));
        if hits.len() >= POOL_HITS {
            break;
        }
    }
    Ok(serde_json::json!({"total": turns.len(), "hits": hits}).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(id: &str, name: &str, args: Value) -> ToolCall {
        ToolCall {
            id: id.into(),
            name: name.into(),
            args,
        }
    }

    fn long(n: usize) -> String {
        "吾輩は猫である。".repeat(n)
    }

    fn talk(rounds: usize) -> Vec<Turn> {
        let mut turns = Vec::new();
        for round in 0..rounds {
            turns.push(Turn::User(format!("q7xk2mvp {round}")));
            turns.push(Turn::Assistant {
                text: String::new(),
                calls: vec![call(
                    &format!("c{round}"),
                    "get_artifact",
                    json!({"id": "y9fz3wqd"}),
                )],
                raw: None,
            });
            turns.push(Turn::Tool {
                id: format!("c{round}"),
                name: "get_artifact".into(),
                output: long(250),
                is_error: false,
            });
            turns.push(Turn::Assistant {
                text: format!("名前はまだ無い。{round}"),
                calls: Vec::new(),
                raw: None,
            });
        }
        turns
    }

    #[test]
    fn a_conversation_that_fits_is_sent_as_it_is() {
        let turns = talk(2);
        assert_eq!(fit(&turns, turns_tokens(&turns)), None);
    }

    #[test]
    fn a_long_conversation_is_cut_to_fit_and_keeps_the_latest_turns_whole() {
        let turns = talk(40);
        let shortened = fit(&turns, turns_tokens(&turns) / 4).unwrap();
        assert_eq!(shortened[0], Turn::User("q7xk2mvp 0".into()));
        let room = turns_tokens(&turns) / 12;
        let sent = fit(&turns, room).unwrap();
        assert!(
            turns_tokens(&sent) <= room,
            "{} > {room}",
            turns_tokens(&sent)
        );
        assert_eq!(sent.last(), turns.last());
        let Turn::User(first) = &sent[0] else {
            panic!("{:?}", sent[0]);
        };
        assert!(first.starts_with(SUMMARY_HEAD));
        assert!(first.contains("\nn0–n3 q7xk2mvp 0\n"), "{first}");
        assert!(!first.contains("今の依頼"));
        assert!(sent.iter().any(
            |t| matches!(t, Turn::Tool { output, .. } if output.starts_with("（古いツールの結果"))
        ));
        assert_eq!(turns.len(), 160);
    }

    #[test]
    fn the_cut_stays_put_while_the_conversation_grows_so_the_cache_is_read() {
        let mut turns = talk(40);
        let room = turns_tokens(&turns) / 3;
        let before = fit(&turns, room).unwrap();
        turns.push(Turn::User("k3vn8rtc".into()));
        turns.push(Turn::Assistant {
            text: "吾輩は猫である。".into(),
            calls: Vec::new(),
            raw: None,
        });
        let after = fit(&turns, room).unwrap();
        assert_eq!(&after[..before.len()], &before[..]);
    }

    #[test]
    fn a_long_chat_on_a_large_model_is_sent_within_about_ten_thousand_tokens() {
        let mut turns = talk(400);
        turns.push(Turn::User("k3vn8rtc".into()));
        let fixed = 6_000;
        let room = aimed_room(1_000_000, fixed, &turns);
        assert_eq!(room, AIM_TOKENS - fixed);
        let sent = fit_from(&turns, room, 0).unwrap();
        assert!(fixed + turns_tokens(&sent) <= AIM_TOKENS);
    }

    #[test]
    fn the_request_being_answered_is_sent_whole_even_past_the_aim() {
        let mut turns = talk(40);
        let asked = turns.len();
        turns.push(Turn::User(long(8_000)));
        let room = aimed_room(1_000_000, 12_000, &turns);
        assert!(room > turns_tokens(&turns[asked..]));
        let sent = fit_from(&turns, room, 0).unwrap();
        assert!(sent.ends_with(&turns[asked..]));
        assert!(sent
            .iter()
            .any(|t| matches!(t, Turn::Assistant { text, .. } if text == "名前はまだ無い。39")));
    }

    #[test]
    fn a_small_model_keeps_the_room_of_its_window() {
        let turns = talk(2);
        assert_eq!(aimed_room(8_192, 1_000, &turns), room(8_192, 1_000));
    }

    #[test]
    fn old_tool_arguments_and_files_are_shortened() {
        let turn = Turn::Assistant {
            text: String::new(),
            calls: vec![call(
                "c1",
                "create_artifact",
                json!({"files": [{"path": "a.js", "content": long(100)}]}),
            )],
            raw: Some((
                crate::wire::Wire::Messages,
                json!([{"type": "thinking", "signature": "s"}]),
            )),
        };
        let Turn::Assistant { calls, raw, .. } = elide(&turn) else {
            panic!();
        };
        assert!(raw.is_none());
        let content = calls[0].args["files"][0]["content"].as_str().unwrap();
        assert!(content.chars().count() < 400 && content.contains("省きました"));
        let part = FilePart {
            name: "q7xk2mvp.png".into(),
            mime: "image/png".into(),
            kind: Kind::Image,
            size: 10,
            hash: "h".into(),
            path: "p".into(),
            data: None,
            text: None,
            note: None,
        };
        assert_eq!(
            elide(&Turn::Files(vec![part])),
            Turn::User("（前に添えたファイル: q7xk2mvp.png。中身は省きました）".into())
        );
    }

    #[test]
    fn overflow_errors_from_each_service_are_recognized() {
        for error in [
            "サーバーが返事の途中でエラーを返しました。Your input exceeds the context window of this model. Please adjust your input and try again.",
            "サーバーがエラーを返しました（400）。prompt is too long: 215000 tokens > 200000 maximum",
            "This model's maximum context length is 128000 tokens. However, your messages resulted in 130000 tokens.",
            "The input token count (1234567) exceeds the maximum number of tokens allowed (1048576).",
            "the request exceeds the available context size, try increasing it",
        ] {
            assert!(is_overflow(error), "{error}");
        }
        assert!(!is_overflow("サーバーがエラーを返しました（429）。"));
    }

    #[test]
    fn the_window_is_learned_from_the_error() {
        learn(
            "q7xk2mvp",
            "prompt is too long: 400000 tokens > 300000 maximum",
            200_000,
        );
        assert_eq!(learned_window("q7xk2mvp"), Some(300_000));
        assert_eq!(learned_budget("q7xk2mvp"), Some(142_500));
        learn("y9fz3wqd", "maximum context length is 128000 tokens. However, your messages resulted in 160000 tokens", 100_000);
        assert_eq!(learned_window("y9fz3wqd"), Some(128_000));
        assert_eq!(learned_budget("y9fz3wqd"), Some(76_000));
        learn(
            "k3vn8rtc",
            "Your input exceeds the context window of this model.",
            300_000,
        );
        assert_eq!(learned_window("k3vn8rtc"), None);
        assert_eq!(learned_budget("k3vn8rtc"), Some(255_000));
        learn(
            "k3vn8rtc",
            "Your input exceeds the context window of this model.",
            250_000,
        );
        assert_eq!(learned_budget("k3vn8rtc"), Some(191_250));
    }

    #[test]
    fn known_models_have_their_windows() {
        assert_eq!(known_window("claude-opus-5-5", false), Some(1_000_000));
        assert_eq!(known_window("claude-haiku-4-5", false), Some(200_000));
        assert_eq!(known_window("claude-fable-5-2", false), Some(1_000_000));
        assert_eq!(known_window("gpt-6.2-sol", true), Some(272_000));
        assert_eq!(known_window("gpt-6.2-sol", false), Some(1_050_000));
        assert_eq!(known_window("q7xk2mvp", false), None);
    }

    #[test]
    fn the_meter_reads_like_the_usage() {
        assert_eq!(meter_text(5_012, None), "5K");
        assert_eq!(meter_text(5_412, Some(1_000_000)), "5.4K / 1M 1%");
        assert_eq!(meter_text(136_000, Some(272_000)), "136K / 272K 50%");
        assert_eq!(meter_text(812, Some(200_000)), "812 / 200K 1%");
    }

    #[test]
    fn many_old_topics_are_put_together_in_the_index() {
        let turns = talk(200);
        let index = digest(&turns, 300, 0, false);
        assert!(
            tokens_of(&index) <= 300 + tokens_of(SUMMARY_HEAD),
            "{index}"
        );
        assert!(index.contains("ほか"));
        assert!(index.ends_with("n796–n799 q7xk2mvp 199"));
        let current = digest(&turns[..797], 2_000, 0, true);
        assert!(current.contains("今の依頼（n796）:\nq7xk2mvp 199"));
    }

    fn read_skill(id: &str, body: &str) -> [Turn; 2] {
        let output = json!([{"id": id, "name": format!("n{id}"), "body": body}]).to_string();
        [
            Turn::User("吾輩は猫である".into()),
            Turn::Tool {
                id: "t1".into(),
                name: "list_ai_skills".into(),
                output,
                is_error: false,
            },
        ]
    }

    #[test]
    fn each_skill_that_was_read_is_held_on_its_own() {
        let first = read_skill("q7xk2m", "吾輩は猫である");
        let second = read_skill("t4hz9w", "名前はまだ無い");
        let held = skills_in(&[first, second].concat());
        let ids: Vec<&Value> = held.iter().map(|skill| &skill["id"]).collect();
        assert_eq!(ids, ["q7xk2m", "t4hz9w"]);
    }

    #[test]
    fn a_skill_is_given_once_and_again_only_when_it_changed() {
        let held = skills_in(&read_skill("q7xk2m", "名前はまだ無い"));
        let output = |body: &str| json!([{"id": "q7xk2m", "name": "h3", "body": body}]).to_string();
        let again = skills_once(&held, "list_ai_skills", output("名前はまだ無い"));
        assert!(!again.contains("名前はまだ無い"), "{again}");
        assert!(again.contains("前に読んだ中身と同じ"), "{again}");
        let changed = output("どこで生れたか");
        assert_eq!(
            skills_once(&held, "list_ai_skills", changed.clone()),
            changed
        );
    }

    #[test]
    fn a_skill_that_was_read_stays_when_the_talk_is_shortened() {
        let body = "名前はまだ無い。".repeat(200);
        let mut turns = read_skill("q7xk2m", &body).to_vec();
        turns.extend(talk(200));
        for sent in [
            fit(&turns, turns_tokens(&turns) / 2).unwrap(),
            fit_from(&turns, 100_000, turns.len() - 4).unwrap(),
        ] {
            let kept = skills_in(&sent);
            assert_eq!(kept.len(), 1);
            assert_eq!(kept[0]["body"], body);
        }
        let small = fit_from(&turns, 4_000, turns.len() - 4).unwrap();
        assert!(skills_in(&small).is_empty());
        let Turn::User(head) = &small[0] else {
            panic!("{small:?}")
        };
        assert!(head.contains("読んだスキル「nq7xk2m」"), "{head}");
    }

    #[test]
    fn the_skills_of_the_workspace_stay_when_the_talk_is_shortened() {
        let told = format!("{}\n- q7xk2m", crate::tools::WORKSPACE_SKILLS_HEAD);
        let mut turns = vec![Turn::User(format!("吾輩は猫である\n\n{told}"))];
        turns.extend(talk(200));
        for sent in [
            fit_from(&turns, turns_tokens(&turns) / 2, 0).unwrap(),
            fit_from(&turns, 100_000, turns.len() - 4).unwrap(),
        ] {
            assert_eq!(workspace_skills_told(&sent), Some(told.as_str()));
        }
    }

    #[test]
    fn long_rules_are_cut_and_read_from_the_pool() {
        assert_eq!(fit_rules("吾輩は猫である。", 1_000_000), None);
        let rules = long(5_000);
        let cut = fit_rules(&rules, 100_000).unwrap();
        assert!(tokens_of(&cut) <= 15_000 + tokens_of(RULES_CUT) + 1);
        assert!(cut.ends_with(RULES_CUT));
        let skills = format!("\n\n{}\n- q7xk2m", crate::tools::SKILLS_HEAD);
        let cut = fit_rules(&format!("{rules}{skills}"), 100_000).unwrap();
        assert!(cut.ends_with(&format!("{RULES_CUT}{skills}")));
        let read: Value = serde_json::from_str(
            &read_pool(&[], &rules, &json!({"rules": true, "offset": 8})).unwrap(),
        )
        .unwrap();
        assert_eq!(read["rules_chars"], 40_000);
        assert!(read["text"]
            .as_str()
            .unwrap()
            .starts_with("吾輩は猫である。"));
    }

    #[test]
    fn the_pool_is_searched_and_read_by_number() {
        let turns = talk(3);
        let found: Value =
            serde_json::from_str(&read_pool(&turns, "", &json!({"query": "Q7XK2MVP 2"})).unwrap())
                .unwrap();
        assert_eq!(found["hits"][0]["n"], 8);
        let read: Value =
            serde_json::from_str(&read_pool(&turns, "", &json!({"from": 2, "to": 3})).unwrap())
                .unwrap();
        assert_eq!(read["turns"][0]["role"], "tool");
        assert!(read["turns"][0]["text"]
            .as_str()
            .unwrap()
            .contains("吾輩は猫である。"));
        assert_eq!(read["turns"][1]["text"], "名前はまだ無い。0");
    }

    #[test]
    fn a_range_of_the_pool_leaves_work_logs_and_earlier_reads_to_a_read_by_number() {
        let result = |name: &str, output: String| Turn::Tool {
            id: "c1".into(),
            name: name.into(),
            output,
            is_error: false,
        };
        let turns = [
            result(DELEGATE, format!("q7xk2mvp{WORK_MARK}t4hz9w")),
            result(POOL_TOOL, "w4n9zt".into()),
        ];
        let read = |args: Value| read_pool(&turns, "", &args).unwrap();
        let range = read(json!({"from": 0, "to": 1}));
        assert!(range.contains("q7xk2mvp"), "{range}");
        assert!(!range.contains("t4hz9w"), "{range}");
        assert!(!range.contains("w4n9zt"), "{range}");
        assert!(read(json!({"from": 0})).contains("t4hz9w"));
        assert!(read(json!({"from": 1})).contains("w4n9zt"));
        assert!(read(json!({"query": "w4n9zt"})).contains("\"hits\":[]"));
    }

    #[test]
    fn a_read_of_a_range_stays_brief_when_it_goes_on_into_the_last_turn() {
        let turns = vec![
            Turn::User("q".repeat(POOL_READ_CHARS)),
            Turn::Tool {
                id: "h3".into(),
                name: DELEGATE.into(),
                output: format!("q7xk2mvp{WORK_MARK}t4hz9w"),
                is_error: false,
            },
        ];
        let read = |args: Value| -> Value {
            serde_json::from_str(&read_pool(&turns, "", &args).unwrap()).unwrap()
        };
        let first = read(json!({"from": 0, "to": 1}));
        assert_eq!(
            first["next"],
            json!({"from": 1, "to": 1, "offset": 0, "brief": true})
        );
        let rest = read(first["next"].clone())["turns"][0]["text"].to_string();
        assert!(rest.contains("q7xk2mvp"), "{rest}");
        assert!(!rest.contains("t4hz9w"), "{rest}");
    }

    #[test]
    fn a_read_of_the_pool_that_is_cut_tells_where_to_go_on() {
        let turns = vec![
            Turn::User("q".repeat(POOL_READ_CHARS + 7)),
            Turn::User("k3vn8rtc".into()),
        ];
        let read = |args: Value| -> Value {
            serde_json::from_str(&read_pool(&turns, "", &args).unwrap()).unwrap()
        };
        let first = read(json!({"from": 0, "to": 1}));
        assert_eq!(first["turns"].as_array().unwrap().len(), 1);
        assert_eq!(
            first["next"],
            json!({"from": 0, "to": 1, "offset": POOL_READ_CHARS})
        );
        let rest = read(first["next"].clone());
        assert_eq!(rest["turns"][0]["text"], "q".repeat(7));
        assert_eq!(rest["turns"][1]["text"], "k3vn8rtc");
        assert_eq!(rest.get("next"), None);
    }

    #[test]
    fn the_pool_answers_a_call_without_a_query_or_with_loose_numbers() {
        let turns = talk(3);
        let read = |args: Value| -> Vec<u64> {
            let told: Value = serde_json::from_str(&read_pool(&turns, "", &args).unwrap()).unwrap();
            let rows = told["turns"].as_array().unwrap().iter();
            rows.map(|row| row["n"].as_u64().unwrap()).collect()
        };
        let all: Vec<u64> = (0..12).collect();
        assert_eq!(read(json!({})), all);
        assert_eq!(read(json!({"query": " "})), all);
        assert_eq!(read(json!({"to": 2})), [2]);
        assert_eq!(read(json!({"from": "3", "to": 1})), [1, 2, 3]);
        assert_eq!(read(json!({"from": 10, "to": 90})), [10, 11]);
        let long = talk(40);
        let told: Value = serde_json::from_str(&read_pool(&long, "", &json!({})).unwrap()).unwrap();
        assert_eq!(told["turns"].as_array().unwrap().last().unwrap()["n"], 159);
        assert_eq!(
            read_pool(&[], "", &json!({})).unwrap(),
            "{\"total\":0,\"turns\":[]}"
        );
    }

    #[test]
    fn a_pool_over_its_size_shortens_the_oldest_turns() {
        let mut turns = vec![
            Turn::Tool {
                id: "c1".into(),
                name: "get_artifact".into(),
                output: "吾".repeat(POOL_TOKENS as usize),
                is_error: false,
            },
            Turn::User("q7xk2mvp".into()),
        ];
        assert!(shrink_pool(&mut turns));
        assert!(turns_tokens(&turns) <= POOL_TOKENS);
        assert_eq!(turns[1], Turn::User("q7xk2mvp".into()));
        assert!(!shrink_pool(&mut turns));
    }

    #[test]
    fn what_is_sent_is_counted_by_part() {
        let system = format!(
            "q7xk2mvp\n\n{}\n{}",
            crate::tools::SKILLS_HEAD,
            "y9fz3wqd".repeat(10)
        );
        let tool = |name: &'static str| ToolDef {
            name: name.into(),
            description: "k3vn8rtc".into(),
            schema: json!({}),
        };
        let mut turns = talk(12);
        if let Turn::User(text) = &mut turns[44] {
            text.push_str(&crate::tools::turn_note("w2hd5qpe", "", ""));
        }
        turns.push(Turn::Files(Vec::new()));
        let room = turns_tokens(&turns) / 12;
        let sent = fit(&turns, room).unwrap();
        let sizes = parts(
            &system,
            &[tool("q7xk2mvp"), tool("y9fz3wqd"), tool("w2hd5qpe")],
            &["y9fz3wqd".into(), "w2hd5qpe".into()],
            &sent,
        );
        let size = |part: Part| sizes[part as usize];
        assert_eq!(size(Part::System), tokens_of("q7xk2mvp"));
        assert_eq!(size(Part::Skills), tokens_of(&system["q7xk2mvp".len()..]));
        assert_eq!(size(Part::Plugins), size(Part::Tools) * 2);
        assert!(size(Part::Index) > tokens_of(SUMMARY_HEAD));
        assert_eq!(
            size(Part::Notes),
            tokens_of(&crate::tools::turn_note("w2hd5qpe", "", ""))
        );
        assert!(size(Part::Talk) > 0);
        assert!(size(Part::Results) > size(Part::Talk));
        assert_eq!(size(Part::Files), 0);
        assert_eq!(
            sizes.iter().sum::<u64>(),
            fixed_tokens(
                &system,
                &[tool("q7xk2mvp"), tool("y9fz3wqd"), tool("w2hd5qpe")]
            ) + turns_tokens(&sent)
        );
    }

    #[test]
    fn plugin_tools_listed_by_name_are_counted_as_plugins() {
        let tool = |name: &'static str| ToolDef {
            name: name.into(),
            description: "吾輩は猫である。".into(),
            schema: json!({}),
        };
        let offered = crate::toolbox::offered(vec![tool("list_tasks"), tool("y9fz3wqd")]);
        let sizes = parts("", &offered, &["y9fz3wqd".into()], &[]);
        assert_eq!(
            sizes[Part::Plugins as usize],
            tokens_of("y9fz3wqd: 吾輩は猫である。") + 1
        );
        assert_eq!(sizes.iter().sum::<u64>(), tool_tokens(&offered));
    }

    #[test]
    fn the_context_size_spreads_what_the_service_told_over_the_parts() {
        let size = ContextSize::new(5_400, Some(1_000_000), &[100, 0, 300, 0, 0, 0, 500, 100, 0]);
        assert_eq!(size.text(), "5.4K / 1M 1%");
        assert_eq!(
            size.parts,
            vec![
                (Part::System, 540),
                (Part::Tools, 1_620),
                (Part::Talk, 2_700),
                (Part::Results, 540)
            ]
        );
        assert_eq!(size.share(500_000), 0.5);
        let unknown = ContextSize::new(812, None, &[812, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(unknown.text(), "812");
        assert_eq!(unknown.share(812), 1.0);
    }

    #[test]
    fn a_conversation_squeezed_on_request_keeps_only_the_index_and_the_last_message() {
        let mut turns = talk(6);
        turns.push(Turn::User("w2hd5qpe".into()));
        let point = squeeze_point(&turns);
        assert_eq!(point, 24);
        let room = turns_tokens(&turns) * 2;
        let unsqueezed = fit_from(&turns, room, 0).unwrap();
        assert_eq!(unsqueezed.len(), turns.len());
        let sent = fit_from(&turns, room, point).unwrap();
        assert_eq!(sent.len(), 1);
        let Turn::User(text) = &sent[0] else {
            panic!("{sent:?}");
        };
        assert!(text.starts_with(SUMMARY_HEAD), "{text}");
        assert!(text.contains("\nn0–n3 q7xk2mvp 0\n"), "{text}");
        assert!(text.ends_with("\n\nw2hd5qpe"), "{text}");
        assert!(turns_tokens(&sent) * 10 < turns_tokens(&turns));
        let mut later = turns.clone();
        later.push(Turn::Assistant {
            text: "名前はまだ無い。".into(),
            calls: Vec::new(),
            raw: None,
        });
        later.push(Turn::User("k3vn8rtc".into()));
        let again = fit_from(&later, room, point).unwrap();
        assert_eq!(again[0], sent[0]);
        assert_eq!(again.len(), 3);
    }

    #[test]
    fn what_was_squeezed_stays_out_when_the_rest_outgrows_the_room() {
        let mut turns = talk(6);
        let point = turns.len();
        let said = || Turn::Assistant {
            text: "名前はまだ無い。".into(),
            calls: Vec::new(),
            raw: None,
        };
        turns.push(Turn::User("w2hd5qpe".into()));
        turns.push(Turn::Assistant {
            text: String::new(),
            calls: vec![call("k3", "get_artifact", json!({"id": "y9fz3wqd"}))],
            raw: None,
        });
        turns.push(Turn::Tool {
            id: "k3".into(),
            name: "get_artifact".into(),
            output: long(20_000),
            is_error: false,
        });
        turns.extend([said(), Turn::User("k3vn8rtc".into()), said()]);
        turns.extend([Turn::User("zr4n8wdc".into()), said()]);
        let sent = shortened(&turns, 30_000, point).unwrap();
        assert!(turns_tokens(&sent) <= 30_000);
        let old = |t: &Turn| matches!(t, Turn::Tool { id, .. } if id == "c0");
        assert!(!sent.iter().any(old));
    }

    #[test]
    fn a_note_of_the_app_is_not_taken_for_the_request() {
        let mut turns = talk(2);
        turns.push(Turn::User("w2hd5qpe".into()));
        let point = turns.len() - 1;
        turns.push(Turn::Assistant {
            text: "名前はまだ無い。".into(),
            calls: Vec::new(),
            raw: None,
        });
        turns.push(Turn::User(crate::wire::CONTINUE.into()));
        assert_eq!(squeeze_point(&turns), point);
    }

    #[test]
    fn the_index_of_the_squeezed_part_takes_a_tenth_of_the_room() {
        let turns = talk(40);
        let squeezed = turns.len() - 1;
        let expected = digest(&turns[..squeezed], 60, 150, false);
        assert_ne!(expected, digest(&turns[..squeezed], 6000, 150, false));
        let out = shortened(&turns, 600, squeezed).unwrap();
        assert!(matches!(&out[0], Turn::User(text) if text.starts_with(&expected)));
    }

    #[test]
    fn older_topics_are_grouped_in_pairs_first_when_the_index_is_over_its_room() {
        let text = |i: usize| format!("q7xk2mvpw3n8zt5r{i}");
        let found: Vec<(usize, usize, String)> = (0..14).map(|i| (i, i, text(i))).collect();
        let mut lines = vec![
            format!("n0–n1 {} ほか 1 件", text(0)),
            format!("n2–n3 {} ほか 1 件", text(2)),
        ];
        lines.extend((4..14).map(|i| format!("n{i}–n{i} {}", text(i))));
        let index = lines.join("\n");
        assert_eq!(
            digest_of(&[], &found, tokens_of(&index), 0),
            format!("{SUMMARY_HEAD}\n{index}")
        );
    }

    #[test]
    fn room_is_left_for_the_memo_when_the_talk_is_shortened() {
        let memo = format!("{}{}{}", memo::OPEN, long(600), memo::CLOSE);
        let mut turns = talk(40);
        turns.push(Turn::User("k3vn8rtc".into()));
        turns.push(Turn::Assistant {
            text: memo.clone(),
            calls: Vec::new(),
            raw: None,
        });
        let room = turns_tokens(&turns) / 4;
        let sent = fit(&turns, room).unwrap();
        let needed = turns_tokens(&sent) + tokens_of(&memo);
        assert!(needed <= room, "{needed} > {room}");
    }
}
