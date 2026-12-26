use malakt_words::say;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as os;
#[cfg(target_os = "macos")]
use macos as os;
#[cfg(windows)]
use windows as os;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Unavailable,
    Denied,
    Os(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable => f.write_str(say!("この端末にはパスキーがありません")),
            Self::Denied => f.write_str(say!("パスキーで確認できませんでした")),
            Self::Os(detail) => f.write_str(&say!("パスキーのエラー: {detail}", detail)),
        }
    }
}

impl std::error::Error for Failure {}

#[derive(Debug, Clone)]
pub struct Request {
    pub app: String,
    pub action: String,
    pub window: Option<isize>,
}

pub fn verify(request: &Request) -> Result<(), Failure> {
    os::verify(request)
}

#[cfg(windows)]
pub fn front_window() -> Option<isize> {
    os::front_window()
}

#[cfg(not(windows))]
pub fn front_window() -> Option<isize> {
    None
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod os {
    pub fn verify(_: &super::Request) -> Result<(), super::Failure> {
        Err(super::Failure::Unavailable)
    }
}
