use crate::manifest::{self, Manifest, Permission, FILE};
use crate::native::ties;
use anyhow::{bail, ensure, Context, Error, Result};
use malakt_core::{Scope, Store, TaskFilter};
use malakt_plugins::discover::Assets;
use malakt_plugins::run::outcome;
use malakt_plugins::shelf::{self, values, values_key, CHANGED};
use malakt_plugins::{
    column_values, field_markdown, permit, tool_result, Found, OfferedTool, Plugins, ShelfChange,
    State, EXPORT_COLUMN, EXPORT_FIELD, EXPORT_TOOL,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
};
type Values = BTreeMap<String, String>;
type Files = Vec<(String, Vec<u8>)>;
const MAX: u64 = 12 * 1024 * 1024;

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
    ensure!(data.len() as u64 <= max, "ファイルが大きすぎます");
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
            "フォルダー内のファイルを指定してください"
        );
        file.push(part);
        ensure!(
            !file.symlink_metadata()?.is_symlink(),
            "リンクを経由したファイルは使えません"
        );
    }
    ensure!(
        file.is_file() && file.canonicalize()?.starts_with(root.canonicalize()?),
        "選んだフォルダー内のファイルが必要です"
    );
    read(fs::File::open(file)?, limit)
}

pub(crate) fn from_folder(root: &Path) -> Result<Vec<u8>> {
    use std::io::Write;
    let raw = selected_file(root, FILE, 128 * 1024)?;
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
    ensure!(data.len() as u64 <= MAX, "フォルダーの容量が大きすぎます");
    Ok(data)
}

fn parts(manifest: &Manifest) -> Vec<String> {
    if !manifest.is_pack() {
        return vec![manifest.wasm.clone()];
    }
    let items = manifest.styles.iter().chain(&manifest.sounds);
    let files = items
        .map(|item| item.file.clone())
        .filter(|f| !f.is_empty());
    let files: std::collections::BTreeSet<String> = files.collect();
    files.into_iter().collect()
}

pub(crate) fn packs(s: &Store) -> Result<Vec<(Manifest, Assets)>> {
    let plugins = plugins(s)?;
    let packs = plugins.active().filter(|p| p.manifest.is_pack());
    Ok(packs
        .map(|p| (p.manifest.clone(), p.assets.clone()))
        .collect())
}

fn package(data: &[u8]) -> Result<(Manifest, Files)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
    ensure!(zip.len() <= 256, "ファイル数が多すぎます");
    let entry = zip
        .file_names()
        .find(|name| *name == FILE || name.ends_with("/plugin.toml"))
        .context("plugin.toml がありません")?
        .to_string();
    let toml = read(zip.by_name(&entry)?, 128 * 1024)?;
    let manifest = parse(&toml)?;
    let root = entry.trim_end_matches(FILE);
    let mut files = vec![(FILE.to_owned(), toml)];
    for part in parts(&manifest) {
        let name = part.trim_start_matches("./").to_owned();
        ensure!(
            !name.contains(['\\', ':']) && name.split('/').all(|p| !matches!(p, "" | "." | "..")),
            "フォルダー内のファイルを指定してください"
        );
        let data = read(zip.by_name(&format!("{root}{part}"))?, MAX)?;
        ensure!(
            manifest.is_pack() || data.starts_with(b"\0asm"),
            "Wasm ファイルを確認してください"
        );
        files.push((name, data));
    }
    Ok((manifest, files))
}

