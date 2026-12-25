use malakt_ai::artifact::net::{identity, send, Asked};

const PASSWORD: &str = "w8dz3nq7";

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../app/tests/fixtures")
        .join(name);
    std::fs::read(path).unwrap()
}

#[derive(Debug)]
struct AnyClient {
    seen: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    provider: std::sync::Arc<rustls::crypto::CryptoProvider>,
}

impl rustls::server::danger::ClientCertVerifier for AnyClient {
    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::server::danger::ClientCertVerified, rustls::Error> {
        *self.seen.lock().unwrap() = Some(end_entity.to_vec());
        Ok(rustls::server::danger::ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn answer_once<S: std::io::Read + std::io::Write>(stream: &mut S, reply: &[u8]) -> Vec<u8> {
    let mut got = Vec::new();
    let mut buf = [0u8; 1024];
    let whole = |got: &[u8]| {
        let end = got.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
        let head = String::from_utf8_lossy(&got[..end]).to_ascii_lowercase();
        let length = head
            .lines()
            .find_map(|l| l.strip_prefix("content-length:"))
            .map_or(0, |n| n.trim().parse::<usize>().unwrap());
        (got.len() >= end + length).then_some(())
    };
    while whole(&got).is_none() {
        let n = stream.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        got.extend_from_slice(&buf[..n]);
    }
    stream.write_all(reply).unwrap();
    stream.flush().unwrap();
    got
}

struct TlsServer {
    port: u16,
    ca: Vec<u8>,
    seen: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    served: std::thread::JoinHandle<Option<Vec<u8>>>,
}

fn tls_server(reply: &'static [u8]) -> TlsServer {
    use std::sync::{Arc, Mutex};
    let server = p12_keystore::KeyStore::from_pkcs12(
        &fixture("server.p12"),
        PASSWORD,
        p12_keystore::Pkcs12ImportPolicy::Relaxed,
    )
    .unwrap();
    let (_, chain) = server.private_key_chain().unwrap();
    let chain_der: Vec<rustls::pki_types::CertificateDer<'static>> = chain
        .certs()
        .iter()
        .map(|c| c.as_der().to_vec().into())
        .collect();
    let ca = chain.certs().last().unwrap().as_der().to_vec();
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(chain.key().as_der().to_vec().into());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let seen = Arc::new(Mutex::new(None));
    let config = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_client_cert_verifier(Arc::new(AnyClient {
            seen: seen.clone(),
            provider,
        }))
        .with_single_cert(chain_der, key)
        .unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let served = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let conn = rustls::ServerConnection::new(Arc::new(config)).unwrap();
        let mut tls = rustls::StreamOwned::new(conn, stream);
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            answer_once(&mut tls, reply)
        }))
        .ok()
    });
    TlsServer {
        port,
        ca,
        seen,
        served,
    }
}

#[test]
fn the_certificate_in_the_p12_is_shown_to_the_server() {
    let server =
        tls_server(b"HTTP/1.1 200 OK\r\ncontent-length: 8\r\nconnection: close\r\n\r\nq7xk2mvp");
    let client = identity(&fixture("legacy.p12"), PASSWORD).unwrap();
    let shown = client.cert.certs()[0].der().to_vec();
    let asked = Asked {
        url: format!("https://127.0.0.1:{}/w8dz", server.port),
        method: "GET".into(),
        headers: vec![("x-q7xk2mvp".into(), "r4ty".into())],
        body: None,
    };
    let roots =
        ureq::tls::RootCerts::new_with_certs(&[
            ureq::tls::Certificate::from_der(&server.ca).to_owned()
        ]);
    let answer = send(&asked, Some(client.cert), roots).unwrap();
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body, b"q7xk2mvp");
    let request = String::from_utf8(server.served.join().unwrap().unwrap()).unwrap();
    assert!(request.starts_with("GET /w8dz HTTP/1.1"), "{request}");
    assert!(request.contains("x-q7xk2mvp: r4ty"), "{request}");
    assert_eq!(
        server.seen.lock().unwrap().as_deref(),
        Some(shown.as_slice())
    );
}

#[test]
fn a_server_the_os_does_not_trust_is_named_in_the_error() {
    let server = tls_server(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n");
    let client = identity(&fixture("legacy.p12"), PASSWORD).unwrap();
    let other = ureq::tls::Certificate::from_der(client.cert.certs()[0].der()).to_owned();
    let asked = Asked {
        url: format!("https://127.0.0.1:{}/w8dz", server.port),
        method: "GET".into(),
        headers: Vec::new(),
        body: None,
    };
    let roots = ureq::tls::RootCerts::new_with_certs(&[other]);
    let error = send(&asked, None, roots).unwrap_err();
    assert_eq!(
        error,
        format!(
            "https://127.0.0.1:{}/w8dz に送れませんでした: サーバーの証明書の発行元を信頼できません",
            server.port
        )
    );
    assert_eq!(server.served.join().unwrap(), None);
}

#[test]
fn a_redirect_comes_back_to_the_page_without_being_followed() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let served = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        answer_once(
            &mut stream,
            b"HTTP/1.1 302 Found\r\nlocation: http://q7xk2mvp.example/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        )
    });
    let asked = Asked {
        url: format!("http://127.0.0.1:{port}/a"),
        method: "POST".into(),
        headers: vec![("content-type".into(), "text/plain".into())],
        body: Some("吾輩は猫である".as_bytes().to_vec()),
    };
    let answer = send(&asked, None, ureq::tls::RootCerts::PlatformVerifier).unwrap();
    assert_eq!(answer.status, 302);
    assert!(answer
        .headers
        .contains(&("location".into(), "http://q7xk2mvp.example/".into())));
    let request = String::from_utf8(served.join().unwrap()).unwrap();
    assert!(request.starts_with("POST /a HTTP/1.1"), "{request}");
}
