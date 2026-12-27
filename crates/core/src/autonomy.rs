use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Result, Store};

pub const KEY: &str = "ai.autonomy";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Auto,
    Ask,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    pub prefix: String,
    pub level: Level,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Autonomy {
    #[serde(default)]
    pub tools: BTreeMap<String, Level>,
    #[serde(default)]
    pub commands: Vec<Command>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ruled {
    pub level: Level,
    pub by_command: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Split {
    parts: Vec<Vec<String>>,
    opaque: bool,
}

const WRAPPERS: [&str; 20] = [
    "sh",
    "bash",
    "zsh",
    "fish",
    "pwsh",
    "powershell",
    "cmd",
    "wsl",
    "eval",
    "source",
    ".",
    "sudo",
    "env",
    "xargs",
    "exec",
    "nohup",
    "timeout",
    "command",
    "iex",
    "invoke-expression",
];

const ODD_QUOTES: [char; 8] = ['‘', '’', '‚', '‛', '“', '”', '„', '＇'];

fn split(line: &str) -> Split {
    let mut split = Split::default();
    let mut words: Vec<String> = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        if let Some(open) = quote {
            if c == open {
                quote = None;
                continue;
            }
            if open == '"' {
                let substitutes = c == '`' || (c == '$' && matches!(next, Some('(' | '{')));
                let escapes = c == '\\' && next == Some('"');
                split.opaque |= substitutes || escapes;
            }
            word.get_or_insert_default().push(c);
            continue;
        }
        match c {
            '\'' | '"' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            ' ' | '\t' => words.extend(word.take()),
            ';' | '&' | '|' | '\n' | '\r' | '(' | ')' | '<' | '>' | '{' | '}' | '`' => {
                split.opaque |= matches!(c, '<' | '>' | '{' | '}' | '`');
                words.extend(word.take());
                if !words.is_empty() {
                    split.parts.push(std::mem::take(&mut words));
                }
            }
            _ => {
                let escapes = matches!(c, '\\' | '^')
                    && next.is_some_and(|n| n.is_whitespace() || ";&|<>()\"'".contains(n));
                let expands = c == '$' && matches!(next, Some('(' | '{'));
                let comments = c == '#' && word.is_none();
                split.opaque |= escapes || expands || comments || ODD_QUOTES.contains(&c);
                word.get_or_insert_default().push(c);
            }
        }
    }
    split.opaque |= quote.is_some();
    words.extend(word);
    if !words.is_empty() {
        split.parts.push(words);
    }
    split.opaque |= split.parts.iter().any(|part| {
        part.first()
            .is_some_and(|first| first.starts_with('-') || first.contains(['$', '=', '%']))
    });
    split
}

fn program(word: &str) -> String {
    let name = word
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(word)
        .to_lowercase();
    name.strip_suffix(".exe").map(str::to_owned).unwrap_or(name)
}

fn covers(prefix: &str, level: Level, words: &[String]) -> Option<usize> {
    let prefix: Vec<&str> = prefix.split_whitespace().collect();
    let skipped = match level {
        Level::Auto => 0,
        _ => words.iter().take_while(|word| word.contains('=')).count(),
    };
    let words = &words[skipped..];
    if prefix.is_empty() || prefix.len() > words.len() {
        return None;
    }
    let same = prefix.iter().zip(words).enumerate().all(|(at, (p, word))| {
        if at == 0 && level != Level::Auto {
            program(p) == program(word)
        } else {
            *p == word
        }
    });
    same.then_some(prefix.len())
}

impl Autonomy {
    pub fn load(store: &Store) -> Result<Self> {
        let saved = store.setting(KEY)?;
        Ok(saved
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    pub fn save(&self, store: &mut Store) -> Result<()> {
        let text = (*self != Self::default())
            .then(|| serde_json::to_string(self))
            .transpose()?;
        store.set_setting(KEY, text.as_deref())
    }

    pub fn set_tool(&mut self, name: &str, level: Option<Level>) {
        match level {
            Some(level) => self.tools.insert(name.to_owned(), level),
            None => self.tools.remove(name),
        };
    }

    pub fn set_command(&mut self, prefix: &str, level: Option<Level>) {
        let prefix = prefix.split_whitespace().collect::<Vec<_>>().join(" ");
        if prefix.is_empty() {
            return;
        }
        let at = self.commands.iter().position(|c| c.prefix == prefix);
        match (at, level) {
            (Some(at), Some(level)) => self.commands[at].level = level,
            (Some(at), None) => {
                self.commands.remove(at);
            }
            (None, Some(level)) => self.commands.push(Command { prefix, level }),
            (None, None) => {}
        }
    }

    pub fn ruled(&self, name: &str, args: &Value) -> Option<Ruled> {
        let tool = self.tools.get(name).copied();
        let whole = tool.map(|level| Ruled {
            level,
            by_command: false,
        });
        let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
        let (split, may_auto) = match name {
            "run_shell" => (split(text("command")), true),
            "terminal" if text("action") == "open" => (split(text("command")), true),
            "terminal" if text("action") == "send" => (split(text("text")), false),
            "gh" => {
                let words = args.get("args").and_then(Value::as_array);
                let words = words.into_iter().flatten().filter_map(Value::as_str);
                let part = std::iter::once("gh").chain(words).map(str::to_owned);
                let parts = vec![part.collect()];
                (
                    Split {
                        parts,
                        opaque: false,
                    },
                    true,
                )
            }
            _ => return whole,
        };
        self.weigh(&split, may_auto, whole)
    }

    fn matched(&self, words: &[String], may_auto: bool) -> Option<Level> {
        self.commands
            .iter()
            .filter(|c| may_auto || c.level != Level::Auto)
            .filter_map(|c| covers(&c.prefix, c.level, words).map(|len| (len, c.level)))
            .max_by_key(|&(len, level)| (len, level != Level::Auto, level == Level::Deny))
            .map(|(_, level)| level)
    }

    fn weigh(&self, split: &Split, may_auto: bool, whole: Option<Ruled>) -> Option<Ruled> {
        let by_command = |level| Ruled {
            level,
            by_command: true,
        };
        let mut opaque = split.opaque;
        let each: Vec<Option<Ruled>> = split
            .parts
            .iter()
            .map(|words| {
                let found = self.matched(words, may_auto);
                if found.is_none() {
                    opaque |= words
                        .first()
                        .is_some_and(|first| WRAPPERS.contains(&program(first).as_str()));
                }
                found.map(by_command).or(whole)
            })
            .collect();
        let first = |level| each.iter().flatten().find(|r| r.level == level).copied();
        if let Some(denied) = first(Level::Deny) {
            return Some(denied);
        }
        if opaque {
            return match whole {
                Some(denied) if denied.level == Level::Deny => whole,
                _ if self.commands.iter().any(|c| c.level != Level::Auto) => {
                    Some(by_command(Level::Ask))
                }
                _ => whole,
            };
        }
        if let Some(asked) = first(Level::Ask) {
            return Some(asked);
        }
        let all_auto = !each.is_empty()
            && each
                .iter()
                .all(|r| r.is_some_and(|r| r.level == Level::Auto));
        if all_auto {
            each.first().copied().flatten()
        } else {
            whole
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use Level::{Ask, Auto, Deny};

    fn rules(tools: &[(&str, Level)], commands: &[(&str, Level)]) -> Autonomy {
        let mut rules = Autonomy::default();
        for (name, level) in tools {
            rules.set_tool(name, Some(*level));
        }
        for (prefix, level) in commands {
            rules.set_command(prefix, Some(*level));
        }
        rules
    }

    fn shell(rules: &Autonomy, command: &str) -> Option<Level> {
        let ruled = rules.ruled("run_shell", &json!({ "command": command }));
        ruled.map(|r| r.level)
    }

    #[test]
    fn nothing_is_ruled_until_the_user_says_so() {
        assert_eq!(shell(&Autonomy::default(), "q7x a; y9f b"), None);
        let none = Autonomy::default().ruled("delete_task", &json!({}));
        assert_eq!(none, None);
    }

    #[test]
    fn joined_commands_go_alone_only_when_every_part_may() {
        let r = rules(&[], &[("q7x", Auto), ("y9f k2", Auto)]);
        for command in [
            "q7x",
            "q7x -a && y9f k2 b",
            "q7x; q7x | q7x",
            "(q7x)\nq7x & q7x",
        ] {
            assert_eq!(shell(&r, command), Some(Auto), "{command}");
        }
        for command in ["q7x && p3m", "y9f", "y9f k3", "q7x; y9f", "Q7X", "/a/q7x"] {
            assert_eq!(shell(&r, command), None, "{command}");
        }
        assert_eq!(shell(&r, "q7x 'a; p3m | b'"), Some(Auto));
    }

    #[test]
    fn a_line_that_cannot_be_split_is_not_run_alone() {
        let r = rules(&[], &[("q7x", Auto)]);
        for command in [
            "q7x > a",
            "q7x < a",
            "q7x $(q7x)",
            "q7x \"$(q7x)\"",
            "q7x `q7x`",
            "q7x 'a",
            "q7x # a",
            "q7x \\; a",
            "K=1 q7x",
            "bash -c q7x",
        ] {
            assert_eq!(shell(&r, command), None, "{command}");
        }
        let denying = rules(&[("run_shell", Auto)], &[("p3m", Deny)]);
        for command in ["q7x $(q7x)", "bash -c 'p3m'", "q7x # '\np3m'", "$a b"] {
            assert_eq!(shell(&denying, command), Some(Ask), "{command}");
        }
        let all = rules(&[("run_shell", Auto)], &[]);
        assert_eq!(shell(&all, "q7x $(q7x) > a"), Some(Auto));
    }

    #[test]
    fn the_finer_rule_wins() {
        let r = rules(
            &[("run_shell", Auto)],
            &[("p3m", Ask), ("p3m a", Deny), ("p3m a b", Auto)],
        );
        assert_eq!(shell(&r, "q7x"), Some(Auto));
        assert_eq!(shell(&r, "p3m c"), Some(Ask));
        assert_eq!(shell(&r, "p3m a c"), Some(Deny));
        assert_eq!(shell(&r, "p3m a b"), Some(Auto));
        assert_eq!(shell(&r, "q7x && /a/P3M.exe a"), Some(Deny));
        assert_eq!(shell(&r, "K=1 p3m a"), Some(Deny));
        let closed = rules(&[("run_shell", Deny)], &[("q7x", Auto)]);
        assert_eq!(shell(&closed, "q7x"), Some(Auto));
        assert_eq!(shell(&closed, "q7x; p3m"), Some(Deny));
        assert_eq!(shell(&closed, "q7x > a"), Some(Deny));
    }

    #[test]
    fn a_terminal_and_gh_follow_the_command_rules() {
        let r = rules(&[], &[("q7x", Auto), ("gh k2", Auto), ("p3m", Deny)]);
        let level = |name, args| r.ruled(name, &args).map(|r| r.level);
        let open = json!({"action": "open", "command": "q7x"});
        assert_eq!(level("terminal", open), Some(Auto));
        let typed = json!({"action": "send", "text": "q7x"});
        assert_eq!(level("terminal", typed), None);
        let typed = json!({"action": "send", "text": "p3m"});
        assert_eq!(level("terminal", typed), Some(Deny));
        assert_eq!(level("gh", json!({"args": ["k2", "a;b"]})), Some(Auto));
        assert_eq!(level("gh", json!({"args": ["k3"]})), None);
    }

    #[test]
    fn rules_read_back_and_clearing_them_leaves_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        let mut r = rules(&[("delete_task", Ask)], &[("  q7x   k2 ", Deny)]);
        r.save(&mut store).unwrap();
        let read = Autonomy::load(&store).unwrap();
        assert_eq!(read, r);
        assert_eq!(read.commands[0].prefix, "q7x k2");
        r.set_tool("delete_task", None);
        r.set_command("q7x k2", None);
        r.save(&mut store).unwrap();
        assert_eq!(store.setting(KEY).unwrap(), None);
    }
}
