include!("../../core/src/mcp_transport.rs");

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

    fn open_once_free(slot: &Slot, path: &Path, config: &Config) -> u16 {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match slot.open(path, config) {
                Ok(port) => return port,
                Err(error) => assert!(Instant::now() < deadline, "{error}"),
            }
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
    fn a_fixed_port_that_is_taken_is_refused_and_opens_once_free() {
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

        drop(taken);
        assert_eq!(open_once_free(&slot, &path, &fixed), busy);
        assert_eq!(slot.port(), Some(busy));
        slot.close();
        assert_eq!(slot.port(), None);
        wait_until_refused(busy);
    }

    #[test]
    fn an_automatic_port_avoids_a_taken_one_and_stays_when_a_fixed_one_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let _store = Store::open(&path).unwrap();
        let slot = Slot::default();
        let taken = bind_outside_ephemeral_ports();
        let busy = taken.local_addr().unwrap().port();
        let auto = Config {
            autostart: false,
            mode: PortMode::Auto,
            port: busy,
        };
        let port = slot.open(&path, &auto).unwrap();
        assert_ne!(port, busy);
        assert_eq!(slot.port(), Some(port));
        let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
        assert_eq!(post(port, "", &ping).0, 200);
        assert_eq!(slot.open(&path, &auto).unwrap(), port);

        let fixed = Config {
            mode: PortMode::Fixed,
            ..auto
        };
        assert!(slot.open(&path, &fixed).is_err());
        assert_eq!(slot.port(), Some(port));
        assert_eq!(post(port, "", &ping).0, 200);
    }

    #[test]
    fn a_port_taken_by_this_app_is_told_as_ours() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let _store = Store::open(&path).unwrap();
        let slot = Slot::default();
        let other = Http::start(path.clone(), 0).unwrap();
        let theirs = Config {
            autostart: false,
            mode: PortMode::Fixed,
            port: other.port(),
        };
        assert_eq!(
            slot.open(&path, &theirs).unwrap_err(),
            OpenError::Busy {
                port: other.port(),
                ours: true
            }
        );
    }

    #[test]
    fn a_taken_port_is_refused_soon_after_closing_another() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let _store = Store::open(&path).unwrap();
        let slot = Slot::default();
        let taken = bind_outside_ephemeral_ports();
        let busy = taken.local_addr().unwrap().port();
        let auto = Config {
            autostart: false,
            mode: PortMode::Auto,
            port: busy,
        };
        slot.open(&path, &auto).unwrap();
        slot.close();
        let fixed = Config {
            mode: PortMode::Fixed,
            ..auto
        };
        let started = Instant::now();
        assert_eq!(
            slot.open(&path, &fixed).unwrap_err(),
            OpenError::Busy {
                port: busy,
                ours: false
            }
        );
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}
