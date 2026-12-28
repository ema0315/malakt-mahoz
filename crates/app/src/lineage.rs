use std::sync::OnceLock;

use malakt_ai::acp::ENV_MIND;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::mcp::ENV_BOT;

const DEEPEST: usize = 32;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Launched {
    pub bot: Option<String>,
    pub mind: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Process {
    pub env: Vec<(String, String)>,
    pub parent: Option<u32>,
    pub app: bool,
    pub started: u64,
}

impl Launched {
    fn take(&mut self, value: impl Fn(&str) -> Option<String>) {
        let value = |name| value(name).filter(|v| !v.trim().is_empty());
        self.bot = self.bot.take().or_else(|| value(ENV_BOT));
        self.mind |= value(ENV_MIND).is_some();
    }
}

pub fn trace(
    own: impl Fn(&str) -> Option<String>,
    me: u32,
    mut look: impl FnMut(u32) -> Option<Process>,
) -> Launched {
    let mut found = Launched::default();
    found.take(own);
    let Some(mut child) = look(me) else {
        return found;
    };
    for _ in 0..DEEPEST {
        let Some(parent) = child.parent.and_then(&mut look) else {
            break;
        };
        if parent.app || parent.started > child.started {
            break;
        }
        found.take(|name| {
            let held = parent
                .env
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name));
            held.map(|(_, v)| v.clone())
        });
        child = parent;
    }
    found
}

pub fn launched() -> Launched {
    static FOUND: OnceLock<Launched> = OnceLock::new();
    FOUND.get_or_init(look_up).clone()
}

fn look_up() -> Launched {
    let mut system = System::new();
    let exe = std::env::current_exe().ok();
    let kind = ProcessRefreshKind::new()
        .with_environ(UpdateKind::Always)
        .with_exe(UpdateKind::Always);
    trace(
        |name| std::env::var(name).ok(),
        std::process::id(),
        |id| {
            let pid = Pid::from_u32(id);
            system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), kind);
            let process = system.process(pid)?;
            let env = process.environ().iter().filter_map(|entry| {
                let entry = entry.to_string_lossy();
                let (name, value) = entry.split_once('=')?;
                Some((name.to_owned(), value.to_owned()))
            });
            Some(Process {
                env: env.collect(),
                parent: process.parent().map(Pid::as_u32),
                app: exe.is_some() && process.exe() == exe.as_deref(),
                started: process.start_time(),
            })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(env: &[(&str, &str)], parent: u32, app: bool, started: u64) -> Process {
        Process {
            env: env
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            parent: Some(parent),
            app,
            started,
        }
    }

    fn traced(own: &[(&str, &str)], all: &[(u32, Process)]) -> Launched {
        trace(
            |name| {
                let held = own.iter().find(|(k, _)| *k == name);
                held.map(|(_, v)| (*v).to_owned())
            },
            1,
            |id| {
                all.iter()
                    .find(|(pid, _)| *pid == id)
                    .map(|(_, p)| p.clone())
            },
        )
    }

    fn of(bot: Option<&str>, mind: bool) -> Launched {
        Launched {
            bot: bot.map(str::to_owned),
            mind,
        }
    }

    #[test]
    fn a_server_whose_agent_dropped_the_variables_finds_them_on_the_agent_above_it() {
        let all = [
            (1, process(&[], 2, true, 30)),
            (2, process(&[], 3, false, 20)),
            (
                3,
                process(&[(ENV_BOT, "q7xk2mvp"), (ENV_MIND, "1")], 4, false, 20),
            ),
            (4, process(&[], 5, true, 10)),
        ];
        assert_eq!(traced(&[], &all), of(Some("q7xk2mvp"), true));
    }

    #[test]
    fn a_server_started_from_a_terminal_of_the_app_is_nobody_of_the_app() {
        let all = [
            (1, process(&[], 2, true, 30)),
            (2, process(&[], 3, false, 20)),
            (3, process(&[(ENV_BOT, "q7xk2mvp")], 4, true, 10)),
        ];
        assert_eq!(traced(&[], &all), of(None, false));
    }

    #[test]
    fn a_later_process_that_reuses_the_number_of_a_parent_is_not_followed() {
        let all = [
            (1, process(&[], 2, true, 20)),
            (2, process(&[(ENV_BOT, "q7xk2mvp")], 3, false, 21)),
        ];
        assert_eq!(traced(&[], &all), of(None, false));
    }

    #[test]
    fn the_variables_of_the_server_itself_come_first() {
        let all = [
            (1, process(&[], 2, true, 30)),
            (2, process(&[(ENV_BOT, "k3vn8rtc")], 3, false, 20)),
        ];
        assert_eq!(
            traced(&[(ENV_BOT, "q7xk2mvp")], &all),
            of(Some("q7xk2mvp"), false)
        );
    }
}
