pub(crate) mod chat;
mod judge;

pub(crate) use judge::Judge;
pub(crate) use malakt_screens::native::*;

use crate::pc;
use malakt_core::Store;
use serde::Deserialize;
use serde_json::{json, Value};

pub(crate) struct OnThisPhone;

pub(crate) fn answer_as_a_phone() {
    malakt_screens::own::set(&OnThisPhone);
}

impl malakt_screens::own::Own for OnThisPhone {
    fn items(&self, chat: &str) -> Option<Vec<Value>> {
        chat::host::items(chat)
    }

    fn before(&self, chat: &str) -> Option<Vec<Value>> {
        chat::host::before(chat)
    }

    fn branch(&self, chat: &str, at: usize) -> Option<String> {
        chat::host::branch(chat, at)
    }

    fn delete(&self, chat: &str) -> anyhow::Result<()> {
        chat::host::delete(chat)
    }

    fn reread(&self, chat: &str) -> anyhow::Result<()> {
        chat::host::reread(chat)
    }

    fn reached(&self, id: &str) -> bool {
        pc::reached(id)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Action {
    Own(Own),
    Shared(malakt_screens::native::Action),
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Own {
    Models {
        values: Values,
    },
    LocalServers {
        values: Values,
    },
    Acp {
        values: Values,
    },
    AgentsHere {
        values: Values,
    },
    ModelParam {
        provider: String,
        model: String,
        id: String,
        value: String,
    },
    Usage {
        chat: String,
        how: chat::usage::How,
        values: Values,
    },
    Account {
        command: String,
        #[serde(default)]
        secret: String,
    },
    Job {
        command: String,
        #[serde(default)]
        values: Values,
    },
    Pc {
        #[serde(flatten)]
        command: crate::pc::Command,
    },
    Mcp {
        command: String,
        port: Option<u16>,
        fixed: Option<bool>,
        host: Option<String>,
        epoch: Option<u64>,
    },
    #[cfg(target_os = "android")]
    Shell {
        line: String,
        task: Option<String>,
    },
    Gh {
        command: String,
        #[serde(default)]
        values: Values,
    },
    Ask {
        original: Value,
        values: Values,
    },
    Stop {
        id: String,
    },
    Steer {
        id: String,
        text: String,
        #[serde(default)]
        mark: String,
        #[serde(default)]
        files: Value,
    },
    Waiting {
        id: String,
        mark: String,
        act: String,
    },
    Answer {
        comment: String,
        bot: String,
        values: Values,
    },
    Arrange {
        id: String,
        values: Values,
        #[serde(default)]
        comment: bool,
    },
    Console {
        line: String,
        #[serde(default)]
        values: Values,
    },
}

impl Action {
    pub fn run(self, s: &mut Store) -> anyhow::Result<Value> {
        let done = match self {
            Self::Own(own) => own.run(s),
            Self::Shared(shared) => shared.run(s),
        };
        chat::usage::record(s);
        done
    }
}

impl Own {
    fn run(self, s: &mut Store) -> anyhow::Result<Value> {
        Ok(match self {
            Self::Models { values } => {
                let mut said = chat::services::models(&values)?;
                let provider = values.get("provider").map(String::as_str);
                chat::agent::show_chosen(s, provider.unwrap_or_default(), &mut said)?;
                seat::menu(said, false)
            }
            Self::LocalServers { values } => chat::services::servers(s, &values)?,
            Self::Acp { values } => seat::menu(chat::agent::models(s, &values)?, true),
            Self::AgentsHere { values } => chat::agent::here(s, &values)?,
            Self::ModelParam {
                provider,
                model,
                id,
                value,
            } => {
                chat::agent::choose(s, &provider, &model, &id, &value)?;
                json!({})
            }
            Self::Usage { chat, how, values } => chat::usage::drawn(s, &chat, how, &values)?,
            Self::Account { command, secret } => crate::account::handle(s, &command, secret)?,
            Self::Job { command, values } => chat::job(s, &command, values)?,
            Self::Pc { command } => return command.run(s),
            Self::Mcp {
                command,
                port,
                fixed,
                host,
                epoch,
            } => crate::mcp::manage(s, &command, port, fixed, host, epoch)?,
            #[cfg(target_os = "android")]
            Self::Shell { line, task } => crate::shell::run(s, &line, task.as_deref())?,
            Self::Gh { command, values } => crate::gh::handle(s, &command, &values)?,
            Self::Ask { original, values } => return chat::ask(s, original, values, &crate::web()),
            Self::Stop { id } => {
                chat::stop(&id)?;
                json!({})
            }
            Self::Steer {
                id,
                text,
                mark,
                files,
            } => return chat::steer(&id, &mark, &text, &files),
            Self::Waiting { id, mark, act } => return chat::waiting(&id, &mark, &act),
            Self::Answer {
                comment,
                bot,
                values,
            } => return chat::answer(s, &comment, &bot, values, &crate::web()),
            Self::Arrange {
                id,
                values,
                comment,
            } => chat::arrange(s, &id, values, comment)?,
            Self::Console { line, values } => console::run(s, &line, &values, &crate::gh::run)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_runs_its_own_actions_and_the_shared_ones() {
        let read = |ask: Value| serde_json::from_value::<Action>(ask).unwrap();
        let own = [
            json!({"action":"console","line":"tasks"}),
            json!({"action":"pc","command":"list"}),
            json!({"action":"stop","id":"q7xk2m"}),
        ];
        for ask in own {
            assert!(matches!(read(ask), Action::Own(_)));
        }
        for ask in [json!({"action":"alerts"}), json!({"action":"home"})] {
            assert!(matches!(read(ask), Action::Shared(_)));
        }
    }
}
