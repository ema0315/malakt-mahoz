use super::{app_tools, history, key, Values};
use crate::gh;
use anyhow::{ensure, Context, Result};
use malakt_core::chats;
use malakt_core::{lock, Actor, Store};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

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

pub(super) fn choices(s: &Store, basic: bool, extended: bool) -> Result<Vec<Value>> {
    let mut options = if basic {
        crate::plugins::write_tools(s)?
    } else {
        vec![]
    };
    options.extend(crate::data_tools::definitions().filter(|t| {
        t["name"].as_str().is_some_and(|n| {
            (basic && title(n).is_some()) || (extended && crate::data_tools::allowed(n, true))
        })
    }));
    if extended {
        options.extend(app_tools::write_definitions());
    }
    Ok(options)
}

pub(super) const ALONE: &str =
    "削除とプラグインと gh の操作、自動実行を有効にする操作は単独で提案してください";

fn digest(value: &Value) -> Value {
    json!(format!("{:x}", Sha256::digest(value.to_string())))
}

fn destructive(name: &str) -> bool {
    name.starts_with("delete_")
        || matches!(
            name,
            "revoke_tickets" | "restore_default_ai_skills" | "forget_for_bot"
        )
}

fn snapshot(s: &Store, name: &str, args: &Value) -> Result<(String, Value)> {
    let id = args["id"].as_str().unwrap_or_default();
    let state = match name {
        "update_workspace" | "delete_workspace" => {
            let w = s.workspace(id)?;
            (w.name.clone(), json!(w))
        }
        "update_workspace_settings" => {
            let w = s.workspace(id)?;
            (w.name.clone(), json!([w, s.task_defaults(id)?]))
        }
        "update_comment" | "delete_comment" => {
            let c = s.comment(id)?;
            (c.body.chars().take(100).collect(), json!(c))
        }
        "delete_task" => {
            let t = s.task(id)?;
            (
                t.title.clone(),
                json!([t, s.comments(id)?, s.attachments(id)?]),
            )
        }
        "delete_artifact" | "restore_artifact_version" => {
            let a = s.artifact(id)?;
            (a.title.clone(), json!(a.updated_at))
        }
        "delete_attachment" => {
            let a = s.attachment(id)?;
            (a.name.clone(), json!(a))
        }
        "update_person" | "delete_person" => {
            let p = s
                .people()?
                .into_iter()
                .find(|p| p.id == id)
                .context("担当者が見つかりません")?;
            (p.name.clone(), json!(p))
        }
        "update_ai_bot" | "delete_ai_bot" | "remember_for_bot" | "forget_for_bot" => {
            let b = s.ai_bot(args["bot_id"].as_str().unwrap_or(id))?;
            (b.name.clone(), json!(b))
        }
        "update_ai_skill" | "delete_ai_skill" => {
            let r = match malakt_core::folders::is_folder(id) {
                true => s.folder_skill(id)?.skill,
                false => s.ai_skill(id)?,
            };
            (r.name.clone(), json!(r))
        }
        "update_schedule" | "delete_schedule" => {
            let r = s.schedule(id)?;
            (r.title.clone(), json!(r))
        }
        "update_routine" | "delete_routine" | "run_routine" => {
            let r = s.routine(id)?;
            (r.name.clone(), json!(r))
        }
        "update_catch_rule" | "delete_catch_rule" => {
            let r = s.catch_rule(id)?;
            (r.name.clone(), json!(r))
        }
        "timer" => (
            "タイマー".to_owned(),
            json!([
                s.timer_state()?,
                s.face(malakt_core::face::Owner::Timer)?.as_str()
            ]),
        ),
        "pomodoro" => {
            let task = args["task_id"]
                .as_str()
                .filter(|id| !id.trim().is_empty())
                .map(|id| s.task(id.trim()))
                .transpose()?;
            let label = task
                .as_ref()
                .map(|t| t.title.clone())
                .unwrap_or_else(|| "ポモドーロ".to_owned());
            (
                label,
                json!([
                    s.pomodoro_timer()?,
                    s.pomodoro_settings()?,
                    s.face(malakt_core::face::Owner::Pomodoro)?.as_str(),
                    task
                ]),
            )
        }
        "issue_ticket" | "revoke_tickets" | "set_repeat" => {
            let t = s.task(
                args["task_id"]
                    .as_str()
                    .context("タスクを指定してください")?,
            )?;
            (t.title.clone(), json!([t, s.repeat(&t.id)?]))
        }
        _ => return Ok((String::new(), Value::Null)),
    };
    Ok((state.0, digest(&state.1)))
}

