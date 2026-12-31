use crate::manifest::{self, Manifest, Permission, FILE};
use crate::native::ties;
use anyhow::{bail, ensure, Context, Error, Result};
use malakt_core::lock;
use malakt_core::{Scope, Store, TaskFilter};
use malakt_plugins::discover::Assets;
use malakt_plugins::events;
use malakt_plugins::run::outcome;
use malakt_plugins::shelf::{self, values, values_key, CHANGED, REWRITTEN};
use malakt_plugins::{
    column_values, fetch, field_markdown, permit, tool_result, watch_state, Fetched, Found,
    OfferedTool, Plugins, Reply, ShelfChange, State, EXPORT_COLUMN, EXPORT_EVENT, EXPORT_FIELD,
    EXPORT_TOOL, EXPORT_WATCH,
};
use malakt_words::{say, tell};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};
type Values = BTreeMap<String, String>;
type Files = Vec<(String, Vec<u8>)>;
const MAX: u64 = 12 * 1024 * 1024;

pub fn ask(url: &str, accept: &str, max: u64) -> Result<Reply, String> {
    malakt_plugins::net::ask(malakt_caldav::server_roots(), url, accept, max)
}

struct Offered {
    path: Option<PathBuf>,
    token: String,
    fetched: Fetched,
    over: Option<String>,
}

static OFFERED: Mutex<Vec<Offered>> = Mutex::new(Vec::new());

fn offered(s: &Store, token: &str) -> Option<(Fetched, Option<String>)> {
    let all = OFFERED.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = all.iter();
    let one = all.find(|one| one.token == token && one.path.as_deref() == s.path())?;
    Some((one.fetched.clone(), one.over.clone()))
}

fn hold(s: &Store, offer: Option<(Fetched, Option<String>)>) -> String {
    let token = malakt_core::new_id();
    let path = s.path().map(Path::to_path_buf);
    let mut all = OFFERED.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|one| one.path != path);
    all.extend(offer.map(|(fetched, over)| Offered {
        path,
        token: token.clone(),
        fetched,
        over,
    }));
    token
}

type Web<'a> = &'a dyn Fn(&str, &str, u64) -> Result<Reply, String>;

fn look(s: &mut Store, asked: &Values, web: Web) -> Result<Value> {
    let get = |key: &str| asked.get(key).cloned().unwrap_or_default();
    let (id, url, version) = match get("id") {
        hash if hash.is_empty() => (hash, get("url"), get("version")),
        hash => {
            let now = plugins(s)?;
            let found = now.by_hash(&hash).map_err(Error::msg)?;
            let origin = found.origin.clone();
            let origin = origin.context(say!("プラグインが見つかりません"))?;
            let id = found.manifest.id.clone();
            (id, origin.url, origin.version.unwrap_or_default())
        }
    };
    let send = |url: &url::Url, accept: &str, max: u64| web(url.as_str(), accept, max);
    let fetched = fetch(&send, &url, &version).map_err(Error::msg)?;
    let now = plugins(s)?;
    let m = &fetched.manifest;
    let over = shelf::over(&now, &id, &fetched).map_err(Error::msg)?;
    if over.as_ref() == Some(&fetched.origin.hash) {
        let notice = say!("プラグイン「{name}」は最新です", name = m.name);
        let fetched = Box::new(fetched);
        change(s, ShelfChange::Keep { fetched, over })?;
        return Ok(json!({"notice":notice}));
    }
    let old = now.plugin(&m.id).map(|old| &old.manifest);
    let mut offer = about(m);
    offer["folder"] = json!(m.id);
    offer["before"] = json!(old.map(|old| &old.version));
    offer["url"] = json!(fetched.origin.url);
    offer["landed"] = json!(fetched.origin.landed);
    offer["revision"] = json!(fetched.origin.shown_version());
    let allowed = m.permissions.iter().map(|p| {
        let added = old.is_some_and(|old| !old.allows(*p));
        json!({"id":p.code(),"name":p.label(),"added":added})
    });
    offer["permissions"] = allowed.chain(hosts(m, old)).collect();
    offer["id"] = json!(hold(s, Some((fetched, over))));
    Ok(json!({"offer":offer}))
}

fn hosts<'a>(m: &'a Manifest, before: Option<&'a Manifest>) -> impl Iterator<Item = Value> + 'a {
    let lines = m.host_lines(before);
    let added = before.is_some_and(|old| old.sends_files().is_none());
    let sends = m
        .sends_files()
        .map(|name| json!({"id":"net:","name":name,"added":added}));
    lines
        .map(|(host, name, added)| json!({"id":format!("net:{host}"),"name":name,"added":added}))
        .chain(sends)
}

fn keep(s: &mut Store, token: &str) -> Result<Value> {
    let offer = offered(s, token);
    let (fetched, over) = offer.context(say!("プラグインをもう一度取得してください"))?;
    let name = fetched.manifest.name.clone();
    let renews = over.is_some();
    let fetched = Box::new(fetched);
    change(s, ShelfChange::Keep { fetched, over })?;
    hold(s, None);
    let notice = match renews {
        true => say!("プラグイン「{name}」を更新しました", name),
        false => say!("プラグイン「{name}」を追加しました", name),
    };
    Ok(json!({"notice":notice}))
}

pub fn watches(s: &Store) -> Result<Vec<(String, String)>> {
    Ok(plugins(s)?.watches())
}

pub fn watched(s: &mut Store, key: &str) -> Result<Option<String>> {
    let now = plugins(s)?;
    let (plugin, watch) = now.watch(key).map_err(Error::msg)?;
    now.approved_hash(plugin).map_err(Error::msg)?;
    let settings = values(s, plugin).map_err(Error::msg)?;
    let input = json!({"watch":watch,"settings":settings});
    let told = run(s, plugin, EXPORT_WATCH, input)?;
    Ok(told["state"].as_str().map(str::to_owned))
}

