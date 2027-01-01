use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{json, Value};

use crate::api::ToolDef;
use crate::files::{self, SentImage};
use crate::shell::Voice;

pub const SERVER: &str = "malakt_app";
pub const BRIDGE_ARG: &str = "acp-tools";
pub const ENV_PORT: &str = "MALAKT_MAHOZ_TOOLS_PORT";
pub const ENV_TOKEN: &str = "MALAKT_MAHOZ_TOOLS_TOKEN";
pub(crate) const STIRRED: &str = "\u{1}malakt-mahoz:tools";
const CONNECT_WAIT: Duration = Duration::from_secs(3);
const WSL_CONNECT_WAIT: Duration = Duration::from_secs(8);
const WSL_BRIDGE: &str =
    r#"WSLENV="${WSLENV:+$WSLENV:}@PORT@:@TOKEN@" exec "$(wslpath -u "$0")" @BRIDGE@"#;
const TOKEN_BYTES: usize = 32;
const PROTOCOL: &str = "2025-06-18";

#[derive(Debug)]
pub(crate) struct Call {
    pub id: Value,
    pub name: String,
    pub args: Value,
    to: Arc<Mutex<TcpStream>>,
}

impl Call {
    pub fn answer(self, text: &str, images: &[SentImage], failed: bool) -> std::io::Result<()> {
        let mut content = vec![json!({"type": "text", "text": text})];
        content.extend(images.iter().map(|image| {
            json!({"type": "image", "mimeType": image.mime, "data": files::base64(&image.bytes)})
        }));
        let result = json!({"content": content, "isError": failed});
        send(
            &self.to,
            &json!({"jsonrpc": "2.0", "id": self.id, "result": result}),
        )
    }
}

struct Shared {
    token: String,
    tools: Vec<Value>,
    voice: Voice,
    listed: AtomicBool,
    given_up: AtomicBool,
    closed: AtomicBool,
    calls: Mutex<Vec<Call>>,
    open: Mutex<Vec<TcpStream>>,
}

pub(crate) struct Desk {
    shared: Arc<Shared>,
    port: u16,
    wsl: bool,
}

fn launcher(program: &Path, wsl: bool) -> (String, Vec<String>) {
    let program = program.to_string_lossy().into_owned();
    if !wsl {
        return (program, vec![BRIDGE_ARG.to_owned()]);
    }
    let script = WSL_BRIDGE
        .replace("@PORT@", ENV_PORT)
        .replace("@TOKEN@", ENV_TOKEN)
        .replace("@BRIDGE@", BRIDGE_ARG);
    ("/bin/sh".to_owned(), vec!["-c".to_owned(), script, program])
}

impl std::fmt::Debug for Desk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Desk").field("port", &self.port).finish()
    }
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

fn send(to: &Mutex<TcpStream>, message: &Value) -> std::io::Result<()> {
    let mut to = held(to);
    to.write_all(format!("{message}\n").as_bytes())
}

fn new_token() -> std::io::Result<String> {
    let mut bytes = [0u8; TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl Desk {
    pub fn open(tools: &[ToolDef], voice: Voice, wsl: bool) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let tools = tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "inputSchema": t.schema}))
            .collect();
        let shared = Arc::new(Shared {
            token: new_token()?,
            tools,
            voice,
            listed: AtomicBool::new(false),
            given_up: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            calls: Mutex::default(),
            open: Mutex::default(),
        });
        let serving = shared.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if serving.closed.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(stream) = stream else { return };
                let serving = serving.clone();
                std::thread::spawn(move || {
                    if let Err(e) = serve(&serving, stream) {
                        eprintln!("{SERVER}: {e}");
                    }
                });
            }
        });
        Ok(Self { shared, port, wsl })
    }

    pub fn entry(&self) -> std::io::Result<Value> {
        let (command, args) = launcher(&std::env::current_exe()?, self.wsl);
        Ok(json!({
            "name": SERVER,
            "command": command,
            "args": args,
            "env": [
                {"name": ENV_PORT, "value": self.port.to_string()},
                {"name": ENV_TOKEN, "value": self.shared.token},
            ],
        }))
    }

    pub fn listed(&self) -> bool {
        self.shared.listed.load(Ordering::SeqCst)
    }

    pub fn given_up(&self) -> bool {
        self.shared.given_up.load(Ordering::SeqCst)
    }

    pub fn wait_for_the_agent(&self) {
        let shared = self.shared.clone();
        let wait = if self.wsl {
            WSL_CONNECT_WAIT
        } else {
            CONNECT_WAIT
        };
        std::thread::spawn(move || {
            std::thread::sleep(wait);
            shared.given_up.store(true, Ordering::SeqCst);
            shared.voice.hear(STIRRED);
        });
    }

    pub fn take_calls(&self) -> Vec<Call> {
        std::mem::take(&mut *held(&self.shared.calls))
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        for stream in held(&self.shared.open).drain(..) {
            drop(stream.shutdown(Shutdown::Both));
        }
        drop(TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)));
    }
}

