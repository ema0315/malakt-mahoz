use super::{Store, Value, Values};
use anyhow::{ensure, Context, Result};
use malakt_caldav::{http::Http, sync};
use serde_json::json;
use url::Url;

fn secure(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).context("サーバーの URL を確認してください")?;
    ensure!(
        url.scheme() == "https"
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "認証情報やクエリを含まない HTTPS URL を入力してください"
    );
    Ok(url)
}

pub(super) fn run(s: &mut Store, command: &str, v: Values) -> Result<Value> {
    let get = |name: &str| v.get(name).map_or("", String::as_str);
    let mut added = String::new();
    let mut message = String::new();
    let id = get("id");
    match command {
        "list" => {}
        "link" => {
            let calendar = get("calendar");
            ensure!(
                s.caldav_calendars(id)?.iter().any(|c| c.id == calendar),
                "カレンダーが見つかりません"
            );
            let ws = get("workspace");
            s.link_caldav_calendar(calendar, (!ws.is_empty()).then_some(ws))?;
            message = "接続先を変更しました。同期を実行してください".into();
        }
        "remove" => {
            s.remove_caldav_account(id)?;
            message = "アカウントを解除しました".into();
        }
        "add" | "refresh" | "sync" => {
            let raw = get("endpoint").trim();
            let user = get("model").trim();
            let password = get("token");
            let url = secure(raw)?;
            ensure!(
                !user.is_empty() && !password.is_empty(),
                "ユーザー名とパスワードを入力してください"
            );
            if command != "add" {
                let account = s.caldav_account(id)?;
                ensure!(
                    account.url == raw && account.username == user,
                    "接続先が変わりました。再認証してください"
                );
            }
            if command == "sync" {
                ensure!(
                    s.caldav_calendars(id)?
                        .iter()
                        .any(|c| c.workspace_id.is_some()),
                    "先にワークスペースを選んでください"
                );
                let input = s.caldav_input(id)?;
                let outcome = sync(&mut Http::new(raw, user, password), &input);
                let applied = s.apply_caldav(id, &outcome)?;
                message = if !applied.errors.is_empty() {
                    format!(
                        "同期エラーが {} 件あります。アクセス権限と接続を確認してください",
                        applied.errors.len()
                    )
                } else if applied.changed {
                    "変更を反映しました".into()
                } else {
                    "同期しました".into()
                };
            } else {
                let found = Http::discover(raw, user, password).map_err(|_| {
                    anyhow::anyhow!(
                        "カレンダーを取得できません。接続先と認証情報を確認してください"
                    )
                })?;
                ensure!(
                    secure(&found.base)?.origin() == url.origin(),
                    "接続先が変更されました"
                );
                if command == "add" {
                    added = s
                        .add_caldav_account(
                            &found.base,
                            user,
                            get("name"),
                            &found.addresses,
                            &found.calendars,
                        )?
                        .id;
                    message = "同期するワークスペースを選んでください".into();
                } else {
                    s.refresh_caldav_calendars(id, &found.addresses, &found.calendars)?;
                    message = "カレンダーを更新しました".into();
                }
            }
        }
        _ => anyhow::bail!("不明な操作です"),
    }
    let mut accounts = Vec::new();
    for a in s.caldav_accounts()? {
        let calendars=s.caldav_calendars(&a.id)?.into_iter().map(|c|
            json!({"id":c.id,"name":c.name,"workspace":c.workspace_id,"read":c.read_only,"synced":c.synced_at})
        ).collect::<Vec<_>>();
        accounts.push(json!({"id":a.id,"name":a.label(),"endpoint":a.url,"model":a.username,"calendars":calendars}));
    }
    let workspaces = s
        .workspaces()?
        .into_iter()
        .map(|w| json!({"id":w.id,"name":w.name}))
        .collect::<Vec<_>>();
    Ok(json!({"accounts":accounts,"workspaces":workspaces,"message":message,"added":added}))
}
