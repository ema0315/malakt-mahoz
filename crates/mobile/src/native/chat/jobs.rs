use super::agent::Place;
use super::hands::{Letter, Reach};
use super::line::Web;
use super::{
    alone, answer, complete, effort, open, peers, usage, work, Result, Store, Values, HOOKED,
    UNWATCHED,
};
use crate::gh;
use crate::native::runs;
use anyhow::{anyhow, bail, ensure, Context};
use malakt_ai::{
    advice,
    check::{self, Desk, Missed},
    link::github::parse_link,
    pr,
    provider::{Effort, Endpoint},
    upkeep,
    usage::Tokens,
    watch::{self, Snapshot},
    watched::{self, Round, Watched},
};
use malakt_core::advice::Trigger;
use malakt_core::routine::{head_args, parse_head, Looked};
use malakt_core::{
    chats, lock, now_ms,
    pulse::{check_in_message, check_in_notice, Pulse, CHECK_IN_TITLE, REPEAT_PLACE},
    routine::Next,
    timing::{PrJob, PrTimes},
    view,
};
use malakt_screens::native::{jobs, release};
use malakt_update::{Error, Running, Source};
use malakt_words::{mark, say, tell};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

fn github(path: &str) -> Result<Value> {
    let request = crate::web()
        // https://docs.github.com/en/rest/using-the-rest-api/getting-started-with-the-rest-api
        .get(format!("https://api.github.com/{path}"))
        .config()
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .header("User-Agent", "Malakt-Mobile")
        .header("Accept", "application/vnd.github+json");
    let mut response = request.call().map_err(|_| {
        anyhow::anyhow!(say!(
            "GitHub に接続できません。ネットワーク、権限と利用上限を確認してください"
        ))
    })?;
    ensure!(
        response.status().is_success(),
        say!("接続先を確認できません")
    );
    Ok(response
        .body_mut()
        .with_config()
        .limit(2_000_000)
        .read_json()?)
}

pub(super) fn public(url: &str, accept: &str) -> Result<String, String> {
    let request = crate::web()
        .get(url)
        .config()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .header("User-Agent", "Malakt-Mobile")
        .header("Accept", accept);
    let mut response = request.call().map_err(|why| why.to_string())?;
    let body = response.body_mut().with_config().limit(2_000_000);
    body.read_to_string().map_err(|why| why.to_string())
}

fn progress(s: &Store, link: &Watched, v: &Values) -> Result<Snapshot, String> {
    match link {
        Watched::GitHub(link) => {
            let mut outputs = Vec::new();
            for args in watch::questions(link) {
                let told = gh::run(s, &args, "", v).map_err(|why| why.to_string())?;
                if told.code != 0 {
                    return Err(malakt_ai::fault(say!("gh が失敗しました。"), told.output));
                }
                outputs.push(told.output);
            }
            watch::read(link, &outputs)
        }
        Watched::Forge(link) => {
            let urls = link.watch_requests();
            if urls.is_empty() {
                return Err(say!(
                    "{service} は API を直接読めません",
                    service = link.service.name()
                ));
            }
            let bodies: Result<Vec<_>, _> = urls
                .iter()
                .map(|url| public(url, "application/json"))
                .collect();
            link.watch_snapshot(&bodies?)
        }
    }
}

struct Checked<'a, R, M, A> {
    s: &'a mut Store,
    v: &'a Values,
    read: R,
    me: M,
    ask: A,
    changed: bool,
}

impl<R, M, A> Desk for Checked<'_, R, M, A>
where
    R: Fn(&Store, &Watched) -> Result<Snapshot, String>,
    M: Fn(&Store) -> Option<String>,
    A: FnMut(&mut Store, &Values, String) -> Result<Value>,
{
    async fn store<T>(
        &mut self,
        work: impl FnOnce(&mut Store) -> Result<T, String>,
    ) -> Result<T, String> {
        let work = |s: &mut Store| work(s).map_err(malakt_core::Error::Invalid);
        lock::write_while_unlocked(self.s, work).map_err(|why| why.to_string())
    }

    async fn read(&mut self, link: &Watched) -> Result<Snapshot, Missed> {
        (self.read)(self.s, link).map_err(Missed::Link)
    }

    async fn me(&mut self) -> Option<String> {
        (self.me)(self.s)
    }

    async fn ask(&mut self, round: &Round, _: &str, message: String) -> Result<(), String> {
        let chat = (self.ask)(self.s, self.v, message);
        let said = chat.and_then(|chat| runs::ended(&chat));
        let said = said.map_err(|why| why.to_string())?;
        let tasks: Vec<_> = round.tasks().into_iter().map(|(id, _)| id).collect();
        self.changed = true;
        runs::done(self.s, "watch", &tasks, said).map_err(|why| why.to_string())
    }
}

fn check(
    s: &mut Store,
    v: &Values,
    read: impl Fn(&Store, &Watched) -> Result<Snapshot, String>,
    me: impl Fn(&Store) -> Option<String>,
    ask: impl FnMut(&mut Store, &Values, String) -> Result<Value>,
) -> Result<Value> {
    let last = watched::start(s, now_ms() / 1000)?;
    let mut desk = Checked {
        s,
        v,
        read,
        me,
        ask,
        changed: false,
    };
    let status = check::wait(check::check(&mut desk, last)).map_err(|why| anyhow!(why))?;
    let mut output = json!({ "message": status });
    if desk.changed {
        output["changed"] = json!(true);
    }
    Ok(output)
}

