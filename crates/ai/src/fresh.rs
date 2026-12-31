use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use malakt_core::artifact::Kind;
use malakt_core::Store;
use serde_json::{json, Value};

use crate::wire::{ToolCall, Turn};

pub const HEAD: &str = "\n\n（アプリからの知らせ: 書き換えられたアーティファクト）\n";

const GUIDE: &str = "After the bot read or wrote them, the user or something else rewrote the following artifacts. Work from their current content, not the earlier one. For ones without content, read the current content with get_artifact before working. Ones with staged true were exported earlier with stage_files. To give a CLI the current content, export them again with stage_files.";

enum Seen {
    Body(String),
    Version(i64),
}

#[derive(Default)]
struct Known {
    bodies: BTreeMap<String, Seen>,
    staged: BTreeSet<String>,
}

impl Known {
    fn read(&mut self, turns: &[Turn]) {
        let mut calls: HashMap<&str, ToolCall> = HashMap::new();
        for turn in turns {
            match turn {
                Turn::Assistant { calls: made, .. } => {
                    for call in made {
                        calls.insert(call.id.as_str(), crate::toolbox::unwrap(call));
                    }
                }
                Turn::Tool {
                    id,
                    output,
                    is_error: false,
                    ..
                } => {
                    if let Some(call) = calls.get(id.as_str()) {
                        self.saw(call, output);
                    }
                }
                Turn::User(text) => self.told(text),
                Turn::Tool { .. } | Turn::Files(_) => {}
            }
        }
    }

    fn saw(&mut self, call: &ToolCall, output: &str) {
        let args = &call.args;
        let out: Option<Value> = serde_json::from_str(output).ok();
        let asked = args["id"].as_str().unwrap_or_default().to_owned();
        match call.name.as_str() {
            "get_artifact" if args["path"].as_str().is_none_or(|p| p.trim().is_empty()) => {
                let Some(out) = out else {
                    match clipped_version(output) {
                        Some(version) => self.bodies.insert(asked, Seen::Version(version)),
                        None => self.bodies.remove(&asked),
                    };
                    return;
                };
                self.page(&out);
                for part in out["parts"].as_array().into_iter().flatten() {
                    self.page(part);
                }
            }
            "create_artifact" => {
                let (Some(out), Some(content)) = (out, written(args)) else {
                    return;
                };
                let made = match out.get("part") {
                    Some(part) => part,
                    None => &out,
                };
                if let Some(id) = made["id"].as_str() {
                    self.bodies
                        .insert(id.to_owned(), Seen::Body(content.to_owned()));
                }
            }
            "update_artifact" => {
                let folder = args["folder"]
                    .as_str()
                    .is_some_and(|f| !f.trim().is_empty());
                let edits = crate::tools::artifact_edits(args).ok().flatten();
                let versions = out.as_ref().and_then(|out| {
                    Some((out["previous_version"].as_i64()?, out["version"].as_i64()?))
                });
                if let (Some(Seen::Version(seen)), false, None) =
                    (self.bodies.get(&asked), folder, written(args))
                {
                    if let Some((_, version)) = versions.filter(|(previous, _)| previous == seen) {
                        self.bodies.insert(asked, Seen::Version(version));
                    }
                    return;
                }
                match (written(args), edits, folder) {
                    (_, _, true) => {
                        self.bodies.remove(&asked);
                    }
                    (Some(content), _, false) => {
                        self.bodies.insert(asked, Seen::Body(content.to_owned()));
                    }
                    (None, Some(edits), false) => {
                        let after = match self.bodies.get(&asked) {
                            Some(Seen::Body(before)) => {
                                crate::tools::edited_artifact(before, &edits).ok()
                            }
                            Some(Seen::Version(_)) | None => None,
                        };
                        match after {
                            Some(after) => self.bodies.insert(asked, Seen::Body(after)),
                            None => self.bodies.remove(&asked),
                        };
                    }
                    (None, None, false) => {}
                }
            }
            "delete_artifact" => {
                self.bodies.remove(&asked);
            }
            crate::tools::STAGE_FILES => {
                let Some(out) = out else { return };
                for entry in out["artifacts"].as_array().into_iter().flatten() {
                    if let Some(id) = entry["id"].as_str() {
                        self.staged.insert(id.to_owned());
                    }
                }
            }
            _ => {}
        }
    }

