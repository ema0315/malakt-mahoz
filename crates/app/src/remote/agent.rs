use malakt_words::{mark, say, tell};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use base64::prelude::{Engine as _, BASE64_STANDARD};
use gpui_kit::*;
use malakt_ai::cursor::{self, Control};
use malakt_ai::cursor_sdk;
use malakt_ai::provider::{CatalogModel, Compat};
use malakt_ai::shell::{self, Follow};
use malakt_ai::side;
use malakt_ai::wire::{self, Talked};
use malakt_ai::{acp, keys, Effort, Provider};
use malakt_link::host::Line;
use serde_json::{json, Value};

use super::tool::Key;
use super::Remote;
use crate::ai::{self, agents, kept};
use crate::usage::Plan;

const EVERY: Duration = Duration::from_millis(120);
const CURSOR: &str = "acp-cursor";
const NO_SUCH: &str = mark!("このサービスは PC にありません");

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

fn answering(id: &str, cx: &App) -> Option<(Provider, &'static Compat)> {
    let id = if id == Provider::Cursor.as_str() {
        CURSOR
    } else {
        id
    };
    let providers = ai::shared(cx).read(cx).providers();
    let mut agents = providers.into_iter().filter_map(command);
    agents.find(|(provider, _)| provider.as_str() == id)
}

fn start(
    compat: &Compat,
    shell: &shell::Shell,
    cursor_key: Option<String>,
    own_tools: bool,
) -> Result<acp::Launch, String> {
    let dir = match own_tools {
        true => acp::own_dir()?,
        false => ai::acp_dir()?,
    };
    let mut launch = acp::launch(compat.name, compat.base, &dir, shell)?;
    let name = Provider::Cursor.env_var().to_owned();
    launch.spec.env.extend(cursor_key.map(|key| (name, key)));
    Ok(launch)
}

pub(super) fn knob(control: &Control, value: &str, usual: Option<&str>) -> Value {
    let choices = control.choices.iter().map(|choice| {
        let name = cursor::value_label(control, &choice.value);
        json!({"id": choice.value, "name": name, "on": cursor::is_on(&choice.value)})
    });
    json!({
        "id": control.id, "name": control.label, "switch": control.switch,
        "value": value, "usual": usual, "choices": choices.collect::<Vec<_>>(),
    })
}

fn knobs(models: &[CatalogModel], model: &str) -> Vec<Value> {
    let values = agents::values(models, model, &Default::default());
    let controls = agents::controls(models, model).into_iter();
    controls
        .map(|control| {
            let value = cursor::param_value(&values, &control.id).unwrap_or_default();
            knob(&control, value, Some(value))
        })
        .collect()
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
            let knobs = knobs(models, &model.id);
            if !knobs.is_empty() {
                row["controls"] = json!(knobs);
            }
            row
        })
        .collect();
    let own = agents::entry(models, "");
    json!({
        "models": rows,
        "current": own.map_or("", |model| &model.id),
        "efforts": own.map_or(&[][..], |model| &model.efforts),
        "controls": knobs(models, ""),
    })
}

fn grok_listed(catalog: &[cursor::Entry]) -> Value {
    let rows: Vec<Value> = catalog
        .iter()
        .map(|entry| {
            let values = cursor::chosen(entry, None);
            let knobs: Vec<Value> = cursor::controls(entry)
                .iter()
                .map(|control| {
                    let value = cursor::param_value(&values, &control.id).unwrap_or_default();
                    knob(control, value, Some(value))
                })
                .collect();
            let mut row = json!({"id": entry.id, "name": entry.label});
            if !knobs.is_empty() {
                row["controls"] = json!(knobs);
            }
            row
        })
        .collect();
    json!({"models": rows, "current": "", "efforts": [], "controls": []})
}

fn grok_selection(
    catalog: &[cursor::Entry],
    model: &str,
    settings: &[(String, String)],
) -> Option<cursor::Selection> {
    let entry = catalog
        .iter()
        .find(|entry| entry.id == model)
        .or_else(|| catalog.first())?;
    let mut params = cursor::chosen(entry, None);
    for (id, value) in settings {
        params.retain(|param| &param.id != id);
        params.push(cursor::Param::new(id, value));
    }
    Some(cursor::api_selection(entry, &params, &[]))
}

