use serde_json::{json, Value};

const MESSAGE_BYTES: usize = 180_000;
const SYSTEM_BYTES: usize = 470_000;
const RULES_BYTES: usize = 200_000;
const REQUEST: &str = "\n## ユーザー\n";
const SECTION: &str = "\n## ";
const GOES_ON: &str =
    "（アプリから: 指示とここまでの会話はシステムプロンプトにあります。その続きです。）\n";
const LEFT_OUT: &str = "\n（アプリから: 会話が長いので、ここにあった古いやり取りを省きました。）\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handing {
    pub system: Option<String>,
    pub message: String,
}

pub fn cuts_long_messages(agent: &Value) -> bool {
    agent["agentInfo"]["name"]
        .as_str()
        .is_some_and(|name| name.to_lowercase().contains("antigravity"))
}

fn takes_a_system_prompt(agent: &Value) -> bool {
    agent["agentCapabilities"]["_meta"]["antigravity"]["systemPrompt"]["append"] == true
}

fn tail_at(text: &str, most: usize) -> usize {
    let from = text.ceil_char_boundary(text.len().saturating_sub(most));
    let rest = &text[from..];
    let at = rest
        .find(REQUEST)
        .or_else(|| {
            rest.find(SECTION)
                .filter(|&at| rest[at + 1..].contains(SECTION))
        })
        .or_else(|| rest.find('\n').filter(|&at| at < rest.len() / 2))
        .map_or(0, |at| at + 1);
    from + at
}

fn latest_request(text: &str) -> Option<(usize, usize)> {
    let from = text.rfind(REQUEST)? + 1;
    let after = from + REQUEST.len() - 1;
    let to = ["\n## アシスタント\n", "\n## ツール "]
        .iter()
        .filter_map(|next| text[after..].find(next))
        .min()
        .map_or(text.len(), |at| after + at + 1);
    Some((from, to))
}

fn shortened(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let head = &text[..text.floor_char_boundary(most / 2)];
    let kept = most - head.len() - LEFT_OUT.len();
    let tail = &text[text.ceil_char_boundary(text.len() - kept)..];
    format!("{head}{LEFT_OUT}{tail}")
}

fn keeping_the_request(text: &str, first: usize, most: usize) -> String {
    let cut = without_the_middle(text, first, most);
    if cut.len() == text.len() {
        return cut;
    }
    let head = text.floor_char_boundary(first);
    let tail = tail_at(text, most - first - LEFT_OUT.len());
    let Some((from, to)) = latest_request(text).filter(|&(from, to)| from < tail && to > head)
    else {
        return cut;
    };
    let room = most - first - 2 * LEFT_OUT.len();
    let request = &text[from..to];
    let request = if request.len() > room {
        shortened(request, room - (text.len() - to).min(room / 4))
    } else {
        request.to_owned()
    };
    let tail = tail_at(text, room - request.len()).max(to);
    format!(
        "{}{LEFT_OUT}{request}{LEFT_OUT}{}",
        &text[..head.min(from)],
        &text[tail..]
    )
}

fn without_the_middle(text: &str, first: usize, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let head = &text[..text.floor_char_boundary(first)];
    let tail = &text[tail_at(text, most - first - LEFT_OUT.len())..];
    format!("{head}{LEFT_OUT}{tail}")
}

impl Handing {
    pub fn to(agent: &Value, prompt: &str) -> Self {
        if !cuts_long_messages(agent) || prompt.len() <= MESSAGE_BYTES {
            return Self {
                system: None,
                message: prompt.to_owned(),
            };
        }
        if !takes_a_system_prompt(agent) {
            return Self {
                system: None,
                message: keeping_the_request(prompt, MESSAGE_BYTES / 2, MESSAGE_BYTES),
            };
        }
        let (before, rest) = prompt.split_at(tail_at(prompt, MESSAGE_BYTES - GOES_ON.len()));
        Self {
            system: Some(without_the_middle(before, RULES_BYTES, SYSTEM_BYTES)),
            message: format!("{GOES_ON}{rest}"),
        }
    }

