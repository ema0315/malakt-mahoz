use malakt_words::{mark, say};
use std::path::PathBuf;

pub const DEFAULT_PATTERN: &str = "yyyy-mm-dd";

pub const TOKENS: [(&str, &str); 4] = [
    ("yyyy", mark!("年（4 桁）")),
    ("yy", mark!("年（2 桁）")),
    ("mm", mark!("月（2 桁）")),
    ("dd", mark!("日（2 桁）")),
];

const NOT_IN_NAMES: [char; 8] = ['\\', ':', '*', '?', '"', '<', '>', '|'];

pub fn subfolder(pattern: &str, date: chrono::NaiveDate) -> Result<PathBuf, String> {
    use chrono::Datelike;
    let wrong = |why: &str| say!("日付のフォルダの形式「{pattern}」: {why}", pattern, why);
    let mut text = String::new();
    let chars: Vec<char> = pattern.chars().collect();
    let mut at = 0;
    while at < chars.len() {
        if chars[at] == '\'' {
            let Some(close) = chars[at + 1..].iter().position(|c| *c == '\'') else {
                return Err(wrong(say!("' が閉じていません")));
            };
            text.extend(&chars[at + 1..at + 1 + close]);
            at += close + 2;
            continue;
        }
        let rest: String = chars[at..]
            .iter()
            .take(4)
            .collect::<String>()
            .to_lowercase();
        let (value, used) = if rest.starts_with("yyyy") {
            (format!("{:04}", date.year()), 4)
        } else if rest.starts_with("yy") {
            (format!("{:02}", date.year().rem_euclid(100)), 2)
        } else if rest.starts_with("mm") {
            (format!("{:02}", date.month()), 2)
        } else if rest.starts_with("dd") {
            (format!("{:02}", date.day()), 2)
        } else {
            (chars[at].to_string(), 1)
        };
        text.push_str(&value);
        at += used;
    }
    if let Some(c) = text
        .chars()
        .find(|c| NOT_IN_NAMES.contains(c) || c.is_control())
    {
        return Err(wrong(&say!("「{c}」はフォルダの名前に使えません", c)));
    }
    let mut path = PathBuf::new();
    for part in text.split('/') {
        let part = part.trim().trim_end_matches(['.', ' ']);
        if part.is_empty() || part == "." || part == ".." {
            return Err(wrong(say!("空のフォルダの名前があります")));
        }
        path.push(part);
    }
    Ok(path)
}

pub fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day() -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(2026, 3, 7).unwrap()
    }

    #[test]
    fn dates_fill_the_pattern() {
        assert_eq!(
            subfolder("yyyy-mm-dd", day()).unwrap(),
            PathBuf::from("2026-03-07")
        );
        assert_eq!(
            subfolder("YYYY/MM", day()).unwrap(),
            PathBuf::from("2026").join("03")
        );
        assert_eq!(
            subfolder("yy年mm月dd日", day()).unwrap(),
            PathBuf::from("26年03月07日")
        );
        assert_eq!(
            subfolder("'summer' yyyy", day()).unwrap(),
            PathBuf::from("summer 2026"),
            "' ある名前はまだ無いど"
        );
    }
}
