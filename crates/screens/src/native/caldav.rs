use super::{Store, Value, Values};
use anyhow::{ensure, Context, Result};
use malakt_caldav::{
    backlog, clickup,
    http::{Discovery, Found},
    notion, redmine,
    service::{self, Kind},
    slack, sync, Input, Outcome,
};
use malakt_core::folders::Home;
use malakt_plugins::{Plugins, Reply, ShelfChange};
use malakt_words::say;
mod intake;
use std::cell::RefCell;
use std::sync::Arc;

pub trait Ties: Send + Sync {
    fn discover(&self, url: &str, user: &str, password: &str) -> Result<Discovery, String>;
    fn secret(&self, account: &str, url: &str) -> Result<String, String>;
    fn keep(&self, account: &str, secret: Option<&str>) -> Result<(), String>;
    fn password(&self, name: &str) -> Result<Option<String>, String>;
    fn keep_password(&self, name: &str, password: Option<&str>) -> Result<(), String>;
    fn skill_homes(&self) -> Vec<Home> {
        Vec::new()
    }
    fn resume_command(&self, _run: &malakt_core::AgentRun) -> Option<String> {
        None
    }
    fn shelf(&self, store: &Store) -> Result<Plugins, String>;
    fn change_shelf(&self, store: &mut Store, change: ShelfChange) -> Result<(), String>;
    fn web(&self, url: &str, accept: &str, max: u64) -> Result<Reply, String> {
        crate::plugins::ask(url, accept, max)
    }
    fn run_plugin(
        &self,
        store: &mut Store,
        hash: &str,
        export: &str,
        input: &Value,
    ) -> Result<String, String>;
}

thread_local! {
    static TIES: RefCell<Option<Arc<dyn Ties>>> = const { RefCell::new(None) };
}

pub fn tie_this_thread(ties: Arc<dyn Ties>) {
    TIES.set(Some(ties));
}

pub fn tied<T>(ties: Arc<dyn Ties>, run: impl FnOnce() -> T) -> T {
    let before = TIES.replace(Some(ties));
    let done = run();
    TIES.set(before);
    done
}

pub fn ties() -> Option<Arc<dyn Ties>> {
    TIES.with_borrow(Clone::clone)
}
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use url::Url;

fn secure(raw: &str) -> Result<Url> {
    let url = Url::parse(raw).context(say!("サーバーの URL を確認してください"))?;
    ensure!(
        url.scheme() == "https"
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        say!("認証情報やクエリを含まない HTTPS URL を入力してください")
    );
    Ok(url)
}

