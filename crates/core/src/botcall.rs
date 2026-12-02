//! タスクのコメントが、どの AI bot に向けて書かれたかを読む。
//!
//! bot に向けたコメントは、アプリがその bot への指示として渡し、bot はコメントで答える。

use crate::actor::Actor;
use crate::bots::AiBot;
use crate::mention::handle;
use crate::model::{Comment, Id, Person};

/// 名前のあとに続けて書く敬称。「名前さん、」のように呼びかけた形を読む。
const HONORIFICS: [&str; 6] = ["さん", "くん", "君", "ちゃん", "さま", "様"];

/// コメントが bot に向いていると読んだ理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// `@名前`、最初に名前で呼びかけた、bot が書いたスレッドへの返信。
    Named,
    /// bot のコメントのすぐあとに書いた。bot への返事かどうかは、bot がコメントを読んで決める。
    After,
}

/// bot に渡すコメント 1 つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub bot: Id,
    pub reach: Reach,
    /// 返信のスレッドに書いたコメントなら、そのスレッドの最初のコメント。bot の答えもそこに返信する。
    pub thread: Option<Id>,
}

/// `comment` を渡す bot。`comments` はそのタスクのコメント（`comment` を含んでよい）、`people` は担当者。
///
/// アプリの画面で自分が書いたコメントだけを渡す（bot・外のエージェント・同期が書いたものは渡さない）。
/// 名前で呼んだ bot があればその bot すべて。なければ、返信したスレッドで最後に書いた bot、
/// スレッドでなければすぐ前のコメントを書いた bot。人にメンションしたコメントは、名前で呼んだ bot にだけ渡す。
pub fn calls(
    comment: &Comment,
    comments: &[Comment],
    bots: &[AiBot],
    people: &[Person],
) -> Vec<Call> {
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
        // スレッドの中で最後に書いた bot（その後にほかの人が書いていても、bot との話の続き）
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
        // すぐ前のコメントが bot のもの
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

/// いちばん新しく書かれたコメント。
fn latest<'a>(list: impl Iterator<Item = &'a Comment>) -> Option<&'a Comment> {
    list.max_by_key(|c| (c.created_at, &c.id))
}

