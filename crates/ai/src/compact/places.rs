use std::collections::HashSet;

use serde_json::Value;

use super::{memo, tokens_of, TOPIC_MARK, WORK_MARK};
use crate::toolbox::{self, DELEGATE};
use crate::tools::{NOTE_HEAD, RUN_SHELL, TERMINAL};
use crate::wire::{from_app, Turn};

const PLACES_MARK: &str = "\n⟦used⟧\n";

const PATH: &str = "path: ";

const COMMAND: &str = "command: ";

const MAX_PATHS: usize = 12;

const MAX_COMMANDS: usize = 5;

const ITEM_CHARS: usize = 200;

const SAID_STEPS: u64 = 8;

const PLACE_ARGS: [&str; 4] = ["dir", "path", "url", "repository"];

const REMINDER: &str =
    "\n\n(From the app: paths and commands used for earlier requests in this chat)\n";

fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

fn is_place(word: &str) -> bool {
    let drive = matches!(word.as_bytes(), [letter, b':', b'\\' | b'/', _, ..] if letter.is_ascii_alphabetic());
    let rooted = word.starts_with('/') && word[1..].contains('/') && !word.starts_with("//");
    let file = word.split_once('/').is_some_and(|_| {
        let last = word.rsplit('/').next().unwrap_or_default();
        last.rsplit_once('.').is_some_and(|(name, kind)| {
            !name.is_empty()
                && (1..=5).contains(&kind.len())
                && kind.chars().all(|c| c.is_ascii_alphanumeric())
        })
    });
    let shared = word.len() > 2 && word.starts_with(r"\\");
    let linked = ["http://", "https://", "git@", "~/", "~\\"]
        .iter()
        .any(|head| word.len() > head.len() && word.starts_with(head));
    drive || rooted || shared || file || linked
}

fn without_particle(word: &str) -> &str {
    let mut before = ' ';
    for (at, c) in word.char_indices() {
        if before.is_ascii_graphic()
            && !matches!(before, '/' | '\\')
            && "をにでのはがへともや".contains(c)
        {
            return &word[..at];
        }
        before = c;
    }
    word
}

fn parts_words(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\''
                | '`'
                | '<'
                | '>'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | ','
                | ';'
                | '|'
                | '='
                | '*'
                | '、'
                | '。'
                | '「'
                | '」'
                | '『'
                | '』'
                | '（'
                | '）'
                | '：'
                | '・'
        )
}

fn places_in(text: &str) -> impl Iterator<Item = &str> {
    let any = b"/\\".iter().any(|sign| text.as_bytes().contains(sign)) || text.contains("git@");
    any.then_some(text)
        .into_iter()
        .flat_map(|text| text.split(parts_words))
        .map(|word| without_particle(word).trim_end_matches(['.', ':']))
        .filter(|word| is_place(word))
}

#[derive(Default)]
struct Found {
    paths: Vec<String>,
    commands: Vec<String>,
}

fn keep(list: &mut Vec<String>, item: &str, max: usize) {
    let item = clip(&item.trim().replace('\n', "; "), ITEM_CHARS);
    if !item.is_empty() && list.len() < max && !list.contains(&item) {
        list.push(item);
    }
}

impl Found {
    fn path(&mut self, path: &str) {
        if path.chars().count() <= ITEM_CHARS {
            keep(&mut self.paths, path, MAX_PATHS);
        }
    }

    fn said(&mut self, text: &str) {
        places_in(text).for_each(|path| self.path(path));
    }

    fn lines(&self) -> String {
        let paths = self.paths.iter().map(|path| format!("{PATH}{path}"));
        let commands = self.commands.iter().map(|c| format!("{COMMAND}{c}"));
        paths.chain(commands).collect::<Vec<_>>().join("\n")
    }
}

