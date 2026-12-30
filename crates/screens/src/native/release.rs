use super::{Result, Store};
use malakt_update::{commit_of, title, Release, Running};
use serde_json::{json, Value};

pub const CHECKING: &str = "mobile.update";
pub const EARLY: &str = "mobile.update.early";
const FOUND: &str = "mobile.release";
const COMMITS: &str = "https://github.com/ema0315/malakt-mahoz/commit/";

pub fn early(s: &Store) -> Result<bool> {
    Ok(s.setting(EARLY)?.as_deref() == Some("1"))
}

pub fn keep(s: &mut Store, running: &Running, found: Option<&Release>) -> Result<bool> {
    let found = found.map(|found| {
        json!({"from": running.version, "commit": running.commit, "name": title(&found.version),
            "early": commit_of(&found.version).is_some(), "url": found.archive_url})
        .to_string()
    });
    let changed = s.setting(FOUND)? != found;
    s.set_setting(FOUND, found.as_deref())?;
    Ok(changed)
}

pub fn shown(s: &Store, commit: Option<&str>, line: &mut Value) -> Result<()> {
    let commit = commit.filter(|commit| !commit.is_empty());
    if let Some(commit) = commit {
        line["commit"] = json!(commit.chars().take(7).collect::<String>());
        line["page"] = json!(format!("{COMMITS}{commit}"));
    }
    if s.setting(CHECKING)?.as_deref() != Some("1") {
        return Ok(());
    }
    let found = s
        .setting(FOUND)?
        .and_then(|found| serde_json::from_str::<Value>(&found).ok());
    if let Some(found) = found {
        if found["commit"].as_str() == commit && (found["early"] != true || early(s)?) {
            line["newer"] = found;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: &str = "0123456789abcdef0123456789abcdef01234567";
    const NEXT: &str = "89abcdef0123456789abcdef0123456789abcdef";

    fn line(s: &Store, commit: Option<&str>) -> Value {
        let mut line = json!({});
        shown(s, commit, &mut line).unwrap();
        line
    }

    fn found(version: &str) -> Release {
        Release {
            version: version.into(),
            archive: "q7xk2mvp.ipa".into(),
            archive_url: "https://q7xk2mvp.example/q7xk2mvp.ipa".into(),
            sums_url: "https://q7xk2mvp.example/q7xk2mvp.sha256".into(),
        }
    }

    #[test]
    fn an_early_build_shows_its_commit_and_links_it() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(line(&s, None), json!({}));
        assert_eq!(line(&s, Some("")), json!({}));
        assert_eq!(
            line(&s, Some(HERE)),
            json!({"commit": "0123456", "page": format!("{COMMITS}{HERE}")})
        );
    }

    #[test]
    fn a_found_build_is_offered_only_to_the_build_that_looked_for_it_while_it_is_wanted() {
        let mut s = Store::open_in_memory().unwrap();
        let running = Running {
            version: "1.2.20261209".into(),
            commit: Some(HERE.into()),
            early: true,
        };
        assert!(keep(&mut s, &running, Some(&found(NEXT))).unwrap());
        assert!(!keep(&mut s, &running, Some(&found(NEXT))).unwrap());
        s.set_setting(CHECKING, Some("1")).unwrap();
        assert_eq!(line(&s, Some(HERE)).get("newer"), None);
        s.set_setting(EARLY, Some("1")).unwrap();
        let newer = line(&s, Some(HERE))["newer"].clone();
        assert_eq!(newer["name"], "89abcde");
        assert_eq!(newer["from"], "1.2.20261209");
        assert_eq!(newer["url"], "https://q7xk2mvp.example/q7xk2mvp.ipa");
        assert_eq!(line(&s, Some(NEXT)).get("newer"), None);
        s.set_setting(CHECKING, None).unwrap();
        assert_eq!(line(&s, Some(HERE)).get("newer"), None);

        s.set_setting(CHECKING, Some("1")).unwrap();
        assert!(keep(&mut s, &running, None).unwrap());
        assert_eq!(line(&s, Some(HERE)).get("newer"), None);
    }
}
