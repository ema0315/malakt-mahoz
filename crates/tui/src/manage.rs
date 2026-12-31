use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use crossterm::event::{KeyCode, KeyEvent};
use malakt_core::access::{self as keyring, HoursMode, WEEKDAYS};
use malakt_core::mcp_config::{self, Config, PortMode};
use malakt_core::phones::OUTSIDE;
use malakt_core::{lock, palette, view, Error, Store, WORKSPACE_COLORS};
use malakt_screens::native::{access, tied, Action};
use malakt_screens::screen::View as Screen;
use malakt_words::{say, tell};
use serde_json::{json, Value};

use crate::editor::Editor;
use crate::shelf::{self, Desktop};

pub const SKILLS: &str = "AiRules";
pub const ROUTINES: &str = "AiRoutines";
pub const SCHEDULES: &str = "AiSchedules";
pub const CATCH: &str = "AiCatchRules";
pub const PEOPLE: &str = "People";
pub const BOTS: &str = "AiBots";
pub const PLUGINS: &str = "Plugins";
pub const EXPORT: &str = "Export";
pub const IMPORT: &str = "Import";
pub const SYNC: &str = "PhoneAccess";
pub const KEYS: &str = "McpKeys";
pub const RULES: &str = "McpKeyless";
pub const HTTP: &str = "McpHttp";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Page {
    Skills,
    Routines,
    Schedules,
    Catch,
    People,
    Bots,
    Plugins,
    Export,
    Import,
    Sync,
    Keys,
    Rules,
    Http,
}

impl Page {
    pub fn from_setting(id: &str) -> Option<Self> {
        match id {
            SKILLS => Some(Self::Skills),
            ROUTINES => Some(Self::Routines),
            SCHEDULES => Some(Self::Schedules),
            CATCH => Some(Self::Catch),
            PEOPLE => Some(Self::People),
            BOTS => Some(Self::Bots),
            PLUGINS => Some(Self::Plugins),
            EXPORT => Some(Self::Export),
            IMPORT => Some(Self::Import),
            SYNC => Some(Self::Sync),
            KEYS => Some(Self::Keys),
            RULES => Some(Self::Rules),
            HTTP => Some(Self::Http),
            _ => None,
        }
    }

