mod runtime;
mod shelf;
use crate::manifest::{Manifest, Permission, Place, SettingKind, FILE};
use crate::native::ties;
use anyhow::{bail, ensure, Context, Result};
use malakt_core::{Scope, Store, TaskFilter};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
pub use shelf::{Shelf, ShelfChange, Shelved};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read},
    path::Path,
};
type Values = BTreeMap<String, String>;
const MAX: u64 = 12 * 1024 * 1024;

pub(crate) type Assets = BTreeMap<String, Vec<u8>>;

struct Package {
    manifest: Manifest,
    assets: Assets,
    wasm: Vec<u8>,
    hash: String,
    shelved: Option<Shelved>,
}

impl Package {
    fn run(&self, s: &mut Store, export: &str, input: Value, chat: bool) -> Result<Value> {
        match ties().filter(|_| self.shelved.is_some()) {
            Some(ties) => shelf::run(&*ties, s, &self.hash, export, &input),
            None => runtime::run(s, &self.manifest, &self.wasm, export, input, chat),
        }
    }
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
    let active = active(s)?.into_iter();
    let packs = active.filter(|pkg| pkg.manifest.is_pack());
    Ok(packs.map(|pkg| (pkg.manifest, pkg.assets)).collect())
}

fn package(data: &[u8]) -> Result<Package> {
    let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
    ensure!(zip.len() <= 256, "ファイル数が多すぎます");
    let entry = zip
        .file_names()
        .find(|name| *name == FILE || name.ends_with("/plugin.toml"))
        .context("plugin.toml がありません")?
        .to_string();
    let manifest = parse(&read(zip.by_name(&entry)?, 128 * 1024)?)?;
    let root = entry.trim_end_matches(FILE);
    let mut assets = Assets::new();
    for name in parts(&manifest) {
        let data = read(zip.by_name(&format!("{root}{name}"))?, MAX)?;
        assets.insert(name, data);
    }
    let wasm = match manifest.is_pack() {
        true => Vec::new(),
        false => assets.remove(&manifest.wasm).unwrap_or_default(),
    };
    ensure!(
        manifest.is_pack() || wasm.starts_with(b"\0asm"),
        "Wasm ファイルを確認してください"
    );
    Ok(Package {
        manifest,
        assets,
        wasm,
        hash: format!("{:x}", Sha256::digest(data)),
        shelved: None,
    })
}

fn shelved(shelf: Shelf) -> Result<Vec<Package>> {
    let plugins = shelf.plugins.into_iter().map(|held| {
        Ok(Package {
            manifest: parse(held.toml.as_bytes())?,
            assets: held.assets.clone(),
            wasm: Vec::new(),
            hash: held.hash.clone(),
            shelved: Some(held),
        })
    });
    plugins.collect()
}

fn of_a_pc(s: &Store) -> bool {
    s.path().is_some_and(crate::pc::far::is_far)
}

fn all(s: &Store) -> Result<Vec<Package>> {
    match shelf::shelf(s)? {
        Some(shelf) => shelved(shelf),
        None if of_a_pc(s) => Ok(Vec::new()),
        None => installed(&folder(s)?),
    }
}

fn installed(dir: &Path) -> Result<Vec<Package>> {
    let mut all = vec![Package {
        manifest: parse(include_bytes!(
            "../../../examples/plugins/task-markdown/plugin.toml"
        ))?,
        assets: Assets::new(),
        wasm: include_bytes!("../../../examples/plugins/task-markdown/plugin.wasm").to_vec(),
        hash: "bundled".to_owned(),
        shelved: None,
    }];
    if dir.is_dir() {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().and_then(|s| s.to_str()) != Some("zip") {
                continue;
            }
            let pkg = package(&read(fs::File::open(&path)?, MAX)?)?;
            ensure!(
                path.file_stem() == Some(pkg.hash.as_ref()),
                "プラグインが変更されています"
            );
            all.push(pkg);
            ensure!(
                all.len() <= 16
                    && all.iter().map(|p| p.wasm.len()).sum::<usize>() <= 48 * 1024 * 1024,
                "プラグインが多すぎます"
            );
        }
    }
    Ok(all)
}

