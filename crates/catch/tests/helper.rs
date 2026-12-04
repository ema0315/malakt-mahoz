use std::io::Write;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use malakt_catch::helper::{self, Call, Line, Mode};
use malakt_catch::{Failure, Heard, Listener, Sink};

fn heard(app: &str, title: &str) -> Heard {
    Heard {
        app: app.into(),
        title: title.into(),
        body: "c6ni".into(),
    }
}

type Slot = Arc<Mutex<Option<Sink>>>;

struct Fake {
    slot: Slot,
    served: mpsc::Receiver<std::io::Result<()>>,
}

fn launch(
    early: Vec<Heard>,
    started: Result<(), Failure>,
    access: Result<(), Failure>,
) -> (impl FnOnce(&[String]) -> Result<(), Failure>, Fake) {
    let slot: Slot = Arc::new(Mutex::new(None));
    let (tx, served) = mpsc::channel();
    let held = slot.clone();
    let run = move |args: &[String]| {
        let call = Call::parse(args).unwrap();
        std::thread::spawn(move || {
            let result = helper::serve(
                &call,
                move |sink: Sink| {
                    for one in early {
                        sink(Ok(one));
                    }
                    started?;
                    *held.lock().unwrap() = Some(sink);
                    Ok(Listener::new(|| {}))
                },
                move || access,
            );
            tx.send(result).unwrap();
        });
        Ok(())
    };
    (run, Fake { slot, served })
}

fn send(fake: &Fake, one: Heard) {
    for _ in 0..100 {
        if let Some(sink) = fake.slot.lock().unwrap().as_ref() {
            sink(Ok(one));
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("q7xk2mvp");
}

fn collect() -> (Sink, mpsc::Receiver<Result<Heard, Failure>>) {
    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    (
        Box::new(move |heard| tx.lock().unwrap().send(heard).unwrap()),
        rx,
    )
}

const WAIT: Duration = Duration::from_secs(10);

#[test]
fn a_call_is_written_as_arguments_and_read_back() {
    let call = Call {
        port: 4321,
        token: helper::token(),
        mode: Mode::Access,
    };
    let args = call.args();
    assert_eq!(args[0], helper::ARG);
    assert_eq!(Call::parse(&args), Some(call));
    assert_eq!(Call::parse(&["q7xk2mvp".to_owned()]), None);
    assert_eq!(malakt_catch::run_helper(&["q7xk2mvp".to_owned()]), None);
    assert_ne!(helper::token(), helper::token());
    assert_eq!(Mode::parse(Mode::Listen.word()), Some(Mode::Listen));
}

#[test]
fn notifications_heard_by_the_helper_reach_the_app_except_its_own() {
    let (run, fake) = launch(vec![heard("r4tn", "x5gt")], Ok(()), Ok(()));
    let (sink, rx) = collect();
    let listener = helper::listen_through(run, vec!["q7xk2mvp".into()], sink, WAIT).unwrap();
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), Ok(heard("r4tn", "x5gt")));
    send(&fake, heard("q7xk2mvp", "e5tq"));
    send(&fake, heard("r4tn", "w8dz"));
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), Ok(heard("r4tn", "w8dz")));
    drop(listener);
    assert!(fake.served.recv_timeout(WAIT).unwrap().is_ok());
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
}

#[test]
fn a_helper_that_cannot_listen_reports_why() {
    let (run, fake) = launch(Vec::new(), Err(Failure::NeedsAccess), Ok(()));
    let (sink, _rx) = collect();
    let result = helper::listen_through(run, Vec::new(), sink, WAIT);
    assert_eq!(result.err(), Some(Failure::NeedsAccess));
    assert!(fake.served.recv_timeout(WAIT).unwrap().is_ok());
}

#[test]
fn a_helper_that_ends_is_reported_to_the_app() {
    let run = |args: &[String]| {
        let call = Call::parse(args).unwrap();
        std::thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", call.port)).unwrap();
            for line in [
                Line::Hello { token: call.token },
                Line::Done { result: Ok(()) },
                Line::Heard {
                    heard: heard("r4tn", "w8dz"),
                },
            ] {
                let text = serde_json::to_string(&line).unwrap();
                writeln!(stream, "{text}").unwrap();
            }
        });
        Ok(())
    };
    let (sink, rx) = collect();
    let _listener = helper::listen_through(run, Vec::new(), sink, WAIT).unwrap();
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), Ok(heard("r4tn", "w8dz")));
    assert_eq!(
        rx.recv_timeout(WAIT).unwrap(),
        Err(Failure::Os("通知を読むプロセスが終わりました".to_owned()))
    );
}

#[test]
fn access_is_asked_through_the_helper() {
    let (run, _fake) = launch(Vec::new(), Ok(()), Ok(()));
    assert_eq!(helper::access_through(run, WAIT), Ok(()));
    let (run, _fake) = launch(Vec::new(), Ok(()), Err(Failure::Denied));
    assert_eq!(helper::access_through(run, WAIT), Err(Failure::Denied));
}

#[test]
fn a_helper_that_never_starts_is_an_error() {
    let result = helper::access_through(|_| Ok(()), Duration::from_millis(200));
    assert_eq!(
        result,
        Err(Failure::Os(
            "通知を読むプロセスが起動しませんでした".to_owned()
        ))
    );
    let result = helper::access_through(|_| Err(Failure::NeedsPackage), WAIT);
    assert_eq!(result, Err(Failure::NeedsPackage));
}
