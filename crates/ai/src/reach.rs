use malakt_words::say;
pub fn why(error: &ureq::Error) -> &'static str {
    let tls = match error {
        ureq::Error::Rustls(e) => Some(e),
        ureq::Error::Io(e) => e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()),
        _ => None,
    };
    if let Some(tls) = tls {
        return tls_error(tls);
    }
    match error {
        ureq::Error::HostNotFound => say!("送り先のホストが見つかりません"),
        ureq::Error::Timeout(_) => say!("時間内に返事がありませんでした"),
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
            say!("送り先が接続を受け付けませんでした")
        }
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::TimedOut => {
            say!("時間内に返事がありませんでした")
        }
        ureq::Error::ConnectionFailed | ureq::Error::Io(_) => say!("接続が切れました"),
        _ => say!("送り先と通信できませんでした"),
    }
}

fn tls_error(error: &rustls::Error) -> &'static str {
    use rustls::{AlertDescription, CertificateError, Error};
    match error {
        Error::InvalidCertificate(CertificateError::UnknownIssuer) => {
            say!("サーバーの証明書の発行元を信頼できません")
        }
        Error::InvalidCertificate(CertificateError::Expired) => {
            say!("サーバーの証明書の期限が切れています")
        }
        Error::InvalidCertificate(
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
        ) => say!("サーバーの証明書が送り先の名前と合いません"),
        Error::AlertReceived(
            AlertDescription::CertificateRequired
            | AlertDescription::BadCertificate
            | AlertDescription::UnknownCA
            | AlertDescription::CertificateUnknown
            | AlertDescription::CertificateExpired
            | AlertDescription::AccessDenied,
        ) => say!("サーバーがクライアント証明書を受け付けませんでした"),
        _ => say!("TLS の接続に失敗しました"),
    }
}

pub fn unreached(url: &str, error: &ureq::Error) -> String {
    crate::fault(
        &say!("サーバーに接続できませんでした。{why}。", why = why(error)),
        format!("{url}: {error}"),
    )
}