const NEEDS_ENDPOINT: &str = mark!("設定の AI で接続先を登録してください");

pub(super) fn validate(v: &Values) -> Result<()> {
    ensure!(
        ["token", "endpoint", "model"]
            .iter()
            .all(|k| v.contains_key(*k))
            && !v["model"].trim().is_empty(),
        tell(NEEDS_ENDPOINT)
    );
    Ok(())
}

fn select_icon(
    s: &mut Store,
    id: &str,
    send: impl FnOnce(&Value) -> Result<String>,
    v: &Values,
    model: &str,
) -> Result<Value> {
    ensure!(
        s.workspace_prefs()?.ai_icon,
        say!("アイコンの自動選択が無効です")
    );
    let before = s.workspace(id)?;
    ensure!(before.icon.is_none(), say!("アイコンは選択済みです"));
    let mut body = json!({"model":model,"messages":[
        {"role":"system","content":upkeep::ICON_PROMPT},
        {"role":"user","content":upkeep::icon_asked(&before.name)}
    ]});
    effort(s, v, &mut body)?;
    let icon = upkeep::icon_from(&send(&body)?).map_err(|why| anyhow!(why))?;
    lock::write_while_unlocked(s, |s| {
        let current = s.workspace(id)?;
        if current.name != before.name || current.icon.is_some() {
            return Err(malakt_core::Error::Invalid(
                say!("ワークスペースは更新済みです").into(),
            ));
        }
        s.set_workspace_icon(id, Some(icon), current.color.as_deref())
    })?;
    Ok(json!({"changed":true,"message":say!("アイコンを設定しました")}))
}

const CONNECTION: [&str; 7] = [
    "endpoint",
    "model",
    "token",
    "provider",
    "cwd",
    "selectedModel",
    "effort",
];

pub(super) fn as_bot(v: &mut Values, bot: &str) -> Result<()> {
    let Some(raw) = v.get("bots") else {
        return Ok(());
    };
    let mut bots: BTreeMap<String, Values> = serde_json::from_str(raw)?;
    if let Some(own) = bots.remove(bot) {
        v.retain(|key, _| !CONNECTION.contains(&key.as_str()));
        v.extend(own);
    }
    Ok(())
}

fn advise(s: &mut Store, v: &Values, agent: &ureq::Agent) -> bool {
    if validate(v).is_err() {
        return false;
    }
    let swept = lock::write_while_unlocked(s, |s| s.want_expects());
    if swept.is_err() {
        return false;
    }
    let Ok(Some(routine)) = lock::write_while_unlocked(s, |s| s.claim_advice()) else {
        expect(s, v, agent);
        return false;
    };
    let question = advice::question(&routine.name, &routine.prompt, malakt_words::shown().code());
    let found = judge(s, v, agent, advice::PROMPT, question);
    lock::write_while_unlocked(s, |s| s.advised(&routine, found)).unwrap_or(false)
}

fn expect(s: &mut Store, v: &Values, agent: &ureq::Agent) {
    let Ok(Some(wanted)) = lock::write_while_unlocked(s, |s| s.claim_expects()) else {
        return;
    };
    let language = malakt_words::shown().code();
    let question = advice::question(&wanted.name, &wanted.instruction, language);
    let found = judge(s, v, agent, advice::EXPECT_PROMPT, question);
    let expects = found.map(|judged| judged.expects);
    let kept = lock::write_while_unlocked(s, |s| s.expects_judged(&wanted, expects));
    if let Err(why) = kept {
        eprintln!("{why}");
    }
}

fn judge(
    s: &mut Store,
    v: &Values,
    agent: &ureq::Agent,
    system: &str,
    question: String,
) -> Option<malakt_core::advice::Judged> {
    let answered = (|| {
        let place = Place::of(s, v)?;
        let mut body = json!({"model":v["model"],"messages":[
            {"role":"system","content":system},
            {"role":"user","content":question}
        ]});
        effort(s, v, &mut body)?;
        complete(place.as_ref(), agent, v, &body)
    })();
    answered.ok().and_then(|text| advice::read(&text))
}

fn uses_agent(v: &Values) -> Result<bool> {
    let bots: BTreeMap<String, Values> = match v.get("bots") {
        Some(raw) => serde_json::from_str(raw)?,
        None => BTreeMap::new(),
    };
    Ok(std::iter::once(v)
        .chain(bots.values())
        .any(super::agent::is_agent))
}

fn daily(s: &mut Store, now: &str, mut v: Values, reach: &dyn Reach) -> Result<Value> {
    let (day, time) = now.split_once(' ').context(say!("時刻を取得できません"))?;
    let begun =
        lock::write_while_unlocked(s, |s| s.begin_check_in(day, time, now_ms(), |_, _| true))?;
    let Some(bot) = begun else {
        return Ok(json!({}));
    };
    let answered = check_in(s, &bot.id, &mut v, reach);
    s.end_check_in(&bot.id, day, answered.is_ok())?;
    let chat = answered?;
    let title = check_in_notice(&bot.name, false);
    let id = chat["id"].as_str().context(say!("会話を取得できません"))?;
    let said = chat["history"]
        .as_array()
        .and_then(|h| h.last())
        .and_then(|m| m["t"].as_str())
        .unwrap_or_default();
    let excerpt = said.split_whitespace().collect::<Vec<_>>().join(" ");
    if lock::allows_outside(s, now_ms() / 1000)? {
        s.add_bot_check_in_notice(&title, &excerpt, id, &format!("check_in:{id}"))?;
    }
    Ok(json!({"changed":true,"message":title}))
}