pub(super) fn batch(s: &Store, actions: &Value) -> Result<Value> {
    let rows = actions
        .as_array()
        .context("変更案を読めませんでした。bot にもう一度頼んでください")?;
    ensure!(!rows.is_empty(), "変更案が空です");
    let text = serde_json::to_string_pretty(actions)?;
    let mut descriptions = vec![];
    let mut stamps = vec![];
    for (index, row) in rows.iter().enumerate() {
        let name = row["tool"]
            .as_str()
            .context("変更案を読めませんでした。bot にもう一度頼んでください")?;
        ensure!(
            (crate::data_tools::allowed(name, true) || app_tools::writes(name))
                && !destructive(name)
                && !app_tools::PLUGINS.contains(&name),
            "{ALONE}"
        );
        let checked = preview(s, name, &row["args"])?;
        ensure!(checked["confirm"] != true, "{ALONE}");
        descriptions.push(format!(
            "{}. {}　{}",
            index + 1,
            checked["label"].as_str().unwrap_or_default(),
            checked["target"].as_str().unwrap_or_default()
        ));
        stamps.push(checked["stamp"].clone());
    }
    Ok(
        json!({"name":"batch","label":format!("まとめて {} 件を実行",rows.len()),"target":descriptions.join("\n"),"stamp":stamps,"args":text}),
    )
}

pub(super) fn preview(s: &Store, name: &str, args: &Value) -> Result<Value> {
    ensure!(
        args.is_object(),
        "変更案を読めませんでした。bot にもう一度頼んでください"
    );
    let text = serde_json::to_string_pretty(args)?;
    if name == "gh" {
        return Ok(
            json!({"name":name,"label":"GitHub を操作","target":gh::line(args)?,"stamp":null,"args":text,"confirm":true}),
        );
    }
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
    } else if app_tools::writes(name) {
        target = app_tools::target(s, name, args)?;
        stamp = app_tools::state(s, name, args)?.map_or(Value::Null, |now| digest(&now));
        let known = malakt_ai::api::tool(malakt_ai::api::Group::App, name);
        let known = known.context("変更案を読めませんでした。bot にもう一度頼んでください")?;
        let first = known.description.split('。').next();
        first.unwrap_or(name).to_owned()
    } else if crate::data_tools::allowed(name, true) {
        (target, stamp) = snapshot(s, name, args)?;
        malakt_ai::api::tool(malakt_ai::api::Group::Data, name)
            .context("変更案を読めませんでした。bot にもう一度頼んでください")?
            .description
            .split('。')
            .next()
            .unwrap_or(name)
            .to_owned()
    } else {
        let (plugin, hash) = crate::plugins::write_identity(s, name)?;
        stamp = json!(hash);
        format!("{plugin}（プラグインに書き込みを許可）")
    };
    let mut proposed = json!({"name":name,"label":label,"target":target,"stamp":stamp,"args":text});
    if destructive(name) {
        proposed["destructive"] = json!(true);
    }
    if destructive(name)
        || app_tools::confirms(name, args)
        || malakt_ai::tools::needs_confirmation(name)
    {
        proposed["confirm"] = json!(true);
    }
    Ok(proposed)
}

fn waiting(s: &Store, id: &str, expected: &Value) -> Result<Value> {
    let chat: Value = serde_json::from_str(&s.setting(&key(id))?.context("会話がありません")?)?;
    ensure!(
        chat["pending"].is_object() && chat["pending"] == *expected,
        "変更案が変わりました。会話を開き直してください"
    );
    Ok(chat)
}

