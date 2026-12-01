//! 子のプロセスを起動して、つなぐ（親）。
//!
//! 親は 127.0.0.1 の空いているポートで待ち、子のプロセスを `--window <何を開くか>` で起動する。
//! 子はポートと合言葉と自分の番号を環境変数（[`ENV`]）で受け取り、つないで最初に
//! [`Msg::Hello`] を送る。合言葉が違うつながりは捨てる（同じ PC のほかのプログラムをつながない）。

use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};

use gpui_kit::*;

use super::wire::{self, Msg};

/// 子のプロセスに、つなぐ先を渡す環境変数。中身は `ポート:合言葉:番号`。
pub const ENV: &str = "MALAKT_IPC";
/// ウィンドウを別のプロセスで開くか。標準では別のプロセスで開き、`0` のときだけ 1 つのプロセスで開く。
pub const ENV_SPLIT: &str = "MALAKT_SPLIT_WINDOWS";
/// 子のプロセスを起動する引数。続けて、何を開くかを渡す。
pub const ARG: &str = "--window";

/// 待っているポートと合言葉。起動した子のプロセス。
struct Host {
    port: u16,
    token: String,
    /// 起動した子のプロセス。終わったものは、次に起動するときに片付ける。
    children: Vec<Child>,
}

impl Global for Host {}

/// 子のプロセスを待ち始める。もう待っていれば何もしない。アプリを起動したときに呼ぶ。
pub fn start(cx: &mut App) -> std::io::Result<()> {
    if cx.has_global::<Host>() {
        return Ok(());
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let token = format!("{}{}", malakt_core::new_id(), malakt_core::new_id());
    let (tx, rx) = async_channel::unbounded::<(u64, TcpStream)>();
    std::thread::Builder::new().name("ipc-accept".into()).spawn({
        let token = token.clone();
        move || {
            for stream in listener.incoming() {
                let mut stream = match stream {
                    Ok(stream) => stream,
                    Err(error) => {
                        eprintln!("別のウィンドウのプロセスからのつながりを受けられませんでした: {error}");
                        continue;
                    }
                };
                // 最初の 1 通は合言葉。読めない・違うつながりは捨てる
                match wire::read_msg(&mut stream) {
                    Ok(Some(Msg::Hello { token: t, id, .. })) if t == token => {
                        if tx.send_blocking((id, stream)).is_err() {
                            break;
                        }
                    }
                    Ok(_) => eprintln!("合言葉の違うつながりを捨てました"),
                    Err(error) => {
                        eprintln!("別のウィンドウのプロセスの最初のメッセージを読めませんでした: {error}")
                    }
                }
            }
        }
    })?;
    cx.spawn(async move |cx| {
        while let Ok((id, stream)) = rx.recv().await {
            match wire::attach(stream, &format!("child-{id}")) {
                Ok((peer, inbox)) => cx.update(|cx| super::add_child_as(id, peer, inbox, cx)),
                Err(error) => {
                    eprintln!("別のウィンドウのプロセス（{id}）とつなげませんでした: {error}")
                }
            }
        }
    })
    .detach();
    cx.set_global(Host {
        port,
        token,
        children: Vec::new(),
    });
    Ok(())
}

/// ウィンドウを別のプロセスで開くか。親が待ち始めていて、1 つのプロセスで開く設定でないとき。
pub fn enabled(cx: &App) -> bool {
    cx.has_global::<Host>() && split_wanted(std::env::var(ENV_SPLIT).ok().as_deref())
}

/// [`ENV_SPLIT`] の値から、ウィンドウを別のプロセスで開くかを決める。`0` のときだけ開かない。
pub fn split_wanted(value: Option<&str>) -> bool {
    value != Some("0")
}

/// `what` を開く子のプロセスを起動する。番号を返す。開いたウィンドウは、子が自分で知らせる。
pub fn spawn(what: &str, cx: &mut App) -> std::io::Result<u64> {
    let id = super::reserve_child_id(cx);
    let exe = std::env::current_exe()?;
    let host = cx.global_mut::<Host>();
    // 終わった子のプロセスを片付ける（ゾンビを残さない）
    host.children
        .retain_mut(|child| matches!(child.try_wait(), Ok(None)));
    let child = Command::new(exe)
        .arg(ARG)
        .arg(what)
        .env(ENV, format!("{}:{}:{id}", host.port, host.token))
        .stdin(Stdio::null())
        .spawn()?;
    host.children.push(child);
    Ok(id)
}

/// 子のプロセスで、親につなぐ。[`ENV`] がなければ `None`（親から起動されていない）。
pub fn connect() -> Option<std::io::Result<(u64, wire::Peer, wire::Inbox)>> {
    let value = std::env::var(ENV).ok()?;
    Some((|| {
        let mut parts = value.splitn(3, ':');
        let bad = || std::io::Error::other(format!("{ENV} の形が違います"));
        let port: u16 = parts.next().and_then(|p| p.parse().ok()).ok_or_else(bad)?;
        let token = parts.next().ok_or_else(bad)?.to_owned();
        let id: u64 = parts.next().and_then(|p| p.parse().ok()).ok_or_else(bad)?;
        let mut stream = TcpStream::connect(("127.0.0.1", port))?;
        wire::write_msg(
            &mut stream,
            &Msg::Hello {
                token,
                id,
                pid: std::process::id(),
            },
        )?;
        let (peer, inbox) = wire::attach(stream, "parent")?;
        Ok((id, peer, inbox))
    })())
}

#[cfg(test)]
mod tests {
    use super::split_wanted;

    /// 標準では別のプロセスで開き、`0` のときだけ 1 つのプロセスで開く。
    #[test]
    fn windows_open_in_their_own_process_unless_turned_off() {
        assert!(split_wanted(None));
        assert!(split_wanted(Some("1")));
        assert!(split_wanted(Some("")));
        assert!(!split_wanted(Some("0")));
    }
}
