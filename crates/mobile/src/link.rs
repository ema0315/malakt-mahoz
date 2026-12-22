mod channel;
mod code;
mod guest;
#[cfg(any(feature = "stage", not(any(target_os = "ios", target_os = "android"))))]
pub mod host;

pub(crate) use channel::UNKNOWN;
pub use code::Code;
pub use guest::{join, Guest, Join, Joined, Said};

use anyhow::{Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::net::IpAddr;
use std::time::Duration;

pub const PING: Duration = Duration::from_secs(15);
pub const SILENCE: Duration = Duration::from_secs(40);
pub const APPROVAL: Duration = Duration::from_secs(180);
const SHAKE: Duration = Duration::from_secs(10);
const WRITE: Duration = Duration::from_secs(20);
const TEXT: usize = 32 * 1024 * 1024;

pub type Key = [u8; 32];

#[derive(Clone, PartialEq, Eq)]
pub struct Keys {
    secret: Key,
    pub public: Key,
}

impl Keys {
    pub fn generate() -> Result<Self> {
        let pair = snow::Builder::new(channel::OPEN.parse()?).generate_keypair()?;
        Ok(Self {
            secret: key(&pair.private)?,
            public: key(&pair.public)?,
        })
    }

    pub fn parse(text: &str) -> Result<Self> {
        let bytes = URL_SAFE_NO_PAD.decode(text).ok();
        let bytes = bytes
            .as_deref()
            .and_then(|bytes| bytes.split_at_checked(32))
            .context("接続の鍵を読めません")?;
        Ok(Self {
            secret: key(bytes.0)?,
            public: key(bytes.1)?,
        })
    }

    pub fn text(&self) -> String {
        URL_SAFE_NO_PAD.encode([self.secret, self.public].concat())
    }
}

pub fn key(bytes: &[u8]) -> Result<Key> {
    bytes.try_into().ok().context("接続の鍵を読めません")
}

pub fn key_text(key: &Key) -> String {
    URL_SAFE_NO_PAD.encode(key)
}

pub fn key_of(text: &str) -> Result<Key> {
    key(&URL_SAFE_NO_PAD
        .decode(text)
        .ok()
        .context("接続の鍵を読めません")?)
}

pub fn tailnet(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            a == 100 && (64..128).contains(&b)
        }
        IpAddr::V6(ip) => ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

fn tailnet_of(found: &[(String, IpAddr)]) -> Vec<IpAddr> {
    let named = |name: &str| name.to_ascii_lowercase().contains("tailscale");
    let marked = |name: &str| {
        found
            .iter()
            .any(|(other, ip)| other == name && ip.is_ipv6() && tailnet(*ip))
    };
    let mut out: Vec<IpAddr> = found
        .iter()
        .filter(|(name, ip)| tailnet(*ip) && (named(name) || marked(name)))
        .map(|(_, ip)| *ip)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

pub fn addresses() -> Vec<IpAddr> {
    let found: Vec<(String, IpAddr)> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .map(|one| (one.name.clone(), one.ip()))
        .collect();
    tailnet_of(&found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str, ip: &str) -> (String, IpAddr) {
        (name.to_owned(), ip.parse().unwrap())
    }

    #[test]
    fn only_the_addresses_of_tailscale_are_used() {
        let found = [
            at("lo", "127.0.0.1"),
            at("eth0", "192.168.20.7"),
            at("wwan0", "100.80.3.9"),
            at("tailscale0", "100.101.7.4"),
            at("Tailscale", "100.64.0.2"),
            at("utun4", "100.70.1.2"),
            at("utun5", "100.127.255.254"),
            at("utun5", "fd7a:115c:a1e0::7c2:9"),
            at("ts", "100.90.1.1"),
            at("ts", "fd7a:115c:a1e0::9f2:1"),
            at("ts", "fe80::1"),
        ];
        let used: Vec<String> = tailnet_of(&found).iter().map(ToString::to_string).collect();
        assert_eq!(
            used,
            [
                "100.64.0.2",
                "100.90.1.1",
                "100.101.7.4",
                "100.127.255.254",
                "fd7a:115c:a1e0::7c2:9",
                "fd7a:115c:a1e0::9f2:1",
            ]
        );
    }

    #[test]
    fn keys_are_read_back_from_their_text() {
        let keys = Keys::generate().unwrap();
        assert!(Keys::parse(&keys.text()).unwrap() == keys);
        assert_eq!(key_of(&key_text(&keys.public)).unwrap(), keys.public);
        assert!(Keys::parse("q7xk2mvp").is_err());
    }
}
