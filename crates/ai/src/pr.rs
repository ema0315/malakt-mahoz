use malakt_words::say;
use serde_json::Value;

use crate::link::github::{Kind, Link};
use crate::usage::parse_time;

const PR_TIME_FIELDS: &str = "author,createdAt,mergedAt,reviews";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrTimes {
    pub opened: i64,
    pub reviewed: Option<i64>,
    pub merged: Option<i64>,
}

pub fn pr_times_args(link: &Link) -> Option<Vec<String>> {
    let Kind::Pull(n) = link.kind else {
        return None;
    };
    Some(vec![
        "pr".into(),
        "view".into(),
        n.to_string(),
        "-R".into(),
        format!("{}/{}", link.owner, link.repo),
        "--json".into(),
        PR_TIME_FIELDS.into(),
    ])
}

pub fn parse_pr_times(output: &str) -> Result<PrTimes, String> {
    let v: Value = serde_json::from_str(output.trim())
        .map_err(|e| say!("gh の出力を JSON として読めませんでした: {e}", e))?;
    let time = |v: &Value, key: &str| -> Result<Option<i64>, String> {
        match v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()) {
            None => Ok(None),
            Some(s) => parse_time(s)
                .map(|secs| Some(secs * 1000))
                .ok_or_else(|| say!("{key} の時刻を読めませんでした: {s}", key, s)),
        }
    };
    let opened = time(&v, "createdAt")?.ok_or(say!("PR を作った時刻（createdAt）がありません"))?;
    let login = |v: &Value| {
        v.get("author")
            .and_then(|a| a.get("login"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let author = login(&v);
    let mut reviewed: Option<i64> = None;
    for review in v
        .get("reviews")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let state = review.get("state").and_then(Value::as_str).unwrap_or("");
        if state == "PENDING" || (author.is_some() && login(review) == author) {
            continue;
        }
        if let Some(at) = time(review, "submittedAt")? {
            reviewed = Some(reviewed.map_or(at, |r| r.min(at)));
        }
    }
    Ok(PrTimes {
        opened,
        reviewed,
        merged: time(&v, "mergedAt")?,
    })
}