fn describe(s: &Store, pkg: &Package) -> Result<Value> {
    let m = &pkg.manifest;
    let settings = match &pkg.shelved {
        Some(held) => held.settings.clone(),
        None => s
            .setting(&format!("mobile.plugin.{}", pkg.hash))?
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or(Value::Null),
    };
    let values = m.values(&settings);
    let mut commands = Vec::new();
    for c in &m.commands {
        commands.push(json!({"id":c.id,"name":c.title,"export":"command","on":if c.on==Place::Task{"task"}else{"workspace"}}));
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
    let fields=m.settings.iter().map(|f|json!({"id":f.id,"name":f.title,"toggle":f.kind==SettingKind::Toggle,"options":f.options,"value":values[&f.id]})).collect::<Vec<_>>();
    Ok(json!({"id":pkg.hash,"enabled":enabled(s,pkg),
    "changed":pkg.shelved.as_ref().is_some_and(|held| held.changed).then_some(CHANGED),"name":m.name,"version":m.version,"folder":m.id,"description":m.description,
    "permissions":m.permissions.iter().map(|p|p.label()).collect::<Vec<_>>(),"commands":commands,"fields":fields,"settings":values}))
}

const CHANGED: &str = "有効にしたあとでファイルが変わりました。もう一度有効にするまで動きません";

fn checked(s: &Store, pkg: &Package, v: &Values) -> Result<Value> {
    let raw: Value = serde_json::from_str(v.get("settings").map_or("", String::as_str))?;
    if let Some(old) = v.get("original") {
        ensure!(
            describe(s, pkg)?["settings"] == serde_json::from_str::<Value>(old)?,
            "設定が変わりました。開き直してください"
        );
    }
    for f in &pkg.manifest.settings {
        f.check(&raw[&f.id]).map_err(anyhow::Error::msg)?;
    }
    Ok(pkg.manifest.values(&raw))
}

fn unpacked(data: &[u8], pkg: &Package) -> Result<Vec<(String, Vec<u8>)>> {
    let mut zip = zip::ZipArchive::new(Cursor::new(data))?;
    let entry = zip
        .file_names()
        .find(|name| *name == FILE || name.ends_with("/plugin.toml"))
        .context("plugin.toml がありません")?
        .to_owned();
    let toml = read(zip.by_name(&entry)?, 128 * 1024)?;
    let mut files = vec![(FILE.to_owned(), toml)];
    for part in parts(&pkg.manifest) {
        let name = part.trim_start_matches("./").to_owned();
        ensure!(
            !name.contains(['\\', ':']) && name.split('/').all(|p| !matches!(p, "" | "." | "..")),
            "フォルダー内のファイルを指定してください"
        );
        let data = pkg.assets.get(&part).unwrap_or(&pkg.wasm).clone();
        files.push((name, data));
    }
    Ok(files)
}

pub(super) fn manage(s: &mut Store, command: &str, v: Values) -> Result<Value> {
    let dir = folder(s)?;
    let mut all = all(s)?;
    let shelved = ties();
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
            let pkg = package(&data)?;
            ensure!(
                all.len() < 16
                    && all.iter().map(|p| p.wasm.len()).sum::<usize>() + pkg.wasm.len()
                        <= 48 * 1024 * 1024,
                "空き容量を確保してください"
            );
            ensure!(
                !all.iter().any(|p| p.manifest.id == pkg.manifest.id),
                "同じ ID のプラグインが登録されています"
            );
            if let Some(ties) = &shelved {
                let files = unpacked(&data, &pkg)?;
                let id = pkg.manifest.id.clone();
                ties.change_shelf(s, ShelfChange::Add { id, files })
                    .map_err(anyhow::Error::msg)?;
                return manage(s, "list", v);
            }
            fs::create_dir_all(&dir)?;
            let dest = dir.join(format!("{}.zip", pkg.hash));
            fs::write(dest.with_extension("tmp"), data)?;
            fs::rename(dest.with_extension("tmp"), dest)?;
            all.push(pkg);
        }
        "add_folder" | "remove_folder" | "default_folder" => {
            let ties = shelved.context("この操作はできません。アプリを更新してください")?;
            let path = get("path").to_owned();
            let change = match command {
                "add_folder" => ShelfChange::AddFolder { path },
                "remove_folder" => ShelfChange::RemoveFolder { path },
                _ => ShelfChange::DefaultFolder {
                    on: get("on") == "true",
                },
            };
            ties.change_shelf(s, change).map_err(anyhow::Error::msg)?;
            return manage(s, "list", v);
        }
        "enable" | "disable" | "remove" | "save" | "run" => {
            let pkg = all
                .iter()
                .find(|p| p.hash == get("id"))
                .context("プラグインが見つかりません")?;
            let m = &pkg.manifest;
            let key = format!("mobile.plugin.{}", pkg.hash);
            let grant = dir.join(format!("{}.enabled", pkg.hash));
            let hash = pkg.hash.clone();
            let change = match command {
                "enable" => Some(ShelfChange::Enable { hash }),
                "disable" => Some(ShelfChange::Disable { hash }),
                "remove" => Some(ShelfChange::Remove { hash }),
                "save" => Some(ShelfChange::Save {
                    settings: checked(s, pkg, &v)?,
                    hash,
                }),
                _ => None,
            };
            if let Some((ties, change)) = shelved.zip(change) {
                ties.change_shelf(s, change).map_err(anyhow::Error::msg)?;
                return manage(s, "list", v);
            }
            if command == "enable" {
                fs::create_dir_all(&dir)?;
                fs::write(grant, [])?;
            } else if command == "disable" {
                if grant.exists() {
                    fs::remove_file(grant)?;
                }
            } else if command == "remove" {
                ensure!(pkg.hash != "bundled", "同梱のプラグインは削除できません");
                if grant.exists() {
                    fs::remove_file(grant)?;
                }
                fs::remove_file(dir.join(format!("{}.zip", pkg.hash)))?;
                s.set_setting(&key, None)?;
                all.retain(|p| p.hash != get("id"));
            } else if command == "save" {
                let settings = checked(s, pkg, &v)?;
                s.set_setting(&key, Some(&settings.to_string()))?;
            } else {
                let details = describe(s, pkg)?;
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
                let run = |s: &mut Store| pkg.run(s, export, input, false);
                result = if m.allows(Permission::Write) && matches!(export, "command" | "tool") {
                    run(s)?
                } else {
                    s.read_only(run)??
                };
            }
        }
        _ => bail!("この操作はできません。アプリを更新してください"),
    }
    let (folders, problems) = match shelf::shelf(s)? {
        Some(shelf) => (shelf.folders, shelf.problems),
        None => (json!([]), Vec::new()),
    };
    let packages = all
        .iter()
        .map(|p| describe(s, p))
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

