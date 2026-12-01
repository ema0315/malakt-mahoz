//! すべてのウィンドウで共有するデータ。

use gpui_kit::*;
use malakt_core::{lock, Store};

pub struct Db {
    pub store: Store,
    /// ロックを解除済みか。ロックが無効なら最初から `true`。
    pub unlocked: bool,
    /// パスキーの確認の答えを待っているか。待っている間は、もう 1 つ確認を出さない。
    pub verifying: bool,
    /// 添付を外のアプリで開くときに、中身を一時的に書き出す場所。
    pub opened_dir: std::path::PathBuf,
    /// 最後に見た、データベースの外からの変更の番号。
    data_version: i64,
    /// 外のコマンドに向けた「解除している」印を最後に書いた時刻（UNIX 秒）。書いていなければ `None`。
    open_mark: Option<i64>,
    /// 「解除している」印を消してある。消してある間は、消し直さない。
    mark_cleared: bool,
    /// どれかのウィンドウで最後にキーやマウスを使った時刻（UNIX 秒）。自動でロックするときに見る。
    pub last_input: i64,
    /// 次に期限を知らせる時刻（UNIX 秒）。この時刻が来たら、全ウィンドウを読み直させて通知を作る。
    pub next_alert: Option<i64>,
    /// 繰り返しの次の回を作れなかった理由。画面がエラーとして出す。
    pub repeat_error: Option<String>,
    /// GitHub の PR の時刻を読めなかった理由と、その番号（出すたびに増える）。画面がエラーとして出す。
    pub pr_error: Option<(u64, String)>,
    /// 消したアーティファクトのページの保存先を消せなかった理由と、その番号（出すたびに増える）。
    /// 画面がエラーとして出す。
    pub artifact_error: Option<(u64, String)>,
    /// 別のプロセスのウィンドウの写し。ロックの状態は親から届き、解除の印・自動のロック・
    /// 繰り返しの次の回は親に任せる。
    remote: bool,
    /// 親に最後に知らせた、キーやマウスを使った時刻（写し）。
    input_sent: i64,
}

/// 別のプロセスと分け合うときの名前（[`crate::ipc`]）。
pub const KEY: &str = "db";

/// 親に操作を知らせる間隔（秒、写し）。自動でロックするまでの時間（分単位）より十分短くする。
const INPUT_EVERY: i64 = 15;

/// 写しから持ち主へ送る、ロックとデータベースの操作。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    /// 写しのウィンドウでロックした。
    Lock,
    /// 写しのウィンドウで、パスキーで確認してロックを解除した。
    Unlock,
    /// 写しのウィンドウで、時刻 `at`（UNIX 秒）にキーやマウスを使った。
    Input { at: i64 },
    /// 写しがデータベースを書き換えた。持ち主とほかの写しが読み直す。
    Changed,
}

impl crate::ipc::Shared for Db {
    type Cmd = Cmd;

    fn shown(
        &self,
        _only: Option<&std::collections::HashSet<String>>,
        _cx: &App,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut fields = serde_json::Map::new();
        fields.insert("unlocked".into(), self.unlocked.into());
        fields
    }

    fn take(&mut self, fields: serde_json::Map<String, serde_json::Value>, cx: &mut Context<Self>) {
        if let Some(unlocked) = crate::ipc::field::<bool>(&fields, "unlocked") {
            if self.unlocked != unlocked {
                self.unlocked = unlocked;
                if !unlocked {
                    self.clear_opened();
                }
                cx.notify();
            }
        }
    }

    fn run(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        let now = unix_now();
        match cmd {
            Cmd::Lock => {
                if self.unlocked && lock::is_enabled(&self.store).unwrap_or(false) {
                    self.unlocked = false;
                    self.sync_open_mark(now);
                    self.clear_opened();
                    cx.notify();
                }
            }
            Cmd::Unlock => {
                self.last_input = now;
                if !self.unlocked {
                    self.unlocked = true;
                    self.sync_open_mark(now);
                    cx.notify();
                }
            }
            Cmd::Input { at } => self.last_input = self.last_input.max(at),
            Cmd::Changed => {
                if self.changed_outside() {
                    cx.notify();
                }
            }
        }
    }