fn decide(
    s: &mut Store,
    id: &str,
    bot: &str,
    expected: &Value,
    approve: bool,
    ran: Option<&gh::Told>,
) -> Result<Value> {
    let mut chat = waiting(s, id, expected)?;
    let mut items = history(s, id, bot)?;
    let answered = |item: &Value| item["k"] == "assistant" && item["at"] == expected["at"];
    let at = items.iter().rposition(answered);
    let at = at.context("回答が更新されています")?;
    let last = &mut items[at];
    let mut result = json!({});
    if approve {
        let name = expected["name"]
            .as_str()
            .context("変更案を読めませんでした。bot にもう一度頼んでください")?;
        let args: Value = serde_json::from_str(
            expected["args"]
                .as_str()
                .context("変更案を読めませんでした。bot にもう一度頼んでください")?,
        )?;
        let mut checked = if name == "batch" {
            batch(s, &args)?
        } else {
            preview(s, name, &args)?
        };
        checked["at"] = last["at"].clone();
        ensure!(
            checked == *expected,
            "対象が変更されています。変更案を取り消してやり直してください"
        );
        let rows = if name == "batch" {
            args.as_array()
                .context("変更案を読めませんでした。bot にもう一度頼んでください")?
                .clone()
        } else {
            vec![json!({"tool":name,"args":args})]
        };
        let mut outputs = vec![];
        let mut jobs = vec![];
        let mut goes = vec![];
        let actor = s.ai_bot(bot)?;
        for row in rows {
            let op = row["tool"]
                .as_str()
                .context("変更案を読めませんでした。bot にもう一度頼んでください")?;
            let params = &row["args"];
            let output = if let Some(ran) = ran {
                gh::told(ran)
            } else if app_tools::writes(op) {
                let made = s.acting(
                    Actor::ai(&actor.name, None).by_bot(&actor.id, &actor.name),
                    |s| app_tools::write(s, op, params),
                )?;
                if made["go"].is_object() {
                    goes.push(made["go"].clone());
                }
                made
            } else if crate::data_tools::allowed(op, true) {
                s.acting(
                    Actor::ai(&actor.name, None).by_bot(&actor.id, &actor.name),
                    |s| crate::data_tools::execute(s, op, params),
                )?
            } else {
                crate::plugins::invoke(s, op, params, false)?
            };
            if op == "create_task" || op == "add_comment" {
                let (key, task) = if op == "create_task" {
                    ("created", output["id"].clone())
                } else {
                    ("comment", params["task_id"].clone())
                };
                if name != "batch" {
                    result[key] = task.clone();
                }
                jobs.push(json!({"id":task,"comment":op=="add_comment"}));
            }
            outputs.push(output);
        }
        result["jobs"] = json!(jobs);
        goes.sort_by_key(|go| go["go"] != "lock");
        result["goes"] = json!(goes);
        result["output"] = json!(if name == "batch" {
            json!(outputs).to_string()
        } else {
            outputs[0].to_string()
        });
    }
    last["said"] = last["t"].clone();
    last["did"] = json!(if approve {
        expected["target"]
            .as_str()
            .filter(|_| expected["name"] == "batch")
            .map(|rows| rows.lines().map(str::to_owned).collect())
            .unwrap_or_else(|| {
                let part = |key: &str| expected[key].as_str().unwrap_or_default();
                vec![format!("{}　{}", part("label"), part("target"))
                    .trim()
                    .to_owned()]
            })
    } else {
        vec![]
    });
    last["t"] = json!(format!(
        "{}\n{}",
        last["t"].as_str().unwrap_or_default(),
        if approve {
            "変更案を実行しました"
        } else {
            "変更案を取り消しました"
        }
    ));
    let turns = chat["turns"].as_array_mut().into_iter().flatten();
    if let Some(turn) = turns.rev().find(|turn| answered(turn)) {
        *turn = last.clone();
    }
    chat["pending"] = Value::Null;
    chat["items"] = json!(items);
    chats::save(s, id, &chat)?;
    let mut index = chats::index(s)?;
    if let Some(row) = index.chats.iter_mut().find(|row| row.id == id) {
        row.preview = chats::preview([&chat["items"][at]].into_iter());
        chats::save_index(s, &index)?;
    }
    result["status"] = chat["items"][at]["t"].clone();
    result["history"] = chat["items"].clone();
    Ok(result)
}

