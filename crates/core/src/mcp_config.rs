use malakt_words::say;

use crate::Store;

pub const DEFAULT_PORT: u16 = 39217;
const ON_KEY: &str = "mcp.http";
pub const PORT_KEY: &str = "mcp.http.port";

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Config {
    pub autostart: bool,
    pub mode: PortMode,
    pub port: u16,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            autostart: false,
            mode: PortMode::Auto,
            port: DEFAULT_PORT,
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
    })
}

pub fn save(store: &mut Store, config: &Config) -> crate::Result<()> {
    store.set_setting(ON_KEY, config.autostart.then_some("on"))?;
    store.set_setting(
        MODE_KEY,
        (config.mode == PortMode::Fixed).then_some("fixed"),
    )?;
    let port = config.port.to_string();
    store.set_setting(
        PORT_KEY,
        (config.port != DEFAULT_PORT).then_some(port.as_str()),
    )
}
