include!("../../core/src/mcp_transport.rs");

pub use crate::mcp_keys::bad_port;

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
            ..Config::default()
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
}
