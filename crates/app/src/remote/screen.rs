use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use malakt_link::host::Line;
use malakt_term::{style, Caret, Cell, Feed, Snapshot, Terminal};
use serde_json::{json, Value};

const FRAME: Duration = Duration::from_millis(40);
const QUIET: Duration = Duration::from_millis(300);

#[derive(Default)]
struct Flags {
    dirty: bool,
    stop: bool,
}

#[derive(Default)]
struct State {
    replica: OnceLock<Terminal>,
    lost: Mutex<usize>,
    flags: Mutex<Flags>,
    wake: Condvar,
}

struct Shown {
    view: Snapshot,
    under: Vec<Value>,
    lost: usize,
}

impl State {
    fn flags(&self) -> MutexGuard<'_, Flags> {
        self.flags.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lost(&self) -> MutexGuard<'_, usize> {
        self.lost.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn feed(&self, replica: &Terminal, feed: Feed<'_>) {
        let printed = matches!(feed, Feed::Bytes(_));
        let mut lost = self.lost();
        let (back, past) = replica.scroll_lines();
        replica.feed(feed);
        let (moved, now) = replica.scroll_lines();
        if printed && back > 0 && now >= past {
            *lost += moved.saturating_sub(back).saturating_sub(now - past);
        }
    }

    fn scroll_to(&self, line: Option<usize>) {
        let Some(replica) = self.replica.get() else {
            return;
        };
        let lost = self.lost();
        let (_, past) = replica.scroll_lines();
        replica.scroll_to(line.map_or(0, |line| (*lost + past).saturating_sub(line)));
        drop(lost);
        self.touch();
    }

    fn shown(&self, replica: &Terminal) -> Shown {
        let lost = self.lost();
        let mut view = replica.snapshot();
        let more = view.offset.min(view.rows);
        let mut under = Vec::new();
        if more > 0 {
            replica.scroll_to(view.offset - more);
            let next = replica.snapshot();
            replica.scroll_to(view.offset);
            under.extend((next.rows - more..next.rows).map(|y| runs(&next, y)));
            let rows = view.rows;
            let below = |y: usize| Some(y + more).filter(|y| *y >= rows);
            view.cursor = view.cursor.or_else(|| {
                let (x, y, shape) = next.cursor?;
                Some((x, below(y)?, shape))
            });
            view.input_at = view.input_at.or_else(|| {
                let (x, y) = next.input_at?;
                Some((x, below(y)?))
            });
        }
        Shown {
            view,
            under,
            lost: *lost,
        }
    }

    fn touch(&self) {
        self.flags().dirty = true;
        self.wake.notify_one();
    }

    fn follow(self: &Arc<Self>, owner: &Terminal, watch: u64) {
        let (begin, tap) = (self.clone(), self.clone());
        owner.watch(
            watch,
            move |dump| match begin.replica.get() {
                Some(replica) => {
                    let _lost = begin.lost();
                    let (back, _) = replica.scroll_lines();
                    replica.restart(&dump);
                    replica.scroll_to(back);
                }
                None => {
                    begin
                        .replica
                        .get_or_init(|| Terminal::replica(&dump, |_| {}, |_| {}));
                }
            },
            move |feed: Feed<'_>| {
                if let Some(replica) = tap.replica.get() {
                    tap.feed(replica, feed);
                }
                tap.touch();
            },
        );
        self.touch();
    }
}

pub(super) struct Screen {
    pub run: u64,
    pub size: Option<(usize, usize)>,
    state: Arc<State>,
    owner: Weak<Terminal>,
    watch: u64,
}

impl Screen {
    pub fn start(line: Line, id: u64, run: u64, owner: &Arc<Terminal>, watch: u64) -> Self {
        let state = Arc::new(State::default());
        state.follow(owner, watch);
        let (shown, weak) = (state.clone(), Arc::downgrade(owner));
        std::thread::spawn(move || pump(&shown, &weak, watch, &line, (id, run)));
        Self {
            run,
            size: None,
            state,
            owner: Arc::downgrade(owner),
            watch,
        }
    }

