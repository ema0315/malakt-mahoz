use super::{history, key};
use anyhow::{ensure, Context, Result};
use malakt_core::{lock, Actor, Store};
use serde_json::{json, Value};

fn title(name: &str) -> Option<&'static str> {
    Some(match name {
        "create_task" => "タスクを追加",
        "update_task" => "タスクを更新",
        "add_comment" => "コメントを追加",
        "set_assignee" => "担当者を設定",
        "set_assignee_done" => "担当者の完了状態を変更",
        "move_task" => "タスクを移動",
        "link_task" => "タスクの所属を変更",
        "create_workspace" => "ワークスペースを追加",
        "create_person" => "担当者を追加",
        "create_artifact" => "アーティファクトを作成",
        "update_artifact" => "アーティファクトを更新",
        _ => return None,
    })
}

pub(super) fn choices(s: &Store) -> Result<Vec<Value>> {
    let mut options = crate::plugins::write_tools(s)?;
    options.extend(
        crate::data_tools::definitions().filter(|t| t["name"].as_str().and_then(title).is_some()),
    );
    Ok(options)
}

pub(super) fn preview(s: &Store, name: &str, args: &Value) -> Result<Value> {
    ensure!(args.is_object(), "変更内容を確認してください");
    let text = serde_json::to_string_pretty(args)?;
    ensure!(
        text.len() <= 32_768,
        "変更案が大きすぎます。内容を分けてください"
    );
    let mut stamp = Value::Null;
    let mut target = String::new();
    let label = if let Some(label) = title(name) {
        let field = match name {
            "update_task" | "move_task" | "link_task" => "id",
            "add_comment" | "set_assignee" | "set_assignee_done" => "task_id",
            "update_artifact" => {
                let file = s.artifact(
                    args["id"]
                        .as_str()
                        .context("アーティファクトを指定してください")?,
                )?;
                stamp = json!(file.updated_at);
                target = file.title;
                ""
            }
            _ => "",
        };
        if !field.is_empty() {
            let task = s.task(args[field].as_str().context("タスクを指定してください")?)?;
            target = task.title;
            stamp = json!(task.updated_at);
        }
        label.to_owned()
    } else {
        let (plugin, hash) = crate::plugins::write_identity(s, name)?;
        stamp = json!(hash);
        format!("{plugin}（プラグインに書き込みを許可）")
    };
    Ok(json!({"name":name,"label":label,"target":target,"stamp":stamp,"args":text}))
}

fn decide(s: &mut Store, id: &str, bot: &str, expected: &Value, approve: bool) -> Result<Value> {
    let mut chat: Value = serde_json::from_str(&s.setting(&key(id))?.context("会話がありません")?)?;
    ensure!(
        chat["pending"].is_object() && chat["pending"] == *expected,
        "変更案が変わりました。会話を開き直してください"
    );
    let mut items = history(s, id, bot)?;
    let last = items.last_mut().context("回答がありません")?;
    ensure!(
        last["k"] == "assistant" && last["at"] == expected["at"],
        "回答が更新されています"
    );
    let mut result = json!({});
    if approve {
        let name = expected["name"]
            .as_str()
            .context("操作を確認してください")?;
        let args: Value = serde_json::from_str(
            expected["args"]
                .as_str()
                .context("引数を確認してください")?,
        )?;
        let mut checked = preview(s, name, &args)?;
        checked["at"] = last["at"].clone();
        ensure!(
            checked == *expected,
            "対象が変更されています。変更案を取り消してやり直してください"
        );
        let actor = Actor::ai(&s.ai_bot(bot)?.name, None);
        let output = if title(name).is_some() {
            s.acting(actor, |s| crate::data_tools::execute(s, name, &args))?
        } else {
            crate::plugins::invoke(s, name, &args, false)?
        };
        if name == "create_task" {
            result["created"] = output["id"].clone();
        }
        if name == "add_comment" {
            result["comment"] = args["task_id"].clone();
        }
        result["output"] = json!(output.to_string());
    }
    last["t"] = json!(format!(
        "{}\n{}",
        last["t"].as_str().unwrap_or_default(),
        if approve {
            "変更案を実行しました"
        } else {
            "変更案を取り消しました"
        }
    ));
    chat["pending"] = Value::Null;
    chat["items"] = json!(items);
    chat["turns"] = chat["items"].clone();
    s.set_setting(&key(id), Some(&chat.to_string()))?;
    let mut index = super::index(s)?;
    if let Some(entry) = index["chats"]
        .as_array_mut()
        .and_then(|entries| entries.iter_mut().find(|v| v["id"] == id))
    {
        entry["preview"] = chat["items"][items.len() - 1]["t"].clone();
        s.set_setting(super::INDEX, Some(&index.to_string()))?;
    }
    result["status"] = chat["items"][items.len() - 1]["t"].clone();
    result["history"] = chat["items"].clone();
    Ok(result)
}

