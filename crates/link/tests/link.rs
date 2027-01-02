use malakt_link::host::{free_port, port_for, Config, Desk, Host, Joining, Line};
use malakt_link::knock::{knock, Ear};
use malakt_link::{join, join_typed, Code, Guest, Join, Key, Keys, Said};
use serde_json::{json, Value};
use std::net::IpAddr;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Room {
    known: Mutex<Vec<(Key, String)>>,
    asked: Mutex<Vec<Value>>,
    open: Mutex<Vec<Line>>,
}

struct Front {
    room: Arc<Room>,
    joining: Mutex<Sender<Joining>>,
}

impl Desk for Front {
    fn device(&self, key: &Key) -> Option<String> {
        let known = self.room.known.lock().unwrap();
        known
            .iter()
            .find(|one| one.0 == *key)
            .map(|one| one.1.clone())
    }

    fn joining(&self, joining: Joining) {
        self.joining.lock().unwrap().send(joining).unwrap();
    }

    fn opened(&self, line: &Line) {
        self.room.open.lock().unwrap().push(line.clone());
    }

    fn asked(&self, line: &Line, ask: Value) {
        self.room.asked.lock().unwrap().push(ask.clone());
        match ask["do"].as_str() {
            Some("echo") => line.answer(&ask, Ok(ask["text"].clone())),
            Some("knock") => {
                assert!(line.push(&json!({"event": "knocked"})));
                line.answer(&ask, Ok(Value::Null));
            }
            Some("refuse") => line.answer(&ask, Err("名前はまだ無い。".into())),
            _ => {}
        }
    }

    fn closed(&self, line: &Line) {
        self.room
            .open
            .lock()
            .unwrap()
            .retain(|one| one.id != line.id);
    }

    fn changed(&self) {}
}

struct Pc {
    host: Host,
    keys: Keys,
    room: Arc<Room>,
    joining: Receiver<Joining>,
}

fn loopback() -> Vec<IpAddr> {
    vec![IpAddr::from([127, 0, 0, 1])]
}

fn pc() -> Pc {
    static PICKING: Mutex<()> = Mutex::new(());
    let _one = PICKING.lock().unwrap_or_else(|e| e.into_inner());
    let (tx, joining) = mpsc::channel();
    let room = Arc::new(Room::default());
    let keys = Keys::generate().unwrap();
    let host = Host::start(
        Config {
            keys: keys.clone(),
            name: "q7xk2mvp".into(),
            port: free_port(port_for(""), loopback).unwrap(),
        },
        loopback,
        Arc::new(Front {
            room: room.clone(),
            joining: Mutex::new(tx),
        }),
    )
    .unwrap();
    Pc {
        host,
        keys,
        room,
        joining,
    }
}

impl Pc {
    fn know(&self, keys: &Keys, device: &str) {
        let mut known = self.room.known.lock().unwrap();
        known.push((keys.public, device.to_owned()));
    }

