use crate::link::host::{free_port, port_for, Config, Desk, Host, Joining, Line};
use crate::link::{key_text, Key, Keys};
use serde_json::{json, Value};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const DEVICE: &str = "h3n07f";

#[derive(Default)]
pub(crate) struct Front {
    pub removed: AtomicBool,
    pub locked: AtomicBool,
    pub hold: AtomicBool,
    pub ran: Mutex<Vec<Value>>,
    pub stops: Mutex<Vec<Value>>,
    pub views: Arc<Mutex<Vec<Value>>>,
}

impl Desk for Front {
    fn device(&self, _: &Key) -> Option<String> {
        let known = !self.removed.load(Ordering::SeqCst);
        known.then(|| DEVICE.to_owned())
    }

    fn joining(&self, _: Joining) {}

    fn opened(&self, _: &Line) {}

    fn asked(&self, line: &Line, ask: Value) {
        let answer = match ask["do"].as_str() {
            Some("hello") if self.locked.load(Ordering::SeqCst) => json!({"locked": true}),
            Some("hello") => json!({"terminals": [{"id": 7}], "shells": [], "locked": false}),
            Some("tool") => {
                self.ran.lock().unwrap().push(ask.clone());
                if self.hold.load(Ordering::SeqCst) {
                    return;
                }
                match ask["name"].as_str() {
                    Some("run_shell") => json!({"code": 0, "output": "名前はまだ無い。"}),
                    _ => json!("{\"id\":4}"),
                }
            }
            Some("stop") => {
                self.stops.lock().unwrap().push(ask["call"].clone());
                Value::Null
            }
            Some("view") => {
                self.views.lock().unwrap().push(ask.clone());
                Value::Null
            }
            _ => Value::Null,
        };
        line.answer(&ask, Ok(answer));
    }

    fn closed(&self, _: &Line) {}

    fn changed(&self) {}
}

pub(crate) fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) struct Far {
    pub front: Arc<Front>,
    pub id: String,
    name: String,
    keys: Keys,
    port: u16,
    host: Option<Host>,
}

fn here() -> Vec<IpAddr> {
    vec![IpAddr::from([127, 0, 0, 1])]
}

impl Far {
    pub fn start(name: &str) -> Self {
        let keys = Keys::generate().unwrap();
        let mut far = Self {
            front: Arc::default(),
            id: key_text(&keys.public),
            name: name.to_owned(),
            keys,
            port: free_port(port_for(name), here).unwrap(),
            host: None,
        };
        far.opens();
        far
    }

    pub fn opens(&mut self) {
        let config = Config {
            keys: self.keys.clone(),
            name: self.name.clone(),
            port: self.port,
        };
        self.host = Some(Host::start(config, here, self.front.clone()).unwrap());
    }

    pub fn closes(&mut self) {
        self.host = None;
    }

    pub fn cuts(&self) {
        self.host.as_ref().unwrap().cut(DEVICE);
    }

    pub fn row(&self) -> Value {
        json!({"id": self.id, "name": self.name, "port": self.port,
            "addresses": here(), "added": 1})
    }

    pub fn ran(&self) -> Vec<Value> {
        self.front.ran.lock().unwrap().clone()
    }
}

pub(crate) fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
