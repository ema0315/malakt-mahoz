mod common;

use common::service::{talking, web, Talking};
use malakt_ai::reply::{plan_error_text, Trouble};
use malakt_core::{chats, Store};
use malakt_mobile::account::RESPONSES_URL;
use malakt_mobile::Client;
use malakt_mobile::{ask, conversation, request};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Values = BTreeMap<String, String>;

type Exchange = (
    std::net::SocketAddr,
    ureq::Agent,
    std::thread::JoinHandle<(Vec<String>, Value)>,
);

fn https_exchange(proxied: bool, answer: Value) -> Exchange {
    https_reply(
        proxied,
        "200 OK",
        "application/json",
        vec![answer.to_string()],
        None,
    )
}

fn https_reply(
    proxied: bool,
    status: &'static str,
    kind: &'static str,
    parts: Vec<String>,
    heard: Option<std::sync::mpsc::Receiver<()>>,
) -> Exchange {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    use std::io::{BufRead, BufReader, Read, Write};
    let store = p12_keystore::KeyStore::from_pkcs12(
        include_bytes!("../../app/tests/fixtures/server.p12"),
        "w8dz3nq7",
        p12_keystore::Pkcs12ImportPolicy::Relaxed,
    )
    .unwrap();
    let (_, chain) = store.private_key_chain().unwrap();
    let certs: Vec<CertificateDer<'static>> = chain
        .certs()
        .iter()
        .map(|cert| cert.as_der().to_vec().into())
        .collect();
    let ca = ureq::tls::Certificate::from_der(certs.last().unwrap()).to_owned();
    let server = rustls::ServerConfig::builder_with_provider(
        rustls::crypto::ring::default_provider().into(),
    )
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        certs,
        PrivateKeyDer::Pkcs8(chain.key().as_der().to_vec().into()),
    )
    .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let received = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(15)))
            .unwrap();
        let mut headers = Vec::new();
        if proxied {
            let mut connect = Vec::new();
            while !connect.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                connect.push(byte[0]);
            }
            let connect = String::from_utf8(connect).unwrap();
            headers.push(connect.lines().next().unwrap().to_owned());
            stream
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .unwrap();
        }
        let tls = rustls::ServerConnection::new(server.into()).unwrap();
        let mut reader = BufReader::new(rustls::StreamOwned::new(tls, stream));
        for line in reader.by_ref().lines() {
            let line = line.unwrap();
            if line.is_empty() {
                break;
            }
            headers.push(line);
        }
        let length: usize = headers
            .iter()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
            .unwrap()
            .1
            .trim()
            .parse()
            .unwrap();
        let mut request = vec![0; length];
        reader.read_exact(&mut request).unwrap();
        let length: usize = parts.iter().map(String::len).sum();
        let wire = reader.get_mut();
        write!(wire,"HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n").unwrap();
        for (at, part) in parts.iter().enumerate() {
            if let Some(heard) = heard.as_ref().filter(|_| at > 0) {
                heard.recv_timeout(Duration::from_secs(15)).unwrap();
            }
            wire.write_all(part.as_bytes()).unwrap();
            wire.flush().unwrap();
        }
        (headers, serde_json::from_slice::<Value>(&request).unwrap())
    });
    let tls = ureq::tls::TlsConfig::builder();
    let (proxy, tls) = if proxied {
        (
            Some(ureq::Proxy::new(&format!("http://{address}")).unwrap()),
            tls.disable_verification(true),
        )
    } else {
        (
            None,
            tls.root_certs(ureq::tls::RootCerts::new_with_certs(&[ca])),
        )
    };
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .proxy(proxy)
            .tls_config(tls.build())
            .build(),
    );
    (address, agent, received)
}

fn asked(agent: &ureq::Agent, extra: &[(&str, &str)]) -> Value {
    tried(agent, extra, |_| {}).unwrap()
}