fn check_in(s: &mut Store, bot: &str, v: &mut Values, reach: &dyn Reach) -> Result<Value> {
    as_bot(v, bot)?;
    v.remove("bots");
    validate(v)?;
    let mut draft = open(s, bot, None, None, None)?;
    draft["shown"] = json!(tell(CHECK_IN_TITLE));
    v.insert("pc".into(), String::new());
    v.insert(answer::READS.into(), "true".into());
    v.insert(UNWATCHED.into(), "true".into());
    answer::alone(s, draft, v, check_in_message(), None, reach)
}

struct Whichever<'a> {
    place: Result<Place>,
    agent: &'a ureq::Agent,
}

impl Whichever<'_> {
    fn web(&self, v: &Values) -> Result<Web<'_>, String> {
        let place = match (super::agent::is_agent(v), &self.place) {
            (false, _) => None,
            (true, Ok(place)) => Some(place.clone()),
            (true, Err(why)) => return Err(why.to_string()),
        };
        Ok(Web {
            place,
            agent: self.agent,
        })
    }
}

impl Reach for Whichever<'_> {
    fn endpoint(&self, v: &Values, model: &str, effort: Effort) -> Result<Endpoint> {
        self.web(v)
            .map_err(anyhow::Error::msg)?
            .endpoint(v, model, effort)
    }

    fn send(&self, letter: &Letter, says: &dyn Fn(&str)) -> Result<Value, String> {
        self.web(letter.values)?.send(letter, says)
    }

    fn spent(&self, v: &Values, model: &str, tokens: Option<Tokens>) {
        if let Ok(web) = self.web(v) {
            web.spent(v, model, tokens);
        }
    }
}

fn placed(v: &Values, place: &str) -> Values {
    let mut v = v.clone();
    v.insert(super::AT.into(), place.to_owned());
    v
}

fn by_the_main_bot(s: &mut Store, v: &Values, message: String) -> Result<Value> {
    let bot = s.main_ai_bot()?;
    let mut v = v.clone();
    as_bot(&mut v, &bot.id)?;
    validate(&v)?;
    let draft = open(s, &bot.id, None, None, None)?;
    let expecting = [
        (runs::EXPECT_CATCH, Trigger::Catch),
        (runs::EXPECT_WATCH, Trigger::Watch),
    ];
    for (key, trigger) in expecting {
        if let Some(instruction) = v.get(key) {
            let chat = draft["id"].as_str().context(say!("会話を開けません"))?;
            lock::write_while_unlocked(s, |s| s.start_expecting(chat, trigger, instruction))?;
        }
    }
    alone(s, draft, &v, message, &crate::web())
}

fn pr_times(
    s: &mut Store,
    force: Option<&str>,
    read: impl Fn(&Store, &str) -> Result<pr::PrTimes>,
) -> Result<Value> {
    let mut wrong = Vec::new();
    let mut changed = false;
    for job in s.pr_jobs(now_ms(), force)? {
        let (id, times) = match job {
            PrJob::Clear { id } => (id, None),
            PrJob::Read { id, url } => match read(s, &url) {
                Ok(told) => (
                    id,
                    Some(PrTimes {
                        url,
                        opened: told.opened,
                        reviewed: told.reviewed,
                        merged: told.merged,
                        checked: now_ms(),
                    }),
                ),
                Err(why) => {
                    wrong.push(format!("{url}: {why}"));
                    continue;
                }
            },
        };
        lock::write_while_unlocked(s, |s| s.set_task_pr(&id, times.as_ref()))?;
        changed = true;
    }
    ensure!(
        wrong.is_empty(),
        say!(
            "GitHub の PR の時刻を読めませんでした: {urls}",
            urls = wrong.join(" / ")
        )
    );
    Ok(json!({ "changed": changed }))
}

pub(super) const CHECK: &str = "check_github";

static CHECKING: AtomicBool = AtomicBool::new(false);

struct Checking;

impl Checking {
    fn begin() -> Option<Self> {
        let free = !CHECKING.swap(true, Ordering::SeqCst);
        free.then(|| Self)
    }
}

impl Drop for Checking {
    fn drop(&mut self) {
        CHECKING.store(false, Ordering::SeqCst);
    }
}

pub(super) fn check_now(s: &Store, v: &Values) -> Result<Value> {
    ensure!(crate::native::watch(s)?.enabled, tell(watched::OFF));
    ensure!(gh::connected(s, v)?, tell(gh::APART));
    let path = s
        .path()
        .context(say!("プロファイルを開いてください"))?
        .to_owned();
    let checking = Checking::begin().context(tell(watched::BUSY))?;
    let v = alone_values(v);
    std::thread::spawn(move || {
        let _checking = checking;
        let Ok(mut s) = Store::open(path) else {
            return;
        };
        if let Err(why) = watch_links(&mut s, &v) {
            let _ = runs::failed(&mut s, "watch", &[], &why.to_string());
        }
        usage::record(&s);
    });
    Ok(json!({"started": true}))
}

fn alone_values(v: &Values) -> Values {
    let mut v = v.clone();
    for key in [peers::ASKER, peers::NOTE, peers::USER] {
        v.remove(key);
    }
    v.insert("unattended".into(), "true".into());
    v
}

