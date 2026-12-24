use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::model::{new_id, now_ms, Id};
use crate::text::{normalize, normalize_line};
use crate::{Error, Result, Store};

pub const NEW_SKILL_NAME: &str = "新規スキル";

macro_rules! direct_edit {
    (key) => {
        "direct-edit"
    };
    (name) => {
        "編集は表示の上で"
    };
    (body) => {
        "編集できるページや画面を作るときは、表示したままの見た目の上で、文字を直接書き換える形にする。原文（Markdown や HTML のソース）を横に並べてプレビューを書き換える形は、ユーザーがはっきり頼んだときだけ作る。「ダイレクト編集」「プレビュー編集」「その場で編集」は、表示の上で直接書き換えることを指す。"
    };
}
pub(crate) use direct_edit;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    pub key: &'static str,
    pub name: &'static str,
    pub body: &'static str,
}

pub const PRESETS: &[Preset] = &[Preset {
    key: direct_edit!(key),
    name: direct_edit!(name),
    body: direct_edit!(body),
}];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Apply {
    #[default]
    Always,
    Fit,
}

const EARLIER_SCENES: [(&str, &str); 2] = [
    ("chat", "ユーザーとのチャットのときだけ使う"),
    ("auto", "チャットではなく自動の処理のときだけ使う"),
];

fn settle(apply: &str, description: String) -> (Apply, String) {
    let Some((_, scene)) = EARLIER_SCENES.iter().find(|(code, _)| *code == apply) else {
        return (Apply::parse(apply).unwrap_or_default(), description);
    };
    let description = match description.as_str() {
        "" => (*scene).to_owned(),
        written if written.contains(scene) => description,
        written => format!("{written}（{scene}）"),
    };
    (Apply::Fit, description)
}

impl Apply {
    pub const ALL: [Apply; 2] = [Apply::Fit, Apply::Always];