fn folder(s: &Store) -> Result<std::path::PathBuf> {
    Ok(s.path()
        .context("プロファイルを開いてください")?
        .with_extension("plugins"))
}

fn enabled(s: &Store, pkg: &Package) -> bool {
    if let Some(held) = &pkg.shelved {
        return held.enabled;
    }
    folder(s).is_ok_and(|dir| dir.join(format!("{}.enabled", pkg.hash)).is_file())
}

fn active(s: &Store) -> Result<Vec<Package>> {
    if let Some(shelf) = shelf::shelf(s)? {
        let on = shelved(shelf)?;
        return Ok(on.into_iter().filter(|pkg| enabled(s, pkg)).collect());
    }
    let Ok(dir) = folder(s) else {
        return Ok(vec![]);
    };
    if !dir.is_dir() {
        return Ok(vec![]);
    }
    Ok(installed(&dir)?
        .into_iter()
        .filter(|pkg| enabled(s, pkg))
        .collect())
}

pub(super) fn columns(s: &mut Store, rows: &mut [Value]) -> Result<Vec<String>> {
    let mut faults = vec![];
    if rows.is_empty() {
        return Ok(faults);
    }
    let ids: Vec<Value> = rows.iter().map(|row| row["id"].clone()).collect();
    for pkg in active(s)? {
        let name = &pkg.manifest.name;
        for field in &pkg.manifest.columns {
            let cells = match cells(s, &pkg, &field.id, &ids) {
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
    pkg: &Package,
    column: &str,
    ids: &[Value],
) -> Result<BTreeMap<String, String>> {
    let settings = describe(s, pkg)?["settings"].clone();
    let mut cells = BTreeMap::new();
    for batch in ids.chunks(48) {
        let input = json!({"column":column,"task_ids":batch,"settings":settings});
        let out = s.read_only(|s| pkg.run(s, "column", input, false))??;
        for id in batch.iter().filter_map(Value::as_str) {
            if let Some(cell) = out["values"][id].as_str().filter(|c| !c.is_empty()) {
                ensure!(
                    cell.chars().count() <= 200,
                    "列の文字数が上限を超えています"
                );
                cells.insert(id.to_owned(), cell.to_owned());
            }
        }
    }
    Ok(cells)
}

fn field(s: &mut Store, pkg: &Package, field: &str, id: &str, settings: &Value) -> Result<String> {
    let input = json!({"field":field,"task_id":id,"settings":settings});
    let out = s.read_only(|s| pkg.run(s, "field", input, false))??;
    let markdown = out["markdown"].as_str().unwrap_or_default();
    ensure!(
        markdown.chars().count() <= 100_000,
        "フィールドの文字数が上限を超えています"
    );
    Ok(markdown.to_owned())
}

pub(super) fn details(s: &mut Store, kind: &str, id: &str) -> Result<Value> {
    let mut sections = vec![];
    for pkg in active(s)? {
        let m = &pkg.manifest;
        let info = describe(s, &pkg)?;
        let mut fields = vec![];
        if kind == "task" {
            for part in &m.fields {
                let shown = match field(s, &pkg, &part.id, id, &info["settings"]) {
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
            sections.push(json!({"id":pkg.hash,"name":m.name,"permissions":info["permissions"],"fields":fields,"actions":actions}));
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
    let mut tools = vec![];
    for pkg in active(s)? {
        let m = &pkg.manifest;
        if writable.is_some_and(|flag| flag != m.allows(Permission::Write)) {
            continue;
        }
        for t in &m.tools {
            tools.push(json!({"name":crate::manifest::tool_name(&m.id,&t.name),"description":t.description,"inputSchema":t.input}));
        }
    }
    Ok(tools)
}

pub(super) fn invoke(s: &mut Store, name: &str, args: &Value, read_only: bool) -> Result<Value> {
    let (id, name) =
        crate::manifest::split_tool_name(name).context("ツール名を確認してください")?;
    let pkg = active(s)?
        .into_iter()
        .find(|p| p.manifest.id == id && p.manifest.tools.iter().any(|t| t.name == name))
        .context("プラグインが有効ではありません")?;
    let m = &pkg.manifest;
    let write = m.allows(Permission::Write);
    ensure!(!read_only || !write, "読み取り専用です");
    let input = json!({"tool":name,"args":args,"settings":describe(s,&pkg)?["settings"]});
    let run = |s: &mut Store| pkg.run(s, "tool", input, read_only);
    if write {
        run(s)
    } else {
        s.read_only(run)?
    }
}

pub(super) fn tool_label(s: &Store, name: &str) -> Option<String> {
    let (id, tool) = crate::manifest::split_tool_name(name)?;
    let found = active(s).ok()?.into_iter().find(|p| p.manifest.id == id)?;
    Some(format!("プラグイン「{}」: {tool}", found.manifest.name))
}

pub(super) fn write_identity(s: &Store, name: &str) -> Result<(String, String)> {
    let (id, name) = crate::manifest::split_tool_name(name).context("未対応の操作です")?;
    let pkg = active(s)?
        .into_iter()
        .find(|p| {
            p.manifest.id == id
                && p.manifest.allows(Permission::Write)
                && p.manifest.tools.iter().any(|t| t.name == name)
        })
        .context("有効なプラグインがありません")?;
    let digest = Sha256::digest(json!([pkg.hash, describe(s, &pkg)?["settings"]]).to_string());
    Ok((pkg.manifest.name, format!("{digest:x}")))
}

fn chosen(s: &Store, args: &Value) -> Result<Package> {
    let id = args["plugin_id"].as_str().context("plugin_id が必要です")?;
    let mut all = all(s)?.into_iter();
    all.find(|pkg| pkg.manifest.id == id)
        .with_context(|| format!("プラグイン {id} が見つかりません"))
}

pub(super) fn target(s: &Store, args: &Value) -> Result<String> {
    let name = chosen(s, args)?.manifest.name;
    let part = |key: &str| args[key].as_str().map(str::to_owned);
    let switch = args["enabled"]
        .as_bool()
        .map(|on| if on { "有効" } else { "無効" }.to_owned());
    let part = part("command_id").or_else(|| part("setting_id")).or(switch);
    Ok(part.map_or(name.clone(), |part| format!("{name}: {part}")))
}

pub(super) fn stamp(s: &Store, args: &Value) -> Result<Value> {
    let pkg = chosen(s, args)?;
    Ok(json!([
        pkg.hash,
        enabled(s, &pkg),
        describe(s, &pkg)?["settings"]
    ]))
}

pub(super) fn listed(s: &Store) -> Result<Value> {
    let mut list = Vec::new();
    for pkg in all(s)? {
        let m = &pkg.manifest;
        let values = &describe(s, &pkg)?["settings"];
        let state = match &pkg.shelved {
            Some(held) if held.changed => "changed",
            _ if enabled(s, &pkg) => "on",
            _ => "off",
        };
        let parts = |rows: Vec<(&String, &String)>| -> Value {
            rows.into_iter()
                .map(|(id, title)| json!({"id":id,"title":title}))
                .collect()
        };
        list.push(json!({
            "id":m.id,"name":m.name,"version":m.version,"description":m.description,"state":state,
            "permissions":m.permissions.iter().map(|p| p.code()).collect::<Vec<_>>(),
            "commands":m.commands.iter().map(|c| json!({
                "id":c.id,"title":c.title,"on":if c.on == Place::Task { "task" } else { "workspace" }
            })).collect::<Vec<_>>(),
            "settings":m.settings.iter().map(|f| json!({
                "id":f.id,"title":f.title,"type":kind(f.kind),"options":f.options,"value":values[&f.id]
            })).collect::<Vec<_>>(),
            "fields":parts(m.fields.iter().map(|f| (&f.id, &f.title)).collect()),
            "columns":parts(m.columns.iter().map(|c| (&c.id, &c.title)).collect()),
            "tools":m.tools.iter().map(|t| crate::manifest::tool_name(&m.id, &t.name)).collect::<Vec<_>>(),
        }));
    }
    let problems = shelf::shelf(s)?.map(|shelf| shelf.problems);
    Ok(json!({"plugins":list,"problems":problems.unwrap_or_default()}))
}

fn kind(kind: SettingKind) -> &'static str {
    match kind {
        SettingKind::Text => "text",
        SettingKind::Toggle => "toggle",
        SettingKind::Select => "select",
    }
}

pub(super) fn command(s: &mut Store, args: &Value) -> Result<Value> {
    let pkg = chosen(s, args)?;
    ensure!(enabled(s, &pkg), "プラグインが有効ではありません");
    let id = args["command_id"]
        .as_str()
        .context("command_id が必要です")?;
    let mut commands = pkg.manifest.commands.iter();
    let found = commands.find(|c| c.id == id);
    let on = match found.context("操作が見つかりません")?.on {
        Place::Task => "task_id",
        Place::Workspace => "workspace_id",
    };
    let target = args[on]
        .as_str()
        .with_context(|| format!("{on} が必要です"))?;
    let values = [
        ("id", &*pkg.hash),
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
    let hash = chosen(s, args)?.hash;
    if on {
        return Ok(json!({"approval_shown":true,"go":{"go":"approve_plugin","id":hash}}));
    }
    manage(s, "disable", Values::from([("id".to_owned(), hash)]))?;
    Ok(json!({"plugin_id":args["plugin_id"],"state":"off"}))
}

pub(super) fn set(s: &mut Store, args: &Value) -> Result<Value> {
    let pkg = chosen(s, args)?;
    let id = args["setting_id"]
        .as_str()
        .context("setting_id が必要です")?;
    let mut fields = pkg.manifest.settings.iter();
    let field = fields.find(|f| f.id == id);
    let field = field.with_context(|| format!("設定の項目 {id} はありません"))?;
    let mut value = args.get("value").cloned().context("value が必要です")?;
    if field.kind == SettingKind::Toggle {
        value = match value.as_str() {
            Some("true") => json!(true),
            Some("false") => json!(false),
            _ => value,
        };
    }
    let mut settings = describe(s, &pkg)?["settings"].clone();
    settings[id] = value;
    let values = [("id", pkg.hash.clone()), ("settings", settings.to_string())];
    manage(
        s,
        "save",
        Values::from(values.map(|(key, value)| (key.to_owned(), value))),
    )?;
    listed(s)
}

#[cfg(test)]
mod folder_tests {
    use super::*;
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
        let pack = package(&data).unwrap();
        let values = Values::from([("path".into(), root.display().to_string())]);
        manage(&mut s, "install", values.clone()).unwrap();
        assert!(!enabled(&s, &pack));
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
        let pack = package(&from_folder(root).unwrap()).unwrap();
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
        let id = Values::from([("id".into(), pack.hash.clone())]);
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
        let hash = package(&from_folder(&broken).unwrap()).unwrap().hash;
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