fn of_a_pc(s: &Store) -> bool {
    s.path().is_some_and(crate::pc::far::is_far)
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
    let old = old.context("ファイル名を読めません")?;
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
        let (manifest, files) = package(&read(fs::File::open(path)?, MAX)?)?;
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
        let hash = now.plugin(&id).context("プラグインが見つかりません")?;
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

pub(crate) fn unpack_zips(s: &mut Store) {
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

fn describe(s: &Store, plugins: &Plugins, plugin: &Found) -> Result<Value> {
    let m = &plugin.manifest;
    let state = plugins.state(plugin);
    let values = values(s, plugin).map_err(Error::msg)?;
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
    let fields=m.settings.iter().map(|f|json!({"id":f.id,"name":f.title,"toggle":f.kind==manifest::SettingKind::Toggle,"options":f.options,"value":values[&f.id]})).collect::<Vec<_>>();
    Ok(json!({"id":plugin.hash,"enabled":state==State::On,
    "changed":(state==State::Changed).then_some(CHANGED),"name":m.name,"version":m.version,"folder":m.id,"description":m.description,
    "permissions":m.permissions.iter().map(|p|p.label()).collect::<Vec<_>>(),"commands":commands,"fields":fields,"settings":values}))
}

fn checked(s: &Store, plugin: &Found, v: &Values) -> Result<Value> {
    let raw: Value = serde_json::from_str(v.get("settings").map_or("", String::as_str))?;
    if let Some(old) = v.get("original") {
        ensure!(
            values(s, plugin).map_err(Error::msg)? == serde_json::from_str::<Value>(old)?,
            "設定が変わりました。開き直してください"
        );
    }
    for f in &plugin.manifest.settings {
        f.check(&raw[&f.id]).map_err(anyhow::Error::msg)?;
    }
    Ok(plugin.manifest.values(&raw))
}

pub(super) fn manage(s: &mut Store, command: &str, v: Values) -> Result<Value> {
    let now = plugins(s)?;
    let mut result = Value::Null;
    let get = |key: &str| v.get(key).map_or("", String::as_str);
    match command {
        "list" => {}
        "module_path" => {
            let manifest = parse(&selected_file(Path::new(get("path")), FILE, 128 * 1024)?)?;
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
                "この操作はできません。アプリを更新してください"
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
                    .context("コマンドがありません")?
                    .iter()
                    .find(|c| c["id"] == id && c["export"] == export)
                    .context("操作が見つかりません")?;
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
        _ => bail!("この操作はできません。アプリを更新してください"),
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
                .map(|zip| format!("{} を読み込めません", zip.display())),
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
        json!({"packages":packages,"task":tasks,"workspace":spaces,"output":output,"folders":folders,"problems":problems,"notice":result["notice"],"copy":result["copy"]}),
    )
}

fn folder(s: &Store) -> Option<PathBuf> {
    Some(s.path()?.with_extension("plugins"))
}

pub(super) fn columns(s: &mut Store, rows: &mut [Value]) -> Result<Vec<String>> {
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
                    faults.push(format!(
                        "プラグイン「{name}」の列「{title}」を作れませんでした: {error}"
                    ));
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

pub(super) fn details(s: &mut Store, kind: &str, id: &str) -> Result<Value> {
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
                        let fault =
                            format!("プラグイン「{}」の欄を作れませんでした: {error}", m.name);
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

pub(super) fn tools(s: &Store, read_only: bool) -> Result<Vec<Value>> {
    tool_list(s, read_only.then_some(false))
}

pub(super) fn write_tools(s: &Store) -> Result<Vec<Value>> {
    tool_list(s, Some(true))
}

fn tool_list(s: &Store, writable: Option<bool>) -> Result<Vec<Value>> {
    let tools = plugins(s)?.tools();
    let tools = tools
        .iter()
        .filter(|tool| writable.is_none_or(|flag| flag == tool.writes));
    Ok(tools.map(OfferedTool::mcp).collect())
}

pub(super) fn invoke(s: &mut Store, name: &str, args: &Value, read_only: bool) -> Result<Value> {
    let now = plugins(s)?;
    let (plugin, tool) = now
        .tool(name)
        .with_context(|| format!("{name} というツールはありません"))?;
    now.approved_hash(plugin).map_err(Error::msg)?;
    let write = plugin.manifest.allows(Permission::Write);
    ensure!(!read_only || !write, "読み取り専用です");
    let settings = values(s, plugin).map_err(Error::msg)?;
    let input = json!({"tool":tool,"args":args,"settings":settings});
    let run = |s: &mut Store| run(s, plugin, EXPORT_TOOL, input);
    if write {
        run(s)
    } else {
        s.read_only(run)?
    }
}

pub(super) fn tool_label(s: &Store, name: &str) -> Option<String> {
    plugins(s).ok()?.tool_label(name)
}

pub(super) fn write_identity(s: &Store, name: &str) -> Result<(String, String)> {
    let now = plugins(s)?;
    let (plugin, _) = now
        .tool(name)
        .filter(|(p, _)| p.manifest.allows(Permission::Write))
        .context("有効なプラグインがありません")?;
    let hash = now.approved_hash(plugin).map_err(Error::msg)?;
    let settings = values(s, plugin).map_err(Error::msg)?;
    let digest = Sha256::digest(json!([hash, settings]).to_string());
    Ok((plugin.manifest.name.clone(), format!("{digest:x}")))
}

fn chosen<'a>(plugins: &'a Plugins, args: &Value) -> Result<&'a Found> {
    let id = args["plugin_id"].as_str().context("plugin_id が必要です")?;
    plugins
        .plugin(id)
        .with_context(|| format!("プラグイン {id} が見つかりません"))
}

pub(super) fn target(s: &Store, args: &Value) -> Result<String> {
    let now = plugins(s)?;
    let name = chosen(&now, args)?.manifest.name.clone();
    let part = |key: &str| args[key].as_str().map(str::to_owned);
    let switch = args["enabled"]
        .as_bool()
        .map(|on| if on { "有効" } else { "無効" }.to_owned());
    let part = part("command_id").or_else(|| part("setting_id")).or(switch);
    Ok(part.map_or(name.clone(), |part| format!("{name}: {part}")))
}

pub(super) fn stamp(s: &Store, args: &Value) -> Result<Value> {
    let now = plugins(s)?;
    let plugin = chosen(&now, args)?;
    Ok(json!([
        plugin.hash,
        now.state(plugin) == State::On,
        values(s, plugin).map_err(Error::msg)?
    ]))
}

pub(super) fn listed(s: &Store) -> Result<Value> {
    let mut listed = plugins(s)?.listed(s);
    for (key, sound) in [("styles", false), ("sounds", true)] {
        let choices = crate::studio::choices(s, sound)?.into_iter();
        listed[key] = choices
            .map(|(id, title)| json!({"id":id,"title":title}))
            .collect();
    }
    Ok(listed)
}

pub(super) fn command(s: &mut Store, args: &Value) -> Result<Value> {
    let now = plugins(s)?;
    let plugin = chosen(&now, args)?;
    let id = args["command_id"]
        .as_str()
        .context("command_id が必要です")?;
    let mut commands = plugin.manifest.commands.iter();
    let found = commands.find(|c| c.id == id);
    let on = match found.context("操作が見つかりません")?.on {
        manifest::Place::Task => "task_id",
        manifest::Place::Workspace => "workspace_id",
    };
    let target = args[on]
        .as_str()
        .with_context(|| format!("{on} が必要です"))?;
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

pub(super) fn switch(s: &mut Store, args: &Value) -> Result<Value> {
    let on = args["enabled"]
        .as_bool()
        .context("enabled（true か false）が必要です")?;
    let hash = chosen(&plugins(s)?, args)?.hash.clone();
    if on {
        return Ok(json!({"approval_shown":true,"go":{"go":"approve_plugin","id":hash}}));
    }
    manage(s, "disable", Values::from([("id".to_owned(), hash)]))?;
    Ok(json!({"plugin_id":args["plugin_id"],"state":"off"}))
}

pub(super) fn set(s: &mut Store, args: &Value) -> Result<Value> {
    let now = plugins(s)?;
    let plugin = chosen(&now, args)?;
    let id = args["setting_id"]
        .as_str()
        .context("setting_id が必要です")?;
    let mut fields = plugin.manifest.settings.iter();
    let field = fields.find(|f| f.id == id);
    let field = field.with_context(|| format!("設定の項目 {id} はありません"))?;
    let mut value = args.get("value").cloned().context("value が必要です")?;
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
        fs::write(shelf.join("h3nd8wzr.zip"), from_folder(&made).unwrap()).unwrap();
        for name in ["h3nd8wzr", "bundled"] {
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
        assert!(faults[0].starts_with("プラグイン「t4hz9w」の列「サブタスク」を作れませんでした"));
        assert_eq!(rows[0]["columns"][0]["name"], "サブタスク");
        let sections = details(&mut s, "task", &task.id).unwrap();
        let shown = |own: bool| {
            let mut all = sections.as_array().unwrap().iter();
            all.find(|part| (part["id"] == hash) == own).unwrap()["fields"][0].clone()
        };
        let fault = shown(true)["fault"].as_str().unwrap().to_owned();
        assert!(fault.starts_with("プラグイン「t4hz9w」の欄を作れませんでした"));
        assert!(shown(false)["markdown"].as_str().unwrap().contains("0 / 1"));
    }
}
