use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Mutex, PoisonError};

use malakt_ai::permit;
use malakt_ai::talk::{self, ChatStream, Line, Setup, Start};
use malakt_ai::toolbox;

use super::*;

const CLOSED: &str = "チャットが閉じられました";

type Work = Pin<Box<dyn Future<Output = ()>>>;
type Job = Box<dyn FnOnce(AsyncApp) -> Work + Send>;

enum Order {
    Do(String, Job),
    Halt(String),
}

enum Heard<T> {
    Text(String),
    Done(Result<T, String>),
}

#[derive(Clone)]
pub struct Bridge(async_channel::Sender<Order>);

impl Bridge {
    pub fn open(cx: &mut App) -> Self {
        let (orders, inbox) = async_channel::unbounded();
        cx.spawn(async move |cx| {
            let held: Rc<RefCell<HashMap<String, HashMap<u64, Task<()>>>>> = Rc::default();
            let mut last = 0;
            while let Ok(order) = inbox.recv().await {
                match order {
                    Order::Halt(chat) => {
                        let gone = held.borrow_mut().remove(&chat);
                        drop(gone);
                    }
                    Order::Do(chat, job) => {
                        last += 1;
                        let (id, own, chats) = (last, chat.clone(), held.clone());
                        let work = job(cx.clone());
                        let task = cx.spawn(async move |_| {
                            work.await;
                            let mut chats = chats.borrow_mut();
                            let Some(tasks) = chats.get_mut(&own) else {
                                return;
                            };
                            if let Some(done) = tasks.remove(&id) {
                                done.detach();
                            }
                            if tasks.is_empty() {
                                chats.remove(&own);
                            }
                        });
                        held.borrow_mut().entry(chat).or_default().insert(id, task);
                    }
                }
            }
        })
        .detach();
        Self(orders)
    }

    pub fn halt(&self, chat: &str) {
        drop(self.0.send_blocking(Order::Halt(chat.to_owned())));
    }

