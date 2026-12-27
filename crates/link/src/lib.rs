mod channel;
mod code;
pub mod cookies;
mod guest;
#[cfg(any(feature = "host", not(any(target_os = "ios", target_os = "android"))))]
pub mod host;
pub mod knock;
pub mod pair;
pub mod typed;

pub use channel::UNKNOWN;
pub use code::Code;
pub use code::HEAD;
pub use guest::{join, join_typed, Guest, Join, Joined, Said};
use malakt_words::{mark, say};

use anyhow::{Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

pub const PING: Duration = Duration::from_secs(15);
pub const SILENCE: Duration = Duration::from_secs(40);
pub const APPROVAL: Duration = Duration::from_secs(180);
const SHAKE: Duration = Duration::from_secs(10);
const WRITE: Duration = Duration::from_secs(20);
pub const NEEDS_LOCK: &str = mark!("スマホのアプリのロックをオンにする必要があります");
pub const PC_NEEDS_LOCK: &str = mark!("PC のアプリのロックをオンにする必要があります");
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
            .context(say!("接続の鍵を読めません"))?;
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
    bytes.try_into().ok().context(say!("接続の鍵を読めません"))
}

pub fn key_text(key: &Key) -> String {
    URL_SAFE_NO_PAD.encode(key)
}

pub fn key_of(text: &str) -> Result<Key> {
    key(&URL_SAFE_NO_PAD
        .decode(text)
        .ok()
        .context(say!("接続の鍵を読めません"))?)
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

pub fn near(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(ip) if ip.is_private())
}

const ELSEWHERE: [&str; 13] = [
    "docker",
    "br-",
    "veth",
    "virbr",
    "vethernet",
    "vmnet",
    "vboxnet",
    "virtualbox",
    "vmware",
    "utun",
    "tun",
    "tap",
    "wg",
];

fn near_of(found: &[(String, IpAddr)]) -> Vec<IpAddr> {
    let mut out: Vec<IpAddr> = found
        .iter()
        .filter(|(name, ip)| {
            let name = name.to_ascii_lowercase();
            near(*ip) && !ELSEWHERE.iter().any(|other| name.starts_with(other))
        })
        .map(|(_, ip)| *ip)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

pub fn neighbours() -> Vec<IpAddr> {
    around(&near_of(&interfaces()))
}

fn around(own: &[IpAddr]) -> Vec<IpAddr> {
    let mut nets: Vec<[u8; 3]> = own
        .iter()
        .filter_map(|ip| match ip {
            IpAddr::V4(ip) => ip.octets().first_chunk::<3>().copied(),
            IpAddr::V6(_) => None,
        })
        .collect();
    nets.dedup();
    nets.iter()
        .flat_map(|[a, b, c]| (1..255).map(|d| IpAddr::V4(Ipv4Addr::new(*a, *b, *c, d))))
        .filter(|ip| !own.contains(ip))
        .collect()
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

pub fn addresses(outside: bool) -> Vec<IpAddr> {
    let found = interfaces();
    let mut all = near_of(&found);
    if outside {
        all.extend(tailnet_of(&found));
    }
    all
}

fn interfaces() -> Vec<(String, IpAddr)> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .map(|one| (one.name.clone(), one.ip()))
        .collect()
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
    fn only_the_addresses_of_the_local_network_are_used() {
        let found = [
            at("lo", "127.0.0.1"),
            at("docker0", "172.17.0.1"),
            at("vEthernet (WSL)", "172.29.16.1"),
            at("en0", "192.168.20.7"),
            at("eth0", "10.4.0.9"),
            at("utun4", "10.8.0.2"),
            at("tailscale0", "100.101.7.4"),
            at("en1", "203.0.113.5"),
        ];
        let used: Vec<String> = near_of(&found).iter().map(ToString::to_string).collect();
        assert_eq!(used, ["10.4.0.9", "192.168.20.7"]);
    }

    #[test]
    fn a_moved_pc_is_looked_for_in_the_same_network() {
        let all = around(&["192.168.20.7".parse().unwrap()]);
        assert_eq!(all.len(), 253);
        assert!(all.contains(&"192.168.20.254".parse().unwrap()));
        assert!(!all.contains(&"192.168.20.7".parse().unwrap()));
    }

    #[test]
    fn keys_are_read_back_from_their_text() {
        let keys = Keys::generate().unwrap();
        assert!(Keys::parse(&keys.text()).unwrap() == keys);
        assert_eq!(key_of(&key_text(&keys.public)).unwrap(), keys.public);
        assert!(Keys::parse("q7xk2mvp").is_err());
    }

    #[test]
    fn an_address_outside_the_range_of_tailscale_is_not_taken_for_it() {
        assert!(!tailnet("10.100.0.1".parse().unwrap()));
        assert!(!tailnet("100.1.0.1".parse().unwrap()));
    }
}
