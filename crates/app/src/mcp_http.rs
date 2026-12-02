use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use malakt_core::Store;
use serde_json::{json, Value};

use crate::mcp::Server;

pub const DEFAULT_PORT: u16 = 39217;
pub const PATH: &str = "/mcp";
const ON_KEY: &str = "mcp.http";
const PORT_KEY: &str = "mcp.http.port";
const MAX_HEAD: usize = 64 * 1024;
const MAX_BODY: usize = 16 * 1024 * 1024;
const MAX_SESSIONS: usize = 64;
const IDLE: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PortMode {
    Auto,
    Fixed,
}

impl PortMode {
    pub fn label(self) -> &'static str {
        match self {
            PortMode::Auto => "自動",
            PortMode::Fixed => "固定",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Config {
    pub autostart: bool,
    pub mode: PortMode,
    pub port: u16,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            autostart: false,
            mode: PortMode::Auto,
            port: DEFAULT_PORT,
        }
    }
}

const MODE_KEY: &str = "mcp.http.port_mode";

pub fn config(store: &Store) -> malakt_core::Result<Config> {
    Ok(Config {
        autostart: store.setting(ON_KEY)?.as_deref() == Some("on"),
        mode: match store.setting(MODE_KEY)?.as_deref() {
            Some("fixed") => PortMode::Fixed,
            _ => PortMode::Auto,
        },
        port: store
            .setting(PORT_KEY)?
            .and_then(|p| p.parse().ok())
            .filter(|p| *p != 0)
            .unwrap_or(DEFAULT_PORT),
    })
}

pub fn save(store: &mut Store, config: &Config) -> malakt_core::Result<()> {
    store.set_setting(ON_KEY, config.autostart.then_some("on"))?;
    store.set_setting(
        MODE_KEY,
        (config.mode == PortMode::Fixed).then_some("fixed"),
    )?;
    let port = config.port.to_string();
    store.set_setting(
        PORT_KEY,
        (config.port != DEFAULT_PORT).then_some(port.as_str()),
    )
}

pub fn url(port: u16) -> String {
    format!("http://127.0.0.1:{port}{PATH}")
}

pub fn claude_add_command(port: u16, key: &str) -> String {
    format!(
        "claude mcp add --scope user --transport http {} {} --header \"Authorization: Bearer {key}\"",
        crate::mcp::NAME,
        url(port)
    )
}

pub struct Http {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    accept: Option<std::thread::JoinHandle<()>>,
}

impl Http {
    pub fn start(db: PathBuf, port: u16) -> std::io::Result<Http> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Shared {
            db,
            port: addr.port(),
            sessions: Mutex::new(Sessions::default()),
        });
        let stopping = stop.clone();
        let accept = std::thread::Builder::new()
            .name("mcp-http".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stopping.load(Ordering::SeqCst) {
                        return;
                    }
                    let Ok(stream) = stream else { continue };
                    let shared = shared.clone();
                    let spawned = std::thread::Builder::new()
                        .name("mcp-http-conn".into())
                        .spawn(move || serve_connection(stream, &shared));
                    if let Err(error) = spawned {
                        eprintln!("MCP の HTTP の接続を受けられませんでした: {error}");
                    }
                }
            })?;
        Ok(Http {
            addr,
            stop,
            accept: Some(accept),
        })
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }
}

impl Drop for Http {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if TcpStream::connect_timeout(&self.addr, Duration::from_millis(500)).is_ok() {
            if let Some(accept) = self.accept.take() {
                let _ = accept.join();
            }
        }
    }
}

#[derive(Default)]
pub struct Slot {
    running: Mutex<Option<Http>>,
    port: AtomicU32,
    changing: Mutex<()>,
}

impl Slot {
    fn put(&self, http: Option<Http>) -> Option<Http> {
        let port = http.as_ref().map_or(0, |h| u32::from(h.port()));
        let before = std::mem::replace(
            &mut *self.running.lock().unwrap_or_else(|e| e.into_inner()),
            http,
        );
        self.port.store(port, Ordering::SeqCst);
        before
    }

