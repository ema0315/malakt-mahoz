pub const PREFIX: &str = "malakt-mahoz://task/";

pub fn url(task_id: &str) -> String {
    format!("{PREFIX}{task_id}")
}

pub fn find(text: &str) -> Vec<&str> {
    find_ids(PREFIX, text)
}

pub(crate) fn find_ids<'a>(prefix: &str, text: &'a str) -> Vec<&'a str> {
    let mut ids: Vec<&str> = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(prefix) {
        let after = &rest[at + prefix.len()..];
        let end = after
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(after.len());
        let id = &after[..end];
        if !id.is_empty() && !ids.contains(&id) {
            ids.push(id);
        }
        rest = &after[end..];
    }
    ids
}

pub fn strip(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(PREFIX) {
        let after = &rest[at + PREFIX.len()..];
        let end = after
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(after.len());
        out.push_str(&rest[..at]);
        if end == 0 {
            out.push_str(PREFIX);
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out.trim().to_owned()
}

pub fn as_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(PREFIX) {
        let after = &rest[at + PREFIX.len()..];
        let end = after
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(after.len());
        let (before, id) = (&rest[..at], &after[..end]);
        out.push_str(before);
        let written = before.ends_with("](") || before.ends_with('<');
        if id.is_empty() || written {
            out.push_str(PREFIX);
            out.push_str(id);
        } else {
            out.push_str(&format!("[タスク]({PREFIX}{id})"));
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_task_links_in_a_reply_become_links() {
        assert_eq!(
            as_links("たた malakt-mahoz://task/01ABC、次"),
            "たた [タスク](malakt-mahoz://task/01ABC)、次"
        );
        for same in [
            "[題](malakt-mahoz://task/01ABC) 人間という",
            "<malakt-mahoz://task/01ABC>",
            "[a](https://e.x/) と malakt-mahoz://task/ だけ",
        ] {
            assert_eq!(as_links(same), same);
        }
    }

    #[test]
    fn links_are_found_in_order_without_duplicates() {
        let a = url("01ABC");
        let b = url("01XYZ");
        assert_eq!(a, "malakt-mahoz://task/01ABC");
        let text = format!("時は何と {a}、次に\n{b} と、のは時々 {a}。");
        assert_eq!(find(&text), ["01ABC", "01XYZ"]);
        assert_eq!(strip(&text), "時は何と 、次に\n と、のは時々 。");
        assert_eq!(strip(&a), "");
        assert!(find("リンクなし").is_empty());
        assert!(find("malakt-mahoz://task/ だけ").is_empty());
        assert_eq!(
            strip("malakt-mahoz://task/ だけ"),
            "malakt-mahoz://task/ だけ"
        );
    }
}
