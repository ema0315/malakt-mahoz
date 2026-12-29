use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const CONTROLS: &[&str] = &[
    ".tooltip",
    "Tooltip::new",
    ".label",
    ".aria_label",
    ".placeholder",
    "s.set_placeholder",
    "PopupMenuItem::new",
    "MenuItem::action",
    ".submenu",
    "menu.label",
    "menu.submenu",
    "menu.submenu_with_icon",
    "item",
    "icon_button",
    "round_button",
    "round_icon",
    "nav_button",
    "button",
    "tool",
    "act",
    "action",
    "set",
    "entry",
    "row",
    "line",
    "option",
    "choice",
    "profile_choice",
    "copy_menu",
    "remove_x",
    "input",
    "name_input",
    "area",
    "stepper",
    "field",
    "field_label",
    "group",
    "section_title",
    "tab",
    "tile",
    "bar_chart",
    "Setting::new",
    "Layout::new",
    "self.property",
    "self.filter_select",
    "self.nav_item",
    "self.nav_link",
];

const WINDOWS_AND_PANES_OF_THE_PC: &[&str] = &[
    "別ウィンドウで開く",
    "メインウィンドウに戻す",
    "チャットの横に戻す",
    "パネルを隠す",
    "このウィンドウに表示",
    "タブで開く",
    "最前面の表示を解除",
    "ペインの名前（Tab で補完）",
    "ペインの名前",
    "中身",
    "中身を変える…",
    "右に分割",
    "下に分割",
    "右に分割（Ctrl+B → v）",
    "右に分割して出す",
    "下に分割して出す",
    "別のウィンドウに出す",
    "別ウィンドウ",
    "配置の名前",
    "名前を変える",
    "この配置を削除",
    "今の配置を保存",
    "幅を均等にする",
    "高さを変更",
    "最小化",
    "全画面",
    "メインのウィンドウ",
    "タブの一覧",
];

const KEYBOARD_OF_THE_PC: &[&str] = &[
    "タスクの画面",
    "どのウィンドウでも",
    "ペイン（Ctrl+B のあとに押すキー）",
    "AI のタブ",
    "ブラウザのタブ",
    "ターミナルのタブ",
    "Ctrl / ⌘ + Enter で保存、Esc でキャンセル",
    "Ctrl / ⌘ + Enter で送信",
];

const FOLDERS_AND_PROGRAMS_OF_THE_PC: &[&str] = &[
    "フォルダーを開く",
    "フォルダで表示",
    "ダウンロードのフォルダを開く",
    "標準（OS のダウンロードのフォルダ）に戻す",
    "日付のフォルダの形式",
    "フォルダから追加…",
    "拡張機能",
    "MCP に登録",
    "言語を追加する",
    "AI のタブと同じにする",
];

const PHONES_REGISTERED_ON_THE_PC: &[&str] = &["範囲", "再確認", "端末を追加", "登録"];

const PRINTED_BY_THE_OS_OF_THE_PHONE: &[&str] = &[
    "ページ",
    "例: 1-5, 8, 11-13",
    "ページの範囲",
    "背景のグラフィック",
    "ヘッダーとフッター",
    "用紙サイズ",
    "1 枚あたりのページ数",
    "余白",
    "倍率",
    "オプション",
];

const GIVEN_BY_THE_OS_OF_THE_PHONE: &[&str] = &[
    "選択をコピー",
    "音声入力",
    "100% に戻す",
    "ウィンドウに収める",
    "ファイル名",
    "更新して再起動",
];

const TOLD_BY_HOVERING_ON_THE_PC: &[&str] = &[
    "ChatGPT のプランを使用中",
    "次に実行する日時",
    "次に作る日時",
    "次の回",
    "回を作ったときに AI に頼むこと",
    "貼り付けやドラッグ＆ドロップでも添付できます（{} を超えるファイルは zip に圧縮）",
];