    pub fn open(&self, db: &Path, config: &Config) -> Result<u16, OpenError> {
        let _one = self.changing.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(now) = self.port() {
            if now == config.port || config.mode == PortMode::Auto {
                return Ok(now);
            }
        }
        let before = self.put(None);
        let before_port = before.as_ref().map(Http::port);
        drop(before);
        let opened = match config.mode {
            PortMode::Fixed => open_on(db, config.port, true),
            PortMode::Auto => {
                let mut first = None;
                let mut found = None;
                for port in auto_ports(config.port) {
                    match open_on(db, port, false) {
                        Ok(http) => {
                            found = Some(http);
                            break;
                        }
                        Err(error) => {
                            first.get_or_insert(error);
                        }
                    }
                }
                found.ok_or_else(|| first.unwrap_or(OpenError::Failed { port: config.port }))
            }
        };
        match opened {
            Ok(http) => {
                let port = http.port();
                self.put(Some(http));
                Ok(port)
            }
            Err(error) => {
                if let Some(before) = before_port {
                    self.put(Http::start(db.to_owned(), before).ok());
                }
                Err(error)
            }
        }
    }

    pub fn close(&self) {
        let _one = self.changing.lock().unwrap_or_else(|e| e.into_inner());
        drop(self.put(None));
    }

    pub fn port(&self) -> Option<u16> {
        match self.port.load(Ordering::SeqCst) {
            0 => None,
            port => u16::try_from(port).ok(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OpenError {
    Busy { port: u16, ours: bool },
    Denied { port: u16 },
    Failed { port: u16 },
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Busy { port, ours: true } => write!(
                f,
                "ポート {port} は、ほかに起動している Malakt Mahoz が使っています。"
            ),
            OpenError::Busy { port, ours: false } => write!(
                f,
                "ポート {port} はほかのアプリが使っています。ポートを自動にするか、別のポートにしてください。"
            ),
            OpenError::Denied { port } => write!(
                f,
                "ポート {port} は OS が使わせないポートです（Windows が予約しているなど）。ポートを自動にするか、別のポートにしてください。"
            ),
            OpenError::Failed { port } => write!(f, "ポート {port} で MCP を開けませんでした。"),
        }
    }
}

fn answered_by_us(port: u16) -> bool {
    let deadline = Instant::now() + Duration::from_secs(1);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(300)) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    let ask = format!("GET {PATH} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(ask.as_bytes()).is_err() {
        return false;
    }
    let mut head = Vec::new();
    let mut buf = [0u8; 1024];
    while head.len() < 4096 && !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            break;
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => head.extend_from_slice(&buf[..n]),
        }
    }
    let head = String::from_utf8_lossy(&head).to_ascii_lowercase();
    head.contains(&format!("\r\nserver: {}\r\n", crate::mcp::NAME))
}

fn open_on(db: &Path, port: u16, ask: bool) -> Result<Http, OpenError> {
    Http::start(db.to_owned(), port).map_err(|error| match error.kind() {
        std::io::ErrorKind::AddrInUse => OpenError::Busy {
            port,
            ours: ask && answered_by_us(port),
        },
        std::io::ErrorKind::PermissionDenied => OpenError::Denied { port },
        _ => OpenError::Failed { port },
    })
}

fn auto_ports(preferred: u16) -> impl Iterator<Item = u16> {
    std::iter::once(preferred)
        .chain((DEFAULT_PORT..DEFAULT_PORT + 100).filter(move |p| *p != preferred))
        .chain(std::iter::once(0))
}

type Opener = Box<dyn FnOnce() -> malakt_core::Result<Store> + Send>;

struct Shared {
    db: PathBuf,
    port: u16,
    sessions: Mutex<Sessions>,
}

#[derive(Default)]
struct Sessions {
    order: Vec<String>,
    by_id: HashMap<String, Arc<Mutex<Server<Opener>>>>,
}

impl Shared {
    fn server(&self) -> Server<Opener> {
        let db = self.db.clone();
        Server::new(Box::new(move || Store::open(&db)) as Opener)
    }

    fn session(&self, id: &str) -> Option<Arc<Mutex<Server<Opener>>>> {
        let sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.by_id.get(id).cloned()
    }

    fn open_session(&self, server: Server<Opener>) -> (String, Arc<Mutex<Server<Opener>>>) {
        let id = malakt_core::new_id();
        let server = Arc::new(Mutex::new(server));
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if sessions.order.len() >= MAX_SESSIONS {
            let oldest = sessions.order.remove(0);
            sessions.by_id.remove(&oldest);
        }
        sessions.order.push(id.clone());
        sessions.by_id.insert(id.clone(), server.clone());
        (id, server)
    }

    fn close_session(&self, id: &str) -> bool {
        let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        sessions.order.retain(|s| s != id);
        sessions.by_id.remove(id).is_some()
    }

