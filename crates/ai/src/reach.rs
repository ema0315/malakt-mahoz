use malakt_words::say;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    HostNotFound,
    TimedOut,
    Refused,
    Cut,
    Unreached,
    UnknownIssuer,
    CertExpired,
    CertName,
    ClientCert,
    Tls,
}

impl Cause {
    pub fn of(error: &ureq::Error) -> Self {
        let tls = match error {
            ureq::Error::Rustls(e) => Some(e),
            ureq::Error::Io(e) => e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()),
            _ => None,
        };
        if let Some(tls) = tls {
            return Self::of_tls(tls);
        }
        match error {
            ureq::Error::HostNotFound => Self::HostNotFound,
            ureq::Error::Timeout(_) => Self::TimedOut,
            ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                Self::Refused
            }
            ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::TimedOut => Self::TimedOut,
            ureq::Error::ConnectionFailed | ureq::Error::Io(_) => Self::Cut,
            _ => Self::Unreached,
        }
    }

    fn of_tls(error: &rustls::Error) -> Self {
        use rustls::{AlertDescription, CertificateError, Error};
        match error {
            Error::InvalidCertificate(CertificateError::UnknownIssuer) => Self::UnknownIssuer,
            Error::InvalidCertificate(CertificateError::Expired) => Self::CertExpired,
            Error::InvalidCertificate(
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
            ) => Self::CertName,
            Error::AlertReceived(
                AlertDescription::CertificateRequired
                | AlertDescription::BadCertificate
                | AlertDescription::UnknownCA
                | AlertDescription::CertificateUnknown
                | AlertDescription::CertificateExpired
                | AlertDescription::AccessDenied,
            ) => Self::ClientCert,
            _ => Self::Tls,
        }
    }

    pub fn headline(self) -> &'static str {
        match self {
            Self::HostNotFound => say!("送り先のホストが見つかりません"),
            Self::TimedOut => say!("時間内に返事がありませんでした"),
            Self::Refused => say!("送り先が接続を受け付けませんでした"),
            Self::Cut => say!("接続が切れました"),
            Self::Unreached => say!("送り先と通信できませんでした"),
            Self::UnknownIssuer => say!("サーバーの証明書の発行元を信頼できません"),
            Self::CertExpired => say!("サーバーの証明書の期限が切れています"),
            Self::CertName => say!("サーバーの証明書が送り先の名前と合いません"),
            Self::ClientCert => say!("サーバーがクライアント証明書を受け付けませんでした"),
            Self::Tls => say!("TLS の接続に失敗しました"),
        }
    }

    pub fn told(self) -> String {
        say!(
            "サーバーに接続できませんでした。{why}。",
            why = self.headline()
        )
    }

    pub fn told_by_phone(self) -> String {
        say!(
            "スマホからサーバーに接続できませんでした。{why}。",
            why = self.headline()
        )
    }
}

pub fn why(error: &ureq::Error) -> &'static str {
    Cause::of(error).headline()
}

pub fn unreached(url: &str, error: &ureq::Error) -> String {
    crate::fault(&Cause::of(error).told(), format!("{url}: {error}"))
}