    fn page(&mut self, out: &Value) {
        let Some(id) = out["id"].as_str() else { return };
        match out["content"].as_str() {
            Some(content) => self
                .bodies
                .insert(id.to_owned(), Seen::Body(content.to_owned())),
            None => self.bodies.remove(id),
        };
    }

    fn told(&mut self, text: &str) {
        let Some(at) = text.find(HEAD) else { return };
        let rest = &text[at + HEAD.len()..];
        let rest = rest.strip_prefix(GUIDE).unwrap_or(rest).trim_start();
        let Some(Ok(Value::Array(entries))) = serde_json::Deserializer::from_str(rest)
            .into_iter::<Value>()
            .next()
        else {
            return;
        };
        for entry in &entries {
            self.page(entry);
        }
    }
}

fn clipped_version(output: &str) -> Option<i64> {
    let at = output.rfind("\"version\":")?;
    let rest = output[at + "\"version\":".len()..].trim_start();
    let end = rest
        .char_indices()
        .find(|&(ix, c)| !(c.is_ascii_digit() || (ix == 0 && c == '-')))
        .map_or(rest.len(), |(ix, _)| ix);
    rest[..end].parse().ok()
}

fn written(args: &Value) -> Option<&str> {
    let lone = args["folder"].as_str().is_none_or(|f| f.trim().is_empty())
        && args.get("parts").is_none_or(|p| match p {
            Value::Null => true,
            Value::Array(parts) => parts.is_empty(),
            Value::String(text) => text.trim().is_empty(),
            _ => false,
        });
    args["content"]
        .as_str()
        .filter(|content| !content.is_empty() && lone)
}

pub fn without_contents(text: &str) -> Cow<'_, str> {
    let Some(at) = text.find(HEAD) else {
        return Cow::Borrowed(text);
    };
    let Some(open) = text[at..].find("\n[").map(|open| at + open + 1) else {
        return Cow::Borrowed(text);
    };
    let mut read = serde_json::Deserializer::from_str(&text[open..]).into_iter::<Value>();
    let Some(Ok(Value::Array(mut entries))) = read.next() else {
        return Cow::Borrowed(text);
    };
    let end = open + read.byte_offset();
    for entry in &mut entries {
        if let Some(entry) = entry.as_object_mut() {
            entry.remove("content");
        }
    }
    Cow::Owned(format!(
        "{}{}{}",
        &text[..open],
        Value::Array(entries),
        &text[end..]
    ))
}

