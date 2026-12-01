//! タスクの検索。タイトル・説明・ラベル・担当者・URL・コメント・添付のファイル名・
//! アーティファクトの題の中から、検索の言葉を探す。
//!
//! 入力のたびに全部のタスクを小文字にし直さないように、タスクごとの探す文字（[`text`]）を
//! [`Index`] に持ち、変わったタスクの分だけ作り直す。コメントなどは表を開くたびに読まず、
//! [`Store::inner_texts`] がメモリに持つ（変わったタスクだけを読み直す。一時表は
//! メモリに置くので、ディスクには書かない）。

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use unicode_normalization::UnicodeNormalization;

use crate::{Id, Person, Result, Store, Task};

/// 比べる形にする。NFKC で全角の英数字を半角に、半角のカナを全角にそろえ、小文字にする。
pub fn fold(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    s.nfkc().flat_map(char::to_lowercase).collect()
}

/// 検索の言葉。空白で区切った語が、全部どこかに入っているタスクに当たる。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Needle {
    terms: Vec<String>,
}

impl Needle {
    pub fn new(q: &str) -> Self {
        let mut terms: Vec<String> = Vec::new();
        for term in fold(q).split_whitespace() {
            if !terms.iter().any(|t| t == term) {
                terms.push(term.to_owned());
            }
        }
        Needle { terms }
    }

    /// 語がない（何も絞らない）。
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// 比べる形にした文字（[`text`]）に、語が全部入っているか。
    pub fn matches(&self, text: &str) -> bool {
        self.terms.iter().all(|t| text.contains(t.as_str()))
    }
}

/// タスクの探す文字。タイトル・説明・ラベル・担当者の名前・URL と、コメント・添付のファイル名・
/// アーティファクトの題（`comments`、[`Store::inner_texts`] の中身）を、比べる形にして改行でつなぐ。
pub fn text(task: &Task, name: &dyn Fn(&str) -> String, comments: Option<&str>) -> String {
    let mut out = String::with_capacity(task.title.len() + task.description.len() + 64);
    let mut push = |s: &str| {
        if !s.is_empty() {
            out.push_str(&fold(s));
            out.push('\n');
        }
    };
    push(&task.title);
    push(&task.description);
    for category in &task.categories {
        push(category);
    }
    for id in &task.assignee_ids {
        push(&name(id));
    }
    for url in &task.urls {
        push(url);
    }
    if let Some(comments) = comments {
        // もう比べる形になっている
        out.push_str(comments);
    }
    out
}

/// タスクごとの中身（コメントの本文、添付のファイル名、アーティファクトの題を、比べる形にして
/// 書いた順に改行でつないだもの）。どれもないタスクは入らない。変わっていないタスクは、前と同じ
/// `Arc` を指す。
pub type InnerTexts = Arc<HashMap<Id, Arc<str>>>;

/// 担当者の名前が変わったかを見る値。
pub fn people_key(people: &[Person]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for p in people {
        p.id.hash(&mut h);
        p.name.hash(&mut h);
    }
    h.finish()
}

/// タスクごとの探す文字を持ち、変わったタスクの分だけ作り直す。
#[derive(Default)]
pub struct Index {
    entries: HashMap<Id, Entry>,
    /// 前に返したもの。タスクの並び・コメント・担当者の名前が同じなら、そのまま返す。
    last: Option<Last>,
}

struct Entry {
    task: Arc<Task>,
    comments: Option<Arc<str>>,
    people: u64,
    text: Arc<str>,
}

struct Last {
    tasks: crate::Tasks,
    comments: InnerTexts,
    people: u64,
    texts: Arc<Vec<Arc<str>>>,
}

