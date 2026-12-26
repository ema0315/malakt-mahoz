use std::io::Cursor;
use std::sync::Arc;

use malakt_core::panes::{Dir, Layout};
use malakt_core::timing::{self, Basis, EndBasis, Item, Period, StartBasis};
use malakt_core::view::{self, ListQuery, Timing};
use malakt_core::{archive, Status, Store, Task, TaskDraft};

fn draft(title: &str) -> TaskDraft {
    TaskDraft::titled(title)
}

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

#[test]
fn now_local_is_the_local_clock() {
    let before = chrono::Local::now().naive_local();
    let now = malakt_core::access::now_local();
    let after = chrono::Local::now().naive_local();
    assert!(before <= now && now <= after);
}

#[test]
fn a_child_workspace_takes_the_time_basis_of_its_parent() {
    let mut s = Store::open_in_memory().unwrap();
    let parent = s.create_workspace(None, "q7xk").unwrap();
    let child = s.create_workspace(Some(&parent.id), "r4tn").unwrap();
    let other = s.create_workspace(None, "h2mv").unwrap();
    let basis = Basis::new(StartBasis::InProcess, EndBasis::Completed);
    s.set_workspace_time_basis(&parent.id, Some(basis)).unwrap();
    let workspaces = s.workspaces().unwrap();
    assert_eq!(timing::workspace_basis(&workspaces, &child.id), Some(basis));
    assert_eq!(
        timing::workspace_basis(&workspaces, &parent.id),
        Some(basis)
    );
    assert_eq!(timing::workspace_basis(&workspaces, &other.id), None);
}

#[test]
fn the_all_time_chart_counts_by_year_when_the_work_spans_years() {
    let mut s = Store::open_in_memory().unwrap();
    let made = s.create_task(None, &draft("z3pk")).unwrap();
    let now = {
        use chrono::TimeZone;
        let noon = chrono::NaiveDate::from_ymd_opt(2026, 6, 15)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        chrono::Local
            .from_local_datetime(&noon)
            .earliest()
            .unwrap()
            .timestamp_millis()
    };
    let finished = |days_ago: i64| -> Task {
        let mut t = made.clone();
        t.status = Status::Completed;
        t.started_at = Some(now - days_ago * DAY_MS - DAY_MS);
        t.completed_at = Some(now - days_ago * DAY_MS);
        t
    };
    let tasks = [finished(3 * 366), finished(400), finished(1)];
    let basis = Basis::new(StartBasis::InProcess, EndBasis::Completed);
    let items: Vec<Item> = tasks.iter().map(|task| Item { task, basis }).collect();
    let charts = timing::charts(&items, None, now, Period::All);
    let labels: Vec<String> = charts.trend.iter().map(|b| b.label.clone()).collect();
    assert_eq!(labels, ["2023", "2024", "2025", "2026"]);
    let totals: Vec<usize> = charts.trend.iter().map(|b| b.total()).collect();
    assert_eq!(totals, [1, 0, 1, 1]);
}

#[test]
fn search_texts_given_by_the_caller_are_used_to_find_tasks() {
    let mut s = Store::open_in_memory().unwrap();
    let a = s.create_task(None, &draft("b8wd")).unwrap();
    let b = s.create_task(None, &draft("y6qe")).unwrap();
    let tasks = vec![a, b];
    let name = |id: &str| id.to_owned();
    let texts: Vec<Arc<str>> = vec![
        malakt_core::search::text(&tasks[0], &name, Some("n5ra")).into(),
        malakt_core::search::text(&tasks[1], &name, Some("k9sv")).into(),
    ];
    let timing = Timing {
        workspaces: &[],
        standard: Basis::default(),
        now: malakt_core::model::now_ms(),
    };
    let query = ListQuery {
        q: "k9sv".into(),
        ..Default::default()
    };
    assert_eq!(
        view::apply_timed(&tasks, &query, None, &name, &timing, Some(&texts)),
        [1]
    );
    assert!(view::apply_timed(&tasks, &query, None, &name, &timing, None).is_empty());
}

#[test]
fn swapping_a_pane_with_tabs_moves_all_its_tabs_to_the_neighbouring_place() {
    let mut layout = Layout::default();
    let right = layout.split(Dir::Right);
    let tab = layout.add_tab();
    assert_eq!(layout.panes(), [0, right, tab]);
    layout.swap_dir(Dir::Left);
    assert_eq!(layout.panes(), [right, tab, 0]);
    assert_eq!(layout.tabs(tab), [right, tab]);
    assert_eq!(layout.focus(), tab);
    assert_eq!(layout.neighbor(Dir::Right), Some(0));
}

#[test]
fn due_tasks_follow_edits_and_completion() {
    let mut s = Store::open_in_memory().unwrap();
    let mut first = draft("m3lc");
    first.due = Some("2026-12-01".into());
    let mut second = draft("p7oy");
    second.due = Some("2026-12-02".into());
    let a = s.create_task(None, &first).unwrap();
    let b = s.create_task(None, &second).unwrap();
    let titles = |s: &Store| -> Vec<String> {
        s.listed_due("2026-12-31", None)
            .unwrap()
            .iter()
            .map(|t| t.title.clone())
            .collect()
    };
    assert_eq!(titles(&s), ["m3lc", "p7oy"]);
    let mut renamed = TaskDraft::from(&s.task(&a.id).unwrap());
    renamed.title = "c6ni".into();
    renamed.due = Some("2026-12-03".into());
    s.update_task(&a.id, &renamed).unwrap();
    assert_eq!(titles(&s), ["p7oy", "c6ni"]);
    s.set_task_status(&b.id, Status::Completed).unwrap();
    assert_eq!(titles(&s), ["c6ni"]);
    let mut later = draft("w8dz");
    later.due = Some("2026-12-02".into());
    s.create_task(None, &later).unwrap();
    assert_eq!(titles(&s), ["w8dz", "c6ni"]);
}

