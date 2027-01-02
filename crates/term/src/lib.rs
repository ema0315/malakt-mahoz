pub mod console;
pub mod drop;
pub mod env_path;
pub mod keys;
mod launch;
pub mod links;
pub mod place;
pub mod profile;
mod replica;
#[cfg(test)]
mod screen;
mod settle;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use alacritty_terminal::event::{Event as AlacEvent, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{self, Config, Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};

pub use drop::{drop_text, PathStyle};
pub use keys::{Action, Button, Key};
pub use links::Link;
pub use profile::Profile;
pub use replica::{Dump, Feed, Out};

mod palette;
use palette::ANSI;
pub use palette::{indexed, BACKGROUND, CURSOR, FOREGROUND, SCROLLBACK, SELECTION};

fn dim(rgb: u32) -> u32 {
    let scale = |shift: u32| ((rgb >> shift & 0xff) * 2 / 3) << shift;
    scale(16) | scale(8) | scale(0)
}

fn rgb_of(rgb: Rgb) -> u32 {
    u32::from(rgb.r) << 16 | u32::from(rgb.g) << 8 | u32::from(rgb.b)
}

fn named(color: NamedColor) -> u32 {
    use NamedColor::*;
    match color {
        Foreground | BrightForeground => FOREGROUND,
        Background => BACKGROUND,
        Cursor => CURSOR,
        DimForeground => dim(FOREGROUND),
        DimBlack => dim(ANSI[0]),
        DimRed => dim(ANSI[1]),
        DimGreen => dim(ANSI[2]),
        DimYellow => dim(ANSI[3]),
        DimBlue => dim(ANSI[4]),
        DimMagenta => dim(ANSI[5]),
        DimCyan => dim(ANSI[6]),
        DimWhite => dim(ANSI[7]),
        other => ANSI[(other as usize).min(15)],
    }
}

fn resolve(color: Color, colors: &term::color::Colors) -> u32 {
    match color {
        Color::Spec(rgb) => rgb_of(rgb),
        Color::Named(name) => colors[name].map(rgb_of).unwrap_or_else(|| named(name)),
        Color::Indexed(index) => colors[index as usize]
            .map(rgb_of)
            .unwrap_or_else(|| indexed(index)),
    }
}

fn color_at(index: usize) -> u32 {
    match index {
        0..=255 => indexed(index as u8),
        256 | 267 => FOREGROUND,
        257 | 268 => BACKGROUND,
        258 => CURSOR,
        _ => dim(FOREGROUND),
    }
}

pub mod style {
    pub const BOLD: u8 = 1;
    pub const ITALIC: u8 = 1 << 1;
    pub const UNDERLINE: u8 = 1 << 2;
    pub const STRIKE: u8 = 1 << 3;
    pub const WIDE: u8 = 1 << 4;
    pub const SPACER: u8 = 1 << 5;
    pub const SELECTED: u8 = 1 << 6;
    pub const WRAPPED: u8 = 1 << 7;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub c: char,
    pub fg: u32,
    pub bg: u32,
    pub style: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caret {
    Block,
    Underline,
    Beam,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    pub cols: usize,
    pub rows: usize,
    pub cells: Vec<Cell>,
    pub combining: Vec<(usize, String)>,
    pub cursor: Option<(usize, usize, Caret)>,
    pub input_at: Option<(usize, usize)>,
    pub offset: usize,
    pub history: usize,
}

impl Snapshot {
    pub fn line(&self, row: usize) -> String {
        let start = row * self.cols;
        let mut out = String::new();
        for (ix, cell) in self.cells[start..start + self.cols].iter().enumerate() {
            if cell.style & style::SPACER != 0 {
                continue;
            }
            out.push(cell.c);
            if let Ok(at) = self
                .combining
                .binary_search_by_key(&(start + ix), |(at, _)| *at)
            {
                out.push_str(&self.combining[at].1);
            }
        }
        out.truncate(out.trim_end().len());
        out
    }

    pub fn text(&self) -> String {
        let mut lines: Vec<String> = (0..self.rows).map(|row| self.line(row)).collect();
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines.join("\n")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Wakeup,
    Title(Option<String>),
    Copy(String),
    Bell,
    Exit(Option<i32>),
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub cols: usize,
    pub rows: usize,
}

impl Options {
    pub fn of(profile: &Profile, cwd: Option<PathBuf>) -> Self {
        let cwd = profile::start_dir(cwd.as_deref());
        Self {
            program: profile.program.clone(),
            args: profile
                .command_args(cwd.is_some())
                .into_iter()
                .chain(place::prompt_args(profile))
                .collect(),
            cwd,
            env: place::prompt_env(profile, |name| std::env::var(name).ok()),
            cols: 80,
            rows: 24,
        }
    }
}

#[derive(Clone, Copy)]
struct Size {
    cols: usize,
    rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

struct Shared {
    sender: Mutex<Option<EventLoopSender>>,
    remote: Option<Box<dyn Fn(Out) + Send + Sync>>,
    taps: Arc<settle::Taps>,
    size: Mutex<WindowSize>,
    pid: Option<u32>,
    place: Arc<Mutex<Option<String>>>,
    exited: AtomicBool,
    typed: AtomicBool,
    line_open: AtomicBool,
    unprompted: Arc<AtomicBool>,
    launch: Arc<launch::Launch>,
    first_sent: OnceLock<SystemTime>,
    on_event: Box<dyn Fn(Event) + Send + Sync>,
}

impl Shared {
    fn write(&self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        if let Some(remote) = &self.remote {
            remote(Out::Write {
                bytes,
                typed: self.typed.load(Ordering::SeqCst),
            });
            return;
        }
        if let Some(sender) = self.sender.lock().unwrap().as_ref() {
            let _ = sender.send(Msg::Input(bytes.into()));
        }
    }

