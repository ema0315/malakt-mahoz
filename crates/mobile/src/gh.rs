use crate::native::{chat::work, Values};
use crate::pc;
use anyhow::{bail, ensure, Context, Result};
use malakt_core::Store;
use malakt_screens::native::{
    console::Told,
    pcs::{self, usual, Pc, GH, PHONE},
};
use malakt_words::{mark, say, showing, tell};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    sync::{Mutex, MutexGuard, PoisonError},
};

type Users = BTreeMap<String, String>;
type Hosts = BTreeMap<String, Users>;

const HUB: &str = "github.com";
const CODE: &str = "one-time code: ";
const SHOWN: usize = 80_000;
const CLEARED: &str = "\x1b[J";
const OLD_PC: &str = mark!("このツールは PC にありません");
const LOGIN: &[&str] = &["api", "user", "--jq", ".login"];

pub(crate) const PINNED: &str = "ghPc";
pub(crate) const APART: &str = mark!("GitHub に接続していません");

const READS: &[(&str, &[&str])] = &[
    ("cache", &["list"]),
    ("discussion", &["list", "view"]),
    ("gist", &["list", "view"]),
    ("issue", &["list", "status", "view"]),
    ("label", &["list"]),
    ("org", &["list"]),
    ("pr", &["checks", "diff", "list", "status", "view"]),
    ("project", &["field-list", "item-list", "list", "view"]),
    ("release", &["list", "view"]),
    ("repo", &["list", "read-dir", "read-file", "view"]),
    ("ruleset", &["check", "list", "view"]),
    ("run", &["list", "view"]),
    ("search", &["code", "commits", "issues", "prs", "repos"]),
    ("secret", &["list"]),
    ("variable", &["get", "list"]),
    ("workflow", &["list", "view"]),
];

#[cfg(target_os = "ios")]
mod engine {
    use std::ffi::{c_char, CString};
    extern "C" {
        fn malakt_gh(ask: *const c_char) -> *mut c_char;
        fn malakt_gh_output(id: *const c_char) -> *mut c_char;
        fn malakt_gh_stop(id: *const c_char);
    }
    pub(super) fn run(ask: &CString) -> anyhow::Result<*mut c_char> {
        Ok(unsafe { malakt_gh(ask.as_ptr()) })
    }
    pub(super) fn output(id: &CString) -> anyhow::Result<*mut c_char> {
        Ok(unsafe { malakt_gh_output(id.as_ptr()) })
    }
    pub(super) fn stop(id: &CString) -> anyhow::Result<()> {
        unsafe { malakt_gh_stop(id.as_ptr()) };
        Ok(())
    }
}

#[cfg(all(unix, not(target_os = "ios")))]
mod engine {
    use anyhow::{ensure, Result};
    use malakt_words::say;
    use std::{
        ffi::{c_char, c_void, CStr, CString},
        sync::OnceLock,
    };

    type Talks = unsafe extern "C" fn(*const c_char) -> *mut c_char;
    type Stops = unsafe extern "C" fn(*const c_char);

    fn find(name: &CStr) -> Result<*mut c_void> {
        static FILE: OnceLock<usize> = OnceLock::new();
        let file = *FILE
            .get_or_init(|| unsafe { libc::dlopen(c"libgh.so".as_ptr(), libc::RTLD_NOW) } as usize);
        ensure!(file != 0, say!("gh を開けません"));
        let found = unsafe { libc::dlsym(file as *mut c_void, name.as_ptr()) };
        ensure!(!found.is_null(), say!("gh を開けません"));
        Ok(found)
    }
    pub(super) fn run(ask: &CString) -> Result<*mut c_char> {
        let call: Talks = unsafe { std::mem::transmute(find(c"malakt_gh")?) };
        Ok(unsafe { call(ask.as_ptr()) })
    }
    pub(super) fn output(id: &CString) -> Result<*mut c_char> {
        let call: Talks = unsafe { std::mem::transmute(find(c"malakt_gh_output")?) };
        Ok(unsafe { call(id.as_ptr()) })
    }
    pub(super) fn stop(id: &CString) -> Result<()> {
        let call: Stops = unsafe { std::mem::transmute(find(c"malakt_gh_stop")?) };
        unsafe { call(id.as_ptr()) };
        Ok(())
    }
}