    fn respond(&self, request: &Request) -> Response {
        if let Some(refused) = self.check_origin(request) {
            return refused;
        }
        let path = request.path.split('?').next().unwrap_or_default();
        if path != PATH {
            return Response::text(404, "Not Found", format!("MCP は {PATH} です。"));
        }
        let session = request.header("mcp-session-id").map(str::to_owned);
        match request.method.as_str() {
            "POST" => self.post(request, session),
            "DELETE" => match session {
                Some(id) if self.close_session(&id) => Response::empty(200, "OK"),
                _ => Response::text(404, "Not Found", "そのセッションはありません。".into()),
            },
            _ => Response::text(
                405,
                "Method Not Allowed",
                "POST か DELETE で送ってください。".into(),
            )
            .with_header("Allow", "POST, DELETE"),
        }
    }

    fn check_origin(&self, request: &Request) -> Option<Response> {
        let local = |text: &str, scheme: &str| {
            let port = self.port;
            [
                format!("{scheme}127.0.0.1:{port}"),
                format!("{scheme}localhost:{port}"),
                format!("{scheme}[::1]:{port}"),
            ]
            .iter()
            .any(|ok| ok.eq_ignore_ascii_case(text))
        };
        match request.header("host") {
            Some(host) if local(host, "") => {}
            _ => {
                return Some(Response::text(
                    403,
                    "Forbidden",
                    "この PC の 127.0.0.1 からだけつなげます。".into(),
                ))
            }
        }
        match request.header("origin") {
            None => None,
            Some(origin) if local(origin, "http://") => None,
            Some(_) => Some(Response::text(
                403,
                "Forbidden",
                "ほかのサイトからはつなげません。".into(),
            )),
        }
    }

