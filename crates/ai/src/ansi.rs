use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Color {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
    BrightBlack,
    BrightRed,
    BrightGreen,
    BrightYellow,
    BrightBlue,
    BrightMagenta,
    BrightCyan,
    BrightWhite,
}

impl Color {
    const ALL: [Color; 16] = [
        Color::Black,
        Color::Red,
        Color::Green,
        Color::Yellow,
        Color::Blue,
        Color::Magenta,
        Color::Cyan,
        Color::White,
        Color::BrightBlack,
        Color::BrightRed,
        Color::BrightGreen,
        Color::BrightYellow,
        Color::BrightBlue,
        Color::BrightMagenta,
        Color::BrightCyan,
        Color::BrightWhite,
    ];
}

pub type Span = (Range<usize>, Color);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct State {
    color: Option<Color>,
    bright: bool,
}

pub fn parse(line: &str, state: &mut State) -> (String, Vec<Span>) {
    let mut text = String::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut chars = line.chars().peekable();
    let push = |text: &mut String, spans: &mut Vec<Span>, c: char, state: &State| {
        let start = text.len();
        text.push(c);
        if let Some(color) = state.color {
            let color = if state.bright {
                Color::ALL[(color as usize % 8) + 8]
            } else {
                color
            };
            match spans.last_mut() {
                Some((range, last)) if *last == color && range.end == start => {
                    range.end = text.len()
                }
                _ => spans.push((start..text.len(), color)),
            }
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek().is_some() {
                    text.clear();
                    spans.clear();
                }
            }
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    let mut params = String::new();
                    let mut last = None;
                    for c in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&c) {
                            last = Some(c);
                            break;
                        }
                        params.push(c);
                    }
                    if last == Some('m') {
                        apply_sgr(&params, state);
                    }
                }
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' {
                            break;
                        }
                        if c == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                Some(_) | None => {}
            },
            '\t' => {
                let width = 8 - text.chars().count() % 8;
                for _ in 0..width {
                    push(&mut text, &mut spans, ' ', state);
                }
            }
            c if c.is_control() => {}
            c => push(&mut text, &mut spans, c, state),
        }
    }
    (text, spans)
}

fn apply_sgr(params: &str, state: &mut State) {
    let mut codes = params.split(';').map(|p| p.parse::<u16>().unwrap_or(0));
    while let Some(code) = codes.next() {
        match code {
            0 => *state = State::default(),
            1 => state.bright = true,
            22 => state.bright = false,
            30..=37 => state.color = Some(Color::ALL[usize::from(code - 30)]),
            39 => state.color = None,
            90..=97 => state.color = Some(Color::ALL[usize::from(code - 90) + 8]),
            38 | 48 => match codes.next() {
                Some(5) => {
                    let n = codes.next().unwrap_or(0);
                    if code == 38 && n < 16 {
                        state.color = Some(Color::ALL[usize::from(n)]);
                    }
                }
                Some(2) => {
                    codes.nth(2);
                }
                _ => {}
            },
            _ => {}
        }
    }
}

pub fn width(c: char) -> usize {
    let c = c as u32;
    let wide = matches!(c,
        0x1100..=0x115f | 0x2e80..=0x303e | 0x3041..=0x33ff | 0x3400..=0x4dbf
        | 0x4e00..=0x9fff | 0xa000..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff
        | 0xfe30..=0xfe4f | 0xff00..=0xff60 | 0xffe0..=0xffe6
        | 0x1f300..=0x1f64f | 0x1f900..=0x1f9ff | 0x20000..=0x3fffd);
    if wide {
        2
    } else {
        1
    }
}

pub fn wrap(text: &str, columns: usize) -> Vec<Range<usize>> {
    let columns = columns.max(2);
    let mut rows = Vec::new();
    let (mut start, mut used) = (0, 0);
    for (ix, c) in text.char_indices() {
        let w = width(c);
        if used + w > columns {
            rows.push(start..ix);
            start = ix;
            used = 0;
        }
        used += w;
    }
    rows.push(start..text.len());
    rows
}

