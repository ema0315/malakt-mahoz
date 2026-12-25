use malakt_mahoz::ipc::{host, wire, Msg};

#[test]
fn messages_cross_a_real_connection_both_ways() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    let (server, _) = listener.accept().unwrap();
    let (a, a_in) = wire::attach(client, "a").unwrap();
    let (b, b_in) = wire::attach(server, "b").unwrap();
    assert!(a.send(Msg::Ready));
    assert_eq!(b_in.0.recv_blocking().unwrap(), Msg::Ready);
    assert!(b.send(Msg::Gone { key: "x".into() }));
    assert_eq!(
        a_in.0.recv_blocking().unwrap(),
        Msg::Gone { key: "x".into() }
    );
    drop(a);
    assert!(b_in.0.recv_blocking().is_err());
    assert!(a_in.0.recv_blocking().is_err());
    drop(b);
}

#[gpui_kit::test]
fn a_window_process_that_ends_is_exited(cx: &mut gpui_kit::TestAppContext) {
    assert!(!cx.update(|cx| host::exited(1, cx)));
    cx.update(|cx| host::start(cx).unwrap());
    let id = cx.update(|cx| host::spawn("q7xk2mvp", cx).unwrap());
    let ended = (0..500).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(20));
        cx.update(|cx| host::exited(id, cx))
    });
    assert!(ended);
}