    pub fn meta(&self) -> Option<Value> {
        let system = self.system.as_ref()?;
        Some(json!({"antigravity": {"systemPrompt": {"append": system}}}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATEST: &str = "名前はまだ無い。";

    fn agy(append: bool) -> Value {
        json!({
            "agentInfo": {"name": "Antigravity ACP Server"},
            "agentCapabilities": {"_meta": {"antigravity": {"systemPrompt": {"append": append}}}}
        })
    }

    fn talk(rounds: usize) -> String {
        let mut text = "k3vn8rtc\n# これまでの会話\n".to_owned();
        for at in 0..rounds {
            let said = "吾輩は猫である。".repeat(200);
            text.push_str(&format!(
                "## ユーザー\nq{at} {said}\n\n## アシスタント\na{at}\n\n"
            ));
        }
        text + &format!("## ユーザー\n{LATEST}\n\n## アシスタント\n")
    }

    #[test]
    fn a_short_conversation_and_one_for_another_agent_are_handed_over_as_they_are() {
        let long = talk(200);
        for (agent, prompt) in [(agy(true), talk(2)), (json!({}), long)] {
            let handed = Handing::to(&agent, &prompt);
            assert_eq!(handed.message, prompt);
            assert_eq!(handed.meta(), None);
        }
    }

    #[test]
    fn a_long_conversation_reaches_antigravity_whole_with_the_latest_request_in_the_message() {
        let prompt = talk(80);
        assert!(prompt.len() > MESSAGE_BYTES);
        let handed = Handing::to(&agy(true), &prompt);
        assert!(handed.message.len() <= MESSAGE_BYTES);
        let rest = handed.message.strip_prefix(GOES_ON).unwrap();
        assert!(rest.starts_with("## ユーザー\nq"));
        assert!(rest.ends_with(&format!("{LATEST}\n\n## アシスタント\n")));
        let system = handed.system.clone().unwrap();
        assert_eq!(format!("{system}{rest}"), prompt);
        assert_eq!(
            handed.meta().unwrap()["antigravity"]["systemPrompt"]["append"],
            system
        );
    }

    #[test]
    fn a_conversation_over_the_whole_size_loses_only_its_older_middle() {
        let handed = Handing::to(&agy(true), &talk(400));
        let system = handed.system.unwrap();
        assert!(system.len() <= SYSTEM_BYTES);
        assert!(system.starts_with("k3vn8rtc\n"));
        assert_eq!(system.matches(LEFT_OUT).count(), 1);
        assert!(handed.message.contains(LATEST));
    }

    #[test]
    fn an_antigravity_without_a_system_prompt_gets_the_instructions_and_the_latest_talk() {
        let handed = Handing::to(&agy(false), &talk(200));
        assert_eq!(handed.system, None);
        assert!(handed.message.len() <= MESSAGE_BYTES);
        assert!(handed.message.starts_with("k3vn8rtc\n"));
        assert!(handed.message.contains(LEFT_OUT) && handed.message.contains(LATEST));
    }

    #[test]
    fn a_latest_request_too_long_to_hand_over_whole_keeps_its_end() {
        let said = "吾輩は猫である。".repeat(9_000);
        let prompt = format!("k3vn8rtc\n## ユーザー\n{said}{LATEST}\n\n## アシスタント\n");
        let handed = Handing::to(&agy(false), &prompt);
        assert!(handed.message.len() <= MESSAGE_BYTES);
        assert!(handed.message.starts_with("k3vn8rtc\n"));
        assert!(handed.message.contains(LATEST));
        assert!(handed.message.ends_with("## アシスタント\n"));
    }

    #[test]
    fn long_results_do_not_push_the_latest_request_out_without_a_system_prompt() {
        let result = format!(
            "## ツール list_tasks の結果\n{}\n\n",
            "吾輩は".repeat(5_000)
        );
        let prompt = talk(40).replace(
            &format!("{LATEST}\n\n"),
            &format!("{LATEST}\n\n{}", result.repeat(6)),
        );
        let handed = Handing::to(&agy(false), &prompt);
        assert!(handed.message.len() <= MESSAGE_BYTES);
        assert!(handed.message.starts_with("k3vn8rtc\n"));
        assert_eq!(handed.message.matches(LATEST).count(), 1);
        assert!(handed.message.ends_with("\n## アシスタント\n"));
    }

    #[test]
    fn long_results_after_the_latest_request_leave_it_in_the_system_prompt() {
        let result = format!(
            "## ツール list_tasks の結果\n{}\n\n",
            "吾輩は".repeat(5_000)
        );
        let prompt = talk(2).replace(
            &format!("{LATEST}\n\n"),
            &format!("{LATEST}\n\n{}", result.repeat(6)),
        );
        let handed = Handing::to(&agy(true), &prompt);
        assert!(handed.system.unwrap().contains(LATEST));
        let rest = handed.message.strip_prefix(GOES_ON).unwrap();
        assert!(rest.starts_with("## ツール list_tasks の結果\n"));
    }
}
