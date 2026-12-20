use malakt_mobile::Client;
use russh::keys::{ssh_key::private::Ed25519Keypair, HashAlg, PrivateKey};
use russh::server::{self, Auth, Session};
use russh::{Channel, ChannelId, Pty};
use serde_json::{json, Value};
use std::time::Duration;

struct Echo;

impl server::Handler for Echo {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        assert_eq!(user, "9etv4f");
        assert_eq!(password, "8v2zpr");
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        _: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        id: ChannelId,
        _: &str,
        width: u32,
        height: u32,
        _: u32,
        _: u32,
        _: &[(Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        assert_eq!((width, height), (80, 24));
        session.channel_success(id)
    }

    async fn shell_request(
        &mut self,
        id: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(id)
    }

    async fn data(
        &mut self,
        id: ChannelId,
        bytes: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.data(id, b"\x1b[32m".to_vec())?;
        session.data(id, bytes.to_vec())
    }
}

fn call(client: &mut Client, request: Value) -> Value {
    let response: Value = serde_json::from_str(&client.call(&request.to_string())).unwrap();
    assert!(response.get("error").is_none(), "{response}");
    response
}

#[tokio::test(flavor = "current_thread")]
async fn terminal_pins_the_host_and_displays_the_interactive_session() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let key = PrivateKey::from(Ed25519Keypair::from_seed(
        b"uf7vnm25p9a2z6qmc4f2km3wps5zn9g6",
    ));
    let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();
    let config = server::Config {
        keys: vec![key],
        ..Default::default()
    };
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let session = server::run_stream(config.into(), stream, Echo)
            .await
            .unwrap();
        let _ = session.await;
    });
    let root = tempfile::tempdir().unwrap();
    let mut client = Client::open(root.path().join("a5k258")).unwrap();
    call(
        &mut client,
        json!({"op":"terminal","user":"9etv4f","password":"8v2zpr","fingerprint":fingerprint,"address":address}),
    );
    tokio::time::timeout(Duration::from_secs(12), async {
        let mut sent = false;
        loop {
            tokio::time::sleep(Duration::from_millis(20)).await;
            let view = call(&mut client, json!({"op":"screen"}));
            if view["ready"] == true && !sent {
                call(
                    &mut client,
                    json!({"op":"screen","input":"吾輩は猫である。"}),
                );
                sent = true;
            }
            if view["text"].as_str().unwrap().trim() == "吾輩は猫である。" {
                break;
            }
        }
        call(&mut client, json!({"op":"cancel"}));
        server.await.unwrap();
    })
    .await
    .unwrap();
}
