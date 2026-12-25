use crate::wire::CURSOR_FENCE;
use std::ops::Range;

struct Open {
    mark: char,
    len: usize,
    start: usize,
    filled: bool,
}

fn inside_quote(line: &str) -> &str {
    line.trim_start_matches(|c: char| c.is_whitespace() || c == '>')
}

fn inside_list(line: &str) -> &str {
    let line = inside_quote(line);
    let number = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let after = match number.len() < line.len() {
        true => number.strip_prefix(['.', ')']),
        false => line.strip_prefix(['-', '*', '+']),
    };
    match after.filter(|after| after.starts_with([' ', '\t'])) {
        Some(after) => inside_list(after),
        None => line,
    }
}

fn run(line: &str, mark: char) -> usize {
    line.chars().take_while(|c| *c == mark).count()
}

fn opens(line: &str, start: usize) -> Option<Open> {
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let len = run(line, mark);
    let fence = len >= 3 && !(mark == '`' && line[len..].contains('`'));
    fence.then_some(Open {
        mark,
        len,
        start,
        filled: false,
    })
}

fn empty_blocks(text: &str) -> (Vec<Range<usize>>, Option<usize>) {
    let mut empty = Vec::new();
    let mut open: Option<Open> = None;
    let mut at = 0;
    for whole in text.split_inclusive('\n') {
        let line = whole.trim_end();
        let end = at + line.len();
        match open.as_mut() {
            None => {
                let line = inside_list(line);
                open = opens(line, end - line.len());
            }
            Some(block) => {
                let line = inside_quote(line);
                let len = run(line, block.mark);
                if len >= block.len && len == line.len() {
                    if !block.filled {
                        empty.push(block.start..end);
                    }
                    open = None;
                } else if !line.is_empty() {
                    block.filled = true;
                }
            }
        }
        at += whole.len();
    }
    let started = open.filter(|block| !block.filled).map(|block| block.start);
    (empty, started)
}

pub(crate) fn before_empty_start(text: &str) -> &str {
    &text[..empty_blocks(text).1.unwrap_or(text.len())]
}

pub fn without_empty(text: &str) -> String {
    let (empty, started) = empty_blocks(text);
    let mut kept = String::new();
    let mut at = 0;
    for block in empty {
        kept.push_str(&text[at..block.start]);
        at = block.end;
    }
    kept.push_str(&text[at..started.unwrap_or(text.len())]);
    kept
}

pub fn settled(text: &str) -> &str {
    let open = format!("```{CURSOR_FENCE}");
    let part = (1..open.len())
        .rev()
        .find(|len| text.ends_with(&open[..*len]))
        .unwrap_or_default();
    match part {
        0 => text.trim_end_matches('~'),
        part => text[..text.len() - part].trim_end_matches('`'),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_without_words_are_left_out_and_the_others_stay() {
        for empty in [
            "```\n```",
            "```sh\n\n```",
            "~~~\n~~~",
            "````\n \n````",
            "```",
            "```sh\n",
        ] {
            assert_eq!(without_empty(empty), "", "{empty:?}");
        }
        assert_eq!(
            without_empty("名前は\n```\n```\nまだ無い。"),
            "名前は\n\nまだ無い。"
        );
        for kept in [
            "```\nls\n```",
            "```sh\nls",
            "````\n```\n````",
            "- ```sh\n  ls\n  ```\n```\nls\n```",
            "> ```\n> ls\n> ```",
            "1. ```\n   ls\n   ```",
            "```ls```",
        ] {
            assert_eq!(without_empty(kept), kept);
        }
    }

    #[test]
    fn a_fence_that_may_become_a_tool_call_waits_for_its_name() {
        for part in ["`", "```", "```mal", "```malakt-too", "````", "~~"] {
            assert_eq!(settled(&format!("名前は{part}")), "名前は", "{part}");
        }
        assert_eq!(settled("名前は```sh"), "名前は```sh");
    }
}
