//! 別のプロセスに置くターミナルの写し。
//!
//! シェルと PTY は持ち主のプロセスにだけ置く。写しのプロセスは持ち主から、最初に今の中身を
//! 端末への出力の形（[`Dump`]）で受け取り、そのあとはシェルの出力をそのまま受け取って（[`Feed`]）、
//! 自分の端末で解釈する。さかのぼる・選ぶ・リンクを探すは写しの中だけで済み、持ち主に聞かない。
//! 打ったものと大きさの変化は持ち主へ送る（[`Out`]）。
//!
//! 出力を受け取り始める切れ目や、大きさを変えた切れ目で、写しが持ち主とずれることがある。
//! [`check`] の値を比べ、違えば [`Dump`] から始め直す。

use std::fmt::Write as _;
use std::hash::{Hash, Hasher};

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags, Hyperlink};
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor};

/// 持ち主から写しへ送る、シェルの続き。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feed<'a> {
    /// シェルの出力。
    Bytes(&'a [u8]),
    /// 持ち主が画面の大きさを変えた。
    Resize { cols: usize, rows: usize },
}

/// 写しから持ち主へ送るもの。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Out {
    /// シェルへの入力。`typed` は、人が打ったか。
    Write { bytes: Vec<u8>, typed: bool },
    /// 画面の大きさを変えたい。`cell` は 1 マスの幅と高さ（ピクセル）。
    Resize {
        cols: usize,
        rows: usize,
        cell: (u16, u16),
    },
}

/// 持ち主の今の中身。端末への出力の形で、新しい端末に流すと同じ画面になる。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Dump {
    pub cols: usize,
    pub rows: usize,
    pub bytes: Vec<u8>,
}

/// 色やスタイルを比べるときに見るフラグ（全角の印と折り返しの印は、文字の並びから決まる）。
const STYLE: Flags = Flags::INVERSE
    .union(Flags::BOLD)
    .union(Flags::ITALIC)
    .union(Flags::ALL_UNDERLINES)
    .union(Flags::DIM)
    .union(Flags::HIDDEN)
    .union(Flags::STRIKEOUT);

/// 1 マスの見た目（文字を除く）。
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

    /// この見た目にする SGR（いったん戻してから全部つける）。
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

/// 色の SGR を足す。`base` は 8 色、`bright` は明るい 8 色の始まり、`ext` は 256 色・RGB の番号。
/// 標準の色（前景・背景）は何も足さない（0 で戻してあるので）。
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

/// 何も書いていないマスか（標準の色の空白）。行の右の、こういうマスは書かない。
fn blank(cell: &Cell) -> bool {
    cell.c == ' '
        && Pen::of(cell) == Pen::plain()
        && cell.zerowidth().is_none()
        && cell.hyperlink().is_none()
}

/// 今の画面（さかのぼれる行も含む）・カーソル・モードを、端末への出力の形にする。
pub(crate) fn dump<T: EventListener>(term: &Term<T>) -> Dump {
    let grid = term.grid();
    let (cols, rows) = (grid.columns(), grid.screen_lines());
    let mode = *term.mode();
    let mut out = String::new();
    let alt = mode.contains(TermMode::ALT_SCREEN);
    if alt {
        // 代替画面の間は、ふだんの画面の中身は読めない。代替画面を出たあとにずれるので、
        // そのとき [`check`] で比べて始め直す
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
            // 全角の右半分と、全角が入らず次の行へ送った行末のすき間は、文字を書けば端末が作る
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
            // 行を送ると、新しい行は今の背景の色で埋まる。標準の色に戻してから送る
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
    // モード（カーソルの場所より先に。DECOM はカーソルを左上に戻す）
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
    // マウスのモードは 1 つだけ（つけると、ほかは外れる）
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
    // カーソルの場所と、このあと書く文字の見た目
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

/// 写しが持ち主と同じかを比べる値。今の画面の文字と見た目、カーソル、さかのぼれる行数、モード。
pub(crate) fn check<T: EventListener>(term: &Term<T>) -> u64 {
    // 同じプログラムの持ち主と写しで同じ値になればよい（SipHash の鍵は固定）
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
