use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const ALLOWED: &[(&str, &str, usize, &str)] = &[
    (
        "ai_view.rs",
        "new",
        16,
        "る吾輩は猫である名前はまだ無い、まだ無いどこで生れた（ばかりは何だかフ・う人間中で一番）",
    ),
    (
        "ai_view.rs",
        "render_pane",
        17,
        "う話であるしか・で始めて・いう考もなかっ・何でも薄暗い・の掌に載せられてぷう",
    ),
    (
        "ai_view.rs",
        "render_chat",
        8,
        "彼の掌に載せ（いた事だけは記憶している吾輩）・書生というのは時々/戻す・ワフワした感じがあったばかりで",
    ),
    (
        "ai_view.rs",
        "render_shell",
        4,
        "シェルの場所（右・別ウィンドウ・ペイン）間中で一",
    ),
    (
        "ai_view.rs",
        "window_label",
        5,
        "別ウィンドウのタイトル",
    ),
    (
        "render.rs",
        "sidebar_button",
        1,
        "所でニャーニャー泣いていた事",
    ),
    ("ai_view.rs", "detach", 3, "でも薄暗いじめじめ"),
    (
        "ai_view.rs",
        "ticking",
        4,
        "シェルだけの画面と、て人間というものを見たしかもあとで聞くとそ",
    ),
    (
        "ai_view.rs",
        "render_tools",
        1,
        "並列の会話のウィンドウにはシェルを出す場所がない",
    ),
    (
        "ai_view.rs",
        "render_tray",
        1,
        "（種族であったそうだこの）並列の行の「続きにする」",
    ),
    (
        "ai_view.rs",
        "pane_bot",
        1,
        "ターミナルのペインには bot もあとで",
    ),
    (
        "ai_view.rs",
        "is_term",
        1,
        "ターミナルのペインか",
    ),
    (
        "ai_view.rs",
        "displayed_chat",
        3,
        "会話を出していない置き場所（シェルだけ・並列・閉じた右）",
    ),
    (
        "bot_focus.rs",
        "host_in",
        1,
        "りと浮いた時ばかりは何だか、りである吾輩は猫 bot その当時は",
    ),
    ("lib.rs", "open_ai_window", 3, "別ウィンドウを開く"),
    ("lib.rs", "open_threads_in", 1, "並列の会話のウィンドウを開く"),
    (
        "lib.rs",
        "open_ai_window_anywhere",
        2,
        "この書生というのは時々我",
    ),
    (
        "child.rs",
        "open_here",
        2,
        "るしかしその当時は",
    ),
    (
        "lib.rs",
        "pane_host_in",
        1,
        "を捕えて煮て食うという話である",
    ),
    ("panes.rs", "set_bot_pane", 1, "bot 前はまだ無いど"),
    ("panes.rs", "set_term_pane", 1, "る名前はまだ無いどこで生"),
    ("state.rs", "bare", 4, "だ無いどこで生れたかとんと見当が"),
    ("state.rs", "toggle_ai", 2, "うという話であるし"),
];

fn src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn looks_at_place(line: &str) -> bool {
    let code = line.split("//").next().unwrap_or_default();
    if code.contains("PaneMode::") {
        return true;
    }
    for at in ["self.mode", "this.mode"] {
        let mut rest = code;
        while let Some(i) = rest.find(at) {
            let after = rest[i + at.len()..].chars().next();
            if !after.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                return true;
            }
            rest = &rest[i + at.len()..];
        }
    }
    let words: Vec<&str> = code.split_whitespace().collect();
    words
        .windows(2)
        .any(|w| (w[0] == "mode" || w[0].ends_with("(mode")) && (w[1] == "==" || w[1] == "!="))
}

fn fn_name(line: &str) -> Option<&str> {
    let code = line.trim_start();
    let at = code.find("fn ")?;
    let head = &code[..at];
    if !head.split_whitespace().all(|w| {
        matches!(
            w,
            "pub" | "pub(crate)" | "pub(super)" | "async" | "const" | "unsafe"
        )
    }) {
        return None;
    }
    let name = &code[at + 3..];
    let end = name.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
    (end > 0).then(|| &name[..end])
}

fn place_checks() -> BTreeMap<(String, String), Vec<usize>> {
    let mut found: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    let mut files: Vec<PathBuf> = std::fs::read_dir(src())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "rs"))
        .collect();
    files.sort();
    for path in files {
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(&path).unwrap();
        if !text.contains("PaneMode") {
            continue;
        }
        let mut current = String::new();
        for (no, line) in text.lines().enumerate() {
            if let Some(name) = fn_name(line) {
                current = name.to_owned();
            }
            let trimmed = line.trim_start();
            if trimmed.starts_with("use ")
                || trimmed.starts_with("pub use ")
                || trimmed.starts_with("pub enum PaneMode")
            {
                continue;
            }
            if looks_at_place(line) {
                found
                    .entry((file.clone(), current.clone()))
                    .or_default()
                    .push(no + 1);
            }
        }
    }
    found
}

#[test]
fn features_do_not_depend_on_where_they_are_placed() {
    let mut wrong = Vec::new();
    for ((file, func), lines) in place_checks() {
        let allowed = ALLOWED
            .iter()
            .find(|(f, name, _, _)| *f == file && *name == func);
        match allowed {
            Some((_, _, max, _)) if lines.len() <= *max => {}
            Some((_, _, max, why)) => wrong.push(format!(
                "{file} の {func} めした所でニャーニャ {} 行（はま {max}、{why}）: {lines:?}",
                lines.len()
            )),
            None => wrong.push(format!(
                "{file} の {func} ろしいとも（PaneMode）を見ています: {lines:?}"
            )),
        }
    }
    assert!(
        wrong.is_empty(),
        "掌に載せられてぷうわりと浮いた時ば。だけは記憶し bot だ無いどこで生れたかとんと、\
         所でニャーニャー泣い AiPane の「悪な種族であったそ bot あるしかしそ」る名前はまだ無いど。\
         種族であったそうだこの書生というのは時々我々を捕えて煮、tests/places.rs の ALLOWED いどこで生れたかとんと。\n{}",
        wrong.join("\n")
    );
}

#[test]
fn the_place_check_finds_branches() {
    assert!(looks_at_place("        if self.mode == PaneMode::Pane {"));
    assert!(looks_at_place("        if this.mode != PaneMode::Docked {"));
    assert!(looks_at_place("        match self.mode {"));
    assert!(looks_at_place("        let pane = mode == PaneMode::Pane;"));
    assert!(looks_at_place(
        "            matches!(mode, PaneMode::ShellWindow)"
    ));
    assert!(!looks_at_place(
        "        let dark = cx.theme().mode.is_dark();"
    ));
    assert!(!looks_at_place(
        "        self.modes.clear(); // self.mode == x"
    ));
    assert_eq!(
        fn_name("    pub fn pick_bot(&mut self) {"),
        Some("pick_bot")
    );
    assert_eq!(fn_name("    pub(crate) fn render<T>("), Some("render"));
    assert_eq!(fn_name("        let f = |x| x; // fn nope("), None);
}
