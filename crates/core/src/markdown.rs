//! 本文（説明・コメント・完了報告・AI の返答）の Markdown を、画面に出す形にそろえる。
//!
//! - GitHub のコメントと同じく、段落の中の改行はそのまま改行として見せる（marked の
//!   `breaks: true` と同じ）。CommonMark では段落の中の改行は空白になるので、改行の前に
//!   空白 3 つ（強制改行）を足す。コードブロック・インラインコード・表などには足さない。
//! - 文の中にそのまま書いた URL は、GFM では後ろの日本語の文字までリンクになる
//!   （「https://e.x/aを見て」の「を見て」まで）。URL の部分だけを `<…>` で囲む。
//!
//! 足した分だけ位置がずれるので、画面で選んだ範囲を元の本文の位置に戻す
//! [`Rendered::to_source`] を持つ。

use ::markdown::mdast::Node;
use ::markdown::ParseOptions;

/// 画面に出す Markdown と、元の本文の位置への戻し方。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rendered {
    /// 描く文。
    pub text: String,
    /// 足した文字列と、足した元の本文での位置（小さい順）。
    inserted: Vec<(usize, &'static str)>,
}

impl Rendered {
    /// 描く文での位置を、元の本文での位置にする。足した文字の上なら、足した位置。
    pub fn to_source(&self, at: usize) -> usize {
        let mut added = 0;
        for &(pos, s) in &self.inserted {
            let start = pos + added;
            if at <= start {
                break;
            }
            if at < start + s.len() {
                return pos;
            }
            added += s.len();
        }
        at - added
    }
}

/// 強制改行（行の終わりの空白）。書いた人の強制改行（ふつうは空白 2 つ）と見分けるため、3 つにする。
/// コピーするときは、3 つのものだけを外す（[`copied`]）。
const BREAK: &str = "   ";

/// 説明・コメント・完了報告: 改行をそのまま見せ、URL をリンクにする。
pub fn with_line_breaks(source: &str) -> Rendered {
    render(source, true)
}

/// AI の返答: URL だけをリンクにする（改行は Markdown のまま）。
pub fn with_links(source: &str) -> Rendered {
    render(source, false)
}

fn render(source: &str, breaks: bool) -> Rendered {
    let mut inserted = Vec::new();
    let needed = (breaks && source.contains('\n')) || source.contains("://");
    if needed {
        if let Some(root) = parse(source) {
            collect(&root, source, breaks, false, &mut inserted);
        }
    }
    // 同じ位置に足すものは、集めた順（URL の閉じ `>` のあとに改行）のまま
    inserted.sort_by_key(|&(pos, _)| pos);
    let extra: usize = inserted.iter().map(|(_, s)| s.len()).sum();
    let mut text = String::with_capacity(source.len() + extra);
    let mut from = 0;
    for &(pos, s) in &inserted {
        text.push_str(&source[from..pos]);
        text.push_str(s);
        from = pos;
    }
    text.push_str(&source[from..]);
    Rendered { text, inserted }
}

