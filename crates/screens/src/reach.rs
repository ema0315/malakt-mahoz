use crate::native::{self, console};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Read,
    Write,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carry {
    In,
    Out,
}

pub fn carry(ask: &Value) -> Option<Carry> {
    if ask["action"] == "plugin" {
        return (ask["command"] == "install").then_some(Carry::In);
    }
    if ask["action"] == "caldav" && ask["command"] == "import" {
        let chosen = ask["path"].is_string() || ask["file"].is_object();
        return chosen.then_some(Carry::In);
    }
    if ask["action"] == "page_net" {
        return (ask["command"] == "add_cert").then_some(Carry::In);
    }
    match (ask["action"].as_str(), ask["act"].as_str()) {
        (Some("attach" | "add_asset" | "chat_attach"), _)
        | (_, Some("import" | "add_icon" | "clock_file")) => Some(Carry::In),
        (
            Some("copy_file" | "chat_file" | "clock_sound" | "bundle" | "page_body" | "export"),
            _,
        )
        | (_, Some("export")) => Some(Carry::Out),
        _ => None,
    }
}

pub fn goes_out(ask: &Value) -> bool {
    native::page_net::sends(ask) || ask["action"] == "plugin" && ask["command"] == "fetch"
}

pub fn kind(ask: &Value) -> Option<Kind> {
    let writes = |yes: bool| if yes { Kind::Write } else { Kind::Read };
    match ask["op"].as_str()? {
        "screen" => Some(Kind::Read),
        "act" => Some(writes(ask["act"] != "export")),
        "native" => match ask["action"].as_str()? {
            "alerts" | "news" | "edit" | "preview" | "copy_file" | "chat_file" | "clock_sound"
            | "bundle" | "page_open" | "page_body" | "page_link" | "home" | "export"
            | "agenda_moves" | "agenda_places" | "agenda_toggle" => Some(Kind::Read),
            "page_say" => Some(writes(native::pages::writes(
                ask["text"].as_str().unwrap_or_default(),
            ))),
            "page_net" => Some(writes(native::page_net::writes(ask))),
            "incoming" => Some(writes(ask["command"] != "draft")),
            "access" | "caldav" | "plugin" => Some(writes(ask["command"] != "list")),
            "console" => console::reaches(ask["line"].as_str()?).map(writes),
            "clock" if ask["command"].is_null() => Some(Kind::Read),
            "agenda" | "clock" | "save" | "attach" | "detach" | "add_asset" | "restore"
            | "delete_chat" | "choose_bot" | "react" | "chat_attach" | "run_seen" | "run_again"
            | "let_go" | "handed" | "fault" => Some(Kind::Write),
            _ => None,
        },
        _ => None,
    }
}

pub fn beside(path: &Path, end: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(end);
    PathBuf::from(name)
}

pub fn is_far(path: &Path) -> bool {
    beside(path, ".pc").exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_asks_that_wait_for_the_internet_get_a_thread_of_their_own() {
        let plugin = |command: &str| json!({"op":"native","action":"plugin","command":command});
        assert!(goes_out(&plugin("fetch")));
        assert!(!goes_out(&plugin("keep")));
        assert!(!goes_out(&plugin("list")));
        assert_eq!(kind(&plugin("fetch")), Some(Kind::Write));
    }

    #[test]
    fn only_a_fetch_of_a_page_goes_out_to_the_net() {
        let ask = |action: &str, command: &str| json!({"action":action,"command":command});
        assert!(goes_out(&ask("page_net", "fetch")));
        assert!(!goes_out(&ask("page_net", "look")));
        assert!(!goes_out(&ask("caldav", "fetch")));
    }
}