    pub fn as_str(self) -> &'static str {
        match self {
            Apply::Always => "always",
            Apply::Fit => "fit",
        }
    }

    pub fn parse(text: &str) -> Option<Apply> {
        Apply::ALL.into_iter().find(|a| a.as_str() == text)
    }

    pub fn label(self) -> &'static str {
        match self {
            Apply::Always => "いつも",
            Apply::Fit => "自動",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Stored")]
pub struct AiSkill {
    pub id: Id,
    pub workspace_id: Option<Id>,
    pub name: String,
    pub description: String,
    pub body: String,
    pub enabled: bool,
    pub apply: Apply,
    pub position: i64,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

#[derive(Deserialize)]
struct Stored {
    id: Id,
    workspace_id: Option<Id>,
    name: String,
    #[serde(default)]
    description: String,
    body: String,
    enabled: bool,
    #[serde(default)]
    apply: String,
    position: i64,
    created_at: i64,
    updated_at: i64,
    #[serde(default)]
    preset: Option<String>,
}

impl From<Stored> for AiSkill {
    fn from(held: Stored) -> AiSkill {
        let (apply, description) = settle(&held.apply, held.description);
        AiSkill {
            id: held.id,
            workspace_id: held.workspace_id,
            name: held.name,
            description,
            body: held.body,
            enabled: held.enabled,
            apply,
            position: held.position,
            created_at: held.created_at,
            updated_at: held.updated_at,
            preset: held.preset,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SkillPatch {
    pub name: Option<String>,
    pub description: Option<String>,
    pub body: Option<String>,
    pub enabled: Option<bool>,
    pub apply: Option<Apply>,
}

const COLUMNS: &str =
    "id, workspace_id, name, body, enabled, apply, position, created_at, updated_at, preset, \
     description";

fn from_row(r: &Row) -> rusqlite::Result<AiSkill> {
    let (apply, description) = settle(&r.get::<_, String>(5)?, r.get(10)?);
    Ok(AiSkill {
        id: r.get(0)?,
        workspace_id: r.get(1)?,
        name: r.get(2)?,
        body: r.get(3)?,
        enabled: r.get(4)?,
        apply,
        position: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
        preset: r.get(9)?,
        description,
    })
}

fn clean_name(name: &str) -> Result<String> {
    let name = normalize_line(name);
    if name.is_empty() {
        return Err(Error::Invalid("スキルの名前が空です".into()));
    }
    Ok(name)
}

fn clean_body(body: &str) -> String {
    normalize(body).trim().to_owned()
}

struct Written {
    name: Option<String>,
    description: Option<String>,
    body: String,
}

fn scalar(first: &str, more: &[&str]) -> String {
    let first = first.trim();
    let parts: Vec<&str> = match first.chars().next() {
        Some('>' | '|') => more.to_vec(),
        _ => std::iter::once(first).chain(more.iter().copied()).collect(),
    };
    let text = parts.join(" ");
    let text = text.trim();
    let quoted = |mark: char| text.strip_prefix(mark)?.strip_suffix(mark);
    if let Some(inner) = quoted('"') {
        return inner.replace("\\\"", "\"").replace("\\\\", "\\");
    }
    match quoted('\'') {
        Some(inner) => inner.replace("''", "'"),
        None => text.to_owned(),
    }
}

fn read_skill_md(text: &str) -> Written {
    let whole = clean_body(text);
    let plain = |body: String| Written {
        name: None,
        description: None,
        body,
    };
    let Some((front, body)) = whole
        .strip_prefix(
            "---
",
        )
        .and_then(|rest| {
            rest.split_once(
                "
---",
            )
        })
        .filter(|(_, body)| body.is_empty() || body.starts_with('\n'))
    else {
        return plain(whole);
    };
    let lines: Vec<&str> = front.lines().collect();
    let field = |key: &str| {
        let at = lines
            .iter()
            .position(|line| line.strip_prefix(key).is_some_and(|r| r.starts_with(':')))?;
        let more: Vec<&str> = lines[at + 1..]
            .iter()
            .take_while(|line| line.starts_with([' ', '\t']))
            .map(|line| line.trim())
            .collect();
        let value = normalize_line(&scalar(&lines[at][key.len() + 1..], &more));
        (!value.is_empty()).then_some(value)
    };
    let (Some(name), Some(description)) = (field("name"), field("description")) else {
        return plain(whole);
    };
    Written {
        name: Some(name),
        description: Some(description),
        body: body.trim().to_owned(),
    }
}

pub(crate) fn clean(skill: &AiSkill) -> Result<AiSkill> {
    if skill.id.is_empty() {
        return Err(Error::Invalid("スキルの ID が空です".into()));
    }
    Ok(AiSkill {
        name: clean_name(&skill.name)?,
        description: normalize_line(&skill.description),
        body: clean_body(&skill.body),
        ..skill.clone()
    })
}

fn first_sentence(body: &str) -> &str {
    body.split_inclusive(['。', '\n'])
        .next()
        .unwrap_or(body)
        .trim()
}

impl AiSkill {
    pub fn about(&self) -> &str {
        match self.description.as_str() {
            "" => first_sentence(&self.body),
            written => written,
        }
    }

    fn is_untouched(&self, preset: &Preset) -> bool {
        self.name == preset.name
            && self.body == preset.body
            && self.description.is_empty()
            && self.enabled
            && self.apply == Apply::Always
    }

    fn reads_as(&self, other: &AiSkill) -> bool {
        self.name == other.name
            && self.description == other.description
            && self.body == other.body
            && self.enabled == other.enabled
            && self.apply == other.apply
    }
}

pub(crate) fn as_rule(skill: &AiSkill) -> AiSkill {
    AiSkill {
        apply: Apply::Always,
        ..skill.clone()
    }
}

pub(crate) fn import_rule(conn: &Connection, rule: &AiSkill) -> Result<()> {
    let held = conn
        .prepare_cached(&format!("SELECT {COLUMNS} FROM ai_skills WHERE id = ?1"))?
        .query_row(params![rule.id], from_row)
        .optional()?;
    match held {
        Some(held) if rule.description.is_empty() => import(
            conn,
            &AiSkill {
                description: held.description,
                apply: held.apply,
                ..rule.clone()
            },
        ),
        _ => import(conn, rule),
    }
}

pub(crate) fn import(conn: &Connection, skill: &AiSkill) -> Result<()> {
    let held = match &skill.preset {
        Some(key) => conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM ai_skills WHERE preset = ?1 AND id <> ?2"
            ))?
            .query_row(params![key, skill.id], from_row)
            .optional()?,
        None => None,
    };
    let Some(held) = held else {
        return save(conn, skill);
    };
    let untouched = PRESETS
        .iter()
        .any(|preset| held.preset.as_deref() == Some(preset.key) && held.is_untouched(preset));
    if untouched {
        conn.execute("DELETE FROM ai_skills WHERE id = ?1", params![held.id])?;
        return save(conn, skill);
    }
    if held.reads_as(skill) {
        return Ok(());
    }
    save(
        conn,
        &AiSkill {
            preset: None,
            ..skill.clone()
        },
    )
}

pub(crate) fn save(conn: &Connection, skill: &AiSkill) -> Result<()> {
    conn.prepare_cached(&format!(
        "INSERT INTO ai_skills({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
         ON CONFLICT(id) DO UPDATE SET workspace_id = excluded.workspace_id, \
         name = excluded.name, body = excluded.body, enabled = excluded.enabled, \
         apply = excluded.apply, position = excluded.position, \
         created_at = excluded.created_at, updated_at = excluded.updated_at, \
         preset = excluded.preset, description = excluded.description"
    ))?
    .execute(params![
        skill.id,
        skill.workspace_id,
        skill.name,
        skill.body,
        skill.enabled,
        skill.apply.as_str(),
        skill.position,
        skill.created_at,
        skill.updated_at,
        skill.preset,
        skill.description
    ])?;
    Ok(())
}

impl Store {
    pub fn ai_skills(&self, workspace: Option<&str>) -> Result<Vec<AiSkill>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM ai_skills WHERE workspace_id IS ?1 ORDER BY position, id"
        ))?;
        let rows = stmt.query_map(params![workspace], from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn all_ai_skills(&self) -> Result<Vec<AiSkill>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLUMNS} FROM ai_skills ORDER BY position, id"
        ))?;
        let rows = stmt.query_map([], from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn ai_skill(&self, id: &str) -> Result<AiSkill> {
        self.conn
            .prepare_cached(&format!("SELECT {COLUMNS} FROM ai_skills WHERE id = ?1"))?
            .query_row(params![id], from_row)
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("スキル {id}")))
    }

    pub fn create_ai_skill(
        &mut self,
        workspace: Option<&str>,
        name: &str,
        body: &str,
    ) -> Result<AiSkill> {
        if let Some(id) = workspace {
            self.workspace(id)?;
        }
        let written = read_skill_md(body);
        let name = match (name.trim(), written.name) {
            ("", Some(name)) => name,
            ("", None) => NEW_SKILL_NAME.to_owned(),
            (given, _) => clean_name(given)?,
        };
        self.add_ai_skill(
            workspace,
            name,
            written.description.unwrap_or_default(),
            written.body,
            Apply::Fit,
            None,
        )
    }

    pub fn missing_default_ai_skills(&self) -> Result<Vec<&'static Preset>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT preset FROM ai_skills WHERE preset IS NOT NULL")?;
        let held = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(PRESETS
            .iter()
            .filter(|preset| !held.iter().any(|key| key == preset.key))
            .collect())
    }

    pub fn restore_default_ai_skills(&mut self) -> Result<Vec<AiSkill>> {
        let mut restored = Vec::new();
        for preset in self.missing_default_ai_skills()? {
            restored.push(self.restore_default_ai_skill(preset.key)?);
        }
        Ok(restored)
    }

    pub fn restore_default_ai_skill(&mut self, key: &str) -> Result<AiSkill> {
        let missing = self.missing_default_ai_skills()?;
        let Some(preset) = missing.iter().find(|preset| preset.key == key) else {
            return Err(Error::NotFound(format!("削除した既定のスキル {key}")));
        };
        self.add_ai_skill(
            None,
            preset.name.to_owned(),
            String::new(),
            preset.body.to_owned(),
            Apply::Always,
            Some(preset.key.to_owned()),
        )
    }

    fn add_ai_skill(
        &mut self,
        workspace: Option<&str>,
        name: String,
        description: String,
        body: String,
        apply: Apply,
        preset: Option<String>,
    ) -> Result<AiSkill> {
        let last: Option<i64> = self.conn.query_row(
            "SELECT MAX(position) FROM ai_skills WHERE workspace_id IS ?1",
            params![workspace],
            |r| r.get(0),
        )?;
        let now = now_ms();
        let skill = AiSkill {
            id: new_id(),
            workspace_id: workspace.map(str::to_owned),
            name,
            description,
            body,
            enabled: true,
            apply,
            position: last.map_or(0, |p| p + 1),
            created_at: now,
            updated_at: now,
            preset,
        };
        save(&self.conn, &skill)?;
        Ok(skill)
    }

    pub fn update_ai_skill(&mut self, id: &str, patch: &SkillPatch) -> Result<AiSkill> {
        let mut skill = self.ai_skill(id)?;
        let before = skill.clone();
        if let Some(name) = &patch.name {
            skill.name = clean_name(name)?;
        }
        if let Some(description) = &patch.description {
            skill.description = normalize_line(description);
        }
        if let Some(body) = &patch.body {
            let written = read_skill_md(body);
            skill.body = written.body;
            if let Some(name) = written.name.filter(|_| patch.name.is_none()) {
                skill.name = name;
            }
            if let Some(text) = written.description.filter(|_| patch.description.is_none()) {
                skill.description = text;
            }
        }
        if let Some(apply) = patch.apply {
            skill.apply = apply;
            skill.enabled = true;
        }
        if let Some(enabled) = patch.enabled {
            skill.enabled = enabled;
        }
        if skill == before {
            return Ok(skill);
        }
        skill.updated_at = now_ms();
        self.conn.execute(
            "UPDATE ai_skills SET name = ?2, body = ?3, enabled = ?4, apply = ?5, updated_at = ?6, \
             description = ?7 WHERE id = ?1",
            params![
                skill.id,
                skill.name,
                skill.body,
                skill.enabled,
                skill.apply.as_str(),
                skill.updated_at,
                skill.description
            ],
        )?;
        Ok(skill)
    }

    pub fn delete_ai_skill(&mut self, id: &str) -> Result<()> {
        let n = self
            .conn
            .execute("DELETE FROM ai_skills WHERE id = ?1", params![id])?;
        if n == 0 {
            return Err(Error::NotFound(format!("スキル {id}")));
        }
        Ok(())
    }

    pub fn ai_skills_in(&self, workspace: &str) -> Result<Vec<(String, AiSkill)>> {
        let mut out = Vec::new();
        for w in self.workspace_path(workspace)? {
            for skill in self.ai_skills(Some(&w.id))? {
                if skill.enabled && !skill.body.is_empty() {
                    out.push((w.name.clone(), skill));
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undoing_an_import_brings_back_the_skill_it_overwrote() {
        let mut store = Store::open_in_memory().unwrap();
        let skill = store.create_ai_skill(None, "こで", "た時ばかりは").unwrap();
        let mut zip = std::io::Cursor::new(Vec::new());
        crate::archive::export(&store, &mut zip).unwrap();
        let patch = SkillPatch {
            body: Some("かったから".into()),
            ..Default::default()
        };
        store.update_ai_skill(&skill.id, &patch).unwrap();
        store.undo_mark().unwrap();
        zip.set_position(0);
        crate::archive::import(&mut store, zip).unwrap();
        assert_eq!(store.ai_skill(&skill.id).unwrap().body, "た時ばかりは");
        store.undo_mark().unwrap();
        assert!(store.undo().unwrap());
        assert_eq!(store.ai_skill(&skill.id).unwrap().body, "かったから");
    }

    fn without_defaults() -> Store {
        let mut store = Store::open_in_memory().unwrap();
        for skill in store.ai_skills(None).unwrap() {
            store.delete_ai_skill(&skill.id).unwrap();
        }
        store
    }

    #[test]
    fn the_default_skills_are_there_from_the_start_and_come_back_once_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let mut store = Store::open(&path).unwrap();
        let home = store.create_workspace(None, "q7xk2mvp").unwrap();
        let given = store.ai_skills(None).unwrap();
        let shown: Vec<_> = given
            .iter()
            .map(|r| (r.preset.as_deref(), r.name.as_str(), r.body.as_str()))
            .collect();
        let preset = PRESETS[0];
        assert_eq!(shown, [(Some(preset.key), preset.name, preset.body)]);
        assert!(given[0].enabled && given[0].apply == Apply::Always);
        assert!(preset.body.contains("ユーザーがはっきり頼んだときだけ"));
        assert!(store.ai_skills(Some(&home.id)).unwrap().is_empty());
        assert!(store.missing_default_ai_skills().unwrap().is_empty());
        assert!(store.restore_default_ai_skills().unwrap().is_empty());
        assert_eq!(store.ai_skills(None).unwrap(), given);

        let own = store
            .create_ai_skill(None, "w3n8c5rd", "名前はまだ無い。")
            .unwrap();
        let patch = SkillPatch {
            body: Some("どこで生れたか".into()),
            ..SkillPatch::default()
        };
        let edited = store.update_ai_skill(&given[0].id, &patch).unwrap();
        assert_eq!(edited.preset.as_deref(), Some(preset.key));
        assert!(store.missing_default_ai_skills().unwrap().is_empty());
        drop(store);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(
            store.ai_skills(None).unwrap(),
            [edited.clone(), own.clone()]
        );

        store.undo_mark().unwrap();
        store.delete_ai_skill(&edited.id).unwrap();
        store.undo_mark().unwrap();
        assert_eq!(store.ai_skills(None).unwrap(), [own.clone()]);
        assert_eq!(store.missing_default_ai_skills().unwrap(), [&preset]);
        drop(store);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.ai_skills(None).unwrap(), [own.clone()]);

        let back = store.restore_default_ai_skills().unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].body, preset.body);
        assert_eq!(
            store.ai_skills(None).unwrap(),
            [own.clone(), back[0].clone()]
        );
        assert!(store.restore_default_ai_skills().unwrap().is_empty());
        assert!(store.ai_skills(Some(&home.id)).unwrap().is_empty());

        let mut zip = std::io::Cursor::new(Vec::new());
        crate::archive::export(&store, &mut zip).unwrap();
        let zip = zip.into_inner();
        let mut other = Store::open_in_memory().unwrap();
        crate::archive::import(&mut other, std::io::Cursor::new(zip.clone())).unwrap();
        assert_eq!(
            other.ai_skills(None).unwrap(),
            [own.clone(), back[0].clone()]
        );
        assert!(other.missing_default_ai_skills().unwrap().is_empty());

        let mut third = Store::open_in_memory().unwrap();
        let local = third.ai_skills(None).unwrap().remove(0);
        let local = third.update_ai_skill(&local.id, &patch).unwrap();
        crate::archive::import(&mut third, std::io::Cursor::new(zip.clone())).unwrap();
        let merged = third.ai_skills(None).unwrap();
        let defaults: Vec<_> = merged.iter().filter(|r| r.preset.is_some()).collect();
        assert_eq!(defaults, [&local]);
        let came = merged.iter().find(|r| r.id == back[0].id).unwrap();
        assert_eq!(
            (came.preset.as_deref(), came.body.as_str()),
            (None, preset.body)
        );
        assert!(merged.contains(&own));
        assert_eq!(merged.len(), 3);
        crate::archive::import(&mut third, std::io::Cursor::new(zip)).unwrap();
        assert_eq!(third.ai_skills(None).unwrap(), merged);
    }

    #[test]
    fn skills_are_added_changed_and_removed_per_place() {
        let mut store = without_defaults();
        let home = store.create_workspace(None, "家").unwrap();
        let first = store.create_ai_skill(None, "", "た時ばかりは").unwrap();
        assert_eq!(first.name, NEW_SKILL_NAME);
        assert!(first.enabled);
        let local = store.create_ai_skill(Some(&home.id), "買い物", "").unwrap();
        assert_eq!(store.ai_skills(None).unwrap(), vec![first.clone()]);
        assert_eq!(
            store.ai_skills(Some(&home.id)).unwrap(),
            vec![local.clone()]
        );
        let changed = store
            .update_ai_skill(
                &first.id,
                &SkillPatch {
                    name: Some(" もあとで聞 ".into()),
                    enabled: Some(false),
                    apply: Some(Apply::Always),
                    ..SkillPatch::default()
                },
            )
            .unwrap();
        assert_eq!(changed.name, "もあとで聞");
        assert!(!changed.enabled);
        assert_eq!(changed.apply, Apply::Always);
        assert_eq!(changed.body, "た時ばかりは");
        let empty = SkillPatch {
            name: Some(" ".into()),
            ..SkillPatch::default()
        };
        assert!(store.update_ai_skill(&first.id, &empty).is_err());
        store.delete_ai_skill(&first.id).unwrap();
        assert!(store.ai_skills(None).unwrap().is_empty());
        assert!(store.delete_ai_skill(&first.id).is_err());
        store.delete_workspace(&home.id).unwrap();
        assert!(store.ai_skill(&local.id).is_err());
    }

    #[test]
    fn a_sub_workspace_uses_the_skills_of_its_parents() {
        let mut store = Store::open_in_memory().unwrap();
        let work = store.create_workspace(None, "仕事").unwrap();
        let team = store.create_workspace(Some(&work.id), "チーム").unwrap();
        store
            .create_ai_skill(Some(&work.id), "", "PR は優先度を高")
            .unwrap();
        let off = store
            .create_ai_skill(Some(&team.id), "", "から別段")
            .unwrap();
        store
            .update_ai_skill(
                &off.id,
                &SkillPatch {
                    enabled: Some(false),
                    ..SkillPatch::default()
                },
            )
            .unwrap();
        store.create_ai_skill(Some(&team.id), "", "").unwrap();
        store
            .create_ai_skill(Some(&team.id), "", "期限は金曜")
            .unwrap();
        let used: Vec<(String, String)> = store
            .ai_skills_in(&team.id)
            .unwrap()
            .into_iter()
            .map(|(w, r)| (w, r.body))
            .collect();
        assert_eq!(
            used,
            vec![
                ("仕事".to_owned(), "PR は優先度を高".to_owned()),
                ("チーム".to_owned(), "期限は金曜".to_owned()),
            ]
        );
        assert_eq!(store.ai_skills_in(&work.id).unwrap().len(), 1);
    }

    #[test]
    fn one_place_holds_any_number_of_skills() {
        let mut store = without_defaults();
        let home = store.create_workspace(None, "q7xk2mvp").unwrap();
        for place in [None, Some(home.id.as_str())] {
            let made: Vec<AiSkill> = (0..120)
                .map(|_| store.create_ai_skill(place, "", "吾輩は猫である").unwrap())
                .collect();
            assert_eq!(store.ai_skills(place).unwrap(), made);
        }
    }

    #[test]
    fn a_long_name_and_body_are_kept_whole() {
        let mut store = without_defaults();
        let (name, body) = ("猫".repeat(500), "吾輩は猫である".repeat(3000));
        let made = store.create_ai_skill(None, &name, &body).unwrap();
        let kept = store.ai_skill(&made.id).unwrap();
        assert_eq!((kept.name, kept.body), (name, body));
    }

    #[test]
    fn a_skill_is_automatic_or_always_on_and_choosing_one_starts_a_stopped_skill() {
        assert_eq!(Apply::ALL.map(Apply::label), ["自動", "いつも"]);
        let mut store = without_defaults();
        let made = store.create_ai_skill(None, "h3nd8wzr", "吾輩は").unwrap();
        for apply in Apply::ALL {
            let stop = SkillPatch {
                enabled: Some(false),
                ..SkillPatch::default()
            };
            assert!(!store.update_ai_skill(&made.id, &stop).unwrap().enabled);
            let choose = SkillPatch {
                apply: Some(apply),
                ..SkillPatch::default()
            };
            let chosen = store.update_ai_skill(&made.id, &choose).unwrap();
            assert_eq!((chosen.enabled, chosen.apply), (true, apply));
        }
    }

    #[test]
    fn a_skill_kept_for_one_scene_becomes_automatic_and_says_the_scene() {
        let chat = "ユーザーとのチャットのときだけ使う";
        let auto = "チャットではなく自動の処理のときだけ使う";
        let kept = [
            ("chat", "", true, Apply::Fit, chat.to_owned()),
            (
                "chat",
                "猫である",
                true,
                Apply::Fit,
                format!("猫である（{chat}）"),
            ),
            ("auto", "", false, Apply::Fit, auto.to_owned()),
            (
                "auto",
                "猫である",
                true,
                Apply::Fit,
                format!("猫である（{auto}）"),
            ),
            ("always", "", false, Apply::Always, String::new()),
            ("fit", "猫である", false, Apply::Fit, "猫である".to_owned()),
        ];
        let mut store = without_defaults();
        for (code, about, on, _, _) in &kept {
            let made = store.create_ai_skill(None, "h3nd8wzr", "吾輩は").unwrap();
            store
                .conn
                .execute(
                    "UPDATE ai_skills SET apply = ?2, description = ?3, enabled = ?4 WHERE id = ?1",
                    params![made.id, code, about, on],
                )
                .unwrap();
        }
        let moved = store.ai_skills(None).unwrap();
        assert_eq!(moved.len(), kept.len());
        for (skill, (code, about, on, apply, says)) in moved.iter().zip(&kept) {
            assert_eq!(skill.body, "吾輩は");
            assert_eq!((skill.enabled, skill.apply), (*on, *apply));
            assert_eq!(&skill.description, says);
            let mut sent = serde_json::to_value(skill).unwrap();
            sent["apply"] = (*code).into();
            sent["description"] = (*about).into();
            assert_eq!(&serde_json::from_value::<AiSkill>(sent).unwrap(), skill);
        }
        let rename = SkillPatch {
            name: Some("z4k8rm".into()),
            ..SkillPatch::default()
        };
        let renamed = store.update_ai_skill(&moved[1].id, &rename).unwrap();
        assert_eq!(renamed.description, moved[1].description);
        assert_eq!(store.ai_skill(&renamed.id).unwrap(), renamed);
        let clear = SkillPatch {
            description: Some(String::new()),
            ..SkillPatch::default()
        };
        store.update_ai_skill(&renamed.id, &clear).unwrap();
        assert_eq!(store.ai_skill(&renamed.id).unwrap().description, "");
    }

    #[test]
    fn 取り込むスキルは名前と本文を整える() {
        let mut store = Store::open_in_memory().unwrap();
        let skill = store.create_ai_skill(None, "こで", "た時").unwrap();
        let dirty = AiSkill {
            name: "  もあとで聞 ".into(),
            body: " かったから \n".into(),
            ..skill
        };
        let cleaned = clean(&dirty).unwrap();
        assert_eq!(cleaned.name, "もあとで聞");
        assert_eq!(cleaned.body, "かったから");
        assert_eq!(cleaned.id, dirty.id);
        let no_id = AiSkill {
            id: String::new(),
            ..dirty
        };
        assert!(clean(&no_id).is_err());
    }

    #[test]
    fn 新しいスキルは同じ場所の末尾に並ぶ() {
        let mut store = without_defaults();
        let positions: Vec<i64> = (0..3)
            .map(|_| store.create_ai_skill(None, "", "").unwrap().position)
            .collect();
        assert_eq!(positions, [0, 1, 2]);
    }

    #[test]
    fn a_new_skill_is_read_when_it_fits_and_tells_when_by_its_description() {
        let mut store = without_defaults();
        let skill = store
            .create_ai_skill(None, "", "吾輩は猫である。名前はまだ無い。")
            .unwrap();
        assert_eq!(skill.apply, Apply::Fit);
        assert_eq!(skill.about(), "吾輩は猫である。");
        let patch = SkillPatch {
            description: Some(" どこで\n生れたか ".into()),
            ..SkillPatch::default()
        };
        store.update_ai_skill(&skill.id, &patch).unwrap();
        let read = store.ai_skill(&skill.id).unwrap();
        assert_eq!(read.description, "どこで 生れたか");
        assert_eq!(read.about(), "どこで 生れたか");
        assert_eq!(read.body, skill.body);
    }

    #[test]
    fn a_skill_md_fills_the_name_the_description_and_the_body() {
        let mut store = without_defaults();
        for (front, description) in [
            (
                "name: q7xk2mvp\ndescription: 名前はまだ無い",
                "名前はまだ無い",
            ),
            (
                "name: 'q7xk2mvp'\ndescription: \"名前は \\\"まだ\\\" 無い\"\nlicense: w3n8c5rd",
                "名前は \"まだ\" 無い",
            ),
            (
                "description: >-\n  名前は\n  まだ無い\nname: q7xk2mvp",
                "名前は まだ無い",
            ),
        ] {
            let text = format!("---\r\n{front}\r\n---\r\n\n# 吾輩\n\n---\n猫である\n");
            let made = store.create_ai_skill(None, "", &text).unwrap();
            assert_eq!(made.name, "q7xk2mvp");
            assert_eq!(made.description, description);
            assert_eq!(made.body, "# 吾輩\n\n---\n猫である");
            let empty = store.create_ai_skill(None, "", "").unwrap();
            let patch = SkillPatch {
                body: Some(text),
                ..SkillPatch::default()
            };
            let pasted = store.update_ai_skill(&empty.id, &patch).unwrap();
            assert_eq!(
                (&pasted.name, &pasted.description, &pasted.body),
                (&made.name, &made.description, &made.body)
            );
        }
        let lined = "---\n吾輩は猫である\n---\n名前はまだ無い";
        let made = store.create_ai_skill(None, "", lined).unwrap();
        assert_eq!(
            (made.name.as_str(), made.body.as_str()),
            (NEW_SKILL_NAME, lined)
        );
    }

    #[test]
    fn an_export_reads_back_whether_it_holds_skills_or_the_rules_before_them() {
        use std::io::{Cursor, Read, Write};
        let mut store = without_defaults();
        let home = store.create_workspace(None, "q7xk2mvp").unwrap();
        let fit = store.create_ai_skill(None, "h3nd8wzr", "吾輩は").unwrap();
        let patch = SkillPatch {
            description: Some("猫である".into()),
            ..SkillPatch::default()
        };
        let fit = store.update_ai_skill(&fit.id, &patch).unwrap();
        let chat = store
            .create_ai_skill(Some(&home.id), "z4k8rm", "名前は")
            .unwrap();
        let patch = SkillPatch {
            apply: Some(Apply::Fit),
            enabled: Some(false),
            ..SkillPatch::default()
        };
        let chat = store.update_ai_skill(&chat.id, &patch).unwrap();
        let mut whole = Cursor::new(Vec::new());
        crate::archive::export(&store, &mut whole).unwrap();
        let held = |zip: Cursor<Vec<u8>>| {
            let mut other = without_defaults();
            crate::archive::import(&mut other, zip).unwrap();
            other.all_ai_skills().unwrap()
        };
        let mut both = vec![fit.clone(), chat.clone()];
        both.sort_by(|a, b| (a.position, &a.id).cmp(&(b.position, &b.id)));
        assert_eq!(held(Cursor::new(whole.get_ref().clone())), both);

        let mut zip = zip::ZipArchive::new(whole).unwrap();
        let mut before = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let mut again = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for ix in 0..zip.len() {
            let mut entry = zip.by_index(ix).unwrap();
            let name = entry.name().to_owned();
            if name == "data/ai_skills.json" {
                continue;
            }
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            before
                .start_file(&*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            before.write_all(&bytes).unwrap();
            if name == "data/ai_rules.json" {
                let mut rules: Vec<serde_json::Value> = serde_json::from_slice(&bytes).unwrap();
                for rule in &mut rules {
                    rule.as_object_mut().unwrap().remove("description");
                    rule["body"] = "名前はまだ無い".into();
                }
                bytes = serde_json::to_vec(&rules).unwrap();
            }
            again
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            again.write_all(&bytes).unwrap();
        }
        let rules = held(before.finish().unwrap());
        let edited: Vec<AiSkill> = both
            .iter()
            .map(|skill| AiSkill {
                body: "名前はまだ無い".into(),
                ..skill.clone()
            })
            .collect();
        crate::archive::import(&mut store, again.finish().unwrap()).unwrap();
        assert_eq!(store.all_ai_skills().unwrap(), edited);
        for skill in &mut both {
            skill.apply = Apply::Always;
        }
        assert_eq!(rules, both);
    }
}
