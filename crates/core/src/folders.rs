use malakt_words::say;
use std::path::{Path, PathBuf};

use crate::skills::{read_skill_md, AiSkill};
use crate::{Error, Result, Store};

pub const CLAUDE: &str = ".claude";
pub const AGENTS: &str = ".agents";
pub const CODEX: &str = ".codex";
pub const CURSOR: &str = ".cursor";
pub const OPENCODE: &str = ".config/opencode";
pub const PI: &str = ".pi/agent";

const TOOLS: [&str; 6] = [CLAUDE, AGENTS, CODEX, CURSOR, OPENCODE, PI];
const SKILLS: &str = "skills";
const FILE: &str = "SKILL.md";
const ID: &str = "folder:";
const OFF: &str = "ai.skills.folder.off";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    pub path: PathBuf,
    pub claude: Option<PathBuf>,
    pub wsl: Option<Wsl>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wsl {
    pub distro: String,
    pub home: String,
}

impl Home {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            claude: None,
            wsl: None,
        }
    }

    fn skills_of(&self, tool: &str) -> PathBuf {
        match &self.claude {
            Some(dir) if tool == CLAUDE => dir.join(SKILLS),
            _ => self.path.join(tool).join(SKILLS),
        }
    }

    fn shown(&self, dir: &Path) -> String {
        let inside = self.wsl.as_ref().and_then(|wsl| {
            let rest = dir.strip_prefix(&self.path).ok()?;
            let rest = rest.to_string_lossy().replace('\\', "/");
            Some(format!("{}/{rest}", wsl.home.trim_end_matches('/')))
        });
        inside.unwrap_or_else(|| dir.display().to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub tool: &'static str,
    pub distro: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderSkill {
    pub skill: AiSkill,
    pub dir: PathBuf,
    pub shown: String,
    pub places: Vec<Place>,
}

pub fn is_folder(id: &str) -> bool {
    id.starts_with(ID)
}

fn read_one(home: &Home, dir: PathBuf, place: Place) -> Option<FolderSkill> {
    let folder = dir.file_name()?.to_string_lossy().into_owned();
    let bytes = std::fs::read(dir.join(FILE)).ok()?;
    let written = read_skill_md(&String::from_utf8_lossy(&bytes));
    let name = written.name.unwrap_or(folder);
    Some(FolderSkill {
        skill: AiSkill {
            id: format!("{ID}{name}"),
            workspace_id: None,
            name,
            description: written.description.unwrap_or_default(),
            body: written.body,
            enabled: true,
            position: 0,
            created_at: 0,
            updated_at: 0,
            preset: None,
        },
        shown: home.shown(&dir),
        dir,
        places: vec![place],
    })
}

pub fn read(homes: &[Home]) -> Vec<FolderSkill> {
    let mut found: Vec<FolderSkill> = Vec::new();
    for home in homes {
        for tool in TOOLS {
            let Ok(entries) = std::fs::read_dir(home.skills_of(tool)) else {
                continue;
            };
            let place = Place {
                tool,
                distro: home.wsl.as_ref().map(|wsl| wsl.distro.clone()),
            };
            for entry in entries.flatten() {
                let Some(one) = read_one(home, entry.path(), place.clone()) else {
                    continue;
                };
                match found.iter_mut().find(|f| f.skill.id == one.skill.id) {
                    Some(held) => held.places.push(place.clone()),
                    None => found.push(one),
                }
            }
        }
    }
    found.sort_by(|a, b| a.skill.name.cmp(&b.skill.name));
    found
}

impl FolderSkill {
    pub fn file(&self, path: &str) -> Result<String> {
        let fail = |e: std::io::Error| {
            Error::Invalid(say!(
                "スキル「{name}」の {path} を読めませんでした: {e}",
                name = self.skill.name,
                path,
                e
            ))
        };
        let root = self.dir.canonicalize().map_err(fail)?;
        let file = root.join(path).canonicalize().map_err(fail)?;
        if !file.starts_with(&root) {
            return Err(Error::Invalid(say!(
                "{path} はスキル「{name}」のフォルダの外にあります",
                path,
                name = self.skill.name
            )));
        }
        if !file.is_dir() {
            return std::fs::read_to_string(&file).map_err(fail);
        }
        let mut names = Vec::new();
        for entry in std::fs::read_dir(&file).map_err(fail)? {
            let entry = entry.map_err(fail)?;
            let mark = if entry.path().is_dir() { "/" } else { "" };
            names.push(format!("{}{mark}", entry.file_name().to_string_lossy()));
        }
        names.sort();
        Ok(names.join("\n"))
    }
}

impl Store {
    pub fn put_folder_skills(&mut self, found: Vec<FolderSkill>) -> bool {
        let changed = self.folders != found;
        self.folders = found;
        changed
    }

    fn folders_off(&self) -> Result<Vec<String>> {
        let kept = self.setting(OFF)?;
        Ok(kept
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    pub fn folder_skills(&self) -> Result<Vec<FolderSkill>> {
        if self.folders.is_empty() {
            return Ok(Vec::new());
        }
        let off = self.folders_off()?;
        let mut all = self.folders.clone();
        self.know(all.iter().map(|one| (&one.skill.id, &one.skill.name)));
        for one in &mut all {
            one.skill.enabled = !off.contains(&one.skill.name);
        }
        Ok(all)
    }

    pub fn folder_skill(&self, id: &str) -> Result<FolderSkill> {
        self.folder_skills()?
            .into_iter()
            .find(|one| one.skill.id == id)
            .ok_or_else(|| self.missing(id, say!("スキル"; "in")))
    }

    pub(crate) fn turn_folder_skill(&mut self, id: &str, on: bool) -> Result<AiSkill> {
        let mut skill = self.folder_skill(id)?.skill;
        let mut off = self.folders_off()?;
        off.retain(|name| *name != skill.name);
        if !on {
            off.push(skill.name.clone());
        }
        let text = serde_json::to_string(&off).map_err(|e| Error::Invalid(e.to_string()))?;
        self.set_setting(OFF, (!off.is_empty()).then_some(text.as_str()))?;
        skill.enabled = on;
        Ok(skill)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skills::SkillPatch;

    fn put(home: &Path, tool: &str, folder: &str, text: &str) -> PathBuf {
        let dir = home.join(tool).join(SKILLS).join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), text).unwrap();
        dir
    }

    fn md(name: &str, about: &str, body: &str) -> String {
        format!("---\nname: {name}\ndescription: {about}\n---\n\n{body}\n")
    }

    fn turn(on: bool) -> SkillPatch {
        SkillPatch {
            enabled: Some(on),
            ..SkillPatch::default()
        }
    }

    #[test]
    fn every_known_folder_is_read_and_one_name_is_one_skill() {
        let home = tempfile::tempdir().unwrap();
        for (n, tool) in TOOLS.iter().enumerate() {
            let text = md(&format!("k{n}"), "名前はまだ無い。", "吾輩は猫である。");
            put(home.path(), tool, &format!("k{n}"), &text);
        }
        put(home.path(), CODEX, "k0", &md("k0", "書生", "人間"));
        put(home.path(), CURSOR, "z4k8rm", "どこで生れたか");
        let found = read(&[Home::at(home.path())]);
        let names: Vec<&str> = found.iter().map(|one| one.skill.name.as_str()).collect();
        assert_eq!(names, ["k0", "k1", "k2", "k3", "k4", "k5", "z4k8rm"]);
        assert_eq!(found[0].skill.body, "吾輩は猫である。");
        assert_eq!(found[0].skill.description, "名前はまだ無い。");
        let tools: Vec<&str> = found[0].places.iter().map(|p| p.tool).collect();
        assert_eq!(tools, [CLAUDE, CODEX]);
        assert_eq!(found[6].skill.body, "どこで生れたか");
        assert!(found[6].skill.description.is_empty());
    }

    #[test]
    fn claude_keeps_its_skills_in_the_folder_it_is_told_to_use() {
        let (home, own) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        put(own.path(), "", "q7xk2m", "吾輩は猫である。");
        let mut here = Home::at(home.path());
        here.claude = Some(own.path().to_owned());
        let found = read(&[here]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].places[0].tool, CLAUDE);
    }

    #[test]
    fn a_wsl_folder_is_shown_as_the_path_inside_the_distro() {
        let home = tempfile::tempdir().unwrap();
        put(home.path(), CLAUDE, "q7xk2m", "吾輩は猫である。");
        let mut inside = Home::at(home.path());
        inside.wsl = Some(Wsl {
            distro: "h3nd8wzr".into(),
            home: "/home/c8j3yp".into(),
        });
        let found = read(&[inside]);
        assert_eq!(found[0].shown, "/home/c8j3yp/.claude/skills/q7xk2m");
        assert_eq!(found[0].places[0].distro.as_deref(), Some("h3nd8wzr"));
    }

    #[test]
    fn the_switch_is_kept_by_the_app_and_the_file_is_left_alone() {
        let home = tempfile::tempdir().unwrap();
        let text = md("q7xk2m", "名前はまだ無い。", "吾輩は猫である。");
        let dir = put(home.path(), AGENTS, "q7xk2m", &text);
        let db = tempfile::tempdir().unwrap();
        let path = db.path().join("data.sqlite3");
        let homes = [Home::at(home.path())];
        let id = "folder:q7xk2m";
        let mut store = Store::open(&path).unwrap();
        assert!(store.put_folder_skills(read(&homes)));
        assert!(!store.put_folder_skills(read(&homes)));
        assert!(store.folder_skill(id).unwrap().skill.enabled);
        store.update_ai_skill(id, &turn(false)).unwrap();
        drop(store);
        let mut store = Store::open(&path).unwrap();
        store.put_folder_skills(read(&homes));
        assert!(!store.folder_skill(id).unwrap().skill.enabled);
        store.update_ai_skill(id, &turn(true)).unwrap();
        assert!(store.folder_skill(id).unwrap().skill.enabled);
        let rewrite = SkillPatch {
            body: Some("書生".into()),
            ..SkillPatch::default()
        };
        assert!(store.update_ai_skill(id, &rewrite).is_err());
        assert!(store.delete_ai_skill(id).is_err());
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), text);
    }

    #[test]
    fn files_beside_the_skill_are_read_and_nothing_outside_it() {
        let home = tempfile::tempdir().unwrap();
        let dir = put(home.path(), CLAUDE, "q7xk2m", "吾輩は猫である。");
        std::fs::create_dir(dir.join("notes")).unwrap();
        std::fs::write(dir.join("notes/w3n8.md"), "名前はまだ無い。").unwrap();
        std::fs::write(home.path().join("t4hz9w"), "書生").unwrap();
        let one = read(&[Home::at(home.path())]).remove(0);
        assert_eq!(one.file("notes/w3n8.md").unwrap(), "名前はまだ無い。");
        assert_eq!(one.file(".").unwrap(), "SKILL.md\nnotes/");
        assert!(one.file("../../../t4hz9w").is_err());
    }
}
