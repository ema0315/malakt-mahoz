//! AI bot の状態と進行。すべてのウィンドウで 1 つを共有する。描画は `ai_view` にある。
//!
//! API キーを保存して送信するまで、通信はしない。

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::*;
use malakt_ai::ansi;
use malakt_ai::chatgpt;
use malakt_ai::files::{FilePart, Shelf};
use malakt_ai::forge;
use malakt_ai::github::{self, Link};
use malakt_ai::keys::{self, KeyStore, Source};
use malakt_ai::local::{self, Lack, Server};
use malakt_ai::provider::{self, CatalogModel, Compat, Endpoint, Shape};
use malakt_ai::shell::{self, Shell, Spec};
use malakt_ai::slack;
use malakt_ai::watch;
use malakt_ai::wire::{self, Media, Reply, ToolCall, Turn, Wire};
use malakt_ai::{clip_tail, tools, Effort, Provider, MAX_TOOL_OUTPUT_CHARS};
use malakt_core::bots::AiBot;
use serde_json::Value;

use crate::db::{self, Db};

pub mod mirror;
pub use mirror::Cmd;

/// シェルの表示に残す行数。超えたら、少したまってからまとめて前を捨てる（[`Session::push_shell`]）。
const MAX_SHELL_LINES: usize = 4000;
/// 自分で入力したコマンドの履歴の数。
const MAX_HISTORY: usize = 200;
/// 定期チェックで 1 回に見に行くリンクの数。
const MAX_WATCH_LINKS: usize = 50;
/// AI に渡す、リンク 1 つあたりの中身の文字数（タスクを整えるとき）。
const MAX_WATCH_CHARS: usize = 4000;
/// 定期チェックの間隔として選べる分数。
pub const WATCH_MINUTES: [u32; 5] = [60, 180, 360, 720, 1440];
/// 定期チェックの時刻になったかを見る間隔。眠っていた PC が起きたときも、すぐに気づく。
const WATCH_TICK: std::time::Duration = std::time::Duration::from_secs(60);
/// 最後に定期チェックを始めた時刻（UNIX 秒）を保存する設定の名前。起動し直しても間隔を数え続ける。
const WATCH_LAST_SETTING: &str = "ai.watch.last";

/// `gh` や Slack CLI で読めなかったリンクを、アプリ内ブラウザで読むか（"1" がオン）。
const BROWSER_LINKS_SETTING: &str = "ai.links.browser";
const SLACK_BROWSER_SETTING: &str = "ai.links.slack_browser";
/// 定期チェックで進展を見つけたときに AI に渡す、最初の指示。
pub const DEFAULT_WATCH_INSTRUCTION: &str = "issue とプルリクエストの進展を、関連するタスクにコメントで要約してください。\
誰が何をしたか（自分のレビューやコメントと、ほかの人の返信・レビュー・コミット）、決まったこと、次にすることを短く書いてください。\
未完了のタスクで、issue がクローズされていたりプルリクエストがマージされていたりしたら、タスクを完了にしてください。";

/// 定期チェック（GitHub・GitLab・Bitbucket・Gitea / Forgejo・Azure DevOps の issue とプルリクエスト）の設定。
/// 標準はオンで 24 時間ごと（API キーがなければ動かない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watch {
    pub enabled: bool,
    pub minutes: u32,
    /// 変化を見つけたときに AI に渡す指示。
    pub instruction: String,
}

impl Default for Watch {
    fn default() -> Self {
        Self {
            enabled: true,
            minutes: 1440,
            instruction: DEFAULT_WATCH_INSTRUCTION.to_owned(),
        }
    }
}

/// 定期チェックで見に行くリンク。
#[derive(Debug, Clone, PartialEq)]
enum Watched {
    GitHub(Link),
    /// GitLab・Bitbucket・Gitea / Forgejo・Azure DevOps の issue・プルリクエスト・作業項目
    Forge(forge::Link),
}

impl Watched {
    fn url(&self) -> String {
        match self {
            Self::GitHub(link) => link.url(),
            Self::Forge(link) => link.url(),
        }
    }
}

/// 定期チェックで見に行くリンクと、それが書かれているタスク（ID とタイトル）。
type WatchTarget = (Watched, Vec<(String, String)>);

/// 未完了のタスクに書かれている issue とプルリクエストのリンク（GitHub と、ほかの Git ホスティング）を集める
/// （[`MAX_WATCH_LINKS`] 個まで）。数が多いときは、最近書き換えたタスクのリンクを先に見る。
fn watch_targets(store: &malakt_core::Store) -> Result<Vec<WatchTarget>, String> {
    let filter = malakt_core::TaskFilter {
        open_only: true,
        ..Default::default()
    };
    let mut tasks = store
        .tasks(malakt_core::Scope::All, &filter)
        .map_err(|e| format!("タスクを読めませんでした: {e}"))?;
    tasks.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
    let mut targets: Vec<WatchTarget> = Vec::new();
    for task in tasks {
        let text = link_text(&task);
        let links = github::find_links(&text)
            .into_iter()
            .filter(|link| matches!(link.kind, github::Kind::Issue(_) | github::Kind::Pull(_)))
            .map(Watched::GitHub)
            .chain(
                forge::find_links(&text)
                    .into_iter()
                    .filter(forge::Link::watchable)
                    .map(Watched::Forge),
            );
        for link in links {
            let entry = (task.id.clone(), task.title.clone());
            match targets.iter().position(|(l, _)| *l == link) {
                Some(ix) => {
                    if !targets[ix].1.contains(&entry) {
                        targets[ix].1.push(entry);
                    }
                }
                None if targets.len() < MAX_WATCH_LINKS => targets.push((link, vec![entry])),
                None => {}
            }
        }
    }
    Ok(targets)
}

/// 表示の状態（開いているか、別ウィンドウか、シェルの場所）を保存する設定の名前。
const UI_SETTING: &str = "ai.ui";
/// 表示の状態の形の版。
const UI_VERSION: u64 = 2;
/// 会話を保存する設定の名前。
const CHAT_SETTING: &str = "ai.chat";
/// 保存する会話の大きさ（AI に送る分）と、画面に出す行の数。
const MAX_SAVED_CHAT_BYTES: usize = 200_000;
const MAX_SAVED_ITEMS: usize = 200;

#[derive(Default)]
struct SavedUi {
    open: bool,
    chat_window: bool,
    shell: String,
    chat_width: Option<f32>,
    shell_width: Option<f32>,
    chats_hidden: bool,
    bounds: [Option<[f32; 4]>; 2],
    panes: Option<String>,
}

/// 右に置くチャットとシェルの、最初の幅と選べる範囲（拡大率を掛ける前の値）。
/// 会話の一覧。今の会話の ID も入れる。
/// サービスの一覧にあった、モデルの表示名（ID ごと）。
const MODEL_NAMES_SETTING: &str = "ai.model_names";
/// モデルごとに選んだ考える深さ。`{"claude:claude-fable-5-2": "low"}` の形。「標準」は入れない
const EFFORTS_SETTING: &str = "ai.efforts";
/// 前の版の、すべてのモデルで共通の考える深さ。読んだら今のモデルのものとして移す
const LEGACY_EFFORT_SETTING: &str = "ai.effort";
const MAX_MODEL_NAMES: usize = 300;
const CHATS_SETTING: &str = "ai.chats";
/// 最後に選んだ AI bot の ID。新しい会話は、この bot と話す。
const BOT_SETTING: &str = "ai.bot";
/// bot ごとに使う AI。`{"<bot の ID>": {"provider": "claude", "model": "…", "effort": "low"}}`。
const BOT_AI_SETTING: &str = "ai.bot.ai";
/// ルーティンごとに使う AI。選んでいないルーティンは入れない（その bot の AI で動く）。
const ROUTINE_AI_SETTING: &str = "ai.routine.ai";
/// アプリが自動で始めた AI の実行の記録。
const RUNS_SETTING: &str = "ai.runs";
/// 残しておく会話の数。超えたら、古いものから消す。
pub const MAX_CHATS: usize = 30;
/// 残しておく実行の記録の数。
pub const MAX_RUNS: usize = 50;
const MAX_RUN_ITEMS: usize = 30;
const MAX_RUN_CHARS: usize = 2000;
const MAX_TITLE_CHARS: usize = 40;

/// bot の毎日の声かけで、bot に送るメッセージ。
pub const CHECK_IN_PROMPT: &str = "毎日の声かけの時間です。今日と明日が期限のタスク、期限を過ぎたタスク、\
進んでいないタスクをツールで読み、ユーザーに今日伝えたいことを 3 文までで書いてください。\
タスクは変えず、したほうがよいことは「〜しましょうか」と提案してください。ユーザーが答えたら、この会話で実行します。";

/// bot の毎日の声かけの会話の題。会話の中にも、送った指示の代わりにこれを出す。
pub const CHECK_IN_TITLE: &str = "毎日の声かけ";

/// bot の声かけを最後にした日（`YYYY-MM-DD`）を覚える設定の鍵。
fn check_in_key(bot: &str) -> String {
    format!("ai.bot.check_in.{bot}")
}

/// bot を `day`（手元の日付）に変えたか。
fn changed_on(bot: &malakt_core::bots::AiBot, day: &str) -> bool {
    chrono::DateTime::from_timestamp_millis(bot.updated_at)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d")
                .to_string()
        })
        .is_some_and(|d| d == day)
}

/// 振り分け役への指示。
const ROUTE_PROMPT: &str = "あなたは、タスク管理アプリの AI bot の振り分け役です。\n\
ユーザーは AI と話している途中で、AI が答え終わる前に次のメッセージを送りました。\n\
次のメッセージが、AI が今していることを止めさせるもの（止めて、待って、それは違う、やり直して、取り消して）なら STOP、\n\
今の会話の続き（今の話題への追加、補足、質問）なら CONTINUE、\n\
今の会話と関係のない別の依頼なら NEW とだけ答えてください。\n\
ただし、次のメッセージが新しい依頼ではなく、直前に送って待っている発言の扱いを変える指示なら、\n\
別の会話（別スレッド、並列）でしてほしいという指示（「↑別スレッドがいいな」「さっきのは別でやって」）には MOVE_NEW、\n\
今の会話の続きにしてほしいという指示（「↑やっぱり続きで」「さっきのは同じ会話で」）には MOVE_CONTINUE と答えてください。\n\
移す発言が直前のものでないとき（「さっき貼ったリンクは別で」）は、待っている発言の [ ] の番号を MOVE_NEW 2 のように続けて書いてください。\n\
ほかのことは書かないでください。";

/// 振り分け役の MOVE_NEW / MOVE_CONTINUE に続けて書いた、移す発言の番号。
fn route_target(answer: &str) -> Option<u64> {
    let at = answer.find("MOVE")?;
    let digits: String = answer[at..]
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// 考え中に送られたメッセージの振り分け先。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    /// 今していることをすぐ止めて、このメッセージを送る。
    Stop,
    /// 答え終わってから、今の会話に送る。
    Continue,
    /// 並列の別の会話にする。
    New,
    /// このメッセージは送らずに、待っている発言の振り分けを直す。番号（送った順）がなければ、直前に送った発言。
    Move(Moved, Option<u64>),
}

/// 振り分けを直すときの、発言の移し先。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Moved {
    /// 並列の別の会話。
    Parallel,
    /// 今の会話の続き。
    Continue,
}

/// 「↑別スレッドがいいな」「さっきのは続きで」のように、直前に送った発言の振り分けを直すだけの発言なら、移し先を返す。
/// これは振り分け役に聞かずに、すぐ移す。
pub fn reroute(text: &str) -> Option<Moved> {
    const POINTERS: [&str; 11] = [
        "↑",
        "^",
        "さっきの",
        "先ほどの",
        "さきほどの",
        "直前の",
        "前の",
        "上の",
        "今の",
        "いまの",
        "やっぱ",
    ];
    const PARALLEL: [&str; 9] = [
        "別スレ",
        "別のスレ",
        "並列",
        "別の会話",
        "別会話",
        "別枠",
        "別チャット",
        "別のチャット",
        "別で",
    ];
    const CONTINUE: [&str; 8] = [
        "続き",
        "同じ会話",
        "同じスレ",
        "同じチャット",
        "この会話",
        "このスレ",
        "今の会話",
        "いまの会話",
    ];
    const NOT: [&str; 6] = ["じゃな", "ではな", "でな", "はやめ", "はなし", "は無し"];
    let cleaned: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    // 長い発言は、別スレッドの話が出てくる依頼かもしれないので、振り分け役に任せる
    if cleaned.chars().count() > 30 {
        return None;
    }
    // 先の言葉のうしろ（「別スレッド」の「ッド」は飛ばす）
    let after = |at: usize, word: &str| {
        let after = &cleaned[at + word.len()..];
        after.strip_prefix("ッド").unwrap_or(after)
    };
    let denied = |at: usize, word: &str| NOT.iter().any(|not| after(at, word).starts_with(not));
    // 「続きを書いて」は依頼なので、「続き」は「続きで」「続きにして」のように先として書いたものだけを数える
    let named = |at: usize, word: &str| {
        let after = after(at, word);
        word != "続き"
            || after.is_empty()
            || ["で", "に", "が", "と", "の方", "のほう"]
                .iter()
                .any(|tail| after.starts_with(tail))
    };
    let found = |words: &[&str]| -> Vec<(usize, bool)> {
        words
            .iter()
            .flat_map(|word| cleaned.match_indices(word))
            .map(|(at, word)| (at, denied(at, word), named(at, word)))
            .filter(|(_, denied, named)| *denied || *named)
            .map(|(at, denied, _)| (at, denied))
            .collect()
    };
    let (parallels, follows) = (found(&PARALLEL), found(&CONTINUE));
    // 「続きじゃなくて別スレッドで」の「続き」のように、打ち消した先は数えない。最後に書いた先にする
    let last = |all: &[(usize, bool)]| all.iter().filter(|(_, no)| !no).map(|(at, _)| *at).max();
    let (parallel, follow) = (last(&parallels), last(&follows));
    let corrected = parallels.iter().chain(&follows).any(|(_, no)| *no);
    let to = match (parallel, follow) {
        (Some(p), Some(c)) if c > p => Moved::Continue,
        (Some(_), _) => Moved::Parallel,
        (None, Some(_)) => Moved::Continue,
        (None, None) => return None,
    };
    // 「今の会話」は移し先の言葉なので、指している言葉には数えない
    let pointing = cleaned.replace("今の会話", "").replace("いまの会話", "");
    // 前の発言を指しているか、「〜じゃなくて」と直しているものだけ
    if !(corrected || POINTERS.iter().any(|word| pointing.contains(word))) {
        return None;
    }
    // 「さっきの別スレッドの内容を要約して」のような依頼は、振り分け役と AI に渡す。
    // 指す言葉・先の言葉・つなぎの言葉を除いて、何も残らない発言だけを、振り分けの直しにする
    const FILLERS: [&str; 62] = [
        "じゃなくて",
        "ではなくて",
        "じゃなく",
        "ではなく",
        "でなく",
        "はやめて",
        "はなしで",
        "は無しで",
        "お願いします",
        "おねがいします",
        "お願い",
        "おねがい",
        "ください",
        "下さい",
        "ほしい",
        "欲しい",
        "やっぱり",
        "やっぱ",
        "ごめん",
        "すみません",
        "いいかな",
        "いいな",
        "いい",
        "のほう",
        "の方",
        "にして",
        "として",
        "やって",
        "進めて",
        "動かして",
        "移して",
        "回して",
        "送って",
        "分けて",
        "して",
        "くれ",
        "頼む",
        "たのむ",
        "かな",
        "メッセージ",
        "発言",
        "依頼",
        "やつ",
        "それ",
        "これ",
        "あれ",
        "ッド",
        "の",
        "は",
        "が",
        "で",
        "に",
        "を",
        "も",
        "へ",
        "と",
        "な",
        "ね",
        "よ",
        "ー",
        "w",
        "ｗ",
    ];
    let mut rest: String = cleaned
        .chars()
        .filter(|c| !"、。，．,.!！?？…〜~・「」".contains(*c))
        .collect();
    // 長い言葉から先に除く（「別のスレ」より先に「の」を除かない）
    let mut words: Vec<&str> = PARALLEL
        .iter()
        .chain(&CONTINUE)
        .chain(&POINTERS)
        .chain(&FILLERS)
        .copied()
        .collect();
    words.sort_by_key(|word| std::cmp::Reverse(word.len()));
    for word in words {
        rest = rest.replace(word, " ");
    }
    rest.trim().is_empty().then_some(to)
}

/// 「ストップ」「止めて」のように、止めることだけを頼む発言か。
/// これは振り分け役に聞かずに、すぐ止める。
pub fn is_stop(text: &str) -> bool {
    const WORDS: [&str; 30] = [
        "ストップ",
        "すとっぷ",
        "stop",
        "止めて",
        "とめて",
        "止めろ",
        "止まって",
        "とまって",
        "止まれ",
        "やめて",
        "やめろ",
        "やめ",
        "中止",
        "中止して",
        "中断",
        "中断して",
        "キャンセル",
        "キャンセルして",
        "取り消し",
        "取り消して",
        "待って",
        "まって",
        "待った",
        "まった",
        "待て",
        "タンマ",
        "cancel",
        "abort",
        "halt",
        "wait",
    ];
    const BEFORE: [&str; 6] = ["ちょっと", "一旦", "いったん", "一回", "もう", "はい"];
    const AFTER: [&str; 7] = ["ください", "下さい", "くれ", "ほしい", "欲しい", "ね", "よ"];
    let lower = text.to_lowercase();
    let cleaned: String = lower
        .chars()
        .filter(|c| !c.is_whitespace() && !"!！。.、,〜~…・".contains(*c))
        .collect();
    let mut rest = cleaned.trim_end_matches('ー');
    // 「ちょっと待って」「ストップ！ストップ！」「止めてください」のように、止める言葉だけでできているか
    let mut found = false;
    while !rest.is_empty() {
        if let Some(cut) = BEFORE.iter().find_map(|head| rest.strip_prefix(head)) {
            rest = cut;
            continue;
        }
        // 長い言葉から先に合わせる（「やめ」より「やめて」）
        let word = WORDS
            .iter()
            .filter(|word| rest.starts_with(**word))
            .max_by_key(|word| word.len());
        let Some(word) = word else {
            return false;
        };
        found = true;
        rest = &rest[word.len()..];
        while let Some(cut) = AFTER.iter().find_map(|tail| rest.strip_prefix(tail)) {
            rest = cut;
        }
    }
    found
}

fn coordinator_key(provider: Provider) -> String {
    format!("ai.coordinator.{}", provider.as_str())
}

/// 考え中に送られて、今の会話の続きとして待っているメッセージ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queued {
    /// 送った順の番号。「↑」が指す、いちばん新しい発言を決める。
    seq: u64,
    pub text: String,
    place: String,
    attached: Vec<(String, SharedString)>,
    attached_workspaces: Vec<(String, SharedString)>,
    attached_comments: Vec<(String, SharedString)>,
    files: Vec<AttachedFile>,
    /// 送ったときに会話へ出した発言の、最初の行と最後の行（`items` の位置）。添えたもの・ファイル・発言の順に出す。
    /// bot に渡すときは、もう出さない。自動の実行の間に送った発言は会話に出さず、入力欄の上で待つので `None`。
    shown: Option<(usize, usize)>,
}

impl Queued {
    /// 送った順の番号。順番を入れ替えるときに、どの発言かを決める。
    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// 送ったときに会話へ出したか。出していない発言（自動の実行の間に送ったもの）は、入力欄の上で待つ。
    pub fn in_chat(&self) -> bool {
        self.shown.is_some()
    }
}

/// 考え中に送って会話に出した発言の、bot に渡すまでの様子（[`Session::waiting_at`]）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Waiting {
    /// 今の会話の続きか、並列の別の会話かを決めている。
    Routing,
    /// 今の会話の続きとして、ツールの実行の合間か答え終わるのを待っている（`queued` の位置）。
    Queued(usize),
    /// bot に渡す前に止めたので、送っていない。次のメッセージで、読んでいないことを bot に知らせる。
    Unread,
    /// 並列の別の会話に回した。`at` はその会話（並列の会話を持つ会話の `parallel` の位置）、
    /// `chat` は押すと開く会話の ID。`movable` なら、まだ止めて続きに戻せる。
    Parallel {
        at: usize,
        chat: String,
        title: SharedString,
        done: bool,
        movable: bool,
    },
}

/// 書き直して、まだ bot に送っていない発言。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Edit {
    /// 書き直した発言（`items` の位置）。
    ix: usize,
    /// bot が最後に読んだ文。
    old: String,
    new: String,
}

impl Edit {
    /// 書き直した発言のあとに添えて、bot に読み直してもらう文（チャットには出さない）。
    fn note(&self) -> String {
        format!(
            "\n\n（上は、ユーザーが前に送った発言を書き直したものです。書き直した発言を読み直して、答え直してください。前の発言をもとにした操作が、書き直した発言と合わないときは直してください。前の発言: 「{}」）",
            clip_chars(&self.old, MAX_EDIT_OLD_CHARS)
        )
    }
}

/// 入力欄に添えたファイル。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachedFile {
    /// 添えた順の番号。読み込みの結果を、同じものに戻すために使う。
    pub id: u64,
    pub name: SharedString,
    /// 読み込んだ中身。読み込み中は `None`。
    pub part: Option<FilePart>,
}

/// 会話に出す、添えて送ったタスク・ワークスペース・コメント。押すと開く。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownRef {
    pub kind: RefKind,
    pub id: String,
    /// 送ったときのタスクの題、ワークスペースの名前、コメントの本文の頭。
    pub name: SharedString,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RefKind {
    Task,
    Workspace,
    Comment,
}

impl RefKind {
    fn key(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::Workspace => "workspace",
            Self::Comment => "comment",
        }
    }

    fn from_key(key: Option<&str>) -> Self {
        match key {
            Some("workspace") => Self::Workspace,
            Some("comment") => Self::Comment,
            _ => Self::Task,
        }
    }
}

/// 会話に出す、送ったファイル。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownFile {
    pub name: SharedString,
    pub path: PathBuf,
    pub image: bool,
}

/// 送った発言の中身を、bot に知らせる言葉にする。文のない発言はファイルの名前。
fn sent_words(item: &Item) -> Option<String> {
    match item {
        Item::User(text) => Some(text.to_string()),
        Item::Files(files) if !files.is_empty() => Some(
            files
                .iter()
                .map(|f| f.name.as_ref())
                .collect::<Vec<_>>()
                .join("、"),
        ),
        _ => None,
    }
}

/// 送ったファイルを、会話に出す形にする。
fn shown_file(part: &FilePart) -> ShownFile {
    ShownFile {
        name: part.name.clone().into(),
        path: part.path.clone(),
        image: part.is_image(),
    }
}

/// 発言か返事に付いた、絵文字のリアクション。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reaction {
    pub emoji: SharedString,
    /// bot が付けた（`react_to_message`）。偽ならユーザーが付けた。
    pub by_bot: bool,
}

/// bot がユーザーの発言にリアクションを付けるツール。
const REACT_TOOL: &str = "react_to_message";
/// 選択肢を出すツール。選択肢は返事の下にボタンで出すので、ツールの行は出さない。
const CHOICE_TOOL: &str = "ask_choice";
/// 選択肢を、返事の本文のすぐ後ろでないところに出そうとしたときに返す失敗。ほかのツールと同じ返事で
/// 呼んだとき（ツールの結果と返事より先に出る）と、本文のない返事で呼んだとき（発言に答えないまま
/// 選択肢だけが出る）。
const CHOICE_NOT_AFTER_REPLY: &str = "ask_choice は、ユーザーの最後の発言に答える返事の本文のすぐ後ろにだけ出せます。選択肢は出していません。ほかのツールと同じ返事では呼ばず、ツールの結果を読んでから、ユーザーの発言に文で答える返事（質問には答え、作業には結果）を書き、その返事の最後に ask_choice だけを呼んでください。";

/// `ix` に置く選択肢を出せるか。選択肢は、本文のある bot の返事のすぐ後ろにだけ出せる。
/// ツールの行、ユーザーの発言、知らせのすぐ後ろには出せない（ツールの結果を読んだ返事や、
/// 発言への答えがないまま、選択肢だけが出る）。足すときも、画面に出すときも、押せるかを決める
/// ときも、これで確かめる。
pub fn choices_follow_reply(items: &[Item], ix: usize) -> bool {
    ix.checked_sub(1)
        .and_then(|before| items.get(before))
        .is_some_and(|item| matches!(item, Item::Assistant(text) if !text.trim().is_empty()))
}

/// 1 回に出せる選択肢の数と、1 つの長さ。
pub const MAX_CHOICES: usize = 4;
const MAX_CHOICE_CHARS: usize = 40;

/// リアクションを付けてから bot に知らせるまで。続けて付け外しする間は知らせない。
const REACTION_DELAY: std::time::Duration = std::time::Duration::from_secs(2);
/// リアクションを知らせるときに送る文（チャットには出さない）。
const REACTION_TURN: &str = "（ユーザーの発言ではなく、リアクションの知らせです。リアクションから、返事が足りない・違っている・分かりにくいと読めるとき（👎 🤔 ❓ 😢 など）だけ、短く答えてください。喜び・お礼・了解のリアクション（👍 ❤️ 😁 🙏 など）には、文章もリアクションも返さず、何も書かずに終えてください。）";
/// 書き直した発言を bot に送るときに、前の発言を何文字まで添えるか。
const MAX_EDIT_OLD_CHARS: usize = 400;
/// 1 つの発言に、ユーザーと bot がそれぞれ付けられるリアクションの数。
const MAX_REACTIONS: usize = 20;
/// エージェントの出力から会話の ID を探す行数。ID は最初のほうに出る。
const AGENT_ID_LINES: usize = 200;

/// 止めたときに、会話に出す文。
const STOPPED: &str = "中止しました。";
/// 実行時間を付けた「中止しました・3分12秒」の、時間の前まで。
const STOPPED_AFTER: &str = "中止しました・";

/// ユーザーが止めたときに会話に出す知らせ。1 秒以上動いていたら、実行時間を付ける。
fn stopped_notice(ms: Option<i64>) -> String {
    match ms.and_then(malakt_core::view::chat_elapsed_label) {
        Some(elapsed) => format!("{STOPPED_AFTER}{elapsed}"),
        None => STOPPED.into(),
    }
}

/// 「中止しました」の知らせを、文と実行時間に分ける。ほかの知らせは `None`。
pub fn stopped_parts(text: &str) -> Option<(&'static str, Option<&str>)> {
    if text == STOPPED {
        return Some((STOPPED, None));
    }
    let elapsed = text.strip_prefix(STOPPED_AFTER)?;
    Some(("中止しました", Some(elapsed)))
}
/// ユーザーが実行を止めたあと、次のメッセージに添えて AI に知らせる文。
const STOPPED_NOTE: &str =
    "ユーザーが、この前の依頼の実行を途中で止めました（会話には「中止しました。」と出ています）。\
     その依頼の発言と、止めるまでに読んだ中身やツールの結果は、この会話に残っています。\
     「さっきの」「読めてた？」のように前の依頼を指す発言には、それを読んで答えてください。";

/// 並列で動かしている、別の会話。
pub struct Parallel {
    pub session: Entity<Session>,
    pub title: SharedString,
    pub done: bool,
    pub error: Option<SharedString>,
    /// 頼んだときに開いていた会話。結果はこの会話に出す。
    origin: String,
    /// 結果を元の会話に出した。出したものは、入力欄の上には出さない。
    pub delivered: bool,
    /// 動かし始めた時刻と、終わった時刻。
    pub started: i64,
    pub ended: Option<i64>,
    /// アプリが始めた会話（声かけ・ルーティン）なら、終わったときに出す通知。
    after: Option<After>,
    /// ユーザーが送ったメッセージ。続きに移すときに使う。
    queued: Option<Queued>,
    /// この会話に指示を送って、返事を待っている bot（`ask_bot`）。答え終わったら、ここに返事を送る。
    asking: Vec<async_channel::Sender<Asked>>,
    /// 返事を待っている側がいなくなった（ユーザーが止めた）のを見張る。
    asking_watch: Vec<Task<()>>,
    /// 指示を送った bot の ID（`ask_bot`）。入力欄の上の行は、この bot と話している間に出す。
    asked_by: Option<String>,
    _watch: Subscription,
}

/// ペインに置いた bot の会話。ペインごとに別の会話を持ち、同時に動く。ペインを閉じても、
/// 答えている途中の会話は終わるまで続け、保存してから手放す。
pub struct Guest {
    pub session: Entity<Session>,
    /// この会話を出しているペインの数。
    views: usize,
    /// 保存してある会話。同じなら書き込まない。
    saved: (usize, usize, String),
    /// 写しで、同じ会話を指すほかの写し（写しが頼んだときに付けた名前のもの）。
    aliases: Vec<EntityId>,
    _watch: Subscription,
}

/// ほかの bot に送られた会話の確認を、頼んだ元の会話に出した結果。
enum Relayed {
    /// 元の会話で、もう許可されている（オート実行、「このチャットでは常に許可」）。
    Allowed,
    /// 元の会話に確認を出した。
    Asked,
    /// 元の会話は動いていない。頼まれた会話に出す。
    Here,
    /// 元の会話が、ほかの確認を出している。
    Busy,
}

/// ほかの bot に送った指示の返事。相手の会話をユーザーが止めたら `Err`。
type Asked = Result<ThreadResult, String>;

/// 並列の会話の結果。頼んだ元の会話に出す。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadResult {
    /// 並列の会話の ID。押すと、この会話を別ウィンドウで開く。
    pub chat: String,
    pub title: SharedString,
    /// 並列の会話の最後の返事。
    pub reply: SharedString,
    /// 失敗した理由。
    pub error: Option<SharedString>,
    /// かかった時間（ミリ秒）。
    pub ms: i64,
    /// 今の会話の bot に、もう知らせた。
    pub told: bool,
}

impl ThreadResult {
    /// 今の会話の bot に知らせる文。
    fn note(&self) -> String {
        match &self.error {
            Some(error) => format!(
                "並列の別の会話「{}」が失敗しました: {}",
                self.title,
                clip_chars(error, MAX_RESULT_NOTE_CHARS)
            ),
            None => format!(
                "並列の別の会話「{}」が終わりました。ユーザーは結果をこの会話で見ています。結果:\n{}",
                self.title,
                clip_chars(&self.reply, MAX_RESULT_NOTE_CHARS)
            ),
        }
    }
}

/// bot に知らせる、並列の会話の結果の長さの上限。
const MAX_RESULT_NOTE_CHARS: usize = 2000;
/// 結果を元の会話に出したあとも、別ウィンドウで続けられるように残しておく並列の会話の数。
const MAX_KEPT_PARALLEL: usize = 12;

impl Parallel {
    /// 動いている時間、または終わるまでにかかった時間（ミリ秒）。
    pub fn elapsed(&self, now: i64) -> i64 {
        (self.ended.unwrap_or(now) - self.started).max(0)
    }

    /// 今の会話の続きに移せるか（ユーザーが送って、まだ動いているもの）。
    pub fn movable(&self) -> bool {
        !self.done && self.queued.is_some()
    }

    /// 頼んだ元の会話の ID。続きに移すと、この会話の続きになる。
    pub fn origin(&self) -> &str {
        &self.origin
    }
}

/// アプリが始めた並列の会話。終わったら通知を出す。
#[derive(Debug, Clone, PartialEq, Eq)]
enum After {
    /// bot の毎日の声かけ。持つのは bot の名前。読むだけのツールを使う。
    CheckIn(String),
    /// bot のルーティン。
    Routine {
        bot: String,
        name: String,
        /// 実行するワークスペース。
        workspace: Option<String>,
    },
    /// bot に向けて書いたタスクのコメント。bot はコメントで答える。
    Comment(CommentCall),
}

/// bot に渡したタスクのコメント（[`malakt_core::botcall`]）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CommentCall {
    /// bot の名前。
    pub bot: String,
    pub task: String,
    /// タスクの題。
    pub title: String,
    pub comment: String,
    /// 名前で呼んだか。偽なら bot のコメントのすぐあとに書いたコメントで、bot が自分あてかを決める。
    pub named: bool,
    /// タスクのワークスペース。
    pub workspace: Option<String>,
}

impl After {
    /// 会話の題と、会話の中で送った指示の代わりに出す文。
    fn title(&self) -> String {
        match self {
            After::CheckIn(_) => CHECK_IN_TITLE.to_owned(),
            After::Routine { name, .. } => format!("ルーティン「{name}」"),
            After::Comment(call) => format!("「{}」のコメント", call.title),
        }
    }

    /// 通知の 1 行目。`failed` は失敗したとき。
    fn notice(&self, failed: bool) -> String {
        match (self, failed) {
            (After::CheckIn(bot), false) => format!("{bot} から"),
            (After::CheckIn(bot), true) => format!("{bot} の声かけに失敗しました"),
            (After::Routine { bot, name, .. }, false) => format!("{bot} のルーティン「{name}」"),
            (After::Routine { bot, name, .. }, true) => {
                format!("{bot} のルーティン「{name}」に失敗しました")
            }
            (After::Comment(call), false) => {
                format!("{} が「{}」のコメントに答えました", call.bot, call.title)
            }
            (After::Comment(call), true) => {
                format!(
                    "{} が「{}」のコメントに答えられませんでした",
                    call.bot, call.title
                )
            }
        }
    }
}

/// bot のコメントのすぐあとに書かれたコメントが、その bot に向けたものでなかったときの bot の答え。
const NOT_FOR_ME: &str = "NONE";

/// bot に向けて書いたタスクのコメントを、bot に送るメッセージ。コメントとタスクは添えて渡す。
fn comment_prompt(task: &str, thread: Option<&str>, named: bool) -> String {
    let reply = thread
        .map(|root| format!("、reply_to: {root}"))
        .unwrap_or_default();
    let mut text = format!(
        "タスクのコメントで、ユーザーがあなたに話しかけました（アプリが、そのコメントを添えて渡しています）。\
         添えたコメントが、ユーザーからあなたへの指示です。添えたタスクの説明とコメントの流れも読んでください。\
         聞き返さずに実行してください。終わったら、答えと結果を add_comment でこのタスク（task_id: {task}{reply}）に\
         コメントしてください。チャットには、したことを 1 文で書いてください。"
    );
    if !named {
        text.push_str(&format!(
            "\nこのコメントは、あなたがこのタスクに書いたコメントのすぐあとに書かれましたが、あなたへの返事や指示とは限りません。\
             あなたに向けたものでなければ、何もせず、コメントも書かずに {NOT_FOR_ME} とだけ答えてください。"
        ));
    }
    text
}

/// bot が、渡したコメントを自分あてではないと答えたか。
fn not_for_me(reply: &str) -> bool {
    reply
        .trim()
        .trim_matches(|c: char| c.is_ascii_punctuation() || "。．".contains(c))
        .eq_ignore_ascii_case(NOT_FOR_ME)
}

/// ルーティンで bot に送るメッセージ。
fn routine_prompt(name: &str, prompt: &str) -> String {
    format!(
        "ルーティン「{name}」の時間です（アプリが時刻どおりに始めました）。ユーザーは見ていないので、\
         質問せずに最後まで実行してください。コマンドの実行（run_shell）とエージェントへの依頼\
         （run_agent）は、確認なしで実行できます。削除はできません。終わったら、したことを 3 文までで書いてください。\n\n{prompt}"
    )
}

fn chat_key(id: &str) -> String {
    format!("ai.chat.{id}")
}

/// 一覧に出す会話。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatInfo {
    pub id: String,
    pub title: SharedString,
    /// この会話を始めたタスク。
    pub task: Option<String>,
    /// この会話の AI bot。前の版の会話にはない（メインの bot と話したものにする）。
    pub bot: Option<String>,
    pub updated: i64,
    /// 最後の発言の 1 行目。一覧の題の下に出す。前の版の会話にはない。
    pub preview: SharedString,
}

/// 一覧に出す、最後の発言（ユーザーか bot）の 1 行目。
const MAX_PREVIEW_CHARS: usize = 80;
fn chat_preview(items: &[Item]) -> SharedString {
    items
        .iter()
        .rev()
        .find_map(|item| match item {
            Item::User(text) | Item::Assistant(text) => text
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(|line| clip_chars(line, MAX_PREVIEW_CHARS)),
            _ => None,
        })
        .unwrap_or_default()
        .into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunKind {
    Arrange,
    Track,
    Watch,
    /// 繰り返しのタスクの回を作ったときに、AI に頼んだこと。
    Repeat,
}

impl RunKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Arrange => "タスクの整理",
            Self::Track => "コメントからの更新",
            Self::Watch => "定期チェック",
            Self::Repeat => "定期実行",
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Arrange => "arrange",
            Self::Track => "track",
            Self::Watch => "watch",
            Self::Repeat => "repeat",
        }
    }
}

/// アプリが自動で始めた AI の実行 1 回分。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub kind: RunKind,
    /// 対象のタスク（ID と題）。
    pub tasks: Vec<(String, SharedString)>,
    pub at: i64,
    /// 失敗した理由。
    pub error: Option<SharedString>,
    /// 失敗をもう見た。チャットの上には出さない。
    pub seen: bool,
    pub items: Vec<Item>,
}

pub fn item_json(item: &Item) -> Value {
    match item {
        Item::User(t) => serde_json::json!({"k": "user", "t": t}),
        Item::Refs(refs) => serde_json::json!({
            "k": "refs",
            "refs": refs.iter().map(|r| serde_json::json!({
                "kind": r.kind.key(), "id": r.id, "name": r.name,
            })).collect::<Vec<_>>(),
        }),
        Item::Files(files) => serde_json::json!({
            "k": "files",
            "f": files.iter().map(|f| serde_json::json!({
                "name": f.name, "path": f.path.to_string_lossy(), "image": f.image,
            })).collect::<Vec<_>>(),
        }),
        Item::Assistant(t) => serde_json::json!({"k": "assistant", "t": t}),
        Item::Choices(options) => serde_json::json!({"k": "choices", "c": options}),
        Item::Agent(run) => serde_json::json!({"k": "agent", "run": run}),
        Item::AgentTalk { run, prompt, reply } => {
            serde_json::json!({"k": "talk", "run": run, "p": prompt, "r": reply})
        }
        Item::Agents(batch) => serde_json::json!({
            "k": "agents",
            "id": batch.id,
            "jobs": batch.jobs.iter().map(|job| {
                let (state, detail) = match &job.state {
                    JobState::Done => ("done", None),
                    JobState::Failed(e) => ("failed", Some(e.to_string())),
                    JobState::Waiting | JobState::Running => ("failed", Some("中断しました".to_owned())),
                };
                serde_json::json!({
                    "t": job.title, "cli": job.cli, "task": job.task, "s": state, "d": detail,
                    "span": [job.started, job.ended], "run": job.run,
                })
            }).collect::<Vec<_>>(),
        }),
        Item::Thread(result) => serde_json::json!({
            "k": "thread", "chat": result.chat, "t": result.title, "reply": result.reply,
            "e": result.error, "ms": result.ms, "told": result.told,
        }),
        Item::Notice(t) => serde_json::json!({"k": "notice", "t": t}),
        Item::Error(t) => serde_json::json!({"k": "error", "t": t}),
        Item::Tool { summary, state } => {
            let (state, detail) = match state {
                ToolState::Done => ("done", None),
                ToolState::Denied => ("denied", None),
                ToolState::Failed(e) => ("failed", Some(e.to_string())),
                ToolState::Running => ("failed", Some("中断しました".to_owned())),
            };
            serde_json::json!({"k": "tool", "t": summary, "s": state, "d": detail})
        }
    }
}

pub fn item_from(v: &Value) -> Item {
    let t: SharedString = v["t"].as_str().unwrap_or_default().to_owned().into();
    match v["k"].as_str() {
        Some("user") => Item::User(t),
        Some("refs") => Item::Refs(
            v["refs"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| ShownRef {
                    kind: RefKind::from_key(r["kind"].as_str()),
                    id: r["id"].as_str().unwrap_or_default().to_owned(),
                    name: r["name"].as_str().unwrap_or_default().to_owned().into(),
                })
                .collect(),
        ),
        Some("files") => Item::Files(
            v["f"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|f| ShownFile {
                    name: f["name"].as_str().unwrap_or_default().to_owned().into(),
                    path: PathBuf::from(f["path"].as_str().unwrap_or_default()),
                    image: f["image"].as_bool().unwrap_or(false),
                })
                .collect(),
        ),
        Some("assistant") => Item::Assistant(t),
        Some("thread") => Item::Thread(ThreadResult {
            chat: v["chat"].as_str().unwrap_or_default().to_owned(),
            title: t,
            reply: v["reply"].as_str().unwrap_or_default().to_owned().into(),
            error: v["e"].as_str().map(|e| e.to_owned().into()),
            ms: v["ms"].as_i64().unwrap_or(0),
            told: v["told"].as_bool().unwrap_or(false),
        }),
        Some("choices") => Item::Choices(
            v["c"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|o| o.as_str().map(|o| o.to_owned().into()))
                .collect(),
        ),
        Some("agent") => match serde_json::from_value(v["run"].clone()) {
            Ok(run) => Item::Agent(run),
            Err(e) => Item::Error(format!("保存した会話を読めませんでした: {e}").into()),
        },
        Some("talk") => match serde_json::from_value(v["run"].clone()) {
            Ok(run) => Item::AgentTalk {
                run,
                prompt: v["p"].as_str().unwrap_or_default().to_owned().into(),
                reply: v["r"].as_str().unwrap_or_default().to_owned().into(),
            },
            Err(e) => Item::Error(format!("保存した会話を読めませんでした: {e}").into()),
        },
        Some("agents") => Item::Agents(AgentBatch {
            id: v["id"].as_str().unwrap_or_default().to_owned(),
            jobs: v["jobs"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|job| {
                    let text = |key: &str| job[key].as_str().unwrap_or_default().to_owned();
                    AgentJob {
                        title: text("t").into(),
                        cli: text("cli"),
                        task: text("task"),
                        state: match job["s"].as_str() {
                            Some("done") => JobState::Done,
                            _ => JobState::Failed(text("d").into()),
                        },
                        started: job["span"][0].as_i64(),
                        ended: job["span"][1].as_i64(),
                        // 読めない会話は、ボタンを出さない
                        run: serde_json::from_value(job["run"].clone()).ok(),
                    }
                })
                .collect(),
        }),
        Some("notice") => Item::Notice(t),
        Some("tool") => Item::Tool {
            summary: t,
            state: match v["s"].as_str() {
                Some("done") => ToolState::Done,
                Some("denied") => ToolState::Denied,
                _ => ToolState::Failed(v["d"].as_str().unwrap_or_default().to_owned().into()),
            },
        },
        _ => Item::Error(t),
    }
}

/// 保存した会話の中の、添えたファイルのハッシュ。会話を全部読み解かず、印だけを探す。
fn hashes_in(text: &str) -> Vec<String> {
    const MARK: &str = "\"hash\":\"";
    text.match_indices(MARK)
        .filter_map(|(at, _)| {
            let rest = &text[at + MARK.len()..];
            let end = rest.find('"')?;
            let hash = &rest[..end];
            (!hash.is_empty()).then(|| hash.to_owned())
        })
        .collect()
}

fn clip_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        let mut out: String = text.chars().take(max).collect();
        out.push('…');
        out
    }
}

pub const CHAT_WIDTH: f32 = 440.;
pub const SHELL_WIDTH: f32 = 360.;
pub const CHAT_MIN_WIDTH: f32 = 320.;
pub const SHELL_MIN_WIDTH: f32 = 240.;
pub const PANE_MAX_WIDTH: f32 = 900.;

fn saved_bounds(v: &Value) -> Option<[f32; 4]> {
    let list = v.as_array()?;
    let mut out = [0.; 4];
    for (slot, value) in out.iter_mut().zip(list) {
        *slot = value.as_f64()? as f32;
    }
    (list.len() == 4 && out[2] >= 200. && out[3] >= 200.).then_some(out)
}

/// 整えられなかった理由を、タスクの画面に出す短い言葉にする。くわしい理由はホバーで出す。
pub fn arrange_note_label(note: &str) -> &'static str {
    if note.contains("API キー") {
        "API キーがありません"
    } else if note.contains("を読み込めませんでした") {
        "リンクを読み込めませんでした"
    } else {
        "AI に接続できませんでした"
    }
}

/// 新しいタスクを AI が整えるとき、1 回で扱うタスクの数。
const MAX_ARRANGE_TASKS: usize = 5;
/// 新しいタスクを整えるとき、タスク 1 つで読みに行くリンクの数。
const MAX_ARRANGE_LINKS: usize = 3;

/// AI が整える前のタスク。タイトル・説明・URL の欄は、タスクそのものを読む。
#[derive(Clone)]
struct NewTask {
    task: std::sync::Arc<malakt_core::Task>,
    links: Vec<Fetch>,
    /// 繰り返しの回と定時タスクで作ったもの。前の回や雛形を写しただけなので、作ったときは整えない。
    copied: bool,
    /// 同期で入ってきたもの。ほかのサービスのものなので整えない（整えるとそのサービスにも送られ、
    /// ルールで担当などを書き換えてしまう）。あとで同期で URL が増えても整えない。
    synced: bool,
}

impl std::ops::Deref for NewTask {
    type Target = malakt_core::Task;

    fn deref(&self) -> &Self::Target {
        &self.task
    }
}

/// AI が中身を取りに行くリンク。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Fetch {
    GitHub(Link),
    /// GitHub 以外の Git ホスティングと Subversion
    Forge(forge::Link),
    Slack(slack::Link),
}

impl Fetch {
    fn url(&self) -> String {
        match self {
            Self::GitHub(link) => link.url(),
            Self::Forge(link) => link.url(),
            Self::Slack(link) => link.url(),
        }
    }
}

/// タスクの中でリンクを探す文。タイトル、URL の欄、説明の順。
fn link_text(task: &malakt_core::Task) -> String {
    let mut text = task.title.clone();
    for url in &task.urls {
        text.push('\n');
        text.push_str(url);
    }
    text.push('\n');
    text.push_str(&task.description);
    text
}

/// 文章の中の、GitHub・ほかの Git ホスティング・Subversion・Slack のリンク。
fn find_sources(text: &str) -> Vec<Fetch> {
    github::find_links(text)
        .into_iter()
        .map(Fetch::GitHub)
        .chain(forge::find_links(text).into_iter().map(Fetch::Forge))
        .chain(slack::find_links(text).into_iter().map(Fetch::Slack))
        .collect()
}

/// タスクごとの、書かれている GitHub と Slack のリンク。新しいタスクとリンクを見分ける元にする。
fn task_links(store: &malakt_core::Store) -> Result<Vec<(NewTask, bool)>, String> {
    // 変わったタスクだけを読み直した写し
    let tasks = store
        .all_tasks()
        .map_err(|e| format!("タスクを読めませんでした: {e}"))?;
    // リンクを探すのは、変わったタスクだけ。変わっていないタスクは写しの中で同じ `Arc` のままなので、
    // 前に見つけたものを使う
    let all = FOUND_LINKS.with_borrow_mut(|found| {
        found.round += 1;
        let round = found.round;
        let all = tasks
            .iter()
            .map(|task| {
                let seen = found
                    .links
                    .entry(std::sync::Arc::as_ptr(task) as usize)
                    .or_insert_with(|| (task.clone(), find_sources(&link_text(task)), round));
                seen.2 = round;
                new_task(task.clone(), seen.1.clone())
            })
            .collect();
        // 変わる前のタスクと消えたタスクの分は忘れる
        if found.links.len() > tasks.len() {
            found.links.retain(|_, seen| seen.2 == round);
        }
        all
    });
    Ok(all)
}

/// 整える前のタスクと、未完了かどうか。
fn new_task(task: std::sync::Arc<malakt_core::Task>, links: Vec<Fetch>) -> (NewTask, bool) {
    let open = task.status.is_open();
    let copied = matches!(
        task.created_by,
        malakt_core::Actor::Repeat | malakt_core::Actor::Schedule
    );
    let synced = matches!(task.created_by, malakt_core::Actor::Sync(_));
    (
        NewTask {
            task,
            links,
            copied,
            synced,
        },
        open,
    )
}

/// そのタスクに、まだ見ていないリンクがあるか（見たことのないタスクも）。
fn unseen(known: &HashMap<String, Vec<String>>, task: &NewTask) -> bool {
    known
        .get(&task.id)
        .is_none_or(|seen| task.links.iter().any(|link| !seen.contains(&link.url())))
}

/// タスクごとの、見つけたリンク（[`task_links`]）。
#[derive(Default)]
struct FoundLinks {
    /// 何回目の読み出しか。
    round: u64,
    /// タスクの `Arc` の場所から、そのタスクと、見つけたリンクと、最後に使った回。タスクを持ち続けるので、
    /// 同じ場所がほかのタスクに使い回されることはない。
    links: HashMap<usize, (std::sync::Arc<malakt_core::Task>, Vec<Fetch>, u64)>,
}

thread_local! {
    static FOUND_LINKS: std::cell::RefCell<FoundLinks> = Default::default();
}

/// コメントが書かれてから、AI がタスクを更新し始めるまでの待ち時間。続けて書いた分をまとめる。
pub const TRACK_DELAY: std::time::Duration = std::time::Duration::from_secs(3);
/// コメントからタスクを更新するとき、1 回で扱うタスクの数。
const MAX_TRACK_TASKS: usize = 5;
/// コメントからタスクを更新するとき、タスク 1 つで AI に渡すコメントの数と文字数。
const MAX_TRACK_COMMENTS: usize = 12;
const MAX_TRACK_CHARS: usize = 4000;
/// 元に戻せるように覚えておくタスクの数。
const MAX_TRACK_UNDO: usize = 50;

/// 今あるコメントをすべて「もう見た」とする目印。いちばん新しい時刻と、その時刻のコメントの ID。
fn comment_mark(store: &malakt_core::Store) -> Option<(i64, Vec<String>)> {
    let latest = store.latest_comment_time().ok()?;
    let seen = store.comments_changed_since(latest).ok()?;
    Some((latest, seen.into_iter().map(|(id, _, _)| id).collect()))
}

/// AI がコメントから更新したタスクの、前と後。元に戻すときに使う。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tracked {
    before: malakt_core::Task,
    after: malakt_core::Task,
    /// 何を変えたか（「25% → 60%」など）。
    pub label: SharedString,
}

/// AI が変えたところを短い言葉にする。`now` があれば、今も AI が変えた値のままの項目だけを数える。
/// 1 つもなければ `None`。
fn tracked_label(
    before: &malakt_core::Task,
    after: &malakt_core::Task,
    now: Option<&malakt_core::Task>,
) -> Option<String> {
    let now = now.unwrap_or(after);
    let mut parts = Vec::new();
    if before.percent != after.percent && now.percent == after.percent {
        parts.push(format!("{}% → {}%", before.percent, after.percent));
    }
    if before.status != after.status && now.status == after.status {
        parts.push(after.status.label().to_owned());
    }
    if before.due != after.due && now.due == after.due {
        parts.push(match &after.due {
            Some(due) => format!("期限 {due}"),
            None => "期限なし".to_owned(),
        });
    }
    if before.start != after.start && now.start == after.start {
        parts.push(match &after.start {
            Some(start) => format!("開始 {start}"),
            None => "開始日なし".to_owned(),
        });
    }
    if before.priority != after.priority && now.priority == after.priority {
        parts.push(format!(
            "優先度 {}",
            malakt_core::view::Priority::of(after.priority).label()
        ));
    }
    (!parts.is_empty()).then(|| parts.join("・"))
}

/// コメントからの更新で、AI が `update_task` に渡せる項目。
const TRACK_FIELDS: [&str; 6] = ["id", "percent", "status", "due", "start", "priority"];

/// コメントからの更新で AI が呼べるツールか。タスクを読むことと、対象のタスクの更新だけができる。
fn track_allows(name: &str, args: &Value, tracking: &[String]) -> bool {
    match name {
        "update_task" => args
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| tracking.iter().any(|t| t == id)),
        "get_task" | "list_tasks" | "list_workspaces" | "list_people" => true,
        _ => false,
    }
}

type Headers = [(&'static str, String)];
/// 環境変数を読む。
pub type EnvFn = dyn Fn(&str) -> Option<String> + Send + Sync;
/// JSON を POST して、JSON を受け取る。返事がストリームなら、届いた返事の文を届いた分ずつ
/// 最後の引数に渡す（[`malakt_ai::http::post_json_with`]）。
pub type PostFn =
    dyn Fn(&str, &Headers, &Value, &dyn Fn(&str)) -> Result<Value, String> + Send + Sync;
/// GET して、本文を受け取る。
pub type GetFn = dyn Fn(&str, &Headers) -> Result<String, String> + Send + Sync;
/// 手元のサーバーに GET して、状態コードと本文を受け取る。つながらなければ `Err`。短く待つ。
pub type ProbeFn = dyn Fn(&str, &[(&str, String)]) -> Result<(u16, String), String> + Send + Sync;

/// ローカル AI のサーバーの URL を保存する設定の名前。空なら手元のポートを探す。
const LOCAL_URL_SETTING: &str = "ai.local.url";
/// ユーザーが足した接続先（OpenAI の API と同じ形のサービス）。`[{"n":1,"name":"…","url":"…"}]`
const CUSTOM_SETTING: &str = "ai.custom";

/// 設定から、ユーザーが足した接続先を読む。
fn customs_from(json: &str) -> Result<Vec<Provider>, String> {
    let list: Vec<Value> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(list
        .iter()
        .filter_map(|v| {
            let number = u32::try_from(v["n"].as_u64()?).ok()?;
            Some(Provider::Compat(Compat::custom(
                number,
                v["name"].as_str().unwrap_or_default(),
                v["url"].as_str().unwrap_or_default(),
                // 形を選べなかった版で足したものは、OpenAI の形
                v["api"]
                    .as_str()
                    .and_then(Shape::parse)
                    .unwrap_or(Shape::OpenAi),
            )))
        })
        .collect())
}

fn customs_json(customs: &[Provider]) -> String {
    let list: Vec<Value> = customs
        .iter()
        .filter_map(|p| p.compat())
        .map(|c| {
            serde_json::json!({"n": c.number(), "name": c.name, "url": c.base, "api": c.shape.as_str()})
        })
        .collect();
    Value::Array(list).to_string()
}
/// ツールを使えないモデルに、最初の指示に添えること。
const NO_TOOLS_NOTE: &str = "\n\nこのモデルではツールを使えません。アプリの操作を頼まれたら、ユーザーが画面で操作する手順を短く伝えてください。";

/// ワークスペースのアイコンを選ぶときの、AI への指示。
const ICON_PROMPT: &str = "ワークスペース（タスクをまとめるフォルダ）の名前を受け取り、その名前に合うアイコンを探すための英単語を答えます。\n\
- 具体的な物や生き物を表す、小文字の英語の名詞を 5 つまで、合う順にコンマで区切って書く（例: cat, plane, book, wrench, house）。\n\
- 英単語のほかには何も書かない。";

/// 定期チェックで、GitHub のリンクから進展を読むコマンドを作る。
pub type ProgressFn = dyn Fn(&Link) -> Vec<Spec> + Send + Sync;

/// GitHub 以外の Git ホスティングと Subversion のリンクから、取りに行くコマンドを作る
/// （[`forge::Link::commands`]。2 つめの引数は tea のログインの名前）。
pub type ForgeFn = dyn Fn(&forge::Link, Option<&str>) -> Vec<Spec> + Send + Sync;

/// 読む前に要るログインを調べるコマンドを作る（[`forge::Link::login_command`]）。
pub type ForgeLoginFn = dyn Fn(&forge::Link) -> Option<Spec> + Send + Sync;

/// Slack のリンクから、取りに行くコマンドを作る。
pub type SlackFn = dyn Fn(&slack::Link) -> Vec<Spec> + Send + Sync;

/// 外とのやり取り。テストでは差し替える。
#[derive(Clone)]
pub struct AiConfig {
    pub keys: Arc<dyn KeyStore>,
    pub env: Arc<EnvFn>,
    pub post: Arc<PostFn>,
    pub get: Arc<GetFn>,
    /// ローカル AI のサーバーを探す・モデルの一覧を読む。
    pub probe: Arc<ProbeFn>,
    /// フォームの POST（ChatGPT のサインインのトークン）。
    pub form: Arc<chatgpt::FormFn>,
    /// GitHub のリンクを取りに行くコマンド。
    pub gh: Arc<dyn Fn(&Link) -> Spec + Send + Sync>,
    /// GitHub 以外の Git ホスティングと Subversion のリンクを取りに行くコマンド。
    pub forge: Arc<ForgeFn>,
    /// [`AiConfig::forge`] の前に、要るログイン（tea のログイン、git の認証情報）を調べるコマンド。
    /// 出力はシェルの画面に出さない。
    pub forge_login: Arc<ForgeLoginFn>,
    /// Slack のリンクを取りに行くコマンド。前のものが起動できなければ、次のものを試す。
    pub slack: Arc<SlackFn>,
    /// Slack CLI がリンク 1 つを読むのを待つ長さ。過ぎたら止めて、読めなかったものにする。
    pub slack_wait: std::time::Duration,
    /// `gh` にログインしているアカウントを調べるコマンド（引数は、GitHub に通信してよいか）。
    pub whoami: Arc<dyn Fn(bool) -> Vec<Spec> + Send + Sync>,
    /// 定期チェックで、issue とプルリクエストの進展を読むコマンド（[`malakt_ai::watch::commands`]）。
    pub gh_progress: Arc<ProgressFn>,
    /// 定期チェックで、GitHub 以外の Git ホスティングの issue とプルリクエストの今の様子を読むコマンド
    /// （[`forge::Link::watch_commands`]。2 つめの引数は tea のログインの名前）。
    pub forge_progress: Arc<ForgeFn>,
    /// チャットに添えたファイルの中身を置く場所。
    pub files: PathBuf,
}

/// チャットに添えたファイルを置く場所。データベースの隣。
pub fn files_dir() -> PathBuf {
    let db = crate::database_path();
    db.parent()
        .map(|dir| dir.join("ai-files"))
        .unwrap_or_else(|| PathBuf::from("ai-files"))
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            keys: Arc::new(keys::Keychain),
            env: Arc::new(|name| std::env::var(name).ok()),
            post: Arc::new(malakt_ai::http::post_json_with),
            get: Arc::new(malakt_ai::http::get_text),
            probe: Arc::new(malakt_ai::http::probe),
            form: Arc::new(malakt_ai::http::post_form),
            gh: Arc::new(Link::gh),
            forge: Arc::new(|link, login| link.commands(login)),
            forge_login: Arc::new(forge::Link::login_command),
            slack: Arc::new(slack::Link::commands),
            slack_wait: SLACK_CLI_WAIT,
            whoami: Arc::new(github::whoami),
            gh_progress: Arc::new(malakt_ai::watch::commands),
            forge_progress: Arc::new(|link, login| link.watch_commands(login)),
            files: files_dir(),
        }
    }
}

/// `gh` にログインしている、ユーザーの GitHub のアカウント。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GithubAccount {
    /// まだ調べていない
    Unknown,
    Login(SharedString),
    /// `gh` がないか、ログインしていない
    Missing,
}

/// `gh` の返事を待つ長さ。過ぎたら止める。
const WHOAMI_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Slack CLI がリンク 1 つを読むのを待つ長さ（[`AiConfig::slack_wait`]）。
const SLACK_CLI_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

/// Slack CLI を使えなかったあと、もう一度 CLI から試すまでの長さ。
const SLACK_CLI_RETRY: std::time::Duration = std::time::Duration::from_secs(600);

/// Slack が返す理由のうち、CLI のログインがないもの。リンクを変えても同じ理由で読めない。
const SLACK_AUTH_ERRORS: &[&str] = &[
    "not_authed",
    "invalid_auth",
    "token_revoked",
    "token_expired",
    "account_inactive",
];

/// コマンドを順に試して、最初に読めたアカウントの名前を返す。シェルの画面には出さない。
fn read_login(specs: &[Spec]) -> Option<String> {
    specs
        .iter()
        .find_map(|spec| quiet_stdout(spec).and_then(|out| github::parse_login(&out)))
}

/// コマンドを 1 つ実行し、終了コード 0 で終わったら標準出力を返す。シェルの画面には出さない
/// （認証情報を読むコマンドにも使う）。起動できない・失敗した・[`WHOAMI_TIMEOUT`] で終わらないときは `None`。
fn quiet_stdout(spec: &Spec) -> Option<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = shell::spawn(spec, move |event| {
        // 待つのをやめたあとの出力は、送れなくてよい
        let _ = tx.send(event);
    })
    .ok()?;
    let until = std::time::Instant::now() + WHOAMI_TIMEOUT;
    let mut stdout = String::new();
    loop {
        match rx.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
            Ok(shell::Event::Stdout(line)) => {
                stdout.push_str(&line);
                stdout.push('\n');
            }
            Ok(shell::Event::Stderr(_)) => {}
            Ok(shell::Event::Exit(Some(0))) => return Some(stdout),
            Ok(shell::Event::Exit(_)) => return None,
            Err(_) => {
                // 止められなくても、このコマンドの結果は使わない
                let _ = handle.kill();
                return None;
            }
        }
    }
}

/// チャットの外の画面が会話から読むもの（[`Session::outside`]）。
#[derive(Debug, Clone, PartialEq)]
pub struct Outside {
    busy: bool,
    working: Vec<Option<String>>,
    arranging: Vec<String>,
    tracking: Vec<String>,
    notes: Vec<(String, SharedString)>,
    tracked: Vec<(String, SharedString)>,
    runs: Vec<(String, Option<SharedString>, bool, usize)>,
    chat_window: bool,
    shell_place: ShellPlace,
    open: bool,
    key: KeyState,
    widths: (f32, f32),
}

/// 選んでいるサービスの API キーの状態。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyState {
    /// まだ調べていない
    Unknown,
    Missing,
    Present {
        masked: SharedString,
        source: Source,
    },
    Failed(SharedString),
}

/// ChatGPT のアカウントでのサインインの途中か。
#[derive(Debug, Clone, Default)]
pub enum ChatGptSignIn {
    #[default]
    Idle,
    /// ブラウザでのサインインを待っている。立てると待つのをやめる
    Waiting(Arc<std::sync::atomic::AtomicBool>),
    /// サインアウトしている（ChatGPT の側でトークンを無効にしている）
    SigningOut,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolState {
    Running,
    Done,
    Failed(SharedString),
    /// ユーザーが許可しなかった
    Denied,
}

/// チャットに出す 1 つ分。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Item {
    User(SharedString),
    /// ユーザーが添えたタスクとワークスペース。すぐ後ろの発言と一緒に送った。
    Refs(Vec<ShownRef>),
    /// ユーザーが送ったファイル。すぐ後ろの発言と一緒に送った。
    Files(Vec<ShownFile>),
    Assistant(SharedString),
    /// bot が出した選択肢（`ask_choice`）。押すと、その文を送る。
    Choices(Vec<SharedString>),
    Tool {
        summary: SharedString,
        state: ToolState,
    },
    /// bot がエージェントの CLI に頼んだ会話（`run_agent`）。押すと、ターミナルで対話モードの続きを開く。
    Agent(AgentRun),
    /// bot とエージェントの CLI のやりとり 1 往復（`run_agent`）。返事を引用で出し、押すと
    /// そのエージェントとのやりとりだけを開く。会話の続きを開くチップも付く。
    AgentTalk {
        run: AgentRun,
        prompt: SharedString,
        reply: SharedString,
    },
    /// bot が並列で頼んだ作業（`run_agents`）。作業ごとの進み具合と、終わった会話の続きを開くボタンを出す。
    Agents(AgentBatch),
    /// 並列の別の会話の結果。押すと、その会話を別ウィンドウで開く。
    Thread(ThreadResult),
    Notice(SharedString),
    Error(SharedString),
}

pub use malakt_core::AgentRun;

/// bot が並列で頼んだ作業のまとまり。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentBatch {
    /// このまとまりを探す名前。
    pub id: String,
    pub jobs: Vec<AgentJob>,
}

impl AgentBatch {
    /// 終わった（失敗も含む）作業の数。
    pub fn settled(&self) -> usize {
        self.jobs
            .iter()
            .filter(|j| matches!(j.state, JobState::Done | JobState::Failed(_)))
            .count()
    }
}

/// 並列で頼んだ作業 1 つ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentJob {
    pub title: SharedString,
    /// 頼んだ CLI（`agent::Cli::key`）。
    pub cli: String,
    /// 結果をコメントに書くタスク。
    pub task: String,
    pub state: JobState,
    /// 動かし始めた時刻と、終わった時刻。
    pub started: Option<i64>,
    pub ended: Option<i64>,
    /// 終わった会話。続きを開くボタンになる。
    pub run: Option<AgentRun>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobState {
    /// まだ始まっていない。
    Waiting,
    Running,
    Done,
    Failed(SharedString),
}

/// エージェントの CLI に頼む 1 回分の、動かす前に決まること。
struct AgentPlan {
    /// 頼んだ文。チャットにはこれを出す（CLI には、インストラクションとルールを添えて渡す）。
    asked: String,
    cli: malakt_ai::agent::Cli,
    run: malakt_ai::agent::Run,
    spec: Spec,
    shell: Shell,
    dir: std::path::PathBuf,
    inner: Option<String>,
}

impl AgentPlan {
    /// `session` の会話の続きを開くための情報。
    fn agent_run(&self, session: &str) -> AgentRun {
        AgentRun {
            cli: self.cli.key().to_owned(),
            id: session.to_owned(),
            shell: self.shell.profile_id(),
            dir: self.dir.to_string_lossy().into_owned(),
            inner: self.inner.clone(),
        }
    }
}

/// 並列の作業 1 つの結果。
struct JobResult {
    /// bot に返す文（CLI の返事か、失敗の出力）。
    text: String,
    session: Option<String>,
    /// 失敗した理由。
    failed: Option<String>,
}

/// タスクのコメントに書く結果の長さの上限。
const MAX_RESULT_COMMENT_CHARS: usize = 8000;

/// 並列で頼んだ作業の待ち合わせに届く知らせ。
enum AgentEvent {
    /// 作業が 1 つ終わった。
    Done {
        batch: String,
        ix: usize,
        result: Result<JobResult, String>,
    },
    /// ユーザーが続きを送った。作業の結果を待っている間でも、bot にすぐ渡す。
    Poke,
}

/// bot が並列で頼んで、まだ結果を bot に渡していない作業。会話ごとに持つ。
///
/// 全部が終わるのを待たない。終わった作業から順に `rx` に届き、bot はその都度受け取って
/// 処理し、ユーザーに伝える。残りの作業は裏で動き続ける。
struct AgentWait {
    tx: async_channel::Sender<AgentEvent>,
    rx: async_channel::Receiver<AgentEvent>,
    /// 結果をまだ bot に渡していない作業の数。
    left: usize,
    /// bot は答え終わり、残りの作業の結果だけを待っている。その間は選択肢を押せ、送った発言は
    /// 振り分けずに続きとしてすぐ bot に渡す。
    waiting: bool,
    /// 動いている作業。捨てると、待っているところで止まる（ユーザーが止めたとき）。
    tasks: Vec<Task<()>>,
}

impl AgentWait {
    fn new() -> Self {
        let (tx, rx) = async_channel::unbounded();
        Self {
            tx,
            rx,
            left: 0,
            waiting: false,
            tasks: Vec::new(),
        }
    }

    /// 結果を待っている作業があれば、待っているところを起こす。
    fn poke(&self) {
        if self.left > 0 {
            // 受け取る側はこの構造体が持っているので、閉じていることはない
            let _ = self.tx.try_send(AgentEvent::Poke);
        }
    }

    /// 作業を捨てて、待っている結果も捨てる。
    fn clear(&mut self) {
        *self = Self::new();
    }
}

/// 並列の作業の、終わった分の結果を bot に渡す文にする。`left` はまだ動いている作業の数。
/// 結果は `(作業の名前, task_id, 結果)`。
fn agents_report(done: &[(String, String, Result<JobResult, String>)], left: usize) -> String {
    let count = done.len();
    let failed = done
        .iter()
        .filter(|(_, _, r)| r.as_ref().map_or(true, |r| r.failed.is_some()))
        .count();
    let mut text = if failed == 0 {
        format!("並列で頼んだ作業のうち {count} 件が終わりました。")
    } else {
        format!(
            "並列で頼んだ作業のうち {} 件が終わり、{failed} 件が失敗しました。",
            count - failed
        )
    };
    if left > 0 {
        text.push_str(&format!(
            "残りの {left} 件は裏で動いています。残りの結果は、終わったものから順にこの会話に届きます。\
             全部を待たずに、届いた結果をその都度処理して、ユーザーに短く伝えてください（待つためのツールは呼ばないでください）。"
        ));
    } else {
        text.push_str("これで頼んだ作業は全部終わりました。");
    }
    text.push_str(
        "終わった作業の結果は、それぞれのタスクのコメントに書いてあります（add_comment で書き直さないでください）。\n",
    );
    if failed > 0 {
        text.push_str(
            "失敗した作業の続きは、その作業の session_id を渡して頼み直すと、止まったところから始まります。\n",
        );
    }
    // 結果は、全部で 1 回のツールの出力に入る長さにそろえる
    let each = (MAX_TOOL_OUTPUT_CHARS / count.max(1))
        .saturating_sub(200)
        .max(300);
    for (title, task, result) in done {
        text.push_str(&format!("\n## {title}\ntask_id: {task}\n"));
        let result = match result {
            Ok(result) => result,
            Err(why) => {
                text.push_str(&format!("失敗: {why}\n"));
                continue;
            }
        };
        if let Some(session) = &result.session {
            text.push_str(&format!("session_id: {session}\n"));
        }
        if let Some(why) = &result.failed {
            text.push_str(&format!("失敗: {why}\n"));
        }
        text.push_str(&clip_tail(result.text.trim_end(), each));
        text.push('\n');
    }
    text
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineKind {
    Command,
    Out,
    Err,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellLine {
    pub kind: LineKind,
    /// エスケープを除いた文字。
    pub text: SharedString,
    /// 色の付いた範囲。
    pub spans: Vec<ansi::Span>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decision {
    Allow,
    /// このチャットの間、同じ種類の操作（ツール）を確認なしで実行する
    AllowAlways,
    Deny,
}

/// 実行の前の確認。
pub struct Pending {
    pub text: SharedString,
    pub shell: bool,
    /// 確認しているツールの名前。「このチャットでは常に許可」で、この名前を覚える。
    pub tool: String,
    answer: async_channel::Sender<Decision>,
    /// ユーザーが並列で送った会話の確認。出している会話が答え終わっても、答えを待つ間は残す。
    from_parallel: bool,
    /// 写しで、持ち主が答えを待っている間だけ持つ受け口（[`Pending::waited`] が `true` になる）。
    _keep: Option<async_channel::Receiver<Decision>>,
}

impl Pending {
    /// 答えを待っている側が、まだいるか。
    fn waited(&self) -> bool {
        !self.answer.is_closed()
    }
}

/// シェルの表示の場所。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellPlace {
    Closed,
    /// チャットの右
    Docked,
    /// シェルだけのウィンドウ。別のプロセスのウィンドウのこともある
    Window(crate::ipc::WinRef),
    /// タスクの画面や AI bot のウィンドウのペイン。そのペインの中身（`AiPane`）を指す
    Pane(crate::ipc::ViewRef),
}

#[derive(Default)]
struct Output {
    stdout: String,
    /// 標準出力と標準エラーを、出た順に
    all: String,
    code: Option<i32>,
    /// 長くなりすぎて捨てた途中の部分（`stdout` と `all`）。
    cut: (Cut, Cut),
}

/// 長くなりすぎた出力から捨てた、途中の部分。
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
struct Cut {
    /// 残した先頭の終わり（バイト）。ここから後ろを捨てていく。まだ捨てていなければ `None`。
    at: Option<usize>,
    /// 捨てた文字の数。
    chars: usize,
}

/// コマンドの出力（[`Output`] の `stdout` と `all`）を持っておく長さ（バイト）。止まらない出力でも、
/// これを超えたら、先頭（[`OUTPUT_HEAD_BYTES`]）を残して途中を捨てる。AI に渡す結果は、どれも
/// 後ろの一部（[`clip_tail`]）だけ。
const MAX_OUTPUT_BYTES: usize = 16 * 1024 * 1024;
/// 長い出力でも残す先頭の長さ（バイト）。エージェントの CLI は、会話の ID を最初の行に出す。
const OUTPUT_HEAD_BYTES: usize = 64 * 1024;

impl Output {
    /// 出力の 1 行を足す。標準出力なら `stdout` にも足す。
    fn push(&mut self, line: &str, stdout: bool) {
        if stdout {
            push_capped(&mut self.stdout, &mut self.cut.0, line);
        }
        push_capped(&mut self.all, &mut self.cut.1, line);
    }

    /// 途中を捨てていれば、捨てた所に、どれだけ捨てたかを書く。
    fn finish(mut self) -> Self {
        for (text, cut) in [(&mut self.stdout, self.cut.0), (&mut self.all, self.cut.1)] {
            if let (Some(at), true) = (cut.at, cut.chars > 0) {
                text.insert_str(
                    at,
                    &format!("（長いので途中の {} 文字を省略）\n", cut.chars),
                );
            }
        }
        self
    }
}

/// `text` に 1 行足す。[`MAX_OUTPUT_BYTES`] を超えたら、先頭の行（[`OUTPUT_HEAD_BYTES`] まで）を残して、
/// 全体が半分になるまで途中を捨て、捨てた文字の数を `cut` に足す。
fn push_capped(text: &mut String, cut: &mut Cut, line: &str) {
    text.push_str(line);
    text.push('\n');
    if text.len() <= MAX_OUTPUT_BYTES {
        return;
    }
    let at = *cut.at.get_or_insert_with(|| {
        let head = &text[..text.floor_char_boundary(OUTPUT_HEAD_BYTES)];
        head.rfind('\n').map_or(head.len(), |end| end + 1)
    });
    let mut to = (text.len() - MAX_OUTPUT_BYTES / 2).max(at);
    while !text.is_char_boundary(to) {
        to += 1;
    }
    cut.chars += text[at..to].chars().count();
    text.drain(at..to);
}

/// 会話に出している文だけが変わった（書きかけの返事、コマンドの出力）。会話を出している画面
/// （[`crate::ai_view::AiPane`]）だけが描き直す。`cx.notify()` と違い、ほかの画面（タスクの画面、
/// 会話の一覧）は描き直さない。届くたびに画面全体を作り直すと重いので、分けている。
pub struct TextChanged;

impl EventEmitter<TextChanged> for Session {}

pub struct Session {
    db: Entity<Db>,
    config: AiConfig,
    pub provider: Provider,
    models: HashMap<Provider, String>,
    /// 今のモデルの考える深さ。モデルを変えると、そのモデルで最後に選んだものになる
    pub effort: Effort,
    /// モデルごとに選んだ考える深さ。キーは `effort_key`
    efforts: HashMap<String, Effort>,
    /// bot ごとに使う AI。選んだことのない bot は入っていない。
    bot_ai: HashMap<String, Choice>,
    /// ルーティンごとに使う AI。入っていないルーティンは、その bot の AI で動く。
    routine_ai: HashMap<String, Choice>,
    /// 最後にチャットや設定で選んだ AI。まだ AI を選んだことのない bot は、これを使う。
    last: Choice,
    pub key: KeyState,
    /// ChatGPT のアカウントでのサインインの途中か。
    pub chatgpt: ChatGptSignIn,
    /// ChatGPT のサインインとサインアウトの失敗。「ChatGPT アカウント」の行に出す。
    pub chatgpt_error: Option<SharedString>,
    github: GithubAccount,
    /// アカウントを読みに行った回数。古い結果を使わないために数える。
    github_read: u64,
    /// サービスから取ってきたモデルの一覧。
    pub listed: Vec<SharedString>,
    /// サービスの一覧にあった、モデルの表示名。
    model_names: HashMap<String, String>,
    catalog: Option<(Provider, Arc<Vec<CatalogModel>>)>,
    /// ローカル AI のサーバーの URL。空なら手元のポートを探して、最初に見つけたものを使う。
    pub local_url: String,
    /// 手元で見つけたサーバー。
    pub local_found: Vec<Server>,
    /// 今使っているサーバー。
    pub local_server: Option<Server>,
    /// サーバーを探している、モデルの一覧を読んでいる。
    pub local_searching: bool,
    /// サーバーが見つからなかった、モデルの一覧を読めなかった理由。
    pub local_error: Option<SharedString>,
    /// 探した回数。古い結果を使わないために数える。
    local_search: u64,
    /// 送ってみて、モデルが受け付けなかったもの。モデルの ID ごと。
    local_lacks: HashMap<String, HashSet<Lack>>,
    /// この会話で、モデルが受け付けないものを知らせた。
    lack_noticed: HashSet<Lack>,
    turns: Vec<Turn>,
    pub items: Vec<Item>,
    pub busy: bool,
    pub pending: Option<Pending>,
    pub shell: Vec<ShellLine>,
    /// シェルの中身が変わるたびに増える。表示の折り返しを作り直す目印。
    pub shell_rev: u64,
    /// 古くなって消したシェルの行の数。行を `shell_dropped + 番号` で数えると、消しても変わらない。
    pub shell_dropped: usize,
    /// 別のプロセスのウィンドウに送るために JSON にしたシェルの行（持ち主）。`.0` は最初の行の番号
    /// （[`Session::shell_dropped`] と同じ数え方）。送るたびに全部の行を JSON にし直さない。
    pub(crate) shell_json: std::cell::RefCell<(usize, Vec<Value>)>,
    /// 別のプロセスのウィンドウに、足した行として送ったシェルの行の終わりの番号（持ち主）。
    pub(crate) shell_sent: std::cell::Cell<usize>,
    ansi: ansi::State,
    /// シェルの今の場所。`cd` で変わる。
    pub cwd: std::path::PathBuf,
    /// 自分で入力したコマンドの履歴。新しいものが後ろ。
    pub history: Vec<SharedString>,
    running: Option<shell::Handle>,
    /// 並列で頼んだエージェントのコマンド。止めるときに、まとめて強制終了する。
    agent_handles: Vec<shell::Handle>,
    /// 並列で頼んで、まだ結果を bot に渡していない作業。
    agent_wait: AgentWait,
    /// 今動いているのは、シェルに自分で打ったコマンド。
    pub own_command: bool,
    /// このチャットの間、確認なしで実行するツールの名前（「このチャットでは常に許可」を選んだもの）。
    pub allowed: Vec<String>,
    /// AI のコマンドが動くシェル。メッセージを送るたびに、開いているタブから決めて AI に伝える。
    pub turn_shell: Shell,
    /// エージェントの CLI の代わりに動かすプログラム。テストで使う。
    pub agent_program: Option<String>,
    /// オート実行。オンの間、コマンドの実行とタスクの削除を確認なしで行う。標準はオフ。
    pub auto_run: bool,
    /// 別ウィンドウに出したチャット。別のプロセスのウィンドウのこともある。
    pub chat_window: Option<crate::ipc::WinRef>,
    pub shell_place: ShellPlace,
    /// 会話ごとの ID（OpenCode に送る）。
    conversation: String,
    task: Option<Task<()>>,
    /// 設定の変更などの失敗。チャットの上に出す。
    pub error: Option<SharedString>,
    pub watch: Watch,
    /// 定期チェックの、いちばん新しい結果。
    pub watch_status: Option<SharedString>,
    watch_timer: Option<Task<()>>,
    /// 定期チェックの時計の起点（UNIX 秒と、そのときのアプリの時計）。
    watch_epoch: (i64, std::time::Instant),
    /// 今の進行が、定期チェックなどアプリから始まったものか。削除と取り込みは実行しない。
    auto: bool,
    /// 新しいタスクを AI が整える。標準はオン（API キーがなければ動かない）。
    pub arrange: bool,
    /// 今の会話の実行で、AI が整えているタスクの ID。全部の実行の分は [`Session::is_arranging`]。
    pub arranging: Vec<String>,
    /// タスクを整えられなかった理由。タスクの ID ごと。
    pub arrange_notes: HashMap<String, SharedString>,
    /// コメントが書かれたら、AI が進捗などを更新する。標準はオン（API キーがなければ動かない）。
    pub track: bool,
    /// `gh` や Slack CLI で読めなかったリンクを、アプリ内ブラウザのログインで読む。標準はオフ。
    pub browser_links: bool,
    /// Slack のリンクを、Slack CLI を使わずにアプリ内ブラウザのログインだけで読む。標準はオフ。
    pub slack_browser: bool,
    /// Slack CLI を使えなかった時刻と理由。しばらくの間、Slack のリンクは CLI を待たずにブラウザで読む。
    slack_cli_down: Option<(std::time::Instant, String)>,
    /// 今の会話の実行で、AI がコメントから更新しているタスクの ID。全部の実行の分は [`Session::is_tracking`]。
    pub tracking: Vec<String>,
    /// コメントから更新できなかった理由。タスクの ID ごと。
    pub track_notes: HashMap<String, SharedString>,
    /// AI がコメントから更新したタスクの、前と後。タスクの ID ごと。
    pub tracked: HashMap<String, Tracked>,
    /// コメントが書かれて、更新を待っているタスクの ID。
    track_waiting: Vec<String>,
    /// この時刻までのコメントは、もう見た。同じ時刻のコメントは ID で見分ける。
    comment_mark: Option<(i64, Vec<String>)>,
    /// bot に向けたコメントを探すときの目印。この時刻までに書かれたコメントは、もう見た。
    /// 同じ時刻のコメントは ID で見分ける。
    call_mark: Option<(i64, Vec<String>)>,
    /// もう見た取り込みの印。取り込んだコメントは、画面で書いたものでないので bot に渡さない。
    import_seen: Option<String>,
    track_timer: Option<Task<()>>,
    /// 手が空いたら、待っているタスクを更新する。
    track_retry: bool,
    /// アプリが始めた実行で使うサービス（メインの bot の AI）の API キー。今のサービスと違うときに調べる。
    auto_key: Option<(Provider, KeyState)>,
    /// そのキーを調べている途中のサービス。
    auto_key_reading: Option<Provider>,
    /// もう見たタスクと、そのリンク。ここにないタスクやリンクが新しいもの。
    known: Option<HashMap<String, Vec<String>>>,
    /// `known` から見てまだ見ていないタスク（完了のもの・書いている途中のものも入る。一覧の並び）と、
    /// タスクの写しのどの回まで見たか。あれば、次はそのあと変わったタスクだけを見る。`known` を
    /// ここ以外で書き換えたら `None` に戻して、全部を見直させる。
    fresh: Option<(u64, Vec<(NewTask, bool)>)>,
    /// ユーザーが最初のタイトルを書いている途中のタスク。書き終えるまで整えない。
    holding: Vec<String>,
    /// 手が空いたら、新しいタスクを探し直す。
    arrange_retry: bool,
    /// チャットを出している（メインのウィンドウの右か、別ウィンドウ）。次の起動で戻す。
    pub open: bool,
    /// 起動したときに開き直す別ウィンドウ（チャット、シェル）。最初のウィンドウが受け取る。
    pub restore: Option<(bool, bool)>,
    /// 保存してある表示の状態と会話。同じなら書き込まない。
    saved_ui: String,
    saved_chat: (usize, usize, String),
    /// 右に置くチャットとシェルの幅（拡大率を掛ける前の値）。境界をドラッグして変える。
    pub chat_width: f32,
    pub shell_width: f32,
    /// 広いチャットで、会話の一覧を左に並べるか。しまうまでは、広くなると出る。
    pub chats_shown: bool,
    /// 境界をドラッグしている間。終わるまで保存しない。
    pub resizing: bool,
    /// 別ウィンドウ（チャット、シェル）の位置と大きさ。x, y, 幅, 高さ。
    pub window_bounds: [Option<[f32; 4]>; 2],
    /// bots のウィンドウのペインの配置と中身（[`crate::session::WindowState`] の JSON）。
    /// 分けていなければ `None`。ウィンドウを閉じても覚えておき、開き直したときに戻す。
    pub window_panes: Option<String>,
    /// ユーザーが今見ている場所（ワークスペースや開いているタスク）。画面が書き込む。
    pub place: String,
    /// 入力欄に添えたタスク（ID と題）。送るときに、中身を AI に渡す。
    pub attached: Vec<(String, SharedString)>,
    /// 入力欄に添えたワークスペース（ID と名前）。送るときに、サブワークスペースとタスクを AI に渡す。
    pub attached_workspaces: Vec<(String, SharedString)>,
    /// 入力欄に添えたコメント（ID と、チップに出す本文の頭）。送るときに、本文・書いた人・時刻・所属のタスクを AI に渡す。
    pub attached_comments: Vec<(String, SharedString)>,
    /// 入力欄に添えたファイル。
    pub files: Vec<AttachedFile>,
    /// 次に添えるファイルの番号。
    next_file: u64,
    /// 送っている途中で、まだ会話に入っていないファイルのハッシュ。整理で消さない。
    sending_files: Vec<String>,
    /// ユーザーが今開いているワークスペース。画面が書き込む。
    pub workspace: Option<String>,
    /// 今の会話の AI bot の ID。`None` や消えた bot なら、メインの bot と話す。
    pub bot: Option<String>,
    /// 並列の会話を動かすための、裏の会話。保存も自動の処理もしない。
    pub(crate) worker: bool,
    /// ペインに置いた bot の会話。裏の会話と同じ作りだが、ユーザーと話すので、bot のキャラで答え、
    /// 確認が要る操作はペインで確認する。保存は、共有の会話（[`Session::guests`]）が行う。
    pub(crate) guest: bool,
    /// 裏の会話・ペインの会話で、発言の数が変わらない変更（リアクション、発言の書き直し）をまだ保存していない。
    unsaved: bool,
    /// ペインの会話で AI を選び直した。チャットが、その bot の AI として覚える。
    picked: bool,
    /// 読むだけのツールしか使わない（bot の毎日の声かけ）。
    read_only: bool,
    /// bot のルーティンの会話。裏で動くが、選ばれた bot のキャラで実行する。
    routine: bool,
    /// ほかの bot が送った発言（`items` の位置）と、送った bot の名前（`ask_bot`）。
    pub asked: HashMap<usize, SharedString>,
    /// ほかの bot が送った指示に 1 度だけ添える、送り主の説明。
    ask_note: Option<String>,
    /// ほかの bot が送った指示が、定期実行やルーティンから来た（確認に答える人がいない）。
    ask_unattended: bool,
    /// 会話の発言（`items` の位置）を送った時刻（ミリ秒）。会話の中の日時の区切りに出す。
    pub item_times: HashMap<usize, i64>,
    /// ツールの行（`items` の位置）を始めた時刻と終えた時刻（ミリ秒）。かかった時間を出す。
    pub tool_spans: HashMap<usize, (i64, Option<i64>)>,
    /// 今の進行を始めた時刻（ミリ秒）。「考え中」の横に経過時間を出す。
    pub busy_since: Option<i64>,
    /// AI が今書いている返事の、届いたところまで。答え終わると `items` の返事になる。
    /// 画面に出すためだけのもので、保存しない。
    pub streaming: Option<String>,
    /// 発言と返事（`items` の位置）に付いた絵文字のリアクション。付けた順。
    pub reactions: HashMap<usize, Vec<Reaction>>,
    /// ユーザーが bot の返事に付けたリアクション。少し待ってから bot に知らせる（考え中なら次のメッセージに添える）。
    /// 止めたときにまだ送っていなかった発言の書き直しも、ここに入れて次のメッセージに添える。
    reaction_notes: Vec<(usize, String)>,
    /// ユーザーが送ったあとで書き直した発言（`items` の位置）。「（編集済み）」を出す。
    pub edited: HashSet<usize>,
    /// 会話に出したけれど、bot に渡す前に止めた発言（`items` の位置）。「未送信」を出し、次のメッセージで
    /// 読んでいないことを bot に知らせる。保存して読み直しても残る。
    unread: HashSet<usize>,
    /// 書き直して、まだ bot に送っていない発言。
    edits: Vec<Edit>,
    /// リアクションを付けてから bot に知らせるまで待つ。続けて付け外ししたら待ち直す。
    reaction_wait: Option<Task<()>>,
    /// bot の毎日の声かけの時刻を見る。
    check_in_timer: Option<Task<()>>,
    /// 振り分けに使うモデル（サービスごと）。なければ今のモデル。
    coordinators: HashMap<Provider, String>,
    /// ユーザーが足した接続先。
    customs: Vec<Provider>,
    /// 振り分けを待っているメッセージ。
    pub routing: Vec<SharedString>,
    /// 振り分けを待っている間に、ユーザーが移し先を決めたメッセージ。
    rerouted: Vec<(SharedString, Moved)>,
    /// 振り分けを待っているメッセージの、送った順の番号（`routing` と同じ並び）。
    routing_seq: Vec<u64>,
    /// 振り分けを待っているメッセージを出した、会話の位置（`routing` と同じ並び）。
    routing_items: Vec<Option<usize>>,
    /// 考え中に送ったメッセージに付けた、最後の番号。
    sent_seq: u64,
    /// 今の会話の続きとして、答え終わるのを待っているメッセージ。
    pub queued: Vec<Queued>,
    /// 並列で動かしている会話。
    pub parallel: Vec<Parallel>,
    /// ペインに置いた bot の会話。
    pub guests: Vec<Guest>,
    /// 開いていない間も裏で動いている会話。
    background: Vec<Conv>,
    /// 裏の会話を一時的に入れ替えて動かしている間の、開いている会話の ID。
    front: Option<String>,
    /// 元の会話に出すのを待っている、並列の会話の結果（元の会話の ID と結果）。
    results: Vec<(String, ThreadResult)>,
    /// 並列の会話を見るウィンドウ。
    pub threads_window: Option<crate::ipc::WinRef>,
    /// 並列の会話を見るウィンドウで、次に開く会話。
    pub threads_show: Option<String>,
    /// 並列の会話を見るウィンドウで、今見ている会話。見ている間は手放さない。
    pub threads_open: Option<String>,
    /// 保存してある会話。新しいものが前。
    pub chats: Vec<ChatInfo>,
    /// 今の会話を始めたタスク（ID と題）。
    pub chat_task: Option<(String, SharedString)>,
    /// 古い形で保存してある会話を、まだ新しい形に移していない。
    legacy_chat: bool,
    /// アプリが自動で始めた実行の、始まる前の会話の長さ。終わったら、ここまで戻す。
    auto_mark: Option<usize>,
    /// 自動の実行の間、よけておく会話。AI には、その実行の分だけを送る。
    held_turns: Vec<Turn>,
    auto_kind: RunKind,
    auto_tasks: Vec<(String, SharedString)>,
    auto_error: Option<SharedString>,
    /// アプリが自動で始めた実行の記録。新しいものが後ろ。
    pub runs: Vec<Run>,
    runs_dirty: bool,
    /// 別のプロセスのウィンドウに出す写しなら、持ち主の会話の名前（[`mirror`]）。写しは自分では
    /// 何も変えず、操作を持ち主に送る。
    remote: Option<String>,
    /// この会話を共有している名前（持ち主）。
    share_keys: Vec<String>,
    /// 写しで、持ち主の実行中のものから決まる値。
    copied: mirror::Copied,
    _subscriptions: Vec<Subscription>,
}

/// 開いていない間も裏で動き続ける会話。会話を切り替えても、新しい会話にしても、bot を変えても、
/// 実行は止めない。止めるのは、ユーザーが止めたとき、AI が止めると決めたとき、アプリを閉じたときだけ。
struct Conv {
    turns: Vec<Turn>,
    items: Vec<Item>,
    item_times: HashMap<usize, i64>,
    tool_spans: HashMap<usize, (i64, Option<i64>)>,
    reactions: HashMap<usize, Vec<Reaction>>,
    reaction_notes: Vec<(usize, String)>,
    edited: HashSet<usize>,
    unread: HashSet<usize>,
    edits: Vec<Edit>,
    asked: HashMap<usize, SharedString>,
    allowed: Vec<String>,
    lack_noticed: HashSet<Lack>,
    conversation: String,
    chat_task: Option<(String, SharedString)>,
    bot: Option<String>,
    busy: bool,
    busy_since: Option<i64>,
    streaming: Option<String>,
    pending: Option<Pending>,
    task: Option<Task<()>>,
    running: Option<shell::Handle>,
    agent_handles: Vec<shell::Handle>,
    agent_wait: AgentWait,
    own_command: bool,
    auto: bool,
    auto_mark: Option<usize>,
    held_turns: Vec<Turn>,
    auto_kind: RunKind,
    auto_tasks: Vec<(String, SharedString)>,
    auto_error: Option<SharedString>,
    arranging: Vec<String>,
    tracking: Vec<String>,
    queued: Vec<Queued>,
    routing: Vec<SharedString>,
    rerouted: Vec<(SharedString, Moved)>,
    routing_seq: Vec<u64>,
    routing_items: Vec<Option<usize>>,
    sending_files: Vec<String>,
    saved_chat: (usize, usize, String),
    /// この会話の AI のコマンドが動くシェル。
    turn_shell: Shell,
}

impl Conv {
    /// 空の新しい会話。
    fn new(bot: Option<String>, turn_shell: Shell) -> Self {
        Self {
            turns: Vec::new(),
            items: Vec::new(),
            item_times: HashMap::new(),
            tool_spans: HashMap::new(),
            reactions: HashMap::new(),
            reaction_notes: Vec::new(),
            edited: HashSet::new(),
            unread: HashSet::new(),
            edits: Vec::new(),
            asked: HashMap::new(),
            allowed: Vec::new(),
            lack_noticed: HashSet::new(),
            conversation: malakt_core::new_id(),
            chat_task: None,
            bot,
            busy: false,
            busy_since: None,
            streaming: None,
            pending: None,
            task: None,
            running: None,
            agent_handles: Vec::new(),
            agent_wait: AgentWait::new(),
            own_command: false,
            auto: false,
            auto_mark: None,
            held_turns: Vec::new(),
            auto_kind: RunKind::Arrange,
            auto_tasks: Vec::new(),
            auto_error: None,
            arranging: Vec::new(),
            tracking: Vec::new(),
            queued: Vec::new(),
            routing: Vec::new(),
            rerouted: Vec::new(),
            routing_seq: Vec::new(),
            routing_items: Vec::new(),
            sending_files: Vec::new(),
            saved_chat: (0, 0, String::new()),
            turn_shell,
        }
    }
}

/// 会話がもうない（消した、アプリを閉じた）。
#[derive(Debug)]
struct Gone;

/// 実行が読み書きする先の会話。実行を始めた会話を ID で覚えていて、その会話が開いていても
/// 裏に回っていても、同じ会話に書く。
#[derive(Clone)]
struct Live {
    session: WeakEntity<Session>,
    /// `None` なら、今開いている会話（会話に結び付かない処理）。
    conv: Option<String>,
}

impl Live {
    fn at(session: WeakEntity<Session>, conv: String) -> Self {
        Self {
            session,
            conv: Some(conv),
        }
    }

    fn front(session: WeakEntity<Session>) -> Self {
        Self {
            session,
            conv: None,
        }
    }

    fn reach<R>(
        &self,
        cx: &mut AsyncApp,
        settle: bool,
        f: impl FnOnce(&mut Session, &mut Context<Session>) -> R,
    ) -> Result<R, Gone> {
        let found = self.session.update(cx, |s, cx| match &self.conv {
            Some(id) => s.in_conv(id, settle, cx, f),
            None => Some(f(s, cx)),
        });
        match found {
            Ok(Some(result)) => Ok(result),
            _ => Err(Gone),
        }
    }

    fn update<R>(
        &self,
        cx: &mut AsyncApp,
        f: impl FnOnce(&mut Session, &mut Context<Session>) -> R,
    ) -> Result<R, Gone> {
        self.reach(cx, true, f)
    }

    fn read_with<R>(
        &self,
        cx: &mut AsyncApp,
        f: impl FnOnce(&Session, &App) -> R,
    ) -> Result<R, Gone> {
        self.reach(cx, false, |s, cx| f(s, cx))
    }
}

/// すべてのウィンドウで共有するチャット。
pub struct SharedSession(pub Entity<Session>);

impl Global for SharedSession {}

pub fn init(config: AiConfig, cx: &mut App) {
    let db = db::shared(cx);
    let session = cx.new(|cx| Session::new(db, config, cx));
    mirror::share(&session, mirror::ROOT.to_owned(), cx);
    mirror::forget_child_windows(&session, cx);
    cx.set_global(SharedSession(session));
}

pub fn shared(cx: &App) -> Entity<Session> {
    cx.global::<SharedSession>().0.clone()
}

/// アプリを閉じるときに、動いているコマンドとエージェントをすべて強制終了する。
/// 開いている会話、裏で動いている会話、並列の会話のどれも残さない。
pub fn kill_all(cx: &mut App) {
    if let Some(shared) = cx.try_global::<SharedSession>() {
        shared.0.clone().update(cx, |session, cx| {
            session.kill_command();
            session.kill_agents();
            let mut failed: Vec<String> = Vec::new();
            for conv in &mut session.background {
                let handles = conv.running.take().into_iter();
                for handle in handles.chain(std::mem::take(&mut conv.agent_handles)) {
                    if let Err(e) = handle.kill() {
                        failed.push(e.to_string());
                    }
                }
                conv.agent_wait.clear();
            }
            if !failed.is_empty() {
                session.error = Some(
                    format!(
                        "裏で動いている会話のコマンドを強制終了できませんでした: {}",
                        failed.join("、")
                    )
                    .into(),
                );
            }
            for parallel in &session.parallel {
                parallel.session.update(cx, |worker, _| {
                    worker.kill_command();
                    worker.kill_agents();
                });
            }
            for guest in &session.guests {
                guest.session.update(cx, |guest, _| {
                    guest.kill_command();
                    guest.kill_agents();
                });
            }
        });
    }
}

/// 終了を始めるときに、まだ保存していない別ウィンドウの位置と大きさを保存する。
pub fn flush(cx: &mut App) {
    if let Some(shared) = cx.try_global::<SharedSession>() {
        shared
            .0
            .clone()
            .update(cx, |session, cx| session.persist(cx));
    }
}

/// bot やルーティンが使う AI。サービスは設定の名前（`claude` など）で持つ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub provider: String,
    pub model: String,
    pub effort: Effort,
}

fn choices_from(json: &str) -> Result<HashMap<String, Choice>, String> {
    let saved: HashMap<String, Value> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(saved
        .into_iter()
        .filter_map(|(id, v)| {
            Some((
                id,
                Choice {
                    provider: v["provider"].as_str()?.to_owned(),
                    model: v["model"].as_str()?.to_owned(),
                    effort: v["effort"]
                        .as_str()
                        .and_then(Effort::parse)
                        .unwrap_or(Effort::Default),
                },
            ))
        })
        .collect())
}

fn choices_json(choices: &HashMap<String, Choice>) -> String {
    let saved: std::collections::BTreeMap<&str, Value> = choices
        .iter()
        .map(|(id, c)| {
            (
                id.as_str(),
                serde_json::json!({"provider": c.provider, "model": c.model, "effort": c.effort.as_str()}),
            )
        })
        .collect();
    serde_json::to_string(&saved).expect("文字列だけの表は JSON にできる")
}

fn setting_key(provider: Provider) -> String {
    format!("ai.model.{}", provider.as_str())
}

/// モデルごとの考える深さのキー。同じ ID のモデルでも、サービスが違えば別に覚える。
fn effort_key(provider: Provider, model: &str) -> String {
    format!("{}:{model}", provider.as_str())
}

impl Session {
    fn new(db: Entity<Db>, config: AiConfig, cx: &mut Context<Self>) -> Self {
        Self::create(db, config, false, cx)
    }

    fn create(db: Entity<Db>, config: AiConfig, worker: bool, cx: &mut Context<Self>) -> Self {
        let mut error: Option<SharedString> = None;
        let watch;
        let auto_run;
        let ui: SavedUi;
        let chat: Option<Value>;
        let mut chats = Vec::new();
        let mut model_names = HashMap::new();
        let mut current = None;
        let bot;
        let mut legacy_chat = false;
        let mut runs = Vec::new();
        let arrange;
        let track;
        let browser_links;
        let slack_browser;
        let mut migrate_effort = false;
        let mut efforts_error = None;
        let mut customs: Vec<Provider> = Vec::new();
        let mut customs_error: Option<SharedString> = None;
        let mut bot_ai = HashMap::new();
        let mut routine_ai = HashMap::new();
        let mut choices_error: Option<SharedString> = None;
        let (provider, effort, efforts, models, coordinators) = {
            let store = &db.read(cx).store;
            let mut read = |key: &str| match store.setting(key) {
                Ok(value) => value,
                Err(e) => {
                    error = Some(format!("AI の設定を読めませんでした: {e}").into());
                    None
                }
            };
            if let Some(saved) = read(CUSTOM_SETTING) {
                match customs_from(&saved) {
                    Ok(list) => customs = list,
                    Err(e) => {
                        customs_error =
                            Some(format!("追加したサービスを読めませんでした: {e}").into())
                    }
                }
            }
            let all: Vec<Provider> = Provider::ALL.into_iter().chain(customs.clone()).collect();
            let provider = read("ai.provider")
                .and_then(|v| all.iter().copied().find(|p| p.as_str() == v))
                .unwrap_or(Provider::Claude);
            let models: HashMap<Provider, String> = all
                .iter()
                .copied()
                .filter_map(|p| read(&setting_key(p)).map(|m| (p, m)))
                .collect();
            let model = models
                .get(&provider)
                .map(String::as_str)
                .unwrap_or_else(|| provider.default_model());
            let mut efforts: HashMap<String, Effort> = HashMap::new();
            match read(EFFORTS_SETTING) {
                Some(v) => match serde_json::from_str::<HashMap<String, String>>(&v) {
                    Ok(saved) => {
                        efforts = saved
                            .into_iter()
                            .filter_map(|(k, e)| Effort::parse(&e).map(|e| (k, e)))
                            .collect();
                    }
                    Err(e) => {
                        efforts_error =
                            Some(format!("モデルごとの考える深さを読めませんでした: {e}").into())
                    }
                },
                // 前の版で選んでいた深さは、今のモデルのものにする
                None => {
                    if let Some(e) = read(LEGACY_EFFORT_SETTING).and_then(|v| Effort::parse(&v)) {
                        if e != Effort::Default && provider.supports_effort() {
                            efforts.insert(effort_key(provider, model), e);
                        }
                        migrate_effort = true;
                    }
                }
            }
            let effort = efforts
                .get(&effort_key(provider, model))
                .copied()
                .unwrap_or(Effort::Default);
            let coordinators = all
                .iter()
                .copied()
                .filter_map(|p| {
                    read(&coordinator_key(p))
                        .filter(|m| !m.is_empty())
                        .map(|m| (p, m))
                })
                .collect();
            ui = read(UI_SETTING)
                .and_then(|v| serde_json::from_str::<Value>(&v).ok())
                .map(|v| SavedUi {
                    open: v["open"].as_bool().unwrap_or(false),
                    chat_window: v["chat"] == "window",
                    // 前の版はシェルの場所を最初から開いていて、閉じていなければ "docked" が残っている。
                    // 版の印のないものは、開いた場所に関わらずチャットの横には出さない（別ウィンドウはそのまま）
                    shell: match (v["v"].as_u64(), v["shell"].as_str()) {
                        (None, Some("window")) => "window".to_owned(),
                        (None, _) => "closed".to_owned(),
                        (Some(_), shell) => shell.unwrap_or("closed").to_owned(),
                    },
                    chat_width: v["cw"].as_f64().map(|w| w as f32),
                    shell_width: v["sw"].as_f64().map(|w| w as f32),
                    chats_hidden: v["chats_hidden"].as_bool().unwrap_or(false),
                    bounds: [
                        saved_bounds(&v["chat_bounds"]),
                        saved_bounds(&v["shell_bounds"]),
                    ],
                    panes: v["panes"].as_str().map(str::to_owned),
                })
                .unwrap_or_default();
            bot = read(BOT_SETTING).filter(|b| !b.is_empty());
            for (key, what, into) in [
                (BOT_AI_SETTING, "bot", &mut bot_ai),
                (ROUTINE_AI_SETTING, "ルーティン", &mut routine_ai),
            ] {
                if let Some(saved) = read(key) {
                    match choices_from(&saved) {
                        Ok(choices) => *into = choices,
                        Err(e) => {
                            choices_error =
                                Some(format!("{what}ごとの AI を読めませんでした: {e}").into())
                        }
                    }
                }
            }
            if let Some(names) =
                read(MODEL_NAMES_SETTING).and_then(|v| serde_json::from_str(&v).ok())
            {
                model_names = names;
            }
            if let Some(index) =
                read(CHATS_SETTING).and_then(|v| serde_json::from_str::<Value>(&v).ok())
            {
                current = index["current"].as_str().map(str::to_owned);
                for v in index["chats"].as_array().into_iter().flatten() {
                    if let Some(id) = v["id"].as_str() {
                        chats.push(ChatInfo {
                            id: id.to_owned(),
                            title: v["title"].as_str().unwrap_or_default().to_owned().into(),
                            task: v["task"].as_str().map(str::to_owned),
                            bot: v["bot"].as_str().map(str::to_owned),
                            updated: v["updated"].as_i64().unwrap_or(0),
                            preview: v["preview"].as_str().unwrap_or_default().to_owned().into(),
                        });
                    }
                }
            }
            let saved = match &current {
                Some(id) => read(&chat_key(id)),
                None => {
                    // 会話を 1 つだけ保存していたころの形
                    let old = read(CHAT_SETTING);
                    legacy_chat = old.is_some();
                    old
                }
            };
            chat = saved.and_then(|v| serde_json::from_str::<Value>(&v).ok());
            for v in read(RUNS_SETTING)
                .and_then(|v| serde_json::from_str::<Value>(&v).ok())
                .as_ref()
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                runs.push(Run {
                    id: v["id"].as_str().unwrap_or_default().to_owned(),
                    kind: match v["kind"].as_str() {
                        Some("track") => RunKind::Track,
                        Some("watch") => RunKind::Watch,
                        Some("repeat") => RunKind::Repeat,
                        _ => RunKind::Arrange,
                    },
                    tasks: v["tasks"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|t| {
                            (
                                t["id"].as_str().unwrap_or_default().to_owned(),
                                t["title"].as_str().unwrap_or_default().to_owned().into(),
                            )
                        })
                        .collect(),
                    at: v["at"].as_i64().unwrap_or(0),
                    error: v["error"].as_str().map(|e| e.to_owned().into()),
                    seen: v["seen"].as_bool().unwrap_or(true),
                    items: v["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(item_from)
                        .collect(),
                });
            }
            auto_run = read("ai.auto_run").as_deref() == Some("1");
            arrange = read("ai.arrange").as_deref() != Some("0");
            track = read("ai.track").as_deref() != Some("0");
            browser_links = read(BROWSER_LINKS_SETTING).as_deref() == Some("1");
            slack_browser = read(SLACK_BROWSER_SETTING).as_deref() == Some("1");
            let defaults = Watch::default();
            watch = Watch {
                enabled: read("ai.watch.enabled").as_deref() != Some("0"),
                minutes: read("ai.watch.minutes")
                    .and_then(|v| v.parse().ok())
                    .filter(|m| WATCH_MINUTES.contains(m))
                    .unwrap_or(defaults.minutes),
                instruction: read("ai.watch.instruction")
                    .filter(|v| !v.trim().is_empty())
                    .unwrap_or(defaults.instruction),
            };
            (provider, effort, efforts, models, coordinators)
        };
        if efforts_error.is_some() {
            error = efforts_error;
        }
        if customs_error.is_some() {
            error = customs_error;
        }
        if choices_error.is_some() {
            error = choices_error;
        }
        let local_url = db
            .read(cx)
            .store
            .setting(LOCAL_URL_SETTING)
            .unwrap_or_else(|e| {
                error = Some(format!("AI の設定を読めませんでした: {e}").into());
                None
            })
            .unwrap_or_default();
        let last = Choice {
            provider: provider.as_str().to_owned(),
            model: models
                .get(&provider)
                .cloned()
                .unwrap_or_else(|| provider.default_model().to_owned()),
            effort,
        };
        let mut this = Self {
            db,
            config,
            last,
            provider,
            models,
            effort,
            efforts,
            bot_ai,
            routine_ai,
            key: KeyState::Unknown,
            chatgpt: ChatGptSignIn::Idle,
            chatgpt_error: None,
            github: GithubAccount::Unknown,
            github_read: 0,
            listed: Vec::new(),
            model_names,
            catalog: None,
            local_url,
            local_found: Vec::new(),
            local_server: None,
            local_searching: false,
            local_error: None,
            local_search: 0,
            local_lacks: HashMap::new(),
            lack_noticed: HashSet::new(),
            turns: Vec::new(),
            items: Vec::new(),
            busy: false,
            pending: None,
            shell: Vec::new(),
            shell_rev: 0,
            shell_dropped: 0,
            shell_json: Default::default(),
            shell_sent: Default::default(),
            ansi: ansi::State::default(),
            cwd: dirs::home_dir()
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_else(|| ".".into()),
            history: Vec::new(),
            running: None,
            agent_handles: Vec::new(),
            agent_wait: AgentWait::new(),
            own_command: false,
            allowed: Vec::new(),
            turn_shell: Shell::standard(),
            agent_program: None,
            auto_run,
            chat_window: None,
            // シェルの場所は、ユーザーが開いたときだけ出す。保存したものがなければ閉じておく
            shell_place: if ui.shell == "docked" {
                ShellPlace::Docked
            } else {
                ShellPlace::Closed
            },
            conversation: malakt_core::new_id(),
            task: None,
            error,
            watch,
            watch_status: None,
            watch_timer: None,
            watch_epoch: (unix_now(), cx.background_executor().now()),
            auto: false,
            arrange,
            arranging: Vec::new(),
            arrange_notes: HashMap::new(),
            track,
            browser_links,
            slack_browser,
            slack_cli_down: None,
            tracking: Vec::new(),
            track_notes: HashMap::new(),
            tracked: HashMap::new(),
            track_waiting: Vec::new(),
            comment_mark: None,
            call_mark: None,
            import_seen: None,
            track_timer: None,
            track_retry: false,
            auto_key: None,
            auto_key_reading: None,
            known: None,
            fresh: None,
            holding: Vec::new(),
            arrange_retry: false,
            open: ui.open,
            restore: (ui.open || ui.shell == "window")
                .then_some((ui.open && ui.chat_window, ui.shell == "window")),
            saved_ui: String::new(),
            saved_chat: (0, 0, String::new()),
            chat_width: ui
                .chat_width
                .unwrap_or(CHAT_WIDTH)
                .clamp(CHAT_MIN_WIDTH, PANE_MAX_WIDTH),
            shell_width: ui
                .shell_width
                .unwrap_or(SHELL_WIDTH)
                .clamp(SHELL_MIN_WIDTH, PANE_MAX_WIDTH),
            chats_shown: !ui.chats_hidden,
            resizing: false,
            window_bounds: ui.bounds,
            window_panes: ui.panes,
            place: String::new(),
            attached: Vec::new(),
            attached_workspaces: Vec::new(),
            attached_comments: Vec::new(),
            files: Vec::new(),
            next_file: 0,
            sending_files: Vec::new(),
            workspace: None,
            bot,
            worker,
            guest: false,
            unsaved: false,
            picked: false,
            read_only: false,
            routine: false,
            asked: HashMap::new(),
            ask_note: None,
            ask_unattended: false,
            item_times: HashMap::new(),
            tool_spans: HashMap::new(),
            busy_since: None,
            streaming: None,
            reactions: HashMap::new(),
            reaction_notes: Vec::new(),
            edited: HashSet::new(),
            unread: HashSet::new(),
            edits: Vec::new(),
            reaction_wait: None,
            check_in_timer: None,
            coordinators,
            customs,
            routing: Vec::new(),
            rerouted: Vec::new(),
            routing_seq: Vec::new(),
            routing_items: Vec::new(),
            sent_seq: 0,
            queued: Vec::new(),
            parallel: Vec::new(),
            guests: Vec::new(),
            background: Vec::new(),
            front: None,
            results: Vec::new(),
            threads_window: None,
            threads_show: None,
            threads_open: None,
            chats,
            chat_task: None,
            legacy_chat,
            auto_mark: None,
            held_turns: Vec::new(),
            auto_kind: RunKind::Arrange,
            auto_tasks: Vec::new(),
            auto_error: None,
            runs,
            runs_dirty: false,
            remote: None,
            share_keys: Vec::new(),
            copied: mirror::Copied::default(),
            _subscriptions: Vec::new(),
        };
        if worker {
            return this;
        }
        if migrate_effort {
            this.migrate_effort(cx);
        }
        this._subscriptions = vec![
            cx.observe(&this.db.clone(), |this, _, cx| {
                // bot を選んでいない会話は、メインの bot を変えたら、その bot の AI で答える
                if this.bot.is_none() && !this.busy {
                    this.follow_bot(cx);
                }
                this.tasks_changed(cx);
                this.comments_changed(cx);
                this.comment_calls(cx);
                this.repeat_jobs(cx);
            }),
            cx.observe_self(|this, cx| this.persist(cx)),
            cx.observe_self(|this, cx| {
                if this.arrange_retry {
                    this.arrange_retry = false;
                    this.tasks_changed(cx);
                }
            }),
            cx.observe_self(|this, cx| {
                // 答え終わったら、書き直した発言と、続きとして待っているメッセージを送る
                this.answer_edits(cx);
                this.send_next_queued(cx);
            }),
            // 自動の処理の間に終わった並列の会話の結果は、終わってから会話に出す
            cx.observe_self(|this, cx| this.deliver_results(cx)),
            // サービス・モデル・キーを変えたら、ペインの会話にも写す
            cx.observe_self(|this, cx| this.sync_guests(cx)),
            cx.observe_self(|this, cx| {
                if this.track_retry {
                    this.track_retry = false;
                    this.track_flush(cx);
                }
            }),
            cx.observe_self(|this, cx| this.repeat_jobs(cx)),
        ];
        if let Some(chat) = chat {
            this.load_chat(&chat);
        }
        if let Some(id) = current {
            this.conversation = id;
        }
        this.follow_bot(cx);
        this.chat_task = this.linked_task();
        this.saved_ui = this.ui_json();
        this.saved_chat = this.chat_mark();
        this.restart_watch(cx);
        this.start_check_ins(cx);
        // 今あるタスクは、もう見たものにする
        this.tasks_changed(cx);
        this.comments_changed(cx);
        this.comment_calls(cx);
        // 前の起動で使われなくなった、添えたファイルの中身を消す
        this.sweep_files(cx);
        this
    }

    // ---- 次の起動で戻すもの ----

    pub fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetOpen { open }) {
            return;
        }
        if self.open != open {
            self.open = open;
            cx.notify();
        }
    }

    /// ドラッグ中の幅。範囲に収める。
    pub fn set_widths(&mut self, chat: f32, shell: f32, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetWidths { chat, shell }) {
            return;
        }
        let chat = chat.clamp(CHAT_MIN_WIDTH, PANE_MAX_WIDTH).round();
        let shell = shell.clamp(SHELL_MIN_WIDTH, PANE_MAX_WIDTH).round();
        if (chat, shell) != (self.chat_width, self.shell_width) {
            self.chat_width = chat;
            self.shell_width = shell;
            cx.notify();
        }
    }

    /// 広いチャットで、会話の一覧を左に並べる・しまう。
    pub fn set_chats_shown(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetChatsShown { shown }) {
            return;
        }
        if self.chats_shown != shown {
            self.chats_shown = shown;
            cx.notify();
        }
    }

    fn ui_json(&self) -> String {
        serde_json::json!({
            // 2: シェルの場所を最初は閉じるようにした版。印のない前の版の "docked" は閉じて読む
            "v": UI_VERSION,
            "open": self.open || self.chat_window.is_some(),
            "chat": if self.chat_window.is_some() { "window" } else { "docked" },
            "shell": match self.shell_place {
                // ペインに置いたターミナルは、ペインの側が覚えて戻す
                ShellPlace::Closed | ShellPlace::Pane(_) => "closed",
                ShellPlace::Docked => "docked",
                ShellPlace::Window(_) => "window",
            },
            "cw": self.chat_width,
            "sw": self.shell_width,
            "chats_hidden": !self.chats_shown,
            "chat_bounds": self.window_bounds[0],
            "shell_bounds": self.window_bounds[1],
            "panes": self.window_panes,
        })
        .to_string()
    }

    fn chat_mark(&self) -> (usize, usize, String) {
        (
            self.items.len(),
            self.turns.len(),
            self.conversation.clone(),
        )
    }

    /// 表示の状態と会話を保存する。変わっていなければ書き込まない。
    fn persist(&mut self, cx: &mut Context<Self>) {
        // 表示の状態は、ロックしている間は保存しない。会話と実行の記録は、ロックしている間に
        // 終わった実行の結果も残す
        let unlocked = self.db.read(cx).unlocked;
        // 起動してすぐ、別ウィンドウを開き直す前の状態では上書きしない
        if unlocked && self.restore.is_none() && !self.resizing {
            let ui = self.ui_json();
            // 表示の状態を保存しても、出しているエラーは消さない
            let error = self.error.clone();
            if ui != self.saved_ui && self.save_setting(UI_SETTING, &ui, cx) {
                self.saved_ui = ui;
                self.error = error;
            }
        }
        let mark = self.chat_mark();
        if !self.busy && mark != self.saved_chat && self.save_chat(cx) {
            self.saved_chat = mark;
        }
        if self.runs_dirty {
            let runs: Vec<Value> = self
                .runs
                .iter()
                .map(|run| {
                    serde_json::json!({
                        "id": run.id,
                        "kind": run.kind.as_str(),
                        "tasks": run.tasks.iter().map(|(id, title)| {
                            serde_json::json!({"id": id, "title": title})
                        }).collect::<Vec<_>>(),
                        "at": run.at,
                        "error": run.error,
                        "seen": run.seen,
                        "items": run.items.iter().map(item_json).collect::<Vec<_>>(),
                    })
                })
                .collect();
            if self.save_setting(RUNS_SETTING, &Value::Array(runs).to_string(), cx) {
                self.runs_dirty = false;
            }
        }
    }

    /// 今の会話を始めたタスク。一覧に書いてあるものから。
    fn linked_task(&self) -> Option<(String, SharedString)> {
        let info = self.chats.iter().find(|c| c.id == self.conversation)?;
        Some((info.task.clone()?, info.title.clone()))
    }

    fn remove_setting(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let result = self.db.update(cx, |db, _| db.store.set_setting(key, None));
        match result {
            Ok(()) => true,
            Err(e) => {
                self.error = Some(format!("AI の会話を消せませんでした: {e}").into());
                cx.notify();
                false
            }
        }
    }

    fn save_index(&mut self, cx: &mut Context<Self>) -> bool {
        // 会話の一覧は、共有の会話が持っている。裏の会話とペインの会話は、起動したときの写ししか
        // 持たないので、ここから書くと一覧が古い中身で上書きされる
        if self.worker {
            return true;
        }
        let chats: Vec<Value> = self
            .chats
            .iter()
            .map(|c| {
                serde_json::json!({
                    "id": c.id, "title": c.title, "task": c.task, "bot": c.bot,
                    "updated": c.updated, "preview": c.preview,
                })
            })
            .collect();
        let current = self.front.as_deref().unwrap_or(&self.conversation);
        let index = serde_json::json!({"current": current, "chats": chats}).to_string();
        self.save_setting(CHATS_SETTING, &index, cx)
    }

    /// 会話の一覧に出す、今の会話の題。
    fn chat_title(&self) -> SharedString {
        match &self.chat_task {
            Some((_, title)) => title.clone(),
            None => self
                .items
                .iter()
                .find_map(|item| match item {
                    Item::User(text) => Some(clip_chars(
                        text.lines().next().unwrap_or_default(),
                        MAX_TITLE_CHARS,
                    )),
                    _ => None,
                })
                // ファイルだけを送った会話は、そのファイルの名前
                .or_else(|| {
                    self.items.iter().find_map(|item| match item {
                        Item::Files(files) => {
                            files.first().map(|f| clip_chars(&f.name, MAX_TITLE_CHARS))
                        }
                        _ => None,
                    })
                })
                .unwrap_or_else(|| "新しいチャット".to_owned())
                .into(),
        }
    }

    /// 今の会話を保存し、一覧のいちばん前に置く。空の会話は一覧に出さない。
    fn save_chat(&mut self, cx: &mut Context<Self>) -> bool {
        // ペインの会話は、共有の会話が保存する（[`Session::guest_changed`]）。変わったことだけ覚える
        if self.worker {
            self.unsaved = true;
            return true;
        }
        if self.items.is_empty() {
            return self.save_index(cx);
        }
        let id = self.conversation.clone();
        let chat = self.chat_json();
        if !self.save_setting(&chat_key(&id), &chat, cx) {
            return false;
        }
        let title = self.chat_title();
        self.chats.retain(|c| c.id != id);
        self.chats.insert(
            0,
            ChatInfo {
                id,
                title,
                task: self.chat_task.as_ref().map(|(id, _)| id.clone()),
                bot: self.bot.clone(),
                updated: malakt_core::now_ms(),
                preview: chat_preview(&self.items),
            },
        );
        if !self.trim_chats(cx) {
            return false;
        }
        if self.legacy_chat && self.remove_setting(CHAT_SETTING, cx) {
            self.legacy_chat = false;
        }
        self.save_index(cx)
    }

    /// 古い会話から消すので、増え続けない。
    fn trim_chats(&mut self, cx: &mut Context<Self>) -> bool {
        let mut trimmed = false;
        while self.chats.len() > MAX_CHATS {
            let last = self.chats[self.chats.len() - 1].id.clone();
            if !self.remove_setting(&chat_key(&last), cx) {
                return false;
            }
            self.chats.pop();
            trimmed = true;
        }
        if trimmed {
            self.sweep_files(cx);
        }
        true
    }

    /// 振り分けのモデルを設定してあるか。
    pub fn coordinator_set(&self) -> bool {
        self.coordinators.contains_key(&self.provider)
    }

    /// 振り分けに使うモデル。設定していなければ、今のモデル。
    pub fn coordinator_model(&self) -> String {
        self.coordinators
            .get(&self.provider)
            .cloned()
            .unwrap_or_else(|| self.model().to_owned())
    }

    /// 振り分けに使うモデルを設定する。`None` なら、今のモデルを使う。
    pub fn set_coordinator(&mut self, model: Option<&str>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetCoordinator {
            model: model.map(str::to_owned),
        }) {
            return;
        }
        let key = coordinator_key(self.provider);
        if !self.save_setting(&key, model.unwrap_or_default(), cx) {
            return;
        }
        match model {
            Some(model) => self.coordinators.insert(self.provider, model.to_owned()),
            None => self.coordinators.remove(&self.provider),
        };
        cx.notify();
    }

    /// 考え中に送られたメッセージを、今の会話の続きにするか、並列の別の会話にするか、AI に決めさせる。
    fn route(&mut self, mut queued: Queued, cx: &mut Context<Self>) {
        let text: SharedString = queued.text.clone().into();
        self.routing.push(text.clone());
        self.routing_seq.push(queued.seq);
        self.routing_items.push(queued.shown.map(|(_, last)| last));
        // 今の会話の終わりのほうを、振り分けの手がかりに渡す。会話に出してある、まだ bot に渡していない発言は、
        // 下の待っている発言と次のメッセージで渡す
        let mut waiting = self.waiting_lasts();
        waiting.extend(queued.shown.map(|(_, last)| last));
        waiting.extend(self.unread.iter().copied());
        let mut recent: Vec<String> = self
            .shown_items()
            .iter()
            .enumerate()
            .rev()
            .filter(|(ix, _)| !waiting.contains(ix))
            .filter_map(|(_, item)| match item {
                Item::User(t) => Some(format!("ユーザー: {}", clip_chars(t, 300))),
                Item::Assistant(t) => Some(format!("AI: {}", clip_chars(t, 300))),
                _ => None,
            })
            .take(6)
            .collect();
        recent.reverse();
        // 待っている発言も、送った順の番号を付けて渡す。「↑別スレッドがいいな」「さっき貼ったリンクは別で」が、
        // どの発言のことかが分かる
        let mut waiting: Vec<String> = Vec::new();
        for (text, seq) in self.routing.iter().zip(&self.routing_seq) {
            if *seq != queued.seq {
                waiting.push(format!("[{seq}] 振り分け中: {}", clip_chars(text, 300)));
            }
        }
        for q in &self.queued {
            waiting.push(format!(
                "[{}] 今の会話の続き: {}",
                q.seq,
                clip_chars(&q.text, 300)
            ));
        }
        for (_, seq, title) in self.movable_parallels(cx) {
            waiting.push(format!("[{seq}] 別の会話: {}", clip_chars(&title, 300)));
        }
        let waiting = if waiting.is_empty() {
            String::new()
        } else {
            format!("待っている発言:\n{}\n\n", waiting.join("\n"))
        };
        let asked = format!(
            "今の会話:\n{}\n\n{waiting}次のメッセージ:\n{}",
            recent.join("\n"),
            queued.text
        );
        let (provider, model, config) =
            (self.provider, self.coordinator_model(), self.config.clone());
        let conv = self.conversation.clone();
        cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            let result = Self::route_run(&this, &config, provider, &model, asked, cx).await;
            // チャットがもうなければ、送る先もない
            let _ = this.update(cx, |this, cx| {
                if let Some(at) = this.routing.iter().position(|t| *t == text) {
                    this.routing.remove(at);
                    this.routing_seq.remove(at);
                    this.routing_items.remove(at);
                }
                // 振り分けている間に書き直した発言は、書き直したほうを送る
                if let Some(Item::User(text)) =
                    queued.shown.and_then(|(_, last)| this.items.get(last))
                {
                    queued.text = text.to_string();
                }
                // 待っている間にユーザーが移し先を決めていたら、それに従う
                let chosen = this
                    .rerouted
                    .iter()
                    .position(|(t, _)| *t == text)
                    .map(|at| this.rerouted.remove(at).1);
                let result = match chosen {
                    Some(Moved::Parallel) => Ok(Route::New),
                    Some(Moved::Continue) => Ok(Route::Continue),
                    None => result,
                };
                match result {
                    Ok(Route::New) => {
                        this.start_parallel(queued, cx);
                    }
                    Ok(Route::Stop) => {
                        // 今していることを止めて、すぐこのメッセージを送る。止めると待っている続きも消える
                        if this.busy {
                            this.stop(cx);
                        }
                        this.queued.push(queued);
                    }
                    Ok(Route::Move(to, target)) => {
                        // 移す発言がなければ、続きとして AI に送る
                        if !this.move_last(to, target, cx) {
                            this.queued.push(queued);
                        }
                    }
                    Ok(_) => this.queued.push(queued),
                    Err(error) => {
                        this.error = Some(
                            format!("振り分けられなかったので、続きとして送ります: {error}").into(),
                        );
                        this.queued.push(queued);
                    }
                }
                // 並列の作業の結果を待っている間に送った続きも、すぐ bot に渡す
                this.agent_wait.poke();
                cx.notify();
            });
        })
        .detach();
    }

    /// 振り分け役に聞く。
    async fn route_run(
        this: &Live,
        config: &AiConfig,
        provider: Provider,
        model: &str,
        asked: String,
        cx: &mut AsyncApp,
    ) -> Result<Route, String> {
        let found = {
            let config = config.clone();
            cx.background_executor()
                .spawn(async move { keys::lookup(&*config.keys, provider, |n| (config.env)(n)) })
                .await?
        };
        let Some((key, _)) = found else {
            return Err("API キーが設定されていません".into());
        };
        let turns = [Turn::User(asked)];
        let request = wire::Request {
            model,
            effort: Effort::Default,
            system: ROUTE_PROMPT,
            turns: &turns,
            tools: &[],
            fallbacks: false,
            prefix_ttl: None,
            media: Media::All,
            plan: false,
        };
        let conversation = malakt_core::new_id();
        let (_, reply) = Self::request(
            this,
            config,
            provider,
            &key,
            &conversation,
            request,
            false,
            cx,
        )
        .await?;
        if let Some(notice) = reply.notice {
            return Err(notice);
        }
        let answer = reply.text.to_uppercase();
        Ok(if answer.contains("MOVE") {
            Route::Move(
                if answer.contains("NEW") {
                    Moved::Parallel
                } else {
                    Moved::Continue
                },
                route_target(&answer),
            )
        } else if answer.contains("STOP") {
            Route::Stop
        } else if answer.contains("NEW") {
            Route::New
        } else {
            Route::Continue
        })
    }

    /// 答え終わっていれば、続きとして待っているメッセージを 1 つ送る。送ったら `true`。
    fn send_next_queued(&mut self, cx: &mut Context<Self>) -> bool {
        if self.busy || self.queued.is_empty() {
            return false;
        }
        let next = self.queued.remove(0);
        // 入力欄に添えてあるもの（まだ送っていないもの）は、送ったあとで入力欄に戻す
        let composer = (
            std::mem::replace(&mut self.attached, next.attached),
            std::mem::replace(&mut self.attached_workspaces, next.attached_workspaces),
            std::mem::replace(&mut self.attached_comments, next.attached_comments),
            std::mem::replace(&mut self.files, next.files),
        );
        let sent = self.send_shown(&next.text, next.place, next.shown, cx);
        (
            self.attached,
            self.attached_workspaces,
            self.attached_comments,
            self.files,
        ) = composer;
        if !sent && self.error.is_none() {
            self.error =
                Some(format!("「{}」を送れませんでした", clip_chars(&next.text, 20)).into());
            cx.notify();
        }
        sent
    }

    /// 動いている会話の bot。開いている会話、裏で動いている会話、並列の会話（声かけ・ルーティンを含む）を
    /// 見る。`None` は bot を決めていない会話と、アプリが始めた実行（メインの bot がする）。
    pub fn working_bots(&self, cx: &App) -> Vec<Option<String>> {
        let front = self.busy.then(|| self.bot.clone().filter(|_| !self.auto));
        let behind = self.background.iter().map(|conv| conv.bot.clone());
        let parallel = self
            .parallel
            .iter()
            .filter(|p| !p.done)
            .map(|p| p.session.read(cx).bot.clone());
        // ペインに置いた bot の会話
        let panes = self
            .guests
            .iter()
            .map(|g| g.session.read(cx))
            .filter(|g| g.busy)
            .map(|g| g.bot.clone());
        front
            .into_iter()
            .chain(behind)
            .chain(parallel)
            .chain(panes)
            .collect()
    }

    /// 動いている並列の会話の数。
    pub fn running_parallel(&self) -> usize {
        self.parallel.iter().filter(|p| !p.done).count()
    }

    /// 別の会話を裏で始める。終わったら、会話の一覧に足す。
    /// ペインに置いた bot の会話は、共有の会話に頼む。結果はこのペインの会話に出す。
    fn start_parallel(&mut self, queued: Queued, cx: &mut Context<Self>) -> bool {
        let bot = self.bot.clone();
        if !self.guest {
            return self.start_parallel_as(queued, bot, None, None, None, cx);
        }
        let origin = self.conversation.clone();
        let (started, why) = shared(cx).update(cx, |root, cx| {
            let before = root.error.take();
            let started = root.start_parallel_as(queued, bot, None, None, None, cx);
            if started {
                if let Some(p) = root.parallel.last_mut() {
                    p.origin = origin;
                }
            }
            (started, std::mem::replace(&mut root.error, before))
        });
        if !started {
            self.error = why;
        }
        started
    }

    /// 続きに移せる並列の会話（この会話から送って、まだ動いているもの）の、`parallel` の位置と送った順の番号。
    /// ペインに置いた bot の会話は、共有の会話が持っている並列の会話から探す。
    fn movable_parallels(&self, cx: &App) -> Vec<(usize, u64, SharedString)> {
        let find = |list: &[Parallel]| -> Vec<(usize, u64, SharedString)> {
            list.iter()
                .enumerate()
                .filter(|(_, p)| p.movable() && p.origin == self.conversation)
                .filter_map(|(ix, p)| p.queued.as_ref().map(|q| (ix, q.seq, p.title.clone())))
                .collect()
        };
        if self.guest {
            find(&shared(cx).read(cx).parallel)
        } else {
            find(&self.parallel)
        }
    }

    /// 並列の会話 `ix` を止めて、送ったメッセージを返す。動いていないか、ユーザーが送ったものでなければ `None`。
    fn reclaim_parallel(&mut self, ix: usize, cx: &mut Context<Self>) -> Option<Queued> {
        if !self.parallel.get(ix).is_some_and(Parallel::movable) {
            return None;
        }
        let p = self.parallel.remove(ix);
        p.session.update(cx, |s, cx| s.stop(cx));
        cx.notify();
        p.queued
    }

    /// 並列の会話に移せるか。Cursor は CLI をシェルで動かすので、並列では動かさない。
    /// 並列の会話の中からは、さらに並列にしない。ペインに置いた bot の会話は、共有の会話に頼んで並列にする。
    pub fn can_parallel(&self) -> bool {
        self.provider != Provider::Cursor && (!self.worker || self.guest)
    }

    /// 考え中に送った発言を、止める・続き・並列に振り分ける会話か。ウィンドウのチャットと、ペインに置いた bot。
    fn routes_sends(&self) -> bool {
        !self.worker || self.guest
    }

    /// 続きとして待っているメッセージを、並列の別の会話に移す。
    pub fn queued_to_parallel(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::QueuedToParallel { ix }) {
            return;
        }
        if ix >= self.queued.len() || !self.can_parallel() {
            return;
        }
        let queued = self.queued.remove(ix);
        // 始められなかったら、続きに戻す
        if !self.start_parallel(queued.clone(), cx) {
            self.queued.insert(ix, queued);
        }
        cx.notify();
    }

    /// 並列で動いている会話を止めて、送ったメッセージを頼んだ元の会話の続きに移す。
    /// ペインに置いた bot が頼んだものは、そのペインの会話の続きにする。
    pub fn parallel_to_queued(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::ParallelToQueued { ix }) {
            return;
        }
        let Some(origin) = self.parallel.get(ix).map(|p| p.origin.clone()) else {
            return;
        };
        let Some(queued) = self.reclaim_parallel(ix, cx) else {
            return;
        };
        match self.guest_at(&origin, cx) {
            Some(at) => {
                let guest = self.guests[at].session.clone();
                guest.update(cx, |g, cx| {
                    g.queued.push(queued);
                    g.agent_wait.poke();
                    cx.notify();
                });
                // 答え終わっていれば、すぐ送る。送ると共有の会話も読むので、この更新が終わってから
                cx.defer(move |cx| {
                    guest.update(cx, |g, cx| {
                        g.send_next_queued(cx);
                    });
                });
            }
            None => {
                self.queued.push(queued);
                self.agent_wait.poke();
            }
        }
        cx.notify();
    }

    /// 並列の会話 `ix`（[`Self::movable_parallels`] の位置）を止めて、この会話の続きに移す。
    fn parallel_back(&mut self, ix: usize, cx: &mut Context<Self>) {
        if !self.guest {
            self.parallel_to_queued(ix, cx);
            return;
        }
        let queued = shared(cx).update(cx, |root, cx| root.reclaim_parallel(ix, cx));
        if let Some(queued) = queued {
            self.queued.push(queued);
            self.agent_wait.poke();
            cx.notify();
        }
    }

    /// 待っている発言の振り分けを直す。`target`（送った順の番号）があればその発言、なければ
    /// 直前に送った発言（送った順でいちばん新しい、待っている発言）を移す。
    /// 待っている発言がなければ `false`。もう `to` にあれば、何も変えない。
    fn move_last(&mut self, to: Moved, target: Option<u64>, cx: &mut Context<Self>) -> bool {
        if !self.can_parallel() {
            return false;
        }
        let parallels = self.movable_parallels(cx);
        let waiting: Vec<u64> = self
            .routing_seq
            .iter()
            .copied()
            .chain(self.queued.iter().map(|q| q.seq))
            .chain(parallels.iter().map(|(_, seq, _)| *seq))
            .collect();
        let Some(last) = target
            .filter(|seq| waiting.contains(seq))
            .or_else(|| waiting.iter().copied().max())
        else {
            return false;
        };
        if let Some(at) = self.routing_seq.iter().position(|seq| *seq == last) {
            // まだ振り分け中なら、振り分けが終わったときに移す
            let text = self.routing[at].clone();
            self.rerouted.retain(|(t, _)| *t != text);
            self.rerouted.push((text, to));
        } else if let Some(ix) = self.queued.iter().position(|q| q.seq == last) {
            if to == Moved::Parallel {
                self.queued_to_parallel(ix, cx);
            }
        } else if to == Moved::Continue {
            if let Some((ix, _, _)) = parallels.iter().find(|(_, seq, _)| *seq == last) {
                self.parallel_back(*ix, cx);
            }
        }
        true
    }

    /// 並列の会話を `bot` で始める。`label` があれば、入力欄の上の題の前に出す（声かけをする bot の名前）。
    /// `after` があれば、アプリが始めた会話（声かけ・ルーティン）で、終わったら通知を出す。
    /// 声かけは読むだけのツールを使う。始められたら `true`。
    fn start_parallel_as(
        &mut self,
        queued: Queued,
        bot: Option<String>,
        label: Option<&str>,
        after: Option<After>,
        choice: Option<Choice>,
        cx: &mut Context<Self>,
    ) -> bool {
        let check_in = matches!(after, Some(After::CheckIn(_)));
        let routine = match &after {
            Some(After::Routine { workspace, .. }) => Some(workspace.clone()),
            _ => None,
        };
        // コメントに答える bot は、そのタスクのワークスペースのルールで動く
        let comment_space = match &after {
            Some(After::Comment(call)) => Some(call.workspace.clone()),
            _ => None,
        };
        let worker = self.new_worker(bot, cx);
        // AI を選んだルーティンは、その AI で動く
        if let Some(choice) = choice {
            worker.update(cx, |w, cx| w.apply(&choice, cx));
        }
        worker.update(cx, |w, _| {
            w.read_only = check_in;
            if let Some(workspace) = routine {
                // ルーティンは、決めたワークスペースのルールで動く
                w.routine = true;
                w.workspace = workspace;
            }
            if let Some(workspace) = comment_space {
                w.workspace = workspace;
            }
            w.attached = queued.attached.clone();
            w.attached_workspaces = queued.attached_workspaces.clone();
            w.attached_comments = queued.attached_comments.clone();
            w.files = queued.files.clone();
        });
        let sent = worker.update(cx, |w, cx| w.send(&queued.text, queued.place.clone(), cx));
        if !sent {
            let why = worker.read(cx).error.clone();
            self.error = Some(
                format!(
                    "「{}」を並列で送れませんでした{}",
                    clip_chars(&queued.text, 20),
                    why.map(|e| format!(": {e}")).unwrap_or_default()
                )
                .into(),
            );
            return false;
        }
        if let Some(after) = &after {
            // アプリが送った指示は、ユーザーが書いたものではないので、会話には題だけを出す
            let shown: SharedString = after.title().into();
            worker.update(cx, |w, _| {
                for item in &mut w.items {
                    if matches!(item, Item::User(text) if text.as_ref() == queued.text) {
                        *item = Item::Notice(shown.clone());
                    }
                }
            });
        }
        let watch = cx.observe(&worker, |this, worker, cx| {
            this.parallel_changed(&worker, cx)
        });
        let title = match &after {
            Some(after) => after.title(),
            None => clip_chars(
                queued.text.lines().next().unwrap_or_default(),
                MAX_TITLE_CHARS,
            ),
        };
        self.parallel.push(Parallel {
            session: worker,
            title: match label {
                Some(name) => format!("{name}: {title}").into(),
                None => title.into(),
            },
            done: false,
            error: None,
            origin: self.conversation.clone(),
            delivered: false,
            started: malakt_core::now_ms(),
            ended: None,
            queued: after.is_none().then_some(queued),
            after,
            asking: Vec::new(),
            asking_watch: Vec::new(),
            asked_by: None,
            _watch: watch,
        });
        true
    }

    /// 並列の会話を動かす、裏の会話を作る。キーなどは今のものを写し、AI は `bot` のものにする。
    fn new_worker(&mut self, bot: Option<String>, cx: &mut Context<Self>) -> Entity<Session> {
        let (db, config) = (self.db.clone(), self.config.clone());
        let copy = (
            self.provider,
            self.models.clone(),
            self.effort,
            self.efforts.clone(),
            self.key.clone(),
            self.github.clone(),
            self.workspace.clone(),
            self.catalog.clone(),
            self.model_names.clone(),
        );
        let local = (self.local_server.clone(), self.local_lacks.clone());
        // ほかの bot の会話（声かけ・ルーティン・bot からの指示）は、その bot の AI で動く
        let choice = bot.as_ref().map(|id| self.bot_choice(id));
        let worker = cx.new(|cx| {
            let mut w = Session::create(db, config, true, cx);
            (
                w.provider,
                w.models,
                w.effort,
                w.efforts,
                w.key,
                w.github,
                w.workspace,
                w.catalog,
                w.model_names,
            ) = copy;
            w.local_server = local.0;
            w.local_lacks = local.1;
            w.bot = bot;
            w
        });
        if let Some(choice) = choice {
            worker.update(cx, |w, cx| w.apply(&choice, cx));
        }
        mirror::share_sub(&worker, cx);
        worker
    }

    // ---- ペインに置いた bot ----

    fn guest_at(&self, chat: &str, cx: &App) -> Option<usize> {
        self.guests
            .iter()
            .position(|g| g.session.read(cx).conversation == chat)
    }

    /// ペインで開いている会話か。
    pub fn chat_in_pane(&self, chat: &str, cx: &App) -> bool {
        self.guest_at(chat, cx).is_some()
    }

    /// ペインで開いている会話が、答えている途中か。
    pub fn pane_chat_busy(&self, chat: &str, cx: &App) -> bool {
        self.guest_at(chat, cx)
            .is_some_and(|at| self.guests[at].session.read(cx).busy)
    }

    /// ペインの会話として、まだ持っているか。消した会話のペインは、新しい会話に替える。
    pub fn holds_guest(&self, session: &Entity<Session>) -> bool {
        self.guests
            .iter()
            .any(|g| g.session == *session || g.aliases.contains(&session.entity_id()))
    }

    fn add_guest(&mut self, session: Entity<Session>, cx: &mut Context<Self>) -> Entity<Session> {
        let saved = session.update(cx, |g, _| {
            g.guest = true;
            g.chat_mark()
        });
        let watch = cx.observe(&session, |this, guest, cx| this.guest_changed(&guest, cx));
        self.guests.push(Guest {
            session: session.clone(),
            views: 1,
            saved,
            aliases: Vec::new(),
            _watch: watch,
        });
        cx.notify();
        session
    }

    /// bot `bot` と話す新しい会話を、ペイン用に作る。
    pub fn new_guest(&mut self, bot: &str, cx: &mut Context<Self>) -> Entity<Session> {
        if self.is_mirror() {
            let bot = bot.to_owned();
            return self.mirror_guest(None, |key| Cmd::NewGuest { bot, key }, cx);
        }
        let guest = self.new_worker(Some(bot.to_owned()), cx);
        self.add_guest(guest, cx)
    }

    /// 会話 `chat` が、ペインで開いているか、保存してあるか。まだ話していなくて
    /// どのペインにも出ていない会話は `false`（保存していないので、開き直せない）。
    pub fn chat_known(&self, chat: &str, cx: &App) -> bool {
        self.guest_at(chat, cx).is_some() || self.chats.iter().any(|c| c.id == chat)
    }

    /// 保存してある会話 `chat` を、ペインで開く。ほかのペインで開いていれば、同じ会話を見る。
    /// チャットで開いている会話、裏や並列で動いている会話は開けない（2 か所から書き換わる）。
    pub fn guest_chat(
        &mut self,
        chat: &str,
        cx: &mut Context<Self>,
    ) -> Result<Entity<Session>, String> {
        if let Some(at) = self.guest_at(chat, cx) {
            if self.is_mirror() {
                let existing = self.guests[at].session.clone();
                let chat = chat.to_owned();
                return Ok(self.mirror_guest(
                    Some(existing),
                    |key| Cmd::GuestChat { chat, key },
                    cx,
                ));
            }
            self.guests[at].views += 1;
            return Ok(self.guests[at].session.clone());
        }
        let Some(info) = self.chats.iter().find(|c| c.id == chat).cloned() else {
            return Err("会話の一覧から消えています".to_owned());
        };
        let title = &info.title;
        if chat == self.conversation || self.front.as_deref() == Some(chat) {
            return Err(format!("「{title}」はチャットで開いています"));
        }
        if self.chat_running(chat) {
            return Err(format!(
                "「{title}」は裏で動いています。終わってから開けます"
            ));
        }
        if self
            .parallel
            .iter()
            .any(|p| !p.done && p.session.read(cx).conversation == chat)
        {
            return Err(format!(
                "「{title}」は並列で動いています。終わってから開けます"
            ));
        }
        let saved = match self.db.read(cx).store.setting(&chat_key(chat)) {
            Ok(Some(text)) => serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()),
            Ok(None) => Err("保存した中身がありません".to_owned()),
            Err(e) => Err(e.to_string()),
        }
        .map_err(|why| format!("会話「{title}」を開けませんでした: {why}"))?;
        if self.is_mirror() {
            // 読めることだけを確かめた。中身は持ち主が読み直す
            drop(saved);
            let chat = chat.to_owned();
            return Ok(self.mirror_guest(None, |key| Cmd::GuestChat { chat, key }, cx));
        }
        // 終わって残っている並列の会話は手放して、ペインで続ける
        self.parallel
            .retain(|p| p.session.read(cx).conversation != chat);
        let guest = self.new_worker(info.bot.clone(), cx);
        guest.update(cx, |g, _| {
            g.load_chat(&saved);
            // 途中で保存した会話に結果のないツールの呼び出しが残っていても、続きを送れるようにする
            g.settle();
            g.conversation = info.id.clone();
            g.chat_task = info.task.clone().map(|task| (task, info.title.clone()));
        });
        Ok(self.add_guest(guest, cx))
    }

    /// bot `bot` のペインを開く。その bot のいちばん新しい会話（ほかで開いていないもの）を開き、
    /// なければ新しい会話にする。
    pub fn bot_guest(&mut self, bot: &str, cx: &mut Context<Self>) -> Entity<Session> {
        let first = self
            .db
            .read(cx)
            .store
            .ai_bot_or_main(None)
            .map(|b| b.id)
            .ok();
        // ペインを閉じたあとも答えている途中の会話があれば、その会話に戻る
        let left = self.guests.iter_mut().find(|g| {
            g.views == 0 && g.session.read(cx).bot.as_deref().or(first.as_deref()) == Some(bot)
        });
        if let Some(guest) = left {
            if self.remote.is_some() {
                let existing = guest.session.clone();
                let bot = bot.to_owned();
                return self.mirror_guest(Some(existing), |key| Cmd::BotGuest { bot, key }, cx);
            }
            guest.views = 1;
            return guest.session.clone();
        }
        let latest: Vec<String> = self
            .chats
            .iter()
            .filter(|c| c.bot.as_deref().or(first.as_deref()) == Some(bot))
            .filter(|c| !self.chat_in_pane(&c.id, cx))
            .map(|c| c.id.clone())
            .collect();
        for chat in latest {
            if let Ok(guest) = self.guest_chat(&chat, cx) {
                return guest;
            }
        }
        self.new_guest(bot, cx)
    }

    /// ペインがこの会話を出さなくなった。どのペインにも出ていない会話は、答え終わっていれば
    /// 保存して手放す。答えている途中なら、止めずに終わるまで続ける。
    pub fn release_guest(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        if self.is_mirror() {
            if !self.holds_guest(session) {
                return;
            }
            let key = session.read(cx).mirror_key().map(str::to_owned);
            if let Some(key) = key {
                self.ask_owner(cx, || Cmd::ReleaseGuest { key });
            }
            return;
        }
        let Some(at) = self.guests.iter().position(|g| g.session == *session) else {
            return;
        };
        self.guests[at].views = self.guests[at].views.saturating_sub(1);
        self.guest_changed(session, cx);
    }

    /// ペインの会話が今のサービス・モデル・キーで答えるように、送る前に写す。
    pub fn refresh_guest(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        if self.is_mirror() {
            if !self.holds_guest(session) {
                return;
            }
            let key = session.read(cx).mirror_key().map(str::to_owned);
            if let Some(key) = key {
                self.ask_owner(cx, || Cmd::RefreshGuest { key });
            }
            return;
        }
        if !self.holds_guest(session) || session.read(cx).busy {
            return;
        }
        let copy = (
            self.provider,
            self.models.clone(),
            self.effort,
            self.efforts.clone(),
            self.key.clone(),
            self.github.clone(),
            self.workspace.clone(),
            self.catalog.clone(),
            self.model_names.clone(),
            self.local_server.clone(),
            self.local_lacks.clone(),
            self.auto_run,
        );
        session.update(cx, |g, _| {
            (
                g.provider,
                g.models,
                g.effort,
                g.efforts,
                g.key,
                g.github,
                g.workspace,
                g.catalog,
                g.model_names,
                g.local_server,
                g.local_lacks,
                g.auto_run,
            ) = copy;
        });
        // 足したサービスの一覧も、今のものにする
        let customs = self.customs.clone();
        session.update(cx, |g, _| g.customs = customs);
        // ペインの会話は、その bot の AI で答える
        if let Some(choice) = self.guest_choice(session, cx) {
            session.update(cx, |g, cx| g.apply(&choice, cx));
        }
    }

    /// ペインの会話の bot が使う AI。
    fn guest_choice(&self, session: &Entity<Session>, cx: &App) -> Option<Choice> {
        let bot = session.read(cx).current_bot(cx).ok()?;
        Some(self.bot_choice(&bot.id))
    }

    /// サービス・モデル・キー・見つけたサーバーが変わっていたら、答えていないペインの会話に写す。
    fn sync_guests(&mut self, cx: &mut Context<Self>) {
        let stale: Vec<Entity<Session>> = self
            .guests
            .iter()
            .map(|g| g.session.clone())
            .filter(|g| {
                let want = self.guest_choice(g, cx);
                let g = g.read(cx);
                !g.busy
                    && (want.is_some_and(|want| g.choice() != want)
                        // キーは、同じサービスのときだけ写せる
                        || (g.provider == self.provider && g.key != self.key)
                        || g.customs != self.customs
                        || g.local_server != self.local_server
                        || g.auto_run != self.auto_run)
            })
            .collect();
        for guest in stale {
            self.refresh_guest(&guest, cx);
            guest.update(cx, |_, cx| cx.notify());
        }
    }

    /// ペインの会話が変わった。答え終わったら、待っている発言を送り、会話を保存する。
    fn guest_changed(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        let Some(at) = self.guests.iter().position(|g| g.session == *session) else {
            return;
        };
        // ペインで選び直した AI を、その bot の AI として覚える
        if session.read(cx).picked {
            let choice = session.update(cx, |g, _| {
                g.picked = false;
                g.choice()
            });
            if let Ok(bot) = session.read(cx).current_bot(cx) {
                self.set_bot_choice(&bot.id, choice, cx);
            }
        }
        if session.read(cx).busy {
            // どのペインにも出ていない会話は、確認を出す場所がないので、確認が要る操作を断って先へ進める
            if self.guests[at].views == 0 && session.read(cx).pending.is_some() {
                session.update(cx, |g, cx| g.answer(Decision::Deny, cx));
            }
            // 会話の一覧の、動いている印を描き直す
            cx.notify();
            return;
        }
        // 答えている間に書き直した発言を読み直させ、待っている発言を送る
        if session.update(cx, |g, cx| g.answer_edits(cx) || g.send_next_queued(cx)) {
            return;
        }
        let g = session.read(cx);
        let mark = g.chat_mark();
        let mut saved = (mark == self.guests[at].saved && !g.unsaved) || g.items.is_empty();
        if !saved {
            let (id, json, bot) = (g.conversation.clone(), g.chat_json(), g.bot.clone());
            let (title, task) = (
                g.chat_title(),
                g.chat_task.as_ref().map(|(id, _)| id.clone()),
            );
            let preview = chat_preview(&g.items);
            if self.save_setting(&chat_key(&id), &json, cx) {
                self.chats.retain(|c| c.id != id);
                self.chats.insert(
                    0,
                    ChatInfo {
                        id,
                        title,
                        task,
                        bot,
                        updated: malakt_core::now_ms(),
                        preview,
                    },
                );
                saved = self.trim_chats(cx) && self.save_index(cx);
            }
            if saved {
                self.guests[at].saved = mark;
                // 描き直しは頼まない（頼むと、また自分が呼ばれる）
                session.update(cx, |g, _| g.unsaved = false);
            }
        }
        // 保存できなかった会話は、手放さずに次に保存する
        if saved && self.guests[at].views == 0 {
            self.guests.remove(at);
        }
        cx.notify();
    }

    /// 並列の会話 `chat` を、別ウィンドウで見られるようにする。動いているか、終わって残っている
    /// 会話はそのまま使い、もう残っていなければ保存した会話から開き直す。
    pub fn thread_session(
        &mut self,
        chat: &str,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Session>> {
        if let Some(p) = self
            .parallel
            .iter()
            .find(|p| p.session.read(cx).conversation == chat)
        {
            return Some(p.session.clone());
        }
        let fail = |this: &mut Self, why: String, cx: &mut Context<Self>| {
            this.set_error(
                Some(format!("並列の会話を開けませんでした: {why}").into()),
                cx,
            );
            None
        };
        if chat == self.conversation || self.chat_running(chat) {
            return fail(self, "今この会話を開いています".to_owned(), cx);
        }
        let Some(info) = self.chats.iter().find(|c| c.id == chat).cloned() else {
            return fail(self, "会話の一覧から消えています".to_owned(), cx);
        };
        let saved = match self.db.read(cx).store.setting(&chat_key(chat)) {
            Ok(Some(text)) => serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()),
            Ok(None) => Err("保存した中身がありません".to_owned()),
            Err(e) => Err(e.to_string()),
        };
        let saved = match saved {
            Ok(saved) => saved,
            Err(why) => return fail(self, why, cx),
        };
        if self.is_mirror() {
            let chat = chat.to_owned();
            return Some(self.mirror_guest(None, |key| Cmd::ThreadSession { chat, key }, cx));
        }
        let worker = self.new_worker(info.bot.clone(), cx);
        worker.update(cx, |w, _| {
            w.load_chat(&saved);
            w.conversation = info.id.clone();
        });
        let watch = cx.observe(&worker, |this, worker, cx| {
            this.parallel_changed(&worker, cx)
        });
        self.parallel.push(Parallel {
            session: worker.clone(),
            title: info.title,
            done: true,
            error: None,
            origin: self.conversation.clone(),
            delivered: true,
            started: info.updated,
            ended: Some(info.updated),
            after: None,
            queued: None,
            asking: Vec::new(),
            asking_watch: Vec::new(),
            asked_by: None,
            _watch: watch,
        });
        self.trim_parallel(cx);
        cx.notify();
        Some(worker)
    }

    /// 結果を出し終えた並列の会話を、古いものから手放す。別ウィンドウで見ている会話は残す。
    fn trim_parallel(&mut self, cx: &mut Context<Self>) {
        let shown = [self.threads_show.clone(), self.threads_open.clone()];
        let kept = |p: &Parallel| p.done && p.delivered;
        let mut over = self
            .parallel
            .iter()
            .filter(|p| kept(p))
            .count()
            .saturating_sub(MAX_KEPT_PARALLEL);
        self.parallel.retain(|p| {
            let id = &p.session.read(cx).conversation;
            if over == 0 || !kept(p) || shown.iter().any(|s| s.as_ref() == Some(id)) {
                return true;
            }
            over -= 1;
            false
        });
    }

    /// 並列の会話が答え終わったら、会話の一覧に足し、結果を頼んだ元の会話に出す。
    /// 終わった会話に別ウィンドウから続きを頼んだら、また動いている会話として扱う。
    fn parallel_changed(&mut self, worker: &Entity<Session>, cx: &mut Context<Self>) {
        let Some(ix) = self.parallel.iter().position(|p| p.session == *worker) else {
            return;
        };
        if worker.read(cx).busy {
            let p = &mut self.parallel[ix];
            if p.done {
                p.done = false;
                p.error = None;
                p.delivered = false;
                p.started = malakt_core::now_ms();
                p.ended = None;
                p.queued = None;
            }
            // 進み具合（ツールの行）を、入力欄の上にも出す
            cx.notify();
            return;
        }
        if self.parallel[ix].done {
            // 終わった会話に付けたリアクションと発言の書き直しは、ここで保存する
            if worker.read(cx).unsaved {
                let (id, json) = {
                    let w = worker.read(cx);
                    (w.conversation.clone(), w.chat_json())
                };
                if self.save_setting(&chat_key(&id), &json, cx) {
                    // 描き直しは頼まない（頼むと、また自分が呼ばれる）
                    worker.update(cx, |w, _| w.unsaved = false);
                }
            }
            return;
        }
        // 別ウィンドウから送って待っている指示があれば、続けて送る
        if worker.update(cx, |w, cx| w.answer_edits(cx) || w.send_next_queued(cx)) {
            return;
        }
        let w = worker.read(cx);
        let (id, json, bot) = (w.conversation.clone(), w.chat_json(), w.bot.clone());
        // 最後に送った指示より後ろが、今回の結果
        let turn = w
            .items
            .iter()
            .rposition(|item| matches!(item, Item::User(_)))
            .map_or(0, |at| at + 1);
        let made = &w.items[turn..];
        let preview = chat_preview(made);
        // 失敗は、会話が失敗で終わったときだけ。途中の失敗（読めなかったリンクなど）のあとに
        // bot が答え終えていれば、その返事が結果
        let error = made
            .iter()
            .rev()
            .find(|item| matches!(item, Item::Error(_) | Item::Assistant(_)))
            .and_then(|item| match item {
                Item::Error(e) => Some(e.clone()),
                _ => None,
            });
        let reply = made.iter().rev().find_map(|item| match item {
            Item::Assistant(text) => Some(text.clone()),
            _ => None,
        });
        // ユーザーが止めた会話は、結果を出さない
        let stopped =
            matches!(made.last(), Some(Item::Notice(text)) if stopped_parts(text).is_some());
        // bot のコメントのすぐあとのコメントが、その bot に向けたものでなかった。会話も通知も残さない
        let passed = matches!(&self.parallel[ix].after, Some(After::Comment(call)) if !call.named)
            && error.is_none()
            && reply.as_deref().is_some_and(not_for_me);
        if passed {
            self.parallel.remove(ix);
            cx.notify();
            return;
        }
        let title = self.parallel[ix].title.clone();
        if self.save_setting(&chat_key(&id), &json, cx) {
            self.chats.retain(|c| c.id != id);
            self.chats.insert(
                0,
                ChatInfo {
                    id: id.clone(),
                    title: title.clone(),
                    task: None,
                    bot,
                    updated: malakt_core::now_ms(),
                    preview,
                },
            );
            if self.trim_chats(cx) {
                self.save_index(cx);
            }
        }
        let now = malakt_core::now_ms();
        let after = self.parallel[ix].after.clone();
        if let Some(after) = &after {
            self.after_notice(after, worker, error.as_ref(), cx);
        }
        let p = &mut self.parallel[ix];
        p.done = true;
        p.ended = Some(now);
        p.error = error.clone();
        // コメントへの答えはタスクのコメントに出ているので、入力欄の上には残さない（通知から開ける）
        let answered = matches!(p.after, Some(After::Comment(_)));
        if answered {
            p.delivered = true;
        }
        // 返事を待っている bot がいれば、結果はその bot に返す（その bot が自分の会話に出す）
        let asking = std::mem::take(&mut p.asking);
        p.asking_watch.clear();
        // アプリが始めた会話（声かけ・ルーティン）は、元の会話に確認を出さない
        let asked_from = p.after.is_none().then(|| p.origin.clone());
        if stopped {
            p.delivered = true;
            for tx in asking {
                // 待っている側がもういなければ、返す先がない
                let _ = tx.try_send(Err("ユーザーが、相手の bot の会話を止めました".to_owned()));
            }
        } else if after.is_none() {
            let result = ThreadResult {
                chat: id,
                title,
                error: match (&error, &reply) {
                    (Some(e), _) => Some(e.clone()),
                    (None, None) => Some("返事が空でした".into()),
                    (None, Some(_)) => None,
                },
                reply: reply.unwrap_or_default(),
                ms: p.elapsed(now),
                told: false,
            };
            if asking.is_empty() {
                self.results.push((p.origin.clone(), result));
                self.deliver_results(cx);
            } else {
                p.delivered = true;
                for tx in asking {
                    // 待っている側がもういなければ、返す先がない
                    let _ = tx.try_send(Ok(ThreadResult {
                        told: true,
                        ..result.clone()
                    }));
                }
                self.trim_parallel(cx);
            }
        }
        // 止まった会話が頼んだ元の会話に出していた確認は、答えを待つ側がいないので消す
        if let Some(origin) = asked_from {
            let clear = |s: &mut Self, cx: &mut Context<Self>| {
                if s.pending.as_ref().is_some_and(|p| !p.waited()) {
                    s.pending = None;
                    cx.notify();
                }
            };
            match self.guest_at(&origin, cx) {
                Some(at) => self.guests[at].session.clone().update(cx, clear),
                None => {
                    // 元の会話がもう開いていなければ、確認は今開いている会話に出ている
                    if self.in_conv(&origin, false, cx, clear).is_none() {
                        clear(self, cx);
                    }
                }
            }
        }
        if answered {
            self.trim_parallel(cx);
        }
        cx.notify();
    }

    // ---- ほかの bot に送る（ask_bot） ----

    /// ほかの bot に指示を送られた会話か。送られた bot のキャラで、裏で実行する。
    fn bot_talk(&self) -> bool {
        self.worker && !self.guest && !self.asked.is_empty()
    }

    /// 確認に答える人がいない実行か（ルーティン、定期実行、そこからほかの bot に送られた指示）。
    /// コマンドとエージェントへの依頼を、確認を出さずに実行する。
    fn unattended(&self) -> bool {
        self.routine
            || (self.bot_talk() && self.ask_unattended)
            || (self.auto && self.auto_kind == RunKind::Repeat)
    }

    /// 並列の会話 `conv`（ほかの bot に送られた会話、ユーザーが並列で送った会話）の確認を、頼んだ元の
    /// 会話に出す。bot がさらにほかの bot に送っていれば、いちばん元の会話までたどる。
    fn confirm_for(
        &mut self,
        conv: &str,
        tool: &str,
        text: &str,
        answer: async_channel::Sender<Decision>,
        cx: &mut Context<Self>,
    ) -> Relayed {
        let mut id = conv.to_owned();
        // ユーザーが並列で送った会話までたどり着いた。元の会話は、答えている途中でなくてもよい
        let mut by_user = false;
        // 送り合って輪になっていても、止まるようにする
        for _ in 0..=self.parallel.len() {
            let from = self
                .parallel
                .iter()
                .find(|p| p.after.is_none() && p.session.read(cx).conversation == id);
            match from {
                Some(p) => {
                    by_user = p.asked_by.is_none();
                    id = p.origin.clone();
                }
                None => break,
            }
        }
        if id == conv {
            return Relayed::Here;
        }
        let ask = move |s: &mut Self, cx: &mut Context<Self>| {
            // bot が頼んだ元の会話がもう答え終わっていれば、そこで確認を待つ人はいない
            if !s.busy && !by_user {
                return Relayed::Here;
            }
            if s.auto_run || s.allowed.iter().any(|t| t == tool) {
                return Relayed::Allowed;
            }
            // 答えを待つ bot がもういない確認（止めた bot のもの）は、入れ替える
            if s.pending.as_ref().is_some_and(Pending::waited) {
                return Relayed::Busy;
            }
            s.pending = Some(Pending {
                text: text.to_owned().into(),
                shell: tool == tools::RUN_SHELL,
                tool: tool.to_owned(),
                answer,
                from_parallel: by_user,
                _keep: None,
            });
            cx.notify();
            Relayed::Asked
        };
        // ペインに置いた bot が頼んだものは、そのペインに出す
        if let Some(at) = self.guest_at(&id, cx) {
            let guest = self.guests[at].session.clone();
            return guest.update(cx, ask);
        }
        let open = self.conversation == id || self.chat_running(&id);
        if open {
            self.in_conv(&id, false, cx, ask).unwrap_or(Relayed::Here)
        } else if by_user {
            // 元の会話がもう開いていなければ、今開いている会話に出す
            ask(self, cx)
        } else {
            Relayed::Here
        }
    }

    /// `ask_bot` のツールの行に出す文。相手の bot の名前を出す。
    fn ask_summary(&self, name: &str, args: &Value, cx: &App) -> Option<String> {
        if name != tools::ASK_BOT {
            return None;
        }
        let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
        if text("bot_id").is_empty() {
            return Some(format!("分けて実行: {}", tools::head_line(text("message"))));
        }
        let bot = self.db.read(cx).store.ai_bot(text("bot_id")).ok()?;
        Some(format!(
            "「{}」に送る: {}",
            bot.name,
            tools::head_line(text("message"))
        ))
    }

    /// bot `from`（会話 `origin`）の指示 `message` を、bot `bot_id` に送る。相手は並列の別の会話で
    /// 実行し、答え終わると返事が受け口に届く。`chat` があれば、その会話の続きとして送る。
    /// その会話が答えている途中なら `Ok(None)`（終わるのを待って、もう一度呼ぶ）。
    /// `unattended` は、頼んだ側が定期実行やルーティン（確認に答える人がいない実行）のとき。
    #[allow(clippy::too_many_arguments)]
    fn ask_start(
        &mut self,
        unattended: bool,
        origin: &str,
        from: &AiBot,
        bot_id: &str,
        message: &str,
        chat: Option<&str>,
        place: &str,
        cx: &mut Context<Self>,
    ) -> Result<Option<async_channel::Receiver<Asked>>, String> {
        let bot = self.db.read(cx).store.ai_bot(bot_id).map_err(|_| {
            format!("bot（ID: {bot_id}）が見つかりません。list_ai_bots で id を調べてください")
        })?;
        let worker = match chat {
            Some(chat) => {
                if chat == origin {
                    return Err("chat_id が、今の自分の会話です。相手の bot との会話の chat_id を渡してください".into());
                }
                // 開けなかった理由は、頼んだ bot に返す。画面の上には出さない
                let before = self.error.take();
                let found = self.thread_session(chat, cx);
                let why = std::mem::replace(&mut self.error, before);
                let Some(worker) = found else {
                    return Err(why.map_or_else(
                        || format!("chat_id「{chat}」の会話を開けませんでした"),
                        |why| why.to_string(),
                    ));
                };
                let theirs = worker.read(cx).current_bot(cx)?;
                if theirs.id != bot.id {
                    return Err(format!(
                        "chat_id「{chat}」は「{}」との会話です。「{}」に送るときは、chat_id を省くか、「{}」との会話の chat_id を渡してください",
                        theirs.name, bot.name, bot.name
                    ));
                }
                if worker.read(cx).busy {
                    return Ok(None);
                }
                worker
            }
            None => self.new_worker(Some(bot.id.clone()), cx),
        };
        let (from_id, from) = (from.id.clone(), from.name.as_str());
        let note = format!(
            "このメッセージは、ユーザーではなく AI bot「{from}」が送った指示です。返事は「{from}」に届きます。ユーザーは、この会話を別ウィンドウで見ています。聞き返さずに、分かる範囲で実行して、結果を書いてください。"
        );
        let at = worker.read(cx).items.len();
        let sent = worker.update(cx, |w, cx| {
            w.ask_note = Some(note);
            w.ask_unattended = unattended;
            let sent = w.send(message, place.to_owned(), cx);
            if sent {
                // 送った発言に、送り主の bot の名前を付ける
                let ix = w
                    .items
                    .iter()
                    .rposition(|item| matches!(item, Item::User(_)))
                    .filter(|ix| *ix >= at);
                if let Some(ix) = ix {
                    w.asked.insert(ix, from.to_owned().into());
                }
            } else {
                w.ask_note = None;
            }
            sent
        });
        if !sent {
            let why = worker.read(cx).error.clone();
            return Err(format!(
                "「{}」に送れませんでした{}",
                bot.name,
                why.map(|e| format!(": {e}")).unwrap_or_default()
            ));
        }
        let (tx, rx) = async_channel::bounded(1);
        // 頼んだ側をユーザーが止めると、受け口がなくなる。そのときは、頼まれた側も止める
        let watch = {
            let (tx, worker) = (tx.clone(), worker.downgrade());
            cx.spawn(async move |this, cx| {
                tx.closed().await;
                drop(tx);
                // アプリを閉じたあとなら、止める相手もない
                let _ = this.update(cx, |s, cx| s.asker_gone(&worker, cx));
            })
        };
        match self.parallel.iter_mut().find(|p| p.session == worker) {
            Some(p) => {
                p.origin = origin.to_owned();
                p.asked_by = Some(from_id);
                p.asking.push(tx);
                p.asking_watch.push(watch);
            }
            None => {
                let observe = cx.observe(&worker, |this, worker, cx| {
                    this.parallel_changed(&worker, cx)
                });
                let head = clip_chars(message.lines().next().unwrap_or_default(), MAX_TITLE_CHARS);
                self.parallel.push(Parallel {
                    session: worker,
                    title: format!("{}: {head}", bot.name).into(),
                    done: false,
                    error: None,
                    origin: origin.to_owned(),
                    delivered: false,
                    started: malakt_core::now_ms(),
                    ended: None,
                    after: None,
                    queued: None,
                    asking: vec![tx],
                    asking_watch: vec![watch],
                    asked_by: Some(from_id),
                    _watch: observe,
                });
            }
        }
        cx.notify();
        Ok(Some(rx))
    }

    /// 返事を待っていた bot がいなくなった（ユーザーが止めた）。待っている bot がもういなければ、
    /// 頼まれた側の会話も止める。
    fn asker_gone(&mut self, worker: &WeakEntity<Session>, cx: &mut Context<Self>) {
        let Some(worker) = worker.upgrade() else {
            return;
        };
        let Some(p) = self.parallel.iter_mut().find(|p| p.session == worker) else {
            return;
        };
        let before = p.asking.len();
        p.asking.retain(|tx| !tx.is_closed());
        if p.asking.len() < before && p.asking.is_empty() && !p.done {
            worker.update(cx, |w, cx| w.stop(cx));
        }
    }

    /// ほかの bot に指示を送り、その bot が答え終わるまで待って、返事を返す。
    async fn ask_bot(
        this: &Live,
        args: &Value,
        unattended: bool,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let gone = |_| "チャットが閉じられました".to_owned();
        let text = |key: &str| {
            args.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        let (bot_id, message, chat) = (text("bot_id"), text("message"), text("chat_id"));
        if message.is_empty() {
            return Err("message が必要です".into());
        }
        let chat = (!chat.is_empty()).then_some(chat);
        let (from, origin, place) = this
            .read_with(cx, |s, cx| {
                Ok::<_, String>((s.current_bot(cx)?, s.conversation.clone(), s.place.clone()))
            })
            .map_err(gone)??;
        // bot_id がなければ、自分と同じ bot が別の会話で実行する（作業を分けて同時に進める）
        let bot_id = if bot_id.is_empty() {
            from.id.clone()
        } else {
            bot_id
        };
        let root = cx.update(|cx| shared(cx));
        let answer = loop {
            let started = root.update(cx, |root, cx| {
                root.ask_start(
                    unattended,
                    &origin,
                    &from,
                    &bot_id,
                    &message,
                    chat.as_deref(),
                    &place,
                    cx,
                )
            })?;
            match started {
                Some(answer) => break answer,
                // 相手の会話が答えている途中なら、終わるのを待ってから送る
                None => {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(300))
                        .await
                }
            }
        };
        let result = answer
            .recv()
            .await
            .map_err(|_| "ユーザーが、相手の bot の会話を閉じました".to_owned())??;
        // 相手の返事は、頼んだ会話にも出す。押すと、相手との会話を別ウィンドウで開く
        this.update(cx, |s, cx| {
            s.item_times.insert(s.items.len(), malakt_core::now_ms());
            s.items.push(Item::Thread(result.clone()));
            cx.notify();
        })
        .map_err(gone)?;
        match result.error {
            Some(error) => Err(format!(
                "相手の bot が失敗しました: {error}\nchat_id: {}",
                result.chat
            )),
            None => Ok(format!("{}\nchat_id: {}", result.reply, result.chat)),
        }
    }

    /// 並列の会話の結果を、頼んだ元の会話に出す。元の会話を今開いていればチャットに足し、
    /// ほかの会話を開いていれば、保存してある元の会話に書き足す。
    fn deliver_results(&mut self, cx: &mut Context<Self>) {
        if self.results.is_empty() {
            return;
        }
        // 自動の処理の間に足した行は、終わると実行履歴に移るので、終わるまで持っておく
        let mut waiting = Vec::new();
        let mut changed = false;
        for (origin, result) in std::mem::take(&mut self.results) {
            // 元の会話が自動の処理の間は、何も触らずに待つ（描き直しを頼むと、また自分が呼ばれる）
            let held = if origin == self.conversation {
                self.auto_mark.is_some()
            } else {
                self.background
                    .iter()
                    .any(|conv| conv.conversation == origin && conv.auto_mark.is_some())
            };
            if held {
                waiting.push((origin, result));
                continue;
            }
            changed = true;
            let chat = result.chat.clone();
            let item = Item::Thread(result.clone());
            // 元の会話が開いているか、裏で動いているか、ペインに出ていれば、その会話に足す
            let push = |s: &mut Self, _: &mut Context<Self>| {
                if s.auto_mark.is_some() {
                    return false;
                }
                s.item_times.insert(s.items.len(), malakt_core::now_ms());
                s.items.push(item.clone());
                true
            };
            let pushed = match self.guest_at(&origin, cx) {
                Some(at) => {
                    let guest = self.guests[at].session.clone();
                    Some(guest.update(cx, |g, cx| {
                        let pushed = push(g, cx);
                        cx.notify();
                        pushed
                    }))
                }
                None => self.in_conv(&origin, false, cx, push),
            };
            let delivered = match pushed {
                Some(true) => true,
                Some(false) => {
                    waiting.push((origin, result));
                    continue;
                }
                None => match self.append_saved(&origin, &item, cx) {
                    Ok(delivered) => delivered,
                    Err(error) => {
                        self.error = Some(
                            format!("並列の会話の結果を、元の会話に書けませんでした: {error}")
                                .into(),
                        );
                        false
                    }
                },
            };
            if let Some(p) = self
                .parallel
                .iter_mut()
                .find(|p| p.session.read(cx).conversation == chat)
            {
                p.delivered = delivered;
            }
        }
        self.results = waiting;
        if changed {
            self.trim_parallel(cx);
            cx.notify();
        }
    }

    /// 保存してある会話 `chat` の最後に、行を 1 つ書き足す。その会話がもうなければ `false`。
    fn append_saved(
        &mut self,
        chat: &str,
        item: &Item,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        if !self.chats.iter().any(|c| c.id == chat) {
            return Ok(false);
        }
        let key = chat_key(chat);
        let Some(text) = self
            .db
            .read(cx)
            .store
            .setting(&key)
            .map_err(|e| e.to_string())?
        else {
            return Ok(false);
        };
        let mut saved: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let mut value = item_json(item);
        value["at"] = malakt_core::now_ms().into();
        match saved["items"].as_array_mut() {
            Some(items) => items.push(value),
            None => saved["items"] = Value::Array(vec![value]),
        }
        self.db
            .update(cx, |db, _| {
                db.store.set_setting(&key, Some(&saved.to_string()))
            })
            .map_err(|e| e.to_string())?;
        Ok(true)
    }

    /// アプリが始めた会話（声かけ・ルーティン）が終わったら、bot が書いたことを通知（ベルと OS）に出す。
    fn after_notice(
        &mut self,
        after: &After,
        worker: &Entity<Session>,
        error: Option<&SharedString>,
        cx: &mut Context<Self>,
    ) {
        let w = worker.read(cx);
        let chat = w.conversation.clone();
        let said = w.items.iter().rev().find_map(|item| match item {
            Item::Assistant(text) => Some(text.to_string()),
            _ => None,
        });
        let (text, excerpt) = match (said, error) {
            (_, Some(e)) => (after.notice(true), e.to_string()),
            (Some(said), None) => (after.notice(false), said),
            (None, None) => (after.notice(true), "返事が空でした".to_owned()),
        };
        let excerpt = excerpt.split_whitespace().collect::<Vec<_>>().join(" ");
        let dedupe = match after {
            After::CheckIn(_) => format!("check_in:{chat}"),
            After::Routine { .. } => format!("routine:{chat}"),
            After::Comment(_) => format!("comment:{chat}"),
        };
        let result = self.db.update(cx, |db, cx| {
            let made = db
                .store
                .add_bot_check_in_notice(&text, &excerpt, &chat, &dedupe);
            cx.notify();
            made
        });
        if let Err(e) = result {
            self.error = Some(format!("「{text}」を通知に出せませんでした: {e}").into());
        }
    }

    /// 終わった並列の会話を開く。
    pub fn open_parallel(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::OpenParallel { ix }) {
            return;
        }
        let Some(p) = self.parallel.get(ix).filter(|p| p.done) else {
            return;
        };
        let id = p.session.read(cx).conversation.clone();
        self.parallel.remove(ix);
        self.open_chat(&id, cx);
    }

    /// 並列の会話が、入力欄の上に出ているか。結果を元の会話に出し終えたものは出さない。
    pub fn parallel_listed(p: &Parallel) -> bool {
        !(p.done && p.delivered)
    }

    /// 会話や並列の会話を持つ bot の ID を返す関数。bot が決まっていない会話と、消した bot の会話は
    /// メインの bot のものにする。
    fn bot_owner(&self, cx: &App) -> impl Fn(Option<&str>) -> Option<String> {
        // 読めなければ、どの会話もメインの bot のものとして扱う（失敗は bot を使う所で出る）
        let store = &self.db.read(cx).store;
        let ids: Vec<String> = match store.ai_bots() {
            Ok(bots) => bots.into_iter().map(|b| b.id).collect(),
            Err(_) => Vec::new(),
        };
        let main = store.main_ai_bot().map(|b| b.id).ok();
        move |bot| {
            bot.filter(|id| ids.iter().any(|known| known == id))
                .map(str::to_owned)
                .or_else(|| main.clone())
        }
    }

    /// 入力欄の上に出す並列の会話。今話している bot が頼んだものだけを、`parallel` の位置と一緒に返す。
    /// ほかの bot の会話は裏で動き続け、その bot に戻ると出る。
    pub fn parallel_shown(&self, cx: &App) -> Vec<(usize, &Parallel)> {
        self.parallel_shown_for(self.bot.as_deref(), cx)
    }

    /// bot `bot` の会話の入力欄の上に出す並列の会話。`bot` が頼んだものだけを、`parallel` の位置と
    /// 一緒に返す。ペインに置いた bot の会話は、その bot を渡して共有の会話から読む。
    pub fn parallel_shown_for(&self, bot: Option<&str>, cx: &App) -> Vec<(usize, &Parallel)> {
        let owner = self.bot_owner(cx);
        let now = owner(bot);
        self.parallel
            .iter()
            .enumerate()
            .filter(|(_, p)| Self::parallel_listed(p))
            // ほかの bot に送った指示は、送った bot の会話に出す
            .filter(|(_, p)| {
                let bot = p.asked_by.as_deref();
                owner(bot.or(p.session.read(cx).bot.as_deref())) == now
            })
            .collect()
    }

    /// 入力欄の上に出す行（自動の実行・その失敗・並列の会話）が変わったかを見分ける印。
    /// ペインに置いた bot は、共有の会話が変わるたびに描き直すと重いので、この印が変わったときだけ描き直す。
    pub fn tray_mark(&self, cx: &App) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (kind, tasks) in self.autos_running() {
            (kind.label(), tasks).hash(&mut h);
        }
        for run in &self.runs {
            (&run.id, run.error.is_some(), run.seen).hash(&mut h);
        }
        for p in &self.parallel {
            let worker = p.session.read(cx);
            (
                p.session.entity_id(),
                &p.title,
                p.done,
                p.delivered,
                p.error.is_some(),
                &p.asked_by,
                &worker.bot,
                worker.doing(),
            )
                .hash(&mut h);
        }
        h.finish()
    }

    /// アプリが始めた実行（タスクの整理など）を、bot `bot` の会話の入力欄の上に出すか。
    /// 自動の実行はメインの bot がするので、メインの bot の会話にだけ出す。
    pub fn shows_autos(&self, bot: Option<&str>, cx: &App) -> bool {
        let owner = self.bot_owner(cx);
        owner(bot) == owner(None)
    }

    /// 開いた会話の bot を、話す bot にする。会話は、その会話を始めた bot が続ける。
    fn follow_chat_bot(&mut self, bot: Option<String>, cx: &mut Context<Self>) {
        let owner = self.bot_owner(cx);
        let (was, bot) = (owner(self.bot.as_deref()), owner(bot.as_deref()));
        if was == bot {
            return;
        }
        if let Some(id) = bot {
            self.save_setting(BOT_SETTING, &id, cx);
            self.bot = Some(id);
        }
    }

    /// 並列の会話が今していること（実行中のツール）。
    pub fn doing(&self) -> Option<SharedString> {
        self.items.iter().rev().find_map(|item| match item {
            Item::Tool {
                summary,
                state: ToolState::Running,
            } => Some(summary.clone()),
            _ => None,
        })
    }

    /// bot の声かけの通知から、その会話を開く。並列の会話の表示に残っていれば消す。
    pub fn open_check_in(&mut self, chat: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::OpenCheckIn {
            chat: chat.to_owned(),
        }) {
            return;
        }
        if !self.chats.iter().any(|c| c.id == chat) {
            self.error = Some("声かけの会話が見つかりません（会話の一覧から消えています）".into());
            cx.notify();
            return;
        }
        self.parallel
            .retain(|p| !(p.done && p.session.read(cx).conversation == chat));
        self.open_chat(chat, cx);
        cx.notify();
    }

    /// 並列の会話の表示を消す。動いている途中なら止める。
    pub fn dismiss_parallel(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DismissParallel { ix }) {
            return;
        }
        if ix < self.parallel.len() {
            let p = self.parallel.remove(ix);
            if !p.done {
                p.session.update(cx, |s, cx| s.stop(cx));
            }
            cx.notify();
        }
    }

    /// 続きとして待っているメッセージを取り消す。会話に出してあれば、出した所に取り消したことを出す。
    pub fn unqueue(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::Unqueue { ix }) {
            return;
        }
        if ix >= self.queued.len() {
            return;
        }
        let queued = self.queued.remove(ix);
        if let Some((first, last)) = queued.shown {
            // 位置で覚えているもの（リアクション・時刻など）がずれないように、行は消さずに置き換える
            for at in first..=last {
                let Some(item) = self.items.get_mut(at) else {
                    continue;
                };
                // 最後の行（発言、文のない発言はファイルの行）に、取り消したことを出す
                *item = if at < last {
                    match item {
                        Item::Files(_) => Item::Files(Vec::new()),
                        _ => Item::Refs(Vec::new()),
                    }
                } else {
                    let what = if queued.text.is_empty() {
                        queued
                            .files
                            .iter()
                            .map(|f| f.name.as_ref())
                            .collect::<Vec<_>>()
                            .join("、")
                    } else {
                        queued.text.clone()
                    };
                    Item::Notice(format!("「{}」を取り消しました", clip_chars(&what, 20)).into())
                };
                self.reactions.remove(&at);
            }
            if !self.auto {
                self.save_chat(cx);
            }
        }
        cx.notify();
    }

    /// 会話に出してある、bot にまだ渡していない発言（振り分け中と送信待ち）の最後の行（`items` の位置）。
    fn waiting_lasts(&self) -> HashSet<usize> {
        self.routing_items
            .iter()
            .flatten()
            .copied()
            .chain(
                self.queued
                    .iter()
                    .filter_map(|q| q.shown.map(|(_, last)| last)),
            )
            .collect()
    }

    /// bot がリアクションを付ける、bot が読んだいちばん新しいユーザーの発言。考え中に送って
    /// まだ渡していない発言と、並列の会話に回した発言は除く。
    pub fn last_read_user(&self, cx: &App) -> Option<usize> {
        self.items
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, item)| matches!(item, Item::User(_)))
            .map(|(ix, _)| ix)
            .find(|ix| self.waiting_at(*ix, cx).is_none())
    }

    /// 振り分けを待っている、会話に出していない発言。
    pub fn routing_off_chat(&self) -> Vec<SharedString> {
        self.routing
            .iter()
            .zip(&self.routing_items)
            .filter(|(_, item)| item.is_none())
            .map(|(text, _)| text.clone())
            .collect()
    }

    /// 会話の `ix` 番目の発言が、考え中に送って、まだ bot に渡していないものなら、その様子。
    /// 並列の会話に回した発言は、その会話を返す。
    pub fn waiting_at(&self, ix: usize, cx: &App) -> Option<Waiting> {
        if self.unread.contains(&ix) {
            return Some(Waiting::Unread);
        }
        if self.routing_items.contains(&Some(ix)) {
            return Some(Waiting::Routing);
        }
        if let Some(at) = self
            .queued
            .iter()
            .position(|q| q.shown.is_some_and(|(_, last)| last == ix))
        {
            return Some(Waiting::Queued(at));
        }
        let list = if self.guest {
            &shared(cx).read(cx).parallel
        } else {
            &self.parallel
        };
        list.iter()
            .enumerate()
            .find(|(_, p)| {
                p.origin == self.conversation
                    && p.queued
                        .as_ref()
                        .and_then(|q| q.shown)
                        .is_some_and(|(_, last)| last == ix)
            })
            .map(|(at, p)| Waiting::Parallel {
                at,
                chat: p.session.read(cx).chat_id().to_owned(),
                title: p.title.clone(),
                done: p.done,
                movable: p.movable(),
            })
    }

    /// 会話の `ix` 番目の、まだ bot に渡していない発言を並列の会話に回す。
    pub fn waiting_to_parallel(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::WaitingToParallel { ix }) {
            return;
        }
        if let Some(Waiting::Queued(at)) = self.waiting_at(ix, cx) {
            self.queued_to_parallel(at, cx);
        }
    }

    /// 会話の `ix` 番目の、まだ bot に渡していない発言を取り消す。
    pub fn cancel_waiting(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::CancelWaiting { ix }) {
            return;
        }
        if let Some(Waiting::Queued(at)) = self.waiting_at(ix, cx) {
            self.unqueue(at, cx);
        }
    }

    /// 会話の `ix` 番目の、並列の会話に回した発言を、その会話を止めてこの会話の続きに戻す。
    pub fn waiting_back(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::WaitingBack { ix }) {
            return;
        }
        let Some(Waiting::Parallel {
            at, movable: true, ..
        }) = self.waiting_at(ix, cx)
        else {
            return;
        };
        self.parallel_back(at, cx);
    }

    /// 今の会話の ID。
    pub fn chat_id(&self) -> &str {
        &self.conversation
    }

    /// 会話に出すもの。アプリが自動で始めた実行は、会話に混ぜない。
    pub fn shown_items(&self) -> &[Item] {
        let end = self
            .auto_mark
            .map_or(self.items.len(), |items| items.min(self.items.len()));
        &self.items[..end]
    }

    /// 今の会話で動いている、アプリが自動で始めた実行。
    pub fn auto_running(&self) -> Option<(RunKind, &[(String, SharedString)])> {
        self.auto_mark
            .map(|_| (self.auto_kind, self.auto_tasks.as_slice()))
    }

    /// 動いている自動の実行の全部（今の会話のものと、裏で動いているもの）。
    pub fn autos_running(&self) -> Vec<(RunKind, &[(String, SharedString)])> {
        let behind = self
            .background
            .iter()
            .filter(|conv| conv.auto_mark.is_some())
            .map(|conv| (conv.auto_kind, conv.auto_tasks.as_slice()));
        self.auto_running().into_iter().chain(behind).collect()
    }

    /// チャットの外の画面（タスクの画面・左のメニュー・上のバー）が、会話から読むもの。
    /// 外の画面は、これが変わったときだけ描き直す。書いている途中の返事やツールの行が増えるのは
    /// チャットの中だけの変化で、チャットが自分で描き直す。
    pub fn outside(&self, cx: &App) -> Outside {
        let ids = |pick: fn(&Self) -> &Vec<String>, convs: fn(&Conv) -> &Vec<String>| {
            let mut ids: Vec<String> = pick(self).clone();
            for conv in &self.background {
                ids.extend(convs(conv).iter().cloned());
            }
            ids.sort();
            ids
        };
        let mut notes: Vec<_> = self
            .track_notes
            .iter()
            .map(|(id, note)| (id.clone(), note.clone()))
            .collect();
        notes.sort();
        let mut tracked: Vec<_> = self
            .tracked
            .iter()
            .map(|(id, t)| (id.clone(), t.label.clone()))
            .collect();
        tracked.sort();
        Outside {
            busy: self.busy,
            working: self.working_bots(cx),
            arranging: ids(|s| &s.arranging, |c| &c.arranging),
            tracking: ids(|s| &s.tracking, |c| &c.tracking),
            notes,
            tracked,
            runs: self
                .runs
                .iter()
                .map(|r| (r.id.clone(), r.error.clone(), r.seen, r.items.len()))
                .collect(),
            chat_window: self.chat_window.is_some(),
            shell_place: self.shell_place,
            open: self.open,
            key: self.key.clone(),
            widths: (self.chat_width, self.shell_width),
        }
    }

    /// AI が今このタスクを整えているか。
    pub fn is_arranging(&self, task: &str) -> bool {
        let has = |ids: &[String]| ids.iter().any(|id| id == task);
        has(&self.arranging) || self.background.iter().any(|conv| has(&conv.arranging))
    }

    /// AI が今このタスクをコメントから更新しているか。
    pub fn is_tracking(&self, task: &str) -> bool {
        let has = |ids: &[String]| ids.iter().any(|id| id == task);
        has(&self.tracking) || self.background.iter().any(|conv| has(&conv.tracking))
    }

    /// 自動の実行を始める。今の会話が動いていれば待たずに、裏の新しい会話で始める。
    fn behind(
        &mut self,
        cx: &mut Context<Self>,
        start: impl FnOnce(&mut Self, &mut Context<Self>),
    ) {
        if !self.conv_live() {
            start(self, cx);
            return;
        }
        // アプリが始めた実行は bot を決めていない仕事なので、メインの bot がする
        let mut conv = Conv::new(None, self.turn_shell.clone());
        self.swap_conv(&mut conv);
        self.front = Some(conv.conversation.clone());
        // 入力欄に添えてあるものは、開いている会話のもの
        let composer = (
            std::mem::take(&mut self.attached),
            std::mem::take(&mut self.attached_workspaces),
            std::mem::take(&mut self.attached_comments),
            std::mem::take(&mut self.files),
        );
        start(self, cx);
        (
            self.attached,
            self.attached_workspaces,
            self.attached_comments,
            self.files,
        ) = composer;
        self.swap_conv(&mut conv);
        self.front = None;
        // 始める前に終わった実行（API キーがないなど）は、裏に残さない
        if conv.busy {
            self.background.push(conv);
        }
        cx.notify();
    }

    /// 同じ種類の自動の実行が、今の会話か裏で動いているか。
    fn auto_kind_running(&self, kind: RunKind) -> bool {
        self.autos_running().iter().any(|(k, _)| *k == kind)
    }

    /// あるタスクについての実行の記録。新しいものが前。
    pub fn runs_for(&self, task: &str) -> Vec<&Run> {
        self.runs
            .iter()
            .rev()
            .filter(|run| run.tasks.iter().any(|(id, _)| id == task))
            .collect()
    }

    /// 失敗を見たことにして、チャットの上から外す。
    pub fn dismiss_run(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DismissRun { id: id.to_owned() }) {
            return;
        }
        for run in &mut self.runs {
            if run.id == id && !run.seen {
                run.seen = true;
                self.runs_dirty = true;
            }
        }
        cx.notify();
    }

    /// 失敗した実行を、もう一度行う。
    pub fn retry_run(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::RetryRun { id: id.to_owned() }) {
            return;
        }
        let Some(run) = self.runs.iter().find(|run| run.id == id).cloned() else {
            return;
        };
        self.dismiss_run(id, cx);
        match run.kind {
            RunKind::Arrange => {
                for (task, _) in &run.tasks {
                    self.retry_arrange(task, cx);
                }
            }
            RunKind::Track => {
                for (task, _) in &run.tasks {
                    self.retry_track(task, cx);
                }
            }
            RunKind::Watch => {
                self.check_github(cx);
            }
            RunKind::Repeat => {
                for (task, title) in &run.tasks {
                    // 今まさに実行している指示は、そのまま。止めたあとに勝手に動き出さない
                    let running = self.autos_running().iter().any(|(kind, tasks)| {
                        *kind == RunKind::Repeat && tasks.iter().any(|(id, _)| id == task)
                    });
                    if running {
                        continue;
                    }
                    match self.db.update(cx, |db, _| db.store.retry_repeat_ai(task)) {
                        Ok(true) => {}
                        Ok(false) => {
                            self.error = Some(
                                format!("「{title}」の AI への指示は、もう残っていません").into(),
                            )
                        }
                        Err(e) => {
                            self.error = Some(
                                format!("「{title}」の AI への指示を読めませんでした: {e}").into(),
                            )
                        }
                    }
                }
                self.repeat_jobs(cx);
            }
        }
    }

    fn begin_auto(&mut self, kind: RunKind, tasks: Vec<(String, SharedString)>) {
        self.busy = true;
        self.busy_since = Some(malakt_core::now_ms());
        self.auto = true;
        self.auto_mark = Some(self.items.len());
        self.held_turns = std::mem::take(&mut self.turns);
        self.auto_kind = kind;
        self.auto_tasks = tasks;
        self.auto_error = None;
    }

    /// 自動の実行で増えた分を会話から外し、記録に移す。
    fn end_auto(&mut self) {
        let Some(items) = self.auto_mark.take() else {
            return;
        };
        let made = self.items.split_off(items.min(self.items.len()));
        let kept = self.items.len();
        self.tool_spans.retain(|ix, _| *ix < kept);
        self.turns = std::mem::take(&mut self.held_turns);
        let tasks = std::mem::take(&mut self.auto_tasks);
        let error = self.auto_error.take();
        let items: Vec<Item> = made
            .into_iter()
            .filter(|item| !matches!(item, Item::Notice(_)))
            .map(|item| match item {
                Item::Assistant(t) => Item::Assistant(clip_chars(&t, MAX_RUN_CHARS).into()),
                Item::Error(t) => Item::Error(clip_chars(&t, MAX_RUN_CHARS).into()),
                Item::Tool {
                    summary,
                    state: ToolState::Running,
                } => Item::Tool {
                    summary,
                    state: ToolState::Failed("中断しました".into()),
                },
                other => other,
            })
            .collect();
        // 何も起きなかった定期チェックは、記録しない
        if items.is_empty() && error.is_none() && tasks.is_empty() {
            return;
        }
        let skip = items.len().saturating_sub(MAX_RUN_ITEMS);
        self.runs.push(Run {
            id: malakt_core::new_id(),
            kind: self.auto_kind,
            tasks,
            at: malakt_core::now_ms(),
            seen: error.is_none(),
            error,
            items: items[skip..].to_vec(),
        });
        let over = self.runs.len().saturating_sub(MAX_RUNS);
        self.runs.drain(..over);
        self.runs_dirty = true;
    }

    /// 会話の終わりのほうを、決めた大きさまで。古いものから落とすので、増え続けない。
    fn chat_json(&self) -> String {
        let mut turns: Vec<Value> = Vec::new();
        let mut size = 0;
        // AI に送る会話は、ユーザーの発言から始まる形で切る
        let mut start = self.turns.len();
        for (ix, turn) in self.turns.iter().enumerate().rev() {
            let value = match turn {
                Turn::User(text) => serde_json::json!({"k": "user", "t": text}),
                Turn::Files(parts) => serde_json::json!({
                    "k": "files",
                    "files": parts.iter().map(FilePart::to_json).collect::<Vec<_>>(),
                }),
                Turn::Assistant { text, calls, .. } => serde_json::json!({
                    "k": "assistant",
                    "t": text,
                    "calls": calls.iter().map(|c| serde_json::json!({
                        "id": c.id, "name": c.name, "args": c.args,
                    })).collect::<Vec<_>>(),
                }),
                Turn::Tool {
                    id,
                    name,
                    output,
                    is_error,
                } => serde_json::json!({
                    "k": "tool", "id": id, "name": name, "t": output, "e": is_error,
                }),
            };
            size += value.to_string().len();
            if size > MAX_SAVED_CHAT_BYTES {
                break;
            }
            turns.push(value);
            if matches!(turn, Turn::User(_) | Turn::Files(_)) {
                start = ix;
            }
        }
        turns.reverse();
        let turns = turns.split_off(turns.len() - (self.turns.len() - start));
        let skip = self.items.len().saturating_sub(MAX_SAVED_ITEMS);
        let waiting = self.waiting_lasts();
        let items: Vec<Value> = self.items[skip..]
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                let mut value = item_json(item);
                if let Some(at) = self.item_times.get(&(skip + ix)) {
                    value["at"] = (*at).into();
                }
                if let Some((start, Some(end))) = self.tool_spans.get(&(skip + ix)) {
                    value["span"] = serde_json::json!([start, end]);
                }
                if self.edited.contains(&(skip + ix)) {
                    value["ed"] = true.into();
                }
                // まだ bot に渡していない発言は、読み直したときに未送信にする
                if self.unread.contains(&(skip + ix)) || waiting.contains(&(skip + ix)) {
                    value["un"] = true.into();
                }
                if let Some(from) = self.asked.get(&(skip + ix)) {
                    value["from"] = from.as_ref().into();
                }
                if let Some(list) = self.reactions.get(&(skip + ix)).filter(|l| !l.is_empty()) {
                    value["r"] = list
                        .iter()
                        .map(|r| serde_json::json!({"e": r.emoji.as_ref(), "bot": r.by_bot}))
                        .collect();
                }
                value
            })
            .collect();
        serde_json::json!({
            "id": self.conversation, "bot": self.bot, "items": items, "turns": turns,
        })
        .to_string()
    }

    fn load_chat(&mut self, chat: &Value) {
        let text = |v: &Value| v["t"].as_str().unwrap_or_default().to_owned();
        let shelf = Shelf::new(self.config.files.clone());
        for v in chat["items"].as_array().into_iter().flatten() {
            if let Some(at) = v["at"].as_i64() {
                self.item_times.insert(self.items.len(), at);
            }
            if let (Some(start), Some(end)) = (v["span"][0].as_i64(), v["span"][1].as_i64()) {
                self.tool_spans.insert(self.items.len(), (start, Some(end)));
            }
            let reactions: Vec<Reaction> = v["r"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| {
                    Some(Reaction {
                        emoji: r["e"].as_str()?.to_owned().into(),
                        by_bot: r["bot"].as_bool().unwrap_or(false),
                    })
                })
                .collect();
            if !reactions.is_empty() {
                self.reactions.insert(self.items.len(), reactions);
            }
            if v["ed"].as_bool() == Some(true) {
                self.edited.insert(self.items.len());
            }
            if v["un"].as_bool() == Some(true) {
                self.unread.insert(self.items.len());
            }
            if let Some(from) = v["from"].as_str() {
                self.asked.insert(self.items.len(), from.to_owned().into());
            }
            self.items.push(item_from(v));
        }
        for v in chat["turns"].as_array().into_iter().flatten() {
            self.turns.push(match v["k"].as_str() {
                Some("user") => Turn::User(text(v)),
                Some("files") => Turn::Files(
                    v["files"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|f| shelf.load(f))
                        .collect(),
                ),
                Some("assistant") => Turn::Assistant {
                    text: text(v),
                    calls: v["calls"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|c| ToolCall {
                            id: c["id"].as_str().unwrap_or_default().to_owned(),
                            name: c["name"].as_str().unwrap_or_default().to_owned(),
                            args: c["args"].clone(),
                        })
                        .collect(),
                    raw: None,
                },
                _ => Turn::Tool {
                    id: v["id"].as_str().unwrap_or_default().to_owned(),
                    name: v["name"].as_str().unwrap_or_default().to_owned(),
                    output: text(v),
                    is_error: v["e"].as_bool().unwrap_or(false),
                },
            });
        }
        if let Some(id) = chat["id"].as_str().filter(|id| !id.is_empty()) {
            self.conversation = id.to_owned();
        }
        if let Some(bot) = chat["bot"].as_str().filter(|b| !b.is_empty()) {
            self.bot = Some(bot.to_owned());
        }
    }

    // ---- リアクション ----

    /// ユーザーが `ix` の発言か返事に `emoji` を付ける。もう付けていれば外す。
    pub fn toggle_reaction(&mut self, ix: usize, emoji: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::ToggleReaction {
            ix,
            emoji: emoji.to_owned(),
        }) {
            return;
        }
        if !crate::reactions::is_reaction(emoji) {
            self.error = Some(format!("{emoji} はリアクションの一覧にありません").into());
            cx.notify();
            return;
        }
        let Some(item) = self.items.get(ix) else {
            return;
        };
        let reply = match item {
            Item::Assistant(text) => Some(text.to_string()),
            Item::User(_) => None,
            _ => return,
        };
        let list = self.reactions.entry(ix).or_default();
        if let Some(at) = list.iter().position(|r| !r.by_bot && r.emoji == emoji) {
            list.remove(at);
            if list.is_empty() {
                self.reactions.remove(&ix);
            }
            self.reaction_notes
                .retain(|(n, note)| !(*n == ix && note.contains(emoji)));
        } else {
            if list.iter().filter(|r| !r.by_bot).count() >= MAX_REACTIONS {
                self.error = Some(
                    format!("1 つの発言に付けられるリアクションは {MAX_REACTIONS} 個までです")
                        .into(),
                );
                cx.notify();
                return;
            }
            list.push(Reaction {
                emoji: emoji.to_owned().into(),
                by_bot: false,
            });
            // bot の返事に付けたら、次のメッセージで bot に知らせる
            if let Some(reply) = reply {
                self.reaction_notes.push((
                    ix,
                    format!(
                        "ユーザーが、あなたの返事「{}」に {emoji} のリアクションを付けました。",
                        clip_chars(reply.lines().next().unwrap_or_default(), 30)
                    ),
                ));
            }
        }
        if !self.reaction_notes.is_empty() {
            self.reaction_wait = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(REACTION_DELAY).await;
                // もう閉じたチャットなら、知らせる相手がいない
                let _ = this.update(cx, |this, cx| this.answer_reactions(cx));
            }));
        }
        self.save_chat(cx);
        cx.notify();
    }

    /// ユーザーが返事に付けたリアクションを bot に知らせ、返事が要るときだけ答えてもらう。
    /// 考え中なら、知らせは次のメッセージに添える。
    fn answer_reactions(&mut self, cx: &mut Context<Self>) {
        self.reaction_wait = None;
        if self.reaction_notes.is_empty()
            || self.busy
            || (self.worker && !self.guest)
            || !self.db.read(cx).unlocked
        {
            return;
        }
        let place = if self.place.is_empty() {
            "ユーザーは、チャットを見ています。".to_owned()
        } else {
            self.place.clone()
        };
        self.busy = true;
        self.busy_since = Some(malakt_core::now_ms());
        self.error = None;
        let conv = self.conversation.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            let text = REACTION_TURN.to_owned();
            let result = Self::run(&this, text, String::new(), Vec::new(), place, cx).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    this.items.push(Item::Error(error.into()));
                }
                this.finish();
                cx.notify();
            });
        }));
        cx.notify();
    }

    // ---- 発言の編集 ----

    /// ユーザーが、送ったあとの発言 `ix` を `text` に書き直す。bot は書き直した発言を読み直して
    /// 答え直す。考え中なら、ツールの実行の合間に差し込む（差し込めなければ、答え終わってから送る）。
    /// 中身が変わったときだけ `true`。
    pub fn edit_message(&mut self, ix: usize, text: &str, cx: &mut Context<Self>) -> bool {
        let text = text.trim();
        let Some(Item::User(old)) = self.items.get(ix) else {
            return false;
        };
        if text.is_empty() || old.as_ref() == text || !self.db.read(cx).unlocked {
            return false;
        }
        if self.is_mirror() {
            if matches!(self.waiting_at(ix, cx), Some(Waiting::Parallel { .. })) {
                return false;
            }
            return self.ask_owner(cx, || Cmd::EditMessage {
                ix,
                text: text.to_owned(),
            });
        }
        let old = old.to_string();
        // bot にまだ渡していない発言は、渡すときに書き直したほうを送る。並列の会話に回した発言は、
        // もうその会話が読んでいるので書き直せない
        let waiting = self.waiting_at(ix, cx);
        if matches!(waiting, Some(Waiting::Parallel { .. })) {
            return false;
        }
        self.items[ix] = Item::User(text.to_owned().into());
        self.edited.insert(ix);
        if let Some(waiting) = waiting {
            if let Waiting::Queued(at) = waiting {
                self.queued[at].text = text.to_owned();
            }
            if !self.auto {
                self.save_chat(cx);
            }
            cx.notify();
            return true;
        }
        // 送る前にもう一度書き直したら、bot が最後に読んだ文と比べ直す
        let read = match self.edits.iter().position(|e| e.ix == ix) {
            Some(at) => self.edits.remove(at).old,
            None => old,
        };
        if read != text {
            self.edits.push(Edit {
                ix,
                old: read,
                new: text.to_owned(),
            });
            self.agent_wait.poke();
        }
        self.error = None;
        // 自動の実行の間は、会話の中身は始まる前のまま保存してある。終わってから保存する
        if !self.auto {
            self.save_chat(cx);
        }
        self.answer_edits(cx);
        cx.notify();
        true
    }

    /// 書き直した発言を bot に送って、答え直してもらう。考え中なら送らない。
    fn answer_edits(&mut self, cx: &mut Context<Self>) -> bool {
        if self.busy || self.edits.is_empty() || !self.db.read(cx).unlocked {
            return false;
        }
        let edit = self.edits.remove(0);
        let place = if self.place.is_empty() {
            "ユーザーは、チャットを見ています。".to_owned()
        } else {
            self.place.clone()
        };
        self.busy = true;
        self.busy_since = Some(malakt_core::now_ms());
        self.error = None;
        let conv = self.conversation.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            let note = edit.note();
            let result = Self::run(&this, edit.new, note, Vec::new(), place, cx).await;
            // 会話がもうなければ、結果を出す先がない
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    this.items.push(Item::Error(error.into()));
                }
                this.finish();
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    /// bot が、ユーザーの最後の発言にリアクションを付ける（`react_to_message`）。
    pub(crate) fn bot_react(
        &mut self,
        emoji: &str,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let emoji = emoji.trim();
        if !crate::reactions::is_reaction(emoji) {
            return Err(format!(
                "{emoji} はリアクションの一覧にありません。使えるのは次の絵文字です: {}",
                crate::reactions::all().join(" ")
            ));
        }
        let ix = self
            .last_read_user(cx)
            .ok_or("リアクションを付けるユーザーの発言がありません")?;
        let list = self.reactions.entry(ix).or_default();
        if !list.iter().any(|r| r.by_bot && r.emoji == emoji) {
            if list.iter().filter(|r| r.by_bot).count() >= MAX_REACTIONS {
                return Err(format!(
                    "1 つの発言に付けられるリアクションは {MAX_REACTIONS} 個までです"
                ));
            }
            list.push(Reaction {
                emoji: emoji.to_owned().into(),
                by_bot: true,
            });
        }
        cx.notify();
        Ok(serde_json::json!({"reacted": emoji}).to_string())
    }

    /// bot が、ユーザーに選んでもらう選択肢を出す（`ask_choice`）。
    pub(crate) fn offer_choices(
        &mut self,
        options: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let options: Vec<String> = options
            .into_iter()
            .map(|o| o.trim().to_owned())
            .filter(|o| !o.is_empty())
            .collect();
        if !(2..=MAX_CHOICES).contains(&options.len()) {
            return Err(format!("選択肢は 2〜{MAX_CHOICES} 個にしてください"));
        }
        if let Some(long) = options
            .iter()
            .find(|o| o.chars().count() > MAX_CHOICE_CHARS)
        {
            return Err(format!(
                "選択肢は 1 つ {MAX_CHOICE_CHARS} 文字までにしてください: {long}"
            ));
        }
        // 返事の本文のすぐ後ろでなければ、選択肢は足せない
        if !choices_follow_reply(&self.items, self.items.len()) {
            return Err(CHOICE_NOT_AFTER_REPLY.into());
        }
        self.items.push(Item::Choices(
            options.iter().map(|o| o.clone().into()).collect(),
        ));
        cx.notify();
        Ok(serde_json::json!({"shown": options, "next": "ユーザーが選ぶのを待ってください。ほかのツールは使わず、返事を終えてください。"}).to_string())
    }

    /// 押せる選択肢。会話の最後の選択肢で、そのあとにユーザーが何も送っていないときだけ。
    pub fn open_choices(&self) -> Option<usize> {
        // 残りの並列の作業を待っているだけなら、bot は答え終わっているので押せる
        let waiting = if self.is_mirror() {
            self.copied.agent_waiting
        } else {
            self.agent_wait.waiting
        };
        if self.busy && !waiting {
            return None;
        }
        let items = self.shown_items();
        let ix = items.iter().rposition(|i| matches!(i, Item::Choices(_)))?;
        if !choices_follow_reply(items, ix) {
            return None;
        }
        let answered = items[ix..]
            .iter()
            .any(|i| matches!(i, Item::User(_) | Item::Refs(_) | Item::Files(_)));
        (!answered).then_some(ix)
    }

    // ---- AI bot ----

    /// 今の会話の AI bot。bot を選んでいない会話は、メインの bot。
    pub fn current_bot(&self, cx: &App) -> Result<AiBot, String> {
        self.db
            .read(cx)
            .store
            .ai_bot_or_main(self.bot.as_deref())
            .map_err(|e| format!("AI bot を読めませんでした: {e}"))
    }

    /// この会話をする bot。アプリが始めた実行（タスクの整理、コメントからの更新、定期チェック、
    /// 定期実行）は bot を決めていない仕事なので、メインの bot がする。ほかは、その会話の bot。
    fn speaking_bot(&self, cx: &App) -> Result<AiBot, String> {
        if self.auto {
            self.main_bot(cx)
        } else {
            self.current_bot(cx)
        }
    }

    /// この会話で `via`（AI など）がしたことを、この会話の bot のものにする。bot を読めなければ
    /// `via` のまま（bot の名前を付けられないだけで、変更そのものは止めない）。
    fn bot_actor(&self, via: malakt_core::Actor, cx: &App) -> malakt_core::Actor {
        match self.speaking_bot(cx) {
            Ok(bot) => via.by_bot(&bot.id, &bot.name),
            Err(_) => via,
        }
    }

    /// この会話から起こすコマンドやエージェントの CLI に渡す、この会話の bot の環境変数。
    /// そこから MCP やコマンドでこのアプリを変えたことが、この bot のものになる。
    fn bot_env(&self, cx: &App) -> Option<(String, String)> {
        let bot = self.speaking_bot(cx).ok()?;
        Some((crate::mcp::ENV_BOT.to_owned(), bot.id))
    }

    /// エージェントの CLI に頼む文の最後に添える、この会話の bot のインストラクションと、
    /// この会話で使うルール（[`malakt_ai::agent::brief`]）。
    fn agent_brief(&self, cx: &App) -> Result<String, String> {
        let bot = self.speaking_bot(cx)?;
        let (global, workspace) = self.rules(cx)?;
        let rules: Vec<&str> = [global.as_str(), workspace.as_str()]
            .into_iter()
            .filter(|r| !r.trim().is_empty())
            .collect();
        Ok(malakt_ai::agent::brief(
            &bot.name,
            &bot.instructions,
            &rules.join("\n\n"),
        ))
    }

    /// メインの bot。bot を決めていない仕事（アプリが始めた実行）をする。
    pub fn main_bot(&self, cx: &App) -> Result<AiBot, String> {
        self.db
            .read(cx)
            .store
            .main_ai_bot()
            .map_err(|e| format!("メインの bot を読めませんでした: {e}"))
    }

    /// 話す AI bot を変える。今の会話が空ならそのまま、話していたら、その bot のいちばん新しい会話を
    /// 開く（なければ新しい会話にする）。今の会話は一覧に残る。
    pub fn set_bot(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetBot { id: id.to_owned() }) {
            return;
        }
        let (main, exists) = {
            let store = &self.db.read(cx).store;
            let main = store.main_ai_bot().map(|b| b.id).ok();
            (main, store.ai_bot(id).is_ok())
        };
        if !exists {
            self.error = Some(format!("AI bot {id} がありません").into());
            cx.notify();
            return;
        }
        let now = self.current_bot(cx).map(|b| b.id).ok();
        if now.as_deref() == Some(id) {
            return;
        }
        if !self.save_setting(BOT_SETTING, id, cx) {
            return;
        }
        if !self.items.is_empty() || self.busy {
            // bot を選んでいない会話は、メインの bot の会話
            let of_bot = |c: &ChatInfo| c.bot.as_deref().or(main.as_deref()) == Some(id);
            // ペインで開いている会話は、そのペインで続ける。ここでは、ほかの会話を開く
            let free = self
                .chats
                .iter()
                .find(|c| of_bot(c) && !self.chat_in_pane(&c.id, cx))
                .map(|c| c.id.clone());
            match free {
                Some(chat) => self.open_chat(&chat, cx),
                None => self.clear(cx),
            }
        }
        self.bot = Some(id.to_owned());
        self.follow_bot(cx);
        self.save_index(cx);
        cx.notify();
    }

    // ---- bot とルーティンごとの AI ----

    /// 今選んでいるサービス・モデル・考える深さ。
    pub fn choice(&self) -> Choice {
        Choice {
            provider: self.provider.as_str().to_owned(),
            model: self.model().to_owned(),
            effort: self.effort,
        }
    }

    /// 設定の名前からサービスを探す。消したサービスなら `None`。
    pub fn provider_named(&self, name: &str) -> Option<Provider> {
        self.providers().into_iter().find(|p| p.as_str() == name)
    }

    /// bot `id` が使う AI。選んだサービスがもうなければ、最後に選んだものに戻る。
    pub fn bot_choice(&self, id: &str) -> Choice {
        self.bot_ai
            .get(id)
            .filter(|c| self.provider_named(&c.provider).is_some())
            .cloned()
            .unwrap_or_else(|| self.last.clone())
    }

    /// ルーティン `id` に選んだ AI。選んでいなければ `None`（その bot の AI で動く）。
    pub fn routine_choice(&self, id: &str) -> Option<Choice> {
        self.routine_ai
            .get(id)
            .filter(|c| self.provider_named(&c.provider).is_some())
            .cloned()
    }

    /// サービス `provider` とモデルの組。モデルを決めなければ、そのサービスで最後に選んだモデル。
    /// 考える深さは、そのモデルで最後に選んだもの。
    pub fn choice_of(&self, provider: Provider, model: Option<&str>) -> Choice {
        let model = match model {
            Some(model) => model.to_owned(),
            None => self
                .models
                .get(&provider)
                .cloned()
                .unwrap_or_else(|| provider.default_model().to_owned()),
        };
        let effort = if provider.supports_effort() {
            self.efforts
                .get(&effort_key(provider, &model))
                .copied()
                .unwrap_or(Effort::Default)
        } else {
            Effort::Default
        };
        Choice {
            provider: provider.as_str().to_owned(),
            model,
            effort,
        }
    }

    /// サービスに合わない考える深さを「標準」にする。
    fn fit(&self, mut choice: Choice) -> Option<Choice> {
        let provider = self.provider_named(&choice.provider)?;
        choice.model = choice.model.trim().to_owned();
        if choice.model.is_empty() {
            choice.model = self
                .models
                .get(&provider)
                .cloned()
                .unwrap_or_else(|| provider.default_model().to_owned());
        }
        if !provider.supports_effort() {
            choice.effort = Effort::Default;
        }
        Some(choice)
    }

    /// bot `id` が使う AI を決める。今話している bot なら、チャットの選択も変わる。
    pub fn set_bot_choice(&mut self, id: &str, choice: Choice, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetBotChoice {
            id: id.to_owned(),
            choice: choice.clone(),
        }) {
            return;
        }
        let Some(choice) = self.fit(choice.clone()) else {
            self.error = Some(format!("サービス {} がありません", choice.provider).into());
            cx.notify();
            return;
        };
        if self.bot_ai.get(id) == Some(&choice) {
            return;
        }
        let Some(mut all) = self.pinned(cx) else {
            cx.notify();
            return;
        };
        all.insert(id.to_owned(), choice.clone());
        if !self.save_setting(BOT_AI_SETTING, &choices_json(&all), cx) {
            return;
        }
        self.bot_ai = all;
        if self.current_bot(cx).is_ok_and(|b| b.id == id) {
            self.apply(&choice, cx);
        }
        cx.notify();
    }

    /// ルーティン `id` が使う AI を決める。`None` なら、その bot の AI で動く。
    pub fn set_routine_choice(&mut self, id: &str, choice: Option<Choice>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetRoutineChoice {
            id: id.to_owned(),
            choice: choice.clone(),
        }) {
            return;
        }
        let choice = match choice {
            Some(choice) => match self.fit(choice.clone()) {
                Some(choice) => Some(choice),
                None => {
                    self.error = Some(format!("サービス {} がありません", choice.provider).into());
                    cx.notify();
                    return;
                }
            },
            None => None,
        };
        if self.routine_ai.get(id) == choice.as_ref() {
            return;
        }
        let mut all = self.routine_ai.clone();
        match choice {
            Some(choice) => all.insert(id.to_owned(), choice),
            None => all.remove(id),
        };
        if !self.save_setting(ROUTINE_AI_SETTING, &choices_json(&all), cx) {
            return;
        }
        self.routine_ai = all;
        cx.notify();
    }

    /// 今話している bot の AI に切り替える。
    fn follow_bot(&mut self, cx: &mut Context<Self>) {
        if self.worker {
            return;
        }
        let Ok(bot) = self.current_bot(cx) else {
            return;
        };
        let choice = self.bot_choice(&bot.id);
        self.apply(&choice, cx);
    }

    /// サービス・モデル・考える深さを `choice` にする。保存はしない。
    fn apply(&mut self, choice: &Choice, cx: &mut Context<Self>) {
        let Some(provider) = self.provider_named(&choice.provider) else {
            return;
        };
        if self.choice() == *choice {
            return;
        }
        let moved = self.provider != provider;
        self.provider = provider;
        self.models.insert(provider, choice.model.clone());
        self.effort = if provider.supports_effort() {
            choice.effort
        } else {
            Effort::Default
        };
        if moved {
            self.listed.clear();
            self.refresh_key(cx);
        }
        cx.notify();
    }

    /// bot ごとの AI に、まだ AI を選んだことのない bot を、今の「最後に選んだ AI」で足したもの。
    /// どれかの bot の AI を変える前に呼ぶ（bot A で選んだものが、bot B に出ない）。
    fn pinned(&mut self, cx: &App) -> Option<HashMap<String, Choice>> {
        let bots = match self.db.read(cx).store.ai_bots() {
            Ok(bots) => bots,
            Err(e) => {
                self.error = Some(format!("AI bot を読めませんでした: {e}").into());
                return None;
            }
        };
        let mut all = self.bot_ai.clone();
        for bot in bots {
            all.entry(bot.id).or_insert_with(|| self.last.clone());
        }
        Some(all)
    }

    /// チャットや設定で選んだ AI を、今話している bot のものとして覚える。
    fn remember(&mut self, cx: &mut Context<Self>) {
        if self.worker {
            // ペインの会話で選んだものは、チャットが覚える
            self.picked = self.guest;
            return;
        }
        let Ok(bot) = self.current_bot(cx) else {
            return;
        };
        let Some(mut all) = self.pinned(cx) else {
            return;
        };
        let choice = self.choice();
        all.insert(bot.id, choice.clone());
        if all == self.bot_ai || self.save_setting(BOT_AI_SETTING, &choices_json(&all), cx) {
            self.bot_ai = all;
            self.last = choice;
        }
    }

    /// この実行で使うルール。グローバルのものは最初の指示に、ワークスペースのものはメッセージに添える。
    /// チャットでは今開いているワークスペース、自動の処理では扱うタスクのワークスペースのルールを使う。
    fn rules(&self, cx: &App) -> Result<(String, String), String> {
        let store = &self.db.read(cx).store;
        let fail = |e: malakt_core::Error| format!("AI のルールを読めませんでした: {e}");
        let mut workspaces: Vec<String> = Vec::new();
        if self.auto {
            for (id, _) in &self.auto_tasks {
                // 消えたタスクは扱わないので、そのワークスペースのルールも要らない
                if let Ok(task) = store.task(id) {
                    workspaces.extend(task.workspace_id);
                }
            }
        } else {
            workspaces.extend(self.workspace.clone());
        }
        let ids: Vec<&str> = workspaces.iter().map(String::as_str).collect();
        // ルーティンは時刻で始まるので、自動の処理のルールを使う
        let auto = self.auto || self.routine;
        Ok((
            tools::global_rules(store, auto).map_err(fail)?,
            tools::workspace_rules(store, &ids, auto).map_err(fail)?,
        ))
    }

    // ---- 新しいタスクを整える ----

    pub fn set_arrange(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetArrange { on }) {
            return;
        }
        if self.arrange == on || !self.save_setting("ai.arrange", if on { "1" } else { "0" }, cx) {
            return;
        }
        self.arrange = on;
        // オンにしたときは、今あるタスクをもう見たものにして、次に作られたものから始める
        self.known = None;
        self.fresh = None;
        self.arrange_notes.clear();
        self.tasks_changed(cx);
        cx.notify();
    }

    /// 整えられなかったタスクを、もう一度整える。
    pub fn retry_arrange(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::RetryArrange { id: id.to_owned() }) {
            return;
        }
        self.arrange_notes.remove(id);
        // まだ見ていないタスクに戻すと、次の確認で整える
        if let Some(known) = &mut self.known {
            known.remove(id);
        }
        self.fresh = None;
        self.tasks_changed(cx);
        cx.notify();
    }

    /// 追加したばかりのタスクを、ユーザーがタイトルを書き終えるまで整えずに待つ。
    pub fn hold(&mut self, id: String, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::Hold { id: id.clone() }) {
            return;
        }
        if !self.holding.contains(&id) {
            self.holding.push(id);
        }
    }

    /// タイトルを書き終えたタスクを、整える対象に戻す。
    pub fn release(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::Release { id: id.to_owned() }) {
            return;
        }
        let before = self.holding.len();
        self.holding.retain(|held| held != id);
        if before != self.holding.len() {
            self.tasks_changed(cx);
        }
    }

    /// まだ見ていないタスクと、新しくリンクが書かれたタスク。
    fn new_tasks(&self, all: Vec<(NewTask, bool)>) -> Vec<NewTask> {
        let Some(known) = &self.known else {
            return Vec::new();
        };
        all.into_iter()
            .filter(|(task, open)| *open && !self.holding.contains(&task.id) && unseen(known, task))
            .map(|(task, _)| task)
            .collect()
    }

    /// AI がツールで書き換えた分を、もう見たものにする。ユーザーが作ってまだ
    /// 整えていないタスクは、そのまま残す。
    fn absorb(&mut self, waiting: &[String], cx: &App) {
        let Some(known) = &mut self.known else {
            return;
        };
        let Ok(all) = task_links(&self.db.read(cx).store) else {
            return;
        };
        self.fresh = None;
        for (task, _) in all {
            // タイトルを書いている途中のタスクは、書き終わってから整える
            if !waiting.contains(&task.id) && !self.holding.contains(&task.id) {
                known.insert(task.id.clone(), task.links.iter().map(Fetch::url).collect());
            }
        }
    }

    /// `known` から見てまだ見ていないタスク（[`Session::new_tasks`] に渡す）。`known` も今のタスクに合わせる。
    /// 前に全部を見ていれば、そのあと変わったタスクだけを読む。何もすることがなければ `None`。
    fn unseen_tasks(&mut self, cx: &App) -> Option<Vec<(NewTask, bool)>> {
        let db = self.db.clone();
        let store = &db.read(cx).store;
        let changed = self
            .fresh
            .as_ref()
            .and_then(|(seen, _)| match store.task_changes(*seen) {
                Ok((version, malakt_core::Changes::Tasks(ids))) => Some((version, ids)),
                _ => None,
            });
        if let (Some((version, ids)), Some(known)) = (changed, self.known.as_mut()) {
            let (_, mut fresh) = self.fresh.take()?;
            if ids.is_empty() {
                self.fresh = Some((version, fresh.clone()));
                return Some(fresh);
            }
            fresh.retain(|(task, _)| !ids.contains(&task.id));
            for id in &ids {
                let task = match store.task(id) {
                    Ok(task) => std::sync::Arc::new(task),
                    // 消えたタスクの分は忘れるので、増え続けない
                    Err(malakt_core::Error::NotFound(_)) => {
                        known.remove(id);
                        continue;
                    }
                    // 次は全部を見直す
                    Err(_) => return None,
                };
                let links = find_sources(&link_text(&task));
                let entry = new_task(task, links);
                let urls = || entry.0.links.iter().map(Fetch::url).collect();
                if entry.0.synced {
                    // 同期で入ってきたタスクは、いつも見たものにする
                    known.insert(id.clone(), urls());
                } else if entry.0.copied {
                    // 繰り返しで作った回は、前の回のリンクを写しただけなので、もう見たものにする
                    known.entry(id.clone()).or_insert_with(urls);
                }
                if unseen(known, &entry.0) {
                    fresh.push(entry);
                }
            }
            // 一覧の並び（ワークスペース、位置、ID）
            fresh.sort_by(|(a, _), (b, _)| {
                (a.workspace_id.as_deref(), a.position, a.id.as_str()).cmp(&(
                    b.workspace_id.as_deref(),
                    b.position,
                    b.id.as_str(),
                ))
            });
            self.fresh = Some((version, fresh.clone()));
            return Some(fresh);
        }
        self.fresh = None;
        let all = match task_links(store) {
            Ok(all) => all,
            Err(_) => return None,
        };
        let version = store.tasks_version();
        let Some(known) = &mut self.known else {
            self.known = Some(
                all.into_iter()
                    .map(|(task, _)| (task.id.clone(), task.links.iter().map(Fetch::url).collect()))
                    .collect(),
            );
            self.fresh = Some((version, Vec::new()));
            return None;
        };
        // 消えたタスクの分は忘れるので、増え続けない
        {
            let alive: HashSet<&str> = all.iter().map(|(task, _)| task.id.as_str()).collect();
            known.retain(|id, _| alive.contains(id.as_str()));
        }
        // 繰り返しで作った回は、前の回のリンクを写しただけなので、もう見たものにする
        for (task, _) in all.iter().filter(|(task, _)| task.copied) {
            known
                .entry(task.id.clone())
                .or_insert_with(|| task.links.iter().map(Fetch::url).collect());
        }
        // 同期で入ってきたタスクは、いつも見たものにする
        for (task, _) in all.iter().filter(|(task, _)| task.synced) {
            known.insert(task.id.clone(), task.links.iter().map(Fetch::url).collect());
        }
        let fresh: Vec<(NewTask, bool)> = all
            .into_iter()
            .filter(|(task, _)| unseen(known, task))
            .collect();
        self.fresh = Some((version, fresh.clone()));
        Some(fresh)
    }

    /// 新しいタスクを見つけたら、AI に整えさせる。API キーがなければ通信しない。
    fn tasks_changed(&mut self, cx: &mut Context<Self>) {
        if !self.arrange {
            self.known = None;
            self.fresh = None;
            return;
        }
        if !self.db.read(cx).unlocked {
            return;
        }
        let all = match self.unseen_tasks(cx) {
            Some(all) => all,
            None => return,
        };
        let mut tasks = self.new_tasks(all);
        tasks.truncate(MAX_ARRANGE_TASKS);
        let before = self.arrange_notes.len();
        self.arrange_notes
            .retain(|id, _| !tasks.iter().any(|task| task.id == *id) || self.busy);
        if tasks.is_empty() {
            if before != self.arrange_notes.len() {
                cx.notify();
            }
            return;
        }
        // 整えるのはメインの bot なので、その bot の AI のキーを見る
        let (provider, key) = self.auto_key(cx);
        match &key {
            KeyState::Unknown => {
                // 調べ終わったら、もう一度ここに来る
                self.refresh_auto_key(cx);
            }
            KeyState::Missing | KeyState::Failed(_) => {
                let note: SharedString = match &key {
                    KeyState::Failed(e) => format!("API キーを読めませんでした: {e}").into(),
                    _ => format!(
                        "{} の API キーがないので、AI はリンクを読み込めません",
                        provider.label()
                    )
                    .into(),
                };
                let mut changed = before != self.arrange_notes.len();
                // リンクのないタスクには、何も出さない
                for task in tasks.iter().filter(|task| !task.links.is_empty()) {
                    changed |= self.arrange_notes.insert(task.id.clone(), note.clone())
                        != Some(note.clone());
                }
                if changed {
                    cx.notify();
                }
            }
            KeyState::Present { .. } => self.behind(cx, |this, cx| this.arrange_tasks(tasks, cx)),
        }
    }

    fn arrange_tasks(&mut self, tasks: Vec<NewTask>, cx: &mut Context<Self>) {
        self.begin_auto(
            RunKind::Arrange,
            tasks
                .iter()
                .map(|task| (task.id.clone(), task.title.clone().into()))
                .collect(),
        );
        self.arranging = tasks.iter().map(|task| task.id.clone()).collect();
        if let Some(known) = &mut self.known {
            for task in &tasks {
                known.insert(task.id.clone(), task.links.iter().map(Fetch::url).collect());
            }
            if let Some((_, fresh)) = &mut self.fresh {
                fresh.retain(|(task, _)| unseen(known, task));
            }
        }
        let ids = self.arranging.clone();
        let conv = self.conversation.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            let result = Self::arrange_run(&this, tasks, cx).await;
            // チャットがなくなっていれば、知らせる先もない
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(notes) => {
                        if !notes.is_empty() {
                            let all: Vec<&str> = notes.iter().map(|(_, n)| n.as_ref()).collect();
                            this.auto_error = Some(all.join("\n").into());
                        }
                        this.arrange_notes.extend(notes)
                    }
                    Err(error) => {
                        let note: SharedString =
                            format!("AI がタスクを整えられませんでした: {error}").into();
                        this.auto_error = Some(note.clone());
                        this.items.push(Item::Error(note.clone()));
                        for id in ids {
                            this.arrange_notes.insert(id, note.clone());
                        }
                    }
                }
                this.finish();
                this.arrange_retry = true;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// リンクの中身を読み、AI にタスクを整えさせる。返すのは、読めなかったリンクの知らせ。
    async fn arrange_run(
        this: &Live,
        tasks: Vec<NewTask>,
        cx: &mut AsyncApp,
    ) -> Result<Vec<(String, SharedString)>, String> {
        let (config, place) = this
            .read_with(cx, |s, _| (s.config.clone(), s.place.clone()))
            .map_err(gone)?;
        let titles: Vec<String> = tasks.iter().map(|t| format!("「{}」", t.title)).collect();
        this.update(cx, |s, cx| {
            s.items.push(Item::Notice(
                format!("新しいタスク {} を AI が整えます。", titles.join("、")).into(),
            ));
            cx.notify();
        })
        .map_err(gone)?;
        let mut notes = Vec::new();
        let mut message = String::from(
            "（アプリからの自動のメッセージです）\n\
             次のタスクが新しく作られたか、新しいリンクが書かれました。それぞれのタスクを update_task で整えてください。\n\
             - タイトルは、中身が一目で分かる短い言葉にする。URL が入っているタイトルは、リンク先の題を元に付け直す（「〜のレビュー」のようにユーザーが書いた目的は残す）。\n\
             - 説明には、リンクの URL と要点を書く。タスクの URL の欄にあるリンクは、説明に URL を書き写さず、要点だけを書く。ユーザーが書いた文は消さない。\n\
             - 中身から分かる範囲で、優先度や期限を入れる。期限の時刻が分かるときは、時刻も入れる。\n\
             - 直すところがなければ、何も変えない。\n\
             - タスクを新しく作らない。消さない。\n\
             - タイトルと説明には、タスクの中身だけを書く。読めなかったリンクや、確かめられなかったことについての注記を書かない。\n",
        );
        let mut any = false;
        for task in &tasks {
            let mut section = format!("\n## タスク（id: {}）\nタイトル: {}\n", task.id, task.title);
            if !task.urls.is_empty() {
                section.push_str(&format!("URL: {}\n", task.urls.join(" ")));
            }
            section.push_str(&format!(
                "説明: {}\n",
                if task.description.trim().is_empty() {
                    "（なし）"
                } else {
                    task.description.as_str()
                }
            ));
            let mut read = 0;
            for link in task.links.iter().take(MAX_ARRANGE_LINKS) {
                let url = link.url();
                match Self::fetch(this, &config, link, cx).await {
                    Ok(content) => {
                        read += 1;
                        section.push_str(&format!(
                            "### {url} の中身\n{}\n",
                            clip_tail(&content, MAX_WATCH_CHARS)
                        ));
                    }
                    Err(error) => {
                        let note: SharedString =
                            format!("{url} を読み込めませんでした: {error}").into();
                        this.update(cx, |s, cx| {
                            s.items.push(Item::Error(note.clone()));
                            cx.notify();
                        })
                        .map_err(gone)?;
                        notes.push((task.id.clone(), note));
                    }
                }
            }
            // リンクを 1 つも読めなかったタスクは、AI に渡さず元のまま残す
            if read > 0 || task.links.is_empty() {
                message.push_str(&section);
                any = true;
            }
        }
        if !any {
            return Ok(notes);
        }
        this.update(cx, |s, cx| {
            s.turns.push(Turn::User(message));
            cx.notify();
        })
        .map_err(gone)?;
        Self::converse(
            this,
            &config,
            &format!("新しいタスクの整理（アプリが自動で始めました）。{place}"),
            cx,
        )
        .await?;
        Ok(notes)
    }

    // ---- コメントからタスクを更新する ----

    pub fn set_track(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetTrack { on }) {
            return;
        }
        if self.track == on || !self.save_setting("ai.track", if on { "1" } else { "0" }, cx) {
            return;
        }
        self.track = on;
        // オンにしたときは、今あるコメントをもう見たものにして、次に書かれたものから始める
        self.comment_mark = None;
        self.track_waiting.clear();
        self.track_timer = None;
        self.track_notes.clear();
        self.comments_changed(cx);
        cx.notify();
    }

    /// `gh` や Slack CLI で読めなかったリンクを、アプリ内ブラウザで読むかを変える。
    pub fn set_browser_links(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetBrowserLinks { on }) {
            return;
        }
        if self.browser_links == on
            || !self.save_setting(BROWSER_LINKS_SETTING, if on { "1" } else { "0" }, cx)
        {
            return;
        }
        self.browser_links = on;
        cx.notify();
    }

    /// Slack のリンクを、Slack CLI を使わずにアプリ内ブラウザだけで読むかを変える。
    pub fn set_slack_browser(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetSlackBrowser { on }) {
            return;
        }
        if self.slack_browser == on
            || !self.save_setting(SLACK_BROWSER_SETTING, if on { "1" } else { "0" }, cx)
        {
            return;
        }
        self.slack_browser = on;
        cx.notify();
    }

    /// AI がコメントから変えて、今もその値のままの項目（「0% → 60%・進行中」など）。
    /// 元に戻せるものがなければ `None`。
    pub fn tracked_for(&self, task: &malakt_core::Task) -> Option<String> {
        let tracked = self.tracked.get(&task.id)?;
        tracked_label(&tracked.before, &tracked.after, Some(task))
    }

    /// AI が `update_task` で変えた直後に、変える前の値を控える。
    fn record_tracked(&mut self, before: malakt_core::Task, cx: &App) {
        let Ok(after) = self.db.read(cx).store.task(&before.id) else {
            return;
        };
        // 続けて更新したときは、最初の値まで戻せるようにする
        let before = match self.tracked.remove(&before.id) {
            Some(old) if old.after.updated_at == before.updated_at => old.before,
            _ => before,
        };
        if let Some(label) = tracked_label(&before, &after, None) {
            let label = label.into();
            self.tracked.insert(
                after.id.clone(),
                Tracked {
                    before,
                    after,
                    label,
                },
            );
        }
        // 覚えておく数には上限を付け、古い更新から忘れる
        while self.tracked.len() > MAX_TRACK_UNDO {
            let oldest = self
                .tracked
                .iter()
                .min_by_key(|(_, t)| t.after.updated_at)
                .map(|(id, _)| id.clone());
            match oldest {
                Some(id) => self.tracked.remove(&id),
                None => break,
            };
        }
    }

    /// 更新できなかったタスクを、もう一度コメントから更新する。
    pub fn retry_track(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::RetryTrack { id: id.to_owned() }) {
            return;
        }
        self.track_notes.remove(id);
        if !self.track_waiting.iter().any(|t| t == id) {
            self.track_waiting.push(id.to_owned());
        }
        self.track_timer = None;
        self.track_flush(cx);
        cx.notify();
    }

    /// AI がコメントから変えたところを、前の値に戻す。そのあとにユーザーが変えたところは残す。
    pub fn undo_track(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::UndoTrack { id: id.to_owned() }) {
            return;
        }
        let Some(tracked) = self.tracked.remove(id) else {
            return;
        };
        let (before, after) = (&tracked.before, &tracked.after);
        let result = self.db.update(cx, |db, cx| {
            let now = db.store.task(id)?;
            let mut draft = malakt_core::TaskDraft::from(&now);
            if now.status == after.status {
                draft.status = before.status;
            }
            if now.percent == after.percent {
                draft.percent = before.percent;
            }
            if now.due == after.due {
                draft.due = before.due.clone();
            }
            if now.start == after.start {
                draft.start = before.start.clone();
            }
            if now.priority == after.priority {
                draft.priority = before.priority;
            }
            let task = db.store.update_task(id, &draft);
            cx.notify();
            task
        });
        if let Err(e) = result {
            self.error = Some(format!("元に戻せませんでした: {e}").into());
            self.tracked.insert(id.to_owned(), tracked);
        }
        cx.notify();
    }

    /// 新しく書かれた・書き直されたコメントを見つけたら、少し待ってから AI にタスクを更新させる。
    fn comments_changed(&mut self, cx: &mut Context<Self>) {
        if !self.track {
            self.comment_mark = None;
            return;
        }
        let db = self.db.read(cx);
        if !db.unlocked {
            return;
        }
        let Some((mark, seen)) = &self.comment_mark else {
            // 今あるコメントは、もう見たものにする
            self.comment_mark = comment_mark(&db.store);
            return;
        };
        let Ok(mut changed) = db.store.comments_changed_since(*mark) else {
            return;
        };
        changed.retain(|(id, _, at)| at > mark || !seen.contains(id));
        let Some(latest) = changed.iter().map(|(_, _, at)| *at).max() else {
            return;
        };
        let mut seen = if latest == *mark {
            seen.clone()
        } else {
            Vec::new()
        };
        for (id, task, at) in changed {
            if at == latest {
                seen.push(id);
            }
            if !self.track_waiting.contains(&task) {
                self.track_waiting.push(task);
            }
        }
        self.comment_mark = Some((latest, seen));
        // 続けて書いている間は待ち、手が止まってから 1 回だけ送る
        self.track_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TRACK_DELAY).await;
            // チャットがなくなっていれば、更新する先もない
            let _ = this.update(cx, |this, cx| this.track_flush(cx));
        }));
    }

    /// 新しく書かれたコメントのうち、bot に向けたものを、その bot への指示として並列の会話で渡す。
    /// bot はタスクにコメントで答える。ロックしている間は書けないので見ない。
    fn comment_calls(&mut self, cx: &mut Context<Self>) {
        if self.worker {
            return;
        }
        let db = self.db.read(cx);
        if !db.unlocked {
            return;
        }
        // 取り込んだコメントには、この PC の時計より先の時刻のものもある。目印はいまより先へ進めず、
        // 目印より先のコメントは ID で覚えておく
        let now = malakt_core::now_ms();
        let Some((mark, seen)) = &self.call_mark else {
            // 今あるコメントと、前にあった取り込みは、もう見たものにする
            match db.store.latest_comment_written(now).and_then(|latest| {
                let seen = db.store.comments_written_since(latest)?;
                let import = db.store.comments_imported(&[])?;
                Ok(((latest, seen.into_iter().map(|c| c.id).collect()), import))
            }) {
                Ok((mark, import)) => {
                    self.call_mark = Some(mark);
                    self.import_seen = import.map(|(token, _)| token);
                }
                Err(e) => {
                    self.error =
                        Some(format!("bot に向けたコメントを探せませんでした: {e}").into());
                }
            }
            return;
        };
        let (mark, seen) = (*mark, seen.clone());
        let written = match db.store.comments_written_since(mark) {
            Ok(written) => written,
            Err(e) => {
                self.error = Some(format!("bot に向けたコメントを探せませんでした: {e}").into());
                return;
            }
        };
        if written.iter().all(|c| seen.contains(&c.id)) {
            return;
        }
        let latest = written
            .iter()
            .map(|c| c.created_at)
            .filter(|&at| at <= now)
            .max()
            .unwrap_or(mark)
            .max(mark);
        let (new, old): (Vec<_>, Vec<_>) = written.into_iter().partition(|c| !seen.contains(&c.id));
        let seen = old
            .iter()
            .chain(&new)
            .filter(|c| c.created_at >= latest)
            .map(|c| c.id.clone())
            .collect();
        self.call_mark = Some((latest, seen));
        let mine: Vec<&malakt_core::Comment> = new
            .iter()
            .filter(|c| c.actor == malakt_core::Actor::Me)
            .collect();
        if mine.is_empty() {
            return;
        }
        // 取り込んだコメントは、時刻も書き手もそのままなので、行番号で見分ける
        let ids: Vec<String> = mine.iter().map(|c| c.id.clone()).collect();
        let imported = match db.store.comments_imported(&ids) {
            Ok(Some((token, imported))) if self.import_seen.as_ref() != Some(&token) => {
                self.import_seen = Some(token);
                imported
            }
            Ok(_) => Vec::new(),
            Err(e) => {
                self.error = Some(format!("bot に向けたコメントを探せませんでした: {e}").into());
                return;
            }
        };
        for comment in mine.into_iter().filter(|c| !imported.contains(&c.id)) {
            self.call_bots(comment, cx);
        }
    }

    /// `comment` を、向けた bot に渡す。渡せなかったら、通知とこの画面のエラーに出す。
    fn call_bots(&mut self, comment: &malakt_core::Comment, cx: &mut Context<Self>) {
        let read = {
            let store = &self.db.read(cx).store;
            store.ai_bots().and_then(|bots| {
                let comments = store.comments(&comment.task_id)?;
                let task = store.task(&comment.task_id)?;
                let people = store.people()?;
                Ok((bots, comments, task, people))
            })
        };
        let (bots, comments, task, people) = match read {
            Ok(read) => read,
            Err(e) => {
                self.call_failed(comment, &e.to_string(), cx);
                return;
            }
        };
        for call in malakt_core::botcall::calls(comment, &comments, &bots, &people) {
            let Some(bot) = bots.iter().find(|b| b.id == call.bot) else {
                continue;
            };
            let named = call.reach == malakt_core::botcall::Reach::Named;
            let queued = Queued {
                seq: 0,
                text: comment_prompt(&task.id, call.thread.as_deref(), named),
                place: format!(
                    "タスク「{}」のコメント（アプリが渡しました。ユーザーはチャットを見ていないことがあります）",
                    task.title
                ),
                attached: vec![(task.id.clone(), task.title.clone().into())],
                attached_workspaces: Vec::new(),
                attached_comments: vec![(
                    comment.id.clone(),
                    malakt_core::commentlink::label(&comment.body).into(),
                )],
                files: Vec::new(),
                shown: None,
            };
            let after = After::Comment(CommentCall {
                bot: bot.name.clone(),
                task: task.id.clone(),
                title: task.title.clone(),
                comment: comment.id.clone(),
                named,
                workspace: task.workspace_id.clone(),
            });
            if !self.start_parallel_as(
                queued,
                Some(bot.id.clone()),
                Some(&bot.name),
                Some(after),
                None,
                cx,
            ) {
                let why = self.error.take().map(|e| e.to_string()).unwrap_or_default();
                self.call_failed(comment, &format!("{}: {why}", bot.name), cx);
            }
        }
        cx.notify();
    }

    /// bot に渡せなかったコメントを、通知とこの画面のエラーに出す。
    fn call_failed(&mut self, comment: &malakt_core::Comment, why: &str, cx: &mut Context<Self>) {
        let text = format!(
            "コメント「{}」を bot に渡せませんでした",
            malakt_core::commentlink::label(&comment.body)
        );
        let dedupe = format!("comment:{}", malakt_core::new_id());
        let result = self.db.update(cx, |db, cx| {
            let made = db.store.add_bot_check_in_notice(&text, why, "", &dedupe);
            cx.notify();
            made
        });
        self.error = Some(match result {
            Ok(_) => format!("{text}: {why}").into(),
            Err(e) => format!("{text}: {why}（通知にも出せませんでした: {e}）").into(),
        });
        cx.notify();
    }

    /// タスク `task` のコメントに答えている bot の名前。
    pub fn answering(&self, task: &str) -> Vec<&str> {
        self.parallel
            .iter()
            .filter(|p| !p.done)
            .filter_map(|p| match &p.after {
                Some(After::Comment(call)) if call.task == task => Some(call.bot.as_str()),
                _ => None,
            })
            .collect()
    }

    /// 待っているタスクを AI に渡す。API キーがなければ通信しない。
    fn track_flush(&mut self, cx: &mut Context<Self>) {
        if self.track_waiting.is_empty() {
            return;
        }
        // コメントから更新するのはメインの bot なので、その bot の AI のキーを見る
        let (_, key) = self.auto_key(cx);
        match &key {
            // 調べ終わったら、もう一度ここに来る
            KeyState::Unknown => self.refresh_auto_key(cx),
            KeyState::Missing | KeyState::Failed(_) => self.track_waiting.clear(),
            KeyState::Present { .. } => {
                // 今コメントから更新しているタスクは、その実行が終わってから見る（同じタスクを 2 つの実行で書き換えない）
                let (held, ready): (Vec<String>, Vec<String>) =
                    std::mem::take(&mut self.track_waiting)
                        .into_iter()
                        .partition(|id| self.is_tracking(id));
                self.track_waiting = ready;
                let take = self.track_waiting.len().min(MAX_TRACK_TASKS);
                let ids: Vec<String> = self.track_waiting.drain(..take).collect();
                self.track_waiting.extend(held);
                self.track_retry = !self.track_waiting.is_empty();
                if ids.is_empty() {
                    return;
                }
                self.behind(cx, |this, cx| this.track_tasks(ids, cx));
            }
        }
    }

    fn track_tasks(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        // 未完了のタスクだけを見る。消えたタスクは飛ばす
        let tasks: Vec<(malakt_core::Task, Vec<malakt_core::Comment>)> = {
            let store = &self.db.read(cx).store;
            ids.iter()
                .filter_map(|id| {
                    let task = store.task(id).ok().filter(|t| t.status.is_open())?;
                    let comments = store.comments(id).ok().filter(|c| !c.is_empty())?;
                    Some((task, comments))
                })
                .collect()
        };
        if tasks.is_empty() {
            return;
        }
        self.begin_auto(
            RunKind::Track,
            tasks
                .iter()
                .map(|(task, _)| (task.id.clone(), task.title.clone().into()))
                .collect(),
        );
        self.tracking = tasks.iter().map(|(task, _)| task.id.clone()).collect();
        for id in &self.tracking {
            self.track_notes.remove(id);
        }
        let ids = self.tracking.clone();
        let conv = self.conversation.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            let result = Self::track_run(&this, tasks, cx).await;
            // チャットがなくなっていれば、知らせる先もない
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    let note: SharedString =
                        format!("AI がコメントからタスクを更新できませんでした: {error}").into();
                    this.auto_error = Some(note.clone());
                    this.items.push(Item::Error(note.clone()));
                    for id in ids {
                        this.track_notes.insert(id, note.clone());
                    }
                }
                this.finish();
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// コメントを AI に渡し、進捗などを更新させる。
    async fn track_run(
        this: &Live,
        tasks: Vec<(malakt_core::Task, Vec<malakt_core::Comment>)>,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let (config, place) = this
            .read_with(cx, |s, _| (s.config.clone(), s.place.clone()))
            .map_err(gone)?;
        let titles: Vec<String> = tasks
            .iter()
            .map(|(t, _)| format!("「{}」", t.title))
            .collect();
        let mut message = String::from(
            "（アプリからの自動のメッセージです）\n\
             次のタスクにコメントが書かれました。コメントから読み取れることを、それぞれのタスクに update_task で反映してください。\n\
             - percent（進捗率、0〜100）を、説明とコメントの流れから見積もる。作業の何割が終わったかが分かるときだけ変える。\n\
             - 着手したと読み取れれば status を in_process に、終わったと読み取れれば completed に、やめたと読み取れれば cancelled にする。\n\
             - 期限や開始日、優先度が変わったと読み取れれば、due、start、priority を変える。\n\
             - 読み取れることがなければ、何も変えない。推測で変えない。\n\
             - タイトルと説明は変えない。コメントを書かない。タスクを作らない。消さない。\n\
             - ユーザーに聞き返さない。\n",
        );
        for (task, comments) in &tasks {
            message.push_str(&format!(
                "\n## タスク（id: {}）\nタイトル: {}\n状態: {}\n進捗: {}%\n期限: {}\n説明: {}\n### コメント（古い順）\n",
                task.id,
                task.title,
                task.status.as_str(),
                task.percent,
                task.due.as_deref().unwrap_or("（なし）"),
                if task.description.trim().is_empty() {
                    "（なし）".to_owned()
                } else {
                    clip_tail(&task.description, MAX_TRACK_CHARS)
                }
            ));
            let mut ordered: Vec<&malakt_core::Comment> = comments.iter().collect();
            ordered.sort_by_key(|c| c.created_at);
            let skip = ordered.len().saturating_sub(MAX_TRACK_COMMENTS);
            let mut text = String::new();
            for comment in &ordered[skip..] {
                text.push_str(&format!(
                    "- {}: {}\n",
                    malakt_core::view::format_datetime(comment.updated_at),
                    comment.body
                ));
            }
            message.push_str(&clip_tail(&text, MAX_TRACK_CHARS));
        }
        this.update(cx, |s, cx| {
            s.items.push(Item::Notice(
                format!(
                    "{} のコメントから、AI がタスクを更新します。",
                    titles.join("、")
                )
                .into(),
            ));
            s.turns.push(Turn::User(message));
            cx.notify();
        })
        .map_err(gone)?;
        Self::converse(
            this,
            &config,
            &format!("コメントからの更新（アプリが自動で始めました）。{place}"),
            cx,
        )
        .await
    }

    // ---- ワークスペースのアイコンを選ぶ ----

    /// 名前を付けたばかりのワークスペースのアイコンを、AI に選ばせる。チャットには出さない。
    /// API キーがなければ通信せず、アイコンは最初のままにする。
    pub fn suggest_icon(&mut self, workspace: String, name: String, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SuggestIcon {
            workspace: workspace.clone(),
            name: name.clone(),
        }) {
            return;
        }
        // Cursor は CLI をシェルで動かすので、チャットの外からは使わない
        if !self.db.read(cx).unlocked || self.provider == Provider::Cursor {
            return;
        }
        let config = self.config.clone();
        cx.spawn(async move |this, cx| {
            let this = Live::front(this);
            let result = Self::icon_run(&this, &config, &workspace, &name, cx).await;
            // チャットがなくなっていれば、知らせる先もない
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    this.items.push(Item::Error(
                        format!("「{name}」のアイコンを AI が選べませんでした: {error}").into(),
                    ));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    async fn icon_run(
        this: &Live,
        config: &AiConfig,
        workspace: &str,
        name: &str,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let (provider, model) = this
            .read_with(cx, |s, _| (s.provider, s.model().to_owned()))
            .map_err(gone)?;
        let found = {
            let config = config.clone();
            cx.background_executor()
                .spawn(async move { keys::lookup(&*config.keys, provider, |n| (config.env)(n)) })
                .await?
        };
        let Some((key, _)) = found else {
            return Ok(());
        };
        let turns = [Turn::User(format!("ワークスペースの名前: {name}"))];
        let request = wire::Request {
            model: &model,
            effort: Effort::Default,
            system: ICON_PROMPT,
            turns: &turns,
            tools: &[],
            fallbacks: false,
            prefix_ttl: None,
            media: Media::All,
            plan: false,
        };
        let conversation = malakt_core::new_id();
        let (_, reply) = Self::request(
            this,
            config,
            provider,
            &key,
            &conversation,
            request,
            false,
            cx,
        )
        .await?;
        if let Some(notice) = reply.notice {
            return Err(notice);
        }
        let words: Vec<&str> = reply
            .text
            .split([',', '、', '\n'])
            .map(str::trim)
            .filter(|word| !word.is_empty())
            .collect();
        let Some(icon) = crate::icons::pick(&words) else {
            return Err(format!(
                "AI の答え「{}」に合うアイコンがありません",
                reply.text.trim()
            ));
        };
        this.update(cx, |s, cx| {
            s.db.update(cx, |db, cx| {
                // 待っている間に消えた、名前が変わった、ユーザーがアイコンを選んだ、のどれかなら変えない
                let Ok(current) = db.store.workspace(workspace) else {
                    return Ok(());
                };
                if current.name != name || current.icon.is_some() {
                    return Ok(());
                }
                db.store
                    .set_workspace_icon(workspace, Some(icon), current.color.as_deref())
                    .map_err(|e| e.to_string())?;
                cx.notify();
                Ok(())
            })
        })
        .map_err(gone)?
    }

    /// オート実行を切り替える。待っている確認があれば、オンにしたときに実行へ進める。
    pub fn set_auto_run(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetAutoRun { on }) {
            return;
        }
        if self.auto_run == on || !self.save_setting("ai.auto_run", if on { "1" } else { "0" }, cx)
        {
            return;
        }
        self.auto_run = on;
        if on && self.pending.is_some() {
            self.answer(Decision::Allow, cx);
        }
        cx.notify();
    }

    // ---- 繰り返しのタスクの、AI への指示 ----

    /// 繰り返しで作った回に AI への指示があれば、待たずに全部を同時に実行する。
    /// ロック中も動く。API キーがなければ通信せず、失敗として記録に残す（やり直せる）。
    fn repeat_jobs(&mut self, cx: &mut Context<Self>) {
        let waiting = match self.db.read(cx).store.repeat_ai_jobs() {
            Ok(jobs) => jobs.iter().any(|job| !job.failed),
            Err(e) => {
                let text: SharedString = format!("AI に頼むことを読めませんでした: {e}").into();
                if self.error.as_ref() != Some(&text) {
                    self.error = Some(text);
                    cx.notify();
                }
                return;
            }
        };
        if !waiting {
            return;
        }
        // AI への指示を実行するのはメインの bot なので、その bot の AI のキーを見る
        if self.auto_key(cx).1 == KeyState::Unknown {
            // 調べ終わったら、もう一度ここに来る
            self.refresh_auto_key(cx);
            return;
        }
        let job = match self.db.update(cx, |db, _| db.store.take_repeat_ai()) {
            Ok(Some(job)) => job,
            Ok(None) => return,
            Err(e) => {
                self.error = Some(format!("AI に頼むことを読めませんでした: {e}").into());
                cx.notify();
                return;
            }
        };
        self.behind(cx, |this, cx| this.repeat_job(job, cx));
    }

    fn repeat_job(&mut self, job: malakt_core::repeat::AiJob, cx: &mut Context<Self>) {
        self.begin_auto(
            RunKind::Repeat,
            vec![(job.task_id.clone(), job.title.clone().into())],
        );
        let (provider, key) = self.auto_key(cx);
        let missing = match &key {
            KeyState::Present { .. } => None,
            KeyState::Failed(e) => Some(format!("API キーを読めませんでした: {e}")),
            _ => Some(format!(
                "{} の API キーが設定されていないので、AI への指示を実行できませんでした",
                provider.label()
            )),
        };
        if let Some(error) = missing {
            self.repeat_failed(&job, error, cx);
            self.finish();
            cx.notify();
            return;
        }
        let conv = self.conversation.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            let result = Self::repeat_run(&this, &job, cx).await;
            // チャットがなくなっていれば、知らせる先もない
            let _ = this.update(cx, |this, cx| {
                match result {
                    Err(error) => this.repeat_failed(&job, error, cx),
                    Ok(()) => {
                        if let Err(e) = this
                            .db
                            .update(cx, |db, _| db.store.finish_repeat_ai(&job.task_id))
                        {
                            this.error = Some(
                                format!(
                                    "「{}」の実行済みの AI への指示を消せませんでした: {e}",
                                    job.title
                                )
                                .into(),
                            );
                        }
                    }
                }
                this.finish();
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// 実行できなかった指示を記録に残し、やり直せるように待ち行列に戻す。
    fn repeat_failed(
        &mut self,
        job: &malakt_core::repeat::AiJob,
        error: String,
        cx: &mut Context<Self>,
    ) {
        let note: SharedString = format!("「{}」の定期実行: {error}", job.title).into();
        self.auto_error = Some(note.clone());
        self.items.push(Item::Error(note));
        if let Err(e) = self.db.update(cx, |db, _| {
            db.store.fail_repeat_ai(&job.task_id, &job.prompt)
        }) {
            self.error =
                Some(format!("「{}」の AI への指示を残せませんでした: {e}", job.title).into());
        }
    }

    async fn repeat_run(
        this: &Live,
        job: &malakt_core::repeat::AiJob,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let config = this.read_with(cx, |s, _| s.config.clone()).map_err(gone)?;
        let message = format!(
            "（アプリの定期実行からの自動のメッセージです）\n\
             繰り返しのタスク「{title}」（id: {id}）の新しい回を、アプリが作りました。\
             次の指示を実行して、結果を add_comment でこのタスクにコメントしてください。\
             タスクの中身は get_task で、前の回は list_tasks で同じタイトルを探して読めます。\
             コマンドの実行（run_shell）とエージェントへの依頼（run_agent）は、確認なしで実行できます。\
             削除はできません。\n\n\
             指示: {prompt}\n",
            title = job.title,
            id = job.task_id,
            prompt = job.prompt,
        );
        this.update(cx, |s, cx| {
            s.items.push(Item::Notice(
                format!(
                    "繰り返しのタスク「{}」の回を作りました。AI が指示を実行します。",
                    job.title
                )
                .into(),
            ));
            s.turns.push(Turn::User(message));
            cx.notify();
        })
        .map_err(gone)?;
        Self::converse(
            this,
            &config,
            "定期実行（ユーザーは画面を見ていないことがあります）",
            cx,
        )
        .await
    }

    // ---- 定期チェック（GitHub とほかの Git ホスティングの issue・プルリクエスト） ----

    /// 定期チェックの設定を保存し、間隔を数え直す。
    pub fn set_watch(&mut self, watch: Watch, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetWatch {
            watch: watch.clone(),
        }) {
            return;
        }
        if !WATCH_MINUTES.contains(&watch.minutes) || watch.instruction.trim().is_empty() {
            self.error = Some("定期チェックの間隔と指示を入れてください".into());
            cx.notify();
            return;
        }
        if watch == self.watch {
            return;
        }
        let saved = self.save_setting(
            "ai.watch.enabled",
            if watch.enabled { "1" } else { "0" },
            cx,
        ) && self.save_setting("ai.watch.minutes", &watch.minutes.to_string(), cx)
            && self.save_setting("ai.watch.instruction", watch.instruction.trim(), cx);
        if !saved {
            return;
        }
        self.watch = Watch {
            instruction: watch.instruction.trim().to_owned(),
            ..watch
        };
        self.restart_watch(cx);
        cx.notify();
    }

    /// bot の毎日の声かけの時刻を、1 分ごとに見る（起動したときにも見る）。
    fn start_check_ins(&mut self, cx: &mut Context<Self>) {
        self.check_in_timer = Some(cx.spawn(async move |this, cx| loop {
            let alive = this.update(cx, |s, cx| {
                let now = chrono::DateTime::from_timestamp(s.watch_now(cx), 0)
                    .map(|t| t.with_timezone(&chrono::Local));
                if let Some(now) = now {
                    let (day, time) = (now.format("%Y-%m-%d"), now.format("%H:%M"));
                    s.check_in_at(&day.to_string(), &time.to_string(), cx);
                    s.run_routines(&format!("{day} {time}"), cx);
                }
            });
            if alive.is_err() {
                break;
            }
            cx.background_executor().timer(WATCH_TICK).await;
        }));
    }

    /// `day` の `time`（HH:MM）になった bot の声かけを、並列の会話で始める。始めた数を返す。
    /// 1 日に 1 回。時刻を過ぎてから起動した日も、その日のうちに 1 回声をかける。
    /// 声かけの時刻を初めて決めた日は、時刻を過ぎていれば次の日から。
    pub fn check_in_at(&mut self, day: &str, time: &str, cx: &mut Context<Self>) -> usize {
        if self.worker {
            return 0;
        }
        let bots = match self.db.read(cx).store.ai_bots() {
            Ok(bots) => bots,
            Err(e) => {
                self.error = Some(format!("bot の声かけの時刻を読めませんでした: {e}").into());
                cx.notify();
                return 0;
            }
        };
        let mut started = 0;
        for bot in bots {
            let Some(at) = bot.check_in.as_deref().filter(|at| *at <= time) else {
                continue;
            };
            let key = check_in_key(&bot.id);
            let last = match self.db.read(cx).store.setting(&key) {
                Ok(last) => last,
                Err(e) => {
                    self.error = Some(
                        format!(
                            "「{}」の声かけを最後にした日を読めませんでした: {e}",
                            bot.name
                        )
                        .into(),
                    );
                    continue;
                }
            };
            // 今日か、それより後の日（PC の時計を戻したとき）にしていれば、しない
            if last.as_deref().is_some_and(|last| last >= day) {
                continue;
            }
            if last.is_none() && at < time && changed_on(&bot, day) {
                // 今日決めた時刻がもう過ぎていれば、次の日から
                self.save_setting(&key, day, cx);
                continue;
            }
            if !self.save_setting(&key, day, cx) {
                continue;
            }
            let queued = Queued {
                seq: 0,
                text: CHECK_IN_PROMPT.to_owned(),
                place: self.place.clone(),
                attached: Vec::new(),
                attached_workspaces: Vec::new(),
                attached_comments: Vec::new(),
                files: Vec::new(),
                shown: None,
            };
            let after = After::CheckIn(bot.name.clone());
            if self.start_parallel_as(
                queued,
                Some(bot.id.clone()),
                Some(&bot.name),
                Some(after),
                None,
                cx,
            ) {
                started += 1;
            }
        }
        if started > 0 {
            cx.notify();
        }
        started
    }

    /// 始めるルーティン（`now` = `YYYY-MM-DD HH:MM` に時刻が来たもの、「今すぐ実行」を頼まれたもの）を、
    /// 並列の会話で始める。始めた数を返す。ロックしている間も始める（繰り返しの定期実行と同じ）。
    pub fn run_routines(&mut self, now: &str, cx: &mut Context<Self>) -> usize {
        if self.worker {
            return 0;
        }
        let mut started = 0;
        loop {
            match self.db.read(cx).store.routine_due(now) {
                Ok(true) => {}
                Ok(false) => break,
                Err(e) => {
                    self.error = Some(format!("ルーティンの時刻を読めませんでした: {e}").into());
                    cx.notify();
                    break;
                }
            }
            let claimed = self.db.update(cx, |db, cx| {
                let claimed = db.store.claim_routine(now);
                cx.notify();
                claimed
            });
            match claimed {
                Ok(Some(routine)) => {
                    if self.start_routine(&routine, cx) {
                        started += 1;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    self.error = Some(format!("ルーティンを始められませんでした: {e}").into());
                    cx.notify();
                    break;
                }
            }
        }
        if started > 0 {
            cx.notify();
        }
        started
    }

    /// ルーティンを 1 つ、その bot の並列の会話で始める。始められなかったら、理由を通知に出す。
    fn start_routine(
        &mut self,
        routine: &malakt_core::routine::Routine,
        cx: &mut Context<Self>,
    ) -> bool {
        let read = {
            let store = &self.db.read(cx).store;
            store.ai_bot(&routine.bot_id).and_then(|bot| {
                let workspace = match &routine.workspace_id {
                    Some(id) => Some(store.workspace(id)?),
                    None => None,
                };
                Ok((bot, workspace))
            })
        };
        let (bot, workspace) = match read {
            Ok(read) => read,
            Err(e) => {
                self.routine_failed(&routine.name, &e.to_string(), cx);
                return false;
            }
        };
        let place = match &workspace {
            Some(w) => format!(
                "ルーティン「{}」の実行（アプリが始めました）。ワークスペース「{}」（ID {}）",
                routine.name, w.name, w.id
            ),
            None => format!(
                "ルーティン「{}」の実行（アプリが始めました）。ワークスペースは決めていません",
                routine.name
            ),
        };
        let queued = Queued {
            seq: 0,
            text: routine_prompt(&routine.name, &routine.prompt),
            place,
            attached: Vec::new(),
            attached_workspaces: workspace
                .iter()
                .map(|w| (w.id.clone(), w.name.clone().into()))
                .collect(),
            attached_comments: Vec::new(),
            files: Vec::new(),
            shown: None,
        };
        let after = After::Routine {
            bot: bot.name.clone(),
            name: routine.name.clone(),
            workspace: routine.workspace_id.clone(),
        };
        let choice = self.routine_choice(&routine.id);
        if self.start_parallel_as(
            queued,
            Some(bot.id),
            Some(&bot.name),
            Some(after),
            choice,
            cx,
        ) {
            return true;
        }
        let why = self.error.take().map(|e| e.to_string()).unwrap_or_default();
        self.routine_failed(&routine.name, &why, cx);
        false
    }

    /// 始められなかったルーティンを、通知とこの画面のエラーに出す。
    fn routine_failed(&mut self, name: &str, why: &str, cx: &mut Context<Self>) {
        let text = format!("ルーティン「{name}」を始められませんでした");
        let dedupe = format!("routine:{}", malakt_core::new_id());
        let result = self.db.update(cx, |db, cx| {
            let made = db.store.add_bot_check_in_notice(&text, why, "", &dedupe);
            cx.notify();
            made
        });
        self.error = Some(match result {
            Ok(_) => format!("{text}: {why}").into(),
            Err(e) => format!("{text}: {why}（通知にも出せませんでした: {e}）").into(),
        });
        cx.notify();
    }

    /// ルーティンを、時刻を待たずに 1 回実行する。次の時刻は変わらない。
    pub fn run_routine_now(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
        if self.ask_owner(cx, || Cmd::RunRoutineNow { id: id.to_owned() }) {
            return Ok(());
        }
        let asked = self.db.update(cx, |db, cx| {
            let asked = db.store.run_routine_now(id);
            cx.notify();
            asked
        });
        asked.map_err(|e| e.to_string())?;
        self.run_routines(&malakt_core::view::now(), cx);
        Ok(())
    }

    /// 動いているルーティンの名前。設定の一覧で「実行中」を出すのに使う。
    pub fn running_routines(&self) -> Vec<&str> {
        self.parallel
            .iter()
            .filter(|p| !p.done)
            .filter_map(|p| match &p.after {
                Some(After::Routine { name, .. }) => Some(name.as_str()),
                _ => None,
            })
            .collect()
    }

    fn restart_watch(&mut self, cx: &mut Context<Self>) {
        self.watch_timer = None;
        if !self.watch.enabled {
            return;
        }
        // 時刻になったかを短い間隔で見る。間隔ぶん待つタイマーにすると、起動し直すたびに数え直しになり、
        // PC が眠っていた間も進まない
        self.watch_timer = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(WATCH_TICK).await;
            let alive = this.update(cx, |s, cx| {
                if s.watch_due(cx) {
                    s.check_github(cx);
                }
            });
            if alive.is_err() {
                break;
            }
        }));
    }

    /// 今の時刻（UNIX 秒）。テストではアプリの時計を進めると進む。
    fn watch_now(&self, cx: &App) -> i64 {
        let (wall, at) = self.watch_epoch;
        let passed = cx.background_executor().now().saturating_duration_since(at);
        unix_now().max(wall + passed.as_secs() as i64)
    }

    /// 最後に定期チェックを始めた時刻（UNIX 秒）。
    fn watch_last(&self, cx: &App) -> Option<i64> {
        // 読めなければ、まだ一度もチェックしていないものとして扱う（次のチェックで書き直す）
        self.db
            .read(cx)
            .store
            .setting(WATCH_LAST_SETTING)
            .ok()
            .flatten()
            .and_then(|v| v.parse().ok())
    }

    /// 定期チェックの時刻になったか。
    fn watch_due(&self, cx: &App) -> bool {
        if !self.watch.enabled {
            return false;
        }
        let interval = i64::from(self.watch.minutes) * 60;
        self.watch_last(cx)
            .is_none_or(|last| self.watch_now(cx) - last >= interval)
    }

    /// タスクに書かれている issue とプルリクエストのリンク（GitHub・GitLab・Bitbucket・Gitea / Forgejo・
    /// Azure DevOps）を見に行き、前回から進展があれば AI がタスクにコメントする。
    /// ロック中も動く（画面を見ていない間の進展も、タスクに残す）。
    /// チャットやほかの自動の実行が動いていても待たずに、裏で始める。前のチェックがまだ動いている間は、重ねて始めない。
    pub fn check_github(&mut self, cx: &mut Context<Self>) -> bool {
        if self.auto_kind_running(RunKind::Watch) {
            return false;
        }
        if self.ask_owner(cx, || Cmd::CheckGithub) {
            return true;
        }
        let mut started = false;
        self.behind(cx, |this, cx| started = this.check_github_now(cx));
        started
    }

    fn check_github_now(&mut self, cx: &mut Context<Self>) -> bool {
        let now = self.watch_now(cx);
        let last = self.watch_last(cx);
        if !self.save_setting(WATCH_LAST_SETTING, &now.to_string(), cx) {
            return false;
        }
        self.begin_auto(RunKind::Watch, Vec::new());
        let conv = self.conversation.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            let result = Self::watch_run(&this, last, cx).await;
            // チャットがなくなっていれば、知らせる先もない
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(status) => this.watch_status = Some(status.into()),
                    Err(error) => {
                        this.watch_status = Some(
                            format!("{} のチェックに失敗しました: {error}", now_label()).into(),
                        );
                        let note: SharedString = format!("定期チェック: {error}").into();
                        this.auto_error = Some(note.clone());
                        this.items.push(Item::Error(note));
                    }
                }
                this.finish();
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    /// AI が書きかけた返事を、届いたところまで返事として残す（止めたときと、途中で失敗したとき）。
    /// AI も次の返事でそれを読む。
    fn keep_written(&mut self) {
        let Some(text) = self.streaming.take() else {
            return;
        };
        let text = text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.items.push(Item::Assistant(text.clone().into()));
        self.turns.push(Turn::Assistant {
            text,
            calls: Vec::new(),
            raw: None,
        });
    }

    /// 進行の後始末。
    fn finish(&mut self) {
        self.sending_files.clear();
        self.end_auto();
        self.settle();
        self.busy = false;
        self.busy_since = None;
        self.streaming = None;
        self.own_command = false;
        // 整えているタスクとコメントから更新しているタスクは、この会話の自動の実行のもの
        self.arranging.clear();
        self.tracking.clear();
        self.auto = false;
        // ユーザーが並列で送った会話の確認は、その会話がまだ答えを待っているので残す
        let kept = |p: &Pending| p.from_parallel && p.waited();
        if !self.pending.as_ref().is_some_and(kept) {
            self.pending = None;
        }
    }

    /// 1 つのリンクの今の様子を、`gh` で読む。
    async fn watch_read(
        this: &Live,
        config: &AiConfig,
        link: &Link,
        cx: &mut AsyncApp,
    ) -> Result<watch::Snapshot, WatchError> {
        let mut outputs = Vec::new();
        for spec in (config.gh_progress)(link) {
            let program = spec.display.clone();
            match Self::run_command(this, spec, cx).await {
                Ok(output) if output.code == Some(0) => outputs.push(output.stdout),
                Ok(output) => {
                    return Err(WatchError::Link(format!(
                        "gh が失敗しました（終了コード {}）: {}",
                        output.code.map_or("なし".to_owned(), |c| c.to_string()),
                        clip_tail(output.all.trim(), 500)
                    )))
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err(WatchError::NoGh);
                }
                Err(e) => {
                    return Err(WatchError::Link(format!(
                        "{program} を起動できませんでした: {e}"
                    )))
                }
            }
        }
        watch::read(link, &outputs).map_err(WatchError::Link)
    }

    /// GitHub 以外の Git ホスティングのリンク 1 つの今の様子を、CLI（glab・tea・az）か API で読む。
    /// GitLab は glab がなければ、Gitea / Forgejo は tea にそのホストのログインがなければ、公開の API を読む。
    /// Bitbucket は git の認証情報で API を読む。
    async fn watch_read_forge(
        this: &Live,
        config: &AiConfig,
        link: &forge::Link,
        cx: &mut AsyncApp,
    ) -> Result<watch::Snapshot, String> {
        let cli = link.service.cli();
        // 読む前に要るログイン（tea のログインの一覧、git の認証情報）。認証情報が出るので画面には出さない
        let login = match (config.forge_login)(link) {
            Some(spec) => {
                cx.background_executor()
                    .spawn(async move { quiet_stdout(&spec) })
                    .await
            }
            None => None,
        };
        let credential = match link.service {
            forge::Service::Bitbucket | forge::Service::BitbucketServer => {
                login.as_deref().and_then(forge::parse_credential)
            }
            _ => None,
        };
        let tea_login = match link.service {
            forge::Service::Gitea => login
                .as_deref()
                .and_then(|out| forge::parse_tea_login(out, link)),
            _ => None,
        };
        let specs = (config.forge_progress)(link, tea_login.as_deref());
        let bodies = if specs.is_empty() {
            Self::forge_api_bodies(config, link, link.watch_requests(), credential, cx).await?
        } else {
            let mut outputs = Vec::new();
            let mut missing = false;
            for (i, spec) in specs.into_iter().enumerate() {
                match Self::run_command(this, spec, cx).await {
                    Ok(output) if output.code == Some(0) => outputs.push(output.stdout),
                    Ok(output) => {
                        return Err(format!(
                            "{cli} が失敗しました（終了コード {}）: {}",
                            output.code.map_or("なし".to_owned(), |c| c.to_string()),
                            clip_tail(output.all.trim(), 500)
                        ))
                    }
                    Err(e) if i == 0 && e.kind() == std::io::ErrorKind::NotFound => {
                        missing = true;
                        break;
                    }
                    Err(e) => return Err(format!("{cli} を起動できませんでした: {e}")),
                }
            }
            if missing {
                let urls = link.watch_requests();
                if urls.is_empty() {
                    return Err(format!("{cli} コマンドが見つかりませんでした"));
                }
                Self::forge_api_bodies(config, link, urls, None, cx)
                    .await
                    .map_err(|e| {
                        format!("{cli} コマンドがなく、公開の API も読めませんでした: {e}")
                    })?
            } else {
                outputs
            }
        };
        link.watch_snapshot(&bodies)
    }

    async fn watch_run(
        this: &Live,
        last: Option<i64>,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let (config, provider, instruction, me) = this
            .read_with(cx, |s, cx| {
                let me = match &s.github {
                    GithubAccount::Login(login) => Some(login.to_string()),
                    _ => None,
                };
                (
                    s.config.clone(),
                    // 定期チェックはメインの bot がするので、その bot の AI のキーを見る
                    s.auto_provider(cx),
                    s.watch.instruction.clone(),
                    me,
                )
            })
            .map_err(gone)?;
        // キーがなければ、GitHub にも AI にも通信しない
        let has_key = {
            let config = config.clone();
            cx.background_executor()
                .spawn(async move { keys::lookup(&*config.keys, provider, |n| (config.env)(n)) })
                .await?
                .is_some()
        };
        if !has_key {
            return Ok(format!(
                "{} の API キーが設定されていないので、{} のチェックをスキップしました。",
                provider.label(),
                now_label()
            ));
        }
        let (targets, mut seen) = this
            .read_with(cx, |s, cx| {
                let store = &s.db.read(cx).store;
                let seen: HashMap<String, Value> = store
                    .setting("ai.watch.seen")
                    .map_err(|e| format!("前回の結果を読めませんでした: {e}"))?
                    .and_then(|v| serde_json::from_str(&v).ok())
                    .unwrap_or_default();
                Ok::<_, String>((watch_targets(store)?, seen))
            })
            .map_err(gone)??;

        let mut changed = Vec::new();
        let mut failed = Vec::new();
        let mut now: HashMap<String, Value> = HashMap::new();
        let only_github = targets
            .iter()
            .all(|(watched, _)| matches!(watched, Watched::GitHub(_)));
        let mut no_gh = false;
        for (watched, tasks) in &targets {
            let url = watched.url();
            let read = match watched {
                // gh がないと分かったら、ほかの GitHub のリンクでは起動しない
                Watched::GitHub(_) if no_gh => Err(WatchError::NoGh),
                Watched::GitHub(link) => Self::watch_read(this, &config, link, cx).await,
                Watched::Forge(link) => Self::watch_read_forge(this, &config, link, cx)
                    .await
                    .map_err(WatchError::Link),
            };
            match read {
                Ok(snapshot) => {
                    let progress = match seen.get(&url).and_then(watch::Mark::from_json) {
                        Some(mark) => snapshot.since(&mark),
                        // 初めて見るリンクは、前回のチェックより新しい動きだけ
                        None => snapshot.after(last),
                    };
                    if let Some(progress) = progress {
                        let github = matches!(watched, Watched::GitHub(_));
                        changed.push((url.clone(), tasks.clone(), progress, github));
                    }
                    now.insert(url, snapshot.mark().to_json());
                }
                // GitHub のリンクしかなければ、どれも読めないので、チェックの失敗にする
                Err(WatchError::NoGh) if only_github => return Err(NO_GH.into()),
                Err(error) => {
                    let error = match error {
                        WatchError::NoGh => {
                            no_gh = true;
                            NO_GH.to_owned()
                        }
                        WatchError::Link(error) => error,
                    };
                    // 取れなかったものは、前の値のまま次に比べる
                    if let Some(old) = seen.remove(&url) {
                        now.insert(url.clone(), old);
                    }
                    failed.push(format!("{url}: {error}"));
                }
            }
        }
        // 今あるリンクの分だけを残すので、増え続けない
        let json = serde_json::to_string(&now).map_err(|e| e.to_string())?;
        this.update(cx, |s, cx| {
            s.db.update(cx, |db, _| {
                db.store.set_setting("ai.watch.seen", Some(&json))
            })
            .map_err(|e| format!("チェック結果を保存できませんでした: {e}"))
        })
        .map_err(gone)??;

        let mut status = format!(
            "{} にチェックしました。リンク {} 件中、進展 {} 件。",
            now_label(),
            targets.len(),
            changed.len()
        );
        if !failed.is_empty() {
            status.push_str(&format!(" 取得できなかったもの: {}", failed.join(" / ")));
        }
        if changed.is_empty() {
            return Ok(status);
        }

        let me_note = match me.as_ref().filter(|_| changed.iter().any(|c| c.3)) {
            Some(login) => format!("「自分」はユーザー本人（GitHub の @{login}）です。\n"),
            None => String::new(),
        };
        let mut message = format!(
            "（アプリの定期チェックからの自動のメッセージです）\n\
             タスクに書かれている issue とプルリクエストのリンクに、前回のチェックから進展がありました。\n{me_note}\n指示: {instruction}\n"
        );
        for (url, tasks, progress, github) in &changed {
            message.push_str(&format!("\n## {url}\n関連するタスク:\n"));
            for (id, title) in tasks {
                message.push_str(&format!("- {title}（id: {id}）\n"));
            }
            // gh のアカウントで「自分」を見分けられるのは GitHub だけ
            let me = me.as_deref().filter(|_| *github);
            message.push_str(&progress.describe(me, |secs| {
                malakt_core::view::format_datetime(secs.saturating_mul(1000))
            }));
        }
        let urls: Vec<&str> = changed.iter().map(|(url, ..)| url.as_str()).collect();
        this.update(cx, |s, cx| {
            s.watch_status = Some(status.clone().into());
            s.auto_tasks = changed
                .iter()
                .flat_map(|(_, tasks, ..)| tasks.iter())
                .map(|(id, title)| (id.clone(), title.clone().into()))
                .collect();
            s.items.push(Item::Notice(
                format!(
                    "定期チェック: {} に進展がありました。AI がタスクにコメントします。",
                    urls.join("、")
                )
                .into(),
            ));
            s.turns.push(Turn::User(message));
            cx.notify();
        })
        .map_err(gone)?;
        Self::converse(
            this,
            &config,
            "定期チェック（ユーザーは画面を見ていないことがあります）",
            cx,
        )
        .await?;
        Ok(status)
    }

    /// モデルの、画面に出す名前。サービスの一覧にあればその名前、なければ ID から作る。
    pub fn model_label(&self, id: &str) -> SharedString {
        match self.model_names.get(id) {
            Some(name) => name.clone().into(),
            None => provider::display_name(id).into(),
        }
    }

    /// ローカル AI のモデルで使えるもの（印のアイコンと名前）。分からないものは出さない。
    pub fn model_abilities(&self, id: &str) -> Vec<(&'static str, &'static str)> {
        let Some((Provider::Local, catalog)) = &self.catalog else {
            return Vec::new();
        };
        let Some(entry) = catalog.iter().find(|m| m.id == id) else {
            return Vec::new();
        };
        let lacks = self.local_lacks.get(id);
        let lacks = |lack| lacks.is_some_and(|l| l.contains(&lack));
        let mut out = Vec::new();
        if entry.tools == Some(true) && !lacks(Lack::Tools) {
            out.push(("wrench", "ツール"));
        }
        if entry.vision == Some(true) && !lacks(Lack::Images) {
            out.push(("image", "画像"));
        }
        out
    }

    pub fn model(&self) -> &str {
        self.models
            .get(&self.provider)
            .map(String::as_str)
            .unwrap_or_else(|| self.provider.default_model())
    }

    pub fn command_running(&self) -> bool {
        if self.is_mirror() {
            return self.copied.command_running;
        }
        self.running.is_some() || self.own_behind().is_some()
    }

    /// 裏の会話と一緒に動いている、シェルに自分で打ったコマンド。
    fn own_behind(&self) -> Option<usize> {
        self.background
            .iter()
            .position(|conv| conv.own_command && conv.running.is_some())
    }

    // ---- 設定 ----

    fn save_setting(&mut self, key: &str, value: &str, cx: &mut Context<Self>) -> bool {
        let result = self
            .db
            .update(cx, |db, _| db.store.set_setting(key, Some(value)));
        match result {
            Ok(()) => {
                self.error = None;
                true
            }
            Err(e) => {
                self.error = Some(format!("AI の設定を保存できませんでした: {e}").into());
                cx.notify();
                false
            }
        }
    }

    /// 選べるサービス。はじめからあるものの後ろに、ユーザーが足した接続先が並ぶ。
    pub fn providers(&self) -> Vec<Provider> {
        Provider::ALL
            .into_iter()
            .chain(self.customs.iter().copied())
            .collect()
    }

    /// 選んだ AI を保存する。ペインの会話で選んだものは、その bot の AI としてチャットが覚えるので、
    /// 右のチャットの設定には書かない。
    fn save_pick(&mut self, key: &str, value: &str, cx: &mut Context<Self>) -> bool {
        self.guest || self.save_setting(key, value, cx)
    }

    /// 足した接続先を保存する。保存できなければ `false`（エラーは画面に出る）。
    fn save_customs(&mut self, customs: &[Provider], cx: &mut Context<Self>) -> bool {
        self.save_setting(CUSTOM_SETTING, &customs_json(customs), cx)
    }

    /// 接続先を 1 つ足して、それを選ぶ。名前は「サービス 1」のように付き、URL はあとで入れる。
    pub fn add_custom(&mut self, cx: &mut Context<Self>) -> Option<Provider> {
        if self.ask_owner(cx, || Cmd::AddCustom) {
            return None;
        }
        let number = self
            .customs
            .iter()
            .filter_map(|p| p.compat()?.number())
            .max()
            .unwrap_or(0)
            + 1;
        let name = (1..)
            .map(|n| format!("サービス {n}"))
            .find(|name| self.providers().iter().all(|p| p.label() != name))
            .expect("使っていない番号は必ずある");
        let added = Provider::Compat(Compat::custom(number, &name, "", Shape::OpenAi));
        let mut customs = self.customs.clone();
        customs.push(added);
        if !self.save_customs(&customs, cx) {
            return None;
        }
        self.customs = customs;
        self.set_provider(added, cx);
        cx.notify();
        Some(added)
    }

    /// 足した接続先の名前と URL を変える。名前が空なら、前の名前のまま。
    pub fn edit_custom(
        &mut self,
        provider: Provider,
        name: &str,
        url: &str,
        shape: Shape,
        cx: &mut Context<Self>,
    ) {
        if self.ask_owner(cx, || Cmd::EditCustom {
            provider,
            name: name.to_owned(),
            url: url.to_owned(),
            shape,
        }) {
            return;
        }
        let Some(old) = provider.compat().filter(|c| c.is_custom()) else {
            return;
        };
        let Some(ix) = self.customs.iter().position(|p| *p == provider) else {
            return;
        };
        let old = self.customs[ix].compat().unwrap_or(old);
        let name = Some(name.trim())
            .filter(|n| !n.is_empty())
            .unwrap_or(old.name);
        let url = provider::normalize_base(url);
        if name == old.name && url == old.base && shape == old.shape {
            return;
        }
        let Some(number) = old.number() else {
            return;
        };
        let edited = Provider::Compat(Compat::custom(number, name, &url, shape));
        let mut customs = self.customs.clone();
        customs[ix] = edited;
        if !self.save_customs(&customs, cx) {
            return;
        }
        self.customs = customs;
        if self.provider == edited {
            self.provider = edited;
            if url != old.base || shape != old.shape {
                // 送り先が変わったので、モデルの一覧を読み直す
                self.listed.clear();
                self.effort = self.saved_effort();
                self.load_catalog(cx);
            }
        }
        cx.notify();
    }

    /// 足した接続先を消す。保存したキーとモデルの選択も消す。選んでいたら Claude に戻す。
    pub fn remove_custom(&mut self, provider: Provider, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::RemoveCustom { provider }) {
            return;
        }
        if !provider.is_custom() || !self.customs.contains(&provider) {
            return;
        }
        if let Err(e) = self.config.keys.delete(provider) {
            self.error = Some(e.into());
            cx.notify();
            return;
        }
        let customs: Vec<Provider> = self
            .customs
            .iter()
            .copied()
            .filter(|p| *p != provider)
            .collect();
        if !self.save_customs(&customs, cx) {
            return;
        }
        self.customs = customs;
        if self.provider == provider {
            self.set_provider(Provider::Claude, cx);
        }
        for key in [setting_key(provider), coordinator_key(provider)] {
            if let Err(e) = self.db.update(cx, |db, _| db.store.set_setting(&key, None)) {
                self.error = Some(format!("AI の設定を保存できませんでした: {e}").into());
            }
        }
        self.models.remove(&provider);
        self.coordinators.remove(&provider);
        for (key, routine) in [(BOT_AI_SETTING, false), (ROUTINE_AI_SETTING, true)] {
            let now = if routine {
                &self.routine_ai
            } else {
                &self.bot_ai
            };
            if now.values().any(|c| c.provider == provider.as_str()) {
                let mut kept = now.clone();
                kept.retain(|_, c| c.provider != provider.as_str());
                if self.save_setting(key, &choices_json(&kept), cx) {
                    if routine {
                        self.routine_ai = kept;
                    } else {
                        self.bot_ai = kept;
                    }
                }
            }
        }
        let head = format!("{}:", provider.as_str());
        if self.efforts.keys().any(|k| k.starts_with(&head)) {
            let mut efforts = self.efforts.clone();
            efforts.retain(|k, _| !k.starts_with(&head));
            if self.save_efforts(&efforts, cx) {
                self.efforts = efforts;
            }
        }
        cx.notify();
    }

    /// サービスとモデルを続けて選ぶ（検索の一覧で、ほかのサービスのモデルを選んだとき）。
    pub fn set_provider_model(&mut self, provider: Provider, model: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetProviderModel {
            provider,
            model: model.to_owned(),
        }) {
            return;
        }
        self.set_provider(provider, cx);
        if self.provider == provider {
            self.set_model(model, cx);
        }
    }

    pub fn set_provider(&mut self, provider: Provider, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetProvider { provider }) {
            return;
        }
        if self.provider == provider || !self.save_pick("ai.provider", provider.as_str(), cx) {
            return;
        }
        self.provider = provider;
        self.listed.clear();
        self.effort = self.saved_effort();
        self.refresh_key(cx);
        self.remember(cx);
        cx.notify();
    }

    pub fn set_model(&mut self, model: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetModel {
            model: model.to_owned(),
        }) {
            return;
        }
        let model = model.trim();
        if model == self.model() || !self.save_pick(&setting_key(self.provider), model, cx) {
            return;
        }
        self.models.insert(self.provider, model.to_owned());
        self.effort = self.saved_effort();
        self.remember(cx);
        cx.notify();
    }

    /// 前の版の共通の考える深さを、モデルごとの形で保存し直す。
    fn migrate_effort(&mut self, cx: &mut Context<Self>) {
        let efforts = self.efforts.clone();
        let error = self.error.clone();
        if self.save_efforts(&efforts, cx) {
            self.error = error;
            if let Err(e) = self.db.update(cx, |db, _| {
                db.store.set_setting(LEGACY_EFFORT_SETTING, None)
            }) {
                self.error = Some(format!("AI の設定を保存できませんでした: {e}").into());
            }
        }
    }

    /// 今のモデルで最後に選んだ考える深さ。選んでいなければ「標準」。
    fn saved_effort(&self) -> Effort {
        if !self.provider.supports_effort() {
            return Effort::Default;
        }
        self.efforts
            .get(&effort_key(self.provider, self.model()))
            .copied()
            .unwrap_or(Effort::Default)
    }

    /// モデルごとの考える深さを保存する。保存できなければ `false`（エラーは画面に出る）。
    fn save_efforts(&mut self, efforts: &HashMap<String, Effort>, cx: &mut Context<Self>) -> bool {
        let saved: std::collections::BTreeMap<&str, &str> = efforts
            .iter()
            .map(|(k, e)| (k.as_str(), e.as_str()))
            .collect();
        let json = serde_json::to_string(&saved).expect("文字列だけの表は JSON にできる");
        self.save_pick(EFFORTS_SETTING, &json, cx)
    }

    /// OpenCode のモデルの一覧を読んでおく。モデルごとに選べる effort を、選ぶ前に出すため。
    /// API キーがなければ通信しない。
    fn load_catalog(&mut self, cx: &mut Context<Self>) {
        let provider = self.provider;
        if provider == Provider::Local {
            let loaded = self.local_server.is_some()
                && self.catalog.as_ref().is_some_and(|(p, _)| *p == provider);
            if !loaded && !self.local_searching {
                self.search_local(cx);
            }
            return;
        }
        if let Some(compat) = provider.compat() {
            // 互換のサービスは、モデルの一覧を聞かないと選べるモデルが分からない
            if self.listed.is_empty()
                && !compat.base.is_empty()
                && matches!(self.key, KeyState::Present { .. })
            {
                self.fetch_models(cx);
            }
            return;
        }
        let Some(url) = provider.catalog_url() else {
            return;
        };
        if !matches!(self.key, KeyState::Present { .. })
            || self.catalog.as_ref().is_some_and(|(p, _)| *p == provider)
        {
            return;
        }
        let config = self.config.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { fetch_catalog(&config, url) })
                .await;
            // チャットがもうなければ、知らせる先もない
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(catalog) => this.catalog = Some((provider, Arc::new(catalog))),
                    Err(e) => {
                        this.error = Some(format!("モデルの一覧を取得できませんでした: {e}").into())
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 今のモデルで、その effort を選べるか。モデルの一覧をまだ読んでいなければ、選べるものとして扱う。
    pub fn effort_allowed(&self, effort: Effort) -> bool {
        let Some(wire) = effort.wire() else {
            return true;
        };
        if !self.provider.supports_effort() {
            return false;
        }
        let Some((provider, catalog)) = &self.catalog else {
            return true;
        };
        if *provider != self.provider {
            return true;
        }
        match catalog.iter().find(|m| m.id == self.model()) {
            Some(entry) => entry.efforts.iter().any(|e| e == wire),
            None => true,
        }
    }

    /// 今のモデルの考える深さを選ぶ。モデルごとに覚え、そのモデルに戻すとこの深さになる。
    pub fn set_effort(&mut self, effort: Effort, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetEffort { effort }) {
            return;
        }
        if self.effort == effort {
            return;
        }
        let mut efforts = self.efforts.clone();
        let key = effort_key(self.provider, self.model());
        if effort == Effort::Default {
            efforts.remove(&key);
        } else {
            efforts.insert(key, effort);
        }
        if !self.save_efforts(&efforts, cx) {
            return;
        }
        self.efforts = efforts;
        self.effort = effort;
        self.remember(cx);
        cx.notify();
    }

    /// ローカル AI のサーバーを探し、使うサーバーのモデルの一覧を読む。手元のポートと、
    /// 入力された URL にだけ通信する。
    pub fn search_local(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SearchLocal) {
            return;
        }
        self.local_search += 1;
        let search = self.local_search;
        self.local_searching = true;
        let (config, url) = (self.config.clone(), self.local_url.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (found, result) = cx
                .background_executor()
                .spawn(async move { find_local(&config, &url) })
                .await;
            // チャットがもうなければ、知らせる先もない
            let _ = this.update(cx, |this, cx| {
                // あとから探し直していたら、そちらの結果を使う
                if this.local_search != search {
                    return;
                }
                this.local_searching = false;
                this.local_found = found;
                match result {
                    Ok((server, catalog)) => {
                        this.local_error = None;
                        this.use_local(server, catalog, cx);
                    }
                    Err(e) => {
                        this.local_error = Some(e.into());
                        this.local_server = None;
                        if this.provider == Provider::Local {
                            this.listed.clear();
                        }
                        if this
                            .catalog
                            .as_ref()
                            .is_some_and(|(p, _)| *p == Provider::Local)
                        {
                            this.catalog = None;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 見つけたサーバーとモデルの一覧を使う。モデルを選んでいなければ、一覧の最初のモデルにする。
    fn use_local(&mut self, server: Server, catalog: Vec<CatalogModel>, cx: &mut Context<Self>) {
        for m in &catalog {
            if let Some(name) = m.name.as_ref().filter(|n| !n.is_empty()) {
                self.model_names.insert(m.id.clone(), name.clone());
            }
        }
        if self.provider == Provider::Local {
            self.listed = catalog.iter().map(|m| m.id.clone().into()).collect();
        }
        let first = catalog.first().map(|m| m.id.clone());
        self.local_server = Some(server);
        self.catalog = Some((Provider::Local, Arc::new(catalog)));
        let unset = self
            .models
            .get(&Provider::Local)
            .is_none_or(|m| m.is_empty());
        if let Some(first) = first.filter(|_| unset && self.provider == Provider::Local) {
            self.set_model(&first, cx);
        }
    }

    /// ローカル AI のサーバーの URL を変える。空にすると、手元のポートを探す。
    pub fn set_local_url(&mut self, url: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetLocalUrl {
            url: url.to_owned(),
        }) {
            return;
        }
        let url = local::normalize(url);
        if url == self.local_url {
            return;
        }
        let saved = self.db.update(cx, |db, _| {
            db.store
                .set_setting(LOCAL_URL_SETTING, (!url.is_empty()).then_some(url.as_str()))
        });
        if let Err(e) = saved {
            self.local_error = Some(format!("AI の設定を保存できませんでした: {e}").into());
            cx.notify();
            return;
        }
        self.local_url = url;
        self.local_server = None;
        self.search_local(cx);
    }

    /// 選んでいるサービスのキーがあるかを調べ直す。
    /// アプリが始めた実行で使うサービス。メインの bot に選んだ AI のもの。
    fn auto_provider(&self, cx: &App) -> Provider {
        self.main_bot(cx)
            .ok()
            .map(|bot| self.bot_choice(&bot.id))
            .and_then(|choice| self.provider_named(&choice.provider))
            .unwrap_or(self.provider)
    }

    /// アプリが始めた実行で使うサービスと、その API キーがあるか。
    fn auto_key(&self, cx: &App) -> (Provider, KeyState) {
        let provider = self.auto_provider(cx);
        if provider == self.provider {
            return (provider, self.key.clone());
        }
        match &self.auto_key {
            Some((known, state)) if *known == provider => (provider, state.clone()),
            _ => (provider, KeyState::Unknown),
        }
    }

    /// アプリが始めた実行で使うサービスの API キーを調べる。終わったら、待っている実行を始め直す。
    fn refresh_auto_key(&mut self, cx: &mut Context<Self>) {
        let provider = self.auto_provider(cx);
        if provider == self.provider {
            self.refresh_key(cx);
            return;
        }
        if self.auto_key_reading == Some(provider) {
            return;
        }
        self.auto_key_reading = Some(provider);
        let config = self.config.clone();
        cx.spawn(async move |this, cx| {
            // キーチェーンは OS の確認を待つことがあるので、画面のスレッドでは読まない
            let found = cx
                .background_executor()
                .spawn(async move { keys::lookup(&*config.keys, provider, |n| (config.env)(n)) })
                .await;
            // チャットがもうなければ、知らせる先もない
            let _ = this.update(cx, |this, cx| {
                if this.auto_key_reading != Some(provider) {
                    return;
                }
                this.auto_key_reading = None;
                let state = match found {
                    Ok(Some((key, source))) => KeyState::Present {
                        masked: keys::shown(&key, source).into(),
                        source,
                    },
                    Ok(None) => KeyState::Missing,
                    Err(e) => KeyState::Failed(e.into()),
                };
                this.auto_key = Some((provider, state));
                this.arrange_retry = true;
                this.track_retry = true;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh_key(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::RefreshKey) {
            return;
        }
        let (config, provider) = (self.config.clone(), self.provider);
        self.key = KeyState::Unknown;
        // キーを保存した・消したあとは、アプリが始めた実行で使うキーも調べ直す
        self.auto_key = None;
        self.auto_key_reading = None;
        cx.spawn(async move |this, cx| {
            // キーチェーンは OS の確認を待つことがあるので、画面のスレッドでは読まない
            let found = cx
                .background_executor()
                .spawn(async move { keys::lookup(&*config.keys, provider, |n| (config.env)(n)) })
                .await;
            // チャットがもうなければ、知らせる先もない
            let _ = this.update(cx, |this, cx| {
                if this.provider != provider {
                    return;
                }
                this.key = match found {
                    Ok(Some((key, source))) => KeyState::Present {
                        masked: keys::shown(&key, source).into(),
                        source,
                    },
                    Ok(None) => KeyState::Missing,
                    Err(e) => KeyState::Failed(e.into()),
                };
                this.arrange_retry = true;
                this.track_retry = true;
                // 設定に名前がなかったアカウントを、GitHub に聞く
                if matches!(this.key, KeyState::Present { .. })
                    && this.github == GithubAccount::Missing
                {
                    this.read_github(cx);
                }
                this.load_catalog(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// ユーザーの GitHub のアカウント。
    pub fn github(&self) -> &GithubAccount {
        &self.github
    }

    /// ユーザーの GitHub のアカウントを、`gh` から読み直す。
    /// API キーがなければ、`gh` の設定を読むだけで、GitHub には通信しない。
    pub fn read_github(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::ReadGithub) {
            return;
        }
        let specs = (self.config.whoami)(matches!(self.key, KeyState::Present { .. }));
        self.github_read += 1;
        let read = self.github_read;
        cx.spawn(async move |this, cx| {
            let login = cx
                .background_executor()
                .spawn(async move { read_login(&specs) })
                .await;
            // チャットがもうなければ、知らせる先もない
            let _ = this.update(cx, |this, cx| {
                // あとから読み直していたら、そちらの結果を使う
                if this.github_read != read {
                    return;
                }
                this.github = match login {
                    Some(login) => GithubAccount::Login(login.into()),
                    None => GithubAccount::Missing,
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub fn save_key(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SaveKey {
            key: key.to_owned(),
        }) {
            return;
        }
        let key = key.trim();
        if key.is_empty() {
            return;
        }
        match self.config.keys.set(self.provider, key) {
            Ok(()) => {
                self.error = None;
                self.refresh_key(cx);
            }
            Err(e) => self.error = Some(e.into()),
        }
        cx.notify();
    }

    pub fn delete_key(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DeleteKey) {
            return;
        }
        match self.config.keys.delete(self.provider) {
            Ok(()) => {
                self.error = None;
                self.refresh_key(cx);
            }
            Err(e) => self.error = Some(e.into()),
        }
        cx.notify();
    }

    /// ChatGPT のアカウントでサインインする。ブラウザでサインインの画面を開き、戻ってくるのを待つ。
    pub fn sign_in_chatgpt(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SignInChatgpt) {
            return;
        }
        if !matches!(self.chatgpt, ChatGptSignIn::Idle) {
            return;
        }
        let keys = self.config.keys.clone();
        let sign_in = match chatgpt::SignIn::begin(&*keys) {
            Ok(sign_in) => sign_in,
            Err(e) => {
                self.chatgpt_error = Some(e.into());
                cx.notify();
                return;
            }
        };
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.chatgpt = ChatGptSignIn::Waiting(cancel.clone());
        self.chatgpt_error = None;
        cx.open_url(&sign_in.url);
        let form = self.config.form.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let callback = sign_in.wait(&cancel, chatgpt::SIGN_IN_TIMEOUT)?;
                    sign_in.finish(callback, &*keys, &*form)
                })
                .await;
            // チャットがもうなければ、知らせる先もない
            let _ = this.update(cx, |this, cx| {
                this.chatgpt = ChatGptSignIn::Idle;
                match result {
                    Ok(_) => {
                        this.chatgpt_error = None;
                        if this.provider == Provider::OpenAi {
                            this.refresh_key(cx);
                        }
                    }
                    // 自分でキャンセルしたときは、何も出さない
                    Err(e) if e == chatgpt::CANCELED => {}
                    Err(e) => this.chatgpt_error = Some(e.into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// ブラウザでのサインインを待つのをやめる。
    pub fn cancel_chatgpt(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::CancelChatgpt) {
            return;
        }
        if let ChatGptSignIn::Waiting(cancel) = &self.chatgpt {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// ChatGPT のアカウントからサインアウトする。
    pub fn sign_out_chatgpt(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SignOutChatgpt) {
            return;
        }
        if !matches!(self.chatgpt, ChatGptSignIn::Idle) {
            return;
        }
        self.chatgpt = ChatGptSignIn::SigningOut;
        self.chatgpt_error = None;
        let config = self.config.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { chatgpt::sign_out(&*config.keys, &*config.form, &*config.get) })
                .await;
            // チャットがもうなければ、知らせる先もない
            let _ = this.update(cx, |this, cx| {
                this.chatgpt = ChatGptSignIn::Idle;
                this.chatgpt_error = result.err().map(Into::into);
                if this.provider == Provider::OpenAi {
                    this.refresh_key(cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// 選んでいるサービスを、ChatGPT のアカウントで使っているか。
    pub fn on_chatgpt_plan(&self) -> bool {
        matches!(
            self.key,
            KeyState::Present {
                source: Source::ChatGpt,
                ..
            }
        )
    }

    /// サービスにモデルの一覧を聞く（Claude と OpenCode、ChatGPT のアカウント）。
    pub fn fetch_models(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::FetchModels) {
            return;
        }
        // ローカル AI は、サーバーを探し直してモデルの一覧を読み直す（入れたばかりのモデルも出る）
        if self.provider == Provider::Local {
            self.search_local(cx);
            return;
        }
        let (config, provider) = (self.config.clone(), self.provider);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(url) = provider.catalog_url() {
                        let catalog = fetch_catalog(&config, url)?;
                        return Ok(catalog
                            .iter()
                            .filter(|m| m.api.is_some())
                            .map(|m| (m.id.clone(), m.name.clone()))
                            .collect::<Vec<_>>());
                    }
                    if provider == Provider::OpenAi {
                        let found = keys::lookup(&*config.keys, provider, |n| (config.env)(n))?;
                        if found.is_some_and(|(_, source)| source == Source::ChatGpt) {
                            let token = chatgpt::access_token(&*config.keys, &*config.form)?;
                            return chatgpt::models(&token, &*config.get);
                        }
                    }
                    if let Some(compat) = provider.compat() {
                        if compat.base.is_empty() {
                            return Err(format!(
                                "{} の URL が入っていません。「設定」の「名前と URL」に入れてください",
                                compat.name
                            ));
                        }
                        let (key, _) = keys::lookup(&*config.keys, provider, |n| (config.env)(n))?
                            .ok_or("API キーが設定されていません")?;
                        let (url, headers) = compat.models_request(&key);
                        let text = (config.get)(&url, &headers)?;
                        let value: Value = serde_json::from_str(&text)
                            .map_err(|e| format!("モデルの一覧が JSON として読めません: {e}"))?;
                        return compat.parse_models(&value);
                    }
                    if provider != Provider::Claude {
                        return Err(format!(
                            "{} のモデルの一覧は取得できません。モデルの名前を入力してください",
                            provider.label()
                        ));
                    }
                    let (key, _) = keys::lookup(&*config.keys, provider, |n| (config.env)(n))?
                        .ok_or("API キーが設定されていません")?;
                    let headers = [
                        ("x-api-key", key),
                        ("anthropic-version", "2026-10-21".to_owned()),
                    ];
                    let text =
                        (config.get)("https://api.anthropic.com/v1/models?limit=100", &headers)?;
                    let value: Value = serde_json::from_str(&text)
                        .map_err(|e| format!("モデルの一覧が JSON として読めません: {e}"))?;
                    Ok(value["data"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|m| {
                            Some((
                                m["id"].as_str()?.to_owned(),
                                m["display_name"].as_str().map(str::to_owned),
                            ))
                        })
                        .collect())
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // 待っている間に送り先を変えていたら、前の送り先の一覧は使わない
                let target = |p: Provider| p.compat().map(|c| (c.base, c.shape));
                if this.provider != provider || target(this.provider) != target(provider) {
                    return;
                }
                match result {
                    Ok(models) => {
                        this.error = None;
                        let mut changed = false;
                        for (id, name) in &models {
                            if let Some(name) = name.as_ref().filter(|name| !name.is_empty()) {
                                changed |= this.model_names.get(id) != Some(name);
                                this.model_names.insert(id.clone(), name.clone());
                            }
                        }
                        this.listed = models
                            .into_iter()
                            .map(|(id, _)| SharedString::from(id))
                            .collect();
                        // 次の起動でも名前を出せるように残す。一覧にあるモデルの分だけ
                        if changed {
                            if this.model_names.len() > MAX_MODEL_NAMES {
                                let listed = this.listed.clone();
                                this.model_names
                                    .retain(|id, _| listed.iter().any(|have| have == id));
                            }
                            match serde_json::to_string(&this.model_names) {
                                Ok(json) => {
                                    this.save_setting(MODEL_NAMES_SETTING, &json, cx);
                                }
                                Err(e) => {
                                    this.error = Some(
                                        format!("モデルの名前を保存できませんでした: {e}").into(),
                                    )
                                }
                            }
                        }
                    }
                    Err(e) => {
                        this.error = Some(format!("モデルの一覧を取得できませんでした: {e}").into())
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ---- 会話 ----

    /// 新しい会話にする。
    fn reset_chat(&mut self) {
        self.turns.clear();
        self.items.clear();
        self.item_times.clear();
        self.tool_spans.clear();
        self.reactions.clear();
        self.reaction_notes.clear();
        self.edited.clear();
        self.unread.clear();
        self.edits.clear();
        self.reaction_wait = None;
        self.asked.clear();
        self.allowed.clear();
        self.attached.clear();
        self.attached_workspaces.clear();
        self.attached_comments.clear();
        self.files.clear();
        self.conversation = malakt_core::new_id();
        self.chat_task = None;
        self.error = None;
        self.lack_noticed.clear();
    }

    /// 新しい会話を始める。今の会話は一覧に残る。
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::Clear) {
            return;
        }
        self.leave(cx);
        cx.notify();
    }

    /// 今の会話が動いているか（答えている途中か、送るのを待っている発言がある）。
    fn conv_live(&self) -> bool {
        self.busy || !self.queued.is_empty() || !self.routing.is_empty() || !self.edits.is_empty()
    }

    /// 今の実行が、コメントからの更新か。
    fn tracks(&self) -> bool {
        self.auto && !self.tracking.is_empty()
    }

    /// 裏で動いている会話か。
    pub fn chat_running(&self, id: &str) -> bool {
        self.background.iter().any(|conv| conv.conversation == id)
    }

    /// 裏で動いている会話の数。
    pub fn running_behind(&self) -> usize {
        self.background.len()
    }

    /// 今の会話と `other` を入れ替える。
    fn swap_conv(&mut self, other: &mut Conv) {
        macro_rules! swap {
            ($($field:ident),* $(,)?) => {
                $(std::mem::swap(&mut self.$field, &mut other.$field);)*
            };
        }
        swap!(
            turns,
            items,
            item_times,
            tool_spans,
            reactions,
            reaction_notes,
            edited,
            unread,
            edits,
            asked,
            allowed,
            lack_noticed,
            conversation,
            chat_task,
            bot,
            busy,
            busy_since,
            streaming,
            pending,
            task,
            running,
            agent_handles,
            agent_wait,
            own_command,
            auto,
            auto_mark,
            held_turns,
            auto_kind,
            auto_tasks,
            auto_error,
            arranging,
            tracking,
            queued,
            routing,
            rerouted,
            routing_seq,
            routing_items,
            sending_files,
            saved_chat,
            turn_shell,
        );
    }

    /// 今の会話を離れて、空の新しい会話にする。動いている会話は止めずに、裏で続ける。
    fn leave(&mut self, cx: &mut Context<Self>) {
        self.persist(cx);
        if !self.conv_live() {
            self.reset_chat();
            return;
        }
        // 動いている途中の会話も一覧に出す。一覧から開き直すと、進み具合が見える。
        // 自動の実行の間は、会話の中身は始まる前のまま保存してある
        if !self.auto && !self.worker {
            let mark = self.chat_mark();
            if mark != self.saved_chat && self.save_chat(cx) {
                self.saved_chat = mark;
            }
        }
        let id = self.conversation.clone();
        let mut conv = Conv::new(self.bot.clone(), self.turn_shell.clone());
        self.swap_conv(&mut conv);
        self.background.push(conv);
        self.reaction_wait = None;
        self.attached.clear();
        self.attached_workspaces.clear();
        self.attached_comments.clear();
        self.files.clear();
        self.error = None;
        // 答え終わっていて待っている発言だけがあれば、すぐ送る
        let _ = self.in_conv(&id, true, cx, |_, _| ());
    }

    /// `id` の会話に対して `f` を実行する。開いている会話ならそのまま、裏で動いている会話なら、
    /// その間だけ今の会話と入れ替える。会話がもうなければ `None`。
    ///
    /// `settle` なら、裏の会話が答え終わったときの後始末もする: 待っている発言があれば送り、
    /// 何も残っていなければ保存して裏から外す。
    fn in_conv<R>(
        &mut self,
        id: &str,
        settle: bool,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Context<Self>) -> R,
    ) -> Option<R> {
        if self.conversation == id {
            return Some(f(self, cx));
        }
        let at = self
            .background
            .iter()
            .position(|conv| conv.conversation == id)?;
        let mut conv = self.background.remove(at);
        self.swap_conv(&mut conv);
        self.front = Some(conv.conversation.clone());
        // 入力欄に添えてあるものは、開いている会話のもの
        let composer = (
            std::mem::take(&mut self.attached),
            std::mem::take(&mut self.attached_workspaces),
            std::mem::take(&mut self.attached_comments),
            std::mem::take(&mut self.files),
        );
        let result = f(self, cx);
        let mut done = false;
        if settle {
            self.answer_edits(cx);
            if !self.busy && !self.queued.is_empty() {
                let next = self.queued.remove(0);
                self.attached = next.attached;
                self.attached_workspaces = next.attached_workspaces;
                self.attached_comments = next.attached_comments;
                self.files = next.files;
                let before = self.error.take();
                if !self.send_shown(&next.text, next.place, next.shown, cx) {
                    let why = self.error.take();
                    self.error = Some(
                        format!(
                            "裏で動いている会話の「{}」を送れませんでした{}",
                            clip_chars(&next.text, 20),
                            why.map(|e| format!(": {e}")).unwrap_or_default()
                        )
                        .into(),
                    );
                } else if self.error.is_none() {
                    self.error = before;
                }
            }
            if !self.conv_live() {
                // 答え終わった会話は、保存できたら裏から外す。保存できなければ、裏に残して次に保存する
                let mark = self.chat_mark();
                done = mark == self.saved_chat || self.save_chat(cx);
            }
        }
        (
            self.attached,
            self.attached_workspaces,
            self.attached_comments,
            self.files,
        ) = composer;
        self.swap_conv(&mut conv);
        self.front = None;
        if !done {
            self.background.insert(at.min(self.background.len()), conv);
        }
        cx.notify();
        Some(result)
    }

    /// 保存してある会話を開く。
    pub fn open_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::OpenChat { id: id.to_owned() }) {
            return;
        }
        if id == self.conversation {
            return;
        }
        // 裏で動いている会話は、動いたまま開く。進み具合がそのまま見える
        if self.chat_running(id) {
            self.leave(cx);
            if let Some(at) = self.background.iter().position(|c| c.conversation == id) {
                let mut conv = self.background.remove(at);
                // 入れ替えで出てくるのは、今作った空の会話
                let before = self.bot.clone();
                self.swap_conv(&mut conv);
                let bot = std::mem::replace(&mut self.bot, before);
                self.follow_chat_bot(bot, cx);
            }
            self.follow_bot(cx);
            self.save_index(cx);
            cx.notify();
            return;
        }
        let Some(info) = self.chats.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        // 並列で動いている会話は、終わるまで別ウィンドウで見る（ここで開くと、2 か所から書き換わる）
        if self
            .parallel
            .iter()
            .any(|p| !p.done && p.session.read(cx).conversation == id)
        {
            self.error = Some(
                format!(
                    "「{}」は並列で動いています。終わってから開けます",
                    info.title
                )
                .into(),
            );
            cx.notify();
            return;
        }
        // ペインで開いている会話は、そのペインで続ける（ここで開くと、2 か所から書き換わる）
        if self.chat_in_pane(id, cx) {
            self.error = Some(format!("「{}」はペインで開いています", info.title).into());
            cx.notify();
            return;
        }
        // 終わって残っている並列の会話は手放して、ここで続ける
        self.parallel
            .retain(|p| p.session.read(cx).conversation != id);
        let chat = match self.db.read(cx).store.setting(&chat_key(id)) {
            Ok(Some(text)) => serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()),
            Ok(None) => Err("保存した中身がありません".to_owned()),
            Err(e) => Err(e.to_string()),
        };
        let chat = match chat {
            Ok(chat) => chat,
            Err(error) => {
                self.error =
                    Some(format!("会話「{}」を開けませんでした: {error}", info.title).into());
                cx.notify();
                return;
            }
        };
        self.leave(cx);
        self.load_chat(&chat);
        // 途中で保存した会話に結果のないツールの呼び出しが残っていても、続きを送れるようにする
        self.settle();
        self.conversation = info.id.clone();
        self.follow_chat_bot(info.bot.clone(), cx);
        self.chat_task = info.task.map(|task| (task, info.title));
        self.saved_chat = self.chat_mark();
        self.follow_bot(cx);
        self.save_index(cx);
        cx.notify();
    }

    /// 保存してある会話を消す。
    pub fn delete_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DeleteChat { id: id.to_owned() }) {
            return;
        }
        // 裏で動いている会話を消すのは、ユーザーがその会話を止めること
        if let Some(at) = self.background.iter().position(|c| c.conversation == id) {
            let mut conv = self.background.remove(at);
            self.swap_conv(&mut conv);
            self.stop(cx);
            self.swap_conv(&mut conv);
        }
        if !self.remove_setting(&chat_key(id), cx) {
            return;
        }
        // ペインで開いている会話を消したら、そのペインは新しい会話になる
        if let Some(at) = self.guest_at(id, cx) {
            let guest = self.guests.remove(at);
            guest.session.update(cx, |g, cx| g.stop(cx));
        }
        self.chats.retain(|c| c.id != id);
        if id == self.conversation {
            self.stop(cx);
            self.reset_chat();
            self.saved_chat = self.chat_mark();
        }
        self.save_index(cx);
        self.sweep_files(cx);
        cx.notify();
    }

    /// あるタスクについての会話を開く。まだなければ、タスクを添えた新しい会話を始める。
    pub fn chat_about_task(&mut self, id: &str, title: SharedString, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::ChatAboutTask {
            id: id.to_owned(),
            title: title.clone(),
        }) {
            return;
        }
        if self.chat_task.as_ref().is_some_and(|(task, _)| task == id) {
            return;
        }
        let have = self
            .chats
            .iter()
            .find(|c| c.task.as_deref() == Some(id))
            .map(|c| c.id.clone());
        match have {
            Some(chat) => self.open_chat(&chat, cx),
            None => {
                self.clear(cx);
                self.chat_task = Some((id.to_owned(), title.clone()));
                self.attach_task(id, title, cx);
            }
        }
    }

    /// タスクを入力欄に添える。同じタスクは 1 つだけ。数では断らない。
    pub fn attach_task(&mut self, id: &str, title: SharedString, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::AttachTask {
            id: id.to_owned(),
            title: title.clone(),
        }) {
            return;
        }
        if self.attached.iter().any(|(have, _)| have == id) {
            return;
        }
        self.attached.push((id.to_owned(), title));
        cx.notify();
    }

    /// 添えたタスクを外す。
    pub fn detach_task(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DetachTask { id: id.to_owned() }) {
            return;
        }
        self.attached.retain(|(have, _)| have != id);
        cx.notify();
    }

    /// ワークスペースを入力欄に添える。同じワークスペースは 1 つだけ。数では断らない。
    pub fn attach_workspace(&mut self, id: &str, name: SharedString, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::AttachWorkspace {
            id: id.to_owned(),
            name: name.clone(),
        }) {
            return;
        }
        if self.attached_workspaces.iter().any(|(have, _)| have == id) {
            return;
        }
        self.attached_workspaces.push((id.to_owned(), name));
        cx.notify();
    }

    /// 添えたワークスペースを外す。
    pub fn detach_workspace(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DetachWorkspace { id: id.to_owned() }) {
            return;
        }
        self.attached_workspaces.retain(|(have, _)| have != id);
        cx.notify();
    }

    /// コメントを入力欄に添える。`name` はチップに出す本文の頭。同じコメントは 1 つだけ。数では断らない。
    pub fn attach_comment(&mut self, id: &str, name: SharedString, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::AttachComment {
            id: id.to_owned(),
            name: name.clone(),
        }) {
            return;
        }
        if self.attached_comments.iter().any(|(have, _)| have == id) {
            return;
        }
        self.attached_comments.push((id.to_owned(), name));
        cx.notify();
    }

    /// 添えたコメントを外す。
    pub fn detach_comment(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DetachComment { id: id.to_owned() }) {
            return;
        }
        self.attached_comments.retain(|(have, _)| have != id);
        cx.notify();
    }

    // ---- 添えたファイル ----

    /// 添えたファイルの置き場所。
    fn shelf(&self) -> Shelf {
        Shelf::new(self.config.files.clone())
    }

    /// 読み込み中のファイルがあるか。終わるまで送らない。
    pub fn files_loading(&self) -> bool {
        self.files.iter().any(|f| f.part.is_none())
    }

    /// 読み込み中の印を入力欄に出し、番号を返す。
    fn loading_file(&mut self, name: &str) -> u64 {
        let id = self.next_file;
        self.next_file += 1;
        self.files.push(AttachedFile {
            id,
            name: name.to_owned().into(),
            part: None,
        });
        id
    }

    /// 読み込みの結果を、添えたファイルに戻す。読めなければ外して、そのことを出す。
    fn file_loaded(&mut self, id: u64, result: Result<FilePart, String>, cx: &mut Context<Self>) {
        match result {
            Ok(part) => {
                if let Some(file) = self.files.iter_mut().find(|f| f.id == id) {
                    file.name = part.name.clone().into();
                    file.part = Some(part);
                }
                self.sweep_files(cx);
            }
            Err(error) => {
                self.files.retain(|f| f.id != id);
                self.add_error(error);
            }
        }
        cx.notify();
    }

    /// エラーを、前のエラーに続けて出す（いくつも同時に起きたとき、全部を出す）。
    fn add_error(&mut self, error: String) {
        self.error = Some(match self.error.take() {
            Some(before) => format!("{before}\n{error}").into(),
            None => error.into(),
        });
    }

    /// ファイルを入力欄に添える（ファイルを選ぶ、ドロップ、コピーしたファイルの貼り付け）。
    pub fn attach_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::AttachPaths {
            paths: paths.clone(),
        }) {
            return;
        }
        for path in paths {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let id = self.loading_file(&name);
            let shelf = self.shelf();
            let read = cx
                .background_executor()
                .spawn(async move { shelf.put_path(&path) });
            cx.spawn(async move |this, cx| {
                let result = read.await;
                // チャットがもうなければ、戻す先もない
                let _ = this.update(cx, |this, cx| this.file_loaded(id, result, cx));
            })
            .detach();
        }
        cx.notify();
    }

    /// 中身を入力欄に添える（貼り付けた画像）。
    pub fn attach_bytes(&mut self, name: &str, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::AttachBytes {
            name: name.to_owned(),
            bytes: bytes.clone(),
        }) {
            return;
        }
        let id = self.loading_file(name);
        let (shelf, name) = (self.shelf(), name.to_owned());
        let read = cx.background_executor().spawn(async move {
            shelf
                .put(&name, bytes)
                .map_err(|e| format!("「{name}」を添えられませんでした: {e}"))
        });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            // チャットがもうなければ、戻す先もない
            let _ = this.update(cx, |this, cx| this.file_loaded(id, result, cx));
        })
        .detach();
        cx.notify();
    }

    /// 送ったファイルを開こうとしたら、置いた中身がもうなかった。
    /// 送ったときに添えたタスクかワークスペースが、もうない。
    pub fn ref_gone(&mut self, kind: RefKind, name: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::RefGone {
            kind,
            name: name.to_owned(),
        }) {
            return;
        }
        self.error = Some(
            match kind {
                RefKind::Task => format!("タスク「{name}」は削除されています"),
                RefKind::Workspace => format!("ワークスペース「{name}」は削除されています"),
                RefKind::Comment => format!("コメント「{name}」は削除されています"),
            }
            .into(),
        );
        cx.notify();
    }

    pub fn file_gone(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::FileGone {
            name: name.to_owned(),
        }) {
            return;
        }
        self.error = Some(format!("「{name}」は、保存の上限を超えたので整理で消えました").into());
        cx.notify();
    }

    /// 添えたファイルを外す。
    pub fn detach_file(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::DetachFile { id }) {
            return;
        }
        self.files.retain(|f| f.id != id);
        cx.notify();
    }

    /// 添えたファイルの置き場所を整理する。保存した会話・今の会話・入力欄・並列の会話の
    /// どれからも使われていないものを消し、合計が上限を超えていれば古いものから消す。
    pub fn sweep_files(&mut self, cx: &mut Context<Self>) {
        // 読み込み中のファイルは、置いたあとで入力欄に戻るまで印がない。読み込み終わってから整理する
        if self.worker || self.files_loading() {
            return;
        }
        let mut keep: HashSet<String> = HashSet::new();
        let mut pinned: HashSet<String> = HashSet::new();
        let mut errors = Vec::new();
        {
            let store = &self.db.read(cx).store;
            for chat in &self.chats {
                match store.setting(&chat_key(&chat.id)) {
                    Ok(Some(text)) => keep.extend(hashes_in(&text)),
                    Ok(None) => {}
                    Err(e) => errors.push(format!("会話「{}」: {e}", chat.title)),
                }
            }
        }
        let mut pin = |turns: &[Turn], files: &[AttachedFile]| {
            for turn in turns {
                if let Turn::Files(parts) = turn {
                    pinned.extend(parts.iter().map(|p| p.hash.clone()));
                }
            }
            pinned.extend(
                files
                    .iter()
                    .filter_map(|f| Some(f.part.as_ref()?.hash.clone())),
            );
        };
        pin(&self.turns, &self.files);
        pin(&self.held_turns, &[]);
        for queued in &self.queued {
            pin(&[], &queued.files);
        }
        for parallel in &self.parallel {
            let worker = parallel.session.read(cx);
            pin(&worker.turns, &worker.files);
        }
        for guest in &self.guests {
            let guest = guest.session.read(cx);
            pin(&guest.turns, &guest.files);
            for queued in &guest.queued {
                pin(&[], &queued.files);
            }
        }
        for conv in &self.background {
            pin(&conv.turns, &[]);
            pin(&conv.held_turns, &[]);
            for queued in &conv.queued {
                pin(&[], &queued.files);
            }
        }
        pinned.extend(self.sending_files.iter().cloned());
        for conv in &self.background {
            pinned.extend(conv.sending_files.iter().cloned());
        }
        pinned.remove("");
        if !errors.is_empty() {
            // 読めなかった会話のファイルを消してしまわないよう、整理しない
            self.add_error(format!(
                "添えたファイルを整理できませんでした（会話を読めません）: {}",
                errors.join(" / ")
            ));
            return;
        }
        let shelf = self.shelf();
        if let Err(error) = shelf.sweep(&keep, &pinned) {
            self.add_error(error);
        }
    }

    /// 添えたタスク `attached`・ワークスペース `workspaces`・コメント `comments` の中身を読み、発言に添える文と、
    /// 会話に出す印を返す。読めないものがあれば、何が読めなかったかを返す。
    fn read_attached(
        &self,
        attached: &[(String, SharedString)],
        workspaces: &[(String, SharedString)],
        comments: &[(String, SharedString)],
        cx: &mut Context<Self>,
    ) -> Result<(String, Vec<ShownRef>), String> {
        let mut extra = String::new();
        let mut refs = Vec::new();
        for (id, title) in attached {
            let read = self.db.update(cx, |db, _| {
                tools::execute(
                    &mut db.store,
                    None,
                    "get_task",
                    &serde_json::json!({"id": id}),
                )
            });
            match read {
                Ok(task) => {
                    extra.push_str(&format!("\n\n[添えたタスク「{title}」]\n{task}"));
                    refs.push(ShownRef {
                        kind: RefKind::Task,
                        id: id.clone(),
                        name: title.clone(),
                    });
                }
                Err(error) => {
                    return Err(format!(
                        "添えたタスク「{title}」を読めませんでした: {error}"
                    ))
                }
            }
        }
        // 添えたワークスペースは、サブワークスペースとタスクの一覧ごと渡す（多いときは一部と件数）
        for (id, name) in workspaces {
            match tools::workspace_context(&self.db.read(cx).store, id, false) {
                Ok(context) => {
                    extra.push_str(&format!("\n\n[添えたワークスペース「{name}」]\n{context}"));
                    refs.push(ShownRef {
                        kind: RefKind::Workspace,
                        id: id.clone(),
                        name: name.clone(),
                    });
                }
                Err(error) => {
                    return Err(format!(
                        "添えたワークスペース「{name}」を読めませんでした: {error}"
                    ))
                }
            }
        }
        // 添えたコメントは、本文・書いた人・時刻と、所属のタスクを渡す
        for (id, name) in comments {
            match tools::comment_context(&self.db.read(cx).store, id) {
                Ok(context) => {
                    extra.push_str(&format!("\n\n[添えたコメント「{name}」]\n{context}"));
                    refs.push(ShownRef {
                        kind: RefKind::Comment,
                        id: id.clone(),
                        name: name.clone(),
                    });
                }
                Err(error) => {
                    return Err(format!(
                        "添えたコメント「{name}」を読めませんでした: {error}"
                    ))
                }
            }
        }
        Ok((extra, refs))
    }

    /// 送信する。`place` は、ユーザーが今開いている場所の説明。
    pub fn send(&mut self, text: &str, place: String, cx: &mut Context<Self>) -> bool {
        if self.is_mirror() {
            // 送れるかは、送る前にここでも確かめる（送れないときは入力欄を消さない）
            let text = text.trim();
            let locked = !self.db.read(cx).unlocked && !self.routine && self.ask_note.is_none();
            if (text.is_empty() && self.files.is_empty()) || locked || self.files_loading() {
                return false;
            }
            return self.ask_owner(cx, || Cmd::Send {
                text: text.to_owned(),
                place,
            });
        }
        self.send_shown(text, place, None, cx)
    }

    /// 送った発言（添えたもの・ファイル・発言）を、会話に出す。出した最初の行と最後の行（`items` の位置）を返す。
    fn show_sent(
        &mut self,
        text: &str,
        refs: Vec<ShownRef>,
        files: Vec<ShownFile>,
    ) -> Option<(usize, usize)> {
        // 日時の区切りは、一緒に送ったもの（添えたもの・ファイル・発言）の最初の前に出す
        let first = self.items.len();
        if !refs.is_empty() {
            self.items.push(Item::Refs(refs));
        }
        if !files.is_empty() {
            self.items.push(Item::Files(files));
        }
        if !text.is_empty() {
            self.items.push(Item::User(text.to_owned().into()));
        }
        if self.items.len() == first {
            return None;
        }
        self.item_times.insert(first, malakt_core::now_ms());
        Some((first, self.items.len() - 1))
    }

    /// 考え中に送った発言を、送った瞬間に会話へ出す。bot に渡すのは、ツールの実行の合間か答え終わってから。
    /// 添えたものが読めなければ、出さずに `Err`。自動の実行の間は、会話の中身を出さないので出さない。
    fn show_waiting(
        &mut self,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Result<Option<(usize, usize)>, String> {
        if self.auto {
            return Ok(None);
        }
        let (_, refs) = self.read_attached(
            &self.attached.clone(),
            &self.attached_workspaces.clone(),
            &self.attached_comments.clone(),
            cx,
        )?;
        let files = self
            .files
            .iter()
            .filter_map(|f| f.part.as_ref())
            .map(shown_file)
            .collect();
        Ok(self.show_sent(text, refs, files))
    }

    /// `shown` は、考え中に送って、もう会話に出してある発言（[`Queued::shown`]）。出してあれば、もう一度は出さない。
    fn send_shown(
        &mut self,
        text: &str,
        place: String,
        shown: Option<(usize, usize)>,
        cx: &mut Context<Self>,
    ) -> bool {
        let text = text.trim().to_owned();
        // ロックしている間に送れるのは、アプリが時刻どおりに始めるルーティンだけ
        // ほかの bot に頼まれた指示も、頼んだ bot が動いているなら送る
        let locked = !self.db.read(cx).unlocked && !self.routine && self.ask_note.is_none();
        if (text.is_empty() && self.files.is_empty()) || locked {
            return false;
        }
        // 読み込み中のファイルがあれば、読み込み終わるまで送らない
        if self.files_loading() {
            return false;
        }
        // 「ストップ」は、答え終わるのを待たずにすぐ止める
        if self.busy && self.files.is_empty() && is_stop(&text) {
            let at = self.items.len();
            self.items.push(Item::User(text.into()));
            self.item_times.insert(at, malakt_core::now_ms());
            self.stop(cx);
            // 自動の処理や自分で打ったコマンドを止めたときも、止めたことを会話に出す
            if !matches!(self.items.last(), Some(Item::Notice(_))) {
                self.items.push(Item::Notice("中止しました。".into()));
            }
            cx.notify();
            return true;
        }
        // 考え中でも送れる。すぐ止めるか、今の会話の続きか、並列の別の会話かを振り分ける
        if self.busy && self.routes_sends() {
            // 「↑別スレッドがいいな」は送らずに、直前に送った発言の振り分けを直す
            if self.files.is_empty() {
                if let Some(to) = reroute(&text) {
                    if self.move_last(to, None, cx) {
                        cx.notify();
                        return true;
                    }
                }
            }
            // 送った発言は、すぐ会話に出す。続きにするか並列にするかは、出したあとで決める
            let shown = match shown {
                Some(shown) => Some(shown),
                None => match self.show_waiting(&text, cx) {
                    Ok(shown) => shown,
                    Err(error) => {
                        self.error = Some(error.into());
                        cx.notify();
                        return false;
                    }
                },
            };
            self.sent_seq += 1;
            let queued = Queued {
                seq: self.sent_seq,
                text,
                place,
                attached: std::mem::take(&mut self.attached),
                attached_workspaces: std::mem::take(&mut self.attached_workspaces),
                attached_comments: std::mem::take(&mut self.attached_comments),
                files: std::mem::take(&mut self.files),
                shown,
            };
            // bot が答え終わって残りの並列の作業を待っているだけなら、振り分けずに続きとしてすぐ渡す
            // 自動の処理やシェルのコマンドの間、Cursor のときは、終わるのを待って送る
            if self.agent_wait.waiting
                || self.auto
                || self.own_command
                || self.provider == Provider::Cursor
            {
                self.queued.push(queued);
                self.agent_wait.poke();
            } else {
                self.route(queued, cx);
            }
            cx.notify();
            return true;
        }
        // 並列の会話に別ウィンドウから送った指示は、その会話の続きとして待つ
        if self.busy {
            let shown = match shown {
                Some(shown) => Some(shown),
                None => match self.show_waiting(&text, cx) {
                    Ok(shown) => shown,
                    Err(error) => {
                        self.error = Some(error.into());
                        cx.notify();
                        return false;
                    }
                },
            };
            self.sent_seq += 1;
            self.queued.push(Queued {
                seq: self.sent_seq,
                text,
                place,
                attached: std::mem::take(&mut self.attached),
                attached_workspaces: std::mem::take(&mut self.attached_workspaces),
                attached_comments: std::mem::take(&mut self.attached_comments),
                files: std::mem::take(&mut self.files),
                shown,
            });
            self.agent_wait.poke();
            cx.notify();
            return true;
        }
        // 添えたタスクとワークスペースの中身を読む。読めないものがあれば、送らずにそのことを出す
        let (extra, refs) = match self.read_attached(
            &self.attached.clone(),
            &self.attached_workspaces.clone(),
            &self.attached_comments.clone(),
            cx,
        ) {
            Ok(read) => read,
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
                return false;
            }
        };
        self.attached.clear();
        self.attached_workspaces.clear();
        self.attached_comments.clear();
        let parts: Vec<FilePart> = std::mem::take(&mut self.files)
            .into_iter()
            .filter_map(|f| f.part)
            .collect();
        self.sending_files = parts.iter().map(|p| p.hash.clone()).collect();
        self.busy = true;
        self.busy_since = Some(malakt_core::now_ms());
        self.error = None;
        // 考え中に送った発言は、送ったときにもう出してある
        if shown.is_none() {
            self.show_sent(&text, refs, parts.iter().map(shown_file).collect());
        }
        let conv = self.conversation.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            let result = Self::run(&this, text, extra, parts, place, cx).await;
            let _ = this.update(cx, |this, cx| {
                if let Err(error) = result {
                    this.items.push(Item::Error(error.into()));
                }
                this.finish();
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    /// 止める。実行中のコマンドも強制終了する。
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::Stop) {
            return;
        }
        // シェルに自分で打ったコマンドは、打ったあとで会話を切り替えていても止められる
        if !self.busy {
            if let Some(at) = self.own_behind() {
                if let Some(handle) = self.background[at].running.take() {
                    match handle.kill() {
                        Ok(()) => self.push_shell(LineKind::Info, "強制終了しました"),
                        Err(e) => {
                            self.push_shell(
                                LineKind::Err,
                                &format!("強制終了できませんでした: {e}"),
                            );
                            self.error =
                                Some(format!("コマンドを強制終了できませんでした: {e}").into());
                        }
                    }
                }
                cx.notify();
                return;
            }
        }
        // 会話に出したけれど、bot がまだ読んでいない発言は、止めたので送らない。「未送信」を出し、次のメッセージで bot に知らせる
        for queued in std::mem::take(&mut self.queued) {
            if let Some((_, last)) = queued.shown {
                self.unread.insert(last);
            }
        }
        let killed = self.kill_command() | self.kill_agents();
        // 自分で打ったコマンドは、止まればそのまま終わる。チャットには何も書かない
        if !self.busy || self.own_command {
            if killed {
                cx.notify();
            }
            return;
        }
        // 書き直してまだ送っていない発言は、止めたあとで勝手に送らず、次のメッセージに添える
        let edits = std::mem::take(&mut self.edits);
        for edit in edits {
            self.reaction_notes.push((
                // リアクションの位置ではないので、リアクションを外しても消えない番号にする
                usize::MAX,
                format!(
                    "ユーザーが、前に送った発言「{}」を「{}」に書き直しました。",
                    clip_chars(&edit.old, MAX_EDIT_OLD_CHARS),
                    edit.new
                ),
            ));
        }
        // タスクを捨てると、待っているところで止まる
        self.task = None;
        // 止めたことは、次のメッセージで AI に知らせる。止めた依頼と、そこまでに読んだ中身や
        // ツールの結果は会話に残っているので、AI は次の返事でそれを読んで答えられる
        if !self.auto && !self.reaction_notes.iter().any(|(_, n)| n == STOPPED_NOTE) {
            self.reaction_notes.push((usize::MAX, STOPPED_NOTE.into()));
        }
        if self.auto {
            // 自動の実行は、会話に何も残さない
            self.auto_error = Some("中止しました".into());
            self.finish();
            cx.notify();
            return;
        }
        let since = self.busy_since;
        self.keep_written();
        self.finish();
        let now = malakt_core::now_ms();
        for item in &mut self.items {
            match item {
                Item::Tool { state, .. } if *state == ToolState::Running => {
                    *state = ToolState::Failed("中止しました".into());
                }
                Item::Agents(batch) => {
                    for job in &mut batch.jobs {
                        if matches!(job.state, JobState::Waiting | JobState::Running) {
                            job.state = JobState::Failed("中止しました".into());
                            job.ended = job.started.map(|_| now);
                        }
                    }
                }
                _ => {}
            }
        }
        for span in self.tool_spans.values_mut() {
            span.1.get_or_insert(now);
        }
        self.items.push(Item::Notice(
            stopped_notice(since.map(|at| now - at)).into(),
        ));
        cx.notify();
    }

    /// 続きとして待っている発言を、ツールの実行の合間に今の会話へ差し込む。
    /// AI は次の返事でその発言を読むので、していることの向きをその場で変えられる。
    ///
    /// 添えたタスク・ワークスペース・ファイルも一緒に差し込む。リンクのある発言は、返した位置
    /// （`turns` の位置と発言）のリンクの中身を、次に AI に聞く前に取ってきて添える（[`Self::add_sources`]）。
    /// 添えたものが読めない発言は、答え終わってから送り、そのとき読めなかったことを出す。
    /// それより後ろの発言も、順番を保つために待つ。差し込んだものがなければ `None`。
    fn steer(&mut self, cx: &mut Context<Self>) -> Option<Vec<(usize, String)>> {
        if self.auto || self.own_command {
            return None;
        }
        let mut steered = false;
        let mut links = Vec::new();
        while let Some(next) = self.queued.first() {
            let (attached, workspaces, comments) = (
                next.attached.clone(),
                next.attached_workspaces.clone(),
                next.attached_comments.clone(),
            );
            let Ok((extra, refs)) = self.read_attached(&attached, &workspaces, &comments, cx)
            else {
                break;
            };
            let queued = self.queued.remove(0);
            let parts: Vec<FilePart> = queued.files.into_iter().filter_map(|f| f.part).collect();
            // 送ったときに会話へ出してある発言は、もう出さない
            if queued.shown.is_none() {
                self.show_sent(&queued.text, refs, parts.iter().map(shown_file).collect());
            }
            if !parts.is_empty() {
                self.sending_files
                    .extend(parts.iter().map(|p| p.hash.clone()));
                self.turns.push(Turn::Files(parts));
            }
            self.turns
                .push(Turn::User(format!("{}{extra}", queued.text)));
            if !find_sources(&queued.text).is_empty() {
                links.push((self.turns.len() - 1, queued.text));
            }
            steered = true;
        }
        // 書き直した発言も、同じように差し込む
        for edit in std::mem::take(&mut self.edits) {
            let note = edit.note();
            self.turns.push(Turn::User(edit.new.clone() + &note));
            if !find_sources(&edit.new).is_empty() {
                links.push((self.turns.len() - 1, edit.new));
            }
            steered = true;
        }
        steered.then_some(links)
    }

    /// 会話の `at` 番目の発言 `text` にある GitHub や Slack のリンクの中身を取ってきて、その発言に添える。
    /// 取れなかったリンクは、そのことを会話に出し、AI にも伝える。
    async fn add_sources(
        this: &Live,
        config: &AiConfig,
        at: usize,
        text: &str,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        for link in find_sources(text) {
            let (added, failed) = match Self::fetch(this, config, &link, cx).await {
                Ok(content) => (format!("\n\n[{} の中身]\n{content}", link.url()), None),
                Err(error) => {
                    let note = format!("{} を取得できませんでした: {error}", link.url());
                    (format!("\n\n[{note}]"), Some(note))
                }
            };
            this.update(cx, |s, cx| {
                if let Some(Turn::User(message)) = s.turns.get_mut(at) {
                    message.push_str(&added);
                }
                if let Some(note) = failed {
                    s.items.push(Item::Error(note.into()));
                    cx.notify();
                }
            })
            .map_err(gone)?;
        }
        Ok(())
    }

    /// 実行中のコマンドを強制終了する。
    fn kill_command(&mut self) -> bool {
        let Some(handle) = self.running.take() else {
            return false;
        };
        match handle.kill() {
            Ok(()) => self.push_shell(LineKind::Info, "強制終了しました"),
            Err(e) => {
                self.push_shell(LineKind::Err, &format!("強制終了できませんでした: {e}"));
                self.error = Some(format!("コマンドを強制終了できませんでした: {e}").into());
            }
        }
        true
    }

    /// 並列で頼んだエージェントのコマンドを、まとめて強制終了する。
    fn kill_agents(&mut self) -> bool {
        // 結果を待っている作業も捨てる。止めたあとに届いた結果を、次の発言で bot に渡さない
        let waited = self.agent_wait.left > 0;
        self.agent_wait.clear();
        let handles = std::mem::take(&mut self.agent_handles);
        let mut failed: Vec<String> = Vec::new();
        for handle in &handles {
            if let Err(e) = handle.kill() {
                failed.push(e.to_string());
            }
        }
        if !failed.is_empty() {
            let text = format!(
                "エージェントのコマンドを強制終了できませんでした: {}",
                failed.join("、")
            );
            self.push_shell(LineKind::Err, &text);
            self.error = Some(text.into());
        }
        waited || !handles.is_empty()
    }

    /// 結果のないツールの呼び出しに、中止の結果を付ける。
    /// 付けないと、次に送るときに API が会話を受け付けない。
    fn settle(&mut self) {
        let mut answered: Vec<&str> = Vec::new();
        let mut open: Vec<(String, String)> = Vec::new();
        for turn in &self.turns {
            match turn {
                Turn::Tool { id, .. } => answered.push(id),
                Turn::Assistant { calls, .. } => {
                    open.extend(calls.iter().map(|c| (c.id.clone(), c.name.clone())))
                }
                Turn::User(_) | Turn::Files(_) => {}
            }
        }
        open.retain(|(id, _)| !answered.contains(&id.as_str()));
        for (id, name) in open {
            self.turns.push(Turn::Tool {
                id,
                name,
                output: "ユーザーが中止しました".into(),
                is_error: true,
            });
        }
    }

    /// 確認に答える。
    pub fn answer(&mut self, decision: Decision, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::Answer { decision }) {
            return;
        }
        let Some(pending) = self.pending.take() else {
            return;
        };
        if decision == Decision::AllowAlways && !self.allowed.contains(&pending.tool) {
            self.allowed.push(pending.tool.clone());
        }
        // 待っている側がもう止まっていれば、答えは要らない
        let _ = pending.answer.try_send(decision);
        cx.notify();
    }

    /// AI のタブ（コマンドの出力）がどこかで見えているか。見えていなければ、出力のたびに描き直さない。
    fn shell_seen(&self, cx: &App) -> bool {
        self.shell_place != ShellPlace::Closed
            && cx
                .try_global::<crate::term::SharedTerms>()
                .is_none_or(|terms| terms.0.read(cx).active.is_none())
    }

    fn push_shell(&mut self, kind: LineKind, text: &str) {
        // 色は出力の間だけ引き継ぐ。コマンドや知らせの行で元に戻す
        if !matches!(kind, LineKind::Out | LineKind::Err) {
            self.ansi = ansi::State::default();
        }
        let (text, spans) = ansi::parse(text, &mut self.ansi);
        self.shell_rev += 1;
        self.shell.push(ShellLine {
            kind,
            text: text.into(),
            spans,
        });
        // 1 行ごとに前を詰めると、行が足されるたびに残りの行を全部動かすことになる。
        // 上限を少し超えるまで待ち、まとめて捨てる
        if self.shell.len() > MAX_SHELL_LINES + MAX_SHELL_LINES / 4 {
            let extra = self.shell.len() - MAX_SHELL_LINES;
            self.shell.drain(..extra);
            self.shell_dropped += extra;
        }
    }

    /// シェルの表示を消す（Ctrl+L）。実行中のコマンドはそのまま。
    pub fn clear_shell(&mut self, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::ClearShell) {
            return;
        }
        self.shell_dropped += self.shell.len();
        self.shell.clear();
        self.shell_rev += 1;
        cx.notify();
    }

    /// プロンプトに出す今の場所。ホームは `~` にする。
    pub fn cwd_label(&self) -> String {
        match dirs::home_dir() {
            Some(home) => match self.cwd.strip_prefix(&home) {
                Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
                Ok(rest) => format!("~/{}", rest.display()).replace('\\', "/"),
                Err(_) => self.cwd.display().to_string(),
            },
            None => self.cwd.display().to_string(),
        }
    }

    /// シェルに自分で入力したコマンドを実行する。AI が動いている間は実行しない。
    pub fn run_user_command(&mut self, command: &str, cx: &mut Context<Self>) -> bool {
        let command = command.trim().to_owned();
        if self.busy
            || self.own_behind().is_some()
            || command.is_empty()
            || !self.db.read(cx).unlocked
        {
            return false;
        }
        if self.ask_owner(cx, || Cmd::RunUserCommand {
            command: command.clone(),
        }) {
            return true;
        }
        if self.history.last().map(|h| h.as_ref()) != Some(command.as_str()) {
            self.history.push(command.clone().into());
            if self.history.len() > MAX_HISTORY {
                self.history.remove(0);
            }
        }
        self.busy = true;
        self.busy_since = Some(malakt_core::now_ms());
        self.own_command = true;
        let shell = crate::term::ai_shell(cx);
        // コマンドは打ったときの会話と一緒に動く。会話を切り替えても、その会話の実行として終わる
        let conv = self.conversation.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let this = Live::at(this, conv);
            // 起動できなかったことは、シェルに出ている
            // ユーザーが打ったコマンドなので、bot のものにはしない
            let _ = Self::shell_line(&this, &command, &shell, false, cx).await;
            // チャットがなくなっていれば、知らせる先もない
            let _ = this.update(cx, |this, cx| {
                this.finish();
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    /// シェルの 1 行を、`shell` で今の場所で実行する。`cd` はシェルの場所を変える。
    /// `by_bot` のとき（AI が動かすコマンド）は、そこからこのアプリを変えたことを、この会話の bot の
    /// ものにする（[`crate::mcp::ENV_BOT`]）。
    async fn shell_line(
        this: &Live,
        command: &str,
        shell: &Shell,
        by_bot: bool,
        cx: &mut AsyncApp,
    ) -> std::io::Result<Output> {
        let dropped = || std::io::Error::other("チャットが閉じられました");
        let (cwd, ai_shell, bot) = this
            .read_with(cx, |s, cx| {
                let bot = by_bot.then(|| s.bot_env(cx)).flatten();
                (s.cwd.clone(), crate::term::ai_shell(cx), bot)
            })
            .map_err(|_| dropped())?;
        // WSL の中の場所は、アプリからは移れない。`cd` もシェルに任せる
        if let Some(target) = cd_target(command).filter(|_| !shell.is_wsl()) {
            let next = resolve_dir(&cwd, target);
            let moved = next.as_ref().is_ok_and(|dir| dir.is_dir());
            let mut output = Output {
                code: Some(if moved { 0 } else { 1 }),
                ..Output::default()
            };
            this.update(cx, |s, cx| {
                s.push_shell(LineKind::Command, &format!("{} {command}", shell.mark()));
                match next {
                    Ok(dir) if moved => {
                        output.all = format!("今の場所: {}", dir.display());
                        s.cwd = dir;
                    }
                    _ => {
                        output.all = format!("cd: {target}: フォルダが見つかりません");
                        s.push_shell(LineKind::Err, &output.all.clone());
                    }
                }
                cx.notify();
            })
            .map_err(|_| dropped())?;
            return Ok(output);
        }
        let mut spec = shell.spec(command);
        spec.cwd = Some(cwd);
        // AI のタブと違うシェル（開いているターミナルのタブのシェル）なら、どのシェルかを出す
        if *shell != ai_shell {
            spec.mark = format!("[{}] {}", shell.label(), shell.mark());
        }
        // シェルから起動した Claude Code などが、このアプリのコマンドとデータを見つけられるようにする
        spec.env.extend(crate::mcp::shell_env());
        spec.env.extend(bot);
        Self::run_command(this, spec, cx).await
    }

    /// `add_comment` に `session_id` があれば、このチャットで頼んだ会話を探して引数に入れる。
    fn comment_with_run(&self, name: &str, args: &Value) -> Result<Option<Value>, String> {
        let id = args
            .get("session_id")
            .and_then(Value::as_str)
            .map(str::trim);
        let Some(id) = id.filter(|id| name == "add_comment" && !id.is_empty()) else {
            return Ok(None);
        };
        let run = self.items.iter().find_map(|item| match item {
            Item::Agent(run) | Item::AgentTalk { run, .. } if run.id == id => Some(run),
            Item::Agents(batch) => batch
                .jobs
                .iter()
                .find_map(|job| job.run.as_ref().filter(|run| run.id == id)),
            _ => None,
        });
        let Some(run) = run else {
            return Err(format!(
                "session_id {id} の会話が、このチャットにありません。run_agent の結果の session_id を渡してください"
            ));
        };
        let mut args = args.clone();
        args[tools::AGENT_RUN_ARG] = serde_json::json!(run);
        Ok(Some(args))
    }

    /// エージェントの CLI に頼む 1 回分（`run_agent` の引数）を、動かせる形にする。
    fn plan_agent(&self, args: &Value, cx: &App) -> Result<AgentPlan, String> {
        use malakt_ai::agent::{self, Cli};
        let text = |key: &str| {
            args.get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
        };
        let Some(cli) = text("agent").and_then(Cli::from_key) else {
            let known: Vec<&str> = Cli::ALL.iter().map(|c| c.key()).collect();
            return Err(format!(
                "agent は {} のどれかにしてください",
                known.join("・")
            ));
        };
        let Some(prompt) = text("prompt") else {
            return Err("prompt が必要です".into());
        };
        let (session, resume) = match text("session_id") {
            Some(id) if agent::is_session(id) => (Some(id.to_owned()), true),
            Some(id) => return Err(format!("session_id が会話の ID の形ではありません: {id}")),
            None => (cli.names_session().then(agent::new_session), false),
        };
        let (cwd, shell) = (self.cwd.clone(), self.turn_shell.clone());
        // WSL の中の場所は、アプリからは移れない。シェルに `cd` させる
        let (dir, inner) = match text("dir") {
            Some(dir) if shell.is_wsl() => (cwd, Some(dir.to_owned())),
            Some(dir) => match resolve_dir(&cwd, dir) {
                Ok(path) if path.is_dir() => (path, None),
                _ => return Err(format!("フォルダーが見つかりません: {dir}")),
            },
            None => (cwd, None),
        };
        // CLI は bot の最初の指示を読まないので、新しい会話では、bot のインストラクションと
        // ルールを頼む文に添える。続きの会話には、最初に添えたものが残っている
        let brief = if resume {
            String::new()
        } else {
            self.agent_brief(cx)?
        };
        let run = agent::Run {
            cli,
            program: self
                .agent_program
                .clone()
                .unwrap_or_else(|| cli.program().to_owned()),
            session,
            resume,
            prompt: format!("{prompt}{brief}"),
            options: text("options").unwrap_or_default().to_owned(),
            inner_dir: inner.clone(),
        };
        let mut spec = agent::spec(&shell, &run);
        spec.cwd = Some(dir.clone());
        if shell != crate::term::ai_shell(cx) {
            spec.mark = format!("[{}] {}", shell.label(), shell.mark());
        }
        // エージェントが、このアプリのコマンドとデータを見つけられるようにする。エージェントが MCP や
        // コマンドでこのアプリを変えたら、頼んだ bot のものにする
        spec.env.extend(crate::mcp::shell_env());
        spec.env.extend(self.bot_env(cx));
        Ok(AgentPlan {
            asked: prompt.to_owned(),
            cli,
            run,
            spec,
            shell,
            dir,
            inner,
        })
    }

    /// エージェントの CLI に作業を頼み（`claude -p` など）、結果を返す。会話の ID をチャットに残す。
    async fn ask_agent(this: &Live, args: &Value, cx: &mut AsyncApp) -> Result<String, String> {
        use malakt_ai::agent;
        let gone = |_| "チャットが閉じられました".to_owned();
        let plan = this
            .read_with(cx, |s, cx| s.plan_agent(args, cx))
            .map_err(gone)??;
        let cli = plan.cli;
        // 起動の前に、会話の続きを開くための情報を控える。途中で止まっても、そこから再開できる。
        // 会話の ID を CLI が決めるものは、終わってから控える
        let early = match &plan.run.session {
            Some(session) => {
                let run = plan.agent_run(session);
                let at = this
                    .update(cx, |s, cx| {
                        s.items.push(Item::AgentTalk {
                            run,
                            prompt: plan.asked.clone().into(),
                            reply: "".into(),
                        });
                        cx.notify();
                        s.items.len() - 1
                    })
                    .map_err(gone)?;
                Some(at)
            }
            None => None,
        };
        // 控えたやりとりに、返事か失敗を書く
        let answer = |text: String, cx: &mut AsyncApp| {
            let Some(at) = early else {
                return Ok(false);
            };
            this.update(cx, |s, cx| {
                if let Some(Item::AgentTalk { reply, .. }) = s.items.get_mut(at) {
                    *reply = clip_tail(&text, MAX_TOOL_OUTPUT_CHARS).into();
                }
                cx.notify();
                true
            })
        };
        let output = match Self::run_command(this, plan.spec.clone(), cx).await {
            Ok(output) => output,
            Err(e) => {
                let why = format!("{} を起動できませんでした: {e}", plan.run.program);
                answer(why.clone(), cx).map_err(gone)?;
                return Err(why);
            }
        };
        let code = output
            .code
            .map_or("なし（強制終了）".to_owned(), |c| c.to_string());
        if output.code != Some(0) {
            let mut text = format!("{}\n{}", agent::exit_text(output.code), output.all);
            answer(text.clone(), cx).map_err(gone)?;
            // 途中で終わった会話も、bot が session_id で続きを頼める
            let session = plan
                .run
                .session
                .clone()
                .or_else(|| agent::outcome(cli, &output.stdout, &output.all).session);
            if let Some(session) = session {
                text = format!("{}\nsession_id: {session}", text.trim_end());
            }
            return Ok(text);
        }
        let read = agent::outcome(cli, &output.stdout, &output.all);
        let Some(session) = plan.run.session.clone().or(read.session) else {
            // 会話の ID が分からないと、続きを開けない。結果は返す
            this.update(cx, |s, cx| {
                s.items.push(Item::Error(
                    format!(
                        "{} の出力から会話の ID を読めませんでした。この会話は、ボタンからは続けられません。",
                        cli.label()
                    )
                    .into(),
                ));
                cx.notify();
            })
            .map_err(gone)?;
            return Ok(format!("終了コード: {code}\n{}", read.text));
        };
        let reply = read.text.trim().to_owned();
        if answer(reply.clone(), cx).map_err(gone)? {
            return Ok(format!(
                "終了コード: {code}\n{}\nsession_id: {session}",
                read.text.trim_end()
            ));
        }
        this.update(cx, |s, cx| {
            // やりとりは 1 往復ずつ残す。会話の続きを開くチップは、その会話の最後のものに出る
            s.items.push(Item::AgentTalk {
                run: plan.agent_run(&session),
                prompt: plan.asked.clone().into(),
                reply: clip_tail(&reply, MAX_TOOL_OUTPUT_CHARS).into(),
            });
            cx.notify();
        })
        .map_err(gone)?;
        Ok(format!(
            "終了コード: {code}\n{}\nsession_id: {session}",
            read.text.trim_end()
        ))
    }

    // ---- 並列で頼む作業（run_agents） ----

    /// AI のデータの書き込みを、まとめて元に戻す 1 つの段として実行する。1 つでも失敗したら、
    /// それまでの分を元に戻して、失敗を返す。
    fn write_tools(
        &mut self,
        calls: &[(&str, Value)],
        cx: &mut Context<Self>,
    ) -> Result<Vec<String>, String> {
        // ユーザーが作って、まだ整えていないタスク
        let waiting: Vec<String> = task_links(&self.db.read(cx).store)
            .map(|all| {
                self.new_tasks(all)
                    .into_iter()
                    .map(|t| t.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        // 並列の作業の結果も、この会話の bot が書いたものにする
        let base = malakt_core::Actor::ai(self.provider.label(), None);
        let actor = self.bot_actor(base, cx);
        let result = self.db.update(cx, |db, cx| {
            let store = &mut db.store;
            // 自分が登録されていれば、コメントの書き手にする
            let author = store
                .people()
                .ok()
                .and_then(|p| p.into_iter().find(|p| p.is_self))
                .map(|p| p.id);
            let result = (|| {
                store.undo_mark().map_err(|e| e.to_string())?;
                let mut done = Vec::new();
                let mut failed = None;
                for (name, args) in calls {
                    let made = store.acting(actor.clone(), |store| {
                        tools::execute(store, author.as_deref(), name, args)
                    });
                    match made {
                        Ok(text) => done.push(text),
                        Err(e) => {
                            failed = Some(e);
                            break;
                        }
                    }
                }
                store.undo_mark().map_err(|e| e.to_string())?;
                match failed {
                    Some(e) if done.is_empty() => Err(e),
                    Some(e) => match store.undo() {
                        Ok(_) => Err(e),
                        Err(back) => Err(format!(
                            "{e}（途中までの {} 件を元に戻せませんでした: {back}）",
                            done.len()
                        )),
                    },
                    None => Ok(done),
                }
            })();
            cx.notify();
            result
        });
        self.absorb(&waiting, cx);
        // AI が書いたコメントは、もう見たものにする
        if self.comment_mark.is_some() {
            self.comment_mark = comment_mark(&self.db.read(cx).store);
        }
        result
    }

    /// 並列で頼む作業を確かめ、タスクのない作業にタスクを作って、進み具合をチャットに出す。
    /// 1 つでも始められない作業があれば、何も作らず、全部の理由を返す。
    fn begin_agents(
        &mut self,
        args: &Value,
        cx: &mut Context<Self>,
    ) -> Result<(String, Vec<AgentPlan>), String> {
        let jobs = malakt_ai::agent::jobs(args)?;
        let text = |key: &str| {
            args.get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
        };
        let (parent, workspace) = (text("parent_id"), text("workspace_id"));
        let mut plans = Vec::new();
        let mut bad: Vec<String> = Vec::new();
        let mut new_in = workspace.map(str::to_owned);
        {
            let store = &self.db.read(cx).store;
            for job in &jobs {
                match self.plan_agent(&job.args(), cx) {
                    Ok(plan) => plans.push(plan),
                    Err(e) => bad.push(format!("「{}」: {e}", job.title)),
                }
                if let Some(id) = job.task_id.as_deref().filter(|id| store.task(id).is_err()) {
                    bad.push(format!(
                        "「{}」: task_id {id} のタスクがありません",
                        job.title
                    ));
                }
            }
            if jobs.iter().any(|job| job.task_id.is_none()) {
                match parent.map(|id| (id, store.task(id))) {
                    Some((id, Err(_))) => bad.push(format!("parent_id {id} のタスクがありません")),
                    // サブタスクは、親と同じワークスペースに作る
                    Some((_, Ok(task))) if new_in.is_none() => new_in = task.workspace_id,
                    _ => {}
                }
                if let Some(id) = workspace.filter(|id| store.workspace(id).is_err()) {
                    bad.push(format!("workspace_id {id} のワークスペースがありません"));
                }
            }
        }
        if !bad.is_empty() {
            return Err(bad.join("\n"));
        }
        let calls: Vec<(&str, Value)> = jobs
            .iter()
            .filter(|job| job.task_id.is_none())
            .map(|job| {
                let mut task = serde_json::json!({"title": job.title});
                if let Some(parent) = parent {
                    task["parent_id"] = parent.into();
                }
                if let Some(workspace) = &new_in {
                    task["workspace_id"] = workspace.as_str().into();
                }
                ("create_task", task)
            })
            .collect();
        let made = if calls.is_empty() {
            Vec::new()
        } else {
            self.write_tools(&calls, cx)
                .map_err(|e| format!("タスクを作れませんでした: {e}"))?
        };
        let mut made = made.into_iter();
        let mut tasks = Vec::new();
        for job in &jobs {
            let id = match &job.task_id {
                Some(id) => Some(id.clone()),
                None => made
                    .next()
                    .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                    .and_then(|v| v["id"].as_str().map(str::to_owned)),
            };
            match id {
                Some(id) => tasks.push(id),
                None => return Err(format!("「{}」のタスクの ID を読めませんでした", job.title)),
            }
        }
        let id = malakt_core::new_id();
        self.items.push(Item::Agents(AgentBatch {
            id: id.clone(),
            jobs: jobs
                .iter()
                .zip(tasks)
                .map(|(job, task)| AgentJob {
                    title: job.title.clone().into(),
                    cli: job.cli.key().to_owned(),
                    task,
                    state: JobState::Waiting,
                    started: None,
                    ended: None,
                    run: None,
                })
                .collect(),
        }));
        cx.notify();
        Ok((id, plans))
    }

    /// 並列の作業の 1 つを書き換える。
    /// 並列の作業を起動したときに、会話の続きを開くための情報（CLI・会話の ID・シェル・フォルダー）を
    /// 控える。チャットの進み具合に付け、タスクのコメントに書く。書いたコメントの ID を返す。
    fn note_agent_start(
        &mut self,
        batch: &str,
        ix: usize,
        run: AgentRun,
        label: &str,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let job = self.items.iter().rev().find_map(|item| match item {
            Item::Agents(b) if b.id == batch => b.jobs.get(ix),
            _ => None,
        })?;
        let (task, title) = (job.task.clone(), job.title.clone());
        let mut comment = serde_json::json!({
            "task_id": task,
            "body": format!("{label} に頼みました。動いている途中です。"),
        });
        comment[tools::AGENT_RUN_ARG] = serde_json::json!(run);
        self.update_job(batch, ix, |job| job.run = Some(run));
        let wrote = self
            .write_tools(&[("add_comment", comment)], cx)
            .and_then(|done| {
                let made = done.first().map(String::as_str).unwrap_or_default();
                serde_json::from_str::<Value>(made)
                    .ok()
                    .and_then(|v| v["id"].as_str().map(str::to_owned))
                    .ok_or_else(|| "コメントの ID を読めません".to_owned())
            });
        cx.notify();
        match wrote {
            Ok(id) => Some(id),
            Err(e) => {
                self.items.push(Item::Error(
                    format!("「{title}」の続きを開くための情報を、タスクのコメントに書けませんでした: {e}")
                        .into(),
                ));
                None
            }
        }
    }

    fn update_job(&mut self, batch: &str, ix: usize, change: impl FnOnce(&mut AgentJob)) {
        let job = self.items.iter_mut().rev().find_map(|item| match item {
            Item::Agents(b) if b.id == batch => b.jobs.get_mut(ix),
            _ => None,
        });
        if let Some(job) = job {
            change(job);
        }
    }

    /// 並列の作業のコマンドを 1 つ動かす。いくつも同時に動くので、出力は終わってから
    /// シェルの表示にまとめて出す（行が混ざらないように）。
    /// `seen` は、出力が 1 行増えるたびに呼ぶ。`true` を返したら、もう呼ばない。
    async fn run_job(
        this: &Live,
        spec: Spec,
        mut seen: impl FnMut(&Output, &mut AsyncApp) -> bool,
        cx: &mut AsyncApp,
    ) -> std::io::Result<Output> {
        let dropped = || std::io::Error::other("チャットが閉じられました");
        let (tx, rx) = async_channel::unbounded();
        let handle = shell::spawn(&spec, move |event| {
            // 受け取る側が中止で止まっていれば、送れなくてよい
            let _ = tx.send_blocking(event);
        })?;
        this.update(cx, |s, _| s.agent_handles.push(handle))
            .map_err(|_| dropped())?;
        let mut output = Output::default();
        let mut lines: Vec<(LineKind, String)> = Vec::new();
        let mut watching = true;
        while let Ok(event) = rx.recv().await {
            match event {
                shell::Event::Stdout(line) => {
                    output.push(&line, true);
                    lines.push((LineKind::Out, line));
                }
                shell::Event::Stderr(line) => {
                    output.push(&line, false);
                    lines.push((LineKind::Err, line));
                }
                shell::Event::Exit(code) => {
                    output.code = code;
                    break;
                }
            }
            // 会話の ID は出力の最初のほうに出る。長い出力を何度も読み直さない
            if watching {
                watching = !seen(&output, cx) && lines.len() < AGENT_ID_LINES;
            }
        }
        this.update(cx, |s, cx| {
            s.agent_handles.retain(|h| !h.is_done());
            let mark = if spec.mark.is_empty() {
                "$"
            } else {
                &spec.mark
            };
            s.push_shell(LineKind::Command, &format!("{mark} {}", spec.display));
            for (kind, line) in &lines {
                s.push_shell(*kind, line);
            }
            if output.code != Some(0) {
                let text = match output.code {
                    Some(code) => format!("終了コード {code}"),
                    None => "シグナルで終了".to_owned(),
                };
                s.push_shell(LineKind::Info, &text);
            }
            cx.notify();
        })
        .map_err(|_| dropped())?;
        Ok(output.finish())
    }

    /// 並列の作業を 1 つ動かし、結果をタスクのコメントに書く。
    async fn agent_job(
        this: &Live,
        batch: &str,
        ix: usize,
        plan: AgentPlan,
        cx: &mut AsyncApp,
    ) -> Result<JobResult, String> {
        use malakt_ai::agent;
        this.update(cx, |s, cx| {
            s.update_job(batch, ix, |job| {
                job.state = JobState::Running;
                job.started = Some(malakt_core::now_ms());
            });
            cx.notify();
        })
        .map_err(gone)?;
        // 起動したら、最初に会話の続きを開くための情報を控える。途中で止まっても、そこから再開できる。
        // 会話の ID をアプリが決める CLI は起動の前に、CLI が決めるものは出力に出たときに控える
        let noted: std::cell::RefCell<Option<Option<String>>> = std::cell::RefCell::new(None);
        let note = |session: &str, cx: &mut AsyncApp| {
            let run = plan.agent_run(session);
            let label = plan.cli.label();
            let comment = this
                .update(cx, |s, cx| s.note_agent_start(batch, ix, run, label, cx))
                .ok()
                .flatten();
            *noted.borrow_mut() = Some(comment);
        };
        if let Some(session) = &plan.run.session {
            note(session, cx);
        }
        let output = Self::run_job(
            this,
            plan.spec.clone(),
            |output, cx| {
                if noted.borrow().is_some() {
                    return true;
                }
                match agent::outcome(plan.cli, &output.stdout, &output.all).session {
                    Some(session) => {
                        note(&session, cx);
                        true
                    }
                    None => false,
                }
            },
            cx,
        )
        .await;
        let noted_comment = noted.borrow_mut().take().flatten();
        let mut result = match output {
            Err(e) => JobResult {
                text: String::new(),
                session: None,
                failed: Some(format!("{} を起動できませんでした: {e}", plan.run.program)),
            },
            // 途中で終わった会話も、bot が session_id で続きを頼める
            Ok(output) if output.code != Some(0) => JobResult {
                failed: Some(agent::exit_text(output.code)),
                session: plan
                    .run
                    .session
                    .clone()
                    .or_else(|| agent::outcome(plan.cli, &output.stdout, &output.all).session),
                text: output.all,
            },
            Ok(output) => {
                let read = agent::outcome(plan.cli, &output.stdout, &output.all);
                let text = read.text.trim().to_owned();
                JobResult {
                    failed: text.is_empty().then(|| "返事が空でした".to_owned()),
                    text,
                    session: plan.run.session.clone().or(read.session),
                }
            }
        };
        let run = result.session.as_deref().map(|id| plan.agent_run(id));
        this.update(cx, |s, cx| {
            let job = s.items.iter().rev().find_map(|item| match item {
                Item::Agents(b) if b.id == batch => b.jobs.get(ix),
                _ => None,
            });
            // 止められたあとに届いた結果は、コメントにも進み具合にも書かない
            let Some(task) = job
                .filter(|job| job.state == JobState::Running)
                .map(|job| job.task.clone())
            else {
                return;
            };
            // 起動したときに書いたコメントがあれば、それを結果に書き換える
            let body = match &result.failed {
                None => Some(clip_chars(&result.text, MAX_RESULT_COMMENT_CHARS)),
                Some(why) => noted_comment
                    .as_ref()
                    .map(|_| format!("{} に頼んだ作業が失敗しました: {why}", plan.cli.label())),
            };
            if let Some(body) = body {
                let call = match &noted_comment {
                    Some(id) => (
                        "update_comment",
                        serde_json::json!({"id": id, "body": body}),
                    ),
                    None => {
                        let mut comment = serde_json::json!({"task_id": task, "body": body});
                        if let Some(run) = &run {
                            comment[tools::AGENT_RUN_ARG] = serde_json::json!(run);
                        }
                        ("add_comment", comment)
                    }
                };
                if let Err(e) = s.write_tools(&[call], cx) {
                    let wrote = format!("結果をコメントに書けませんでした: {e}");
                    result.failed = Some(match result.failed.take() {
                        Some(why) => format!("{why}（{wrote}）"),
                        None => wrote,
                    });
                }
            }
            let state = match &result.failed {
                Some(why) => JobState::Failed(why.clone().into()),
                None => JobState::Done,
            };
            s.update_job(batch, ix, |job| {
                job.state = state;
                job.ended = Some(malakt_core::now_ms());
                // 失敗した作業も、起動したときに控えた会話から続きを開ける
                if run.is_some() {
                    job.run = run;
                }
            });
            cx.notify();
        })
        .map_err(gone)?;
        Ok(result)
    }

    /// いくつもの作業を、エージェントの CLI に並列で頼む。全部をすぐに同時に始め、
    /// 最初に終わった作業（同じときに終わった作業も）の結果を返す。全部が終わるのは待たない。
    /// 残りの作業は裏で動き続け、終わったものから順に会話に届く（`take_agents`）。
    async fn ask_agents(this: &Live, args: &Value, cx: &mut AsyncApp) -> Result<String, String> {
        let gone = |_| "チャットが閉じられました".to_owned();
        let (batch, plans) = this
            .update(cx, |s, cx| s.begin_agents(args, cx))
            .map_err(gone)??;
        let count = plans.len();
        let report = this
            .read_with(cx, |s, _| s.agent_wait.tx.clone())
            .map_err(gone)?;
        let mut running = Vec::new();
        for (ix, plan) in plans.into_iter().enumerate() {
            let (this, batch, report) = (this.clone(), batch.clone(), report.clone());
            running.push(cx.spawn(async move |cx| {
                let result = Self::agent_job(&this, &batch, ix, plan, cx)
                    .await
                    .map_err(|_| "チャットが閉じられました".to_owned());
                // 受け取る側は会話が持っている。会話がなくなっていれば、渡す先もない
                let _ = report.send(AgentEvent::Done { batch, ix, result }).await;
            }));
        }
        // 作業は会話が持つ。この関数が返っても止まらず、止めるのはユーザーが止めたときだけ
        this.update(cx, |s, _| {
            s.agent_wait.left += count;
            s.agent_wait.tasks.extend(running);
        })
        .map_err(gone)?;
        // 最初の作業が終わるのを待つ。その間にユーザーが続きを送ったら、待たずに返して、
        // 続きをすぐ bot に渡す。作業の結果は、終わったものから順に届く
        match Self::take_agents(this, true, cx).await? {
            Some(text) => Ok(text),
            None => Ok(format!(
                "{count} 件の作業を始めました。どの作業もまだ動いています。結果は終わったものから順に届きます。\
                 ユーザーから続きの発言が届いたので、先にそれを読んでください。"
            )),
        }
    }

    /// 並列の作業の、終わった分の結果を受け取って、bot に渡す文にする。
    /// 結果を待っている作業がなければ `None`。1 つ終わるまで待ち、そのときまでに終わっていた分を
    /// まとめて返す。`poked` なら、ユーザーが続きを送ったとき（続きが待っているとき）にも、結果を待たずに
    /// `None` で返る。
    async fn take_agents(
        this: &Live,
        poked: bool,
        cx: &mut AsyncApp,
    ) -> Result<Option<String>, String> {
        let gone = |_| "チャットが閉じられました".to_owned();
        let (left, rx) = this
            .read_with(cx, |s, _| (s.agent_wait.left, s.agent_wait.rx.clone()))
            .map_err(gone)?;
        if left == 0 {
            return Ok(None);
        }
        let mut done = Vec::new();
        loop {
            match rx.recv().await {
                Ok(AgentEvent::Done { batch, ix, result }) => {
                    done.push((batch, ix, result));
                    break;
                }
                Ok(AgentEvent::Poke) if poked => {
                    // 振り分けで並列の会話になった発言は、この会話には待っていない。書き直した発言は待っている
                    let waiting = this
                        .read_with(cx, |s, _| !s.queued.is_empty() || !s.edits.is_empty())
                        .map_err(gone)?;
                    if waiting {
                        break;
                    }
                }
                Ok(AgentEvent::Poke) => {}
                // 送る側も会話が持っているので、閉じるのは会話がなくなったときだけ
                Err(_) => return Err("チャットが閉じられました".to_owned()),
            }
        }
        this.update(cx, |s, _| s.ready_agents(done)).map_err(gone)
    }

    /// 並列の作業の、もう届いている結果を全部受け取って（`done` は先に受け取った分）、bot に渡す文にする。
    /// 届いた結果がなければ `None`。
    fn ready_agents(
        &mut self,
        mut done: Vec<(String, usize, Result<JobResult, String>)>,
    ) -> Option<String> {
        // 同じときに終わっていた分も、一緒に渡す
        while let Ok(event) = self.agent_wait.rx.try_recv() {
            if let AgentEvent::Done { batch, ix, result } = event {
                done.push((batch, ix, result));
            }
        }
        if done.is_empty() {
            return None;
        }
        self.agent_wait.left = self.agent_wait.left.saturating_sub(done.len());
        let done: Vec<_> = done
            .into_iter()
            .map(|(batch, ix, result)| {
                let (title, task) = self
                    .items
                    .iter()
                    .rev()
                    .find_map(|item| match item {
                        Item::Agents(b) if b.id == batch => b.jobs.get(ix),
                        _ => None,
                    })
                    .map(|job| (job.title.to_string(), job.task.clone()))
                    .unwrap_or_default();
                (title, task, result)
            })
            .collect();
        Some(agents_report(&done, self.agent_wait.left))
    }

    /// 答え終わったときに、並列で頼んだ作業がまだ動いていれば、次に終わる作業を待ち、
    /// その結果を bot に渡す。待っている間にユーザーが送った続きも、すぐ渡す。
    /// bot に何か渡したら `true`（もう一度答えてもらう）。待つ作業がなければ `false`。
    async fn wait_agents(this: &Live, cx: &mut AsyncApp) -> Result<bool, String> {
        loop {
            let pending = this
                .read_with(cx, |s, _| s.agent_wait.left > 0)
                .map_err(gone)?;
            if !pending {
                return Ok(false);
            }
            this.update(cx, |s, cx| {
                s.agent_wait.waiting = true;
                cx.notify();
            })
            .map_err(gone)?;
            let report = Self::take_agents(this, true, cx).await;
            let (sent, links, config) = this
                .update(cx, |s, cx| {
                    s.agent_wait.waiting = false;
                    let report = report?;
                    let mut sent = false;
                    if let Some(report) = report {
                        s.turns.push(Turn::User(report));
                        sent = true;
                    }
                    let links = s.steer(cx);
                    sent |= links.is_some();
                    cx.notify();
                    Ok::<_, String>((sent, links.unwrap_or_default(), s.config.clone()))
                })
                .map_err(gone)??;
            for (at, text) in links {
                Self::add_sources(this, &config, at, &text, cx).await?;
            }
            if sent {
                return Ok(true);
            }
        }
    }

    // ---- 進行 ----

    async fn run(
        this: &Live,
        text: String,
        extra: String,
        parts: Vec<FilePart>,
        place: String,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let config = this.read_with(cx, |s, _| s.config.clone()).map_err(gone)?;

        // 発言は、リンクの中身を取ってくる前に会話へ入れる。取ってくる途中でユーザーが止めても、
        // 頼まれたことと、そこまでに読めた中身が会話に残り、次の返事で AI が読める
        let at = this
            .update(cx, |s, _| {
                if !parts.is_empty() {
                    s.turns.push(Turn::Files(parts));
                }
                s.turns.push(Turn::User(format!("{text}{extra}")));
                s.turns.len() - 1
            })
            .map_err(gone)?;
        // メッセージに GitHub や Slack のリンクがあれば、先に中身を取ってきて添える
        Self::add_sources(this, &config, at, &text, cx).await?;
        Self::converse(this, &config, &place, cx).await
    }

    /// 最後のメッセージに AI が答え終わるまで、ツールの実行を挟みながら進める。
    async fn converse(
        this: &Live,
        config: &AiConfig,
        place: &str,
        cx: &mut AsyncApp,
    ) -> Result<(), String> {
        let (provider, model, effort, conversation) = this
            .read_with(cx, |s, cx| {
                // アプリが始めた実行は、メインの bot の AI で動く（今話している bot の AI ではない）
                let main = s
                    .auto
                    .then(|| s.main_bot(cx).ok())
                    .flatten()
                    .map(|bot| s.bot_choice(&bot.id))
                    .and_then(|c| Some((s.provider_named(&c.provider)?, c.model, c.effort)));
                let (provider, model, effort) = match main {
                    Some((provider, model, effort)) if provider.supports_effort() => {
                        (provider, model, effort)
                    }
                    Some((provider, model, _)) => (provider, model, Effort::Default),
                    None => (s.provider, s.model().to_owned(), s.effort),
                };
                (provider, model, effort, s.conversation.clone())
            })
            .map_err(gone)?;
        let key = {
            let config = config.clone();
            cx.background_executor()
                .spawn(async move { keys::lookup(&*config.keys, provider, |n| (config.env)(n)) })
                .await?
        }
        .ok_or_else(|| {
            format!(
                "{} の API キーが設定されていません。「設定」で API キーを保存してください。",
                provider.label()
            )
        })?
        .0;

        // 最初の指示は会話の間変えない。日付と今の画面は、最後のメッセージに添える
        let system = this
            .update(cx, |s, cx| {
                let (global, mut extra) = s.rules(cx)?;
                // どの会話も、その会話をする bot のキャラ（名前・インストラクション・覚えたこと）で動く。
                // 裏で動く並列の会話・声かけ・ルーティン・ほかの bot から送られた指示も同じ
                let bot = s.speaking_bot(cx)?;
                extra = format!("{}\n{extra}", tools::bot_memory_note(&bot));
                if let GithubAccount::Login(login) = &s.github {
                    extra = format!("{}\n{extra}", github::account_note(login));
                }
                // 止めたので bot に渡さなかった発言は、次のメッセージで 1 度だけ知らせる
                let mut unread: Vec<usize> = s.unread.drain().collect();
                unread.sort_unstable();
                for ix in unread {
                    if let Some(what) = s.items.get(ix).and_then(sent_words) {
                        s.reaction_notes.push((
                            usize::MAX,
                            format!(
                                "ユーザーが前に送った発言「{}」は、止めたので読んでいません。",
                                clip_chars(&what, MAX_EDIT_OLD_CHARS)
                            ),
                        ));
                    }
                }
                // ユーザーが返事に付けたリアクションは、次のメッセージで 1 度だけ知らせる
                if !s.reaction_notes.is_empty() {
                    let notes: Vec<String> =
                        s.reaction_notes.drain(..).map(|(_, note)| note).collect();
                    extra = format!("{}\n{extra}", notes.join("\n"));
                }
                // 並列の会話の結果は、次のメッセージで 1 度だけ知らせる
                // 自動の処理の会話は終わると捨てるので、ユーザーと話す会話（ペインの bot も）でだけ知らせる
                if s.routes_sends() && !s.auto {
                    for item in &mut s.items {
                        if let Item::Thread(result) = item {
                            if !std::mem::replace(&mut result.told, true) {
                                extra = format!("{}\n{extra}", result.note());
                            }
                        }
                    }
                }
                // ほかの bot が送った指示には、送り主を添える
                if let Some(note) = s.ask_note.take() {
                    extra = format!("{note}\n{extra}");
                }
                // コマンドが動くシェルは、ユーザーが今開いているタブで決まる
                let (shell, in_tab) = crate::term::command_shell(cx);
                extra = format!("{}\n{extra}", tools::shell_note(&shell, in_tab));
                s.turn_shell = shell;
                let note = tools::turn_note(&malakt_core::view::now(), place, &extra);
                if let Some(Turn::User(message)) = s.turns.last_mut() {
                    message.push_str(&note);
                }
                Ok::<_, String>(tools::system_prompt_as(Some(&bot), &global))
            })
            .map_err(gone)??;
        let mut recovered = false;
        // 前の返事が長さの上限で切れて、その文の続きを待っている
        let mut joining = false;
        // ツールを呼ぶ回数では止めない。答え終わるか、ユーザーが止めるまで続ける
        loop {
            let result = Self::complete(
                this,
                config,
                provider,
                &model,
                effort,
                &key,
                &conversation,
                &system,
                cx,
            )
            .await;
            let (wire, reply) = match result {
                // 設定やアプリの更新で最初の指示が変わると、前の考えのブロックをサーバーが断る。
                // 考えのブロックを外して、1 度だけやり直す
                Err(error) if !recovered && wire::is_thinking_mismatch(&error) => {
                    recovered = true;
                    let stripped = this
                        .update(cx, |s, _| wire::strip_thinking(&mut s.turns))
                        .map_err(gone)?;
                    if !stripped {
                        return Err(error);
                    }
                    continue;
                }
                // 途中で失敗した返事は、書けたところまでを残してから失敗を出す
                Err(error) => {
                    let pending = this
                        .update(cx, |s, cx| {
                            s.keep_written();
                            let pending = s.agent_wait.left > 0;
                            // 並列の作業はまだ動いている。失敗を出して、次の結果が届いたらもう一度頼む
                            if pending {
                                s.items.push(Item::Error(error.clone().into()));
                            }
                            cx.notify();
                            pending
                        })
                        .map_err(gone)?;
                    if pending {
                        if Self::wait_agents(this, cx).await? {
                            continue;
                        }
                        return Ok(());
                    }
                    return Err(error);
                }
                Ok(result) => result,
            };
            let calls = reply.calls.clone();
            let cut = reply.cut;
            let first_tool = this
                .update(cx, |s, cx| {
                    // 切れた文とその続きは、1 つの発言として出す
                    let said = match (joining, reply.cut_in_text) {
                        (false, false) => reply.text.trim(),
                        (false, true) => reply.text.trim_start(),
                        (true, false) => reply.text.trim_end(),
                        (true, true) => &reply.text,
                    };
                    s.streaming = None;
                    if !said.trim().is_empty() {
                        match s.items.last_mut() {
                            Some(Item::Assistant(before)) if joining => {
                                *before = format!("{before}{said}").into()
                            }
                            _ => s.items.push(Item::Assistant(said.to_owned().into())),
                        }
                    }
                    // 長さの上限で切れた返事は、続きを書いてもらう。断られたときだけ知らせる
                    if let Some(notice) = reply.notice.as_ref().filter(|_| !cut) {
                        s.items.push(Item::Notice(notice.clone().into()));
                    }
                    // リアクションは発言の下に出すので、ツールの行は出さない
                    let mut slots = Vec::new();
                    for call in &reply.calls {
                        if call.name == REACT_TOOL || call.name == CHOICE_TOOL {
                            slots.push(None);
                            continue;
                        }
                        slots.push(Some(s.items.len()));
                        s.tool_spans
                            .insert(s.items.len(), (malakt_core::now_ms(), None));
                        s.items.push(Item::Tool {
                            summary: s
                                .ask_summary(&call.name, &call.args, cx)
                                .or_else(|| crate::ai_tools::summary(&call.name, &call.args))
                                .or_else(|| crate::plugins::tool_summary(&call.name, cx))
                                .unwrap_or_else(|| tools::summary(&call.name, &call.args))
                                .into(),
                            state: ToolState::Running,
                        });
                    }
                    joining = reply.cut_in_text && !reply.text.trim().is_empty();
                    s.turns.push(reply.into_turn(wire));
                    if cut {
                        s.turns.push(Turn::User(wire::CONTINUE.into()));
                    }
                    cx.notify();
                    slots
                })
                .map_err(gone)?;
            if cut {
                continue;
            }
            if calls.is_empty() {
                // 並列で頼んだ作業がまだ動いていれば、全部を待たずに、終わったものから bot に渡す
                if Self::wait_agents(this, cx).await? {
                    continue;
                }
                return Ok(());
            }
            // 1 回の返事でいくつもの bot に送った指示は、順番を待たずに同時に動かす
            let mut asks = HashMap::new();
            if calls.iter().filter(|c| c.name == tools::ASK_BOT).count() > 1 {
                for (offset, call) in calls.iter().enumerate() {
                    if call.name == tools::ASK_BOT {
                        let (this, config, call) = (this.clone(), config.clone(), call.clone());
                        let task = cx.spawn(async move |cx| {
                            Self::call_tool(&this, &config, &call, cx).await
                        });
                        asks.insert(offset, task);
                    }
                }
            }
            let mut asked = false;
            for (offset, call) in calls.iter().enumerate() {
                let result = match asks.remove(&offset) {
                    Some(task) => task.await,
                    None => Self::call_tool(this, config, call, cx).await,
                };
                let (state, output) = match result? {
                    Ok(output) => {
                        asked |= call.name == CHOICE_TOOL;
                        (ToolState::Done, Ok(output))
                    }
                    Err(ToolError::Denied) => {
                        (ToolState::Denied, Err("ユーザーが拒否しました".to_owned()))
                    }
                    Err(ToolError::Failed(e)) => (ToolState::Failed(e.clone().into()), Err(e)),
                };
                this.update(cx, |s, cx| {
                    if let Some(Item::Tool { state: slot, .. }) =
                        first_tool[offset].and_then(|ix| s.items.get_mut(ix))
                    {
                        *slot = state;
                    }
                    if let Some(span) = first_tool[offset].and_then(|ix| s.tool_spans.get_mut(&ix))
                    {
                        span.1 = Some(malakt_core::now_ms());
                    }
                    let (output, is_error) = match output {
                        Ok(output) => (output, false),
                        Err(error) => (error, true),
                    };
                    s.turns.push(Turn::Tool {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        output: clip_tail(&output, MAX_TOOL_OUTPUT_CHARS),
                        is_error,
                    });
                    cx.notify();
                })
                .map_err(gone)?;
            }
            // 選択肢を出したら、ユーザーが選ぶまで待つ。もう一度 AI に聞くと、同じ返事を書き直す。
            // 並列の作業がまだ動いていれば、終わったものから bot に渡す
            if asked {
                if Self::wait_agents(this, cx).await? {
                    continue;
                }
                return Ok(());
            }
            // 待っている続きの発言と、終わった並列の作業の結果は、答え終わるのを待たずに、
            // ここで今の会話に差し込む
            let links = this
                .update(cx, |s, cx| {
                    let links = s.steer(cx);
                    let mut changed = links.is_some();
                    if let Some(report) = s.ready_agents(Vec::new()) {
                        s.turns.push(Turn::User(report));
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                    links
                })
                .map_err(gone)?;
            for (at, text) in links.unwrap_or_default() {
                Self::add_sources(this, config, at, &text, cx).await?;
            }
        }
    }

    /// AI に 1 回聞く。
    #[allow(clippy::too_many_arguments)]
    async fn complete(
        this: &Live,
        config: &AiConfig,
        provider: Provider,
        model: &str,
        effort: Effort,
        key: &str,
        conversation: &str,
        system: &str,
        cx: &mut AsyncApp,
    ) -> Result<(Wire, Reply), String> {
        let (turns, auto) = this
            .read_with(cx, |s, _| (s.turns.clone(), s.auto))
            .map_err(gone)?;
        let mut definitions = tools::definitions();
        // 画面と設定を変えるツールは、ユーザーが頼んだ会話にだけ渡す
        if !auto {
            definitions.extend(crate::ai_tools::definitions());
        }
        // 有効なプラグインが足したツール
        definitions.extend(cx.update(|cx| crate::plugins::tool_defs(cx)));
        let request = wire::Request {
            model,
            effort,
            system,
            turns: &turns,
            tools: &definitions,
            fallbacks: false,
            prefix_ttl: None,
            media: Media::All,
            plan: false,
        };
        // 自動の処理の会話は何も残さないので、書きかけも出さない
        Self::request(
            this,
            config,
            provider,
            key,
            conversation,
            request,
            !auto,
            cx,
        )
        .await
    }

    /// AI のサーバーに JSON を送る（通信は裏で）。`show` なら、届いた返事の文を書きながら会話に出す。
    /// 送り直すときは、前に書きかけた文を消してから始める。書きかけの文は、返事を会話に入れるとき
    /// （[`Session::converse`]）と、進行の後始末（[`Session::finish`]）で消す。
    async fn post(
        this: &Live,
        config: &AiConfig,
        url: String,
        headers: Vec<(&'static str, String)>,
        body: Value,
        show: bool,
        cx: &mut AsyncApp,
    ) -> Result<Value, String> {
        let post = config.post.clone();
        if !show {
            return cx
                .background_executor()
                .spawn(async move { post(&url, &headers, &body, &|_| {}) })
                .await;
        }
        this.reach(cx, false, |s, cx| {
            if s.streaming.take().is_some() {
                cx.notify();
            }
        })
        .map_err(gone)?;
        let (sender, receiver) = async_channel::unbounded::<String>();
        // 届いた分をまとめて会話に足す。会話を閉じた（実行を止めた）ら、この読み手も捨てられる
        let reader = {
            let this = this.clone();
            cx.spawn(async move |cx| {
                while let Ok(first) = receiver.recv().await {
                    let mut text = first;
                    while let Ok(more) = receiver.try_recv() {
                        text.push_str(&more);
                    }
                    let shown = this.reach(cx, false, |s, cx| {
                        s.streaming.get_or_insert_default().push_str(&text);
                        cx.emit(TextChanged);
                    });
                    if shown.is_err() {
                        break;
                    }
                }
            })
        };
        let sent = cx
            .background_executor()
            .spawn(async move {
                post(&url, &headers, &body, &|text| {
                    // 読み手がいないのは会話を止めたときで、書きかけを出す先がない
                    let _ = sender.send_blocking(text.to_owned());
                })
            })
            .await;
        // 送り終えると送り手がなくなるので、読み手は届いた分を全部足してから終わる
        reader.await;
        sent
    }

    /// AI に 1 回問い合わせる。`show` なら、届いた返事の文を書きながら会話に出す（[`Session::streaming`]）。
    #[allow(clippy::too_many_arguments)]
    async fn request(
        this: &Live,
        config: &AiConfig,
        provider: Provider,
        key: &str,
        conversation: &str,
        mut request: wire::Request<'_>,
        show: bool,
        cx: &mut AsyncApp,
    ) -> Result<(Wire, Reply), String> {
        let (model, effort) = (request.model, request.effort);

        if provider == Provider::Local {
            return Self::request_local(this, config, key, request, show, cx).await;
        }

        if provider == Provider::Cursor {
            let Value::String(prompt) = wire::body(Wire::Cursor, &request) else {
                return Err("Cursor に渡す文章を作れませんでした".into());
            };
            let output = Self::run_command(this, cursor_spec(model, key, prompt)?, cx)
                .await
                .map_err(|e| {
                    if e.kind() == std::io::ErrorKind::NotFound {
                        "Cursor の CLI（agent コマンド）が見つかりません。https://cursor.com/docs/cli の手順で入れてください".to_owned()
                    } else {
                        format!("Cursor の CLI を起動できませんでした: {e}")
                    }
                })?;
            if output.code != Some(0) {
                return Err(format!(
                    "Cursor の CLI が失敗しました（終了コード {}）。\n{}",
                    output.code.map_or("なし".to_owned(), |c| c.to_string()),
                    clip_tail(output.all.trim(), 2000)
                ));
            }
            let line = output.stdout.lines().rev().find(|l| !l.trim().is_empty());
            let value: Value = serde_json::from_str(line.unwrap_or_default())
                .map_err(|e| format!("Cursor の CLI の出力が JSON として読めません: {e}"))?;
            return wire::parse(Wire::Cursor, &value).map(|reply| (Wire::Cursor, reply));
        }

        let endpoint: Endpoint = match provider.catalog_url() {
            Some(url) => {
                let cached = this
                    .read_with(cx, |s, _| {
                        s.catalog
                            .as_ref()
                            .filter(|(p, _)| *p == provider)
                            .map(|(_, c)| c.clone())
                    })
                    .map_err(gone)?;
                let catalog = match cached {
                    Some(catalog) => catalog,
                    None => {
                        let config = config.clone();
                        let catalog = Arc::new(
                            cx.background_executor()
                                .spawn(async move { fetch_catalog(&config, url) })
                                .await?,
                        );
                        this.update(cx, |s, _| s.catalog = Some((provider, catalog.clone())))
                            .map_err(gone)?;
                        catalog
                    }
                };
                provider::opencode_endpoint(&catalog, model, effort, key, conversation)?
            }
            None if chatgpt::Account::from_secret(key).is_some() => {
                // ChatGPT のアカウント。アクセストークンは切れそうなら更新する（通信するので裏で）
                let config = config.clone();
                let token = cx
                    .background_executor()
                    .spawn(async move { chatgpt::access_token(&*config.keys, &*config.form) })
                    .await?;
                chatgpt::endpoint(&token)
            }
            None => provider::endpoint(provider, model, key)?,
        };
        request.fallbacks = endpoint.fallbacks;
        request.prefix_ttl = endpoint.prefix_ttl;
        request.plan = endpoint.plan;
        let body = wire::body(endpoint.wire, &request);
        let wire = endpoint.wire;
        let sent = Self::post(
            this,
            config,
            endpoint.url.clone(),
            endpoint.headers.clone(),
            body,
            show,
            cx,
        )
        .await;
        let response = match sent {
            // モデルが出せる長さより大きい max_tokens は断られる。サーバーが言った上限で送り直す
            Err(error) if wire == Wire::Messages && wire::learn_output_cap(model, &error) => {
                let body = wire::body(wire, &request);
                Self::post(this, config, endpoint.url, endpoint.headers, body, show, cx).await?
            }
            sent => sent?,
        };
        wire::parse(wire, &response).map(|reply| (wire, reply))
    }

    /// ローカル AI に 1 回問い合わせる。モデルがツールや画像を受け付けなければ、外して送り直す。
    async fn request_local(
        this: &Live,
        config: &AiConfig,
        key: &str,
        mut request: wire::Request<'_>,
        show: bool,
        cx: &mut AsyncApp,
    ) -> Result<(Wire, Reply), String> {
        let model = request.model.to_owned();
        if model.is_empty() {
            return Err(
                "ローカル AI のモデルを選んでください。「設定」の「モデル」で選べます".into(),
            );
        }
        let (server, catalog, url) = this
            .read_with(cx, |s, _| {
                (
                    s.local_server.clone(),
                    s.catalog
                        .as_ref()
                        .filter(|(p, _)| *p == Provider::Local)
                        .map(|(_, c)| c.clone()),
                    s.local_url.clone(),
                )
            })
            .map_err(gone)?;
        let (server, catalog) = match (server, catalog) {
            (Some(server), Some(catalog)) => (server, catalog),
            _ => {
                let config = config.clone();
                let (found, result) = cx
                    .background_executor()
                    .spawn(async move { find_local(&config, &url) })
                    .await;
                let (server, catalog) = result?;
                let catalog = Arc::new(catalog);
                this.update(cx, |s, cx| {
                    s.local_found = found;
                    s.local_error = None;
                    s.local_server = Some(server.clone());
                    s.catalog = Some((Provider::Local, catalog.clone()));
                    cx.notify();
                })
                .map_err(gone)?;
                (server, catalog)
            }
        };
        let entry = catalog.iter().find(|m| m.id == model);
        let context = entry.and_then(|m| m.context);
        let endpoint = local::endpoint(&server, key);
        let wire = endpoint.wire;
        let (auto, label, mut lacks) = this
            .read_with(cx, |s, _| {
                (
                    s.auto,
                    s.model_label(&model),
                    s.local_lacks.get(&model).cloned().unwrap_or_default(),
                )
            })
            .map_err(gone)?;
        // 一覧に書いてあることは、送る前に使う
        if entry.and_then(|m| m.tools) == Some(false) {
            lacks.insert(Lack::Tools);
        }
        if entry.and_then(|m| m.vision) == Some(false) {
            lacks.insert(Lack::Images);
        }
        let wants_tools = !request.tools.is_empty();
        let has_images = request.turns.iter().any(|t| {
            matches!(t, Turn::Files(parts)
                if parts.iter().any(|p| p.kind == malakt_ai::files::Kind::Image && p.data.is_some()))
        });
        loop {
            let no_tools = wants_tools && lacks.contains(&Lack::Tools);
            if no_tools {
                // 自動の処理は、ツールで結果を書くので進められない
                if auto {
                    return Err(format!(
                        "{label} はツールを使えないモデルなので、タスクを読み書きできません。ツールを使えるモデルを「設定」で選んでください"
                    ));
                }
                request.tools = &[];
            }
            request.media = if lacks.contains(&Lack::Images) {
                Media::None
            } else {
                Media::Images
            };
            let mut body = wire::body(wire, &request);
            if no_tools {
                if let Some(Value::String(system)) = body.pointer_mut("/messages/0/content") {
                    system.push_str(NO_TOOLS_NOTE);
                }
            }
            if wire == Wire::Ollama {
                local::fit_context(&mut body, context);
            }
            if !auto {
                let notices: Vec<(Lack, String)> = [
                    (
                        no_tools,
                        Lack::Tools,
                        format!("{label} はツールを使えないので、アプリを操作せずに答えます"),
                    ),
                    (
                        has_images && lacks.contains(&Lack::Images),
                        Lack::Images,
                        format!("{label} は画像を読めないので、画像は置いた場所だけを伝えます"),
                    ),
                ]
                .into_iter()
                .filter(|(on, _, _)| *on)
                .map(|(_, lack, text)| (lack, text))
                .collect();
                this.update(cx, |s, cx| {
                    for (lack, text) in notices {
                        if s.lack_noticed.insert(lack) {
                            s.items.push(Item::Notice(text.into()));
                            cx.notify();
                        }
                    }
                })
                .map_err(gone)?;
            }
            let response = Self::post(
                this,
                config,
                endpoint.url.clone(),
                endpoint.headers.clone(),
                body,
                show,
                cx,
            )
            .await;
            match response {
                Ok(response) => return wire::parse(wire, &response).map(|reply| (wire, reply)),
                Err(error) => match local::lacking(&error) {
                    // 受け付けないと分かったものを外して、送り直す。モデルごとに覚える
                    Some(lack) if !lacks.contains(&lack) => {
                        lacks.insert(lack);
                        let model = model.clone();
                        this.update(cx, |s, _| {
                            s.local_lacks.entry(model).or_default().insert(lack);
                        })
                        .map_err(gone)?;
                    }
                    _ => return Err(error),
                },
            }
        }
    }

    /// ツールを 1 つ実行する。外側の `Err` は、チャットがなくなったとき。
    async fn call_tool(
        this: &Live,
        config: &AiConfig,
        call: &ToolCall,
        cx: &mut AsyncApp,
    ) -> Result<Result<String, ToolError>, String> {
        let name = call.name.as_str();
        let app_tool = crate::ai_tools::is_app_tool(name);
        let confirm = if app_tool {
            crate::ai_tools::needs_confirmation(name, &call.args)
        } else {
            tools::needs_confirmation(name)
        };
        // `nobody` は、アプリが始めた実行（確認に答える人がいない）。`relay` は並列の会話で、
        // 確認が要る操作は、頼んだ元の会話に確認を出してから実行する
        let (nobody, from_app, read_only, instructed, relay, parallel) = this
            .read_with(cx, |s, _| {
                (
                    s.auto || s.unattended(),
                    s.auto,
                    s.read_only,
                    s.unattended(),
                    (s.worker && !s.guest).then(|| s.conversation.clone()),
                    // ユーザーが頼んだ並列の会話（自動の処理・ルーティン・bot どうしの指示ではないもの）
                    s.worker && !s.guest && !s.auto && !s.read_only && !s.routine && !s.bot_talk(),
                )
            })
            .map_err(gone)?;
        // プラグインのツールは、書き込みの権限がないプラグインのものなら読むだけ
        let plugin_reads = cx
            .update(|cx| crate::plugins::plugin_tool(name, cx))
            .map(|(_, _, reads)| reads);
        if read_only && !crate::mcp::reads(name) && plugin_reads != Some(true) {
            return Ok(Err(ToolError::Failed(
                "毎日の声かけでは、読むだけのツールしか使えません。変えたほうがよいことは、ユーザーへの提案として書いてください".into(),
            )));
        }
        // ユーザーが書いた指示を実行する定期実行は、画面と設定も変えられる
        if from_app && app_tool && !instructed {
            return Ok(Err(ToolError::Failed(
                "アプリが自動で始めた実行からは、画面と設定は変えられません".into(),
            )));
        }
        // エージェントの CLI への依頼は、進み具合の一覧と、会話の続きを開くボタンが出る形でだけ動かす
        if name == tools::RUN_SHELL {
            let cli = call
                .args
                .get("command")
                .and_then(Value::as_str)
                .and_then(malakt_ai::agent::shell_work);
            if let Some(cli) = cli {
                return Ok(Err(ToolError::Failed(
                    malakt_ai::agent::shell_work_refusal(cli),
                )));
            }
        }
        // 定期実行とルーティンは、ユーザーが書いた指示を時刻で実行する。その指示が頼んだコマンドと
        // エージェントへの依頼は、確認を出さずに実行する（確認に答える人がいない）。
        // そこからほかの bot に送られた指示も同じ
        let runs = matches!(
            name,
            tools::RUN_SHELL | tools::RUN_AGENT | tools::RUN_AGENTS
        );
        // ユーザーが頼んだ並列の会話も、コマンドとエージェントへの依頼は確認を出さずに実行する
        let unattended = (instructed || parallel) && runs;
        if nobody && confirm && !unattended {
            return Ok(Err(ToolError::Failed(
                if instructed {
                    "定期実行とルーティンからは、削除と取り込みはできません"
                } else {
                    // 確認に答える人がいないので、定期チェックからは実行しない
                    "定期チェックからは、タスクの削除とコマンドの実行はできません"
                }
                .into(),
            )));
        }
        let mut confirm = confirm && !unattended;
        // 並列の会話（ユーザーが並列で送った会話、ほかの bot に送られた会話）の確認は、頼んだ元の
        // 会話に出す
        if let Some(conv) = relay.filter(|_| confirm) {
            let text = this
                .read_with(cx, |s, cx| {
                    let text = if app_tool {
                        crate::ai_tools::confirmation_text(name, &call.args)
                    } else {
                        tools::confirmation_text(
                            &s.db.read(cx).store,
                            name,
                            &call.args,
                            &s.turn_shell,
                        )
                    };
                    Ok::<_, String>(format!("{}: {text}", s.current_bot(cx)?.name))
                })
                .map_err(gone)?;
            let text = match text {
                Ok(text) => text,
                Err(e) => return Ok(Err(ToolError::Failed(e))),
            };
            let root = cx.update(|cx| shared(cx));
            loop {
                let (tx, rx) = async_channel::bounded(1);
                let asked =
                    root.update(cx, |root, cx| root.confirm_for(&conv, name, &text, tx, cx));
                match asked {
                    Relayed::Allowed => confirm = false,
                    Relayed::Asked => {
                        confirm = false;
                        // 答える側がなくなったら、許可されなかったものとして扱う
                        if rx.recv().await.unwrap_or(Decision::Deny) == Decision::Deny {
                            return Ok(Err(ToolError::Denied));
                        }
                    }
                    // 頼んだ元の会話がもう動いていなければ、この会話（別ウィンドウ）に確認を出す
                    Relayed::Here => {}
                    // 元の会話がほかの確認を出している間は、答えを待ってから出す
                    Relayed::Busy => {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(300))
                            .await;
                        continue;
                    }
                }
                break;
            }
        }
        // ほかの bot の確認（頼まれた bot のコマンド）を出している間は、答えを待ってから出す。
        // 上書きすると、その bot は拒否されたものとして進んでしまう
        while confirm {
            let (tx, rx) = async_channel::bounded(1);
            let asked = this
                .update(cx, |s, cx| {
                    if s.auto_run || s.allowed.iter().any(|t| t == name) {
                        return Some(false);
                    }
                    if s.pending.as_ref().is_some_and(Pending::waited) {
                        return None;
                    }
                    let text = if app_tool {
                        crate::ai_tools::confirmation_text(name, &call.args)
                    } else {
                        tools::confirmation_text(
                            &s.db.read(cx).store,
                            name,
                            &call.args,
                            &s.turn_shell,
                        )
                    };
                    s.pending = Some(Pending {
                        text: text.into(),
                        shell: name == tools::RUN_SHELL,
                        tool: name.to_owned(),
                        answer: tx,
                        from_parallel: false,
                        _keep: None,
                    });
                    cx.notify();
                    Some(true)
                })
                .map_err(gone)?;
            let Some(asked) = asked else {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(300))
                    .await;
                continue;
            };
            // 答える側がなくなったら、許可されなかったものとして扱う
            if asked && rx.recv().await.unwrap_or(Decision::Deny) == Decision::Deny {
                return Ok(Err(ToolError::Denied));
            }
            confirm = false;
        }
        let failed = |e: String| Ok(Err(ToolError::Failed(e)));
        let tracking = this
            .read_with(cx, |s, _| {
                // コメントからの更新の決まりは、その実行にだけ掛ける。裏でその実行が動いている間に、
                // 開いている会話のツールを断らない
                if s.tracks() {
                    s.tracking.clone()
                } else {
                    Vec::new()
                }
            })
            .map_err(gone)?;
        if !tracking.is_empty() && !track_allows(name, &call.args, &tracking) {
            return failed(
                "コメントからの更新では、コメントが書かれたタスクの更新だけができます".into(),
            );
        }
        if name == crate::browser::READ_TOOL {
            // ページの文字は、OS のブラウザの部品が読み終わってから届く
            let asked = cx.update(|cx| crate::browser::read_page(&call.args, cx));
            return match asked {
                Ok(answer) => match answer.recv().await {
                    Ok(text) => Ok(Ok(text)),
                    Err(_) => failed("ページを読む前に、タブが閉じられました".into()),
                },
                Err(e) => failed(e),
            };
        }
        if name == crate::plugins::RUN_TOOL {
            // コマンドは別のスレッドで動き、終わってから結果が届く
            let started = cx.update(|cx| crate::plugins::run_from_ai(&call.args, cx));
            return match started {
                Ok(answer) => match answer.recv().await {
                    Ok(Ok(outcome)) => Ok(Ok(crate::plugins::outcome_json(&outcome))),
                    Ok(Err(error)) => failed(error),
                    Err(_) => failed("コマンドが終わる前に、ウィンドウが閉じられました".into()),
                },
                Err(e) => failed(e),
            };
        }
        if plugin_reads.is_some() {
            // プラグインのツールは別のスレッドで動き、終わってから結果が届く
            let started = cx.update(|cx| crate::plugins::run_tool_from_ai(name, &call.args, cx));
            return match started {
                Ok(answer) => match answer.recv().await {
                    Ok(Ok(text)) => {
                        Ok(malakt_plugins::tool_result(&text).map_err(ToolError::Failed))
                    }
                    Ok(Err(error)) => failed(error),
                    Err(_) => failed("ツールが終わる前に、ウィンドウが閉じられました".into()),
                },
                Err(e) => failed(e),
            };
        }
        if crate::ai_tools::is_view_tool(name) {
            // いちばん最近使ったタスクの画面が別のプロセスのウィンドウなら、そのプロセスで動かす
            let elsewhere =
                cx.update(|cx| crate::ai_tools::run_view_tool_elsewhere(name, &call.args, cx));
            if let Some(answer) = elsewhere {
                return match answer.recv().await {
                    Ok(result) => Ok(result.map_err(ToolError::Failed)),
                    Err(_) => failed("画面のツールが終わる前に、ウィンドウが閉じられました".into()),
                };
            }
            let result = cx.update(|cx| crate::ai_tools::run_view_tool(name, &call.args, cx));
            return Ok(result.map_err(ToolError::Failed));
        }
        if crate::ai_tools::is_session_tool(name) {
            let result = this
                .update(cx, |s, cx| s.run_setting_tool(name, &call.args, cx))
                .map_err(gone)?;
            return Ok(result.map_err(ToolError::Failed));
        }
        match name {
            tools::RUN_SHELL => {
                let Some(command) = call.args.get("command").and_then(Value::as_str) else {
                    return failed("command が必要です".into());
                };
                let shell = this
                    .read_with(cx, |s, _| s.turn_shell.clone())
                    .map_err(gone)?;
                match Self::shell_line(this, command, &shell, true, cx).await {
                    Ok(output) => Ok(Ok(format!(
                        "終了コード: {}\n{}",
                        output
                            .code
                            .map_or("なし（強制終了）".to_owned(), |c| c.to_string()),
                        output.all
                    ))),
                    Err(e) => failed(format!("コマンドを起動できませんでした: {e}")),
                }
            }
            tools::RUN_AGENT => match Self::ask_agent(this, &call.args, cx).await {
                Ok(output) => Ok(Ok(output)),
                Err(e) => failed(e),
            },
            tools::RUN_AGENTS => match Self::ask_agents(this, &call.args, cx).await {
                Ok(output) => Ok(Ok(output)),
                Err(e) => failed(e),
            },
            tools::ASK_BOT => match Self::ask_bot(this, &call.args, instructed, cx).await {
                Ok(output) => Ok(Ok(output)),
                Err(e) => failed(e),
            },
            tools::GITHUB_FETCH => {
                let url = call
                    .args
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let Some(link) = github::parse_link(url) else {
                    return failed(format!("GitHub のリンクとして読めません: {url}"));
                };
                match Self::fetch_github(this, config, &link, cx).await {
                    Ok(content) => Ok(Ok(content)),
                    Err(e) => failed(e),
                }
            }
            tools::REPO_FETCH => {
                let url = call
                    .args
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let Some(link) = forge::parse_link(url) else {
                    return failed(format!(
                        "GitLab・Bitbucket・Gitea / Forgejo・Azure DevOps・Subversion のリンクとして読めません: {url}"
                    ));
                };
                match Self::fetch_forge(this, config, &link, cx).await {
                    Ok(content) => Ok(Ok(content)),
                    Err(e) => failed(e),
                }
            }
            tools::SLACK_FETCH => {
                let url = call
                    .args
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let Some(link) = slack::parse_link(url) else {
                    return failed(format!(
                        "Slack のメッセージへのリンクとして読めません: {url}"
                    ));
                };
                match Self::fetch_slack(this, config, &link, cx).await {
                    Ok(content) => Ok(Ok(content)),
                    Err(e) => failed(e),
                }
            }
            _ => {
                // 取り込みは、ファイルや Slack CLI を読むのを先に裏で済ませる（画面を止めない）
                let import = if name == "import_tasks" {
                    let args = call.args.clone();
                    Some(
                        cx.background_executor()
                            .spawn(async move { tools::read_import(&args) })
                            .await,
                    )
                } else {
                    None
                };
                let result = this
                    .update(cx, |s, cx| {
                        // ユーザーが作って、まだ整えていないタスク
                        let waiting: Vec<String> = task_links(&s.db.read(cx).store)
                            .map(|all| s.new_tasks(all).into_iter().map(|t| t.id.clone()).collect())
                            .unwrap_or_default();
                        // 自動の整理では、読めなかったことの注記をタスクに書かせない
                        let cleaned = (!s.arranging.is_empty())
                            .then(|| without_fetch_notes(&s.db.read(cx).store, &call.args));
                        // コメントからの更新では、進捗・状態・期限・開始日・優先度だけを変えさせる
                        let cleaned = if !s.tracks() || name != "update_task" {
                            cleaned
                        } else {
                            let mut args = call.args.clone();
                            if let Some(map) = args.as_object_mut() {
                                map.retain(|key, _| TRACK_FIELDS.contains(&key.as_str()));
                            }
                            Some(args)
                        };
                        let args = cleaned.as_ref().unwrap_or(&call.args);
                        // コメントに添える会話は、このチャットで頼んだものから探して渡す
                        let with_run = match s.comment_with_run(name, args) {
                            Ok(with_run) => with_run,
                            Err(e) => return Err(e),
                        };
                        let args = with_run.as_ref().unwrap_or(args);
                        // コメントからの更新では、AI が変える前の値を控えて、元に戻せるようにする
                        let before = (s.tracks() && name == "update_task")
                            .then(|| args.get("id").and_then(Value::as_str))
                            .flatten()
                            .and_then(|id| s.db.read(cx).store.task(id).ok());
                        // 変更履歴には、どの AI が、どの自動の実行でしたかを残す
                        // アプリが始めた実行は、メインの bot の AI がする
                        let provider = if s.auto {
                            s.auto_provider(cx)
                        } else {
                            s.provider
                        };
                        // 書いたのは、この会話の bot（アプリが始めた実行ならメインの bot）
                        let actor = s.bot_actor(
                            malakt_core::Actor::ai(
                                provider.label(),
                                s.auto.then(|| s.auto_kind.label()),
                            ),
                            cx,
                        );
                        let result = s.db.update(cx, |db, cx| {
                            let changes = db.store.total_changes();
                            // 自分が登録されていれば、コメントの書き手にする
                            let author = db
                                .store
                                .people()
                                .ok()
                                .and_then(|p| p.into_iter().find(|p| p.is_self))
                                .map(|p| p.id);
                            // 変更は、ツールの呼び出し 1 回を元に戻す 1 つの段にする（Ctrl+Z で戻せる）
                            let write = tools::writes(name);
                            let marked = if write {
                                db.store.undo_mark().map_err(|e| e.to_string())
                            } else {
                                Ok(())
                            };
                            let result = marked.and_then(|()| {
                                db.store.acting(actor, |store| match import {
                                    Some(batch) => tools::import_json(store, args, batch)
                                        .map(|v| v.to_string()),
                                    None => tools::execute(store, author.as_deref(), name, args),
                                })
                            });
                            if write {
                                if let Err(e) = db.store.undo_mark() {
                                    cx.notify();
                                    return result.and(Err(e.to_string()));
                                }
                            }
                            // 書き換えたときだけ、全部のウィンドウに読み直させる。読むだけの
                            // ツール（一覧や検索）のたびに、全部の画面を読み直して作り直さない
                            if db.store.total_changes() != changes {
                                cx.notify();
                            }
                            result
                        });
                        s.absorb(&waiting, cx);
                        if let Some(before) = before {
                            s.record_tracked(before, cx);
                        }
                        // AI が書いたコメントは、もう見たものにする
                        if s.comment_mark.is_some() {
                            s.comment_mark = comment_mark(&s.db.read(cx).store);
                        }
                        result
                    })
                    .map_err(gone)?;
                Ok(result.map_err(ToolError::Failed))
            }
        }
    }

    async fn fetch(
        this: &Live,
        config: &AiConfig,
        source: &Fetch,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        match source {
            Fetch::GitHub(link) => Self::fetch_github(this, config, link, cx).await,
            Fetch::Forge(link) => Self::fetch_forge(this, config, link, cx).await,
            Fetch::Slack(link) => Self::fetch_slack(this, config, link, cx).await,
        }
    }

    /// Slack のメッセージと、そのスレッドの返信を取ってくる。Slack CLI で読めなければ、
    /// 設定がオンのときだけ、アプリ内ブラウザのログインで読む。
    async fn fetch_slack(
        this: &Live,
        config: &AiConfig,
        link: &slack::Link,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        // ブラウザだけで読む設定なら、Slack CLI は呼ばない
        let (only_browser, down) = this
            .read_with(cx, |s, _| {
                let down = s
                    .slack_cli_down
                    .clone()
                    .filter(|(at, _)| s.browser_links && at.elapsed() < SLACK_CLI_RETRY);
                (s.slack_browser, down)
            })
            .map_err(gone)?;
        if only_browser {
            let read = crate::browser::read_hidden(malakt_ai::page::slack(link), cx).await;
            return read
                .and_then(|page| {
                    malakt_ai::page::slack_text(link, &page, |secs| {
                        malakt_core::view::format_datetime(secs.saturating_mul(1000))
                    })
                })
                .map_err(|e| format!("アプリ内ブラウザで読めませんでした: {e}"));
        }
        // CLI を使えないと分かっていて、ブラウザで読む設定なら、CLI を待たずにブラウザで読む
        let failed = match down {
            Some((_, why)) => why,
            None => match Self::fetch_slack_cli(this, config, link, cx).await {
                Ok(content) => return Ok(content),
                Err((why, unusable)) => {
                    let down = unusable.then(|| (std::time::Instant::now(), why.clone()));
                    this.update(cx, |s, _| s.slack_cli_down = down)
                        .map_err(gone)?;
                    why
                }
            },
        };
        if !Self::reads_in_browser(this, "Slack CLI", cx)? {
            return Err(failed);
        }
        let read = crate::browser::read_hidden(malakt_ai::page::slack(link), cx).await;
        read.and_then(|page| {
            malakt_ai::page::slack_text(link, &page, |secs| {
                malakt_core::view::format_datetime(secs.saturating_mul(1000))
            })
        })
        .map_err(|e| format!("{failed}\nアプリ内ブラウザでも読めませんでした: {e}"))
    }

    /// GitHub のリンクの中身を取ってくる。`gh` でも公開の API でも読めなければ、
    /// 設定がオンのときだけ、アプリ内ブラウザのログインで読む。
    async fn fetch_github(
        this: &Live,
        config: &AiConfig,
        link: &Link,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let failed = match Self::fetch_github_cli(this, config, link, cx).await {
            Ok(content) => return Ok(content),
            Err(e) => e,
        };
        if !Self::reads_in_browser(this, "gh", cx)? {
            return Err(failed);
        }
        let read = crate::browser::read_hidden(malakt_ai::page::github(link), cx).await;
        read.and_then(|page| malakt_ai::page::github_text(link, &page))
            .map_err(|e| format!("{failed}\nアプリ内ブラウザでも読めませんでした: {e}"))
    }

    /// GitHub 以外の Git ホスティングと Subversion のリンクの中身を、CLI（glab・tea・az・svn）か
    /// git の認証情報（Bitbucket）で取ってくる。読めなければ、設定がオンのときだけ、アプリ内ブラウザの
    /// ログインで読む。
    async fn fetch_forge(
        this: &Live,
        config: &AiConfig,
        link: &forge::Link,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let failed = match Self::fetch_forge_cli(this, config, link, cx).await {
            Ok(content) => return Ok(content),
            Err(e) => e,
        };
        // svn:// と svn+ssh:// はブラウザで開けない
        if !link.origin.starts_with("http")
            || !Self::reads_in_browser(this, link.service.cli(), cx)?
        {
            return Err(failed);
        }
        let read = crate::browser::read_hidden(malakt_ai::page::forge(link), cx).await;
        read.and_then(|page| malakt_ai::page::forge_text(link, &page))
            .map_err(|e| format!("{failed}\nアプリ内ブラウザでも読めませんでした: {e}"))
    }

    async fn fetch_forge_cli(
        this: &Live,
        config: &AiConfig,
        link: &forge::Link,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let cli = link.service.cli();
        // 読む前に要るログイン（tea のログインの一覧、git の認証情報）。認証情報が出るので画面には出さない
        let login = match (config.forge_login)(link) {
            Some(spec) => {
                cx.background_executor()
                    .spawn(async move { quiet_stdout(&spec) })
                    .await
            }
            None => None,
        };
        let info = |text: String, cx: &mut AsyncApp| {
            this.update(cx, |s, cx| {
                s.push_shell(LineKind::Info, &text);
                cx.notify();
            })
            .map_err(gone)
        };
        match link.service {
            forge::Service::Bitbucket | forge::Service::BitbucketServer => {
                let credential = login.as_deref().and_then(forge::parse_credential);
                info(
                    if credential.is_some() {
                        format!("git の認証情報で {} の API を読みます", link.service.name())
                    } else {
                        format!(
                            "git の認証情報がないので、{} の公開の API を読みます",
                            link.service.name()
                        )
                    },
                    cx,
                )?;
                Self::fetch_forge_api(config, link, link.api_requests(), credential, cx).await
            }
            forge::Service::Gitea => {
                match login
                    .as_deref()
                    .and_then(|out| forge::parse_tea_login(out, link))
                {
                    Some(name) => {
                        Self::run_forge_commands(this, (config.forge)(link, Some(&name)), cli, cx)
                            .await
                            .map_err(|e| {
                                e.unwrap_or_else(|| format!("{cli} コマンドが見つかりませんでした"))
                            })
                    }
                    None => {
                        info(
                            format!(
                                "{} に tea でログインしていないので、公開の API を読みます",
                                link.origin
                            ),
                            cx,
                        )?;
                        Self::fetch_forge_api(config, link, link.public_requests(), None, cx).await
                    }
                }
            }
            _ => match Self::run_forge_commands(this, (config.forge)(link, None), cli, cx).await {
                Ok(content) => Ok(content),
                Err(Some(e)) => Err(e),
                Err(None) if !link.public_requests().is_empty() => {
                    info(
                        format!("{cli} コマンドがないので、公開の API を読みます"),
                        cx,
                    )?;
                    Self::fetch_forge_api(config, link, link.public_requests(), None, cx).await
                }
                Err(None) => Err(format!("{cli} コマンドが見つかりませんでした")),
            },
        }
    }

    /// コマンドを順に実行し（シェルの画面に出す）、出力をつなげる。最初のコマンドがなければ `Err(None)`。
    async fn run_forge_commands(
        this: &Live,
        specs: Vec<Spec>,
        cli: &str,
        cx: &mut AsyncApp,
    ) -> Result<String, Option<String>> {
        let many = specs.len() > 1;
        let mut out = String::new();
        for (i, spec) in specs.into_iter().enumerate() {
            let display = spec.display.clone();
            let output = match Self::run_command(this, spec, cx).await {
                Ok(output) => output,
                Err(e) if i == 0 && e.kind() == std::io::ErrorKind::NotFound => return Err(None),
                Err(e) => return Err(Some(format!("{cli} を起動できませんでした: {e}"))),
            };
            if output.code != Some(0) {
                return Err(Some(format!(
                    "{cli} が失敗しました（終了コード {}）: {}",
                    output.code.map_or("なし".to_owned(), |c| c.to_string()),
                    clip_tail(output.all.trim(), 1000)
                )));
            }
            if many {
                out.push_str(&format!("$ {display}\n"));
            }
            out.push_str(output.stdout.trim_end());
            out.push_str("\n\n");
        }
        let out = out.trim_end().to_owned();
        if out
            .lines()
            .all(|l| l.trim().is_empty() || l.starts_with("$ "))
        {
            return Err(Some(format!("{cli} の出力が空でした")));
        }
        Ok(out)
    }

    /// API を直接読む。`credential`（git の認証情報）があれば、通るヘッダーを順に試し、通ったものを使い続ける。
    /// どれも通らなければ、ログインなしでも試す（公開のリポジトリ）。
    async fn fetch_forge_api(
        config: &AiConfig,
        link: &forge::Link,
        urls: Vec<String>,
        credential: Option<(String, String)>,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        let bodies = Self::forge_api_bodies(config, link, urls, credential, cx).await?;
        Ok(link.format_responses(&bodies))
    }

    /// API を順に読み、返事の本文を返す。`credential`（git の認証情報）があれば、通るヘッダーを順に試し、
    /// 通ったものを使い続ける。どれも通らなければ、ログインなしでも試す（公開のリポジトリ）。
    async fn forge_api_bodies(
        config: &AiConfig,
        link: &forge::Link,
        urls: Vec<String>,
        credential: Option<(String, String)>,
        cx: &mut AsyncApp,
    ) -> Result<Vec<String>, String> {
        if urls.is_empty() {
            return Err(format!("{} は API を直接読めません", link.service.name()));
        }
        let mut auths: Vec<Option<String>> = credential
            .map(|(user, password)| forge::auth_headers(&user, &password))
            .unwrap_or_default()
            .into_iter()
            .map(Some)
            .collect();
        auths.push(None);
        let get = config.get.clone();
        cx.background_executor()
            .spawn(async move {
                let fetch = |url: &str, auth: &Option<String>| {
                    let headers: Vec<(&'static str, String)> = auth
                        .iter()
                        .map(|value| ("authorization", value.clone()))
                        .collect();
                    get(url, &headers)
                };
                let mut bodies = Vec::new();
                let mut chosen: Option<Option<String>> = None;
                for url in &urls {
                    let body = match &chosen {
                        Some(auth) => fetch(url, auth)?,
                        None => {
                            let mut last = String::new();
                            let mut found = None;
                            for auth in &auths {
                                match fetch(url, auth) {
                                    Ok(body) => {
                                        found = Some((auth.clone(), body));
                                        break;
                                    }
                                    Err(e) => last = e,
                                }
                            }
                            let (auth, body) = found.ok_or(last)?;
                            chosen = Some(auth);
                            body
                        }
                    };
                    bodies.push(body);
                }
                Ok(bodies)
            })
            .await
    }

    /// CLI で読めなかったリンクを、アプリ内ブラウザで読む設定か。読むときは、シェルに知らせる。
    fn reads_in_browser(this: &Live, cli: &str, cx: &mut AsyncApp) -> Result<bool, String> {
        this.update(cx, |s, cx| {
            if s.browser_links {
                s.push_shell(
                    LineKind::Info,
                    &format!("{cli} で読めなかったので、アプリ内ブラウザで読みます"),
                );
                cx.notify();
            }
            s.browser_links
        })
        .map_err(gone)
    }

    /// Slack のメッセージと、そのスレッドの返信を Slack CLI で取ってくる。
    /// 読めなかったときは、理由と、CLI そのものを使えなかったか（リンクを変えても同じか）を返す。
    async fn fetch_slack_cli(
        this: &Live,
        config: &AiConfig,
        link: &slack::Link,
        cx: &mut AsyncApp,
    ) -> Result<String, (String, bool)> {
        for spec in (config.slack)(link) {
            let output =
                match Self::run_command_within(this, spec, Some(config.slack_wait), cx).await {
                    Ok(output) => output,
                    // このコマンドがなければ、次の呼び方を試す
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                        return Err((
                            format!(
                                "Slack CLI が {} 秒たっても終わらなかったので止めました",
                                config.slack_wait.as_secs()
                            ),
                            true,
                        ))
                    }
                    Err(e) => return Err((format!("Slack CLI を起動できませんでした: {e}"), true)),
                };
            if output.code != Some(0) {
                return Err((
                    format!(
                        "Slack CLI が失敗しました（終了コード {}）: {}",
                        output.code.map_or("なし".to_owned(), |c| c.to_string()),
                        clip_tail(output.all.trim(), 1000)
                    ),
                    true,
                ));
            }
            return link
                .format_response(&output.stdout, |secs| {
                    malakt_core::view::format_datetime(secs.saturating_mul(1000))
                })
                .map_err(|why| {
                    let unusable = SLACK_AUTH_ERRORS.iter().any(|e| why.ends_with(e));
                    (why, unusable)
                });
        }
        Err(("Slack CLI（slack-cli）が見つかりませんでした".into(), true))
    }

    /// GitHub のリンクの中身を `gh` で取ってくる。`gh` がなければ、公開の API を読む。
    async fn fetch_github_cli(
        this: &Live,
        config: &AiConfig,
        link: &Link,
        cx: &mut AsyncApp,
    ) -> Result<String, String> {
        match Self::run_command(this, (config.gh)(link), cx).await {
            Ok(output) if output.code == Some(0) && !output.stdout.trim().is_empty() => {
                Ok(output.stdout)
            }
            Ok(output) if output.code == Some(0) => Err("gh の出力が空でした".into()),
            Ok(output) => Err(format!(
                "gh が失敗しました（終了コード {}）: {}",
                output.code.map_or("なし".to_owned(), |c| c.to_string()),
                clip_tail(output.all.trim(), 1000)
            )),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let (url, accept) = link.api_request();
                this.update(cx, |s, cx| {
                    s.push_shell(
                        LineKind::Info,
                        &format!("gh コマンドがないので、{url} を直接読みます"),
                    );
                    cx.notify();
                })
                .map_err(gone)?;
                let get = config.get.clone();
                let headers = [("accept", accept.to_owned())];
                let body = cx
                    .background_executor()
                    .spawn(async move { get(&url, &headers) })
                    .await?;
                Ok(link.format_api_response(&body))
            }
            Err(e) => Err(format!("gh を起動できませんでした: {e}")),
        }
    }

    /// コマンドを実行し、出力をシェルに出しながら終わるまで待つ。
    async fn run_command(this: &Live, spec: Spec, cx: &mut AsyncApp) -> std::io::Result<Output> {
        Self::run_command_within(this, spec, None, cx).await
    }

    /// [`Session::run_command`] と同じ。`limit` を過ぎても終わらなければ、コマンドを止めて
    /// `TimedOut` のエラーを返す。
    async fn run_command_within(
        this: &Live,
        spec: Spec,
        limit: Option<std::time::Duration>,
        cx: &mut AsyncApp,
    ) -> std::io::Result<Output> {
        let dropped = || std::io::Error::other("チャットが閉じられました");
        // 1 つだけ持てる。画面が受け取るまで、次の出力は読まない（止まらない出力でもたまらない）
        let (tx, rx) = async_channel::bounded::<Vec<shell::Event>>(1);
        this.update(cx, |s, cx| {
            let mark = if spec.mark.is_empty() {
                "$"
            } else {
                &spec.mark
            };
            s.push_shell(LineKind::Command, &format!("{mark} {}", spec.display));
            cx.notify();
        })
        .map_err(|_| dropped())?;
        // 出力はまとめて間をあけて届く。画面はその間に描ける
        let handle = match shell::spawn_paced(&spec, move |batch| {
            // 受け取る側が中止で止まっていれば、送れなくてよい
            tx.send_blocking(batch).is_ok()
        }) {
            Ok(handle) => handle,
            Err(e) => {
                this.update(cx, |s, cx| {
                    s.push_shell(LineKind::Err, &format!("起動できませんでした: {e}"));
                    cx.notify();
                })
                .map_err(|_| dropped())?;
                return Err(e);
            }
        };
        let late = Arc::new(std::sync::atomic::AtomicBool::new(false));
        if let Some(limit) = limit {
            let (handle, late) = (handle.clone(), late.clone());
            // 実際の時間で測る。止めると、下のループに終了が届く
            std::thread::spawn(move || {
                let until = std::time::Instant::now() + limit;
                while std::time::Instant::now() < until {
                    if handle.is_done() {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                if handle.is_done() {
                    return;
                }
                late.store(true, std::sync::atomic::Ordering::SeqCst);
                // 止められなかったコマンドは、自分で終わるまで待つことになる（ユーザーは停止で止められる）
                let _ = handle.kill();
            });
        }
        this.update(cx, |s, cx| {
            s.running = Some(handle);
            cx.notify();
        })
        .map_err(|_| dropped())?;

        let mut output = Output::default();
        let mut finished = false;
        while !finished {
            // 届いたまとまりを、1 回で画面に出す
            let Ok(events) = rx.recv().await else { break };
            this.update(cx, |s, cx| {
                for event in events {
                    match event {
                        shell::Event::Stdout(line) => {
                            s.push_shell(LineKind::Out, &line);
                            output.push(&line, true);
                        }
                        shell::Event::Stderr(line) => {
                            s.push_shell(LineKind::Err, &line);
                            output.push(&line, false);
                        }
                        shell::Event::Exit(code) => {
                            output.code = code;
                            finished = true;
                            s.running = None;
                            if code != Some(0) {
                                let text = match code {
                                    Some(code) => format!("終了コード {code}"),
                                    None => "シグナルで終了".to_owned(),
                                };
                                s.push_shell(LineKind::Info, &text);
                            }
                        }
                    }
                }
                // 見えていない AI のタブのためには描き直さない。開いたときに、たまった出力を描く
                if finished {
                    cx.notify();
                } else if s.shell_seen(cx) {
                    // 届いた出力だけ。シェルを出している画面だけが描き直す
                    cx.emit(TextChanged);
                }
            })
            .map_err(|_| dropped())?;
        }
        if late.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "時間内に終わりませんでした",
            ));
        }
        Ok(output.finish())
    }
}

enum ToolError {
    Denied,
    Failed(String),
}

/// チャットがなくなった（アプリの終了）。出す先がないので、文は空でよい。
/// `cd` だけのコマンドなら、移る先（引数がなければホーム）。
fn cd_target(command: &str) -> Option<&str> {
    let rest = command.trim().strip_prefix("cd")?;
    if rest.is_empty() {
        return Some("~");
    }
    // `cd x && make` のように続きがあるものは、シェルに任せる
    if !rest.starts_with(char::is_whitespace) || rest.contains(['&', ';', '|', '>', '<', '`', '$'])
    {
        return None;
    }
    let target = rest.trim();
    Some(
        target
            .strip_prefix('"')
            .and_then(|t| t.strip_suffix('"'))
            .or_else(|| target.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')))
            .unwrap_or(target),
    )
}

fn resolve_dir(cwd: &std::path::Path, target: &str) -> std::io::Result<std::path::PathBuf> {
    let path = if target == "~" || target.starts_with("~/") || target.starts_with("~\\") {
        let home = dirs::home_dir()
            .ok_or_else(|| std::io::Error::other("ホームのフォルダが分かりません"))?;
        home.join(target.get(2..).unwrap_or_default())
    } else {
        cwd.join(target)
    };
    // `..` をたどって、実際の場所にする
    path.canonicalize()
}

/// 今の UNIX 秒。
fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// 定期チェックで、1 つのリンクを読めなかった理由。
enum WatchError {
    /// `gh` が入っていない。ほかの GitHub のリンクも読めない
    NoGh,
    Link(String),
}

/// 定期チェックで、`gh` がなかったときの知らせ。
const NO_GH: &str =
    "gh コマンドが見つかりませんでした。GitHub CLI を入れて、gh auth login でログインしてください";

/// 「11/24 13:05」のような、今の時刻。
fn now_label() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    malakt_core::view::format_datetime(ms)
        .chars()
        .skip(5)
        .collect()
}

/// 読めなかった・確かめられなかったことを書いた文の目印。
const FETCH_NOTE_MARKS: &[&str] = &[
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
];

fn is_fetch_note(text: &str) -> bool {
    FETCH_NOTE_MARKS.iter().any(|mark| text.contains(mark))
}

/// AI がタスクに書こうとしたタイトルと説明から、読めなかったことの注記を除く。
/// 元のタスクにあった文は残す。
fn without_fetch_notes(store: &malakt_core::Store, args: &Value) -> Value {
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
        .is_some_and(|title| is_fetch_note(title) && title != old_title)
    {
        map.remove("title");
    }
    if let Some(description) = map.get("description").and_then(Value::as_str) {
        let kept: Vec<&str> = description
            .lines()
            .filter(|line| !is_fetch_note(line) || old_description.lines().any(|old| old == *line))
            .collect();
        let kept = kept.join("\n").trim_end().to_owned();
        map.insert("description".into(), Value::String(kept));
    }
    args
}

fn gone<E>(_: E) -> String {
    String::new()
}

/// 手元で見つけたサーバーと、使うサーバーとそのモデルの一覧。
type LocalFound = (Vec<Server>, Result<(Server, Vec<CatalogModel>), String>);

/// ローカル AI のサーバーを探し、使うサーバーとそのモデルの一覧を返す。見つけたサーバーも返す。
/// `url` が空なら、手元で最初に見つけたサーバーを使う。
fn find_local(config: &AiConfig, url: &str) -> LocalFound {
    let key = match keys::lookup(&*config.keys, Provider::Local, |n| (config.env)(n)) {
        Ok(found) => found.map(|(key, _)| key).unwrap_or_default(),
        Err(e) => return (Vec::new(), Err(e)),
    };
    let probe: local::Probe = &*config.probe;
    let found = local::detect(probe, &key);
    let url = local::normalize(url);
    let server = if url.is_empty() {
        found.first().cloned().ok_or_else(|| {
            "手元に AI のサーバーが見つかりません。Ollama や LM Studio などを起動するか、サーバーの URL を入れてください".to_owned()
        })
    } else {
        found
            .iter()
            .find(|s| s.base == url)
            .cloned()
            .or_else(|| local::identify(probe, &url, &key))
            .ok_or_else(|| {
                format!("{url} に AI のサーバーが見つかりません。サーバーが動いているか、URL を確認してください")
            })
    };
    let result = server.and_then(|server| {
        let post = config.post.clone();
        let post = move |url: &str, headers: &[(&'static str, String)], body: &Value| {
            post(url, headers, body, &|_| {})
        };
        let catalog = local::catalog(probe, &post, &server, &key).map_err(|e| {
            format!(
                "{} のモデルの一覧を読めませんでした: {e}",
                server.kind.label()
            )
        })?;
        if catalog.is_empty() {
            return Err(format!(
                "{}（{}）に、チャットに使えるモデルが入っていません",
                server.kind.label(),
                server.address()
            ));
        }
        Ok((server, catalog))
    });
    (found, result)
}

fn fetch_catalog(config: &AiConfig, url: &str) -> Result<Vec<CatalogModel>, String> {
    let text = (config.get)(url, &[])?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("OpenCode のモデルの一覧が JSON として読めません: {e}"))?;
    provider::parse_catalog(&value)
}

/// Cursor の CLI を、質問に答えるだけのモードで呼ぶ。
fn cursor_spec(model: &str, key: &str, prompt: String) -> Result<Spec, String> {
    // CLI が自分でファイルを触っても困らないように、空のフォルダで動かす
    let dir = std::env::temp_dir().join("malakt-mahoz-cursor");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("{} を作れませんでした: {e}", dir.display()))?;
    let mut args: Vec<String> = ["-p", "--output-format", "json", "--mode", "ask"]
        .map(String::from)
        .into();
    if !model.is_empty() {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    let display = format!(
        "agent {} （会話 {} 文字）",
        args.join(" "),
        prompt.chars().count()
    );
    args.push(prompt);
    let mut spec = Spec::direct("agent", args);
    spec.display = display;
    spec.env = vec![("CURSOR_API_KEY".into(), key.to_owned())];
    spec.cwd = Some(dir);
    Ok(spec)
}

#[cfg(test)]
mod tests {
    use super::{
        choices_follow_reply, cursor_spec, is_stop, reroute, Item, Moved, Output, ToolState,
        MAX_OUTPUT_BYTES, OUTPUT_HEAD_BYTES,
    };

    /// 止まらない出力でも、持っておく出力は上限の長さまで。先頭の行と後ろを残し、途中を捨てたら、
    /// 捨てた所に捨てた文字の数を書く。
    #[test]
    fn endless_output_keeps_the_head_and_the_tail() {
        let mut output = Output::default();
        output.push("session id: q7xk2mvp", true);
        let line = "y9fz3wqd本国民".repeat(64);
        let lines = MAX_OUTPUT_BYTES / line.len() * 3;
        for n in 0..lines {
            output.push(&line, n % 2 == 0);
            assert!(output.all.len() <= MAX_OUTPUT_BYTES);
            assert!(output.stdout.len() <= MAX_OUTPUT_BYTES);
        }
        output.push("k3vn8rtc", true);
        let (cut_out, cut_all) = (output.cut.0.chars, output.cut.1.chars);
        assert!(cut_out > 0 && cut_all > 0);
        // 捨てたのは途中だけ。残りと捨てた分で、足した文字の数になる
        let all_chars = "session id: q7xk2mvp\n".chars().count()
            + (line.chars().count() + 1) * lines
            + "k3vn8rtc\n".chars().count();
        assert_eq!(cut_all + output.all.chars().count(), all_chars);
        let output = output.finish();
        for (text, cut) in [(&output.all, cut_all), (&output.stdout, cut_out)] {
            // 先頭の行から、残した先頭の長さまでの行は残り、その後ろに捨てた文字の数を書く
            assert!(text.starts_with("session id: q7xk2mvp\n"));
            let note = format!("\n（長いので途中の {cut} 文字を省略）\n");
            let at = text.find(&note).expect("捨てた所に書く");
            assert!(at < OUTPUT_HEAD_BYTES && at > OUTPUT_HEAD_BYTES / 2, "{at}");
            assert!(text.ends_with("k3vn8rtc\n"));
        }

        // 短い出力は、そのまま
        let mut short = Output::default();
        short.push("q7xk2mvp", true);
        short.push("y9fz3wqd", false);
        let short = short.finish();
        assert_eq!(short.stdout, "q7xk2mvp\n");
        assert_eq!(short.all, "q7xk2mvp\ny9fz3wqd\n");
    }

    /// 選択肢は、本文のある bot の返事のすぐ後ろにだけ出せる。ツールの行、発言、知らせ、
    /// 本文のない返事、ほかの選択肢のすぐ後ろには出せない。
    #[test]
    fn choices_only_follow_a_reply() {
        let tool = || Item::Tool {
            summary: "タスクを検索: に諸".into(),
            state: ToolState::Done,
        };
        let reply = |t: &str| Item::Assistant(t.into());
        let choices = || Item::Choices(vec!["はい".into(), "いいえ".into()]);
        let after = |items: Vec<Item>| choices_follow_reply(&items, items.len());
        assert!(after(vec![
            Item::User("の代表者？".into()),
            reply("どちらにしますか。")
        ]));
        assert!(after(vec![tool(), reply("結果です。どちらにしますか。")]));
        // 発言のあと、ツールを動かしただけで、返事がない
        assert!(!after(vec![
            Item::User("粛な信託によるも？".into()),
            tool()
        ]));
        assert!(!after(vec![Item::User("粛な信託によるも？".into())]));
        // 返事のあとに、同じ返事のツールが動いた
        assert!(!after(vec![reply("ここに主権。"), tool()]));
        assert!(!after(vec![reply("  \n")]));
        assert!(!after(vec![reply("どちらにしますか。"), choices()]));
        assert!(!after(vec![
            reply("享受するこれは人"),
            Item::Notice("由のもたら".into())
        ]));
        assert!(!after(Vec::new()));
        // 並んでいる途中の選択肢も、すぐ前で決まる
        let items = vec![reply("どちらにしますか。"), choices(), tool(), choices()];
        assert!(choices_follow_reply(&items, 1));
        assert!(!choices_follow_reply(&items, 3));
    }

    #[test]
    fn a_message_that_only_moves_the_last_one_is_told_apart() {
        for text in [
            "↑別スレッドがいいな",
            "↑ 別スレで",
            "^並列で",
            "さっきのは別の会話でやって",
            "今のは別でお願い",
            "続きじゃなくて別スレッドで",
            "やっぱり並列にして",
            "続きじゃなくて並列で",
            "ごめん、さっきのやつは別スレッドでお願いします！",
            "↑これ別の会話にしてほしい",
        ] {
            assert_eq!(reroute(text), Some(Moved::Parallel), "{text}");
        }
        for text in [
            "↑続きで",
            "さっきのは同じ会話で",
            "↑別スレッドじゃなくて続きで",
            "やっぱり今の会話で",
            "それは並列はやめて続きにして",
        ] {
            assert_eq!(reroute(text), Some(Moved::Continue), "{text}");
        }
        for text in [
            "",
            "↑",
            "された国会における代表者を",
            "はかかる原理",
            "この憲法はかかる原理",
            "前のタスクの続きをして",
            "さっきのタスクを完了にして",
            "由のもたらす恵沢を確、を深く自覚するのであつて平和を愛する諸国民、期限も明日にして",
            "国会における代表者を通じて行動しわ",
            "を行使しその福利は国民がこ",
            "の安全と生存を保持しよう",
            "を念願し人間相互の関係",
        ] {
            assert_eq!(reroute(text), None, "{text}");
        }
    }

    #[test]
    fn stop_words_are_told_from_other_messages() {
        for text in [
            "ストップ",
            "ストップ！",
            "ストップ！ストップ！",
            " stop ",
            "STOP!!",
            "止めて",
            "止めてください。",
            "ちょっと待って",
            "待って待って",
            "いったん中止して",
            "やめてー",
            "キャンセルしてほしい",
        ] {
            assert!(is_stop(text), "{text}");
        }
        for text in [
            "",
            "！",
            "意したわれらは平和を維持",
            "国全土にわ",
            "待って、期限は明日にして",
            "国民は恒久の平和を念願し人間相互",
            "ちょっと",
            "stop the timer",
        ] {
            assert!(!is_stop(text), "{text}");
        }
    }

    #[test]
    fn cursor_runs_in_ask_mode_and_hides_the_prompt_and_key() {
        let spec = cursor_spec("gpt-x", "secret-key", "のないや".into()).unwrap();
        assert_eq!(spec.program, "agent");
        assert_eq!(
            spec.args,
            [
                "-p",
                "--output-format",
                "json",
                "--mode",
                "ask",
                "--model",
                "gpt-x",
                "のないや"
            ]
        );
        assert!(spec.display.contains("会話 4 文字"));
        assert!(!spec.display.contains("のないや"));
        assert!(!spec.display.contains("secret-key"));
        assert!(spec
            .env
            .contains(&("CURSOR_API_KEY".into(), "secret-key".into())));
        assert!(spec.cwd.unwrap().ends_with("malakt-mahoz-cursor"));
        // モデルが空なら、Cursor の標準のモデルに任せる
        let spec = cursor_spec("", "k", "p".into()).unwrap();
        assert!(!spec.args.contains(&"--model".to_owned()));
    }
}
