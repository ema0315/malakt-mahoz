use anyhow::{bail, ensure, Context, Result};
use russh::keys::{HashAlg, PublicKeyOrCertificate};
use russh::{client, ChannelMsg};
use serde_json::{json, Value};
use std::net::SocketAddrV4;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

struct Host(String);

impl client::Handler for Host {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(key.public_key().fingerprint(HashAlg::Sha256).to_string() == self.0)
    }
}

struct Display {
    parser: vt100::Parser,
    ready: bool,
    ended: Option<String>,
}

type Screen = Arc<Mutex<Display>>;

pub struct Terminal {
    screen: Screen,
    input: mpsc::Sender<String>,
    _stop: oneshot::Sender<()>,
}

impl Terminal {
    pub fn open(
        address: &str,
        user: String,
        password: String,
        fingerprint: String,
    ) -> Result<Self> {
        let endpoint: SocketAddrV4 = address
            .parse()
            .context("IPv4 アドレスとポートを確認してください")?;
        ensure!(
            super::pair::local(*endpoint.ip()),
            "ローカルネットワークのアドレスを指定してください"
        );
        ensure!(
            fingerprint.starts_with("SHA256:") && fingerprint.len() == 50,
            "PC で確認したホスト鍵の SHA256 指紋を指定してください"
        );
        ensure!(
            !user.is_empty() && !password.is_empty(),
            "ユーザー名とパスワードを確認してください"
        );
        let (input, rx) = mpsc::channel(32);
        let (stop, cancel) = oneshot::channel();
        let screen = Arc::new(Mutex::new(Display {
            parser: vt100::Parser::new(
                vt100::Parser::DEFAULT_ROWS,
                vt100::Parser::DEFAULT_COLS,
                5000,
            ),
            ready: false,
            ended: None,
        }));
        let target = screen.clone();
        std::thread::Builder::new()
            .name("terminal".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                let result = runtime.map_err(anyhow::Error::from).and_then(|runtime| {
                    runtime.block_on(async {
                    tokio::select! {
                        biased;
                        _ = cancel => Ok(()),
                        result = run(endpoint,Host(fingerprint),user,password,rx,&target) => result,
                    }
                })
                });
                if let Ok(mut state) = target.lock() {
                    state.ready = false;
                    state.ended = Some(match result {
                        Ok(()) => "接続が終了しました".into(),
                        Err(error) => error.to_string(),
                    });
                }
            })?;
        Ok(Self {
            screen,
            input,
            _stop: stop,
        })
    }

    pub fn view(&self, input: Option<String>, offset: usize) -> Result<Value> {
        let mut screen = self
            .screen
            .lock()
            .map_err(|_| anyhow::anyhow!("接続し直してください"))?;
        if let Some(message) = screen.ended.as_ref() {
            bail!("{message}");
        }
        if let Some(data) = input {
            ensure!(screen.ready, "接続を待っています");
            self.input
                .try_send(data)
                .map_err(|_| anyhow::anyhow!("入力を送れませんでした"))?;
        }
        let ready = screen.ready;
        let grid = screen.parser.screen_mut();
        grid.set_scrollback(offset);
        let text = grid.rows(0, 80).collect::<Vec<_>>().join("\n");
        let result = json!({"text":text,"ready":ready,"offset":grid.scrollback(),"history":grid.scrollback_len()});
        grid.set_scrollback(0);
        Ok(result)
    }
}

async fn run(
    endpoint: SocketAddrV4,
    host: Host,
    user: String,
    password: String,
    mut input: mpsc::Receiver<String>,
    screen: &Screen,
) -> Result<()> {
    let (session, mut channel) = tokio::time::timeout(Duration::from_secs(20), async move {
        let mut session = client::connect(Arc::new(client::Config::default()), endpoint, host)
            .await
            .context("SSH に接続できません。接続先とホスト鍵の指紋を確認してください")?;
        ensure!(
            session
                .authenticate_password(user, password)
                .await?
                .success(),
            "SSH 認証に失敗しました"
        );
        let channel = session.channel_open_session().await?;
        channel
            .request_pty(true, "xterm", 80, 24, 0, 0, &[])
            .await?;
        channel.request_shell(true).await?;
        Ok::<_, anyhow::Error>((session, channel))
    })
    .await
    .context("SSH 接続がタイムアウトしました")??;
    let mut accepted = 0;
    loop {
        tokio::select! {
            data = input.recv() => match data {
                Some(data) => channel.data_bytes(data.into_bytes()).await?,
                None => break
            },
            message = channel.wait() => match message {
                Some(ChannelMsg::Data{data} | ChannelMsg::ExtendedData{data,..}) => {
                    if let Ok(mut value) = screen.lock() { value.parser.process(&data); }
                }
                Some(ChannelMsg::Success) => {
                    accepted += 1;
                    if accepted == 2 {
                        if let Ok(mut value) = screen.lock() { value.ready = true; }
                    }
                }
                Some(ChannelMsg::Failure) => bail!("シェルを開始できませんでした"),
                Some(ChannelMsg::Close | ChannelMsg::Eof) | None => break,
                _ => {}
            }
        }
    }
    drop(session);
    Ok(())
}
