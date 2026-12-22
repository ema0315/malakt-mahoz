use super::{Store, Value, Values};
use anyhow::{ensure, Context, Result};
use malakt_caldav::{
    backlog, clickup, notion, redmine,
    service::{self, Kind},
    slack, sync,
};
mod intake;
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

fn target(provider: &str, raw: &str) -> Result<String> {
    Ok(match provider {
        "clickup" => clickup::BASE.to_owned(),
        "notion" => notion::BASE.to_owned(),
        "fastmail" => "https://caldav.fastmail.com/".to_owned(),
        "slack" => {
            let ids = slack::list_ids(raw)
                .map_err(|_| anyhow::anyhow!("リストの URL を確認してください"))?;
            ensure!(!ids.is_empty(), "リストを指定してください");
            slack::account_url(&ids)
        }
        "redmine" => redmine::account_url(secure(raw)?.as_str()),
        "backlog" => backlog::account_url(secure(raw)?.as_str()),
        "" | "caldav" | "nextcloud" => {
            secure(raw)?;
            ensure!(
                Kind::of(raw) == Kind::CalDav,
                "接続するサービスを選択してください"
            );
            raw.to_owned()
        }
        _ => anyhow::bail!("接続先を選んでください"),
    })
}

fn validate_account(url: &str) -> Result<Kind> {
    let kind = Kind::of(url);
    let original = match kind {
        Kind::Backlog => url.trim_start_matches(backlog::PREFIX),
        Kind::Redmine => url.trim_start_matches(redmine::PREFIX),
        Kind::Slack => url
            .strip_prefix(slack::BASE)
            .and_then(|s| s.strip_prefix("?lists="))
            .unwrap_or_default(),
        _ => url,
    };
    ensure!(
        target(kind.tag(), original)? == url,
        "接続先を確認してください"
    );
    Ok(kind)
}

fn services() -> Value {
    let mut choices = vec![
        json!({"id":"caldav","name":"CalDAV"}),
        json!({"id":"fastmail","name":"Fastmail"}),
        json!({"id":"nextcloud","name":"Nextcloud"}),
    ];
    choices.extend(
        Kind::SERVICES
            .into_iter()
            .map(|k| json!({"id":k.tag(),"name":k.name()})),
    );
    json!(choices)
}