pub fn hand_task_events(s: &mut Store) -> Result<()> {
    let now = plugins(s)?;
    let due = lock::write_while_unlocked(s, |s| events::due(s, &now))?;
    for delivery in due {
        let ran = now
            .by_hash(&delivery.hash)
            .map_err(Error::msg)
            .and_then(|plugin| run(s, plugin, EXPORT_EVENT, delivery.input.clone()))
            .map(|_| ())
            .map_err(|e| e.to_string());
        lock::write_while_unlocked(s, |s| events::done(s, &delivery, &ran))?;
    }
    Ok(())
}

fn run(s: &mut Store, plugin: &Found, export: &str, input: Value) -> Result<Value> {
    let text = match ties() {
        Some(ties) => ties.run_plugin(s, &plugin.hash, export, &input),
        None => permit::run_in(s, plugin, &plugin.hash, export, &input),
    };
    let text = text.map_err(Error::msg)?;
    let said = match export {
        EXPORT_FIELD => {
            field_markdown(&text).map(|markdown| json!({"markdown": markdown.unwrap_or_default()}))
        }
        EXPORT_COLUMN => column_values(&text).map(|values| json!({"values": values})),
        EXPORT_WATCH => watch_state(&text).map(|state| json!({"state": state})),
        EXPORT_EVENT => Ok(Value::Null),
        EXPORT_TOOL => tool_result(&text)
            .map(|text| serde_json::from_str(&text).unwrap_or(Value::String(text))),
        _ => outcome(&text).map(|done| {
            let parts = [("notice", done.notice), ("copy", done.copy)].into_iter();
            parts
                .filter_map(|(key, text)| Some((key.to_owned(), Value::String(text?))))
                .collect()
        }),
    };
    said.map_err(Error::msg)
}

fn read(mut file: impl Read, max: u64) -> Result<Vec<u8>> {
    let mut data = vec![];
    file.by_ref().take(max + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= max, say!("ファイルが大きすぎます"));
    Ok(data)
}

fn parse(raw: &[u8]) -> Result<Manifest> {
    Manifest::parse(std::str::from_utf8(raw)?).map_err(anyhow::Error::msg)
}

fn selected_file(root: &Path, name: &str, limit: u64) -> Result<Vec<u8>> {
    let mut file = root.to_path_buf();
    for part in name.trim_start_matches("./").split('/') {
        ensure!(
            !matches!(part, "" | "." | "..") && !part.contains(['\\', ':']),
            say!("フォルダー内のファイルを指定してください")
        );
        file.push(part);
        ensure!(
            !file.symlink_metadata()?.is_symlink(),
            say!("リンクを経由したファイルは使えません")
        );
    }
    ensure!(
        file.is_file() && file.canonicalize()?.starts_with(root.canonicalize()?),
        say!("選んだフォルダー内のファイルが必要です")
    );
    read(fs::File::open(file)?, limit)
}

pub fn from_folder(root: &Path) -> Result<Vec<u8>> {
    use std::io::Write;
    let raw = selected_file(root, FILE, MAX)?;
    let manifest = parse(&raw)?;
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opt =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    out.start_file(FILE, opt)?;
    out.write_all(&raw)?;
    for name in parts(&manifest) {
        out.start_file(&name, opt)?;
        out.write_all(&selected_file(root, &name, MAX)?)?;
    }
    let data = out.finish()?.into_inner();
    ensure!(
        data.len() as u64 <= MAX,
        say!("フォルダーの容量が大きすぎます")
    );
    Ok(data)
}

fn parts(manifest: &Manifest) -> Vec<String> {
    if !manifest.is_pack() {
        return match manifest.wasm_base64 {
            Some(_) => Vec::new(),
            None => vec![manifest.wasm.clone()],
        };
    }
    let files = manifest
        .materials()
        .filter(|item| item.data.is_none())
        .map(|item| item.file.clone())
        .filter(|f| !f.is_empty());
    let files: std::collections::BTreeSet<String> = files.collect();
    files.into_iter().collect()
}

pub fn packs(s: &Store) -> Result<Vec<(Manifest, Assets)>> {
    let plugins = plugins(s)?;
    let packs = plugins.active().filter(|p| p.manifest.is_pack());
    Ok(packs
        .map(|p| (p.manifest.clone(), p.assets.clone()))
        .collect())
}

fn package(data: &[u8]) -> Result<(Manifest, Files)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
    ensure!(zip.len() <= 256, say!("ファイル数が多すぎます"));
    let entry = zip
        .file_names()
        .find(|name| *name == FILE || name.ends_with("/plugin.toml"))
        .context(say!("plugin.toml がありません"))?
        .to_string();
    let toml = read(zip.by_name(&entry)?, MAX)?;
    let manifest = parse(&toml)?;
    let root = entry.trim_end_matches(FILE);
    let mut files = vec![(FILE.to_owned(), toml)];
    for part in parts(&manifest) {
        let name = part.trim_start_matches("./").to_owned();
        ensure!(
            !name.contains(['\\', ':']) && name.split('/').all(|p| !matches!(p, "" | "." | "..")),
            say!("フォルダー内のファイルを指定してください")
        );
        let data = read(zip.by_name(&format!("{root}{part}"))?, MAX)?;
        ensure!(
            manifest.is_pack() || data.starts_with(b"\0asm"),
            say!("Wasm ファイルを確認してください")
        );
        files.push((name, data));
    }
    let assets = files.iter();
    let assets = assets.map(|(name, data)| (name.clone(), data.as_slice().into()));
    malakt_plugins::languages::read(&manifest, &assets.collect()).map_err(Error::msg)?;
    Ok((manifest, files))
}

fn of_a_pc(s: &Store) -> bool {
    s.path().is_some_and(crate::reach::is_far)
}

