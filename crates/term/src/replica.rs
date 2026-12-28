use std::fmt::Write as _;
use std::hash::{Hash, Hasher};

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags, Hyperlink};
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feed<'a> {
    Bytes(&'a [u8]),
    Resize { cols: usize, rows: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    Write {
        bytes: Vec<u8>,
        typed: bool,
    },
    Resize {
        cols: usize,
        rows: usize,
        cell: (u16, u16),
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Dump {
    pub cols: usize,
    pub rows: usize,
    pub bytes: Vec<u8>,
}

const STYLE: Flags = Flags::INVERSE
    .union(Flags::BOLD)
    .union(Flags::ITALIC)
    .union(Flags::ALL_UNDERLINES)
    .union(Flags::DIM)
    .union(Flags::HIDDEN)
    .union(Flags::STRIKEOUT);

#[derive(PartialEq)]
struct Pen {
    fg: Color,
    bg: Color,
    flags: Flags,
    underline: Option<Color>,
}

impl Pen {
    fn of(cell: &Cell) -> Self {
        Self {
            fg: cell.fg,
            bg: cell.bg,
            flags: cell.flags & STYLE,
            underline: cell.underline_color(),
        }
    }

    fn plain() -> Self {
        Self {
            fg: Color::Named(NamedColor::Foreground),
            bg: Color::Named(NamedColor::Background),
            flags: Flags::empty(),
            underline: None,
        }
    }

    fn sgr(&self, out: &mut String) {
        out.push_str("\x1b[0");
        for (flag, code) in [
            (Flags::BOLD, "1"),
            (Flags::DIM, "2"),
            (Flags::ITALIC, "3"),
            (Flags::INVERSE, "7"),
            (Flags::HIDDEN, "8"),
            (Flags::STRIKEOUT, "9"),
        ] {
            if self.flags.contains(flag) {
                out.push(';');
                out.push_str(code);
            }
        }
        let underline = if self.flags.contains(Flags::DOUBLE_UNDERLINE) {
            Some("4:2")
        } else if self.flags.contains(Flags::UNDERCURL) {
            Some("4:3")
        } else if self.flags.contains(Flags::DOTTED_UNDERLINE) {
            Some("4:4")
        } else if self.flags.contains(Flags::DASHED_UNDERLINE) {
            Some("4:5")
        } else if self.flags.contains(Flags::UNDERLINE) {
            Some("4")
        } else {
            None
        };
        if let Some(code) = underline {
            out.push(';');
            out.push_str(code);
        }
        color(self.fg, 30, 90, 38, out);
        color(self.bg, 40, 100, 48, out);
        if let Some(underline) = self.underline {
            color(underline, 0, 0, 58, out);
        }
        out.push('m');
    }
}

fn color(color: Color, base: u8, bright: u8, ext: u8, out: &mut String) {
    match color {
        Color::Named(named) => {
            let n = named as usize;
            if base > 0 && n < 8 {
                let _ = write!(out, ";{}", base as usize + n);
            } else if base > 0 && n < 16 {
                let _ = write!(out, ";{}", bright as usize + n - 8);
            }
        }
        Color::Indexed(n) => {
            let _ = write!(out, ";{ext};5;{n}");
        }
        Color::Spec(rgb) => {
            let _ = write!(out, ";{ext};2;{};{};{}", rgb.r, rgb.g, rgb.b);
        }
    }
}

fn hyperlink_osc(link: Option<&Hyperlink>, out: &mut String) {
    match link {
        Some(link) => {
            let _ = write!(out, "\x1b]8;id={};{}\x1b\\", link.id(), link.uri());
        }
        None => out.push_str("\x1b]8;;\x1b\\"),
    }
}

fn blank(cell: &Cell) -> bool {
    cell.c == ' '
        && Pen::of(cell) == Pen::plain()
        && cell.zerowidth().is_none()
        && cell.hyperlink().is_none()
}

pub(crate) fn dump<T: EventListener>(term: &Term<T>) -> Dump {
    let grid = term.grid();
    let (cols, rows) = (grid.columns(), grid.screen_lines());
    let mode = *term.mode();
    let mut out = String::new();
    let alt = mode.contains(TermMode::ALT_SCREEN);
    if alt {
        out.push_str("\x1b[?1049h");
    }
    let top = -(grid.history_size() as i32);
    let bottom = rows as i32 - 1;
    let mut pen = Pen::plain();
    let mut link: Option<Hyperlink> = None;
    for line in top..=bottom {
        let row = &grid[Line(line)];
        let wrapped = row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);
        let end = if wrapped {
            cols
        } else {
            (0..cols)
                .rev()
                .find(|&col| !blank(&row[Column(col)]))
                .map_or(0, |col| col + 1)
        };
        for col in 0..end {
            let cell = &row[Column(col)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let now = Pen::of(cell);
            if now != pen {
                now.sgr(&mut out);
                pen = now;
            }
            let here = cell.hyperlink();
            if here != link {
                hyperlink_osc(here.as_ref(), &mut out);
                link = here;
            }
            out.push(if cell.c == '\t' { ' ' } else { cell.c });
            if let Some(extra) = cell.zerowidth() {
                out.extend(extra);
            }
        }
        if !wrapped && line < bottom {
            if link.is_some() {
                hyperlink_osc(None, &mut out);
                link = None;
            }
            if pen != Pen::plain() {
                pen = Pen::plain();
                pen.sgr(&mut out);
            }
            out.push_str("\r\n");
        }
    }
    if link.is_some() {
        hyperlink_osc(None, &mut out);
    }
    let set = |out: &mut String, on: bool, code: &str| {
        let _ = write!(out, "\x1b[{code}{}", if on { 'h' } else { 'l' });
    };
    for (flag, code) in [
        (TermMode::APP_CURSOR, "?1"),
        (TermMode::ORIGIN, "?6"),
        (TermMode::LINE_WRAP, "?7"),
        (TermMode::SHOW_CURSOR, "?25"),
        (TermMode::FOCUS_IN_OUT, "?1004"),
        (TermMode::UTF8_MOUSE, "?1005"),
        (TermMode::SGR_MOUSE, "?1006"),
        (TermMode::ALTERNATE_SCROLL, "?1007"),
        (TermMode::BRACKETED_PASTE, "?2004"),
        (TermMode::INSERT, "4"),
        (TermMode::LINE_FEED_NEW_LINE, "20"),
    ] {
        set(&mut out, mode.contains(flag), code);
    }
    for (flag, code) in [
        (TermMode::MOUSE_REPORT_CLICK, "?1000"),
        (TermMode::MOUSE_DRAG, "?1002"),
        (TermMode::MOUSE_MOTION, "?1003"),
    ] {
        if mode.contains(flag) {
            set(&mut out, true, code);
        }
    }
    out.push_str(if mode.contains(TermMode::APP_KEYPAD) {
        "\x1b="
    } else {
        "\x1b>"
    });
    let style = term.cursor_style();
    let shape = match style.shape {
        CursorShape::Underline => 3,
        CursorShape::Beam => 5,
        _ => 1,
    } + u8::from(!style.blinking);
    let _ = write!(out, "\x1b[{shape} q");
    let cursor = &grid.cursor;
    let _ = write!(
        out,
        "\x1b[{};{}H",
        cursor.point.line.0 + 1,
        cursor.point.column.0 + 1
    );
    Pen::of(&cursor.template).sgr(&mut out);
    if let Some(link) = cursor.template.hyperlink() {
        hyperlink_osc(Some(&link), &mut out);
    }
    Dump {
        cols,
        rows,
        bytes: out.into_bytes(),
    }
}

fn color_key(color: Color) -> u32 {
    match color {
        Color::Named(named) => named as u32,
        Color::Indexed(n) => 0x1_0000 | n as u32,
        Color::Spec(rgb) => {
            0x100_0000 + ((rgb.r as u32) << 16 | (rgb.g as u32) << 8 | rgb.b as u32)
        }
    }
}

pub(crate) fn words<T: EventListener>(term: &Term<T>) -> u64 {
    #[allow(deprecated)]
    let mut hasher = std::hash::SipHasher::new();
    let grid = term.grid();
    let (cols, rows) = (grid.columns(), grid.screen_lines());
    (cols, rows, grid.history_size()).hash(&mut hasher);
    for line in 0..rows as i32 {
        let row = &grid[Line(line)];
        for col in 0..cols {
            row[Column(col)].c.hash(&mut hasher);
        }
    }
    hasher.finish()
}

pub(crate) fn check<T: EventListener>(term: &Term<T>) -> u64 {
    #[allow(deprecated)]
    let mut hasher = std::hash::SipHasher::new();
    let grid = term.grid();
    let (cols, rows) = (grid.columns(), grid.screen_lines());
    (cols, rows, grid.history_size()).hash(&mut hasher);
    for line in 0..rows as i32 {
        let row = &grid[Line(line)];
        for col in 0..cols {
            let cell = &row[Column(col)];
            (if cell.c == '\t' { ' ' } else { cell.c }).hash(&mut hasher);
            color_key(cell.fg).hash(&mut hasher);
            color_key(cell.bg).hash(&mut hasher);
            (cell.flags & (STYLE | Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER))
                .bits()
                .hash(&mut hasher);
            cell.zerowidth().hash(&mut hasher);
        }
    }
    let cursor = &grid.cursor.point;
    (cursor.line.0, cursor.column.0).hash(&mut hasher);
    let modes = TermMode::APP_CURSOR
        | TermMode::SHOW_CURSOR
        | TermMode::BRACKETED_PASTE
        | TermMode::MOUSE_MODE
        | TermMode::SGR_MOUSE
        | TermMode::ALT_SCREEN;
    (*term.mode() & modes).bits().hash(&mut hasher);
    hasher.finish()
}
