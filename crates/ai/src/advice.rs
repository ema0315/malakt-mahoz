use malakt_core::advice::Advice;
use serde_json::Value;

pub const PROMPT: &str = "You review a routine of a task manager app. An AI bot runs it unattended when an outside service POSTs to its webhook, and the posted text is handed to the bot as data next to the instruction. \
Nobody watches the run and commands run without confirmation.\n\
Judge what could actually happen if the posted text is malicious or unexpected: the bot follows orders written in it, runs commands built from it, sends data outside, or changes or creates many things.\n\
If the instruction already limits this well enough, answer exactly NONE.\n\
Otherwise answer only with JSON {\"risk\": \"...\", \"fix\": \"...\"}.\n\
risk: at most 2 short sentences on what could happen, written in the language whose code is given as Language.\n\
fix: the whole revised instruction, keeping its purpose and closing that risk, written in the language of the current instruction. Do not add asking or confirming steps.";

pub fn question(name: &str, instruction: &str, language: &str) -> String {
    format!("Language: {language}\nRoutine: {name}\nInstruction:\n{instruction}")
}

pub fn read(answer: &str) -> Option<Advice> {
    let body = answer.get(answer.find('{')?..=answer.rfind('}')?)?;
    let told: Value = serde_json::from_str(body).ok()?;
    let text = |key: &str| {
        let text = told[key].as_str()?.trim();
        (!text.is_empty()).then(|| text.to_owned())
    };
    Some(Advice {
        risk: text("risk")?,
        fix: text("fix")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_with_both_parts_is_advice_and_none_is_not() {
        let answer =
            "```json\n{\"risk\": \"吾輩は猫である。\", \"fix\": \"名前はまだ無い。\"}\n```";
        let advice = read(answer).unwrap();
        assert_eq!(advice.risk, "吾輩は猫である。");
        assert_eq!(advice.fix, "名前はまだ無い。");
        assert_eq!(read("NONE"), None);
        assert_eq!(
            read("{\"risk\": \"吾輩は猫である。\", \"fix\": \"\"}"),
            None
        );
    }
}
