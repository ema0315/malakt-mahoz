#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use malakt_catch::Heard;
use zbus::blocking::Connection;
use zbus::message::{Flags, Message};
use zbus::zvariant::Value;

struct Bus(Child);

impl Drop for Bus {
    fn drop(&mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

fn bus() -> (Bus, String) {
    let mut child = Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--print-address"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(
        &mut std::io::BufReader::new(child.stdout.take().unwrap()),
        &mut line,
    )
    .unwrap();
    (Bus(child), line.trim().to_owned())
}

fn notify(conn: &Connection, app: &str, title: &str, body: &str) {
    let hints: HashMap<&str, Value> = HashMap::new();
    let message = Message::method_call("/org/freedesktop/Notifications", "Notify")
        .unwrap()
        .destination("org.freedesktop.Notifications")
        .unwrap()
        .interface("org.freedesktop.Notifications")
        .unwrap()
        .with_flags(Flags::NoReplyExpected)
        .unwrap()
        .build(&(app, 0u32, "", title, body, Vec::<&str>::new(), hints, -1i32))
        .unwrap();
    conn.send(&message).unwrap();
}

#[test]
fn notifications_on_the_session_bus_reach_the_listener_except_our_own() {
    let (_bus, address) = bus();
    std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &address);
    let server = Connection::session().unwrap();
    server
        .request_name("org.freedesktop.Notifications")
        .unwrap();
    let app = Connection::session().unwrap();
    let (tx, rx) = mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    let listener = malakt_catch::listen(
        vec!["q7xk2mvp".into()],
        Box::new(move |heard| tx.lock().unwrap().send(heard).unwrap()),
    )
    .unwrap();
    notify(&app, "xr82z", "m4q9b", "g5na");
    notify(&app, "q7xk2mvp", "x5gt", "e5tq");
    notify(&app, "r4tn", "w8dz", "<b>c6ni</b>");
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)).unwrap(),
        Ok(Heard {
            app: "xr82z".into(),
            title: "m4q9b".into(),
            body: "g5na".into(),
        })
    );
    let heard = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(
        heard,
        Ok(Heard {
            app: "r4tn".into(),
            title: "w8dz".into(),
            body: "c6ni".into(),
        })
    );
    drop(listener);
    notify(&app, "r4tn", "g7hu", "");
    assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());
}
