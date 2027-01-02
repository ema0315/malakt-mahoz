use std::path::Path;
use std::process::Command;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Rust,
    Go,
    Script,
    Braces,
    Css,
    Markup,
    Toml,
    Python,
    Shell,
    Yaml,
    Lines,
}

const SKIPPED_DIRS: [&str; 1] = ["vendor/"];

fn kind_of(path: &str, text: &str) -> Option<Kind> {
    if SKIPPED_DIRS.iter().any(|dir| path.starts_with(dir)) {
        return None;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    Some(match ext {
        "rs" => Kind::Rust,
        "go" => Kind::Go,
        "ts" | "js" | "mjs" | "cjs" => Kind::Script,
        "tsp" | "rc" => Kind::Braces,
        "css" => Kind::Css,
        "svelte" | "html" | "plist" | "xml" => Kind::Markup,
        "toml" => Kind::Toml,
        "py" => Kind::Python,
        "sh" => Kind::Shell,
        "yml" | "yaml" => Kind::Yaml,
        "gitignore" | "npmrc" | "desktop" => Kind::Lines,
        _ if text.starts_with("#!") && text.lines().next().is_some_and(|l| l.contains("sh")) => {
            Kind::Shell
        }
        _ if text.starts_with("#!")
            && text.lines().next().is_some_and(|l| l.contains("python")) =>
        {
            Kind::Python
        }
        _ => return None,
    })
}

fn comments(kind: Kind, text: &str) -> Vec<usize> {
    let s = text.as_bytes();
    let starts = match kind {
        Kind::Rust => rust(s),
        Kind::Go => go(s),
        Kind::Script => script(s, 0, s.len()),
        Kind::Braces => braces(s, 0, s.len(), true),
        Kind::Css => braces(s, 0, s.len(), false),
        Kind::Markup => markup(s),
        Kind::Toml | Kind::Python | Kind::Shell | Kind::Yaml | Kind::Lines => hash(kind, s),
    };
    let mut lines: Vec<usize> = starts
        .into_iter()
        .map(|at| s[..at].iter().filter(|&&b| b == b'\n').count() + 1)
        .collect();
    lines.dedup();
    lines
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn at(s: &[u8], i: usize, pat: &[u8]) -> bool {
    s.get(i..).is_some_and(|rest| rest.starts_with(pat))
}

fn line_end(s: &[u8], i: usize) -> usize {
    s[i..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(s.len(), |p| i + p)
}

fn quoted(s: &[u8], mut j: usize, quote: u8, escapes: bool) -> usize {
    while j < s.len() {
        match s[j] {
            b'\\' if escapes => j += 2,
            b if b == quote => return j + 1,
            _ => j += 1,
        }
    }
    s.len()
}

fn char_len(b: u8) -> usize {
    match b {
        0xf0.. => 4,
        0xe0.. => 3,
        0xc0.. => 2,
        _ => 1,
    }
}

fn rust_raw_string(s: &[u8], i: usize) -> Option<usize> {
    let mut j = i;
    if matches!(s.get(j), Some(b'b' | b'c')) {
        j += 1;
    }
    if s.get(j) != Some(&b'r') {
        return None;
    }
    j += 1;
    let hashes = s[j..].iter().take_while(|&&b| b == b'#').count();
    j += hashes;
    if s.get(j) != Some(&b'"') {
        return None;
    }
    j += 1;
    while j < s.len() {
        if s[j] == b'"'
            && s[j + 1..]
                .iter()
                .take(hashes)
                .filter(|&&b| b == b'#')
                .count()
                == hashes
        {
            return Some(j + 1 + hashes);
        }
        j += 1;
    }
    Some(s.len())
}

fn is_citation(line: &str) -> bool {
    line.trim()
        .strip_prefix("// https://")
        .is_some_and(|rest| !rest.is_empty() && !rest.contains(char::is_whitespace))
}

fn cites_url(s: &[u8], i: usize) -> bool {
    let own_line = s[..i]
        .iter()
        .rev()
        .take_while(|&&b| b != b'\n')
        .all(u8::is_ascii_whitespace);
    let below = String::from_utf8_lossy(&s[i..]);
    let cited = below.lines().find(|line| !is_citation(line));
    own_line
        && cited.is_some_and(|line| {
            !line.trim_start().starts_with("//") && names_something_external(line)
        })
}

fn names_something_external(line: &str) -> bool {
    line.contains("https://") || line.contains("usage --json")
}

fn rust(s: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let after_ident = i > 0 && is_ident(s[i - 1]);
        if at(s, i, b"//") {
            if !cites_url(s, i) {
                found.push(i);
            }
            i = line_end(s, i);
        } else if at(s, i, b"/*") {
            found.push(i);
            let mut depth = 0;
            while i < s.len() {
                if at(s, i, b"/*") {
                    depth += 1;
                    i += 2;
                } else if at(s, i, b"*/") {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        } else if at(s, i, b"#[doc") || at(s, i, b"#![doc") {
            found.push(i);
            i += 5;
        } else if let Some(end) = (!after_ident).then(|| rust_raw_string(s, i)).flatten() {
            i = end;
        } else if c == b'"' {
            i = quoted(s, i + 1, b'"', true);
        } else if !after_ident && matches!(c, b'b' | b'c') && s.get(i + 1) == Some(&b'"') {
            i = quoted(s, i + 2, b'"', true);
        } else if c == b'\'' || (!after_ident && c == b'b' && s.get(i + 1) == Some(&b'\'')) {
            let k = i + if c == b'b' { 2 } else { 1 };
            match s.get(k) {
                Some(b'\\') => i = quoted(s, k + 2, b'\'', false),
                Some(&b) if s.get(k + char_len(b)) == Some(&b'\'') => i = k + char_len(b) + 1,
                _ => i = k,
            }
        } else if is_ident(c) {
            while i < s.len() && is_ident(s[i]) {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    found
}

fn braces(s: &[u8], from: usize, to: usize, line_comments: bool) -> Vec<usize> {
    let mut found = Vec::new();
    let mut i = from;
    while i < to {
        if line_comments && at(s, i, b"//") {
            found.push(i);
            i = line_end(s, i);
        } else if at(s, i, b"/*") {
            found.push(i);
            i = find(s, i + 2, b"*/").map_or(to, |p| p + 2);
        } else if matches!(s[i], b'"' | b'\'') {
            i = quoted(s, i + 1, s[i], true);
        } else {
            i += 1;
        }
    }
    found
}

fn go(s: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < s.len() {
        if at(s, i, b"//") {
            if !at(s, i, b"//export ") && !at(s, i, b"//go:") {
                found.push(i);
            }
            i = line_end(s, i);
        } else if at(s, i, b"/*") {
            found.push(i);
            i = find(s, i + 2, b"*/").map_or(s.len(), |p| p + 2);
        } else if matches!(s[i], b'"' | b'\'' | b'`') {
            i = quoted(s, i + 1, s[i], s[i] != b'`');
        } else {
            i += 1;
        }
    }
    found
}

fn find(s: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    s.get(from..)?
        .windows(pat.len())
        .position(|w| w == pat)
        .map(|p| from + p)
}

#[derive(Clone, Copy, PartialEq)]
enum Before {
    Operand,
    Operator,
}

const OPERATOR_WORDS: [&str; 11] = [
    "return", "typeof", "case", "in", "of", "delete", "void", "throw", "new", "else", "do",
];

fn script(s: &[u8], from: usize, to: usize) -> Vec<usize> {
    let mut found = Vec::new();
    let mut i = from;
    let mut before = Before::Operator;
    while i < to {
        let c = s[i];
        if at(s, i, b"//") {
            found.push(i);
            i = line_end(s, i);
        } else if at(s, i, b"/*") {
            found.push(i);
            i = find(s, i + 2, b"*/").map_or(to, |p| p + 2);
        } else if c == b'"' || c == b'\'' {
            i = quoted(s, i + 1, c, true);
            before = Before::Operand;
        } else if c == b'`' {
            i = template(s, i + 1, &mut found);
            before = Before::Operand;
        } else if c == b'/' && before == Before::Operator {
            i = regex(s, i + 1).unwrap_or(i + 1);
            before = Before::Operand;
        } else if is_ident(c) || c == b'$' {
            let start = i;
            while i < to && (is_ident(s[i]) || s[i] == b'$') {
                i += 1;
            }
            let word = std::str::from_utf8(&s[start..i]).unwrap_or("");
            before = if OPERATOR_WORDS.contains(&word) {
                Before::Operator
            } else {
                Before::Operand
            };
        } else {
            if !c.is_ascii_whitespace() {
                before = if matches!(c, b')' | b']') {
                    Before::Operand
                } else {
                    Before::Operator
                };
            }
            i += 1;
        }
    }
    found
}

fn template(s: &[u8], mut j: usize, found: &mut Vec<usize>) -> usize {
    while j < s.len() {
        if s[j] == b'\\' {
            j += 2;
        } else if s[j] == b'`' {
            return j + 1;
        } else if at(s, j, b"${") {
            let start = j + 2;
            let mut depth = 1;
            j = start;
            while j < s.len() && depth > 0 {
                match s[j] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    b'"' | b'\'' => {
                        j = quoted(s, j + 1, s[j], true);
                        continue;
                    }
                    b'`' => {
                        j = template(s, j + 1, found);
                        continue;
                    }
                    _ => {}
                }
                j += 1;
            }
            found.extend(script(s, start, j.saturating_sub(1)));
        } else {
            j += 1;
        }
    }
    s.len()
}

fn regex(s: &[u8], mut j: usize) -> Option<usize> {
    let mut class = false;
    while j < s.len() {
        match s[j] {
            b'\\' => j += 1,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => {
                j += 1;
                while j < s.len() && s[j].is_ascii_alphabetic() {
                    j += 1;
                }
                return Some(j);
            }
            b'\n' => return None,
            _ => {}
        }
        j += 1;
    }
    None
}

fn markup(s: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let lower: Vec<u8> = s.to_ascii_lowercase();
    let mut i = 0;
    while i < s.len() {
        if at(s, i, b"<!--") {
            found.push(i);
            i = find(s, i + 4, b"-->").map_or(s.len(), |p| p + 3);
        } else if at(&lower, i, b"<script") || at(&lower, i, b"<style") {
            let script = at(&lower, i, b"<script");
            let close: &[u8] = if script { b"</script" } else { b"</style" };
            let open_end = find(s, i, b">").map_or(s.len(), |p| p + 1);
            let end = find(&lower, open_end, close).unwrap_or(s.len());
            found.extend(if script {
                script_in(s, open_end, end)
            } else {
                braces(s, open_end, end, false)
            });
            i = end.max(i + 1);
        } else {
            i += 1;
        }
    }
    found
}

fn script_in(s: &[u8], from: usize, to: usize) -> Vec<usize> {
    script(&s[..to], from, to)
}

fn hash(kind: Kind, s: &[u8]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut quote: Option<&[u8]> = None;
    let mut line_start = 0;
    while line_start < s.len() {
        let end = line_end(s, line_start);
        let mut i = line_start;
        if kind == Kind::Yaml {
            quote = None;
        }
        if line_start == 0 && at(s, 0, b"#!") {
            i = end;
        }
        if kind == Kind::Lines {
            let first = s[line_start..end]
                .iter()
                .position(|b| !b.is_ascii_whitespace());
            if first.is_some_and(|p| s[line_start + p] == b'#') {
                found.push(line_start);
            }
            i = end;
        }
        while i < end {
            if let Some(q) = quote {
                if q.len() == 1 && s[i] == b'\\' && q != b"'" {
                    i += 2;
                } else if at(s, i, q) {
                    i += q.len();
                    quote = None;
                } else {
                    i += 1;
                }
                continue;
            }
            let c = s[i];
            let triple = matches!(kind, Kind::Toml | Kind::Python)
                && (at(s, i, b"\"\"\"") || at(s, i, b"'''"));
            if triple {
                quote = Some(&s[i..i + 3]);
                i += 3;
            } else if c == b'"' || c == b'\'' {
                quote = Some(&s[i..i + 1]);
                i += 1;
            } else if c == b'#' {
                let word_start = i == line_start || s[i - 1].is_ascii_whitespace();
                if matches!(kind, Kind::Shell | Kind::Yaml) && !word_start {
                    i += 1;
                } else {
                    found.push(i);
                    i = end;
                }
            } else if kind == Kind::Shell && c == b'\\' {
                i += 2;
            } else {
                i += 1;
            }
        }
        line_start = end + 1;
    }
    found
}

fn repository() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn source_files() -> Vec<String> {
    let out = Command::new("git")
        .current_dir(repository())
        .args([
            "-c",
            "core.quotePath=false",
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .output()
        .expect("git ls-files");
    assert!(
        out.status.success(),
        "git ls-files: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut files: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    files.sort();
    files.dedup();
    files
}

#[test]
fn no_source_file_in_the_repository_has_comments() {
    let root = repository();
    let mut found = Vec::new();
    for path in source_files() {
        let Ok(bytes) = std::fs::read(root.join(&path)) else {
            continue;
        };
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let Some(kind) = kind_of(&path, &text) else {
            continue;
        };
        for line in comments(kind, &text) {
            found.push(format!("  {path}:{line}"));
        }
    }
    assert!(
        found.is_empty(),
        "コードにコメントを書かない決まりです。意図や振る舞いはテストの名前と中身で説明してください（AGENTS.md）。\n{}",
        found.join("\n")
    );
}

#[test]
fn rust_line_block_and_doc_comments_are_found() {
    let text = "fn q7xk2mvp() {}\n// a1\n/// b2\n//! c3\nfn z9() { /* d4 /* e5 */ */ }\n";
    assert_eq!(comments(Kind::Rust, text), vec![2, 3, 4, 5]);
}

#[test]
fn source_urls_directly_above_an_external_url_are_allowed() {
    let text = concat!(
        "// https://q7xk2mvp.example/a#b\n",
        "// https://q7xk2mvp.example/c\n",
        "const A: &str = \"https://r5mt28.example\";\n",
        "    // https://q7xk2mvp.example/d\n",
        "    url: \"https://r5mt28.example/e\",\n",
        "// https://q7xk2mvp.example/f\n",
        "const U: &str = \"r5mt28 usage --json\";\n",
    );
    assert_eq!(comments(Kind::Rust, text), Vec::<usize>::new());
}

#[test]
fn other_comments_around_urls_are_still_found() {
    let text = concat!(
        "// https://q7xk2mvp.example/a\n",
        "const A: u8 = 1;\n",
        "// see https://q7xk2mvp.example/b\n",
        "const B: &str = \"https://r5mt28.example\";\n",
        "// https://q7xk2mvp.example/c d\n",
        "const C: &str = \"https://r5mt28.example\";\n",
        "/// https://q7xk2mvp.example/e\n",
        "const D: &str = \"https://r5mt28.example\";\n",
        "const E: &str = \"https://r5mt28.example\"; // https://q7xk2mvp.example/f\n",
        "const F: &str = \"https://r5mt28.example\";\n",
        "// https://q7xk2mvp.example/g\n",
        "\n",
        "const G: &str = \"https://r5mt28.example\";\n",
    );
    assert_eq!(comments(Kind::Rust, text), vec![1, 3, 5, 7, 9, 11]);
}

#[test]
fn rust_doc_attributes_are_comments_too() {
    let text = "#[doc = \"q7xk2mvp\"]\nfn a() {}\n#![doc = \"b\"]\n";
    assert_eq!(comments(Kind::Rust, text), vec![1, 3]);
}

#[test]
fn slashes_inside_rust_strings_are_not_comments() {
    let text = concat!(
        "let a = \"https://q7xk2mvp.example/x\";\n",
        "let b = r#\"/* \"// \"#;\n",
        "let c = b\"//\";\n",
        "let d = br##\"\"# //\"##;\n",
        "let e = \"\\\"//\";\n",
    );
    assert_eq!(comments(Kind::Rust, text), Vec::<usize>::new());
}

#[test]
fn rust_char_literals_and_lifetimes_do_not_hide_comments() {
    let text = concat!(
        "fn a<'q7>(x: &'q7 str) -> char { '\"' }\n",
        "let b = ['\\'', '日', b'/', '\\u{1f600}'];\n",
        "// c\n",
    );
    assert_eq!(comments(Kind::Rust, text), vec![3]);
}

#[test]
fn raw_identifiers_are_not_raw_strings() {
    let text = "let r#type = 1; // q7xk2mvp\n";
    assert_eq!(comments(Kind::Rust, text), vec![1]);
}

#[test]
fn go_comments_are_found_but_strings_exports_and_directives_are_not() {
    let text = concat!(
        "//go:build q7\n",
        "a := \"https://q7xk2mvp.example\"\n",
        "b := `\\` // c\n",
        "/* d */\n",
        "//export e\n",
        "f := '\"' // g\n",
    );
    assert_eq!(comments(Kind::Go, text), vec![3, 4, 6]);
}

#[test]
fn script_strings_templates_and_regexes_are_not_comments() {
    let text = concat!(
        "const a = 'https://q7xk2mvp.example';\n",
        "const b = `x ${c ? \"//\" : `/*${d}*/`} //`;\n",
        "const e = f.replace(/\\/\\//g, \"\");\n",
        "const g = h / 2 / i;\n",
        "return /[/]*/.test(j);\n",
    );
    assert_eq!(comments(Kind::Script, text), Vec::<usize>::new());
}

#[test]
fn script_comments_and_comments_inside_template_expressions_are_found() {
    let text = "const a = 1; // q7xk2mvp\n/** b */\nconst c = `${d /* e */}`;\n";
    assert_eq!(comments(Kind::Script, text), vec![1, 2, 3]);
}

#[test]
fn api_definitions_use_doc_decorators_not_doc_comments() {
    let text = "@doc(\"q7xk2mvp // x\")\nmodel A {}\n/** b */\nmodel C {}\n";
    assert_eq!(comments(Kind::Braces, text), vec![3]);
}

#[test]
fn css_urls_are_not_comments() {
    let text = "a { background: url(https://q7xk2mvp.example/x.png); }\n/* b */\n";
    assert_eq!(comments(Kind::Css, text), vec![2]);
}

#[test]
fn markup_comments_and_comments_in_script_and_style_are_found() {
    let text = concat!(
        "<script lang=\"ts\">\nconst a = '//'; // q7\n</script>\n",
        "<p>https://q7xk2mvp.example</p>\n<!-- b -->\n",
        "<style>\np { color: red; } /* c */\n</style>\n",
    );
    assert_eq!(comments(Kind::Markup, text), vec![2, 5, 7]);
}

#[test]
fn shell_shebang_and_hashes_inside_words_or_quotes_are_not_comments() {
    let text = concat!(
        "#!/bin/sh\n",
        "echo \"$#\" ${#q7xk2mvp} 'a # b' a#b \\#\n",
        "awk '\n# c\n'\n",
        "echo d # e\n",
    );
    assert_eq!(comments(Kind::Shell, text), vec![6]);
}

#[test]
fn toml_hashes_inside_strings_are_not_comments() {
    let text = "a = \"#q7xk2mvp\"\nb = '''\n# c\n'''\nd = 1 # e\n# f\n";
    assert_eq!(comments(Kind::Toml, text), vec![5, 6]);
}

#[test]
fn python_shebang_is_not_a_comment_but_hashes_are() {
    let text = "#!/usr/bin/env python3\na = \"#q7xk2mvp\"\n# b\nc = 1  # d\n";
    assert_eq!(comments(Kind::Python, text), vec![3, 4]);
}

#[test]
fn yaml_comments_need_a_space_before_the_hash() {
    let text = "a: q7#xk\nb: \"#c\"\n# d\nrun: |\n  echo e # f\n";
    assert_eq!(comments(Kind::Yaml, text), vec![3, 5]);
}

#[test]
fn ignore_files_comment_whole_lines_only() {
    let text = "target\n# q7xk2mvp\n  # b\nc#d\n";
    assert_eq!(comments(Kind::Lines, text), vec![2, 3]);
}

#[test]
fn vendored_code_documents_and_data_are_not_checked() {
    assert_eq!(kind_of("vendor/q7xk2mvp/src/lib.rs", ""), None);
    assert_eq!(kind_of("docs/q7xk2mvp.md", "<!-- a -->"), None);
    assert_eq!(kind_of("LICENSE", "# a"), None);
    assert_eq!(kind_of("crates/q7/assets/a.tsv", "# a"), None);
    assert_eq!(kind_of("crates/q7/src/lib.rs", ""), Some(Kind::Rust));
}

#[test]
fn scripts_without_an_extension_are_read_by_their_shebang() {
    assert_eq!(
        kind_of(".githooks/q7xk2mvp", "#!/bin/sh\n"),
        Some(Kind::Shell)
    );
    assert_eq!(
        kind_of("scripts/q7xk2mvp", "#!/usr/bin/env python3\n"),
        Some(Kind::Python)
    );
    assert_eq!(kind_of("scripts/q7xk2mvp", "a\n"), None);
}