fn plugins(s: &Store) -> Result<Plugins> {
    if let Some(ties) = ties() {
        return ties.shelf(s).map_err(Error::msg);
    }
    if of_a_pc(s) {
        return Ok(Plugins::default());
    }
    let bundled = Found::bundled(
        include_str!("../../../examples/plugins/task-markdown/plugin.toml"),
        include_bytes!("../../../examples/plugins/task-markdown/plugin.wasm"),
    );
    let bundled = bundled.map_err(Error::msg)?;
    let plugins = shelf::load_own(s, folder(s), vec![bundled]);
    plugins.opened().map_err(Error::msg)
}

pub fn speak(s: &Store, locale: Option<&str>) -> Result<bool> {
    let plugins = plugins(s)?;
    Ok(malakt_plugins::languages::speak(s, &plugins, locale))
}

fn change(s: &mut Store, change: ShelfChange) -> Result<()> {
    let changed = match ties() {
        Some(ties) => ties.change_shelf(s, change),
        None => shelf::change(s, &plugins(s)?, change),
    };
    changed.map_err(Error::msg)
}

fn move_values(s: &mut Store, old: &str, id: &str) -> Result<()> {
    let key = format!("mobile.plugin.{old}");
    if let Some(values) = s.setting(&key)? {
        s.set_setting(&values_key(id), Some(&values))?;
        s.set_setting(&key, None)?;
    }
    Ok(())
}

fn unpack(s: &mut Store, path: &Path) -> Result<()> {
    let old = path.file_stem().and_then(|name| name.to_str());
    let old = old.context(say!("ファイル名を読めません"))?;
    let grant = path.with_extension("enabled");
    let bundled = old == malakt_plugins::discover::BUNDLED;
    let id = if bundled {
        plugins(s)?
            .by_hash(old)
            .map_err(Error::msg)?
            .manifest
            .id
            .clone()
    } else {
        let data = read(fs::File::open(path)?, MAX)?;
        ensure!(
            malakt_core::attachment::hash_of(&data) == old,
            say!("入れたあとに中身が変わっています")
        );
        let (manifest, files) = package(&data)?;
        let id = manifest.id;
        if plugins(s)?.plugin(&id).is_none() {
            let id = id.clone();
            change(s, ShelfChange::Add { id, files })?;
        }
        id
    };
    move_values(s, old, &id)?;
    if grant.is_file() {
        let now = plugins(s)?;
        let hash = now
            .plugin(&id)
            .context(say!("プラグインが見つかりません"))?;
        let hash = hash.hash.clone();
        change(s, ShelfChange::Enable { hash })?;
        fs::rename(&grant, grant.with_extension("enabled.moved"))?;
    }
    if !bundled {
        fs::rename(path, path.with_extension("zip.moved"))?;
    }
    Ok(())
}

fn zips(dir: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let paths = entries.map(|entry| entry.path());
    let mut zips: Vec<_> = paths
        .filter(|path| path.extension().is_some_and(|end| end == "zip"))
        .collect();
    zips.sort();
    zips
}

pub fn unpack_zips(s: &mut Store) {
    let Some(dir) = folder(s).filter(|_| ties().is_none() && !of_a_pc(s)) else {
        return;
    };
    let bundled = dir.join(malakt_plugins::discover::BUNDLED);
    let kept = s.setting("mobile.plugin.bundled").ok().flatten().is_some();
    let mut old = zips(&dir);
    if kept || bundled.with_extension("enabled").is_file() {
        old.push(bundled);
    }
    for path in old {
        if let Err(error) = unpack(s, &path) {
            eprintln!("{}: {error}", path.display());
        }
    }
}

fn about(m: &Manifest) -> Value {
    let mut commands = Vec::new();
    for c in &m.commands {
        commands.push(json!({"id":c.id,"name":c.title,"export":"command","on":c.on.code()}));
    }
    for f in &m.fields {
        commands.push(json!({"id":f.id,"name":f.title,"export":"field","on":"task"}));
    }
    for c in &m.columns {
        commands.push(json!({"id":c.id,"name":c.title,"export":"column","on":"task"}));
    }
    for t in &m.tools {
        commands.push(json!({"id":t.name,"name":t.description,"export":"tool","on":"task","input":t.input.to_string()}));
    }
    let materials = m
        .materials_line()
        .map(|text| json!({"icon":"palette","name":text}));
    let languages = m
        .language_lines()
        .map(|text| json!({"icon":"languages","name":text}));
    let watches = m
        .watches
        .iter()
        .map(|w| json!({"icon":"repeat","name":say!("ルーティンの定期実行「{title}」", title = w.title)}));
    let events = m
        .event_lines()
        .map(|text| json!({"icon":"repeat","name":text}));
    let extras: Vec<Value> = materials
        .into_iter()
        .chain(languages)
        .chain(watches)
        .chain(events)
        .collect();
    json!({"name":m.name,"version":m.version,"description":m.description,"extras":extras,"commands":commands,
    "permissions":m.permissions.iter().map(|p|json!({"id":p.code(),"name":p.label()})).chain(hosts(m,None)).collect::<Vec<_>>()})
}

fn describe(s: &Store, plugins: &Plugins, plugin: &Found) -> Result<Value> {
    let m = &plugin.manifest;
    let state = plugins.state(plugin);
    let values = values(s, plugin).map_err(Error::msg)?;
    let fields=m.settings.iter().map(|f|json!({"id":f.id,"name":f.title,"toggle":f.kind==manifest::SettingKind::Toggle,"options":f.options,"value":values[&f.id]})).collect::<Vec<_>>();
    let changed = match plugin.rewritten() {
        true => REWRITTEN,
        false => CHANGED,
    };
    let mut shown = about(m);
    shown["id"] = json!(plugin.hash);
    shown["enabled"] = json!(state == State::On);
    shown["changed"] = json!((state == State::Changed).then_some(tell(changed)));
    shown["folder"] = json!(m.id);
    shown["online"] = json!(plugin.origin.is_some());
    shown["fields"] = json!(fields);
    shown["settings"] = values;
    Ok(shown)
}

