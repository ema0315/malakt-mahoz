use gpui_kit::*;
use malakt_words::say;

use crate::secondary;

actions!(
    malakt,
    [
        BrowserReload,
        BrowserBack,
        BrowserForward,
        FocusAddress,
        NewBrowserTab,
        ReopenTab,
        FindInPage,
        FindNext,
        FindPrevious,
        CloseFind,
        PrintPage,
        EditArtifact,
        NextTab,
        PreviousTab,
        CloseTab,
        NewTerminal,
        BrowserZoomIn,
        BrowserZoomOut,
        BrowserZoomReset,
        ClosePrint,
        SubmitPrint,
        ShowDownloads,
        CloseDownloads,
        CloseNet
    ]
);

#[derive(Clone, PartialEq, Eq, Debug, Action)]
#[action(namespace = malakt, no_json)]
pub struct SelectTab(pub usize);

const MAC: bool = cfg!(target_os = "macos");

pub const BROWSER: &str = "Browser";
pub const FIND: &str = "BrowserFind";
pub const PRINT: &str = "BrowserPrint";
pub const DOWNLOADS: &str = "BrowserDownloads";
pub const NET: &str = "BrowserNet";

pub const PRINT_KEY: &str = if cfg!(target_os = "macos") {
    "cmd-p"
} else {
    "ctrl-p"
};
pub const SHELL: &str = "AiShell";
pub const TERMINAL: &str = "Terminal";

fn digits(keys: [&'static str; 9], context: &'static str) -> Vec<KeyBinding> {
    keys.iter()
        .enumerate()
        .map(|(at, key)| KeyBinding::new(key, SelectTab(at + 1), Some(context)))
        .collect()
}

const CMD_DIGITS: [&str; 9] = [
    "cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5", "cmd-6", "cmd-7", "cmd-8", "cmd-9",
];
const CTRL_DIGITS: [&str; 9] = [
    "ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6", "ctrl-7", "ctrl-8", "ctrl-9",
];
const CTRL_ALT_DIGITS: [&str; 9] = [
    "ctrl-alt-1",
    "ctrl-alt-2",
    "ctrl-alt-3",
    "ctrl-alt-4",
    "ctrl-alt-5",
    "ctrl-alt-6",
    "ctrl-alt-7",
    "ctrl-alt-8",
    "ctrl-alt-9",
];

pub fn bind(cx: &mut App) {
    let browser = Some(BROWSER);
    let shell = Some(SHELL);
    let terminal = Some(TERMINAL);
    let mut keys = vec![
        KeyBinding::new("ctrl-tab", NextTab, shell),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, shell),
        KeyBinding::new("f5", BrowserReload, browser),
        KeyBinding::new(secondary!("r"), BrowserReload, browser),
        KeyBinding::new(secondary!("shift-r"), BrowserReload, browser),
        KeyBinding::new(secondary!("l"), FocusAddress, browser),
        KeyBinding::new(secondary!("t"), NewBrowserTab, browser),
        KeyBinding::new(secondary!("w"), CloseTab, browser),
        KeyBinding::new(secondary!("shift-t"), ReopenTab, browser),
        KeyBinding::new(secondary!("f"), FindInPage, browser),
        KeyBinding::new(secondary!("g"), FindNext, browser),
        KeyBinding::new(secondary!("shift-g"), FindPrevious, browser),
        KeyBinding::new(secondary!("p"), PrintPage, browser),
        KeyBinding::new(secondary!("e"), EditArtifact, browser),
        KeyBinding::new("ctrl-pagedown", NextTab, browser),
        KeyBinding::new("ctrl-pageup", PreviousTab, browser),
        KeyBinding::new("escape", CloseFind, Some(FIND)),
        KeyBinding::new("escape", ClosePrint, Some(PRINT)),
        KeyBinding::new("enter", SubmitPrint, Some(PRINT)),
        KeyBinding::new("escape", CloseDownloads, Some(DOWNLOADS)),
        KeyBinding::new("escape", CloseNet, Some(NET)),
    ];
    keys.extend(digits(if MAC { CMD_DIGITS } else { CTRL_DIGITS }, SHELL));
    if MAC {
        keys.extend([
            KeyBinding::new("cmd-[", BrowserBack, browser),
            KeyBinding::new("cmd-]", BrowserForward, browser),
            KeyBinding::new("cmd-shift-]", NextTab, shell),
            KeyBinding::new("cmd-shift-[", PreviousTab, shell),
            KeyBinding::new("cmd-alt-right", NextTab, browser),
            KeyBinding::new("cmd-alt-left", PreviousTab, browser),
            KeyBinding::new("cmd-t", NewTerminal, terminal),
            KeyBinding::new("cmd-w", CloseTab, terminal),
            KeyBinding::new("cmd-alt-l", ShowDownloads, browser),
            KeyBinding::new("cmd-shift-j", ShowDownloads, browser),
        ]);
    } else {
        keys.extend([
            KeyBinding::new("shift-f5", BrowserReload, browser),
            KeyBinding::new("ctrl-f5", BrowserReload, browser),
            KeyBinding::new("alt-left", BrowserBack, browser),
            KeyBinding::new("alt-right", BrowserForward, browser),
            KeyBinding::new("alt-d", FocusAddress, browser),
            KeyBinding::new("f6", FocusAddress, browser),
            KeyBinding::new("ctrl-f4", CloseTab, browser),
            KeyBinding::new("f3", FindNext, browser),
            KeyBinding::new("shift-f3", FindPrevious, browser),
            KeyBinding::new("ctrl-shift-t", NewTerminal, terminal),
            KeyBinding::new("ctrl-shift-w", CloseTab, terminal),
            KeyBinding::new("ctrl-j", ShowDownloads, browser),
        ]);
        keys.extend(digits(CTRL_ALT_DIGITS, TERMINAL));
    }
    cx.bind_keys(keys);
}

