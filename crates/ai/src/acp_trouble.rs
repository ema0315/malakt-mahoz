use malakt_words::say;
use serde_json::Value;

const QUOTA_CODE: i64 = -32003;

pub(crate) fn kind_of(error: &Value) -> Option<String> {
    if error["code"].as_i64() == Some(QUOTA_CODE) {
        return Some("provider.quota".to_owned());
    }
    error["data"]["errorName"].as_str().map(str::to_owned)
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
    match code {
        None => say!("{name} から返事を受け取れませんでした。", name),
        Some(code) if kind == "provider.invalid-request" => say!(
            "{name} のモデルが依頼を受け付けませんでした（{code}）。会話を新しくするか、モデルを選び直してください",
            name,
            code
        ),
        Some(code) => say!("{name} から返事を受け取れませんでした（{code}）。", name, code),
    }
}

pub(crate) fn known(name: &str, kind: &str) -> Option<String> {
    Some(match kind {
        "provider.go-limit" => say!(
            "{name} の Go の利用上限に達しました。枠が戻るまで待つか、モデルを選び直してください",
            name
        ),
        "provider.quota" | "provider.budget-limit" | "provider.model-budget-limit" => say!(
            "{name} の利用枠を使い切りました。枠が戻るまで待つか、モデルを選び直してください",
            name
        ),
        "provider.free-limit" => say!(
            "{name} の無料の利用枠を使い切りました。時間を置くか、モデルを選び直してください",
            name
        ),
        "provider.go-active" | "provider.go-access" => say!(
            "{name} ではこのモデルを使えません。モデルを選び直してください",
            name
        ),
        "provider.rate-limit" => say!(
            "{name} の送る回数の制限に当たりました。少し待ってもう一度送ってください",
            name
        ),
        "provider.internal" => say!(
            "{name} のモデルのサーバーでエラーが起きました。少し待ってもう一度送ってください",
            name
        ),
        "provider.transport" | "provider.timeout" => say!(
            "{name} がモデルのサーバーにつながりませんでした。ネットワークを確かめて、もう一度送ってください",
            name
        ),
        "provider.content-filter" => {
            say!("{name} のモデルが内容を理由に返事を止めました", name)
        }
        "empty-response" => say!(
            "{name} のモデルが空の返事を返しました。もう一度送ってください",
            name
        ),
        "output-limit" => say!(
            "{name} が、答えを書く前に 1 回の長さの上限に達しました",
            name
        ),
        _ => return None,
    })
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
            known("q7xk2mvp", "provider.content-filter").as_deref(),
            Some("q7xk2mvp のモデルが内容を理由に返事を止めました")
        );
    }
}
