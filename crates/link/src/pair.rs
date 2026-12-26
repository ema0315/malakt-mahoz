use anyhow::{bail, ensure, Context, Result};
use malakt_core::peer::{Packet, Selection};
use malakt_words::say;
use snow::{Builder, TransportState};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::{
    mpsc::{self, Receiver, Sender},
    Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

const LIMIT: usize = 64 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(120);
const IO: Duration = Duration::from_secs(12);

pub enum Event {
    Code(String),
    Received(Packet),
}

pub struct Pair {
    pub address: String,
    pub selection: Selection,
    receiver: Receiver<Result<Event>>,
    approve: Sender<Packet>,
    connection: Arc<Mutex<Option<TcpStream>>>,
}

fn local(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local() || ip.is_loopback()
}

pub fn addresses() -> Result<Vec<Ipv4Addr>> {
    Ok(if_addrs::get_if_addrs()?
        .into_iter()
        .filter_map(|i| match i.ip() {
            std::net::IpAddr::V4(ip) if local(ip) && !ip.is_loopback() => Some(ip),
            _ => None,
        })
        .collect())
}

impl Pair {
    pub fn start(selection: Selection, address: &str, listen: bool) -> Result<Self> {
        let endpoint: SocketAddrV4 = address
            .parse()
            .context(say!("IPv4 アドレスとポートを確認してください"))?;
        ensure!(
            local(*endpoint.ip()),
            say!("ローカルネットワークのアドレスを指定してください")
        );
        let listener = listen.then(|| TcpListener::bind(endpoint)).transpose()?;
        let address = match listener.as_ref() {
            Some(l) => l.local_addr()?.to_string(),
            None => address.into(),
        };
        let (tx, receiver) = mpsc::channel();
        let (approve, rx) = mpsc::channel();
        let connection = Arc::new(Mutex::new(None));
        let handle = connection.clone();
        thread::spawn(move || {
            let result = (|| -> Result<()> {
                let stream = if let Some(listener) = listener {
                    listener.set_nonblocking(true)?;
                    let deadline = Instant::now() + TIMEOUT;
                    loop {
                        ensure!(Instant::now() < deadline, say!("待ち時間を過ぎました"));
                        ensure!(
                            rx.try_recv() == Err(mpsc::TryRecvError::Empty),
                            say!("中止しました")
                        );
                        match listener.accept() {
                            Ok((socket, std::net::SocketAddr::V4(peer))) if local(*peer.ip()) => {
                                socket.set_nonblocking(false)?;
                                break socket;
                            }
                            Ok(_) => continue,
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                thread::sleep(Duration::from_millis(80))
                            }
                            Err(e) => return Err(e.into()),
                        }
                    }
                } else {
                    TcpStream::connect_timeout(&endpoint.into(), IO)?
                };
                *handle.lock().unwrap() = Some(stream.try_clone()?);
                let packet = exchange(stream, selection, !listen, &tx, rx)?;
                let _ = tx.send(Ok(Event::Received(packet)));
                Ok(())
            })();
            handle.lock().unwrap().take();
            if let Err(e) = result {
                let _ = tx.send(Err(e));
            }
        });
        Ok(Self {
            address,
            selection,
            receiver,
            approve,
            connection,
        })
    }

    pub fn poll(&self) -> Result<Option<Event>> {
        match self.receiver.try_recv() {
            Ok(result) => result.map(Some),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(_) => bail!(say!("接続が終了しました")),
        }
    }

    pub fn approve(&self, packet: Packet) -> Result<()> {
        self.approve
            .send(packet)
            .map_err(|_| anyhow::anyhow!(say!("時間切れです。接続し直してください")))
    }
}

