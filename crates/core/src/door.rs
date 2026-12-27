use std::io::{BufRead, BufReader, Result, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

const KNOCK_WAIT: Duration = Duration::from_millis(300);

#[derive(Serialize, Deserialize)]
pub struct Door {
    pub port: u16,
    pub token: String,
    #[serde(default)]
    pub protocol: u32,
    #[serde(default)]
    pub build: String,
}

pub fn of_app(db: &Path) -> PathBuf {
    db.with_extension("app.json")
}

pub fn open(path: &Path, token: &str, protocol: u32) -> Result<TcpListener> {
    open_built(path, token, protocol, "")
}

pub fn open_built(path: &Path, token: &str, protocol: u32, build: &str) -> Result<TcpListener> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let door = Door {
        port: listener.local_addr()?.port(),
        token: token.to_owned(),
        protocol,
        build: build.to_owned(),
    };
    let _ = std::fs::remove_file(path);
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
    open.open(path)?.write_all(&serde_json::to_vec(&door)?)?;
    Ok(listener)
}

pub fn knock(path: &Path) -> Option<(TcpStream, Door)> {
    let door: Door = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let at = (Ipv4Addr::LOCALHOST, door.port).into();
    let stream = TcpStream::connect_timeout(&at, KNOCK_WAIT).ok()?;
    stream.set_nodelay(true).ok()?;
    Some((stream, door))
}

pub fn say(stream: &mut impl Write, what: &impl Serialize) -> Result<()> {
    let mut line = serde_json::to_vec(what)?;
    line.push(b'\n');
    stream.write_all(&line)
}

pub fn hear<T: serde::de::DeserializeOwned>(stream: TcpStream) -> impl Iterator<Item = T> {
    BufReader::new(stream)
        .lines()
        .map_while(std::result::Result::ok)
        .map_while(|line| serde_json::from_str(&line).ok())
}