    fn post(&self, request: &Request, session: Option<String>) -> Response {
        let body: Value = match serde_json::from_slice(&request.body) {
            Ok(body) => body,
            Err(error) => {
                return Response::json(
                    400,
                    "Bad Request",
                    &json!({"jsonrpc": "2.0", "id": null,
                            "error": {"code": -32700, "message": error.to_string()}}),
                )
            }
        };
        let key = request
            .header("authorization")
            .and_then(|auth| {
                let (scheme, token) = auth.trim().split_once(' ')?;
                scheme
                    .eq_ignore_ascii_case("bearer")
                    .then(|| token.trim().to_owned())
            })
            .filter(|key| !key.is_empty());
        let (messages, batch) = match body {
            Value::Array(messages) => (messages, true),
            message => (vec![message], false),
        };
        let initialize = messages
            .iter()
            .any(|m| m.get("method").and_then(Value::as_str) == Some("initialize"));
        let (server, new_session) = match &session {
            Some(id) => match self.session(id) {
                Some(server) => (server, None),
                None => {
                    return Response::text(
                        404,
                        "Not Found",
                        "そのセッションはありません。initialize からやり直してください。".into(),
                    )
                }
            },
            None if initialize => {
                let (id, server) = self.open_session(self.server());
                (server, Some(id))
            }
            None => (Arc::new(Mutex::new(self.server())), None),
        };
        let mut server = server.lock().unwrap_or_else(|e| e.into_inner());
        server.set_key(key);
        let replies: Vec<Value> = messages
            .iter()
            .filter_map(|message| server.handle(&message.to_string()))
            .filter_map(|reply| serde_json::from_str(&reply).ok())
            .collect();
        let response = if replies.is_empty() {
            Response::empty(202, "Accepted")
        } else if batch {
            Response::json(200, "OK", &Value::Array(replies))
        } else {
            Response::json(200, "OK", &replies[0])
        };
        match new_session {
            Some(id) => response.with_header("Mcp-Session-Id", &id),
            None => response,
        }
    }
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    close: bool,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

struct Response {
    status: u16,
    reason: &'static str,
    content_type: Option<&'static str>,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn empty(status: u16, reason: &'static str) -> Self {
        Response {
            status,
            reason,
            content_type: None,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    fn text(status: u16, reason: &'static str, text: String) -> Self {
        Response {
            content_type: Some("text/plain; charset=utf-8"),
            body: text.into_bytes(),
            ..Self::empty(status, reason)
        }
    }

    fn json(status: u16, reason: &'static str, value: &Value) -> Self {
        Response {
            content_type: Some("application/json"),
            body: value.to_string().into_bytes(),
            ..Self::empty(status, reason)
        }
    }

    fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    fn write(&self, out: &mut dyn Write, close: bool) -> std::io::Result<()> {
        let mut head = format!("HTTP/1.1 {} {}\r\n", self.status, self.reason);
        if let Some(content_type) = self.content_type {
            head.push_str(&format!("Content-Type: {content_type}\r\n"));
        }
        head.push_str(&format!("Content-Length: {}\r\n", self.body.len()));
        head.push_str(&format!("Server: {}\r\n", crate::mcp::NAME));
        for (name, value) in &self.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str(if close {
            "Connection: close\r\n\r\n"
        } else {
            "Connection: keep-alive\r\n\r\n"
        });
        out.write_all(head.as_bytes())?;
        out.write_all(&self.body)?;
        out.flush()
    }
}

fn serve_connection(stream: TcpStream, shared: &Shared) {
    let _ = stream.set_read_timeout(Some(IDLE));
    let _ = stream.set_write_timeout(Some(IDLE));
    let Ok(reader) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader);
    let mut out = stream;
    loop {
        let (response, close) = match read_request(&mut reader) {
            Ok(Some(request)) => (shared.respond(&request), request.close),
            Ok(None) => return,
            Err(Bad(status, reason, text)) => (Response::text(status, reason, text), true),
        };
        if response.write(&mut out, close).is_err() || close {
            return;
        }
    }
}

struct Bad(u16, &'static str, String);

fn read_request(reader: &mut impl BufRead) -> Result<Option<Request>, Bad> {
    let mut head = Vec::new();
    loop {
        let before = head.len();
        let read = reader
            .by_ref()
            .take((MAX_HEAD + 1 - head.len()) as u64)
            .read_until(b'\n', &mut head);
        match read {
            Ok(0) if head.is_empty() => return Ok(None),
            Ok(0) => return Ok(None),
            Ok(_) => {}
            Err(_) => return Ok(None),
        }
        if head.len() > MAX_HEAD {
            return Err(Bad(
                431,
                "Request Header Fields Too Large",
                "ヘッダーが大きすぎます。".into(),
            ));
        }
        let line = &head[before..];
        if before == 0 && (line == b"\r\n" || line == b"\n") {
            head.clear();
            continue;
        }
        if head.ends_with(b"\r\n\r\n") || head.ends_with(b"\n\n") {
            break;
        }
    }
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Request::new(&mut headers);
    match parsed.parse(&head) {
        Ok(httparse::Status::Complete(_)) => {}
        _ => {
            return Err(Bad(
                400,
                "Bad Request",
                "HTTP のリクエストとして読めません。".into(),
            ))
        }
    }
    let method = parsed.method.unwrap_or_default().to_owned();
    let path = parsed.path.unwrap_or_default().to_owned();
    let version = parsed.version.unwrap_or(1);
    let headers: Vec<(String, String)> = parsed
        .headers
        .iter()
        .map(|h| {
            (
                h.name.to_ascii_lowercase(),
                String::from_utf8_lossy(h.value).trim().to_owned(),
            )
        })
        .collect();
    let get = |name: &str| {
        headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    let close = version == 0 || get("connection").is_some_and(|c| c.eq_ignore_ascii_case("close"));
    let chunked =
        get("transfer-encoding").is_some_and(|t| t.to_ascii_lowercase().contains("chunked"));
    let body = if chunked {
        read_chunked(reader)?
    } else {
        let length: usize = match get("content-length") {
            None => 0,
            Some(n) => n
                .parse()
                .map_err(|_| Bad(400, "Bad Request", "Content-Length が読めません。".into()))?,
        };
        if length > MAX_BODY {
            return Err(Bad(413, "Payload Too Large", "本文が大きすぎます。".into()));
        }
        let mut body = vec![0; length];
        reader
            .read_exact(&mut body)
            .map_err(|_| Bad(400, "Bad Request", "本文が途中で切れています。".into()))?;
        body
    };
    Ok(Some(Request {
        method,
        path,
        headers,
        body,
        close,
    }))
}

fn read_chunked(reader: &mut impl BufRead) -> Result<Vec<u8>, Bad> {
    let bad = || Bad(400, "Bad Request", "本文（chunked）が読めません。".into());
    let mut body = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).map_err(|_| bad())?;
        let size = usize::from_str_radix(line.trim().split(';').next().unwrap_or(""), 16)
            .map_err(|_| bad())?;
        if size == 0 {
            loop {
                line.clear();
                reader.read_line(&mut line).map_err(|_| bad())?;
                if line.trim().is_empty() {
                    return Ok(body);
                }
            }
        }
        if body.len() + size > MAX_BODY {
            return Err(Bad(413, "Payload Too Large", "本文が大きすぎます。".into()));
        }
        let start = body.len();
        body.resize(start + size, 0);
        reader.read_exact(&mut body[start..]).map_err(|_| bad())?;
        let mut end = [0u8; 2];
        reader.read_exact(&mut end).map_err(|_| bad())?;
    }
}

pub const KEY: &str = "mcp_http";

pub struct Running {
    slot: Arc<Slot>,
    port: Option<u16>,
    remote: bool,
    next_ask: u64,
    asks: HashMap<u64, async_channel::Sender<Answer>>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "done", rename_all = "snake_case")]
