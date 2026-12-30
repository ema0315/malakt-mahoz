use malakt_words::say;
use serde_json::Value;

const TARGET: usize = 40;

pub fn since_here(told: &Value, now: i64) -> Option<i64> {
    let since = told["since"].as_i64()?;
    Some(
        told["now"]
            .as_i64()
            .map_or(since, |then| now - (then - since)),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    Other,
}

pub fn label(kind: Kind, target: Option<&str>) -> String {
    let label: &str = match kind {
        Kind::Read => say!("ファイルを読み取り中"),
        Kind::Edit => say!("ファイルを編集中"),
        Kind::Delete => say!("ファイルを削除中"),
        Kind::Move => say!("ファイルを移動中"),
        Kind::Search => say!("検索中"),
        Kind::Execute => say!("コマンドを実行中"),
        Kind::Think => say!("考え中"),
        Kind::Fetch => say!("Web を読み込み中"),
        Kind::Other => say!("ツールを実行中"),
    };
    match target.and_then(|target| shortened(kind, target)) {
        Some(target) => format!("{label}: {target}"),
        None => label.to_owned(),
    }
}

fn shortened(kind: Kind, target: &str) -> Option<String> {
    let target = target.lines().next().unwrap_or_default().trim();
    let target = match kind {
        Kind::Read | Kind::Edit | Kind::Delete | Kind::Move => {
            let end = target.trim_end_matches(['/', '\\']);
            end.rsplit(['/', '\\']).next().unwrap_or_default()
        }
        Kind::Fetch => {
            let rest = target.split_once("://").map_or(target, |(_, rest)| rest);
            let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
            authority.rsplit('@').next().unwrap_or_default()
        }
        Kind::Search => target,
        Kind::Execute | Kind::Think | Kind::Other => "",
    };
    let mut head: String = target.chars().take(TARGET).collect();
    if head.len() < target.len() {
        head.push('…');
    }
    (!head.is_empty()).then_some(head)
}

pub fn line(cli: Option<&str>, shell: bool, tool: bool, agents: bool, writing: bool) -> String {
    if let Some(cli) = cli {
        return cli.to_owned();
    }
    if shell {
        return label(Kind::Execute, None);
    }
    if tool {
        return label(Kind::Other, None);
    }
    if agents {
        return label(Kind::Execute, None);
    }
    match writing {
        true => say!("書いています").to_owned(),
        false => label(Kind::Think, None),
    }
}

pub fn titled(title: Option<&str>, doing: String) -> String {
    title.map_or(doing, str::to_owned)
}

pub fn of_items(items: &[Value], writing: bool) -> String {
    let running = items
        .iter()
        .rev()
        .find(|item| item["k"] == "tool" && item["s"] == "running");
    line(
        None,
        running.is_some_and(|item| item["shell"] == true),
        running.is_some(),
        false,
        writing,
    )
}

#[derive(Debug, Clone, Default)]
pub struct Calls {
    running: Vec<(String, Kind, Option<String>)>,
    now: Option<String>,
}

impl Calls {
    pub fn start(&mut self, id: &str, kind: Kind, target: Option<&str>) {
        self.running.retain(|(running, ..)| running != id);
        self.running
            .push((id.to_owned(), kind, target.map(str::to_owned)));
        self.now = Some(label(kind, target));
    }

    pub fn change(&mut self, id: &str, kind: Option<Kind>, target: Option<&str>) {
        let Some(call) = self.running.iter_mut().find(|(running, ..)| running == id) else {
            return;
        };
        call.1 = kind.unwrap_or(call.1);
        if let Some(target) = target {
            call.2 = Some(target.to_owned());
        }
        self.now = Some(label(call.1, call.2.as_deref()));
    }

    pub fn end(&mut self, id: &str) {
        self.running.retain(|(running, ..)| running != id);
        self.now = Some(match self.running.last() {
            Some((_, kind, target)) => label(*kind, target.as_deref()),
            None => label(Kind::Think, None),
        });
    }

    pub fn think(&mut self) {
        if self.running.is_empty() {
            self.now = Some(label(Kind::Think, None));
        }
    }

    pub fn wrote(&mut self) {
        self.running.clear();
        self.now = None;
    }

    pub fn now(&self) -> Option<&str> {
        self.now.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_named_without_its_folders() {
        assert_eq!(
            label(Kind::Read, Some("/q7xk2mvp\\h3nd8wzr")),
            "ファイルを読み取り中: h3nd8wzr"
        );
        assert_eq!(
            label(Kind::Fetch, Some("https://q7xk2mvp.example/h3nd8wzr")),
            "Web を読み込み中: q7xk2mvp.example"
        );
        assert_eq!(
            label(
                Kind::Fetch,
                Some("https://h3nd8wzr:zr4n@8wdc@q7xk2mvp.example/k3?at=a@b")
            ),
            "Web を読み込み中: q7xk2mvp.example"
        );
        assert_eq!(label(Kind::Execute, Some("zr4n8wdc")), "コマンドを実行中");
    }

    #[test]
    fn a_long_target_is_cut_after_forty_characters() {
        let full = "q".repeat(TARGET);
        assert_eq!(label(Kind::Search, Some(&full)), format!("検索中: {full}"));
        assert_eq!(
            label(Kind::Search, Some(&format!("{full}z"))),
            format!("検索中: {full}…")
        );
    }

    #[test]
    fn a_finished_call_gives_way_to_the_one_still_running_then_to_thinking() {
        let mut calls = Calls::default();
        calls.start("q7", Kind::Search, None);
        calls.start("h3", Kind::Edit, None);
        calls.end("h3");
        assert_eq!(calls.now(), Some("検索中"));
        calls.end("q7");
        assert_eq!(calls.now(), Some("考え中"));
        calls.wrote();
        assert_eq!(calls.now(), None);
    }

    #[test]
    fn a_start_told_by_another_clock_keeps_the_time_it_has_run() {
        let told = serde_json::json!({"since": 500_000, "now": 530_000});
        assert_eq!(since_here(&told, 9_000_000), Some(8_970_000));
        let own = serde_json::json!({"since": 500_000});
        assert_eq!(since_here(&own, 9_000_000), Some(500_000));
        assert_eq!(
            since_here(&serde_json::json!({"since": null}), 9_000_000),
            None
        );
    }

    #[test]
    fn a_job_title_stands_alone_whatever_the_step() {
        let title = Some("q7xk2mvp");
        assert_eq!(titled(title, "考え中".into()), "q7xk2mvp");
        assert_eq!(titled(title, "検索中".into()), "q7xk2mvp");
        assert_eq!(titled(None, "検索中".into()), "検索中");
    }

    #[test]
    fn a_running_tool_is_told_without_its_arguments() {
        let items = [serde_json::json!({"k": "tool", "s": "running", "t": "q7xk2mvp"})];
        assert_eq!(of_items(&items, true), "ツールを実行中");
        let shell =
            [serde_json::json!({"k": "tool", "s": "running", "shell": true, "t": "q7xk2mvp"})];
        assert_eq!(of_items(&shell, true), "コマンドを実行中");
        assert_eq!(of_items(&[], true), "書いています");
        assert_eq!(of_items(&[], false), "考え中");
    }
}
