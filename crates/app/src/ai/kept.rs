use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use gpui_kit::BackgroundExecutor;

use malakt_ai::acp::Turn;
use malakt_ai::kept::{Pool, IDLE};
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
    pub worker: bool,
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
    pub worker: bool,
}

#[derive(Default)]
pub(crate) struct Kept {
    pub agents: Pool<Agent>,
    pub cursors: Pool<Cursor>,
}

impl Kept {
    pub fn close(&mut self, chat: &str) {
        self.agents.close(chat);
        self.cursors.close(chat);
    }

    pub fn close_workers(&mut self, chat: &str) {
        self.agents.keep_only(chat, |agent| !agent.worker);
        self.cursors.keep_only(chat, |cursor| !cursor.worker);
    }

    pub fn clear(&mut self) {
        self.agents.clear();
        self.cursors.clear();
    }

    pub fn sweep(&mut self, now: Instant) {
        self.agents.sweep(now);
        self.cursors.sweep(now);
    }
}

pub(crate) type Shared = Arc<Mutex<Kept>>;

#[derive(Clone)]
pub(crate) struct Keep {
    pub kept: Shared,
    pub chat: String,
}

impl Keep {
    pub fn lock(&self) -> MutexGuard<'_, Kept> {
        lock(&self.kept)
    }

    pub fn sweep_later(&self, executor: &BackgroundExecutor) {
        let (kept, clock) = (self.kept.clone(), executor.clone());
        executor
            .spawn(async move {
                clock.timer(IDLE).await;
                lock(&kept).sweep(clock.now());
            })
            .detach();
    }
}

pub(crate) fn lock(kept: &Shared) -> MutexGuard<'_, Kept> {
    kept.lock().unwrap_or_else(PoisonError::into_inner)
}
