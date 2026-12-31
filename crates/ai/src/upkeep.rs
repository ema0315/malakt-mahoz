use malakt_core::pulse::in_shown_language;
use malakt_core::{glyph, view, Comment, Store, Task, TaskDraft};
use malakt_words::say;
use serde_json::{json, Value};

use crate::link::{forge, github, slack};
use crate::watched::link_text;
use crate::{brief, clip_tail, fault};

pub const MAX_TASKS: usize = 5;
pub const MAX_LINKS: usize = 5;
pub const MAX_COMMENTS: usize = 12;
const MAX_LINK_CHARS: usize = 4000;
const MAX_TRACK_CHARS: usize = 4000;

pub const ARRANGE_PLACE: &str = "新しいタスクの整理（アプリが自動で始めました）";
pub const TRACK_PLACE: &str = "コメントからの更新（アプリが自動で始めました）";

pub const ARRANGE: &str = "(Automatic message from the app)\n\
    The following tasks were newly created or had a new link written. Tidy each with update_task.\n\
    - Make the title a short phrase that shows the content at a glance. Retitle a title containing a URL from the title of the link target (keep the purpose the user wrote, such as 「〜のレビュー」).\n\
    - Write the link URL and key points in the description. For links in the URL field of the task, do not copy the URL into the description; write only the key points. Do not erase text the user wrote.\n\
    - Add priority and due date as far as the content shows. When the due time is known, add the time too.\n\
    - If there is nothing to fix, change nothing.\n\
    - Do not create new tasks. Do not delete.\n\
    - Write only the content of the task in title and description, in the language of the user, normally Japanese. Do not add notes about links you could not read or things you could not confirm.\n";

const TRACK: &str = "(Automatic message from the app)\nComments were written on the following tasks. Apply what can be read from the comments to each task with update_task.\n\
    - Estimate percent (progress, 0-100) from the flow of the description and comments. Change it only when you can tell how much of the work is done.\n\
    - Set status to in_process if it reads as started, completed if finished, cancelled if dropped.\n\
    - If it reads that the due date, start date or priority changed, change due, start, priority.\n\
    - If nothing can be read, change nothing. Do not change on guesses.\n\
    - Do not change title or description. Do not write comments. Do not create tasks. Do not delete.\n\
    - Do not ask the user back.\n";

pub const ICON_PROMPT: &str = "You receive the name of a workspace (a folder that groups tasks) and answer with English words for finding an icon that fits the name.\n\
- Write up to 5 lowercase English nouns for concrete things or creatures, separated by commas, best first (example: cat, plane, book, wrench, house).\n\
- Write nothing but the English words.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Linked {
    GitHub(github::Link),
    Forge(forge::Link),
    Slack(slack::Link),
}

impl Linked {
    pub fn url(&self) -> String {
        match self {
            Self::GitHub(link) => link.url(),
            Self::Forge(link) => link.url(),
            Self::Slack(link) => link.url(),
        }
    }
}

pub fn find_links(text: &str) -> Vec<Linked> {
    let github = github::find_links(text).into_iter().map(Linked::GitHub);
    let forge = forge::find_links(text).into_iter().map(Linked::Forge);
    let slack = slack::find_links(text).into_iter().map(Linked::Slack);
    github.chain(forge).chain(slack).collect()
}

