use serde::Deserialize;
use serde_json::{json, Value};

const SEPARATORS: &str = ",│`|:\"' ()[]{}<>\t";
const WRAPPED: u8 = 1 << 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Do {
    Word,
    All,
    Text,
}

#[derive(Debug, Deserialize)]
struct Piece(usize, usize, String, u8);

#[derive(Debug, Deserialize)]
pub(crate) struct Select {
    select: Do,
    lines: Vec<Vec<Piece>>,
    #[serde(default)]
    at: (usize, usize),
    #[serde(default)]
    from: (usize, usize),
    #[serde(default)]
    to: (usize, usize),
}

#[derive(Default)]
struct Row {
    cells: Vec<Option<String>>,
    wrapped: bool,
}

impl Row {
    fn new(pieces: &[Piece]) -> Self {
        let mut row = Row::default();
        for Piece(x, width, text, style) in pieces {
            row.wrapped |= style & WRAPPED != 0;
            if row.cells.len() < x + width {
                row.cells.resize(x + width, Some(" ".to_owned()));
            }
            if text.is_ascii() && text.len() == *width {
                for (at, c) in text.chars().enumerate() {
                    row.cells[x + at] = Some(c.to_string());
                }
            } else if *width > 0 {
                row.cells[*x] = Some(text.clone());
                for cell in &mut row.cells[x + 1..x + width] {
                    *cell = None;
                }
            }
        }
        row
    }

    fn head(&self, mut col: usize) -> usize {
        while col > 0 && matches!(self.cells.get(col), Some(None)) {
            col -= 1;
        }
        col
    }

    fn tail(&self, mut col: usize) -> usize {
        while matches!(self.cells.get(col + 1), Some(None)) {
            col += 1;
        }
        col
    }

    fn char(&self, col: usize) -> char {
        let cell = self.cells.get(self.head(col)).and_then(Option::as_ref);
        cell.and_then(|text| text.chars().next()).unwrap_or(' ')
    }
}

fn joins(rows: &[Row], at: (usize, usize)) -> bool {
    !SEPARATORS.contains(rows[at.0].char(at.1))
}

fn before(rows: &[Row], (row, col): (usize, usize)) -> Option<(usize, usize)> {
    if col > 0 {
        return Some((row, col - 1));
    }
    let above = rows
        .get(row.checked_sub(1)?)
        .filter(|above| above.wrapped)?;
    Some((row - 1, above.cells.len().checked_sub(1)?))
}

fn after(rows: &[Row], (row, col): (usize, usize)) -> Option<(usize, usize)> {
    if col + 1 < rows[row].cells.len() {
        return Some((row, col + 1));
    }
    (rows[row].wrapped && rows.get(row + 1).is_some()).then_some((row + 1, 0))
}

fn word(rows: &[Row], at: (usize, usize)) -> Option<((usize, usize), (usize, usize))> {
    let row = rows.get(at.0)?;
    if at.1 >= row.cells.len() || row.char(at.1) == ' ' {
        return None;
    }
    let mut from = (at.0, row.head(at.1));
    let mut to = from;
    if joins(rows, from) {
        while let Some(next) = before(rows, from).filter(|next| joins(rows, *next)) {
            from = next;
        }
        while let Some(next) = after(rows, to).filter(|next| joins(rows, *next)) {
            to = next;
        }
    }
    from.1 = rows[from.0].head(from.1);
    to.1 = rows[to.0].tail(to.1);
    Some((from, to))
}

fn all(rows: &[Row]) -> Option<((usize, usize), (usize, usize))> {
    rows.iter().enumerate().rev().find_map(|(y, row)| {
        let last = (0..row.cells.len()).rev().find(|&x| row.char(x) != ' ')?;
        Some(((0, 0), (y, row.tail(last))))
    })
}

fn text(rows: &[Row], from: (usize, usize), to: (usize, usize)) -> String {
    let mut made = String::new();
    for (y, row) in rows.iter().enumerate().take(to.0 + 1).skip(from.0) {
        let start = if y == from.0 { row.head(from.1) } else { 0 };
        let end = if y == to.0 { to.1 + 1 } else { row.cells.len() };
        let line: String = row
            .cells
            .iter()
            .take(end)
            .skip(start)
            .flatten()
            .map(String::as_str)
            .collect();
        if y == to.0 || !row.wrapped {
            made.push_str(line.trim_end());
            made.push('\n');
        } else {
            made.push_str(&line);
        }
    }
    made.trim_end().to_owned()
}

impl Select {
    pub fn run(self) -> Value {
        let rows: Vec<Row> = self.lines.iter().map(|line| Row::new(line)).collect();
        let range = match self.select {
            Do::Word => word(&rows, self.at),
            Do::All => all(&rows),
            Do::Text => return json!({"text":text(&rows, self.from, self.to)}),
        };
        range.map_or_else(|| json!({}), |(from, to)| json!({"from":from,"to":to}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(mut ask: Value) -> Value {
        ask["lines"] = json!([
            [[0, 8, "q7 /w3.k", 0]],
            [
                [0, 2, "9x", 0],
                [2, 2, "猫", 0],
                [4, 2, "で", 0],
                [6, 2, "p4", WRAPPED]
            ],
            [[0, 4, "m2 |", 0]],
        ]);
        serde_json::from_value::<Select>(ask).unwrap().run()
    }

    #[test]
    fn a_word_ends_at_a_separator() {
        let found = ask(json!({"select":"word","at":[0,4]}));
        assert_eq!(found, json!({"from":[0,3],"to":[0,7]}));
    }

    #[test]
    fn nothing_is_picked_on_a_space_or_past_the_end() {
        assert_eq!(ask(json!({"select":"word","at":[0,2]})), json!({}));
        assert_eq!(ask(json!({"select":"word","at":[2,9]})), json!({}));
    }

    #[test]
    fn a_word_goes_on_over_a_wrapped_line_and_wide_characters() {
        let found = ask(json!({"select":"word","at":[2,0]}));
        assert_eq!(found, json!({"from":[1,0],"to":[2,1]}));
    }

    #[test]
    fn wrapped_lines_are_copied_as_one() {
        let copied = ask(json!({"select":"text","from":[0,3],"to":[2,3]}));
        assert_eq!(copied, json!({"text":"/w3.k\n9x猫でp4m2 |"}));
    }

    #[test]
    fn everything_ends_at_the_last_letter() {
        assert_eq!(
            ask(json!({"select":"all"})),
            json!({"from":[0,0],"to":[2,3]})
        );
    }
}
