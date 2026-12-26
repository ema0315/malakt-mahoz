use malakt_words::say;
use std::net::IpAddr;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use gpui_kit::Global;
use malakt_link::tailnet;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const PLACES: [&str; 5] = [
    "/usr/local/bin/tailscale",
    "/opt/homebrew/bin/tailscale",
    "/usr/bin/tailscale",
    "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
    r"C:\Program Files\Tailscale\tailscale.exe",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Near {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub addresses: Vec<IpAddr>,
}

pub type Status = Arc<dyn Fn() -> Result<Value, String> + Send + Sync>;

pub struct Peers(pub Status);

impl Global for Peers {}

pub(super) fn status() -> Result<Value, String> {
    let place = PLACES.into_iter().find(|at| Path::new(at).is_file());
    let mut command = Command::new(place.unwrap_or("tailscale"));
    command
        .args(["status", "--json"])
        .env("TAILSCALE_BE_CLI", "1")
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let failed = || say!("Tailscale の端末を読めませんでした").to_owned();
    let output = command.output().map_err(|_| failed())?;
    serde_json::from_slice(&output.stdout).map_err(|_| failed())
}

pub(super) fn own_phones(status: &Value) -> Vec<Near> {
    let user = &status["Self"]["UserID"];
    let peers = status["Peer"].as_object().into_iter().flatten();
    let mut all: Vec<Near> = peers
        .filter(|(_, peer)| !user.is_null() && peer["UserID"] == *user)
        .filter(|(_, peer)| peer["ShareeNode"] != true)
        .filter(|(_, peer)| {
            let os = peer["OS"].as_str().unwrap_or_default().to_ascii_lowercase();
            matches!(os.as_str(), "ios" | "android")
        })
        .filter_map(|(id, peer)| {
            let addresses: Vec<IpAddr> = peer["TailscaleIPs"]
                .as_array()?
                .iter()
                .filter_map(|ip| ip.as_str()?.parse().ok())
                .filter(|ip| tailnet(*ip) || ip.is_loopback())
                .collect();
            let known = peer["DNSName"].as_str().unwrap_or_default();
            let name = known.split('.').next().filter(|name| !name.is_empty());
            Some(Near {
                id: id.clone(),
                name: name.or(peer["HostName"].as_str())?.to_owned(),
                online: peer["Online"] == true,
                addresses,
            })
        })
        .filter(|near| !near.addresses.is_empty())
        .collect();
    all.sort_by(|a, b| (!a.online, &a.name).cmp(&(!b.online, &b.name)));
    all
}