fn checked(s: &Store, plugin: &Found, v: &Values) -> Result<Value> {
    let raw: Value = serde_json::from_str(v.get("settings").map_or("", String::as_str))?;
    if let Some(old) = v.get("original") {
        ensure!(
            values(s, plugin).map_err(Error::msg)? == serde_json::from_str::<Value>(old)?,
            say!("設定が変わりました。開き直してください")
        );
    }
    for f in &plugin.manifest.settings {
        f.check(&raw[&f.id]).map_err(anyhow::Error::msg)?;
    }
    Ok(plugin.manifest.values(&raw))
}

pub fn manage(s: &mut Store, command: &str, v: Values) -> Result<Value> {
    let now = plugins(s)?;
    let mut result = Value::Null;
    let get = |key: &str| v.get(key).map_or("", String::as_str);
    match command {
        "list" => {}
        "fetch" => {
            result = match ties() {
                Some(ties) => look(s, &v, &|url, accept, max| ties.web(url, accept, max))?,
                None => look(s, &v, &ask)?,
            }
        }
        "keep" => result = keep(s, get("id"))?,
        "module_path" => {
            let manifest = parse(&selected_file(Path::new(get("path")), FILE, MAX)?)?;
            return Ok(json!({"files":parts(&manifest)}));
        }
        "install" => {
            let root = Path::new(get("path"));
            let data = if root.is_dir() {
                from_folder(root)?
            } else {
                read(fs::File::open(root)?, MAX)?
            };
            let (manifest, files) = package(&data)?;
            let id = manifest.id;
            change(s, ShelfChange::Add { id, files })?;
        }
        "add_folder" | "remove_folder" | "default_folder" => {
            ensure!(
                ties().is_some(),
                say!("この操作はできません。アプリを更新してください")
            );
            let path = PathBuf::from(get("path"));
            change(
                s,
                match command {
                    "add_folder" => ShelfChange::AddFolder { path },
                    "remove_folder" => ShelfChange::RemoveFolder { path },
                    _ => ShelfChange::DefaultFolder {
                        on: get("on") == "true",
                    },
                },
            )?;
        }
        "enable" | "disable" | "remove" | "save" | "run" => {
            let plugin = now.by_hash(get("id")).map_err(Error::msg)?;
            let m = &plugin.manifest;
            let hash = plugin.hash.clone();
            let asked = match command {
                "enable" => Some(ShelfChange::Enable { hash }),
                "disable" => Some(ShelfChange::Disable { hash }),
                "remove" => Some(ShelfChange::Remove { hash }),
                "save" => Some(ShelfChange::Save {
                    settings: checked(s, plugin, &v)?,
                    hash,
                }),
                _ => None,
            };
            if let Some(asked) = asked {
                change(s, asked)?;
            } else {
                now.approved_hash(plugin).map_err(Error::msg)?;
                let details = describe(s, &now, plugin)?;
                let export = get("export");
                let id = get("command");
                let target = get("target");
                let c = details["commands"]
                    .as_array()
                    .context(say!("コマンドがありません"))?
                    .iter()
                    .find(|c| c["id"] == id && c["export"] == export)
                    .context(say!("操作が見つかりません"))?;
                let mut input = json!({"settings":details["settings"]});
                input[export] = json!(id);
                if export == "tool" && !get("args").trim().is_empty() {
                    input["args"] = serde_json::from_str(get("args"))?;
                } else if c["on"] == "workspace" {
                    input["workspace_id"] = json!(s.workspace(target)?.id);
                } else {
                    let task = s.task(target)?;
                    input["task_id"] = json!(task.id);
                    input["workspace_id"] = json!(task.workspace_id);
                    input["task_ids"] = json!([task.id]);
                    input["args"] = if get("args").trim().is_empty() {
                        json!({"task_id":task.id})
                    } else {
                        serde_json::from_str(get("args"))?
                    };
                }
                let run = |s: &mut Store| run(s, plugin, export, input);
                result = if m.allows(Permission::Write) && matches!(export, "command" | "tool") {
                    run(s)?
                } else {
                    s.read_only(run)??
                };
            }
        }
        _ => bail!(say!("この操作はできません。アプリを更新してください")),
    }
    let now = plugins(s)?;
    let folders = match ties() {
        Some(_) => now.shown_folders(),
        None => Vec::new(),
    };
    let folders: Vec<_> = folders
        .iter()
        .map(|(f, on)| json!({"path":f.path,"from":f.from.code(),"on":on}))
        .collect();
    let problems = now.found.problems.iter();
    let mut problems: Vec<_> = problems
        .map(|p| format!("{}: {}", p.path.display(), p.text))
        .collect();
    if ties().is_none() {
        let left = folder(s).map(|dir| zips(&dir)).unwrap_or_default();
        problems.extend(
            left.iter()
                .map(|zip| say!("{path} を読み込めません", path = zip.display())),
        );
    }
    let packages = now.found.plugins.iter();
    let packages = packages
        .map(|p| describe(s, &now, p))
        .collect::<Result<Vec<_>>>()?;
    let spaces = s
        .workspaces()?
        .iter()
        .map(|w| json!({"id":w.id,"name":w.name}))
        .collect::<Vec<_>>();
    let tasks = s
        .tasks(Scope::All, &TaskFilter::default())?
        .iter()
        .map(|t| json!({"id":t.id,"name":t.title}))
        .collect::<Vec<_>>();
    let output = result["copy"]
        .as_str()
        .or(result["markdown"].as_str())
        .or(result["notice"].as_str())
        .or(result.as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            if result.is_null() {
                String::new()
            } else {
                result.to_string()
            }
        });
    Ok(
        json!({"packages":packages,"task":tasks,"workspace":spaces,"output":output,"folders":folders,"problems":problems,"notice":result["notice"],"copy":result["copy"],"offer":result["offer"]}),
    )
}

fn folder(s: &Store) -> Option<PathBuf> {
    Some(s.path()?.with_extension("plugins"))
}

fn column_fault(name: &str, title: &str, error: &str) -> String {
    say!(
        "プラグイン「{name}」の列「{title}」を作れませんでした: {error}",
        name,
        title,
        error
    )
}

