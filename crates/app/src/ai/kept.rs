use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use malakt_ai::acp::Turn;
use malakt_ai::shell::{self, Follow as _, Spec};
use malakt_ai::wire::Talked;
use malakt_ai::Effort;
use malakt_words::say;

pub(crate) type Events = async_channel::Receiver<Vec<shell::Event>>;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Seat {
    pub spec: Spec,
    pub model: String,
    pub effort: Effort,
    pub settings: Vec<(String, String)>,
}

pub(crate) struct Agent {
    pub seat: Seat,
    pub handle: shell::Handle,
    pub events: Events,
    pub turn: Turn,
    pub talked: Talked,
}

pub(crate) enum Lost {
    Ended(Option<i32>),
    Unsent(std::io::Error),
}

impl Agent {
    pub fn again(&mut self, more: &str) -> Result<(), Lost> {
        while let Ok(events) = self.events.try_recv() {
            for event in events {
                match event {
                    shell::Event::Stdout(line) => {
                        self.turn.line(&line);
                    }
                    shell::Event::Exit(code) => return Err(Lost::Ended(code)),
                    shell::Event::Stderr(_) => {}
                }
            }
        }
        if self.handle.is_done() {
            return Err(Lost::Ended(None));
        }
        self.turn.again(more);
        for write in self.turn.take_writes() {
            self.handle.write_line(&write).map_err(Lost::Unsent)?;
        }
        Ok(())
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        if let Err(e) = self.handle.kill() {
            let name = &self.seat.spec.program;
            eprintln!("{}", say!("{name} を止められませんでした: {e}", name, e));
        }
    }
}

pub(crate) struct Cursor {
    pub program: String,
    pub model: String,
    pub key: String,
    pub id: String,
    pub talked: Talked,
}

#[derive(Default)]
pub(crate) struct Kept {
    pub agent: Option<Agent>,
    pub cursor: Option<Cursor>,
}

pub(crate) type Keep = Arc<Mutex<Kept>>;

pub(crate) fn lock(keep: &Keep) -> MutexGuard<'_, Kept> {
    keep.lock().unwrap_or_else(PoisonError::into_inner)
}