fn kept(shelf: &malakt_ai::files::Shelf, name: &str, data: Vec<u8>) -> Result<String, String> {
    let part = shelf.put(name, data)?;
    let path = part.path.to_string_lossy().into_owned();
    Ok(match malakt_ai::stage::wsl_form(&path) {
        Some(wsl) => format!("{path}（WSL では {wsl}）"),
        None => path,
    })
}

fn carried(prompt: &str, files: &Value) -> Result<String, String> {
    let shelf = malakt_ai::files::Shelf::new(ai::files_dir());
    let mut prompt = prompt.to_owned();
    for file in files.as_array().into_iter().flatten() {
        let text = |key: &str| file[key].as_str().unwrap_or_default();
        let data = BASE64_STANDARD
            .decode(text("data"))
            .map_err(|_| say!("「{name}」を受け取れませんでした", name = text("name")))?;
        let path = kept(&shelf, text("name"), data)?;
        prompt = prompt.replace(text("path"), &path);
    }
    Ok(prompt)
}

fn settings(chosen: &Value) -> Vec<(String, String)> {
    let chosen = chosen.as_object().into_iter().flatten();
    chosen
        .filter_map(|(id, value)| Some((id.clone(), value.as_str()?.to_owned())))
        .collect()
}

impl Remote {
    pub(super) fn agent_file(&mut self, line: &Line, ask: &Value) -> Result<Value, String> {
        let text = |key: &str| ask[key].as_str().unwrap_or_default();
        let lost = || say!("「{name}」を受け取れませんでした", name = text("name"));
        let key = (line.id, text("file").to_owned());
        let at = ask["at"].as_u64().unwrap_or_default() as usize;
        let held = self.pieces.entry(key.clone()).or_default();
        if held.len() < at {
            return Ok(json!({"held": held.len()}));
        }
        held.truncate(at);
        held.push_str(text("data"));
        if ask["last"] != true {
            return Ok(json!({"held": held.len()}));
        }
        let data = self.pieces.remove(&key).unwrap_or_default();
        let data = BASE64_STANDARD.decode(data).map_err(|_| lost())?;
        let shelf = malakt_ai::files::Shelf::new(ai::files_dir());
        Ok(json!({"path": kept(&shelf, text("name"), data)?}))
    }

    pub(super) fn agent(&mut self, line: &Line, ask: Value, cx: &mut Context<Self>) {
        let Some(key) = self.begins(line, &ask) else {
            return;
        };
        let text = |name: &str| ask[name].as_str().unwrap_or_default().to_owned();
        if let Some(plan) = ask["officialUsage"]
            .as_str()
            .or_else(|| ask["usage"].as_str())
            .and_then(Plan::named)
        {
            return self.metered(&key, plan, &ask, cx);
        }
        if ask["here"] == true {
            return self.finds(&key, &text("shell"), cx);
        }
        let wanted = text("agent");
        if wanted == Provider::GrokBuild.as_str() {
            return self.grok(&key, &ask, cx);
        }
        let Some((provider, compat)) = answering(&wanted, cx) else {
            self.finish(&key, Err(tell(NO_SUCH).into()));
            return;
        };
        let chosen = Some(text("shell"))
            .filter(|shell| !shell.is_empty())
            .or_else(|| ai::shared(cx).read(cx).agent_profile.clone());
        let target = agents::Target {
            provider,
            shell: match ask["prompt"].is_string() {
                true => chosen,
                false => last_ran(chosen, cx),
            },
            model: text("model"),
        };
        if wanted != Provider::Cursor.as_str() {
            return self.answers(&key, target, compat, &ask, None, cx);
        }
        let (keys, env) = ai::shared(cx).read(cx).key_config();
        let finding = cx
            .background_executor()
            .spawn(async move { keys::lookup(&*keys, Provider::Cursor, |name| env(name)) });
        let at = key.clone();
        let task = cx.spawn(async move |this, cx| {
            let found = finding.await;
            let _ = this.update(cx, |this, cx| match found {
                Ok(found) => {
                    let cursor_key = found.map(|(key, _)| key);
                    this.answers(&at, target, compat, &ask, cursor_key, cx);
                }
                Err(why) => this.finish(&at, Err(why)),
            });
        });
        self.waits_for(&key, task);
    }