fn watch_links(s: &mut Store, v: &Values) -> Result<Value> {
    ensure!(gh::connected(s, v)?, tell(gh::APART));
    let bot = s.main_ai_bot()?;
    let mut own = v.clone();
    as_bot(&mut own, &bot.id)?;
    validate(&own)?;
    let me = |s: &Store| {
        let args = ["api", "user", "--jq", ".login"].map(String::from);
        let told = gh::run(s, &args, "", v).ok()?;
        (told.code == 0).then(|| told.output.trim().to_owned())
    };
    let mut asked = v.clone();
    asked.remove("github");
    let watch = watched::Watch::read(s, true)?;
    asked.insert(runs::EXPECT_WATCH.into(), watch.instruction);
    check(
        s,
        &asked,
        |s, link| progress(s, link, v),
        me,
        by_the_main_bot,
    )
}

fn watch_branches(s: &mut Store, v: &Values) -> Result<()> {
    static LOOKED: std::sync::LazyLock<std::sync::Mutex<Looked>> =
        std::sync::LazyLock::new(Default::default);
    for r in s.watched_routines()? {
        let due = LOOKED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .due(&r.look_key(), now_ms() / 1000);
        if !due {
            continue;
        }
        let read = if r.watch.is_empty() {
            gh::run(s, &head_args(&r.repo, &r.branch), "", v)
                .map_err(|why| why.to_string())
                .and_then(|told| match told.code {
                    0 => parse_head(&told.output).map_err(|e| e.to_string()),
                    _ => Err(told.output.trim().to_owned()),
                })
                .map(Some)
        } else {
            crate::plugins::watched(s, &r.watch).map_err(|e| e.to_string())
        };
        match read {
            Ok(None) => {}
            Ok(Some(head)) => {
                lock::write_while_unlocked(s, |s| s.see_head(&r, &head))?;
            }
            Err(why) => {
                let text = match r.watch.is_empty() {
                    true => say!(
                        "{repo} の {branch} を確認できませんでした",
                        repo = r.repo,
                        branch = r.branch
                    ),
                    false => say!("{watch} を確認できませんでした", watch = r.watch),
                };
                let dedupe = format!("branch:{}:{why}", r.id);
                lock::write_while_unlocked(s, |s| {
                    s.add_bot_check_in_notice(&text, &why, "", &dedupe)
                })?;
            }
        }
    }
    Ok(())
}

pub(in crate::native) fn job(s: &mut Store, command: &str, mut v: Values) -> Result<Value> {
    if !matches!(command, "routine" | "repeat" | "watch" | "pr") && !uses_agent(&v)? {
        v.remove("pcSecret");
    }
    let agent = crate::web();
    match command {
        "settings" => Ok(jobs(s)?),
        "tick" => {
            let now = view::now();
            let changed = Pulse::default().beat(s, &now, now_ms() / 1000)?;
            Ok(json!({ "changed": changed }))
        }
        "icon" => {
            validate(&v)?;
            let id = v
                .get("id")
                .context(say!("ワークスペースを指定してください"))?;
            let model = s
                .setting("mobile.ai.coordinator")?
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| v["model"].clone());
            let place = Place::of(s, &v)?;
            select_icon(
                s,
                id,
                |body| complete(place.as_ref(), &agent, &v, body),
                &v,
                &model,
            )
        }
        "daily" => {
            let reach = Whichever {
                place: Place::find(s, &v),
                agent: &agent,
            };
            daily(s, &view::now(), v, &reach)
        }
        "routine" => {
            crate::plugins::hand_task_events(s)?;
            watch_branches(s, &v)?;
            let now = view::now();
            let next = lock::write_while_unlocked(s, |s| s.next_routine(&now))?;
            let (r, asked) = match next {
                Some(Next::Asked(r)) => (r, true),
                Some(Next::Due(r)) => (r, false),
                None if advise(s, &v, &agent) => return Ok(json!({"changed":true})),
                None => return Ok(json!({})),
            };
            as_bot(&mut v, &r.bot_id)?;
            validate(&v)?;
            let (draft, message) = match s.webhook_run(&r)? {
                true => {
                    let chat = chats::usual(s, &r.bot_id)?;
                    if chat.as_deref().is_some_and(work::speaks) {
                        return Ok(json!({}));
                    }
                    let workspace = r.workspace_id.as_deref();
                    let mut draft = open(s, &r.bot_id, chat, workspace, None)?;
                    draft["routine"] = json!(r.id);
                    let chat = draft["id"].as_str().context(say!("会話を開けません"))?;
                    lock::write_while_unlocked(s, |s| s.start_hooked(chat, &r.id))?;
                    draft["from"] = json!(r.title());
                    v.insert(HOOKED.into(), "true".into());
                    (draft, r.hooked_message(s)?)
                }
                false => {
                    let draft = open(s, &r.bot_id, None, None, Some(&r.id))?;
                    let message = draft["values"]["message"].as_str().unwrap_or_default();
                    let message = message.to_owned();
                    v.insert(UNWATCHED.into(), "true".into());
                    (draft, message)
                }
            };
            if asked && !lock::write_while_unlocked(s, |s| s.take_asked_routine(&r.id))? {
                return Ok(json!({}));
            }
            alone(s, draft, &v, message, &agent)?;
            Ok(
                json!({"changed":true,"message":say!("「{name}」を実行しました。bot で会話を確認できます", name = r.name)}),
            )
        }
        "repeat" => runs::repeat(s, |s, said| {
            let mut v = placed(&v, REPEAT_PLACE);
            v.insert(UNWATCHED.into(), "true".into());
            by_the_main_bot(s, &v, said)
        }),
        "catch" => {
            v.insert("pc".into(), String::new());
            runs::caught(s, v, |s, v, said| by_the_main_bot(s, &v, said))
        }
        "pr" => {
            let force = v.remove("id").filter(|id| !id.is_empty());
            let read = |s: &Store, url: &str| {
                let args = parse_link(url)
                    .and_then(|link| pr::pr_times_args(&link))
                    .context(say!("PR のリンクとして読めません"))?;
                let told = gh::run(s, &args, "", &v)?;
                ensure!(told.code == 0, "{}", told.output.trim());
                pr::parse_pr_times(&told.output).map_err(|why| anyhow!(why))
            };
            pr_times(s, force.as_deref(), read)
        }
        "release" if !cfg!(target_os = "android") => {
            let version = v.get("version").filter(|version| !version.is_empty());
            offered(s, &Source::github(), version.map(String::as_str))
        }
        "release" => {
            let repo = env!("CARGO_PKG_REPOSITORY").trim_start_matches("https://github.com/");
            let data = github(&format!("repos/{repo}/releases?per_page=5"))?;
            let tag = data[0]["tag_name"]
                .as_str()
                .context(say!("公開されたリリースはありません"))?;
            let previous = s.setting("mobile.release")?;
            s.set_setting("mobile.release", Some(tag))?;
            Ok(
                json!({"tag":tag,"message":say!("最新の公開バージョン　{tag}", tag),"changed":previous.as_deref()!=Some(tag)}),
            )
        }
        "watch" => match Checking::begin() {
            Some(_checking) => watch_links(s, &v),
            None => Ok(json!({})),
        },
        "release_auto" => {
            let on = v.get("enabled").is_some_and(|v| v == "true");
            s.set_setting(release::CHECKING, on.then_some("1"))?;
            Ok(jobs(s)?)
        }
        _ => bail!(say!("この操作はできません。アプリを更新してください")),
    }
}

