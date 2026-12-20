use super::{option, Values};
use anyhow::{ensure, Context, Result};
use malakt_core::{lock, new_id, now_ms, Store};
use serde_json::{json, Value};
use std::time::Duration;

const INDEX: &str = "ai.chats";

fn index(s: &Store) -> Result<Value> {
    let Some(value) = s.setting(INDEX)? else {
        return Ok(json!({"current":null,"chats":[]}));
    };
    let data: Value = serde_json::from_str(&value)?;
    ensure!(data["chats"].is_array(), "会話一覧を開けません");
    Ok(data)
}

pub(super) fn list(s: &Store) -> Result<Vec<Value>> {
    Ok(index(s)?["chats"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["mobile"] == true)
        .map(|c| json!({"id":c["id"],"bot":c["bot"],"title":c["title"],"preview":c["preview"]}))
        .collect())
}

fn key(id: &str) -> String {
    format!("ai.chat.{id}")
}

fn history(s: &Store, id: &str, bot: &str) -> Result<Vec<Value>> {
    ensure!(
        id.len() == 26 && id.bytes().all(|b| b.is_ascii_alphanumeric()),
        "会話を開けません"
    );
    let Some(text) = s.setting(&key(id))? else {
        return Ok(Vec::new());
    };
    let data: Value = serde_json::from_str(&text)?;
    ensure!(
        data["id"] == id && data["bot"] == bot && data["mobile"] == true,
        "会話を開けません"
    );
    let items = data["items"].as_array().context("会話を開けません")?;
    ensure!(
        items
            .iter()
            .all(|i| matches!(i["k"].as_str(), Some("user" | "assistant")) && i["t"].is_string()),
        "テキスト以外の会話を含みます"
    );
    Ok(items.clone())
}

pub(super) fn open(s: &Store, bot: &str, id: Option<String>) -> Result<Value> {
    let id = id.unwrap_or_else(new_id);
    let actor = s.ai_bot(bot)?;
    let items = history(s, &id, bot)?;
    let notes = items
        .iter()
        .map(|i| {
            let name = if i["k"] == "user" {
                "自分"
            } else {
                &actor.name
            };
            format!("{}\n{}", name, i["t"].as_str().unwrap_or_default())
        })
        .collect::<Vec<_>>();
    let mut fields = Vec::new();
    for (key, label, input) in [
        ("endpoint", "Chat Completions の HTTPS URL", "text"),
        ("model", "モデル", "text"),
        ("token", "API キー（保存しません）", "secret"),
        ("include", "この bot の指示も送る", "toggle"),
        ("message", "メッセージ", "area"),
    ] {
        let mut field = option(key, label);
        field["input"] = json!(input);
        fields.push(field);
    }
    Ok(
        json!({"kind":"chat","id":id,"bot":bot,"title":actor.name,"instructions":actor.instructions,
        "history":items,"notes":notes,"files":[],"fields":fields,
        "values":{"endpoint":"","model":"","token":"","include":"false","message":""}}),
    )
}