    fn grok(&mut self, key: &Key, ask: &Value, cx: &mut Context<Self>) {
        let prompt = ask["prompt"]
            .as_str()
            .map(|prompt| carried(prompt, &ask["files"]));
        let prompt = match prompt.transpose() {
            Ok(prompt) => prompt,
            Err(why) => return self.finish(key, Err(why)),
        };
        let model = ask["model"].as_str().unwrap_or_default().to_owned();
        let chosen = settings(&ask["settings"]);
        let (keys, _) = ai::shared(cx).read(cx).key_config();
        let node = ai::shared(cx).read(cx).sdk();
        let stopped = ai::StopOnDrop(Arc::new(AtomicBool::new(false)));
        let flag = stopped.0.clone();
        let (said, says) = async_channel::unbounded::<String>();
        let working = cx.background_executor().spawn(async move {
            let account = cursor_sdk::Account::load(&*keys)?
                .filter(cursor_sdk::Account::signed_in)
                .ok_or_else(|| tell(ai::UNSENT_GROK_SIGNED_OUT).to_string())?;
            let catalog = cursor_sdk::catalog(&*node, &account)?;
            let Some(prompt) = prompt else {
                return Ok(grok_listed(&catalog));
            };
            let selection = grok_selection(&catalog, &model, &chosen)
                .ok_or_else(|| say!("Grok Build のモデルがありません").to_string())?;
            let asked = cursor_sdk::Ask {
                account: &account,
                model: &selection,
                prompt: &prompt,
                agent: None,
            };
            let done = cursor_sdk::answer(&*node, &ai::grok_dir(), &asked, &flag, &|text| {
                let _only_the_newest_text_matters = said.try_send(text.to_owned());
            })
            .map_err(malakt_ai::cursor_api::Failed::why)?;
            Ok(json!({"text": done.result}))
        });
        let at = key.clone();
        let task = cx.spawn(async move |this, cx| {
            let _stops_node_when_dropped = stopped;
            while let Ok(mut text) = says.recv().await {
                while let Ok(later) = says.try_recv() {
                    text = later;
                }
                let _ = this.update(cx, |this, _| this.tells(&at, &text));
                cx.background_executor().timer(EVERY).await;
            }
            let done = working.await;
            let _ = this.update(cx, |this, _| this.finish(&at, done));
        });
        self.waits_for(key, task);
    }

    fn finds(&mut self, key: &Key, shell: &str, cx: &mut Context<Self>) {
        let shared = ai::shared(cx);
        shared.update(cx, |s, cx| ai::agents::load(s, cx));
        let session = shared.read(cx);
        let search = session.agent_search();
        let shell = Some(shell.to_owned())
            .filter(|shell| !shell.is_empty())
            .or_else(|| session.agent_profile.clone());
        let news = ai::agents::news(cx);
        let linked: Vec<String> = session
            .providers()
            .into_iter()
            .filter(|p| news.is_linked(*p, shell.as_deref()))
            .map(|p| p.as_str().to_owned())
            .collect();
        let shell = crate::term::agent_shell(shell.as_deref(), cx);
        let finding = cx
            .background_executor()
            .spawn(async move { search(&shell) });
        let at = key.clone();
        let task = cx.spawn(async move |this, cx| {
            let found = finding.await;
            let _ = this.update(cx, |this, _| {
                let told = found.map(|mut found| {
                    let more: Vec<_> = linked
                        .into_iter()
                        .filter(|id| !found.contains(id))
                        .collect();
                    found.extend(more);
                    json!({ "agents": found })
                });
                this.finish(
                    &at,
                    told.ok_or_else(|| say!("エージェントを探せませんでした").into()),
                );
            });
        });
        self.waits_for(key, task);
    }

    fn metered(&mut self, key: &Key, plan: Plan, ask: &Value, cx: &mut Context<Self>) {
        let shell = ask["shell"].as_str().filter(|shell| !shell.is_empty());
        let shell = shell
            .map(str::to_owned)
            .or_else(|| ai::shared(cx).read(cx).agent_profile.clone());
        let shell = last_ran(shell, cx);
        let label = crate::term::agent_shell_label(shell.as_deref(), cx);
        let runs = crate::term::agent_shell(shell.as_deref(), cx);
        let email = ask["email"].as_str().map(str::to_owned);
        let usage = crate::usage::shared(cx);
        let reading = usage.read(cx).read_apart(plan, shell.as_deref(), email, cx);
        let at = key.clone();
        let task = cx.spawn(async move |this, cx| {
            let read = reading.await;
            let _ = this.update(cx, |this, cx| {
                let told = match read {
                    Ok(meter) => json!({"meter": meter, "shell": label}),
                    Err(why) => {
                        let said = malakt_ai::brief(&why);
                        let help =
                            crate::usage::help_of(plan, said, &runs, cx).map(|help| help.told());
                        json!({
                            "error": said, "shell": label, "help": help,
                            "note": shell::wsl_refusal_note_in(&why),
                        })
                    }
                };
                this.finish(&at, Ok(told))
            });
        });
        self.waits_for(key, task);
    }

