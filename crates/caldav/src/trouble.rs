use malakt_words::say;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    ReadOnly,
    Auth,
    Denied,
    Missing,
    Busy,
    Server,
    Conflict,
    Unreadable,
    Save,
    Failed,
}

impl Reason {
    pub fn of_status(status: u16) -> Self {
        match status {
            200..=299 => Reason::Unreadable,
            401 => Reason::Auth,
            403 => Reason::Denied,
            404 | 410 => Reason::Missing,
            412 => Reason::Conflict,
            429 => Reason::Busy,
            500..=599 => Reason::Server,
            _ => Reason::Failed,
        }
    }

    pub fn label(self) -> String {
        match self {
            Reason::ReadOnly => say!("書き込み不可").to_owned(),
            Reason::Auth => say!("認証エラー").to_owned(),
            Reason::Denied => say!("権限なし").to_owned(),
            Reason::Missing => say!("サーバーにない").to_owned(),
            Reason::Busy => say!("接続の回数制限").to_owned(),
            Reason::Server => say!("サーバーの障害").to_owned(),
            Reason::Conflict => say!("変更の競合").to_owned(),
            Reason::Unreadable => say!("読み取りエラー").to_owned(),
            Reason::Save => say!("保存エラー").to_owned(),
            Reason::Failed => say!("失敗"; "reason").to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub target: String,
    pub reason: Reason,
    pub text: String,
}

impl Trouble {
    pub fn new(target: impl Into<String>, reason: Reason, text: impl Into<String>) -> Self {
        Self {
            target: target.into(),
            reason,
            text: text.into(),
        }
    }
}

impl std::ops::Deref for Trouble {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl PartialEq<&str> for Trouble {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_tells_why_the_server_refused() {
        let cases = [
            (207, Reason::Unreadable),
            (299, Reason::Unreadable),
            (300, Reason::Failed),
            (401, Reason::Auth),
            (403, Reason::Denied),
            (404, Reason::Missing),
            (410, Reason::Missing),
            (412, Reason::Conflict),
            (429, Reason::Busy),
            (499, Reason::Failed),
            (500, Reason::Server),
            (599, Reason::Server),
            (600, Reason::Failed),
        ];
        for (status, reason) in cases {
            assert_eq!(Reason::of_status(status), reason, "{status}");
        }
    }
}
