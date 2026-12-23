use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;

use malakt_core::door;
use serde_json::{json, Value};

use crate::app::Msg;

pub struct Desk {
    asks: Sender<Value>,
    next: u64,
}

impl Desk {
    pub fn open(db: &Path, out: Sender<Msg>) -> Self {
        let (asks, waiting) = channel::<Value>();
        let path = door::of_app(db);
        std::thread::spawn(move || {
            let found = (0..50).find_map(|n| {
                std::thread::sleep(Duration::from_millis(if n == 0 { 0 } else { 100 }));
                door::knock(&path)
            });
            let Some((stream, held)) = found else {
                let _ = out.send(Msg::DeskGone);
                return;
            };
            if let Ok(mut to) = stream.try_clone() {
                std::thread::spawn(move || {
                    let _ = door::say(&mut to, &json!({"token": held.token}));
                    for ask in waiting {
                        if door::say(&mut to, &ask).is_err() {
                            break;
                        }
                    }
                    let _ = to.shutdown(std::net::Shutdown::Both);
                });
            }
            for said in door::hear::<Value>(stream) {
                let _ = out.send(Msg::Desk(said));
            }
            let _ = out.send(Msg::DeskGone);
        });
        let mut desk = Self { asks, next: 0 };
        desk.greet();
        desk
    }

    pub fn greet(&mut self) {
        self.ask(json!({"do": "hello", "app": "malakt"}));
    }

    pub fn ask(&mut self, mut ask: Value) -> u64 {
        self.next += 1;
        ask["id"] = json!(self.next);
        let _ = self.asks.send(ask);
        self.next
    }
}