impl Index {
    /// `tasks` と同じ並びの探す文字。変わっていないタスクは、前と同じ `Arc` を指す。
    pub fn texts(
        &mut self,
        tasks: &crate::Tasks,
        comments: &InnerTexts,
        people: u64,
        name: &dyn Fn(&str) -> String,
    ) -> Arc<Vec<Arc<str>>> {
        if let Some(last) = &self.last {
            if Arc::ptr_eq(&last.tasks, tasks)
                && Arc::ptr_eq(&last.comments, comments)
                && last.people == people
            {
                return last.texts.clone();
            }
        }
        let mut old = std::mem::take(&mut self.entries);
        let mut texts = Vec::with_capacity(tasks.len());
        for task in tasks.iter() {
            let notes = comments.get(&task.id);
            let entry = match old.remove(&task.id) {
                Some(entry)
                    if Arc::ptr_eq(&entry.task, task)
                        && entry.people == people
                        && match (&entry.comments, notes) {
                            (None, None) => true,
                            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                            _ => false,
                        } =>
                {
                    entry
                }
                _ => Entry {
                    task: task.clone(),
                    comments: notes.cloned(),
                    people,
                    text: text(task, name, notes.map(|c| &**c)).into(),
                },
            };
            texts.push(entry.text.clone());
            self.entries.insert(task.id.clone(), entry);
        }
        let texts = Arc::new(texts);
        self.last = Some(Last {
            tasks: tasks.clone(),
            comments: comments.clone(),
            people,
            texts: texts.clone(),
        });
        texts
    }
}

/// これより多くのタスクの中身が変わっていたら、全部を読み直す。
const MAX_PATCH: usize = 200;

/// タスクの中身の表と、探す文字の列。この順でつなぐ（コメント、添付のファイル名、アーティファクトの題）。
const SOURCES: &[(&str, &str)] = &[
    ("comments", "body"),
    ("attachments", "name"),
    ("artifacts", "title"),
];

/// [`Store::inner_texts`] が持つもの。
#[derive(Default)]
pub(crate) struct InnerCache {
    /// 一時表とトリガーを作ったか。
    installed: bool,
    /// 読んだときの `PRAGMA data_version`。`None` はまだ読んでいない。
    data_version: Option<i64>,
    texts: InnerTexts,
}

/// タスクごとの中身（[`InnerTexts`] と同じ中身）を、データベースから全部読む。
/// 何も書かないので、書き込みを止めた接続（[`Store::read_only`]）でも使える。
pub(crate) fn read_inner_texts(store: &Store) -> Result<HashMap<Id, String>> {
    let mut by_task: HashMap<Id, String> = HashMap::new();
    for (table, column) in SOURCES {
        let mut stmt = store.conn.prepare_cached(&format!(
            "SELECT task_id, {column} FROM {table} WHERE task_id IS NOT NULL \
             ORDER BY task_id, created_at, id"
        ))?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let id: Id = row.get(0)?;
            let value: String = row.get(1)?;
            let text = by_task.entry(id).or_default();
            text.push_str(&fold(&value));
            text.push('\n');
        }
    }
    Ok(by_task)
}

/// 1 つのタスクの中身。なければ空。
fn read_inner_text(store: &Store, task_id: &str) -> Result<String> {
    let mut text = String::new();
    for (table, column) in SOURCES {
        let mut stmt = store.conn.prepare_cached(&format!(
            "SELECT {column} FROM {table} WHERE task_id = ?1 ORDER BY created_at, id"
        ))?;
        let mut rows = stmt.query([task_id])?;
        while let Some(row) = rows.next()? {
            let value: String = row.get(0)?;
            text.push_str(&fold(&value));
            text.push('\n');
        }
    }
    Ok(text)
}