fn serve(shared: &Shared, stream: TcpStream) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut token = String::new();
    (&mut reader)
        .take(TOKEN_BYTES as u64 * 2 + 2)
        .read_line(&mut token)?;
    if token.trim_end() != shared.token {
        return Ok(());
    }
    held(&shared.open).push(stream.try_clone()?);
    let to = Arc::new(Mutex::new(stream));
    for line in reader.lines() {
        let Ok(message) = serde_json::from_str::<Value>(&line?) else {
            continue;
        };
        let Some(id) = message.get("id").cloned() else {
            continue;
        };
        let params = &message["params"];
        let result = match message["method"].as_str() {
            Some("initialize") => json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or(PROTOCOL),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": SERVER, "version": env!("CARGO_PKG_VERSION")},
            }),
            Some("ping") => json!({}),
            Some("tools/list") => {
                send(
                    &to,
                    &json!({"jsonrpc": "2.0", "id": id, "result": {"tools": shared.tools}}),
                )?;
                shared.listed.store(true, Ordering::SeqCst);
                shared.voice.hear(STIRRED);
                continue;
            }
            Some("tools/call") => {
                let name = params["name"].as_str().unwrap_or_default().to_owned();
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let to = to.clone();
                held(&shared.calls).push(Call { id, name, args, to });
                shared.voice.hear(STIRRED);
                continue;
            }
            _ => {
                let error = json!({"code": -32601, "message": "not supported"});
                send(&to, &json!({"jsonrpc": "2.0", "id": id, "error": error}))?;
                continue;
            }
        };
        send(&to, &json!({"jsonrpc": "2.0", "id": id, "result": result}))?;
    }
    Ok(())
}

pub fn bridge() -> std::io::Result<()> {
    let missing = |name: &str| std::io::Error::other(format!("{name} is not set"));
    let port: u16 = std::env::var(ENV_PORT)
        .ok()
        .and_then(|port| port.parse().ok())
        .ok_or_else(|| missing(ENV_PORT))?;
    let token = std::env::var(ENV_TOKEN).map_err(|_| missing(ENV_TOKEN))?;
    let mut to = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    let mut from = to.try_clone()?;
    to.write_all(format!("{token}\n").as_bytes())?;
    std::thread::spawn(move || {
        let copied = std::io::copy(&mut std::io::stdin().lock(), &mut to);
        drop(to.shutdown(Shutdown::Write));
        copied
    });
    std::io::copy(&mut from, &mut std::io::stdout().lock())?;
    std::io::stdout().flush()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn dialed(name: &str) -> (Call, BufReader<TcpStream>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let from = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let to = Arc::new(Mutex::new(listener.accept().unwrap().0));
        let call = Call {
            id: json!(1),
            name: name.into(),
            args: json!({}),
            to,
        };
        (call, BufReader::new(from))
    }

    #[test]
    fn an_agent_on_this_side_starts_the_app_itself_as_the_bridge() {
        let program = Path::new("q7xk2mvp");
        assert_eq!(
            launcher(program, false),
            ("q7xk2mvp".to_owned(), vec![BRIDGE_ARG.to_owned()])
        );
    }

    #[test]
    fn an_agent_in_wsl_starts_the_windows_app_through_interop_with_the_token_in_the_env() {
        let program = r"C:\q7xk2mvp\h3nd8wzr.exe";
        let (command, args) = launcher(Path::new(program), true);
        assert_eq!(command, "/bin/sh");
        assert_eq!(args[0], "-c");
        assert_eq!(
            args[1],
            r#"WSLENV="${WSLENV:+$WSLENV:}MALAKT_MAHOZ_TOOLS_PORT:MALAKT_MAHOZ_TOOLS_TOKEN" exec "$(wslpath -u "$0")" acp-tools"#
        );
        assert_eq!(args[2], program);
    }

    #[test]
    fn an_image_in_a_tool_result_is_answered_as_an_image() {
        let (call, mut from) = dialed("view_image");
        let image = SentImage {
            path: "q7xk2mvp.png".into(),
            mime: "image/png",
            bytes: b"y9fz3wqd".to_vec(),
        };
        call.answer("h3nd8wzr", &[image], false).unwrap();
        let mut line = String::new();
        from.read_line(&mut line).unwrap();
        let said: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(
            said["result"]["content"],
            json!([
                {"type": "text", "text": "h3nd8wzr"},
                {"type": "image", "mimeType": "image/png", "data": files::base64(b"y9fz3wqd")},
            ])
        );
    }
}
