//! AI の返事の中の issue と PR（「issue #3851」「PR #1468」「ha5ppzohjmvae9xd#2604」）のチップ。
//!
//! 題・URL 欄・説明に同じ issue や PR があるタスクがあれば、そのタスクを開く。なければ、会話に出てきた
//! リンクか、分かっているリポジトリから GitHub のページを作り、アプリ内ブラウザで開く。どちらも
//! 分からないものは、書いてある文のまま。

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::base::TestSupportExt;
use gpui_kit::component::text::{
    markdown_ast, InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin,
};
use gpui_kit::component::ActiveTheme;
use gpui_kit::{
    div, px, App, InteractiveElement, ParentElement, SharedString, StatefulInteractiveElement,
    Styled, WeakEntity, Window,
};
use malakt_ai::github;
use malakt_core::issueref::{self, Kind, Ref};

use crate::feel;
use crate::render::app_icon;
use crate::state::MainView;

const NAME: &str = "ref-chip";

/// チップの幅の上限。長いものは「…」で切る。
const MAX_WIDTH: f32 = 320.;

const HOST: &str = "https://github.com/";

/// タスクや会話に書いてあった issue と PR。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub owner: Option<String>,
    pub repo: Option<String>,
    pub kind: Option<Kind>,
    pub number: u64,
    /// 書いてあったタスク。
    pub task: Option<String>,
    /// GitHub のページ。題に書いてあっただけのものはない。
    pub url: Option<String>,
}

/// チップの行き先を探す元。
#[derive(Debug, Default, Clone)]
pub(crate) struct Index {
    pub entries: Vec<Entry>,
    /// 分かっているリポジトリ（owner と repo）。
    pub repos: Vec<(String, String)>,
    /// この会話に出てきたリポジトリ。リポジトリを書いていない「issue #12」の行き先にする。
    pub talked: Vec<(String, String)>,
}

/// 文の中の GitHub のリンク（全部）。
fn github_links(text: &str) -> Vec<(github::Link, String)> {
    let mut links = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(HOST) {
        let candidate = &rest[start..];
        let end = candidate
            .find(|c: char| !c.is_ascii_graphic() || "<>\"'()[]{}`".contains(c))
            .unwrap_or(candidate.len());
        let url = candidate[..end].trim_end_matches(['.', ',', ';', ':', '!']);
        if let Some(link) = github::parse_link(url) {
            links.push((link, url.to_owned()));
        }
        rest = &candidate[end.max(HOST.len())..];
    }
    links
}

fn entry_of(link: &github::Link, url: &str, task: Option<&str>) -> Option<Entry> {
    let (kind, number) = match link.kind {
        github::Kind::Issue(n) => (Kind::Issue, n),
        github::Kind::Pull(n) => (Kind::Pull, n),
        _ => return None,
    };
    Some(Entry {
        owner: Some(link.owner.clone()),
        repo: Some(link.repo.clone()),
        kind: Some(kind),
        number,
        task: task.map(str::to_owned),
        url: Some(url.split(['?', '#']).next().unwrap_or(url).to_owned()),
    })
}

fn add_repo(repos: &mut Vec<(String, String)>, owner: &str, repo: &str) {
    if !repos
        .iter()
        .any(|(o, r)| o.eq_ignore_ascii_case(owner) && r.eq_ignore_ascii_case(repo))
    {
        repos.push((owner.to_owned(), repo.to_owned()));
    }
}

/// タスクの題・URL 欄・説明にある issue と PR。題は「ha5ppzohjmvae9xd PR #5937（…）」のような書き方も読む。
pub(crate) fn task_entries(task: &malakt_core::Task, out: &mut Index) {
    add_task(&task.id, &task.title, &task.urls, &task.description, out);
}

fn add_task(id: &str, title: &str, urls: &[String], description: &str, out: &mut Index) {
    for text in urls.iter().map(String::as_str).chain([description]) {
        for (link, url) in github_links(text) {
            add_repo(&mut out.repos, &link.owner, &link.repo);
            out.entries.extend(entry_of(&link, &url, Some(id)));
        }
    }
    for found in issueref::find(title) {
        if let (Some(owner), Some(repo)) = (&found.owner, &found.repo) {
            add_repo(&mut out.repos, owner, repo);
        }
        out.entries.push(Entry {
            owner: found.owner,
            repo: found.repo,
            kind: found.kind,
            number: found.number,
            task: Some(id.to_owned()),
            url: None,
        });
    }
}

