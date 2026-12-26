use malakt_words::say;
use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub mod helper;
#[cfg(target_os = "linux")]
mod linux;
pub mod msix;
#[cfg(windows)]
mod windows;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heard {
    pub app: String,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", content = "text", rename_all = "snake_case")]
pub enum Failure {
    Unsupported,
    NeedsPackage,
    NeedsDeveloperMode,
    NeedsAccess,
    Denied,
    Os(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Unsupported => {
                f.write_str(say!("この OS では、ほかのアプリの通知を読めません"))
            }
            Failure::NeedsPackage => f.write_str(say!(
                "ほかのアプリの通知を読むには、アプリを Windows に登録する必要があります"
            )),
            Failure::NeedsDeveloperMode => f.write_str(say!(
                "ほかのアプリの通知を読むには、Windows の設定で開発者モードをオンにしてください"
            )),
            Failure::NeedsAccess => f.write_str(say!("通知へのアクセスが許可されていません")),
            Failure::Denied => {
                f.write_str(say!("通知へのアクセスが Windows の設定で拒否されています"))
            }
            Failure::Os(text) => f.write_str(&say!(
                "OS の通知を読めませんでした: {text}",
                text = malakt_words::tell(text)
            )),
        }
    }
}

impl std::error::Error for Failure {}

pub type Sink = Box<dyn Fn(Result<Heard, Failure>) + Send + Sync + 'static>;

pub struct Listener {
    stop: Option<Box<dyn FnOnce() + Send>>,
}

impl Listener {
    pub fn new(stop: impl FnOnce() + Send + 'static) -> Self {
        Listener {
            stop: Some(Box::new(stop)),
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop();
        }
    }
}

pub fn supported() -> bool {
    cfg!(any(windows, target_os = "linux"))
}

pub fn own(app: &str, own: &[String]) -> bool {
    own.iter().any(|name| name.eq_ignore_ascii_case(app.trim()))
}

pub fn listen(own: Vec<String>, sink: Sink) -> Result<Listener, Failure> {
    #[cfg(windows)]
    return windows::listen(own, sink);
    #[cfg(target_os = "linux")]
    return linux::listen(own, sink);
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (own, sink);
        Err(Failure::Unsupported)
    }
}

pub fn run_helper(args: &[String]) -> Option<i32> {
    let call = helper::Call::parse(args)?;
    #[cfg(windows)]
    let served = helper::serve(&call, windows::listen_here, windows::access_here);
    #[cfg(target_os = "linux")]
    let served = helper::serve(
        &call,
        |sink| linux::listen(Vec::new(), sink),
        || Err(Failure::Unsupported),
    );
    #[cfg(not(any(windows, target_os = "linux")))]
    let served = helper::serve(
        &call,
        |_| Err(Failure::Unsupported),
        || Err(Failure::Unsupported),
    );
    Some(match served {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("通知を読むプロセスがアプリとつながりません: {error}");
            1
        }
    })
}

pub fn register(exe: &Path, folder: &Path, logo: &[u8]) -> Result<(), Failure> {
    #[cfg(windows)]
    return windows::register(exe, folder, logo);
    #[cfg(not(windows))]
    {
        let _ = (exe, folder, logo);
        Err(Failure::Unsupported)
    }
}

pub fn request_access(done: Box<dyn FnOnce(Result<(), Failure>) + Send>) {
    #[cfg(windows)]
    windows::request_access(done);
    #[cfg(not(windows))]
    done(Err(Failure::Unsupported));
}

pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut tag = false;
    for c in text.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            c if !tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}