    pub fn scroll_to(&self, line: Option<usize>) {
        self.state.scroll_to(line);
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.state.flags().stop = true;
        self.state.wake.notify_one();
        if let Some(owner) = self.owner.upgrade() {
            owner.unwatch(self.watch);
        }
    }
}

fn pump(state: &Arc<State>, owner: &Weak<Terminal>, watch: u64, line: &Line, at: (u64, u64)) {
    let mut sent = Sent::default();
    let mut checked = false;
    loop {
        let dirty = {
            let mut flags = state.flags();
            if !flags.dirty && !flags.stop {
                flags = if checked {
                    state.wake.wait(flags).unwrap_or_else(|e| e.into_inner())
                } else {
                    let waited = state.wake.wait_timeout(flags, QUIET);
                    waited.unwrap_or_else(|e| e.into_inner()).0
                };
            }
            if flags.stop {
                return;
            }
            std::mem::take(&mut flags.dirty)
        };
        let Some(replica) = state.replica.get() else {
            continue;
        };
        if !dirty {
            if !checked {
                checked = true;
                if let Some(owner) = owner.upgrade() {
                    if owner.check() != replica.check() && !state.flags().dirty {
                        state.follow(&owner, watch);
                    }
                }
            }
            continue;
        }
        checked = false;
        if let Some(event) = sent.next(&state.shown(replica), at) {
            if !line.push(&event) {
                return;
            }
            std::thread::sleep(FRAME);
        }
    }
}

#[derive(Default)]
struct Sent {
    rows: Vec<Value>,
    head: Value,
}

impl Sent {
    fn next(&mut self, seen: &Shown, (id, run): (u64, u64)) -> Option<Value> {
        let shown = &seen.view;
        let rows = (0..shown.rows).map(|y| runs(shown, y));
        let rows: Vec<Value> = rows.chain(seen.under.iter().cloned()).collect();
        let caret = |caret| match caret {
            Caret::Block => "block",
            Caret::Beam => "beam",
            Caret::Underline => "underline",
        };
        let head = json!({
            "cols": shown.cols,
            "rows": shown.rows,
            "more": seen.under.len(),
            "cursor": shown.cursor.map(|(x, y, shape)| json!([x, y, caret(shape)])),
            "inputAt": shown.input_at,
            "cursorWidth": shown.cursor.and_then(|(x,y,_)| shown.cells.get(y * shown.cols + x)).map(|cell| {
                if cell.style & style::WIDE != 0 { 2 } else { 1 }
            }),
            "back": shown.offset,
            "history": shown.history,
            "lost": seen.lost,
        });
        let changed: Vec<Value> = rows
            .iter()
            .enumerate()
            .filter(|(y, row)| self.rows.get(*y) != Some(*row))
            .map(|(y, row)| json!([y, row]))
            .collect();
        if changed.is_empty() && head == self.head && rows.len() == self.rows.len() {
            return None;
        }
        let mut event = head.clone();
        event["event"] = json!("screen");
        event["terminal"] = json!(id);
        event["run"] = json!(run);
        event["lines"] = json!(changed);
        self.rows = rows;
        self.head = head;
        Some(event)
    }
}

struct Run {
    x: usize,
    width: usize,
    text: String,
    fg: u32,
    bg: u32,
    style: u8,
    plain: bool,
}

const LINED: u8 = style::UNDERLINE | style::STRIKE;
const DRAWN: u8 = style::BOLD | style::ITALIC | LINED;

fn blank(cell: &Cell) -> bool {
    cell.c == ' ' && cell.style & LINED == 0
}

impl Run {
    fn takes(&self, cell: &Cell, style: u8) -> bool {
        self.bg == cell.bg
            && ((blank(cell) && self.style & LINED == 0)
                || (self.fg == cell.fg && self.style == style))
    }

    fn trim(&mut self) {
        if self.plain && self.bg == malakt_term::BACKGROUND && self.style & LINED == 0 {
            self.text.truncate(self.text.trim_end().len());
            self.width = self.text.len();
        }
    }
}