/// 画面で選んでコピーした Markdown を、元の本文の書き方に戻す。
///
/// 画面の Markdown は、選んだ所を元の書き方（見出しの `#`、`**太字**`、箇条書きの `-`、
/// `[文](URL)`）でコピーする。ただ、画面に描く文は元の本文に手を入れてあるので、その分を戻す。
///
/// - [`with_line_breaks`] が改行の前に足した空白 3 つ（強制改行）は、改行だけにする。書いた人の強制改行は残す。
/// - [`with_links`] が URL を囲んだ `<…>` は外す。
/// - [`with_chips`] が issue と PR をリンクにした `[issue #3851](malakt-mahoz://ref/…)` は、書いた文に戻す。
/// - `tasklink::as_links` がタスクへのリンクにした `[タスク](malakt-mahoz://task/…)` は、リンクだけに戻す。
///
/// コードの中は変えない。読めない文はそのまま返す。
pub fn copied(text: &str) -> String {
    let needed = text.contains("   \n")
        || text.contains("   \r\n")
        || text.contains("<http")
        || text.contains("](http")
        || text.contains("malakt-mahoz://");
    if !needed {
        return text.to_owned();
    }
    let Some(root) = parse(text) else {
        return text.to_owned();
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    copy_walk(&root, text, &mut edits);
    if edits.is_empty() {
        return text.to_owned();
    }
    edits.sort_by_key(|&(start, ..)| start);
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (start, end, with) in &edits {
        if *start < from {
            continue;
        }
        out.push_str(&text[from..*start]);
        out.push_str(with);
        from = *end;
    }
    out.push_str(&text[from..]);
    out
}

fn copy_walk(node: &Node, text: &str, edits: &mut Vec<(usize, usize, String)>) {
    let span = node
        .position()
        .map(|p| (p.start.offset, p.end.offset))
        .filter(|&(start, end)| text.get(start..end).is_some());
    match (node, span) {
        // 足した強制改行（行の終わりの空白 3 つ）は改行だけにする。書いた人の強制改行（空白 2 つ、`\`）は残す
        (Node::Break(_), Some((start, end))) => {
            let slice = &text[start..end];
            let newline = slice.trim_start_matches(' ');
            if slice.len() - newline.len() == BREAK.len() {
                edits.push((start, end, newline.to_owned()));
            }
            return;
        }
        (Node::Link(link), Some((start, end))) => {
            let slice = &text[start..end];
            if link.url.starts_with(crate::issueref::PREFIX) {
                // チップにした issue と PR は、書いた文に戻す
                let written = node
                    .children()
                    .and_then(|c| Some((c.first()?.position()?, c.last()?.position()?)))
                    .and_then(|(a, b)| text.get(a.start.offset..b.end.offset));
                if let Some(written) = written {
                    edits.push((start, end, written.to_owned()));
                }
                return;
            }
            if link.url.starts_with(crate::tasklink::PREFIX)
                && slice == format!("[タスク]({})", link.url)
            {
                edits.push((start, end, link.url.clone()));
                return;
            }
            // そのまま書いた URL は、画面が `[URL](URL)` の形でコピーする。書いた URL に戻す。
            // 途中まで選ぶと `[https://e.x/a](https://e.x/abc)` になる。途中で切れるのは選んだ所の
            // 頭と終わりだけなので、そこにあるリンクだけ、選んだ所までの URL にする（文の中の
            // `[https://e.x](https://e.x/abc)` は書いたリンクとして残す）
            let shown = node
                .children()
                .and_then(|c| Some((c.first()?.position()?, c.last()?.position()?)))
                .and_then(|(a, b)| text.get(a.start.offset..b.end.offset));
            if let Some(shown) = shown.filter(|_| slice.starts_with('[')) {
                let (first, last) = (start == 0, end == text.trim_end().len());
                let urlish = shown.bytes().all(|b| b.is_ascii_graphic())
                    && (shown.starts_with("http") || shown.contains(['/', '.']));
                let cut = urlish
                    && (last && link.url.starts_with(shown)
                        || first && link.url.ends_with(shown)
                        || first && last && link.url.contains(shown));
                if shown == link.url || cut {
                    edits.push((start, end, shown.to_owned()));
                    return;
                }
            }
            let bracketed = slice.starts_with('<') && slice.ends_with('>');
            let ours = link.url.starts_with("http://")
                || link.url.starts_with("https://")
                || link.url.starts_with(crate::artifact::PREFIX);
            if bracketed && ours {
                edits.push((start, end, slice[1..slice.len() - 1].to_owned()));
                return;
            }
        }
        _ => {}
    }
    if let Some(children) = node.children() {
        for child in children {
            copy_walk(child, text, edits);
        }
    }
}

/// AI の返答の中の issue と PR（「issue #3851」「ha5ppzohjmvae9xd#2604」）を、`resolve` が返すリンクにする
/// （画面でチップになる）。`resolve` は、リポジトリの名前から含めるか（`true`）と、リンクを返す。
/// 見つからないものはそのまま。チップとチップの間の「、」などの区切りだけの文は、空白 1 つにする。
/// [`with_links`] のあとに呼ぶ。
pub fn with_chips(
    source: &str,
    resolve: &mut dyn FnMut(&crate::issueref::Ref) -> Option<(bool, String)>,
) -> String {
    if !source.contains('#') && !source.contains("malakt-mahoz://") {
        return source.to_owned();
    }
    let Some(root) = parse(source) else {
        return source.to_owned();
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    chip_walk(&root, source, resolve, &mut edits);
    if edits.is_empty() {
        return source.to_owned();
    }
    edits.sort_by_key(|&(start, ..)| start);
    let mut out = String::with_capacity(source.len() + edits.len() * 40);
    let mut from = 0;
    for (start, end, text) in &edits {
        if *start < from {
            continue;
        }
        out.push_str(&source[from..*start]);
        out.push_str(text);
        from = *end;
    }
    out.push_str(&source[from..]);
    out
}

/// 画面がチップにするリンク。
fn is_chip_url(url: &str) -> bool {
    url.starts_with(crate::tasklink::PREFIX)
        || url.starts_with(crate::commentlink::PREFIX)
        || url.starts_with(crate::issueref::PREFIX)
        || url.starts_with(crate::artifact::PREFIX)
}

/// 並んだ子の 1 つ。
enum Piece {
    Chip,
    Plain(usize, usize),
    Other,
}

fn chip_walk(
    node: &Node,
    source: &str,
    resolve: &mut dyn FnMut(&crate::issueref::Ref) -> Option<(bool, String)>,
    edits: &mut Vec<(usize, usize, String)>,
) {
    // リンクの文字とコードの中は、そのまま
    if matches!(
        node,
        Node::Link(_)
            | Node::LinkReference(_)
            | Node::Code(_)
            | Node::InlineCode(_)
            | Node::Html(_)
    ) {
        return;
    }
    let Some(children) = node.children() else {
        return;
    };
    let mut pieces: Vec<Piece> = Vec::new();
    for child in children {
        let span = child
            .position()
            .map(|p| (p.start.offset, p.end.offset))
            .filter(|&(start, end)| source.get(start..end).is_some());
        match (child, span) {
            (Node::Link(link), Some(_)) if is_chip_url(&link.url) => pieces.push(Piece::Chip),
            (Node::Text(_), Some((start, end))) => {
                let slice = &source[start..end];
                let mut from = 0;
                for found in crate::issueref::find(slice) {
                    if found.bare_start < from {
                        continue;
                    }
                    let Some((named, url)) = resolve(&found) else {
                        continue;
                    };
                    let head = if named { found.start } else { found.bare_start };
                    let head = head.max(from);
                    if head > from {
                        pieces.push(Piece::Plain(start + from, start + head));
                    }
                    let written = &slice[head..found.end];
                    edits.push((
                        start + head,
                        start + found.end,
                        format!("[{written}]({url})"),
                    ));
                    pieces.push(Piece::Chip);
                    from = found.end;
                }
                if from < slice.len() {
                    pieces.push(Piece::Plain(start + from, end));
                }
            }
            _ => {
                pieces.push(Piece::Other);
                chip_walk(child, source, resolve, edits);
            }
        }
    }
    for window in pieces.windows(3) {
        if let [Piece::Chip, Piece::Plain(start, end), Piece::Chip] = window {
            if crate::issueref::is_separator(&source[*start..*end]) {
                edits.push((*start, *end, " ".to_owned()));
            }
        }
    }
}

/// 画面と同じ読み方（GFM と数式）で読む。読めない本文は `None`（そのまま描く）。
fn parse(source: &str) -> Option<Node> {
    let mut options = ParseOptions::gfm();
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    // markdown 1.0.0 は入力によって panic するので、アプリごと落とさない
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ::markdown::to_mdast(source, &options)
    }))
    .ok()?
    .ok()
}

