use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use malakt_words::say;
use ureq::config::Config;
use ureq::http::Uri;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, Error};

use crate::fetch::Reply;
use crate::web::{Answer, Ask, MAX_ANSWER_BYTES};

const TIME: Duration = Duration::from_secs(60);

fn v4_on_the_internet(ip: Ipv4Addr) -> bool {
    !matches!(
        ip.octets(),
        [0 | 10 | 127 | 224..=255, ..]
            | [100, 64..=127, ..]
            | [169, 254, ..]
            | [172, 16..=31, ..]
            | [192, 0, 0 | 2, _]
            | [192, 88, 99, _]
            | [192, 168, ..]
            | [198, 18 | 19, ..]
            | [198, 51, 100, _]
            | [203, 0, 113, _]
    )
}

fn v4_inside(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    let v4 = |a: u16, b: u16| Ipv4Addr::from((u32::from(a) << 16) | u32::from(b));
    match ip.segments() {
        [0, 0, 0, 0, 0, 0 | 0xffff, a, b] => Some(v4(a, b)),
        [0x64, 0xff9b, 0, 0, 0, 0, a, b] => Some(v4(a, b)),
        [0x2002, a, b, ..] => Some(v4(a, b)),
        [_, _, _, _, 0 | 0x200, 0x5efe, a, b] => Some(v4(a, b)),
        _ => None,
    }
}

fn v6_on_the_internet(ip: Ipv6Addr) -> bool {
    let reserved = match ip.segments() {
        [0x64, 0xff9b, 0, 0, 0, 0, ..] | [0, 0, 0, 0, 0, 0xffff, ..] => false,
        [0x2001, second, ..] => second < 0x200 || second == 0xdb8,
        [0x3fff, second, ..] => second < 0x1000,
        [first, ..] => first & 0xe000 != 0x2000,
    };
    !reserved && v4_inside(ip).is_none_or(v4_on_the_internet)
}

pub fn on_the_internet(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => v4_on_the_internet(ip),
        IpAddr::V6(ip) => v6_on_the_internet(ip),
    }
}

#[derive(Debug)]
struct NotOnTheInternet;

impl std::fmt::Display for NotOnTheInternet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not on the internet")
    }
}

impl std::error::Error for NotOnTheInternet {}

#[derive(Debug)]
struct Checked<R>(R);

impl<R: Resolver> Resolver for Checked<R> {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, Error> {
        let found = self.0.resolve(uri, config, timeout)?;
        match found.iter().all(|at| on_the_internet(at.ip())) {
            true => Ok(found),
            false => Err(Error::Other(Box::new(NotOnTheInternet))),
        }
    }
}

pub fn ask(roots: RootCerts, url: &str, accept: &str, max: u64) -> Result<Reply, String> {
    ask_by(DefaultResolver::default(), roots, url, accept, max)
}

fn agent(names: impl Resolver, roots: RootCerts) -> Agent {
    let config = Agent::config_builder()
        .tls_config(TlsConfig::builder().root_certs(roots).build())
        .https_only(true)
        .proxy(None)
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_global(Some(TIME))
        .user_agent("malakt-mahoz")
        .build();
    Agent::with_parts(config, DefaultConnector::default(), Checked(names))
}

fn refused(url: &str, error: &Error) -> String {
    match error {
        Error::Other(why) if why.is::<NotOnTheInternet>() => {
            let host = url::Url::parse(url).ok();
            let host = host.as_ref().and_then(|url| url.host_str());
            say!(
                "インターネットのホストではありません: {host}",
                host = host.unwrap_or(url)
            )
        }
        _ => malakt_ai::reach::unreached(url, error),
    }
}

pub fn send(roots: RootCerts, ask: &Ask) -> Result<Answer, String> {
    send_by(DefaultResolver::default(), roots, ask)
}

fn send_by(names: impl Resolver, roots: RootCerts, ask: &Ask) -> Result<Answer, String> {
    use std::io::Read;
    use ureq::http::Request;
    let url = ask.url.as_str();
    let agent = agent(names, roots);
    let mut request = Request::builder().method(ask.method.as_str()).uri(url);
    for (name, value) in &ask.headers {
        request = request.header(name, value);
    }
    let unsent = |e: ureq::http::Error| say!("request の入力を読めません: {error}", error = e);
    let sent = match &ask.body {
        Some(body) => agent.run(request.body(body.as_str()).map_err(unsent)?),
        None => agent.run(request.body(()).map_err(unsent)?),
    };
    let mut response = sent.map_err(|e| refused(url, &e))?;
    let headers = response.headers().iter().filter_map(|(name, value)| {
        Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned()))
    });
    let headers = headers.collect();
    let status = response.status().as_u16();
    let mut body = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(MAX_ANSWER_BYTES as u64 + 1)
        .read_to_end(&mut body)
        .map_err(|e| say!("{url} を読めませんでした: {e}", url, e))?;
    Ok(Answer {
        status,
        headers,
        body,
    })
}

