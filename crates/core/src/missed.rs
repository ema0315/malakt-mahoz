//! 時刻どおりに実行できなかった回の通知。
//!
//! 定時タスク（[`crate::schedule`]）とルーティン（[`crate::routine`]）は、アプリが動いている間だけ
//! 回を実行する。スリープやアプリの終了で時刻が過ぎると、次に動いたときにいちばん新しい 1 回だけを
//! 実行する。そのとき、遅れて実行したことと、実行しなかった回を通知（[`NoticeKind::Missed`]）に残す。

use chrono::NaiveDateTime;
use rusqlite::{params, Connection};

use crate::notice::{insert_plain, NoticeKind};
use crate::{now_ms, Result};

/// 回の時刻からこの分数より後に実行したら、遅れたものとして知らせる。
pub const LATE_MINUTES: i64 = 5;
/// 通知に並べる、実行しなかった回の数。残りは数だけを出す。
const LISTED: usize = 5;

/// 遅れて実行した 1 回。
pub(crate) struct Late<'a> {
    /// 「定時タスク」か「ルーティン」
    pub what: &'a str,
    pub id: &'a str,
    pub name: &'a str,
    /// 実行した回の時刻（`YYYY-MM-DD HH:MM`）
    pub at: &'a str,
    /// 実行しなかった回の時刻。古い順。
    pub skipped: &'a [String],
    pub now: &'a str,
    /// 「作りました」か「始めました」
    pub done: &'a str,
    /// 「作っていない回」か「実行していない回」
    pub left: &'a str,
    /// 通知を押したときに開くタスク。
    pub task_id: Option<&'a str>,
}

fn parse(at: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(at, "%Y-%m-%d %H:%M").ok()
}

/// `12/1 9:00` の形。読めなければそのまま。
fn label(at: &str) -> String {
    parse(at).map_or_else(|| at.to_owned(), |t| t.format("%-m/%-d %-H:%M").to_string())
}

/// 遅れたか、実行しなかった回があれば、通知を作る。作ったら `true`。
pub(crate) fn note(conn: &Connection, late: &Late<'_>) -> Result<bool> {
    let minutes = match (parse(late.at), parse(late.now)) {
        (Some(at), Some(now)) => (now - at).num_minutes(),
        _ => 0,
    };
    if late.skipped.is_empty() && minutes < LATE_MINUTES {
        return Ok(false);
    }
    let Late {
        what, name, done, ..
    } = late;
    let ran = if late.at.get(..10) == late.now.get(..10) {
        parse(late.now).map_or_else(|| late.now.to_owned(), |t| t.format("%-H:%M").to_string())
    } else {
        label(late.now)
    };
    let text = format!("{what}「{name}」: {} の回を {ran} に{done}", label(late.at));
    let excerpt = if late.skipped.is_empty() {
        String::new()
    } else {
        let mut listed: Vec<String> = late
            .skipped
            .iter()
            .take(LISTED)
            .map(|at| label(at))
            .collect();
        if late.skipped.len() > LISTED {
            listed.push(format!("ほか {} 回", late.skipped.len() - LISTED));
        }
        format!(
            "{}（{} 回）: {}",
            late.left,
            late.skipped.len(),
            listed.join("、")
        )
    };
    let dedupe = format!("missed:{}:{}", late.id, late.at);
    let made = insert_plain(conn, NoticeKind::Missed, &text, &excerpt, &dedupe, now_ms())?;
    if let (true, Some(task)) = (made, late.task_id) {
        let title: String = conn.query_row(
            "SELECT title FROM tasks WHERE id = ?1",
            params![task],
            |r| r.get(0),
        )?;
        conn.execute(
            "UPDATE notices SET task_id = ?2, task_title = ?3 WHERE dedupe = ?1",
            params![dedupe, task, title],
        )?;
    }
    Ok(made)
}

#[cfg(test)]
mod tests {
    use crate::notice::NoticeKind;
    use crate::repeat::Rule;
    use crate::routine::RoutinePatch;
    use crate::Store;

    fn missed(s: &Store) -> Vec<(String, String, Option<String>)> {
        s.notices(50)
            .unwrap()
            .into_iter()
            .filter(|n| n.kind == NoticeKind::Missed)
            .map(|n| (n.headline(), n.excerpt, n.task_id))
            .collect()
    }

    #[test]
    fn 時刻どおりに作った定時タスクは知らせない() {
        let mut s = Store::open_in_memory().unwrap();
        s.create_schedule(
            None,
            "人間",
            Some(&Rule::daily("2026-11-27")),
            "2026-11-27 12:00",
        )
        .unwrap();
        // 回は 11/28 0:00。数分の遅れは知らせない
        assert_eq!(s.sweep_schedules("2026-11-28 00:04").unwrap().len(), 1);
        assert!(missed(&s).is_empty());
    }