pub struct PageKeys {
    pub take: Vec<String>,
    pub soft: Vec<String>,
}

pub fn page_keys() -> PageKeys {
    let s = |keys: &[&str]| -> Vec<String> { keys.iter().map(|k| (*k).to_owned()).collect() };
    let mut take = if MAC {
        s(&[
            "cmd-l",
            "cmd-t",
            "cmd-w",
            "cmd-shift-t",
            "cmd-shift-]",
            "cmd-shift-[",
            "cmd-alt-right",
            "cmd-alt-left",
            "ctrl-tab",
            "ctrl-shift-tab",
            "cmd-alt-l",
            "cmd-shift-j",
            "ctrl-cmd-f",
            "cmd-j",
            "cmd-q",
            "cmd-,",
            "cmd-shift-n",
            "f1",
        ])
    } else {
        s(&[
            "ctrl-l",
            "alt-d",
            "f6",
            "ctrl-t",
            "ctrl-w",
            "ctrl-f4",
            "ctrl-shift-t",
            "ctrl-tab",
            "ctrl-shift-tab",
            "ctrl-pagedown",
            "ctrl-pageup",
            "f11",
            "ctrl-j",
            "ctrl-q",
            "ctrl-,",
            "ctrl-shift-n",
            "f1",
        ])
    };
    let modifier = if MAC { "cmd" } else { "ctrl" };
    take.extend((1..=9).map(|n| format!("{modifier}-{n}")));
    let soft = if MAC {
        s(&[
            "cmd-r",
            "cmd-shift-r",
            "cmd-[",
            "cmd-]",
            "cmd-f",
            "cmd-g",
            "cmd-shift-g",
            "cmd-p",
            "cmd-e",
            "cmd-/",
            "cmd-shift-/",
        ])
    } else {
        s(&[
            "f5",
            "shift-f5",
            "ctrl-f5",
            "ctrl-r",
            "ctrl-shift-r",
            "alt-left",
            "alt-right",
            "ctrl-f",
            "f3",
            "shift-f3",
            "ctrl-g",
            "ctrl-shift-g",
            "ctrl-p",
            "ctrl-e",
            "ctrl-/",
            "ctrl-shift-/",
        ])
    };
    let script_order = |keys: Vec<String>| keys.iter().map(|k| in_script_order(k)).collect();
    PageKeys {
        take: script_order(take),
        soft: script_order(soft),
    }
}

