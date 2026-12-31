use malakt_words::say;
use serde_json::Value;

const QUOTA_CODE: i64 = -32003;

pub(crate) fn kind_of(error: &Value) -> Option<String> {
    if error["code"].as_i64() == Some(QUOTA_CODE) {
        return Some("provider.quota".to_owned());
    }
    error["data"]["errorName"].as_str().map(str::to_owned)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Snag<'a> {
    GoLimit,
    Quota,
    FreeLimit,
    GoAccess,
    RateLimit,
    Internal,
    Transport,
    ContentFilter,
    EmptyReply,
    OutputLimit,
    Unanswered(Option<&'a str>),
    Invalid(&'a str),
    SignedOut,
    NoSuchModel(&'a str),
    Version(&'a str),
    Declined,
    NoReason,
    NotAllowed { what: &'a str, operation: &'a str },
    Silent,
}

impl Snag<'_> {
    pub(crate) fn of_kind(kind: &str) -> Option<Self> {
        Some(match kind {
            "provider.go-limit" => Self::GoLimit,
            "provider.quota" | "provider.budget-limit" | "provider.model-budget-limit" => {
                Self::Quota
            }
            "provider.free-limit" => Self::FreeLimit,
            "provider.go-active" | "provider.go-access" => Self::GoAccess,
            "provider.rate-limit" => Self::RateLimit,
            "provider.internal" => Self::Internal,
            "provider.transport" | "provider.timeout" => Self::Transport,
            "provider.content-filter" => Self::ContentFilter,
            "empty-response" => Self::EmptyReply,
            "output-limit" => Self::OutputLimit,
            _ => return None,
        })
    }

    pub(crate) fn headline(self, name: &str) -> String {
        match self {
            Self::GoLimit => say!(
                "{name} の Go の利用上限に達しました。枠が戻るまで待つか、モデルを選び直してください",
                name
            ),
            Self::Quota => say!(
                "{name} の利用枠を使い切りました。枠が戻るまで待つか、モデルを選び直してください",
                name
            ),
            Self::FreeLimit => say!(
                "{name} の無料の利用枠を使い切りました。時間を置くか、モデルを選び直してください",
                name
            ),
            Self::GoAccess => say!(
                "{name} ではこのモデルを使えません。モデルを選び直してください",
                name
            ),
            Self::RateLimit => say!(
                "{name} の送る回数の制限に当たりました。少し待ってもう一度送ってください",
                name
            ),
            Self::Internal => say!(
                "{name} のモデルのサーバーでエラーが起きました。少し待ってもう一度送ってください",
                name
            ),
            Self::Transport => say!(
                "{name} がモデルのサーバーにつながりませんでした。ネットワークを確かめて、もう一度送ってください",
                name
            ),
            Self::ContentFilter => {
                say!("{name} のモデルが内容を理由に返事を止めました", name)
            }
            Self::EmptyReply => say!(
                "{name} のモデルが空の返事を返しました。もう一度送ってください",
                name
            ),
            Self::OutputLimit => say!(
                "{name} が、答えを書く前に 1 回の長さの上限に達しました",
                name
            ),
            Self::Unanswered(None) => say!("{name} から返事を受け取れませんでした。", name),
            Self::Unanswered(Some(code)) => {
                say!("{name} から返事を受け取れませんでした（{code}）。", name, code)
            }
            Self::Invalid(code) => say!(
                "{name} のモデルが依頼を受け付けませんでした（{code}）。会話を新しくするか、モデルを選び直してください",
                name,
                code
            ),
            Self::SignedOut => crate::provider::signed_out_text(name),
            Self::NoSuchModel(model) => say!(
                "{name} に {model} というモデルがありません。モデルを選び直してください",
                name,
                model
            ),
            Self::Version(version) => say!(
                "{name} の ACP のバージョン {version} には対応していません",
                name,
                version
            ),
            Self::Declined => say!("{name} が返事を断りました", name),
            Self::NoReason => say!(
                "{name} が理由を知らせずに返事を途中でやめました。もう一度送ってください",
                name
            ),
            Self::NotAllowed { what, operation: "" } => say!(
                "{name} は{what}を許可されなかったため、返事を途中でやめました",
                name,
                what
            ),
            Self::NotAllowed { what, operation } => say!(
                "{name} は{what}を許可されなかったため、返事を途中でやめました（{operation}）",
                name,
                what,
                operation
            ),
            Self::Silent => say!(
                "{name} から {minutes} 分たっても返事が届きません。もう一度送ってください",
                name,
                minutes = crate::acp::SILENT_PATIENCE.as_secs() / 60
            ),
        }
    }

    #[cfg(test)]
    pub(crate) fn shows(self, name: &str, error: &str) -> bool {
        crate::brief(error) == self.headline(name)
    }
}

pub(crate) fn headline(name: &str, error: &Value) -> String {
    let kind = kind_of(error).unwrap_or_default();
    if let Some(known) = known(name, &kind) {
        return known;
    }
    let code = [
        &error["data"]["status"],
        &error["data"]["errorName"],
        &error["code"],
    ]
    .into_iter()
    .find_map(|code| match code {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    });
    match code.as_deref() {
        Some(code) if kind == "provider.invalid-request" => Snag::Invalid(code),
        code => Snag::Unanswered(code),
    }
    .headline(name)
}

pub(crate) fn known(name: &str, kind: &str) -> Option<String> {
    Snag::of_kind(kind).map(|snag| snag.headline(name))
}

pub(crate) fn retrying(kind: &str) -> &'static str {
    match kind {
        "provider.rate-limit" => say!("再試行中: 送る回数の制限"),
        "provider.internal" => say!("再試行中: モデルのサーバーのエラー"),
        "provider.transport" | "provider.timeout" => say!("再試行中: 接続の失敗"),
        _ => say!("再試行中"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_stopped_for_its_content_says_so() {
        assert_eq!(
            Snag::of_kind("provider.content-filter"),
            Some(Snag::ContentFilter)
        );
        let told = known("q7xk2mvp", "provider.content-filter").unwrap();
        assert!(Snag::ContentFilter.shows("q7xk2mvp", &told), "{told}");
    }

    #[test]
    fn a_retry_says_what_it_is_waiting_out() {
        assert_eq!(
            retrying("provider.rate-limit"),
            say!("再試行中: 送る回数の制限")
        );
    }
}
