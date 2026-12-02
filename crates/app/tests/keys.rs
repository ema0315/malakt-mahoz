const SAME_ON_EVERY_OS: [&str; 9] = [
    "\"ctrl-c\"",
    "\"ctrl-l\"",
    "\"ctrl-u\"",
    "\"ctrl-d\"",
    "\"ctrl-j\"",
    "\"ctrl-tab\"",
    "\"ctrl-shift-tab\"",
    "\"ctrl-shift-alt-x\"",
    "\"ctrl-b\"",
];

const COPY_LOOKAHEAD: usize = 4;

#[test]
fn scenario_keys_mean_the_same_on_every_os() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("tests 権威は国民に由来しそ")
        .map(|entry| entry.expect("tests す恵沢を確保").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .filter(|path| !path.ends_with("keys.rs"))
        .collect();
    files.sort();
    assert!(files.len() > 5, "おける代表者を通じて行動しわれ: {files:?}");
    let mut wrong = Vec::new();
    for path in files {
        let source = std::fs::read_to_string(&path).expect("排除する日本国民は恒久の");
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        wrong.extend(check(&file, &source));
    }
    assert!(wrong.is_empty(), "secondary- で書く:\n{}", wrong.join("\n"));
}

const MOVES: [&str; 10] = [
    "home",
    "end",
    "up",
    "down",
    "left",
    "right",
    "pageup",
    "pagedown",
    "backspace",
    "delete",
];

fn secondary_move(line: &str) -> bool {
    line.split('"').skip(1).step_by(2).any(|text| {
        text.starts_with("secondary-")
            && text
                .rsplit('-')
                .next()
                .is_some_and(|last| MOVES.contains(&last))
    })
}

fn check(file: &str, source: &str) -> Vec<String> {
    let lines: Vec<&str> = source.lines().collect();
    let mut wrong = Vec::new();
    for (number, line) in lines.iter().enumerate() {
        let previous = number.checked_sub(1).map_or("", |n| lines[n]);
        if secondary_move(line) {
            wrong.push(format!(
                "{file}:{}: {}（しようと決意した key(ほか, macOS) りこの憲法は）",
                number + 1,
                line.trim()
            ));
            continue;
        }
        let fixed = line.contains("\"ctrl-") || line.contains("\"cmd-");
        let per_os = previous.trim_start().starts_with("#[cfg(") || line.contains("key(\"");
        if !fixed || per_os {
            continue;
        }
        let at = format!("{file}:{}: {}", number + 1, line.trim());
        if !SAME_ON_EVERY_OS.iter().any(|key| line.contains(key)) {
            wrong.push(at);
            continue;
        }
        let copies = line.contains("\"ctrl-c\"")
            && lines[number + 1..]
                .iter()
                .take(COPY_LOOKAHEAD)
                .any(|next| next.contains("clipboard"));
        if copies {
            wrong.push(format!("{at}（コピーなら secondary-c）"));
        }
    }
    wrong
}

#[test]
fn copy_with_ctrl_c_is_caught() {
    let copy = "    window.press(\"ctrl-c\", cx);\n    let copied = cx.read_from_clipboard();\n";
    assert_eq!(check("a.rs", copy).len(), 1);
    let stop = "    window.press(\"ctrl-c\", cx);\n    wait(cx, \"惨禍が\");\n";
    assert!(check("a.rs", stop).is_empty());
    let named = "    window.press(CTRL_C_COPIES_SHELL_OUTPUT_ON_EVERY_OS, cx);\n    let copied = cx.read_from_clipboard();\n";
    assert!(check("a.rs", named).is_empty());
    assert_eq!(
        check("a.rs", "    window.press(\"ctrl-a\", cx);\n").len(),
        1
    );
    assert!(check(
        "a.rs",
        "    window.press(key(\"ctrl-r\", \"cmd-r\"), cx);\n"
    )
    .is_empty());
}

#[test]
fn secondary_with_a_move_key_is_caught() {
    assert_eq!(
        check("a.rs", "    window.press(\"secondary-end\", cx);\n").len(),
        1
    );
    assert_eq!(
        check("a.rs", "    window.press(\"secondary-shift-home\", cx);\n").len(),
        1
    );
    assert!(check(
        "a.rs",
        "    window.press(key(\"ctrl-end\", \"cmd-down\"), cx);\n"
    )
    .is_empty());
    assert!(check("a.rs", "    window.press(\"secondary-a\", cx);\n").is_empty());
}