fn runs(shown: &Snapshot, y: usize) -> Value {
    let from = y * shown.cols;
    let mut runs: Vec<Run> = Vec::new();
    let cells = shown.cells.get(from..from + shown.cols).unwrap_or_default();
    for (x, cell) in cells.iter().enumerate() {
        if cell.style & style::SPACER != 0 {
            continue;
        }
        let extra = shown
            .combining
            .binary_search_by_key(&(from + x), |(at, _)| *at)
            .ok()
            .and_then(|at| shown.combining.get(at))
            .map(|(_, extra)| extra.as_str());
        let plain = extra.is_none() && (cell.c == ' ' || cell.c.is_ascii_graphic());
        let style = cell.style & DRAWN;
        match runs.last_mut() {
            Some(last) if plain && last.plain && last.takes(cell, style) => {
                last.text.push(cell.c);
                last.width += 1;
            }
            _ => runs.push(Run {
                x,
                width: if cell.style & style::WIDE != 0 { 2 } else { 1 },
                text: cell.c.to_string() + extra.unwrap_or_default(),
                fg: cell.fg,
                bg: cell.bg,
                style,
                plain,
            }),
        }
    }
    let wrapped = cells.last().map_or(0, |cell| cell.style & style::WRAPPED);
    if let Some(last) = runs.last_mut() {
        if wrapped == 0 {
            last.trim();
        }
        last.style |= wrapped;
    }
    runs.iter()
        .filter(|run| run.width > 0)
        .map(|run| json!([run.x, run.width, run.text, run.fg, run.bg, run.style]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_term::Dump;

    fn state(text: &str) -> Arc<State> {
        let dump = Dump {
            cols: 20,
            rows: 2,
            bytes: text.as_bytes().to_vec(),
        };
        let state = State::default();
        let replica = Terminal::replica(&dump, |_| {}, |_| {});
        assert!(state.replica.set(replica).is_ok());
        Arc::new(state)
    }

    #[test]
    fn a_scrolled_line_stays_when_old_lines_are_lost() {
        let state = state("q7");
        let replica = state.replica.get().unwrap();
        let print = |from: usize, count: usize| {
            let lines: String = (from..from + count).map(|n| format!("\r\n{n}")).collect();
            state.feed(replica, Feed::Bytes(lines.as_bytes()));
        };
        let seen = || {
            let Shown { view, lost, .. } = state.shown(replica);
            let first = texts(&runs(&view, 0)).first().unwrap().2.clone();
            (first, lost + view.history - view.offset)
        };
        print(0, 100);
        state.scroll_to(Some(90));
        assert_eq!(seen(), ("89".to_owned(), 90));
        print(100, malakt_term::SCROLLBACK - 50);
        assert_eq!(seen(), ("89".to_owned(), 90));
        print(0, 20);
        assert_eq!(seen(), ("89".to_owned(), 90));
        assert_eq!(state.shown(replica).lost, 69);
        state.scroll_to(Some(120));
        assert_eq!(seen(), ("119".to_owned(), 120));
        state.scroll_to(None);
        assert_eq!(state.shown(replica).view.offset, 0);
    }

    #[test]
    fn a_scrolled_screen_carries_the_lines_right_under_it() {
        let state = state("0\r\n1\r\n2\r\n3\r\n4\r\n5");
        let replica = state.replica.get().unwrap();
        let mut sent = Sent::default();
        let mut seen = |line| {
            state.scroll_to(line);
            let next = sent.next(&state.shown(replica), (7, 0)).unwrap();
            let lines = next["lines"].as_array().unwrap().iter();
            let lines: Vec<(u64, String)> = lines
                .map(|line| (line[0].as_u64().unwrap(), texts(&line[1])[0].2.clone()))
                .collect();
            (next["back"].clone(), next["more"].clone(), lines)
        };
        let lines = |of: &[(u64, &str)]| -> Vec<(u64, String)> {
            of.iter()
                .map(|(y, text)| (*y, (*text).to_owned()))
                .collect()
        };
        assert_eq!(
            seen(Some(1)),
            (
                json!(3),
                json!(2),
                lines(&[(0, "1"), (1, "2"), (2, "3"), (3, "4")])
            )
        );
        assert_eq!(
            seen(Some(3)),
            (json!(1), json!(1), lines(&[(0, "3"), (1, "4"), (2, "5")]))
        );
        assert_eq!(
            seen(None),
            (json!(0), json!(0), lines(&[(0, "4"), (1, "5")]))
        );
    }

    #[test]
    fn a_scrolled_screen_keeps_the_cursor_in_the_lines_under_it() {
        let state = state("0\r\n1\r\n2\r\n3\r\n4\r\n5");
        let replica = state.replica.get().unwrap();
        state.scroll_to(Some(3));
        let next = Sent::default().next(&state.shown(replica), (7, 0)).unwrap();
        assert_eq!(next["cursor"], json!([1, 2, "block"]));
        assert_eq!(next["inputAt"], json!([1, 2]));
        assert!(next["cursorWidth"].is_null());
    }

    fn drawn(text: &str) -> Shown {
        let dump = Dump {
            cols: 20,
            rows: 2,
            bytes: text.as_bytes().to_vec(),
        };
        Shown {
            view: Terminal::replica(&dump, |_| {}, |_| {}).snapshot(),
            under: Vec::new(),
            lost: 0,
        }
    }

    fn texts(row: &Value) -> Vec<(u64, u64, String)> {
        row.as_array()
            .unwrap()
            .iter()
            .map(|run| {
                (
                    run[0].as_u64().unwrap(),
                    run[1].as_u64().unwrap(),
                    run[2].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn a_row_is_sent_as_runs_with_wide_characters_apart() {
        let shown = drawn("ab \x1b[31mcd\x1b[0m 猫だe").view;
        assert_eq!(
            texts(&runs(&shown, 0)),
            [
                (0, 3, "ab ".to_owned()),
                (3, 3, "cd ".to_owned()),
                (6, 2, "猫".to_owned()),
                (8, 2, "だ".to_owned()),
                (10, 1, "e".to_owned()),
            ]
        );
        assert_eq!(runs(&shown, 1), json!([]));
    }

    #[test]
    fn input_survives_hidden_cursors_and_width_belongs_to_one_cell() {
        let mut sent = Sent::default();
        let row = sent.next(&drawn("k7猫\r"), (7, 0)).unwrap();
        assert_eq!(row["cursorWidth"], 1);
        assert_eq!(row["inputAt"], json!([0, 0]));
        let wide = sent.next(&drawn("k7猫\r\x1b[2C"), (7, 0)).unwrap();
        assert_eq!(wide["cursorWidth"], 2);
        assert_eq!(wide["lines"], json!([]));
        let hidden = sent.next(&drawn("k7猫\r\x1b[?25l\x1b[C"), (7, 0)).unwrap();
        assert!(hidden["cursor"].is_null());
        assert_eq!(hidden["inputAt"], json!([1, 0]));
        assert_eq!(hidden["lines"], json!([]));
    }

    #[test]
    fn only_the_rows_that_changed_are_sent() {
        let mut sent = Sent::default();
        let first = sent.next(&drawn("ab\r\ncd"), (7, 0)).unwrap();
        assert_eq!(first["terminal"], 7);
        assert_eq!(first["lines"].as_array().unwrap().len(), 2);
        assert_eq!(first["cursor"], json!([2, 1, "block"]));
        assert!(sent.next(&drawn("ab\r\ncd"), (7, 0)).is_none());
        let next = sent.next(&drawn("ab\r\nce"), (7, 0)).unwrap();
        let lines = next["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0][0], 1);
        assert_eq!(texts(&lines[0][1]), [(0, 2, "ce".to_owned())]);
    }

    #[test]
    fn a_line_that_goes_on_to_the_next_is_marked_and_keeps_its_spaces() {
        let state = state("q7xk2mvpq7xk2mvpq7  w3");
        let shot = state.replica.get().unwrap().snapshot();
        let first = runs(&shot, 0);
        assert_eq!(first[0][1], json!(20));
        assert_eq!(first[0][5], json!(style::WRAPPED));
        assert_eq!(runs(&shot, 1)[0][5], json!(0));
    }
}
