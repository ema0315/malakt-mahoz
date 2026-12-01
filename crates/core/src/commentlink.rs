//! コメントへのリンク。AI bot の入力欄に貼ると、そのコメントを添える。開くと、そのタスクの詳細でコメントを出す。

/// リンクの頭。この後ろにコメントの ID が続く。
pub const PREFIX: &str = "malakt-mahoz://comment/";

/// コメントへのリンク。
pub fn url(comment_id: &str) -> String {
    format!("{PREFIX}{comment_id}")
}

/// 文章の中のリンクが指すコメントの ID。出てきた順で、同じものは 1 回だけ。
pub fn find(text: &str) -> Vec<&str> {
    crate::tasklink::find_ids(PREFIX, text)
}

/// リンクが指すコメントの ID。コメントへのリンクでなければ `None`。
pub fn id_of(url: &str) -> Option<&str> {
    let id = url.strip_prefix(PREFIX)?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric())).then_some(id)
}

/// 添えたコメントのチップに出す名前。本文の最初の行を `LABEL_CHARS` 文字まで。本文がなければ「コメント」。
/// 本文のタスクへのリンクは、詳細ではカードで出るので名前に入れない。
pub fn label(body: &str) -> String {
    let body = crate::tasklink::strip(body);
    let line = body
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    if line.is_empty() {
        return "コメント".to_owned();
    }
    if line.chars().count() <= LABEL_CHARS {
        return line.to_owned();
    }
    let mut out: String = line.chars().take(LABEL_CHARS).collect();
    out.push('…');
    out
}

/// チップに出す本文の頭の文字数。
const LABEL_CHARS: usize = 30;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_found_in_order_without_duplicates() {
        let a = url("01ABC");
        let b = url("01XYZ");
        assert_eq!(a, "malakt-mahoz://comment/01ABC");
        let text = format!("{a}\n{b} と {a}、タスクは {}", crate::tasklink::url("01T"));
        assert_eq!(find(&text), ["01ABC", "01XYZ"]);
        // タスクやワークスペースのリンクとは混ざらない
        assert_eq!(crate::tasklink::find(&text), ["01T"]);
        assert!(crate::wslink::find(&text).is_empty());
        assert!(find("malakt-mahoz://comment/ だけ").is_empty());
        assert_eq!(id_of(&a), Some("01ABC"));
        assert_eq!(id_of("malakt-mahoz://comment/"), None);
        assert_eq!(id_of("malakt-mahoz://comment/01A?x"), None);
        assert_eq!(id_of(&crate::tasklink::url("01T")), None);
    }

    #[test]
    fn the_label_is_the_first_line() {
        assert_eq!(
            label("\n  会場はwybqrlivにした\n府の行為"),
            "会場はwybqrlivにした"
        );
        assert_eq!(label("  \n"), "コメント");
        assert_eq!(label(&crate::tasklink::url("01T")), "コメント");
        let long = "あ".repeat(40);
        assert_eq!(label(&long), format!("{}…", "あ".repeat(30)));
    }
}