pub fn note(store: &Store, turns: &[Turn]) -> Option<String> {
    let mut known = Known::default();
    known.read(turns);
    let mut entries = Vec::new();
    for (id, seen) in &known.bodies {
        let Ok(now) = store.artifact(id) else {
            continue;
        };
        let changed = match seen {
            Seen::Body(body) => now.kind != Kind::Composed && now.body != *body,
            Seen::Version(version) => store
                .artifact_stamp(id)
                .ok()
                .flatten()
                .is_some_and(|stamp| stamp != *version),
        };
        if !changed {
            continue;
        }
        let mut entry = json!({
            "id": now.id,
            "title": now.title,
            "kind": now.kind.as_str(),
        });
        if now.kind != Kind::Composed && now.body.chars().count() <= crate::MAX_TOOL_OUTPUT_CHARS {
            entry["content"] = json!(now.body);
        }
        if known.staged.contains(id) {
            entry["staged"] = json!(true);
        }
        entries.push(entry);
    }
    if entries.is_empty() {
        return None;
    }
    Some(format!("{HEAD}{GUIDE}\n{}\n", Value::Array(entries)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_text_of_a_rewritten_artifact_is_left_out_and_its_id_is_kept() {
        let told =
            format!("q7xk2mvp{HEAD}{GUIDE}\n[{{\"content\":\"zr4n8wdc\",\"id\":\"h5tq9bsm\"}}]\n");
        assert_eq!(
            without_contents(&told),
            format!("q7xk2mvp{HEAD}{GUIDE}\n[{{\"id\":\"h5tq9bsm\"}}]\n")
        );
    }

    use super::*;
    use malakt_core::artifact::Patch;

    struct Talk {
        store: Store,
        turns: Vec<Turn>,
        n: usize,
    }

    impl Talk {
        fn new() -> Self {
            Talk {
                store: Store::open_in_memory().unwrap(),
                turns: vec![Turn::User("吾輩は猫である。".into())],
                n: 0,
            }
        }

        fn call(&mut self, name: &str, args: Value) -> Value {
            let output = crate::tools::execute(&mut self.store, None, name, &args).unwrap();
            self.saw(name, args, output.clone());
            serde_json::from_str(&output).unwrap()
        }

        fn call_clipped(&mut self, name: &str, args: Value) {
            let output = crate::tools::execute(&mut self.store, None, name, &args).unwrap();
            let shown = crate::clip_tail(&output, crate::MAX_TOOL_OUTPUT_CHARS);
            assert_ne!(shown, output);
            self.saw(name, args, shown);
        }

        fn saw(&mut self, name: &str, args: Value, output: String) {
            self.n += 1;
            let id = format!("c{}", self.n);
            self.turns.push(Turn::Assistant {
                text: String::new(),
                calls: vec![ToolCall {
                    id: id.clone(),
                    name: name.into(),
                    args,
                }],
                raw: None,
            });
            self.turns.push(Turn::Tool {
                id,
                name: name.into(),
                output,
                is_error: false,
            });
        }

        fn user_writes(&mut self, id: &str, body: &str) {
            let patch = Patch {
                body: Some(body.into()),
                ..Default::default()
            };
            self.store.update_artifact(id, &patch).unwrap();
        }

        fn says(&mut self, text: &str) -> Option<Value> {
            let note = note(&self.store, &self.turns);
            self.turns.push(Turn::User(format!(
                "{text}{}",
                note.clone().unwrap_or_default()
            )));
            note.map(|note| {
                let json = note.lines().last().unwrap();
                serde_json::from_str(json).unwrap()
            })
        }
    }

    #[test]
    fn a_bot_is_given_what_the_user_wrote_after_it_wrote_the_artifact_once() {
        let mut talk = Talk::new();
        let made = talk.call(
            "create_artifact",
            json!({"title": "q7xk2mvp", "kind": "markdown", "content": "# 吾輩は猫である。",
                "folder": null, "parts": null}),
        );
        let id = made["id"].as_str().unwrap().to_owned();
        assert_eq!(talk.says("名前はまだ無い。"), None);

        talk.user_writes(&id, "# 名前はまだ無い。");
        assert_eq!(
            talk.says("どこで生れたか"),
            Some(json!([{
                "id": id,
                "title": "q7xk2mvp",
                "kind": "markdown",
                "content": "# 名前はまだ無い。",
            }]))
        );
        assert_eq!(talk.says("とんと見当がつかぬ。"), None);
    }

    #[test]
    fn what_a_bot_changed_itself_needs_no_word_and_what_it_read_last_counts() {
        let mut talk = Talk::new();
        let made = talk.call(
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": "<p>吾輩は猫である。</p>"}),
        );
        let id = made["id"].as_str().unwrap().to_owned();
        talk.call(
            "update_artifact",
            json!({"id": id, "edits": [{"old": "吾輩", "new": "名前"}]}),
        );
        assert_eq!(talk.says("名前はまだ無い。"), None);

        talk.user_writes(&id, "<p>どこで生れたか</p>");
        talk.call("get_artifact", json!({"id": id}));
        assert_eq!(talk.says("とんと見当がつかぬ。"), None);

        talk.call(
            "update_artifact",
            json!({"id": id, "content": "<p>何でも薄暗い</p>"}),
        );
        assert_eq!(talk.says("じめじめした所で"), None);
    }

    #[test]
    fn a_bot_that_edits_after_the_user_wrote_is_given_the_whole_page_as_it_is_now() {
        let mut talk = Talk::new();
        let made = talk.call(
            "create_artifact",
            json!({"title": "q7xk2mvp", "content": "<p>吾輩は猫である。</p><p>名前</p>"}),
        );
        let id = made["id"].as_str().unwrap().to_owned();
        talk.user_writes(&id, "<p>どこで生れたか</p><p>名前</p>");
        talk.call(
            "update_artifact",
            json!({"id": id, "edits": [{"old": "名前", "new": "名前はまだ無い。"}]}),
        );
        let told = talk.says("とんと見当がつかぬ。").unwrap();
        assert_eq!(
            told[0]["content"],
            "<p>どこで生れたか</p><p>名前はまだ無い。</p>"
        );
    }

    #[test]
    fn a_page_too_long_to_read_whole_is_still_followed_after_the_bot_read_it() {
        let mut talk = Talk::new();
        let long = "<p>吾輩は猫である。</p>".repeat(2_000);
        let page = talk
            .store
            .create_artifact(None, "q7xk2mvp", Kind::Html, &format!("{long}<p>名前</p>"))
            .unwrap();
        talk.call_clipped("get_artifact", json!({"id": page.id}));
        talk.call(
            "update_artifact",
            json!({"id": page.id, "edits": [{"old": "<p>名前</p>", "new": "<p>名前はまだ無い。</p>"}]}),
        );
        assert_eq!(talk.says("どこで生れたか"), None);

        talk.user_writes(&page.id, "<p>とんと見当がつかぬ。</p>");
        assert_eq!(
            talk.says("何でも薄暗い"),
            Some(json!([{
                "id": page.id,
                "title": "q7xk2mvp",
                "kind": "html",
                "content": "<p>とんと見当がつかぬ。</p>",
            }]))
        );
        assert_eq!(talk.says("じめじめした所で"), None);

        talk.user_writes(&page.id, &long);
        talk.call_clipped("get_artifact", json!({"id": page.id}));
        assert_eq!(talk.says("ニャーニャー泣いていた"), None);
        talk.user_writes(&page.id, &format!("{long}<p>名前</p>"));
        assert_eq!(
            talk.says("事だけは記憶している"),
            Some(json!([{"id": page.id, "title": "q7xk2mvp", "kind": "html"}]))
        );
    }

    #[test]
    fn what_the_user_wrote_into_a_long_page_still_reaches_the_bot_after_its_own_edit() {
        let mut talk = Talk::new();
        let long = "<p>吾輩は猫である。</p>".repeat(2_000);
        let page = talk
            .store
            .create_artifact(None, "q7xk2mvp", Kind::Html, &format!("{long}<p>名前</p>"))
            .unwrap();
        talk.call_clipped("get_artifact", json!({"id": page.id}));
        talk.user_writes(&page.id, &format!("<p>どこで生れたか</p>{long}<p>名前</p>"));
        talk.call(
            "update_artifact",
            json!({"id": page.id, "edits": [{"old": "<p>名前</p>", "new": "<p>名前はまだ無い。</p>"}]}),
        );
        assert_eq!(
            talk.says("とんと見当がつかぬ。"),
            Some(json!([{"id": page.id, "title": "q7xk2mvp", "kind": "html"}]))
        );
    }

    #[test]
    fn the_markdown_inside_a_composed_page_and_its_staged_copy_are_named_when_changed() {
        let mut talk = Talk::new();
        let text = talk
            .store
            .create_artifact(None, "w3n8c5rd", Kind::Markdown, "# 吾輩は猫である。")
            .unwrap();
        let page = talk.call(
            "create_artifact",
            json!({"title": "p5tj2xnc", "parts": [{"id": text.id}]}),
        );
        talk.call("get_artifact", json!({"id": page["id"]}));
        let dir = tempfile::tempdir().unwrap();
        let args = json!({"artifacts": [page["id"]]});
        let staged = crate::stage::folder(dir.path(), "k3vn8rtc");
        let out = crate::stage::plan(&mut talk.store, &staged, &[], &args)
            .and_then(|plan| plan.write())
            .and_then(|written| written.finish(Vec::new()))
            .unwrap();
        talk.saw(crate::stage::TOOL, args, out.to_string());
        assert_eq!(talk.says("名前はまだ無い。"), None);

        talk.user_writes(&text.id, "# どこで生れたか");
        assert_eq!(
            talk.says("とんと見当がつかぬ。"),
            Some(json!([{
                "id": text.id,
                "title": "w3n8c5rd",
                "kind": "markdown",
                "content": "# どこで生れたか",
                "staged": true,
            }]))
        );
    }
}
