use super::{key, near, tailnet, Key};
use anyhow::{ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use malakt_words::say;
use std::net::IpAddr;

pub const HEAD: &str = "malakt-link:";
const VERSION: u8 = 1;
const NAME: usize = 64;

#[derive(Clone, PartialEq, Eq)]
pub struct Code {
    pub host: Key,
    pub once: Key,
    pub port: u16,
    pub addresses: Vec<IpAddr>,
    pub name: String,
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self
            .0
            .split_at_checked(len)
            .context(say!("コードが途中で切れています"))?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?.try_into().context(say!("コードを読めません"))
    }
}

pub(super) fn short(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars().filter(|c| !c.is_control()) {
        if out.len() + c.len_utf8() > NAME {
            break;
        }
        out.push(c);
    }
    out
}

impl Code {
    pub fn text(&self) -> String {
        let mut bytes = vec![VERSION];
        bytes.extend(self.host);
        bytes.extend(self.once);
        bytes.extend(self.port.to_be_bytes());
        bytes.push(self.addresses.len() as u8);
        for address in &self.addresses {
            match address {
                IpAddr::V4(ip) => {
                    bytes.push(4);
                    bytes.extend(ip.octets());
                }
                IpAddr::V6(ip) => {
                    bytes.push(6);
                    bytes.extend(ip.octets());
                }
            }
        }
        bytes.extend(short(&self.name).bytes());
        format!("{HEAD}{}", URL_SAFE_NO_PAD.encode(bytes))
    }

    pub fn parse(text: &str) -> Result<Self> {
        let body: String = text.split_whitespace().collect();
        let body = body
            .strip_prefix(HEAD)
            .context(say!("PC の画面に出ているコードを読み取ってください"))?;
        let bytes = URL_SAFE_NO_PAD
            .decode(body)
            .ok()
            .context(say!("コードを読めません"))?;
        let mut bytes = Bytes(&bytes);
        ensure!(
            bytes.array::<1>()? == [VERSION],
            say!("PC とスマホのアプリのバージョンが違います。両方を新しくしてください")
        );
        let host = key(bytes.take(32)?)?;
        let once = key(bytes.take(32)?)?;
        let port = u16::from_be_bytes(bytes.array()?);
        let [count] = bytes.array::<1>()?;
        let mut addresses = Vec::new();
        for _ in 0..count {
            let ip: IpAddr = match bytes.array::<1>()? {
                [4] => bytes.array::<4>()?.into(),
                [6] => bytes.array::<16>()?.into(),
                _ => anyhow::bail!(say!("コードを読めません")),
            };
            ensure!(
                near(ip) || tailnet(ip) || ip.is_loopback(),
                say!("同じネットワークのアドレスではありません")
            );
            addresses.push(ip);
        }
        ensure!(
            port != 0 && !addresses.is_empty(),
            say!("PC のアドレスがありません。PC のネットワークを確認してください")
        );
        let name = std::str::from_utf8(bytes.0)
            .ok()
            .context(say!("コードを読めません"))?;
        Ok(Self {
            host,
            once,
            port,
            addresses,
            name: short(name),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(addresses: &[&str]) -> Code {
        Code {
            host: [7; 32],
            once: [9; 32],
            port: 47810,
            addresses: addresses.iter().map(|ip| ip.parse().unwrap()).collect(),
            name: "吾輩は猫である".to_owned(),
        }
    }

    #[test]
    fn a_code_carries_everything_the_phone_needs() {
        let code = code(&["192.168.20.7", "100.101.7.4"]);
        let text = code.text();
        assert!(text.len() < 220, "{}", text.len());
        assert!(Code::parse(&text).unwrap() == code);
        let (head, tail) = text.split_at(40);
        assert!(Code::parse(&format!(" {head}\n{tail} ")).unwrap() == code);
    }

    #[test]
    fn a_code_for_another_network_is_not_read() {
        for address in ["198.51.100.9", "203.0.113.5"] {
            assert!(Code::parse(&code(&[address]).text()).is_err(), "{address}");
        }
        assert!(Code::parse("https://q7xk2mvp.example").is_err());
    }

    #[test]
    fn a_name_keeps_up_to_sixty_four_bytes() {
        let full = "q7xk2mvpw3n8zt5r".repeat(4);
        assert_eq!(short(&full), full);
        assert_eq!(short(&format!("{full}b")), full);
    }
}