    fn ask<T, F>(&self, chat: &str, work: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: AsyncFnOnce(&mut AsyncApp) -> Result<T, String> + Send + 'static,
    {
        self.follow(chat, &|_| {}, async move |_, cx| work(cx).await)
    }

    fn follow<T, F>(&self, chat: &str, on_text: &dyn Fn(&str), work: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: AsyncFnOnce(Box<dyn Fn(&str)>, &mut AsyncApp) -> Result<T, String> + Send + 'static,
    {
        let (tell, heard) = mpsc::channel();
        let job: Job = Box::new(move |mut cx| {
            Box::pin(async move {
                let writes = tell.clone();
                let write = move |text: &str| drop(writes.send(Heard::Text(text.to_owned())));
                let done = work(Box::new(write), &mut cx).await;
                drop(tell.send(Heard::Done(done)));
            })
        });
        self.0
            .send_blocking(Order::Do(chat.to_owned(), job))
            .map_err(|_| CLOSED)?;
        loop {
            match heard.recv().map_err(|_| CLOSED)? {
                Heard::Text(text) => on_text(&text),
                Heard::Done(done) => return done,
            }
        }
    }
}

#[derive(Clone)]
pub struct Desk {
    bridge: Bridge,
    session: WeakEntity<Session>,
    config: AiConfig,
}

impl Desk {
    pub fn new(bridge: Bridge, session: &Entity<Session>, cx: &App) -> Self {
        Self {
            bridge,
            session: session.downgrade(),
            config: session.read(cx).config.clone(),
        }
    }

    pub fn halt(&self, chat: &str) {
        self.bridge.halt(chat);
    }

    pub fn question(&self, chat: &str, call: &ToolCall) -> Result<String, String> {
        let (live, call) = (self.live(chat), call.clone());
        self.bridge.ask(chat, async move |cx| {
            live.read_with(cx, |s, cx| s.confirmation_text(&call, cx))
                .map_err(gone)
        })
    }

    fn live(&self, chat: &str) -> Live {
        Live::at(self.session.clone(), chat.to_owned())
    }

    pub fn begin(&self, start: &Start) -> Result<Setup, String> {
        let (live, config) = (self.live(start.chat), self.config.clone());
        let (turns, context) = (start.turns.to_vec(), start.context.clone());
        let (seat, bot, notes, all, window) = self.bridge.ask(start.chat, async move |cx| {
            let (provider, model, effort) = live
                .read_with(cx, |s, _| {
                    let (provider, model) = (s.provider, s.model().to_owned());
                    let effort = s.sent_effort(provider, &model, s.effort);
                    (provider, model, effort)
                })
                .map_err(gone)?;
            let key = Session::service_key(&config, provider, cx).await?;
            let all = cx.update(Session::all_tools);
            let (window, bot, notes) = live
                .update(cx, |s, cx| {
                    let plan = chatgpt::Account::from_secret(&key).is_some();
                    let window = s.context_window(provider, &model, plan);
                    let size = context.map(|(used, parts)| {
                        malakt_ai::compact::ContextSize::new(used, window, &parts)
                    });
                    let notes = s.screen_notes(&turns, window, size, cx)?;
                    Ok::<_, String>((window, s.speaking_bot(cx)?.id, notes))
                })
                .map_err(gone)??;
            Ok(((provider, model, effort, key), bot, notes, all, window))
        })?;
        let (provider, model, effort, key) = seat;
        let (all, plugins) = all;
        let wired = Arc::new(Wired {
            desk: self.clone(),
            live: self.live(start.chat),
            chat: start.chat.to_owned(),
            bot,
            provider,
            model: model.clone(),
            effort,
            key,
            context: Mutex::default(),
        });
        let local = provider == Provider::Local;
        Ok(Setup {
            model,
            effort,
            system: notes.system,
            note: format!("{}{}", notes.before, notes.after),
            tools: toolbox::offered(all),
            plugins,
            window,
            media: if local { Media::Images } else { Media::All },
            chat_stream: match (local, malakt_ai::usage::asks_usage(provider)) {
                (true, _) => ChatStream::Off,
                (false, true) => ChatStream::TextAndUsage,
                (false, false) => ChatStream::Text,
            },
            show_writing: true,
            line: wired.clone(),
            uses: wired,
        })
    }
}

struct Wired {
    desk: Desk,
    live: Live,
    chat: String,
    bot: String,
    provider: Provider,
    model: String,
    effort: Effort,
    key: String,
    context: Mutex<Option<u32>>,
}

impl Wired {
    fn ask<T, F>(&self, work: F) -> Result<T, String>
    where
        T: Send + 'static,
        F: AsyncFnOnce(Live, AiConfig, &mut AsyncApp) -> Result<T, String> + Send + 'static,
    {
        let (live, config) = (self.live.clone(), self.desk.config.clone());
        let work = async move |cx: &mut AsyncApp| work(live, config, cx).await;
        self.desk.bridge.ask(&self.chat, work)
    }

    fn ask_cli(&self, cli: Cli, body: &Value, on_text: &dyn Fn(&str)) -> Result<Value, String> {
        let prompt = body.as_str().ok_or_else(|| cli.no_prompt())?.to_owned();
        let (live, config) = (self.live.clone(), self.desk.config.clone());
        let (key, model, effort) = (self.key.clone(), self.model.clone(), self.effort);
        self.desk
            .bridge
            .follow(&self.chat, on_text, async move |tell, cx| {
                let told = String::new();
                let ask = CliAsk {
                    key: &key,
                    model: &model,
                    effort,
                    prompt,
                    writing: Writing::Told { told, tell },
                };
                Session::ask_cli(&live, &config, cli, ask, cx).await
            })
    }
}

impl Line for Wired {
    fn endpoint(&self) -> Result<Endpoint, String> {
        if Cli::of(self.provider).is_some() {
            return Ok(Endpoint {
                wire: Wire::Cursor,
                url: String::new(),
                headers: Vec::new(),
                fallbacks: false,
                prefix_ttl: None,
                plan: false,
            });
        }
        let model = self.model.clone();
        if self.provider == Provider::Local {
            let (server, lacks, context) = self.ask(async move |live, config, cx| {
                let (server, catalog) = Session::local_service(&live, &config, &model, cx).await?;
                let entry = catalog.iter().find(|m| m.id == model);
                let mut lacks = Vec::new();
                if entry.and_then(|m| m.tools) == Some(false) {
                    lacks.push(Lack::Tools);
                }
                if entry.and_then(|m| m.vision) == Some(false) {
                    lacks.push(Lack::Images);
                }
                Ok((server, lacks, entry.and_then(|m| m.context)))
            })?;
            for lack in lacks {
                self.learn(lack);
            }
            *self.context.lock().unwrap_or_else(PoisonError::into_inner) = context;
            return Ok(local::endpoint(&server, &self.key));
        }
        let (provider, key, effort) = (self.provider, self.key.clone(), self.effort);
        let chat = self.chat.clone();
        self.ask(async move |live, config, cx| {
            let seat = (model.as_str(), effort);
            Session::service_endpoint(&live, &config, provider, &key, seat, &chat, cx).await
        })
    }

    fn send(
        &self,
        endpoint: &Endpoint,
        body: &Value,
        on_text: &dyn Fn(&str),
    ) -> Result<Value, String> {
        if let Some(cli) = Cli::of(self.provider) {
            return self.ask_cli(cli, body, on_text);
        }
        let ticket = match crate::warm::key(&endpoint.url, body) {
            Some(key) => self.ask(async move |_, config, cx| {
                Ok(Session::wait_warm(&config.warming, key, cx).await)
            })?,
            None => None,
        };
        let fitted = (endpoint.wire == Wire::Ollama).then(|| {
            let mut body = body.clone();
            let context = *self.context.lock().unwrap_or_else(PoisonError::into_inner);
            local::fit_context(&mut body, context);
            body
        });
        let body = fitted.as_ref().unwrap_or(body);
        let response = (self.desk.config.post)(&endpoint.url, &endpoint.headers, body, &|text| {
            if let Some(ticket) = &ticket {
                ticket.started();
            }
            on_text(text);
        })?;
        if self.provider == Provider::Local || wire::parse(endpoint.wire, &response).is_err() {
            return Ok(response);
        }
        let (provider, model, wire) = (self.provider, self.model.clone(), endpoint.wire);
        self.ask(async move |_, _, cx| {
            cx.update(|cx| count_use(provider, &model, wire, &response, cx));
            Ok(response)
        })
    }

    fn fresh_artifacts(&self, turns: &[Turn]) -> Option<String> {
        let turns = turns.to_vec();
        let note = self.ask(async move |live, _, cx| {
            live.read_with(cx, |s, cx| {
                malakt_ai::fresh::note(&s.db.read(cx).store, &turns)
            })
            .map_err(gone)
        });
        note.ok().flatten()
    }

    fn lacks(&self) -> Vec<Lack> {
        if self.provider != Provider::Local {
            return Vec::new();
        }
        let model = self.model.clone();
        let known = self.ask(async move |live, _, cx| {
            live.read_with(cx, |s, _| s.local_lacks.get(&model).cloned())
                .map_err(gone)
        });
        known.ok().flatten().into_iter().flatten().collect()
    }

    fn learn(&self, lack: Lack) -> bool {
        if self.provider != Provider::Local {
            return false;
        }
        let model = self.model.clone();
        let learned = self.ask(async move |live, _, cx| {
            live.update(cx, |s, _| {
                s.local_lacks.entry(model).or_default().insert(lack)
            })
            .map_err(gone)
        });
        learned.is_ok()
    }

    fn lack_notice(&self, lack: Lack) -> Option<String> {
        let model = self.model.clone();
        let notice = self.ask(async move |live, _, cx| {
            live.update(cx, |s, _| {
                let new = s.lack_noticed.insert(lack);
                new.then(|| lack_notice(&s.model_label(&model), lack))
            })
            .map_err(gone)
        });
        notice.ok().flatten()
    }
}

impl talk::Tools for Wired {
    fn bot(&self) -> String {
        self.bot.clone()
    }

    fn all(&self) -> Vec<wire::ToolDef> {
        let all = self.ask(async move |_, _, cx| Ok(cx.update(Session::all_tools).0));
        all.unwrap_or_default()
    }

    fn permit<'a>(&self, call: &'a ToolCall) -> (permit::Run, permit::Call<'a>) {
        let asked = call.clone();
        let known = self.ask(async move |live, _, cx| {
            let name = asked.name.as_str();
            let reads = cx
                .update(|cx| crate::plugins::plugin_tool(name, cx))
                .map(|(_, _, reads)| reads);
            let borrows = name == crate::term::bot::TOOL
                && cx.update(|cx| crate::term::bot::foreign(&asked.args, cx).is_some());
            let auto_run = live.read_with(cx, |s, _| s.auto_run).map_err(gone)?;
            Ok((reads, borrows, auto_run))
        });
        let (plugin_reads, borrows, auto_run) = known.unwrap_or_default();
        let run = permit::Run {
            auto_run,
            ..permit::Run::default()
        };
        let call = permit::Call {
            name: &call.name,
            args: &call.args,
            plugin_reads,
            borrows,
            relayed: false,
            always: false,
        };
        (run, call)
    }

    fn confirm(&self, _: &ToolCall) -> bool {
        false
    }

    fn run(&self, call: &ToolCall) -> Result<String, String> {
        let call = call.clone();
        self.ask(async move |live, config, cx| {
            if call.name == crate::term::bot::TOOL {
                cx.update(|cx| {
                    if let Some((id, _)) = crate::term::bot::foreign(&call.args, cx) {
                        crate::term::shared(cx).update(cx, |terms, cx| terms.lend(id, cx));
                    }
                });
            }
            let done = Session::run_tool(&live, &config, &call, false, cx).await?;
            done.map_err(|error| match error {
                ToolError::Denied => "ユーザーが拒否しました".to_owned(),
                ToolError::Failed(why) => why,
            })
        })
    }
}

#[cfg(test)]
mod tests;