fn in_script_order(key: &str) -> String {
    const ORDER: [&str; 4] = ["ctrl", "alt", "shift", "cmd"];
    let mut parts: Vec<&str> = key.split('-').collect();
    let last = parts.pop().unwrap_or_default();
    parts.sort_by_key(|part| ORDER.iter().position(|m| m == part));
    parts.push(last);
    parts.join("-")
}

pub fn is_page_key(key: &str) -> bool {
    let keys = page_keys();
    let key = in_script_order(key);
    keys.take.iter().chain(&keys.soft).any(|k| *k == key)
}

pub fn keystroke(key: &str) -> Option<Keystroke> {
    let os = if MAC {
        OperatingSystem::Mac
    } else if cfg!(windows) {
        OperatingSystem::Windows
    } else {
        OperatingSystem::Linux
    };
    Keystroke::parse_with_os(key, os).ok()
}

fn pick(windows: &'static str, mac: &'static str) -> &'static str {
    if MAC {
        mac
    } else {
        windows
    }
}

pub fn browser_help() -> Vec<(&'static str, &'static str)> {
    vec![
        (pick("Ctrl+R / F5", "⌘R"), say!("読み込み直す")),
        (pick("Alt+← / Alt+→", "⌘[ / ⌘]"), say!("戻る / 進む")),
        (pick("Ctrl+L / Alt+D / F6", "⌘L"), say!("URL の欄")),
        (pick("Ctrl+T", "⌘T"), say!("新しいタブ")),
        (pick("Ctrl+W", "⌘W"), say!("タブを閉じる")),
        (pick("Ctrl+Shift+T", "⇧⌘T"), say!("閉じたタブを開き直す")),
        (
            pick("Ctrl+Tab / Ctrl+Shift+Tab", "⌃Tab / ⌃⇧Tab"),
            say!("次 / 前のタブ"),
        ),
        (
            pick("Ctrl+1 〜 Ctrl+9", "⌘1 〜 ⌘9"),
            say!("その番号のタブ（9 は最後）"),
        ),
        (pick("Ctrl+F", "⌘F"), say!("ページ内を検索")),
        (pick("Enter / F3", "Enter / ⌘G"), say!("次を検索")),
        (
            pick("Shift+Enter / Shift+F3", "⇧Enter / ⇧⌘G"),
            say!("前を検索"),
        ),
        (
            pick("Ctrl++ / Ctrl+- / Ctrl+0", "⌘+ / ⌘- / ⌘0"),
            say!("拡大 / 縮小 / 100%"),
        ),
        (pick("Ctrl+P", "⌘P"), say!("印刷・PDF に保存")),
        (pick("Ctrl+E", "⌘E"), say!("アーティファクトを編集")),
        (
            crate::artifact_direct::SAVE_KEY,
            say!("ページの上の編集を保存"),
        ),
        ("Esc", say!("ページの上の編集を閉じる")),
        (pick("Ctrl+J", "⌥⌘L"), say!("ダウンロード")),
        (pick("F11", "⌃⌘F"), say!("全画面")),
    ]
}

pub fn terminal_help() -> Vec<(&'static str, &'static str)> {
    vec![
        (pick("Ctrl+Shift+C", "⌘C"), say!("コピー")),
        (pick("Ctrl+Shift+V / Ctrl+V", "⌘V"), say!("貼り付け")),
        (
            pick("Ctrl+C", "⌃C"),
            say!("選んでいればコピー、なければ中断"),
        ),
        (pick("Ctrl+Shift+A", "⌘A"), say!("すべて選ぶ")),
        (pick("Ctrl+Shift+T", "⌘T"), say!("新しいターミナル")),
        (pick("Ctrl+Shift+W", "⌘W"), say!("タブを閉じる")),
        (
            pick("Ctrl+Tab / Ctrl+Shift+Tab", "⌃Tab / ⌃⇧Tab"),
            say!("次 / 前のタブ"),
        ),
        (
            pick("Ctrl+Alt+1 〜 9", "⌘1 〜 ⌘9"),
            say!("その番号のタブ（9 は最後）"),
        ),
        ("Shift+PageUp / PageDown", say!("出力をさかのぼる")),
        (
            pick(say!("Ctrl+クリック"), say!("⌘クリック")),
            say!("リンクをブラウザで開く"),
        ),
        (pick("F11", "⌃⌘F"), say!("全画面")),
    ]
}

