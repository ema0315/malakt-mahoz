use crate::actor::Actor;
use crate::bots::AiBot;
use crate::mention::handle;
use crate::model::{Comment, Id, Person};
use crate::store::Store;

const HONORIFICS: [&str; 6] = ["さん", "くん", "君", "ちゃん", "さま", "様"];

pub const NOT_FOR_ME: &str = "NONE";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    Named,
    After,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub bot: Id,
    pub reach: Reach,
    pub thread: Option<Id>,
}

pub fn called_by(store: &Store, comment: &Comment) -> crate::Result<Vec<Call>> {
    Ok(calls(
        comment,
        &store.comments(&comment.task_id)?,
        &store.ai_bots()?,
        &store.people()?,
    ))
}

pub fn not_for_me(reply: &str) -> bool {
    reply
        .trim()
        .trim_matches(|c: char| c.is_ascii_punctuation() || "。．".contains(c))
        .eq_ignore_ascii_case(NOT_FOR_ME)
}

fn calls(comment: &Comment, comments: &[Comment], bots: &[AiBot], people: &[Person]) -> Vec<Call> {
    if comment.actor != Actor::Me {
        return Vec::new();
    }
    let thread = comment.reply_to.clone();
    let named = named(&comment.body, bots, people);
    if !named.is_empty() {
        return named
            .into_iter()
            .map(|bot| Call {
                bot,
                reach: Reach::Named,
                thread: thread.clone(),
            })
            .collect();
    }
    if !comment.mentions.is_empty() {
        return Vec::new();
    }
    let known = |c: &&Comment| {
        c.actor
            .bot_id()
            .filter(|id| bots.iter().any(|b| b.id == *id))
            .map(str::to_owned)
    };
    let before = |c: &&Comment| {
        c.id != comment.id && (c.created_at, &c.id) < (comment.created_at, &comment.id)
    };
    match comment.reply_to.as_deref() {
        Some(root) => latest(
            comments
                .iter()
                .filter(|c| c.id == root || c.reply_to.as_deref() == Some(root))
                .filter(before)
                .filter(|c| known(c).is_some()),
        )
        .and_then(|c| known(&c))
        .map(|bot| Call {
            bot,
            reach: Reach::Named,
            thread,
        })
        .into_iter()
        .collect(),
        None => latest(
            comments
                .iter()
                .filter(|c| c.reply_to.is_none())
                .filter(before),
        )
        .and_then(|c| known(&c))
        .map(|bot| Call {
            bot,
            reach: Reach::After,
            thread: None,
        })
        .into_iter()
        .collect(),
    }
}

fn latest<'a>(list: impl Iterator<Item = &'a Comment>) -> Option<&'a Comment> {
    list.max_by_key(|c| (c.created_at, &c.id))
}

pub fn named(body: &str, bots: &[AiBot], people: &[Person]) -> Vec<Id> {
    let mut names: Vec<(String, &str, Option<&Id>)> = bots
        .iter()
        .map(|b| (handle(&b.name), b.name.as_str(), Some(&b.id)))
        .chain(
            people
                .iter()
                .map(|p| (handle(&p.name), p.name.as_str(), None)),
        )
        .filter(|(h, _, _)| !h.is_empty())
        .collect();
    names.sort_by(|a, b| {
        b.0.chars()
            .count()
            .cmp(&a.0.chars().count())
            .then_with(|| a.0.cmp(&b.0))
    });
    let mut found: Vec<Id> = Vec::new();
    let opening = body.trim_start();
    let mut calls: Vec<(usize, Option<&Id>)> = names
        .iter()
        .flat_map(|(h, name, id)| {
            [(h.as_str(), *id), (*name, *id)]
                .into_iter()
                .filter(|(n, _)| called(opening, n))
                .map(|(n, id)| (n.chars().count(), id))
        })
        .collect();
    calls.sort_by_key(|c| std::cmp::Reverse(c.0));
    if let Some((_, Some(id))) = calls.first() {
        found.push((*id).clone());
    }
    for (at, _) in body.match_indices('@') {
        let rest = &body[at + 1..];
        let hit = names
            .iter()
            .find(|(h, _, _)| starts_with_name(rest, h).is_some_and(|after| ends_name(h, after)));
        if let Some((_, _, Some(id))) = hit {
            if !found.contains(id) {
                found.push((*id).clone());
            }
        }
    }
    found
}

