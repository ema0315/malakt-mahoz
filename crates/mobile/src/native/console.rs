use super::{chat, documents, Scope, Store, TaskFilter, Value};
use anyhow::{ensure, Context, Result};
use serde_json::json;

const HELP:&str="programs　登録した外部コマンド\nrun 名前 引数　WASI を実行（パイプ入力可）\ntasks　タスク一覧\nshow ID　タスクの詳細\nadd タイトル　タスクを追加\nspaces　ワークスペース\npeople　担当者\nfiles　アーティファクト\ncat ID　本文を表示\nusage　端末内の会話数と返信数\ntools　利用できるツール\nツール名 JSON　任意のツールの実行\nclear　画面を消去\necho 文字列　文字列を出力\nstdin　入力を出力\n出力の絞り込み　| grep [-i] 検索語　| head 件数　| tail 件数　| sort [-r]　| uniq　| count　| wc -l";

fn pipeline(line: &str) -> Vec<&str> {
    let mut start = 0;
    let mut quoted = None;
    let mut escaped = false;
    let mut commands = Vec::new();
    for (i, c) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' && quoted != Some('\'') {
            escaped = true;
            continue;
        }
        if let Some(q) = quoted {
            if c == q {
                quoted = None;
            }
        } else if c == '"' || (c == '\'' && (i == 0 || line[..i].ends_with(' '))) {
            quoted = Some(c);
        } else if c == '|' && line[..i].ends_with(' ') && line[i + 1..].starts_with(' ') {
            commands.push(line[start..i].trim());
            start = i + 1;
        }
    }
    commands.push(line[start..].trim());
    commands
}

fn argument(input: &str) -> &str {
    for q in ['"', '\''] {
        if let Some(v) = input.strip_prefix(q).and_then(|v| v.strip_suffix(q)) {
            return v;
        }
    }
    input
}

