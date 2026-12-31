use crate::route::{self, Moved, Route};
use malakt_words::say;

pub const STOPPED_NOTE: &str =
    "ユーザーが、この前の依頼の実行を途中で止めました（会話には「中止しました。」と出ています）。\
     その依頼の発言と、止めるまでに読んだ中身やツールの結果は、この会話に残っています。\
     「さっきの」「読めてた？」のように前の依頼を指す発言には、それを読んで答えてください。";

const RECENT_LINES: usize = 6;
const LINE_CHARS: usize = 300;
const TITLE_CHARS: usize = 40;
const UNREAD_CHARS: usize = 400;

fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

pub fn unread_note(text: &str) -> String {
    format!(
        "ユーザーが前に送った発言「{}」は、止めたので読んでいません。",
        clip(text, UNREAD_CHARS)
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said<P> {
    pub id: u64,
    pub text: String,
    pub body: P,
}

impl<P> Said<P> {
    pub fn title(&self) -> String {
        clip(self.text.lines().next().unwrap_or_default(), TITLE_CHARS)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bot {
    Idle,
    Thinking,
    AwaitingAgents,
    RunningOther,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    Routing,
    Queued,
    Parallel { done: bool },
    Unread,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shift {
    Kept,
    Start(u64),
    Back(u64),
    Aside(u64),
    Redirect(u64),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Sent<P> {
    Start(Said<P>),
    Routing(u64),
    Queued(u64),
    Moved(Shift),
    Stopped,
    Aside(Said<P>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line<'a> {
    User(&'a str),
    Bot(&'a str),
}

struct Routing<P> {
    said: Said<P>,
    chosen: Option<Moved>,
}

struct Parallel<P> {
    said: Said<P>,
    from: usize,
    done: bool,
}

pub struct Queue<P> {
    splits: bool,
    routes: bool,
    asides: bool,
    sent: u64,
    routing: Vec<Routing<P>>,
    queued: Vec<Said<P>>,
    parallel: Vec<Parallel<P>>,
    unread: Vec<Said<P>>,
    aside: Vec<Said<P>>,
    later: Vec<u64>,
    judging: Vec<u64>,
    stopped: bool,
}

impl<P> Queue<P> {
    pub fn new(splits: bool) -> Self {
        Self {
            splits,
            routes: true,
            asides: true,
            sent: 0,
            routing: Vec::new(),
            queued: Vec::new(),
            parallel: Vec::new(),
            unread: Vec::new(),
            aside: Vec::new(),
            later: Vec::new(),
            judging: Vec::new(),
            stopped: false,
        }
    }

    pub fn set_splits(&mut self, splits: bool) {
        self.splits = splits;
    }

    pub fn splits(&self) -> bool {
        self.splits
    }

    pub fn set_routes(&mut self, routes: bool) {
        self.routes = routes;
    }

    pub fn set_asides(&mut self, asides: bool) {
        self.asides = asides;
    }

    fn said(&mut self, text: &str, body: P) -> Said<P> {
        self.sent += 1;
        Said {
            id: self.sent,
            text: text.to_owned(),
            body,
        }
    }

    pub fn renumber(&mut self, said: Said<P>) -> Said<P> {
        self.said(&said.text, said.body)
    }

    pub fn send(&mut self, text: &str, body: P, has_files: bool, bot: Bot) -> Sent<P> {
        if bot == Bot::Idle {
            return Sent::Start(self.said(text, body));
        }
        if !has_files && route::is_stop(text) {
            self.stop(bot);
            return Sent::Stopped;
        }
        if self.asides && !has_files && route::asks_progress(text) {
            return Sent::Aside(self.said(text, body));
        }
        if !has_files {
            if let Some(shift) = route::reroute(text).and_then(|to| self.moves(to, None)) {
                return Sent::Moved(shift);
            }
        }
        let said = self.said(text, body);
        let id = said.id;
        if self.splits && self.routes && bot == Bot::Thinking {
            self.routing.push(Routing { said, chosen: None });
            Sent::Routing(id)
        } else {
            self.queued.push(said);
            Sent::Queued(id)
        }
    }

    pub fn question(&self, id: u64, recent: &[Line]) -> Option<String> {
        let own = self.routing.iter().find(|one| one.said.id == id)?;
        let recent: Vec<String> = recent[recent.len().saturating_sub(RECENT_LINES)..]
            .iter()
            .map(|line| match line {
                Line::User(text) => format!("ユーザー: {}", clip(text, LINE_CHARS)),
                Line::Bot(text) => format!("AI: {}", clip(text, LINE_CHARS)),
            })
            .collect();
        let line = |id: u64, state: &str, text: &str| {
            format!("[{id}] {state}: {}", clip(text, LINE_CHARS))
        };
        let routing = self.routing.iter().filter(|one| one.said.id != id);
        let waiting: Vec<String> = routing
            .map(|one| line(one.said.id, "振り分け中", &one.said.text))
            .chain(
                self.queued
                    .iter()
                    .map(|said| line(said.id, "今の会話の続き", &said.text)),
            )
            .chain(
                self.running()
                    .map(|said| line(said.id, "別の会話", &said.title())),
            )
            .collect();
        Some(route::question(&recent, &waiting, &own.said.text))
    }

    pub fn release(&mut self, id: u64) -> Shift {
        let Some(at) = self.routing.iter().position(|one| one.said.id == id) else {
            return Shift::Kept;
        };
        let Routing { said, chosen } = self.routing.remove(at);
        match chosen {
            Some(Moved::Parallel) => {
                let from = self.queued.len();
                return self.starts(said, from);
            }
            Some(Moved::Continue) => {}
            None => self.judging.push(said.id),
        }
        self.queued.push(said);
        Shift::Kept
    }

    pub fn is_routing(&self) -> bool {
        !self.routing.is_empty() || !self.judging.is_empty()
    }

    pub fn release_all(&mut self) {
        for Routing { said, chosen } in self.routing.drain(..) {
            if chosen.is_none() {
                self.judging.push(said.id);
            }
            self.queued.push(said);
        }
    }

    pub fn release_at_answer_end(&mut self) {
        let (apart, waiting) = std::mem::take(&mut self.routing)
            .into_iter()
            .partition(|one| one.chosen == Some(Moved::Parallel));
        self.routing = waiting;
        self.release_all();
        self.routing = apart;
    }

    pub fn routed(&mut self, id: u64, route: Result<Route, String>) -> (Shift, Option<String>) {
        let Some(at) = self.routing.iter().position(|one| one.said.id == id) else {
            return self.judged(id, route);
        };
        let Routing { said, chosen } = self.routing.remove(at);
        let route = match chosen {
            Some(Moved::Parallel) => Ok(Route::New),
            Some(Moved::Continue) => Ok(Route::Continue),
            None => route,
        };
        let at = self.queued.len();
        self.queued.push(said);
        self.apply(at, route)
    }

    fn judged(&mut self, id: u64, route: Result<Route, String>) -> (Shift, Option<String>) {
        let asked = self.judging.len();
        self.judging.retain(|one| *one != id);
        match self.queued.iter().position(|said| said.id == id) {
            Some(at) if self.judging.len() < asked => self.apply(at, route),
            _ => (Shift::Kept, None),
        }
    }

    fn apply(&mut self, at: usize, route: Result<Route, String>) -> (Shift, Option<String>) {
        let id = self.queued[at].id;
        match route {
            Ok(Route::New) => {
                let said = self.queued.remove(at);
                return (self.starts(said, at), None);
            }
            Ok(Route::Move(to, target)) => {
                let said = self.queued.remove(at);
                if let Some(shift) = self.moves(to, target) {
                    return (shift, None);
                }
                self.queued.insert(at, said);
            }
            Ok(Route::Continue) => {}
            Ok(Route::Status) => {
                let said = self.queued.remove(at);
                self.aside.push(said);
                return (Shift::Aside(id), None);
            }
            Ok(Route::Next) => self.later.push(id),
            Ok(Route::Redirect) => return (Shift::Redirect(id), None),
            Err(why) => {
                let why = say!("振り分けられなかったので、続きとして送ります: {why}", why);
                return (Shift::Kept, Some(why));
            }
        }
        (Shift::Kept, None)
    }

    pub fn take_aside(&mut self, id: u64) -> Option<Said<P>> {
        let at = self.aside.iter().position(|said| said.id == id)?;
        Some(self.aside.remove(at))
    }

    fn moves(&mut self, to: Moved, target: Option<u64>) -> Option<Shift> {
        if !self.splits {
            return None;
        }
        let ids: Vec<u64> = self
            .routing
            .iter()
            .map(|one| one.said.id)
            .chain(self.queued.iter().map(|said| said.id))
            .chain(self.running().map(|said| said.id))
            .collect();
        let id = target
            .filter(|id| ids.contains(id))
            .or_else(|| ids.iter().copied().max())?;
        if let Some(one) = self.routing.iter_mut().find(|one| one.said.id == id) {
            one.chosen = Some(to);
            return Some(Shift::Kept);
        }
        self.judging.retain(|one| *one != id);
        let shift = match to {
            Moved::Parallel => self.to_parallel(id),
            Moved::Continue => self.to_queued(id),
        };
        Some(shift.unwrap_or(Shift::Kept))
    }

    fn starts(&mut self, said: Said<P>, from: usize) -> Shift {
        let id = said.id;
        self.parallel.push(Parallel {
            said,
            from,
            done: false,
        });
        Shift::Start(id)
    }

    pub fn to_parallel(&mut self, id: u64) -> Option<Shift> {
        if !self.splits {
            return None;
        }
        let at = self.queued.iter().position(|said| said.id == id)?;
        self.judging.retain(|one| *one != id);
        let said = self.queued.remove(at);
        Some(self.starts(said, at))
    }

    pub fn to_queued(&mut self, id: u64) -> Option<Shift> {
        let running = |one: &Parallel<P>| one.said.id == id && !one.done;
        let at = self.parallel.iter().position(running)?;
        self.queued.push(self.parallel.remove(at).said);
        self.later.retain(|one| *one != id);
        Some(Shift::Back(id))
    }

    pub fn parallel_failed_to_start(&mut self, id: u64) {
        if let Some(at) = self.parallel.iter().position(|one| one.said.id == id) {
            let one = self.parallel.remove(at);
            self.queued
                .insert(one.from.min(self.queued.len()), one.said);
        }
    }

    pub fn parallel_done(&mut self, id: u64) {
        if let Some(one) = self.parallel.iter_mut().find(|one| one.said.id == id) {
            one.done = true;
        }
    }

    pub fn forget_parallel(&mut self, id: u64) {
        self.parallel.retain(|one| one.said.id != id);
    }

    pub fn running(&self) -> impl Iterator<Item = &Said<P>> {
        let running = self.parallel.iter().filter(|one| !one.done);
        running.map(|one| &one.said)
    }

    pub fn parallel(&self, id: u64) -> Option<&Said<P>> {
        let one = self.parallel.iter().find(|one| one.said.id == id)?;
        Some(&one.said)
    }

    pub fn first(&self) -> Option<&Said<P>> {
        self.queued.first()
    }

    pub fn next_steer(&self) -> Option<&Said<P>> {
        self.queued
            .iter()
            .find(|said| !self.later.contains(&said.id))
    }

    pub fn take_first(&mut self) -> Option<Said<P>> {
        (!self.queued.is_empty()).then(|| self.queued.remove(0))
    }

    pub fn cancel(&mut self, id: u64) -> Option<Said<P>> {
        let at = self.queued.iter().position(|said| said.id == id)?;
        Some(self.queued.remove(at))
    }

    pub fn edit(&mut self, id: u64, text: &str) -> bool {
        let said = self
            .routing
            .iter_mut()
            .map(|one| &mut one.said)
            .chain(&mut self.queued)
            .chain(&mut self.unread)
            .find(|said| said.id == id);
        said.map(|said| text.clone_into(&mut said.text)).is_some()
    }

    pub fn stop(&mut self, bot: Bot) {
        self.stopped |= matches!(bot, Bot::Thinking | Bot::AwaitingAgents);
        self.leave_unread();
    }

    pub fn leave_unread(&mut self) {
        self.unread.append(&mut self.queued);
    }

    pub fn put_unread(&mut self, said: Said<P>) {
        self.unread.push(said);
    }

    pub fn interrupt_with(&mut self, id: u64) -> Option<Said<P>> {
        self.cancel(id)
    }

    pub fn interrupt_with_new(&mut self, text: &str, body: P) -> Said<P> {
        self.said(text, body)
    }

    pub fn take_notes(&mut self) -> Vec<String> {
        let stopped = std::mem::take(&mut self.stopped).then(|| STOPPED_NOTE.to_owned());
        self.unread.sort_by_key(|said| said.id);
        let unread = self.unread.drain(..).map(|said| unread_note(&said.text));
        stopped.into_iter().chain(unread).collect()
    }

    pub fn unsent(&self) -> Vec<&Said<P>> {
        let mut all: Vec<&Said<P>> = self
            .unread
            .iter()
            .chain(self.routing.iter().map(|one| &one.said))
            .chain(&self.queued)
            .collect();
        all.sort_by_key(|said| said.id);
        all
    }

    pub fn restore_unread(&mut self, text: &str, body: P) -> u64 {
        let said = self.said(text, body);
        let id = said.id;
        self.unread.push(said);
        id
    }

    pub fn forget_unread(&mut self, id: u64) {
        self.unread.retain(|said| said.id != id);
    }

    pub fn wait_of(&self, id: u64) -> Option<Wait> {
        if self.unread.iter().any(|said| said.id == id) {
            return Some(Wait::Unread);
        }
        if self.routing.iter().any(|one| one.said.id == id) {
            return Some(Wait::Routing);
        }
        if self.queued.iter().any(|said| said.id == id) {
            return Some(Wait::Queued);
        }
        let one = self.parallel.iter().find(|one| one.said.id == id)?;
        Some(Wait::Parallel { done: one.done })
    }

    pub fn waiting(&self) -> impl Iterator<Item = (&Said<P>, Wait)> {
        let routing = self.routing.iter().map(|one| (&one.said, Wait::Routing));
        let queued = self.queued.iter().map(|said| (said, Wait::Queued));
        let parallel = self.parallel.iter();
        let parallel = parallel.map(|one| (&one.said, Wait::Parallel { done: one.done }));
        let unread = self.unread.iter().map(|said| (said, Wait::Unread));
        routing.chain(queued).chain(parallel).chain(unread)
    }

    pub fn waits(&self) -> usize {
        self.routing.len() + self.queued.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue() -> Queue<&'static str> {
        Queue::new(true)
    }

    fn think(queue: &mut Queue<&'static str>, text: &str) -> u64 {
        match queue.send(text, "q7xk2mvp", false, Bot::Thinking) {
            Sent::Routing(id) => id,
            other => panic!("{other:?}"),
        }
    }

    fn follow(queue: &mut Queue<&'static str>, text: &str) -> u64 {
        let id = think(queue, text);
        assert_eq!(queue.routed(id, Ok(Route::Continue)), (Shift::Kept, None));
        id
    }

    fn apart(queue: &mut Queue<&'static str>, text: &str) -> u64 {
        let id = think(queue, text);
        assert_eq!(queue.routed(id, Ok(Route::New)), (Shift::Start(id), None));
        id
    }

    fn texts(queue: &mut Queue<&'static str>) -> Vec<String> {
        std::iter::from_fn(|| queue.take_first())
            .map(|said| said.text)
            .collect()
    }

    #[test]
    fn a_message_to_an_idle_bot_starts_at_once() {
        let mut queue = queue();
        let sent = queue.send("吾輩は猫である", "q7xk2mvp", true, Bot::Idle);
        let Sent::Start(said) = sent else {
            panic!("{sent:?}");
        };
        assert_eq!(
            (said.text.as_str(), said.body),
            ("吾輩は猫である", "q7xk2mvp")
        );
        assert_eq!((queue.waits(), queue.wait_of(said.id)), (0, None));
    }

    #[test]
    fn follow_ups_are_routed_and_read_in_order() {
        let mut queue = queue();
        let first = think(&mut queue, "名前はまだ無い");
        assert_eq!(queue.wait_of(first), Some(Wait::Routing));
        assert_eq!(queue.waits(), 1);
        queue.routed(first, Ok(Route::Continue));
        assert_eq!(queue.wait_of(first), Some(Wait::Queued));
        let second = follow(&mut queue, "どこで生れたか");
        assert_eq!(queue.waits(), 2);
        assert_eq!(queue.first().unwrap().id, first);
        assert_eq!(queue.take_first().unwrap().body, "q7xk2mvp");
        assert_eq!(queue.wait_of(first), None);
        assert_eq!(queue.take_first().unwrap().id, second);
        assert!(queue.first().is_none() && queue.take_first().is_none());
    }

    #[test]
    fn a_message_still_being_routed_does_not_hold_the_ones_already_routed() {
        let mut queue = queue();
        let slow = think(&mut queue, "名前はまだ無い");
        follow(&mut queue, "どこで生れたか");
        assert_eq!(texts(&mut queue), ["どこで生れたか"]);
        queue.routed(slow, Ok(Route::Continue));
        assert_eq!(texts(&mut queue), ["名前はまだ無い"]);
    }

    #[test]
    fn a_new_request_runs_in_parallel_until_it_ends() {
        let mut queue = queue();
        let id = apart(&mut queue, "吾輩は猫である\n名前はまだ無い");
        assert_eq!(queue.wait_of(id), Some(Wait::Parallel { done: false }));
        assert_eq!(queue.waits(), 0);
        assert_eq!(queue.parallel(id).unwrap().title(), "吾輩は猫である");
        assert_eq!(queue.running().count(), 1);
        queue.parallel_done(id);
        assert_eq!(queue.wait_of(id), Some(Wait::Parallel { done: true }));
        assert_eq!(queue.running().count(), 0);
        assert_eq!(queue.to_queued(id), None);
        queue.forget_parallel(id);
        assert_eq!(queue.wait_of(id), None);
    }

    #[test]
    fn every_request_starts_without_a_limit() {
        let mut queue = queue();
        for _ in 0..40 {
            apart(&mut queue, "吾輩は猫である");
        }
        assert_eq!(queue.running().count(), 40);
    }

    #[test]
    fn a_waiting_message_switches_between_follow_up_and_parallel() {
        let mut queue = queue();
        let first = follow(&mut queue, "名前はまだ無い");
        follow(&mut queue, "どこで生れたか");
        assert_eq!(queue.to_parallel(first), Some(Shift::Start(first)));
        assert_eq!(queue.to_queued(first), Some(Shift::Back(first)));
        assert_eq!(queue.wait_of(first), Some(Wait::Queued));
        assert_eq!(texts(&mut queue), ["どこで生れたか", "名前はまだ無い"]);
    }

    #[test]
    fn an_arrow_message_moves_the_newest_waiting_message_only() {
        let mut queue = queue();
        let first = follow(&mut queue, "名前はまだ無い");
        let second = apart(&mut queue, "どこで生れたか");
        queue.parallel_done(second);
        let arrow = |queue: &mut Queue<&'static str>, text: &str| {
            queue.send(text, "y9fz3wqd", false, Bot::Thinking)
        };
        assert_eq!(arrow(&mut queue, "↑続きで"), Sent::Moved(Shift::Kept));
        let third = follow(&mut queue, "吾輩はここで始めて");
        assert_eq!(
            arrow(&mut queue, "↑別スレッドで"),
            Sent::Moved(Shift::Start(third))
        );
        assert_eq!(queue.wait_of(first), Some(Wait::Queued));
        assert_eq!(
            arrow(&mut queue, "↑続きで"),
            Sent::Moved(Shift::Back(third))
        );
        assert_eq!(texts(&mut queue), ["名前はまだ無い", "吾輩はここで始めて"]);
    }

    #[test]
    fn an_arrow_message_with_nothing_waiting_or_with_a_file_is_a_message() {
        let mut queue = queue();
        let alone = think(&mut queue, "↑別スレッドで");
        queue.routed(alone, Ok(Route::Continue));
        let sent = queue.send("↑別スレッドで", "y9fz3wqd", true, Bot::Thinking);
        assert!(matches!(sent, Sent::Routing(_)));
        assert_eq!(queue.wait_of(alone), Some(Wait::Queued));
    }

    #[test]
    fn an_arrow_message_decides_for_the_message_being_routed() {
        let mut queue = queue();
        let id = think(&mut queue, "名前はまだ無い");
        let sent = queue.send("↑別スレッドで", "y9fz3wqd", false, Bot::Thinking);
        assert_eq!(sent, Sent::Moved(Shift::Kept));
        assert_eq!(queue.wait_of(id), Some(Wait::Routing));
        assert_eq!(
            queue.routed(id, Ok(Route::Continue)),
            (Shift::Start(id), None)
        );
        let id = think(&mut queue, "どこで生れたか");
        queue.send("↑続きで", "y9fz3wqd", false, Bot::Thinking);
        assert_eq!(queue.routed(id, Ok(Route::New)), (Shift::Kept, None));
        assert_eq!(queue.wait_of(id), Some(Wait::Queued));
    }

    #[test]
    fn the_router_moves_the_numbered_waiting_message() {
        let mut queue = queue();
        let first = follow(&mut queue, "名前はまだ無い");
        follow(&mut queue, "どこで生れたか");
        let own = think(&mut queue, "薄暗いじめじめした所");
        let route = Route::read(&format!("MOVE_NEW {first}"));
        assert_eq!(queue.routed(own, Ok(route)), (Shift::Start(first), None));
        assert_eq!(queue.wait_of(own), None);
        assert_eq!(texts(&mut queue), ["どこで生れたか"]);
    }

    #[test]
    fn the_router_moves_the_newest_message_and_keeps_its_own_when_none_waits() {
        let mut queue = queue();
        let first = think(&mut queue, "名前はまだ無い");
        let route = Route::Move(Moved::Parallel, None);
        assert_eq!(queue.routed(first, Ok(route)), (Shift::Kept, None));
        assert_eq!(queue.wait_of(first), Some(Wait::Queued));
        let own = think(&mut queue, "どこで生れたか");
        assert_eq!(queue.routed(own, Ok(route)), (Shift::Start(first), None));
        assert_eq!(queue.waits(), 0);
    }

    #[test]
    fn the_router_reads_the_talk_and_every_waiting_message() {
        let mut queue = queue();
        let queued = follow(&mut queue, "名前はまだ無い");
        let parallel = apart(&mut queue, "どこで生れたか");
        let routing = think(&mut queue, "薄暗いじめじめした所");
        let own = think(&mut queue, "吾輩はここで始めて");
        let long = "猫".repeat(301);
        let recent = [
            Line::User("m2c7yd"),
            Line::User("a1"),
            Line::Bot("b2"),
            Line::User("c3"),
            Line::Bot("d4"),
            Line::User("e5"),
            Line::Bot(&long),
        ];
        let asked = queue.question(own, &recent).unwrap();
        assert_eq!(
            asked,
            format!(
                "今の会話:\nユーザー: a1\nAI: b2\nユーザー: c3\nAI: d4\nユーザー: e5\nAI: {}…\n\n\
                 待っている発言:\n[{routing}] 振り分け中: 薄暗いじめじめした所\n\
                 [{queued}] 今の会話の続き: 名前はまだ無い\n\
                 [{parallel}] 別の会話: どこで生れたか\n\n\
                 次のメッセージ:\n吾輩はここで始めて",
                "猫".repeat(300)
            )
        );
    }

    #[test]
    fn a_bot_that_cannot_split_only_takes_follow_ups() {
        let mut queue = queue();
        queue.set_splits(false);
        for text in ["名前はまだ無い", "↑別スレッドで"] {
            let sent = queue.send(text, "q7xk2mvp", false, Bot::Thinking);
            assert!(matches!(sent, Sent::Queued(_)));
        }
        let first = queue.first().unwrap().id;
        assert_eq!(queue.to_parallel(first), None);
        assert_eq!(texts(&mut queue), ["名前はまだ無い", "↑別スレッドで"]);
    }

    #[test]
    fn a_bot_that_does_not_route_waits_and_splits_by_hand() {
        let mut queue = queue();
        queue.set_routes(false);
        let sent = queue.send("名前はまだ無い", "q7xk2mvp", false, Bot::Thinking);
        assert_eq!(sent, Sent::Queued(1));
        assert_eq!(queue.to_parallel(1), Some(Shift::Start(1)));
    }

    #[test]
    fn messages_wait_without_routing_while_agents_or_another_run_go() {
        for bot in [Bot::AwaitingAgents, Bot::RunningOther] {
            let mut queue = queue();
            let sent = queue.send("名前はまだ無い", "q7xk2mvp", false, bot);
            assert_eq!(sent, Sent::Queued(1));
            let sent = queue.send("↑別スレッドで", "q7xk2mvp", false, bot);
            assert_eq!(sent, Sent::Moved(Shift::Start(1)));
        }
    }

    #[test]
    fn a_waiting_message_can_be_edited_or_cancelled() {
        let mut queue = queue();
        let first = follow(&mut queue, "名前はまだ無い");
        let second = follow(&mut queue, "どこで生れたか");
        let third = think(&mut queue, "薄暗いじめじめした所");
        let parallel = apart(&mut queue, "吾輩は猫である");
        assert!(queue.edit(first, "吾輩はここで始めて"));
        assert!(queue.edit(third, "ニャーニャー泣いて"));
        assert!(!queue.edit(parallel, "記憶している"));
        assert_eq!(queue.cancel(second).unwrap().text, "どこで生れたか");
        assert_eq!(queue.cancel(parallel), None);
        queue.routed(third, Ok(Route::Continue));
        assert_eq!(
            texts(&mut queue),
            ["吾輩はここで始めて", "ニャーニャー泣いて"]
        );
    }

    #[test]
    fn a_stop_message_stops_and_the_bot_is_told_once_what_it_did_not_read() {
        let mut queue = queue();
        let first = follow(&mut queue, "名前はまだ無い");
        let parallel = apart(&mut queue, "どこで生れたか");
        let sent = queue.send("ストップ！", "q7xk2mvp", false, Bot::Thinking);
        assert_eq!(sent, Sent::Stopped);
        assert_eq!(queue.wait_of(first), Some(Wait::Unread));
        assert_eq!(
            queue.wait_of(parallel),
            Some(Wait::Parallel { done: false })
        );
        assert!(queue.first().is_none());
        assert_eq!(
            queue.take_notes(),
            [
                STOPPED_NOTE,
                "ユーザーが前に送った発言「名前はまだ無い」は、止めたので読んでいません。"
            ]
        );
        assert_eq!(queue.wait_of(first), None);
        assert!(queue.take_notes().is_empty());
    }

    #[test]
    fn only_a_stopped_answer_is_told_as_stopped() {
        for (bot, told) in [
            (Bot::Idle, false),
            (Bot::Thinking, true),
            (Bot::AwaitingAgents, true),
            (Bot::RunningOther, false),
        ] {
            let mut queue = queue();
            queue.stop(bot);
            assert_eq!(queue.take_notes() == [STOPPED_NOTE], told, "{bot:?}");
        }
    }

    #[test]
    fn a_message_routed_after_the_stop_is_sent_next() {
        let mut queue = queue();
        let id = think(&mut queue, "名前はまだ無い");
        queue.stop(Bot::Thinking);
        assert_eq!(queue.wait_of(id), Some(Wait::Routing));
        queue.routed(id, Ok(Route::Continue));
        assert_eq!(queue.take_first().unwrap().id, id);
    }

    #[test]
    fn sending_now_goes_first_and_keeps_the_others_waiting() {
        let mut queue = queue();
        let first = follow(&mut queue, "名前はまだ無い");
        let second = follow(&mut queue, "どこで生れたか");
        assert_eq!(queue.interrupt_with(second).unwrap().id, second);
        assert_eq!(queue.wait_of(first), Some(Wait::Queued));
        assert!(queue.take_notes().is_empty());
        let new = queue.interrupt_with_new("吾輩は猫である", "y9fz3wqd");
        assert_eq!(
            (new.text.as_str(), new.body),
            ("吾輩は猫である", "y9fz3wqd")
        );
        assert_eq!(queue.wait_of(first), Some(Wait::Queued));
        assert!(queue.take_notes().is_empty());
        queue.leave_unread();
        assert_eq!(queue.wait_of(first), Some(Wait::Unread));
        let id = new.id;
        queue.put_unread(new);
        assert_eq!(queue.wait_of(id), Some(Wait::Unread));
    }

    #[test]
    fn unsent_messages_come_back_unread_when_the_chat_is_opened_again() {
        let mut queue = queue();
        follow(&mut queue, "名前はまだ無い");
        queue.stop(Bot::Thinking);
        think(&mut queue, "どこで生れたか");
        follow(&mut queue, "薄暗いじめじめした所");
        apart(&mut queue, "吾輩は猫である");
        let mut opened = Queue::new(true);
        for said in queue.unsent() {
            let id = opened.restore_unread(&said.text, said.body);
            assert_eq!(opened.wait_of(id), Some(Wait::Unread));
        }
        assert!(opened.first().is_none());
        assert_eq!(
            opened.take_notes(),
            ["名前はまだ無い", "どこで生れたか", "薄暗いじめじめした所"].map(unread_note)
        );
    }

    #[test]
    fn a_message_for_after_the_work_is_not_read_in_the_middle_of_it() {
        let mut queue = queue();
        let next = think(&mut queue, "名前はまだ無い");
        assert_eq!(queue.routed(next, Ok(Route::Next)), (Shift::Kept, None));
        assert_eq!(queue.wait_of(next), Some(Wait::Queued));
        assert!(queue.next_steer().is_none());
        let now = follow(&mut queue, "どこで生れたか");
        assert_eq!(queue.next_steer().map(|said| said.id), Some(now));
        assert_eq!(texts(&mut queue), ["名前はまだ無い", "どこで生れたか"]);
    }

    #[test]
    fn a_message_moved_back_to_the_work_is_read_in_the_middle_of_it() {
        let mut queue = queue();
        let next = think(&mut queue, "名前はまだ無い");
        assert_eq!(queue.routed(next, Ok(Route::Next)), (Shift::Kept, None));
        assert!(queue.to_parallel(next).is_some());
        assert_eq!(queue.to_queued(next), Some(Shift::Back(next)));
        assert_eq!(queue.next_steer().map(|said| said.id), Some(next));
    }

    #[test]
    fn a_change_of_direction_asks_to_interrupt_the_work() {
        let mut queue = queue();
        let id = think(&mut queue, "名前はまだ無い");
        let routed = queue.routed(id, Ok(Route::Redirect));
        assert_eq!(routed, (Shift::Redirect(id), None));
        assert_eq!(queue.wait_of(id), Some(Wait::Queued));
    }

    #[test]
    fn a_question_about_progress_is_answered_aside_without_waiting() {
        let mut queue = queue();
        let sent = queue.send("今どんな感じ？", "q7xk2mvp", false, Bot::Thinking);
        assert!(matches!(sent, Sent::Aside(_)), "{sent:?}");
        assert_eq!(queue.waits(), 0);
        let id = think(&mut queue, "名前はまだ無い");
        assert_eq!(
            queue.routed(id, Ok(Route::Status)),
            (Shift::Aside(id), None)
        );
        assert_eq!(queue.take_aside(id).map(|said| said.id), Some(id));
        assert_eq!(queue.waits(), 0);
    }

    #[test]
    fn a_released_message_waits_as_a_follow_up_until_its_judgement_moves_it() {
        let mut queue = queue();
        let id = think(&mut queue, "名前はまだ無い");
        assert_eq!(queue.release(id), Shift::Kept);
        assert_eq!(queue.wait_of(id), Some(Wait::Queued));
        assert_eq!(queue.routed(id, Ok(Route::New)), (Shift::Start(id), None));
        let id = think(&mut queue, "どこで生れたか");
        queue.release_all();
        assert_eq!(
            queue.routed(id, Ok(Route::Redirect)),
            (Shift::Redirect(id), None)
        );
    }

    #[test]
    fn a_message_asked_to_run_apart_stays_apart_when_the_answer_ends() {
        let mut queue = queue();
        let id = think(&mut queue, "名前はまだ無い");
        assert_eq!(queue.moves(Moved::Parallel, Some(id)), Some(Shift::Kept));
        queue.release_at_answer_end();
        assert_eq!(
            queue.routed(id, Ok(Route::Continue)),
            (Shift::Start(id), None)
        );
    }

    #[test]
    fn a_destination_chosen_after_the_release_wins_over_the_late_judgement() {
        let mut queue = queue();
        let id = think(&mut queue, "名前はまだ無い");
        queue.release(id);
        queue.moves(Moved::Continue, Some(id));
        assert_eq!(queue.routed(id, Ok(Route::New)), (Shift::Kept, None));
        assert_eq!(queue.wait_of(id), Some(Wait::Queued));
    }

    #[test]
    fn a_judgement_that_comes_after_the_message_was_read_changes_nothing() {
        let mut queue = queue();
        let id = think(&mut queue, "名前はまだ無い");
        queue.release(id);
        assert!(queue.take_first().is_some());
        assert_eq!(queue.routed(id, Ok(Route::New)), (Shift::Kept, None));
        assert_eq!(queue.wait_of(id), None);
    }
}
