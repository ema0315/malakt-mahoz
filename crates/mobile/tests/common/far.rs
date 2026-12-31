#![allow(dead_code)]

use base64::prelude::{Engine, BASE64_STANDARD};
use malakt_link::host::{free_port, port_for, Config, Desk, Host, Joining, Line};
use malakt_link::{key_text, Key, Keys};
use serde_json::{json, Value};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const DEVICE: &str = "h3n07f";
const OWN_PROCESS: &str = "MALAKT_MOBILE_OWN_PROCESS";

#[derive(Default)]
pub(crate) struct Front {
    pub removed: AtomicBool,
    pub knocks: AtomicUsize,
    pub hold: AtomicBool,
    pub talking: AtomicBool,
    pub until: AtomicUsize,
    pub forgets: AtomicBool,
    pub silent: AtomicBool,
    pub ran: Mutex<Vec<Value>>,
    pub says: Mutex<Option<String>>,
    pub fails: Mutex<Option<String>>,
    pub stops: Mutex<Vec<Value>>,
    pub views: Arc<Mutex<Vec<Value>>>,
    pub copy: Mutex<Vec<u8>>,
    pub adopts: Mutex<Value>,
}

impl Desk for Front {
    fn device(&self, _: &Key) -> Option<String> {
        self.knocks.fetch_add(1, Ordering::SeqCst);
        let known = !self.removed.load(Ordering::SeqCst);
        known.then(|| DEVICE.to_owned())
    }

    fn joining(&self, _: Joining) {}

    fn opened(&self, _: &Line) {}

