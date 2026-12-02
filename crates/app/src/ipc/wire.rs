use std::io::{Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const MAX_FRAME: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Msg {
    Hello {
        token: String,
        id: u64,
        pid: u32,
    },
    State {
        key: String,
        fields: Map<String, Value>,
    },
    Event {
        key: String,
        event: Value,
    },
    Gone {
        key: String,
    },
    Ready,
    Call {
        key: String,
        cmd: Value,
    },
    Window(Value),
    Ask(Value),
}

pub fn write_msg(out: &mut impl Write, msg: &Msg) -> std::io::Result<()> {
    let body = serde_json::to_vec(msg)?;
    let len =
        u32::try_from(body.len()).map_err(|_| std::io::Error::other("メッセージが長すぎます"))?;
    out.write_all(&len.to_le_bytes())?;
    out.write_all(&body)?;
    out.flush()
}

pub fn read_msg(input: &mut impl Read) -> std::io::Result<Option<Msg>> {
    let mut len = [0u8; 4];
    match input.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(std::io::Error::other(format!(
            "メッセージの長さ（{len} バイト）が上限を超えています"
        )));
    }
    let mut body = vec![0u8; len];
    input.read_exact(&mut body)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(std::io::Error::other)
}

#[derive(Clone)]
pub struct Peer {
    out: async_channel::Sender<Msg>,
}

impl Peer {
    pub fn send(&self, msg: Msg) -> bool {
        self.out.try_send(msg).is_ok()
    }

    pub fn is_closed(&self) -> bool {
        self.out.is_closed()
    }
}

pub struct Inbox(pub async_channel::Receiver<Msg>);

pub fn pair() -> ((Peer, Inbox), (Peer, Inbox)) {
    let (a_tx, a_rx) = async_channel::unbounded();
    let (b_tx, b_rx) = async_channel::unbounded();
    (
        (Peer { out: a_tx }, Inbox(b_rx)),
        (Peer { out: b_tx }, Inbox(a_rx)),
    )
}

pub fn attach(stream: std::net::TcpStream, name: &str) -> std::io::Result<(Peer, Inbox)> {
    stream.set_nodelay(true)?;
    let mut reader = stream.try_clone()?;
    let mut writer = stream.try_clone()?;
    let (out_tx, out_rx) = async_channel::unbounded::<Msg>();
    let (in_tx, in_rx) = async_channel::unbounded::<Msg>();
    std::thread::Builder::new()
        .name(format!("ipc-write-{name}"))
        .spawn({
            let stream = stream.try_clone()?;
            move || {
                while let Ok(msg) = out_rx.recv_blocking() {
                    if let Err(error) = write_msg(&mut writer, &msg) {
                        eprintln!("プロセスの間のつながりに書けませんでした: {error}");
                        break;
                    }
                }
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        })?;
    std::thread::Builder::new()
        .name(format!("ipc-read-{name}"))
        .spawn(move || {
            loop {
                match read_msg(&mut reader) {
                    Ok(Some(msg)) => {
                        if in_tx.send_blocking(msg).is_err() {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        eprintln!("プロセスの間のつながりを読めませんでした: {error}");
                        break;
                    }
                }
            }
            let _ = stream.shutdown(std::net::Shutdown::Both);
        })?;
    Ok((Peer { out: out_tx }, Inbox(in_rx)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_reads_back_the_same() {
        let mut fields = Map::new();
        fields.insert("items".into(), serde_json::json!(["はい", 1, null]));
        let sent = [
            Msg::Hello {
                token: "ここで始め".into(),
                id: 3,
                pid: 42,
            },
            Msg::State {
                key: "session".into(),
                fields,
            },
            Msg::Event {
                key: "session".into(),
                event: serde_json::json!({"streaming": "た時ばか"}),
            },
            Msg::Ready,
            Msg::Call {
                key: "session".into(),
                cmd: serde_json::json!({"send": "泣いていた"}),
            },
        ];
        let mut buf = Vec::new();
        for msg in &sent {
            write_msg(&mut buf, msg).unwrap();
        }
        let mut input = buf.as_slice();
        let mut read = Vec::new();
        while let Some(msg) = read_msg(&mut input).unwrap() {
            read.push(msg);
        }
        assert_eq!(read, sent);
    }

    #[test]
    fn a_peer_is_closed_once_the_other_side_lets_go() {
        let ((a, _a_in), (_b, b_in)) = pair();
        assert!(!a.is_closed());
        assert!(a.send(Msg::Ready));
        assert_eq!(b_in.0.try_recv().unwrap(), Msg::Ready);
        drop(b_in);
        assert!(a.is_closed());
    }

    #[test]
    fn a_too_long_frame_is_an_error() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(read_msg(&mut buf.as_slice()).is_err());
    }

    #[test]
    fn a_cut_frame_is_an_error_and_an_empty_stream_is_the_end() {
        let mut buf = Vec::new();
        write_msg(&mut buf, &Msg::Ready).unwrap();
        buf.pop();
        assert!(read_msg(&mut buf.as_slice()).is_err());
        assert_eq!(read_msg(&mut [].as_slice()).unwrap(), None);
    }

    #[test]
    fn messages_cross_a_real_connection_both_ways() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (server, _) = listener.accept().unwrap();
        let (a, a_in) = attach(client, "a").unwrap();
        let (b, b_in) = attach(server, "b").unwrap();
        assert!(a.send(Msg::Ready));
        assert_eq!(b_in.0.recv_blocking().unwrap(), Msg::Ready);
        assert!(b.send(Msg::Gone { key: "x".into() }));
        assert_eq!(
            a_in.0.recv_blocking().unwrap(),
            Msg::Gone { key: "x".into() }
        );
        drop(a);
        assert!(b_in.0.recv_blocking().is_err());
        assert!(a_in.0.recv_blocking().is_err());
        drop(b);
    }
}