fn complete(v: &Values, payload: &Value) -> Result<String> {
    let url = v["endpoint"].trim();
    let uri = url
        .parse::<ureq::http::Uri>()
        .context("HTTPS の URL を確認してください")?;
    ensure!(
        uri.scheme_str() == Some("https")
            && uri.authority().is_some_and(|a| !a.as_str().contains('@'))
            && uri.query().is_none(),
        "認証情報を含まない HTTPS の URL を入力してください"
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into();
    let mut request = agent.post(url);
    if !v["token"].trim().is_empty() {
        request = request.header("Authorization", format!("Bearer {}", v["token"].trim()));
    }
    let mut response = request.send_json(payload).map_err(|_| {
        anyhow::anyhow!("API への送信に失敗しました。接続先と認証を確認してください")
    })?;
    ensure!(response.status().is_success(), "API への送信に失敗しました");
    let reply: Value = response
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_json()
        .context("応答を読み取れません")?;
    Ok(reply["choices"][0]["message"]["content"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .context("テキストの応答がありません")?
        .into())
}

pub(super) fn ask(s: &mut Store, original: Value, v: Values) -> Result<Value> {
    respond(s, original, v, complete)
}

fn respond(
    s: &mut Store,
    original: Value,
    v: Values,
    send: impl FnOnce(&Values, &Value) -> Result<String>,
) -> Result<Value> {
    let id = original["id"].as_str().context("会話を開けません")?;
    let bot = original["bot"].as_str().context("bot を選択してください")?;
    ensure!(
        ["model", "endpoint", "message", "include", "token"]
            .iter()
            .all(|k| v.contains_key(*k)),
        "入力を確認してください"
    );
    ensure!(
        !v["model"].trim().is_empty() && !v["message"].trim().is_empty(),
        "モデルとメッセージを入力してください"
    );
    let before = history(s, id, bot)?;
    let actor = s.ai_bot(bot)?;
    ensure!(
        original["history"] == json!(before) && original["instructions"] == actor.instructions,
        "内容が変わりました。開き直してください"
    );
    let mut messages = Vec::new();
    if v["include"] == "true" && !actor.instructions.is_empty() {
        messages.push(json!({"role":"system","content":actor.instructions}));
    }
    messages.extend(
        before
            .iter()
            .map(|m| json!({"role":m["k"],"content":m["t"]})),
    );
    messages.push(json!({"role":"user","content":v["message"]}));
    let start = now_ms();
    let reply = send(&v, &json!({"model":v["model"].trim(),"messages":messages}))?;
    let end = now_ms();
    let mut items = before.clone();
    items.push(json!({"k":"user","t":v["message"],"at":start}));
    items.push(json!({"k":"assistant","t":reply,"at":end}));
    let title = items[0]["t"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .take(48)
        .collect::<String>();
    let preview = reply.chars().take(120).collect::<String>();
    let chat = json!({"id":id,"bot":bot,"items":items,"turns":items,"mobile":true});
    lock::write_while_unlocked(s, |s| {
        let invalid =
            || malakt_core::Error::Invalid("会話が更新されました。開き直してください".into());
        if history(s, id, bot).map_err(|_| invalid())? != before {
            return Err(invalid());
        }
        let mut all = index(s).map_err(|_| invalid())?;
        let chats = all["chats"].as_array_mut().ok_or_else(invalid)?;
        chats.retain(|entry| entry["id"] != id);
        chats.insert(0,json!({"id":id,"bot":bot,"title":title,"preview":preview,"updated":end,"mobile":true,"task":null,"comment":null}));
        all["current"] = json!(id);
        s.set_setting(&key(id), Some(&chat.to_string()))?;
        s.set_setting(INDEX, Some(&all.to_string()))
    })?;
    open(s, bot, Some(id.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversation_uses_the_shown_turns_and_keeps_credentials_and_memory_out_of_storage_and_messages(
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("6bcqfr");
        let mut s = Store::open(&path).unwrap();
        let bot = s.create_ai_bot("t7mshx", "8tmvj5").unwrap();
        let other = s.create_ai_bot("jw3zq5", "w5g46m").unwrap();
        s.update_ai_bot(
            &bot.id,
            &malakt_core::bots::BotPatch {
                memory: Some("8rwhz6".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let form = open(&s, &bot.id, None).unwrap();
        let mut values: Values = serde_json::from_value(form["values"].clone()).unwrap();
        values.insert("token".into(), "c734yd".into());
        values.insert("model".into(), "5vbk92".into());
        values.insert("message".into(), "gs8fy6".into());
        let sent = respond(&mut s, form, values.clone(), |_, body| {
            assert_eq!(
                body["messages"],
                json!([{"role":"user","content":"gs8fy6"}])
            );
            Ok("h4dn32".into())
        })
        .unwrap();
        values.insert("include".into(), "true".into());
        let sent = respond(&mut s, sent, values, |_, body| {
            assert_eq!(body["messages"][0]["content"], "8tmvj5");
            assert_eq!(body["messages"][2]["content"], "h4dn32");
            assert!(!body.to_string().contains("8rwhz6"));
            Ok("4wu2m9".into())
        })
        .unwrap();
        drop(s);
        let s = Store::open(path).unwrap();
        let rows = list(&s).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["bot"], bot.id);
        let id = sent["id"].as_str().unwrap();
        assert_eq!(open(&s, &bot.id, Some(id.into())).unwrap(), sent);
        assert_eq!(open(&s, &other.id, None).unwrap()["notes"], json!([]));
        assert!(!s.setting(&key(id)).unwrap().unwrap().contains("c734yd"));
        assert!(!s.setting(INDEX).unwrap().unwrap().contains("c734yd"));
    }
}