enum Answer {
    Opened { result: Result<u16, OpenError> },
    Closed,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    Open {
        ask: u64,
        db: PathBuf,
        config: Config,
    },
    Close {
        ask: u64,
    },
}

struct SharedRunning(gpui_kit::Entity<Running>);

impl gpui_kit::Global for SharedRunning {}

pub fn init(cx: &mut gpui_kit::App) {
    use gpui_kit::AppContext;
    let remote = crate::ipc::is_child(cx);
    let running = cx.new(|_| Running {
        slot: Arc::new(Slot::default()),
        port: None,
        remote,
        next_ask: 0,
        asks: HashMap::new(),
    });
    cx.set_global(SharedRunning(running.clone()));
    if remote {
        crate::ipc::hold(KEY, &running, cx);
    } else {
        crate::ipc::share(KEY, &running, cx);
    }
}

pub fn shared(cx: &gpui_kit::App) -> gpui_kit::Entity<Running> {
    cx.global::<SharedRunning>().0.clone()
}

pub fn port(cx: &gpui_kit::App) -> Option<u16> {
    let running = shared(cx).read(cx);
    if running.remote {
        running.port
    } else {
        running.slot.port()
    }
}

pub fn start(
    db: PathBuf,
    config: Config,
    cx: &mut gpui_kit::App,
) -> gpui_kit::Task<Result<u16, OpenError>> {
    let failed = OpenError::Failed { port: config.port };
    let running = shared(cx);
    if running.read(cx).remote {
        let asked = running.update(cx, |r, cx| r.ask(|ask| Cmd::Open { ask, db, config }, cx));
        return cx.spawn(async move |_| match asked.recv().await {
            Ok(Answer::Opened { result }) => result,
            _ => Err(failed),
        });
    }
    running.update(cx, |r, cx| r.open_here(db, config, cx))
}

pub fn stop(cx: &mut gpui_kit::App) -> gpui_kit::Task<()> {
    let running = shared(cx);
    if running.read(cx).remote {
        let asked = running.update(cx, |r, cx| r.ask(|ask| Cmd::Close { ask }, cx));
        return cx.spawn(async move |_| {
            if asked.recv().await.is_err() {
                eprintln!("MCP の HTTP を止めた答えが、アプリから届きませんでした");
            }
        });
    }
    running.update(cx, |r, cx| r.close_here(cx))
}

impl Running {
    fn ask(
        &mut self,
        cmd: impl FnOnce(u64) -> Cmd,
        cx: &mut gpui_kit::Context<Self>,
    ) -> async_channel::Receiver<Answer> {
        let (tx, rx) = async_channel::bounded(1);
        self.next_ask += 1;
        let ask = self.next_ask;
        self.asks.insert(ask, tx);
        if !crate::ipc::call(KEY, &cmd(ask), cx) {
            self.asks.remove(&ask);
        }
        rx
    }

    fn open_here(
        &mut self,
        db: PathBuf,
        config: Config,
        cx: &mut gpui_kit::Context<Self>,
    ) -> gpui_kit::Task<Result<u16, OpenError>> {
        let slot = self.slot.clone();
        let opening = cx
            .background_executor()
            .spawn(async move { slot.open(&db, &config) });
        cx.spawn(async move |this, cx| {
            let opened = opening.await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                eprintln!("MCP の HTTP を開いたことを、ほかのウィンドウに知らせられませんでした");
            }
            opened
        })
    }

    fn close_here(&mut self, cx: &mut gpui_kit::Context<Self>) -> gpui_kit::Task<()> {
        let slot = self.slot.clone();
        let closing = cx.background_executor().spawn(async move { slot.close() });
        cx.spawn(async move |this, cx| {
            closing.await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                eprintln!("MCP の HTTP を止めたことを、ほかのウィンドウに知らせられませんでした");
            }
        })
    }
}

