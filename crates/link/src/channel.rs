use super::{code::short, key, Key, Keys, SHAKE, TEXT, WRITE};
use anyhow::{ensure, Context, Result};
use malakt_words::{mark, say, tell};
use snow::{Builder, HandshakeState, StatelessTransportState};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::Arc;
use std::time::Instant;

pub(super) const JOIN: &str = "Noise_XKpsk3_25519_ChaChaPoly_BLAKE2s";
pub(super) const OPEN: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";
const JOIN_PROLOGUE: &[u8] = b"malakt.link.v1/join";
const TYPED: &str = "Noise_XXpsk0_25519_ChaChaPoly_BLAKE2s";
const TYPED_PROLOGUE: &[u8] = b"malakt.link.v1/typed";
const OPEN_PROLOGUE: &[u8] = b"malakt.link.v1/open";
const KNOCK: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
const KNOCK_PROLOGUE: &[u8] = b"malakt.link.v1/knock";
const OVER: &str = mark!("登録の受け付けが終わっています。PC でコードを出し直してください");
pub const UNKNOWN: &str = mark!("この PC に登録されていません。登録し直してください");
const PART: usize = 60_000;
const FRAME: usize = 65_535;
const LINGER: std::time::Duration = std::time::Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Join,
    Open,
    Typed,
    Knock,
}

impl Kind {
    fn byte(self) -> u8 {
        match self {
            Self::Join => 1,
            Self::Open => 2,
            Self::Typed => 3,
            Self::Knock => 4,
        }
    }
}

pub(super) struct Shaken {
    pub sender: Sender,
    pub receiver: Receiver,
    pub remote: Key,
}

pub(super) struct Sender {
    stream: TcpStream,
    state: Arc<StatelessTransportState>,
    nonce: u64,
    out: Vec<u8>,
}

pub(super) struct Receiver {
    stream: TcpStream,
    state: Arc<StatelessTransportState>,
    nonce: u64,
}

struct Until<'a> {
    stream: &'a TcpStream,
    at: Instant,
}

impl Read for Until<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.at.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        match self.stream.set_read_timeout(Some(left)) {
            Err(e) if e.kind() != std::io::ErrorKind::InvalidInput => return Err(e),
            _ => {}
        }
        self.stream.read(buf)
    }
}

fn frame(stream: &mut impl Read, most: usize) -> Result<Vec<u8>> {
    let mut length = [0; 2];
    stream.read_exact(&mut length)?;
    let length = usize::from(u16::from_be_bytes(length));
    ensure!(
        length <= most,
        say!("PC と通信できませんでした。PC とスマホのアプリを更新してください")
    );
    let mut bytes = vec![0; length];
    stream.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn put(stream: &mut TcpStream, bytes: &[u8]) -> Result<()> {
    let mut out = Vec::with_capacity(bytes.len() + 2);
    out.extend(u16::try_from(bytes.len())?.to_be_bytes());
    out.extend(bytes);
    stream.write_all(&out)?;
    Ok(())
}

fn shake(
    mut state: HandshakeState,
    mut stream: TcpStream,
    refused: &'static str,
) -> Result<Shaken> {
    let until = Instant::now() + SHAKE;
    let mut buf = vec![0; 1024];
    while !state.is_handshake_finished() {
        if state.is_my_turn() {
            let len = state.write_message(&[], &mut buf)?;
            put(&mut stream, &buf[..len])?;
        } else {
            let got = frame(
                &mut Until {
                    stream: &stream,
                    at: until,
                },
                512,
            )?;
            ensure!(!got.is_empty(), refused);
            ensure!(
                state.read_message(&got, &mut buf)? == 0,
                say!("PC と通信できませんでした。PC とスマホのアプリを更新してください")
            );
        }
    }
    let remote = key(state
        .get_remote_static()
        .context(say!("相手の鍵を確認できません"))?)?;
    let state = Arc::new(state.into_stateless_transport_mode()?);
    stream.set_read_timeout(Some(SHAKE))?;
    Ok(Shaken {
        sender: Sender {
            stream: stream.try_clone()?,
            state: state.clone(),
            nonce: 0,
            out: vec![0; FRAME],
        },
        receiver: Receiver {
            stream,
            state,
            nonce: 0,
        },
        remote,
    })
}

pub(super) fn ready(stream: &TcpStream) -> Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(WRITE))?;
    stream.set_read_timeout(Some(SHAKE))?;
    Ok(())
}

