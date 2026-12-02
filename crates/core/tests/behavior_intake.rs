use std::collections::HashMap;
use std::io::Write;

use malakt_core::intake::{read_bytes, slack, FileOptions, Source};
use serde_json::json;

#[test]
fn a_slack_user_is_named_by_the_display_name_then_the_real_name_then_the_handle() {
    let display = json!({"user": {"name": "q7xk", "real_name": "r4tn", "profile": {"display_name": "h2mv", "real_name": "z3pk"}}});
    assert_eq!(slack::user_name(&display).as_deref(), Some("h2mv"));
    let real =
        json!({"user": {"name": "q7xk", "profile": {"display_name": " ", "real_name": "z3pk"}}});
    assert_eq!(slack::user_name(&real).as_deref(), Some("z3pk"));
    let top_real = json!({"user": {"name": "q7xk", "real_name": "r4tn", "profile": {}}});
    assert_eq!(slack::user_name(&top_real).as_deref(), Some("r4tn"));
    let handle = json!({"user": {"name": "q7xk"}});
    assert_eq!(slack::user_name(&handle).as_deref(), Some("q7xk"));
}

#[test]
fn a_slack_list_with_the_schema_under_list_is_read_the_same_way() {
    let value = json!({
        "ok": true,
        "list": {"schema": [
            {"id": "C1", "name": "Name", "type": "text", "is_primary_column": true},
            {"id": "C2", "name": "Due date", "type": "date"}
        ]},
        "items": [
            {"id": "R1", "fields": [
                {"column_id": "C1", "text": "b8wd"},
                {"column_id": "C2", "date": ["2026-12-03"]}
            ]}
        ]
    });
    let batch = slack::list_items(&value, &HashMap::new(), None);
    assert_eq!(batch.items.len(), 1);
    assert_eq!(batch.items[0].title, "b8wd");
    assert_eq!(batch.items[0].due.as_deref(), Some("2026-12-03"));
}

#[test]
fn urls_in_a_notion_csv_are_split_on_spaces_and_commas() {
    let csv = "Name,Status,URL\ny6qe,Not started,\"https://n5ra.example/a1 http://k9sv.example/b2,https://m3lc.example/c3 p7oy\"\n";
    let batch = read_bytes(csv.as_bytes(), "q7xk.csv", &FileOptions::default()).unwrap();
    assert_eq!(batch.source, Source::Notion);
    assert_eq!(
        batch.items[0].urls,
        [
            "https://n5ra.example/a1",
            "http://k9sv.example/b2",
            "https://m3lc.example/c3"
        ]
    );
}

#[test]
fn a_notion_page_whose_title_has_a_slash_is_matched_by_its_file_name() {
    let id = "0123456789abcdef0123456789abcdef";
    let mut bytes = Vec::new();
    {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(&mut bytes));
        let opt = zip::write::SimpleFileOptions::default();
        z.start_file("c6ni 1111111111111111aaaaaaaaaaaaaaaa.csv", opt)
            .unwrap();
        z.write_all("Name,Status\nw8dz/x5gt,Not started\n".as_bytes())
            .unwrap();
        z.start_file(format!("c6ni/w8dzx5gt {id}.md"), opt).unwrap();
        z.write_all("# w8dz/x5gt\n\nStatus: Not started\n\ne5tq\n".as_bytes())
            .unwrap();
        z.finish().unwrap();
    }
    let batch = read_bytes(&bytes, "c6ni.zip", &FileOptions::default()).unwrap();
    assert_eq!(batch.items.len(), 1);
    let item = &batch.items[0];
    assert_eq!(item.title, "w8dz/x5gt");
    assert_eq!(item.key, id);
    assert_eq!(item.description, "e5tq");
}