#[cfg(test)]
pub(super) fn review(
    s: &mut Store,
    id: &str,
    bot: &str,
    expected: &Value,
    approve: bool,
) -> Result<Value> {
    settle(s, id, bot, expected, approve, &Values::new())
}

pub(in crate::native) fn settle(
    s: &mut Store,
    id: &str,
    bot: &str,
    expected: &Value,
    approve: bool,
    values: &Values,
) -> Result<Value> {
    let ran = if approve && expected["name"] == "gh" {
        waiting(s, id, expected)?;
        let args: Value = serde_json::from_str(
            expected["args"]
                .as_str()
                .context("変更案を読めませんでした。bot にもう一度頼んでください")?,
        )?;
        let input = args["input"].as_str().unwrap_or_default();
        Some(gh::run(s, &gh::words(&args)?, input, values)?)
    } else {
        None
    };
    let mut result = lock::write_while_unlocked(s, |s| {
        decide(s, id, bot, expected, approve, ran.as_ref())
            .map_err(|e| malakt_core::Error::Invalid(e.to_string()))
    })?;
    if let Some(account) = ran.and_then(|ran| ran.account) {
        result["github"] = account;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::{chat, Values};
    use std::io::Write;

    #[test]
    fn a_skill_in_a_folder_is_turned_off_after_consent() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".agents/skills/q7xk2m");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), "吾輩は猫である。").unwrap();
        let mut s = Store::open_in_memory().unwrap();
        let homes = [malakt_core::folders::Home::at(home.path())];
        s.put_folder_skills(malakt_core::folders::read(&homes));
        let args = json!({"id": "folder:q7xk2m", "enabled": false});
        let shown = preview(&s, "update_ai_skill", &args).unwrap();
        assert!(shown.to_string().contains("q7xk2m"), "{shown}");
        crate::data_tools::execute(&mut s, "update_ai_skill", &args).unwrap();
        assert!(!s.folder_skill("folder:q7xk2m").unwrap().skill.enabled);
    }

    #[test]
    fn additional_tools_and_atomic_batches_require_consent_and_recheck() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("p9w6")).unwrap();
        let bot = s.create_ai_bot("2wtcg", "").unwrap();
        let mut chat = chat::open(&s, &bot.id, None, None, None).unwrap();
        let id = chat["id"].as_str().unwrap().to_owned();
        let mut v: Values = serde_json::from_value(chat["values"].clone()).unwrap();
        v.insert("model".into(), "k27bz".into());
        v.insert("message".into(), "y6kpr".into());
        v.insert("tools".into(), "true".into());
        assert!(chat::respond(&mut s, chat.clone(), v.clone(), |_, _| Ok(
            json!({"tool":"list_artifacts","args":{}}).to_string()
        ))
        .is_err());
        v.insert("expanded_read".into(), "true".into());
        v.insert("expanded_write".into(), "true".into());
        let actions = json!([{"tool":"create_task","args":{"title":"吾輩は猫である。"}},{"tool":"create_task","args":{"title":"名前はまだ無い。"}}]);
        let mut step = 0;
        chat = chat::respond(&mut s, chat, v, |_, body| {
            step += 1;
            assert!(body["messages"][0]["content"]
                .as_str()
                .unwrap()
                .contains("list_artifacts"));
            if step == 1 {
                return Ok(json!({"tool":"list_artifacts","args":{}}).to_string());
            }
            Ok(json!({"changes":actions}).to_string())
        })
        .unwrap();
        assert_eq!(chat["values"]["expanded_read"], "false");
        assert_eq!(chat["values"]["expanded_write"], "false");
        assert!(s.all_tasks().unwrap().is_empty());
        let res = review(&mut s, &id, &bot.id, &chat["pending"], true).unwrap();
        assert_eq!(res["jobs"].as_array().unwrap().len(), 2);
        assert!(res["status"]
            .as_str()
            .unwrap()
            .ends_with("変更案を実行しました"));
        assert!(review(&mut s, &id, &bot.id, &chat["pending"], true).is_err());
        let tasks = s.all_tasks().unwrap();
        assert_eq!(tasks.len(), 2);
        let del = json!({"id":tasks[0].id});
        assert_eq!(
            preview(&s, "delete_task", &del).unwrap()["destructive"],
            true
        );
        assert!(batch(&s, &json!([{"tool":"delete_task","args":del}])).is_err());
        let mut v: Values = serde_json::from_value(chat["values"].clone()).unwrap();
        v.insert("model".into(), "k27bz".into());
        v.insert("message".into(), "y6kpr".into());
        v.insert("propose".into(), "true".into());
        let reopened = chat::open(&s, &bot.id, Some(id.clone()), None, None).unwrap();
        let request = json!({"changes":[actions[0],{"tool":"create_task","args":{}}]});
        let next = chat::respond(&mut s, reopened, v, |_, _| Ok(request.to_string())).unwrap();
        assert!(review(&mut s, &id, &bot.id, &next["pending"], true).is_err());
        assert_eq!(s.all_tasks().unwrap().len(), 2);
        review(&mut s, &id, &bot.id, &next["pending"], false).unwrap();
    }

    fn extended(s: &mut Store, bot: &str, request: Value) -> Value {
        let original = chat::open(s, bot, None, None, None).unwrap();
        let mut values: Values = serde_json::from_value(original["values"].clone()).unwrap();
        values.insert("model".into(), "u29xnc".into());
        values.insert("message".into(), "wp5x3n".into());
        values.insert("expanded_write".into(), "true".into());
        chat::respond(s, original, values, |_, _| Ok(request.to_string())).unwrap()
    }

    #[test]
    fn automatic_runs_are_turned_on_only_by_a_proposal_of_their_own() {
        let s = Store::open_in_memory().unwrap();
        let one = |args: Value| json!([{"tool":"set_ai_settings","args":args}]);
        assert!(batch(&s, &one(json!({"arrange":true}))).is_ok());
        let refused = batch(&s, &one(json!({"auto_run":true}))).unwrap_err();
        assert_eq!(refused.to_string(), ALONE);
        let alone = preview(&s, "set_ai_settings", &json!({"auto_run":true})).unwrap();
        assert_eq!(alone["confirm"], true);
    }

    #[test]
    fn plugins_are_changed_only_by_a_proposal_of_their_own() {
        let s = Store::open_in_memory().unwrap();
        for name in app_tools::PLUGINS {
            let args = json!({"plugin_id":"task-markdown","enabled":false});
            let refused = batch(&s, &json!([{"tool":name,"args":args}])).unwrap_err();
            assert_eq!(refused.to_string(), ALONE);
        }
    }

    #[test]
    fn a_lock_in_a_batch_comes_before_the_moves() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path().join("w4k9tz")).unwrap();
        let bot = s.create_ai_bot("j3v7hd", "").unwrap().id;
        let chat = extended(
            &mut s,
            &bot,
            json!({"changes":[
                {"tool":"open_dialog","args":{"name":"notices"}},
                {"tool":"lock","args":{"action":"lock_now"}}
            ]}),
        );
        let id = chat["id"].as_str().unwrap();
        let done = review(&mut s, id, &bot, &chat["pending"], true).unwrap();
        let goes = done["goes"].as_array().unwrap();
        let goes: Vec<_> = goes.iter().map(|go| go["go"].as_str().unwrap()).collect();
        assert_eq!(goes, ["lock", "dialog"]);
    }

    #[test]
    fn settings_changed_elsewhere_are_kept_until_the_proposal_is_renewed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("k5t8wq");
        let mut s = Store::open(&path).unwrap();
        let bot = s.create_ai_bot("j3v7hd", "").unwrap().id;
        let space = s.create_workspace(None, "n6x2pb").unwrap().id;
        let mut other = Store::open(&path).unwrap();
        app_tools::write(&mut other, "save_theme", &json!({"name":"q7xk2m"})).unwrap();
        for (tool, args, elsewhere) in [
            (
                "set_ai_settings",
                json!({"auto_run":true}),
                ("set_ai_settings", json!({"watch_minutes":180})),
            ),
            (
                "delete_theme",
                json!({"name":"q7xk2m"}),
                ("set_appearance", json!({"mode":"dark"})),
            ),
            (
                "set_workspace_icon",
                json!({"id":space,"color":"teal"}),
                ("set_workspace_icon", json!({"id":space,"color":"blue"})),
            ),
            (
                "set_bot_icon",
                json!({"id":bot,"color":"teal"}),
                ("set_bot_icon", json!({"id":bot,"color":"blue"})),
            ),
            (
                "set_columns",
                json!({"columns":[{"column":"due","shown":false}]}),
                ("set_columns", json!({"order":["comments"]})),
            ),
        ] {
            let change = json!({"tool":tool,"args":args});
            let pending = extended(&mut s, &bot, change.clone());
            let chat = pending["id"].as_str().unwrap();
            app_tools::write(&mut other, elsewhere.0, &elsewhere.1).unwrap();
            let refused = review(&mut s, chat, &bot, &pending["pending"], true);
            assert!(refused.is_err(), "{tool}");
            review(&mut s, chat, &bot, &pending["pending"], false).unwrap();
            let renewed = extended(&mut s, &bot, change);
            let chat = renewed["id"].as_str().unwrap();
            review(&mut s, chat, &bot, &renewed["pending"], true).unwrap();
        }
        assert_eq!(s.workspace(&space).unwrap().color.as_deref(), Some("teal"));
        let now = app_tools::read(&s, "get_ai_settings", &json!({})).unwrap();
        assert_eq!(now["watch_minutes"], "180");
    }

    #[test]
    fn timing_changes_are_not_reads_and_require_review_against_the_same_state() {
        let mut s = Store::open_in_memory().unwrap();
        let bot = s.create_ai_bot("fk4pw", "").unwrap().id;
        for name in ["timer", "pomodoro"] {
            assert!(!crate::data_tools::allowed(name, false));
            assert!(crate::data_tools::allowed(&format!("get_{name}"), false));
            let request = json!({"tool":name,"args":{"action":"start"}});
            let original = chat::open(&s, &bot, None, None, None).unwrap();
            let mut v: Values = serde_json::from_value(original["values"].clone()).unwrap();
            v.insert("model".into(), "vu5gz".into());
            v.insert("message".into(), "x2cb5".into());
            v.insert("expanded_read".into(), "true".into());
            assert!(chat::respond(&mut s, original, v, |_, _| Ok(request.to_string())).is_err());
            let pending = extended(&mut s, &bot, request);
            let id = pending["id"].as_str().unwrap();
            if name == "timer" {
                assert!(s.timer_state().unwrap().since.is_none());
            } else {
                assert!(s.pomodoro_timer().unwrap().since.is_none());
            }
            review(&mut s, id, &bot, &pending["pending"], true).unwrap();
        }
        assert!(s.timer_state().unwrap().since.is_some());
        assert!(s.pomodoro_timer().unwrap().since.is_some());
        let stale = extended(
            &mut s,
            &bot,
            json!({"tool":"timer","args":{"action":"pause"}}),
        );
        s.timer(malakt_core::timer::Op::Reset, malakt_core::now_ms())
            .unwrap();
        assert!(review(
            &mut s,
            stale["id"].as_str().unwrap(),
            &bot,
            &stale["pending"],
            true
        )
        .is_err());
    }

    #[test]
    fn workspace_settings_edited_in_another_window_are_kept_until_the_proposal_is_renewed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("k5t8wq");
        let mut s = Store::open(&path).unwrap();
        let bot = s.create_ai_bot("j3v7hd", "").unwrap().id;
        let ws = s.create_workspace(None, "n6x2pb").unwrap().id;
        let change = json!({"tool":"update_workspace_settings","args":{"id":ws,"priority":"high"}});
        let pending = extended(&mut s, &bot, change.clone());
        let chat = pending["id"].as_str().unwrap();
        let mut other = Store::open(&path).unwrap();
        let mut edited = other.task_defaults(&ws).unwrap();
        edited.description = "名前はまだ無い。".into();
        let edited = other.set_task_defaults(&edited).unwrap();
        assert!(review(&mut s, chat, &bot, &pending["pending"], true).is_err());
        assert_eq!(s.task_defaults(&ws).unwrap(), edited);
        review(&mut s, chat, &bot, &pending["pending"], false).unwrap();
        let renewed = extended(&mut s, &bot, change);
        review(
            &mut s,
            renewed["id"].as_str().unwrap(),
            &bot,
            &renewed["pending"],
            true,
        )
        .unwrap();
        let saved = s.task_defaults(&ws).unwrap();
        assert_eq!(saved.description, "名前はまだ無い。");
        assert_eq!(
            saved.priority,
            Some(malakt_core::view::Priority::High.value())
        );
    }

    #[test]
    fn reviewed_repeat_instructions_and_tickets_commit_together_or_roll_back() {
        let mut s = Store::open_in_memory().unwrap();
        let bot = s.create_ai_bot("h49qb", "").unwrap().id;
        let t = approved(
            &mut s,
            &bot,
            "create_task",
            json!({"title":"吾輩は猫である。"}),
        );
        let id = t["id"].as_str().unwrap();
        let mut actions = json!([
          {"tool":"set_repeat","args":{"task_id":id,"repeat":{"unit":"week","time":"09:00"},"ai_instruction":"名前はまだ無い。"}},
          {"tool":"issue_ticket","args":{"task_id":id}},
          {"tool":"timer","args":{"action":"set","seconds":0}}
        ]);
        let invalid = extended(&mut s, &bot, json!({"changes":actions}));
        let token = invalid["id"].as_str().unwrap();
        assert!(review(&mut s, token, &bot, &invalid["pending"], true).is_err());
        assert_eq!(s.active_ticket_count(id).unwrap(), 0);
        assert!(s.repeat(id).unwrap().is_none());
        review(&mut s, token, &bot, &invalid["pending"], false).unwrap();
        actions[2]["args"]["seconds"] = json!(59);
        let valid = extended(&mut s, &bot, json!({"changes":actions}));
        let result = review(
            &mut s,
            valid["id"].as_str().unwrap(),
            &bot,
            &valid["pending"],
            true,
        )
        .unwrap();
        let out: Value = serde_json::from_str(result["output"].as_str().unwrap()).unwrap();
        let secret = out[1]["ticket"].as_str().unwrap();
        assert_eq!(s.ticket_task(secret).unwrap().id, id);
        assert!(!result["history"].to_string().contains(secret));
        assert_eq!(s.timer_state().unwrap().length, 59);
        assert_eq!(s.repeat(id).unwrap().unwrap().ai, "名前はまだ無い。");
    }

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

    #[test]
    fn a_reviewed_change_names_what_it_changes_and_only_reviewable_tools_are_offered() {
        let mut s = Store::open_in_memory().unwrap();
        let names: Vec<_> = choices(&s, true, false)
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect();
        assert!(names.contains(&"create_task".to_owned()));
        assert!(!names.contains(&"list_tasks".to_owned()));
        let task = s
            .create_task(None, &malakt_core::TaskDraft::titled("q7xk2mvp"))
            .unwrap();
        let comment = s.add_comment(&task.id, None, "吾輩は猫である。").unwrap();
        let person = s.create_person("k3vn8rtc", false).unwrap();
        let ws = s.create_workspace(None, "h3nd8wzr").unwrap();
        let routine = s
            .create_routine(Some(&ws.id), None, "y9fz3wqd", None, "2030-01-01 00:00")
            .unwrap();
        for (name, args, target) in [
            (
                "update_comment",
                json!({"id":comment.id}),
                "吾輩は猫である。",
            ),
            ("update_person", json!({"id":person.id}), "k3vn8rtc"),
            ("delete_routine", json!({"id":routine.id}), "y9fz3wqd"),
            ("set_repeat", json!({"task_id":task.id}), "q7xk2mvp"),
        ] {
            let (shown, stamp) = snapshot(&s, name, &args).unwrap();
            assert_eq!(shown, target, "{name}");
            assert!(stamp.is_string(), "{name}");
        }
    }
}
