use malakt_words::{mark, tell};
use std::borrow::Cow;
use std::cell::RefCell;

use serde_json::Value;

use super::{request, Ask, Line, Step, Talk};
use crate::compact;
use crate::toolbox;
use crate::wire::{Reply, Turn, Wire};

pub const COMPACT: &str = "compact_context";
const NOTHING_BEFORE: &str = mark!("詰める前のやり取りがありません");

impl Talk {
    pub(super) fn send_fitted(
        &mut self,
        ask: &Ask,
        line: &dyn Line,
        tell: &dyn Fn(Step),
        written: &RefCell<String>,
    ) -> Result<(Wire, Reply), String> {
        ask.system.clone_into(&mut self.system);
        compact::shrink_pool(&mut self.turns);
        let endpoint = line.endpoint()?;
        let window = compact::learned_window(ask.model)
            .or(ask.window)
            .or_else(|| compact::known_window(ask.model, endpoint.plan))
            .unwrap_or(compact::FALLBACK_WINDOW);
        let cut = compact::fit_rules(ask.system, window);
        let ask = &Ask {
            system: cut.as_deref().unwrap_or(ask.system),
            ..*ask
        };
        let fixed = compact::fixed_tokens(ask.system, ask.tools);
        let mut attempt = 0;
        loop {
            let budget = compact::learned_budget(ask.model).unwrap_or(window);
            let room = compact::aimed_room(budget, fixed, &self.turns);
            let held = match self.lean {
                true => compact::without_read_text(&self.turns),
                false => Cow::Borrowed(self.turns.as_slice()),
            };
            let held = super::seeing::seen(&held, line, tell, &mut self.unseen);
            let talking = self.shared || toolbox::is_talking(ask.tools);
            let agent = endpoint.wire == Wire::Cursor;
            let mut fitted = match (&self.fork, agent, talking) {
                (Some(fork), _, _) => Some(compact::continued(&fork.head, &self.turns, fork.from)),
                (None, true, _) => compact::fit_agent(&held, room, self.squeezed, talking),
                (None, false, true) => Some(compact::fit_talk(&held, room, self.squeezed)),
                (None, false, false) => compact::fit_from(&held, room, self.squeezed),
            };
            if let Some(fitted) = &mut fitted {
                compact::without_told_guides(fitted, ask.system);
            }
            let turns = fitted.as_deref().unwrap_or(&held);
            let said = (talking && !agent && self.fork.is_none()).then(|| {
                let mut said = compact::without_done_tools(turns);
                compact::remind(&self.turns, &mut said);
                said
            });
            let turns = said.as_deref().unwrap_or(turns);
            let shown = super::seeing::seen(turns, line, tell, &mut self.unseen);
            let parts = compact::parts(ask.system, ask.tools, ask.plugins, &shown);
            let estimate = parts.iter().sum();
            match request(ask, &shown, &endpoint, line, tell, written) {
                Err(error) if !line.stopped() && compact::is_overflow(&error) => {
                    if !compact::retries_left(attempt) {
                        return Err(malakt_words::tell(compact::TOO_LONG).into());
                    }
                    compact::learn(ask.model, &error, estimate);
                    self.fork = None;
                    attempt += 1;
                }
                Ok((wire, reply)) => {
                    let used = reply.used.unwrap_or(estimate);
                    self.skills_held = compact::skills_in(turns);
                    if self.shared && self.fork.is_none() {
                        self.sent = turns.to_vec();
                    }
                    tell(Step::Context { used, parts });
                    return Ok((wire, reply));
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub(super) fn tell_fresh_artifacts(&mut self, line: &dyn Line) {
        let Some(note) = line.fresh_artifacts(&self.turns) else {
            return;
        };
        match self.turns.last_mut() {
            Some(Turn::User(message)) => message.push_str(&note),
            _ => self.turns.push(Turn::User(note)),
        }
    }

    pub(super) fn use_pool(&mut self, name: &str, args: &Value) -> Result<String, String> {
        if name == compact::POOL_TOOL {
            return compact::read_pool(&self.turns, &self.system, args);
        }
        let point = compact::squeeze_point(&self.turns);
        if point == 0 {
            return Err(tell(NOTHING_BEFORE).into());
        }
        self.squeezed = point;
        self.fork = None;
        Ok(format!(
            "ここより前の {point} 件のやり取りを、話題ごとの見出しと番号だけにしました。次の送信から使います。元の全文はコンテキストプールにあります。"
        ))
    }
}

pub(super) fn is_pool(name: &str) -> bool {
    name == compact::POOL_TOOL || name == COMPACT
}

#[cfg(test)]
mod tests;
