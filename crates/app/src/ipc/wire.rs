//! プロセスの間で送り合うメッセージと、その送り方。
//!
//! 1 通は「長さ（4 バイト、リトルエンディアン）＋ JSON」。読み書きはそれぞれ専用のスレッドで行い、
//! UI スレッドは channel から受け取るだけにする（読み書きで画面を止めない）。

use std::io::{Read, Write};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// 1 通の上限。これより長い長さが届いたら、壊れたつながりとして切る。
const MAX_FRAME: usize = 256 * 1024 * 1024;

/// プロセスの間のメッセージ。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Msg {
    /// 子のプロセスが最初に送る。親が渡した合言葉と番号、子のプロセス ID。
    Hello { token: String, id: u64, pid: u32 },
    /// 持ち主から写しへ。`key` のものの、変わった項目。
    State {
        key: String,
        fields: Map<String, Value>,
    },
    /// 持ち主から写しへ。項目では表せない知らせ（書きかけの返事が伸びた、など）。
    Event { key: String, event: Value },
    /// 持ち主から写しへ。`key` のものがなくなった。
    Gone { key: String },
    /// 持ち主から写しへ。今あるものを全部送り終えた（子はここでウィンドウを開く）。
    Ready,
    /// 写しから持ち主へ。`key` のものへの操作。
    Call { key: String, cmd: Value },
    /// 子から親へ。子のウィンドウの様子。
    Window(Value),
    /// 親から子へ。子のウィンドウへの頼み（前に出す、閉じる、など）。
    Ask(Value),
}

/// 1 通を書く。
pub fn write_msg(out: &mut impl Write, msg: &Msg) -> std::io::Result<()> {
    let body = serde_json::to_vec(msg)?;
    let len =
        u32::try_from(body.len()).map_err(|_| std::io::Error::other("メッセージが長すぎます"))?;
    out.write_all(&len.to_le_bytes())?;
    out.write_all(&body)?;
    out.flush()
}

/// 1 通を読む。つながりが閉じていれば `Ok(None)`。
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

/// 相手へ送る口。何本でも複製できる。送るだけで待たない。
#[derive(Clone)]
pub struct Peer {
    out: async_channel::Sender<Msg>,
}

impl Peer {
    /// 送る。相手とのつながりがもう切れていれば `false`。
    pub fn send(&self, msg: Msg) -> bool {
        self.out.try_send(msg).is_ok()
    }

    /// つながりが切れているか。
    pub fn is_closed(&self) -> bool {
        self.out.is_closed()
    }
}

/// 相手から届いたものを受け取る口。つながりが切れると、受け取りが終わる。
pub struct Inbox(pub async_channel::Receiver<Msg>);

/// 同じプロセスの中でつないだ 2 つの口（片方の送る口と受け取る口、もう片方の送る口と受け取る口）。
/// テストで、親と子を 1 つのプロセスで動かすのに使う。
pub fn pair() -> ((Peer, Inbox), (Peer, Inbox)) {
    let (a_tx, a_rx) = async_channel::unbounded();
    let (b_tx, b_rx) = async_channel::unbounded();
    (
        (Peer { out: a_tx }, Inbox(b_rx)),
        (Peer { out: b_tx }, Inbox(a_rx)),
    )
}

/// TCP のつながりを、読み書きのスレッドにつなぐ。どちらかのスレッドが終わったら（相手が閉じた、
/// こちらの送る口を全部捨てた）、つながりを閉じる。相手の受け取りも、それで終わる。
pub fn attach(stream: std::net::TcpStream, name: &str) -> std::io::Result<(Peer, Inbox)> {
    // 小さなメッセージ（操作、書きかけの返事）をまとめず、すぐ送る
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
                // もう閉じたつながりなら、閉じる失敗は気にしなくてよい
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
            // もう閉じたつながりなら、閉じる失敗は気にしなくてよい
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
                token: "言しこの憲".into(),
                id: 3,
                pid: 42,
            },
            Msg::State {
                key: "session".into(),
                fields,
            },
            Msg::Event {
                key: "session".into(),
                event: serde_json::json!({"streaming": "によるも"}),
            },
            Msg::Ready,
            Msg::Call {
                key: "session".into(),
                cmd: serde_json::json!({"send": "つて平和を"}),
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
        // 片方が送る口を全部捨てると、つながりが閉じ、もう片方の受け取りも終わる
        drop(a);
        assert!(b_in.0.recv_blocking().is_err());
        assert!(a_in.0.recv_blocking().is_err());
        drop(b);
    }
}
