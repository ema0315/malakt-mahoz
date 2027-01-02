use malakt_words::say;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Map;

use super::*;
use crate::ipc;

pub const ROOT: &str = "ai";
const SUB: &str = "ai:";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Copied {
    pub command_running: bool,
    pub agent_waiting: bool,
    #[serde(default)]
    pub agents_running: bool,
    #[serde(default)]
    pub cli_thinking: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    AddCustom,
    AskAgain,
    Answer {
        decision: Decision,
    },
    AttachBytes {
        name: String,
        bytes: Vec<u8>,
    },
    AttachComment {
        id: String,
        name: SharedString,
    },
    AttachPaths {
        paths: Vec<PathBuf>,
    },
    AskToType {
        text: Option<String>,
    },
    AttachTask {
        id: String,
        title: SharedString,
    },
    AttachWorkspace {
        id: String,
        name: SharedString,
    },
    CancelChatgpt,
    ChatAboutTask {
        id: String,
        title: SharedString,
    },
    CheckGithub,
    Clear,
    ClearShell,
    DeleteChat {
        id: String,
    },
    DeleteKey,
    DetachComment {
        id: String,
    },
    DetachFile {
        id: u64,
    },
    DetachTask {
        id: String,
    },
    DetachWorkspace {
        id: String,
    },
    DismissParallel {
        ix: usize,
    },
    DismissRun {
        id: String,
    },
    EditCustom {
        provider: Provider,
        name: String,
        url: String,
        shape: Shape,
    },
    EditMessage {
        said: Option<u64>,
        ix: usize,
        text: String,
    },
    FetchModels,
    FileGone {
        name: String,
    },
    Hold {
        id: String,
    },
    OpenChat {
        id: String,
    },
    OpenCheckIn {
        chat: String,
    },
    OpenParallel {
        ix: usize,
    },
    ParallelToQueued {
        ix: usize,
    },
    QueuedToParallel {
        id: u64,
    },
    ReadGithub,
    RefGone {
        kind: RefKind,
        name: String,
    },
    RefreshKey,
    Release {
        id: String,
    },
    RemoveCustom {
        provider: Provider,
    },
    RetryArrange {
        id: String,
    },
    RetryRun {
        id: String,
    },
    RetryTrack {
        id: String,
    },
    RunRoutineNow {
        id: String,
    },
    RunUserCommand {
        command: String,
    },
    SaveKey {
        key: String,
    },
    SearchLocal,
    Send {
        text: String,
        place: String,
    },
    SendAlone {
        text: String,
        place: String,
    },
    SendNow {
        text: String,
        place: String,
    },
    SetArrange {
        on: bool,
    },
    SetAutoRun {
        on: bool,
    },
    SetBot {
        id: String,
    },
    ChooseBotAgain {
        id: String,
    },
    Carry {
        carried: Carried,
    },
    SetBotChoice {
        id: String,
        choice: Choice,
    },
    SetBrowserLinks {
        on: bool,
    },
    SetChatsShown {
        shown: bool,
    },
    SetCoordinator {
        model: Option<String>,
    },
    SetEffort {
        effort: Effort,
    },
    SetAgentProfile {
        id: Option<String>,
    },
    SetModelParam {
        id: String,
        value: String,
    },
    SetLocalUrl {
        url: String,
    },
    SetModel {
        model: String,
    },
    SetOpen {
        open: bool,
    },
    SignIn {
        service: String,
    },
    SetProvider {
        provider: Provider,
    },
    SetProviderModel {
        provider: Provider,
        model: String,
    },
    SetRoutineChoice {
        id: String,
        choice: Option<Choice>,
    },
    SetTrack {
        on: bool,
    },
    SetWatch {
        watch: Watch,
    },
    SetWidths {
        chat: f32,
        shell: f32,
    },
    SignInChatgpt,
    SignOutChatgpt,
    SignInGrok,
    CancelGrok,
    SignOutGrok,
    Stop,
    SuggestIcon {
        workspace: String,
        name: String,
    },
    ToggleReaction {
        ix: usize,
        emoji: String,
    },
    UndoTrack {
        id: String,
    },
    Unqueue {
        id: u64,
    },
    WantChoiceModels {
        choice: Choice,
        again: bool,
    },
    WantModels,
    WantSavedModels,
    WaitingBack {
        id: u64,
    },
    WaitingNow {
        id: u64,
    },
    WaitingToParallel {
        id: u64,
    },
    SetError {
        error: Option<SharedString>,
    },
    LeaveShell {
        gone: ShellPlace,
        dock_back: bool,
    },
    PutShell {
        place: ShellPlace,
        of: Option<String>,
    },
    SetChatWindow {
        window: Option<ipc::WinRef>,
    },
    SetThreads {
        window: Option<ipc::WinRef>,
        show: Option<String>,
        open: Option<String>,
    },
    SetThreadsWindow {
        window: Option<ipc::WinRef>,
    },
    SetThreadsShow {
        show: Option<String>,
    },
    SetThreadsOpen {
        open: Option<String>,
    },
    SetWindowBounds {
        slot: usize,
        bounds: Option<[f32; 4]>,
    },
    SetWindowPanes {
        panes: Option<String>,
    },
    SetResizing {
        on: bool,
    },
    SetPlace {
        place: String,
        workspace: Option<String>,
    },
    BotGuest {
        bot: String,
        key: String,
    },
    NewGuest {
        bot: String,
        key: String,
    },
    FittingGuest {
        provider: Provider,
        shell: Option<String>,
        whose: Whose,
        key: String,
    },
    GuestChat {
        chat: String,
        key: String,
    },
    ThreadSession {
        chat: String,
        key: String,
    },
    ThreadGuest {
        of: ThreadOf,
        bot: Option<String>,
        key: String,
    },
    KeepForMove {
        key: String,
    },
    ReleaseGuest {
        key: String,
    },
    RefreshGuest {
        key: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct GuestShown {
    keys: Vec<String>,
    views: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ParallelShown {
    keys: Vec<String>,
    title: SharedString,
    done: bool,
    error: Option<SharedString>,
    origin: String,
    delivered: bool,
    started: i64,
    ended: Option<i64>,
    routine: Option<(String, String, Option<String>)>,
    check_in: Option<String>,
    #[serde(default)]
    comment: Option<CommentCall>,
    asked_by: Option<String>,
    queued: Option<Queued>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ConvShown {
    conversation: String,
    bot: Option<String>,
    own_command: bool,
    busy: bool,
    auto_mark: Option<usize>,
    auto_kind: RunKind,
    auto_tasks: Vec<(String, SharedString)>,
    arranging: Vec<String>,
    tracking: Vec<String>,
}

#[derive(Deserialize)]
struct ShellShown {
    dropped: usize,
    lines: Vec<ShellLine>,
}

#[derive(Serialize, Deserialize)]
struct ShellAdded {
    dropped: usize,
    from: usize,
    lines: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct PendingShown {
    text: SharedString,
    shell: bool,
    tool: String,
    from_parallel: bool,
    waited: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum ChatGptShown {
    Idle,
    Waiting,
    SigningOut,
}

const TEXT_FIELDS: [&str; 4] = ["streaming", "cli_doing", "job_title", "shell"];

const GROWING_FIELDS: [&str; 1] = ["streaming"];

macro_rules! plain_fields {
    ($m:ident) => {
        $m!(
            provider,
            effort,
            agent_profile,
            sides,
            seats,
            key,
            chatgpt_error,
            grok_error,
            github,
            github_read,
            listed,
            listed_fresh,
            listed_saves,
            agents_news,
            model_names,
            local_url,
            local_found,
            local_server,
            local_searching,
            signed_out,
            local_error,
            local_lacks,
            lack_noticed,
            busy,
            cli_doing,
            job_title,
            cwd,
            history,
            own_command,
            allowed,
            turn_shell,
            agent_program,
            auto_run,
            to_type,
            chat_window,
            shell_place,
            shell_of,
            shell_views,
            conversation,
            locked_chat,
            error,
            watch,
            watch_status,
            auto,
            arrange,
            arranging,
            arrange_notes,
            track,
            browser_links,
            tracking,
            track_notes,
            tracked,
            open,
            restore,
            chat_width,
            shell_width,
            chats_shown,
            resizing,
            window_bounds,
            window_panes,
            place,
            attached,
            attached_workspaces,
            attached_comments,
            files,
            sending_files,
            workspace,
            bot,
            worker,
            guest,
            thread,
            unsaved,
            picked,
            read_only,
            routine,
            asked,
            item_times,
            tool_spans,
            busy_since,
            context_used,
            context_parts,
            squeezed,
            streaming,
            reactions,
            edited,
            unread,
            routing,
            routing_seq,
            routing_items,
            rerouted,
            results,
            front,
            threads_window,
            threads_show,
            threads_open,
            threads,
            chat_task,
            auto_mark,
            auto_kind,
            auto_tasks,
            auto_error,
            queued,
            copied
        )
    };
}

macro_rules! list_fields {
    ($m:ident) => {
        $m!(items, chats, runs)
    };
}

fn put<V: Serialize>(map: &mut Map<String, Value>, name: &str, value: &V) {
    match serde_json::to_value(value) {
        Ok(v) => {
            map.insert(name.to_owned(), v);
        }
        Err(error) => {
            eprintln!("会話の項目「{name}」を別のウィンドウに送れる形にできませんでした: {error}")
        }
    }
}

impl Session {
    pub(crate) fn ask_owner(&self, cx: &mut App, cmd: impl FnOnce() -> Cmd) -> bool {
        let Some(key) = &self.remote else {
            return false;
        };
        if !ipc::call(key, &cmd(), cx) {
            eprintln!("会話の操作を、bot を動かしているウィンドウに送れませんでした");
        }
        true
    }

    pub fn is_mirror(&self) -> bool {
        self.remote.is_some()
    }

    pub fn shell_key(&self) -> Option<String> {
        self.mirror_key().map(str::to_owned)
    }

    pub(crate) fn mirror_key(&self) -> Option<&str> {
        self.remote
            .as_deref()
            .or(self.share_keys.first().map(String::as_str))
    }

    fn shell_values(&self) -> Option<Value> {
        let mut cache = self.shell_json.borrow_mut();
        let (start, lines) = &mut *cache;
        match self.shell_dropped.checked_sub(*start) {
            Some(gone) if gone <= lines.len() => {
                lines.drain(..gone);
            }
            _ => lines.clear(),
        }
        *start = self.shell_dropped;
        if lines.len() > self.shell.len() {
            lines.clear();
        }
        for line in &self.shell[lines.len()..] {
            match serde_json::to_value(line) {
                Ok(value) => lines.push(value),
                Err(error) => {
                    eprintln!("シェルの行を別のウィンドウに送れる形にできませんでした: {error}");
                    lines.clear();
                    return None;
                }
            }
        }
        Some(Value::Array(lines.clone()))
    }

    fn add_shell(&mut self, added: ShellAdded) -> bool {
        let end = self.shell_dropped + self.shell.len();
        if added.from > end {
            eprintln!(
                "別のウィンドウのシェルの出力が、途中から届きました（{} 行目から。こちらは {end} 行目まで）",
                added.from
            );
            return false;
        }
        let mut lines = Vec::with_capacity(added.lines.len());
        for line in added.lines.into_iter().skip(end - added.from) {
            match serde_json::from_value::<ShellLine>(line) {
                Ok(line) => lines.push(line),
                Err(error) => {
                    eprintln!("別のウィンドウのシェルの出力を読めませんでした: {error}");
                    return false;
                }
            }
        }
        let gone = added.dropped.saturating_sub(self.shell_dropped);
        if lines.is_empty() && gone == 0 {
            return false;
        }
        self.shell.extend(lines);
        let gone = gone.min(self.shell.len());
        self.shell.drain(..gone);
        self.shell_dropped += gone;
        self.shell_rev += 1;
        true
    }

    fn copied_now(&self) -> Copied {
        Copied {
            command_running: self.command_running(),
            agent_waiting: self.agent_wait.waiting,
            agents_running: self.agents_running(),
            cli_thinking: self.thinking_in_cli(),
        }
    }

    fn resolve(keys: &[String], cx: &mut App) -> Option<(Entity<Session>, Vec<EntityId>)> {
        let first = keys.first()?;
        let session = ipc::held::<Session>(first, cx)?;
        let aliases = keys[1..]
            .iter()
            .filter_map(|k| ipc::held::<Session>(k, cx))
            .map(|e| e.entity_id())
            .collect();
        Some((session, aliases))
    }
}

impl ipc::Shared for Session {
    type Cmd = Cmd;

    fn shown(&self, only: Option<&HashSet<String>>, cx: &App) -> Map<String, Value> {
        let mut map = Map::new();
        let wanted = |name: &str| only.is_none_or(|only| only.contains(name));
        macro_rules! put_all {
            ($($f:ident),*) => {
                $(
                    if wanted(stringify!($f)) {
                        if stringify!($f) == "copied" {
                            put(&mut map, "copied", &self.copied_now());
                        } else {
                            put(&mut map, stringify!($f), &self.$f);
                        }
                    }
                )*
            };
        }
        plain_fields!(put_all);
        if wanted("shell") {
            if let Some(lines) = self.shell_values() {
                map.insert(
                    "shell".to_owned(),
                    serde_json::json!({ "dropped": self.shell_dropped, "lines": lines }),
                );
            }
        }
        if only.is_some() {
            return map;
        }
        let mut coordinators: Vec<(Provider, String)> = self
            .coordinators
            .iter()
            .map(|(p, m)| (*p, m.clone()))
            .collect();
        coordinators.sort_by_key(|(p, _)| p.as_str().to_owned());
        put(&mut map, "coordinators", &coordinators);
        put(
            &mut map,
            "catalog",
            &self.catalog.as_ref().map(|(p, list)| (*p, list.as_slice())),
        );
        put(
            &mut map,
            "chatgpt",
            &match self.chatgpt {
                ChatGptSignIn::Idle => ChatGptShown::Idle,
                ChatGptSignIn::Waiting(_) => ChatGptShown::Waiting,
                ChatGptSignIn::SigningOut => ChatGptShown::SigningOut,
            },
        );
        put(
            &mut map,
            "grok",
            &match self.grok {
                ChatGptSignIn::Idle => ChatGptShown::Idle,
                ChatGptSignIn::Waiting(_) => ChatGptShown::Waiting,
                ChatGptSignIn::SigningOut => ChatGptShown::SigningOut,
            },
        );
        put(
            &mut map,
            "pending",
            &self.pending.as_ref().map(|p| PendingShown {
                text: p.text.clone(),
                shell: p.shell,
                tool: p.tool.clone(),
                from_parallel: p.from_parallel,
                waited: p.waited(),
            }),
        );
        let keys_of = |s: &Entity<Session>| s.read(cx).share_keys.clone();
        let guests: Vec<GuestShown> = self
            .guests
            .iter()
            .map(|g| GuestShown {
                keys: keys_of(&g.session),
                views: g.views,
            })
            .collect();
        put(&mut map, "guests", &guests);
        let parallel: Vec<ParallelShown> = self
            .parallel
            .iter()
            .map(|p| ParallelShown {
                keys: keys_of(&p.session),
                title: p.title.clone(),
                done: p.done,
                error: p.error.clone(),
                origin: p.origin.clone(),
                delivered: p.delivered,
                started: p.started,
                ended: p.ended,
                routine: match &p.after {
                    Some(After::Routine {
                        bot,
                        name,
                        workspace,
                    }) => Some((bot.clone(), name.clone(), workspace.clone())),
                    _ => None,
                },
                check_in: match &p.after {
                    Some(After::CheckIn(bot)) => Some(bot.clone()),
                    _ => None,
                },
                comment: match &p.after {
                    Some(After::Comment(call)) => Some(call.clone()),
                    _ => None,
                },
                asked_by: p.asked_by.clone(),
                queued: p.queued.clone(),
            })
            .collect();
        put(&mut map, "parallel", &parallel);
        let background: Vec<ConvShown> = self
            .background
            .iter()
            .map(|c| ConvShown {
                conversation: c.conversation.clone(),
                bot: c.bot.clone(),
                own_command: c.own_command,
                busy: c.busy,
                auto_mark: c.auto_mark,
                auto_kind: c.auto_kind,
                auto_tasks: c.auto_tasks.clone(),
                arranging: c.arranging.clone(),
                tracking: c.tracking.clone(),
            })
            .collect();
        put(&mut map, "background", &background);
        map
    }

    fn take(&mut self, mut fields: Map<String, Value>, cx: &mut Context<Self>) {
        let text_only = fields.keys().all(|k| TEXT_FIELDS.contains(&k.as_str()));
        macro_rules! take_plain {
            ($($f:ident),*) => {
                $(
                    if let Some(v) = ipc::field(&fields, stringify!($f)) {
                        self.$f = v;
                    }
                )*
            };
        }
        let listed_saves = self.listed_saves;
        plain_fields!(take_plain);
        if self.listed_saves != listed_saves {
            self.reread_listed(cx);
        }
        let mut apart = false;
        macro_rules! take_lists {
            ($($f:ident),*) => {
                $(
                    if let Some(v) = fields.remove(stringify!($f)) {
                        let part = v.is_object();
                        apart |= !ipc::take_list(&mut self.$f, v) && part;
                    }
                )*
            };
        }
        list_fields!(take_lists);
        if let Some(key) = self.remote.as_deref().filter(|_| apart) {
            ipc::ask_again(key, cx);
        }
        if let Some(shell) = ipc::field::<ShellShown>(&fields, "shell") {
            self.shell = shell.lines;
            self.shell_dropped = shell.dropped;
            self.shell_rev += 1;
        }
        if let Some(list) = ipc::field::<Vec<(Provider, String)>>(&fields, "coordinators") {
            self.coordinators = list.into_iter().collect();
        }
        if let Some(catalog) =
            ipc::field::<Option<(Provider, Vec<CatalogModel>)>>(&fields, "catalog")
        {
            self.catalog = catalog.map(|(p, list)| (p, Arc::new(list)));
        }
        if let Some(chatgpt) = ipc::field::<ChatGptShown>(&fields, "chatgpt") {
            self.chatgpt = match chatgpt {
                ChatGptShown::Idle => ChatGptSignIn::Idle,
                ChatGptShown::Waiting => ChatGptSignIn::Waiting(Default::default()),
                ChatGptShown::SigningOut => ChatGptSignIn::SigningOut,
            };
        }
        if let Some(grok) = ipc::field::<ChatGptShown>(&fields, "grok") {
            self.grok = match grok {
                ChatGptShown::Idle => ChatGptSignIn::Idle,
                ChatGptShown::Waiting => ChatGptSignIn::Waiting(Default::default()),
                ChatGptShown::SigningOut => ChatGptSignIn::SigningOut,
            };
        }
        if let Some(pending) = ipc::field::<Option<PendingShown>>(&fields, "pending") {
            self.pending = pending.map(|p| {
                let (answer, keep) = async_channel::bounded(1);
                Pending {
                    text: p.text,
                    shell: p.shell,
                    tool: p.tool,
                    answer,
                    from_parallel: p.from_parallel,
                    ask: None,
                    _keep: p.waited.then_some(keep),
                }
            });
        }
        if let Some(guests) = ipc::field::<Vec<GuestShown>>(&fields, "guests") {
            self.guests = guests
                .into_iter()
                .filter_map(|g| {
                    let (session, aliases) = Self::resolve(&g.keys, cx)?;
                    let watch = cx.observe(&session, |_, _, cx| cx.notify());
                    Some(Guest {
                        session,
                        views: g.views,
                        saved: (0, 0, String::new(), None),
                        aliases,
                        _watch: watch,
                    })
                })
                .collect();
            let answered: Vec<EntityId> = self
                .guests
                .iter()
                .flat_map(|g| std::iter::once(g.session.entity_id()).chain(g.aliases.clone()))
                .collect();
            self.asked_guests.retain(|id| !answered.contains(id));
        }
        if let Some(parallel) = ipc::field::<Vec<ParallelShown>>(&fields, "parallel") {
            self.parallel = parallel
                .into_iter()
                .filter_map(|p| {
                    let (session, _) = Self::resolve(&p.keys, cx)?;
                    let watch = cx.observe(&session, |_, _, cx| cx.notify());
                    let after = match (p.routine, p.check_in, p.comment) {
                        (Some((bot, name, workspace)), _, _) => Some(After::Routine {
                            bot,
                            name,
                            workspace,
                        }),
                        (None, Some(bot), _) => Some(After::CheckIn(bot)),
                        (None, None, Some(call)) => Some(After::Comment(call)),
                        (None, None, None) => None,
                    };
                    Some(Parallel {
                        session,
                        title: p.title,
                        done: p.done,
                        error: p.error,
                        origin: p.origin,
                        delivered: p.delivered,
                        started: p.started,
                        ended: p.ended,
                        after,
                        queued: p.queued,
                        branched: false,
                        asking: Vec::new(),
                        asking_watch: Vec::new(),
                        asked_by: p.asked_by,
                        _watch: watch,
                    })
                })
                .collect();
        }
        if let Some(background) = ipc::field::<Vec<ConvShown>>(&fields, "background") {
            self.background = background
                .into_iter()
                .map(|c| {
                    let mut conv = Conv::new(c.bot, self.turn_shell.clone());
                    conv.conversation = c.conversation;
                    conv.own_command = c.own_command;
                    conv.busy = c.busy;
                    conv.auto_mark = c.auto_mark;
                    conv.auto_kind = c.auto_kind;
                    conv.auto_tasks = c.auto_tasks;
                    conv.arranging = c.arranging;
                    conv.tracking = c.tracking;
                    conv
                })
                .collect();
        }
        if text_only {
            cx.emit(TextChanged);
        } else {
            cx.notify();
        }
    }

    fn lists(&self, only: Option<&HashSet<String>>, send: &mut ipc::Lists<'_>) {
        macro_rules! put_lists {
            ($($f:ident),*) => {
                $(
                    if only.is_none_or(|only| only.contains(stringify!($f))) {
                        send.put(stringify!($f), &self.$f);
                    }
                )*
            };
        }
        list_fields!(put_lists);
    }

    fn take_event(&mut self, event: Value, cx: &mut Context<Self>) {
        let Some(added) = event.get("shell") else {
            return;
        };
        match serde_json::from_value::<ShellAdded>(added.clone()) {
            Ok(added) => {
                if self.add_shell(added) {
                    cx.emit(TextChanged);
                }
            }
            Err(error) => eprintln!("別のウィンドウのシェルの出力を読めませんでした: {error}"),
        }
    }

    fn run(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        match cmd {
            Cmd::AddCustom => {
                self.add_custom(cx);
            }
            Cmd::Answer { decision } => self.answer(decision, cx),
            Cmd::AttachBytes { name, bytes } => self.attach_bytes(&name, bytes, cx),
            Cmd::AttachComment { id, name } => self.attach_comment(&id, name, cx),
            Cmd::AttachPaths { paths } => self.attach_paths(paths, cx),
            Cmd::AskToType { text } => self.ask_to_type(text, cx),
            Cmd::AttachTask { id, title } => self.attach_task(&id, title, cx),
            Cmd::AttachWorkspace { id, name } => self.attach_workspace(&id, name, cx),
            Cmd::CancelChatgpt => self.cancel_chatgpt(cx),
            Cmd::ChatAboutTask { id, title } => self.chat_about_task(&id, title, cx),
            Cmd::CheckGithub => {
                self.check_github(cx);
            }
            Cmd::Clear => self.clear(cx),
            Cmd::ClearShell => self.clear_shell(cx),
            Cmd::DeleteChat { id } => self.delete_chat(&id, cx),
            Cmd::DeleteKey => self.delete_key(cx),
            Cmd::DetachComment { id } => self.detach_comment(&id, cx),
            Cmd::DetachFile { id } => self.detach_file(id, cx),
            Cmd::DetachTask { id } => self.detach_task(&id, cx),
            Cmd::DetachWorkspace { id } => self.detach_workspace(&id, cx),
            Cmd::DismissParallel { ix } => self.dismiss_parallel(ix, cx),
            Cmd::DismissRun { id } => self.dismiss_run(&id, cx),
            Cmd::EditCustom {
                provider,
                name,
                url,
                shape,
            } => self.edit_custom(provider, &name, &url, shape, cx),
            Cmd::EditMessage { said, ix, text } => {
                self.edit_said(said, ix, &text, cx);
            }
            Cmd::FetchModels => self.fetch_models(cx),
            Cmd::FileGone { name } => self.file_gone(&name, cx),
            Cmd::Hold { id } => self.hold(id, cx),
            Cmd::OpenChat { id } => self.open_chat(&id, cx),
            Cmd::OpenCheckIn { chat } => self.open_check_in(&chat, cx),
            Cmd::OpenParallel { ix } => self.open_parallel(ix, cx),
            Cmd::ParallelToQueued { ix } => self.parallel_to_queued(ix, cx),
            Cmd::QueuedToParallel { id } => self.queued_to_parallel(id, cx),
            Cmd::ReadGithub => self.read_github(cx),
            Cmd::RefGone { kind, name } => self.ref_gone(kind, &name, cx),
            Cmd::RefreshKey => self.refresh_key(cx),
            Cmd::Release { id } => self.release(&id, cx),
            Cmd::RemoveCustom { provider } => self.remove_custom(provider, cx),
            Cmd::RetryArrange { id } => self.retry_arrange(&id, cx),
            Cmd::RetryRun { id } => self.retry_run(&id, cx),
            Cmd::RetryTrack { id } => self.retry_track(&id, cx),
            Cmd::RunRoutineNow { id } => {
                if let Err(error) = self.run_routine_now(&id, cx) {
                    self.error =
                        Some(say!("ルーティンを実行できませんでした: {error}", error).into());
                    cx.notify();
                }
            }
            Cmd::RunUserCommand { command } => {
                self.run_user_command(&command, cx);
            }
            Cmd::AskAgain => self.ask_again(cx),
            Cmd::SignIn { service } => self.sign_in(&service, cx),
            Cmd::SaveKey { key } => self.save_key(&key, cx),
            Cmd::SearchLocal => self.search_local(cx),
            Cmd::Send { text, place } => {
                self.send(&text, place, cx);
            }
            Cmd::SendAlone { text, place } => {
                self.send_alone(&text, place, cx);
            }
            Cmd::SendNow { text, place } => {
                self.send_now(&text, place, cx);
            }
            Cmd::SetArrange { on } => self.set_arrange(on, cx),
            Cmd::SetAutoRun { on } => self.set_auto_run(on, cx),
            Cmd::SetBot { id } => self.set_bot(&id, cx),
            Cmd::ChooseBotAgain { id } => self.choose_bot_again(&id, cx),
            Cmd::Carry { carried } => self.carry(carried, cx),
            Cmd::SetBotChoice { id, choice } => self.set_bot_choice(&id, choice, cx),
            Cmd::SetBrowserLinks { on } => self.set_browser_links(on, cx),
            Cmd::SetChatsShown { shown } => self.set_chats_shown(shown, cx),
            Cmd::SetCoordinator { model } => self.set_coordinator(model.as_deref(), cx),
            Cmd::SetEffort { effort } => self.set_effort(effort, cx),
            Cmd::SetAgentProfile { id } => self.set_agent_profile(id.as_deref(), cx),
            Cmd::SetModelParam { id, value } => self.set_model_param(&id, &value, cx),
            Cmd::SetLocalUrl { url } => self.set_local_url(&url, cx),
            Cmd::SetModel { model } => self.set_model(&model, cx),
            Cmd::SetOpen { open } => self.set_open(open, cx),
            Cmd::SetProvider { provider } => self.set_provider(provider, cx),
            Cmd::SetProviderModel { provider, model } => {
                self.set_provider_model(provider, &model, cx)
            }
            Cmd::SetRoutineChoice { id, choice } => self.set_routine_choice(&id, choice, cx),
            Cmd::SetTrack { on } => self.set_track(on, cx),
            Cmd::SetWatch { watch } => self.set_watch(watch, cx),
            Cmd::SetWidths { chat, shell } => self.set_widths(chat, shell, cx),
            Cmd::SignInChatgpt => self.sign_in_chatgpt(cx),
            Cmd::SignOutChatgpt => self.sign_out_chatgpt(cx),
            Cmd::SignInGrok => self.sign_in_grok(cx),
            Cmd::CancelGrok => self.cancel_grok(cx),
            Cmd::SignOutGrok => self.sign_out_grok(cx),
            Cmd::Stop => self.stop(cx),
            Cmd::SuggestIcon { workspace, name } => self.suggest_icon(workspace, name, cx),
            Cmd::ToggleReaction { ix, emoji } => self.toggle_reaction(ix, &emoji, cx),
            Cmd::UndoTrack { id } => self.undo_track(&id, cx),
            Cmd::Unqueue { id } => self.unqueue(id, cx),
            Cmd::WantChoiceModels { choice, again } => self.want_choice_models(&choice, again, cx),
            Cmd::WantModels => self.want_models(cx),
            Cmd::WantSavedModels => self.want_saved_models(cx),
            Cmd::WaitingBack { id } => self.waiting_back(id, cx),
            Cmd::WaitingNow { id } => self.waiting_now(id, cx),
            Cmd::WaitingToParallel { id } => self.waiting_to_parallel(id, cx),
            Cmd::SetError { error } => self.set_error(error, cx),
            Cmd::PutShell { place, of } => self.put_shell(place, of, cx),
            Cmd::LeaveShell { gone, dock_back } => self.leave_shell(gone, dock_back, cx),
            Cmd::SetChatWindow { window } => self.set_chat_window(window, cx),
            Cmd::SetThreads { window, show, open } => self.set_threads(window, show, open, cx),
            Cmd::SetThreadsWindow { window } => self.set_threads_window(window, cx),
            Cmd::SetThreadsShow { show } => self.set_threads_show(show, cx),
            Cmd::SetThreadsOpen { open } => self.set_threads_open(open, cx),
            Cmd::SetWindowBounds { slot, bounds } => {
                self.set_window_bounds(slot, bounds, cx);
            }
            Cmd::SetWindowPanes { panes } => self.set_window_panes(panes, cx),
            Cmd::SetResizing { on } => self.set_resizing(on, cx),
            Cmd::SetPlace { place, workspace } => self.set_place(place, workspace, cx),
            Cmd::BotGuest { bot, key } => {
                let session = self.bot_guest(&bot, cx);
                share_as(&session, key, cx);
            }
            Cmd::NewGuest { bot, key } => {
                let session = self.new_guest(&bot, cx);
                share_as(&session, key, cx);
            }
            Cmd::FittingGuest {
                provider,
                shell,
                whose,
                key,
            } => {
                let session = self.new_fitting(provider, shell, whose, cx);
                share_as(&session, key, cx);
            }
            Cmd::GuestChat { chat, key } => match self.guest_chat(&chat, cx) {
                Ok(session) => share_as(&session, key, cx),
                Err(error) => {
                    self.error = Some(error.into());
                    cx.notify();
                }
            },
            Cmd::ThreadGuest { of, bot, key } => match self.thread_guest(of, bot, cx) {
                Ok(session) => share_as(&session, key, cx),
                Err(error) => {
                    self.error = Some(error.into());
                    cx.notify();
                }
            },
            Cmd::ThreadSession { chat, key } => {
                if let Some(session) = self.thread_session(&chat, cx) {
                    share_as(&session, key, cx);
                }
            }
            Cmd::KeepForMove { key } => {
                if let Some(session) = ipc::owned::<Session>(&key, cx) {
                    self.keep_for_move(&session, cx);
                }
            }
            Cmd::ReleaseGuest { key } => {
                if let Some(session) = ipc::owned::<Session>(&key, cx) {
                    self.release_guest(&session, cx);
                }
            }
            Cmd::RefreshGuest { key } => {
                if let Some(session) = ipc::owned::<Session>(&key, cx) {
                    self.refresh_guest(&session, cx);
                }
            }
        }
    }
}

pub(crate) fn share(session: &Entity<Session>, key: String, cx: &mut App) {
    session.update(cx, |s, _| {
        if !s.share_keys.contains(&key) {
            s.share_keys.push(key.clone());
        }
    });
    ipc::share(key.clone(), session, cx);
    cx.subscribe(session, move |session, _: &TextChanged, cx| {
        ipc::mark_fields(&key, &GROWING_FIELDS, cx);
        ipc::mark_fields(&key, &["cli_doing", "job_title"], cx);
        send_new_shell(&session, cx);
    })
    .detach();
}

fn send_new_shell(session: &Entity<Session>, cx: &mut App) {
    let s = session.read(cx);
    let end = s.shell_dropped + s.shell.len();
    let from = s.shell_sent.get().clamp(s.shell_dropped, end);
    if from == end || ipc::child_count(cx) == 0 {
        s.shell_sent.set(end);
        return;
    }
    let mut lines = Vec::with_capacity(end - from);
    for line in &s.shell[from - s.shell_dropped..] {
        match serde_json::to_value(line) {
            Ok(value) => lines.push(value),
            Err(error) => {
                eprintln!("シェルの行を別のウィンドウに送れる形にできませんでした: {error}");
                return;
            }
        }
    }
    let added = ShellAdded {
        dropped: s.shell_dropped,
        from,
        lines,
    };
    s.shell_sent.set(end);
    let keys = s.share_keys.clone();
    match serde_json::to_value(added) {
        Ok(event) => {
            let event = serde_json::json!({ "shell": event });
            for key in keys {
                ipc::send_event(&key, event.clone(), cx);
            }
        }
        Err(error) => {
            eprintln!("シェルの出力を別のウィンドウに送れる形にできませんでした: {error}")
        }
    }
}

pub(crate) fn shows_shell_of(key: &str, cx: &App) -> bool {
    let shared = shared(cx).read(cx);
    let mut guests = shared.guests.iter().filter(|guest| guest.views > 0);
    guests.any(|guest| guest.session.read(cx).mirror_key() == Some(key))
}

pub(crate) fn forget_child_windows(session: &Entity<Session>, cx: &mut App) {
    let session = session.downgrade();
    ipc::on_child_gone(
        move |proc, cx| {
            let _ = session.update(cx, |s, cx| {
                if s.chat_window.is_some_and(|w| w.proc == proc) {
                    s.set_chat_window(None, cx);
                }
                if s.threads_window.is_some_and(|w| w.proc == proc) {
                    s.set_threads(None, None, None, cx);
                }
                s.drop_shells(
                    |place| match place {
                        ShellPlace::Window(window) => window.proc == proc,
                        ShellPlace::Pane(pane) => pane.proc == proc,
                        ShellPlace::Closed | ShellPlace::Docked => false,
                    },
                    cx,
                );
            });
        },
        cx,
    );
}

fn share_as(session: &Entity<Session>, key: String, cx: &mut App) {
    if !session.read(cx).share_keys.contains(&key) {
        share(session, key, cx);
    }
}

pub(crate) fn share_sub(session: &Entity<Session>, cx: &mut App) {
    let key = format!("{SUB}{}", session.entity_id().as_u64());
    share(session, key, cx);
}

pub fn init_mirror(config: AiConfig, cx: &mut App) {
    let db = crate::db::shared(cx);
    let session = cx.new(|cx| mirror_session(db.clone(), config.clone(), ROOT, cx));
    ipc::mirror(ROOT, &session, cx);
    cx.set_global(SharedSession(session));
    ipc::make_mirrors(
        SUB,
        move |key, cx| {
            let session = cx.new(|cx| mirror_session(db.clone(), config.clone(), key, cx));
            ipc::hold(key, &session, cx);
            true
        },
        cx,
    );
}

fn mirror_session(
    db: Entity<Db>,
    config: AiConfig,
    key: &str,
    cx: &mut Context<Session>,
) -> Session {
    let mut s = Session::create(db, config, true, cx);
    s.remote = Some(key.to_owned());
    s
}

fn new_mirror(cx: &mut App) -> (String, Entity<Session>) {
    let me = ipc::here(cx);
    let n = cx.default_global::<NextMirror>();
    n.0 += 1;
    let key = format!("{SUB}p{me}-{}", n.0);
    let made = ipc::held::<Session>(&key, cx).expect("写しの作り方は登録してある");
    (key, made)
}

#[derive(Default)]
struct NextMirror(u64);

impl Global for NextMirror {}

impl Session {
    pub(crate) fn mirror_guest(
        &mut self,
        existing: Option<Entity<Session>>,
        bot: Option<String>,
        cmd: impl FnOnce(String) -> Cmd,
        cx: &mut Context<Self>,
    ) -> Entity<Session> {
        let (key, session) = match existing {
            Some(session) => {
                let key = session
                    .read(cx)
                    .mirror_key()
                    .map(str::to_owned)
                    .unwrap_or_default();
                (key, session)
            }
            None => {
                let (key, session) = new_mirror(cx);
                session.update(cx, |m, _| m.bot = bot);
                (key, session)
            }
        };
        if !self.holds_guest(&session) {
            self.asked_guests.push(session.entity_id());
        }
        let cmd = cmd(key);
        self.ask_owner(cx, || cmd);
        session
    }
}

impl Session {
    pub fn set_error(&mut self, error: Option<SharedString>, cx: &mut Context<Self>) {
        if self.error == error {
            return;
        }
        if self.ask_owner(cx, || Cmd::SetError {
            error: error.clone(),
        }) {
            return;
        }
        self.error = error;
        cx.notify();
    }

    pub fn put_shell(&mut self, place: ShellPlace, of: Option<String>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::PutShell {
            place,
            of: of.clone(),
        }) {
            return;
        }
        let workers: Vec<Entity<Session>> = self
            .guests
            .iter()
            .map(|guest| guest.session.clone())
            .chain(self.parallel.iter().map(|p| p.session.clone()))
            .collect();
        let owner = of.and_then(|key| {
            workers
                .iter()
                .find(|worker| worker.read(cx).share_keys.contains(&key))
                .cloned()
        });
        let of = owner
            .as_ref()
            .and_then(|owner| owner.read(cx).share_keys.first().cloned());
        if matches!(place, ShellPlace::Window(_) | ShellPlace::Pane(_)) {
            self.shell_views.retain(|view| *view != place);
            self.shell_views.push(place);
            cx.notify();
        }
        let docked = match (place, &owner) {
            (ShellPlace::Docked, Some(owner)) => Some(owner.clone()),
            _ => None,
        };
        for worker in workers {
            let at = if docked.as_ref() == Some(&worker) {
                ShellPlace::Docked
            } else {
                ShellPlace::Closed
            };
            worker.update(cx, |w, cx| w.place_shell(at, cx));
        }
        let of = of.filter(|_| place != ShellPlace::Closed);
        if self.shell_of != of {
            self.shell_of = of;
            cx.notify();
        }
        self.place_shell(
            if docked.is_some() {
                ShellPlace::Closed
            } else {
                place
            },
            cx,
        );
    }

    pub(crate) fn shell_homes(&self) -> Vec<ShellPlace> {
        let current = Some(self.shell_place)
            .filter(|place| matches!(place, ShellPlace::Window(_) | ShellPlace::Pane(_)));
        let others = self.shell_views.iter().rev().copied();
        current
            .into_iter()
            .chain(others.filter(|view| Some(*view) != current))
            .collect()
    }

    pub(crate) fn leave_shell(
        &mut self,
        gone: ShellPlace,
        dock_back: bool,
        cx: &mut Context<Self>,
    ) {
        if self.ask_owner(cx, || Cmd::LeaveShell { gone, dock_back }) {
            return;
        }
        if dock_back && matches!(self.shell_place, ShellPlace::Window(_)) {
            self.shell_views.retain(|view| *view != gone);
            let of = self.shell_of.clone();
            self.put_shell(ShellPlace::Docked, of, cx);
            return;
        }
        self.drop_shells(|view| view == gone, cx);
    }

    fn drop_shells(&mut self, gone: impl Fn(ShellPlace) -> bool, cx: &mut Context<Self>) {
        self.shell_views.retain(|view| !gone(*view));
        cx.notify();
        if gone(self.shell_place) {
            let next = self.shell_views.last().copied();
            let of = self.shell_of.clone();
            self.put_shell(next.unwrap_or(ShellPlace::Closed), of, cx);
        }
    }

    fn place_shell(&mut self, place: ShellPlace, cx: &mut Context<Self>) {
        if self.shell_place != place {
            self.shell_place = place;
            cx.notify();
        }
    }

    pub fn set_chat_window(&mut self, window: Option<ipc::WinRef>, cx: &mut Context<Self>) {
        if self.chat_window == window {
            return;
        }
        if self.ask_owner(cx, || Cmd::SetChatWindow { window }) {
            return;
        }
        if self.chat_window != window {
            self.chat_window = window;
            cx.notify();
        }
    }

    pub fn set_threads(
        &mut self,
        window: Option<ipc::WinRef>,
        show: Option<String>,
        open: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.threads_window == window && self.threads_show == show && self.threads_open == open {
            return;
        }
        if self.ask_owner(cx, || Cmd::SetThreads {
            window,
            show: show.clone(),
            open: open.clone(),
        }) {
            return;
        }
        self.threads_window = window;
        self.threads_show = show;
        self.threads_open = open;
        cx.notify();
    }

    pub fn set_threads_window(&mut self, window: Option<ipc::WinRef>, cx: &mut Context<Self>) {
        if self.threads_window == window {
            return;
        }
        if self.ask_owner(cx, || Cmd::SetThreadsWindow { window }) {
            return;
        }
        self.threads_window = window;
        cx.notify();
    }

    pub fn set_threads_show(&mut self, show: Option<String>, cx: &mut Context<Self>) {
        if self.threads_show == show {
            return;
        }
        if self.ask_owner(cx, || Cmd::SetThreadsShow { show: show.clone() }) {
            return;
        }
        self.threads_show = show;
        cx.notify();
    }

    pub fn set_threads_open(&mut self, open: Option<String>, cx: &mut Context<Self>) {
        if self.threads_open == open {
            return;
        }
        if self.ask_owner(cx, || Cmd::SetThreadsOpen { open: open.clone() }) {
            return;
        }
        self.threads_open = open;
        cx.notify();
    }

    pub fn set_window_bounds(
        &mut self,
        slot: usize,
        bounds: Option<[f32; 4]>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.window_bounds.get(slot).is_none_or(|b| *b == bounds) {
            return false;
        }
        if self.ask_owner(cx, || Cmd::SetWindowBounds { slot, bounds }) {
            return true;
        }
        self.window_bounds[slot] = bounds;
        cx.notify();
        true
    }

    pub fn set_window_panes(&mut self, panes: Option<String>, cx: &mut Context<Self>) {
        if self.window_panes == panes {
            return;
        }
        if self.ask_owner(cx, || Cmd::SetWindowPanes {
            panes: panes.clone(),
        }) {
            return;
        }
        if self.window_panes != panes {
            self.window_panes = panes;
            cx.notify();
        }
    }

    pub fn set_resizing(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.resizing == on {
            return;
        }
        if self.ask_owner(cx, || Cmd::SetResizing { on }) {
            return;
        }
        if self.resizing != on {
            self.resizing = on;
            cx.notify();
        }
    }

    pub fn take_restore(&mut self, _cx: &mut Context<Self>) -> Option<(bool, bool)> {
        if self.is_mirror() {
            return None;
        }
        self.restore.take()
    }

    pub fn set_place(&mut self, place: String, workspace: Option<String>, cx: &mut Context<Self>) {
        if self.place == place && self.workspace == workspace {
            return;
        }
        if self.ask_owner(cx, || Cmd::SetPlace {
            place: place.clone(),
            workspace: workspace.clone(),
        }) {
            return;
        }
        self.place = place;
        self.workspace = workspace;
    }
}