#[derive(Debug, Default)]
pub struct Rows {
    rows: VecDeque<(usize, Range<usize>)>,
    columns: usize,
    first: usize,
    end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Synced {
    pub changed: bool,
    pub dropped: usize,
}

impl Rows {
    pub fn sync<T>(
        &mut self,
        first: usize,
        lines: &[T],
        text: impl Fn(&T) -> &str,
        columns: usize,
    ) -> Synced {
        let end = first + lines.len();
        let mut synced = Synced::default();
        if columns != self.columns || first < self.first || end < self.end {
            *self = Self {
                columns,
                first,
                end: first,
                ..Self::default()
            };
            synced.changed = true;
        }
        while self.rows.front().is_some_and(|(line, _)| *line < first) {
            self.rows.pop_front();
            synced.dropped += 1;
        }
        self.first = first;
        let from = self.end.max(first);
        for (number, line) in (from..end).zip(&lines[from - first..]) {
            self.rows.extend(
                wrap(text(line), columns)
                    .into_iter()
                    .map(|range| (number, range)),
            );
        }
        self.end = end;
        synced.changed |= synced.dropped > 0 || from < end;
        synced
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn get(&self, ix: usize) -> Option<(usize, Range<usize>)> {
        self.rows.get(ix).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::{parse, wrap, Color, Rows, State, Synced};

    #[test]
    fn colors_are_split_from_the_text() {
        let mut state = State::default();
        let (text, spans) = parse("ok \u{1b}[31mエラー\u{1b}[0m done", &mut state);
        assert_eq!(text, "ok エラー done");
        assert_eq!(spans, vec![(3..12, Color::Red)]);
        assert_eq!(state, State::default());

        let (text, spans) = parse("\u{1b}[1;32mPASS", &mut state);
        assert_eq!(
            (text.as_str(), spans),
            ("PASS", vec![(0..4, Color::BrightGreen)])
        );
        let (_, spans) = parse("next", &mut state);
        assert_eq!(spans, vec![(0..4, Color::BrightGreen)]);
        let (_, spans) = parse("\u{1b}[39;22mplain \u{1b}[94mblue", &mut state);
        assert_eq!(spans, vec![(6..10, Color::BrightBlue)]);
    }

    #[test]
    fn other_escapes_are_dropped() {
        let mut state = State::default();
        let line = "\u{1b}[2K\u{1b}[1Ga\u{1b}]0;title\u{7}b\u{1b}[38;5;200mc\u{1b}[38;2;1;2;3md\u{1b}[48;5;1me";
        let (text, spans) = parse(line, &mut state);
        assert_eq!(text, "abcde");
        assert!(spans.is_empty());
        let (_, spans) = parse("\u{1b}[38;5;3my", &mut state);
        assert_eq!(spans, vec![(0..1, Color::Yellow)]);
    }

    #[test]
    fn carriage_returns_overwrite_and_tabs_align() {
        let mut state = State::default();
        assert_eq!(parse("10%\r50%\r100%", &mut state).0, "100%");
        assert_eq!(parse("windows line\r", &mut state).0, "windows line");
        assert_eq!(parse("a\tb", &mut state).0, "a       b");
        assert_eq!(parse("bell\u{7}!", &mut state).0, "bell!");
    }

    #[test]
    fn long_lines_wrap_by_columns() {
        assert_eq!(wrap("", 10), vec![0..0]);
        assert_eq!(wrap("abcdef", 4), vec![0..4, 4..6]);
        let text = "a本国民";
        assert_eq!(wrap(text, 4), vec![0..4, 4..10]);
        assert_eq!(wrap("abcd", 4), vec![0..4]);
    }

    fn rows_of(rows: &Rows) -> Vec<(usize, std::ops::Range<usize>)> {
        (0..rows.len()).filter_map(|ix| rows.get(ix)).collect()
    }

    #[test]
    fn rows_wrap_only_what_was_added() {
        let text = String::as_str;
        let mut rows = Rows::default();
        let mut lines = vec!["abcdef".to_owned(), "g".to_owned()];
        let synced = rows.sync(0, &lines, text, 4);
        assert_eq!(
            synced,
            Synced {
                changed: true,
                dropped: 0
            }
        );
        assert_eq!(rows_of(&rows), vec![(0, 0..4), (0, 4..6), (1, 0..1)]);
        assert!(!rows.sync(0, &lines, text, 4).changed);

        lines[0] = "x".to_owned();
        lines.push("hijklm".to_owned());
        assert!(rows.sync(0, &lines, text, 4).changed);
        assert_eq!(
            rows_of(&rows),
            vec![(0, 0..4), (0, 4..6), (1, 0..1), (2, 0..4), (2, 4..6)]
        );

        let kept = lines.split_off(2);
        let synced = rows.sync(2, &kept, text, 4);
        assert_eq!(
            synced,
            Synced {
                changed: true,
                dropped: 3
            }
        );
        assert_eq!(rows_of(&rows), vec![(2, 0..4), (2, 4..6)]);

        let after = vec!["n".to_owned()];
        let synced = rows.sync(5, &after, text, 4);
        assert_eq!(synced.dropped, 2);
        assert_eq!(rows_of(&rows), vec![(5, 0..1)]);

        let synced = rows.sync(5, &after, text, 2);
        assert_eq!(
            synced,
            Synced {
                changed: true,
                dropped: 0
            }
        );
        assert_eq!(rows_of(&rows), vec![(5, 0..1)]);

        let other = vec!["abc".to_owned()];
        assert!(rows.sync(0, &other, text, 2).changed);
        assert_eq!(rows_of(&rows), vec![(0, 0..2), (0, 2..3)]);
        rows.reset();
        assert!(rows.is_empty());
        assert!(rows.sync(0, &other, text, 2).changed);
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn rows_read_each_line_once_while_output_keeps_coming() {
        use std::cell::Cell;
        let reads = Cell::new(0usize);
        let mut rows = Rows::default();
        let (mut lines, mut first) = (Vec::new(), 0);
        for n in 0..20_000 {
            lines.push(format!("{n}"));
            if lines.len() > 500 {
                let extra = lines.len() - 400;
                lines.drain(..extra);
                first += extra;
            }
            rows.sync(
                first,
                &lines,
                |line: &String| {
                    reads.set(reads.get() + 1);
                    line.as_str()
                },
                80,
            );
        }
        assert_eq!(reads.get(), 20_000);
        assert_eq!(rows.len(), lines.len());
        assert_eq!(rows.get(0).map(|(line, _)| line), Some(first));
    }

    #[test]
    fn links_ended_by_the_string_terminator_keep_their_text() {
        let mut state = State::default();
        let line = "\u{1b}]8;;https://q7xk2mvp.example/\u{1b}\\恒久の平和\u{1b}]8;;\u{1b}\\ x";
        assert_eq!(parse(line, &mut state).0, "恒久の平和 x");
    }

    #[test]
    fn background_and_unknown_codes_leave_the_color_as_it_is() {
        let mut state = State::default();
        let (_, spans) = parse("\u{1b}[31;41;4mz", &mut state);
        assert_eq!(spans, vec![(0..1, Color::Red)]);
    }
}