fn target(provider: &str, raw: &str) -> Result<String> {
    Ok(match provider {
        "clickup" => clickup::BASE.to_owned(),
        "notion" => notion::BASE.to_owned(),
        // https://www.fastmail.com/help/articles/1500000278342/
        "fastmail" => "https://caldav.fastmail.com/".to_owned(),
        "slack" => {
            let ids = slack::list_ids(raw)
                .map_err(|_| anyhow::anyhow!(say!("リストの URL を確認してください")))?;
            ensure!(!ids.is_empty(), say!("リストを指定してください"));
            slack::account_url(&ids)
        }
        "redmine" => redmine::account_url(secure(raw)?.as_str()),
        "backlog" => backlog::account_url(secure(raw)?.as_str()),
        "" | "caldav" | "nextcloud" => {
            secure(raw)?;
            ensure!(
                Kind::of(raw) == Kind::CalDav,
                say!("接続するサービスを選択してください")
            );
            raw.to_owned()
        }
        _ => anyhow::bail!(say!("接続先を選んでください")),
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
        say!("接続先を確認してください")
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

#[derive(Serialize, Deserialize)]
struct Place {
    href: String,
    name: String,
    read: bool,
}

#[derive(Serialize, Deserialize)]
struct Account {
    base: String,
    user: String,
    addresses: Vec<String>,
    calendars: Vec<Place>,
}

impl Account {
    fn places(&self) -> Vec<Found> {
        let place = |c: &Place| Found {
            href: c.href.clone(),
            name: c.name.clone(),
            read_only: c.read,
        };
        self.calendars.iter().map(place).collect()
    }
}

struct Login<'a> {
    url: String,
    kind: Kind,
    user: &'a str,
    password: String,
}

impl<'a> Login<'a> {
    fn new(url: String, v: &'a Values) -> Result<Self> {
        let get = |name: &str| v.get(name).map_or("", String::as_str);
        let kind = validate_account(&url)?;
        let (user, mut password) = (get("model").trim(), get("token").to_owned());
        let open = match ties() {
            Some(ties) if password.is_empty() && !get("id").is_empty() => {
                password = ties.secret(get("id"), &url).map_err(anyhow::Error::msg)?;
                kind == Kind::Slack
            }
            ties => ties.is_some() && kind == Kind::Slack,
        };
        ensure!(
            (open || !password.is_empty()) && (kind != Kind::CalDav || !user.is_empty()),
            say!("接続に必要な項目を入力してください")
        );
        Ok(Login {
            url,
            kind,
            user,
            password,
        })
    }

    fn discover(&self) -> Result<Account> {
        let found = match ties() {
            Some(ties) => ties.discover(&self.url, self.user, &self.password),
            None if self.kind == Kind::Slack => {
                slack::discover(&self.url, intake::Web(&self.password))
            }
            None => service::discover(&self.url, self.user, &self.password),
        }
        .map_err(|_| {
            anyhow::anyhow!(say!(
                "一覧を取得できません。接続先と認証情報、読み取り権限を確認してください"
            ))
        })?;
        ensure!(
            validate_account(&found.base)? == self.kind
                && (found.base == self.url
                    || (self.kind == Kind::CalDav
                        && secure(&found.base)?.origin() == secure(&self.url)?.origin())),
            say!("接続先が変更されました")
        );
        let user = match found.user.filter(|user| !user.is_empty()) {
            _ if self.kind == Kind::CalDav => self.user.to_owned(),
            Some(user) => user,
            None => self.kind.name().to_owned(),
        };
        let place = |c: Found| Place {
            href: c.href,
            name: c.name,
            read: c.read_only,
        };
        Ok(Account {
            base: found.base,
            user,
            addresses: found.addresses,
            calendars: found.calendars.into_iter().map(place).collect(),
        })
    }

    fn sync(&self, input: &Input) -> Outcome {
        if self.kind == Kind::Slack {
            sync(&mut slack::connect_with(intake::Web(&self.password)), input)
        } else {
            let mut server = service::connect(&self.url, self.user, &self.password);
            sync(server.as_mut(), input)
        }
    }
}

fn unlocked(s: &Store) -> Result<()> {
    ensure!(
        malakt_core::lock::allows_outside(s, malakt_core::now_ms() / 1000)?,
        say!("ロック中です")
    );
    Ok(())
}

pub fn run(s: &mut Store, command: &str, v: Values) -> Result<Value> {
    let get = |name: &str| v.get(name).map_or("", String::as_str);
    let (mut added, mut message, mut fault) = (String::new(), String::new(), String::new());
    let id = get("id");
    match command {
        "list" => {}
        "import" => message = intake::import(s, &v)?,
        "discover" => {
            let url = target(get("provider"), get("endpoint").trim())?;
            let found = Login::new(url, &v)?.discover()?;
            unlocked(s)?;
            let same =
                |a: &malakt_core::caldav::Account| a.url == found.base && a.username == found.user;
            ensure!(
                !s.caldav_accounts()?.iter().any(same),
                say!("このアカウントは、もう追加しています")
            );
            return Ok(json!({ "found": found }));
        }
        "add" => {
            let found: Account = serde_json::from_str(get("found"))?;
            let chosen: Vec<String> = serde_json::from_str(get("chosen"))?;
            validate_account(&found.base)?;
            unlocked(s)?;
            let (name, places) = (get("name"), found.places());
            let account =
                s.add_caldav_account(&found.base, &found.user, name, &found.addresses, &places)?;
            if let Some(ties) = ties() {
                if let Err(e) = ties.keep(&account.id, Some(get("token"))) {
                    s.remove_caldav_account(&account.id)?;
                    anyhow::bail!(e);
                }
            }
            s.place_caldav_calendars(&account, &chosen)?;
            added = account.id;
        }
        "link" => {
            let account = s.caldav_account(id)?;
            let calendar = s
                .caldav_calendars(id)?
                .into_iter()
                .find(|c| c.id == get("calendar"))
                .context(say!("同期対象が見つかりません"))?;
            match (get("own"), get("workspace")) {
                ("", workspace) => {
                    s.link_caldav_calendar(&calendar.id, super::optional(workspace).as_deref())?
                }
                (own, _) => s.link_caldav_to_own(&account, &calendar, own == "again")?,
            }
        }
        "remove" => {
            s.remove_caldav_account(id)?;
            if let Some(ties) = ties() {
                ties.keep(id, None).map_err(anyhow::Error::msg)?;
            }
        }
        "refresh" | "sync" => {
            let login = Login::new(get("endpoint").trim().to_owned(), &v)?;
            let account = s.caldav_account(id)?;
            ensure!(
                account.url == login.url && account.username == login.user,
                say!("接続先が変わりました。再認証してください")
            );
            if command == "refresh" {
                let found = login.discover()?;
                unlocked(s)?;
                ensure!(
                    found.user == login.user,
                    say!("アカウントが変わりました。新しい接続として追加してください")
                );
                s.refresh_caldav_calendars(id, &found.addresses, &found.places())?;
                if let Some(ties) = ties().filter(|_| !get("token").is_empty()) {
                    ties.keep(id, Some(get("token")))
                        .map_err(anyhow::Error::msg)?;
                }
            } else {
                let input = s.caldav_input(id)?;
                let outcome = login.sync(&input);
                unlocked(s)?;
                let failed = s.apply_caldav(id, &outcome)?.errors.len();
                if failed > 0 {
                    fault = say!(
                        "同期エラーが {n} 件あります。アクセス権限と接続を確認してください",
                        n = failed
                    );
                }
            }
        }
        _ => anyhow::bail!(say!("この操作はできません。アプリを更新してください")),
    }
    let mut accounts = Vec::new();
    let mut linked = HashSet::new();
    for a in s.caldav_accounts()? {
        let calendars=s.caldav_calendars(&a.id)?.into_iter().map(|c| {
            linked.extend(c.workspace_id.clone());
            json!({"id":c.id,"name":c.name,"workspace":c.workspace_id,"read":c.read_only,"synced":c.synced_at})
        }).collect::<Vec<_>>();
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
    let workspaces = s.workspaces()?;
    let mut paths: Vec<_> = malakt_core::view::workspace_paths(&workspaces)
        .into_iter()
        .collect();
    paths.sort_by(|(_, a), (_, b)| a.cmp(b));
    let workspaces: Vec<Value> = paths
        .into_iter()
        .map(|(id, name)| json!({"id":id,"name":name,"taken":linked.contains(id)}))
        .collect();
    Ok(
        json!({"services":services(),"accounts":accounts,"workspaces":workspaces,"message":message,"fault":fault,"added":added}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn values(pairs: &[(&str, &str)]) -> Values {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn found(address: &str, names: &[&str]) -> String {
        let place = |name: &&str| Place {
            href: format!("/{name}/"),
            name: (*name).to_owned(),
            read: false,
        };
        serde_json::to_string(&Account {
            base: address.to_owned(),
            user: "h4n8wq".into(),
            addresses: vec![],
            calendars: names.iter().map(place).collect(),
        })
        .unwrap()
    }

    #[test]
    fn a_connected_account_keeps_its_service_calendars_and_workspace() {
        let mut s = Store::open_in_memory().unwrap();
        let ws = s.create_workspace(None, "v1crpx").unwrap().id;
        for (provider, address, kind) in connected() {
            let new = [
                ("found", found(&address, &["c7ge82"])),
                ("chosen", "[]".into()),
            ];
            let new = new.each_ref().map(|(k, v)| (*k, v.as_str()));
            let made = run(&mut s, "add", values(&new)).unwrap();
            let id = made["added"].as_str().unwrap().to_owned();
            let find = |listed: &Value| {
                listed["accounts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|row| row["id"] == id)
                    .cloned()
            };
            let shown = find(&run(&mut s, "list", Values::new()).unwrap()).unwrap();
            assert_eq!(shown["endpoint"], address, "{provider}");
            assert_eq!(shown["model"], "h4n8wq");
            assert_eq!(shown["service"], kind.name());
            assert_eq!(shown["calendars"][0]["name"], "c7ge82");
            assert_eq!(shown["calendars"][0]["workspace"], Value::Null);
            let calendar = shown["calendars"][0]["id"].as_str().unwrap().to_owned();
            let link = |workspace: &str| {
                values(&[
                    ("id", &id),
                    ("calendar", &calendar),
                    ("workspace", workspace),
                ])
            };
            let linked = run(&mut s, "link", link(&ws)).unwrap();
            assert_eq!(find(&linked).unwrap()["calendars"][0]["workspace"], ws);
            let taken = linked["workspaces"].as_array().unwrap();
            assert!(taken.iter().any(|w| w["id"] == ws && w["taken"] == true));
            let freed = find(&run(&mut s, "link", link("")).unwrap()).unwrap();
            assert_eq!(freed["calendars"][0]["workspace"], Value::Null);
            let left = run(&mut s, "remove", values(&[("id", &id)])).unwrap();
            assert!(find(&left).is_none());
        }
    }

    #[test]
    fn chosen_calendars_get_their_own_workspaces_and_come_back_to_them() {
        let mut s = Store::open_in_memory().unwrap();
        let found = found("https://az5pk3.example/dav/", &["c7ge82", "k3vw9r"]);
        let new = [
            ("found", found.as_str()),
            ("chosen", r#"["/k3vw9r/"]"#),
            ("name", "t8mz4q"),
        ];
        let made = run(&mut s, "add", values(&new)).unwrap();
        let id = made["added"].as_str().unwrap().to_owned();
        let names = |told: &Value| -> Vec<String> {
            let rows = told["workspaces"].as_array().unwrap();
            rows.iter()
                .map(|w| w["name"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(names(&made), ["t8mz4q", "t8mz4q / k3vw9r"]);
        let calendars = made["accounts"][0]["calendars"].clone();
        assert_eq!(calendars[0]["workspace"], Value::Null);
        let own = calendars[1]["workspace"].clone();
        assert_eq!(own, made["workspaces"][1]["id"]);
        let link = |s: &mut Store, at: usize, how: &str| {
            let calendar = calendars[at]["id"].as_str().unwrap();
            let own = [("id", id.as_str()), ("calendar", calendar), ("own", how)];
            run(s, "link", values(&own)).unwrap()
        };
        let both = link(&mut s, 0, "new");
        assert_eq!(
            names(&both),
            ["t8mz4q", "t8mz4q / c7ge82", "t8mz4q / k3vw9r"]
        );
        let calendar = calendars[1]["id"].as_str().unwrap();
        run(
            &mut s,
            "link",
            values(&[("id", &id), ("calendar", calendar)]),
        )
        .unwrap();
        let again = link(&mut s, 1, "again");
        assert_eq!(again["accounts"][0]["calendars"][1]["workspace"], own);
        assert_eq!(names(&again).len(), 3);
        assert_eq!(names(&link(&mut s, 1, "new")).len(), 4);
    }
}
