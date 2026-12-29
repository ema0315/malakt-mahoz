use chrono::NaiveDateTime;
use malakt_words::say;
use rusqlite::{params, Connection};

use crate::notice::{insert_plain, NoticeKind};
use crate::{now_ms, Result};

pub const LATE_MINUTES: i64 = 5;
const LISTED: usize = 5;

pub(crate) struct Late<'a> {
    pub what: &'a str,
    pub id: &'a str,
    pub name: &'a str,
    pub at: &'a str,
    pub skipped: &'a [String],
    pub now: &'a str,
    pub done: &'a str,
    pub left: &'a str,
    pub task_id: Option<&'a str>,
}

fn parse(at: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(at, "%Y-%m-%d %H:%M").ok()
}

fn label(at: &str) -> String {
    parse(at).map_or_else(|| at.to_owned(), |t| t.format("%-m/%-d %-H:%M").to_string())
}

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
    let text = say!(
        "{what}「{name}」: {at} の回を {ran} に{done}",
        what,
        name,
        at = label(late.at),
        ran,
        done
    );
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
            listed.push(say!("ほか {n} 回", n = late.skipped.len() - LISTED));
        }
        say!(
            "{left}（{n} 回）: {times}",
            left = late.left,
            n = late.skipped.len(),
            times = listed.join(say!("、"))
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
        let made = s.sweep_schedules("2026-11-28 08:40").unwrap();
        assert_eq!(
            missed(&s),
            [(
                "定時タスク「人間」: 11/28 0:00 の回を 8:40 に作りました".to_owned(),
                String::new(),
                Some(made[0].clone())
            )]
        );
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
        s.sweep_schedules("2026-12-02 00:00").unwrap();
        assert_eq!(missed(&s).len(), 1);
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
            prompt: Some("がつかぬ何でも薄暗い".into()),
            ..RoutinePatch::default()
        };
        s.update_routine(&r.id, &patch, "2026-11-30 12:00").unwrap();
        assert!(s.claim_routine("2026-11-30 15:00").unwrap().is_some());
        assert!(missed(&s).is_empty());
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
        assert!(s.claim_routine("2026-12-05 12:00").unwrap().is_none());
        let patch = RoutinePatch {
            prompt: Some("ある吾輩".into()),
            ..RoutinePatch::default()
        };
        s.update_routine(&r.id, &patch, "2026-12-05 12:00").unwrap();
        s.run_routine_now(&r.id).unwrap();
        assert!(s.claim_routine("2026-12-05 12:01").unwrap().is_some());
        assert!(missed(&s).is_empty());
    }

    #[test]
    fn 作らなかった回は五つまで並べて残りは数で出す() {
        let listed = "11/28 0:00、11/29 0:00、11/30 0:00、12/1 0:00、12/2 0:00";
        for (now, excerpt) in [
            (
                "2026-12-03 08:00",
                format!("作っていない回（5 回）: {listed}"),
            ),
            (
                "2026-12-04 08:00",
                format!("作っていない回（6 回）: {listed}、ほか 1 回"),
            ),
        ] {
            let mut s = Store::open_in_memory().unwrap();
            s.create_schedule(
                None,
                "人間",
                Some(&Rule::daily("2026-11-27")),
                "2026-11-27 12:00",
            )
            .unwrap();
            s.sweep_schedules(now).unwrap();
            assert_eq!(missed(&s)[0].1, excerpt);
        }
    }
}
