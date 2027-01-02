mod auto;
mod bots;
mod chat;
mod field;
mod list;
pub mod look;
pub mod menus;
mod people;
pub mod pick;
mod prose;
mod runs;
pub(crate) mod settings;
mod sheet;
mod space;
mod stats;
mod talk;

pub use list::target_of as scope_target;
pub use settings::matches as setting_matches;
pub use space::Saved as SavedSpace;

use anyhow::Result;
use malakt_core::{
    bots::AiBot,
    history::Names,
    palette,
    timing::Basis,
    view::{self, DueFormat, DueTone, Priority},
    Actor, Id, Person, Status, Store, Task, Workspace,
};
use malakt_words::{say, tell};
use serde::Deserialize;
use serde_json::{json, Value};

pub const DEFAULT_WORKSPACE_ICON: &str = "folder";

#[derive(Deserialize)]
#[serde(tag = "view", rename_all = "snake_case")]
pub enum View {
    Base,
    Look,
    ClockBack {
        owner: malakt_core::face::Owner,
    },
    Draw {
        names: Vec<String>,
    },
    Shell,
    Home {
        #[serde(default)]
        mine: bool,
    },
    List(list::Query),
    Task {
        id: Id,
    },
    History {
        id: Id,
    },
    Notices {
        id: Option<Id>,
    },
    Chats {
        #[serde(default)]
        q: String,
    },
    Stats(stats::Query),
    Days(pick::Days),
    Estimate {
        #[serde(default)]
        text: String,
    },
    Dated {
        #[serde(default)]
        text: String,
    },
    Glyphs(pick::Glyphs),
    Places {
        #[serde(default)]
        except: Vec<Id>,
    },
    Linkable {
        id: Id,
    },
    Space {
        id: Id,
    },
    Tickets {
        id: Id,
    },
    Menu(menus::Of),
    Prose {
        text: String,
    },
    Carried {
        text: String,
    },
    Settings {
        #[serde(default)]
        q: String,
    },
    Auto {
        kind: auto::Kind,
        workspace: Option<Id>,
    },
    Caught,
    Runs,
    Bots,
    Bot {
        id: Id,
    },
    People,
    Artifacts {
        #[serde(default)]
        q: String,
    },
    Talk(chat::Talk),
    Reactions {
        #[serde(default)]
        q: String,
    },
}

impl View {
    pub fn read(self, s: &mut Store) -> Result<Value> {
        Ok(match self {
            View::Base => crate::native::base(s)?,
            View::Look => look::look(s)?,
            View::ClockBack { owner } => crate::studio::back(s, owner)?,
            View::Draw { names } => look::draw(s, &names)?,
            View::Shell => list::shell(&Ctx::new(s)?)?,
            View::Home { mine } => list::home(&Ctx::new(s)?, mine)?,
            View::List(query) => {
                let mut list = list::list(&Ctx::new(s)?, query)?;
                if let Some(rows) = list["rows"].as_array_mut() {
                    list["faults"] = json!(crate::plugins::columns(s, rows)?);
                }
                list
            }
            View::Task { id } => {
                let mut sheet = sheet::task(&Ctx::new(s)?, &id)?;
                sheet["plugins"] = crate::plugins::details(s, "task", &id)?;
                sheet
            }
            View::History { id } => talk::history(&Ctx::new(s)?, &id)?,
            View::Notices { id } => talk::notices(&Ctx::new(s)?, id.as_deref())?,
            View::Chats { q } => talk::chats(&Ctx::new(s)?, &q)?,
            View::Stats(query) => stats::stats(&Ctx::new(s)?, query)?,
            View::Days(days) => pick::days(s, days)?,
            View::Estimate { text } => pick::estimate(&text),
            View::Dated { text } => pick::dated(&text),
            View::Glyphs(glyphs) => pick::glyphs(s, glyphs)?,
            View::Places { except } => list::places(&Ctx::new(s)?, &except),
            View::Linkable { id } => list::linkable(&Ctx::new(s)?, &id)?,
            View::Space { id } => space::space(&Ctx::new(s)?, &id)?,
            View::Tickets { id } => space::tickets(&Ctx::new(s)?, &id)?,
            View::Carried { text } => chat::carried(&Ctx::new(s)?, &text),
            View::Menu(of) => {
                let task = of.task().map(str::to_owned);
                let mut items = menus::menu(&Ctx::new(s)?, of)?;
                if let Some(id) = task {
                    menus::task_commands(&mut items, &id, crate::plugins::task_commands(s)?);
                }
                json!({"items":items})
            }
            View::Prose { text } => json!({"blocks":prose::blocks(&Ctx::new(s)?, &text)}),
            View::Settings { q } => settings::settings(&Ctx::new(s)?, &q)?,
            View::Auto { kind, workspace } => {
                auto::auto(&Ctx::new(s)?, kind, workspace.as_deref())?
            }
            View::Runs => runs::runs(&Ctx::new(s)?)?,
            View::Caught => auto::caught(&Ctx::new(s)?)?,
            View::Bots => bots::list(&Ctx::new(s)?),
            View::Bot { id } => bots::bot(&Ctx::new(s)?, &id)?,
            View::People => people::people(&Ctx::new(s)?),
            View::Artifacts { q } => chat::artifacts(&Ctx::new(s)?, &q)?,
            View::Reactions { q } => chat::reactions(&q),
            View::Talk(talk) => chat::talk(&Ctx::new(s)?, talk)?,
        })
    }
}

