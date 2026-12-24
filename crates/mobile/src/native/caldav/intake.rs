use super::{Store, Values};
use anyhow::{ensure, Context, Result};
use malakt_caldav::slack::{Cli, BASE};
use malakt_core::{
    intake::{self, Batch, FileOptions, Source},
    lock, now_ms,
};
use serde_json::{json, Value};
use std::time::Duration;

pub(super) struct Web<'a>(pub(super) &'a str);

fn body(args: &[(&str, String)]) -> Result<Value> {
    let mut data = json!({});
    for (k, v) in args {
        data[*k] = match *k {
            "cells" | "initial_fields" | "limit" | "include_list_metadata" => {
                serde_json::from_str(v)?
            }
            _ => json!(v),
        };
    }
    Ok(data)
}

impl Cli for Web<'_> {
    fn call(&mut self, method: &str, args: &[(&str, String)]) -> Result<String, String> {
        let url = format!("{BASE}{method}");
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .tls_config(
                ureq::tls::TlsConfig::builder()
                    .root_certs(malakt_caldav::server_roots())
                    .build(),
            )
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .into();
        let access = format!("Bearer {}", self.0);
        let mut response = match method {
            "auth.test"
            | "slackLists.items.create"
            | "slackLists.items.update"
            | "slackLists.items.delete" => {
                let data = body(args).map_err(|_| "入力内容を確認してください")?;
                agent
                    .post(&url)
                    .header("Authorization", access)
                    .send_json(data)
            }
            "reminders.list" | "users.info" | "slackLists.items.list" | "slackLists.items.info" => {
                let mut request = agent.get(&url).header("Authorization", access);
                for (k, v) in args {
                    request = request.query(*k, v);
                }
                request.call()
            }
            _ => return Err("この操作は利用できません".into()),
        }
        .map_err(|_| "接続とトークンの権限を確認してください")?;
        if !response.status().is_success() {
            return Err("接続先を確認してください".into());
        }
        response
            .body_mut()
            .with_config()
            .limit(12 * 1024 * 1024)
            .read_to_string()
            .map_err(|_| "応答を取得できません".into())
    }
}

fn online(client: &mut impl Cli, source: Source, raw: &str) -> Result<Batch> {
    use intake::slack;
    let mut read = |method: &str, args: &[(&str, String)]| -> Result<Value> {
        let out = client.call(method, args).map_err(anyhow::Error::msg)?;
        Ok(slack::json_of(&out)?)
    };
    if source == Source::SlackReminder {
        return Ok(slack::reminders(&read("reminders.list", &[])?));
    }
    let (id, host) = slack::list_target(raw).context("リストの URL を確認してください")?;
    let mut items = Vec::new();
    let mut all = None;
    let mut cursor = String::new();
    for _ in 0..20 {
        let mut args = vec![
            ("list_id", id.clone()),
            ("limit", "1000".into()),
            ("include_list_metadata", "true".into()),
        ];
        if !cursor.is_empty() {
            args.push(("cursor", cursor))
        }
        let value = read("slackLists.items.list", &args)?;
        items.extend(
            value["items"]
                .as_array()
                .context("リストを取得できません")?
                .iter()
                .cloned(),
        );
        cursor = value
            .pointer("/response_metadata/next_cursor")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        all.get_or_insert(value);
        if cursor.is_empty() {
            break;
        }
    }
    ensure!(
        cursor.is_empty(),
        "項目が多すぎます。リストを分割してください"
    );
    let mut all = all.context("リストを取得できません")?;
    all["items"] = Value::Array(items);
    let mut names = std::collections::HashMap::new();
    for user in slack::list_users(&all) {
        let person = read("users.info", &[("user", user.clone())])?;
        names.insert(
            user,
            slack::user_name(&person).context("担当者の名前を読み取れません")?,
        );
    }
    let url = host.map(|h| {
        let team = raw
            .split("/lists/")
            .nth(1)
            .and_then(|x| x.split('/').next())
            .unwrap_or_default();
        format!("https://{h}/lists/{team}/{id}")
    });
    Ok(slack::list_items(&all, &names, url.as_deref()))
}

pub(super) fn import(s: &mut Store, v: &Values) -> Result<String> {
    let get = |name: &str| v.get(name).map_or("", String::as_str);
    let source = Source::parse(get("provider")).context("取り込み元を選んでください")?;
    let raw = get("endpoint").trim();
    let batch = if source.from_file() {
        let base_url = (source.needs_base_url() && !raw.is_empty()).then(|| raw.to_owned());
        intake::read_file(
            get("path"),
            &FileOptions {
                source: Some(source),
                base_url,
            },
        )?
    } else {
        let token = get("token").trim();
        if super::ties().is_some() && token.is_empty() {
            online(&mut malakt_caldav::slack::cli(), source, raw)?
        } else {
            ensure!(!token.is_empty(), "トークンを入力してください");
            online(&mut Web(token), source, raw)?
        }
    };
    ensure!(lock::allows_outside(s, now_ms() / 1000)?, "ロック中です");
    let ws = get("workspace");
    let id = if ws.is_empty() {
        s.create_workspace(None, source.label())?.id
    } else {
        ws.to_owned()
    };
    match s.import_batch(Some(&id), &batch) {
        Ok(report) => Ok(report.summary(source)),
        Err(e) => {
            if ws.is_empty() {
                s.delete_workspace(&id)?;
            }
            Err(e.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn outgoing_cells_use_json_without_treating_ids_as_numbers() {
        let data = body(&[("cells", "[]".into()), ("list_id", "75103".into())]).unwrap();
        assert_eq!(data, json!({"cells":[],"list_id":"75103"}));
        assert!(body(&[("initial_fields", "fg6x9u".into())]).is_err());
    }
}