    fn take_event(&mut self, event: serde_json::Value, cx: &mut Context<Self>) {
        // 持ち主かほかの写しがデータベースを書き換えた
        if event.get("changed").is_some() && self.changed_outside() {
            cx.notify();
        }
    }
}

/// 解除の印を書き直す間隔（秒）。[`lock::OPEN_FOR`] より十分短くする。
const OPEN_MARK_EVERY: i64 = 60;

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 共有データへの入口。どのウィンドウも同じ [`Db`] を見て、変更の通知を受ける。
pub struct Shared(pub Entity<Db>);

impl Global for Shared {}

/// 添付を外のアプリで開くときに、中身を一時的に書き出す場所の親。プロファイルごとに分ける
/// （起動したときに消すので、ほかのプロファイルが開いているものを消さない）。
fn opened_root() -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "malakt-mahoz-opened{}",
        crate::profiles::suffix_of(&crate::profiles::current_id())
    ))
}

/// 前回の実行が残した一時ファイルを消す。起動時に 1 回呼ぶ。
pub fn clear_stale_opened() {
    let _ = std::fs::remove_dir_all(opened_root());
}

impl Db {
    fn new(store: Store, unlocked: bool) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let opened_dir = opened_root().join(format!("{}-{n}", std::process::id()));
        let data_version = store.data_version().unwrap_or(0);
        Self {
            store,
            unlocked,
            verifying: false,
            opened_dir,
            data_version,
            open_mark: None,
            mark_cleared: false,
            last_input: unix_now(),
            next_alert: None,
            repeat_error: None,
            pr_error: None,
            artifact_error: None,
            remote: false,
            input_sent: 0,
        }
    }

    /// 時刻が来た繰り返しの次の回と、定時タスクのタスクを作る。作ったら `true`。
    /// 作れなかったときは、その理由を [`Db::repeat_error`] に入れる（次に作れたら消す）。
    pub fn sweep_repeats(&mut self, now: &str) -> bool {
        let mut made = false;
        let mut errors = Vec::new();
        match self.store.sweep_repeats(now) {
            Ok(ids) => made |= !ids.is_empty(),
            Err(error) => errors.push(format!("繰り返しの次の回を作れませんでした: {error}")),
        }
        match self.store.sweep_schedules(now) {
            Ok(ids) => made |= !ids.is_empty(),
            Err(error) => errors.push(format!("定時タスクのタスクを作れませんでした: {error}")),
        }
        let error = (!errors.is_empty()).then(|| errors.join("\n"));
        let changed = self.repeat_error != error;
        self.repeat_error = error;
        made || changed
    }

    /// 操作がないまま、自動でロックする時間が過ぎたか。ロックが無効なときと、
    /// もうロックしているときは `false`。
    pub fn idle_lock_due(&self, now: i64) -> bool {
        // 写しは、ほかのウィンドウの操作を知らない。持ち主が、全部のウィンドウの操作から決める
        !self.remote
            && self.unlocked
            && lock::is_enabled(&self.store).unwrap_or(false)
            && lock::auto_after(&self.store)
                .ok()
                .flatten()
                .is_some_and(|minutes| lock::idle_long_enough(self.last_input, now, minutes))
    }

    /// 外のコマンド（MCP サーバーなど）に向けた「解除している」印を、今の状態に合わせる。
    /// ロックが有効で解除している間は印を書き直し、ロックしている間は印を消す。
    /// 起動時、解除・ロックのあと、それと定期的に呼ぶ。
    pub fn sync_open_mark(&mut self, now: i64) {
        if self.remote {
            // 印は持ち主（親）が書く。写しが消すと、解除している間も外のコマンドが読めなくなる
            return;
        }
        let open = self.unlocked && lock::is_enabled(&self.store).unwrap_or(false);
        if !open {
            // ロックが無効なら印は要らない。前に書いた印や、落ちた実行が残した印も消す。
            // 2 秒ごとに呼ばれるので、消したあとはデータベースに触らない
            if !self.mark_cleared && lock::mark_closed(&mut self.store).is_ok() {
                self.open_mark = None;
                self.mark_cleared = true;
            }
        } else if self
            .open_mark
            .is_none_or(|at| (now - at).abs() >= OPEN_MARK_EVERY)
            && lock::mark_open(&mut self.store, now).is_ok()
        {
            self.open_mark = Some(now);
            self.mark_cleared = false;
        }
    }

    /// 解除の印を消す。アプリを閉じるときに呼ぶ。
    pub fn close_open_mark(&mut self) {
        if self.remote {
            return;
        }
        if lock::mark_closed(&mut self.store).is_ok() {
            self.open_mark = None;
            self.mark_cleared = true;
        }
    }

    /// 知らせる時刻が来た期限の通知を作り、まだ OS に出していない通知を取り出す。
    /// 取り出したものは「出した」と記録するので、どのウィンドウから呼んでも 1 回しか出ない。
    /// 戻り値は、出す通知と、ほかのウィンドウに知らせる変更があったか。
    pub fn take_notices(&mut self, now: i64) -> (Vec<malakt_core::notice::Notice>, bool) {
        let sweep = self.store.sweep_due_alerts(now).unwrap_or_default();
        self.next_alert = sweep.next;
        let made = sweep.made;
        let pending = self.store.undelivered_notices().unwrap_or_default();
        if !pending.is_empty() {
            let ids: Vec<_> = pending.iter().map(|n| n.id.clone()).collect();
            let _ = self.store.mark_notices_delivered(&ids);
        }
        (pending, made > 0)
    }

    /// 別のプロセスのウィンドウの写しか（ロックと通知は親のプロセスが持つ）。
    pub fn is_remote(&self) -> bool {
        self.remote
    }

    /// ほかのプロセス（完了チケットのコマンドなど）がデータベースを書き換えたか。
    pub fn changed_outside(&mut self) -> bool {
        let version = self.store.data_version().unwrap_or(self.data_version);
        std::mem::replace(&mut self.data_version, version) != version
    }

    /// 開くために書き出したファイルを消す。ロック時と終了時に呼び、ディスクに残さない。
    pub fn clear_opened(&self) {
        let _ = std::fs::remove_dir_all(&self.opened_dir);
    }
}

