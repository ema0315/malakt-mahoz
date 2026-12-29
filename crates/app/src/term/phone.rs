use malakt_words::{say, tell};
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::*;
use malakt_ai::shell::Shell;
use malakt_term::{Key, Terminal};
use serde_json::{json, Value};

use super::bot::{press, Gate};
use super::{Tab, Terms};

const CELL: (u16, u16) = (8, 16);

fn shown_on_pc(cx: &App) -> bool {
    let shown = |session: &Entity<crate::ai::Session>| {
        session.read(cx).shell_place != crate::ai::ShellPlace::Closed
    };
    cx.try_global::<crate::ai::SharedSession>()
        .is_some_and(|session| shown(&session.0) || shown(&crate::ai::shell_owner(cx)))
}

impl Terms {
    pub(crate) fn open_for_phone(
        &mut self,
        shell: Option<&str>,
        dir: Option<PathBuf>,
        size: (usize, usize),
        cx: &mut Context<Self>,
    ) -> Result<u64, String> {
        if let Some(shell) = shell {
            if self.profiles.is_none() {
                self.profiles = Some(malakt_term::profile::detect());
            }
            if !self.profiles().iter().any(|p| p.id == shell) {
                return Err(say!("シェル {shell} が見つかりません", shell));
            }
        }
        let place = self.place.replace(size);
        let opened = self.open_behind(shell, dir, Gate::Open { tag: 0 }, cx);
        self.place = place;
        opened
    }

    pub(crate) fn open_to_type(
        &mut self,
        chosen: Option<&str>,
        shell: &Shell,
        line: &str,
        size: (usize, usize),
        cx: &mut Context<Self>,
    ) -> Result<u64, String> {
        let profile = self.profile_to_type_in(chosen, shell);
        let id = self.open_for_phone(profile.as_deref(), None, size, cx)?;
        let (_, terminal) = self.phone_terminal(id)?;
        type_text(&terminal, &format!("{line}\n"));
        Ok(id)
    }

    pub(super) fn profile_to_type_in(
        &mut self,
        chosen: Option<&str>,
        shell: &Shell,
    ) -> Option<String> {
        if self.profiles.is_none() {
            self.profiles = Some(malakt_term::profile::detect());
        }
        let mut profiles = self.profiles().iter();
        let found = profiles.find(|profile| Shell::of_profile(profile) == *shell);
        chosen.map(str::to_owned).or(found.map(|p| p.id.clone()))
    }

    pub(crate) fn phone_terminal(&self, id: u64) -> Result<(u64, Arc<Terminal>), String> {
        self.tab(id)
            .map(|tab| (tab.run, tab.terminal.clone()))
            .ok_or_else(|| tell(crate::remote::CLOSED).to_owned())
    }

    pub(crate) fn fit_phone(&self, id: u64, size: (usize, usize), cx: &App) {
        let in_front = self.active == Some(id) && shown_on_pc(cx);
        if let Some(tab) = self.tab(id).filter(|_| !in_front) {
            tab.terminal.resize(size.0, size.1, CELL);
        }
    }

    pub(crate) fn phone_rows(&self) -> Vec<Value> {
        self.tabs.iter().map(row).collect()
    }

    pub(crate) fn phone_strip(&self, launch: u64) -> Value {
        let named = |ids: Vec<u64>| -> Vec<Value> {
            ids.into_iter()
                .filter_map(|id| self.strip_row(id, launch))
                .collect()
        };
        let groups: Vec<Value> = self
            .groups
            .iter()
            .map(|group| {
                let mut row = json!(group);
                let tabs: Vec<u64> = group.tabs.iter().map(|tab| launch | tab).collect();
                row["tabs"] = json!(tabs);
                row
            })
            .collect();
        json!({
            "tabs": named(self.order()),
            "behind": named(self.background()),
            "groups": groups,
            "active": self.active.map(|id| launch | id),
        })
    }