pub(super) fn begin(
    mut stream: TcpStream,
    kind: Kind,
    keys: &Keys,
    host: &Key,
    once: Option<&Key>,
) -> Result<Shaken> {
    ready(&stream)?;
    let (name, prologue, refused) = match kind {
        Kind::Join => (JOIN, JOIN_PROLOGUE, tell(OVER)),
        Kind::Open => (OPEN, OPEN_PROLOGUE, UNKNOWN),
        Kind::Typed => (TYPED, TYPED_PROLOGUE, tell(OVER)),
        Kind::Knock => (KNOCK, KNOCK_PROLOGUE, tell(OVER)),
    };
    let mut builder = Builder::new(name.parse()?)
        .prologue(prologue)?
        .local_private_key(&keys.secret)?;
    if matches!(kind, Kind::Join | Kind::Open) {
        builder = builder.remote_public_key(host)?;
    }
    if let Some(once) = once {
        builder = builder.psk(if kind == Kind::Typed { 0 } else { 3 }, once)?;
    }
    stream.write_all(&[kind.byte()])?;
    shake(builder.build_initiator()?, stream, refused)
}

#[cfg(any(feature = "host", not(any(target_os = "ios", target_os = "android"))))]
pub(super) fn refuse(stream: &mut TcpStream) {
    if stream.write_all(&[0, 0]).is_ok() {
        drain(stream);
    }
}

pub(super) fn drain(stream: &TcpStream) {
    let _ = stream.shutdown(Shutdown::Write);
    let mut rest = Until {
        stream,
        at: Instant::now() + LINGER,
    };
    let mut buf = [0; 512];
    while rest.read(&mut buf).is_ok_and(|read| read > 0) {}
}

pub(super) fn kind(stream: &TcpStream) -> Result<Kind> {
    let mut first = [0];
    Until {
        stream,
        at: Instant::now() + SHAKE,
    }
    .read_exact(&mut first)?;
    [Kind::Join, Kind::Open, Kind::Typed, Kind::Knock]
        .into_iter()
        .find(|kind| kind.byte() == first[0])
        .context(say!(
            "PC と通信できませんでした。PC とスマホのアプリを更新してください"
        ))
}

#[cfg(any(feature = "host", not(any(target_os = "ios", target_os = "android"))))]
pub(super) fn accept_join(stream: TcpStream, keys: &Keys, once: &Key) -> Result<Shaken> {
    let builder = Builder::new(JOIN.parse()?)
        .prologue(JOIN_PROLOGUE)?
        .local_private_key(&keys.secret)?
        .psk(3, once)?;
    shake(builder.build_responder()?, stream, tell(OVER))
}

#[cfg(any(feature = "host", not(any(target_os = "ios", target_os = "android"))))]
pub(super) fn accept_typed(stream: TcpStream, keys: &Keys, typed: &Key) -> Result<Shaken> {
    let builder = Builder::new(TYPED.parse()?)
        .prologue(TYPED_PROLOGUE)?
        .local_private_key(&keys.secret)?
        .psk(0, typed)?;
    shake(builder.build_responder()?, stream, tell(OVER))
}

pub(super) fn accept_knock(stream: TcpStream, keys: &Keys) -> Result<Shaken> {
    ready(&stream)?;
    ensure!(
        kind(&stream)? == Kind::Knock,
        say!("PC と通信できませんでした。PC とスマホのアプリを更新してください")
    );
    let builder = Builder::new(KNOCK.parse()?)
        .prologue(KNOCK_PROLOGUE)?
        .local_private_key(&keys.secret)?;
    shake(builder.build_responder()?, stream, tell(OVER))
}