/// 文の中の改行と、日本語の文字まで続いてしまった URL の位置を集める。
fn collect(
    node: &Node,
    source: &str,
    breaks: bool,
    in_link: bool,
    out: &mut Vec<(usize, &'static str)>,
) {
    let Some(pos) = node.position() else { return };
    let (start, end) = (pos.start.offset, pos.end.offset);
    let Some(slice) = source.get(start..end) else {
        return;
    };
    match node {
        Node::Text(_) => {
            // そのまま書いたアーティファクトへのリンクは、リンクにする（画面でチップになる）
            if !in_link {
                for (from, to) in crate::artifact::spans(slice) {
                    out.push((start + from, "<"));
                    out.push((start + to, ">"));
                }
            }
            if breaks {
                for (i, _) in slice.match_indices('\n') {
                    let at = start + i;
                    // CRLF なら CR の前に足す
                    let at = if at > start && source.as_bytes()[at - 1] == b'\r' {
                        at - 1
                    } else {
                        at
                    };
                    out.push((at, BREAK));
                }
            }
            return;
        }
        // 文の中にそのまま書いた URL（`<…>` や `[…](…)` でないもの）は、GFM では
        // 「詳細はhttps://e.x/aを見て」の「を見て」までリンクになる。日本語の前で切る
        Node::Link(_) if !in_link && find_scheme(slice) == Some(0) => {
            let url = url_end(slice);
            if url < slice.len() {
                out.push((start, "<"));
                out.push((start + url, ">"));
            }
            return;
        }
        _ => {}
    }
    // リンクの文字の中は、リンクにし直さない
    let in_link = in_link || matches!(node, Node::Link(_) | Node::LinkReference(_));
    if let Some(children) = node.children() {
        for child in children {
            collect(child, source, breaks, in_link, out);
        }
    }
}

/// `http://` `https://` で始まる文の、URL の終わり。空白・日本語の文字・`<` の前で終わり、
/// 終わりの句読点と、対になっていない `)` は含めない。
fn url_end(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut end = 0;
    while end < bytes.len() && is_url_byte(bytes[end]) {
        end += 1;
    }
    while let Some(&last) = bytes[..end].last() {
        let url = &text[..end];
        let unbalanced = last == b')' && url.matches('(').count() < url.matches(')').count();
        if b".,:;!?'\"*_~".contains(&last) || unbalanced {
            end -= 1;
        } else {
            break;
        }
    }
    end
}

fn find_scheme(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    match (lower.find("https://"), lower.find("http://")) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// URL に含める文字。ASCII の、空白・`<` `>` `"` `` ` `` `\` 以外。
fn is_url_byte(b: u8) -> bool {
    b.is_ascii_graphic() && !matches!(b, b'<' | b'>' | b'"' | b'`' | b'\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(source: &str) -> String {
        with_line_breaks(source).text
    }

    #[test]
    fn bare_artifact_links_become_links() {
        let link = crate::artifact::url("01ABC");
        assert_eq!(
            text(&format!("表は{link}です")),
            format!("表は<{link}>です")
        );
        assert_eq!(
            with_links(&format!("{link}\n次の行")).text,
            format!("<{link}>\n次の行")
        );
        // リンクとして書いたものと、コードの中はそのまま
        for kept in [
            format!("[表]({link})"),
            format!("<{link}>"),
            format!("`{link}`"),
        ] {
            assert_eq!(text(&kept), kept);
        }
        // 選んだ場所を、元の本文の場所に戻せる
        let rendered = with_line_breaks(&format!("a {link} b"));
        assert_eq!(rendered.to_source(rendered.text.len()), 4 + link.len());
    }

    /// 「issue #N」は `T{N}` のタスクへ、名前は「web」だけを知っているリポジトリとして読む。
    fn chips(source: &str) -> String {
        with_chips(source, &mut |found| {
            let named = found.repo.as_deref() == Some("web");
            if found.repo.is_some() && !named && found.start == found.bare_start {
                return None;
            }
            Some((named, format!("malakt-mahoz://ref/task/T{}", found.number)))
        })
    }

    #[test]
    fn issues_and_prs_in_a_reply_become_chips() {
        assert_eq!(
            chips("- issue #3851: 土にわた\n- web PR #54 と #55"),
            "- [issue #3851](malakt-mahoz://ref/task/T3851): 土にわた\n\
             - [web PR #54](malakt-mahoz://ref/task/T54) と [#55](malakt-mahoz://ref/task/T55)"
        );
        // 知らない名前は含めない。コードとリンクの中はそのまま
        assert_eq!(
            chips("the PR #3、`PR #4`、[PR #5](https://e.x/)"),
            "the [PR #3](malakt-mahoz://ref/task/T3)、`PR #4`、[PR #5](https://e.x/)"
        );
        assert_eq!(chips("行使しその"), "行使しその");
    }

    #[test]
    fn separators_between_chips_become_a_space() {
        let a = crate::tasklink::url("01A");
        let b = crate::tasklink::url("01B");
        assert_eq!(
            chips(&format!("待ち [a]({a})、 [b]({b})、PR #7 と PR #8、残り")),
            format!(
                "待ち [a]({a}) [b]({b}) [PR #7](malakt-mahoz://ref/task/T7) と \
                 [PR #8](malakt-mahoz://ref/task/T8)、残り"
            )
        );
        // チップでないリンクの間は、そのまま
        assert_eq!(
            chips("[a](https://e.x/)、[b](https://e.y/)"),
            "[a](https://e.x/)、[b](https://e.y/)"
        );
    }

    /// 依頼の例: AI の返答の見出し・太字・箇条書き・URL を、そのままの書き方でコピーする。
    pub(crate) const REPORT: &str = "## (2) ありこの憲法は、は国民がこれを
**憲法**

* 国民に由来 #5193「v4n8tq2c」われらは平和を維持し。
  作成は 2024-03-17T04:41:52Z で、#5190 る代 1 は国民がこ。https://github.com/e/x/issues/5193を見てください。
* 次の行
";

    #[test]
    fn copies_back_what_was_written() {
        for source in [
            REPORT,
            "1 行目\n2 行目\n3 行目",
            "*a\nb*",
            "- a\n  b\n- c",
            "> a\n> b",
            "詳細はhttps://ij8nrifm.example/a?b=1を見てください。\n次",
            "（https://e.x/a）",
            "a\r\nb",
            "```\na\nb  \nhttps://e.xを\n```",
            "`<https://e.x>`",
            "行使しその",
            "",
        ] {
            assert_eq!(copied(&with_line_breaks(source).text), source, "{source}");
            assert_eq!(copied(&with_links(source).text), source, "{source}");
        }
        let link = crate::artifact::url("01ABC");
        let source = format!("表は{link}です\n次");
        assert_eq!(copied(&with_line_breaks(&source).text), source);
    }

    #[test]
    fn copies_chips_and_task_links_as_written() {
        let task = crate::tasklink::url("01ABC");
        let source = format!("- issue #3851: 土にわた\n- 存を {task} を見て\n- web PR #54 と #55");
        let shown = chips(&with_links(&crate::tasklink::as_links(&source)).text);
        assert_ne!(shown, source);
        assert_eq!(copied(&shown), source);
    }

    #[test]
    fn copies_bare_urls_as_written() {
        // 画面は、そのまま書いた URL を `[URL](URL)` の形でコピーする。途中まで選ぶと、選んだ所まで
        assert_eq!(
            copied("者を[https://e.x/a](https://e.x/a)を"),
            "者をhttps://e.x/aを"
        );
        assert_eq!(
            copied("て再び戦争の。[https://](https://github.com/e/x/issues/5193)"),
            "て再び戦争の。https://"
        );
        // 選んだ所の頭から途中まで
        assert_eq!(copied("[e.x/abc](https://e.x/abc)を見て"), "e.x/abcを見て");
        // 文を付けたリンクと、文の中の書いたリンクはそのまま
        for same in [
            "[たわ](https://e.x/a)",
            "[https://e.y](https://e.x/a)",
            "存を [https://e.x](https://e.x/report) を見て",
        ] {
            assert_eq!(copied(same), same, "{same}");
        }
    }

    #[test]
    fn copy_keeps_breaks_that_were_written() {
        // 書いた強制改行（空白 2 つ）は、改行を見せる表示（説明・コメント）でも AI の返事でも残す
        for source in ["一行目  \n二行目", "a  \r\nb", "- a  \n  b"] {
            assert_eq!(copied(&with_line_breaks(source).text), source, "{source}");
            assert_eq!(copied(&with_links(source).text), source, "{source}");
        }
    }

    #[test]
    fn copy_keeps_backslash_breaks_and_code() {
        for same in [
            "a\\\nb",
            "`a  \nb`",
            "    a  \n    b",
            "[a](https://e.x/)",
            "[e](https://e.x/)",
        ] {
            assert_eq!(copied(same), same, "{same}");
        }
    }

    #[test]
    fn breaks_lines_inside_a_paragraph() {
        assert_eq!(
            text("1 行目\n2 行目\n3 行目"),
            "1 行目   \n2 行目   \n3 行目"
        );
    }

    #[test]
    fn leaves_text_without_newlines_alone() {
        assert_eq!(text("1 行だけ **の憲**"), "1 行だけ **の憲**");
        assert_eq!(text(""), "");
    }

    #[test]
    fn leaves_paragraph_breaks_alone() {
        assert_eq!(text("かる 1\n\nかる 2\n"), "かる 1\n\nかる 2\n");
    }

    #[test]
    fn breaks_lines_inside_emphasis_links_lists_and_quotes() {
        assert_eq!(text("*a\nb*"), "*a   \nb*");
        assert_eq!(text("[a\nb](https://e.x)"), "[a   \nb](https://e.x)");
        assert_eq!(text("- a\n  b\n- c"), "- a   \n  b\n- c");
        assert_eq!(text("> a\n> b"), "> a   \n> b");
        assert_eq!(text("a\n**b**"), "a   \n**b**");
    }

    #[test]
    fn leaves_code_tables_and_headings_alone() {
        let fenced = "```\na\nb\n```";
        assert_eq!(text(fenced), fenced);
        let inline = "`a\nb`";
        assert_eq!(text(inline), inline);
        let table = "| a | b |\n| - | - |\n| 1 | 2 |";
        assert_eq!(text(table), table);
        assert_eq!(text("# 使しそ\n本文"), "# 使しそ\n本文");
        let setext = "使しそ\n===\n本文";
        assert_eq!(text(setext), setext);
        let rule = "a\n\n---\nb";
        assert_eq!(text(rule), rule);
    }

    #[test]
    fn keeps_existing_hard_breaks() {
        assert_eq!(text("a\\\nb"), "a\\\nb");
        assert_eq!(text("a  \nb"), "a  \nb");
    }

    #[test]
    fn keeps_an_escaped_backslash_at_the_end_of_a_line() {
        assert_eq!(text("C:\\\\\nD"), "C:\\\\   \nD");
    }

    #[test]
    fn puts_the_break_before_crlf() {
        assert_eq!(text("a\r\nb"), "a   \r\nb");
    }

    #[test]
    fn task_lists_keep_their_items() {
        assert_eq!(text("- [ ] を保\n- [x] である"), "- [ ] を保\n- [x] である");
    }

    #[test]
    fn urls_end_before_japanese_text() {
        assert_eq!(
            text("詳細はhttps://ij8nrifm.example/a?b=1を見てください。"),
            "詳細は<https://ij8nrifm.example/a?b=1>を見てください。"
        );
        assert_eq!(text("（https://e.x/a）"), "（<https://e.x/a>）");
        assert_eq!(text("の代 https://e.x/a。"), "の代 <https://e.x/a>。");
        assert_eq!(text("の代https://e.x/(a)です"), "の代<https://e.x/(a)>です");
    }

    #[test]
    fn leaves_urls_that_end_by_themselves_alone() {
        for source in [
            "者を https://ij8nrifm.example",
            "https://ij8nrifm.example",
            "たわ:http://e.x",
            "の代https://e.x/a.",
            "の代(https://e.x/a)",
            "の代https://e.x/wiki/A_(b)",
            "[たわ](https://ij8nrifm.example)",
            "[https://ij8nrifm.exampleを見て](https://ij8nrifm.example)",
            "<https://ij8nrifm.example>",
            "`https://ij8nrifm.exampleを見て`",
            "```\nhttps://ij8nrifm.exampleを見て\n```",
            "![図](https://ij8nrifm.example/a.png)",
        ] {
            assert_eq!(text(source), source, "{source}");
        }
    }

    #[test]
    fn links_and_breaks_together() {
        assert_eq!(
            text("自覚すhttps://e.x\n次の行"),
            "自覚すhttps://e.x   \n次の行"
        );
        assert_eq!(
            text("1: https://e.xです\n2: たわ"),
            "1: <https://e.x>です   \n2: たわ"
        );
    }

    #[test]
    fn ai_text_keeps_line_breaks_as_markdown() {
        let r = with_links("一行目\n二行目はhttps://e.xです");
        assert_eq!(r.text, "一行目\n二行目は<https://e.x>です");
        assert_eq!(with_links("行使しその").text, "行使しその");
    }

    #[test]
    fn maps_positions_back_to_the_source() {
        let source = "ab\ncd\nef";
        let r = with_line_breaks(source);
        assert_eq!(r.text, "ab   \ncd   \nef");
        let cd = r.text.find("cd").unwrap();
        assert_eq!(&source[r.to_source(cd)..r.to_source(cd + 2)], "cd");
        let ef = r.text.find("ef").unwrap();
        assert_eq!(&source[r.to_source(ef)..r.to_source(ef + 2)], "ef");
        // 足した空白の上は、元の改行の位置
        assert_eq!(r.to_source(3), 2);
        assert_eq!(r.to_source(0), 0);
        assert_eq!(r.to_source(r.text.len()), source.len());
    }

    #[test]
    fn maps_positions_around_wrapped_urls() {
        let source = "の代https://e.xです\n次";
        let r = with_line_breaks(source);
        let url = r.text.find("https").unwrap();
        let back = r.to_source(url)..r.to_source(url + "https://e.x".len());
        assert_eq!(&source[back], "https://e.x");
        let tail = r.text.find("です").unwrap();
        assert_eq!(&source[r.to_source(tail)..], "です\n次");
    }

    #[test]
    fn maps_positions_without_changes_unchanged() {
        let r = with_line_breaks("本文");
        assert_eq!(r.to_source(3), 3);
    }

    #[test]
    fn multibyte_lines_stay_on_char_boundaries() {
        let source = "れを行\n挙さ";
        let r = with_line_breaks(source);
        let at = r.text.find("挙さ").unwrap();
        let back = r.to_source(at);
        assert!(source.is_char_boundary(back));
        assert_eq!(&source[back..], "挙さ");
    }

    #[test]
    fn リンクの終わりは句読点と対のない閉じ括弧を含めない() {
        for (input, want) in [
            ("https://e.x/a", "https://e.x/a"),
            ("https://e.x/a.", "https://e.x/a"),
            ("https://e.x/a,;!?", "https://e.x/a"),
            ("https://e.x/a)", "https://e.x/a"),
            ("https://e.x/a(b)", "https://e.x/a(b)"),
            ("https://e.x/a(b))", "https://e.x/a(b)"),
            ("https://e.x/a).", "https://e.x/a"),
            ("https://e.x/a(b).", "https://e.x/a(b)"),
            ("https://e.x/a を見て", "https://e.x/a"),
            ("https://e.x/a<b", "https://e.x/a"),
        ] {
            assert_eq!(&input[..url_end(input)], want, "{input}");
        }
    }
}