    fn exit(&self, code: Option<i32>) {
        if !self.exited.swap(true, Ordering::SeqCst) {
            (self.on_event)(Event::Exit(code));
        }
    }
}

#[derive(Clone)]
struct Listener(Arc<Shared>);

impl EventListener for Listener {
    fn send_event(&self, event: AlacEvent) {
        let shared = &self.0;
        if shared.remote.is_some() {
            return;
        }
        match event {
            AlacEvent::Wakeup => (shared.on_event)(Event::Wakeup),
            AlacEvent::Title(title) => (shared.on_event)(Event::Title(Some(title))),
            AlacEvent::ResetTitle => (shared.on_event)(Event::Title(None)),
            AlacEvent::ClipboardStore(_, text) => (shared.on_event)(Event::Copy(text)),
            AlacEvent::Bell => (shared.on_event)(Event::Bell),
            AlacEvent::PtyWrite(text) => shared.write(text.into_bytes()),
            AlacEvent::ColorRequest(index, format) => {
                let rgb = color_at(index);
                let rgb = Rgb {
                    r: (rgb >> 16) as u8,
                    g: (rgb >> 8) as u8,
                    b: rgb as u8,
                };
                shared.write(format(rgb).into_bytes());
            }
            AlacEvent::TextAreaSizeRequest(format) => {
                let size = *shared.size.lock().unwrap();
                shared.write(format(size).into_bytes());
            }
            AlacEvent::ChildExit(status) => shared.exit(status.code()),
            AlacEvent::Exit => shared.exit(None),
            AlacEvent::ClipboardLoad(..)
            | AlacEvent::MouseCursorDirty
            | AlacEvent::CursorBlinkingChange => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Select {
    Chars,
    Words,
    Lines,
}

fn replica_config() -> Config {
    Config {
        scrolling_history: SCROLLBACK,
        ..Config::default()
    }
}

pub struct Terminal {
    term: Arc<FairMutex<Term<Listener>>>,
    shared: Arc<Shared>,
    parser: Option<Mutex<alacritty_terminal::vte::ansi::Processor>>,
}

#[cfg(target_os = "linux")]
fn dir_of(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

#[cfg(all(unix, not(target_os = "linux")))]
fn dir_of(pid: u32) -> Option<PathBuf> {
    let out = std::process::Command::new("lsof")
        .args(["-a", "-d", "cwd", "-Fn", "-p", &pid.to_string()])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .find_map(|line| line.strip_prefix('n'))
        .map(PathBuf::from)
}

#[cfg(all(windows, target_pointer_width = "64"))]
fn dir_of(pid: u32) -> Option<PathBuf> {
    win_dir::of(pid)
}

#[cfg(not(any(unix, all(windows, target_pointer_width = "64"))))]
fn dir_of(_pid: u32) -> Option<PathBuf> {
    None
}

#[cfg(all(windows, target_pointer_width = "64"))]
mod win_dir {
    use std::ffi::c_void;
    use std::mem::{size_of, MaybeUninit};
    use std::path::PathBuf;

    const QUERY: u32 = 0x0400;
    const VM_READ: u32 = 0x0010;
    const PARAMETERS: usize = 0x20;
    const DIR_LEN: usize = 0x38;
    const DIR_TEXT: usize = 0x40;

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryInformationProcess(
            process: *mut c_void,
            class: u32,
            info: *mut c_void,
            len: u32,
            got: *mut u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn ReadProcessMemory(
            process: *mut c_void,
            base: *const c_void,
            buffer: *mut c_void,
            size: usize,
            read: *mut usize,
        ) -> i32;
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Basic {
        exit: isize,
        peb: usize,
        affinity: usize,
        priority: isize,
        pid: usize,
        parent: usize,
    }

    unsafe fn peek<T: Copy>(process: *mut c_void, at: usize) -> Option<T> {
        let mut value = MaybeUninit::<T>::uninit();
        let mut read = 0usize;
        let ok = unsafe {
            ReadProcessMemory(
                process,
                at as *const c_void,
                value.as_mut_ptr().cast(),
                size_of::<T>(),
                &mut read,
            )
        };
        (ok != 0 && read == size_of::<T>()).then(|| unsafe { value.assume_init() })
    }

    unsafe fn read(process: *mut c_void) -> Option<PathBuf> {
        let mut basic = MaybeUninit::<Basic>::zeroed();
        let mut got = 0u32;
        let status = unsafe {
            NtQueryInformationProcess(
                process,
                0,
                basic.as_mut_ptr().cast(),
                size_of::<Basic>() as u32,
                &mut got,
            )
        };
        if status != 0 {
            return None;
        }
        let peb = unsafe { basic.assume_init() }.peb;
        let parameters: usize = unsafe { peek(process, peb + PARAMETERS) }?;
        let len: u16 = unsafe { peek(process, parameters + DIR_LEN) }?;
        let text: usize = unsafe { peek(process, parameters + DIR_TEXT) }?;
        let mut units = vec![0u16; usize::from(len) / 2];
        let mut read = 0usize;
        let ok = unsafe {
            ReadProcessMemory(
                process,
                text as *const c_void,
                units.as_mut_ptr().cast(),
                units.len() * 2,
                &mut read,
            )
        };
        if ok == 0 || read != units.len() * 2 {
            return None;
        }
        let path = String::from_utf16_lossy(&units);
        let trimmed = path.trim_end_matches('\\');
        let root = trimmed.ends_with(':');
        Some(PathBuf::from(if root { path.as_str() } else { trimmed }))
    }

    pub fn of(pid: u32) -> Option<PathBuf> {
        unsafe {
            let process = OpenProcess(QUERY | VM_READ, 0, pid);
            if process.is_null() {
                return None;
            }
            let dir = read(process);
            CloseHandle(process);
            dir
        }
    }
}

fn window_size(cols: usize, rows: usize, cell: (u16, u16)) -> WindowSize {
    WindowSize {
        num_lines: rows as u16,
        num_cols: cols as u16,
        cell_width: cell.0,
        cell_height: cell.1,
    }
}

impl Terminal {
    pub fn spawn(
        options: &Options,
        on_event: impl Fn(Event) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let cols = options.cols.max(2);
        let rows = options.rows.max(1);
        let size = window_size(cols, rows, (8, 16));
        let mut env: HashMap<String, String> = options.env.iter().cloned().collect();
        env.insert("TERM".into(), "xterm-256color".into());
        env.insert("COLORTERM".into(), "truecolor".into());
        env.insert("TERM_PROGRAM".into(), "malakt-mahoz".into());
        if let Some(path) = env_path::fresh() {
            env.entry("PATH".into())
                .or_insert_with(|| path.to_string_lossy().into_owned());
        }
        let pty = tty::new(
            &tty::Options {
                shell: Some(tty::Shell::new(
                    options.program.clone(),
                    options.args.clone(),
                )),
                working_directory: options.cwd.clone(),
                drain_on_exit: true,
                env,
                #[cfg(target_os = "windows")]
                escape_args: true,
            },
            size,
            0,
        )?;
        #[cfg(unix)]
        let pid = Some(pty.child().id());
        #[cfg(windows)]
        let pid = pty.child_watcher().pid().map(|pid| pid.get());
        #[cfg(not(any(unix, windows)))]
        let pid = None;
        let taps = Arc::new(settle::Taps::default());
        let place = Arc::new(Mutex::new(None));
        let unprompted = Arc::new(AtomicBool::new(false));
        let launch = Arc::new(launch::Launch::default());
        taps.add(u64::MAX, {
            let (place, seen) = (place.clone(), Mutex::new(place::Reported::default()));
            let (unprompted, launch) = (unprompted.clone(), launch.clone());
            Box::new(move |feed| {
                if let Feed::Bytes(bytes) = feed {
                    if heard(&mut seen.lock().unwrap(), bytes, &place, &unprompted) {
                        launch.prompted();
                    }
                }
            })
        });
        let shared = Arc::new(Shared {
            sender: Mutex::new(None),
            pid,
            place,
            unprompted,
            launch,
            remote: None,
            taps: taps.clone(),
            size: Mutex::new(size),
            exited: AtomicBool::new(false),
            typed: AtomicBool::new(false),
            line_open: AtomicBool::new(false),
            first_sent: OnceLock::new(),
            on_event: Box::new(on_event),
        });
        let config = Config {
            scrolling_history: SCROLLBACK,
            ..Config::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(
            config,
            &Size { cols, rows },
            Listener(shared.clone()),
        )));
        let event_loop = EventLoop::new(
            term.clone(),
            Listener(shared.clone()),
            settle::Pty::new(pty, taps)?,
            true,
            false,
        )?;
        *shared.sender.lock().unwrap() = Some(event_loop.channel());
        event_loop.spawn();
        Ok(Self {
            term,
            shared,
            parser: None,
        })
    }

    pub fn replica(
        dump: &Dump,
        out: impl Fn(Out) + Send + Sync + 'static,
        on_event: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        let (cols, rows) = (dump.cols.max(2), dump.rows.max(1));
        let shared = Arc::new(Shared {
            sender: Mutex::new(None),
            pid: None,
            place: Default::default(),
            unprompted: Default::default(),
            launch: Default::default(),
            remote: Some(Box::new(out)),
            taps: Default::default(),
            size: Mutex::new(window_size(cols, rows, (8, 16))),
            exited: AtomicBool::new(false),
            typed: AtomicBool::new(false),
            line_open: AtomicBool::new(false),
            first_sent: OnceLock::new(),
            on_event: Box::new(on_event),
        });
        let term = Term::new(
            replica_config(),
            &Size { cols, rows },
            Listener(shared.clone()),
        );
        let this = Self {
            term: Arc::new(FairMutex::new(term)),
            shared,
            parser: Some(Mutex::new(Default::default())),
        };
        this.restart(dump);
        this
    }

    pub fn restart(&self, dump: &Dump) {
        let Some(parser) = &self.parser else {
            return;
        };
        let (cols, rows) = (dump.cols.max(2), dump.rows.max(1));
        {
            let mut term = self.term.lock();
            *term = Term::new(
                replica_config(),
                &Size { cols, rows },
                Listener(self.shared.clone()),
            );
            let mut parser = parser.lock().unwrap();
            *parser = Default::default();
            parser.advance(&mut *term, &dump.bytes);
        }
        {
            let mut size = self.shared.size.lock().unwrap();
            size.num_cols = cols as u16;
            size.num_lines = rows as u16;
        }
        (self.shared.on_event)(Event::Wakeup);
    }

    pub fn feed(&self, feed: Feed<'_>) {
        let Some(parser) = &self.parser else {
            return;
        };
        match feed {
            Feed::Bytes(bytes) => {
                let mut term = self.term.lock();
                parser.lock().unwrap().advance(&mut *term, bytes);
            }
            Feed::Resize { cols, rows } => {
                {
                    let mut size = self.shared.size.lock().unwrap();
                    size.num_cols = cols as u16;
                    size.num_lines = rows as u16;
                }
                self.term.lock().resize(Size { cols, rows });
            }
        }
        (self.shared.on_event)(Event::Wakeup);
    }

    pub fn is_replica(&self) -> bool {
        self.shared.remote.is_some()
    }

    pub fn set_exited(&self) {
        self.shared.exited.store(true, Ordering::SeqCst);
    }

    pub fn watch(
        &self,
        id: u64,
        begin: impl FnOnce(Dump),
        tap: impl Fn(Feed<'_>) + Send + Sync + 'static,
    ) {
        let term = self.term.lock();
        self.shared.taps.remove(id);
        begin(replica::dump(&term));
        self.shared.taps.add(id, Box::new(tap));
    }

    pub fn dump(&self) -> Dump {
        replica::dump(&self.term.lock())
    }

    pub fn unwatch(&self, id: u64) {
        self.shared.taps.remove(id);
    }

    pub fn check(&self) -> u64 {
        replica::check(&self.term.lock())
    }

    pub fn words(&self) -> u64 {
        replica::words(&self.term.lock())
    }

    pub fn take_out(&self, out: Out) {
        match out {
            Out::Write { bytes, typed } => {
                if typed {
                    self.mark_typed();
                    self.note_line(&bytes);
                }
                self.write(bytes);
            }
            Out::Resize { cols, rows, cell } => self.resize(cols, rows, cell),
        }
    }

    pub fn own_dir(&self) -> Option<PathBuf> {
        if self.exited() {
            return None;
        }
        self.shared.pid.and_then(dir_of)
    }

    pub fn reported_dir(&self) -> Option<String> {
        self.shared.place.lock().unwrap().clone()
    }

    pub fn exited(&self) -> bool {
        self.shared.exited.load(Ordering::SeqCst)
    }

    pub fn typed(&self) -> bool {
        self.shared.typed.load(Ordering::SeqCst)
    }

    fn mark_typed(&self) {
        self.shared.typed.store(true, Ordering::SeqCst);
    }

    pub fn pid(&self) -> Option<u32> {
        self.shared.pid
    }

    pub fn line_open(&self) -> bool {
        self.shared.line_open.load(Ordering::SeqCst)
    }

    pub fn unprompted(&self) -> bool {
        self.shared.unprompted.load(Ordering::SeqCst)
    }

    pub fn sent_ago(&self) -> Option<u64> {
        let first = self.shared.first_sent.get()?;
        Some(first.elapsed().map_or(u32::MAX.into(), |ago| ago.as_secs()))
    }

    pub fn mark_launch(&self) {
        self.shared.launch.mark();
    }

    pub fn launch_ended(&self) -> bool {
        self.shared.launch.ended(|| self.shell_in_front())
    }

    fn shell_in_front(&self) -> Option<bool> {
        self.shared.pid.and_then(launch::shell_in_front)
    }

    fn note_line(&self, bytes: &[u8]) {
        self.shared.launch.look(|| self.shell_in_front());
        if sends_a_line(bytes) {
            self.shared.first_sent.get_or_init(SystemTime::now);
            self.shared.unprompted.store(true, Ordering::SeqCst);
        }
        let open = line_after(self.line_open(), bytes);
        self.shared.line_open.store(open, Ordering::SeqCst);
    }

    pub fn write(&self, bytes: impl Into<Vec<u8>>) {
        self.shared.write(bytes.into());
    }

    pub fn input(&self, text: &str) {
        self.to_bottom();
        self.mark_typed();
        self.note_line(text.as_bytes());
        self.write(text.as_bytes());
    }

    pub fn key(&self, key: &Key) -> bool {
        let app_cursor = self.mode().contains(TermMode::APP_CURSOR);
        match keys::encode(key, app_cursor) {
            Some(bytes) => {
                self.to_bottom();
                self.mark_typed();
                self.note_line(&bytes);
                self.write(bytes);
                true
            }
            None => false,
        }
    }

    pub fn paste(&self, text: &str) {
        let bracketed = self.mode().contains(TermMode::BRACKETED_PASTE);
        self.to_bottom();
        self.mark_typed();
        let bytes = keys::paste(text, bracketed);
        self.note_line(&bytes);
        self.write(bytes);
    }

    fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    pub fn mouse_mode(&self) -> bool {
        self.mode().intersects(TermMode::MOUSE_MODE)
    }

    pub fn alt_screen(&self) -> bool {
        self.mode().contains(TermMode::ALT_SCREEN)
    }

    pub fn mouse(&self, button: Button, action: Action, at: (usize, usize), key: &Key) -> bool {
        let mode = self.mode();
        if !mode.intersects(TermMode::MOUSE_MODE) {
            return false;
        }
        let wanted = match action {
            Action::Press | Action::Release => true,
            Action::Move if button == Button::None => mode.contains(TermMode::MOUSE_MOTION),
            Action::Move => mode.intersects(TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG),
        };
        if wanted {
            if let Some(bytes) =
                keys::mouse(button, action, at, key, mode.contains(TermMode::SGR_MOUSE))
            {
                self.write(bytes);
            }
        }
        true
    }

    pub fn click(&self, at: (usize, usize)) {
        for action in [Action::Press, Action::Release] {
            self.mouse(Button::Left, action, at, &Key::default());
        }
    }

    pub fn wheel(&self, lines: i32, at: (usize, usize), key: &Key) {
        if lines == 0 {
            return;
        }
        let mode = self.mode();
        let count = lines.unsigned_abs().min(50) as usize;
        if mode.intersects(TermMode::MOUSE_MODE) && !key.shift {
            let button = if lines > 0 {
                Button::WheelUp
            } else {
                Button::WheelDown
            };
            let sgr = mode.contains(TermMode::SGR_MOUSE);
            if let Some(bytes) = keys::mouse(button, Action::Press, at, key, sgr) {
                self.write(bytes.repeat(count));
            }
        } else if mode.contains(TermMode::ALT_SCREEN) && !key.shift {
            let arrow = Key {
                name: if lines > 0 { "up" } else { "down" },
                ..Default::default()
            };
            if let Some(bytes) = keys::encode(&arrow, mode.contains(TermMode::APP_CURSOR)) {
                self.write(bytes.repeat(count));
            }
        } else {
            self.term.lock().scroll_display(Scroll::Delta(lines));
        }
    }

    pub fn page(&self, up: bool) {
        self.term
            .lock()
            .scroll_display(if up { Scroll::PageUp } else { Scroll::PageDown });
    }

    pub fn scroll_lines(&self) -> (usize, usize) {
        let term = self.term.lock();
        (term.grid().display_offset(), term.grid().history_size())
    }

    pub fn scroll_to(&self, back: usize) {
        let mut term = self.term.lock();
        let now = term.grid().display_offset() as i32;
        let back = back.min(term.grid().history_size()) as i32;
        if back != now {
            term.scroll_display(Scroll::Delta(back - now));
        }
    }

    pub fn to_bottom(&self) {
        self.term.lock().scroll_display(Scroll::Bottom);
    }

    pub fn resize(&self, cols: usize, rows: usize, cell: (u16, u16)) {
        let (cols, rows) = (cols.max(2), rows.max(1));
        let size = window_size(cols, rows, cell);
        {
            let mut current = self.shared.size.lock().unwrap();
            if (current.num_cols, current.num_lines) == (size.num_cols, size.num_lines) {
                *current = size;
                return;
            }
            *current = size;
        }
        if let Some(remote) = &self.shared.remote {
            remote(Out::Resize { cols, rows, cell });
            return;
        }
        if let Some(sender) = self.shared.sender.lock().unwrap().as_ref() {
            let _ = sender.send(Msg::Resize(size));
        }
        let mut term = self.term.lock();
        term.resize(Size { cols, rows });
        self.shared.taps.send(Feed::Resize { cols, rows });
    }

    pub fn size(&self) -> (usize, usize) {
        let size = self.shared.size.lock().unwrap();
        (size.num_cols as usize, size.num_lines as usize)
    }

    fn point(term: &Term<Listener>, (col, row): (usize, usize)) -> Point {
        let col = col.min(term.columns().saturating_sub(1));
        let row = row.min(term.screen_lines().saturating_sub(1));
        term::viewport_to_point(term.grid().display_offset(), Point::new(row, Column(col)))
    }

    pub fn select(&self, unit: Select, at: (usize, usize), right: bool) {
        let mut term = self.term.lock();
        let point = Self::point(&term, at);
        let ty = match unit {
            Select::Chars => SelectionType::Simple,
            Select::Words => SelectionType::Semantic,
            Select::Lines => SelectionType::Lines,
        };
        let side = if right { Side::Right } else { Side::Left };
        term.selection = Some(Selection::new(ty, point, side));
    }

    pub fn select_to(&self, at: (usize, usize), right: bool) {
        let mut term = self.term.lock();
        let point = Self::point(&term, at);
        let side = if right { Side::Right } else { Side::Left };
        if let Some(selection) = term.selection.as_mut() {
            selection.update(point, side);
        }
    }

    pub fn select_all(&self) {
        let mut term = self.term.lock();
        let start = Point::new(term.topmost_line(), Column(0));
        let end = Point::new(term.bottommost_line(), term.last_column());
        let mut selection = Selection::new(SelectionType::Simple, start, Side::Left);
        selection.update(end, Side::Right);
        term.selection = Some(selection);
    }

    pub fn clear_selection(&self) {
        self.term.lock().selection = None;
    }

    pub fn selected_text(&self) -> Option<String> {
        self.term
            .lock()
            .selection_to_string()
            .filter(|text| !text.is_empty())
    }

    pub fn link_at(&self, at: (usize, usize)) -> Option<Link> {
        let term = self.term.lock();
        let point = Self::point(&term, at);
        let offset = term.grid().display_offset();
        let on_screen = |point: Point| {
            term::point_to_viewport(offset, point)
                .filter(|at| at.line < term.screen_lines())
                .map(|at| (at.column.0, at.line))
        };
        if let Some(hyperlink) = term.grid()[point].hyperlink() {
            let url = hyperlink.uri().to_owned();
            if !links::openable(&url) {
                return None;
            }
            let mut cells = Vec::new();
            for row in 0..term.screen_lines() {
                for col in 0..term.columns() {
                    let point = Self::point(&term, (col, row));
                    if term.grid()[point].hyperlink().as_ref() == Some(&hyperlink) {
                        cells.push((col, row));
                    }
                }
            }
            return Some(Link { url, cells });
        }
        let start = term.line_search_left(point);
        let end = term.line_search_right(point);
        let mut chars = Vec::new();
        let mut points = Vec::new();
        let mut line = start.line;
        while line <= end.line {
            for col in 0..term.columns() {
                let at = Point::new(line, Column(col));
                let cell = &term.grid()[at];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                chars.push(cell.c);
                points.push(at);
            }
            line += 1;
        }
        let ix = points.iter().position(|at| *at == point)?;
        let range = links::find_urls(&chars)
            .into_iter()
            .find(|range| range.contains(&ix))?;
        Some(Link {
            url: chars[range.clone()].iter().collect(),
            cells: points[range]
                .iter()
                .filter_map(|at| on_screen(*at))
                .collect(),
        })
    }

    pub fn snapshot(&self) -> Snapshot {
        let term = self.term.lock();
        let (cols, rows) = (term.columns(), term.screen_lines());
        let content = term.renderable_content();
        let blank = Cell {
            c: ' ',
            fg: FOREGROUND,
            bg: BACKGROUND,
            style: 0,
        };
        let mut cells = vec![blank; cols * rows];
        let mut inverse = vec![false; cols * rows];
        let mut combining = Vec::new();
        let offset = content.display_offset;
        for indexed in content.display_iter {
            let Some(at) = term::point_to_viewport(offset, indexed.point) else {
                continue;
            };
            if at.line >= rows || at.column.0 >= cols {
                continue;
            }
            let cell = indexed.cell;
            let flags = cell.flags;
            let mut fg = resolve(cell.fg, content.colors);
            let mut bg = resolve(cell.bg, content.colors);
            if flags.contains(Flags::DIM) {
                fg = dim(fg);
            }
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if flags.contains(Flags::HIDDEN) {
                fg = bg;
            }
            let mut bits = 0;
            for (flag, bit) in [
                (Flags::BOLD, style::BOLD),
                (Flags::ITALIC, style::ITALIC),
                (Flags::ALL_UNDERLINES, style::UNDERLINE),
                (Flags::STRIKEOUT, style::STRIKE),
                (Flags::WIDE_CHAR, style::WIDE),
                (Flags::WRAPLINE, style::WRAPPED),
                (
                    Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
                    style::SPACER,
                ),
            ] {
                if flags.intersects(flag) {
                    bits |= bit;
                }
            }
            if content
                .selection
                .is_some_and(|range| range.contains(indexed.point))
            {
                bits |= style::SELECTED;
            }
            let ix = at.line * cols + at.column.0;
            inverse[ix] = flags.contains(Flags::INVERSE);
            cells[ix] = Cell {
                c: if cell.c == '\t' { ' ' } else { cell.c },
                fg,
                bg,
                style: bits,
            };
            if let Some(extra) = cell.zerowidth() {
                combining.push((ix, extra.iter().collect()));
            }
        }
        let input_at = term::point_to_viewport(offset, content.cursor.point)
            .filter(|at| at.line < rows && at.column.0 < cols);
        let hidden = content.cursor.shape == CursorShape::Hidden;
        let cursor = input_at.filter(|_| !hidden).map(|at| {
            let caret = match content.cursor.shape {
                CursorShape::Underline => Caret::Underline,
                CursorShape::Beam => Caret::Beam,
                _ => Caret::Block,
            };
            (at.column.0, at.line, caret)
        });
        let input_at = hidden
            .then(|| drawn_cursor(&cells, &inverse, cols))
            .flatten()
            .or(input_at.map(|at| (at.column.0, at.line)));
        Snapshot {
            cols,
            rows,
            cells,
            combining,
            cursor,
            input_at,
            offset,
            history: term.grid().history_size(),
        }
    }

    pub fn tail(&self, lines: usize) -> String {
        let term = self.term.lock();
        let grid = term.grid();
        let (cols, rows) = (grid.columns(), grid.screen_lines() as i32);
        let first = -(grid.history_size() as i32);
        let mut out: Vec<String> = Vec::new();
        for line in (first..rows).rev() {
            if out.len() >= lines {
                break;
            }
            let row = &grid[alacritty_terminal::index::Line(line)];
            let mut text = String::new();
            for col in 0..cols {
                let cell = &row[Column(col)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                text.push(if cell.c == '\t' { ' ' } else { cell.c });
                text.extend(cell.zerowidth().into_iter().flatten());
            }
            text.truncate(text.trim_end().len());
            if out.is_empty() && text.is_empty() {
                continue;
            }
            out.push(text);
        }
        out.reverse();
        out.join("\n")
    }

    pub fn kill(&self) {
        if let Some(sender) = self.shared.sender.lock().unwrap().take() {
            let _ = sender.send(Msg::Shutdown);
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.kill();
    }
}

fn heard(
    seen: &mut place::Reported,
    bytes: &[u8],
    at: &Mutex<Option<String>>,
    unprompted: &AtomicBool,
) -> bool {
    let Some(dir) = seen.feed(bytes) else {
        return false;
    };
    *at.lock().unwrap() = Some(dir);
    unprompted.store(false, Ordering::SeqCst);
    true
}

const PASTE: &[u8] = b"\x1b[200~";

fn sends_a_line(bytes: &[u8]) -> bool {
    !bytes.starts_with(PASTE) && bytes.iter().any(|b| matches!(b, b'\r' | b'\n'))
}

fn line_after(open: bool, bytes: &[u8]) -> bool {
    const RECALL: [&[u8]; 4] = [b"\x1b[A", b"\x1b[B", b"\x1bOA", b"\x1bOB"];
    if bytes.starts_with(PASTE) || RECALL.contains(&bytes) {
        return true;
    }
    match bytes {
        [0x1b, ..] | [0x7f] | [0x08] | [0x15] => open,
        [.., b'\r' | b'\n' | 0x03] => false,
        [] => open,
        _ => true,
    }
}

fn drawn_cursor(cells: &[Cell], inverse: &[bool], cols: usize) -> Option<(usize, usize)> {
    let mut found = None;
    for (row, line) in inverse.chunks(cols).enumerate() {
        let mut col = 0;
        while col < cols {
            if !line[col] {
                col += 1;
                continue;
            }
            let start = col;
            let mut chars = 0;
            while col < cols && line[col] {
                if cells[row * cols + col].style & style::SPACER == 0 {
                    chars += 1;
                }
                col += 1;
            }
            if chars == 1 && found.replace((start, row)).is_some() {
                return None;
            }
        }
    }
    found
}

const BOX: [u8; 128] = [
    0x05, 0x0a, 0x50, 0xa0, 0x05, 0x0a, 0x50, 0xa0, 0x05, 0x0a, 0x50, 0xa0, 0x44, 0x48, 0x84, 0x88,
    0x41, 0x42, 0x81, 0x82, 0x14, 0x18, 0x24, 0x28, 0x11, 0x12, 0x21, 0x22, 0x54, 0x58, 0x64, 0x94,
    0xa4, 0x68, 0x98, 0xa8, 0x51, 0x52, 0x61, 0x91, 0xa1, 0x62, 0x92, 0xa2, 0x45, 0x46, 0x49, 0x4a,
    0x85, 0x86, 0x89, 0x8a, 0x15, 0x16, 0x19, 0x1a, 0x25, 0x26, 0x29, 0x2a, 0x55, 0x56, 0x59, 0x5a,
    0x65, 0x95, 0xa5, 0x66, 0x69, 0x96, 0x99, 0x6a, 0x9a, 0xa6, 0xa9, 0xaa, 0x05, 0x0a, 0x50, 0xa0,
    0x0a, 0xa0, 0x48, 0x84, 0x88, 0x42, 0x81, 0x82, 0x18, 0x24, 0x28, 0x12, 0x21, 0x22, 0x58, 0xa4,
    0xa8, 0x52, 0xa1, 0xa2, 0x4a, 0x85, 0x8a, 0x1a, 0x25, 0x2a, 0x5a, 0xa5, 0xaa, 0x44, 0x41, 0x11,
    0x14, 0x00, 0x00, 0x00, 0x01, 0x10, 0x04, 0x40, 0x02, 0x20, 0x08, 0x80, 0x09, 0x90, 0x06, 0x60,
];

pub fn powerline_shape(c: char) -> Option<([[f32; 2]; 3], bool)> {
    Some(match c as u32 {
        0xe0b0 => ([[0., 0.], [1., 0.5], [0., 1.]], true),
        0xe0b1 => ([[0., 0.], [1., 0.5], [0., 1.]], false),
        0xe0b2 => ([[1., 0.], [0., 0.5], [1., 1.]], true),
        0xe0b3 => ([[1., 0.], [0., 0.5], [1., 1.]], false),
        0xe0b8 => ([[0., 0.], [1., 1.], [0., 1.]], true),
        0xe0ba => ([[1., 0.], [1., 1.], [0., 1.]], true),
        0xe0bc => ([[0., 0.], [1., 0.], [0., 1.]], true),
        0xe0be => ([[0., 0.], [1., 0.], [1., 1.]], true),
        _ => return None,
    })
}

pub fn powerline_round(c: char) -> Option<bool> {
    match c as u32 {
        0xe0b4 => Some(true),
        0xe0b6 => Some(false),
        _ => None,
    }
}

pub fn box_arms(c: char) -> Option<[u8; 4]> {
    let at = (c as u32).checked_sub(0x2500)?;
    let bits = *BOX.get(at as usize)?;
    (bits != 0).then_some([bits & 3, bits >> 2 & 3, bits >> 4 & 3, bits >> 6 & 3])
}

pub fn block_rects(c: char) -> Option<(Vec<[f32; 4]>, f32)> {
    let at = (c as u32).checked_sub(0x2580).filter(|at| *at < 0x20)?;
    let eighth = |n: u32| n as f32 / 8.;
    let quad = |bits: u8| {
        let mut out = Vec::new();
        for (bit, x, y) in [(1, 0., 0.), (2, 0.5, 0.), (4, 0., 0.5), (8, 0.5, 0.5)] {
            if bits & bit != 0 {
                out.push([x, y, 0.5, 0.5]);
            }
        }
        out
    };
    let full = vec![[0., 0., 1., 1.]];
    Some(match at {
        0x00 => (vec![[0., 0., 1., 0.5]], 1.),
        0x01..=0x08 => (vec![[0., 1. - eighth(at), 1., eighth(at)]], 1.),
        0x09..=0x0f => (vec![[0., 0., eighth(0x10 - at), 1.]], 1.),
        0x10 => (vec![[0.5, 0., 0.5, 1.]], 1.),
        0x11 => (full, 0.25),
        0x12 => (full, 0.5),
        0x13 => (full, 0.75),
        0x14 => (vec![[0., 0., 1., eighth(1)]], 1.),
        0x15 => (vec![[1. - eighth(1), 0., eighth(1), 1.]], 1.),
        0x16 => (quad(4), 1.),
        0x17 => (quad(8), 1.),
        0x18 => (quad(1), 1.),
        0x19 => (quad(1 | 4 | 8), 1.),
        0x1a => (quad(1 | 8), 1.),
        0x1b => (quad(1 | 2 | 4), 1.),
        0x1c => (quad(1 | 2 | 8), 1.),
        0x1d => (quad(2), 1.),
        0x1e => (quad(2 | 4), 1.),
        _ => (quad(2 | 4 | 8), 1.),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_sent_by_a_return_and_not_by_typing_or_a_bracketed_paste() {
        for sent in [&b"\r"[..], b"\n", b"q7xk\r", b"q7\rxk"] {
            assert!(sends_a_line(sent), "{sent:?}");
        }
        for held in [&b""[..], b"q7xk", b"\x1b[A", b"\x1b[200~q7\rxk\x1b[201~"] {
            assert!(!sends_a_line(held), "{held:?}");
        }
    }

    #[test]
    fn a_line_stays_open_from_the_first_character_until_it_is_sent_or_dropped() {
        let typed = |keys: &[&[u8]]| keys.iter().fold(false, |open, key| line_after(open, key));
        assert!(typed(&[b"l"]));
        assert!(typed(&[b"\x1b[A"]));
        assert!(typed(&[b"\x1b[200~ls\r\x1b[201~"]));
        assert!(typed(&[b"l", b"\x1b[D", b"\x7f"]));
        assert!(!typed(&[b"ls\r"]));
        assert!(!typed(&[b"l", b"\x03"]));
        assert!(typed(&[b"l", b"\x15"]));
        assert!(!typed(&[b"\x15"]));
        assert!(!typed(&[b"\x1b[D"]));
    }

    #[test]
    fn a_sent_line_waits_for_the_next_prompt() {
        let terminal = Terminal::replica(&Dump::default(), |_| {}, |_| {});
        terminal.input("q7xk");
        assert!(!terminal.unprompted());
        terminal.input("\r");
        assert!(terminal.unprompted());
        let (mut seen, at) = (place::Reported::default(), Mutex::new(None));
        let waiting = &terminal.shared.unprompted;
        heard(&mut seen, b"h3ndwzr? ", &at, waiting);
        assert!(terminal.unprompted());
        heard(&mut seen, b"\x1b]9;9;/w8rn\x07> ", &at, waiting);
        assert!(!terminal.unprompted());
        assert_eq!(at.lock().unwrap().as_deref(), Some("/w8rn"));
    }

    #[test]
    fn the_time_of_the_first_sent_line_is_kept() {
        let terminal = Terminal::replica(&Dump::default(), |_| {}, |_| {});
        terminal.input("q7xk");
        assert_eq!(terminal.sent_ago(), None);
        terminal.input("\r");
        let first = *terminal.shared.first_sent.get().unwrap();
        terminal.input("q7xk\r");
        assert_eq!(terminal.shared.first_sent.get(), Some(&first));
        assert!(terminal.sent_ago().is_some());
    }

    #[test]
    fn powerline_triangles_fill_the_cell() {
        let (right, filled) = powerline_shape('\u{e0b0}').unwrap();
        assert!(filled);
        assert_eq!(right, [[0., 0.], [1., 0.5], [0., 1.]]);
        let (left, filled) = powerline_shape('\u{e0b3}').unwrap();
        assert!(!filled);
        assert_eq!(left, [[1., 0.], [0., 0.5], [1., 1.]]);
        assert_eq!(
            powerline_shape('\u{e0be}').unwrap().0,
            [[0., 0.], [1., 0.], [1., 1.]]
        );
        assert_eq!(powerline_round('\u{e0b4}'), Some(true));
        assert_eq!(powerline_round('\u{e0b6}'), Some(false));
        assert_eq!(powerline_round('\u{e0b5}'), None);
        assert_eq!(powerline_shape('\u{e0b4}'), None);
        assert_eq!(powerline_shape('\u{e0b9}'), None);
        assert_eq!(powerline_shape('a'), None);
    }

    #[test]
    fn box_drawing_characters_know_their_lines() {
        assert_eq!(box_arms('─'), Some([1, 1, 0, 0]));
        assert_eq!(box_arms('│'), Some([0, 0, 1, 1]));
        assert_eq!(box_arms('┌'), Some([0, 1, 0, 1]));
        assert_eq!(box_arms('╭'), Some([0, 1, 0, 1]));
        assert_eq!(box_arms('╯'), Some([1, 0, 1, 0]));
        assert_eq!(box_arms('┼'), Some([1, 1, 1, 1]));
        assert_eq!(box_arms('━'), Some([2, 2, 0, 0]));
        assert_eq!(box_arms('═'), Some([2, 2, 0, 0]));
        assert_eq!(box_arms('┡'), Some([0, 2, 2, 1]));
        assert_eq!(box_arms('╴'), Some([1, 0, 0, 0]));
        assert_eq!(box_arms('┄'), Some([1, 1, 0, 0]));
        assert_eq!(box_arms('╱'), None);
        assert_eq!(box_arms('a'), None);
        assert_eq!(box_arms('▀'), None);
    }

    #[test]
    fn block_characters_fill_parts_of_the_cell() {
        assert_eq!(block_rects('█'), Some((vec![[0., 0., 1., 1.]], 1.)));
        assert_eq!(block_rects('▀'), Some((vec![[0., 0., 1., 0.5]], 1.)));
        assert_eq!(block_rects('▄'), Some((vec![[0., 0.5, 1., 0.5]], 1.)));
        assert_eq!(block_rects('▌'), Some((vec![[0., 0., 0.5, 1.]], 1.)));
        assert_eq!(block_rects('▐'), Some((vec![[0.5, 0., 0.5, 1.]], 1.)));
        assert_eq!(block_rects('▁'), Some((vec![[0., 0.875, 1., 0.125]], 1.)));
        assert_eq!(block_rects('▏'), Some((vec![[0., 0., 0.125, 1.]], 1.)));
        assert_eq!(block_rects('▒'), Some((vec![[0., 0., 1., 1.]], 0.5)));
        assert_eq!(
            block_rects('▚'),
            Some((vec![[0., 0., 0.5, 0.5], [0.5, 0.5, 0.5, 0.5]], 1.))
        );
        assert_eq!(block_rects('─'), None);
        assert_eq!(block_rects('a'), None);
    }

    #[test]
    fn indexed_colors_cover_the_cube_and_the_grays() {
        assert_eq!(indexed(1), 0xff7b72);
        assert_eq!(indexed(16), 0x000000);
        assert_eq!(indexed(21), 0x0000ff);
        assert_eq!(indexed(208), 0xff8700);
        assert_eq!(indexed(231), 0xffffff);
        assert_eq!(indexed(232), 0x080808);
        assert_eq!(indexed(255), 0xeeeeee);
    }

    #[test]
    fn dim_colors_are_two_thirds_as_bright() {
        assert_eq!(dim(0xffffff), 0xaaaaaa);
        assert_eq!(dim(0x302010), 0x20150a);
        assert_eq!(named(NamedColor::Foreground), FOREGROUND);
        assert_eq!(named(NamedColor::BrightForeground), FOREGROUND);
        assert_eq!(named(NamedColor::Background), BACKGROUND);
        assert_eq!(named(NamedColor::Cursor), CURSOR);
        assert_eq!(named(NamedColor::DimForeground), dim(FOREGROUND));
        let dims = [
            NamedColor::DimBlack,
            NamedColor::DimRed,
            NamedColor::DimGreen,
            NamedColor::DimYellow,
            NamedColor::DimBlue,
            NamedColor::DimMagenta,
            NamedColor::DimCyan,
            NamedColor::DimWhite,
        ];
        for (ix, color) in dims.into_iter().enumerate() {
            assert_eq!(named(color), dim(ANSI[ix]));
        }
        assert_eq!(named(NamedColor::Red), ANSI[1]);
        assert_eq!(named(NamedColor::BrightWhite), ANSI[15]);
    }

    #[test]
    fn color_queries_answer_with_the_palette() {
        assert_eq!(color_at(1), ANSI[1]);
        assert_eq!(color_at(208), 0xff8700);
        assert_eq!(color_at(256), FOREGROUND);
        assert_eq!(color_at(267), FOREGROUND);
        assert_eq!(color_at(257), BACKGROUND);
        assert_eq!(color_at(268), BACKGROUND);
        assert_eq!(color_at(258), CURSOR);
        assert_eq!(color_at(259), dim(FOREGROUND));
    }

    #[test]
    fn options_start_a_profile_in_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let shell = Profile {
            id: "zsh".into(),
            name: "zsh".into(),
            kind: profile::Kind::Shell,
            program: "/bin/zsh".into(),
            args: vec!["-l".into()],
        };
        let options = Options::of(&shell, Some(dir.path().to_owned()));
        assert_eq!(options.program, "/bin/zsh");
        assert_eq!(options.args, ["-l"]);
        assert_eq!(options.cwd.as_deref(), Some(dir.path()));
        assert!(options.env.is_empty());
        assert_eq!((options.cols, options.rows), (80, 24));
        let wsl = Profile {
            id: "wsl:q7xk2mvp".into(),
            name: "q7xk2mvp".into(),
            kind: profile::Kind::Wsl,
            program: "wsl.exe".into(),
            args: vec!["-d".into(), "q7xk2mvp".into()],
        };
        let options = Options::of(&wsl, None);
        assert_eq!(options.cwd, None);
        assert_eq!(options.args, ["-d", "q7xk2mvp", "--cd", "~"]);
    }

    #[test]
    fn the_grid_size_is_the_screen() {
        let size = Size { cols: 12, rows: 5 };
        assert_eq!(size.total_lines(), 5);
        assert_eq!(size.screen_lines(), 5);
        assert_eq!(size.columns(), 12);
    }

    #[test]
    fn every_powerline_and_block_character_has_a_shape() {
        let triangles = [
            ('\u{e0b1}', [[0., 0.], [1., 0.5], [0., 1.]], false),
            ('\u{e0b2}', [[1., 0.], [0., 0.5], [1., 1.]], true),
            ('\u{e0b8}', [[0., 0.], [1., 1.], [0., 1.]], true),
            ('\u{e0ba}', [[1., 0.], [1., 1.], [0., 1.]], true),
            ('\u{e0bc}', [[0., 0.], [1., 0.], [0., 1.]], true),
        ];
        for (c, points, filled) in triangles {
            assert_eq!(powerline_shape(c), Some((points, filled)), "{c}");
        }
        let half = 0.5;
        let q = |x: f32, y: f32| [x, y, half, half];
        let blocks: [(char, Vec<[f32; 4]>, f32); 16] = [
            ('░', vec![[0., 0., 1., 1.]], 0.25),
            ('▓', vec![[0., 0., 1., 1.]], 0.75),
            ('▔', vec![[0., 0., 1., 0.125]], 1.),
            ('▕', vec![[0.875, 0., 0.125, 1.]], 1.),
            ('▖', vec![q(0., 0.5)], 1.),
            ('▗', vec![q(0.5, 0.5)], 1.),
            ('▘', vec![q(0., 0.)], 1.),
            ('▙', vec![q(0., 0.), q(0., 0.5), q(0.5, 0.5)], 1.),
            ('▚', vec![q(0., 0.), q(0.5, 0.5)], 1.),
            ('▛', vec![q(0., 0.), q(0.5, 0.), q(0., 0.5)], 1.),
            ('▜', vec![q(0., 0.), q(0.5, 0.), q(0.5, 0.5)], 1.),
            ('▝', vec![q(0.5, 0.)], 1.),
            ('▞', vec![q(0.5, 0.), q(0., 0.5)], 1.),
            ('▟', vec![q(0.5, 0.), q(0., 0.5), q(0.5, 0.5)], 1.),
            ('▓', vec![[0., 0., 1., 1.]], 0.75),
            ('▒', vec![[0., 0., 1., 1.]], 0.5),
        ];
        for (c, rects, alpha) in blocks {
            assert_eq!(block_rects(c), Some((rects, alpha)), "{c}");
        }
    }
}
