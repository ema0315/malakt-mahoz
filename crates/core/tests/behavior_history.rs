use malakt_core::history::{self, events, field_change, status_verb, Names};
use malakt_core::timing::{Basis, EndBasis, StartBasis};
use malakt_core::{Actor, Change, Status};

struct Fake;

impl Names for Fake {
    fn person(&self, id: &str) -> String {
        format!("p-{id}")
    }
    fn workspace(&self, id: &str) -> String {
        format!("w-{id}")
    }
    fn task(&self, id: &str) -> String {
        format!("t-{id}")
    }
    fn self_id(&self) -> Option<&str> {
        Some("q7xk")
    }
}

fn change(field: &str, old: &str, new: &str) -> Change {
    Change {
        id: format!("c-{field}"),
        task_id: "r4tn".into(),
        field: field.into(),
        old_value: old.into(),
        new_value: new.into(),
        created_at: 1_000_000,
        actor: Actor::Me,
    }
}

fn texts(field: &str, old: &str, new: &str) -> Vec<String> {
    let entry = &history::entries(&[change(field, old, new)])[0];
    events(entry, &Fake, &[])
        .into_iter()
        .map(|e| e.text)
        .collect()
}

fn values(field: &str, old: &str, new: &str) -> (String, String) {
    let c = field_change(&change(field, old, new), &Fake).unwrap();
    (c.before, c.after)
}

#[test]
fn status_verbs_name_the_new_status() {
    assert_eq!(status_verb(None, Status::Completed), "完了にしました");
    assert_eq!(
        status_verb(Some(Status::InProcess), Status::Cancelled),
        "中止にしました"
    );
    assert_eq!(
        status_verb(Some(Status::InProcess), Status::NeedsAction),
        "未着手に戻しました"
    );
    assert_eq!(
        status_verb(Some(Status::Completed), Status::NeedsAction),
        "再開しました"
    );
    assert_eq!(
        status_verb(Some(Status::NeedsAction), Status::InProcess),
        "進行中にしました"
    );
}

#[test]
fn status_changes_read_as_what_was_done() {
    assert_eq!(
        texts("status", "in_process", "cancelled"),
        ["中止にしました"]
    );
    assert_eq!(
        texts("status", "needs_action", "in_process"),
        ["進行中にしました"]
    );
    assert_eq!(
        texts("status", "completed", "needs_action"),
        ["再開しました"]
    );
}

#[test]
fn title_changes_say_whether_it_was_set_changed_or_emptied() {
    assert_eq!(
        texts("title", "", "h2mv"),
        ["タイトルを「h2mv」に設定しました"]
    );
    assert_eq!(
        texts("title", "h2mv", "z3pk"),
        ["タイトルを「h2mv」から「z3pk」に変更しました"]
    );
    assert_eq!(texts("title", "h2mv", ""), ["タイトルを空にしました"]);
}

#[test]
fn priority_changes_say_whether_it_was_set_changed_or_removed() {
    let set = texts("priority", "0", "1");
    assert_eq!(set.len(), 1);
    assert!(set[0].starts_with("優先度を「") && set[0].ends_with("」に設定しました"));
    let changed = texts("priority", "1", "9");
    assert!(changed[0].ends_with("」に変更しました"), "{changed:?}");
    assert_eq!(texts("priority", "1", "0"), ["優先度を外しました"]);
}

#[test]
fn estimate_changes_use_the_estimate_label() {
    let three_hours = malakt_core::estimate::parse("3時間").unwrap().to_iso();
    let one_day = malakt_core::estimate::parse("1日").unwrap().to_iso();
    assert_eq!(
        texts("estimate", "", &three_hours),
        ["予想工数を「3時間」に設定しました"]
    );
    assert_eq!(
        texts("estimate", &three_hours, &one_day),
        ["予想工数を「1日」に変更しました"]
    );
    assert_eq!(texts("estimate", &one_day, ""), ["予想工数を外しました"]);
    assert_eq!(
        values("estimate", &three_hours, &one_day),
        ("3時間".to_owned(), "1日".to_owned())
    );
}

#[test]
fn time_basis_changes_use_the_basis_label() {
    let basis = Basis::new(StartBasis::InProcess, EndBasis::Completed).code();
    assert_eq!(
        texts("time_basis", "", &basis),
        ["所要時間の基準を「進行中にした時 → 完了にした時」に変更しました"]
    );
    assert_eq!(
        texts("time_basis", &basis, ""),
        ["所要時間の基準を標準に戻しました"]
    );
    assert_eq!(
        values("time_basis", "", &basis),
        (String::new(), "進行中にした時 → 完了にした時".to_owned())
    );
}

#[test]
fn parent_workspace_and_description_changes_read_as_what_was_done() {
    assert_eq!(texts("parent", "b8wd", ""), ["親タスクを外しました"]);
    assert_eq!(
        texts("parent", "", "b8wd"),
        ["親タスクを「t-b8wd」に設定しました"]
    );
    assert_eq!(
        texts("workspace", "y6qe", ""),
        ["どのワークスペースにも入れない状態にしました"]
    );
    assert_eq!(texts("workspace", "", "y6qe"), ["「w-y6qe」に移しました"]);
    assert_eq!(
        texts("link", "y6qe", ""),
        ["「w-y6qe」での表示をやめました"]
    );
    assert_eq!(texts("description", "", "n5ra"), ["説明を追加しました"]);
    assert_eq!(texts("description", "n5ra", "k9sv"), ["説明を編集しました"]);
    assert_eq!(texts("description", "n5ra", ""), ["説明を削除しました"]);
}

#[test]
fn due_changes_say_whether_it_was_set_changed_or_removed() {
    assert_eq!(texts("due", "2026-12-01", ""), ["期限を外しました"]);
    let set = texts("due", "", "2030-01-02");
    assert_eq!(set, ["期限を 2030/1/2 に設定しました"]);
    let changed = texts("due", "2030-01-02", "2030-01-03 09:30");
    assert_eq!(changed.len(), 1);
    assert!(
        changed[0].starts_with("期限を 2030/1/3 ") && changed[0].ends_with("に変更しました"),
        "{changed:?}"
    );
}