    fn answers(
        &mut self,
        key: &Key,
        target: agents::Target,
        compat: &'static Compat,
        ask: &Value,
        cursor_key: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let shell = crate::term::agent_shell(target.shell.as_deref(), cx);
        let Some(prompt) = ask["prompt"].as_str() else {
            let fresh = ask["fresh"] == true;
            match start(compat, &shell, cursor_key, false) {
                Ok(launch) => self.lists(key.clone(), target, compat, launch, fresh, cx),
                Err(why) => self.finish(key, Err(why)),
            }
            return;
        };
        let prompt = match carried(prompt, &ask["files"]) {
            Ok(prompt) => prompt,
            Err(why) => return self.finish(key, Err(why)),
        };
        let asked = Asked {
            target,
            compat,
            cursor_key,
            prompt,
            effort: Effort::read(ask["effort"].as_str().unwrap_or_default()),
            settings: settings(&ask["settings"]),
        };
        let work: Option<side::Work> = serde_json::from_value(ask["work"].clone()).ok();
        let chat = ask["chat"].as_str().unwrap_or_default().to_owned();
        let fixed = asked.target.shell.is_some();
        let around = ai::around_of(shell.clone(), work.as_ref(), fixed, cx);
        let origin = Origin {
            chat,
            work,
            around,
            usual: shell.clone(),
        };
        if matches!(shell, shell::Shell::Unix { .. }) {
            return self.seats(key, asked, origin, (shell, false, None), false, cx);
        }
        let held = ai::shared(cx).read(cx).held_side(&origin.chat, cx);
        let need = match asked.cursor_key {
            Some(_) => side::Need::cursor(true),
            None => side::Need::agent(compat.id, compat.base),
        };
        let (work, around) = (origin.work.clone(), origin.around.clone());
        let spare = crate::term::first_wsl(cx);
        let seating = cx.background_executor().spawn(async move {
            let ready = |shell: &shell::Shell| side::ready(shell, &need);
            let (seat, again) = side::seated(held.as_ref(), work.as_ref(), &around, ready);
            let seat =
                side::where_installed(seat, work.as_ref(), around.fixed, spare.as_ref(), ready);
            (seat, again)
        });
        let at = key.clone();
        let task = cx.spawn(async move |this, cx| {
            let (seat, again) = seating.await;
            let _ = this.update(cx, |this, cx| {
                let seated = (seat.shell, seat.own_tools, seat.other);
                this.seats(&at, asked, origin, seated, again, cx);
            });
        });
        self.waits_for(key, task);
    }

    fn seats(
        &mut self,
        key: &Key,
        asked: Asked,
        origin: Origin,
        (shell, own_tools, other): (shell::Shell, bool, Option<shell::Shell>),
        switched: bool,
        cx: &mut Context<Self>,
    ) {
        let key_of_cursor = asked.cursor_key.clone();
        let mut launch = match start(asked.compat, &shell, key_of_cursor, own_tools) {
            Ok(launch) => launch,
            Err(why) => return self.finish(key, Err(why)),
        };
        if !ai::shared(cx).read(cx).auto_run {
            acp::hold_to_the_app(&mut launch.spec);
        }
        let seat = kept::Seat {
            spec: launch.spec.clone(),
            model: asked.target.model.clone(),
            effort: asked.effort,
            settings: asked.settings.clone(),
        };
        let now = cx.background_executor().now();
        let held = kept::lock(&kept::shared(cx)).agent(&origin.chat, now, &seat, &asked.prompt);
        let request = Request {
            launch,
            seat,
            asked,
            origin,
            shell,
            other,
            switched,
        };
        if let Err(why) = self.replies(key, request, held, cx) {
            self.finish(key, Err(why));
        }
    }

