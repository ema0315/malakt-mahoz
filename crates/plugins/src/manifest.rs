use malakt_core::task_events::TaskEventKind;
use malakt_words::say;
use serde::Deserialize;
use serde_json::{json, Value};

pub const API_VERSION: u32 = 1;

pub const FILE: &str = "plugin.toml";

pub const DEFAULT_WASM: &str = "plugin.wasm";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Permission {
    Read,
    Write,
    Files,
}

impl Permission {
    pub fn code(self) -> &'static str {
        match self {
            Permission::Read => "read",
            Permission::Write => "write",
            Permission::Files => "files",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        match code {
            "read" => Some(Permission::Read),
            "write" => Some(Permission::Write),
            "files" => Some(Permission::Files),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Permission::Read => say!("タスク・ワークスペース・担当者・コメントを読む"),
            Permission::Write => {
                say!("タスク・ワークスペース・担当者・コメントを作る・書き換える・削除する")
            }
            Permission::Files => say!("PC で選んだファイルとフォルダーを読む"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Task,
    Workspace,
}

impl Place {
    pub fn code(self) -> &'static str {
        match self {
            Place::Task => "task",
            Place::Workspace => "workspace",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub id: String,
    pub title: String,
    pub on: Place,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingKind {
    Text,
    Toggle,
    Select,
}

impl SettingKind {
    pub fn code(self) -> &'static str {
        match self {
            SettingKind::Text => "text",
            SettingKind::Toggle => "toggle",
            SettingKind::Select => "select",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    pub id: String,
    pub title: String,
    #[serde(rename = "type")]
    pub kind: SettingKind,
    #[serde(default)]
    pub default: Option<Value>,
    #[serde(default)]
    pub options: Vec<String>,
}

pub fn not_an_option(title: &str, options: &[String]) -> String {
    say!(
        "設定「{title}」は {options} のどれかにしてください",
        title,
        options = options.join(say!("・"; "list"))
    )
}

impl Setting {
    pub fn initial(&self) -> Value {
        match (&self.default, self.kind) {
            (Some(value), _) => value.clone(),
            (None, SettingKind::Text) => json!(""),
            (None, SettingKind::Toggle) => json!(false),
            (None, SettingKind::Select) => json!(self.options.first().cloned().unwrap_or_default()),
        }
    }

    pub fn check(&self, value: &Value) -> Result<(), String> {
        match (self.kind, value) {
            (SettingKind::Text, Value::String(text)) if text.chars().count() <= MAX_TEXT_CHARS => {
                Ok(())
            }
            (SettingKind::Text, Value::String(_)) => Err(say!(
                "設定「{title}」は {MAX_TEXT_CHARS} 文字までにしてください",
                title = self.title,
                MAX_TEXT_CHARS
            )),
            (SettingKind::Text, _) => Err(say!(
                "設定「{title}」は文字にしてください",
                title = self.title
            )),
            (SettingKind::Toggle, Value::Bool(_)) => Ok(()),
            (SettingKind::Toggle, _) => Err(say!(
                "設定「{title}」は true か false にしてください",
                title = self.title
            )),
            (SettingKind::Select, Value::String(text)) if self.options.contains(text) => Ok(()),
            (SettingKind::Select, _) => Err(not_an_option(&self.title, &self.options)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    pub name: String,
    pub description: String,
    #[serde(default = "empty_input")]
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watch {
    pub id: String,
    pub title: String,
}

fn empty_input() -> Value {
    json!({"type": "object", "properties": {}})
}

pub fn tool_name(plugin: &str, tool: &str) -> String {
    format!("{plugin}__{tool}")
}

pub fn split_tool_name(name: &str) -> Option<(&str, &str)> {
    name.split_once("__")
        .filter(|(plugin, tool)| is_id(plugin) && is_tool(tool))
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub css: String,
    #[serde(default)]
    pub table: String,
    #[serde(default)]
    pub data: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    #[serde(default)]
    pub styles: Vec<Resource>,
    #[serde(default)]
    pub sounds: Vec<Resource>,
    #[serde(default)]
    pub languages: Vec<Resource>,
    pub id: String,
    pub name: String,
    pub version: String,
    pub api: u32,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub permissions: Vec<Permission>,
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default = "default_wasm")]
    pub wasm: String,
    #[serde(default)]
    pub wasm_base64: Option<String>,
    #[serde(default)]
    pub commands: Vec<Command>,
    #[serde(default)]
    pub settings: Vec<Setting>,
    #[serde(default)]
    pub fields: Vec<Field>,
    #[serde(default)]
    pub columns: Vec<Column>,
    #[serde(default)]
    pub tools: Vec<Tool>,
    #[serde(default)]
    pub watches: Vec<Watch>,
    #[serde(default)]
    pub events: Vec<TaskEventKind>,
}

fn default_wasm() -> String {
    DEFAULT_WASM.into()
}

const MAX_ID_CHARS: usize = 64;
const MAX_HOST_CHARS: usize = 253;
const MAX_NAME_CHARS: usize = 60;
pub const MAX_TEXT_CHARS: usize = 1000;
pub const MAX_TOOL_NAME: usize = 64;
const MAX_DESCRIPTION_CHARS: usize = 1000;

fn is_tool(text: &str) -> bool {
    text.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !text.ends_with('_')
        && !text.contains("__")
}

fn is_host(text: &str) -> bool {
    let labels = text.split('.');
    let last = text.rsplit('.').next().unwrap_or_default();
    text.len() <= MAX_HOST_CHARS
        && text.contains('.')
        && last.chars().any(|c| c.is_ascii_lowercase())
        && labels.into_iter().all(|label| {
            !label.is_empty()
                && label
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

fn titled(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && text.chars().count() <= MAX_NAME_CHARS
}

fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_ID_CHARS
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !text.starts_with('-')
}

impl Manifest {
    pub fn materials_line(&self) -> Option<String> {
        let (styles, sounds) = (self.styles.len(), self.sounds.len());
        (styles + sounds > 0).then(|| say!("背景 {styles} 件・通知音 {sounds} 件", styles, sounds))
    }

    pub fn language_lines(&self) -> impl Iterator<Item = String> + '_ {
        self.languages.iter().map(|language| {
            let title = format!("{} ({})", language.title, language.id);
            say!("表示言語「{title}」", title)
        })
    }

    pub fn is_pack(&self) -> bool {
        !self.styles.is_empty() || !self.sounds.is_empty() || !self.languages.is_empty()
    }

    pub fn materials(&self) -> impl Iterator<Item = &Resource> {
        let languages = self.languages.iter();
        self.styles.iter().chain(&self.sounds).chain(languages)
    }

    pub fn materials_mut(&mut self) -> impl Iterator<Item = &mut Resource> {
        let languages = self.languages.iter_mut();
        self.styles
            .iter_mut()
            .chain(&mut self.sounds)
            .chain(languages)
    }

    fn texts(&self) -> impl Iterator<Item = &String> {
        let settings = self.settings.iter();
        [&self.name, &self.version, &self.description]
            .into_iter()
            .chain(self.materials().map(|item| &item.title))
            .chain(self.commands.iter().map(|c| &c.title))
            .chain(self.fields.iter().map(|f| &f.title))
            .chain(self.columns.iter().map(|c| &c.title))
            .chain(self.tools.iter().map(|t| &t.description))
            .chain(settings.flat_map(|s| std::iter::once(&s.title).chain(&s.options)))
    }

    pub fn parse(text: &str) -> Result<Manifest, String> {
        let mut manifest: Manifest = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        manifest.permissions.sort_unstable();
        manifest.permissions.dedup();
        manifest.hosts.sort_unstable();
        manifest.hosts.dedup();
        manifest.events.sort_unstable();
        manifest.events.dedup();
        let mut problems = Vec::new();
        if !is_id(&manifest.id) {
            problems.push(say!(
                "id「{id}」は英小文字・数字・- の {MAX_ID_CHARS} 文字までにしてください",
                id = manifest.id,
                MAX_ID_CHARS
            ));
        }
        for text in manifest.texts().filter(|t| !malakt_words::is_plain_text(t)) {
            let text: String = text.chars().take(MAX_NAME_CHARS).collect();
            problems.push(say!(
                "見えない文字か制御文字があります: {text}",
                text = text.escape_debug()
            ));
        }
        let name = manifest.name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME_CHARS {
            problems.push(say!(
                "name は 1〜{MAX_NAME_CHARS} 文字にしてください",
                MAX_NAME_CHARS
            ));
        }
        if manifest.version.trim().is_empty() || manifest.version.chars().count() > MAX_NAME_CHARS {
            problems.push(say!(
                "version は 1〜{MAX_NAME_CHARS} 文字にしてください",
                MAX_NAME_CHARS
            ));
        }
        if manifest.api != API_VERSION {
            problems.push(say!(
                "api {api} には対応していません（このアプリは {API_VERSION}）",
                api = manifest.api,
                API_VERSION
            ));
        }
        for host in manifest.hosts.iter().filter(|host| !is_host(host)) {
            problems.push(say!(
                "hosts の「{host}」は api.example.com の形の小文字のホスト名にしてください",
                host = host.escape_debug()
            ));
        }
        let wasm = std::path::Path::new(&manifest.wasm);
        if wasm.is_absolute()
            || wasm
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            problems.push(say!(
                "wasm「{wasm}」は、plugin.toml のフォルダーの中のファイルにしてください",
                wasm = manifest.wasm
            ));
        }
        let mut seen = std::collections::HashSet::new();
        for command in &manifest.commands {
            if !is_id(&command.id) {
                problems.push(say!(
                    "コマンドの id「{id}」は英小文字・数字・- にしてください",
                    id = command.id
                ));
            } else if !seen.insert(command.id.as_str()) {
                problems.push(say!(
                    "コマンドの id「{id}」が 2 つあります",
                    id = command.id
                ));
            }
            let title = command.title.trim();
            if title.is_empty() || title.chars().count() > MAX_NAME_CHARS {
                problems.push(say!(
                    "コマンド「{id}」の title は 1〜{MAX_NAME_CHARS} 文字にしてください",
                    id = command.id,
                    MAX_NAME_CHARS
                ));
            }
        }
        if manifest.is_pack() {
            if !manifest.commands.is_empty()
                || !manifest.fields.is_empty()
                || !manifest.columns.is_empty()
                || !manifest.tools.is_empty()
                || !manifest.watches.is_empty()
                || !manifest.events.is_empty()
                || !manifest.permissions.is_empty()
                || !manifest.hosts.is_empty()
                || !manifest.settings.is_empty()
                || manifest.wasm != DEFAULT_WASM
                || manifest.wasm_base64.is_some()
            {
                problems.push(say!("スタイルと音のプラグインには実行機能を追加できません").into());
            }
            for language in &manifest.languages {
                if !malakt_words::is_code(&language.id)
                    || !malakt_words::is_plain_name(&language.title)
                    || language.file.is_empty() == language.table.is_empty()
                {
                    problems.push(say!("素材の指定を確認してください: {id}", id = language.id));
                }
            }
            let mut looks = manifest.styles.iter().chain(&manifest.sounds);
            if looks.any(|item| !item.table.is_empty())
                || manifest.languages.iter().any(|item| !item.css.is_empty())
            {
                problems.push(say!("素材の指定を確認してください: {id}", id = manifest.id));
            }
            for (items, sound) in [
                (&manifest.styles, false),
                (&manifest.sounds, true),
                (&manifest.languages, false),
            ] {
                let mut ids = std::collections::HashSet::new();
                for item in items {
                    if !is_id(&item.id)
                        || !ids.insert(&item.id)
                        || !titled(&item.title)
                        || (item.file.is_empty()
                            && (sound || item.css.is_empty() && item.table.is_empty()))
                        || (sound && !item.css.is_empty())
                        || (item.data.is_some() && item.file.is_empty())
                        || item.file.contains(['/', '\\', ':'])
                        || matches!(item.file.as_str(), "." | "..")
                    {
                        problems.push(say!("素材の指定を確認してください: {id}", id = item.id));
                    }
                }
            }
        }
        manifest.check_parts(&mut problems);
        if problems.is_empty() {
            Ok(manifest)
        } else {
            Err(problems.join(say!("。")))
        }
    }

    fn check_parts(&self, problems: &mut Vec<String>) {
        let ids = |what: &str, list: Vec<(&str, &str)>, problems: &mut Vec<String>| {
            let mut seen = std::collections::HashSet::new();
            for (id, title) in list {
                if !is_id(id) {
                    problems.push(say!(
                        "{what}の id「{id}」は英小文字・数字・- にしてください",
                        what,
                        id
                    ));
                } else if !seen.insert(id) {
                    problems.push(say!("{what}の id「{id}」が 2 つあります", what, id));
                }
                if !titled(title) {
                    problems.push(say!(
                        "{what}「{id}」の title は 1〜{MAX_NAME_CHARS} 文字にしてください",
                        what,
                        id,
                        MAX_NAME_CHARS
                    ));
                }
            }
        };
        ids(
            say!("設定"; "plugin"),
            self.settings
                .iter()
                .map(|s| (s.id.as_str(), s.title.as_str()))
                .collect(),
            problems,
        );
        ids(
            say!("欄"; "plugin"),
            self.fields
                .iter()
                .map(|f| (f.id.as_str(), f.title.as_str()))
                .collect(),
            problems,
        );
        ids(
            say!("列"; "plugin"),
            self.columns
                .iter()
                .map(|c| (c.id.as_str(), c.title.as_str()))
                .collect(),
            problems,
        );
        ids(
            say!("定期実行"; "plugin"),
            self.watches
                .iter()
                .map(|w| (w.id.as_str(), w.title.as_str()))
                .collect(),
            problems,
        );
        for setting in &self.settings {
            match setting.kind {
                SettingKind::Select => {
                    let mut seen = std::collections::HashSet::new();
                    if setting.options.is_empty() {
                        problems.push(say!("設定「{id}」の options がありません", id = setting.id));
                    }
                    for option in &setting.options {
                        if option.trim().is_empty() || option.chars().count() > MAX_NAME_CHARS {
                            problems.push(say!(
                                "設定「{id}」の options は 1〜{MAX_NAME_CHARS} 文字にしてください",
                                id = setting.id,
                                MAX_NAME_CHARS
                            ));
                        } else if !seen.insert(option) {
                            problems.push(say!(
                                "設定「{id}」の options に「{option}」が 2 つあります",
                                id = setting.id,
                                option
                            ));
                        }
                    }
                }
                _ if !setting.options.is_empty() => problems.push(say!(
                    "設定「{id}」の options は type = \"select\" のときだけ書けます",
                    id = setting.id
                )),
                _ => {}
            }
            if setting.default.is_some() {
                if let Err(error) = setting.check(&setting.initial()) {
                    problems.push(format!("default: {error}"));
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        for tool in &self.tools {
            if !is_tool(&tool.name) {
                problems.push(say!("ツールの name「{name}」は英小文字で始め、英小文字・数字・_ にしてください（__ と、最後の _ は使えません）", name = tool.name));
            } else if !seen.insert(tool.name.as_str()) {
                problems.push(say!(
                    "ツールの name「{name}」が 2 つあります",
                    name = tool.name
                ));
            } else if tool_name(&self.id, &tool.name).len() > MAX_TOOL_NAME {
                problems.push(say!("ツール「{name}」は、プラグインの id と合わせて {max} 文字までにしてください（{full}）", name = tool.name, max = MAX_TOOL_NAME - 2, full = tool_name(&self.id, &tool.name)));
            }
            let description = tool.description.trim();
            if description.is_empty() || description.chars().count() > MAX_DESCRIPTION_CHARS {
                problems.push(say!("ツール「{name}」の description は 1〜{MAX_DESCRIPTION_CHARS} 文字にしてください", name = tool.name, MAX_DESCRIPTION_CHARS));
            }
            if tool.input.get("type").and_then(Value::as_str) != Some("object") {
                problems.push(say!(
                    "ツール「{name}」の input は type = \"object\" の JSON Schema にしてください",
                    name = tool.name
                ));
            }
        }
    }

    pub fn values(&self, saved: &Value) -> Value {
        let mut out = serde_json::Map::new();
        for setting in &self.settings {
            let value = saved
                .get(&setting.id)
                .filter(|v| setting.check(v).is_ok())
                .cloned()
                .unwrap_or_else(|| setting.initial());
            out.insert(setting.id.clone(), value);
        }
        Value::Object(out)
    }

    pub fn allows(&self, permission: Permission) -> bool {
        self.permissions.contains(&permission)
    }

    pub fn changes_things(&self) -> bool {
        self.allows(Permission::Write) || self.allows(Permission::Files) || !self.hosts.is_empty()
    }

    pub fn sends_files(&self) -> Option<&'static str> {
        let sends = self.allows(Permission::Files) && !self.hosts.is_empty();
        sends.then(|| say!("読んだファイルの中身を接続先に送れます"))
    }

    pub fn event_lines(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.events.iter().map(|kind| match kind {
            TaskEventKind::Added => say!("タスクの追加で実行する"),
            TaskEventKind::Completed => say!("タスクの完了で実行する"),
        })
    }

    pub fn host_lines<'a>(
        &'a self,
        before: Option<&'a Manifest>,
    ) -> impl Iterator<Item = (&'a str, String, bool)> + 'a {
        self.hosts.iter().map(move |host| {
            let added = before.is_some_and(|old| !old.hosts.contains(host));
            let line = say!("{host} に接続する", host = host.as_str());
            (host.as_str(), line, added)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
id = "task-markdown"
name = "Markdown でコピー"
version = "1.0.0"
api = 1
permissions = ["read", "read"]

[[commands]]
id = "copy"
title = "Markdown でコピー"
on = "task"
"#;

    #[test]
    fn watches_read_with_an_id_and_a_title() {
        let text = |id: &str| {
            format!(
                "id = \"a1\"\nname = \"b2\"\nversion = \"1\"\napi = 1\n[[watches]]\nid = \"{id}\"\ntitle = \"c3\"\n"
            )
        };
        let good = Manifest::parse(&text("k3vn8rtc")).unwrap();
        assert_eq!(good.watches[0].id, "k3vn8rtc");
        assert!(Manifest::parse(&text("K3")).is_err());
    }

    #[test]
    fn events_are_the_kinds_of_task_changes() {
        let text = |events: &str| {
            format!("id = \"a1\"\nname = \"b2\"\nversion = \"1\"\napi = 1\nevents = [{events}]\n")
        };
        let good = Manifest::parse(&text("\"completed\", \"added\", \"added\"")).unwrap();
        assert_eq!(good.events, TaskEventKind::ALL);
        assert!(Manifest::parse(&text("\"q7xk2mvp\"")).is_err());
    }

    #[test]
    fn a_plugin_that_reads_files_changes_things_and_says_when_it_can_send_them() {
        let parse = |extra: &str| {
            let text = format!("id = \"a1\"\nname = \"b2\"\nversion = \"1\"\napi = 1\n{extra}\n");
            Manifest::parse(&text).unwrap()
        };
        let reads = parse("permissions = [\"files\"]");
        assert!(reads.changes_things() && reads.sends_files().is_none());
        let sends = parse("permissions = [\"files\"]\nhosts = [\"q7xk2mvp.example\"]");
        assert!(sends.sends_files().is_some());
        assert!(parse("hosts = [\"q7xk2mvp.example\"]")
            .sends_files()
            .is_none());
    }

    #[test]
    fn hosts_are_plain_lowercase_names() {
        let with = |host: &str| {
            Manifest::parse(&format!(
                "id = \"a1\"\nname = \"b2\"\nversion = \"1\"\napi = 1\nhosts = ['{host}']\n"
            ))
        };
        let good = with("api.q7xk2mvp.example").unwrap();
        assert_eq!(good.hosts, ["api.q7xk2mvp.example"]);
        assert!(good.changes_things());
        for host in [
            "q7xk2mvp",
            "Q7xk2mvp.example",
            "*.q7xk2mvp.example",
            "https://q7xk2mvp.example",
            "q7xk2mvp.example:443",
            "q7xk2mvp.example/a",
            "q7xk2mvp..example",
            "127.0.0.1",
        ] {
            assert!(with(host).is_err(), "{host}");
        }
    }

    #[test]
    fn a_manifest_reads() {
        let m = Manifest::parse(GOOD).unwrap();
        assert_eq!(m.id, "task-markdown");
        assert_eq!(m.permissions, [Permission::Read]);
        assert_eq!(m.wasm, DEFAULT_WASM);
        assert_eq!(m.commands[0].on, Place::Task);
        assert!(m.allows(Permission::Read));
        assert!(!m.allows(Permission::Write));
    }

    #[test]
    fn every_problem_is_listed() {
        let bad = r#"
id = "Task Markdown"
name = "x"
version = "1"
api = 2
wasm = "../x.wasm"

[[commands]]
id = ""
title = "x"
on = "task"
"#;
        let error = Manifest::parse(bad).unwrap_err();
        for part in ["Task Markdown", "api 2", "../x.wasm", "コマンドの id「」"] {
            assert!(error.contains(part), "{part}: {error}");
        }
    }

    const PARTS: &str = r#"
[[settings]]
id = "due"
title = "かとんと見当"
type = "toggle"
default = true

[[settings]]
id = "mark"
title = "排"
type = "select"
options = ["[x]", "✓"]

[[settings]]
id = "head"
title = "生とい"
type = "text"

[[fields]]
id = "progress"
title = "て人間と"

[[columns]]
id = "subtasks"
title = "サブタスク"

[[tools]]
name = "checklist"
description = "チェックリストにする"
[tools.input]
type = "object"
required = ["task_id"]
[tools.input.properties.task_id]
type = "string"
"#;

    #[test]
    fn settings_fields_columns_and_tools_read() {
        let m = Manifest::parse(&format!("{GOOD}{PARTS}")).unwrap();
        assert_eq!(m.settings.len(), 3);
        assert_eq!(m.settings[0].initial(), json!(true));
        assert_eq!(m.settings[1].initial(), json!("[x]"));
        assert_eq!(m.settings[2].initial(), json!(""));
        assert_eq!(m.fields[0].title, "て人間と");
        assert_eq!(m.columns[0].id, "subtasks");
        assert_eq!(
            m.tools[0].input,
            json!({"type": "object", "required": ["task_id"], "properties": {"task_id": {"type": "string"}}})
        );
        assert_eq!(
            m.values(&json!({"due": false, "mark": "?", "head": "## 今日", "gone": 1})),
            json!({"due": false, "mark": "[x]", "head": "## 今日"})
        );
        assert_eq!(tool_name(&m.id, "checklist"), "task-markdown__checklist");
        assert_eq!(
            split_tool_name("task-markdown__checklist"),
            Some(("task-markdown", "checklist"))
        );
        assert_eq!(split_tool_name("list_tasks"), None);
        assert_eq!(split_tool_name("plugin_folder"), None);
    }

    #[test]
    fn wrong_parts_are_listed() {
        let bad = r#"
[[settings]]
id = "x"
title = "x"
type = "select"

[[settings]]
id = "y"
title = "y"
type = "toggle"
default = "はい"
options = ["a"]

[[fields]]
id = "f"
title = ""

[[columns]]
id = "c"
title = "c"

[[columns]]
id = "c"
title = "c"

[[tools]]
name = "Bad__name"
description = ""

[[tools]]
name = "ok"
description = "d"
input = { type = "string" }
"#;
        let error = Manifest::parse(&format!("{GOOD}{bad}")).unwrap_err();
        for part in [
            "設定「x」の options がありません",
            "設定「y」の options は",
            "true か false",
            "欄「f」の title",
            "列の id「c」が 2 つ",
            "ツールの name「Bad__name」",
            "description",
            "ツール「ok」の input",
        ] {
            assert!(error.contains(part), "{part}: {error}");
        }
        let long = format!(
            "{GOOD}\n[[tools]]\nname = \"{}\"\ndescription = \"d\"\n",
            "a".repeat(60)
        );
        assert!(Manifest::parse(&long).unwrap_err().contains("文字までに"));
    }

    #[test]
    fn unknown_fields_and_places_are_errors() {
        assert!(Manifest::parse(&format!("{GOOD}\n[extra]\nx = 1\n")).is_err());
        assert!(Manifest::parse(&GOOD.replace("on = \"task\"", "on = \"menu\"")).is_err());
        assert!(Manifest::parse(&GOOD.replace("\"read\", \"read\"", "\"net\"")).is_err());
    }

    #[test]
    fn a_command_place_is_named_by_its_code() {
        assert_eq!(
            [Place::Task.code(), Place::Workspace.code()],
            ["task", "workspace"]
        );
    }

    #[test]
    fn a_version_and_an_option_take_as_many_characters_as_a_name() {
        let versioned = |length: usize| {
            let version = "7".repeat(length);
            Manifest::parse(&format!(
                "id = \"a1\"\nname = \"b2\"\nversion = \"{version}\"\napi = 1\n"
            ))
        };
        assert!(versioned(MAX_NAME_CHARS).is_ok());
        assert!(versioned(MAX_NAME_CHARS + 1).is_err());
        let optioned = |length: usize| {
            let option = "k".repeat(length);
            Manifest::parse(&format!(
                "{GOOD}\n[[settings]]\nid = \"q7\"\ntitle = \"x2\"\ntype = \"select\"\noptions = [\"{option}\"]\n"
            ))
        };
        assert!(optioned(MAX_NAME_CHARS).is_ok());
        assert!(optioned(MAX_NAME_CHARS + 1).is_err());
    }

    #[test]
    fn each_host_is_listed_and_the_ones_added_by_an_update_are_marked() {
        let parse = |hosts: &str| {
            Manifest::parse(&format!(
                "id = \"a1\"\nname = \"b2\"\nversion = \"1\"\napi = 1\nhosts = [{hosts}]\n"
            ))
            .unwrap()
        };
        let old = parse("\"k3vn8rtc.example\"");
        let new = parse("\"k3vn8rtc.example\", \"q7xk2mvp.example\"");
        let line = |host: &'static str, added| (host, format!("{host} に接続する"), added);
        assert_eq!(
            new.host_lines(Some(&old)).collect::<Vec<_>>(),
            [
                line("k3vn8rtc.example", false),
                line("q7xk2mvp.example", true)
            ]
        );
        assert_eq!(
            new.host_lines(None).collect::<Vec<_>>(),
            [
                line("k3vn8rtc.example", false),
                line("q7xk2mvp.example", false)
            ]
        );
    }
}
