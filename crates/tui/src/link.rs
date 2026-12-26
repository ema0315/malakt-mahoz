use malakt_words::say;
use std::path::Path;
use std::process::{Command, Stdio};

use malakt_core::home;

#[derive(Debug, PartialEq)]
pub struct Link {
    pub url: String,
    pub from: usize,
    pub to: usize,
}

const STARTS: [&str; 3] = ["malakt-mahoz://", "https://", "http://"];

fn starts(text: &str) -> bool {
    STARTS.iter().any(|s| text.starts_with(s))
}

fn named(text: &str) -> Option<(&str, &str, &str)> {
    let inside = text.strip_prefix('[')?;
    let close = inside.find("](")?;
    let name = &inside[..close];
    let after = &inside[close + 2..];
    let end = after.find([')', ' ', '\n'])?;
    let whole = !name.is_empty() && !name.contains(['[', '\n']) && after[end..].starts_with(')');
    (whole && starts(&after[..end])).then(|| (name, &after[..end], &after[end + 1..]))
}

fn bare(text: &str) -> &str {
    let end = text
        .find(|c: char| !c.is_ascii_graphic() || "<>\"`".contains(c))
        .unwrap_or(text.len());
    let url = text[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '\'']);
    match url.contains('(') {
        true => url,
        false => url.trim_end_matches(')'),
    }
}

pub fn read(text: &str) -> (String, Vec<Link>) {
    let text = text.replace("\r\n", "\n");
    let (mut out, mut links, mut at) = (String::new(), Vec::new(), 0);
    let mut rest = text.as_str();
    while let Some(c) = rest.chars().next() {
        let (name, url, after) = match named(rest) {
            Some(found) => found,
            None if starts(rest) => {
                let url = bare(rest);
                (url, url, &rest[url.len()..])
            }
            None => {
                out.push(c);
                at += 1;
                rest = &rest[c.len_utf8()..];
                continue;
            }
        };
        let long = name.chars().count();
        links.push(Link {
            url: url.to_owned(),
            from: at,
            to: at + long,
        });
        out.push_str(name);
        at += long;
        rest = after;
    }
    (out, links)
}

fn spawn(command: &mut Command) -> Result<(), String> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0200);
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn browse(url: &str) -> Result<(), String> {
    let (program, args): (&str, &[&str]) = if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else if cfg!(target_os = "macos") {
        ("open", &[])
    } else {
        ("xdg-open", &[])
    };
    spawn(Command::new(program).args(args).arg(url))
        .map_err(|e| say!("ブラウザを開けませんでした。{e}", e))
}

pub fn open(db: &Path, url: &str) -> Result<(), String> {
    if !url.starts_with(STARTS[0]) {
        return browse(url);
    }
    let failed = |e: String| say!("アプリで開けませんでした。{e}", e);
    let dir = db.parent().unwrap_or(Path::new("."));
    home::ask_open(dir, url).map_err(|e| failed(e.to_string()))?;
    if home::held(db) {
        return Ok(());
    }
    let app = std::env::current_exe()
        .map_err(|e| failed(e.to_string()))?
        .with_file_name(format!("malakt-mahoz{}", std::env::consts::EXE_SUFFIX));
    if !app.is_file() {
        home::take_opens(dir);
        return Err(failed(say!(
            "{path} が見つかりません",
            path = app.display()
        )));
    }
    let mut command = Command::new(app);
    if home::usual_database() == db {
        command.env_remove(home::ENV_DB);
    }
    spawn(&mut command).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_show_their_names_and_keep_where_they_go() {
        let (text, links) = read(
            "[q7xk2mvp](malakt-mahoz://task/w4n8) と [吾輩](malakt-mahoz://artifact/z3) と https://q7xk2mvp.example/m9。",
        );
        assert_eq!(text, "q7xk2mvp と 吾輩 と https://q7xk2mvp.example/m9。");
        let found: Vec<(String, &str)> = links
            .iter()
            .map(|l| {
                let name = text.chars().skip(l.from).take(l.to - l.from).collect();
                (name, l.url.as_str())
            })
            .collect();
        assert_eq!(
            found,
            [
                ("q7xk2mvp".into(), "malakt-mahoz://task/w4n8"),
                ("吾輩".into(), "malakt-mahoz://artifact/z3"),
                (
                    "https://q7xk2mvp.example/m9".into(),
                    "https://q7xk2mvp.example/m9"
                ),
            ]
        );
    }

    #[test]
    fn brackets_that_are_not_links_stay_as_they_are() {
        for text in ["[吾輩] は (猫)", "[ ] 名前はまだ無い", "a](b"] {
            assert_eq!(read(text), (text.to_owned(), Vec::new()));
        }
    }
}