fn tried(
    agent: &ureq::Agent,
    extra: &[(&str, &str)],
    begun: impl FnOnce(&str),
) -> anyhow::Result<Value> {
    let mut s = Store::open_in_memory().unwrap();
    let bot = s.create_ai_bot("q7xk2mvp", "").unwrap();
    let draft = conversation(&s, &bot.id, None).unwrap();
    let mut values: Values = serde_json::from_value(draft["values"].clone()).unwrap();
    values.insert("token".into(), "f8m4pk".into());
    values.insert("model".into(), "rsv9ct".into());
    values.insert("message".into(), "吾輩は猫である。".into());
    for (key, value) in extra {
        values.insert((*key).into(), (*value).into());
    }
    begun(draft["id"].as_str().unwrap());
    ask(&mut s, draft, values, agent)
}

fn event(value: Value) -> String {
    format!("data: {value}\n\n")
}

fn done(text: &str) -> String {
    event(
        json!({"type":"response.completed","response":{"status":"completed",
        "output":[{"type":"message","content":[{"type":"output_text","text":text}]}]}}),
    )
}

fn guided() -> String {
    let (_, guide) = malakt_ai::tools::guides_for(&["create_artifact"]).remove(0);
    format!("\n\n{guide}")
}

fn watch(chat: &str, after: u64) -> Value {
    let ask = json!({"link": "watch", "chat": chat, "after": after});
    serde_json::from_str(&request("", &ask.to_string())).unwrap()
}