/// 本文で `@名前` と書いた bot と、最初に名前で呼びかけた bot。出てきた順、同じ bot は 1 回だけ。
///
/// 名前が別の名前（bot か人）の前半になっているとき（`q7xk2mvp` と `q7xk2mvpn3vy`）は、長いほうを
/// 優先する。人の名前だったら、bot には渡さない。
pub fn named(body: &str, bots: &[AiBot], people: &[Person]) -> Vec<Id> {
    // 書いた名前（空白を除いた名前）、空白を含む名前、bot なら ID。人は `None`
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
    // 呼びかけは、空白を含む名前のままでもよい。長い名前から見る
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

/// 名前のあとが、名前の続きの英数字でないか（`@q7xk2mvp` は `@q7xk2mvpn3vy` の前半ではない）。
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

/// `text` が `name` で始まっていれば、名前のあとの残り。英字の大文字と小文字は区別しない。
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

/// 本文の最初で、`name` に呼びかけているか（「名前、」「名前さん」「名前:」「名前」だけ）。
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
            comment("c1", 1, "安全と生存を", Actor::Me, None),
            comment("c2", 2, "決意した", by("a"), None),
        ];
        // bot のコメントのすぐあと
        let after = comment("c3", 3, "平和を維持し", Actor::Me, None);
        list.push(after.clone());
        assert_eq!(
            calls_(&after, &list, &bots),
            [call("a", Reach::After, None)]
        );
        // 間に自分のコメントがあれば、渡さない
        let next = comment("c4", 4, "専制と隷従", Actor::Me, None);
        list.push(next.clone());
        assert!(calls_(&next, &list, &bots).is_empty());
        // 名前で呼べば、すぐ前が誰でも渡す。人へのメンションだけなら渡さない
        let named = comment("c5", 5, "@epjomkef 圧迫と偏狭", Actor::Me, None);
        assert_eq!(
            calls_(&named, &list, &bots),
            [call("b", Reach::Named, None)]
        );
        let mut person = comment("c6", 5, "われら", Actor::Me, None);
        list[3] = comment("c4", 4, "専制", by("b"), None);
        person.mentions = vec!["p".into()];
        assert!(calls_(&person, &list, &bots).is_empty());
        // bot・外のエージェントが書いたコメントは渡さない
        let from_bot = comment("c7", 6, "@q7xk2mvp 国際社会", by("b"), None);
        assert!(calls_(&from_bot, &list, &bots).is_empty());
        // 消した bot のコメントのあとは渡さない
        list.push(comment("c8", 7, "名誉ある地位", by("z"), None));
        let gone = comment("c9", 8, "占めたい", Actor::Me, None);
        assert!(calls_(&gone, &list, &bots).is_empty());
    }

    #[test]
    fn a_reply_in_a_bot_thread_calls_that_bot() {
        let bots = [bot("a", "q7xk2mvp"), bot("b", "Epjomkef")];
        let list = vec![
            comment("r1", 1, "全世界の国民が", by("a"), None),
            comment("c2", 2, "ひとしく恐怖と", Actor::Me, Some("r1")),
            comment("c3", 3, "欠乏から免かれ", Actor::Me, None),
        ];
        // あとに人の返信があっても、スレッドで最後に書いた bot へ。答えもそのスレッドに返す
        let reply = comment("c4", 4, "平和のうちに", Actor::Me, Some("r1"));
        assert_eq!(
            calls_(&reply, &list, &bots),
            [Call {
                bot: "a".into(),
                reach: Reach::Named,
                thread: Some("r1".into()),
            }]
        );
        // bot のいないスレッドへの返信は渡さない
        let list = vec![comment("r2", 1, "生存する権利", Actor::Me, None)];
        let reply = comment("c5", 2, "有することを", Actor::Me, Some("r2"));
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
        }
    }

    #[test]
    fn calls_at_the_start() {
        assert!(called("q7xk2mvp、安全と生存", "q7xk2mvp"));
        assert!(called("Q7XK2MVP: 安全と生存", "q7xk2mvp"));
        assert!(called("q7xk2mvpさん 安全と生存", "q7xk2mvp"));
        assert!(called("q7xk2mvp", "q7xk2mvp"));
        assert!(called("q7xk2mvp\n安全と生存", "q7xk2mvp"));
        // 名前の続きの文字、名前の途中、名前のない本文
        assert!(!called("q7xk2mvpn 安全と生存", "q7xk2mvp"));
        assert!(!called("q7xk2mvpに安全と生存", "q7xk2mvp"));
        assert!(!called("q7xk", "q7xk2mvp"));
        assert!(!called("安全と生存", "q7xk2mvp"));
        assert!(!called("安全と生存", ""));
    }

    #[test]
    fn names_by_mention_and_call() {
        let bots = [
            bot("a", "q7xk2mvp"),
            bot("b", "q7xk2mvp n3vy"),
            bot("c", "Epjomkef"),
        ];
        assert_eq!(named("@epjomkef 安全と生存を", &bots, &[]), ["c"]);
        // 長い名前を優先する。空白を除いた名前で書く
        assert_eq!(named("@q7xk2mvpn3vy 安全と生存を", &bots, &[]), ["b"]);
        // 呼びかけとメンション、同じ bot は 1 回
        assert_eq!(
            named("Epjomkef、@q7xk2mvp と @Epjomkef で", &bots, &[]),
            ["c", "a"]
        );
        // 空白を含む名前のままの呼びかけ
        assert_eq!(named("q7xk2mvp n3vy さん、安全と生存を", &bots, &[]), ["b"]);
        // 文の途中の名前は呼びかけではない
        assert!(named("安全と生存を q7xk2mvp に", &bots, &[]).is_empty());
        assert!(named("@mjqq5dfm 安全と生存を", &bots, &[]).is_empty());
        // 名前の続きの英数字があれば、その bot ではない。日本語が続くのはよい
        assert!(named("@q7xk2mvpz 安全と生存を", &bots, &[]).is_empty());
        assert_eq!(named("@q7xk2mvpさん 安全と生存を", &bots, &[]), ["a"]);
        // bot の名前を前半に持つ人へのメンション・呼びかけは、bot に渡さない
        let people = [person("p", "q7xk2mvpw8")];
        assert!(named("@q7xk2mvpw8 安全と生存を", &bots, &people).is_empty());
        assert!(named("q7xk2mvpw8、安全と生存を", &bots, &people).is_empty());
        assert_eq!(named("@q7xk2mvpw8 と @q7xk2mvp で", &bots, &people), ["a"]);
    }
}
