use malakt_ai::api::{self, Group};
use malakt_ai::tools;
use malakt_core::{Actor, Store};
use malakt_words::say;
use serde_json::Value;

use crate::run::{run_here, EXPORT_COLUMN, EXPORT_FIELD, EXPORT_WATCH};
use crate::{Found, Permission};

pub fn reads(tool: &str) -> bool {
    tool.starts_with("list_") || tool.starts_with("get_")
}

pub fn granted(found: &Found, export: &str) -> Vec<Permission> {
    let mut permissions = found.manifest.permissions.clone();
    if [EXPORT_FIELD, EXPORT_COLUMN, EXPORT_WATCH].contains(&export) {
        permissions.retain(|p| *p == Permission::Read);
    }
    permissions
}

pub fn allowed(tool: &str, args: &Value, permissions: &[Permission]) -> Result<(), String> {
    let Some(def) = api::tool(Group::Data, tool) else {
        return Err(say!("{tool} というツールはありません", tool));
    };
    if def.in_app_only || def.local_files {
        return Err(say!("{tool} はプラグインからは使えません", tool));
    }
    let need = if reads(tool) {
        Permission::Read
    } else {
        Permission::Write
    };
    if !permissions.contains(&need) {
        return Err(say!(
            "{tool} を使うには、plugin.toml の permissions に \"{need}\" が要ります",
            tool,
            need = need.code()
        ));
    }
    if tools::reads_image_file(tool, args) {
        return Err(say!(
            "{tool} で画像ファイルを読むことは、プラグインからはできません",
            tool
        ));
    }
    let names_folder = |key: &str| args[key].as_str().is_some_and(|p| !p.trim().is_empty());
    if ["folder", "terminal_dir"].into_iter().any(names_folder) {
        return Err(say!(
            "{tool} でフォルダーを指定することは、プラグインからはできません",
            tool
        ));
    }
    Ok(())
}

pub fn call(
    store: &mut Store,
    plugin: &str,
    permissions: &[Permission],
    tool: &str,
    args: &Value,
) -> Result<String, String> {
    allowed(tool, args, permissions)?;
    let people = store.people().map_err(|e| e.to_string())?;
    let author = people.into_iter().find(|p| p.is_self).map(|p| p.id);
    let write = tools::writes(tool);
    if write {
        store.undo_mark().map_err(|e| e.to_string())?;
    }
    let result = store.acting(Actor::plugin(plugin), |store| {
        tools::execute(store, author.as_deref(), tool, args)
    });
    if write {
        store.undo_mark().map_err(|e| e.to_string())?;
    }
    result
}

pub fn run_in(
    store: &mut Store,
    found: &Found,
    approved: &str,
    export: &str,
    input: &Value,
) -> Result<String, String> {
    let permissions = granted(found, export);
    let name = &found.manifest.name;
    run_here(found, approved, export, input, |tool, args| {
        call(store, name, &permissions, tool, args)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plugins_call_only_the_tools_their_permissions_allow() {
        let allowed =
            |tool: &str, permissions: &[Permission]| allowed(tool, &json!({}), permissions);
        let read = [Permission::Read];
        let both = [Permission::Read, Permission::Write];
        assert!(allowed("get_task", &read).is_ok());
        assert!(allowed("list_tasks", &read).is_ok());
        assert!(allowed("update_task", &read)
            .unwrap_err()
            .contains("\"write\""));
        assert!(allowed("update_task", &both).is_ok());
        assert!(allowed("pomodoro", &read).is_err());
        assert!(allowed("get_task", &[Permission::Write]).is_err());
        for tool in [
            "add_attachment",
            "add_schedule_attachment",
            "run_shell",
            "github_fetch",
            "repo_fetch",
        ] {
            assert!(
                allowed(tool, &both).unwrap_err().contains("使えません"),
                "{tool}"
            );
        }
        assert!(allowed("set_panels", &both)
            .unwrap_err()
            .contains("ありません"));
    }

    #[test]
    fn plugins_do_not_read_image_files() {
        let both = [Permission::Read, Permission::Write];
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("q7xk2mvp.svg");
        std::fs::write(&image, "<svg/>").unwrap();
        let bot = |background: String| json!({"id": "k3wz7pqd", "background": background});
        assert!(allowed("update_ai_bot", &bot("tint".into()), &both).is_ok());
        let image = bot(format!("image:{}", image.display()));
        assert!(allowed("update_ai_bot", &image, &both)
            .unwrap_err()
            .contains("プラグインからはできません"));
    }

    #[test]
    fn plugins_do_not_name_folders() {
        let both = [Permission::Read, Permission::Write];
        for tool in ["create_artifact", "update_artifact"] {
            let told = |folder: &str| allowed(tool, &json!({ "folder": folder }), &both);
            assert!(told("").is_ok());
            assert!(told("/q7xk2mvp")
                .unwrap_err()
                .contains("プラグインからはできません"));
        }
        let told = |dir: &str| allowed("update_workspace", &json!({ "terminal_dir": dir }), &both);
        assert!(told("").is_ok());
        assert!(told("/q7xk2mvp").is_err());
    }

    #[test]
    fn a_change_by_a_plugin_is_one_step_to_undo() {
        let mut store = Store::open_in_memory().unwrap();
        let task = store.add_task_in(None, "吾輩は猫である").unwrap();
        let write = [Permission::Write];
        let args = json!({"id": task.id, "title": "名前はまだ無い"});
        call(&mut store, "q7xk2mvp", &write, "update_task", &args).unwrap();
        assert_eq!(store.task(&task.id).unwrap().title, "名前はまだ無い");
        store.undo().unwrap();
        assert_eq!(store.task(&task.id).unwrap().title, "吾輩は猫である");
    }
}