fn field_fault(name: &str, error: &str) -> String {
    say!(
        "プラグイン「{name}」の欄を作れませんでした: {error}",
        name,
        error
    )
}

pub fn columns(s: &mut Store, rows: &mut [Value]) -> Result<Vec<String>> {
    let mut faults = vec![];
    if rows.is_empty() {
        return Ok(faults);
    }
    let ids: Vec<Value> = rows.iter().map(|row| row["id"].clone()).collect();
    for plugin in plugins(s)?.active() {
        let name = &plugin.manifest.name;
        for field in &plugin.manifest.columns {
            let cells = match cells(s, plugin, &field.id, &ids) {
                Ok(cells) => cells,
                Err(error) => {
                    let title = &field.title;
                    faults.push(column_fault(name, title, &error.to_string()));
                    continue;
                }
            };
            for row in &mut *rows {
                let Some(cell) = row["id"].as_str().and_then(|id| cells.get(id)) else {
                    continue;
                };
                let cell = json!({"name":field.title,"value":cell});
                match row["columns"].as_array_mut() {
                    Some(columns) => columns.push(cell),
                    None => row["columns"] = json!([cell]),
                }
            }
        }
    }
    Ok(faults)
}

fn cells(
    s: &mut Store,
    plugin: &Found,
    column: &str,
    ids: &[Value],
) -> Result<BTreeMap<String, String>> {
    let settings = values(s, plugin).map_err(Error::msg)?;
    let mut cells = BTreeMap::new();
    for batch in ids.chunks(48) {
        let input = json!({"column":column,"task_ids":batch,"settings":settings});
        let out = s.read_only(|s| run(s, plugin, EXPORT_COLUMN, input))??;
        for id in batch.iter().filter_map(Value::as_str) {
            if let Some(cell) = out["values"][id].as_str().filter(|c| !c.is_empty()) {
                cells.insert(id.to_owned(), cell.to_owned());
            }
        }
    }
    Ok(cells)
}

fn field(s: &mut Store, plugin: &Found, field: &str, id: &str, settings: &Value) -> Result<String> {
    let input = json!({"field":field,"task_id":id,"settings":settings});
    let out = s.read_only(|s| run(s, plugin, EXPORT_FIELD, input))??;
    Ok(out["markdown"].as_str().unwrap_or_default().to_owned())
}

pub fn task_commands(s: &mut Store) -> Result<Vec<(String, String, String)>> {
    let now = plugins(s)?;
    let mut commands = Vec::new();
    for plugin in now.active() {
        for c in &plugin.manifest.commands {
            if c.on == manifest::Place::Task {
                commands.push((plugin.hash.clone(), c.id.clone(), c.title.clone()));
            }
        }
    }
    Ok(commands)
}

pub fn details(s: &mut Store, kind: &str, id: &str) -> Result<Value> {
    let mut sections = vec![];
    let now = plugins(s)?;
    for plugin in now.active() {
        let m = &plugin.manifest;
        let info = describe(s, &now, plugin)?;
        let mut fields = vec![];
        if kind == "task" {
            for part in &m.fields {
                let shown = match field(s, plugin, &part.id, id, &info["settings"]) {
                    Ok(markdown) if markdown.is_empty() => continue,
                    Ok(markdown) => json!({"id":part.id,"name":part.title,"markdown":markdown}),
                    Err(error) => {
                        let fault = field_fault(&m.name, &error.to_string());
                        json!({"id":part.id,"name":part.title,"markdown":"","fault":fault})
                    }
                };
                fields.push(shown);
            }
        }
        let actions = info["commands"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["on"] == kind && c["export"] == "command")
            .collect::<Vec<_>>();
        if !fields.is_empty() || !actions.is_empty() {
            sections.push(json!({"id":plugin.hash,"name":m.name,"permissions":info["permissions"],"fields":fields,"actions":actions}));
        }
    }
    Ok(json!(sections))
}

pub fn tools(s: &Store, read_only: bool) -> Result<Vec<Value>> {
    tool_list(s, read_only.then_some(false))
}

pub fn write_tools(s: &Store) -> Result<Vec<Value>> {
    tool_list(s, Some(true))
}

fn tool_list(s: &Store, writable: Option<bool>) -> Result<Vec<Value>> {
    let tools = plugins(s)?.tools();
    let tools = tools
        .iter()
        .filter(|tool| writable.is_none_or(|flag| flag == tool.writes));
    Ok(tools.map(OfferedTool::mcp).collect())
}

pub fn invoke(s: &mut Store, name: &str, args: &Value, read_only: bool) -> Result<Value> {
    let now = plugins(s)?;
    let (plugin, tool) = now
        .tool(name)
        .with_context(|| say!("{name} というツールはありません", name))?;
    now.approved_hash(plugin).map_err(Error::msg)?;
    let write = plugin.manifest.changes_things();
    ensure!(!read_only || !write, say!("読み取り専用です"));
    let settings = values(s, plugin).map_err(Error::msg)?;
    let input = json!({"tool":tool,"args":args,"settings":settings});
    let run = |s: &mut Store| run(s, plugin, EXPORT_TOOL, input);
    if write {
        run(s)
    } else {
        s.read_only(run)?
    }
}

pub fn tool_label(s: &Store, name: &str) -> Option<String> {
    plugins(s).ok()?.tool_label(name)
}

fn chosen<'a>(plugins: &'a Plugins, args: &Value) -> Result<&'a Found> {
    let id = args["plugin_id"]
        .as_str()
        .context(say!("plugin_id が必要です"))?;
    plugins
        .plugin(id)
        .with_context(|| say!("プラグイン {id} が見つかりません", id))
}

pub fn listed(s: &Store) -> Result<Value> {
    let mut listed = plugins(s)?.listed(s);
    for (key, sound) in [("styles", false), ("sounds", true)] {
        let choices = crate::studio::choices(s, sound)?.into_iter();
        listed[key] = choices
            .map(|(id, title)| json!({"id":id,"title":title}))
            .collect();
    }
    Ok(listed)
}