pub fn links_of(task: &Task) -> Vec<Linked> {
    find_links(&link_text(task))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missed {
    pub task: String,
    pub url: String,
    pub why: String,
}

impl Missed {
    pub fn note(&self) -> String {
        brief(&say!(
            "{url} を読み込めませんでした: {why}",
            url = self.url,
            why = self.why
        ))
        .to_owned()
    }

    pub fn fault(&self) -> String {
        let more = self.why.lines().skip(1);
        let detail: Vec<&str> = std::iter::once(self.url.as_str()).chain(more).collect();
        fault(brief(&self.why), detail.join("\n"))
    }
}

pub struct Arranging {
    pub message: Option<String>,
    pub missed: Vec<Missed>,
}

fn or_none(text: &str) -> &str {
    if text.trim().is_empty() {
        "（なし）"
    } else {
        text
    }
}

pub async fn arranging(
    tasks: &[(&Task, &[Linked])],
    mut read: impl AsyncFnMut(&Linked) -> Result<String, String>,
) -> Arranging {
    let mut message = ARRANGE.to_owned();
    let mut missed = Vec::new();
    let mut any = false;
    for (task, links) in tasks {
        let mut section = format!("\n## タスク（id: {}）\nタイトル: {}\n", task.id, task.title);
        if !task.urls.is_empty() {
            section.push_str(&format!("URL: {}\n", task.urls.join(" ")));
        }
        section.push_str(&format!("説明: {}\n", or_none(&task.description)));
        let mut told = links.is_empty();
        for link in links.iter().take(MAX_LINKS) {
            let url = link.url();
            match read(link).await {
                Ok(content) => {
                    told = true;
                    let content = clip_tail(&content, MAX_LINK_CHARS);
                    section.push_str(&format!("### {url} の中身\n{content}\n"));
                }
                Err(why) => missed.push(Missed {
                    task: task.id.clone(),
                    url,
                    why,
                }),
            }
        }
        if told {
            message.push_str(&section);
            any = true;
        }
    }
    Arranging {
        message: any.then_some(message).map(in_shown_language),
        missed,
    }
}

pub fn tracking<'a>(tasks: impl IntoIterator<Item = (&'a Task, &'a [Comment])>) -> String {
    let mut message = TRACK.to_owned();
    for (task, comments) in tasks {
        message.push_str(&format!(
            "\n## タスク（id: {}）\nタイトル: {}\n状態: {}\n進捗: {}%\n期限: {}\n説明: {}\n### コメント（古い順）\n",
            task.id,
            task.title,
            task.status.as_str(),
            task.percent,
            task.due.as_deref().unwrap_or("（なし）"),
            clip_tail(or_none(&task.description), MAX_TRACK_CHARS)
        ));
        let mut ordered: Vec<&Comment> = comments.iter().collect();
        ordered.sort_by_key(|c| c.created_at);
        let skip = ordered.len().saturating_sub(MAX_COMMENTS);
        let lines = ordered[skip..].iter().map(|comment| {
            let at = view::format_datetime(comment.updated_at);
            format!("- {at}: {}\n", comment.body)
        });
        message.push_str(&clip_tail(&lines.collect::<String>(), MAX_TRACK_CHARS));
    }
    in_shown_language(message)
}

#[derive(Default)]
pub struct Shown(Vec<(String, TaskDraft)>);

impl Shown {
    pub fn of<'a>(tasks: impl IntoIterator<Item = &'a Task>) -> Self {
        let tasks = tasks.into_iter();
        Self(
            tasks
                .map(|task| (task.id.clone(), TaskDraft::from(task)))
                .collect(),
        )
    }

    pub fn write<T, E: From<malakt_core::Error>>(
        &mut self,
        s: &mut Store,
        tool: &str,
        args: &Value,
        act: impl FnOnce(&mut Store) -> Result<T, E>,
    ) -> Result<T, E> {
        let id = args["id"].as_str().or(args["task_id"].as_str());
        let known = self.0.iter_mut().find(|(own, _)| Some(own.as_str()) == id);
        let Some((id, shown)) = known else {
            return act(s);
        };
        let now = s.task(id)?;
        let draft = TaskDraft::from(&now);
        if *shown != draft {
            if tool != "update_task" {
                return act(s);
            }
            *shown = draft;
            return Err(malakt_core::Error::Invalid(rewritten(&now)).into());
        }
        let made = act(s)?;
        if let Ok(now) = s.task(id) {
            *shown = TaskDraft::from(&now);
        }
        Ok(made)
    }
}