pub(in crate::native) fn review(
    s: &mut Store,
    id: &str,
    bot: &str,
    expected: &Value,
    approve: bool,
) -> Result<Value> {
    Ok(lock::write_while_unlocked(s, |s| {
        decide(s, id, bot, expected, approve)
            .map_err(|e| malakt_core::Error::Invalid(e.to_string()))
    })?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::{chat, Values};
    use std::io::Write;
    fn approved(s: &mut Store, bot: &str, name: &str, args: Value) -> Value {
        let original = chat::open(s, bot, None, None, None).unwrap();
        let mut values: Values = serde_json::from_value(original["values"].clone()).unwrap();
        values.insert("model".into(), "f9u4xt".into());
        values.insert("message".into(), "ty48px".into());
        values.insert("propose".into(), "true".into());
        let next = chat::respond(s, original, values, |_, _| {
            Ok(json!({"tool":name,"args":args}).to_string())
        })
        .unwrap();
        let result = review(s, next["id"].as_str().unwrap(), bot, &next["pending"], true).unwrap();
        serde_json::from_str(result["output"].as_str().unwrap()).unwrap()
    }

    #[test]
    fn reviewed_task_assignment_links_workspaces_and_records_the_comment() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("x6r82k")).unwrap();
        let bot = s.create_ai_bot("t6wy8k", "l4z9pa").unwrap().id;
        let a = approved(&mut s, &bot, "create_workspace", json!({"name":"a0dq87"}));
        let b = approved(&mut s, &bot, "create_workspace", json!({"name":"h3n07f"}));
        let p = approved(
            &mut s,
            &bot,
            "create_person",
            json!({"name":"r1b3ze","workspace_id":a["id"]}),
        );
        let t = approved(
            &mut s,
            &bot,
            "create_task",
            json!({"title":"吾輩は猫である。"}),
        );
        let id = t["id"].as_str().unwrap();
        approved(
            &mut s,
            &bot,
            "move_task",
            json!({"id":id,"workspace_id":a["id"]}),
        );
        approved(
            &mut s,
            &bot,
            "link_task",
            json!({"id":id,"workspace_id":b["id"],"linked":true}),
        );
        approved(
            &mut s,
            &bot,
            "set_assignee",
            json!({"task_id":id,"person":p["id"],"roles":["R"]}),
        );
        approved(
            &mut s,
            &bot,
            "set_assignee_done",
            json!({"task_id":id,"person":p["id"],"done":true}),
        );
        approved(
            &mut s,
            &bot,
            "add_comment",
            json!({"task_id":id,"body":"名前はまだ無い。"}),
        );
        let task = s.task(id).unwrap();
        assert_eq!(task.workspace_id.as_deref(), a["id"].as_str());
        assert!(task.is_in(b["id"].as_str().unwrap()));
        assert_eq!(task.assignee_ids[0], p["id"]);
        assert!(task.assignee_done[0].is_some());
        assert_eq!(s.comments(id).unwrap()[0].body, "名前はまだ無い。");
    }

    #[test]
    fn reviewed_markdown_uses_the_frame_and_the_part_can_be_edited() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("y49h72")).unwrap();
        let bot = s.create_ai_bot("s0ml5r", "q34p9f").unwrap().id;
        let frame = s
            .create_artifact(
                None,
                "y0xv3e",
                malakt_core::artifact::Kind::Html,
                "<article><malakt-slot></malakt-slot></article>",
            )
            .unwrap();
        let file = approved(
            &mut s,
            &bot,
            "create_artifact",
            json!({"title":"t84svl","content":"吾輩は猫である。","kind":"markdown"}),
        );
        assert_eq!(file["frame"]["id"], frame.id);
        let id = file["part"]["id"].as_str().unwrap();
        approved(
            &mut s,
            &bot,
            "update_artifact",
            json!({"id":id,"content":"名前はまだ無い。"}),
        );
        assert_eq!(s.artifact(id).unwrap().body, "名前はまだ無い。");
    }

    #[test]
    fn a_write_plugin_receives_the_reviewed_request_only_after_approval() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("d2ug1w")).unwrap();
        let bot = s.create_ai_bot("h264el", "c0kp9r").unwrap();
        let file = dir.path().join("zuy49n.zip");
        let mut archive = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        archive.start_file("plugin.toml", options).unwrap();
        archive
            .write_all(
                br#"id="x8we3f"
name="p7a2b4"
version="1.0.0"
api=1
permissions=["write"]
[[tools]]
name="o94aks"
description="u52mwp"
[tools.input]
type="object"
[tools.input.properties]"#,
            )
            .unwrap();
        archive.start_file("plugin.wasm", options).unwrap();
        let request = json!({"name":"create_task","args":{"title":"名前はまだ無い。"}}).to_string();
        let stores = request
            .bytes()
            .enumerate()
            .map(|(i, b)| {
                format!("(call $store (i64.add (local.get $p) (i64.const {i})) (i32.const {b}))")
            })
            .collect::<String>();
        let wasm = wat::parse_str(format!(
            r#"(module
            (import "extism:host/env" "alloc" (func $alloc (param i64) (result i64)))
            (import "extism:host/env" "store_u8" (func $store (param i64 i32)))
            (import "extism:host/user" "call_tool" (func $call (param i64) (result i64)))
            (func (export "tool") (result i32) (local $p i64)
              (local.set $p (call $alloc (i64.const {})))
              {stores}
              (drop (call $call (local.get $p)))
              (i32.const 0)))"#,
            request.len()
        ))
        .unwrap();
        archive.write_all(&wasm).unwrap();
        archive.finish().unwrap();
        let installed = crate::plugins::manage(
            &mut s,
            "install",
            Values::from([("path".into(), file.to_string_lossy().to_string())]),
        )
        .unwrap();
        let hash = installed["packages"][1]["id"].as_str().unwrap();
        crate::plugins::manage(
            &mut s,
            "enable",
            Values::from([("id".into(), hash.to_owned())]),
        )
        .unwrap();
        let original = chat::open(&s, &bot.id, None, None, None).unwrap();
        let mut values: Values = serde_json::from_value(original["values"].clone()).unwrap();
        values.insert("model".into(), "e4zyrq".into());
        values.insert("message".into(), "t6m7zx".into());
        values.insert("propose".into(), "true".into());
        let next = chat::respond(&mut s, original, values, |_, body| {
            assert!(body["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("x8we3f__o94aks"));
            Ok(json!({"tool":"x8we3f__o94aks","args":{}}).to_string())
        })
        .unwrap();
        assert!(next["pending"]["label"]
            .as_str()
            .unwrap()
            .contains("p7a2b4"));
        assert!(s
            .tasks(malakt_core::Scope::All, &Default::default())
            .unwrap()
            .is_empty());
        review(
            &mut s,
            next["id"].as_str().unwrap(),
            &bot.id,
            &next["pending"],
            true,
        )
        .unwrap();
        let tasks = s
            .tasks(malakt_core::Scope::All, &Default::default())
            .unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].title, "名前はまだ無い。");
    }
}