impl Drop for Db {
    fn drop(&mut self) {
        self.clear_opened();
    }
}

pub fn init(mut store: Store, cx: &mut App) {
    // 自分はいつでも担当に選べるようにしておく
    let _ = store.ensure_self();
    let unlocked = !lock::is_enabled(&store).unwrap_or(false);
    let remote = crate::ipc::is_child(cx);
    let db = cx.new(|_| {
        let mut db = Db::new(store, unlocked);
        db.remote = remote;
        db.sync_open_mark(unix_now());
        db
    });
    cx.set_global(Shared(db.clone()));
    // ロックの状態とデータベースの変更を、別のプロセスのウィンドウと分け合う
    if remote {
        crate::ipc::hold(KEY, &db, cx);
        cx.observe(&db, |_, cx| {
            // 書き換えたことを持ち主に知らせる。読み直すだけの写しでは、持ち主は何も変わらない
            crate::ipc::call(KEY, &Cmd::Changed, cx);
        })
        .detach();
    } else {
        crate::ipc::share(KEY, &db, cx);
        cx.observe(&db, |_, cx| {
            if crate::ipc::child_count(cx) > 0 {
                crate::ipc::send_event(KEY, serde_json::json!({ "changed": true }), cx);
            }
        })
        .detach();
    }
}

/// ロックを解除した（パスキーで確認できた）。全部のウィンドウで解除する。
pub fn unlock(cx: &mut App) {
    let db = shared(cx);
    let remote = db.read(cx).remote;
    db.update(cx, |db, cx| {
        db.unlocked = true;
        cx.notify();
    });
    if remote {
        if !crate::ipc::call(KEY, &Cmd::Unlock, cx) {
            eprintln!("ロックを解除したことを、ほかのウィンドウに送れませんでした");
        }
    } else {
        sync_open_mark(cx);
    }
}