pub fn command(s: &mut Store, args: &Value) -> Result<Value> {
    let now = plugins(s)?;
    let plugin = chosen(&now, args)?;
    let id = args["command_id"]
        .as_str()
        .context(say!("command_id が必要です"))?;
    let mut commands = plugin.manifest.commands.iter();
    let found = commands.find(|c| c.id == id);
    let on = match found.context(say!("操作が見つかりません"))?.on {
        manifest::Place::Task => "task_id",
        manifest::Place::Workspace => "workspace_id",
    };
    let target = args[on]
        .as_str()
        .with_context(|| say!("{key} が必要です", key = on))?;
    let values = [
        ("id", &*plugin.hash),
        ("command", id),
        ("export", "command"),
        ("target", target),
    ];
    let values = values.map(|(key, value)| (key.to_owned(), value.to_owned()));
    let done = manage(s, "run", Values::from(values))?;
    Ok(json!({"notice":done["notice"],"copied":done["copy"]}))
}

pub fn switch(s: &mut Store, args: &Value) -> Result<Value> {
    let on = args["enabled"]
        .as_bool()
        .context(say!("enabled（true か false）が必要です"))?;
    let hash = chosen(&plugins(s)?, args)?.hash.clone();
    if on {
        return Ok(json!({"approval_shown":true,"go":{"go":"approve_plugin","id":hash}}));
    }
    manage(s, "disable", Values::from([("id".to_owned(), hash)]))?;
    Ok(json!({"plugin_id":args["plugin_id"],"state":"off"}))
}

pub fn set(s: &mut Store, args: &Value) -> Result<Value> {
    let now = plugins(s)?;
    let plugin = chosen(&now, args)?;
    let id = args["setting_id"]
        .as_str()
        .context(say!("setting_id が必要です"))?;
    let mut fields = plugin.manifest.settings.iter();
    let field = fields.find(|f| f.id == id);
    let field = field.with_context(|| say!("設定の項目 {id} はありません", id))?;
    let mut value = args
        .get("value")
        .cloned()
        .context(say!("value が必要です"))?;
    if field.kind == manifest::SettingKind::Toggle {
        value = match value.as_str() {
            Some("true") => json!(true),
            Some("false") => json!(false),
            _ => value,
        };
    }
    shelf::set_value(s, plugin, id, value).map_err(Error::msg)?;
    listed(s)
}

#[cfg(test)]
mod folder_tests {
    use super::*;

    fn kept(s: &Store) -> String {
        plugins(s).unwrap().plugin("q7xk2mvp").unwrap().hash.clone()
    }

