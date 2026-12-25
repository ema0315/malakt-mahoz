use super::{open, peers, proposal, respond_with, work, Turn, Values, DONE, PLACE, STOPPED};
use anyhow::{Context, Result};
use malakt_core::chats;
use malakt_core::{
    botcall::{called_by, not_for_me, Reach, NOT_FOR_ME},
    Actor, Comment, NewComment, Store, Task,
};
use serde_json::{json, Value};

const REFUSED: &str =
    "この操作は使えません。ほかの方法で進めるか、ユーザーへの答えだけを書いてください。";
pub(super) const READS: &str = "reads";
const READING: [&str; 4] = ["tools", "expanded_read", "include", "policy"];
const TOOLS: [&str; 7] = [
    "tools",
    "expanded_read",
    "propose",
    "expanded_write",
    "gh",
    "include",
    "policy",
];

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
             あなたに向けたものでなければ、{NOT_FOR_ME} とだけ答えてください。"
        ));
    }
    Ok(text)
}

fn deed(s: &Store, pending: &Value) -> String {
    let text = |key: &str| pending[key].as_str().unwrap_or_default();
    if pending["destructive"] == true {
        let args = serde_json::from_str(text("args")).unwrap_or_default();
        return malakt_ai::permit::question(s, text("name"), &args, "");
    }
    format!("{}\n{}", text("label"), text("target"))
        .trim()
        .to_owned()
}

pub(super) fn alone(
    s: &mut Store,
    mut original: Value,
    v: &Values,
    mut message: String,
    talks: Option<&peers::Talks>,
    mut send: impl FnMut(&Values, &Value) -> Result<String>,
) -> Result<Value> {
    loop {
        let text = |key: &str| original[key].as_str().map(str::to_owned);
        let (bot, workspace, comment) = (text("bot"), text("workspace"), text("comment"));
        let bot = bot.context("bot を選択してください")?;
        let mut values: Values = serde_json::from_value(original["values"].clone())?;
        values.extend(v.clone());
        let given = match v.contains_key(READS) {
            true => &READING[..],
            false => &TOOLS[..],
        };
        values.extend(given.iter().map(|key| (key.to_string(), "true".to_owned())));
        values.insert("message".into(), message);
        let asker = v.get(peers::ASKER);
        if asker.is_none() {
            values.insert("unattended".into(), "true".into());
        }
        let attended = values.get("unattended").is_none_or(|on| on != "true");
        let next = respond_with(s, original, values.clone(), talks, &mut send)?;
        if next["pending"].is_null() {
            return Ok(next);
        }
        let id = next["id"].as_str().context("会話を開けません")?.to_owned();
        let mut safe = next["pending"]["confirm"] != true;
        if let Some(asker) = asker.filter(|_| !safe) {
            let turn = Turn::now(&id).context(STOPPED)?;
            let said = deed(s, &next["pending"]);
            let tool = next["pending"]["name"].as_str().unwrap_or_default();
            safe = s.setting("ai.auto_run")?.as_deref() == Some("1")
                || attended && work::permitted(&turn, asker, ("", PLACE), tool, &said);
            turn.check()?;
        }
        proposal::settle(s, &id, &bot, &next["pending"], safe, &values)?;
        let (told, shown) = match safe {
            true => (DONE, "続ける"),
            false => (REFUSED, "使えない操作"),
        };
        message = told.to_owned();
        original = open(s, &bot, Some(id), workspace.as_deref(), None)?;
        original["comment"] = json!(comment);
        original["shown"] = json!(shown);
    }
}