fn rewritten(now: &Task) -> String {
    format!(
        "このタスクは、渡したあとに書き換えられました。今の中身に合わせて、まだ要る変更だけを update_task で書いてください。\n{}",
        json!(now)
    )
}

pub fn icon_asked(name: &str) -> String {
    format!("ワークスペースの名前: {name}")
}

pub fn icon_from(reply: &str) -> Result<&'static str, String> {
    let words: Vec<&str> = reply
        .split([',', '、', '\n'])
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .collect();
    glyph::pick(&words).ok_or_else(|| {
        let said = reply.trim();
        say!("AI の答え「{said}」に合うアイコンがありません", said)
    })
}

const FETCH_NOTES: [&str; 13] = [
    "取得でき",
    "取得に失敗",
    "取得失敗",
    "読み込めな",
    "読み込めません",
    "読めな",
    "読めません",
    "アクセスでき",
    "確認できな",
    "確認できません",
    "未確認",
    "unverified",
    "not verified",
];
const UNABLE: [&str; 9] = [
    "couldn't",
    "could not",
    "can't",
    "cannot",
    "can not",
    "unable to",
    "able to",
    "failed to",
    "failure to",
];
const LOOKED_UP: [&str; 8] = [
    "fetch", "retriev", "access", "verif", "confirm", "read", "load", "open",
];

const LINKS: [&str; 4] = ["リンク", "url", "http", "link"];
const TOLD_BY_THE_READER: [&str; 9] = [
    "i ",
    "i'm ",
    "we ",
    "wasn't ",
    "was not ",
    "not ",
    "the link ",
    "this link ",
    "the url ",
];

fn failed_to_look_up(text: &str) -> bool {
    let text = text.to_lowercase().replace('’', "'");
    FETCH_NOTES.iter().any(|note| text.contains(note)) || is_unable(&text)
}

fn is_fetch_note(line: &str) -> bool {
    let line = line.trim_start_matches(|c: char| c.is_whitespace() || "-*・•>".contains(c));
    if line.starts_with('※') {
        return failed_to_look_up(line);
    }
    let text = line.to_lowercase().replace('’', "'");
    let japanese = ["リンク", "url", "http"]
        .iter()
        .any(|head| text.starts_with(head))
        && FETCH_NOTES.iter().any(|note| text.contains(note));
    let english = TOLD_BY_THE_READER
        .iter()
        .chain(&UNABLE)
        .any(|head| text.starts_with(head))
        && is_unable(&text);
    LINKS.iter().any(|link| text.contains(link)) && (japanese || english)
}

fn without_note(line: &str) -> Option<String> {
    if is_fetch_note(line) {
        return None;
    }
    let mut kept = String::new();
    let mut rest = line;
    while let Some(at) = rest.find(['(', '（']) {
        let Some(end) = rest[at..].find([')', '）']) else {
            break;
        };
        let end = at + end + rest[at + end..].chars().next().map_or(0, char::len_utf8);
        let aside = &rest[at..end];
        if failed_to_look_up(aside) {
            kept.push_str(rest[..at].trim_end());
        } else {
            kept.push_str(&rest[..end]);
        }
        rest = &rest[end..];
    }
    kept.push_str(rest);
    (kept == line || !kept.trim().is_empty()).then_some(kept)
}

fn is_unable(text: &str) -> bool {
    UNABLE.iter().any(|unable| {
        text.match_indices(unable).any(|(at, _)| {
            let refused = *unable != "able to"
                || ["not ", "n't "].iter().any(|not| text[..at].ends_with(not));
            let rest = text[at + unable.len()..].trim_start();
            let rest = rest.strip_prefix("be ").unwrap_or(rest);
            refused && LOOKED_UP.iter().any(|verb| rest.starts_with(verb))
        })
    })
}