    fn lists(
        &mut self,
        key: Key,
        target: agents::Target,
        compat: &'static Compat,
        launch: acp::Launch,
        fresh: bool,
        cx: &mut Context<Self>,
    ) {
        let known = agents::models(ai::shared(cx).read(cx), &target, cx);
        if let Some(models) = known.filter(|models| {
            !fresh && agents::is_fresh(&target, cx) && agents::has_settings(models, &target.model)
        }) {
            self.finish(&key, Ok(listed(&models)));
            return;
        }
        let model = target.model.clone();
        let asking = cx
            .background_executor()
            .spawn(async move { acp::list_models(compat.name, &launch, &model, acp::MODELS_WAIT) });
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
        request: Request,
        held: Option<kept::Agent>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let compat = request.asked.compat;
        let missing = request.launch.missing.clone();
        let failed = |e| acp::start_failure(compat.name, &missing, &e);
        let more = held
            .as_ref()
            .and_then(|agent| agent.talked.follow(&request.asked.prompt))
            .map(str::to_owned);
        let reused = held.is_some() && more.is_some();
        let (mut agent, again) = match (held, more) {
            (Some(agent), Some(more)) => (agent, Some(more)),
            _ => {
                let mut sent = request.asked.prompt.clone();
                if let Some(other) = &request.other {
                    malakt_ai::talk::put_note(&mut sent, &side::note(&request.shell, other));
                }
                let mut turn = acp::Turn::reply(
                    compat.name,
                    &request.launch.dir,
                    sent,
                    &request.asked.target.model,
                    request.seat.effort.wire(),
                    request.seat.settings.clone(),
                );
                let mut spec = request.launch.spec.clone();
                spec.stdin = Some(turn.opening());
                let (tx, rx) = async_channel::bounded::<Vec<shell::Event>>(1);
                let (handle, voice) =
                    shell::spawn_paced_heard(&spec, move |batch| tx.send_blocking(batch).is_ok())
                        .map_err(failed)?;
                turn.hears(compat.id, &request.shell, voice);
                let agent = kept::Agent {
                    seat: request.seat.clone(),
                    handle,
                    events: rx,
                    turn,
                    talked: Talked::new(String::new(), String::new()),
                    worker: malakt_ai::talk::is_worker_prompt(&request.asked.prompt),
                };
                (agent, None)
            }
        };
        self.runs(key, agent.handle.clone());
        let (said, says) = async_channel::unbounded::<String>();
        let ends = missing.clone();
        let following = cx.background_executor().spawn(async move {
            let mut errors = Vec::new();
            let mut code = None;
            if let Some(more) = again {
                match agent.again(&more) {
                    Ok(()) => {}
                    Err(kept::Lost::Ended(ended)) => {
                        let why = acp::ended_early(compat.name, &ends, ended, "");
                        return (Err(why), Vec::new(), agent);
                    }
                    Err(kept::Lost::Unsent(e)) => {
                        let why = acp::start_failure(compat.name, &ends, &e);
                        return (Err(why), Vec::new(), agent);
                    }
                }
            }
            while !agent.turn.done() {
                let Ok(events) = agent.events.recv().await else {
                    break;
                };
                let before = agent.turn.shown().len();
                for event in events {
                    match event {
                        shell::Event::Stdout(line) if !agent.turn.done() => {
                            agent.turn.line(&line);
                            for write in agent.turn.take_writes() {
                                if let Err(e) = agent.handle.write_line(&write) {
                                    errors.push(e.to_string());
                                }
                            }
                        }
                        shell::Event::Stderr(line) => errors.push(line),
                        shell::Event::Exit(ended) => code = ended,
                        _ => {}
                    }
                }
                if agent.turn.shown().len() != before {
                    let _ = said.try_send(agent.turn.shown().to_owned());
                }
            }
            let done = agent.turn.outcome().cloned().unwrap_or_else(|| {
                let tail = malakt_ai::clip_tail(errors.join("\n").trim(), 2000);
                Err(acp::ended_early(compat.name, &ends, code, &tail))
            });
            let listed = agent.turn.listed().to_vec();
            (done, listed, agent)
        });
        let at = key.clone();
        let may_ask = request.other.is_some();
        cx.spawn(async move |this, cx| {
            while let Ok(mut text) = says.recv().await {
                while let Ok(later) = says.try_recv() {
                    text = later;
                }
                if !(may_ask && side::may_ask_other(&text)) {
                    let _ = this.update(cx, |this, _| this.tells(&at, &text));
                }
                cx.background_executor().timer(EVERY).await;
            }
            let (done, listed, agent) = following.await;
            let again = reused
                && done.is_err()
                && !agent.handle.was_stopped()
                && agent.turn.shown().is_empty();
            let _ = this.update(cx, |this, cx| {
                if again {
                    drop(agent);
                    if let Err(why) = this.replies(&at, request, None, cx) {
                        this.finish(&at, Err(why));
                    }
                    return;
                }
                if !listed.is_empty() {
                    agents::learn(&request.target(), listed, cx);
                }
                let asked = &request.asked.target;
                if let crate::usage::Billing::Plan(plan) =
                    crate::usage::billing(asked.provider, &asked.model)
                {
                    crate::usage::used_in(plan, &request.shell, cx);
                }
                let asks = done.as_deref().is_ok_and(side::asks_other);
                if let Some(other) = request.other.clone().filter(|_| asks) {
                    drop(agent);
                    let seated = (other, true, None);
                    return this.seats(&at, request.asked, request.origin, seated, true, cx);
                }
                if done.is_ok() {
                    request.keeps(cx);
                }
                let done = done.and_then(|text| {
                    if wire::calls_tools(&text) && agent.has_room(&text, compat.base) {
                        let mut agent = agent;
                        agent.talked = Talked::new(request.asked.prompt.clone(), text.clone());
                        let keep = kept::Keep {
                            kept: kept::shared(cx),
                            chat: request.origin.chat.clone(),
                        };
                        keep.hold(agent, cx.background_executor());
                    } else {
                        agent.handle.kill().map_err(|e| {
                            say!("{name} を止められませんでした: {e}", name = compat.name, e)
                        })?;
                    }
                    Ok(json!({ "text": text }))
                });
                this.finish(&at, done);
            });
        })
        .detach();
        Ok(())
    }
}