fn ends_name(name: &str, after: &str) -> bool {
    let ascii = name
        .chars()
        .next_back()
        .is_some_and(|c| c.is_ascii_alphanumeric());
    !(ascii
        && after
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric()))
}

fn starts_with_name<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    if name.is_empty() {
        return None;
    }
    let mut rest = text.char_indices();
    for want in name.chars() {
        let (_, got) = rest.next()?;
        if !got.to_lowercase().eq(want.to_lowercase()) {
            return None;
        }
    }
    let at = rest.next().map_or(text.len(), |(at, _)| at);
    Some(&text[at..])
}

fn called(text: &str, name: &str) -> bool {
    let Some(rest) = starts_with_name(text, name) else {
        return false;
    };
    let rest = HONORIFICS
        .iter()
        .find_map(|h| rest.strip_prefix(h))
        .unwrap_or(rest);
    match rest.chars().next() {
        None => true,
        Some(c) => c.is_whitespace() || "、，,。.:：!！?？".contains(c),
    }
}

#[cfg(test)]
mod tests {
    use super::{called, calls, named, Call, Reach};
    use crate::actor::Actor;
    use crate::bots::AiBot;
    use crate::model::{Comment, Person};

    fn comment(id: &str, at: i64, body: &str, actor: Actor, reply_to: Option<&str>) -> Comment {
        Comment {
            id: id.into(),
            task_id: "t".into(),
            author_id: None,
            body: body.into(),
            pinned: false,
            created_at: at,
            updated_at: at,
            status: None,
            review: reply_to.is_none() && id.starts_with('r'),
            anchor: None,
            reply_to: reply_to.map(str::to_owned),
            resolved_at: None,
            mentions: Vec::new(),
            actor,
            agent_run: None,
        }
    }

    fn calls_(c: &Comment, list: &[Comment], bots: &[AiBot]) -> Vec<Call> {
        calls(c, list, bots, &[person("p", "q7xk2mvpn3vy")])
    }

    fn person(id: &str, name: &str) -> Person {
        Person {
            id: id.into(),
            name: name.into(),
            is_self: false,
            note: String::new(),
            created_at: 0,
            updated_at: 0,
            workspace_ids: Vec::new(),
        }
    }

    fn by(bot: &str) -> Actor {
        Actor::ai("q7xk2mvp", None).by_bot(bot, bot)
    }

    #[test]
    fn calls_the_bot_it_answers() {
        let bots = [bot("a", "q7xk2mvp"), bot("b", "Epjomkef")];
        let call = |bot: &str, reach, thread: Option<&str>| Call {
            bot: bot.into(),
            reach,
            thread: thread.map(str::to_owned),
        };
        let mut list = vec![
            comment("c1", 1, "載せられてぷ", Actor::Me, None),
            comment("c2", 2, "書生とい", by("a"), None),
        ];
        let after = comment("c3", 3, "だ彼の掌に載", Actor::Me, None);
        list.push(after.clone());
        assert_eq!(
            calls_(&after, &list, &bots),
            [call("a", Reach::After, None)]
        );
        let next = comment("c4", 4, "何という考", Actor::Me, None);
        list.push(next.clone());
        assert!(calls_(&next, &list, &bots).is_empty());
        let named = comment("c5", 5, "@epjomkef 薄暗いじめ", Actor::Me, None);
        assert_eq!(
            calls_(&named, &list, &bots),
            [call("b", Reach::Named, None)]
        );
        let mut person = comment("c6", 5, "で一番", Actor::Me, None);
        list[3] = comment("c4", 4, "何と", by("b"), None);
        person.mentions = vec!["p".into()];
        assert!(calls_(&person, &list, &bots).is_empty());
        let from_bot = comment("c7", 6, "@q7xk2mvp 見たしか", by("b"), None);
        assert!(calls_(&from_bot, &list, &bots).is_empty());
        list.push(comment("c8", 7, "記憶している", by("z"), None));
        let gone = comment("c9", 8, "る吾輩は", Actor::Me, None);
        assert!(calls_(&gone, &list, &bots).is_empty());
    }