impl Drop for Pair {
    fn drop(&mut self) {
        if let Some(socket) = self.connection.lock().unwrap().take() {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }
}

fn send(stream: &mut TcpStream, data: &[u8]) -> Result<()> {
    stream.write_all(&u16::try_from(data.len())?.to_be_bytes())?;
    stream.write_all(data)?;
    Ok(())
}

fn receive(stream: &mut TcpStream) -> Result<Vec<u8>> {
    let mut length = [0; 2];
    stream.read_exact(&mut length)?;
    let mut message = vec![0; usize::from(u16::from_be_bytes(length))];
    stream.read_exact(&mut message)?;
    Ok(message)
}

fn exchange(
    mut stream: TcpStream,
    selection: Selection,
    initiator: bool,
    events: &Sender<Result<Event>>,
    approval: Receiver<Packet>,
) -> Result<Packet> {
    stream.set_read_timeout(Some(IO))?;
    stream.set_write_timeout(Some(IO))?;
    let context = serde_json::to_vec(&("malakt.peer.v1", selection))?;
    let builder = Builder::new("Noise_NN_25519_ChaChaPoly_BLAKE2s".parse()?).prologue(&context)?;
    let mut hs = if initiator {
        builder.build_initiator()?
    } else {
        builder.build_responder()?
    };
    let mut buf = vec![0u8; 65535];
    for sending in [initiator, !initiator] {
        if sending {
            let len = hs.write_message(&[], &mut buf)?;
            send(&mut stream, &buf[..len])?;
        } else {
            ensure!(
                hs.read_message(&receive(&mut stream)?, &mut buf)? == 0,
                say!("接続を確認できません")
            );
        }
    }
    let code = hs.get_handshake_hash()[..12]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| format!("{:02X}{:02X}", p[0], p[1]))
        .collect::<Vec<_>>()
        .join(" ");
    let mut transport = hs.into_transport_mode()?;
    events
        .send(Ok(Event::Code(code)))
        .map_err(|_| anyhow::anyhow!(say!("中止しました")))?;
    let deadline = Instant::now() + TIMEOUT;
    let packet = approval
        .recv_timeout(TIMEOUT)
        .context(say!("承認の時間切れです"))?;
    let data = serde_json::to_vec(&packet)?;
    ensure!(
        data.len() <= LIMIT,
        say!("同期するデータが 64 MiB を超えます")
    );
    let len = transport.write_message(b"approved", &mut buf)?;
    send(&mut stream, &buf[..len])?;
    stream.set_read_timeout(Some(deadline.saturating_duration_since(Instant::now())))?;
    let len = transport.read_message(&receive(&mut stream)?, &mut buf)?;
    ensure!(
        &buf[..len] == b"approved" && Instant::now() <= deadline,
        say!("承認を確認できません")
    );
    stream.set_read_timeout(Some(IO))?;
    let mut received = Vec::new();
    for sending in [initiator, !initiator] {
        if sending {
            send_packet(&mut stream, &mut transport, &data, &mut buf)?;
        } else {
            received = read_packet(&mut stream, &mut transport, &mut buf)?;
        }
    }
    Ok(serde_json::from_slice(&received)?)
}

fn send_packet(
    stream: &mut TcpStream,
    state: &mut TransportState,
    data: &[u8],
    buf: &mut [u8],
) -> Result<()> {
    let n = state.write_message(&(data.len() as u32).to_be_bytes(), buf)?;
    send(stream, &buf[..n])?;
    for chunk in data.chunks(60000) {
        let n = state.write_message(chunk, buf)?;
        send(stream, &buf[..n])?;
    }
    Ok(())
}

fn read_packet(
    stream: &mut TcpStream,
    state: &mut TransportState,
    buf: &mut [u8],
) -> Result<Vec<u8>> {
    let n = state.read_message(&receive(stream)?, buf)?;
    let size = u32::from_be_bytes(buf[..n].try_into()?) as usize;
    ensure!(size <= LIMIT, say!("受信データが 64 MiB を超えます"));
    let mut bytes = Vec::with_capacity(size);
    while bytes.len() < size {
        let n = state.read_message(&receive(stream)?, buf)?;
        ensure!(
            n == (size - bytes.len()).min(60000),
            say!("データの長さが一致しません")
        );
        bytes.extend_from_slice(&buf[..n]);
    }
    Ok(bytes)
}