fn found(turns: &[Turn]) -> Found {
    let failed: HashSet<&str> = turns
        .iter()
        .filter_map(|turn| match turn {
            Turn::Tool {
                id, is_error: true, ..
            } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    let mut found = Found::default();
    for turn in turns.iter().rev() {
        match turn {
            Turn::User(text) if !from_app(text) => {
                found.said(text.split_once(NOTE_HEAD).map_or(text, |(words, _)| words));
            }
            Turn::Assistant { text, calls, .. } => {
                found.said(&memo::without(text));
                let done = calls.iter().filter(|c| !failed.contains(c.id.as_str()));
                for call in done.rev().map(toolbox::unwrap) {
                    if call.name == RUN_SHELL || call.name == TERMINAL {
                        let command = call.args["command"].as_str().unwrap_or_default();
                        keep(&mut found.commands, command, MAX_COMMANDS);
                    }
                    for key in PLACE_ARGS {
                        let Some(value) = call.args.get(key).and_then(Value::as_str) else {
                            continue;
                        };
                        if key == "repository" || is_place(value) {
                            found.path(value);
                        }
                    }
                }
            }
            Turn::Tool { name, output, .. } if name == DELEGATE => {
                let (report, log) = output.split_once(WORK_MARK).unwrap_or((output, ""));
                found.said(report);
                let used = log.rsplit_once(PLACES_MARK).map_or("", |(_, used)| used);
                for line in used.lines() {
                    if let Some(path) = line.strip_prefix(PATH) {
                        found.path(path);
                    } else if let Some(command) = line.strip_prefix(COMMAND) {
                        keep(&mut found.commands, command, MAX_COMMANDS);
                    }
                }
            }
            Turn::User(_) | Turn::Files(_) | Turn::Tool { .. } => {}
        }
    }
    found
}

pub fn used_log(worked: &[Turn]) -> String {
    match found(worked).lines() {
        lines if lines.is_empty() => lines,
        lines => format!("{PLACES_MARK}{lines}"),
    }
}

pub fn used_paths(turns: &[Turn]) -> Vec<String> {
    found(turns).paths
}

pub fn used_before(turns: &[Turn]) -> String {
    found(turns).lines()
}

pub fn said_talk(turns: &[Turn], room: u64) -> String {
    let said: Vec<String> = turns
        .iter()
        .filter_map(|turn| {
            let (who, text) = match turn {
                Turn::User(text) if !from_app(text) => (
                    "user",
                    text.split_once(NOTE_HEAD)
                        .map_or(text.as_str(), |(words, _)| words)
                        .to_owned(),
                ),
                Turn::Assistant { text, .. } => {
                    ("assistant", memo::without(text).replace(TOPIC_MARK, ""))
                }
                _ => return None,
            };
            let text = text.trim();
            (!text.is_empty()).then(|| format!("{who}: {text}"))
        })
        .collect();
    let sizes: Vec<u64> = said.iter().map(|line| tokens_of(line)).collect();
    let step = (room / SAID_STEPS).max(1);
    let over = sizes.iter().sum::<u64>().saturating_sub(room);
    let cut = over.div_ceil(step) * step;
    let mut passed = 0;
    let skipped = sizes
        .iter()
        .take(sizes.len().saturating_sub(1))
        .take_while(|&&size| {
            let old = passed < cut;
            passed += size;
            old
        })
        .count();
    said[skipped..].join("\n")
}

fn holds(text: &str, item: &str) -> bool {
    text.contains(item) || (text.contains('\n') && text.replace('\n', "; ").contains(item))
}

fn holds_in(value: &Value, item: &str) -> bool {
    match value {
        Value::String(text) => holds(text, item),
        Value::Array(values) => values.iter().any(|value| holds_in(value, item)),
        Value::Object(fields) => fields.values().any(|value| holds_in(value, item)),
        _ => false,
    }
}

fn shows(turn: &Turn, item: &str) -> bool {
    let item = item.strip_suffix('…').unwrap_or(item);
    match turn {
        Turn::User(text) => holds(text, item),
        Turn::Assistant { text, calls, .. } => {
            holds(text, item) || calls.iter().any(|c| holds_in(&c.args, item))
        }
        Turn::Tool { output, .. } => holds(output, item),
        Turn::Files(_) => false,
    }
}

pub fn remind(turns: &[Turn], sent: &mut [Turn]) {
    let asked = |turn: &Turn| matches!(turn, Turn::User(text) if !from_app(text));
    let at =
        |list: &[Turn]| -> Vec<usize> { (0..list.len()).filter(|&i| asked(&list[i])).collect() };
    let (kept, shown) = (at(turns), at(sent));
    let skipped = kept.len().saturating_sub(shown.len());
    for (&from, &to) in kept[skipped..]
        .iter()
        .zip(&shown[shown.len().saturating_sub(kept.len())..])
    {
        let mut found = found(&turns[..from]);
        let gone = |item: &String| !sent[..=to].iter().any(|turn| shows(turn, item));
        found.paths.retain(gone);
        found.commands.retain(gone);
        let lines = found.lines();
        if lines.is_empty() {
            continue;
        }
        if let Turn::User(text) = &mut sent[to] {
            text.push_str(REMINDER);
            text.push_str(&lines);
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::compact::without_done_tools;
    use crate::wire::ToolCall;

    fn ran(id: &str, command: &str) -> Turn {
        Turn::Assistant {
            text: String::new(),
            calls: vec![ToolCall {
                id: id.into(),
                name: RUN_SHELL.into(),
                args: json!({"command": command}),
            }],
            raw: None,
        }
    }

    fn got(id: &str, is_error: bool) -> Turn {
        Turn::Tool {
            id: id.into(),
            name: RUN_SHELL.into(),
            output: "w4n9zt".into(),
            is_error,
        }
    }

    fn said(text: &str) -> Turn {
        Turn::Assistant {
            text: text.into(),
            calls: Vec::new(),
            raw: None,
        }
    }

    #[test]
    fn paths_and_links_are_read_out_of_what_was_said() {
        let text = "G:\\q7xk\\zr4nをみて、/mnt/h5tq/y3fj と crates/w8cn/a.rs、`https://q7xk2mvp.example/x`。and/or /help 1/2";
        assert_eq!(
            places_in(text).collect::<Vec<_>>(),
            [
                "G:\\q7xk\\zr4n",
                "/mnt/h5tq/y3fj",
                "crates/w8cn/a.rs",
                "https://q7xk2mvp.example/x",
            ]
        );
    }

    #[test]
    fn only_commands_that_worked_are_kept_newest_first_up_to_the_limit() {
        let mut turns = vec![ran("f", "y9fz3wqd"), got("f", true)];
        for n in 0..=MAX_COMMANDS {
            turns.push(ran(&n.to_string(), &format!("k3vn{n}")));
            turns.push(got(&n.to_string(), false));
        }
        assert_eq!(
            used_before(&turns),
            "command: k3vn5\ncommand: k3vn4\ncommand: k3vn3\ncommand: k3vn2\ncommand: k3vn1"
        );
    }

    #[test]
    fn what_a_worker_used_is_found_again_in_its_log() {
        let worked = [ran("c1", "cd /mnt/q7xk/zr4n"), got("c1", false)];
        let report = Turn::Tool {
            id: "d1".into(),
            name: DELEGATE.into(),
            output: format!("path /mnt/h5tq/y3fj{WORK_MARK}w4n9zt{}", used_log(&worked)),
            is_error: false,
        };
        assert_eq!(
            used_before(&[report]),
            "path: /mnt/h5tq/y3fj\ncommand: cd /mnt/q7xk/zr4n"
        );
    }

    #[test]
    fn an_answered_request_still_tells_its_paths_and_commands() {
        let turns = [
            Turn::User("q7xk2mvp".into()),
            ran("c1", "git -C /mnt/q7xk/zr4n status"),
            got("c1", false),
            said("h5tq9bsm"),
            Turn::User("y3fj6ukd".into()),
        ];
        let mut sent = without_done_tools(&turns);
        remind(&turns, &mut sent);
        assert_eq!(
            sent.last(),
            Some(&Turn::User(format!(
                "y3fj6ukd{REMINDER}command: git -C /mnt/q7xk/zr4n status"
            )))
        );
        let mut whole = turns.to_vec();
        remind(&turns, &mut whole);
        assert_eq!(whole, turns);
    }

    #[test]
    fn a_command_still_in_the_request_is_not_told_again_however_it_is_written() {
        for command in [
            "k".repeat(ITEM_CHARS),
            "k".repeat(ITEM_CHARS + 1),
            "cd /mnt/q7xk/zr4n\necho \"w4n9zt\"".to_owned(),
            r"dir G:\q7xk\zr4n".to_owned(),
        ] {
            let turns = [
                Turn::User("q7xk2mvp".into()),
                ran("c1", &command),
                got("c1", false),
                Turn::User("y3fj6ukd".into()),
            ];
            let mut sent = turns.to_vec();
            remind(&turns, &mut sent);
            assert_eq!(sent, turns, "{command}");
        }
    }

    #[test]
    fn what_was_reminded_is_sent_the_same_on_the_next_request() {
        let mut turns = vec![
            Turn::User("q7xk2mvp".into()),
            ran("c1", "git -C /mnt/q7xk/zr4n status"),
            got("c1", false),
            said("h5tq9bsm"),
            Turn::User("y3fj6ukd".into()),
        ];
        let sent = |turns: &[Turn]| {
            let mut sent = without_done_tools(turns);
            remind(turns, &mut sent);
            sent
        };
        let before = sent(&turns);
        turns.extend([said("k3vn8rtc"), Turn::User("zr4n8wdc".into())]);
        assert_eq!(sent(&turns)[..before.len()], before);
    }

    #[test]
    fn the_talk_is_told_whole_without_the_app_note_and_its_old_end_goes_first() {
        let turns = [
            Turn::User("k3vn8rtc".into()),
            said("zr4n8wdc"),
            Turn::User(format!("h5tq9bsm{NOTE_HEAD}w4n9zt")),
            said(&"猫".repeat(600)),
        ];
        assert_eq!(
            said_talk(&turns, 1_000),
            format!(
                "user: k3vn8rtc\nassistant: zr4n8wdc\nuser: h5tq9bsm\nassistant: {}",
                "猫".repeat(600)
            )
        );
        assert_eq!(
            said_talk(&turns, 610),
            format!("assistant: {}", "猫".repeat(600))
        );
    }
}