#[cfg(unix)]
fn taken(text: *mut std::ffi::c_char) -> String {
    let said = unsafe { std::ffi::CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned();
    unsafe { libc::free(text.cast()) };
    said
}

#[cfg(unix)]
fn called(ask: &str) -> Result<String> {
    Ok(taken(engine::run(&std::ffi::CString::new(ask)?)?))
}

#[cfg(unix)]
fn said(id: &str) -> Result<String> {
    Ok(taken(engine::output(&std::ffi::CString::new(id)?)?))
}

#[cfg(unix)]
fn stopped(id: &str) -> Result<()> {
    engine::stop(&std::ffi::CString::new(id)?)
}

#[cfg(not(unix))]
fn called(_: &str) -> Result<String> {
    bail!(say!("gh を開けません"))
}

#[cfg(not(unix))]
fn said(_: &str) -> Result<String> {
    bail!(say!("gh を開けません"))
}

#[cfg(not(unix))]
fn stopped(_: &str) -> Result<()> {
    bail!(say!("gh を開けません"))
}

static LIVE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn live() -> MutexGuard<'static, BTreeSet<String>> {
    LIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

static ON_PC: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn on_pc() -> MutexGuard<'static, BTreeMap<String, String>> {
    ON_PC.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn stop(id: &str) -> Result<()> {
    on_pc().remove(id);
    #[cfg(feature = "stage")]
    crate::stage::leave_sign_in(id);
    let running = live().contains(id);
    if running {
        stopped(id)?;
    }
    Ok(())
}

#[cfg(test)]
type Actor = Box<dyn FnMut(&Value) -> Value>;

#[cfg(test)]
thread_local! {
    static ACTOR: std::cell::RefCell<Option<Actor>> = std::cell::RefCell::default();
}

#[cfg(test)]
pub(crate) fn act(actor: impl FnMut(&Value) -> Value + 'static) {
    ACTOR.set(Some(Box::new(actor)));
}

fn asked(ask: &Value) -> Result<Value> {
    #[cfg(test)]
    if let Some(reply) = ACTOR.with_borrow_mut(|actor| actor.as_mut().map(|play| play(ask))) {
        return Ok(reply);
    }
    #[cfg(feature = "stage")]
    if let Some(reply) = crate::stage::sign_in(ask) {
        return Ok(reply);
    }
    Ok(serde_json::from_str(&called(&ask.to_string())?)?)
}

fn part<'a>(v: &'a Values, key: &str) -> &'a str {
    v.get(key).map(|text| text.trim()).unwrap_or_default()
}

fn hosts(v: &Values) -> Hosts {
    let secret = part(v, "github");
    if secret.is_empty() {
        return Hosts::new();
    }
    serde_json::from_str(secret).unwrap_or_else(|_| {
        let user = (part(v, "account").to_owned(), secret.to_owned());
        Hosts::from([(HUB.to_owned(), Users::from([user]))])
    })
}

fn sealed(hosts: &Hosts) -> String {
    match (hosts.len(), hosts.get(HUB)) {
        (0, _) => String::new(),
        (1, Some(users)) if users.len() == 1 => users.values().cloned().collect(),
        _ => json!(hosts).to_string(),
    }
}

pub(crate) fn connected(s: &Store, v: &Values) -> Result<bool> {
    Ok(!part(v, "github").is_empty() || place(s, v)?.is_some())
}

pub(crate) fn place(s: &Store, v: &Values) -> Result<Option<Pc>> {
    if part(v, "pcSecret").is_empty() {
        return Ok(None);
    }
    if let Some(pinned) = v.get(PINNED) {
        return Ok(Some(serde_json::from_str(pinned)?));
    }
    let kept = s.setting(GH)?.unwrap_or_default();
    if kept == PHONE {
        return Ok(None);
    }
    let pcs = pcs::saved(s)?;
    let chosen = pcs.iter().find(|pc| pc.id == kept);
    let signed = !part(v, "github").is_empty();
    Ok(chosen.or_else(|| usual(&pcs).filter(|_| !signed)).cloned())
}

fn is_old_pc(said: &str) -> bool {
    malakt_words::every().any(|shown| showing(shown, || tell(OLD_PC) == said))
}

fn explained(output: String) -> String {
    if output.contains("failed to run git") || output.contains("unable to find git executable") {
        say!(
            "{output}\n-R 所有者/リポジトリ を付けてください。git を使う操作は PC で実行できます。",
            output = output.trim_end()
        )
    } else {
        output
    }
}

fn latest(text: &str) -> &str {
    text.rsplit(CLEARED).next().unwrap_or_default()
}

fn spoken(args: &[String]) -> Vec<String> {
    let mut args = args.to_vec();
    let has = |names: &[&str]| {
        args.iter()
            .any(|arg| names.contains(&arg.split('=').next().unwrap_or_default()))
    };
    let more: &[&str] = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["auth", "login", ..] if !has(&["--help", "--web", "-w", "--with-token"]) => &["--web"],
        ["auth", "refresh", ..] if !has(&["--help", "--hostname", "-h"]) => &["--hostname", HUB],
        _ => &[],
    };
    args.extend(more.iter().map(|arg| (*arg).to_owned()));
    args
}