pub fn shared(cx: &App) -> Entity<Db> {
    cx.global::<Shared>().0.clone()
}

/// キーやマウスを使ったことを記録する。自動でロックするまでの時間は、ここから数え直す。
pub fn note_input(cx: &mut App) {
    let now = unix_now();
    let db = shared(cx);
    // 同じ秒のうちは書き直さない（マウスを動かしている間は何度も呼ばれる）
    if db.read(cx).last_input != now {
        db.update(cx, |db, _| db.last_input = now);
    }
    let (remote, sent) = {
        let db = db.read(cx);
        (db.remote, db.input_sent)
    };
    if remote && now - sent >= INPUT_EVERY {
        db.update(cx, |db, _| db.input_sent = now);
        // 親が終わっていれば、このウィンドウもすぐ閉じる
        crate::ipc::call(KEY, &Cmd::Input { at: now }, cx);
    }
}

/// ウィンドウの中のマウスの操作を見張る部品。ウィンドウの一番外側に置く。
/// キーは [`watch_keys`] でアプリ全体を見張る。
pub fn input_watcher() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, _, window, _| {
            // ほかの部品が受け止めた操作も数えるよう、外から内へ届く途中（Capture）で見る
            window.on_mouse_event(|_: &MouseDownEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    note_input(cx);
                }
            });
            window.on_mouse_event(|_: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    note_input(cx);
                }
            });
            window.on_mouse_event(|_: &ScrollEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    note_input(cx);
                }
            });
        },
    )
    .absolute()
    .size_full()
}

/// どのウィンドウでキーを押しても、操作として記録する。起動時に 1 回呼ぶ。
pub fn watch_keys(cx: &mut App) {
    // ターミナルのように、キーを自分で受け止める部品の入力も数えるよう、届く前に見る
    cx.intercept_keystrokes(|_, _, cx| note_input(cx)).detach();
}

/// 操作がないまま、自動でロックする時間が過ぎていたらロックする。
pub fn lock_if_idle(now: i64, cx: &mut App) {
    if shared(cx).read(cx).idle_lock_due(now) {
        lock_now(cx);
    }
}

/// ロックが有効か。
pub fn lock_enabled(cx: &App) -> bool {
    lock::is_enabled(&shared(cx).read(cx).store).unwrap_or(false)
}

/// すべてのウィンドウをロックする。ロックが無効なら何もしない。
pub fn lock_now(cx: &mut App) {
    let remote = shared(cx).update(cx, |db, cx| {
        if lock::is_enabled(&db.store).unwrap_or(false) {
            db.unlocked = false;
            db.sync_open_mark(unix_now());
            db.clear_opened();
            cx.notify();
        }
        db.remote
    });
    // ほかのプロセスのウィンドウもロックする（このウィンドウは先にロックしておく）
    if remote && !crate::ipc::call(KEY, &Cmd::Lock, cx) {
        eprintln!("ロックしたことを、ほかのウィンドウに送れませんでした");
    }
}

/// ロックの解除・有効化のあとに呼ぶ。外のコマンドに向けた印を、今の状態に合わせる。
/// 自動でロックするまでの時間も、ここから数え直す。
pub fn sync_open_mark(cx: &mut App) {
    shared(cx).update(cx, |db, _| {
        let now = unix_now();
        db.last_input = now;
        db.sync_open_mark(now);
    });
}

/// アプリを閉じるときに呼ぶ。閉じたあとは、ロックが有効なら外のコマンドから読めない。
pub fn close_open_mark(cx: &mut App) {
    if let Some(shared) = cx.try_global::<Shared>() {
        shared.0.clone().update(cx, |db, _| db.close_open_mark());
    }
}