fn offered(s: &mut Store, source: &Source, version: Option<&str>) -> Result<Value> {
    let built = Running::built();
    let running = Running {
        version: version.map_or(built.version, str::to_owned),
        commit: built.commit,
        early: release::early(s)?,
    };
    let found = malakt_update::offer(source, &running, "ios-arm64", None)
        .map_err(|(Error::Offline(why) | Error::Failed(why))| anyhow!(why))?;
    let changed = release::keep(s, &running, found.as_ref())?;
    let message = match &found {
        Some(found) => say!(
            "新しいバージョン　{tag}",
            tag = malakt_update::title(&found.version)
        ),
        None => say!("最新のバージョンです").to_owned(),
    };
    Ok(json!({"message": message, "changed": changed}))
}

#[cfg(test)]
mod tests {
    use super::super::line::played;
    use super::*;
    use malakt_core::pulse::CHECK_IN_PROMPT;

    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn the_phone_asks_for_its_ipa_and_keeps_where_to_get_it() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let ipa = format!("{base}/download/v1.2.3/malakt-mahoz-v1.2.3-ios-arm64.ipa");
        let latest = json!({"tag_name": "v1.2.3", "assets": [
            {"name": "malakt-mahoz-v1.2.3-ios-arm64.ipa", "browser_download_url": ipa},
            {"name": "SHA256SUMS", "browser_download_url": format!("{base}/download/v1.2.3/SHA256SUMS")},
        ]})
        .to_string();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0u8; 4096]);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{latest}",
                latest.len()
            );
        });
        let source = Source {
            latest: format!("{base}/latest"),
            releases: String::new(),
            compare: String::new(),
            downloads: format!("{base}/download/"),
            os: None,
        };
        let mut s = Store::open_in_memory().unwrap();
        s.set_setting(release::CHECKING, Some("1")).unwrap();
        let told = offered(&mut s, &source, Some("1.2.2")).unwrap();
        assert_eq!(told["changed"], true);
        let mut line = json!({});
        release::shown(&s, Running::built().commit.as_deref(), &mut line).unwrap();
        assert_eq!(line["newer"]["from"], "1.2.2");
        assert_eq!(line["newer"]["name"], "v1.2.3");
        assert_eq!(line["newer"]["url"], ipa);
    }

    #[test]
    fn a_check_that_is_refused_leaves_the_running_one_alone() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let running = Checking::begin().unwrap();
        assert!(Checking::begin().is_none());
        assert!(Checking::begin().is_none());
        drop(running);
        assert!(Checking::begin().is_some());
    }

    #[test]
    fn a_check_started_by_an_asked_bot_runs_as_one_nobody_watches() {
        let v: Values = [
            (peers::ASKER, "c44vwx"),
            (peers::NOTE, "k27bz"),
            (peers::USER, "t6wy8k"),
            ("model", "n3v8qd"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .into();
        let alone = [("model", "n3v8qd"), ("unattended", "true")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()));
        assert_eq!(alone_values(&v), alone.into());
    }

    #[test]
    fn a_bot_starts_the_periodic_check_only_while_it_is_on() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("x6r82k")).unwrap();
        s.create_ai_bot("t6wy8k", "").unwrap();
        s.set_setting("ai.watch.enabled", Some("0")).unwrap();
        let v = [
            ("github", "c44vwx"),
            ("token", ""),
            ("endpoint", "h5"),
            ("model", "k27bz"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .into();
        let off = check_now(&s, &v).unwrap_err().to_string();
        assert_eq!(off, malakt_words::tell(watched::OFF));
        s.set_setting("ai.watch.enabled", Some("1")).unwrap();
        assert_eq!(check_now(&s, &v).unwrap(), json!({"started": true}));
        crate::pc::desk::until("定期チェックが動く", || {
            watched::last(&s).is_some()
        });
        crate::pc::desk::until("定期チェックが終わる", || {
            !CHECKING.load(Ordering::SeqCst)
        });
        assert!(watched::last(&s).unwrap() <= now_ms() / 1000);
        assert!(runs::all(&s).unwrap().is_empty());
    }
    #[test]
    fn the_times_of_a_pull_request_are_read_into_the_task_that_is_measured_by_them() {
        use malakt_core::{timing::*, TaskDraft};
        let mut s = Store::open_in_memory().unwrap();
        let mut draft = TaskDraft::titled("k7m2xq");
        draft.urls = vec!["https://github.com/q7xk2m/t4hz9w/pull/7".into()];
        draft.time_basis = Some(Basis::new(StartBasis::PrOpened, EndBasis::PrMerged));
        let id = s.create_task(None, &draft).unwrap().id;
        let read = |_: &Store, _: &str| {
            Ok(pr::PrTimes {
                opened: 1_000,
                reviewed: None,
                merged: Some(5_000),
            })
        };
        assert_eq!(pr_times(&mut s, None, read).unwrap()["changed"], true);
        let times = s.task(&id).unwrap().pr.unwrap();
        assert_eq!((times.opened, times.merged), (1_000, Some(5_000)));
        assert_eq!(pr_times(&mut s, None, read).unwrap()["changed"], false);
        assert_eq!(pr_times(&mut s, Some(&id), read).unwrap()["changed"], true);
    }

    #[test]
    fn daily_check_in_needs_only_the_time_of_the_bot_and_only_reads_with_tools_once_a_day() {
        use malakt_core::{bots::BotPatch, TaskDraft};
        let mut s = Store::open_in_memory().unwrap();
        let bot = s.create_ai_bot("rpi3sn", "me5m2t").unwrap();
        s.update_ai_bot(
            &bot.id,
            &BotPatch {
                check_in: Some(Some("09:00".into())),
                ..Default::default()
            },
        )
        .unwrap();
        let mut draft = TaskDraft::titled("hmb6w8");
        draft.due = Some("2026-07-12".into());
        draft.description = "v4t5nc".into();
        s.create_task(None, &draft).unwrap();
        draft.title = "b7jr0r".into();
        draft.due = Some("2026-07-13".into());
        s.create_task(None, &draft).unwrap();
        let v = Values::from([
            ("token".into(), "c44vwx".into()),
            ("endpoint".into(), "".into()),
            ("model".into(), "j62uaz".into()),
        ]);
        s.set_setting(&format!("mobile.model.{}", bot.id), Some("gw5e8k"))
            .unwrap();
        daily(
            &mut s,
            "2026-07-11 08:59",
            v.clone(),
            &played(|_, _| unreachable!()),
        )
        .unwrap();
        let mut asked = 0;
        let result = daily(
            &mut s,
            "2026-07-11 09:00",
            v.clone(),
            &played(|values, payload| {
                let sent = payload.to_string();
                asked += 1;
                assert_eq!(payload["model"], "gw5e8k");
                assert_eq!(values["pc"], "");
                assert!(sent.contains(CHECK_IN_PROMPT) && sent.contains("me5m2t"));
                assert!(sent.contains("list_tasks"));
                assert!(!sent.contains("c44vwx"));
                if asked == 1 {
                    return Ok(json!({"tool":"list_tasks","args":{}}).to_string());
                }
                assert!(sent.contains("hmb6w8"));
                Ok("pm2vnv".into())
            }),
        )
        .unwrap();
        assert_eq!(result["changed"], true);
        daily(
            &mut s,
            "2026-07-11 10:00",
            v.clone(),
            &played(|_, _| unreachable!()),
        )
        .unwrap();
        let notices = s.notices(10).unwrap();
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].headline(), "rpi3sn から");
        let next = daily(
            &mut s,
            "2026-07-12 09:00",
            v,
            &played(|_, _| Ok("k3vn8rtc".into())),
        )
        .unwrap();
        assert_eq!(next["changed"], true);
    }
    #[test]
    fn a_check_in_missed_while_offline_arrives_with_the_next_pulse_of_the_day() {
        use malakt_core::bots::BotPatch;
        let mut s = Store::open_in_memory().unwrap();
        let bot = s.create_ai_bot("w8q2zd", "t6n4kx").unwrap();
        s.update_ai_bot(
            &bot.id,
            &BotPatch {
                check_in: Some(Some("09:00".into())),
                ..Default::default()
            },
        )
        .unwrap();
        let v = Values::from([
            ("token".into(), "q3v7hb".into()),
            ("endpoint".into(), "".into()),
            ("model".into(), "z5r9mc".into()),
        ]);
        let offline = daily(
            &mut s,
            "2026-07-11 09:00",
            v.clone(),
            &played(|_, _| bail!("x4j8pf")),
        );
        assert!(offline.is_err());
        assert!(s.notices(10).unwrap().is_empty());
        let next = daily(
            &mut s,
            "2026-07-11 09:15",
            v.clone(),
            &played(|_, _| Ok("名前はまだ無い。".into())),
        )
        .unwrap();
        assert_eq!(next["changed"], true);
        assert_eq!(s.notices(10).unwrap().len(), 1);
        daily(
            &mut s,
            "2026-07-11 09:30",
            v.clone(),
            &played(|_, _| unreachable!()),
        )
        .unwrap();
        let tomorrow = daily(
            &mut s,
            "2026-07-12 09:00",
            v,
            &played(|_, _| Ok("吾輩は猫である。".into())),
        )
        .unwrap();
        assert_eq!(tomorrow["changed"], true);
        assert_eq!(s.notices(10).unwrap().len(), 2);
    }
    #[test]
    fn a_check_in_that_is_being_written_is_not_started_twice() {
        use malakt_core::bots::BotPatch;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h2k7vw");
        let mut s = Store::open(&path).unwrap();
        let bot = s.create_ai_bot("b9d3sn", "").unwrap();
        s.update_ai_bot(
            &bot.id,
            &BotPatch {
                check_in: Some(Some("09:00".into())),
                ..Default::default()
            },
        )
        .unwrap();
        let v = Values::from([
            ("token".into(), "y8c5rt".into()),
            ("endpoint".into(), "".into()),
            ("model".into(), "f7w2gj".into()),
        ]);
        let mut other = Store::open(&path).unwrap();
        let again = v.clone();
        daily(
            &mut s,
            "2026-07-11 09:00",
            v,
            &played(|_, _| {
                let second = daily(
                    &mut other,
                    "2026-07-11 09:00",
                    again.clone(),
                    &played(|_, _| unreachable!()),
                )?;
                assert_eq!(second, json!({}));
                Ok("どこで生れたかとんと見当がつかぬ。".into())
            }),
        )
        .unwrap();
        assert_eq!(s.notices(10).unwrap().len(), 1);
    }
    #[test]
    fn progress_on_a_link_of_a_task_is_given_to_the_bot_once() {
        use malakt_core::TaskDraft;
        let mut s = Store::open_in_memory().unwrap();
        let mut draft = TaskDraft::titled("e8smx5");
        draft.urls = vec!["https://github.com/q7xk2m/t4hz9w/issues/3".into()];
        let id = s.create_task(None, &draft).unwrap().id;
        s.set_setting("ai.watch.enabled", Some("1")).unwrap();
        assert_eq!(jobs(&s).unwrap()["due"], true);
        let read = |at: &'static str| {
            move |_: &Store, link: &Watched| {
                let Watched::GitHub(link) = link else {
                    unreachable!()
                };
                let said = json!({"title":"j8t4ms","state":"OPEN","comments":[
                    {"author":{"login":"h3nd8wzr"},"body":"名前はまだ無い。","createdAt":at}
                ]});
                watch::read(link, &[said.to_string()])
            }
        };
        let v = Values::new();
        let first = check(
            &mut s,
            &v,
            read("2026-11-25T02:00:00Z"),
            |_| unreachable!(),
            |_, _, _| unreachable!(),
        );
        assert!(first.unwrap()["message"]
            .as_str()
            .unwrap()
            .contains("1 件中"));
        assert_eq!(jobs(&s).unwrap()["due"], false);
        let lost = check(
            &mut s,
            &v,
            read("2026-11-25T03:00:00Z"),
            |_| None,
            |_, _, _| bail!("h8mk45"),
        );
        assert_eq!(lost.unwrap_err().to_string(), "h8mk45");
        for _ in 0..2 {
            let told = check(
                &mut s,
                &v,
                read("2026-11-25T03:00:00Z"),
                |_| Some("h3nd8wzr".into()),
                |_, _, asked| {
                    assert!(asked.contains("e8smx5") && asked.contains("名前はまだ無い。"));
                    Ok(json!({"history":[{"k":"assistant","t":"吾輩は猫である。"}]}))
                },
            );
            told.unwrap();
        }
        let runs = runs::all(&s).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0]["tasks"][0]["id"], id);
    }
    #[test]
    fn icon_suggestion_only_updates_new_workspaces() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_workspace_pref(malakt_core::prefs::WorkspacePref::AiIcon(true))
            .unwrap();
        let w = s.create_workspace(None, "j4w5o9").unwrap();
        let v = Values::new();
        select_icon(
            &mut s,
            &w.id,
            |_| Ok("q7xk2mvp, wrench".into()),
            &v,
            "r4ttq3",
        )
        .unwrap();
        assert_eq!(s.workspace(&w.id).unwrap().icon.as_deref(), Some("wrench"));
        assert!(select_icon(&mut s, &w.id, |_| unreachable!(), &v, "r4ttq3").is_err());
    }

    #[test]
    fn each_bot_is_asked_with_the_model_chosen_for_it() {
        use malakt_core::bots::BotPatch;
        let mut s = Store::open_in_memory().unwrap();
        let bot = s.create_ai_bot("n5x2wd", "").unwrap();
        s.update_ai_bot(
            &bot.id,
            &BotPatch {
                check_in: Some(Some("09:00".into())),
                ..Default::default()
            },
        )
        .unwrap();
        let bots = json!({
            &bot.id: {"endpoint":"g4t8zp","model":"u7k3bn","token":"","selectedModel":"true"}
        });
        let v = Values::from([
            ("token".into(), "c44vwx".into()),
            ("endpoint".into(), "e2r9mh".into()),
            ("model".into(), "j62uaz".into()),
            ("cwd".into(), "s6d1vq".into()),
            ("bots".into(), bots.to_string()),
        ]);
        daily(
            &mut s,
            "2026-07-11 09:00",
            v,
            &played(|values, payload| {
                assert_eq!(payload["model"], "u7k3bn");
                assert_eq!(values["endpoint"], "g4t8zp");
                assert_eq!(values["token"], "");
                assert!(!values.contains_key("cwd") && !values.contains_key("bots"));
                Ok("吾輩は猫である。".into())
            }),
        )
        .unwrap();
    }

    #[test]
    fn a_bot_that_answers_by_an_agent_needs_no_pc_until_its_check_in_is_due() {
        let mut s = Store::open_in_memory().unwrap();
        s.create_ai_bot("n5x2wd", "").unwrap();
        let v = Values::from([
            ("endpoint".into(), "e2r9mh".into()),
            (
                "bots".into(),
                r#"{"q7xk2mvp":{"endpoint":"acp://pc"}}"#.into(),
            ),
        ]);
        assert_eq!(job(&mut s, "daily", v).unwrap(), json!({}));
    }

    #[test]
    fn an_agent_of_one_bot_is_found_in_its_connection() {
        let own = |bots: &str| {
            Values::from([
                ("endpoint".into(), "e2r9mh".into()),
                ("bots".into(), bots.into()),
            ])
        };
        assert!(!uses_agent(&own(r#"{"q7xk2mvp":{"endpoint":"g4t8zp"}}"#)).unwrap());
        assert!(uses_agent(&own(r#"{"q7xk2mvp":{"endpoint":"acp:\/\/pc"}}"#)).unwrap());
    }

    #[test]
    fn a_due_routine_with_instructions_runs_with_the_connection_of_its_bot() {
        use malakt_core::routine::RoutinePatch;
        let mut s = Store::open_in_memory().unwrap();
        let ws = s.create_workspace(None, "q7xk2mvp").unwrap();
        let rule = malakt_core::repeat::Rule {
            time: Some("00:00".into()),
            ..malakt_core::repeat::Rule::daily("2020-01-01")
        };
        let routine = s
            .create_routine(
                Some(&ws.id),
                None,
                "k3vn8rtc",
                Some(&rule),
                "2019-12-31 00:00",
            )
            .unwrap();
        assert_eq!(job(&mut s, "routine", Values::new()).unwrap(), json!({}));
        assert!(s.routine(&routine.id).unwrap().next_at > routine.next_at);
        s.update_routine(
            &routine.id,
            &RoutinePatch {
                rule: Some(malakt_core::repeat::Rule {
                    time: Some("00:01".into()),
                    ..rule
                }),
                prompt: Some("吾輩は猫である。".into()),
                ..Default::default()
            },
            "2019-12-31 00:00",
        )
        .unwrap();
        let asked = job(&mut s, "routine", Values::new()).unwrap_err();
        let needs = malakt_words::tell(NEEDS_ENDPOINT);
        assert!(asked.to_string().contains(needs), "{asked}");
        let bots = json!({&routine.bot_id: {"endpoint":"g4t8zp","model":"","token":""}});
        let own = Values::from([
            ("endpoint".into(), "e2r9mh".into()),
            ("model".into(), "j62uaz".into()),
            ("token".into(), "".into()),
            ("bots".into(), bots.to_string()),
        ]);
        let asked = job(&mut s, "routine", own).unwrap_err();
        let needs = malakt_words::tell(NEEDS_ENDPOINT);
        assert!(asked.to_string().contains(needs), "{asked}");
    }

    #[test]
    fn a_routine_asked_to_run_now_is_started_before_its_time() {
        use malakt_core::routine::RoutinePatch;
        let mut s = Store::open_in_memory().unwrap();
        let now = view::now();
        let routine = s
            .create_routine(None, None, "k3vn8rtc", None, &now)
            .unwrap();
        let patch = RoutinePatch {
            prompt: Some("吾輩は猫である。".into()),
            ..Default::default()
        };
        s.update_routine(&routine.id, &patch, &now).unwrap();
        s.run_routine_now(&routine.id).unwrap();
        let values = || {
            Values::from([
                ("endpoint".into(), "https://127.0.0.1:9".into()),
                ("model".into(), "j62uaz".into()),
                ("token".into(), "c44vwx".into()),
            ])
        };
        let _ = job(&mut s, "routine", values());
        assert!(!s.take_asked_routine(&routine.id).unwrap());
        assert_eq!(job(&mut s, "routine", values()).unwrap(), json!({}));
    }

    #[test]
    fn an_icon_picked_elsewhere_while_the_model_answers_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp");
        let mut s = Store::open(&path).unwrap();
        s.set_workspace_pref(malakt_core::prefs::WorkspacePref::AiIcon(true))
            .unwrap();
        let w = s.create_workspace(None, "k3vn8rtc").unwrap();
        let mut other = Store::open(&path).unwrap();
        let answered = select_icon(
            &mut s,
            &w.id,
            |_| {
                other.set_workspace_icon(&w.id, Some("gamepad"), None)?;
                Ok("book".into())
            },
            &Values::new(),
            "h3nd8wzr",
        );
        assert!(answered.is_err());
        assert_eq!(s.workspace(&w.id).unwrap().icon.as_deref(), Some("gamepad"));
    }
}