    fn asked(&self, line: &Line, ask: Value) {
        let answer = match ask["do"].as_str() {
            Some("hello") => json!({"terminals": [{"id": 7}], "shells": [],
                "agents": [{"id": "custom-1", "name": "k3vn8rtc"}],
                "profile": {"name": "n4rj9w", "icon": null, "tint": null}, "hand": true}),
            Some("hand") => {
                self.ran.lock().unwrap().push(ask.clone());
                match ask["step"].as_str() {
                    Some("begin") => json!({"have": 0}),
                    Some("piece") => {
                        let data = BASE64_STANDARD
                            .decode(ask["data"].as_str().unwrap())
                            .unwrap();
                        json!({"have": ask["at"].as_u64().unwrap() + data.len() as u64})
                    }
                    Some("ready") => json!({"pc": *self.adopts.lock().unwrap()}),
                    _ => json!({}),
                }
            }
            Some("copy") => {
                let size = self.copy.lock().unwrap().len();
                json!({"file": "w8dk3r", "size": size, "token": "k3vn8rtc"})
            }
            Some("get") => {
                let at = ask["at"].as_u64().unwrap() as usize;
                json!({"data": BASE64_STANDARD.encode(&self.copy.lock().unwrap()[at..])})
            }
            Some("say" | "follow") => {
                self.ran.lock().unwrap().push(ask.clone());
                let running = self.talking.load(Ordering::SeqCst);
                if running {
                    line.say(&json!({"event": "chat", "chat": ask["chat"], "running": true}));
                }
                match self.until.load(Ordering::SeqCst) {
                    0 => json!({"running": running}),
                    until => json!({"running": running, "until": until}),
                }
            }
            Some("mcp") => json!({"url": "http://127.0.0.1:47811/mcp"}),
            Some("tool") => {
                self.ran.lock().unwrap().push(ask.clone());
                if self.hold.load(Ordering::SeqCst) {
                    return;
                }
                if ask["name"] == "gh" {
                    let text = json!({"event": "agent", "call": ask["call"], "text": "吾輩は"});
                    line.say(&text);
                    let output = match ask["args"]["args"][1].as_str() {
                        Some("user") => "q7xk2mvp\n",
                        _ => "名前はまだ無い。\n",
                    };
                    let links = ["https://github.com/h3nd8wzr"];
                    let answer = json!({"code": 0, "output": output, "links": links});
                    return line.answer(&ask, Ok(answer));
                }
                match ask["name"].as_str() {
                    Some("run_shell") => json!({"code": 0, "output": "名前はまだ無い。"}),
                    Some("slack_fetch") => json!("薄暗いじめじめした所"),
                    _ => match ask["args"]["session"].as_str() {
                        Some(session) => {
                            let run = json!({"cli": "codex", "id": session, "shell": "r8",
                                "dir": "/q7xk2m"});
                            json!(json!({"id": 4, "agent_run": run}).to_string())
                        }
                        None => json!("{\"id\":4}"),
                    },
                }
            }
            Some("agent_file") => {
                self.ran.lock().unwrap().push(ask.clone());
                let at = ask["at"].as_u64().unwrap();
                let data = ask["data"].as_str().unwrap().len() as u64;
                if at > 0 && self.forgets.swap(false, Ordering::SeqCst) {
                    json!({"held": 0})
                } else if ask["last"] == true {
                    json!({"path": "q7xk2m/w8dk3r.pdf"})
                } else if self.silent.load(Ordering::SeqCst) {
                    json!({})
                } else {
                    json!({"held": at + data})
                }
            }
            Some("agent") => {
                self.ran.lock().unwrap().push(ask.clone());
                if self.hold.load(Ordering::SeqCst) {
                    line.say(&json!({"event": "agent", "call": ask["call"], "text": "吾輩は"}));
                    return;
                }
                if let Some(why) = self.fails.lock().unwrap().clone() {
                    line.say(&json!({"event": "agent", "call": ask["call"], "text": "吾輩は"}));
                    return line.answer(&ask, Err(why));
                }
                if ask["usage"].is_string() {
                    let window = json!({"label": "x5gt", "percent": 40.0, "resets_at": null});
                    let meter = json!({"service": "q7xk2mvp", "plan": null, "windows": [window],
                        "spend": null, "page": "https://q7xk2mvp.example/usage"});
                    return line.answer(&ask, Ok(json!({ "meter": meter })));
                }
                let model = json!({"id": "y9fz3wqd", "name": "Y9fz", "efforts": ["ultra"],
                    "controls": [{"id": "fast", "name": "Fast", "switch": true,
                        "value": "off", "usual": "off", "choices": [
                            {"id": "off", "name": "Standard", "on": false},
                            {"id": "on", "name": "Fast", "on": true}]}]});
                match ask["prompt"].is_null() {
                    true => json!({"models": [model], "current": "y9fz3wqd", "efforts": ["ultra"]}),
                    false => {
                        let says = self.says.lock().unwrap().clone();
                        json!({"text": says.unwrap_or_else(|| "名前はまだ無い。".into())})
                    }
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

pub(crate) fn ran_in_its_own_process() -> bool {
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("main");
    if name == "main" || std::env::var_os(OWN_PROCESS).is_some() {
        return false;
    }
    let ran = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--test-threads=1"])
        .env(OWN_PROCESS, "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&ran.stdout);
    let warned = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{said}{warned}");
    assert!(said.contains("1 passed"), "{said}");
    true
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
    off: Option<Off>,
}

struct Off {
    stop: Arc<AtomicBool>,
    at: SocketAddr,
    turning: Option<JoinHandle<()>>,
}

impl Off {
    fn on(port: u16) -> Self {
        let at = SocketAddr::new(here()[0], port);
        let listener = TcpListener::bind(at).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let turning = std::thread::spawn(move || {
            for stream in listener.incoming() {
                drop(stream);
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
            }
        });
        Self {
            stop,
            at,
            turning: Some(turning),
        }
    }
}

impl Drop for Off {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.at);
        if let Some(turning) = self.turning.take() {
            let _ = turning.join();
        }
    }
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
            port: free_port(port_for(&format!("{name}{}", std::process::id())), here).unwrap(),
            host: None,
            off: None,
        };
        far.opens();
        far
    }

    pub fn opens(&mut self) {
        self.off = None;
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

    pub fn turns_away(&mut self) {
        self.closes();
        self.off = Some(Off::on(self.port));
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