    fn open(&self, keys: &Keys) -> anyhow::Result<(Guest, Receiver<Said>)> {
        let (tx, rx) = mpsc::channel();
        let guest = Guest::open(
            keys,
            &self.keys.public,
            self.host.port(),
            &loopback(),
            &[],
            || false,
            move |said| {
                let _ = tx.send(said);
            },
        )?;
        guest.send(json!({"do": "hello"}))?;
        Ok((guest, rx))
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_phone_reads_the_code_is_allowed_on_the_pc_and_connects() {
    let pc = pc();
    let phone = Keys::generate().unwrap();
    assert!(pc.open(&phone).is_err());

    let code = Code::parse(&pc.host.offer().unwrap().0.text()).unwrap();
    assert_eq!(code.name, "q7xk2mvp");
    let asking = join(code.clone(), &phone, "w3hn9tzc").unwrap();
    let joining = pc.joining.recv_timeout(WAIT).unwrap();
    assert_eq!(joining.name, "w3hn9tzc");
    assert!(pc.open(&phone).is_err());
    pc.know(&phone, "d1");
    joining.answer.send(Some("d1".into())).unwrap();
    let joined = asking.wait().unwrap();
    assert_eq!(
        (joined.device.as_str(), joined.name.as_str()),
        ("d1", "q7xk2mvp")
    );

    let (guest, heard) = pc.open(&phone).unwrap();
    let said = guest.ask(json!({"do": "echo", "text": "吾輩は猫である。"}), WAIT);
    assert_eq!(said.unwrap(), "吾輩は猫である。");
    guest.ask(json!({"do": "knock"}), WAIT).unwrap();
    assert!(
        matches!(heard.recv_timeout(WAIT), Ok(Said::Event(event)) if event["event"] == "knocked")
    );
    let refused = guest.ask(json!({"do": "refuse"}), WAIT).unwrap_err();
    assert_eq!(refused.to_string(), "名前はまだ無い。");
    until("つながっている端末", || pc.host.online() == ["d1"]);
}

#[test]
fn letters_typed_on_the_phone_find_the_pc_and_let_in_one_phone() {
    let pc = pc();
    let phone = Keys::generate().unwrap();
    let (_, typed) = pc.host.offer().unwrap();
    let asking = join_typed(&typed.to_lowercase(), &loopback(), &phone, "w3hn9tzc").unwrap();
    assert!(asking.code.host == pc.keys.public);
    assert_eq!(asking.code.port, pc.host.port());
    assert_eq!(asking.code.name, "q7xk2mvp");
    let joining = pc.joining.recv_timeout(WAIT).unwrap();
    assert_eq!(
        (joining.name.as_str(), joining.key),
        ("w3hn9tzc", phone.public)
    );
    joining.answer.send(Some("d1".into())).unwrap();
    assert_eq!(asking.wait().unwrap().device, "d1");
    assert!(join_typed(&typed, &loopback(), &phone, "a").is_err());
}

#[test]
fn a_code_lets_in_one_phone_only() {
    let pc = pc();
    let code = pc.host.offer().unwrap().0;
    let (first, second) = (Keys::generate().unwrap(), Keys::generate().unwrap());
    let asking = join(code.clone(), &first, "a").unwrap();
    assert!(join(code.clone(), &second, "b")
        .and_then(Join::wait)
        .is_err());
    let joining = pc.joining.recv_timeout(WAIT).unwrap();
    joining.answer.send(None).unwrap();
    assert!(asking.wait().is_err());

    let shown = pc.host.offer().unwrap().0;
    assert!(join(code, &first, "a").and_then(Join::wait).is_err());
    pc.host.withdraw();
    assert!(join(shown, &first, "a").and_then(Join::wait).is_err());
    assert!(pc.joining.try_recv().is_err());
}

#[test]
fn leaving_the_phone_screen_takes_the_question_back_from_the_pc() {
    let pc = pc();
    let asking = join(pc.host.offer().unwrap().0, &Keys::generate().unwrap(), "a").unwrap();
    let joining = pc.joining.recv_timeout(WAIT).unwrap();
    drop(asking);
    until("問い合わせの取り下げ", || {
        joining.gone.load(std::sync::atomic::Ordering::SeqCst)
    });
}

#[test]
fn removing_a_phone_cuts_it_off() {
    let pc = pc();
    let (kept, removed) = (Keys::generate().unwrap(), Keys::generate().unwrap());
    pc.know(&kept, "d1");
    pc.know(&removed, "d2");
    let (first, _) = pc.open(&kept).unwrap();
    let (second, heard) = pc.open(&removed).unwrap();
    until("2 台の接続", || pc.host.online().len() == 2);
    pc.room.known.lock().unwrap().retain(|one| one.1 != "d2");
    pc.host.cut("d2");
    assert!(matches!(heard.recv_timeout(WAIT), Ok(Said::Closed)));
    assert!(!second.live());
    assert!(pc.open(&removed).is_err());
    assert_eq!(
        first.ask(json!({"do": "echo", "text": "a"}), WAIT).unwrap(),
        "a"
    );
    until("切った端末の片付け", || {
        pc.room.open.lock().unwrap().len() == 1
    });
}

#[test]
fn a_phone_that_connects_again_replaces_its_old_connection() {
    let pc = pc();
    let phone = Keys::generate().unwrap();
    pc.know(&phone, "d1");
    let (_, old) = pc
        .open(&phone)
        .map(|(guest, heard)| (Box::leak(Box::new(guest)), heard))
        .unwrap();
    let (guest, _heard) = pc.open(&phone).unwrap();
    assert!(matches!(old.recv_timeout(WAIT), Ok(Said::Closed)));
    assert_eq!(
        guest.ask(json!({"do": "echo", "text": "a"}), WAIT).unwrap(),
        "a"
    );
    until("1 つの接続", || pc.host.online() == ["d1"]);
}

#[test]
fn a_connection_that_is_answered_late_does_not_replace_a_newer_one() {
    let pc = pc();
    let phone = Keys::generate().unwrap();
    pc.know(&phone, "d1");
    let slow = std::net::TcpListener::bind((loopback()[0], 0)).unwrap();
    let port = slow.local_addr().unwrap().port();
    let host = (loopback()[0], pc.host.port());
    let (reached, reaching) = mpsc::channel();
    let (go, going) = mpsc::channel::<()>();
    thread::spawn(move || {
        let (from, _) = slow.accept().unwrap();
        let to = std::net::TcpStream::connect(host).unwrap();
        reached.send(()).unwrap();
        going.recv().unwrap();
        for (mut read, mut write) in [
            (from.try_clone().unwrap(), to.try_clone().unwrap()),
            (to, from),
        ] {
            thread::spawn(move || {
                let _ = std::io::copy(&mut read, &mut write);
                let _ = write.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    let (keys, public) = (phone.clone(), pc.keys.public);
    let (tx, old) = mpsc::channel();
    let opening = thread::spawn(move || {
        let heard = move |said| {
            let _ = tx.send(said);
        };
        let guest = Guest::open(&keys, &public, port, &loopback(), &[], || false, heard).unwrap();
        guest.send(json!({"do": "hello"})).unwrap();
        guest
    });
    reaching.recv_timeout(WAIT).unwrap();
    let (guest, _heard) = pc.open(&phone).unwrap();
    until("a new connection", || {
        pc.room.open.lock().unwrap().len() == 1
    });
    go.send(()).unwrap();
    let _old = opening.join().unwrap();
    assert!(matches!(old.recv_timeout(WAIT), Ok(Said::Closed)));
    assert_eq!(
        guest.ask(json!({"do": "echo", "text": "a"}), WAIT).unwrap(),
        "a"
    );
}

#[test]
fn a_long_text_arrives_whole() {
    let pc = pc();
    let phone = Keys::generate().unwrap();
    pc.know(&phone, "d1");
    let (guest, _heard) = pc.open(&phone).unwrap();
    let text = "吾輩は猫である。".repeat(20_000);
    let back = guest
        .ask(json!({"do": "echo", "text": text}), WAIT)
        .unwrap();
    assert!(back == text);
}

#[test]
fn silent_connections_from_one_place_leave_room_for_a_phone_elsewhere() {
    let pc = pc();
    let phone = Keys::generate().unwrap();
    pc.know(&phone, "d1");
    let at = (loopback()[0], pc.host.port());
    let silent = [0; 20].map(|_| std::net::TcpStream::connect(at).unwrap());
    let closed = |stream: &std::net::TcpStream| {
        stream.set_nonblocking(true).unwrap();
        matches!(stream.peek(&mut [0]), Ok(0))
            || stream
                .peek(&mut [0])
                .is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionReset)
    };
    until("5 本目からが切れる", || {
        silent.iter().filter(|s| closed(s)).count() == 16
    });
    drop(silent);
    until("空いたあとでつながる", || pc.open(&phone).is_ok());
}

#[test]
fn a_door_that_opened_has_no_trouble() {
    let pc = pc();
    until("the door", || !pc.host.addresses().is_empty());
    assert_eq!(pc.host.trouble(), None);
}

#[test]
fn stopping_the_pc_closes_the_door() {
    let pc = pc();
    let phone = Keys::generate().unwrap();
    pc.know(&phone, "d1");
    let (_guest, heard) = pc.open(&phone).unwrap();
    until("接続", || pc.host.online().len() == 1);
    let port = pc.host.port();
    drop(pc.host);
    assert!(matches!(heard.recv_timeout(WAIT), Ok(Said::Closed)));
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
fn a_phone_answers_the_pc_that_chose_it_and_can_listen_again_at_once() {
    let pc = pc();
    let here = loopback();
    let code = pc.host.invite().unwrap();
    for yes in [false, true] {
        let ear = Arc::new(Ear::start(&here).unwrap());
        let waiting = {
            let ear = ear.clone();
            thread::spawn(move || ear.wait("").map(|code| code.text()))
        };
        let asked = {
            let (here, code) = (here.clone(), code.clone());
            thread::spawn(move || knock(&here, &code, &AtomicBool::new(false)).unwrap())
        };
        assert_eq!(waiting.join().unwrap(), Some(code.text()));
        ear.answer(yes).unwrap();
        assert_eq!(asked.join().unwrap(), Some(yes));
        ear.stop();
    }
}

#[test]
fn a_phone_finds_the_pc_nearby_when_its_known_address_no_longer_answers() {
    let pc = pc();
    let phone = Keys::generate().unwrap();
    pc.know(&phone, "t4hz9w");
    let guest = Guest::open(
        &phone,
        &pc.keys.public,
        pc.host.port(),
        &[],
        &loopback(),
        || false,
        |_: Said| {},
    )
    .unwrap();
    guest.send(json!({"do": "hello"})).unwrap();
    let said = guest.ask(json!({"do": "echo", "text": "吾輩は猫である。"}), WAIT);
    assert_eq!(said.unwrap(), "吾輩は猫である。");
}