    fn kind(self) -> &'static str {
        match self {
            Self::Skills => "rule",
            Self::Routines => "routine",
            Self::Schedules => "schedule",
            Self::Catch => "catch",
            Self::People => "person",
            Self::Bots => "bot",
            Self::Plugins
            | Self::Export
            | Self::Import
            | Self::Sync
            | Self::Keys
            | Self::Rules
            | Self::Http => "",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Skills => say!("スキル"; "all"),
            Self::Routines => say!("ルーティン"; "all"),
            Self::Schedules => say!("定時タスク"; "all"),
            Self::Catch => say!("外部通知のルール"),
            Self::People => say!("担当者"),
            Self::Bots => "bot",
            Self::Plugins => say!("プラグイン"),
            Self::Export => say!("エクスポート"),
            Self::Import => say!("インポート"),
            Self::Sync => say!("デバイス間同期"),
            Self::Keys => say!("アクセスキー"),
            Self::Rules => say!("キーなしの接続"),
            Self::Http => say!("HTTP 接続"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Press {
    Nothing,
    Open(String),
    Act(Value),
    Choose(Value),
    Scope(Value),
    Type {
        kind: Value,
        id: Value,
        key: String,
        value: String,
    },
    Run(String),
    Delete(String),
    Plugin {
        command: &'static str,
        id: String,
    },
    Install,
    Web(Web),
    Setting {
        id: String,
        key: String,
        next: Option<Value>,
    },
    Folder {
        command: &'static str,
        path: String,
    },
    AddFolder,
    Attach(String),
    Detach {
        id: String,
        parent: String,
    },
    File(String),
    Share {
        id: String,
        edit: bool,
    },
    Pair,
    Outside(bool),
    Access(Change),
    Enter {
        change: Change,
        value: String,
    },
    Copy(String),
    CopyCommand(String),
    Serve(&'static str),
    CopyUrl(String),
    Autostart(bool),
    PortMode(PortMode),
    Port(u16),
    Host,
    Icons,
    Category(Option<usize>),
    Search(String),
    IconFile,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Web {
    Form,
    Url,
    Version,
    Fetch,
    Renew(String),
    Keep(String),
    Cancel,
}

#[derive(Default)]
struct Adding {
    url: String,
    version: String,
    offer: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub command: &'static str,
    pub id: String,
    pub values: BTreeMap<String, String>,
}

impl Change {
    fn new(command: &'static str, id: &str, values: &[(&str, String)]) -> Self {
        let values = values
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect();
        Self {
            command,
            id: id.to_owned(),
            values,
        }
    }

    fn with(mut self, value: String) -> Self {
        self.values.insert("value".into(), value);
        self
    }

    fn needs_owner(&self, store: &Store) -> malakt_core::Result<bool> {
        if !lock::is_enabled(store)? {
            return Ok(false);
        }
        Ok(match self.command {
            "while_locked" => self.values.get("value").is_some_and(|on| on == "true"),
            "rotate" => store.access_key(&self.id)?.while_locked,
            _ => false,
        })
    }

    pub fn asked(&self) -> &'static str {
        match (self.command, self.values.contains_key("rule")) {
            ("rotate", _) => say!("ロック中も使えるアクセスキーをローテートする"),
            (_, true) => say!("ロック中もキーなしの接続を許可する"),
            _ => say!("ロック中もこのアクセスキーを許可する"),
        }
    }

    pub fn run(&self, store: &mut Store) -> malakt_core::Result<Value> {
        access::run(store, self.command, &self.id, &self.values)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub name: String,
    pub value: String,
    pub press: Press,
    pub swatch: Option<String>,
}

fn line(name: impl Into<String>, value: impl Into<String>, press: Press) -> Line {
    Line {
        name: name.into(),
        value: value.into(),
        press,
        swatch: None,
    }
}

pub enum Step {
    Stay,
    Leave,
    Ran,
    Said(String),
    Pair,
    Verify(Change),
    Copy(String),
    CopyCommand(String),
    Serve(Value),
    CopyUrl(String),
}

#[derive(Default)]
struct Icons {
    q: String,
    category: Option<usize>,
}

pub struct Manage {
    pub of: Page,
    pub at: usize,
    pub lines: Vec<Line>,
    pub editor: Option<Editor>,
    typing: Option<Press>,
    pub open: Option<String>,
    pub locked: bool,
    outside: bool,
    secret: Option<(String, String)>,
    scope: Option<String>,
    choosing: Vec<(Value, usize)>,
    doomed: Option<String>,
    back_to: usize,
    adding: Option<Adding>,
    per_day: Option<String>,
    icons: Option<Icons>,
    picked_from: usize,
    pub app: bool,
    pub server: Option<Value>,
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn failed(error: impl std::fmt::Display) -> Error {
    Error::Invalid(error.to_string())
}

fn run(store: &mut Store, act: Value) -> malakt_core::Result<Value> {
    let act: malakt_screens::act::Act = serde_json::from_value(act).map_err(failed)?;
    act.run(store)
        .map_err(|e| Error::Invalid(malakt_screens::told(&e)))
}

fn native(store: &mut Store, ask: Value) -> malakt_core::Result<Value> {
    let ask: Action = serde_json::from_value(ask).map_err(failed)?;
    ask.run(store)
        .map_err(|e| Error::Invalid(malakt_screens::told(&e)))
}

fn entries(menu: &Value) -> Vec<Line> {
    let shown = list(menu).iter().filter_map(|entry| {
        let name = text(&entry["name"]);
        let press = if let Some(category) = entry.get("category") {
            Press::Category(category.as_u64().map(|at| at as usize))
        } else if !entry["act"].is_null() {
            Press::Act(entry["act"].clone())
        } else if !entry["set"].is_null() {
            Press::Scope(entry["set"]["scope"].clone())
        } else if !entry["menu"].is_null() {
            Press::Choose(entry["menu"].clone())
        } else if entry["kind"] == "heading" || !entry["checked"].is_null() {
            Press::Nothing
        } else {
            return None;
        };
        let mark = if entry["checked"] == true { "✓" } else { "" };
        let mut shown = line(name, mark, press);
        shown.swatch = entry["swatch"].as_str().map(str::to_owned);
        Some(shown)
    });
    shown.collect()
}

fn typed(field: &Value, key: String, value: String) -> Press {
    Press::Type {
        kind: field["put"]["kind"].clone(),
        id: field["put"]["id"].clone(),
        key,
        value,
    }
}

fn see(store: &mut Store, view: Value) -> malakt_core::Result<Value> {
    let view: Screen = serde_json::from_value(view).map_err(failed)?;
    view.read(store).map_err(failed)
}

fn manage<const N: usize>(
    store: &mut Store,
    command: &str,
    values: [(&str, String); N],
) -> malakt_core::Result<Value> {
    let values = values.map(|(key, value)| (key.to_owned(), value));
    let values = values.into();
    tied(Arc::new(Desktop), || {
        malakt_screens::plugins::manage(store, command, values)
    })
    .map_err(|e| Error::Invalid(malakt_screens::told(&e)))
}

fn plugins(store: &mut Store) -> malakt_core::Result<Value> {
    let found = manage(store, "list", [])?;
    let rows: Vec<Value> = list(&found["packages"])
        .iter()
        .map(|plugin| {
            let state = match plugin["enabled"] == true {
                true => say!("有効"),
                false => say!("無効"),
            };
            let changed = text(&plugin["changed"]);
            let mut row = plugin.clone();
            row["state"] = json!({"text":state});
            row["note"] = json!(changed);
            row
        })
        .collect();
    Ok(json!({"rows":rows,"folders":found["folders"],"problems":found["problems"]}))
}

fn folders(shown: &Value, doomed: Option<&str>) -> Vec<Line> {
    let mut lines = vec![line(say!("フォルダー"), "", Press::Nothing)];
    lines.extend(list(&shown["folders"]).iter().map(|folder| {
        let path = text(&folder["path"]);
        let turn = |command| Press::Folder {
            command,
            path: path.clone(),
        };
        let used = folder["on"] == true;
        let (value, press) = match folder["from"].as_str() {
            Some("default") if used => (say!("標準"), turn("off")),
            Some("default") => (say!("追加"), turn("on")),
            Some("setting") if doomed == Some(path.as_str()) => {
                (say!("もう一度押すと外す"), turn("remove_folder"))
            }
            Some("setting") => (say!("外す"), turn("remove_folder")),
            _ => (malakt_plugins::ENV_DIRS, Press::Nothing),
        };
        line(format!("  {path}"), value, press)
    }));
    lines.push(line(say!("フォルダーを追加"), "", Press::AddFolder));
    let problems = list(&shown["problems"]).iter();
    lines.extend(problems.map(|problem| line(text(problem), "", Press::Nothing)));
    lines
}

fn settings(row: &Value) -> Vec<Line> {
    let id = text(&row["id"]);
    let fields = list(&row["fields"]).iter();
    let lines = fields.map(|field| {
        let key = text(&field["id"]);
        let value = &field["value"];
        let (shown, next) = if field["toggle"] == true {
            let on = value == true;
            let mark = if on { say!("オン") } else { say!("オフ") };
            (mark.to_owned(), Some(json!(!on)))
        } else {
            let options = list(&field["options"]);
            let at = options.iter().position(|option| option == value);
            let next = options.iter().cycle().nth(at.map_or(0, |at| at + 1));
            (text(value), next.cloned())
        };
        let press = Press::Setting {
            id: id.clone(),
            key,
            next,
        };
        line(text(&field["name"]), shown, press)
    });
    lines.collect()
}

fn set(store: &mut Store, id: &str, key: &str, value: Value) -> malakt_core::Result<()> {
    let plugins = shelf::open(store).map_err(failed)?;
    let found = plugins.by_hash(id).map_err(failed)?;
    malakt_plugins::shelf::set_value(store, found, key, value).map_err(failed)
}

fn phones(store: &Store) -> malakt_core::Result<Value> {
    let rows: Vec<Value> = store
        .phones()?
        .iter()
        .map(|phone| {
            let seen = match phone.used_at {
                Some(at) => say!("最終接続 {at}", at = view::format_datetime(at)),
                None => say!("未接続").into(),
            };
            json!({
                "id":phone.id,"name":phone.name,"edit":phone.can_edit,
                "state":{"text":permission(phone.can_edit)},"note":seen
            })
        })
        .collect();
    Ok(json!({"rows":rows}))
}

fn keys(store: &Store, rules: bool) -> malakt_core::Result<Value> {
    let mut shown = access::listed(store)?;
    let listed = shown[if rules { "rules" } else { "keys" }].take();
    let presets = shown["presets"].take();
    let rows: Vec<Value> = list(&listed)
        .iter()
        .map(|key| {
            let mut row = key.clone();
            let name = match rules {
                true => text(&key["title"]),
                false => text(&key["name"]),
            };
            let note: Vec<String> = list(&key["facts"]).iter().map(text).collect();
            row["name"] = json!(name);
            row["state"] = json!({"text":key["state"]});
            row["note"] = json!(note.join("  "));
            row["presets"] = presets.clone();
            row
        })
        .collect();
    let empty = match rules {
        true => say!("なし（アクセスキー必須）"),
        false => say!("アクセスキーなし"),
    };
    Ok(json!({"rows":rows,"empty":empty,"weekdays":shown["weekdays"]}))
}

fn clock(value: &Value) -> String {
    keyring::clock(value.as_u64().unwrap_or_default() as u32)
}

fn hours_lines(row: &Value, id: &str, per_day: bool) -> Vec<Line> {
    let mut mode = text(&row["hours"]);
    if per_day && mode != "always" {
        mode = "per_day".into();
    }
    let modes = [
        ("always", HoursMode::Always),
        ("everyday", HoursMode::Everyday),
        ("weekdays", HoursMode::Weekdays),
        ("per_day", HoursMode::PerDay),
    ];
    let at = modes.iter().position(|(m, _)| *m == mode).unwrap_or(0);
    let next = modes[(at + 1) % modes.len()].0.to_owned();
    let change = Change::new("hours", id, &[("value", next)]);
    let label = modes[at].1.label();
    let mut lines = vec![line(say!("利用時間"), label, Press::Access(change))];
    if mode == "always" {
        return lines;
    }
    let days = list(&row["days"]);
    let times = |day: Option<usize>, slots: &Value, indent: &str| {
        let mut lines = Vec::new();
        for (slot, range) in list(slots).iter().enumerate() {
            for (command, name) in [("from", say!("開始時刻")), ("to", say!("終了時刻"))] {
                let mut values = vec![("slot", slot.to_string())];
                values.extend(day.map(|day| ("day", day.to_string())));
                let change = Change::new(command, id, &values);
                let value = clock(&range[command]);
                let press = Press::Enter {
                    change,
                    value: value.clone(),
                };
                lines.push(line(format!("{indent}{name}"), value, press));
            }
        }
        lines
    };
    if mode == "per_day" {
        for (day, (name, slots)) in WEEKDAYS.iter().zip(days).enumerate() {
            let on = !list(slots).is_empty();
            let change = Change::new("day", id, &[("day", day.to_string())]);
            let mark = if on { say!("オン") } else { say!("オフ") };
            let name = format!("  {}", tell(name));
            lines.push(line(name, mark, Press::Access(change)));
            lines.extend(times(Some(day), slots, "    "));
        }
    } else if let Some(slots) = days.iter().find(|slots| !list(slots).is_empty()) {
        lines.extend(times(None, slots, "  "));
    }
    lines
}

fn permission(edit: bool) -> &'static str {
    match edit {
        true => say!("編集"),
        false => say!("閲覧のみ"),
    }
}

fn export_path() -> String {
    let today: String = malakt_core::view::now().chars().take(10).collect();
    let name = format!("malakt-mahoz-{today}.zip");
    let home = std::env::home_dir().unwrap_or_default();
    home.join(name).display().to_string()
}

fn expanded(path: &str) -> String {
    match path.strip_prefix("~/").zip(std::env::home_dir()) {
        Some((rest, home)) => home.join(rest).display().to_string(),
        None => path.to_owned(),
    }
}

fn destinations(store: &Store, chosen: Option<&str>) -> malakt_core::Result<Value> {
    let none = (None, say!("未分類").to_owned());
    let all = store.workspaces()?.into_iter();
    let all = all.map(|space| (Some(space.id.to_string()), space.name));
    let mut name = none.1.clone();
    let menu: Vec<Value> = std::iter::once(none)
        .chain(all)
        .map(|(id, label)| {
            let checked = id.as_deref() == chosen;
            if checked {
                name = label.clone();
            }
            json!({"name":label,"set":{"scope":id},"checked":checked})
        })
        .collect();
    Ok(json!({"scope":{"name":name,"menu":menu}}))
}

fn people(shown: Value) -> Value {
    let rows: Vec<Value> = list(&shown["rows"])
        .iter()
        .map(|person| {
            let scope = &person["scope"];
            let fields = match scope.is_null() {
                true => Vec::new(),
                false => vec![json!({
                    "look":"menu","name":say!("ワークスペース"),
                    "text":scope["text"],"menu":scope["menu"]
                })],
            };
            json!({
                "id":person["id"],"name":person["name"],"tip":say!("名前"),
                "note":scope["text"],"stays":person["self"],"fields":fields
            })
        })
        .collect();
    json!({"add":say!("担当者を追加"),"rows":rows})
}

fn menu(name: impl Into<String>, entries: Vec<Value>) -> Value {
    let on = entries.iter().filter(|e| e["checked"] == true);
    let on: Vec<String> = on.map(|e| text(&e["name"])).collect();
    json!({"look":"menu","name":name.into(),"text":on.join(say!("、")),"menu":entries})
}

fn choice(name: impl Into<String>, on: &Value, act: &Value) -> Value {
    json!({"name":name.into(),"checked":on == &Value::Bool(true),"act":act})
}

fn icon_shown(icon: &Value) -> String {
    let name = text(icon);
    match name.starts_with(malakt_core::icon::CUSTOM_PREFIX) {
        true => say!("画像").into(),
        false => name,
    }
}

fn colors(id: &Value, held: &Value) -> Value {
    let chosen = held["color"].as_str();
    let pick = |color: Option<&str>| {
        let act = json!({"act":"bot_icon","id":id,"icon":held["icon"],"color":color});
        let name = color.unwrap_or(say!("標準"));
        let mut entry = choice(name, &json!(color == chosen), &act);
        entry["swatch"] = json!(color.and_then(palette::tint));
        entry
    };
    let mut all = vec![pick(None)];
    all.extend(WORKSPACE_COLORS.iter().map(|color| pick(Some(color))));
    menu(say!("色"), all)
}

fn backdrops(held: &Value) -> Value {
    let mut pictures = 0;
    let all = list(&held["backdrops"]).iter().map(|row| {
        let mut name = text(&row["name"]);
        if !row["picture"].is_null() {
            pictures += 1;
            name = format!("{name} {pictures}");
        }
        choice(name, &row["on"], &row["act"])
    });
    menu(say!("背景"), all.collect())
}

fn effects(held: &Value) -> Vec<Value> {
    let rows = list(&held["effects"]).iter().map(|row| {
        let mark = if row["on"] == true { "✓" } else { "" };
        let name = format!("  {}", text(&row["name"]));
        json!({"look":"button","name":name,"value":mark,"act":row["act"]})
    });
    rows.collect()
}

fn shadows(held: &Value) -> Vec<Value> {
    let groups = list(&held["shadows"]).iter().map(|group| {
        let all = list(group).iter();
        let all: Vec<Value> = all
            .map(|row| choice(text(&row["name"]), &row["on"], &row["act"]))
            .collect();
        let chosen = all.iter().find(|e| e["checked"] == true);
        let name = chosen.or(all.first()).map(|e| text(&e["name"]));
        json!({"look":"menu","name":name,"menu":all})
    });
    groups.collect()
}

fn bubbles(held: &Value) -> Vec<Value> {
    let sides = list(&held["bubbles"]).iter().map(|side| {
        let all = list(&side["rows"]).iter().map(|row| {
            let fill = row["fill"].as_str();
            let name = match fill {
                _ if row["act"].is_null() => say!("カスタム"),
                Some(fill) => fill,
                None => say!("標準"),
            };
            let mut entry = choice(name, &row["on"], &row["act"]);
            entry["swatch"] = json!(fill);
            entry
        });
        menu(text(&side["name"]), all.collect())
    });
    sides.collect()
}

fn bot(face: &Value, held: &Value) -> Value {
    let id = &face["id"];
    let memories: Vec<Value> = list(&held["memories"]).to_vec();
    let mut fields = vec![
        held["instructions"].clone(),
        json!({"look":"icons","name":say!("アイコン"),"text":icon_shown(&face["icon"])}),
        colors(id, held),
        backdrops(held),
    ];
    fields.extend(effects(held));
    fields.extend(shadows(held));
    fields.extend(bubbles(held));
    fields.push(held["checkIn"].clone());
    fields.push(json!({"look":"acts","name":say!("覚えたこと"),"rows":memories}));
    let main = face["main"] == true;
    if !main {
        let act = json!({"act":"main_bot","id":id});
        fields.push(json!({"look":"button","name":say!("メインにする"),"act":act}));
    }
    json!({"id":id,"name":face["name"],"tip":say!("名前"),"stays":main,"fields":fields})
}

fn icon_lines(store: &mut Store, icons: &Icons, id: &str) -> malakt_core::Result<Vec<Line>> {
    let held = see(store, json!({"view":"bot","id":id}))?;
    let found = see(
        store,
        json!({"view":"glyphs","q":icons.q,"category":icons.category}),
    )?;
    let chosen = held["icon"].as_str();
    let pick = |name: &str, shown: String| {
        let act = json!({"act":"bot_icon","id":id,"icon":name,"color":held["color"]});
        let mark = if chosen == Some(name) { "✓" } else { "" };
        line(shown, mark, Press::Act(act))
    };
    let mut all = vec![json!({"name":say!("すべて"),"category":null,"checked":false})];
    let categories = list(&found["categories"]).iter();
    all.extend(categories.map(|c| json!({"name":c["name"],"category":c["value"],"checked":false})));
    let at = icons.category.map_or(0, |at| at + 1);
    let named = all.get(at).map(|c| text(&c["name"])).unwrap_or_default();
    let mut lines = vec![
        line(
            say!("検索"),
            icons.q.clone(),
            Press::Search(icons.q.clone()),
        ),
        line(named, "▸", Press::Choose(json!(all))),
        line(say!("画像を追加"), "", Press::IconFile),
    ];
    let own = list(&found["own"]).iter().enumerate();
    lines.extend(own.map(|(at, name)| {
        let shown = format!("{} {}", say!("画像"), at + 1);
        pick(&text(name), shown)
    }));
    let glyphs = list(&found["icons"]).iter();
    lines.extend(glyphs.map(|name| pick(&text(name), text(name))));
    Ok(lines)
}

fn fields(field: &Value) -> Vec<Line> {
    let (id, name) = (text(&field["id"]), text(&field["name"]));
    let labelled = |fallback: &str| match name.is_empty() {
        true => fallback.to_owned(),
        false => name.clone(),
    };
    match field["look"].as_str().unwrap_or_default() {
        "text" | "area" => {
            let value = text(&field["value"]);
            let hint = text(&field["hint"]);
            let press = typed(field, id, value.clone());
            vec![line(labelled(&hint), value, press)]
        }
        "words" => vec![line(name, text(&field["value"]), Press::Nothing)],
        "menu" => {
            let mut about = vec![text(&field["text"]), text(&field["note"])];
            about.retain(|word| !word.is_empty());
            let chosen = Press::Choose(field["menu"].clone());
            let mut lines = vec![line(name, about.join("  "), chosen)];
            lines.extend(list(&field["roles"]).iter().map(|role| {
                let person = format!("  {}", text(&role["name"]));
                let menu = Press::Choose(role["menu"].clone());
                line(person, text(&role["text"]), menu)
            }));
            lines
        }
        "urls" | "labels" | "tags" | "rows" => held(field, &id, name),
        "button" => {
            let act = Press::Act(field["act"].clone());
            vec![line(name, text(&field["value"]), act)]
        }
        "icons" => vec![line(name, text(&field["text"]), Press::Icons)],
        "acts" => {
            let mut lines = vec![line(name, "", Press::Nothing)];
            lines.extend(list(&field["rows"]).iter().map(|row| {
                let shown = format!("  × {}", text(&row["text"]));
                line(shown, "", Press::Act(row["act"].clone()))
            }));
            lines
        }
        "files" if field["schedule"].is_string() => attached(field, name),
        "files" => {
            let names: Vec<String> = list(&field["rows"])
                .iter()
                .map(|r| text(&r["text"]))
                .collect();
            vec![line(name, names.join(say!("、")), Press::Nothing)]
        }
        _ => Vec::new(),
    }
}

fn attached(field: &Value, name: String) -> Vec<Line> {
    let parent = text(&field["schedule"]);
    let mut lines = vec![line(name, "", Press::Nothing)];
    lines.extend(list(&field["rows"]).iter().map(|row| {
        let detach = Press::Detach {
            id: text(&row["id"]),
            parent: parent.clone(),
        };
        let shown = format!("  × {}", text(&row["text"]));
        line(shown, text(&row["size"]), detach)
    }));
    let add = say!("ファイルを添付");
    lines.push(line(format!("  + {add}"), "", Press::Attach(parent)));
    lines
}

fn held(field: &Value, id: &str, name: String) -> Vec<Line> {
    let mut lines = vec![line(name, text(&field["note"]), Press::Nothing)];
    lines.extend(list(&field["rows"]).iter().enumerate().map(|(at, row)| {
        let value = match id {
            "subtasks" => json!(at),
            _ => row["id"].clone(),
        };
        let act = json!({
            "act":"put","kind":field["put"]["kind"],"id":field["put"]["id"],
            "key":format!("{id}.remove"),"value":value
        });
        let shown = format!("  × {}", text(&row["text"]));
        line(shown, "", Press::Act(act))
    }));
    let add = typed(field, id.to_owned(), String::new());
    lines.push(line(format!("  + {}", text(&field["hint"])), "", add));
    if !field["reset"].is_null() {
        let reset = &field["reset"];
        let act = Press::Act(reset["act"].clone());
        lines.push(line(format!("  {}", text(&reset["name"])), "", act));
    }
    lines
}

impl Manage {
    pub fn new(of: Page) -> Self {
        Self {
            of,
            at: 0,
            lines: Vec::new(),
            editor: None,
            typing: None,
            open: None,
            locked: false,
            outside: false,
            secret: None,
            scope: None,
            choosing: Vec::new(),
            doomed: None,
            back_to: 0,
            adding: None,
            per_day: None,
            icons: None,
            picked_from: 0,
            app: false,
            server: None,
        }
    }

    fn shown(&self, store: &mut Store) -> malakt_core::Result<Value> {
        Ok(match self.of {
            Page::Plugins => plugins(store)?,
            Page::Sync => phones(store)?,
            Page::Keys | Page::Rules => keys(store, self.of == Page::Rules)?,
            Page::Export | Page::Http => json!({}),
            Page::Import => destinations(store, self.scope.as_deref())?,
            Page::People => people(see(store, json!({"view":"people"}))?),
            Page::Bots => {
                let mut shown = see(store, json!({"view":"bots"}))?;
                for row in shown["rows"].as_array_mut().into_iter().flatten() {
                    if self.open.as_deref() == row["id"].as_str() {
                        let held = see(store, json!({"view":"bot","id":row["id"]}))?;
                        *row = bot(row, &held);
                    }
                }
                shown
            }
            _ => see(
                store,
                json!({"view":"auto","kind":self.of.kind(),"workspace":self.scope}),
            )?,
        })
    }

    pub fn read(&mut self, store: &mut Store) -> malakt_core::Result<()> {
        let shown = self.shown(store)?;
        self.outside = store.setting(OUTSIDE)?.is_some();
        let found = self
            .open
            .as_ref()
            .and_then(|id| list(&shown["rows"]).iter().find(|r| r["id"] == id.as_str()));
        if found.is_none() {
            self.open = None;
        }
        let picking = match (&self.icons, found, self.choosing.last()) {
            (Some(icons), Some(row), None) => Some(icon_lines(store, icons, &text(&row["id"]))?),
            _ => None,
        };
        self.lines = match (self.choosing.last(), found) {
            _ if self.of == Page::Http => self.http(mcp_config::config(store)?),
            _ if picking.is_some() => picking.unwrap_or_default(),
            _ if self.adding.is_some() => self.adding_lines(&shown),
            (Some((menu, _)), _) => entries(menu),
            (None, Some(row)) => self.item(row),
            (None, None) => self.index(&shown),
        };
        self.at = self.at.min(self.lines.len().saturating_sub(1));
        Ok(())
    }

    fn url(&self) -> Option<&str> {
        self.server.as_ref()?["url"].as_str()
    }

    fn port(&self) -> Option<u16> {
        self.url()?;
        let port = self.server.as_ref()?["port"].as_u64()?;
        u16::try_from(port).ok()
    }

    fn http(&self, config: Config) -> Vec<Line> {
        let mut lines = Vec::new();
        let state = match self.url() {
            Some(url) => format!("{}  {url}", say!("受付中")),
            None if self.server.is_some() => say!("停止中").into(),
            None => String::new(),
        };
        if self.app {
            lines.push(line(say!("状態"), state, Press::Nothing));
        }
        lines.push(match self.url() {
            _ if !self.app => line(say!("起動する"), say!("アプリで行います"), Press::Nothing),
            Some(_) => line(say!("停止する"), "", Press::Serve("stop")),
            None => line(say!("起動する"), "", Press::Serve("start")),
        });
        if let Some(url) = self.url() {
            let copy = Press::CopyUrl(url.to_owned());
            lines.push(line(say!("URL をコピー"), "", copy));
        }
        let auto = match config.autostart {
            true => say!("オン"),
            false => say!("オフ"),
        };
        let turned = Press::Autostart(!config.autostart);
        lines.push(line(say!("起動時に自動起動"), auto, turned));
        let other = match config.mode {
            PortMode::Auto => PortMode::Fixed,
            PortMode::Fixed => PortMode::Auto,
        };
        let turned = Press::PortMode(other);
        lines.push(line(say!("ポート番号"), config.mode.label(), turned));
        let port = self.port().unwrap_or(config.port);
        let press = match config.mode {
            PortMode::Auto => Press::Nothing,
            PortMode::Fixed => Press::Port(config.port),
        };
        lines.push(line(say!("ポート"), port.to_string(), press));
        lines.push(line(say!("ホスト"), config.host, Press::Host));
        lines
    }

    fn serving(&self, command: &str, config: Config) -> Value {
        json!({
            "do":"mcp","command":command,
            "fixed":config.mode == PortMode::Fixed,"port":config.port,"host":config.host
        })
    }

    fn serve_with(&mut self, store: &mut Store, config: Config) -> malakt_core::Result<Step> {
        if self.app && self.url().is_some() {
            return Ok(Step::Serve(self.serving("start", config)));
        }
        lock::write_while_unlocked(store, |s| mcp_config::save(s, &config))?;
        Ok(Step::Stay)
    }

    fn index(&self, shown: &Value) -> Vec<Line> {
        if let Page::Export | Page::Import = self.of {
            let (name, path) = match self.of {
                Page::Export => (say!("保存先"), export_path()),
                _ => (say!("ファイル"), String::new()),
            };
            let mut lines = vec![line(name, path.clone(), Press::File(path))];
            let scope = &shown["scope"];
            if !scope.is_null() {
                let chosen = Press::Choose(scope["menu"].clone());
                lines.push(line(say!("ワークスペース"), text(&scope["name"]), chosen));
            }
            return lines;
        }
        let scope = &shown["scope"];
        let mut lines = Vec::new();
        if !scope.is_null() {
            let chosen = Press::Choose(scope["menu"].clone());
            lines.push(line(say!("ワークスペース"), text(&scope["name"]), chosen));
        }
        lines.extend(list(&shown["rows"]).iter().map(|row| {
            let mut about = vec![text(&row["state"]["text"])];
            about.push(text(&row["note"]));
            about.retain(|word| !word.is_empty());
            line(
                text(&row["name"]),
                about.join("  "),
                Press::Open(text(&row["id"])),
            )
        }));
        if let Page::Keys | Page::Rules = self.of {
            if lines.is_empty() {
                lines.push(line(text(&shown["empty"]), "", Press::Nothing));
            }
            let (command, name) = match self.of {
                Page::Keys => ("issue", say!("アクセスキーを発行")),
                _ => ("add_rule", say!("キーなしで使える時間を追加")),
            };
            let change = Change::new(command, "", &[]);
            lines.push(line(name, "", Press::Access(change)));
        }
        lines.extend(list(&shown["lost"]).iter().map(|lost| {
            let name = say!("「{name}」を戻す", name = text(&lost["name"]));
            line(name, "", Press::Act(lost["act"].clone()))
        }));
        if !shown["add"].is_null() {
            let make = json!({"act":"make","kind":self.of.kind(),"workspace":self.scope});
            lines.push(line(text(&shown["add"]), "", Press::Act(make)));
        }
        if self.of == Page::Plugins {
            lines.push(line(say!("プラグインを追加"), "", Press::Install));
            let form = Press::Web(Web::Form);
            lines.push(line(say!("URL から追加"), "", form));
            lines.extend(folders(shown, self.doomed.as_deref()));
        }
        if self.of == Page::Sync {
            if self.locked {
                let mark = if self.outside {
                    say!("オン")
                } else {
                    say!("オフ")
                };
                let press = Press::Outside(!self.outside);
                lines.push(line(say!("Tailscale で接続"), mark, press));
            }
            lines.push(match self.locked {
                true => line(say!("端末を追加"), say!("アプリで行います"), Press::Pair),
                false => {
                    let needed = say!("アプリのロックをオンにする必要があります");
                    line(needed, "", Press::Nothing)
                }
            });
        }
        lines
    }

    fn adding_lines(&self, shown: &Value) -> Vec<Line> {
        let Some(adding) = &self.adding else {
            return Vec::new();
        };
        let press = Press::Web;
        let cancel = line(say!("キャンセル"), "", press(Web::Cancel));
        let Some(offer) = &adding.offer else {
            let version = match adding.version.is_empty() {
                true => say!("最新").to_owned(),
                false => adding.version.clone(),
            };
            return vec![
                line("URL", adding.url.clone(), press(Web::Url)),
                line(say!("バージョン"), version, press(Web::Version)),
                line(say!("取得"), "", press(Web::Fetch)),
                cancel,
            ];
        };
        let words = |name: &str, value: String| line(name, value, Press::Nothing);
        let warning = say!("ネット上のプラグインです。入手元を信頼できるときだけ追加してください");
        let before = text(&offer["before"]);
        let version = match before.is_empty() {
            true => text(&offer["version"]),
            false => format!("{before} → {}", text(&offer["version"])),
        };
        let mut lines = vec![
            words(warning, String::new()),
            words(say!("名前"), text(&offer["name"])),
            words(say!("バージョン"), version),
            words(say!("説明"), text(&offer["description"])),
            words("URL", text(&offer["url"])),
            words(say!("リビジョン"), text(&offer["revision"])),
        ];
        let allowed = list(&offer["permissions"]).iter();
        lines.extend(allowed.map(|p| words(say!("権限"), text(&p["name"]))));
        let on = list(&shown["rows"])
            .iter()
            .any(|row| row["folder"] == offer["folder"] && row["enabled"] == true);
        let name = match before.is_empty() {
            true => say!("追加する"),
            false => say!("更新する"),
        };
        lines.push(match self.locked && on {
            true => words(name, say!("アプリで行います").into()),
            false => line(name, "", press(Web::Keep(text(&offer["id"])))),
        });
        lines.push(cancel);
        lines
    }

    fn fetch(
        &mut self,
        store: &mut Store,
        asked: [(&str, String); 3],
    ) -> malakt_core::Result<Step> {
        let done = manage(store, "fetch", asked)?;
        if done["offer"].is_null() {
            self.adding = None;
            return Ok(Step::Said(text(&done["notice"])));
        }
        let mut adding = self.adding.take().unwrap_or_default();
        adding.offer = Some(done["offer"].clone());
        self.adding = Some(adding);
        self.at = 0;
        Ok(Step::Stay)
    }

    fn web(&mut self, store: &mut Store, web: Web) -> malakt_core::Result<Step> {
        match web {
            Web::Form => {
                self.back_to = self.at;
                self.adding = Some(Adding::default());
                self.at = 0;
            }
            Web::Url | Web::Version => {
                let adding = self.adding.get_or_insert_with(Adding::default);
                let value = match web {
                    Web::Url => &adding.url,
                    _ => &adding.version,
                };
                self.editor = Some(Editor::with(value));
                self.typing = Some(Press::Web(web));
            }
            Web::Fetch => {
                let Some(adding) = &self.adding else {
                    return Ok(Step::Stay);
                };
                let (url, version) = (adding.url.clone(), adding.version.clone());
                if !url.is_empty() {
                    let asked = [("id", String::new()), ("url", url), ("version", version)];
                    return self.fetch(store, asked);
                }
            }
            Web::Renew(id) => {
                let none = String::new;
                return self.fetch(store, [("id", id), ("url", none()), ("version", none())]);
            }
            Web::Keep(token) => {
                let done = manage(store, "keep", [("id", token)])?;
                self.close_adding();
                self.open = None;
                return Ok(Step::Said(text(&done["notice"])));
            }
            Web::Cancel => self.close_adding(),
        }
        Ok(Step::Stay)
    }

    fn close_adding(&mut self) {
        self.adding = None;
        self.at = self.back_to;
    }

    fn plugin(&self, row: &Value) -> Vec<Line> {
        let id = text(&row["id"]);
        let words = |name: &str, value: String| line(name, value, Press::Nothing);
        let mut lines = vec![
            words(say!("名前"), text(&row["name"])),
            words(say!("バージョン"), text(&row["version"])),
            words(say!("説明"), text(&row["description"])),
        ];
        let allowed = list(&row["permissions"]).iter();
        lines.extend(allowed.map(|p| words(say!("権限"), text(&p["name"]))));
        lines.extend(settings(row));
        if row["online"] == true {
            let renew = Press::Web(Web::Renew(id.clone()));
            lines.push(line(say!("更新"), "", renew));
        }
        let turn = |name: &str, command| {
            let id = id.clone();
            line(name, "", Press::Plugin { command, id })
        };
        lines.push(match row["enabled"] == true {
            true => turn(say!("無効にする"), "disable"),
            false if self.locked => words(say!("有効にする"), say!("アプリで行います").into()),
            false => turn(say!("有効にする"), "enable"),
        });
        lines.push(self.delete(id));
        lines
    }

    fn phone(&self, row: &Value) -> Vec<Line> {
        let id = text(&row["id"]);
        let edit = row["edit"] == true;
        let share = Press::Share {
            id: id.clone(),
            edit: !edit,
        };
        vec![
            line(say!("名前"), text(&row["name"]), Press::Nothing),
            line(say!("権限"), permission(edit), share),
            line(say!("状態"), text(&row["note"]), Press::Nothing),
            self.delete(id),
        ]
    }

    fn access_key(&self, row: &Value) -> Vec<Line> {
        let id = text(&row["id"]);
        let rule = self.of == Page::Rules;
        let press =
            |command, value: String| Press::Access(Change::new(command, &id, &[("value", value)]));
        let enter = |command, value: String| Press::Enter {
            change: Change::new(command, &id, &[]),
            value,
        };
        let mut lines = Vec::new();
        if let Some((_, secret)) = self.secret.as_ref().filter(|(of, _)| *of == id) {
            lines.push(line(say!("キー"), secret.clone(), Press::Nothing));
            let copy = Press::Copy(secret.clone());
            lines.push(line(say!("キーをコピー"), "", copy));
            let command = Press::CopyCommand(secret.clone());
            let name = say!("Claude Code に HTTP で登録するコマンドをコピー");
            lines.push(line(name, "", command));
        }
        if !rule {
            let name = text(&row["name"]);
            lines.push(line(say!("名前"), name.clone(), enter("name", name)));
            lines.push(line(say!("キー"), text(&row["masked"]), Press::Nothing));
            lines.push(line(
                say!("状態"),
                text(&row["state"]["text"]),
                Press::Nothing,
            ));
        }
        let read_only = row["read_only"] == true;
        let ability = match read_only {
            true => say!("読み取りのみ"),
            false => say!("読み書き"),
        };
        let turned = press("read_only", (!read_only).to_string());
        lines.push(line(say!("できること"), ability, turned));
        let open = row["while_locked"] == true;
        let allowed = match open {
            true => say!("アクセスを許可する"),
            false => say!("アクセスを不可能にする"),
        };
        let mut change = Change::new("while_locked", &id, &[("value", (!open).to_string())]);
        if rule {
            change.values.insert("rule".into(), String::new());
        }
        lines.push(line(say!("ロック中"), allowed, Press::Access(change)));
        for (command, name, shown) in [
            ("starts", say!("開始"), "startsText"),
            ("expires", say!("期限"), "expiresText"),
        ] {
            let typed = enter(command, text(&row[command]));
            lines.push(line(name, text(&row[shown]), typed));
        }
        lines.extend(list(&row["presets"]).iter().map(|preset| {
            let name = format!("  {}", text(&preset["name"]));
            line(name, "", press("expires_in", text(&preset["id"])))
        }));
        let per_day = self.per_day.as_deref() == Some(id.as_str());
        lines.extend(hours_lines(row, &id, per_day));
        if !rule {
            lines.push(line(text(&row["issued"]), "", Press::Nothing));
            let name = match self.doomed.as_deref() {
                Some("rotate") => say!("もう一度押すとローテート"),
                _ => say!("ローテート"),
            };
            let rotate = Press::Access(Change::new("rotate", &id, &[]));
            lines.push(line(name, "", rotate));
        }
        let (command, name) = match (rule, self.doomed.as_deref()) {
            (false, Some("revoke")) => ("revoke", say!("もう一度押すと失効")),
            (false, _) => ("revoke", say!("失効させる")),
            (true, Some("remove_rule")) => ("remove_rule", say!("もう一度押すと削除")),
            (true, _) => ("remove_rule", say!("削除")),
        };
        let gone = Press::Access(Change::new(command, &id, &[]));
        lines.push(line(name, "", gone));
        lines
    }

    pub fn took(&mut self, done: &Value) {
        if let Some(secret) = done["secret"].as_str() {
            let id = text(&done["made"]);
            self.secret = Some((id, secret.to_owned()));
        }
        if let Some(id) = done["made"].as_str().filter(|id| !id.is_empty()) {
            if self.open.as_deref() != Some(id) {
                self.back_to = self.at;
                self.open = Some(id.to_owned());
                self.at = 0;
            }
        }
    }

    pub fn shows(&self, id: &str) -> bool {
        self.open.as_deref() == Some(id)
    }

    pub fn forget_secret(&mut self) {
        self.secret = None;
    }

    fn delete(&self, id: String) -> Line {
        let name = match (self.of, self.doomed.is_some()) {
            (Page::Sync, true) => say!("もう一度押すと取り消し"),
            (Page::Sync, false) => say!("登録を取り消す"),
            (_, true) => say!("もう一度押すと削除"),
            (_, false) => say!("削除"),
        };
        line(name, "", Press::Delete(id))
    }

    fn item(&self, row: &Value) -> Vec<Line> {
        match self.of {
            Page::Plugins => return self.plugin(row),
            Page::Sync => return self.phone(row),
            Page::Keys | Page::Rules => return self.access_key(row),
            _ => {}
        }
        let id = text(&row["id"]);
        let name = text(&row["name"]);
        let fixed = row["fixed"] == true;
        let rename = Press::Type {
            kind: json!(self.of.kind()),
            id: json!(id),
            key: "name".into(),
            value: name.clone(),
        };
        let rename = if fixed { Press::Nothing } else { rename };
        let mut lines = vec![line(text(&row["tip"]), name, rename)];
        let state = &row["state"];
        if !state.is_null() {
            let chosen = Press::Choose(state["menu"].clone());
            lines.push(line(text(&state["tip"]), text(&state["text"]), chosen));
        }
        lines.extend(list(&row["fields"]).iter().flat_map(fields));
        if row["run"] == true {
            let run = Press::Run(id.clone());
            lines.push(line(say!("今すぐ実行"), "", run));
        }
        if !fixed && row["stays"] != true {
            lines.push(self.delete(id));
        }
        lines
    }

    pub fn paste(&mut self, pasted: &str) {
        if let Some(editor) = &mut self.editor {
            editor.insert(pasted);
        }
    }

    pub fn hover(&mut self, ix: usize) {
        self.at = ix;
        self.editor = None;
    }

    pub fn scroll(&mut self, up: bool) {
        if self.editor.is_some() {
            return;
        }
        self.at = match up {
            true => self.at.saturating_sub(1),
            false => (self.at + 1).min(self.lines.len().saturating_sub(1)),
        };
    }

    pub fn key(
        &mut self,
        store: &mut Store,
        key: KeyEvent,
        edit: fn(&mut Editor, KeyEvent),
    ) -> malakt_core::Result<Step> {
        if let Some(editor) = &mut self.editor {
            match key.code {
                KeyCode::Esc => self.editor = None,
                KeyCode::Enter
                    if editor.unchanged()
                        && matches!(
                            self.typing,
                            Some(
                                Press::Type { .. }
                                    | Press::Setting { .. }
                                    | Press::Port(_)
                                    | Press::Host
                            )
                        ) =>
                {
                    self.editor = None;
                }
                KeyCode::Enter => {
                    let typed = editor.take();
                    self.editor = None;
                    return self.keep(store, typed);
                }
                _ => edit(editor, key),
            }
            return Ok(Step::Stay);
        }
        let armed = self.doomed.take();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.scroll(true),
            KeyCode::Down | KeyCode::Char('j') => self.scroll(false),
            KeyCode::Esc => {
                if self.adding.is_some() {
                    self.close_adding();
                } else if let Some((_, from)) = self.choosing.pop() {
                    self.at = from;
                } else if self.icons.take().is_some() {
                    self.at = self.picked_from;
                } else if self.open.take().is_some() {
                    self.secret = None;
                    self.at = self.back_to;
                } else {
                    return Ok(Step::Leave);
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                let step = self.press(store, armed)?;
                self.read(store)?;
                return Ok(step);
            }
            _ => {}
        }
        self.read(store)?;
        Ok(Step::Stay)
    }

    fn keep(&mut self, store: &mut Store, typed: String) -> malakt_core::Result<Step> {
        let Some(chosen) = self.typing.take() else {
            return Ok(Step::Stay);
        };
        let path = expanded(typed.trim());
        let step = match &chosen {
            Press::Type { kind, id, key, .. } => {
                run(
                    store,
                    json!({"act":"put","kind":kind,"id":id,"key":key,"value":typed}),
                )?;
                Step::Stay
            }
            Press::Setting { id, key, .. } => {
                set(store, id, key, json!(typed))?;
                Step::Stay
            }
            Press::Search(_) => {
                if let Some(icons) = &mut self.icons {
                    icons.q = typed.trim().to_owned();
                }
                self.at = 0;
                Step::Stay
            }
            Press::Host => {
                let host = match typed.trim() {
                    "" => mcp_config::USUAL_HOST.to_owned(),
                    host => host.to_owned(),
                };
                let config = mcp_config::config(store)?;
                self.serve_with(store, Config { host, ..config })?
            }
            Press::Port(_) => {
                let typed = typed.trim();
                let invalid = || {
                    let why = say!("ポート番号は 1〜65535 の数字です: {text}", text = typed);
                    Error::Invalid(why)
                };
                let port = typed.parse().ok().filter(|port| *port > 0);
                let port = port.ok_or_else(invalid)?;
                let config = mcp_config::config(store)?;
                self.serve_with(store, Config { port, ..config })?
            }
            Press::Web(web) => {
                let adding = self.adding.get_or_insert_with(Adding::default);
                match web {
                    Web::Url => adding.url = typed.trim().to_owned(),
                    _ => adding.version = typed.trim().to_owned(),
                }
                Step::Stay
            }
            Press::Enter { change, .. } => {
                let mut value = typed.trim().to_owned();
                if ["from", "to"].contains(&change.command) {
                    let invalid = || Error::Invalid(say!("時刻は 0:00 から 24:00 です").into());
                    value = keyring::parse_clock(&value)
                        .ok_or_else(invalid)?
                        .to_string();
                }
                change.clone().with(value).run(store)?;
                Step::Stay
            }
            _ if typed.trim().is_empty() => Step::Stay,
            Press::Attach(id) => {
                let ask = json!({"action":"attach","id":id,"path":path,"schedule":true});
                native(store, ask)?;
                Step::Stay
            }
            Press::Install => {
                manage(store, "install", [("path", path)])?;
                Step::Stay
            }
            Press::AddFolder => {
                manage(store, "add_folder", [("path", path)])?;
                Step::Stay
            }
            Press::File(_) if self.of == Page::Export => {
                if Path::new(&path).exists() {
                    return Err(Error::Invalid(say!("同じ名前のファイルがあります").into()));
                }
                let done = run(store, json!({"act":"export","path":path}))?;
                Step::Said(text(&done["notice"]))
            }
            Press::IconFile => {
                let png = malakt_ai::picture::fit_file(Path::new(&path)).map_err(Error::Invalid)?;
                let id = self.open.clone().unwrap_or_default();
                let color = store.ai_bot(&id)?.color;
                let icon = lock::write_while_unlocked(store, |s| s.add_custom_icon(&png))?;
                run(
                    store,
                    json!({"act":"bot_icon","id":id,"icon":icon,"color":color}),
                )?;
                self.icons = None;
                self.at = self.picked_from;
                Step::Stay
            }
            Press::File(_) => {
                let done = run(
                    store,
                    json!({"act":"import","scope":self.scope.as_deref().unwrap_or_default(),"path":path}),
                )?;
                Step::Said(text(&done["notice"]))
            }
            _ => Step::Stay,
        };
        self.read(store)?;
        Ok(step)
    }

    fn press(&mut self, store: &mut Store, armed: Option<String>) -> malakt_core::Result<Step> {
        let Some(chosen) = self.lines.get(self.at) else {
            return Ok(Step::Stay);
        };
        match chosen.press.clone() {
            Press::Nothing => {}
            Press::Open(id) => {
                self.back_to = self.at;
                self.open = Some(id);
                self.at = 0;
            }
            Press::Choose(menu) => {
                self.choosing.push((menu, self.at));
                self.at = 0;
            }
            Press::Scope(scope) => {
                self.scope = scope.as_str().map(str::to_owned);
                self.choosing.clear();
                self.at = 0;
            }
            Press::Type { ref value, .. } | Press::File(ref value) => {
                self.editor = Some(Editor::with(value));
                self.typing = Some(chosen.press.clone());
            }
            Press::Install => {
                self.editor = Some(Editor::default());
                self.typing = Some(Press::Install);
            }
            Press::Plugin { command, id } => {
                manage(store, command, [("id", id)])?;
            }
            Press::Web(web) => return self.web(store, web),
            Press::Setting { id, key, next } => match next {
                Some(next) => set(store, &id, &key, next)?,
                None => {
                    let shown = chosen.value.clone();
                    self.editor = Some(Editor::with(&shown));
                    self.typing = Some(Press::Setting {
                        id,
                        key,
                        next: None,
                    });
                }
            },
            Press::Folder { command, path } => {
                if command == "remove_folder" {
                    if armed.as_deref() != Some(path.as_str()) {
                        self.doomed = Some(path);
                        return Ok(Step::Stay);
                    }
                    manage(store, command, [("path", path)])?;
                } else {
                    let on = (command == "on").to_string();
                    manage(store, "default_folder", [("on", on)])?;
                }
            }
            Press::AddFolder => {
                self.editor = Some(Editor::default());
                self.typing = Some(Press::AddFolder);
            }
            Press::Act(act) => {
                let making = act["act"] == "make";
                let done = run(store, act)?;
                if let Some((_, from)) = self.choosing.first() {
                    self.at = *from;
                }
                self.choosing.clear();
                if self.icons.take().is_some() {
                    self.at = self.picked_from;
                }
                if making {
                    self.back_to = self.at;
                    self.open = done["id"].as_str().map(str::to_owned);
                    self.at = 0;
                }
            }
            Press::Run(id) => {
                lock::write_while_unlocked(store, |s| s.run_routine_now(&id))?;
                return Ok(Step::Ran);
            }
            Press::Share { id, edit } => {
                lock::write_while_unlocked(store, |s| s.set_phone_can_edit(&id, edit))?;
            }
            Press::Pair => return Ok(Step::Pair),
            Press::Serve(command) => {
                let config = mcp_config::config(store)?;
                return Ok(Step::Serve(self.serving(command, config)));
            }
            Press::CopyUrl(url) => return Ok(Step::CopyUrl(url)),
            Press::Autostart(autostart) => {
                let next = Config {
                    autostart,
                    ..mcp_config::config(store)?
                };
                lock::write_while_unlocked(store, |s| mcp_config::save(s, &next))?;
            }
            Press::PortMode(mode) => {
                let config = mcp_config::config(store)?;
                let port = self.port().unwrap_or(config.port);
                return self.serve_with(
                    store,
                    Config {
                        mode,
                        port,
                        ..config
                    },
                );
            }
            Press::Host => {
                self.editor = Some(Editor::with(&mcp_config::config(store)?.host));
                self.typing = Some(Press::Host);
            }
            Press::Port(port) => {
                self.editor = Some(Editor::with(&port.to_string()));
                self.typing = Some(Press::Port(port));
            }
            Press::Icons => {
                self.picked_from = self.at;
                self.icons = Some(Icons::default());
                self.at = 0;
            }
            Press::Category(category) => {
                if let Some(icons) = &mut self.icons {
                    icons.category = category;
                }
                self.choosing.clear();
                self.at = 0;
            }
            Press::Search(q) => {
                self.editor = Some(Editor::with(&q));
                self.typing = Some(Press::Search(q));
            }
            Press::IconFile => {
                self.editor = Some(Editor::default());
                self.typing = Some(Press::IconFile);
            }
            Press::Outside(on) => {
                let value = on.then_some("1");
                lock::write_while_unlocked(store, |s| s.set_setting(OUTSIDE, value))?;
            }
            Press::Copy(text) => return Ok(Step::Copy(text)),
            Press::CopyCommand(key) => {
                let command = keyring::saved_claude_http_command(store, &key)?;
                return Ok(Step::CopyCommand(command));
            }
            Press::Attach(_) => {
                self.editor = Some(Editor::default());
                self.typing = Some(chosen.press.clone());
            }
            Press::Detach { id, parent } => {
                let ask = json!({"action":"detach","id":id,"parent":parent,"schedule":true});
                native(store, ask)?;
            }
            Press::Enter { value, .. } => {
                self.editor = Some(Editor::with(&value));
                self.typing = Some(chosen.press.clone());
            }
            Press::Access(change) => {
                let grave = ["rotate", "revoke", "remove_rule"].contains(&change.command);
                if grave && armed.as_deref() != Some(change.command) {
                    self.doomed = Some(change.command.to_owned());
                    return Ok(Step::Stay);
                }
                if change.needs_owner(store)? {
                    return Ok(Step::Verify(change));
                }
                let done = change.run(store)?;
                if change.command == "hours" {
                    let per_day = change.values.get("value").is_some_and(|m| m == "per_day");
                    self.per_day = per_day.then(|| change.id.clone());
                }
                if ["revoke", "remove_rule"].contains(&change.command) {
                    self.open = None;
                    self.secret = None;
                    self.at = self.back_to;
                }
                self.took(&done);
            }
            Press::Delete(id) => {
                if armed.as_deref() != Some(id.as_str()) {
                    self.doomed = Some(id);
                    return Ok(Step::Stay);
                }
                match self.of {
                    Page::Plugins => manage(store, "remove", [("id", id)])?,
                    Page::Sync => {
                        lock::write_while_unlocked(store, |s| s.remove_phone(&id))?;
                        Value::Null
                    }
                    _ => run(store, json!({"act":"drop","kind":self.of.kind(),"id":id}))?,
                };
                self.open = None;
                self.at = self.back_to;
            }
        }
        Ok(Step::Stay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn typing(editor: &mut Editor, key: KeyEvent) {
        if let KeyCode::Char(c) = key.code {
            editor.insert(&c.to_string());
        }
    }

    fn press(page: &mut Manage, s: &mut Store, code: KeyCode) -> Step {
        let key = KeyEvent::new(code, KeyModifiers::NONE);
        page.key(s, key, typing).unwrap()
    }

    fn choose(page: &mut Manage, s: &mut Store, name: &str) {
        page.at = page.lines.iter().position(|l| l.name == name).unwrap();
        press(page, s, KeyCode::Enter);
    }

    fn skills(s: &mut Store) -> Manage {
        let mut page = Manage::new(Page::Skills);
        page.read(s).unwrap();
        page
    }

    #[test]
    fn a_skill_is_added_written_turned_off_and_deleted() {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let held = s.ai_skills(None).unwrap().len();
        let mut page = skills(&mut s);
        choose(&mut page, &mut s, "スキルを追加");
        assert_eq!(s.ai_skills(None).unwrap().len(), held + 1);
        let id = page.open.clone().unwrap();
        let skill = |s: &Store| {
            let all = s.ai_skills(None).unwrap();
            all.into_iter().find(|r| r.id == id)
        };
        choose(&mut page, &mut s, "指示");
        for c in "q7xk2mvp".chars() {
            press(&mut page, &mut s, KeyCode::Char(c));
        }
        press(&mut page, &mut s, KeyCode::Enter);
        assert_eq!(skill(&s).unwrap().body, "q7xk2mvp");
        choose(&mut page, &mut s, "状態");
        choose(&mut page, &mut s, "無効");
        assert!(!skill(&s).unwrap().enabled);
        choose(&mut page, &mut s, "削除");
        assert!(skill(&s).is_some());
        choose(&mut page, &mut s, "もう一度押すと削除");
        assert!(skill(&s).is_none());
        assert_eq!(page.open, None);
    }

    fn made(s: &mut Store, of: Page, add: &str) -> Manage {
        let mut page = Manage::new(of);
        page.read(s).unwrap();
        choose(&mut page, s, add);
        page
    }

    fn typed_into(page: &mut Manage, s: &mut Store, name: &str, value: &str) {
        choose(page, s, name);
        for c in value.chars() {
            press(page, s, KeyCode::Char(c));
        }
        press(page, s, KeyCode::Enter);
    }

    #[test]
    fn a_routine_is_given_a_prompt_and_asked_to_run_now() {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let mut page = made(&mut s, Page::Routines, "ルーティンを追加");
        assert!(!page.lines.iter().any(|l| l.name == "今すぐ実行"));
        typed_into(&mut page, &mut s, "指示", "q7xk2mvp");
        page.at = page
            .lines
            .iter()
            .position(|l| l.name == "今すぐ実行")
            .unwrap();
        let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        assert!(matches!(page.key(&mut s, key, typing).unwrap(), Step::Ran));
        assert!(s.routine_due("2000-01-01 00:00").unwrap());
    }

    #[test]
    fn a_subtask_of_a_scheduled_task_is_added_and_taken_off() {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let mut page = made(&mut s, Page::Schedules, "定時タスクを追加");
        typed_into(&mut page, &mut s, "  + サブタスクを追加", "q7xk2mvp");
        let id = page.open.clone().unwrap();
        assert_eq!(s.schedule(&id).unwrap().task.subtasks, ["q7xk2mvp"]);
        choose(&mut page, &mut s, "  × q7xk2mvp");
        assert!(s.schedule(&id).unwrap().task.subtasks.is_empty());
    }

    #[test]
    fn a_rule_of_the_outside_notices_is_added_with_its_sender() {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let mut page = made(&mut s, Page::Catch, "ルールを追加");
        typed_into(&mut page, &mut s, "通知元", "q7xk2mvp");
        assert_eq!(s.catch_rules().unwrap()[0].app, "q7xk2mvp");
    }

    #[test]
    fn a_person_is_added_and_deleted_but_you_stay() {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let mut page = made(&mut s, Page::People, "担当者を追加");
        assert_eq!(s.people().unwrap().len(), 2);
        choose(&mut page, &mut s, "削除");
        choose(&mut page, &mut s, "もう一度押すと削除");
        assert_eq!(s.people().unwrap().len(), 1);
        page.at = 0;
        press(&mut page, &mut s, KeyCode::Enter);
        assert!(page.open.is_some());
        assert!(!page.lines.iter().any(|l| l.name == "削除"));
    }

    #[test]
    fn a_bot_takes_its_instructions_from_its_page() {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let id = s.main_ai_bot().unwrap().id;
        let mut page = Manage::new(Page::Bots);
        page.read(&mut s).unwrap();
        press(&mut page, &mut s, KeyCode::Enter);
        typed_into(&mut page, &mut s, "インストラクション", "q7xk2mvp");
        assert_eq!(s.ai_bot(&id).unwrap().instructions, "q7xk2mvp");
    }

    fn first_bot(s: &mut Store) -> (Manage, String) {
        s.ensure_self().unwrap();
        let id = s.main_ai_bot().unwrap().id;
        let mut page = Manage::new(Page::Bots);
        page.open = Some(id.clone());
        page.read(s).unwrap();
        (page, id)
    }

    #[test]
    fn the_icon_and_the_color_of_a_bot_are_chosen_on_its_page() {
        let mut s = Store::open_in_memory().unwrap();
        let (mut page, id) = first_bot(&mut s);
        choose(&mut page, &mut s, "アイコン");
        choose(&mut page, &mut s, "検索");
        typed_and_entered(&mut page, &mut s, "cat");
        choose(&mut page, &mut s, "cat");
        choose(&mut page, &mut s, "色");
        choose(&mut page, &mut s, "teal");
        let bot = s.ai_bot(&id).unwrap();
        assert_eq!(bot.icon.as_deref(), Some("cat"));
        assert_eq!(bot.color.as_deref(), Some("teal"));
    }

    #[test]
    fn the_background_and_its_motion_are_chosen_on_the_page_of_a_bot() {
        let mut s = Store::open_in_memory().unwrap();
        let (mut page, id) = first_bot(&mut s);
        choose(&mut page, &mut s, "背景");
        choose(&mut page, &mut s, "グラデーション");
        choose(&mut page, &mut s, "  きらきら");
        let kept = s.ai_bot(&id).unwrap().background.unwrap();
        assert!(kept.starts_with("fade"), "{kept}");
        assert!(kept.contains("sparkle"), "{kept}");
    }

    #[test]
    fn the_bubble_of_a_bot_takes_the_fill_chosen_on_its_page() {
        let mut s = Store::open_in_memory().unwrap();
        let (mut page, id) = first_bot(&mut s);
        choose(&mut page, &mut s, "台詞");
        page.at = 1;
        let fill = page.lines[1].name.clone();
        press(&mut page, &mut s, KeyCode::Enter);
        let kept = s.ai_bot(&id).unwrap().bubbles().key();
        assert!(kept.is_some_and(|kept| kept.contains(&fill)));
    }

    fn http(s: &mut Store, app: bool) -> Manage {
        let mut page = Manage::new(Page::Http);
        page.app = app;
        page.read(s).unwrap();
        page
    }

    #[test]
    fn the_server_is_started_and_stopped_through_the_app() {
        let mut s = Store::open_in_memory().unwrap();
        let mut page = http(&mut s, true);
        for (name, command) in [("起動する", "start"), ("停止する", "stop")] {
            page.at = page.lines.iter().position(|l| l.name == name).unwrap();
            let Step::Serve(ask) = press(&mut page, &mut s, KeyCode::Enter) else {
                panic!("{name}");
            };
            assert_eq!(ask["command"], command);
            assert_eq!(ask["port"], mcp_config::DEFAULT_PORT);
            page.server = Some(json!({"port":40001,"url":"http://127.0.0.1:40001/mcp"}));
            page.read(&mut s).unwrap();
        }
    }

    #[test]
    fn the_port_and_the_autostart_of_the_server_are_kept_while_the_app_is_closed() {
        let mut s = Store::open_in_memory().unwrap();
        let mut page = http(&mut s, false);
        choose(&mut page, &mut s, "起動時に自動起動");
        choose(&mut page, &mut s, "ポート番号");
        choose(&mut page, &mut s, "ポート");
        page.editor = Some(Editor::default());
        typed_and_entered(&mut page, &mut s, "40001");
        let kept = Config {
            autostart: true,
            mode: PortMode::Fixed,
            port: 40001,
            ..Config::default()
        };
        assert_eq!(mcp_config::config(&s).unwrap(), kept);
    }

    #[test]
    fn the_host_of_the_server_is_typed_and_kept() {
        let mut s = Store::open_in_memory().unwrap();
        let mut page = http(&mut s, false);
        choose(&mut page, &mut s, "ホスト");
        page.editor = Some(Editor::default());
        typed_and_entered(&mut page, &mut s, "q7xk2mvp.example");
        assert_eq!(mcp_config::config(&s).unwrap().host, "q7xk2mvp.example");
    }

    #[test]
    fn the_tasks_are_written_out_once_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp.zip").display().to_string();
        let mut s = Store::open(dir.path().join("v8rk3t.db")).unwrap();
        s.ensure_self().unwrap();
        for (of, field) in [(Page::Export, "保存先"), (Page::Import, "ファイル")] {
            let mut page = Manage::new(of);
            page.read(&mut s).unwrap();
            choose(&mut page, &mut s, field);
            page.editor = Some(Editor::with(&path));
            let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
            assert!(matches!(
                page.key(&mut s, key, typing).unwrap(),
                Step::Said(_)
            ));
        }
        let mut page = Manage::new(Page::Export);
        page.read(&mut s).unwrap();
        choose(&mut page, &mut s, "保存先");
        page.editor = Some(Editor::with(&path));
        let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        assert!(page.key(&mut s, key, typing).is_err());
    }

    #[test]
    fn the_connection_over_tailscale_is_switched_while_the_lock_is_on() {
        let mut s = Store::open_in_memory().unwrap();
        let mut page = Manage::new(Page::Sync);
        page.read(&mut s).unwrap();
        assert!(!page.lines.iter().any(|l| l.name == "Tailscale で接続"));
        page.locked = true;
        page.read(&mut s).unwrap();
        choose(&mut page, &mut s, "Tailscale で接続");
        assert_eq!(s.setting(OUTSIDE).unwrap().as_deref(), Some("1"));
        choose(&mut page, &mut s, "Tailscale で接続");
        assert_eq!(s.setting(OUTSIDE).unwrap(), None);
    }

    #[test]
    fn the_workspace_to_import_into_is_chosen_on_the_page() {
        let mut s = Store::open_in_memory().unwrap();
        let space = s.create_workspace(None, "q7xk2mvp").unwrap();
        let mut page = Manage::new(Page::Import);
        page.read(&mut s).unwrap();
        choose(&mut page, &mut s, "ワークスペース");
        choose(&mut page, &mut s, "q7xk2mvp");
        assert_eq!(page.scope.as_deref(), Some(&*space.id.to_string()));
        assert_eq!(page.lines[1].value, "q7xk2mvp");
    }

    #[test]
    fn escape_goes_back_one_page_at_a_time() {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let mut page = skills(&mut s);
        choose(&mut page, &mut s, "スキルを追加");
        choose(&mut page, &mut s, "状態");
        for open in [true, false] {
            assert!(matches!(press(&mut page, &mut s, KeyCode::Esc), Step::Stay));
            assert_eq!(page.open.is_some(), open);
        }
        assert!(matches!(
            press(&mut page, &mut s, KeyCode::Esc),
            Step::Leave
        ));
    }

    #[test]
    fn the_wheel_keeps_the_field_being_edited() {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let mut page = made(&mut s, Page::Skills, "スキルを追加");
        choose(&mut page, &mut s, "指示");
        let at = page.at;
        page.scroll(true);
        assert_eq!(page.at, at);
    }

    #[test]
    fn a_label_of_a_scheduled_task_is_added_from_its_page() {
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let mut page = made(&mut s, Page::Schedules, "定時タスクを追加");
        typed_into(&mut page, &mut s, "  + ラベルを追加", "q7xk2mvp");
        let id = page.open.clone().unwrap();
        let labels = s.schedule(&id).unwrap().task.categories;
        assert_eq!(labels, Some(vec!["q7xk2mvp".to_owned()]));
    }

    #[test]
    fn a_registered_device_changes_its_access_and_is_removed() {
        let mut s = Store::open_in_memory().unwrap();
        let id = s.add_phone("q7xk2mvp", "w3hn9tzc", true).unwrap().id;
        let mut page = Manage::new(Page::Sync);
        page.read(&mut s).unwrap();
        choose(&mut page, &mut s, "q7xk2mvp");
        choose(&mut page, &mut s, "権限");
        assert!(!s.phones().unwrap()[0].can_edit);
        choose(&mut page, &mut s, "登録を取り消す");
        assert_eq!(s.phones().unwrap()[0].id, id);
        choose(&mut page, &mut s, "もう一度押すと取り消し");
        assert!(s.phones().unwrap().is_empty());
    }

    #[test]
    fn a_device_is_added_in_the_app_only_while_the_lock_is_on() {
        let mut s = Store::open_in_memory().unwrap();
        let mut page = Manage::new(Page::Sync);
        for (locked, pairs) in [(false, false), (true, true)] {
            page.locked = locked;
            page.read(&mut s).unwrap();
            page.at = page.lines.len() - 1;
            let asked = press(&mut page, &mut s, KeyCode::Enter);
            assert_eq!(matches!(asked, Step::Pair), pairs);
        }
    }

    #[test]
    fn a_key_is_shown_once_and_revoked_on_the_second_press() {
        let mut s = Store::open_in_memory().unwrap();
        let mut page = Manage::new(Page::Keys);
        page.read(&mut s).unwrap();
        choose(&mut page, &mut s, "アクセスキーを発行");
        assert!(page.lines[0].value.starts_with(keyring::SECRET_PREFIX));
        choose(&mut page, &mut s, "できること");
        assert!(s.access_keys().unwrap()[0].read_only);
        press(&mut page, &mut s, KeyCode::Esc);
        choose(&mut page, &mut s, "新規アクセスキー");
        assert_eq!(page.lines[0].name, "名前");
        choose(&mut page, &mut s, "失効させる");
        assert_eq!(s.access_keys().unwrap().len(), 1);
        choose(&mut page, &mut s, "もう一度押すと失効");
        assert!(s.access_keys().unwrap().is_empty());
    }

    #[test]
    fn opening_a_key_to_the_locked_app_asks_for_the_passkey() {
        let mut s = Store::open_in_memory().unwrap();
        let id = s.issue_access_key("q7xk2mvp", false, false).unwrap().key.id;
        lock::enable(&mut s).unwrap();
        lock::mark_open(&mut s, malakt_core::now_ms() / 1000).unwrap();
        let mut page = Manage::new(Page::Keys);
        page.read(&mut s).unwrap();
        press(&mut page, &mut s, KeyCode::Enter);
        page.at = page
            .lines
            .iter()
            .position(|l| l.name == "ロック中")
            .unwrap();
        let Step::Verify(change) = press(&mut page, &mut s, KeyCode::Enter) else {
            panic!()
        };
        assert!(!s.access_key(&id).unwrap().while_locked);
        change.run(&mut s).unwrap();
        assert!(s.access_key(&id).unwrap().while_locked);
    }

    #[test]
    fn the_hours_of_a_rule_are_typed_as_times() {
        let mut s = Store::open_in_memory().unwrap();
        let mut page = Manage::new(Page::Rules);
        page.read(&mut s).unwrap();
        choose(&mut page, &mut s, "キーなしで使える時間を追加");
        choose(&mut page, &mut s, "利用時間");
        choose(&mut page, &mut s, "  開始時刻");
        page.editor = Some(Editor::with("8:30"));
        press(&mut page, &mut s, KeyCode::Enter);
        assert_eq!(
            s.keyless_rules().unwrap().pop().unwrap().windows[0].from,
            510
        );
    }

    #[test]
    fn a_plugin_of_an_added_folder_is_listed_set_and_the_folder_taken_off() {
        let dir = tempfile::tempdir().unwrap();
        let made = dir.path().join("task-markdown");
        std::fs::create_dir(&made).unwrap();
        let example = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/plugins/task-markdown"
        );
        for file in ["plugin.toml", "plugin.wasm"] {
            std::fs::copy(format!("{example}/{file}"), made.join(file)).unwrap();
        }
        let mut s = Store::open_in_memory().unwrap();
        s.set_setting(malakt_plugins::shelf::SETTING_DEFAULT, Some("off"))
            .unwrap();
        let mut page = Manage::new(Page::Plugins);
        page.read(&mut s).unwrap();
        let folder = dir.path().display().to_string();
        choose(&mut page, &mut s, "フォルダーを追加");
        typed_and_entered(&mut page, &mut s, &folder);
        choose(&mut page, &mut s, "Markdown でコピー");
        choose(&mut page, &mut s, "期限を付ける");
        choose(&mut page, &mut s, "進み具合の印");
        choose(&mut page, &mut s, "見出し");
        typed_and_entered(&mut page, &mut s, "q7xk2mvp");
        let saved = malakt_plugins::shelf::saved_values(&s, "task-markdown").unwrap();
        assert_eq!(saved, json!({"due":false,"bar":"●○","heading":"q7xk2mvp"}));
        press(&mut page, &mut s, KeyCode::Esc);
        let row = format!("  {folder}");
        choose(&mut page, &mut s, &row);
        choose(&mut page, &mut s, &row);
        assert!(!page.lines.iter().any(|l| l.name == "Markdown でコピー"));
    }

    #[test]
    fn the_address_of_a_plugin_is_typed_on_a_form_that_escape_closes() {
        let mut s = Store::open_in_memory().unwrap();
        let mut page = Manage::new(Page::Plugins);
        page.read(&mut s).unwrap();
        choose(&mut page, &mut s, "URL から追加");
        choose(&mut page, &mut s, "URL");
        typed_and_entered(&mut page, &mut s, "https://q7xk2mvp.example/p");
        assert_eq!(page.lines[0].value, "https://q7xk2mvp.example/p");
        assert_eq!(page.lines[1].value, "最新");
        press(&mut page, &mut s, KeyCode::Esc);
        assert!(page.lines.iter().any(|l| l.name == "URL から追加"));
    }

    fn typed_and_entered(page: &mut Manage, s: &mut Store, value: &str) {
        page.paste(value);
        press(page, s, KeyCode::Enter);
    }

    #[test]
    fn a_device_is_left_as_it_is_once_the_app_has_locked() {
        let mut s = Store::open_in_memory().unwrap();
        s.add_phone("q7xk2mvp", "w3hn9tzc", true).unwrap();
        let mut page = Manage::new(Page::Sync);
        page.read(&mut s).unwrap();
        choose(&mut page, &mut s, "q7xk2mvp");
        lock::enable(&mut s).unwrap();
        page.at = page.lines.iter().position(|l| l.name == "権限").unwrap();
        let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        assert!(page.key(&mut s, key, typing).is_err());
        assert!(s.phones().unwrap()[0].can_edit);
    }

    #[test]
    fn a_time_that_cannot_be_read_leaves_the_hours_as_they_were() {
        let mut s = Store::open_in_memory().unwrap();
        let mut page = Manage::new(Page::Rules);
        page.read(&mut s).unwrap();
        choose(&mut page, &mut s, "キーなしで使える時間を追加");
        choose(&mut page, &mut s, "利用時間");
        choose(&mut page, &mut s, "  開始時刻");
        page.editor = Some(Editor::with("25"));
        let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        assert!(page.key(&mut s, key, typing).is_err());
        assert_eq!(
            s.keyless_rules().unwrap().pop().unwrap().windows[0].from,
            540
        );
    }

    #[test]
    fn the_hours_go_round_every_choice() {
        let mut s = Store::open_in_memory().unwrap();
        let mut page = Manage::new(Page::Rules);
        page.read(&mut s).unwrap();
        choose(&mut page, &mut s, "キーなしで使える時間を追加");
        for label in ["毎日", "平日", "曜日ごと", "常時"] {
            choose(&mut page, &mut s, "利用時間");
            let shown = page.lines.iter().find(|l| l.name == "利用時間").unwrap();
            assert_eq!(shown.value, label);
        }
    }

    #[test]
    fn the_command_to_register_over_http_carries_the_issued_key() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_setting(keyring::HTTP_PORT_KEY, Some("40001"))
            .unwrap();
        let mut page = Manage::new(Page::Keys);
        page.read(&mut s).unwrap();
        choose(&mut page, &mut s, "アクセスキーを発行");
        let secret = page.lines[0].value.clone();
        let name = "Claude Code に HTTP で登録するコマンドをコピー";
        page.at = page.lines.iter().position(|l| l.name == name).unwrap();
        let key = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        let Step::CopyCommand(command) = page.key(&mut s, key, typing).unwrap() else {
            panic!();
        };
        assert!(command.contains("http://127.0.0.1:40001/mcp"));
        assert!(command.contains(&secret));
    }

    #[test]
    fn a_file_is_attached_to_a_scheduled_task_and_taken_off() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("q7xk2mvp.txt");
        std::fs::write(&file, "w3hn9tzc").unwrap();
        let mut s = Store::open_in_memory().unwrap();
        s.ensure_self().unwrap();
        let mut page = made(&mut s, Page::Schedules, "定時タスクを追加");
        let path = file.display().to_string();
        typed_into(&mut page, &mut s, "  + ファイルを添付", &path);
        let id = page.open.clone().unwrap();
        assert_eq!(s.schedule_files(&id).unwrap()[0].name, "q7xk2mvp.txt");
        choose(&mut page, &mut s, "  × q7xk2mvp.txt");
        assert!(s.schedule_files(&id).unwrap().is_empty());
    }

    #[test]
    fn what_needs_the_owner_while_locked_is_asked_by_its_kind() {
        let asked = |command, key: &str, value: &str| {
            Change::new(command, "q7xk2m", &[(key, value.to_owned())]).asked()
        };
        assert_eq!(
            asked("rotate", "value", ""),
            "ロック中も使えるアクセスキーをローテートする"
        );
        assert_eq!(
            asked("while_locked", "rule", "w4n9"),
            "ロック中もキーなしの接続を許可する"
        );
        assert_eq!(
            asked("while_locked", "value", "true"),
            "ロック中もこのアクセスキーを許可する"
        );
    }

    #[test]
    fn the_page_that_is_open_is_told_apart() {
        let mut page = Manage::new(Page::Skills);
        page.open = Some("q7xk2mvp".into());
        assert!(page.shows("q7xk2mvp"));
        assert!(!page.shows("k3vn8rtc"));
    }

    #[test]
    fn the_pictures_among_the_backgrounds_are_numbered() {
        let row = |name: &str, picture: Value| json!({"name": name, "picture": picture});
        let held = json!({"backdrops": [
            row("q7xk", Value::Null),
            row("t4hz", json!("b8nq")),
            row("t4hz", json!("w5hk")),
        ]});
        let menu = backdrops(&held);
        let names: Vec<&str> = list(&menu["menu"])
            .iter()
            .filter_map(|entry| entry["name"].as_str())
            .collect();
        assert_eq!(names, ["q7xk", "t4hz 1", "t4hz 2"]);
    }
}