impl Store {
    /// タスクごとの中身（[`InnerTexts`]）。初めては全部を読み、そのあとは中身が変わった
    /// タスクの分だけ読み直す。ほかのプロセスが書いたら全部を読み直す。
    pub fn inner_texts(&self) -> Result<InnerTexts> {
        let mut cache = self.cache.borrow_mut();
        let cache = &mut cache.inner;
        if !cache.installed {
            // タスクごとに 1 行だけ持つ（検索をやめて読まなくなっても、タスクの数より増えない）。
            // `INSERT OR IGNORE` は外の文の ON CONFLICT（アーティファクトの保存の UPSERT）に
            // 置き換えられて失敗するので、すでにあるかを見てから足す
            let mut sql = String::from(
                "CREATE TEMP TABLE inner_touched(task_id TEXT PRIMARY KEY NOT NULL) WITHOUT ROWID;",
            );
            for (table, column) in SOURCES {
                sql.push_str(&format!(
                    "CREATE TEMP TRIGGER inner_touched_{table}_insert AFTER INSERT ON main.{table} BEGIN
                         INSERT INTO inner_touched(task_id) SELECT new.task_id
                             WHERE new.task_id IS NOT NULL AND NOT EXISTS
                                 (SELECT 1 FROM inner_touched WHERE task_id = new.task_id);
                     END;
                     CREATE TEMP TRIGGER inner_touched_{table}_update
                     AFTER UPDATE OF task_id, {column} ON main.{table} BEGIN
                         INSERT INTO inner_touched(task_id) SELECT old.task_id
                             WHERE old.task_id IS NOT NULL AND NOT EXISTS
                                 (SELECT 1 FROM inner_touched WHERE task_id = old.task_id);
                         INSERT INTO inner_touched(task_id) SELECT new.task_id
                             WHERE new.task_id IS NOT NULL AND NOT EXISTS
                                 (SELECT 1 FROM inner_touched WHERE task_id = new.task_id);
                     END;
                     CREATE TEMP TRIGGER inner_touched_{table}_delete AFTER DELETE ON main.{table} BEGIN
                         INSERT INTO inner_touched(task_id) SELECT old.task_id
                             WHERE old.task_id IS NOT NULL AND NOT EXISTS
                                 (SELECT 1 FROM inner_touched WHERE task_id = old.task_id);
                     END;"
                ));
            }
            self.conn.execute_batch(&sql)?;
            cache.installed = true;
        }
        let data_version = self.data_version()?;
        // 途中で失敗したら、次は全部を読み直す
        let known = cache.data_version.take();
        let ids: Option<Vec<Id>> = if known == Some(data_version) {
            let ids: Vec<Id> = self
                .conn
                .prepare_cached("SELECT task_id FROM inner_touched LIMIT ?1")?
                .query_map([MAX_PATCH as i64 + 1], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            (ids.len() <= MAX_PATCH).then_some(ids)
        } else {
            None
        };
        // 読む前に消す（この接続で読んでいる間に、ほかの書き込みは入らない）
        self.conn.execute("DELETE FROM inner_touched", [])?;
        match ids {
            Some(ids) if ids.is_empty() => {}
            Some(ids) => {
                let texts = Arc::make_mut(&mut cache.texts);
                for id in ids {
                    let text = read_inner_text(self, &id)?;
                    if text.is_empty() {
                        texts.remove(&id);
                    } else {
                        texts.insert(id, text.into());
                    }
                }
            }
            None => {
                let by_task = read_inner_texts(self)?;
                // 中身が変わっていないタスクは、前の `Arc` を使い続ける
                let old = &cache.texts;
                let fresh: HashMap<Id, Arc<str>> = by_task
                    .into_iter()
                    .map(|(id, text)| {
                        let text = match old.get(&id) {
                            Some(same) if **same == *text => same.clone(),
                            _ => Arc::from(text),
                        };
                        (id, text)
                    })
                    .collect();
                cache.texts = Arc::new(fresh);
            }
        }
        cache.data_version = Some(data_version);
        Ok(cache.texts.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Scope, TaskDraft, TaskFilter};

    fn draft(title: &str) -> TaskDraft {
        TaskDraft {
            title: title.into(),
            ..Default::default()
        }
    }

    /// 全部を読み直したものと同じ。
    fn fresh(store: &Store) -> HashMap<Id, String> {
        let mut out: HashMap<Id, String> = HashMap::new();
        for task in store.tasks(Scope::All, &TaskFilter::default()).unwrap() {
            let mut parts: Vec<String> = Vec::new();
            parts.extend(
                store
                    .comments(&task.id)
                    .unwrap()
                    .into_iter()
                    .map(|c| c.body),
            );
            parts.extend(
                store
                    .attachments(&task.id)
                    .unwrap()
                    .into_iter()
                    .map(|a| a.name),
            );
            parts.extend(
                store
                    .task_artifacts(&task.id)
                    .unwrap()
                    .into_iter()
                    .map(|a| a.title),
            );
            if !parts.is_empty() {
                let text: String = parts.iter().map(|p| fold(p) + "\n").collect();
                out.insert(task.id.clone(), text);
            }
        }
        out
    }

    fn same(store: &Store) {
        let texts = store.inner_texts().unwrap();
        let got: HashMap<Id, String> = texts
            .iter()
            .map(|(id, text)| (id.clone(), text.to_string()))
            .collect();
        assert_eq!(got, fresh(store));
    }

    #[test]
    fn fold_evens_width_and_case() {
        assert_eq!(fold("ＡＢＣ abc"), "abc abc");
        assert_eq!(fold("ｶﾞｲﾄﾞ"), "ガイド");
        assert_eq!(fold("Hello"), "hello");
    }

    #[test]
    fn every_term_must_be_found() {
        let needle = Needle::new("  会場　ＰＤＦ  ");
        assert!(!needle.is_empty());
        assert!(needle.matches("会場の地図\npdf が起る\n"));
        assert!(!needle.matches("会場の地図\n"));
        assert!(Needle::new(" 　").is_empty());
        // 空の言葉は何にでも当たる
        assert!(Needle::new("").matches(""));
    }

    #[test]
    fn text_has_every_part_of_the_task() {
        let mut s = Store::open_in_memory().unwrap();
        let task = s
            .create_task(
                None,
                &TaskDraft {
                    title: "することを決".into(),
                    description: "民に存 3 つ".into(),
                    categories: vec!["イベント".into()],
                    urls: vec!["https://ij8nrifm.example/Venue".into()],
                    ..Default::default()
                },
            )
            .unwrap();
        let text = text(&task, &|_| String::new(), Some("の代表 10 とを\n"));
        for part in [
            "すること",
            "民に",
            "イベント",
            "ij8nrifm.example/venue",
            "10 とを",
        ] {
            assert!(Needle::new(part).matches(&text), "{part}");
        }
        // 語は、項目をまたいでつながらない
        assert!(!Needle::new("し人間相互").matches(&text));
    }

    #[test]
    fn inner_texts_follow_changes() {
        let mut s = Store::open_in_memory().unwrap();
        let a = s.create_task(None, &draft("a")).unwrap();
        let b = s.create_task(None, &draft("b")).unwrap();
        same(&s);
        let first = s.add_comment(&a.id, None, "Ｍｅｅｔｉｎｇ のメモ").unwrap();
        same(&s);
        let before = s.inner_texts().unwrap();
        assert_eq!(&*before[&a.id], "meeting のメモ\n");
        // 何も変わっていなければ、同じものを返す
        assert!(Arc::ptr_eq(&before, &s.inner_texts().unwrap()));
        // ほかのタスクのコメントが変わっても、そのタスクの本文は同じ `Arc` のまま
        s.add_comment(&b.id, None, "の福利は国").unwrap();
        let after = s.inner_texts().unwrap();
        assert!(!Arc::ptr_eq(&before, &after));
        assert!(Arc::ptr_eq(&before[&a.id], &after[&a.id]));
        same(&s);
        s.add_comment(&a.id, None, "2 く自").unwrap();
        same(&s);
        s.update_comment(&first.id, "和を維持し").unwrap();
        same(&s);
        s.delete_comment(&first.id).unwrap();
        same(&s);
        // 添付のファイル名とアーティファクトの題も入り、直す・付け替える・消すと読み直す
        let file = s
            .add_attachment(&b.id, None, "Ｑ３の行為に.pdf", b"x")
            .unwrap();
        same(&s);
        assert!(s.inner_texts().unwrap()[&b.id].contains("q3の行為に.pdf"));
        let page = s
            .create_artifact(Some(&a.id), "る諸", crate::artifact::Kind::Html, "<p>x</p>")
            .unwrap();
        same(&s);
        s.update_artifact(
            &page.id,
            &crate::artifact::Patch {
                title: Some("制と".into()),
                ..Default::default()
            },
        )
        .unwrap();
        same(&s);
        s.update_artifact(
            &page.id,
            &crate::artifact::Patch {
                task_id: Some(Some(b.id.clone())),
                ..Default::default()
            },
        )
        .unwrap();
        same(&s);
        s.update_artifact(
            &page.id,
            &crate::artifact::Patch {
                task_id: Some(None),
                ..Default::default()
            },
        )
        .unwrap();
        same(&s);
        s.delete_attachment(&file.id).unwrap();
        same(&s);
        // タスクを消すと、コメントも消える
        s.delete_task(&b.id).unwrap();
        same(&s);
        assert!(!s.inner_texts().unwrap().contains_key(&b.id));
        // 読まない間に同じタスクのコメントを何度直しても、一時表はタスクごとに 1 行だけ
        let note = s.add_comment(&a.id, None, "の安全と生").unwrap();
        for n in 0..50 {
            s.update_comment(&note.id, &format!("{n} 切の")).unwrap();
        }
        let rows: i64 = s
            .conn
            .query_row("SELECT COUNT(*) FROM inner_touched", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 1);
        same(&s);
        // 一時表は読むたびに空になる
        let rows: i64 = s
            .conn
            .query_row("SELECT COUNT(*) FROM inner_touched", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn many_changed_comments_are_read_again() {
        let mut s = Store::open_in_memory().unwrap();
        same(&s);
        for n in 0..MAX_PATCH + 5 {
            let task = s.create_task(None, &draft(&format!("{n}"))).unwrap();
            s.add_comment(&task.id, None, &format!("コメント {n}"))
                .unwrap();
        }
        same(&s);
    }

    #[test]
    fn comments_from_another_connection_are_seen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        let s = Store::open(&path).unwrap();
        same(&s);
        let mut other = Store::open(&path).unwrap();
        let task = other.create_task(None, &draft("のであ")).unwrap();
        let comment = other.add_comment(&task.id, None, "を宣言しこの").unwrap();
        same(&s);
        other.update_comment(&comment.id, "和を維持し").unwrap();
        same(&s);
        other.delete_comment(&comment.id).unwrap();
        same(&s);
        assert!(s.inner_texts().unwrap().is_empty());
    }

    #[test]
    fn listing_tasks_searches_inside_them() {
        let mut s = Store::open_in_memory().unwrap();
        let jl1czvlt = s.create_person("Jl1czvlt", false).unwrap();
        let venue = s
            .create_task(
                None,
                &TaskDraft {
                    title: "することを決".into(),
                    categories: vec!["イベント".into()],
                    assignee_ids: vec![jl1czvlt.id.clone()],
                    ..Default::default()
                },
            )
            .unwrap();
        let other = s
            .create_task(
                None,
                &TaskDraft {
                    title: "の協和による".into(),
                    urls: vec!["https://ij8nrifm.example/gear".into()],
                    ..Default::default()
                },
            )
            .unwrap();
        s.add_comment(&other.id, None, "マイクは 2 本").unwrap();
        s.add_attachment(&venue.id, None, "floor-plan.png", b"x")
            .unwrap();
        let find = |s: &Store, q: &str| -> Vec<Id> {
            s.tasks(
                Scope::All,
                &TaskFilter {
                    query: Some(q.into()),
                    ..Default::default()
                },
            )
            .unwrap()
            .into_iter()
            .map(|t| t.id)
            .collect()
        };
        assert_eq!(find(&s, "イベント"), [venue.id.clone()]);
        assert_eq!(find(&s, "jl1czvlt"), [venue.id.clone()]);
        assert_eq!(find(&s, "マイク"), [other.id.clone()]);
        assert_eq!(find(&s, "GEAR"), [other.id.clone()]);
        assert_eq!(find(&s, "協和 マイク"), [other.id.clone()]);
        assert_eq!(find(&s, "floor-plan"), [venue.id.clone()]);
        assert!(find(&s, "会場 マイク").is_empty());
        assert_eq!(find(&s, " ").len(), 2);
        // 担当者の名前を変えると、新しい名前で見つかる
        s.update_person(&jl1czvlt.id, "Og6x92br", "").unwrap();
        assert_eq!(find(&s, "og6x92br"), [venue.id.clone()]);
        assert!(find(&s, "jl1czvlt").is_empty());
        // 読み取りのみのキー（書き込みを止めた接続）でも、コメントの中まで探せる
        let found = s
            .read_only(|s| (find(s, "マイク"), find(s, "og6x92br")))
            .unwrap();
        assert_eq!(found, (vec![other.id.clone()], vec![venue.id.clone()]));
        // 画面の写しを読んだあとでも同じ
        s.inner_texts().unwrap();
        s.add_comment(&venue.id, None, "が起ること").unwrap();
        assert_eq!(
            s.read_only(|s| find(s, "起ること")).unwrap(),
            [venue.id.clone()]
        );
    }

    #[test]
    fn index_rebuilds_only_what_changed() {
        let mut s = Store::open_in_memory().unwrap();
        let jl1czvlt = s.create_person("Jl1czvlt", false).unwrap();
        let a = s.create_task(None, &draft("a")).unwrap();
        let mut b_draft = draft("b");
        b_draft.assignee_ids = vec![jl1czvlt.id.clone()];
        let b = s.create_task(None, &b_draft).unwrap();
        let mut index = Index::default();
        let read = |s: &Store, index: &mut Index| {
            let people = s.people().unwrap();
            let name = |id: &str| {
                people
                    .iter()
                    .find(|p| p.id == id)
                    .map_or_else(String::new, |p| p.name.clone())
            };
            let tasks = s.all_tasks().unwrap();
            let texts = index.texts(
                &tasks,
                &s.inner_texts().unwrap(),
                people_key(&people),
                &name,
            );
            (tasks, texts)
        };
        let (tasks, first) = read(&s, &mut index);
        let at = |tasks: &crate::Tasks, id: &str| tasks.iter().position(|t| t.id == id).unwrap();
        // 何も変わっていなければ、同じものを返す
        let (_, again) = read(&s, &mut index);
        assert!(Arc::ptr_eq(&first, &again));
        // コメントを書いたタスクだけが変わる
        s.add_comment(&a.id, None, "メモ").unwrap();
        let (tasks2, second) = read(&s, &mut index);
        assert!(second[at(&tasks2, &a.id)].contains("メモ"));
        assert!(Arc::ptr_eq(
            &first[at(&tasks, &b.id)],
            &second[at(&tasks2, &b.id)]
        ));
        // 担当者の名前を変えると、作り直す
        s.update_person(&jl1czvlt.id, "Og6x92br", "").unwrap();
        let (tasks3, third) = read(&s, &mut index);
        assert!(third[at(&tasks3, &b.id)].contains("og6x92br"));
        assert!(!third[at(&tasks3, &b.id)].contains("jl1czvlt"));
    }
}
