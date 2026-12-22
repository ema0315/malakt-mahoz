mod runtime;
use crate::manifest::{Manifest, Permission, Place, SettingKind, FILE};
use anyhow::{bail, ensure, Context, Result};
use malakt_core::{Scope, Store, TaskFilter};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read},
    path::Path,
};
type Values = BTreeMap<String, String>;
const MAX: u64 = 12 * 1024 * 1024;

struct Package {
    manifest: Manifest,
    wasm: Vec<u8>,
    hash: String,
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

fn from_folder(root: &Path) -> Result<Vec<u8>> {
    use std::io::Write;
    let raw = selected_file(root, FILE, 128 * 1024)?;
    let manifest = parse(&raw)?;
    let wasm = selected_file(root, &manifest.wasm, MAX)?;
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opt =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    out.start_file(FILE, opt)?;
    out.write_all(&raw)?;
    out.start_file(&manifest.wasm, opt)?;
    out.write_all(&wasm)?;
    let data = out.finish()?.into_inner();
    ensure!(data.len() as u64 <= MAX, "フォルダーの容量が大きすぎます");
    Ok(data)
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
    let path = format!("{}{}", entry.trim_end_matches(FILE), manifest.wasm);
    let wasm = read(zip.by_name(&path)?, MAX)?;
    ensure!(
        wasm.starts_with(b"\0asm"),
        "Wasm ファイルを確認してください"
    );
    Ok(Package {
        manifest,
        wasm,
        hash: format!("{:x}", Sha256::digest(data)),
    })
}

fn installed(dir: &Path) -> Result<Vec<Package>> {
    let mut all = vec![Package {
        manifest: parse(include_bytes!(
            "../../../examples/plugins/task-markdown/plugin.toml"
        ))?,
        wasm: include_bytes!("../../../examples/plugins/task-markdown/plugin.wasm").to_vec(),
        hash: "bundled".to_owned(),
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
    let settings = s
        .setting(&format!("mobile.plugin.{}", pkg.hash))?
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or(Value::Null);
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
    Ok(
        json!({"id":pkg.hash,"enabled":enabled(s,pkg),"name":m.name,"version":m.version,"folder":m.id,"description":m.description,
    "permissions":m.permissions.iter().map(|p|p.label()).collect::<Vec<_>>(),"commands":commands,"fields":fields,"settings":values}),
    )
}

pub(super) fn manage(s: &mut Store, command: &str, v: Values) -> Result<Value> {
    let dir = s
        .path()
        .context("プロファイルを開いてください")?
        .with_extension("plugins");
    let mut all = installed(&dir)?;
    let mut result = Value::Null;
    let get = |key: &str| v.get(key).map_or("", String::as_str);
    match command {
        "list" => {}
        "module_path" => {
            let manifest = parse(&selected_file(Path::new(get("path")), FILE, 128 * 1024)?)?;
            return Ok(json!({"wasm":manifest.wasm}));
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
            fs::create_dir_all(&dir)?;
            let dest = dir.join(format!("{}.zip", pkg.hash));
            fs::write(dest.with_extension("tmp"), data)?;
            fs::rename(dest.with_extension("tmp"), dest)?;
            all.push(pkg);
        }
        "enable" | "disable" | "remove" | "save" | "run" => {
            let pkg = all
                .iter()
                .find(|p| p.hash == get("id"))
                .context("プラグインが見つかりません")?;
            let m = &pkg.manifest;
            let key = format!("mobile.plugin.{}", pkg.hash);
            let grant = dir.join(format!("{}.enabled", pkg.hash));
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
                let raw: Value = serde_json::from_str(get("settings"))?;
                if let Some(old) = v.get("original") {
                    ensure!(
                        describe(s, pkg)?["settings"] == serde_json::from_str::<Value>(old)?,
                        "設定が変わりました。開き直してください"
                    );
                }
                for f in &m.settings {
                    f.check(&raw[&f.id]).map_err(anyhow::Error::msg)?;
                }
                s.set_setting(&key, Some(&m.values(&raw).to_string()))?;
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
                let run = |s: &mut Store| runtime::run(s, m, &pkg.wasm, export, input, false);
                result = if m.allows(Permission::Write) && matches!(export, "command" | "tool") {
                    run(s)?
                } else {
                    s.read_only(run)??
                };
            }
        }
        _ => bail!("不明な操作です"),
    }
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
        json!({"packages":packages,"task":tasks,"workspace":spaces,"output":output,"notice":result["notice"],"copy":result["copy"]}),
    )
}

fn folder(s: &Store) -> Result<std::path::PathBuf> {
    Ok(s.path()
        .context("プロファイルを開いてください")?
        .with_extension("plugins"))
}

fn enabled(s: &Store, pkg: &Package) -> bool {
    folder(s).is_ok_and(|dir| dir.join(format!("{}.enabled", pkg.hash)).is_file())
}

fn active(s: &Store) -> Result<Vec<Package>> {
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

pub(super) fn columns(s: &mut Store, rows: &mut [Value]) -> Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    for pkg in active(s)? {
        let m = &pkg.manifest;
        let settings = describe(s, &pkg)?["settings"].clone();
        for field in &m.columns {
            for batch in rows.chunks_mut(48) {
                let ids = batch.iter().map(|t| &t["id"]).collect::<Vec<_>>();
                let input = json!({"column":field.id,"task_ids":ids,"settings":settings});
                let out =
                    s.read_only(|s| runtime::run(s, m, &pkg.wasm, "column", input, false))??;
                for row in &mut *batch {
                    let Some(id) = row["id"].as_str() else {
                        continue;
                    };
                    if let Some(cell) = out["values"][id].as_str().filter(|c| !c.is_empty()) {
                        ensure!(
                            cell.chars().count() <= 200,
                            "列の文字数が上限を超えています"
                        );
                        let mut columns = row["columns"]
                            .take()
                            .as_array()
                            .cloned()
                            .unwrap_or_default();
                        columns.push(json!(format!("{}　{cell}", field.title)));
                        row["columns"] = json!(columns);
                    }
                }
            }
        }
    }
    Ok(())
}

pub(super) fn details(s: &mut Store, kind: &str, id: &str) -> Result<Value> {
    let mut sections = vec![];
    for pkg in active(s)? {
        let m = &pkg.manifest;
        let info = describe(s, &pkg)?;
        let mut fields = vec![];
        if kind == "task" {
            for field in &m.fields {
                let input = json!({"field":field.id,"task_id":id,"settings":info["settings"]});
                let out =
                    s.read_only(|s| runtime::run(s, m, &pkg.wasm, "field", input, false))??;
                if let Some(markdown) = out["markdown"].as_str().filter(|md| !md.is_empty()) {
                    ensure!(
                        markdown.chars().count() <= 100_000,
                        "フィールドの文字数が上限を超えています"
                    );
                    fields.push(json!({"id":field.id,"name":field.title,"markdown":markdown}));
                }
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
    let run = |s: &mut Store| runtime::run(s, m, &pkg.wasm, "tool", input, read_only);
    if write {
        run(s)
    } else {
        s.read_only(run)?
    }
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
}
