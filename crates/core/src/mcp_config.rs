use malakt_words::say;

use crate::Store;

pub const DEFAULT_PORT: u16 = 39217;
const ON_KEY: &str = "mcp.http";
pub const PORT_KEY: &str = "mcp.http.port";
pub const HOST_KEY: &str = "mcp.http.host";
pub const USUAL_HOST: &str = "localhost";

pub fn local_host(host: &str) -> bool {
    host.eq_ignore_ascii_case(USUAL_HOST) || host == "127.0.0.1"
}

pub fn same_origin(origin: &str, asked_host: &str) -> bool {
    origin
        .strip_prefix("http://")
        .is_some_and(|named| named.eq_ignore_ascii_case(asked_host))
}

pub fn reach_url(host: &str, port: u16, path: &str) -> String {
    let reached = match host.parse::<std::net::IpAddr>() {
        _ if local_host(host) => "127.0.0.1".to_owned(),
        Ok(ip) if ip.is_unspecified() => "127.0.0.1".to_owned(),
        Ok(std::net::IpAddr::V6(ip)) => format!("[{ip}]"),
        _ => host.to_owned(),
    };
    format!("http://{reached}:{port}{path}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PortMode {
    Auto,
    Fixed,
}

impl PortMode {
    pub fn label(self) -> &'static str {
        match self {
            PortMode::Auto => say!("自動"),
            PortMode::Fixed => say!("固定"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Config {
    pub autostart: bool,
    pub mode: PortMode,
    pub port: u16,
    pub host: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            autostart: false,
            mode: PortMode::Auto,
            port: DEFAULT_PORT,
            host: USUAL_HOST.to_owned(),
        }
    }
}

pub const MODE_KEY: &str = "mcp.http.port_mode";

pub fn config(store: &Store) -> crate::Result<Config> {
    Ok(Config {
        autostart: store.setting(ON_KEY)?.as_deref() == Some("on"),
        mode: match store.setting(MODE_KEY)?.as_deref() {
            Some("fixed") => PortMode::Fixed,
            _ => PortMode::Auto,
        },
        port: store
            .setting(PORT_KEY)?
            .and_then(|p| p.parse().ok())
            .filter(|p| *p != 0)
            .unwrap_or(DEFAULT_PORT),
        host: store
            .setting(HOST_KEY)?
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| USUAL_HOST.to_owned()),
    })
}

pub fn save(store: &mut Store, config: &Config) -> crate::Result<()> {
    store.set_setting(ON_KEY, config.autostart.then_some("on"))?;
    store.set_setting(
        MODE_KEY,
        (config.mode == PortMode::Fixed).then_some("fixed"),
    )?;
    store.set_setting(
        HOST_KEY,
        (config.host != USUAL_HOST).then_some(config.host.as_str()),
    )?;
    let port = config.port.to_string();
    store.set_setting(
        PORT_KEY,
        (config.port != DEFAULT_PORT).then_some(port.as_str()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_origin_naming_the_asked_host_counts_as_the_same_origin() {
        for (origin, host, same) in [
            ("http://192.0.2.7:4321", "192.0.2.7:4321", true),
            ("http://[2001:db8::7]:4321", "[2001:db8::7]:4321", true),
            (
                "http://q7xk2mvp.example:4321",
                "q7xk2mvp.example:4321",
                true,
            ),
            ("http://Q7XK2MVP:4321", "q7xk2mvp:4321", true),
            ("http://192.0.2.8:4321", "192.0.2.7:4321", false),
            ("http://192.0.2.7:4322", "192.0.2.7:4321", false),
            ("https://192.0.2.7:4321", "192.0.2.7:4321", false),
            ("http://w8dz.example:4321", "q7xk2mvp.example:4321", false),
        ] {
            assert_eq!(same_origin(origin, host), same, "{origin} {host}");
        }
    }

    #[test]
    fn a_url_points_at_the_address_the_listener_waits_on() {
        for (host, reached) in [
            ("localhost", "127.0.0.1"),
            ("127.0.0.1", "127.0.0.1"),
            ("0.0.0.0", "127.0.0.1"),
            ("192.0.2.7", "192.0.2.7"),
            ("2001:db8::7", "[2001:db8::7]"),
            ("q7xk2mvp.example", "q7xk2mvp.example"),
        ] {
            assert_eq!(
                reach_url(host, 4321, "/webhook/q7"),
                format!("http://{reached}:4321/webhook/q7")
            );
        }
    }
}