/// 会話の文に出てきた GitHub のリンクとリポジトリを足す。
pub(crate) fn add_talk(text: &str, out: &mut Index) {
    for (link, url) in github_links(text) {
        add_repo(&mut out.repos, &link.owner, &link.repo);
        add_repo(&mut out.talked, &link.owner, &link.repo);
        out.entries.extend(entry_of(&link, &url, None));
    }
    for found in issueref::find(text) {
        if let (Some(owner), Some(repo)) = (&found.owner, &found.repo) {
            add_repo(&mut out.repos, owner, repo);
            add_repo(&mut out.talked, owner, repo);
        }
    }
}

thread_local! {
    /// すべてのタスクから作った元。タスクの写しが変わったときだけ作り直す。
    static TASKS: RefCell<Option<(malakt_core::Tasks, Rc<Index>)>> = const { RefCell::new(None) };
}

/// すべてのタスクから作った元。
pub(crate) fn tasks_index(store: &malakt_core::Store) -> Rc<Index> {
    let Ok(tasks) = store.all_tasks() else {
        // 読めないときは、タスクへのチップを出さない（GitHub のページへのチップは出る）
        return Rc::default();
    };
    TASKS.with_borrow_mut(|cached| {
        if let Some((seen, index)) = cached.as_ref() {
            if std::sync::Arc::ptr_eq(seen, &tasks) {
                return index.clone();
            }
        }
        let mut index = Index::default();
        for task in tasks.iter() {
            task_entries(task, &mut index);
        }
        let index = Rc::new(index);
        *cached = Some((tasks, index.clone()));
        index
    })
}

fn same(a: &Option<String>, b: &str) -> bool {
    a.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(b))
}

/// 1 つの行き先。`(リポジトリの名前から含めるか, リンク)`。
pub(crate) fn resolve(found: &Ref, tasks: &Index, talk: &Index) -> Option<(bool, String)> {
    let all = || tasks.entries.iter().chain(&talk.entries);
    let repos = || tasks.repos.iter().chain(&talk.repos);
    // リポジトリの名前に見えた言葉が、知っているリポジトリか
    let known = found.repo.as_deref().is_some_and(|name| {
        repos().any(|(_, r)| r.eq_ignore_ascii_case(name)) || all().any(|e| same(&e.repo, name))
    });
    let named = found.repo.is_some() && known;
    if found.repo.is_some() && !known && found.start == found.bare_start {
        // 「repo#12」のリポジトリが分からない
        return None;
    }
    let (owner, repo) = if named {
        (found.owner.as_deref(), found.repo.as_deref())
    } else {
        (None, None)
    };
    // 合うものと、その近さ（小さいほど近い）
    let rank = |e: &Entry| -> Option<u8> {
        if e.number != found.number {
            return None;
        }
        let mut rank = 0;
        match (repo, &e.repo) {
            (Some(want), Some(_)) if !same(&e.repo, want) => return None,
            (Some(_), None) => rank += 1,
            _ => {}
        }
        if let (Some(want), Some(have)) = (owner, &e.owner) {
            if !want.eq_ignore_ascii_case(have) {
                return None;
            }
        }
        if let (Some(want), Some(have)) = (found.kind, e.kind) {
            if want != have {
                rank += 2;
            }
        }
        Some(rank)
    };
    let best = |with_task: bool| -> Vec<&Entry> {
        let ranked: Vec<(u8, &Entry)> = all()
            .filter(|e| e.task.is_some() == with_task && (with_task || e.url.is_some()))
            .filter_map(|e| rank(e).map(|r| (r, e)))
            .collect();
        let Some(min) = ranked.iter().map(|(r, _)| *r).min() else {
            return Vec::new();
        };
        ranked
            .into_iter()
            .filter(|(r, _)| *r == min)
            .map(|(_, e)| e)
            .collect()
    };
    let with_task = best(true);
    if let Some(first) = with_task.first() {
        let id = first.task.as_deref()?;
        if with_task.iter().any(|e| e.task.as_deref() != Some(id)) {
            // いくつものタスクに当たるものは、どれか分からない
            return None;
        }
        return Some((named, format!("{}{id}", issueref::TASK)));
    }
    let pages = best(false);
    if let Some(first) = pages.first() {
        let url = first.url.as_deref()?;
        if pages.iter().any(|e| e.url.as_deref() != Some(url)) {
            return None;
        }
        return Some((named, format!("{}{url}", issueref::WEB)));
    }
    // 書いてあったことがないものは、リポジトリが 1 つに決まるときだけページを作る
    let (owner, repo) = match (owner, repo) {
        (Some(owner), Some(repo)) => (owner.to_owned(), repo.to_owned()),
        (None, Some(repo)) => {
            let mut owners: Vec<&String> = repos()
                .filter(|(_, r)| r.eq_ignore_ascii_case(repo))
                .map(|(o, _)| o)
                .collect();
            owners.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
            match owners.as_slice() {
                [owner] => ((*owner).clone(), repo.to_owned()),
                _ => return None,
            }
        }
        _ => match talk.talked.as_slice() {
            [(owner, repo)] => (owner.clone(), repo.clone()),
            _ => return None,
        },
    };
    let path = match found.kind {
        Some(Kind::Pull) => "pull",
        _ => "issues",
    };
    Some((
        named,
        format!(
            "{}{HOST}{owner}/{repo}/{path}/{}",
            issueref::WEB,
            found.number
        ),
    ))
}

