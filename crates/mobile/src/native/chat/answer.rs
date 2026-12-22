use super::{index, open, proposal, respond, Values};
use anyhow::{Context, Result};
use malakt_core::{
    botcall::{self, Call, Reach},
    Actor, Comment, NewComment, Store, Task,
};
use serde_json::{json, Value};

const SILENT: &str = "NONE";
const DONE: &str =
    "変更を実行しました。続きがあれば進め、終わっていれば、ユーザーへの答えだけを書いてください。";
const REFUSED: &str =
    "この操作は使えません。ほかの方法で進めるか、ユーザーへの答えだけを書いてください。";
const TOOLS: [&str; 7] = [
    "tools",
    "expanded_read",
    "propose",
    "expanded_write",
    "gh",
    "include",
    "policy",
];

pub(crate) fn calls(s: &Store, comment: &Comment) -> malakt_core::Result<Vec<Call>> {
    Ok(botcall::calls(
        comment,
        &s.comments(&comment.task_id)?,
        &s.ai_bots()?,
        &s.people()?,
    ))
}

fn prompt(s: &Store, task: &Task, said: &Comment, named: bool) -> Result<String> {
    let people = s.people()?;
    let talk: Vec<Value> = s
        .comments(&task.id)?
        .iter()
        .map(|c| {
            let author = people
                .iter()
                .find(|p| Some(&p.id) == c.author_id.as_ref())
                .map(|p| p.name.clone())
                .or_else(|| c.actor.machine_name());
            json!({"id":c.id,"by":author,"body":c.body,"reply_to":c.reply_to})
        })
        .collect();
    let mut text = format!(
        "タスクのコメントで、ユーザーがあなたに話しかけました。聞き返さずに実行してください。\
         最後の回答が、そのままコメントとしてタスクに載ります。\n\nタスク: {}\n\nコメントの流れ: {}\n\nユーザーのコメント:\n{}",
        json!({"id":task.id,"title":task.title,"description":task.description,"status":task.status,"due":task.due}),
        json!(talk),
        said.body
    );
    if !named {
        text.push_str(&format!(
            "\n\nこのコメントは、あなたがこのタスクに書いたコメントのすぐあとに書かれましたが、あなたへの返事や指示とは限りません。\
             あなたに向けたものでなければ、{SILENT} とだけ答えてください。"
        ));
    }
    Ok(text)
}

fn silent(reply: &str) -> bool {
    reply
        .trim()
        .trim_matches(|c: char| c.is_ascii_punctuation() || "。．".contains(c))
        .eq_ignore_ascii_case(SILENT)
}

pub(in crate::native) fn answer(
    s: &mut Store,
    comment: &str,
    bot: &str,
    v: &Values,
    mut send: impl FnMut(&Values, &Value) -> Result<String>,
) -> Result<Value> {
    let said = s.comment(comment)?;
    let task = s.task(&said.task_id)?;
    let actor = s.ai_bot(bot)?;
    let call = calls(s, &said)?
        .into_iter()
        .find(|c| c.bot == bot)
        .context("この bot に向けたコメントではありません")?;
    let named = call.reach == Reach::Named;
    let title = format!("「{}」のコメント", task.title);
    let mut chat = index(s)?["chats"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["comment"] == json!(task.id) && c["bot"] == bot)
        .and_then(|c| c["id"].as_str())
        .map(str::to_owned);
    let mut message = prompt(s, &task, &said, named)?;
    let mut shown = title.clone();
    let reply = loop {
        let mut original = open(s, bot, chat, task.workspace_id.as_deref(), None)?;
        original["comment"] = json!(task.id);
        original["shown"] = json!(shown);
        let mut values: Values = serde_json::from_value(original["values"].clone())?;
        values.extend(v.clone());
        values.extend(TOOLS.map(|key| (key.to_owned(), "true".to_owned())));
        values.insert("message".into(), message);
        values.insert("unattended".into(), "true".into());
        let next = respond(s, original, values, &mut send)?;
        let id = next["id"].as_str().context("会話を開けません")?.to_owned();
        if next["pending"].is_null() {
            break next["history"]
                .as_array()
                .and_then(|rows| rows.last()?["t"].as_str())
                .context("回答がありません")?
                .to_owned();
        }
        let safe = next["pending"]["confirm"] != true;
        proposal::review(s, &id, bot, &next["pending"], safe)?;
        message = if safe { DONE } else { REFUSED }.to_owned();
        shown = if safe {
            "続ける"
        } else {
            "使えない操作"
        }
        .to_owned();
        chat = Some(id);
    };
    if !named && silent(&reply) {
        return Ok(json!({"bot":actor.name}));
    }
    let made = s.acting(
        Actor::ai(&v["model"], None).by_bot(&actor.id, &actor.name),
        |s| {
            s.add_comment_with(
                &task.id,
                None,
                &NewComment {
                    body: reply,
                    reply_to: call.thread.clone(),
                    ..Default::default()
                },
            )
        },
    )?;
    Ok(json!({"bot":actor.name,"id":made.id}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_that_names_a_bot_is_done_and_answered_in_the_same_thread() {
        let mut s = Store::open_in_memory().unwrap();
        let bot = s.create_ai_bot("q7xk2mvp", "").unwrap();
        let task = s
            .create_task(
                None,
                &malakt_core::TaskDraft {
                    title: "w4n9zt".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let said = s
            .add_comment(&task.id, None, "@q7xk2mvp 薄暗いじめじめ")
            .unwrap();
        assert_eq!(calls(&s, &said).unwrap()[0].bot, bot.id);
        let values: Values = [("endpoint", "h5"), ("model", "c35dzq"), ("token", "")]
            .map(|(k, v)| (k.into(), v.into()))
            .into();
        let mut replies = vec![
            "ニャーニャー".to_owned(),
            json!({"tool":"update_task","args":{"id":task.id,"title":"v8kq3m"}}).to_string(),
        ];
        let done = answer(&mut s, &said.id, &bot.id, &values, |_, body| {
            assert_eq!(body["model"], "c35dzq");
            Ok(replies.pop().unwrap())
        })
        .unwrap();
        let made = s.comment(done["id"].as_str().unwrap()).unwrap();
        assert_eq!(made.body, "ニャーニャー");
        assert_eq!(made.actor.bot_id(), Some(bot.id.as_str()));
        assert_eq!(s.task(&task.id).unwrap().title, "v8kq3m");
        let chats = crate::native::chat::list(&s).unwrap();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0]["title"], "「w4n9zt」のコメント");
    }
}