const SAID_IN_OTHER_WORDS_ON_THE_PHONE: &[(&str, &str)] = &[
    ("検索、またはモデル ID を入力", "検索"),
    ("モデルを検索", "検索"),
    ("絵文字を検索", "検索"),
    ("キーを検索", "検索"),
    ("サーバーの URL", "サーバー"),
    ("通知元の正規表現", "通知元"),
    ("一致の正規表現", "一致"),
    ("除外の正規表現", "除外"),
    ("メイン bot への指示", "指示"),
    ("ファイルを添える", "ファイルを添付"),
    ("チャットを閉じる", "閉じる"),
    ("閉じる（Esc）", "閉じる"),
    ("次を検索（Enter）", "次を検索"),
    ("リンクを開く", "ページを開く"),
    ("リンクを新しいタブで開く", "新しいタブで開く"),
    ("リンクを新しいウィンドウで開く", "新しいウィンドウで開く"),
    ("シェルを選ぶ", "シェル"),
    ("停止（Ctrl+C）", "停止"),
    ("強制終了（Ctrl+C）", "停止"),
    ("再起動（Enter）", "再起動"),
    ("すべてコピー", "出力をコピー"),
    ("クリア（Ctrl+L）", "画面を消す"),
    ("プロファイルを移譲", "PC に移譲"),
    ("同期をやめる", "連携を外す"),
    ("予想工数を変更", "予想工数"),
    ("時間を変える", "時間"),
    ("文字を大きく", "文字の大きさ"),
    ("文字を小さく", "文字の大きさ"),
    ("文字を標準の大きさに", "文字の大きさ"),
    ("ワークスペース名", "ワークスペース"),
    ("テーマの名前", "今のテーマを保存"),
    ("11/30、明日、金曜", "日付"),
    ("18:30、18時", "時刻"),
    ("HH:MM（空なら日付だけ）", "時刻（任意）"),
    ("例: -7（7 日前）", "日数"),
    ("ラベルを追加して Enter", "ラベルを追加"),
    ("解除", "絞り込みを解除"),
    ("この PC にありません", "この端末にありません"),
    ("{}の日付", "日付"),
    ("{}の時刻（任意）", "時刻（任意）"),
    ("{}を変更", "日付"),
    ("所要時間の基準: {}", "所要時間の基準"),
    ("{}の右クリックに「{}」", "{}のメニューに「{}」"),
    ("コメントを付けて状態を変更", "コメントを付けて変更…"),
];

const STILL_MISSING_ON_THE_PHONE: &[&str] = &[
    "チュートリアル",
    "チュートリアルを始める",
    "題名・タスクで絞り込み",
];

fn japanese(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, 'ぁ'..='ん' | 'ァ'..='ヶ' | '一'..='龠'))
}

fn called(before: &str) -> &str {
    let name = |c: char| c.is_ascii_alphanumeric() || "_:.!".contains(c);
    &before[before.trim_end_matches(name).len()..]
}

fn literals(source: &str) -> Vec<(String, String)> {
    let source = source.replace("\r\n", "\n");
    let source = source.split("#[cfg(test)]\nmod ").next().unwrap();
    let bytes = source.as_bytes();
    let mut open: Vec<&str> = Vec::new();
    let mut found = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'(' => open.push(called(&source[..at])),
            b'[' | b'{' => open.push(""),
            b')' | b']' | b'}' => {
                open.pop();
            }
            b'\'' => {
                let rest = &source[at + 1..];
                let one = if rest.starts_with('\\') {
                    2
                } else {
                    rest.chars().next().map_or(1, char::len_utf8)
                };
                if rest.as_bytes().get(one) == Some(&b'\'') {
                    at += one + 1;
                }
            }
            b'"' => {
                let from = at + 1;
                at = from;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                let text = source.get(from..at).unwrap_or_default();
                if japanese(text) {
                    let told = |call: &&&str| !["say!", "mark!"].contains(call);
                    let call = open.iter().rfind(told).copied().unwrap_or_default();
                    found.push((text.to_owned(), call.to_owned()));
                }
            }
            _ => {}
        }
        at += 1;
    }
    found
}

fn files(dir: &Path, kind: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path, kind));
        } else if path.extension().is_some_and(|e| e == kind) && !path.ends_with("tests.rs") {
            found.push(path);
        }
    }
    found
}

fn said(dir: &str, kind: &str) -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(dir);
    let paths = files(&dir, kind).into_iter();
    paths
        .flat_map(|path| literals(&fs::read_to_string(path).unwrap()))
        .collect()
}

