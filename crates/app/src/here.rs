use std::net::{Shutdown, TcpStream};
use std::path::Path;

use gpui_kit::App;
use malakt_core::door;
use malakt_mobile::link::host::Line;
use serde_json::Value;

use crate::remote::{self, Inbox};

pub fn start(db: &Path, cx: &App) -> Result<(), String> {
    let inbox = remote::shared(cx).read(cx).inbox();
    let token = format!("{}{}", malakt_core::new_id(), malakt_core::new_id());
    let listener = door::open(&door::of_app(db), &token, 0).map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        for (n, stream) in listener.incoming().enumerate() {
            if let Ok(stream) = stream {
                let (token, inbox) = (token.clone(), inbox.clone());
                std::thread::spawn(move || serve(n, stream, &token, &inbox));
            }
        }
    });
    Ok(())
}

fn serve(n: usize, stream: TcpStream, token: &str, inbox: &Inbox) {
    let (Ok(mut out), Ok(hold)) = (stream.try_clone(), stream.try_clone()) else {
        return;
    };
    let mut asks = door::hear::<Value>(stream);
    if asks.next().is_none_or(|first| first["token"] != token) {
        let _ = hold.shutdown(Shutdown::Both);
        return;
    }
    let send = move |data: &[u8]| {
        use std::io::Write;
        out.write_all(data)
            .and_then(|()| out.write_all(b"\n"))
            .is_ok()
    };
    let line = Line::here(&n.to_string(), send, move || {
        let _ = hold.shutdown(Shutdown::Both);
    });
    inbox.opened(&line);
    for ask in asks {
        inbox.asked(&line, ask);
    }
    inbox.closed(&line);
}
