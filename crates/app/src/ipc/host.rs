use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};

use gpui_kit::*;

use super::wire::{self, Msg};

pub const ENV: &str = "MALAKT_IPC";
pub const ENV_SPLIT: &str = "MALAKT_SPLIT_WINDOWS";
pub const ARG: &str = "--window";

struct Host {
    port: u16,
    token: String,
    children: Vec<(u64, Child)>,
}

impl Global for Host {}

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

pub fn enabled(cx: &App) -> bool {
    cx.has_global::<Host>() && split_wanted(std::env::var(ENV_SPLIT).ok().as_deref())
}

pub fn split_wanted(value: Option<&str>) -> bool {
    value != Some("0")
}

pub fn spawn(what: &str, cx: &mut App) -> std::io::Result<u64> {
    let id = super::reserve_child_id(cx);
    let exe = std::env::current_exe()?;
    let host = cx.global_mut::<Host>();
    host.children.retain_mut(|(_, child)| running(child));
    let child = Command::new(exe)
        .arg(ARG)
        .arg(what)
        .env(ENV, format!("{}:{}:{id}", host.port, host.token))
        .stdin(Stdio::null())
        .spawn()?;
    host.children.push((id, child));
    Ok(id)
}

fn running(child: &mut Child) -> bool {
    matches!(child.try_wait(), Ok(None))
}

pub fn exited(id: u64, cx: &mut App) -> bool {
    if !cx.has_global::<Host>() {
        return false;
    }
    match cx
        .global_mut::<Host>()
        .children
        .iter_mut()
        .find(|(at, _)| *at == id)
    {
        Some((_, child)) => !running(child),
        None => true,
    }
}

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

    #[test]
    fn windows_open_in_their_own_process_unless_turned_off() {
        assert!(split_wanted(None));
        assert!(split_wanted(Some("1")));
        assert!(split_wanted(Some("")));
        assert!(!split_wanted(Some("0")));
    }

    #[gpui_kit::test]
    fn a_window_process_that_ends_is_exited(cx: &mut gpui_kit::TestAppContext) {
        assert!(!cx.update(|cx| super::exited(1, cx)));
        cx.update(|cx| super::start(cx).unwrap());
        let id = cx.update(|cx| super::spawn("q7xk2mvp", cx).unwrap());
        let ended = (0..500).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            cx.update(|cx| super::exited(id, cx))
        });
        assert!(ended);
    }
}