pub(in crate::native) fn answer(
    s: &mut Store,
    comment: &str,
    bot: &str,
    v: &Values,
    talks: Option<&peers::Talks>,
    mut send: impl FnMut(&str, &Values, &Value) -> Result<String>,
) -> Result<Value> {
    let said = s.comment(comment)?;
    let task = s.task(&said.task_id)?;
    let actor = s.ai_bot(bot)?;
    let call = called_by(s, &said)?
        .into_iter()
        .find(|c| c.bot == bot)
        .context("この bot に向けたコメントではありません")?;
    let named = call.reach == Reach::Named;
    let title = format!("「{}」のコメント", task.title);
    let mut rows = chats::index(s)?.chats.into_iter();
    let chat = rows
        .find(|c| c.comment.as_ref() == Some(&task.id) && c.bot.as_deref() == Some(bot))
        .map(|c| c.id);
    let message = prompt(s, &task, &said, named)?;
    let mut original = open(s, bot, chat, task.workspace_id.as_deref(), None)?;
    original["comment"] = json!(task.id);
    original["shown"] = json!(title);
    let id = original["id"]
        .as_str()
        .context("会話を開けません")?
        .to_owned();
    let ended = alone(s, original, v, message, talks, |v, body| send(&id, v, body))?;
    let last = ended["history"].as_array().and_then(|rows| rows.last());
    let reply = last
        .and_then(|row| row["t"].as_str())
        .context("会話に bot の返事がありません。会話を開き直してください")?
        .to_owned();
    let failed = last.is_some_and(|row| row["k"] == "error");
    if !named && not_for_me(&reply) {
        return Ok(json!({"bot":actor.name}));
    }
    let told = if failed {
        "答えられませんでした"
    } else {
        "答えました"
    };
    let chat = ended["id"].as_str().unwrap_or_default();
    let excerpt = reply.split_whitespace().collect::<Vec<_>>().join(" ");
    s.add_bot_comment_notice(
        &format!("{} が「{}」のコメントに{told}", actor.name, task.title),
        &excerpt,
        chat,
        &format!("comment:{chat}:{comment}"),
        &task.id,
    )?;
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
        assert_eq!(called_by(&s, &said).unwrap()[0].bot, bot.id);
        let values: Values = [("endpoint", "h5"), ("model", "c35dzq"), ("token", "")]
            .map(|(k, v)| (k.into(), v.into()))
            .into();
        let mut replies = vec![
            "ニャーニャー".to_owned(),
            json!({"tool":"update_task","args":{"id":task.id,"title":"v8kq3m"}}).to_string(),
        ];
        let done = answer(&mut s, &said.id, &bot.id, &values, None, |_, _, body| {
            assert_eq!(body["model"], "c35dzq");
            Ok(replies.pop().unwrap())
        })
        .unwrap();
        let made = s.comment(done["id"].as_str().unwrap()).unwrap();
        assert_eq!(made.body, "ニャーニャー");
        assert_eq!(made.actor.bot_id(), Some(bot.id.as_str()));
        assert_eq!(s.task(&task.id).unwrap().title, "v8kq3m");
        let told = s.notices(10).unwrap();
        assert_eq!(told[0].text, "q7xk2mvp が「w4n9zt」のコメントに答えました");
        assert_eq!(told[0].task_id.as_deref(), Some(task.id.as_str()));
        let chats = crate::native::chat::list(&s).unwrap();
        assert_eq!(chats.len(), 1);
        assert_eq!(chats[0]["title"], "「w4n9zt」のコメント");
    }

    #[test]
    fn a_routine_goes_on_to_its_end_alone_on_the_pc_of_its_bot() {
        use malakt_core::repeat::Rule;
        let mut s = Store::open_in_memory().unwrap();
        let bot = s.create_ai_bot("q7xk2mvp", "").unwrap();
        let task = s
            .create_task(None, &malakt_core::TaskDraft::titled("w4n9zt"))
            .unwrap();
        let made = s
            .create_routine(
                None,
                Some(&bot.id),
                "k3vn8rtc",
                Some(&Rule::daily("2020-01-01")),
                "2019-12-31 00:00",
            )
            .unwrap();
        let mut draft = open(&s, &bot.id, None, None, Some(&made.id)).unwrap();
        draft["values"]["pc"] = json!("n5c8vr");
        draft["values"]["pcShell"] = json!("w8r3kd");
        let v: Values = [("endpoint", "h5"), ("model", "c35dzq"), ("token", "")]
            .map(|(k, v)| (k.into(), v.into()))
            .into();
        let mut replies = vec![
            "ニャーニャー".to_owned(),
            json!({"tool":"update_task","args":{"id":task.id,"title":"v8kq3m"}}).to_string(),
        ];
        let mut places = Vec::new();
        let ended = alone(
            &mut s,
            draft,
            &v,
            "吾輩は猫である。".into(),
            None,
            |v, _| {
                places.push((v["pc"].clone(), v["unattended"].clone()));
                Ok(replies.pop().unwrap())
            },
        )
        .unwrap();
        assert_eq!(places[0], ("n5c8vr".to_owned(), "true".to_owned()));
        assert_eq!(ended["pending"], Value::Null);
        assert_eq!(s.task(&task.id).unwrap().title, "v8kq3m");
        let next = s.all_routines().unwrap().remove(0).next_at;
        assert!(next > made.next_at);
    }
}