pub struct Ctx<'a> {
    pub s: &'a Store,
    pub people: Vec<Person>,
    pub workspaces: Vec<Workspace>,
    pub bots: Vec<AiBot>,
    pub main: Id,
    pub me: Option<Id>,
    pub now: String,
    pub format: DueFormat,
    pub standard: Basis,
}

impl<'a> Ctx<'a> {
    pub fn new(s: &'a Store) -> Result<Self> {
        let people = s.people()?;
        Ok(Self {
            me: people.iter().find(|p| p.is_self).map(|p| p.id.clone()),
            people,
            workspaces: s.workspaces()?,
            bots: s.ai_bots()?,
            main: s.main_ai_bot()?.id,
            now: view::now(),
            format: DueFormat::from_key(s.setting("due.format")?.as_deref()),
            standard: s.time_basis_standard()?,
            s,
        })
    }

    pub fn me(&self) -> Option<&str> {
        self.me.as_deref()
    }

    pub fn today(&self) -> &str {
        malakt_core::date_of(&self.now)
    }

    pub fn person_name(&self, id: &str) -> String {
        view::person_name(&self.people, id).to_owned()
    }

    pub fn space(&self, id: &str) -> Option<&Workspace> {
        self.workspaces.iter().find(|w| w.id == id)
    }

    pub fn space_name(&self, id: Option<&str>) -> String {
        match id {
            None => say!("未所属").into(),
            Some(id) => self
                .space(id)
                .map_or_else(|| say!("（不明）").into(), |w| w.name.clone()),
        }
    }

    fn root_of<'b>(&'b self, id: &'b str) -> &'b str {
        let mut at = id;
        for _ in 0..self.workspaces.len() {
            match self.space(at).and_then(|w| w.parent_id.as_deref()) {
                Some(parent) => at = parent,
                None => break,
            }
        }
        at
    }

    pub fn person_is_in(&self, person: &Person, workspace: Option<&str>) -> bool {
        if person.is_global() {
            return true;
        }
        let Some(root) = workspace.map(|w| self.root_of(w)) else {
            return false;
        };
        person.workspace_ids.iter().any(|w| self.root_of(w) == root)
    }

    pub fn bot_of(&self, actor: &Actor) -> Option<&AiBot> {
        let id = actor.bot_id()?;
        self.bots.iter().find(|b| b.id == id)
    }

    pub fn actor_name(&self, actor: &Actor) -> Option<String> {
        if let Some(bot) = self.bot_of(actor) {
            return Some(bot.name.clone());
        }
        if let Some(name) = actor.machine_name() {
            return Some(name);
        }
        Some(self.person(actor.person(self.me())?))
    }

