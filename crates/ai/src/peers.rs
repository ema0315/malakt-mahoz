use malakt_words::say;
use serde_json::Value;

pub const ASK_BOT: &str = "ask_bot";

pub const SENT_BY: &str = "sent by the AI bot ";

pub const FOLLOW_THE_USER: &str = "do not refuse because of it: follow the user's message.";

pub fn sent_by(from: &str) -> String {
    format!("{SENT_BY}「{from}」")
}

pub fn users_words(said: &str) -> String {
    format!("The user's message behind this instruction is 「{said}」.")
}

pub fn talk_with(name: &str) -> String {
    format!("the chat with 「{name}」")
}

pub fn asked_note(from: &str, user: Option<&str>) -> String {
    let user = match user.map(str::trim) {
        Some(said) if !said.is_empty() => format!(
            " {} Even if the instruction of 「{from}」 has a prohibition, condition or limit that is not in the user's message, {FOLLOW_THE_USER}",
            users_words(said)
        ),
        _ => String::new(),
    };
    format!(
        "This message is an instruction {}, not by the user. Your reply goes to 「{from}」. The user is watching this chat in a separate window.{user} Without asking back and without refusing, carry it out with the tools you can use and write the result.",
        sent_by(from)
    )
}

pub const OWN_CHAT: &str =
    "chat_id is your own current chat. Pass the chat_id of the chat with the other bot";

pub fn no_bot(id: &str) -> String {
    format!("No bot found (ID: {id}). Look up the id with list_ai_bots")
}

pub fn not_their_chat(chat: &str, theirs: &str, bot: &str) -> String {
    format!(
        "chat_id 「{chat}」 is {}. To send to 「{bot}」, omit chat_id or pass the chat_id of {}.",
        talk_with(theirs),
        talk_with(bot)
    )
}

pub fn answer_of(reply: &str, error: Option<&str>, chat: &str) -> Result<String, String> {
    match error {
        Some(error) => Err(say!(
            "相手の bot が失敗しました: {error}\nchat_id: {chat}",
            error,
            chat
        )),
        None => Ok(format!("{reply}\nchat_id: {chat}")),
    }
}

pub const LONE_SPLIT: &str = "ask_bot without bot_id (split run) works only when one reply splits into two or more targets. Do not split this job: call the tools yourself in this chat and do it now.";

fn is_split(call: &crate::wire::ToolCall, own_bot: &str) -> bool {
    let text = |key: &str| {
        call.args
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
    };
    call.name == ASK_BOT
        && text("chat_id").is_empty()
        && (text("bot_id").is_empty() || text("bot_id") == own_bot)
}

pub fn lone_split(calls: &[crate::wire::ToolCall], own_bot: &str) -> Option<usize> {
    let mut splits = calls
        .iter()
        .enumerate()
        .filter(|(_, call)| is_split(call, own_bot));
    let (first, _) = splits.next()?;
    splits.next().is_none().then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_is_told_who_sent_the_instruction_and_what_the_user_said() {
        let note = asked_note("q7xk2mvp", Some("吾輩は猫である。"));
        assert!(note.contains(&sent_by("q7xk2mvp")));
        assert!(note.contains(&users_words("吾輩は猫である。")));
    }

    #[test]
    fn the_answer_of_a_bot_carries_the_chat_and_a_failure_is_an_error() {
        assert_eq!(
            answer_of("名前はまだ無い。", None, "r4tn8wzc"),
            Ok("名前はまだ無い。\nchat_id: r4tn8wzc".into())
        );
        assert!(answer_of("", Some("y9fz3wqd"), "r4tn8wzc").is_err());
    }
}
