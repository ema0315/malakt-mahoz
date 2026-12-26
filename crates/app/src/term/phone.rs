use malakt_words::{say, tell};
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::*;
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