fn run_on(s: &Store, pc: &Pc, args: &[String], input: &str, v: &Values) -> Result<Told> {
    let saved = pcs::saved(s)?.iter().any(|kept| kept.id == pc.id);
    let known = || !saved || pcs::registered(s, &pc.id);
    let id = part(v, "id").to_owned();
    if !id.is_empty() {
        on_pc().insert(id.clone(), String::new());
    }
    let caller = pc::Caller {
        pc,
        shell: "",
        secret: part(v, "pcSecret"),
        bot: "",
        name: "",
        runs: &[],
    };
    let ask = json!({
        "do": "tool",
        "name": "gh",
        "args": {
            "args": spoken(args),
            "input": input,
            "columns": part(v, "columns").parse::<u32>().unwrap_or(0),
        },
    });
    let going = || known() && (id.is_empty() || on_pc().contains_key(&id));
    let says = |text: &str| {
        if let Some(shown) = on_pc().get_mut(&id) {
            *shown = latest(text).to_owned();
        }
    };
    let done = pc::done(&caller, ask, &going, &says);
    on_pc().remove(&id);
    if !known() {
        pc::close(&pc.id);
        bail!(tell(pc::UNLINKED));
    }
    pc::settle(work::busy());
    let reply = done.map_err(|e| {
        if is_old_pc(&e.to_string()) {
            anyhow::anyhow!(say!("PC のアプリを更新してください"))
        } else {
            e
        }
    })?;
    let mut output = latest(reply["output"].as_str().unwrap_or_default()).to_owned();
    if output.contains("failed to run git") || output.contains("not a git repository") {
        output = say!(
            "{output}\n-R 所有者/リポジトリ を付けてください。",
            output = output.trim_end()
        );
    }
    Ok(Told {
        code: reply["code"].as_i64().unwrap_or(1),
        output,
        links: serde_json::from_value(reply["links"].clone()).unwrap_or_default(),
        account: None,
    })
}

fn account_on_pc(s: &Store, v: &Values) -> Result<Value> {
    let pc = place(s, v)?.context(tell(APART))?;
    let args: Vec<String> = LOGIN.iter().map(|arg| (*arg).to_owned()).collect();
    let v = Values::from([("pcSecret".to_owned(), part(v, "pcSecret").to_owned())]);
    let told = run_on(s, &pc, &args, "", &v)?;
    let last = told.output.lines().last().unwrap_or_default();
    let text = match told.code {
        0 => format!("@{last}"),
        4 => say!("gh にログインしていません").to_owned(),
        _ => bail!("{last}"),
    };
    Ok(json!({ "text": text }))
}

pub(crate) fn run(s: &Store, args: &[String], input: &str, v: &Values) -> Result<Told> {
    if let Some(pc) = place(s, v)? {
        return run_on(s, &pc, args, input, v);
    }
    let folder = s
        .path()
        .context(say!("プロファイルを開いてください"))?
        .with_extension("gh");
    fs::create_dir_all(&folder)?;
    let id = part(v, "id").to_owned();
    if !id.is_empty() {
        live().insert(id.clone());
    }
    let reply = asked(&json!({
        "id": id,
        "args": args,
        "input": input,
        "folder": folder.to_string_lossy(),
        "columns": part(v, "columns").parse::<u32>().unwrap_or(0),
        "user": part(v, "account"),
        "secrets": hosts(v),
    }));
    live().remove(&id);
    let reply = reply?;
    let account = if reply["changed"] == true {
        let kept: Hosts = serde_json::from_value(reply["secrets"].clone())?;
        let name = reply["user"]
            .as_str()
            .filter(|user| !user.is_empty())
            .map(str::to_owned)
            .or_else(|| kept.values().flat_map(|users| users.keys()).next().cloned());
        Some(json!({"account":name.unwrap_or_default(),"secret":sealed(&kept)}))
    } else {
        None
    };
    Ok(Told {
        code: reply["code"].as_i64().unwrap_or(1),
        output: explained(reply["output"].as_str().unwrap_or_default().to_owned()),
        links: serde_json::from_value(reply["links"].clone()).unwrap_or_default(),
        account,
    })
}

fn waiting(output: &str) -> Value {
    let code = output
        .split_once(CODE)
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .unwrap_or_default();
    let link = output
        .split_once(CODE)
        .and_then(|(_, rest)| rest.split_whitespace().find(|w| w.starts_with("https://")))
        .unwrap_or_default();
    json!({"output":output,"code":code,"link":link})
}

