use serde::{Deserialize, Serialize};

use crate::compact::used_paths;
use crate::wire::Turn;

#[cfg(feature = "desktop")]
mod seating;
#[cfg(feature = "desktop")]
pub use seating::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Windows,
    Wsl,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    pub side: Side,
    pub distro: Option<String>,
}

const SHARES: [&str; 2] = [r"\\wsl$\", r"\\wsl.localhost\"];

fn shared_distro(path: &str) -> Option<&str> {
    SHARES.iter().find_map(|share| {
        let head = path.get(..share.len())?;
        let rest = head
            .eq_ignore_ascii_case(share)
            .then(|| &path[share.len()..])?;
        rest.split(['\\', '/'])
            .next()
            .filter(|name| !name.is_empty())
    })
}

pub fn of_path(path: &str) -> Option<Work> {
    let wsl = |distro: Option<&str>| {
        Some(Work {
            side: Side::Wsl,
            distro: distro.map(str::to_owned),
        })
    };
    if let Some(distro) = shared_distro(path) {
        return wsl(Some(distro));
    }
    if path.starts_with('/') && !path.starts_with("//") && path.len() > 1 {
        return wsl(None);
    }
    let windows = matches!(path.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic())
        || path.starts_with(r"\\");
    windows.then_some(Work {
        side: Side::Windows,
        distro: None,
    })
}

pub fn of_work(turns: &[Turn]) -> Option<Work> {
    used_paths(turns).iter().find_map(|path| of_path(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_tells_which_side_it_is_on() {
        let side = |path: &str| of_path(path).map(|w| (w.side, w.distro));
        let linux = Some((Side::Wsl, None));
        let windows = Some((Side::Windows, None));
        assert_eq!(side("/home/q7xk/zr4n"), linux);
        assert_eq!(side("//q7xk/zr4n"), None);
        assert_eq!(side("/"), None);
        assert_eq!(side(r"C:\q7xk"), windows);
        assert_eq!(side("c:/q7xk"), windows);
        assert_eq!(side("c:q7xk"), None);
        assert_eq!(side("crates/q7xk/a.rs"), None);
        assert_eq!(side("~/q7xk"), None);
        for share in [r"\\wsl$\zr4n\home", r"\\WSL.localhost\zr4n\home"] {
            assert_eq!(side(share), Some((Side::Wsl, Some("zr4n".into()))));
        }
        assert_eq!(side(r"\\wslq\zr4n"), windows);
    }

    #[test]
    fn the_newest_path_of_the_talk_decides_the_work_side() {
        let turns = [
            Turn::User(r"C:\q7xk\zr4n".into()),
            Turn::User(r"\\wsl$\h5tq\home と crates/w8cn/a.rs".into()),
        ];
        assert_eq!(of_work(&turns), of_path(r"\\wsl$\h5tq\home"));
        assert_eq!(of_work(&[]), None);
    }
}
