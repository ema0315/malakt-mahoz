use crate::{programs, terminal_keys as keys, terminal_palette as palette};
use anyhow::{ensure, Context, Result};
use malakt_core::Store;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::io::{self, Read, Write};
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use vt100::{capture::BasicFormattedCaptureRange, Color, CursorStyle, Parser, Screen};
use wasmi_wasi::{
    wasi_common::pipe::{ReadPipe, WritePipe},
    WasiCtxBuilder,
};

type Sessions = BTreeMap<(PathBuf, String), Arc<Session>>;
static SESSIONS: Mutex<Sessions> = Mutex::new(BTreeMap::new());

#[derive(Deserialize)]
pub(crate) struct Step {
    tui: String,
    #[serde(default)]
    close: bool,
    #[serde(default)]
    events: Vec<Event>,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum Event {
    Type { text: String },
    Paste { text: String },
    Press { keys: Vec<String> },
    Fit { rows: u16, cols: u16 },
    Scroll { line: Option<usize> },
}

struct Session {
    data: Mutex<State>,
    wake: Condvar,
}

struct State {
    screen: Parser,
    input: VecDeque<u8>,
    changed: bool,
    closed: bool,
    ended: Option<Result<i32>>,
}

struct Stream(Arc<Session>);

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut state = self.0.data.lock().unwrap();
        while !buf.is_empty() && state.input.is_empty() && !state.closed {
            state = self.0.wake.wait(state).unwrap();
        }
        if state.closed {
            return Ok(0);
        }
        state.input.read(buf)
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut state = self.0.data.lock().unwrap();
        if state.closed {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        state.screen.process(buf);
        state.changed = true;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn size(value: u16, max: u16) -> NonZeroU16 {
    NonZeroU16::new(value.clamp(2, max)).unwrap()
}

pub(crate) fn start(
    s: &Store,
    id: String,
    line: &str,
    cols: u16,
    rows: u16,
    input: String,
) -> Result<Value> {
    let key = (
        s.path().context("プロファイルを開いてください")?.to_owned(),
        id,
    );
    let (args, bytes) = programs::load(s, line, &input)?;
    let (rows, cols) = (size(rows, 160), size(cols, 320));
    let session = Arc::new(Session {
        data: Mutex::new(State {
            screen: Parser::new(rows, cols, palette::SCROLLBACK),
            input: input.into_bytes().into(),
            changed: true,
            closed: false,
            ended: None,
        }),
        wake: Condvar::new(),
    });
    let mut active = SESSIONS.lock().unwrap();
    ensure!(!active.contains_key(&key), "実行中です");
    let worker = session.clone();
    std::thread::Builder::new().spawn(move || {
        let run = || -> Result<i32> {
            let module = wasmi::Module::new(&programs::engine(), &bytes)?;
            let output = WritePipe::new(Stream(worker.clone()));
            let wasi = WasiCtxBuilder::new()
                .args(&args)?
                .env("TERM", "xterm-256color")?
                .env("LINES", &rows.to_string())?
                .env("COLUMNS", &cols.to_string())?
                .stdin(Box::new(ReadPipe::new(Stream(worker.clone()))))
                .stdout(Box::new(output.clone()))
                .stderr(Box::new(output))
                .build();
            programs::invoke(&module, wasi)
        };
        let result = run();
        worker.data.lock().unwrap().ended = Some(result);
    })?;
    active.insert(key, session);
    Ok(json!({}))
}

impl Step {
    pub(crate) fn run(self, path: &Path) -> Result<Value> {
        let key = (path.to_owned(), self.tui);
        let session = {
            let mut active = SESSIONS.lock().unwrap();
            if self.close {
                if let Some(session) = active.remove(&key) {
                    session.data.lock().unwrap().closed = true;
                    session.wake.notify_all();
                }
                return Ok(json!({}));
            }
            active.get(&key).context("対話実行は終了しました")?.clone()
        };
        let mut state = session.data.lock().unwrap();
        if let Some(result) = state.ended.take() {
            state.screen.screen_mut().set_scrollback(0);
            let mut output = transcript(state.screen.screen());
            match result {
                Ok(0) => (),
                Ok(code) => output.push_str(&format!("\n終了コード {code}")),
                Err(e) => output.push_str(&format!("\n{e}")),
            }
            drop(state);
            SESSIONS.lock().unwrap().remove(&key);
            return Ok(json!({"done":true,"output":output}));
        }
        for event in self.events {
            state.accept(event);
        }
        if !state.input.is_empty() {
            session.wake.notify_one();
        }
        if !state.changed {
            return Ok(json!({}));
        }
        state.changed = false;
        Ok(json!({"screen":frame(state.screen.screen())}))
    }
}

impl State {
    fn accept(&mut self, event: Event) {
        match event {
            Event::Fit { rows, cols } => {
                self.screen.set_size(size(rows, 160), size(cols, 320));
                self.changed = true;
                return;
            }
            Event::Scroll { line } => {
                let visible = self.screen.screen_mut();
                visible.set_scrollback(
                    line.map_or(0, |first| visible.scrollback_len().saturating_sub(first)),
                );
                self.changed = true;
                return;
            }
            Event::Type { text } => self.input.extend(text.bytes()),
            Event::Paste { text } => self
                .input
                .extend(keys::paste(&text, self.screen.screen().bracketed_paste())),
            Event::Press { keys } => {
                for chord in keys {
                    let mut key = keys::Key::default();
                    for part in chord.split('+') {
                        match part {
                            "ctrl" => key.ctrl = true,
                            "alt" => key.alt = true,
                            "shift" => key.shift = true,
                            name => key.name = name,
                        }
                    }
                    if let Some(bytes) =
                        keys::encode(&key, self.screen.screen().application_cursor())
                    {
                        self.input.extend(bytes);
                    }
                }
            }
        }
        if self.screen.screen().scrollback() > 0 {
            self.screen.screen_mut().set_scrollback(0);
            self.changed = true;
        }
    }
}

fn rgb(color: Color, default: u32) -> u32 {
    match color {
        Color::Default => default,
        Color::Idx(n) => palette::indexed(n),
        Color::Rgb(r, g, b) => u32::from_be_bytes([0, r, g, b]),
    }
}

fn frame(screen: &Screen) -> Value {
    let (height, width) = screen.size();
    let (rows, cols) = (height.get(), width.get());
    let mut lines = Vec::new();
    for y in 0..rows {
        let mut line = Vec::new();
        for x in 0..cols {
            let Some(cell) = screen.cell(y, x) else {
                continue;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            let mut ink = rgb(cell.fgcolor(), palette::FOREGROUND);
            let mut paper = rgb(cell.bgcolor(), palette::BACKGROUND);
            if cell.inverse() {
                std::mem::swap(&mut ink, &mut paper);
            }
            if !cell.has_contents() && paper == palette::BACKGROUND && !cell.underline() {
                continue;
            }
            let text = if cell.has_contents() {
                cell.contents()
            } else {
                " "
            };
            let style = u8::from(cell.bold())
                | u8::from(cell.italic()) << 1
                | u8::from(cell.underline()) << 2;
            line.push(json!([
                x,
                if cell.is_wide() { 2 } else { 1 },
                text,
                ink,
                paper,
                style
            ]));
        }
        lines.push(json!([y, line]));
    }
    let (y, x) = screen.cursor_position();
    let x = x.min(cols - 1);
    let shape = match screen.cursor_style() {
        CursorStyle::BlinkUnderline | CursorStyle::SteadyUnderline => "underline",
        CursorStyle::BlinkVerticalBar | CursorStyle::SteadyVerticalBar => "beam",
        _ => "block",
    };
    let input = (screen.scrollback() == 0).then_some([x, y]);
    let cursor = (!screen.hide_cursor() && input.is_some()).then(|| json!([x, y, shape]));
    let wide = screen.cell(y, x).is_some_and(|cell| cell.is_wide());
    json!({"rows":rows, "cols":cols,"lines":lines,"cursor":cursor,"inputAt":input,"cursorWidth":if wide {2} else {1},"back":screen.scrollback(),"history":screen.scrollback_len()})
}

fn transcript(screen: &Screen) -> String {
    let mut output = String::new();
    screen
        .write_contents_formatted_basic(
            &mut output,
            BasicFormattedCaptureRange::Full(&mut Default::default()),
        )
        .unwrap();
    output.truncate(output.trim_end_matches('\n').len());
    output
}

pub(crate) fn render(text: String) -> String {
    if !text.contains(['\r', '\x1b', '\x08']) {
        return text;
    }
    let normalized = text.replace("\r\n", "\n");
    if !normalized.contains(['\r', '\x08'])
        && normalized.split("\x1b[").skip(1).all(|s| {
            s.trim_start_matches(['0', '1', '2', '3', '4', '5', '6', '7', '8', '9', ';', ':'])
                .starts_with('m')
        })
    {
        return text;
    }
    let mut parser = Parser::new(
        Parser::DEFAULT_ROWS,
        Parser::DEFAULT_COLS,
        palette::SCROLLBACK,
    );
    parser.process(normalized.replace('\n', "\r\n").as_bytes());
    transcript(parser.screen())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::time::{Duration, Instant};

    #[test]
    fn commands_repaint_in_place_and_clear_the_screen() {
        assert_eq!(render("0%\r1%".into()), "1%");
        assert_eq!(render("k7\x1b[2J\x1b[Hn4".into()), "n4");
        assert_eq!(render("k7\r\nn4\nx8\rq6".into()), "k7\nn4\nq6");
        assert_eq!(
            render("k7\n\x1b[31mn4\x1b[0m".into()),
            "k7\n\x1b[31mn4\x1b[0m"
        );
    }

    #[test]
    fn composition_and_selection_use_the_input_cell() {
        let mut screen = Parser::default();
        screen.process("k7猫\r".as_bytes());
        let first = frame(screen.screen());
        assert_eq!(first["cursorWidth"], 1);
        assert_eq!(first["lines"][0][1][2][1], 2);
        screen.process(b"\x1b[2C");
        assert_eq!(frame(screen.screen())["cursorWidth"], 2);
        screen.process(b"\x1b[?25l");
        let hidden = frame(screen.screen());
        assert!(hidden["cursor"].is_null());
        assert_eq!(hidden["inputAt"], json!([2, 0]));
    }

    #[test]
    fn wasm_draws_a_menu_reacts_to_down_and_exits_on_enter() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("k9hf3t");
        let store = Store::open(&path).unwrap();
        let program = dir.path().join("m5cp6y.wasm");
        std::fs::write(
            &program,
            STANDARD
                .decode(include_str!("../tests/fixtures/menu.b64").trim())
                .unwrap(),
        )
        .unwrap();
        programs::manage(&store, "install", "m5cp6y", program.to_str().unwrap()).unwrap();
        let call = |arg: Value| -> Value {
            serde_json::from_str(&crate::request(path.to_str().unwrap(), &arg.to_string())).unwrap()
        };
        let open = || {
            assert_eq!(
                call(
                    json!({"op":"native","action":"tui","line":"m5cp6y","id":"pv45k2","cols":35,"rows":12})
                ),
                json!({})
            )
        };
        let wait = |events: Value, expected: &str| {
            let until = Instant::now() + Duration::from_secs(10);
            let mut reply = call(json!({"tui":"pv45k2","events": events}));
            loop {
                if reply["screen"]["lines"][0][1][0][2] == expected || reply["output"] == expected {
                    return reply;
                }
                assert!(
                    Instant::now() < until && reply.get("error").is_none() && reply["done"] != true,
                    "{reply}"
                );
                std::thread::sleep(Duration::from_millis(10));
                reply = call(json!({"tui":"pv45k2"}));
            }
        };
        open();
        let first = wait(json!([]), "k");
        assert_eq!(first["screen"]["inputAt"], json!([0, 0]));
        assert!(first["screen"]["cursor"].is_null());
        let next = wait(
            json!([{"do":"fit","cols":40,"rows":16},{"do":"press","keys":["down"]}]),
            "n",
        );
        assert_eq!(next["screen"]["cols"], 40);
        assert_eq!(next["screen"]["lines"][0][1][1][2], "4");
        let end = wait(json!([{"do":"press","keys":["enter"]}]), "x8");
        assert_eq!(end["done"], true);
        open();
        wait(json!([]), "k");
        assert_eq!(call(json!({"tui":"pv45k2","close":true})), json!({}));
        assert!(!SESSIONS
            .lock()
            .unwrap()
            .contains_key(&(path, "pv45k2".into())));
    }
}