impl crate::ipc::Shared for Running {
    type Cmd = Cmd;

    fn shown(
        &self,
        _only: Option<&std::collections::HashSet<String>>,
        _cx: &gpui_kit::App,
    ) -> serde_json::Map<String, Value> {
        let mut fields = serde_json::Map::new();
        fields.insert("port".into(), json!(self.slot.port()));
        fields
    }

    fn take(&mut self, fields: serde_json::Map<String, Value>, cx: &mut gpui_kit::Context<Self>) {
        if let Some(port) = crate::ipc::field::<Option<u16>>(&fields, "port") {
            if self.port != port {
                self.port = port;
                cx.notify();
            }
        }
    }

    fn run(&mut self, cmd: Cmd, cx: &mut gpui_kit::Context<Self>) {
        let Some(from) = crate::ipc::caller(cx) else {
            return;
        };
        let (ask, done) = match cmd {
            Cmd::Open { ask, db, config } => {
                let opening = self.open_here(db, config, cx);
                (
                    ask,
                    cx.background_executor().spawn(async move {
                        Answer::Opened {
                            result: opening.await,
                        }
                    }),
                )
            }
            Cmd::Close { ask } => {
                let closing = self.close_here(cx);
                (
                    ask,
                    cx.background_executor().spawn(async move {
                        closing.await;
                        Answer::Closed
                    }),
                )
            }
        };
        cx.spawn(async move |_, cx| {
            let answer = done.await;
            let sent = cx.update(|cx| {
                serde_json::to_value(&answer).is_ok_and(|answer| {
                    crate::ipc::send_event_to(
                        from,
                        KEY,
                        json!({ "ask": ask, "answer": answer }),
                        cx,
                    )
                })
            });
            if !sent {
                eprintln!("MCP の HTTP の操作の答えを、頼んだウィンドウに返せませんでした");
            }
        })
        .detach();
    }

