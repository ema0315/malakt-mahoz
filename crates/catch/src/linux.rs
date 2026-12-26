use malakt_words::mark;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::OwnedValue;

use crate::{own as is_own, plain, Failure, Heard, Listener, Sink};

type Notify = (
    String,
    u32,
    String,
    String,
    String,
    Vec<String>,
    HashMap<String, OwnedValue>,
    i32,
);

const RULE: &str = "type='method_call',interface='org.freedesktop.Notifications',member='Notify'";

fn os(error: impl std::fmt::Display) -> Failure {
    Failure::Os(error.to_string())
}

pub fn listen(own: Vec<String>, sink: Sink) -> Result<Listener, Failure> {
    let conn = Connection::session().map_err(os)?;
    let messages = MessageIterator::from(&conn);
    conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus.Monitoring"),
        "BecomeMonitor",
        &(vec![RULE], 0u32),
    )
    .map_err(os)?;
    let held = Arc::new(Mutex::new(Some(conn.clone())));
    let stopped = Arc::new(AtomicBool::new(false));
    let seen = stopped.clone();
    std::thread::Builder::new()
        .name("malakt-catch".into())
        .spawn(move || {
            for message in messages {
                let Ok(message) = message else {
                    break;
                };
                let header = message.header();
                if header.member().map(|m| m.as_str()) != Some("Notify") {
                    continue;
                }
                let Ok((app, _, _, title, body, _, _, _)) = message.body().deserialize::<Notify>()
                else {
                    continue;
                };
                if seen.load(Ordering::Acquire) {
                    break;
                }
                if is_own(&app, &own) {
                    continue;
                }
                sink(Ok(Heard {
                    app,
                    title: plain(&title),
                    body: plain(&body),
                }));
            }
            if !seen.load(Ordering::Acquire) {
                sink(Err(Failure::Os(
                    mark!("セッション D-Bus から通知が届かなくなりました").to_owned(),
                )));
            }
        })
        .map_err(os)?;
    Ok(Listener::new(move || {
        stopped.store(true, Ordering::Release);
        let conn = held.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(conn) = conn {
            if let Err(error) = conn.close() {
                eprintln!("通知の受け取りを止められませんでした: {error}");
            }
        }
    }))
}