/// チップの行き先。
enum Target {
    Task(String),
    Web(String),
}

pub(crate) struct RefChip {
    pub main: Option<WeakEntity<MainView>>,
}

impl MarkdownPlugin for RefChip {
    fn name(&self) -> &str {
        NAME
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        _cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Link(link) = node else {
            return None;
        };
        let target = if let Some(id) = link.url.strip_prefix(issueref::TASK) {
            if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
                return None;
            }
            Target::Task(id.to_owned())
        } else {
            let url = link.url.strip_prefix(issueref::WEB)?;
            github::parse_link(url)?;
            Target::Web(url.to_owned())
        };
        let written = crate::task_chip::label(&link.children);
        Some(MarkdownNode::new(NAME, target).text(written))
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let target = node.data::<Target>()?;
        let written: SharedString = node.as_text().to_owned().into();
        let (icon, tip): (&str, SharedString) = match target {
            Target::Task(id) => {
                // 消したタスクはチップにせず、書いてある文のまま出す
                let title = crate::db::shared(cx).read(cx).store.task(id).ok()?.title;
                ("list-todo", title.into())
            }
            Target::Web(url) => ("github", url.clone().into()),
        };
        let theme = cx.theme();
        let at = node.source_range().map_or(0, |range| range.start);
        let primary = theme.primary;
        let chip = div()
            .id((NAME, at))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .max_w(px(MAX_WIDTH))
            .h(context.line_height())
            .px_1p5()
            .rounded(feel::md())
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(app_icon(icon).size_3p5().flex_none())
            .child(div().min_w_0().truncate().child(written))
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
            });
        let element = match target {
            Target::Task(id) => {
                let (id, main) = (id.clone(), self.main.clone());
                chip.cursor_pointer()
                    .hover(move |s| s.border_color(primary))
                    .on_click(move |_, window, cx| {
                        // 別ウィンドウのチャットと bots のウィンドウでは、メインのウィンドウで開く
                        crate::in_main(main.as_ref(), window, cx, |main, window, cx| {
                            main.open_panel(&id, window, cx)
                        });
                    })
            }
            Target::Web(url) => {
                let url = url.clone();
                chip.cursor_pointer()
                    .hover(move |s| s.border_color(primary))
                    .on_click(move |_, window, cx| crate::browser::open(&url, window, cx))
            }
        };
        Some(InlineElement::new(element.test_support()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(tasks: &[(&str, &str, &[&str])]) -> Index {
        let mut index = Index::default();
        for (id, title, urls) in tasks {
            let urls: Vec<String> = urls.iter().map(|u| u.to_string()).collect();
            add_task(id, title, &urls, "", &mut index);
        }
        index
    }

    fn go(text: &str, tasks: &Index, talk: &Index) -> Vec<(String, String)> {
        issueref::find(text)
            .iter()
            .filter_map(|r| {
                let (named, url) = resolve(r, tasks, talk)?;
                let start = if named { r.start } else { r.bare_start };
                Some((text[start..r.end].to_owned(), url))
            })
            .collect()
    }

    #[test]
    fn refs_open_the_task_that_has_them() {
        let tasks = index(&[
            ("T1", "ha5ppzohjmvae9xd PR #5937（perf: 子孫のた）", &[][..]),
            (
                "T2",
                "うと決意したわ",
                &["https://github.com/v45vilpg/ha5ppzohjmvae9xd/issues/3851"],
            ),
            (
                "T3",
                "sandbox",
                &["https://github.com/v45vilpg/dltnp3tacspdr749/pull/54"],
            ),
        ]);
        let talk = Index::default();
        assert_eq!(
            go(
                "ha5ppzohjmvae9xd PR #5937 と issue #3851、dltnp3tacspdr749 PR #54",
                &tasks,
                &talk
            ),
            [
                (
                    "ha5ppzohjmvae9xd PR #5937".into(),
                    "malakt-mahoz://ref/task/T1".into()
                ),
                ("issue #3851".into(), "malakt-mahoz://ref/task/T2".into()),
                (
                    "dltnp3tacspdr749 PR #54".into(),
                    "malakt-mahoz://ref/task/T3".into()
                ),
            ]
        );
        // 題に「ha5ppzohjmvae9xd PR #5937」と書いたタスクは、「ha5ppzohjmvae9xd#5937」でも当たる
        assert_eq!(
            go("ha5ppzohjmvae9xd#5937", &tasks, &talk),
            [(
                "ha5ppzohjmvae9xd#5937".into(),
                "malakt-mahoz://ref/task/T1".into()
            )]
        );
    }

    #[test]
    fn refs_without_a_task_open_the_github_page() {
        let tasks = index(&[(
            "T1",
            "a",
            &["https://github.com/v45vilpg/ha5ppzohjmvae9xd/issues/1"],
        )]);
        let mut talk = Index::default();
        // リポジトリの名前から owner が分かる
        assert_eq!(
            go(
                "ha5ppzohjmvae9xd#2604 と ha5ppzohjmvae9xd PR #8",
                &tasks,
                &talk
            ),
            [
                (
                    "ha5ppzohjmvae9xd#2604".into(),
                    "malakt-mahoz://ref/web/https://github.com/v45vilpg/ha5ppzohjmvae9xd/issues/2604"
                        .into()
                ),
                (
                    "ha5ppzohjmvae9xd PR #8".into(),
                    "malakt-mahoz://ref/web/https://github.com/v45vilpg/ha5ppzohjmvae9xd/pull/8"
                        .into()
                ),
            ]
        );
        // リポジトリの分からない「issue #5」は、会話のリポジトリが 1 つのときだけ
        assert!(go("issue #5", &tasks, &talk).is_empty());
        add_talk(
            "gh で https://github.com/v45vilpg/web/pull/9 く自覚する",
            &mut talk,
        );
        assert_eq!(
            go("issue #5 と PR #9", &tasks, &talk),
            [
                (
                    "issue #5".into(),
                    "malakt-mahoz://ref/web/https://github.com/v45vilpg/web/issues/5".into()
                ),
                (
                    "PR #9".into(),
                    "malakt-mahoz://ref/web/https://github.com/v45vilpg/web/pull/9".into()
                ),
            ]
        );
        // 知らない名前はリポジトリとして読まない
        assert!(go("unknown#3", &tasks, &talk).is_empty());
        assert_eq!(
            go("the PR #9", &tasks, &talk),
            [(
                "PR #9".into(),
                "malakt-mahoz://ref/web/https://github.com/v45vilpg/web/pull/9".into()
            )]
        );
    }

    #[test]
    fn a_number_on_two_tasks_is_left_as_text() {
        let tasks = index(&[
            ("T1", "a", &["https://github.com/v45vilpg/one/issues/3"]),
            ("T2", "b", &["https://github.com/v45vilpg/two/issues/3"]),
        ]);
        let talk = Index::default();
        assert!(go("issue #3", &tasks, &talk).is_empty());
        assert_eq!(
            go("two issue #3", &tasks, &talk),
            [("two issue #3".into(), "malakt-mahoz://ref/task/T2".into())]
        );
    }
}