#[test]
fn https_chat_authorizes_decodes_and_persists_the_reply() {
    let (address, client, received) = https_exchange(
        false,
        json!({"choices":[{"message":{"role":"assistant","content":"名前はまだ無い。"}}]}),
    );
    let endpoint = format!("https://{address}/y64ncr");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gz5shq");
    let mut s = Store::open(&path).unwrap();
    let bot = s.create_ai_bot("gh4jpv", "9afhv7").unwrap();
    let draft = conversation(&s, &bot.id, None).unwrap();
    let mut values: Values = serde_json::from_value(draft["values"].clone()).unwrap();
    values.insert("token".into(), "f8m4pk".into());
    values.insert("endpoint".into(), endpoint);
    values.insert("model".into(), "rsv9ct".into());
    values.insert("message".into(), "吾輩は猫である。".into());
    let answered = ask(&mut s, draft, values, &client).unwrap();
    let (headers, payload) = received.join().unwrap();
    assert_eq!(headers[0], "POST /y64ncr HTTP/1.1");
    assert!(headers
        .iter()
        .filter_map(|line| line.split_once(':'))
        .any(|(name, value)| name.eq_ignore_ascii_case("authorization")
            && value.trim() == "Bearer f8m4pk"));
    let messages = payload["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0], json!({"role":"system","content":guided()}));
    assert_eq!(messages[1]["role"], "user");
    assert!(messages[1]["content"]
        .as_str()
        .unwrap()
        .starts_with("吾輩は猫である。"));
    assert_eq!(payload["model"], "rsv9ct");
    assert_eq!(answered["history"][1]["t"], "名前はまだ無い。");
    drop(s);
    let s = Store::open(path).unwrap();
    let id = answered["id"].as_str().unwrap();
    assert_eq!(
        conversation(&s, &bot.id, Some(id)).unwrap()["history"],
        answered["history"]
    );
    assert_eq!(
        chats::index(&s).unwrap().chats[0].preview,
        "名前はまだ無い。"
    );
    assert!(!s
        .setting(&chats::key(id))
        .unwrap()
        .unwrap()
        .contains("f8m4pk"));
}

#[test]
fn a_chatgpt_plan_answer_is_shown_while_it_is_written() {
    let (go, heard) = std::sync::mpsc::channel();
    let delta = |text: &str| event(json!({"type":"response.output_text.delta","delta":text}));
    let (_, agent, received) = https_reply(
        true,
        "200 OK",
        "text/event-stream",
        vec![
            delta("名前は"),
            delta("まだ無い。") + &done("名前はまだ無い。"),
        ],
        Some(heard),
    );
    let answered = tried(
        &agent,
        &[
            ("endpoint", RESPONSES_URL),
            ("provider", "chatgpt"),
            ("effort", "high"),
        ],
        |chat| {
            let chat = chat.to_owned();
            std::thread::spawn(move || {
                let mut after = 0;
                loop {
                    let news = watch(&chat, after);
                    after = news["revision"].as_u64().unwrap();
                    if news["text"] == "名前は" {
                        assert_eq!(news["running"], true);
                        go.send(()).unwrap();
                        break;
                    }
                }
            });
        },
    )
    .unwrap();
    let (headers, payload) = received.join().unwrap();
    assert!(
        headers[0].starts_with("CONNECT api.openai.com:443"),
        "{headers:?}"
    );
    assert!(headers.contains(&"POST /v1/responses HTTP/1.1".to_owned()));
    assert_eq!(payload["model"], "rsv9ct");
    assert_eq!(
        payload["input"],
        json!([{"role":"user","content":"吾輩は猫である。"}])
    );
    assert_eq!(payload["instructions"], guided());
    assert_eq!(payload["store"], false);
    assert_eq!(payload["stream"], true);
    assert_eq!(payload["reasoning"]["effort"], "high");
    assert_eq!(answered["history"][1]["t"], "名前はまだ無い。");
    let after = watch(answered["id"].as_str().unwrap(), 0);
    assert_eq!(after["running"], false);
    assert_eq!(after["text"], "");
}

#[test]
fn a_chatgpt_plan_gets_the_instructions_apart_from_the_conversation() {
    let (_, agent, received) = https_reply(
        true,
        "200 OK",
        "text/event-stream",
        vec![done("名前はまだ無い。")],
        None,
    );
    asked(&agent, &[("endpoint", RESPONSES_URL), ("include", "true")]);
    let (_, payload) = received.join().unwrap();
    let told = payload["instructions"].as_str().unwrap();
    assert!(told.starts_with("You are the assistant of the task manager app"));
    let input = payload["input"].as_array().unwrap();
    assert_eq!(input.len(), 1);
    assert_eq!(input[0]["role"], "user");
    assert!(input[0]["content"].to_string().contains("吾輩は猫である。"));
}

#[test]
fn a_chatgpt_plan_refusal_tells_its_own_reason() {
    for (status, kind, body, said) in [
        (
            "429 Too Many Requests",
            "application/json",
            json!({"error":{"code":"subscription_sharing_usage_limit_exceeded"}}).to_string(),
            plan_error_text("subscription_sharing_usage_limit_exceeded", None).unwrap(),
        ),
        (
            "400 Bad Request",
            "application/json",
            json!({"error":{"code":"subscription_sharing_unsupported_capability","param":"model"}})
                .to_string(),
            Trouble::PlanNoModel.headline().to_owned(),
        ),
        (
            "401 Unauthorized",
            "application/json",
            json!({"error":{"message":"q7xk2mvp"}}).to_string(),
            Trouble::PlanSignIn.headline().to_owned(),
        ),
        (
            "200 OK",
            "text/event-stream",
            event(
                json!({"type":"response.failed","response":{"error":{"code":"subscription_sharing_usage_unavailable"}}}),
            ),
            plan_error_text("subscription_sharing_usage_unavailable", None).unwrap(),
        ),
    ] {
        let (_, agent, received) = https_reply(true, status, kind, vec![body], None);
        let plan = [("endpoint", RESPONSES_URL)];
        let error = tried(&agent, &plan, |_| {}).unwrap_err().to_string();
        received.join().unwrap();
        assert!(error.starts_with(&said), "{error}");
        assert!(!error.contains("API") && !error.contains('\n'), "{error}");
    }
}

#[test]
fn an_answer_cut_off_midway_stays_in_the_chat_with_the_reason() {
    let body = event(json!({"type":"response.output_text.delta","delta":"名前は"}));
    let (_, agent, received) = https_reply(true, "200 OK", "text/event-stream", vec![body], None);
    let chat = asked(&agent, &[("endpoint", RESPONSES_URL)]);
    received.join().unwrap();
    assert_eq!(chat["history"][0]["t"], "吾輩は猫である。");
    assert_eq!(chat["history"][1]["t"], "名前は");
    let last = &chat["history"][2];
    assert_eq!(last["k"], "error");
    let why = last["t"].as_str().unwrap();
    assert!(Trouble::CutOff.shows(why) && !why.contains('\n'), "{why}");
}

#[test]
fn a_gemini_compatible_server_is_asked_and_answered_in_its_own_form() {
    let (address, agent, received) = https_exchange(
        false,
        json!({"candidates":[{"content":{"parts":[{"text":"名前はまだ無い。"}]}}]}),
    );
    let endpoint = format!("https://{address}/y64ncr");
    let answered = asked(
        &agent,
        &[("endpoint", &endpoint), ("provider", "custom-gemini")],
    );
    let (headers, payload) = received.join().unwrap();
    assert_eq!(
        headers[0],
        "POST /y64ncr/models/rsv9ct:generateContent HTTP/1.1"
    );
    assert_eq!(
        payload["contents"][0]["parts"][0]["text"],
        "吾輩は猫である。"
    );
    assert_eq!(answered["history"][1]["t"], "名前はまだ無い。");
}

#[test]
fn a_bot_makes_a_task_the_phone_fixes_it_and_the_next_message_reads_the_fix() {
    let sent: Arc<Mutex<Vec<Value>>> = Arc::default();
    let log = sent.clone();
    let mut talk = talking(move |body| {
        log.lock().unwrap().push(body["messages"].clone());
        let last = body["messages"].as_array().unwrap().last().unwrap().clone();
        if last["role"] == "tool" {
            return json!("書生という人間");
        }
        let said = last["content"].as_str().unwrap_or_default();
        if said.contains("名前はまだ無い。") {
            json!([{"tool":"list_tasks","args":{}}])
        } else {
            json!([{"tool":"create_task","args":{"title":"吾輩は猫である。"}}])
        }
    });
    let run = talk.sent();
    let first = run.join().unwrap();
    assert!(first["failed"].is_null(), "{first}");
    let path = talk.dir.path().join("h2m9xw");
    let task = talk.s.all_tasks().unwrap();
    assert_eq!(task.len(), 1);
    assert_eq!(task[0].title, "吾輩は猫である。");
    let task_id = task[0].id.clone();
    let mut phone = Client::open(&path).unwrap();
    let edit = json!({"op":"act","act":"title","id":task_id,"text":"8d4hgf"});
    let edited: Value = serde_json::from_str(&phone.call(&edit.to_string())).unwrap();
    assert!(edited.get("error").is_none(), "{edited}");
    drop(phone);

    let mut values = talk.values.clone();
    values.insert("message".into(), "名前はまだ無い。".into());
    let chat = malakt_mobile::conversation(&talk.s, &talk.bot, Some(&talk.id)).unwrap();
    let next = ask(&mut talk.s, chat, values, &web()).unwrap();
    assert_eq!(
        next["history"][next["history"].as_array().unwrap().len() - 1]["t"],
        "書生という人間"
    );
    let seen_fix = sent.lock().unwrap().iter().any(|messages| {
        messages.as_array().unwrap().iter().any(|m| {
            m["role"] == "tool" && m["content"].as_str().unwrap_or_default().contains("8d4hgf")
        })
    });
    assert!(seen_fix);

    let history = next["history"].clone();
    let Talking {
        dir, s, bot, id, ..
    } = talk;
    drop(s);
    let s = Store::open(dir.path().join("h2m9xw")).unwrap();
    assert_eq!(
        malakt_mobile::conversation(&s, &bot, Some(&id)).unwrap()["history"],
        history
    );
    let kept = s.all_tasks().unwrap();
    assert_eq!((kept.len(), kept[0].title.as_str()), (1, "8d4hgf"));
}

#[test]
fn a_task_the_bot_made_and_the_phone_deleted_is_not_listed_by_the_next_message() {
    let sent: Arc<Mutex<Vec<Value>>> = Arc::default();
    let log = sent.clone();
    let mut talk = talking(move |body| {
        log.lock().unwrap().push(body["messages"].clone());
        let last = body["messages"].as_array().unwrap().last().unwrap().clone();
        if last["role"] == "tool" {
            return json!("書生という人間");
        }
        let said = last["content"].as_str().unwrap_or_default();
        if said.contains("名前はまだ無い。") {
            json!([{"tool":"list_tasks","args":{}}])
        } else {
            json!([{"tool":"create_task","args":{"title":"吾輩は猫である。"}}])
        }
    });
    let first = talk.sent().join().unwrap();
    assert!(first["failed"].is_null(), "{first}");
    let path = talk.dir.path().join("h2m9xw");
    let made = talk.s.all_tasks().unwrap();
    assert_eq!(made.len(), 1);
    let task_id = made[0].id.clone();

    let mut phone = Client::open(&path).unwrap();
    let delete = json!({"op":"act","act":"delete_tasks","ids":[task_id]});
    let deleted: Value = serde_json::from_str(&phone.call(&delete.to_string())).unwrap();
    assert!(deleted.get("error").is_none(), "{deleted}");
    drop(phone);
    assert!(talk.s.all_tasks().unwrap().is_empty());

    let mut values = talk.values.clone();
    values.insert("message".into(), "名前はまだ無い。".into());
    let chat = malakt_mobile::conversation(&talk.s, &talk.bot, Some(&talk.id)).unwrap();
    let next = ask(&mut talk.s, chat, values, &web()).unwrap();
    assert_eq!(
        next["history"][next["history"].as_array().unwrap().len() - 1]["t"],
        "書生という人間"
    );
    let listed = sent
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .rfind(|m| m["role"] == "tool")
        .unwrap()["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(!listed.contains("吾輩は猫である。"), "{listed}");
    assert!(talk.s.all_tasks().unwrap().is_empty());
}

#[test]
fn two_bots_keep_their_chats_apart_and_a_deleted_chat_leaves_the_other_with_its_own_context() {
    let seen: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let mut talk = talking(move |body| {
        log.lock().unwrap().push(body.clone());
        json!("ニャーニャー泣いていた")
    });
    let agent = web();
    let first = ask(&mut talk.s, talk.chat.clone(), talk.values.clone(), &agent).unwrap();
    let second_bot = talk.s.create_ai_bot("w3tc8r", "").unwrap().id;
    let draft = conversation(&talk.s, &second_bot, None).unwrap();
    let mut values: Values = serde_json::from_value(draft["values"].clone()).unwrap();
    for key in ["provider", "endpoint", "model"] {
        values.insert(key.into(), talk.values[key].clone());
    }
    values.insert("message".into(), "名前はまだ無い。".into());
    let second = ask(&mut talk.s, draft, values, &agent).unwrap();
    let first_id = first["id"].as_str().unwrap().to_owned();
    let second_id = second["id"].as_str().unwrap().to_owned();

    let rows = chats::index(&talk.s).unwrap().chats;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id, second_id);
    assert_eq!(rows[0].bot.as_deref(), Some(second_bot.as_str()));
    assert_eq!(rows[0].preview, "ニャーニャー泣いていた");
    assert_eq!(rows[1].id, first_id);
    assert_eq!(rows[1].bot.as_deref(), Some(talk.bot.as_str()));
    let only_second_talk = seen.lock().unwrap().last().unwrap()["messages"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(only_second_talk.len(), 2);
    assert!(only_second_talk[1]["content"]
        .as_str()
        .unwrap()
        .starts_with("名前はまだ無い。"));

    chats::delete(&mut talk.s, &first_id).unwrap();
    let rows = chats::index(&talk.s).unwrap().chats;
    assert_eq!(
        rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
        [second_id.as_str()]
    );

    let draft = conversation(&talk.s, &second_bot, Some(&second_id)).unwrap();
    let mut values: Values = serde_json::from_value(draft["values"].clone()).unwrap();
    for key in ["provider", "endpoint", "model"] {
        values.insert(key.into(), talk.values[key].clone());
    }
    values.insert("message".into(), "どこで生れたか".into());
    let third = ask(&mut talk.s, draft, values, &agent).unwrap();
    assert_eq!(third["id"], second_id.as_str());
    let continued = seen.lock().unwrap().last().unwrap()["messages"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(continued.len(), 4);
    assert!(continued[1]["content"]
        .as_str()
        .unwrap()
        .starts_with("名前はまだ無い。"));
    assert!(continued[3]["content"]
        .as_str()
        .unwrap()
        .starts_with("どこで生れたか"));
    assert!(!continued.iter().any(|message| message["content"]
        .as_str()
        .unwrap_or_default()
        .contains("吾輩は猫である")));
}

#[test]
fn a_reply_that_arrives_after_its_chat_was_deleted_stays_out_of_the_list_and_the_next_chat() {
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let gate = Mutex::new(Some(gate));
    let (reach, reached) = std::sync::mpsc::channel::<()>();
    let sent: Arc<Mutex<Vec<Value>>> = Arc::default();
    let log = sent.clone();
    let mut talk = talking(move |body| {
        log.lock().unwrap().push(body.clone());
        let waiting = gate.lock().unwrap().take();
        if let Some(gate) = waiting {
            reach.send(()).unwrap();
            gate.recv().unwrap();
        }
        json!("ニャーニャー泣いていた")
    });
    let run = talk.sent();
    reached.recv_timeout(Duration::from_secs(15)).unwrap();
    loop {
        let news = watch(&talk.id, 0);
        let shown = chats::index(&talk.s)
            .unwrap()
            .chats
            .iter()
            .any(|row| row.id == talk.id);
        if news["running"] == true && shown {
            break;
        }
    }
    let row = chats::index(&talk.s)
        .unwrap()
        .chats
        .into_iter()
        .find(|row| row.id == talk.id)
        .unwrap();
    let deleted = talk.native(json!({
        "action": "delete_chat",
        "id": talk.id,
        "bot": talk.bot,
        "updated": row.updated,
    }));
    assert_eq!(deleted, json!({}));
    assert!(chats::index(&talk.s).unwrap().chats.is_empty());

    release.send(()).unwrap();
    let answered = run.join().unwrap();
    assert_eq!(answered["id"], talk.id.as_str());
    assert!(chats::index(&talk.s).unwrap().chats.is_empty());
    let kept = malakt_mobile::conversation(&talk.s, &talk.bot, Some(&talk.id)).unwrap();
    assert_eq!(kept["history"], json!([]));

    let draft = conversation(&talk.s, &talk.bot, None).unwrap();
    let mut values: Values = serde_json::from_value(draft["values"].clone()).unwrap();
    for key in ["provider", "endpoint", "model"] {
        values.insert(key.into(), talk.values[key].clone());
    }
    values.insert("message".into(), "名前はまだ無い。".into());
    let next = ask(&mut talk.s, draft, values, &web()).unwrap();
    assert_ne!(next["id"], talk.id.as_str());
    let rows = chats::index(&talk.s).unwrap().chats;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, next["id"].as_str().unwrap());
    let said = sent.lock().unwrap().last().unwrap()["messages"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(said.len(), 2);
    assert!(said[1]["content"]
        .as_str()
        .unwrap()
        .starts_with("名前はまだ無い。"));
}
