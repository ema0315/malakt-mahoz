use super::{Result, Turn, LIMIT};
use anyhow::{bail, ensure, Context};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tungstenite::{
    client::{client_with_config, IntoClientRequest},
    protocol::WebSocketConfig,
    Message,
};
use wasmi::Module;
use wasmi_wasi::{
    wasi_common::pipe::{ReadPipe, WritePipe},
    WasiCtxBuilder,
};

struct Channel {
    turn: Turn,
    input: VecDeque<u8>,
    line: Vec<u8>,
    error: Option<anyhow::Error>,
}

#[derive(Clone)]
struct Pipe(Arc<Mutex<Channel>>);

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut channel = self.0.lock().map_err(|_| io::ErrorKind::BrokenPipe)?;
        channel.input.read(buf)
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut channel = self.0.lock().map_err(|_| io::ErrorKind::BrokenPipe)?;
        if channel.error.is_some() {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        for chunk in buf.split_inclusive(|b| *b == b'\n') {
            if channel.line.len() + chunk.len() > channel.turn.available {
                channel.error = Some(anyhow::anyhow!("ACP の応答が上限を超えました"));
                return Err(io::ErrorKind::WriteZero.into());
            }
            channel.line.extend_from_slice(chunk);
            if chunk.ends_with(b"\n") {
                let bytes = std::mem::take(&mut channel.line);
                match channel.turn.receive(&bytes) {
                    Ok(Some(reply)) => {
                        channel.input.extend(reply.to_string().bytes());
                        channel.input.push_back(b'\n');
                    }
                    Ok(None) => (),
                    Err(e) => {
                        channel.error = Some(e);
                        return Err(io::ErrorKind::InvalidData.into());
                    }
                }
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn stdio(module: &Module, name: &str, turn: Turn) -> Result<Turn> {
    let input = format!("{}\n", turn.start()).into_bytes().into();
    let pipe = Pipe(Arc::new(Mutex::new(Channel {
        turn,
        input,
        line: vec![],
        error: None,
    })));
    let wasi = WasiCtxBuilder::new()
        .arg(name)?
        .stdin(Box::new(ReadPipe::new(pipe.clone())))
        .stdout(Box::new(WritePipe::new(pipe.clone())))
        .build();
    let execution = crate::programs::invoke(module, wasi);
    let channel = Arc::try_unwrap(pipe.0)
        .ok()
        .and_then(|m| m.into_inner().ok())
        .context("ACP の出力を読み取れません")?;
    if let Some(error) = channel.error {
        return Err(error);
    }
    ensure!(
        matches!(execution, Ok(0)),
        "端末内の ACP が停止しました。実行時間とメモリ上限を確認してください"
    );
    ensure!(
        channel.line.is_empty() && channel.turn.step == 0 && channel.input.is_empty(),
        "ACP の応答が完了しませんでした。標準入出力に対応する WASI を選択してください"
    );
    Ok(channel.turn)
}

struct Timed(TcpStream, Instant);

impl Timed {
    fn remaining(&self) -> io::Result<Option<Duration>> {
        self.1
            .checked_duration_since(Instant::now())
            .filter(|t| !t.is_zero())
            .map(Some)
            .ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}
impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.set_read_timeout(self.remaining()?)?;
        self.0.read(buf)
    }
}
impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.set_write_timeout(self.remaining()?)?;
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

pub(super) fn connect(endpoint: &str, token: &str, turn: Turn) -> Result<Turn> {
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    websocket(endpoint, token, turn, roots)
}

fn websocket(endpoint: &str, token: &str, mut turn: Turn, roots: RootCertStore) -> Result<Turn> {
    let url = url::Url::parse(endpoint).context("ACP の接続先を確認してください")?;
    ensure!(
        url.scheme() == "wss"
            && endpoint.starts_with("wss://")
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && !endpoint.contains(['@', '\\'])
            && !endpoint.contains(char::is_whitespace),
        "認証情報を含まない wss:// の URL を指定してください"
    );
    let host = url
        .host_str()
        .context("ホストを指定してください")?
        .trim_matches(['[', ']']);
    let mut request = url.as_str().into_client_request()?;
    if !token.is_empty() {
        let mut header = tungstenite::http::HeaderValue::from_str(&format!("Bearer {token}"))
            .context("トークンを確認してください")?;
        header.set_sensitive(true);
        request.headers_mut().insert("Authorization", header);
    }
    let deadline = Instant::now() + Duration::from_secs(60);
    let addresses = (host, url.port().unwrap_or(443))
        .to_socket_addrs()
        .context("ACP のホストを確認してください")?;
    let socket = addresses
        .take(8)
        .find_map(|a| {
            let left = deadline.checked_duration_since(Instant::now())?;
            TcpStream::connect_timeout(&a, left.min(Duration::from_secs(8))).ok()
        })
        .context("ACP サーバーに接続できません")?;
    let config =
        ClientConfig::builder_with_provider(rustls::crypto::ring::default_provider().into())
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
    let tls = ClientConnection::new(config.into(), host.to_owned().try_into()?)?;
    let stream = StreamOwned::new(tls, Timed(socket, deadline));
    let limits = WebSocketConfig::default()
        .max_message_size(Some(LIMIT))
        .max_frame_size(Some(LIMIT));
    let (mut ws, _) = client_with_config(request, stream, Some(limits)).map_err(|_| {
        anyhow::anyhow!("ACP に接続できません。WSS の URL・証明書・認証を確認してください")
    })?;
    ws.send(Message::text(turn.start().to_string()))?;
    while turn.step != 0 {
        ensure!(
            Instant::now() < deadline,
            "ACP の応答がタイムアウトしました"
        );
        match ws
            .read()
            .map_err(|_| anyhow::anyhow!("ACP との通信が中断されました"))?
        {
            Message::Text(text) => {
                if let Some(out) = turn.receive(text.as_bytes())? {
                    ws.send(Message::text(out.to_string()))?;
                }
            }
            Message::Close(_) => bail!("ACP との接続が閉じられました"),
            _ => (),
        }
    }
    let _ = ws.close(None);
    Ok(turn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use serde_json::{json, Value};
    use tungstenite::handshake::server::{Callback, ErrorResponse, Request, Response};

    struct VerifyUpgrade;

    impl Callback for VerifyUpgrade {
        fn on_request(
            self,
            req: &Request,
            reply: Response,
        ) -> std::result::Result<Response, ErrorResponse> {
            assert_eq!(req.headers()["Authorization"], "Bearer ym9pt6");
            assert_eq!(req.uri().path(), "/g73cfa");
            Ok(reply)
        }
    }

    #[test]
    fn secure_websocket_negotiates_a_model_and_only_collects_user_visible_text() {
        let store = p12_keystore::KeyStore::from_pkcs12(
            include_bytes!("../../../../../app/tests/fixtures/server.p12"),
            "w8dz3nq7",
            p12_keystore::Pkcs12ImportPolicy::Relaxed,
        )
        .unwrap();
        let (_, chain) = store.private_key_chain().unwrap();
        let certs: Vec<CertificateDer<'static>> = chain
            .certs()
            .iter()
            .map(|c| c.as_der().to_vec().into())
            .collect();
        let mut roots = RootCertStore::empty();
        roots.add(certs.last().unwrap().clone()).unwrap();
        let server = rustls::ServerConfig::builder_with_provider(
            rustls::crypto::ring::default_provider().into(),
        )
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            certs,
            PrivateKeyDer::Pkcs8(chain.key().as_der().to_vec().into()),
        )
        .unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("wss://{}/g73cfa", listener.local_addr().unwrap());
        let peer = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let wire = StreamOwned::new(
                rustls::ServerConnection::new(server.into()).unwrap(),
                stream,
            );
            let mut agent = tungstenite::accept_hdr(wire, VerifyUpgrade).unwrap();
            let mut exchange = |reply: Value| {
                let request: Value =
                    serde_json::from_str(agent.read().unwrap().to_text().unwrap()).unwrap();
                agent.send(Message::text(reply.to_string())).unwrap();
                request
            };
            let init = exchange(
                json!({"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentCapabilities":{"quota":{}}}}),
            );
            assert_eq!(init["method"], "initialize");
            assert_eq!(init["params"]["clientCapabilities"]["terminal"], false);
            assert_eq!(
                init["params"]["clientCapabilities"]["fs"]["writeTextFile"],
                false
            );
            let quota = exchange(
                json!({"jsonrpc":"2.0","id":6,"result":{"pools":[{"poolId":"fq3tk6","meters":[{"meterId":"zc5ph7","usedPercent":20}]}]}}),
            );
            assert_eq!(quota["method"], "quota/status");
            assert_eq!(quota["params"], json!({}));
            let new = exchange(
                json!({"jsonrpc":"2.0","id":2,"result":{"sessionId":"y5wr3p","configOptions":[{"category":"model","id":"d9ur8b","type":"select","currentValue":"v7ye4q","options":[{"group":"w2zs8j","options":[{"value":"fd4q5z"}]}]}]}}),
            );
            assert_eq!(new["method"], "session/new");
            assert_eq!(new["params"], json!({"cwd":"/vx4ju7","mcpServers":[]}));
            let select = exchange(
                json!({"jsonrpc":"2.0","id":3,"result":{"configOptions":[{"category":"thought_level","id":"ph38vp","type":"select","currentValue":"default","options":[{"value":"default"},{"value":"high"}]}]}}),
            );
            assert_eq!(select["method"], "session/set_config_option");
            assert_eq!(select["params"]["value"], "fd4q5z");
            let effort = exchange(json!({"jsonrpc":"2.0","id":5,"result":{"configOptions":[]}}));
            assert_eq!(effort["method"], "session/set_config_option");
            assert_eq!(effort["params"]["configId"], "ph38vp");
            assert_eq!(effort["params"]["value"], "high");
            let ask = exchange(
                json!({"jsonrpc":"2.0","id":"s8yk3n","method":"session/request_permission","params":{"sessionId":"y5wr3p"}}),
            );
            assert_eq!(ask["method"], "session/prompt");
            assert_eq!(ask["params"]["prompt"][0]["text"], "吾輩は猫である。");
            let permission = exchange(
                json!({"jsonrpc":"2.0","id":1,"method":"fs/read_text_file","params":{"sessionId":"y5wr3p","path":"/hm52v9"}}),
            );
            assert_eq!(permission["id"], "s8yk3n");
            assert_eq!(permission["result"]["outcome"]["outcome"], "cancelled");
            let update = |id: &str, kind: &str, text: &str| json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":id,"update":{"sessionUpdate":kind,"content":{"type":"text","text":text}}}});
            let fs = exchange(update("y5wr3p", "agent_thought_chunk", "hn83vw"));
            assert_eq!(fs["error"]["code"], -32601);
            for msg in [
                update("h4pzc2", "agent_message_chunk", "k8qy7w"),
                json!({"jsonrpc":"2.0","method":"quota/status_update","params":{"pools":[{"poolId":"fq3tk6","meters":[{"meterId":"zc5ph7","label":"fj6t9k","remaining":71,"unit":"pv38ts"}]}]}}),
                json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"y5wr3p","update":{"sessionUpdate":"usage_update","used":82,"size":422,"cost":{"amount":0.04,"currency":"jx8tp4"}}}}),
                json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"h4pzc2","update":{"sessionUpdate":"usage_update","used":29,"size":56}}}),
                update("y5wr3p", "agent_message_chunk", "名前は"),
                update("y5wr3p", "agent_message_chunk", "まだ無い。"),
                json!({"jsonrpc":"2.0","id":4,"result":{"stopReason":"end_turn"}}),
            ] {
                agent.send(Message::text(msg.to_string())).unwrap();
            }
            assert!(agent.read().unwrap().is_close());
        });
        let mut turn = Turn::new(
            "fd4q5z",
            "/vx4ju7",
            Some(json!([{"type":"text","text":"吾輩は猫である。"}])),
        )
        .unwrap();
        turn.effort = Some("high".into());
        let turn = websocket(&url, "ym9pt6", turn, roots).unwrap();
        peer.join().unwrap();
        assert_eq!(turn.answer, "名前はまだ無い。");
        assert_eq!(turn.current, "fd4q5z");
        assert_eq!(turn.quota.as_deref(), Some("fj6t9k 残り 71 pv38ts"));
        assert_eq!(
            turn.context.as_deref(),
            Some("コンテキスト 82 / 422 トークン　費用 0.04 jx8tp4")
        );
    }
}