pub(crate) fn handle(s: &Store, command: &str, v: &Values) -> Result<Value> {
    match command {
        "output" => {
            let id = part(v, "id");
            if let Some(text) = on_pc().get(id) {
                return Ok(waiting(text));
            }
            let running = live().contains(id);
            Ok(waiting(&if running { said(id)? } else { String::new() }))
        }
        "stop" => {
            stop(part(v, "id"))?;
            Ok(json!({}))
        }
        "account" => account_on_pc(s, v),
        "sign_in" => signed_in(run(
            s,
            &["auth", "login", "--web"].map(str::to_owned),
            "",
            &Values::from([("id".to_owned(), part(v, "id").to_owned())]),
        )?),
        _ => bail!(say!("この操作はできません。アプリを更新してください")),
    }
}

fn sign_in_refused(last: &str) -> String {
    say!("GitHub にサインインできません。{last}", last)
}

fn signed_in(told: Told) -> Result<Value> {
    let last = told.output.lines().last().unwrap_or_default().to_owned();
    ensure!(told.code == 0, sign_in_refused(&last));
    told.account.context(say!("GitHub にサインインできません"))
}

pub(crate) fn definition() -> Value {
    let explain = format!(
        "Required for changes. 1-2 plain sentences on what it does and changes, in language {}",
        malakt_words::shown().code()
    );
    json!({
        "name": "gh",
        "description": "GitHub CLI の gh を実行する。args は gh に続く引数を 1 つずつ並べた配列、input は標準入力。リポジトリは -R 所有者/リポジトリ で指定する。一覧と表示はすぐに実行し、ほかの操作は利用者の確認を待つ。",
        "inputSchema": {
            "type": "object",
            "properties": {
                "args": {"type": "array", "items": {"type": "string"}},
                "input": {"type": "string"},
                "explain": {"type": "string", "description": explain}
            },
            "required": ["args"]
        }
    })
}

pub(crate) fn words(args: &Value) -> Result<Vec<String>> {
    let words: Vec<String> = serde_json::from_value(args["args"].clone())
        .context("gh の引数を文字列の配列で指定してください")?;
    ensure!(!words.is_empty(), "gh の引数を指定してください");
    Ok(words)
}

pub(crate) fn line(args: &Value) -> Result<String> {
    let words = words(args)?;
    let quoted = shlex::try_join(words.iter().map(String::as_str))?;
    Ok(format!("gh {quoted}"))
}

fn calls_to_read(args: &[String]) -> bool {
    let mut rest = args.iter();
    let mut method = None;
    let mut fields = Vec::new();
    let mut place = None;
    while let Some(arg) = rest.next() {
        let (name, given) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (arg.as_str(), None),
        };
        let mut value = || given.or_else(|| rest.next().map(String::as_str));
        match name {
            "--paginate" | "--slurp" | "--include" | "-i" | "--silent" | "--verbose" => {}
            "--jq" | "-q" | "--template" | "-t" | "--cache" | "--hostname" | "--preview" | "-p" => {
                value();
            }
            "--method" | "-X" => method = value(),
            "--field" | "-F" | "--raw-field" | "-f" => fields.push(value().unwrap_or_default()),
            _ if name.starts_with('-') || place.is_some() => return false,
            _ => place = Some(name),
        }
    }
    if place.is_some_and(|place| place.trim_matches('/') == "graphql") {
        return fields.iter().any(|field| field.starts_with("query="))
            && fields
                .iter()
                .all(|field| !field.contains("mutation") && !field.contains("=@"));
    }
    method.map_or(fields.is_empty(), |m| m.eq_ignore_ascii_case("GET"))
}

pub(crate) fn reads(args: &[String]) -> bool {
    let writes_a_file = |arg: &String| {
        arg.starts_with("-o") || arg.starts_with("--output") || arg.starts_with("--clobber")
    };
    let waits = |arg: &String| arg.starts_with("--watch");
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["status" | "version" | "help" | "--version" | "--help", ..] => true,
        [.., "--help"] => args[..args.len() - 1]
            .iter()
            .all(|arg| !arg.starts_with('-')),
        ["api", ..] => calls_to_read(&args[1..]),
        [group, step, ..] => {
            READS
                .iter()
                .any(|(name, steps)| *name == group && steps.contains(&step))
                && !args.iter().any(|arg| writes_a_file(arg) || waits(arg))
        }
        _ => false,
    }
}

pub(crate) fn told(told: &Told) -> Value {
    let whole = told.output.chars().count();
    let mut output: String = told.output.chars().take(SHOWN).collect();
    if whole > SHOWN {
        output.push_str(&format!("\n（全 {whole} 文字のうち先頭の {SHOWN} 文字）"));
    }
    json!({"code":told.code,"output":output,"links":told.links})
}

#[cfg(test)]
mod tests;
