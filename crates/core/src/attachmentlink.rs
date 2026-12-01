//! 添付ファイルへのリンク。コメントや説明の書く欄にファイルを添付すると、本文のカーソルの所に入る。
//! 画像は `![名前](リンク)` で本文の中に絵として出し、ほかは `[名前](リンク)` で押すと開く。

/// リンクの頭。この後ろに添付の ID が続く。
pub const PREFIX: &str = "malakt-mahoz://attachment/";

/// 本文の中に絵として出す画像の拡張子。
const INLINE_IMAGES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

/// 添付へのリンク。
pub fn url(attachment_id: &str) -> String {
    format!("{PREFIX}{attachment_id}")
}

/// リンクが指す添付の ID。添付へのリンクでなければ `None`。
pub fn id_of(url: &str) -> Option<&str> {
    let id = url.strip_prefix(PREFIX)?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())).then_some(id)
}

/// 文章の中のリンクが指す添付の ID。出てきた順で、同じものは 1 回だけ。
pub fn find(text: &str) -> Vec<&str> {
    crate::tasklink::find_ids(PREFIX, text)
}

/// 本文の中に絵として出すファイルか（名前の拡張子で決める）。
pub fn is_inline_image(name: &str) -> bool {
    let lower = name.to_lowercase();
    INLINE_IMAGES
        .iter()
        .any(|ext| lower.ends_with(&format!(".{ext}")))
}

/// 本文に入れる Markdown。画像は `![名前](リンク)`、ほかは `[名前](リンク)`。
pub fn snippet(name: &str, attachment_id: &str) -> String {
    let bang = if is_inline_image(name) { "!" } else { "" };
    format!("{bang}[{}]({})", escape(name), url(attachment_id))
}

/// リンクの文で Markdown の記号として読まれる文字に `\` を付ける。
fn escape(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (i, &c) in chars.iter().enumerate() {
        let word = |at: Option<&char>| at.is_some_and(|c| c.is_ascii_alphanumeric());
        let escaped = match c {
            '\\' | '[' | ']' | '(' | ')' | '<' | '>' | '*' | '`' | '&' => true,
            // 英数字にはさまれた `_` は、ふつうの文字のまま
            '_' => !(word(i.checked_sub(1).and_then(|p| chars.get(p))) && word(chars.get(i + 1))),
            _ => false,
        };
        if escaped {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `value` の `start..end`（バイト）を `text` に置き換えるときに入れる文。
/// 前後が行の途中なら改行を付けて、リンクが 1 行に 1 つになるようにする。
pub fn line_of(value: &str, start: usize, end: usize, text: &str) -> String {
    let start = start.min(value.len());
    let end = end.clamp(start, value.len());
    let (before, after) = (&value[..start], &value[end..]);
    let lead = if before.is_empty() || before.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    let trail = if after.starts_with('\n') { "" } else { "\n" };
    format!("{lead}{text}{trail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_are_shown_and_other_files_are_linked() {
        assert_eq!(
            snippet("shot.PNG", "a1"),
            "![shot.PNG](malakt-mahoz://attachment/a1)"
        );
        assert_eq!(
            snippet("notes.pdf", "b2"),
            "[notes.pdf](malakt-mahoz://attachment/b2)"
        );
        // 絵にしない画像（SVG など）は、押して開くリンク
        assert_eq!(
            snippet("logo.svg", "c3"),
            "[logo.svg](malakt-mahoz://attachment/c3)"
        );
    }

    #[test]
    fn markdown_marks_in_the_name_are_escaped() {
        assert_eq!(escape("a[1](x)*.txt"), r"a\[1\]\(x\)\*.txt");
        assert_eq!(escape("my_file_name.txt"), "my_file_name.txt");
        assert_eq!(escape("_draft_.txt"), r"\_draft\_.txt");
        assert_eq!(escape("の行_.pdf"), r"の行\_.pdf");
    }

    #[test]
    fn links_are_found_and_read_back() {
        let text = format!("{} と {} と {}", url("a1"), url("b2"), url("a1"));
        assert_eq!(find(&text), vec!["a1", "b2"]);
        assert_eq!(id_of(&url("a1")), Some("a1"));
        assert_eq!(id_of("malakt-mahoz://attachment/"), None);
        assert_eq!(id_of("malakt-mahoz://comment/a1"), None);
    }

    #[test]
    fn the_link_gets_a_line_of_its_own() {
        assert_eq!(line_of("", 0, 0, "L"), "L\n");
        assert_eq!(line_of("abc", 3, 3, "L"), "\nL\n");
        assert_eq!(line_of("abc\n", 4, 4, "L"), "L\n");
        assert_eq!(line_of("ab\ncd", 2, 2, "L"), "\nL");
        // 選んでいる所は置き換わる
        assert_eq!(line_of("ab\nXY\ncd", 3, 5, "L"), "L");
    }
}