    fn take_event(&mut self, event: Value, _cx: &mut gpui_kit::Context<Self>) {
        let Some(ask) = event.get("ask").and_then(Value::as_u64) else {
            return;
        };
        let Some(tx) = self.asks.remove(&ask) else {
            return;
        };
        match event
            .get("answer")
            .cloned()
            .map(serde_json::from_value::<Answer>)
        {
            Some(Ok(answer)) => {
                if tx.try_send(answer).is_err() {
                    eprintln!("MCP の HTTP の操作の答えを、待っている画面に渡せませんでした");
                }
            }
            Some(Err(error)) => eprintln!("MCP の HTTP の操作の答えを読めませんでした: {error}"),
            None => eprintln!("MCP の HTTP の操作の答えがありません"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_core::lock;

    fn send(port: u16, raw: &str) -> (u16, Vec<(String, String)>, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut reader = BufReader::new(stream);
        let mut status = String::new();
        reader.read_line(&mut status).unwrap();
        let code = status.split(' ').nth(1).unwrap().parse().unwrap();
        let mut headers = Vec::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            let (name, value) = line.split_once(':').unwrap();
            headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
        }
        let length: usize = headers
            .iter()
            .find(|(n, _)| n == "content-length")
            .unwrap()
            .1
            .parse()
            .unwrap();
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        (code, headers, String::from_utf8(body).unwrap())
    }

    fn post(port: u16, extra: &str, body: &Value) -> (u16, Vec<(String, String)>, String) {
        let body = body.to_string();
        send(
            port,
            &format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n\
                 Accept: application/json, text/event-stream\r\n{extra}Content-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            ),
        )
    }

    fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
        headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn call(name: &str, args: Value) -> Value {
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
               "params": {"name": name, "arguments": args}})
    }

    #[test]
    fn answers_mcp_over_http_with_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut app = Store::open(&path).unwrap();
        let http = Http::start(path.clone(), 0).unwrap();
        let port = http.port();

        let (code, headers, body) = post(
            port,
            "",
            &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                    "params": {"protocolVersion": "2025-06-18",
                               "clientInfo": {"name": "Claude Code", "version": "1"}}}),
        );
        assert_eq!(code, 200, "{body}");
        let session = header(&headers, "mcp-session-id").unwrap().to_owned();
        let reply: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(reply["result"]["serverInfo"]["name"], crate::mcp::NAME);
        let (code, _, body) = post(
            port,
            &format!("Mcp-Session-Id: {session}\r\n"),
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        );
        assert_eq!((code, body.as_str()), (202, ""));

        let with_session = format!("Mcp-Session-Id: {session}\r\n");
        let (code, _, body) = post(
            port,
            &with_session,
            &call("create_task", json!({"title": "HTTP から"})),
        );
        assert_eq!(code, 200);
        let reply: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(reply["result"]["isError"], false, "{body}");
        let titles: Vec<String> = app
            .tasks(malakt_core::Scope::All, &Default::default())
            .unwrap()
            .into_iter()
            .map(|t| t.title)
            .collect();
        assert_eq!(titles, vec!["HTTP から".to_owned()]);

        let rule = app.keyless_rules().unwrap().remove(0);
        app.remove_keyless_rule(&rule.id).unwrap();
        let (_, _, body) = post(port, &with_session, &call("list_tasks", json!({})));
        let reply: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(reply["result"]["isError"], true);
        assert_eq!(reply["result"]["content"][0]["text"], crate::mcp::NEEDS_KEY);
        let issued = app.issue_access_key("HTTP", true, false).unwrap();
        let bearer = format!("{with_session}Authorization: Bearer {}\r\n", issued.secret);
        let (_, _, body) = post(port, &bearer, &call("list_tasks", json!({})));
        let reply: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(reply["result"]["isError"], false, "{body}");
        let (_, _, body) = post(port, &bearer, &call("create_task", json!({"title": "x"})));
        let reply: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(reply["result"]["isError"], true);
        lock::enable(&mut app).unwrap();
        let (_, _, body) = post(port, &bearer, &call("list_tasks", json!({})));
        let reply: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(reply["result"]["content"][0]["text"], crate::mcp::LOCKED);

        let (code, _, body) = post(
            port,
            "",
            &json!([{"jsonrpc": "2.0", "id": 5, "method": "ping"},
                    {"jsonrpc": "2.0", "method": "notifications/initialized"}]),
        );
        assert_eq!(code, 200);
        let reply: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(reply.as_array().unwrap().len(), 1);
        assert_eq!(reply[0]["id"], 5);

        let close = format!(
            "DELETE /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nMcp-Session-Id: {session}\r\n\
             Connection: close\r\n\r\n"
        );
        assert_eq!(send(port, &close).0, 200);
        assert_eq!(send(port, &close).0, 404);
        let (code, _, _) = post(port, &with_session, &call("list_tasks", json!({})));
        assert_eq!(code, 404);
        drop(http);
    }

    #[test]
    fn refuses_other_sites_and_other_paths() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        Store::open(&path).unwrap();
        let http = Http::start(path, 0).unwrap();
        let port = http.port();
        let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
        let (code, _, _) = post(port, "Origin: https://ij8nrifm.example\r\n", &ping);
        assert_eq!(code, 403);
        let (code, _, _) = post(port, &format!("Origin: http://localhost:{port}\r\n"), &ping);
        assert_eq!(code, 200);
        let body = ping.to_string();
        let raw = format!(
            "POST /mcp HTTP/1.1\r\nHost: evil.example:{port}\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n{body}",
            body.len()
        );
        assert_eq!(send(port, &raw).0, 403);
        let get = |path: &str| {
            format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
        };
        assert_eq!(send(port, &get("/")).0, 404);
        let (code, headers, _) = send(port, &get("/mcp"));
        assert_eq!(code, 405);
        assert_eq!(header(&headers, "allow"), Some("POST, DELETE"));
        let raw = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: 2\r\n\
             Connection: close\r\n\r\n{{x"
        );
        let (code, _, body) = send(port, &raw);
        assert_eq!(code, 400);
        assert!(body.contains("-32700"), "{body}");
        let (code, _, _) = post(port, "Mcp-Session-Id: nope\r\n", &ping);
        assert_eq!(code, 404);
    }

    #[test]
    fn keeps_the_connection_and_reads_chunks() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        Store::open(&path).unwrap();
        let http = Http::start(path, 0).unwrap();
        let port = http.port();
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}).to_string();
        let (a, b) = body.split_at(10);
        let raw = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\n\r\n{body}\
             POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nTransfer-Encoding: chunked\r\n\
             Connection: close\r\n\r\n{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n",
            body.len(),
            a.len(),
            b.len()
        );
        stream.write_all(raw.as_bytes()).unwrap();
        let mut all = String::new();
        stream.read_to_string(&mut all).unwrap();
        assert_eq!(all.matches("HTTP/1.1 200 OK").count(), 2, "{all}");
        assert_eq!(all.matches(r#""id":1"#).count(), 2, "{all}");
    }

    #[test]
    fn settings_and_reopening() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut store = Store::open(&path).unwrap();
        assert_eq!(config(&store).unwrap(), Config::default());
        let fixed = Config {
            autostart: true,
            mode: PortMode::Fixed,
            port: 40001,
        };
        save(&mut store, &fixed).unwrap();
        assert_eq!(config(&store).unwrap(), fixed);
        save(&mut store, &Config::default()).unwrap();
        assert!(store.setting(PORT_KEY).unwrap().is_none());
        assert!(store.setting(MODE_KEY).unwrap().is_none());
        assert_eq!(url(40001), "http://127.0.0.1:40001/mcp");
        assert_eq!(
            claude_add_command(40001, "mmak_x"),
            "claude mcp add --scope user --transport http malakt-mahoz http://127.0.0.1:40001/mcp --header \"Authorization: Bearer mmak_x\""
        );
        assert_eq!(PortMode::Auto.label(), "自動");
        assert_eq!(PortMode::Fixed.label(), "固定");
    }

    fn wait_until_free(port: u16) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while let Err(error) = TcpListener::bind(("127.0.0.1", port)) {
            assert!(
                Instant::now() < deadline,
                "ポート {port} いじめじめした所で: {error}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn wait_until_refused(port: u16) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while TcpStream::connect(("127.0.0.1", port)).is_ok() {
            assert!(
                Instant::now() < deadline,
                "ポート {port} ニャーニャー泣いていた"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn bind_outside_ephemeral_ports() -> TcpListener {
        (24000..32000)
            .find_map(|port| {
                let addr = SocketAddr::from(([127, 0, 0, 1], port));
                if TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok() {
                    return None;
                }
                TcpListener::bind(addr).ok()
            })
            .expect("24000〜31999 に、は書生という人間中で一番獰悪な種族であった")
    }

    #[test]
    fn opening_a_port_that_is_already_taken() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let _store = Store::open(&path).unwrap();
        let slot = Slot::default();
        let taken = bind_outside_ephemeral_ports();
        let busy = taken.local_addr().unwrap().port();

        let fixed = Config {
            autostart: false,
            mode: PortMode::Fixed,
            port: busy,
        };
        let error = slot.open(&path, &fixed).unwrap_err();
        assert_eq!(
            error,
            OpenError::Busy {
                port: busy,
                ours: false
            }
        );
        let text = error.to_string();
        assert!(
            text.contains(&format!("ポート {busy} はほかのアプリ")),
            "{text}"
        );
        assert!(!text.contains("os error"), "{text}");
        assert_eq!(slot.port(), None);

        let auto = Config {
            mode: PortMode::Auto,
            ..fixed
        };
        let port = slot.open(&path, &auto).unwrap();
        assert_ne!(port, busy);
        assert_eq!(slot.port(), Some(port));
        let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
        assert_eq!(post(port, "", &ping).0, 200);
        assert_eq!(slot.open(&path, &auto).unwrap(), port);

        assert!(slot.open(&path, &fixed).is_err());
        assert_eq!(slot.port(), Some(port));
        assert_eq!(post(port, "", &ping).0, 200);

        let other = Http::start(path.clone(), 0).unwrap();
        let theirs = Config {
            port: other.port(),
            ..fixed
        };
        assert_eq!(
            slot.open(&path, &theirs).unwrap_err(),
            OpenError::Busy {
                port: other.port(),
                ours: true
            }
        );
        drop(other);

        slot.close();
        let started = Instant::now();
        assert_eq!(
            slot.open(&path, &fixed).unwrap_err(),
            OpenError::Busy {
                port: busy,
                ours: false
            }
        );
        assert!(started.elapsed() < Duration::from_secs(3));

        drop(taken);
        wait_until_free(busy);
        assert_eq!(slot.open(&path, &fixed).unwrap(), busy);
        assert_eq!(slot.port(), Some(busy));
        slot.close();
        assert_eq!(slot.port(), None);
        wait_until_refused(busy);
    }
}
