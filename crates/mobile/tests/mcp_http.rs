use std::io::{Read, Write};
use std::net::TcpStream;

use malakt_core::{Scope, Store, TaskFilter};
use malakt_mobile::mcp::{malakt_stop_http, manage, NAME};
use serde_json::{json, Value};

#[test]
fn loopback_requires_a_grant_checks_each_write_and_closes_on_lock() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = Store::open(dir.path().join("w4a33q")).unwrap();
    let read = s.issue_access_key("m4k8xa", true, false).unwrap();
    let write = s.issue_access_key("u794p5", false, false).unwrap();
    let state = manage(&mut s, "start", Some(39217), Some(false), None, Some(0)).unwrap();
    let endpoint = state["url"].as_str().unwrap();
    assert!(endpoint.starts_with("http://127.0.0.1:"));
    let addr = endpoint
        .trim_start_matches("http://")
        .trim_end_matches("/mcp");
    let call = |key: &str, method: &str, params: Value| {
        let body = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string();
        let mut socket = TcpStream::connect(addr).unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        write!(socket,"POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {key}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        let mut out = String::new();
        socket.read_to_string(&mut out).unwrap();
        let data: Value = serde_json::from_str(out.split_once("\r\n\r\n").unwrap().1).unwrap();
        data["result"].clone()
    };
    let add = json!({"name":"create_task","arguments":{"title":"wq2w46"}});
    let list = json!({"name":"list_tasks"});
    assert_eq!(
        call(&read.secret, "initialize", json!({}))["serverInfo"]["name"],
        NAME
    );
    assert_eq!(call("e6c7r4", "tools/call", list.clone())["isError"], true);
    assert_eq!(
        call(&read.secret, "tools/call", add.clone())["isError"],
        true
    );
    assert_eq!(call(&write.secret, "tools/call", add)["isError"], false);
    assert!(call(&read.secret, "tools/call", list.clone())
        .to_string()
        .contains("wq2w46"));
    s.revoke_access_key(&read.key.id).unwrap();
    assert_eq!(call(&read.secret, "tools/call", list)["isError"], true);
    assert_eq!(
        s.tasks(Scope::All, &TaskFilter::default()).unwrap().len(),
        1
    );
    malakt_stop_http();
    assert!(TcpStream::connect(addr).is_err());
    assert!(manage(&mut s, "start", Some(39217), Some(false), None, Some(0)).is_err());
    let stopped = manage(&mut s, "status", None, None, None, None).unwrap();
    assert_eq!(stopped["url"], Value::Null);
    let before = stopped["epoch"].as_u64();
    let after = manage(&mut s, "stop", None, None, None, None).unwrap()["epoch"].as_u64();
    assert!(after > before);
}
