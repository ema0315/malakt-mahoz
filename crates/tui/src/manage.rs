use crossterm::event::{KeyCode, KeyEvent};
use malakt_core::{Error, Store};
use malakt_screens::screen::View;
use malakt_words::say;
use serde_json::{json, Value};

use crate::editor::Editor;

pub const SKILLS: &str = "AiRules";
pub const ROUTINES: &str = "AiRoutines";
pub const SCHEDULES: &str = "AiSchedules";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Page {
    Skills,
    Routines,
    Schedules,
}

impl Page {
    pub fn from_setting(id: &str) -> Option<Self> {
        match id {
            SKILLS => Some(Self::Skills),
            ROUTINES => Some(Self::Routines),
            SCHEDULES => Some(Self::Schedules),
            _ => None,
        }
    }

    fn kind(self) -> &'static str {
        match self {
            Self::Skills => "rule",
            Self::Routines => "routine",
            Self::Schedules => "schedule",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Skills => say!("スキル"; "all"),
            Self::Routines => say!("ルーティン"; "all"),
            Self::Schedules => say!("定時タスク"; "all"),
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
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub name: String,
    pub value: String,
    pub press: Press,
}

fn line(name: impl Into<String>, value: impl Into<String>, press: Press) -> Line {
    Line {
        name: name.into(),
        value: value.into(),
        press,
    }
}

pub enum Step {
    Stay,
    Leave,
    Ran,
}

pub struct Manage {
    pub of: Page,
    pub at: usize,
    pub lines: Vec<Line>,
    pub editor: Option<Editor>,
    pub open: Option<String>,
    scope: Option<String>,
    choosing: Vec<(Value, usize)>,
    doomed: bool,
    back_to: usize,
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

fn entries(menu: &Value) -> Vec<Line> {
    let shown = list(menu).iter().filter_map(|entry| {
        let name = text(&entry["name"]);
        let press = if !entry["act"].is_null() {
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
        Some(line(name, mark, press))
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
        "urls" | "labels" | "rows" => held(field, &id, name),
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
            open: None,
            scope: None,
            choosing: Vec::new(),
            doomed: false,
            back_to: 0,
        }
    }

    pub fn read(&mut self, store: &mut Store) -> malakt_core::Result<()> {
        let view = json!({"view":"auto","kind":self.of.kind(),"workspace":self.scope});
        let view: View = serde_json::from_value(view).map_err(failed)?;
        let shown = view.read(store).map_err(failed)?;
        let found = self
            .open
            .as_ref()
            .and_then(|id| list(&shown["rows"]).iter().find(|r| r["id"] == id.as_str()));
        if found.is_none() {
            self.open = None;
        }
        self.lines = match (self.choosing.last(), found) {
            (Some((menu, _)), _) => entries(menu),
            (None, Some(row)) => self.item(row),
            (None, None) => self.index(&shown),
        };
        self.at = self.at.min(self.lines.len().saturating_sub(1));
        Ok(())
    }

    fn index(&self, shown: &Value) -> Vec<Line> {
        let scope = &shown["scope"];
        let mut lines = vec![line(
            say!("ワークスペース"),
            text(&scope["name"]),
            Press::Choose(scope["menu"].clone()),
        )];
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
        lines.extend(list(&shown["lost"]).iter().map(|lost| {
            let name = say!("「{name}」を戻す", name = text(&lost["name"]));
            line(name, "", Press::Act(lost["act"].clone()))
        }));
        let make = json!({"act":"make","kind":self.of.kind(),"workspace":self.scope});
        lines.push(line(text(&shown["add"]), "", Press::Act(make)));
        lines
    }

    fn item(&self, row: &Value) -> Vec<Line> {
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
        lines.push(line(
            text(&state["tip"]),
            text(&state["text"]),
            Press::Choose(state["menu"].clone()),
        ));
        lines.extend(list(&row["fields"]).iter().flat_map(fields));
        if row["run"] == true {
            let run = Press::Run(id.clone());
            lines.push(line(say!("今すぐ実行"), "", run));
        }
        if !fixed {
            let name = match self.doomed {
                true => say!("もう一度押すと削除"),
                false => say!("削除"),
            };
            lines.push(line(name, "", Press::Delete(id)));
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
                KeyCode::Enter => {
                    let typed = editor.take();
                    self.editor = None;
                    self.keep(store, typed)?;
                }
                _ => edit(editor, key),
            }
            return Ok(Step::Stay);
        }
        let again = std::mem::take(&mut self.doomed);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.scroll(true),
            KeyCode::Down | KeyCode::Char('j') => self.scroll(false),
            KeyCode::Esc => {
                if let Some((_, from)) = self.choosing.pop() {
                    self.at = from;
                } else if self.open.take().is_some() {
                    self.at = self.back_to;
                } else {
                    return Ok(Step::Leave);
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                let step = self.press(store, again)?;
                self.read(store)?;
                return Ok(step);
            }
            _ => {}
        }
        self.read(store)?;
        Ok(Step::Stay)
    }

    fn keep(&mut self, store: &mut Store, typed: String) -> malakt_core::Result<()> {
        let Some(Line {
            press: Press::Type { kind, id, key, .. },
            ..
        }) = self.lines.get(self.at)
        else {
            return Ok(());
        };
        let act = json!({"act":"put","kind":kind,"id":id,"key":key,"value":typed});
        run(store, act)?;
        self.read(store)
    }

    fn press(&mut self, store: &mut Store, again: bool) -> malakt_core::Result<Step> {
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
            Press::Type { value, .. } => self.editor = Some(Editor::with(&value)),
            Press::Act(act) => {
                let making = act["act"] == "make";
                let done = run(store, act)?;
                if let Some((_, from)) = self.choosing.first() {
                    self.at = *from;
                }
                self.choosing.clear();
                if making {
                    self.back_to = self.at;
                    self.open = done["id"].as_str().map(str::to_owned);
                    self.at = 0;
                }
            }
            Press::Run(id) => {
                store.run_routine_now(&id)?;
                return Ok(Step::Ran);
            }
            Press::Delete(id) => {
                if !again {
                    self.doomed = true;
                    return Ok(Step::Stay);
                }
                run(store, json!({"act":"drop","kind":self.of.kind(),"id":id}))?;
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
}
