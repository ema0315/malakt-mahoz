use std::borrow::Cow;

use serde_json::{json, Map, Value};

use super::skills_of;
use crate::toolbox::READ_TOOLS;
use crate::tools::TERMINAL;
use crate::wire::Turn;

const WORTH_CHARS: usize = 2_000;

const ROWS: usize = 3;

fn empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(list) => list.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

pub(super) fn packed(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(_, value)| !empty(value))
                .map(|(key, value)| (key.clone(), packed(value)))
                .collect(),
        ),
        Value::Array(list) if list.len() >= ROWS && list.iter().all(Value::is_object) => {
            table(&list.iter().map(packed).collect::<Vec<_>>())
        }
        Value::Array(list) => Value::Array(list.iter().map(packed).collect()),
        other => other.clone(),
    }
}

fn table(rows: &[Value]) -> Value {
    let objects: Vec<&Map<String, Value>> = rows.iter().filter_map(Value::as_object).collect();
    let mut columns: Vec<&String> = Vec::new();
    for key in objects.iter().flat_map(|object| object.keys()) {
        if !columns.contains(&key) {
            columns.push(key);
        }
    }
    let rows: Vec<Vec<Value>> = objects
        .iter()
        .map(|object| {
            columns
                .iter()
                .map(|key| object.get(*key).cloned().unwrap_or(Value::Null))
                .collect()
        })
        .collect();
    json!({"columns": columns, "rows": rows})
}

fn smaller(turn: &Turn) -> Option<Turn> {
    let Turn::Tool {
        id,
        name,
        output,
        is_error: false,
    } = turn
    else {
        return None;
    };
    if output.len() <= WORTH_CHARS
        || name == READ_TOOLS
        || name == TERMINAL
        || !skills_of(turn).is_empty()
    {
        return None;
    }
    let short = packed(&serde_json::from_str(output).ok()?).to_string();
    (short.len() < output.len()).then(|| Turn::Tool {
        id: id.clone(),
        name: name.clone(),
        output: short,
        is_error: false,
    })
}

pub(super) fn packed_results(turns: &[Turn]) -> Cow<'_, [Turn]> {
    let mut out = Cow::Borrowed(turns);
    for (ix, turn) in turns.iter().enumerate() {
        if let Some(short) = smaller(turn) {
            out.to_mut()[ix] = short;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compact::fit_from;

    #[test]
    fn a_long_list_is_sent_with_each_field_name_once_and_the_saved_result_stays() {
        let rows: Vec<Value> = (0..40)
            .map(|n| json!({"id": format!("q7xk2mvp{n}"), "title": "吾輩は猫である。", "due": null, "labels": []}))
            .collect();
        let turns = vec![Turn::Tool {
            id: "c1".into(),
            name: "list_tasks".into(),
            output: json!({"tasks": rows}).to_string(),
            is_error: false,
        }];
        let sent = fit_from(&turns, u64::MAX, 0).unwrap();
        let Turn::Tool { output, .. } = &sent[0] else {
            panic!("{sent:?}")
        };
        let read: Value = serde_json::from_str(output).unwrap();
        assert_eq!(read["tasks"]["columns"], json!(["id", "title"]));
        assert_eq!(
            read["tasks"]["rows"][39],
            json!(["q7xk2mvp39", "吾輩は猫である。"])
        );
        assert!(matches!(&turns[0], Turn::Tool { output, .. } if output.contains("\"due\":null")));
    }
}