    #[test]
    fn a_reply_in_a_bot_thread_calls_that_bot() {
        let bots = [bot("a", "q7xk2mvp"), bot("b", "Epjomkef")];
        let list = vec![
            comment("r1", 1, "なかったただ彼", by("a"), None),
            comment("c2", 2, "かりは何だかフ", Actor::Me, Some("r1")),
            comment("c3", 3, "いていた事だけ", Actor::Me, None),
        ];
        let reply = comment("c4", 4, "あったばかり", Actor::Me, Some("r1"));
        assert_eq!(
            calls_(&reply, &list, &bots),
            [Call {
                bot: "a".into(),
                reach: Reach::Named,
                thread: Some("r1".into()),
            }]
        );
        let list = vec![comment("r2", 1, "我々を捕えて", Actor::Me, None)];
        let reply = comment("c5", 2, "のを見たしか", Actor::Me, Some("r2"));
        assert!(calls_(&reply, &list, &bots).is_empty());
    }

    fn bot(id: &str, name: &str) -> AiBot {
        AiBot {
            id: id.into(),
            name: name.into(),
            instructions: String::new(),
            icon: None,
            color: None,
            motion: Default::default(),
            memory: String::new(),
            position: 0,
            created_at: 0,
            updated_at: 0,
            check_in: None,
            background: None,
            bubbles: None,
        }
    }

    #[test]
    fn calls_at_the_start() {
        assert!(called("q7xk2mvp、時は何とい", "q7xk2mvp"));
        assert!(called("Q7XK2MVP: 時は何とい", "q7xk2mvp"));
        assert!(called("q7xk2mvpさん 時は何とい", "q7xk2mvp"));
        assert!(called("q7xk2mvp", "q7xk2mvp"));
        assert!(called("q7xk2mvp\n時は何とい", "q7xk2mvp"));
        assert!(!called("q7xk2mvpn 時は何とい", "q7xk2mvp"));
        assert!(!called("q7xk2mvpに載せられて", "q7xk2mvp"));
        assert!(!called("q7xk", "q7xk2mvp"));
        assert!(!called("時は何とい", "q7xk2mvp"));
        assert!(!called("時は何とい", ""));
    }

    #[test]
    fn names_by_mention_and_call() {
        let bots = [
            bot("a", "q7xk2mvp"),
            bot("b", "q7xk2mvp n3vy"),
            bot("c", "Epjomkef"),
        ];
        assert_eq!(named("@epjomkef 載せられてぷ", &bots, &[]), ["c"]);
        assert_eq!(named("@q7xk2mvpn3vy 載せられてぷ", &bots, &[]), ["b"]);
        assert_eq!(
            named("Epjomkef、@q7xk2mvp と @Epjomkef で", &bots, &[]),
            ["c", "a"]
        );
        assert_eq!(named("q7xk2mvp n3vy さん、載せられてぷ", &bots, &[]), ["b"]);
        assert!(named("載せられてぷ q7xk2mvp に", &bots, &[]).is_empty());
        assert!(named("@mjqq5dfm 載せられてぷ", &bots, &[]).is_empty());
        assert!(named("@q7xk2mvpz 載せられてぷ", &bots, &[]).is_empty());
        assert_eq!(named("@q7xk2mvpさん 載せられてぷ", &bots, &[]), ["a"]);
        let people = [person("p", "q7xk2mvpw8")];
        assert!(named("@q7xk2mvpw8 載せられてぷ", &bots, &people).is_empty());
        assert!(named("q7xk2mvpw8、載せられてぷ", &bots, &people).is_empty());
        assert_eq!(named("@q7xk2mvpw8 と @q7xk2mvp で", &bots, &people), ["a"]);
    }

    #[test]
    fn only_the_word_for_silence_means_the_reply_is_not_for_me() {
        assert!(super::not_for_me(" none。\n"));
        assert!(!super::not_for_me("q7xk2mvp"));
    }
}
