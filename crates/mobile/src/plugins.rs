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
        json!({"id":pkg.hash,"name":m.name,"version":m.version,"folder":m.id,"description":m.description,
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
        "install" => {
            let data = read(fs::File::open(get("path"))?, MAX)?;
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
        "remove" | "save" | "run" => {
            let pkg = all
                .iter()
                .find(|p| p.hash == get("id"))
                .context("プラグインが見つかりません")?;
            let m = &pkg.manifest;
            let key = format!("mobile.plugin.{}", pkg.hash);
            if command == "remove" {
                ensure!(pkg.hash != "bundled", "同梱のプラグインは削除できません");
                fs::remove_file(dir.join(format!("{}.zip", pkg.hash)))?;
                s.set_setting(&key, None)?;
                all.retain(|p| p.hash != get("id"));
            } else if command == "save" {
                let raw: Value = serde_json::from_str(get("settings"))?;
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
                if c["on"] == "workspace" {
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
                let run = |s: &mut Store| runtime::run(s, m, &pkg.wasm, export, input);
                result = if m.allows(Permission::Write) {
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
        .map(str::to_owned)
        .unwrap_or_else(|| {
            if result.is_null() {
                String::new()
            } else {
                result.to_string()
            }
        });
    Ok(json!({"packages":packages,"task":tasks,"workspace":spaces,"output":output}))
}