    #[test]
    fn plugins_kept_as_zips_move_to_folders_with_their_state_and_settings() {
        let dir = tempfile::tempdir().unwrap();
        let made = dir.path().join("made");
        fs::create_dir(&made).unwrap();
        let body = include_str!("../../../examples/plugins/task-markdown/plugin.toml")
            .replace("id = \"task-markdown\"", "id = \"q7xk2mvp\"");
        fs::write(made.join(FILE), body).unwrap();
        fs::write(made.join("plugin.wasm"), b"\0asm").unwrap();
        let mut s = Store::open(dir.path().join("k3vn8rtc")).unwrap();
        let shelf = folder(&s).unwrap();
        fs::create_dir(&shelf).unwrap();
        let data = from_folder(&made).unwrap();
        let own = malakt_core::attachment::hash_of(&data);
        fs::write(shelf.join(format!("{own}.zip")), data).unwrap();
        for name in [own.as_str(), "bundled"] {
            fs::write(shelf.join(format!("{name}.enabled")), []).unwrap();
            let key = format!("mobile.plugin.{name}");
            s.set_setting(&key, Some(r#"{"due":false}"#)).unwrap();
        }
        unpack_zips(&mut s);
        let now = plugins(&s).unwrap();
        assert_eq!(now.active().count(), 2);
        for plugin in now.active() {
            assert_eq!(values(&s, plugin).unwrap()["due"], false);
        }
        assert!(zips(&shelf).is_empty());
        let hash = kept(&s);
        change(&mut s, ShelfChange::Remove { hash }).unwrap();
        unpack_zips(&mut s);
        assert_eq!(plugins(&s).unwrap().active().count(), 1);
    }

    fn values_of(pairs: &[(&str, &str)]) -> Values {
        let owned = pairs.iter();
        owned
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn a_plugin_from_a_url_is_kept_off_after_the_warning_and_updated_from_the_same_url() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("k3vn8rtc")).unwrap();
        let url = "https://q7xk2mvp.example/w5c8hz.toml";
        let toml = |version: &str, permissions: &str| {
            format!("id = \"q7xk2mvp\"\nname = \"t4hz9w\"\nversion = \"{version}\"\napi = 1\npermissions = [{permissions}]\nwasm_base64 = \"AGFzbQ==\"\n")
        };
        let ask = |s: &mut Store, values: &[(&str, &str)], body: &str| {
            let web = |_: &str, _: &str, _: u64| {
                Ok(Reply {
                    status: 200,
                    location: None,
                    body: body.into(),
                })
            };
            look(s, &values_of(values), &web)
        };
        let first = toml("1", "\"read\"");
        let said = ask(&mut s, &[("url", url)], &first).unwrap();
        let offer = &said["offer"];
        assert_eq!(offer["url"], url);
        assert_eq!(offer["before"], Value::Null);
        assert_eq!(offer["permissions"][0]["added"], false);
        assert!(plugins(&s).unwrap().plugin("q7xk2mvp").is_none());

        let token = offer["id"].as_str().unwrap().to_owned();
        let said = manage(&mut s, "keep", values_of(&[("id", &token)])).unwrap();
        assert_eq!(said["notice"], "プラグイン「t4hz9w」を追加しました");
        assert!(manage(&mut s, "keep", values_of(&[("id", &token)])).is_err());
        let row = |said: &Value| {
            let mut rows = said["packages"].as_array().unwrap().iter();
            rows.find(|row| row["folder"] == "q7xk2mvp")
                .unwrap()
                .clone()
        };
        let kept = row(&said);
        assert_eq!(kept["enabled"], false);
        assert_eq!(kept["online"], true);

        let hash = kept["id"].as_str().unwrap();
        manage(&mut s, "enable", values_of(&[("id", hash)])).unwrap();
        let said = ask(&mut s, &[("id", hash)], &first).unwrap();
        assert_eq!(said["notice"], "プラグイン「t4hz9w」は最新です");
        let next = toml("2", "\"read\", \"write\"");
        let said = ask(&mut s, &[("id", hash)], &next).unwrap();
        let offer = &said["offer"];
        assert_eq!(offer["before"], "1");
        assert_eq!(offer["permissions"][0]["added"], false);
        assert_eq!(offer["permissions"][1]["added"], true);
        let token = offer["id"].as_str().unwrap();
        let said = manage(&mut s, "keep", values_of(&[("id", token)])).unwrap();
        assert_eq!(said["notice"], "プラグイン「t4hz9w」を更新しました");
        assert_eq!(row(&said)["version"], "2");
        assert_eq!(row(&said)["enabled"], true);
    }

    #[test]
    fn folder_import_takes_only_the_module_and_manifest_and_starts_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let body = include_str!("../../../examples/plugins/task-markdown/plugin.toml")
            .replace("task-markdown", "j4uaqv");
        fs::write(root.join(FILE), body).unwrap();
        fs::write(
            root.join("plugin.wasm"),
            include_bytes!("../../../examples/plugins/task-markdown/plugin.wasm"),
        )
        .unwrap();
        fs::write(root.join("v9cd"), b"xc787").unwrap();
        let data = from_folder(root).unwrap();
        assert_eq!(zip::ZipArchive::new(Cursor::new(&data)).unwrap().len(), 2);
        let mut s = Store::open(root.join("t5vgx")).unwrap();
        let values = Values::from([("path".into(), root.display().to_string())]);
        manage(&mut s, "install", values.clone()).unwrap();
        let now = plugins(&s).unwrap();
        assert_eq!(now.state(now.plugin("j4uaqv").unwrap()), State::Off);
        assert!(manage(&mut s, "install", values).is_err());
        assert!(selected_file(root, "../v9cd", MAX).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("v9cd"), root.join("f8e6")).unwrap();
            assert!(selected_file(root, "f8e6", MAX).is_err());
        }
    }

    #[test]
    fn a_setting_of_a_plugin_is_kept_from_the_word_of_a_tool() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let body = include_str!("../../../examples/plugins/task-markdown/plugin.toml")
            .replace("id = \"task-markdown\"", "id = \"q7xk2mvp\"");
        fs::write(root.join(FILE), body).unwrap();
        fs::write(
            root.join("plugin.wasm"),
            include_bytes!("../../../examples/plugins/task-markdown/plugin.wasm"),
        )
        .unwrap();
        let mut s = Store::open(root.join("k3vn8rtc")).unwrap();
        let path = Values::from([("path".into(), root.display().to_string())]);
        manage(&mut s, "install", path).unwrap();
        let args = json!({"plugin_id":"q7xk2mvp","setting_id":"due","value":"false"});
        let said = set(&mut s, &args).unwrap();
        assert!(said["styles"].is_array(), "{said}");
        let now = plugins(&s).unwrap();
        let plugin = now.plugin("q7xk2mvp").unwrap();
        assert_eq!(values(&s, plugin).unwrap()["due"], false);
    }

    #[test]
    fn a_task_shows_the_field_of_a_plugin_that_has_no_command() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let body = include_str!("../../../examples/plugins/task-markdown/plugin.toml")
            .replace("id = \"task-markdown\"", "id = \"q7xk2mvp\"");
        let commands = body.find("[[commands]]").unwrap();
        let settings = body.find("[[settings]]").unwrap();
        let body = format!("{}{}", &body[..commands], &body[settings..]);
        fs::write(root.join(FILE), body).unwrap();
        fs::write(
            root.join("plugin.wasm"),
            include_bytes!("../../../examples/plugins/task-markdown/plugin.wasm"),
        )
        .unwrap();
        let mut s = Store::open(root.join("k3vn8rtc")).unwrap();
        let task = s.add_task_in(None, "吾輩は猫である").unwrap();
        s.create_task(
            None,
            &malakt_core::TaskDraft {
                parent_id: Some(task.id.clone()),
                ..malakt_core::TaskDraft::titled("名前はまだ無い")
            },
        )
        .unwrap();
        let path = Values::from([("path".into(), root.display().to_string())]);
        manage(&mut s, "install", path).unwrap();
        let id = Values::from([("id".into(), kept(&s))]);
        manage(&mut s, "enable", id).unwrap();
        let sections = details(&mut s, "task", &task.id).unwrap();
        assert_eq!(sections.as_array().unwrap().len(), 1, "{sections}");
        assert_eq!(sections[0]["actions"], json!([]));
        assert_eq!(sections[0]["fields"][0]["id"], "progress");
    }

    #[test]
    fn a_plugin_that_fails_tells_so_beside_the_tasks_and_the_others_still_show() {
        let dir = tempfile::tempdir().unwrap();
        let broken = dir.path().join("broken");
        fs::create_dir(&broken).unwrap();
        let body = include_str!("../../../examples/plugins/task-markdown/plugin.toml")
            .replace("id = \"task-markdown\"", "id = \"q7xk2mvp\"")
            .replace("name = \"Markdown でコピー\"", "name = \"t4hz9w\"");
        fs::write(broken.join(FILE), body).unwrap();
        let calls = ["command", "field", "column", "tool"]
            .map(|name| format!(r#"(func (export "{name}") (result i32) unreachable)"#));
        let wasm = wat::parse_str(format!("(module {})", calls.concat())).unwrap();
        fs::write(broken.join("plugin.wasm"), wasm).unwrap();
        let mut s = Store::open(dir.path().join("k3vn8rtc")).unwrap();
        let task = s.add_task_in(None, "吾輩は猫である").unwrap();
        s.create_task(
            None,
            &malakt_core::TaskDraft {
                parent_id: Some(task.id.clone()),
                ..malakt_core::TaskDraft::titled("名前はまだ無い")
            },
        )
        .unwrap();
        let path = Values::from([("path".into(), broken.display().to_string())]);
        manage(&mut s, "install", path).unwrap();
        let hash = kept(&s);
        for id in [hash.clone(), "bundled".into()] {
            manage(&mut s, "enable", Values::from([("id".into(), id)])).unwrap();
        }
        let mut rows = [json!({"id":task.id,"columns":[]})];
        let faults = columns(&mut s, &mut rows).unwrap();
        assert_eq!(faults.len(), 1);
        assert!(faults[0].starts_with(&column_fault("t4hz9w", "サブタスク", "")));
        assert_eq!(rows[0]["columns"][0]["name"], "サブタスク");
        let sections = details(&mut s, "task", &task.id).unwrap();
        let shown = |own: bool| {
            let mut all = sections.as_array().unwrap().iter();
            all.find(|part| (part["id"] == hash) == own).unwrap()["fields"][0].clone()
        };
        let fault = shown(true)["fault"].as_str().unwrap().to_owned();
        assert!(fault.starts_with(&field_fault("t4hz9w", "")));
        assert!(shown(false)["markdown"].as_str().unwrap().contains("0 / 1"));
    }

    #[test]
    fn a_tool_of_a_plugin_answers_with_the_checklist_of_the_task() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let body = include_str!("../../../examples/plugins/task-markdown/plugin.toml")
            .replace("id = \"task-markdown\"", "id = \"q7xk2mvp\"");
        fs::write(root.join(FILE), body).unwrap();
        fs::write(
            root.join("plugin.wasm"),
            include_bytes!("../../../examples/plugins/task-markdown/plugin.wasm"),
        )
        .unwrap();
        let mut s = Store::open(root.join("k3vn8rtc")).unwrap();
        let path = root.display().to_string();
        manage(&mut s, "install", values_of(&[("path", &path)])).unwrap();
        let hash = kept(&s);
        manage(&mut s, "enable", values_of(&[("id", &hash)])).unwrap();
        let task = s.add_task_in(None, "吾輩は猫である。").unwrap().id;
        let name = manifest::tool_name("q7xk2mvp", "checklist");
        let said = invoke(&mut s, &name, &json!({"task_id": task}), true).unwrap();
        let markdown = said["markdown"].as_str().unwrap();
        assert!(markdown.contains("吾輩は猫である。"), "{markdown}");
    }

    #[test]
    fn an_offer_of_a_profile_stays_while_another_profile_is_offered_a_plugin() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = Store::open(dir.path().join("k3vn8rtc")).unwrap();
        let mut second = Store::open(dir.path().join("t4hz9wqm")).unwrap();
        let offered = |s: &mut Store| {
            let web = |_: &str, _: &str, _: u64| {
                Ok(Reply {
                    status: 200,
                    location: None,
                    body: "id = \"q7xk2mvp\"\nname = \"t4hz9w\"\nversion = \"1\"\napi = 1\npermissions = [\"read\"]\nwasm_base64 = \"AGFzbQ==\"\n".into(),
                })
            };
            let url = [("url", "https://q7xk2mvp.example/w5c8hz.toml")];
            let said = look(s, &values_of(&url), &web).unwrap();
            said["offer"]["id"].as_str().unwrap().to_owned()
        };
        let token = offered(&mut first);
        offered(&mut second);
        let said = manage(&mut first, "keep", values_of(&[("id", &token)])).unwrap();
        assert_eq!(said["notice"], "プラグイン「t4hz9w」を追加しました");
    }

    struct Watching(Plugins);

    impl crate::native::Ties for Watching {
        fn discover(
            &self,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<malakt_caldav::http::Discovery, String> {
            Err("k3vn8rtc".into())
        }
        fn secret(&self, _: &str, _: &str) -> Result<String, String> {
            Err("k3vn8rtc".into())
        }
        fn keep(&self, _: &str, _: Option<&str>) -> Result<(), String> {
            Ok(())
        }
        fn password(&self, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn keep_password(&self, _: &str, _: Option<&str>) -> Result<(), String> {
            Ok(())
        }
        fn shelf(&self, _: &Store) -> Result<Plugins, String> {
            Ok(self.0.clone())
        }
        fn change_shelf(&self, _: &mut Store, _: ShelfChange) -> Result<(), String> {
            Ok(())
        }
        fn run_plugin(&self, _: &mut Store, _: &str, _: &str, _: &Value) -> Result<String, String> {
            Ok(r#"{"state":"w5hk8d"}"#.into())
        }
    }

    #[test]
    fn the_state_a_watch_of_a_plugin_tells_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let body = "id = \"q7xk2mvp\"\nname = \"t4hz9w\"\nversion = \"1\"\napi = 1\n[[watches]]\nid = \"k3vn8rtc\"\ntitle = \"b8nq3v\"\n";
        fs::write(root.join(FILE), body).unwrap();
        fs::write(
            root.join("plugin.wasm"),
            include_bytes!("../../../examples/plugins/task-markdown/plugin.wasm"),
        )
        .unwrap();
        let mut s = Store::open(root.join("m5zx82")).unwrap();
        let path = Values::from([("path".into(), root.display().to_string())]);
        manage(&mut s, "install", path).unwrap();
        let hash = kept(&s);
        manage(&mut s, "enable", values_of(&[("id", &hash)])).unwrap();
        let shelf = Watching(plugins(&s).unwrap());
        let told = crate::native::tied(std::sync::Arc::new(shelf), || {
            watched(&mut s, "q7xk2mvp/k3vn8rtc")
        });
        assert_eq!(told.unwrap().as_deref(), Some("w5hk8d"));
    }
}
