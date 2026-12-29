use std::collections::{BTreeSet, HashMap, HashSet};

use gpui_kit::*;
use malakt_core::notice::Failure;
use malakt_words::say;

use crate::db::{self, Db};

pub const KEY: &str = "faults";

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Card {
    pub key: String,
    pub text: String,
    #[serde(default)]
    pub failures: Vec<Failure>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    Join { seat: String },
    Use { seat: String },
    Leave { seat: String },
    Close,
}

pub struct Board {
    db: Entity<Db>,
    remote: bool,
    cards: Vec<Card>,
    parts: HashMap<String, BTreeSet<String>>,
    closed: HashMap<String, BTreeSet<String>>,
    seats: Vec<(String, Option<u64>)>,
    holder: Option<String>,
    unrecorded: Vec<Card>,
    _watch: Subscription,
}

impl crate::ipc::Shared for Board {
    type Cmd = Cmd;

    fn shown(
        &self,
        _only: Option<&HashSet<String>>,
        _cx: &App,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut fields = serde_json::Map::new();
        fields.insert("cards".into(), serde_json::json!(self.cards));
        fields.insert("holder".into(), serde_json::json!(self.holder));
        fields
    }

    fn take(&mut self, fields: serde_json::Map<String, serde_json::Value>, cx: &mut Context<Self>) {
        if let Some(cards) = crate::ipc::field::<Vec<Card>>(&fields, "cards") {
            self.cards = cards;
        }
        if let Some(holder) = crate::ipc::field::<Option<String>>(&fields, "holder") {
            self.holder = holder;
        }
        cx.notify();
    }

    fn run(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        let from = crate::ipc::caller(cx);
        self.apply(cmd, from, cx);
    }
}

struct Shared(Entity<Board>);

impl Global for Shared {}

pub fn shared(cx: &App) -> Entity<Board> {
    cx.global::<Shared>().0.clone()
}

pub fn init(cx: &mut App) {
    let db = db::shared(cx);
    let remote = crate::ipc::is_child(cx);
    let board = cx.new(|cx| Board {
        _watch: cx.observe(&db, |this: &mut Board, _, cx| this.record(cx)),
        db,
        remote,
        cards: Vec::new(),
        parts: HashMap::new(),
        closed: HashMap::new(),
        seats: Vec::new(),
        holder: None,
        unrecorded: Vec::new(),
    });
    cx.set_global(Shared(board.clone()));
    if remote {
        crate::ipc::hold(KEY, &board, cx);
        return;
    }
    crate::ipc::share(KEY, &board, cx);
    let weak = board.downgrade();
    crate::ipc::on_child_gone(
        move |child, cx| {
            weak.update(cx, |this, cx| {
                this.seats.retain(|(_, from)| *from != Some(child));
                this.seated(cx);
            })
            .ok();
        },
        cx,
    );
}

pub fn raise(key: &str, parts: Vec<String>, text: String, cx: &mut App) {
    raise_with(key, parts, text, Vec::new(), cx);
}

pub fn raise_with(
    key: &str,
    parts: Vec<String>,
    text: String,
    failures: Vec<Failure>,
    cx: &mut App,
) {
    shared(cx).update(cx, |board, cx| board.raise(key, parts, text, failures, cx));
}

pub fn recover(key: &str, cx: &mut App) {
    shared(cx).update(cx, |board, _| {
        board.closed.remove(key);
    });
}

pub fn remove(key: &str, cx: &mut App) {
    shared(cx).update(cx, |board, cx| {
        board.closed.remove(key);
        board.parts.remove(key);
        let before = board.cards.len();
        board.cards.retain(|card| card.key != key);
        if before != board.cards.len() {
            cx.notify();
        }
    });
}

impl Board {
    pub fn cards_of(&self, seat: &str) -> &[Card] {
        if self.holder.as_deref() == Some(seat) {
            &self.cards
        } else {
            &[]
        }
    }

    fn raise(
        &mut self,
        key: &str,
        parts: Vec<String>,
        text: String,
        failures: Vec<Failure>,
        cx: &mut Context<Self>,
    ) {
        let parts: BTreeSet<String> = parts.into_iter().collect();
        if self
            .closed
            .get(key)
            .is_some_and(|closed| parts.is_subset(closed))
        {
            return;
        }
        self.closed.remove(key);
        self.parts.insert(key.to_owned(), parts);
        let card = Card {
            key: key.to_owned(),
            text,
            failures,
        };
        match self.cards.iter_mut().find(|card| card.key == key) {
            Some(shown) if *shown == card => return,
            Some(shown) => shown.clone_from(&card),
            None => self.cards.push(card.clone()),
        }
        self.unrecorded.retain(|waiting| waiting.key != key);
        self.unrecorded.push(card);
        self.record(cx);
        cx.notify();
    }

    fn record(&mut self, cx: &mut Context<Self>) {
        if self.remote || self.unrecorded.is_empty() || !self.db.read(cx).unlocked {
            return;
        }
        let cards = std::mem::take(&mut self.unrecorded);
        let db = self.db.clone();
        cx.defer(move |cx| {
            db.update(cx, |db, cx| {
                let mut made = false;
                for card in &cards {
                    let put = match card.failures.is_empty() {
                        true => vec![db.store.put_fault_notice(&card.key, &card.text)],
                        false => (card.failures.iter())
                            .map(|f| db.store.put_failure_notice(&card.key, f))
                            .collect(),
                    };
                    for put in put {
                        match put {
                            Ok(changed) => made |= changed,
                            Err(error) => eprintln!(
                                "{}",
                                say!("エラーを通知の一覧に残せませんでした: {error}", error)
                            ),
                        }
                    }
                }
                if made {
                    cx.notify();
                }
            });
        });
    }

    fn join(&mut self, seat: String, from: Option<u64>, cx: &mut Context<Self>) {
        if self.seats.iter().all(|(known, _)| *known != seat) {
            self.seats.insert(0, (seat, from));
            self.seated(cx);
        }
    }

    fn used(&mut self, seat: String, from: Option<u64>, cx: &mut Context<Self>) {
        self.seats.retain(|(known, _)| *known != seat);
        self.seats.push((seat, from));
        self.seated(cx);
    }

    fn leave(&mut self, seat: &str, cx: &mut Context<Self>) {
        self.seats.retain(|(known, _)| known != seat);
        self.seated(cx);
    }

    fn seated(&mut self, cx: &mut Context<Self>) {
        let holder = self.seats.last().map(|(seat, _)| seat.clone());
        if self.holder != holder {
            self.holder = holder;
            cx.notify();
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        for card in self.cards.drain(..) {
            if let Some(parts) = self.parts.remove(&card.key) {
                self.closed.insert(card.key, parts);
            }
        }
        cx.notify();
    }

    pub fn send(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        if !self.remote {
            self.apply(cmd, None, cx);
            return;
        }
        if matches!(cmd, Cmd::Close) {
            self.cards.clear();
            cx.notify();
        }
        crate::ipc::call(KEY, &cmd, cx);
    }

    fn apply(&mut self, cmd: Cmd, from: Option<u64>, cx: &mut Context<Self>) {
        match cmd {
            Cmd::Join { seat } => self.join(seat, from, cx),
            Cmd::Use { seat } => self.used(seat, from, cx),
            Cmd::Leave { seat } => self.leave(&seat, cx),
            Cmd::Close => self.close(cx),
        }
    }
}
