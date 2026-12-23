use std::time::Duration;

use gpui_kit::*;
use malakt_ai::provider::{CatalogModel, Compat};
use malakt_ai::shell::{self, Follow};
use malakt_ai::{acp, Effort, Provider};
use malakt_mobile::link::host::Line;
use serde_json::{json, Value};

use super::tool::Key;
use super::Remote;
use crate::ai::{self, agents};

const EVERY: Duration = Duration::from_millis(120);
const NO_SUCH: &str = "このサービスは PC にありません";

pub(super) fn added(cx: &App) -> Vec<Value> {
    let session = ai::shared(cx).read(cx);
    let agents = session.providers().into_iter().filter_map(command);
    agents
        .filter(|(provider, _)| provider.is_custom())
        .map(|(provider, compat)| json!({"id": provider.as_str(), "name": compat.name}))
        .collect()
}

fn command(provider: Provider) -> Option<(Provider, &'static Compat)> {
    let compat = provider.compat()?;
    (compat.is_agent() && !compat.base.is_empty()).then_some((provider, compat))
}

fn listed(models: &[CatalogModel]) -> Value {
    let rows: Vec<Value> = models
        .iter()
        .filter(|model| !model.id.is_empty())
        .map(|model| {
            let mut row = json!({"id": model.id, "name": model.name.as_ref().unwrap_or(&model.id)});
            if agents::has_settings(models, &model.id) {
                row["efforts"] = json!(model.efforts);
            }
            row
        })
        .collect();
    let own = agents::entry(models, "");
    json!({
        "models": rows,
        "current": own.map_or("", |model| &model.id),
        "efforts": own.map_or(&[][..], |model| &model.efforts),
    })
}

impl Remote {
    pub(super) fn agent(&mut self, line: &Line, ask: Value, cx: &mut Context<Self>) {
        let Some(key) = self.begins(line, &ask) else {
            return;
        };
        let text = |name: &str| ask[name].as_str().unwrap_or_default().to_owned();
        let providers = ai::shared(cx).read(cx).providers();
        let found = providers.into_iter().filter_map(command);
        let wanted = text("agent");
        let Some((provider, compat)) = found.into_iter().find(|(p, _)| p.as_str() == wanted) else {
            self.finish(&key, Err(NO_SUCH.into()));
            return;
        };
        let target = agents::Target {
            provider,
            shell: Some(text("shell"))
                .filter(|shell| !shell.is_empty())
                .or_else(|| ai::shared(cx).read(cx).agent_profile.clone()),
            model: text("model"),
        };
        let done = match ask["prompt"].as_str() {
            Some(prompt) => {
                let effort = Effort::read(&text("effort"));
                self.replies(&key, target, compat, prompt.to_owned(), effort, cx)
            }
            None => {
                self.lists(key.clone(), target, compat, cx);
                Ok(())
            }
        };
        if let Err(why) = done {
            self.finish(&key, Err(why));
        }
    }

    fn lists(
        &mut self,
        key: Key,
        target: agents::Target,
        compat: &'static Compat,
        cx: &mut Context<Self>,
    ) {
        let known = agents::models(ai::shared(cx).read(cx), &target, cx);
        if let Some(models) = known.filter(|models| {
            agents::is_fresh(&target, cx) && agents::has_settings(models, &target.model)
        }) {
            self.finish(&key, Ok(listed(&models)));
            return;
        }
        let shell = crate::term::profile_shell(target.shell.as_deref(), cx);
        let model = target.model.clone();
        let asking = cx.background_executor().spawn(async move {
            let launch = acp::launch(compat.name, compat.base, &ai::acp_dir()?, &shell)?;
            acp::list_models(compat.name, &launch, &model, acp::MODELS_WAIT)
        });
        let at = key.clone();
        let task = cx.spawn(async move |this, cx| {
            let models = asking.await;
            let done = cx.update(|cx| {
                agents::learn(&target, models?, cx);
                let all = agents::models(ai::shared(cx).read(cx), &target, cx);
                Ok(listed(all.as_deref().map_or(&[], Vec::as_slice)))
            });
            let _ = this.update(cx, |this, _| this.finish(&at, done));
        });
        self.waits_for(&key, task);
    }

    fn replies(
        &mut self,
        key: &Key,
        target: agents::Target,
        compat: &'static Compat,
        prompt: String,
        effort: Effort,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let shell = crate::term::profile_shell(target.shell.as_deref(), cx);
        let launch = acp::launch(compat.name, compat.base, &ai::acp_dir()?, &shell)?;
        let model = target.model.as_str();
        let wire = effort.wire();
        let mut turn = acp::Turn::reply(compat.name, &launch.dir, prompt, model, wire, Vec::new());
        let mut spec = launch.spec;
        spec.stdin = Some(turn.opening());
        let (tx, rx) = async_channel::bounded::<Vec<shell::Event>>(1);
        let handle = shell::spawn_paced(&spec, move |batch| tx.send_blocking(batch).is_ok())
            .map_err(|e| acp::start_failure(compat.name, &spec.program, &e))?;
        self.runs(key, handle.clone());
        let (said, says) = async_channel::unbounded::<String>();
        let following = cx.background_executor().spawn(async move {
            let mut errors = Vec::new();
            while let (Ok(events), false) = (rx.recv().await, turn.done()) {
                let before = turn.shown().len();
                for event in events {
                    match event {
                        shell::Event::Stdout(line) if !turn.done() => {
                            turn.line(&line);
                            for write in turn.take_writes() {
                                if let Err(e) = handle.write_line(&write) {
                                    errors.push(e.to_string());
                                }
                            }
                        }
                        shell::Event::Stderr(line) => errors.push(line),
                        _ => {}
                    }
                }
                if turn.shown().len() != before {
                    let _ = said.try_send(turn.shown().to_owned());
                }
                if turn.done() {
                    break;
                }
            }
            if let Err(e) = handle.kill() {
                return Err(format!("{} を止められませんでした: {e}", compat.name));
            }
            let done = turn.outcome().cloned().unwrap_or_else(|| {
                let tail = malakt_ai::clip_tail(errors.join("\n").trim(), 2000);
                Err(acp::ended_early(compat.name, &tail))
            });
            Ok((done, turn.listed().to_vec()))
        });
        let at = key.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(mut text) = says.recv().await {
                while let Ok(later) = says.try_recv() {
                    text = later;
                }
                let _ = this.update(cx, |this, _| this.tells(&at, &text));
                cx.background_executor().timer(EVERY).await;
            }
            let done = following.await.and_then(|(done, models)| {
                if !models.is_empty() {
                    cx.update(|cx| agents::learn(&target, models, cx));
                }
                done
            });
            if let crate::usage::Billing::Plan(plan) = crate::usage::billing(target.provider) {
                cx.update(|cx| crate::usage::used(plan, cx));
            }
            let done = done.map(|text| json!({ "text": text }));
            let _ = this.update(cx, |this, _| this.finish(&at, done));
        })
        .detach();
        Ok(())
    }
}