    fn strip_row(&self, id: u64, launch: u64) -> Option<Value> {
        let tab = launch | id;
        if let Some(have) = self.tab(id) {
            return Some(json!({"tab": tab, "kind": "terminal", "name": have.label()}));
        }
        let page = self.page(id)?;
        let blank = page.url == crate::browser::BLANK;
        Some(json!({
            "tab": tab,
            "kind": "browser",
            "name": page.label(),
            "url": if blank { "" } else { page.url.as_str() },
        }))
    }

    pub(crate) fn turn_strip(
        &mut self,
        ask: &Value,
        launch: u64,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let keys = (
            self.focus_wanted,
            self.focus_bar,
            self.focus_page,
            self.focus_ai,
        );
        let said = self.strip_asked(ask, launch, cx);
        (
            self.focus_wanted,
            self.focus_bar,
            self.focus_page,
            self.focus_ai,
        ) = keys;
        said
    }

    fn strip_asked(
        &mut self,
        ask: &Value,
        launch: u64,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let text = |key: &str| ask[key].as_str().unwrap_or_default().to_owned();
        let group = ask["group"].as_u64().unwrap_or_default();
        let tab = ask["tab"]
            .as_u64()
            .map(|tab| tab ^ launch)
            .filter(|tab| self.holds(*tab));
        let what = text("strip");
        if what == "page" {
            let url = text("url");
            let url = match url.as_str() {
                "" => crate::browser::BLANK,
                web if crate::browser::is_web(web) => web,
                _ => return Err(tell(crate::remote::NOT_A_PAGE).into()),
            };
            if let Some(tab) = tab.filter(|tab| self.page(*tab).is_some()) {
                self.navigate(tab, url, cx);
                return Ok(Value::Null);
            }
            if ask["tab"].is_u64() {
                return Err(tell(crate::remote::TAB_CLOSED).into());
            }
            let made = self.open_new_tab_for(url, None, cx);
            let made = made.ok_or(tell(crate::remote::LOCKED))?;
            return Ok(json!({"tab": launch | made}));
        }
        match what.as_str() {
            "rename" => self.rename_group(group, text("name"), cx),
            "paint" => self.set_group_color(group, text("color"), cx),
            "ungroup" => self.ungroup(group, cx),
            "close" => self.close_group(group, cx),
            "fold" => {
                let folded = self.group(group).is_some_and(|group| group.collapsed);
                self.set_group_collapsed(group, !folded, cx);
            }
            "show" | "shut" | "new" | "join" | "leave" => {
                let tab = tab.ok_or(tell(crate::remote::TAB_CLOSED))?;
                match what.as_str() {
                    "show" => self.activate(Some(tab), cx),
                    "shut" => self.close(tab, cx),
                    "join" => self.move_to_group(vec![tab], group, cx),
                    "leave" => self.ungroup_tabs(vec![tab], cx),
                    _ => return Ok(json!({"made": self.group_tabs(vec![tab], None, cx)})),
                }
            }
            _ => return Err(say!("この操作は PC にありません").into()),
        }
        Ok(Value::Null)
    }

    pub(crate) fn phone_shells(&self) -> Value {
        let shells: Vec<Value> = self
            .profiles()
            .iter()
            .map(|p| json!({"id": p.id, "name": p.name}))
            .collect();
        json!({
            "shells": shells,
            "shell": self.default_profile().map(|p| p.id.clone()),
        })
    }
}

fn row(tab: &Tab) -> Value {
    json!({
        "id": tab.id,
        "run": tab.run,
        "name": tab.label(),
        "shell": tab.shell,
        "bot": tab.bot.is_some(),
        "exited": tab.exit.is_some(),
    })
}

pub(crate) fn press_all(terminal: &Terminal, keys: &[String]) -> Result<(), String> {
    for key in keys {
        press(terminal, key)?;
    }
    Ok(())
}

pub(crate) fn type_text(terminal: &Terminal, text: &str) {
    let mut rest = text;
    while let Some(at) = rest.find('\n') {
        if at > 0 {
            terminal.input(&rest[..at]);
        }
        terminal.key(&Key {
            name: "enter",
            ctrl: false,
            alt: false,
            shift: false,
        });
        rest = &rest[at + 1..];
    }
    if !rest.is_empty() {
        terminal.input(rest);
    }
}
