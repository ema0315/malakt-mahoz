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
        ureq::Error::HostNotFound => "送り先のホストが見つかりません",
        ureq::Error::Timeout(_) => "時間内に返事がありませんでした",
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
            "送り先が接続を受け付けませんでした"
        }
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::TimedOut => {
            "時間内に返事がありませんでした"
        }
        ureq::Error::ConnectionFailed | ureq::Error::Io(_) => "接続が切れました",
        _ => "送り先と通信できませんでした",
    }
}

fn tls_error(error: &rustls::Error) -> &'static str {
    use rustls::{AlertDescription, CertificateError, Error};
    match error {
        Error::InvalidCertificate(CertificateError::UnknownIssuer) => {
            "サーバーの証明書の発行元を信頼できません"
        }
        Error::InvalidCertificate(CertificateError::Expired) => {
            "サーバーの証明書の期限が切れています"
        }
        Error::InvalidCertificate(
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
        ) => "サーバーの証明書が送り先の名前と合いません",
        Error::AlertReceived(
            AlertDescription::CertificateRequired
            | AlertDescription::BadCertificate
            | AlertDescription::UnknownCA
            | AlertDescription::CertificateUnknown
            | AlertDescription::CertificateExpired
            | AlertDescription::AccessDenied,
        ) => "サーバーがクライアント証明書を受け付けませんでした",
        _ => "TLS の接続に失敗しました",
    }
}

pub fn unreached(url: &str, error: &ureq::Error) -> String {
    crate::fault(
        &format!("サーバーに接続できませんでした。{}。", why(error)),
        format!("{url}: {error}"),
    )
}