    pub fn who(&self, actor: &Actor) -> Option<Value> {
        let mut face = match self.bot_of(actor) {
            Some(bot) => self.bot_face(bot),
            None => {
                let name = self.actor_name(actor)?;
                match actor.machine_name() {
                    Some(_) => json!({"name":name,"icon":actor.machine_icon()}),
                    None => person_face(&name),
                }
            }
        };
        face["badge"] = json!(actor.badge());
        Some(face)
    }

    pub fn bot_face(&self, bot: &AiBot) -> Value {
        json!({
            "id":bot.id,"name":bot.name,"icon":bot.icon_name(),
            "tint":bot.color.as_deref().and_then(palette::tint),
            "main":bot.id == self.main,"motion":bot.motion.as_str()
        })
    }

    pub fn gone_bot_face(&self) -> Value {
        json!({"id":"","name":tell(crate::native::talk::BOT_GONE),"icon":"bot-off","main":false})
    }

    pub fn due(&self, task: &Task) -> Value {
        let (text, tone) = view::due_look(task, &self.now, self.format);
        json!({"text":text,"tone":match tone {
            DueTone::Normal => "",
            DueTone::Muted => "muted",
            DueTone::Near => "primary",
            DueTone::Late => "danger",
        }})
    }

    pub fn people_of(&self, ids: &[Id]) -> Vec<Value> {
        ids.iter()
            .map(|id| {
                let mut face = person_face(&self.person_name(id));
                face["id"] = json!(id);
                face
            })
            .collect()
    }

    pub fn home_of(&self, task: &Task) -> Option<Value> {
        let space = self.space(task.workspace_id.as_deref()?)?;
        let mut home = space_look(space);
        home["name"] = json!(self.path_name(&space.id));
        Some(home)
    }

    pub fn path_name(&self, id: &str) -> String {
        view::workspace_path(&self.workspaces, id)
            .into_iter()
            .map(|i| self.workspaces[i].name.as_str())
            .collect::<Vec<_>>()
            .join(" › ")
    }
}

impl Names for Ctx<'_> {
    fn person(&self, id: &str) -> String {
        self.people
            .iter()
            .find(|p| p.id == id)
            .map_or_else(|| say!("削除した担当者").into(), |p| p.name.clone())
    }

    fn workspace(&self, id: &str) -> String {
        self.space(id)
            .map_or_else(|| say!("削除したワークスペース").into(), |w| w.name.clone())
    }

    fn task(&self, id: &str) -> String {
        self.s
            .task(id)
            .map_or_else(|_| say!("削除したタスク").into(), |t| t.title)
    }

    fn self_id(&self) -> Option<&str> {
        self.me()
    }
}

pub fn person_face(name: &str) -> Value {
    let initial: String = name.chars().take(1).collect();
    json!({"name":name,"initial":initial})
}

pub fn space_look(space: &Workspace) -> Value {
    json!({
        "id":space.id,"name":space.name,
        "icon":space.icon.as_deref().unwrap_or(DEFAULT_WORKSPACE_ICON),
        "tint":space.color.as_deref().and_then(palette::tint)
    })
}

pub fn status_look(status: Status) -> Value {
    let (icon, tone) = match status {
        Status::NeedsAction => ("circle", ""),
        Status::InProcess => ("circle-dot", "info"),
        Status::Completed => ("circle-check", "success"),
        Status::Cancelled => ("circle-x", "muted"),
    };
    json!({"id":status.as_str(),"label":status.label(),"icon":icon,"tone":tone})
}

pub fn priority_look(value: u8) -> Value {
    let priority = Priority::of(value);
    let (icon, tone) = match priority {
        Priority::High => ("signal-high", "high"),
        Priority::Mid => ("signal-medium", "medium"),
        Priority::Low => ("signal-low", "muted"),
        Priority::None => return json!({"id":0,"label":"—","tone":"muted"}),
    };
    json!({"id":priority.value(),"label":priority.label(),"icon":icon,"tone":tone})
}

#[cfg(test)]
mod tests;