fn words(parts: &[(&str, &str)]) -> BTreeSet<String> {
    let all = parts.iter().flat_map(|(dir, kind)| said(dir, kind));
    all.map(|(text, _)| with_unnamed_blanks(&text)).collect()
}

fn with_unnamed_blanks(text: &str) -> String {
    let mut parts = text.split('{');
    let mut made = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        made += "{}";
        made += part.split_once('}').map_or(part, |(_, rest)| rest);
    }
    made
}

fn phones() -> [(&'static str, BTreeSet<String>); 2] {
    let shared = [
        ("mobile/src", "rs"),
        ("screens/src", "rs"),
        ("screens/src", "json"),
    ];
    let with = |own| words(&[shared[0], shared[1], shared[2], own]);
    [
        ("iPhone", with(("mobile/ios", "swift"))),
        ("Android", with(("mobile/android/src/main", "kt"))),
    ]
}

fn desktop() -> BTreeSet<String> {
    let control = |call: &str| CONTROLS.contains(&call) || call.ends_with("::Tooltip::new");
    let all = said("app/src", "rs").into_iter();
    all.filter(|(_, call)| control(call))
        .map(|(text, _)| with_unnamed_blanks(&text))
        .collect()
}

#[test]
fn a_label_is_read_with_the_control_it_is_on() {
    let source = r#"button(id).tooltip("吾輩").child(('"', say!("猫"), x::Tooltip::new("名前")))"#;
    let found = literals(source);
    let found: Vec<_> = found
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            ("吾輩", ".tooltip"),
            ("猫", ""),
            ("名前", "x::Tooltip::new")
        ]
    );
}

#[test]
fn a_label_with_a_value_is_the_same_whatever_the_value_is_called() {
    assert_eq!(
        with_unnamed_blanks("ラベル「{label}」を外す"),
        "ラベル「{}」を外す"
    );
    assert_eq!(with_unnamed_blanks("{a}（{b}）"), "{}（{}）");
}

#[test]
fn only_the_test_modules_are_left_out_of_the_labels() {
    let source =
        "#[cfg(test)]\ntype A = B;\nact(\"吾輩\");\n#[cfg(test)]\nmod tests { act(\"猫\") }";
    for source in [source.to_owned(), source.replace('\n', "\r\n")] {
        assert_eq!(literals(&source), [("吾輩".to_owned(), "act".to_owned())]);
    }
}

#[test]
fn both_phones_have_every_button_and_menu_of_the_desktop_but_the_listed_ones() {
    let mut absent: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let phones = phones();
    let desktop = desktop();
    assert!(desktop.len() > 300, "{}", desktop.len());
    for (phone, has) in &phones {
        for label in desktop.difference(has) {
            absent.entry(label.clone()).or_default().push(phone);
        }
    }
    let other = SAID_IN_OTHER_WORDS_ON_THE_PHONE;
    let listed: BTreeSet<&str> = [
        WINDOWS_AND_PANES_OF_THE_PC,
        KEYBOARD_OF_THE_PC,
        FOLDERS_AND_PROGRAMS_OF_THE_PC,
        PHONES_REGISTERED_ON_THE_PC,
        PRINTED_BY_THE_OS_OF_THE_PHONE,
        GIVEN_BY_THE_OS_OF_THE_PHONE,
        TOLD_BY_HOVERING_ON_THE_PC,
        STILL_MISSING_ON_THE_PHONE,
    ]
    .concat()
    .into_iter()
    .chain(other.iter().map(|(desktop, _)| *desktop))
    .collect();
    let new: Vec<_> = absent
        .iter()
        .filter(|(label, _)| !listed.contains(label.as_str()))
        .collect();
    assert!(new.is_empty(), "スマホにない文言: {new:?}");
    let stale: Vec<_> = listed
        .iter()
        .filter(|label| !absent.contains_key(**label))
        .collect();
    assert!(stale.is_empty(), "一覧から外す文言: {stale:?}");
    for (phone, has) in &phones {
        let lost: Vec<_> = other
            .iter()
            .filter(|(_, own)| !has.contains(*own))
            .collect();
        assert!(lost.is_empty(), "{phone} の別の言い方がない文言: {lost:?}");
    }
}