#[test]
fn routines_move_to_another_device_with_the_archive() {
    let mut a = Store::open_in_memory().unwrap();
    let bot = a.create_ai_bot("x5gt", "e5tq").unwrap();
    let rule = malakt_core::repeat::Rule::weekly("2026-12-07");
    let made = a
        .create_routine(None, Some(&bot.id), "g7hu", Some(&rule), "2026-12-02 10:00")
        .unwrap();
    let mut zip = Cursor::new(Vec::new());
    archive::export(&a, &mut zip).unwrap();
    let mut b = Store::open_in_memory().unwrap();
    zip.set_position(0);
    archive::import(&mut b, &mut zip).unwrap();
    let moved = b.routine(&made.id).unwrap();
    assert_eq!(moved, a.routine(&made.id).unwrap());
    assert_eq!(moved.name, "g7hu");
    assert_eq!(moved.bot_id, bot.id);
}

#[test]
fn english_weekday_names_pick_the_coming_day() {
    let now = "2026-12-02 10:00";
    let monday = malakt_core::when::parse("monday", now, None);
    let mon = malakt_core::when::parse("mon", now, None);
    let friday = malakt_core::when::parse("Friday", now, None);
    assert_eq!(monday.as_deref(), Some("2026-12-07"));
    assert_eq!(mon, monday);
    assert_eq!(friday.as_deref(), Some("2026-12-04"));
    assert_eq!(
        malakt_core::when::parse("fri 9:30", now, None).as_deref(),
        Some("2026-12-04 09:30")
    );
}

#[test]
fn a_comment_follows_the_one_before_from_the_same_speaker_within_five_minutes() {
    let mut s = Store::open_in_memory().unwrap();
    let me = s.create_person("q7xk", true).unwrap().id;
    let other = s.create_person("r4tn", false).unwrap().id;
    let task = s.create_task(None, &draft("吾輩は")).unwrap();
    let first = s.add_comment(&task.id, Some(&me), "猫である").unwrap();
    let mut next = s.add_comment(&task.id, Some(&me), "名前は").unwrap();
    let theirs = s.add_comment(&task.id, Some(&other), "まだ無い").unwrap();
    next.created_at = first.created_at + view::COMMENT_FOLLOW_MS - 1;
    assert!(view::comment_follows(&first, &next));
    assert!(!view::comment_follows(&next, &theirs));
    next.created_at = first.created_at + view::COMMENT_FOLLOW_MS;
    assert!(!view::comment_follows(&first, &next));
}

#[test]
fn a_setting_changes_from_what_another_connection_saved_last() {
    let shared_in_memory = "file:/q7xk2mvp?vfs=memdb";
    let mut one = Store::open(shared_in_memory).unwrap();
    let mut two = Store::open(shared_in_memory).unwrap();
    let append = |word: &'static str| {
        move |now: Option<String>| Some(format!("{}{word}", now.unwrap_or_default()))
    };
    one.change_setting("q7xk2mvp", append("w3nq")).unwrap();
    two.change_setting("q7xk2mvp", append("8tdz")).unwrap();
    assert_eq!(
        one.setting("q7xk2mvp").unwrap().as_deref(),
        Some("w3nq8tdz")
    );
    one.change_setting("q7xk2mvp", |_| None).unwrap();
    assert_eq!(two.setting("q7xk2mvp").unwrap(), None);
}

#[test]
fn a_task_pushed_a_week_later_moves_in_the_due_list_and_comes_back_on_undo() {
    let mut s = Store::open_in_memory().unwrap();
    let mut first = draft("q7xk2mvp");
    first.start = Some("2026-12-01".into());
    first.due = Some("2026-12-02".into());
    let mut second = draft("w3n8c5rd");
    second.due = Some("2026-12-05".into());
    let a = s.create_task(None, &first).unwrap();
    s.create_task(None, &second).unwrap();
    let titles = |s: &Store| -> Vec<String> {
        s.listed_due("2026-12-31", None)
            .unwrap()
            .iter()
            .map(|t| t.title.clone())
            .collect()
    };
    assert_eq!(titles(&s), ["q7xk2mvp", "w3n8c5rd"]);
    s.undo_mark().unwrap();
    let mut pushed = TaskDraft::from(&s.task(&a.id).unwrap());
    pushed.start = Some("2026-12-08".into());
    pushed.due = Some("2026-12-09".into());
    s.update_task(&a.id, &pushed).unwrap();
    assert_eq!(s.task(&a.id).unwrap().due.as_deref(), Some("2026-12-09"));
    assert_eq!(titles(&s), ["w3n8c5rd", "q7xk2mvp"]);
    assert!(s.undo().unwrap());
    assert_eq!(s.task(&a.id).unwrap().due.as_deref(), Some("2026-12-02"));
    assert_eq!(titles(&s), ["q7xk2mvp", "w3n8c5rd"]);
}
