use malakt_words::say;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use malakt_core::access::{self, Denied};
use malakt_core::Store;
use serde_json::{json, Value};

use crate::mcp::Server;

pub use malakt_core::mcp_config::{
    config, local_host, save, Config, PortMode, DEFAULT_PORT, HOST_KEY, MODE_KEY, PORT_KEY,
    USUAL_HOST,
};
pub const PATH: &str = "/mcp";
pub const HOOK_PATH: &str = "/webhook/";
const MAX_HEAD: usize = 64 * 1024;
const MAX_BODY: usize = 16 * 1024 * 1024;
const MAX_SESSIONS: usize = 64;
const IDLE: Duration = Duration::from_secs(120);

pub fn url(port: u16) -> String {
    malakt_core::access::http_url(port, PATH)
}

pub fn claude_add_command(port: u16, key: &str) -> String {
    malakt_core::access::claude_http_command(crate::mcp::NAME, &url(port), key)
}

pub struct Http {
    host: String,
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    accept: Option<std::thread::JoinHandle<()>>,
}

impl Http {
    pub fn start(db: PathBuf, port: u16) -> std::io::Result<Http> {
        Self::start_at(db, USUAL_HOST, port)
    }

    pub fn start_at(db: PathBuf, host: &str, port: u16) -> std::io::Result<Http> {
        let bound = if local_host(host) { "127.0.0.1" } else { host };
        let listener = TcpListener::bind((bound, port))?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Shared {
            stop: stop.clone(),
            db,
            host: host.to_owned(),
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
                        let said = say!("MCP の HTTP の接続を受けられませんでした: {error}", error);
                        eprintln!("{said}");
                    }
                }
            })?;
        Ok(Http {
            host: host.to_owned(),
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
        let mut reach = self.addr;
        if reach.ip().is_unspecified() {
            reach.set_ip(std::net::Ipv4Addr::LOCALHOST.into());
        }
        if TcpStream::connect_timeout(&reach, Duration::from_millis(500)).is_ok() {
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
        let host = self
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|h| h.host.clone());
        if let Some(now) = self.port() {
            if host.as_deref() == Some(config.host.as_str())
                && (now == config.port || config.mode == PortMode::Auto)
            {
                return Ok(now);
            }
        }
        let before = self.put(None);
        let before_at = before.as_ref().map(|h| (h.host.clone(), h.port()));
        drop(before);
        let opened = match config.mode {
            PortMode::Fixed => open_on(db, &config.host, config.port, true),
            PortMode::Auto => {
                let mut first = None;
                let mut found = None;
                for port in auto_ports(config.port) {
                    match open_on(db, &config.host, port, false) {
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
                if let Some((host, port)) = before_at {
                    self.put(Http::start_at(db.to_owned(), &host, port).ok());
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
            OpenError::Busy { port, ours: true } => f.write_str(&say!("ポート {port} は、ほかに起動している Malakt Mahoz が使っています。", port)),
            OpenError::Busy { port, ours: false } => f.write_str(&say!("ポート {port} はほかのアプリが使っています。ポートを自動にするか、別のポートにしてください。", port)),
            OpenError::Denied { port } => f.write_str(&say!("ポート {port} は OS が使わせないポートです（Windows が予約しているなど）。ポートを自動にするか、別のポートにしてください。", port)),
            OpenError::Failed { port } => f.write_str(&say!("ポート {port} で MCP を開けませんでした。", port)),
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

fn open_on(db: &Path, host: &str, port: u16, ask: bool) -> Result<Http, OpenError> {
    Http::start_at(db.to_owned(), host, port).map_err(|error| match error.kind() {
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
    stop: Arc<AtomicBool>,
    db: PathBuf,
    host: String,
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
        let (path, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
        if let Some(id) = path.strip_prefix(HOOK_PATH) {
            return self.hook(request, id, query);
        }
        if let Some(refused) = self.check_origin(request) {
            return refused;
        }
        if path != PATH {
            return Response::text(404, "Not Found", say!("MCP は {PATH} です。", PATH));
        }
        let session = request.header("mcp-session-id").map(str::to_owned);
        match request.method.as_str() {
            "POST" => self.post(request, session),
            "DELETE" => match session {
                Some(id) if self.close_session(&id) => Response::empty(200, "OK"),
                _ => Response::text(
                    404,
                    "Not Found",
                    say!("そのセッションはありません。").into(),
                ),
            },
            _ => Response::text(
                405,
                "Method Not Allowed",
                say!("POST か DELETE で送ってください。").into(),
            )
            .with_header("Allow", "POST, DELETE"),
        }
    }

    fn check_origin(&self, request: &Request) -> Option<Response> {
        let port = self.port;
        let open = !local_host(&self.host);
        let anywhere = open
            && self
                .host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_unspecified());
        let listed = |text: &str, scheme: &str| {
            [
                format!("{scheme}127.0.0.1:{port}"),
                format!("{scheme}localhost:{port}"),
                format!("{scheme}[::1]:{port}"),
                format!(
                    "{scheme}{}:{port}",
                    if open { &self.host } else { USUAL_HOST }
                ),
            ]
            .iter()
            .any(|ok| ok.eq_ignore_ascii_case(text))
        };
        let host = match request.header("host") {
            Some(host) if anywhere || listed(host, "") => host,
            _ => {
                return Some(Response::text(
                    403,
                    "Forbidden",
                    say!("この PC の 127.0.0.1 からだけつなげます。").into(),
                ))
            }
        };
        match request.header("origin") {
            None => None,
            Some(origin) if listed(origin, "http://") => None,
            Some(origin) if anywhere && malakt_core::mcp_config::same_origin(origin, host) => None,
            Some(_) => Some(Response::text(
                403,
                "Forbidden",
                say!("ほかのサイトからはつなげません。").into(),
            )),
        }
    }

    fn hook(&self, request: &Request, id: &str, query: &str) -> Response {
        if request.method != "POST" {
            return Response::text(
                405,
                "Method Not Allowed",
                say!("POST で送ってください。").into(),
            )
            .with_header("Allow", "POST");
        }
        let key = bearer(request).or_else(|| {
            query
                .split('&')
                .find_map(|pair| pair.strip_prefix("key="))
                .map(str::to_owned)
        });
        let body = String::from_utf8_lossy(&request.body);
        match receive(&self.db, key.as_deref(), id, &body) {
            Ok(Ok(true)) => Response::empty(202, "Accepted"),
            Ok(Ok(false)) => Response::text(
                409,
                "Conflict",
                say!("このルーティンは Webhook を受け付けていません。").into(),
            ),
            Ok(Err((status, reason, why))) => Response::text(status, reason, why),
            Err(error) => Response::text(404, "Not Found", error.to_string()),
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
        let key = bearer(request);
        if !local_host(&self.host) && !known_key(&self.db, key.as_deref()) {
            return Response::text(401, "Unauthorized", say!("アクセスキーが必要です。").into());
        }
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
                        say!("そのセッションはありません。initialize からやり直してください。")
                            .into(),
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
            .take_while(|_| !self.stop.load(Ordering::SeqCst))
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

fn bearer(request: &Request) -> Option<String> {
    request
        .header("authorization")
        .and_then(|auth| {
            let (scheme, token) = auth.trim().split_once(' ')?;
            scheme
                .eq_ignore_ascii_case("bearer")
                .then(|| token.trim().to_owned())
        })
        .filter(|key| !key.is_empty())
}

fn known_key(db: &Path, key: Option<&str>) -> bool {
    let (Some(key), Ok(mut store)) = (key, Store::open(db)) else {
        return false;
    };
    access::check(&mut store, Some(key), now_secs())
        .is_ok_and(|told| !matches!(told, Err(Denied::BadKey)))
}

fn now_secs() -> i64 {
    malakt_core::now_ms() / 1000
}

type Refusal = (u16, &'static str, String);

fn receive(
    db: &Path,
    key: Option<&str>,
    id: &str,
    body: &str,
) -> malakt_core::Result<Result<bool, Refusal>> {
    let mut store = Store::open(db)?;
    let Some(key) = key.filter(|k| !k.is_empty()) else {
        return Ok(Err((
            401,
            "Unauthorized",
            say!("アクセスキーが必要です。").into(),
        )));
    };
    match access::check(&mut store, Some(key), now_secs())? {
        Err(denied) => Ok(Err((401, "Unauthorized", denied.to_string()))),
        Ok(grant) if grant.read_only => Ok(Err((
            403,
            "Forbidden",
            say!("読み取りのみのキーは使えません。").into(),
        ))),
        Ok(_) => store.receive_hook(id, body).map(Ok),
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
            Ok(Some(_)) if shared.stop.load(Ordering::SeqCst) => return,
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
                say!("ヘッダーが大きすぎます。").into(),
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
                say!("HTTP のリクエストとして読めません。").into(),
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
            Some(n) => n.parse().map_err(|_| {
                Bad(
                    400,
                    "Bad Request",
                    say!("Content-Length が読めません。").into(),
                )
            })?,
        };
        if length > MAX_BODY {
            return Err(Bad(
                413,
                "Payload Too Large",
                say!("本文が大きすぎます。").into(),
            ));
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).map_err(|_| {
            Bad(
                400,
                "Bad Request",
                say!("本文が途中で切れています。").into(),
            )
        })?;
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
    let bad = || {
        Bad(
            400,
            "Bad Request",
            say!("本文（chunked）が読めません。").into(),
        )
    };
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
            return Err(Bad(
                413,
                "Payload Too Large",
                say!("本文が大きすぎます。").into(),
            ));
        }
        let start = body.len();
        body.resize(start + size, 0);
        reader.read_exact(&mut body[start..]).map_err(|_| bad())?;
        let mut end = [0u8; 2];
        reader.read_exact(&mut end).map_err(|_| bad())?;
    }
}