struct Asked {
    target: agents::Target,
    compat: &'static Compat,
    cursor_key: Option<String>,
    prompt: String,
    effort: Effort,
    settings: Vec<(String, String)>,
}

struct Origin {
    chat: String,
    work: Option<side::Work>,
    around: side::Around,
    usual: shell::Shell,
}

struct Request {
    launch: acp::Launch,
    seat: kept::Seat,
    asked: Asked,
    origin: Origin,
    shell: shell::Shell,
    other: Option<shell::Shell>,
    switched: bool,
}

impl Request {
    fn target(&self) -> agents::Target {
        let mut target = self.asked.target.clone();
        if self.shell != self.origin.usual {
            target.shell = Some(self.shell.profile_id());
        }
        target
    }

    fn keeps(&self, cx: &mut App) {
        let chosen = (self.asked.target.shell.as_deref(), &self.origin.usual);
        let work = self.origin.work.as_ref();
        let Some(held) = side::held(
            &self.shell,
            &self.origin.around,
            work,
            self.switched,
            chosen,
        ) else {
            return;
        };
        ai::shared(cx).update(cx, |s, cx| {
            if !self.origin.chat.is_empty() {
                s.keep_side(&self.origin.chat, held.clone(), cx);
            }
            s.keep_side("", held, cx);
        });
    }
}

fn last_ran(chosen: Option<String>, cx: &App) -> Option<String> {
    let held = ai::shared(cx).read(cx).held_side("", cx);
    side::launched(held.as_ref(), chosen.as_deref()).or(chosen)
}

#[cfg(test)]
mod tests {
    use super::{shell, start, Provider, CURSOR};

    #[test]
    fn the_cursor_command_starts_with_the_key_kept_on_the_pc() {
        let compat = Provider::parse(CURSOR).and_then(Provider::compat).unwrap();
        let shell = shell::Shell::standard();
        let launch = start(compat, &shell, Some("h3nd8wzr".into()), false).unwrap();
        assert_eq!(launch.spec.program, "cursor-agent");
        assert_eq!(launch.spec.args, ["acp"]);
        let kept = ("CURSOR_API_KEY".to_owned(), "h3nd8wzr".to_owned());
        let without = start(compat, &shell, None, false).unwrap().spec.env;
        assert!(without.iter().all(|(name, _)| name != &kept.0));
        assert_eq!(launch.spec.env, [without, vec![kept]].concat());
    }

    #[test]
    fn an_agent_given_its_own_tools_starts_outside_the_fenced_folder() {
        let compat = Provider::parse(CURSOR).and_then(Provider::compat).unwrap();
        let shell = shell::Shell::standard();
        let at = |own| start(compat, &shell, None, own).unwrap().spec.cwd;
        assert_eq!(at(true), malakt_ai::acp::own_dir().ok());
        assert_eq!(at(false), malakt_ai::acp::work_dir().ok());
    }
}