pub(super) fn run(s: &mut Store, command: &str, v: Values) -> Result<Value> {
    let get = |name: &str| v.get(name).map_or("", String::as_str);
    let mut added = String::new();
    let mut message = String::new();
    let id = get("id");
    match command {
        "list" => {}
        "import" => message = intake::import(s, &v)?,
        "link" => {
            let calendar = get("calendar");
            ensure!(
                s.caldav_calendars(id)?.iter().any(|c| c.id == calendar),
                "同期対象が見つかりません"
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
            let endpoint = get("endpoint").trim();
            let target = if command == "add" {
                target(get("provider"), endpoint)?
            } else {
                endpoint.to_owned()
            };
            let raw = target.as_str();
            let kind = validate_account(raw)?;
            let user = get("model").trim();
            let password = get("token");
            ensure!(
                !password.is_empty() && (kind != Kind::CalDav || !user.is_empty()),
                "接続に必要な項目を入力してください"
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
                let outcome = if kind == Kind::Slack {
                    sync(&mut slack::connect_with(intake::Web(password)), &input)
                } else {
                    sync(service::connect(raw, user, password).as_mut(), &input)
                };
                ensure!(
                    malakt_core::lock::allows_outside(s, malakt_core::now_ms() / 1000)?,
                    "ロック中です"
                );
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
                let found = if kind == Kind::Slack {
                    slack::discover(raw, intake::Web(password))
                } else {
                    service::discover(raw, user, password)
                }
                .map_err(|_| {
                    anyhow::anyhow!(
                        "一覧を取得できません。接続先と認証情報、読み取り権限を確認してください"
                    )
                })?;
                ensure!(
                    malakt_core::lock::allows_outside(s, malakt_core::now_ms() / 1000)?,
                    "ロック中です"
                );
                ensure!(
                    validate_account(&found.base)? == kind
                        && (found.base == raw
                            || (kind == Kind::CalDav
                                && secure(&found.base)?.origin() == secure(raw)?.origin())),
                    "接続先が変更されました"
                );
                let user = if kind == Kind::CalDav {
                    user
                } else {
                    found
                        .user
                        .as_deref()
                        .filter(|u| !u.is_empty())
                        .unwrap_or(kind.name())
                };
                if command != "add" {
                    ensure!(
                        user == get("model").trim(),
                        "アカウントが変わりました。新しい接続として追加してください"
                    );
                }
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
                    message = "一覧を更新しました".into();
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
        let kind = Kind::of(&a.url);
        let server = match kind {
            Kind::Redmine => a.url.trim_start_matches(redmine::PREFIX),
            Kind::Backlog => a.url.trim_start_matches(backlog::PREFIX),
            Kind::Slack => slack::BASE,
            _ => &a.url,
        };
        let binding = if kind == Kind::CalDav {
            a.username.clone()
        } else {
            json!([a.url, a.username]).to_string()
        };
        accounts.push(json!({"id":a.id,"name":a.label(),"endpoint":a.url,"model":a.username,"calendars":calendars,"binding":binding,"server":server,"service":kind.name()}));
    }
    let workspaces = s
        .workspaces()?
        .into_iter()
        .map(|w| json!({"id":w.id,"name":w.name}))
        .collect::<Vec<_>>();
    Ok(
        json!({"services":services(),"accounts":accounts,"workspaces":workspaces,"message":message,"added":added}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_caldav::http::Found;

    fn connected() -> Vec<(&'static str, String, Kind)> {
        [
            ("caldav", "https://az5pk3.example/dav/", Kind::CalDav),
            ("nextcloud", "https://sq47g6.example/dav/", Kind::CalDav),
            ("fastmail", "", Kind::CalDav),
            ("notion", "", Kind::Notion),
            ("clickup", "", Kind::ClickUp),
            ("redmine", "https://v3mj8s.example/", Kind::Redmine),
            ("backlog", "https://ax45j6.example/", Kind::Backlog),
            ("slack", "F7K2QX9MB", Kind::Slack),
        ]
        .into_iter()
        .map(|(provider, typed, kind)| (provider, target(provider, typed).unwrap(), kind))
        .collect()
    }

    #[test]
    fn every_service_in_the_list_connects_to_its_own_address() {
        let list = services();
        let offered: Vec<_> = list
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect();
        let connected = connected();
        assert_eq!(offered.len(), connected.len());
        for (provider, address, kind) in connected {
            assert!(offered.iter().any(|id| id == provider), "{provider}");
            assert_eq!(validate_account(&address).unwrap(), kind, "{provider}");
        }
    }

    #[test]
    fn a_connected_account_keeps_its_service_calendars_and_workspace() {
        let mut s = Store::open_in_memory().unwrap();
        let ws = s.create_workspace(None, "v1crpx").unwrap().id;
        for (provider, address, kind) in connected() {
            let found = Found {
                href: format!("/{provider}/"),
                name: "c7ge82".into(),
                read_only: false,
            };
            let account = s
                .add_caldav_account(&address, "h4n8wq", "", &[], &[found])
                .unwrap();
            let find = |listed: &Value| {
                listed["accounts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|row| row["id"] == account.id)
                    .cloned()
            };
            let shown = find(&run(&mut s, "list", Values::new()).unwrap()).unwrap();
            assert_eq!(shown["endpoint"], address);
            assert_eq!(shown["model"], "h4n8wq");
            assert_eq!(shown["service"], kind.name());
            assert_eq!(shown["calendars"][0]["name"], "c7ge82");
            assert_eq!(shown["calendars"][0]["workspace"], Value::Null);
            let calendar = shown["calendars"][0]["id"].as_str().unwrap().to_owned();
            let link = |workspace: &str| {
                Values::from([
                    ("id".into(), account.id.clone()),
                    ("calendar".into(), calendar.clone()),
                    ("workspace".into(), workspace.to_owned()),
                ])
            };
            let linked = find(&run(&mut s, "link", link(&ws)).unwrap()).unwrap();
            assert_eq!(linked["calendars"][0]["workspace"], ws);
            let freed = find(&run(&mut s, "link", link("")).unwrap()).unwrap();
            assert_eq!(freed["calendars"][0]["workspace"], Value::Null);
            let left = run(
                &mut s,
                "remove",
                Values::from([("id".into(), account.id.clone())]),
            )
            .unwrap();
            assert!(find(&left).is_none());
        }
    }
}