pub fn without_fetch_notes(store: &Store, args: &Value) -> Value {
    let mut args = args.clone();
    let before = args
        .get("id")
        .and_then(Value::as_str)
        .and_then(|id| store.task(id).ok());
    let (old_title, old_description) = before.map(|t| (t.title, t.description)).unwrap_or_default();
    let Some(map) = args.as_object_mut() else {
        return args;
    };
    if map
        .get("title")
        .and_then(Value::as_str)
        .is_some_and(|title| title != old_title && without_note(title).as_deref() != Some(title))
    {
        map.remove("title");
    }
    if let Some(description) = map.get("description").and_then(Value::as_str) {
        let kept: Vec<String> = description
            .lines()
            .filter_map(
                |line| match old_description.lines().any(|old| old == line) {
                    true => Some(line.to_owned()),
                    false => without_note(line),
                },
            )
            .collect();
        let kept = kept.join("\n").trim_end().to_owned();
        if kept.is_empty() && !description.trim().is_empty() && !old_description.is_empty() {
            map.remove("description");
        } else {
            map.insert("description".into(), Value::String(kept));
        }
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::wait;

    fn task(s: &mut Store, description: &str) -> Task {
        let mut draft = TaskDraft::titled("w4n9zt");
        draft.description = description.into();
        s.create_task(None, &draft).unwrap()
    }

    #[test]
    fn five_links_of_a_new_task_are_read_and_the_sixth_is_not() {
        let mut s = Store::open_in_memory().unwrap();
        let links: String = (1..=4)
            .map(|n| format!("https://github.com/q7xk2m/t4hz9w/issues/{n} "))
            .chain((5..=6).map(|n| format!("https://gitlab.com/h8mk45/w4n9zt/-/issues/{n} ")))
            .collect();
        let task = task(&mut s, &links);
        let links = links_of(&task);
        assert_eq!(links.len(), 6);
        let mut read = Vec::new();
        let made = wait(arranging(&[(&task, &links)], async |link| {
            read.push(link.url());
            Ok("吾輩は猫である。".into())
        }));
        assert_eq!(read.len(), 5);
        let message = made.message.unwrap();
        assert_eq!(message.matches("吾輩は猫である。").count(), 5);
        assert!(message.contains(&format!("## タスク（id: {}）", task.id)));
        assert!(made.missed.is_empty());
    }

    #[test]
    fn a_task_whose_links_cannot_be_read_is_left_alone_and_told() {
        let mut s = Store::open_in_memory().unwrap();
        let plain = task(&mut s, "名前はまだ無い。");
        let linked = task(&mut s, "https://github.com/q7xk2m/t4hz9w/pull/7");
        let links = links_of(&linked);
        let made = wait(arranging(&[(&plain, &[]), (&linked, &links)], async |_| {
            Err("p2syj7\nh8mk45".to_owned())
        }));
        let message = made.message.unwrap();
        assert!(message.contains(&plain.id) && !message.contains(&linked.id));
        let missed = &made.missed[0];
        let url = "https://github.com/q7xk2m/t4hz9w/pull/7";
        assert_eq!(missed.task, linked.id);
        assert_eq!(
            missed.note(),
            format!("{url} を読み込めませんでした: p2syj7")
        );
        assert_eq!(missed.fault(), format!("p2syj7\n{url}\nh8mk45"));
        let made = wait(arranging(&[(&linked, &links)], async |_| {
            Err("p2syj7".into())
        }));
        assert!(made.message.is_none());
    }

    #[test]
    fn the_last_twelve_comments_are_told_from_old_to_new() {
        let mut s = Store::open_in_memory().unwrap();
        let task = task(&mut s, "");
        for n in 10..23 {
            s.add_comment(&task.id, None, &format!("k3vn{n}")).unwrap();
        }
        let mut comments = s.comments(&task.id).unwrap();
        for (at, comment) in comments.iter_mut().enumerate() {
            comment.created_at = at as i64;
        }
        let message = tracking([(&task, comments.as_slice())]);
        assert!(!message.contains(&comments[0].body));
        let at = |n: usize| message.find(&comments[n].body).unwrap();
        assert!(at(1) < at(12));
        assert!(message.contains("説明: （なし）"));
        assert!(message.contains("cancelled") && message.contains("start"));
    }

    #[test]
    fn an_update_made_from_a_task_that_was_rewritten_since_is_asked_for_again() {
        let mut s = Store::open_in_memory().unwrap();
        let task = task(&mut s, "吾輩は猫である。");
        let mut shown = Shown::of([&task]);
        let mut write = |s: &mut Store, percent: u8| {
            let args = json!({"id": task.id, "percent": percent});
            shown.write(s, "update_task", &args, |s| {
                let mut draft = TaskDraft::from(&s.task(&task.id)?);
                draft.percent = percent;
                s.update_task(&task.id, &draft)
            })
        };
        write(&mut s, 10).unwrap();
        write(&mut s, 20).unwrap();
        let mut theirs = TaskDraft::from(&s.task(&task.id).unwrap());
        theirs.description = "名前はまだ無い。".into();
        s.update_task(&task.id, &theirs).unwrap();
        let why = write(&mut s, 30).unwrap_err().to_string();
        assert!(why.contains("名前はまだ無い。"), "{why}");
        assert_eq!(s.task(&task.id).unwrap().percent, 20);
        write(&mut s, 30).unwrap();
        let now = s.task(&task.id).unwrap();
        assert_eq!((now.percent, now.description), (30, theirs.description));
    }

    #[test]
    fn the_first_word_that_has_an_icon_is_chosen_from_all_of_them() {
        assert_eq!(icon_from("q7xk2mvp, wrench、book").unwrap(), "wrench");
    }

    #[test]
    fn notes_about_a_failed_look_up_are_found_in_both_languages() {
        for note in [
            "※取得できなかったため、未確認",
            "リンクを読み込めません",
            "- https://q7xk2mvp.example を読み込めませんでした",
            "Couldn't fetch the link",
            "I couldn’t access this link.",
            "(could not be retrieved)",
            "（未確認）",
            "Unable to verify the URL",
            "Wasn't able to open the URL",
            "The link cannot be read",
        ] {
            assert_eq!(without_note(note), None, "{note}");
        }
        for (line, kept) in [
            ("PR 7 (unverified)", "PR 7"),
            ("名前（取得できず未確認）はまだ無い", "名前はまだ無い"),
        ] {
            assert_eq!(without_note(line).as_deref(), Some(kept));
        }
        for text in [
            "",
            "吾輩は猫である。",
            "名前（まだ無い）(q7xk2mvp)",
            "Fetch the page and verify it",
            "Be able to open several files",
            "Can't save a draft",
            "Users cannot open downloaded files",
            "Failed to load the page",
            "一覧を読み込めません",
            "未確認の件数を表示する",
        ] {
            assert_eq!(without_note(text).as_deref(), Some(text));
        }
    }

    #[test]
    fn only_new_notes_are_taken_out_of_a_task() {
        let mut store = Store::open_in_memory().unwrap();
        let task = store
            .create_task(
                None,
                &TaskDraft {
                    title: "q7xk2mvp".into(),
                    description: "Unable to open q7xk2mvp".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let args = json!({
            "id": task.id,
            "title": "q7xk2mvp (unverified)",
            "description": "Unable to open q7xk2mvp\nm4zt8rwn\n\nCouldn't fetch the link.",
        });
        assert_eq!(
            without_fetch_notes(&store, &args),
            json!({"id": task.id, "description": "Unable to open q7xk2mvp\nm4zt8rwn"})
        );
        let args = json!({"id": task.id, "description": "Couldn't fetch the link."});
        assert_eq!(without_fetch_notes(&store, &args), json!({"id": task.id}));
    }

    #[test]
    fn a_line_about_a_link_is_a_note_only_when_the_look_up_failed() {
        for text in ["Can't save the link draft", "Users cannot open the link"] {
            assert_eq!(without_note(text).as_deref(), Some(text));
        }
    }
}