fn ask_by(
    names: impl Resolver,
    roots: RootCerts,
    url: &str,
    accept: &str,
    max: u64,
) -> Result<Reply, String> {
    use std::io::Read;
    let agent = agent(names, roots);
    let sent = agent.get(url).header("accept", accept).call();
    let mut response = sent.map_err(|e| refused(url, &e))?;
    let location = response.headers().get("location");
    let location = location.and_then(|to| to.to_str().ok()).map(str::to_owned);
    let mut body = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(max + 1)
        .read_to_end(&mut body)
        .map_err(|e| say!("{url} を読めませんでした: {e}", url, e))?;
    Ok(Reply {
        status: response.status().as_u16(),
        location,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_on_the_internet_pass_also_inside_ipv6() {
        for (last_or_first_outside, inside) in [
            ("1.0.0.0", "0.255.255.255"),
            ("9.255.255.255", "10.0.0.0"),
            ("11.0.0.0", "10.255.255.255"),
            ("100.63.255.255", "100.64.0.0"),
            ("100.128.0.0", "100.127.255.255"),
            ("126.255.255.255", "127.0.0.1"),
            ("169.253.255.255", "169.254.0.0"),
            ("172.15.255.255", "172.16.0.0"),
            ("172.32.0.0", "172.31.255.255"),
            ("192.167.255.255", "192.168.0.0"),
            ("198.17.255.255", "198.18.0.0"),
            ("223.255.255.255", "224.0.0.0"),
        ] {
            let v4 = |text: &str| text.parse::<Ipv4Addr>().unwrap();
            let forms = |ip: Ipv4Addr| {
                let [a, b, c, d] = ip.octets();
                [
                    format!("{ip}"),
                    format!("::ffff:{ip}"),
                    format!("64:ff9b::{ip}"),
                    format!("2002:{a:02x}{b:02x}:{c:02x}{d:02x}::1"),
                    format!("2a00::5efe:{ip}"),
                ]
            };
            for ip in forms(v4(last_or_first_outside)) {
                assert!(on_the_internet(ip.parse().unwrap()), "{ip}");
            }
            for ip in forms(v4(inside)) {
                assert!(!on_the_internet(ip.parse().unwrap()), "{ip}");
            }
        }
        for ip in ["2000::1", "2001:200::1", "3fff:1000::1"] {
            assert!(on_the_internet(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "::",
            "::1",
            "1fff::1",
            "2001:1ff::1",
            "2001:db8::1",
            "3fff:fff::1",
            "4000::1",
            "64:ff9b:1::1",
            "fc00::1",
            "fe80::1",
            "ff02::1",
        ] {
            assert!(!on_the_internet(ip.parse().unwrap()), "{ip}");
        }
    }

    #[derive(Debug)]
    struct Names(&'static [&'static str]);

    impl Resolver for Names {
        fn resolve(
            &self,
            _: &Uri,
            _: &Config,
            _: NextTimeout,
        ) -> Result<ResolvedSocketAddrs, Error> {
            let mut found = self.empty();
            for at in self.0 {
                found.push(at.parse().unwrap());
            }
            Ok(found)
        }
    }

    #[test]
    fn a_name_that_leads_to_the_local_network_is_not_connected() {
        for names in [
            &["127.0.0.1:443"][..],
            &["[::ffff:192.168.0.1]:443"],
            &["1.0.0.0:443", "10.0.0.1:443"],
        ] {
            let url = "https://q7xk2mvp.example/a.toml";
            let refused = ask_by(Names(names), RootCerts::PlatformVerifier, url, "*/*", 8);
            assert_eq!(
                refused.unwrap_err(),
                "インターネットのホストではありません: q7xk2mvp.example"
            );
        }
    }

    #[test]
    fn a_plugin_request_to_a_name_on_the_local_network_is_not_sent() {
        let ask = Ask {
            url: "https://q7xk2mvp.example/a".into(),
            method: "POST".into(),
            headers: Default::default(),
            body: Some("t4hz9w".into()),
        };
        let names = Names(&["10.0.0.1:443"]);
        let refused = send_by(names, RootCerts::PlatformVerifier, &ask);
        assert_eq!(
            refused.unwrap_err(),
            "インターネットのホストではありません: q7xk2mvp.example"
        );
    }

    #[test]
    fn a_name_on_the_internet_is_connected_at_the_checked_addresses() {
        let uri = "https://q7xk2mvp.example/a.toml".parse().unwrap();
        let names = Checked(Names(&["1.0.0.0:443", "[2000::1]:443"]));
        let timeout = NextTimeout {
            after: ureq::unversioned::transport::time::Duration::NotHappening,
            reason: ureq::Timeout::Global,
            ..Default::default()
        };
        let found = names.resolve(&uri, &Config::default(), timeout).unwrap();
        let found: Vec<String> = found.iter().map(|at| at.to_string()).collect();
        assert_eq!(found, ["1.0.0.0:443", "[2000::1]:443"]);
    }
}