#[cfg(test)]
mod tests {
    use super::{
        bind, browser_help, in_script_order, is_page_key, keystroke, page_keys, pick,
        terminal_help, BROWSER, DOWNLOADS, FIND, MAC, NET, PRINT, PRINT_KEY, SHELL, TERMINAL,
    };
    use gpui_kit::{App, KeyContext, TestAppContext};

    #[test]
    fn page_keys_parse_and_are_unique() {
        let keys = page_keys();
        let all: Vec<&String> = keys.take.iter().chain(&keys.soft).collect();
        for key in &all {
            let parsed = keystroke(key).unwrap_or_else(|| panic!("{key} 時々我々を"));
            assert!(!parsed.key.is_empty(), "{key}");
            assert!(is_page_key(key));
        }
        let mut sorted = all.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), all.len(), "もあとで聞くとそれは");
        assert!(!is_page_key("ctrl-a"), "書生という人間中で一番獰悪な種族");
        assert!(!is_page_key("ctrl-c"));
    }

    #[test]
    fn page_keys_follow_the_script_order() {
        assert_eq!(in_script_order("cmd-shift-t"), "shift-cmd-t");
        assert_eq!(in_script_order("cmd-alt-right"), "alt-cmd-right");
        assert_eq!(in_script_order("cmd-shift-]"), "shift-cmd-]");
        assert_eq!(in_script_order("ctrl-cmd-f"), "ctrl-cmd-f");
        assert_eq!(in_script_order("ctrl-shift-tab"), "ctrl-shift-tab");
        assert_eq!(in_script_order("f11"), "f11");
        assert_eq!(in_script_order("ctrl-,"), "ctrl-,");
        if cfg!(target_os = "macos") {
            assert!(is_page_key("shift-cmd-t") && is_page_key("cmd-shift-t"));
        }
        let keys = page_keys();
        for key in keys.take.iter().chain(&keys.soft) {
            assert_eq!(&in_script_order(key), key);
        }
    }

    fn bound(cx: &App, context: &str, key: &str) -> Option<String> {
        bound_in(cx, &[context], key)
    }

    fn bound_in(cx: &App, contexts: &[&str], key: &str) -> Option<String> {
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        let typed = keystroke(key).unwrap_or_else(|| panic!("{key}"));
        let stack: Vec<KeyContext> = contexts
            .iter()
            .map(|c| KeyContext::parse(c).unwrap())
            .collect();
        let (found, _) = keymap.bindings_for_input(&[typed], &stack);
        found.first().map(|b| b.action().name().to_owned())
    }

    fn os(others: &'static str, mac: &'static str) -> &'static str {
        pick(others, mac)
    }

    #[gpui_kit::test]
    fn browser_keys_run_the_browser_actions(cx: &mut TestAppContext) {
        cx.update(|cx| {
            bind(cx);
            for (key, action) in [
                ("f5", "malakt::BrowserReload"),
                (os("ctrl-r", "cmd-r"), "malakt::BrowserReload"),
                (os("ctrl-l", "cmd-l"), "malakt::FocusAddress"),
                (os("ctrl-t", "cmd-t"), "malakt::NewBrowserTab"),
                (os("ctrl-w", "cmd-w"), "malakt::CloseTab"),
                (os("ctrl-shift-t", "cmd-shift-t"), "malakt::ReopenTab"),
                (os("ctrl-f", "cmd-f"), "malakt::FindInPage"),
                (os("ctrl-g", "cmd-g"), "malakt::FindNext"),
                (os("ctrl-shift-g", "cmd-shift-g"), "malakt::FindPrevious"),
                (PRINT_KEY, "malakt::PrintPage"),
                (os("ctrl-e", "cmd-e"), "malakt::EditArtifact"),
                ("ctrl-pagedown", "malakt::NextTab"),
                ("ctrl-pageup", "malakt::PreviousTab"),
                (os("alt-left", "cmd-["), "malakt::BrowserBack"),
                (os("alt-right", "cmd-]"), "malakt::BrowserForward"),
                (os("ctrl-j", "cmd-shift-j"), "malakt::ShowDownloads"),
            ] {
                assert_eq!(bound(cx, BROWSER, key).as_deref(), Some(action), "{key}");
            }
        });
    }

    #[gpui_kit::test]
    fn text_size_keys_run_the_same_actions_in_every_place(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::shortcuts::bind(cx);
            bind(cx);
            let keys = crate::shortcuts::LARGER_KEYS
                .map(|key| (key, "malakt::TextLarger"))
                .into_iter()
                .chain([
                    (crate::shortcuts::SMALLER_KEY, "malakt::TextSmaller"),
                    (crate::shortcuts::RESET_KEY, "malakt::TextReset"),
                ]);
            for (key, action) in keys {
                for stack in [
                    &[][..],
                    &["Root", "MainView"],
                    &["Root", "MainView", BROWSER, "Input"],
                    &["Root", BROWSER],
                    &["Root", "AiWindow", TERMINAL],
                ] {
                    assert_eq!(
                        bound_in(cx, stack, key).as_deref(),
                        Some(action),
                        "{key} {stack:?}"
                    );
                }
            }
        });
    }

    #[gpui_kit::test]
    fn shell_keys_switch_tabs(cx: &mut TestAppContext) {
        cx.update(|cx| {
            bind(cx);
            assert_eq!(
                bound(cx, SHELL, "ctrl-tab").as_deref(),
                Some("malakt::NextTab")
            );
            assert_eq!(
                bound(cx, SHELL, "ctrl-shift-tab").as_deref(),
                Some("malakt::PreviousTab")
            );
            assert_eq!(
                bound(cx, SHELL, os("ctrl-3", "cmd-3")).as_deref(),
                Some("malakt::SelectTab")
            );
        });
    }

    #[gpui_kit::test]
    fn terminal_keys_open_and_close_terminals(cx: &mut TestAppContext) {
        cx.update(|cx| {
            bind(cx);
            assert_eq!(
                bound(cx, TERMINAL, os("ctrl-shift-t", "cmd-t")).as_deref(),
                Some("malakt::NewTerminal")
            );
            assert_eq!(
                bound(cx, TERMINAL, os("ctrl-shift-w", "cmd-w")).as_deref(),
                Some("malakt::CloseTab")
            );
            if !MAC {
                assert_eq!(
                    bound(cx, TERMINAL, "ctrl-alt-2").as_deref(),
                    Some("malakt::SelectTab")
                );
            }
        });
    }

    #[gpui_kit::test]
    fn escape_closes_what_is_open_over_the_page(cx: &mut TestAppContext) {
        cx.update(|cx| {
            bind(cx);
            assert_eq!(
                bound(cx, FIND, "escape").as_deref(),
                Some("malakt::CloseFind")
            );
            assert_eq!(
                bound(cx, PRINT, "escape").as_deref(),
                Some("malakt::ClosePrint")
            );
            assert_eq!(
                bound(cx, PRINT, "enter").as_deref(),
                Some("malakt::SubmitPrint")
            );
            assert_eq!(
                bound(cx, DOWNLOADS, "escape").as_deref(),
                Some("malakt::CloseDownloads")
            );
            assert_eq!(
                bound(cx, NET, "escape").as_deref(),
                Some("malakt::CloseNet")
            );
        });
    }

    #[test]
    fn the_help_lists_name_each_key_once() {
        for help in [browser_help(), terminal_help()] {
            let mut what: Vec<&str> = help.iter().map(|(_, what)| *what).collect();
            let all = what.len();
            what.sort();
            what.dedup();
            assert_eq!(what.len(), all);
            assert!(help.iter().all(|(key, _)| !key.is_empty()));
        }
        assert!(browser_help().contains(&(os("Ctrl+F", "⌘F"), "ページ内を検索")));
        assert!(browser_help().contains(&(os("Ctrl+E", "⌘E"), "アーティファクトを編集")));
        assert!(terminal_help().contains(&(os("Ctrl+Shift+C", "⌘C"), "コピー")));
    }
}
