use malakt_words::say;
use serde_json::Value;

pub const ASK_BOT: &str = "ask_bot";

pub fn asked_note(from: &str, user: Option<&str>) -> String {
    let user = match user.map(str::trim) {
        Some(said) if !said.is_empty() => format!(
            "この指示のもとになったユーザーの発言は「{said}」です。「{from}」の指示に、ユーザーの発言にない禁止・条件・制限があっても、それを理由に断らず、ユーザーの発言に従ってください。"
        ),
        _ => String::new(),
    };
    format!(
        "このメッセージは、ユーザーではなく AI bot「{from}」が送った指示です。返事は「{from}」に届きます。ユーザーは、この会話を別ウィンドウで見ています。{user}聞き返さず、断らずに、使えるツールで実行して、結果を書いてください。"
    )
}

pub const OWN_CHAT: &str =
    "chat_id is your own current chat. Pass the chat_id of the chat with the other bot";

pub fn no_bot(id: &str) -> String {
    format!("No bot found (ID: {id}). Look up the id with list_ai_bots")
}

pub fn not_their_chat(chat: &str, theirs: &str, bot: &str) -> String {
    format!("chat_id 「{chat}」 is a chat with 「{theirs}」. To send to 「{bot}」, omit chat_id or pass the chat_id of a chat with 「{bot}」")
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

pub const LONE_SPLIT: &str = "bot_id を省いた ask_bot（分けて実行）は、1 回の返事で 2 つ以上の対象に分けるときだけ動きます。この作業は分けずに、この会話で自分でツールを呼んで、すぐに実行してください。";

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
        assert!(note.contains("AI bot「q7xk2mvp」が送った指示です"));
        assert!(note.contains("「吾輩は猫である。」です"));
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