#[cfg(any(feature = "host", not(any(target_os = "ios", target_os = "android"))))]
pub(super) fn accept_open(
    mut stream: TcpStream,
    keys: &Keys,
    known: impl FnOnce(&Key) -> bool,
) -> Result<Shaken> {
    let mut state = Builder::new(OPEN.parse()?)
        .prologue(OPEN_PROLOGUE)?
        .local_private_key(&keys.secret)?
        .build_responder()?;
    let first = frame(
        &mut Until {
            stream: &stream,
            at: Instant::now() + SHAKE,
        },
        512,
    )?;
    let mut buf = vec![0; 1024];
    ensure!(
        state.read_message(&first, &mut buf)? == 0,
        say!("PC と通信できませんでした。PC とスマホのアプリを更新してください")
    );
    let remote = key(state
        .get_remote_static()
        .context(say!("相手の鍵を確認できません"))?)?;
    if !known(&remote) {
        refuse(&mut stream);
        anyhow::bail!(UNKNOWN);
    }
    shake(state, stream, UNKNOWN)
}

impl Sender {
    pub fn send(&mut self, data: &[u8]) -> Result<()> {
        let mut parts = data.chunks(PART).peekable();
        let mut plain = Vec::with_capacity(data.len().min(PART) + 1);
        loop {
            let part = parts.next().unwrap_or_default();
            let last = parts.peek().is_none();
            plain.clear();
            plain.push(u8::from(last));
            plain.extend_from_slice(part);
            let len = self
                .state
                .write_message(self.nonce, &plain, &mut self.out)?;
            self.nonce += 1;
            put(&mut self.stream, &self.out[..len])?;
            if last {
                return Ok(());
            }
        }
    }

    pub fn close(&self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

impl Receiver {
    pub fn receive(&mut self) -> Result<Vec<u8>> {
        self.read(None)
    }

    pub fn receive_soon(&mut self) -> Result<Vec<u8>> {
        self.read(Some(Instant::now() + SHAKE))
    }

    fn read(&mut self, until: Option<Instant>) -> Result<Vec<u8>> {
        let mut all = Vec::new();
        let mut plain = vec![0; FRAME];
        loop {
            let got = match until {
                Some(at) => {
                    let stream = &self.stream;
                    frame(&mut Until { stream, at }, FRAME)?
                }
                None => frame(&mut self.stream, FRAME)?,
            };
            let len = self.state.read_message(self.nonce, &got, &mut plain)?;
            self.nonce += 1;
            let (last, part) = plain[..len].split_first().context(say!(
                "PC と通信できませんでした。PC とスマホのアプリを更新してください"
            ))?;
            ensure!(
                all.len() + part.len() <= TEXT,
                say!("届いた内容が大きすぎます")
            );
            all.extend_from_slice(part);
            if *last == 1 {
                return Ok(all);
            }
        }
    }

    pub fn patience(&self, wait: std::time::Duration) -> Result<()> {
        self.stream.set_read_timeout(Some(wait))?;
        Ok(())
    }

    pub fn socket(&self) -> Result<TcpStream> {
        Ok(self.stream.try_clone()?)
    }
}

pub(super) fn named(value: &serde_json::Value) -> String {
    let name = short(value["name"].as_str().unwrap_or_default());
    if name.is_empty() {
        say!("スマホ").to_owned()
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::time::Duration;

    #[test]
    fn a_drained_connection_is_read_to_its_end_and_closed_for_writing() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut stream, _) = listener.accept().unwrap();
        peer.write_all(b"q7xk2mvp").unwrap();
        peer.shutdown(Shutdown::Write).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        drain(&stream);
        let mut rest = [0; 8];
        assert_eq!(stream.read(&mut rest).unwrap(), 0);
        assert_eq!(peer.read(&mut rest).unwrap(), 0);
    }
}
