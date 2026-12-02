pub const GROUPS: &[(&str, &[&str])] = &[
    (
        "よく使う",
        &["👍", "❤️", "😂", "🎉", "🙏", "👀", "✅", "🔥", "💯", "😊"],
    ),
    (
        "顔",
        &[
            "😀", "😃", "😄", "😁", "😆", "😅", "🤣", "🙂", "🙃", "😉", "😇", "🥰", "😍", "🤩",
            "😘", "😋", "😛", "😜", "🤪", "😝", "🤗", "🤭", "🤫", "🤔", "🤐", "🤨", "😐", "😑",
            "😶", "😏", "😒", "🙄", "😬", "😌", "😔", "😪", "😴", "😷", "🤒", "🤕", "🤢", "🥵",
            "🥶", "😵", "🤯", "🥳", "😎", "🤓", "🧐", "😕", "😟", "🙁", "😮", "😯", "😲", "😳",
            "🥺", "😢", "😭", "😱", "😖", "😣", "😞", "😓", "😩", "😫", "😤", "😡", "😠", "🤬",
            "😈", "💀", "🤡", "👻", "👽", "🤖", "😺", "😸", "😹", "😻",
        ],
    ),
    (
        "手",
        &[
            "👎", "👌", "✌️", "🤞", "🤟", "🤘", "🤙", "👈", "👉", "👆", "👇", "☝️", "✋", "🤚",
            "🖐️", "🖖", "👋", "👏", "🙌", "👐", "🤲", "🤝", "✊", "👊", "🤛", "🤜", "💪", "✍️",
            "🙆", "🙇",
        ],
    ),
    (
        "ハート",
        &[
            "🧡", "💛", "💚", "💙", "💜", "🖤", "🤍", "🤎", "💔", "❣️", "💕", "💞", "💓", "💗",
            "💖", "💘", "💝",
        ],
    ),
    (
        "記号",
        &[
            "✔️", "☑️", "❌", "❎", "⭕", "❗", "❓", "‼️", "⁉️", "⚠️", "🚫", "⛔", "💤", "💢",
            "💥", "💦", "💨", "💫", "💬", "💭", "✨", "⭐", "🌟", "⚡", "🆗", "🆕", "🆙", "🔝",
            "🔴", "🟢",
        ],
    ),
    (
        "もの",
        &[
            "🎊", "🎈", "🎁", "🏆", "🥇", "🎯", "🚀", "💡", "📌", "📎", "📝", "📅", "⏰", "⌛",
            "🔔", "🔑", "🔒", "💰", "📈", "📉", "🛠️", "⚙️", "🧠", "👑", "💎", "📣", "🍀", "🌈",
            "☀️", "🌙",
        ],
    ),
    (
        "食べ物と動物",
        &[
            "☕", "🍵", "🍺", "🍻", "🍰", "🍣", "🍜", "🍙", "🍎", "🍓", "🐶", "🐱", "🐼", "🐧",
            "🐸", "🐢", "🦄", "🐝", "🌸", "🌻",
        ],
    ),
];

pub const FONT: &str = if cfg!(target_os = "macos") {
    "Apple Color Emoji"
} else if cfg!(target_os = "windows") {
    "Segoe UI Emoji"
} else {
    "Noto Color Emoji"
};

pub fn emoji_font<E: gpui_kit::Styled>(mut element: E) -> E {
    let style = element.text_style();
    style.font_family = Some(FONT.into());
    style.font_fallbacks = Some(gpui_kit::FontFallbacks::default());
    element
}

pub fn count() -> usize {
    GROUPS.iter().map(|(_, list)| list.len()).sum()
}

pub fn is_reaction(emoji: &str) -> bool {
    GROUPS.iter().any(|(_, list)| list.contains(&emoji))
}

pub fn all() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for (_, list) in GROUPS {
        for emoji in *list {
            if !out.contains(emoji) {
                out.push(emoji);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn about_two_hundred_reactions_without_repeats() {
        let all = all();
        assert_eq!(all.len(), count(), "同じ絵文字が 2 代表者を通じ");
        assert!((180..=220).contains(&all.len()), "{}", all.len());
        assert!(is_reaction("👍"));
        assert!(!is_reaction("a"));
    }
}