    #[test]
    fn 遅れて作った定時タスクは作ったタスクを開く通知になる() {
        let mut s = Store::open_in_memory().unwrap();
        s.create_schedule(
            None,
            "人間",
            Some(&Rule::daily("2026-11-27")),
            "2026-11-27 12:00",
        )
        .unwrap();
        // スリープから戻ったのが 8:40
        let made = s.sweep_schedules("2026-11-28 08:40").unwrap();
        assert_eq!(
            missed(&s),
            [(
                "定時タスク「人間」: 11/28 0:00 の回を 8:40 に作りました".to_owned(),
                String::new(),
                Some(made[0].clone())
            )]
        );
        // OS の通知にも出す
        assert_eq!(s.undelivered_notices().unwrap().len(), 1);
    }

    #[test]
    fn 作らなかった回を通知に並べる() {
        let mut s = Store::open_in_memory().unwrap();
        let made = s
            .create_schedule(
                None,
                "人間",
                Some(&Rule::daily("2026-11-27")),
                "2026-11-27 12:00",
            )
            .unwrap();
        // 3 日閉じていた
        s.sweep_schedules("2026-12-01 08:00").unwrap();
        let notes = missed(&s);
        assert_eq!(notes.len(), 1);
        assert_eq!(
            notes[0].0,
            "定時タスク「人間」: 12/1 0:00 の回を 8:00 に作りました"
        );
        assert_eq!(
            notes[0].1,
            "作っていない回（3 回）: 11/28 0:00、11/29 0:00、11/30 0:00"
        );
        // 次の回は時刻どおりなので、通知は増えない
        s.sweep_schedules("2026-12-02 00:00").unwrap();
        assert_eq!(missed(&s).len(), 1);
        // 長く閉じていたら、先頭の 5 回と残りの数
        s.sweep_schedules("2026-12-12 09:30").unwrap();
        let notes = missed(&s);
        let long = notes.iter().find(|n| n.0.contains("12/12")).unwrap();
        assert_eq!(
            long.1,
            "作っていない回（9 回）: 12/3 0:00、12/4 0:00、12/5 0:00、12/6 0:00、12/7 0:00、ほか 4 回"
        );
        assert_eq!(s.schedule(&made.id).unwrap().next_at, "2026-12-13 00:00");
    }

    #[test]
    fn 遅れて始めたルーティンは日をまたいだ時刻も出す() {
        let mut s = Store::open_in_memory().unwrap();
        let rule = Rule {
            time: Some("15:00".into()),
            ..Rule::daily("2026-11-30")
        };
        let r = s
            .create_routine(None, None, "まとめ", Some(&rule), "2026-11-30 12:00")
            .unwrap();
        let patch = RoutinePatch {
            prompt: Some("信頼してわれらの安全".into()),
            ..RoutinePatch::default()
        };
        s.update_routine(&r.id, &patch, "2026-11-30 12:00").unwrap();
        // 時刻どおり
        assert!(s.claim_routine("2026-11-30 15:00").unwrap().is_some());
        assert!(missed(&s).is_empty());
        // 12/1 と 12/2 の回の間、止まっていた
        assert!(s.claim_routine("2026-12-03 09:10").unwrap().is_some());
        assert_eq!(
            missed(&s),
            [(
                "ルーティン「まとめ」: 12/2 15:00 の回を 12/3 9:10 に始めました".to_owned(),
                "実行していない回（1 回）: 12/1 15:00".to_owned(),
                None
            )]
        );
    }

    #[test]
    fn 今すぐ実行と指示のないルーティンは知らせない() {
        let mut s = Store::open_in_memory().unwrap();
        let rule = Rule::daily("2026-11-30");
        let r = s
            .create_routine(None, None, "ら", Some(&rule), "2026-11-30 12:00")
            .unwrap();
        // 指示がなければ、次の時刻だけが進む
        assert!(s.claim_routine("2026-12-05 12:00").unwrap().is_none());
        let patch = RoutinePatch {
            prompt: Some("を維持し".into()),
            ..RoutinePatch::default()
        };
        s.update_routine(&r.id, &patch, "2026-12-05 12:00").unwrap();
        s.run_routine_now(&r.id).unwrap();
        assert!(s.claim_routine("2026-12-05 12:01").unwrap().is_some());
        assert!(missed(&s).is_empty());
    }
}
