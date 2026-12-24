pub const USER: &str = "ユーザー";
pub const ASSISTANT: &str = "アシスタント";

const OWN_TOOLS: &str =
    "\n\nDo not use your own tools or shell. You may read user attachments at the supplied paths.\n";

pub struct Script(String);

impl Script {
    pub fn new(system: &str) -> Self {
        Self(format!("{system}{OWN_TOOLS}"))
    }

    pub fn add(&mut self, text: &str) {
        self.0.push_str(text);
    }

    pub fn talk(&mut self) {
        self.add("\n# これまでの会話\n");
    }

    pub fn says(&mut self, who: &str, text: &str) {
        self.add(&format!("## {who}\n{text}\n\n"));
    }

    pub fn finish(mut self) -> String {
        self.add(&format!("## {ASSISTANT}\n"));
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_is_written_in_order_and_ends_where_the_assistant_answers() {
        let mut script = Script::new("k3vn8rtc");
        script.talk();
        script.says(USER, "吾輩は猫である。");
        script.says(ASSISTANT, "名前はまだ無い。");
        script.says(USER, "q7xk2mvp");
        let text = script.finish();
        assert!(text.starts_with("k3vn8rtc\n\nDo not use your own tools"));
        assert!(text.ends_with(
            "\n# これまでの会話\n## ユーザー\n吾輩は猫である。\n\n## アシスタント\n名前はまだ無い。\n\n## ユーザー\nq7xk2mvp\n\n## アシスタント\n"
        ));
    }
}