/// 外からの変更を見張る間隔。MCP サーバーやコマンドからの変更を、すぐ画面に出す。
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// 外からの変更と日付の変わり目、期限を知らせる時刻を見張る。2 秒ごとに確かめ、変わっていたら
/// 全ウィンドウを読み直させる（読み直しのときに、期限の通知も作られる）。
/// 時刻が来た繰り返しの次の回と、定時タスクのタスクを作る（ロック中も）。
/// 操作がないまま決めた時間が過ぎたら、ロックする。
pub fn watch(cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut day = malakt_core::view::today();
        loop {
            cx.background_executor().timer(WATCH_EVERY).await;
            let today = malakt_core::view::today();
            let new_day = std::mem::replace(&mut day, today.clone()) != today;
            cx.update(|cx| {
                lock_if_idle(unix_now(), cx);
                let outside = shared(cx).update(cx, |db, cx| {
                    db.sync_open_mark(unix_now());
                    let alert_due = db.next_alert.is_some_and(|at| unix_now() >= at);
                    // 繰り返しの次の回は持ち主（親）が作る。2 つのプロセスで作ると重なる
                    let repeated = !db.remote && db.sweep_repeats(&malakt_core::view::now());
                    let outside = db.changed_outside();
                    if outside || new_day || alert_due || repeated {
                        cx.notify();
                    }
                    outside
                });
                if outside {
                    crate::pr_times::nudge(cx);
                    // MCP のサーバーが頼んだ、最前面の表示の切り替え
                    crate::on_top::answer_asks(cx);
                }
                crate::pr_times::tick(cx);
                crate::profile_menu::tick(cx);
            });
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::{Db, OPEN_MARK_EVERY};
    use malakt_core::{lock, Store};

    #[test]
    fn the_open_mark_follows_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        // 外のコマンドと同じように、別の接続から見る
        let outside = Store::open(&path).unwrap();
        let allows = |now| lock::allows_outside(&outside, now).unwrap();

        let mut store = Store::open(&path).unwrap();
        lock::enable(&mut store).unwrap();
        // 落ちた実行が残した印は、起動したとき（ロックしている）に消える
        lock::mark_open(&mut store, 1_000).unwrap();
        let mut db = Db::new(store, false);
        db.sync_open_mark(1_000);
        assert!(!allows(1_000));

        // 解除すると読める。印は 1 分ごとに書き直す
        db.unlocked = true;
        db.sync_open_mark(1_000);
        assert!(allows(1_000));
        db.sync_open_mark(1_000 + OPEN_MARK_EVERY - 1);
        assert!(!allows(1_001 + lock::OPEN_FOR));
        db.sync_open_mark(1_000 + OPEN_MARK_EVERY);
        assert!(allows(1_001 + lock::OPEN_FOR));

        // ロックすると、すぐ読めなくなる
        db.unlocked = false;
        db.sync_open_mark(1_100);
        assert!(!allows(1_100));

        // 閉じるときも消す
        db.unlocked = true;
        db.sync_open_mark(1_200);
        assert!(allows(1_200));
        db.close_open_mark();
        assert!(!allows(1_200));

        // ロックが無効なら、印は書かない（読めるのは変わらない）
        lock::disable(&mut db.store).unwrap();
        db.sync_open_mark(1_300);
        assert!(db.open_mark.is_none());
        assert!(allows(9_999));
    }

    #[test]
    fn idle_lock_waits_for_the_chosen_minutes() {
        let mut db = Db::new(Store::open_in_memory().unwrap(), true);
        db.last_input = 1_000;
        // ロックが無効なら、時間を選んでいてもロックしない
        lock::set_auto_after(&mut db.store, Some(5)).unwrap();
        assert!(!db.idle_lock_due(1_000 + 3_600));
        lock::enable(&mut db.store).unwrap();
        assert!(!db.idle_lock_due(1_000 + 5 * 60 - 1));
        assert!(db.idle_lock_due(1_000 + 5 * 60));
        // 操作したら数え直す
        db.last_input = 1_200;
        assert!(!db.idle_lock_due(1_000 + 5 * 60));
        // 「しない」なら、いくら待ってもロックしない
        lock::set_auto_after(&mut db.store, None).unwrap();
        assert!(!db.idle_lock_due(1_000 + 86_400));
        // もうロックしているなら、もう一度はロックしない
        lock::set_auto_after(&mut db.store, Some(1)).unwrap();
        db.unlocked = false;
        assert!(!db.idle_lock_due(1_000 + 86_400));
    }
}