pub(super) fn run(s: &mut Store, line: &str, input: &str) -> Result<Value> {
    ensure!(line.len() <= 16384, "コマンドが長すぎます");
    let mut parts = pipeline(line.trim()).into_iter();
    let command = parts.next().unwrap_or_default();
    let (name, rest) = command.split_once(' ').unwrap_or((command, ""));
    let rest = rest.trim();
    let mut created = String::new();
    let mut changed = false;
    let mut text = match name {
        "help" | "" => HELP.to_owned(),
        "echo" => argument(rest).to_owned(),
        "stdin" => input.to_owned(),
        "programs" => crate::programs::manage(s, "list", "", "")?["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["id"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        "run" => crate::programs::run(s, rest, input)?,
        "tasks" | "ls" => s
            .tasks(Scope::All, &TaskFilter::default())?
            .iter()
            .map(|t| format!("{}  {}  {}", t.id, t.status.label(), t.title))
            .collect::<Vec<_>>()
            .join("\n"),
        "spaces" => s
            .workspaces()?
            .iter()
            .map(|w| format!("{}  {}", w.id, w.name))
            .collect::<Vec<_>>()
            .join("\n"),
        "people" => s
            .people()?
            .iter()
            .map(|w| format!("{}  {}", w.id, w.name))
            .collect::<Vec<_>>()
            .join("\n"),
        "files" => documents::list(s)?
            .iter()
            .map(|a| {
                format!(
                    "{}  {}",
                    a["id"].as_str().unwrap_or_default(),
                    a["name"].as_str().unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
        "cat" => s.artifact(rest)?.body,
        "show" => serde_json::to_string_pretty(&s.task(rest)?)?,
        "usage" => {
            let chats = chat::list(s)?;
            let mut replies = 0;
            for c in &chats {
                if let Some(raw) =
                    s.setting(&format!("ai.chat.{}", c["id"].as_str().unwrap_or_default()))?
                {
                    let v: Value = serde_json::from_str(&raw)?;
                    replies += v["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|m| m["k"] == "assistant")
                        .count();
                }
            }
            format!("この端末の会話 {} 件　返信 {} 件", chats.len(), replies)
        }
        _ => {
            let (tool, params) = match name {
                "add" => ("create_task", json!({"title":rest})),
                "tools" => ("help", json!({})),
                _ => (
                    name,
                    if rest.is_empty() {
                        json!({})
                    } else {
                        serde_json::from_str(rest)?
                    },
                ),
            };
            changed = !(tool.starts_with("get_") || tool.starts_with("list_") || tool == "help");
            ensure!(
                !changed || parts.clone().next().is_none(),
                "変更するコマンドは単独で実行してください"
            );
            let mut out = if crate::manifest::split_tool_name(tool).is_some() {
                crate::plugins::invoke(s, tool, &params, false)?
            } else {
                crate::mcp::execute(s, tool, &params)?
            };
            if tool == "help" {
                out.as_array_mut()
                    .context("ツール一覧を開けません")?
                    .extend(crate::plugins::tools(s, false)?);
            }
            if tool == "create_task" {
                created = out["id"].as_str().unwrap_or_default().into();
            }
            serde_json::to_string_pretty(&out)?
        }
    };
    for part in parts {
        let (op, arg) = part.split_once(' ').unwrap_or((part, ""));
        text = match op {
            "run" => crate::programs::run(s, arg, &text)?,
            "count" => text.lines().count().to_string(),
            "wc" if arg == "-l" => text.lines().count().to_string(),
            "sort" if arg.is_empty() || arg == "-r" => {
                let mut lines = text.lines().collect::<Vec<_>>();
                lines.sort_unstable();
                if arg == "-r" {
                    lines.reverse();
                }
                lines.join("\n")
            }
            "uniq" => {
                let mut lines = text.lines().collect::<Vec<_>>();
                lines.dedup();
                lines.join("\n")
            }
            "tail" => {
                let lines = text.lines().collect::<Vec<_>>();
                let skip = lines.len().saturating_sub(arg.parse().unwrap_or(10));
                lines[skip..].join("\n")
            }
            "grep" if arg.starts_with("-i ") => {
                let term = argument(&arg[3..]).to_lowercase();
                text.lines()
                    .filter(|line| line.to_lowercase().contains(&term))
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            "grep" => text
                .lines()
                .filter(|l| l.contains(argument(arg)))
                .collect::<Vec<_>>()
                .join("\n"),
            "head" => text
                .lines()
                .take(arg.parse().unwrap_or(10))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => anyhow::bail!(
                "絞り込みは grep、head、tail、sort、uniq、count、wc -l、run が使えます"
            ),
        };
    }
    if text.len() > 200_000 {
        text.truncate(text.floor_char_boundary(200_000));
        text.push_str("\n…");
    }
    Ok(json!({"output":text,"changed":changed,"created":created}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn console_shares_the_profile_and_rejects_unknown_programs() {
        let mut s = Store::open_in_memory().unwrap();
        let reply = run(&mut s, "add 9x7ztq", "").unwrap();
        assert_eq!(
            s.task(reply["created"].as_str().unwrap()).unwrap().title,
            "9x7ztq"
        );
        assert_eq!(
            run(&mut s, "tasks | grep 9x7ztq | count", "").unwrap()["output"],
            "1"
        );
        assert_eq!(
            run(&mut s, r#"echo "g8w | ph4" | grep -i "W | P""#, "").unwrap()["output"],
            "g8w | ph4"
        );
        assert_eq!(
            run(&mut s, "stdin | sort | uniq | tail 2", "う\nい\nあ\nう").unwrap()["output"],
            "い\nう"
        );
        assert_eq!(
            run(&mut s, "stdin | sort -r | head 2 | wc -l", "a\nb\nc").unwrap()["output"],
            "2"
        );
        assert_eq!(pipeline(r#"create_task {"title":"g8w | ph4"}"#).len(), 1);
        assert!(run(&mut s, "add f6vv89 | k68vr2", "").is_err());
        assert!(run(&mut s, "e7ub42", "").is_err());
        assert_eq!(s.all_tasks().unwrap().len(), 1);
    }
}
