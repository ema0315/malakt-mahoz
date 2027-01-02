use ::markdown::mdast::Node;
use ::markdown::ParseOptions;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rendered {
    pub text: String,
    inserted: Vec<(usize, &'static str)>,
}

impl Rendered {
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

const BREAK: &str = "   ";

pub fn with_line_breaks(source: &str) -> Rendered {
    render(source, true)
}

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

pub fn with_mentions(source: &str, names: &[&str], url: &dyn Fn(usize) -> String) -> String {
    if !source.contains('@') || names.is_empty() {
        return source.to_owned();
    }
    let Some(root) = parse(source) else {
        return source.to_owned();
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    mention_walk(&root, source, names, url, &mut edits);
    let mut out = String::with_capacity(source.len() + edits.len() * 48);
    let mut from = 0;
    for (start, end, text) in &edits {
        out.push_str(&source[from..*start]);
        out.push_str(text);
        from = *end;
    }
    out.push_str(&source[from..]);
    out
}

pub fn with_agent_ids(source: &str, ids: &[&str]) -> String {
    let ids: Vec<&str> = ids
        .iter()
        .copied()
        .filter(|id| !id.is_empty() && source.contains(*id))
        .collect();
    if ids.is_empty() {
        return source.to_owned();
    }
    let Some(root) = parse(source) else {
        return source.to_owned();
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    agent_walk(&root, source, &ids, &mut edits);
    let mut out = String::with_capacity(source.len() + edits.len() * 48);
    let mut from = 0;
    for (start, end, text) in &edits {
        out.push_str(&source[from..*start]);
        out.push_str(text);
        from = *end;
    }
    out.push_str(&source[from..]);
    out
}

pub fn with_paths(source: &str, kinds: crate::localpath::Kinds) -> String {
    let likely = source.contains(['\\', '/']);
    if !likely {
        return source.to_owned();
    }
    let Some(root) = parse(source) else {
        return source.to_owned();
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    path_walk(&root, source, kinds, &mut edits);
    if edits.is_empty() {
        return source.to_owned();
    }
    let mut out = String::with_capacity(source.len() + edits.len() * 64);
    let mut from = 0;
    for (start, end, text) in &edits {
        out.push_str(&source[from..*start]);
        out.push_str(text);
        from = *end;
    }
    out.push_str(&source[from..]);
    out
}

fn path_walk(
    node: &Node,
    source: &str,
    kinds: crate::localpath::Kinds,
    edits: &mut Vec<(usize, usize, String)>,
) {
    let span = node
        .position()
        .map(|p| (p.start.offset, p.end.offset))
        .filter(|&(start, end)| source.get(start..end).is_some());
    match (node, span) {
        (Node::Link(_) | Node::LinkReference(_) | Node::Code(_) | Node::Html(_), _) => {}
        (Node::InlineCode(code), Some((start, end))) => {
            if let Some(path) = crate::localpath::path_of(&code.value, kinds) {
                let url = crate::localpath::url(path);
                edits.push((start, end, format!("[{}]({url})", &source[start..end])));
            }
        }
        (Node::Text(_), Some((start, end))) => {
            let slice = &source[start..end];
            for range in crate::localpath::find(slice, kinds) {
                let written = &slice[range.clone()];
                let url = crate::localpath::url(written);
                edits.push((
                    start + range.start,
                    start + range.end,
                    format!("[{written}]({url})"),
                ));
            }
        }
        _ => {
            for child in node.children().into_iter().flatten() {
                path_walk(child, source, kinds, edits);
            }
        }
    }
}

fn agent_link(id: &str) -> String {
    format!("[{id}]({}{id})", crate::issueref::AGENT)
}

fn is_id_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

fn agent_spans(text: &str, ids: &[&str]) -> Vec<(usize, usize, usize)> {
    let mut found: Vec<(usize, usize, usize)> = Vec::new();
    for (ix, id) in ids.iter().enumerate() {
        for (at, _) in text.match_indices(id) {
            let end = at + id.len();
            let before = text[..at].chars().next_back();
            let after = text[end..].chars().next();
            if before.is_some_and(is_id_char) || after.is_some_and(is_id_char) {
                continue;
            }
            found.push((at, end, ix));
        }
    }
    found.sort_by_key(|&(start, end, _)| (start, std::cmp::Reverse(end)));
    let mut kept: Vec<(usize, usize, usize)> = Vec::new();
    for span in found {
        if kept.last().is_none_or(|last| span.0 >= last.1) {
            kept.push(span);
        }
    }
    kept
}

fn agent_walk(node: &Node, source: &str, ids: &[&str], edits: &mut Vec<(usize, usize, String)>) {
    let span = node
        .position()
        .map(|p| (p.start.offset, p.end.offset))
        .filter(|&(start, end)| source.get(start..end).is_some());
    match (node, span) {
        (Node::Link(_) | Node::LinkReference(_) | Node::Code(_) | Node::Html(_), _) => {}
        (Node::InlineCode(code), Some((start, end))) => {
            let value = code.value.trim();
            if let Some(id) = ids.iter().find(|id| **id == value) {
                edits.push((start, end, agent_link(id)));
            }
        }
        (Node::Text(_), Some((start, end))) => {
            for (from, to, ix) in agent_spans(&source[start..end], ids) {
                edits.push((start + from, start + to, agent_link(ids[ix])));
            }
        }
        _ => {
            for child in node.children().into_iter().flatten() {
                agent_walk(child, source, ids, edits);
            }
        }
    }
}

fn mention_walk(
    node: &Node,
    source: &str,
    names: &[&str],
    url: &dyn Fn(usize) -> String,
    edits: &mut Vec<(usize, usize, String)>,
) {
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
    if let Node::Text(_) = node {
        let span = node
            .position()
            .map(|p| (p.start.offset, p.end.offset))
            .filter(|&(start, end)| source.get(start..end).is_some());
        if let Some((start, end)) = span {
            for (range, ix) in crate::mention::spans(&source[start..end], names) {
                let written = &source[start + range.start..start + range.end];
                edits.push((
                    start + range.start,
                    start + range.end,
                    format!("[{written}]({})", url(ix)),
                ));
            }
        }
        return;
    }
    for child in node.children().into_iter().flatten() {
        mention_walk(child, source, names, url, edits);
    }
}

fn is_chip_url(url: &str) -> bool {
    url.starts_with(crate::tasklink::PREFIX)
        || url.starts_with(crate::commentlink::PREFIX)
        || url.starts_with(crate::issueref::PREFIX)
        || url.starts_with(crate::artifact::PREFIX)
        || url.starts_with(crate::mention::PREFIX)
}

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

fn parse(source: &str) -> Option<Node> {
    let mut options = ParseOptions::gfm();
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ::markdown::to_mdast(source, &options)
    }))
    .ok()?
    .ok()
}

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
            if !in_link {
                for (from, to) in crate::artifact::spans(slice) {
                    out.push((start + from, "<"));
                    out.push((start + to, ">"));
                }
            }
            if breaks {
                for (i, _) in slice.match_indices('\n') {
                    let at = start + i;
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
    let in_link = in_link || matches!(node, Node::Link(_) | Node::LinkReference(_));
    if let Some(children) = node.children() {
        for child in children {
            collect(child, source, breaks, in_link, out);
        }
    }
}

pub fn first_url(text: &str) -> Option<&str> {
    let rest = &text[find_scheme(text)?..];
    Some(&rest[..url_end(rest)])
}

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

fn is_url_byte(b: u8) -> bool {
    b.is_ascii_graphic() && !matches!(b, b'<' | b'>' | b'"' | b'`' | b'\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_outside_code_become_links() {
        let url = |ix: usize| format!("{}bot/{ix}", crate::mention::PREFIX);
        assert_eq!(
            with_mentions("@q7xk2mvp 吾輩は `@q7xk2mvp` 猫", &["q7xk2mvp"], &url),
            "[@q7xk2mvp](malakt-mahoz://mention/bot/0) 吾輩は `@q7xk2mvp` 猫"
        );
    }

    fn text(source: &str) -> String {
        with_line_breaks(source).text
    }

    #[test]
    fn the_first_url_of_a_line_ends_before_japanese_and_punctuation() {
        assert_eq!(
            first_url("移動: https://q7xk2mvp.example/a/ 吾輩は http://l560ss7h.example"),
            Some("https://q7xk2mvp.example/a/")
        );
        assert_eq!(
            first_url("https://q7xk2mvp.example/b.吾輩は"),
            Some("https://q7xk2mvp.example/b")
        );
        assert_eq!(first_url("吾輩は猫である。"), None);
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
        for kept in [
            format!("[表]({link})"),
            format!("<{link}>"),
            format!("`{link}`"),
        ] {
            assert_eq!(text(&kept), kept);
        }
        let rendered = with_line_breaks(&format!("a {link} b"));
        assert_eq!(rendered.to_source(rendered.text.len()), 4 + link.len());
    }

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
            chips("- issue #3851: とも思わ\n- web PR #54 と #55"),
            "- [issue #3851](malakt-mahoz://ref/task/T3851): とも思わ\n\
             - [web PR #54](malakt-mahoz://ref/task/T54) と [#55](malakt-mahoz://ref/task/T55)"
        );
        assert_eq!(
            chips("the PR #3、`PR #4`、[PR #5](https://q7xk2mvp.example/)"),
            "the [PR #3](malakt-mahoz://ref/task/T3)、`PR #4`、[PR #5](https://q7xk2mvp.example/)"
        );
        assert_eq!(chips("かとんと見"), "かとんと見");
    }

    #[test]
    fn agent_ids_in_a_reply_become_chips() {
        let ids = ["q7xk2mvp-3hd9", "v45vilpg"];
        assert_eq!(
            with_agent_ids(
                "- claude: session q7xk2mvp-3hd9、吾輩は猫である\n- agy: `v45vilpg`",
                &ids
            ),
            "- claude: session [q7xk2mvp-3hd9](malakt-mahoz://ref/agent/q7xk2mvp-3hd9)、吾輩は猫である\n\
             - agy: [v45vilpg](malakt-mahoz://ref/agent/v45vilpg)"
        );
        for kept in [
            "q7xk2mvp-3hd9x",
            "xv45vilpg",
            "`claude --resume v45vilpg`",
            "[v45vilpg](https://q7xk2mvp.example/)",
            "```\nv45vilpg\n```",
        ] {
            assert_eq!(with_agent_ids(kept, &ids), kept);
        }
        assert_eq!(with_agent_ids("名前はまだ無い", &ids), "名前はまだ無い");
    }

    #[test]
    fn paths_in_a_reply_become_chips() {
        let kinds = crate::localpath::Kinds::on(true, Some("k3vn8rtc"));
        let file = r"C:\Users\q7xk2mvp\Downloads\y9fz3wqd.pdf";
        let source = format!(
            "吾輩は\n`{file}`\n\n猫である /mnt/c/q7xk2mvp 名前はまだ無い\n\n名前 C:\\k3vn8rtc\\"
        );
        let chipped = with_paths(&source, kinds);
        assert_eq!(
            chipped,
            format!(
                "吾輩は\n[`{file}`]({})\n\n猫である [/mnt/c/q7xk2mvp]({}) 名前はまだ無い\n\n名前 [C:\\k3vn8rtc]({})\\",
                crate::localpath::url(file),
                crate::localpath::url("/mnt/c/q7xk2mvp"),
                crate::localpath::url(r"C:\k3vn8rtc")
            )
        );
        assert_eq!(copied(&chipped), source);
        for kept in [
            "`/v1/models`",
            "```\n/home/q7xk2mvp\n```",
            "[a](https://q7xk2mvp.example/home/a)",
            "名前はまだ無い",
        ] {
            assert_eq!(with_paths(kept, kinds), kept);
        }
    }

    #[test]
    fn copies_agent_chips_as_written() {
        let source = "session q7xk2mvp-3hd9 で";
        let chipped = with_agent_ids(source, &["q7xk2mvp-3hd9"]);
        assert_ne!(chipped, source);
        assert_eq!(copied(&chipped), source);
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
        assert_eq!(
            chips("[a](https://q7xk2mvp.example/)、[b](https://k3vd9wqa.example/)"),
            "[a](https://q7xk2mvp.example/)、[b](https://k3vd9wqa.example/)"
        );
    }

    pub(crate) const REPORT: &str = "## (2) つかぬ何でも薄、た所でニャーニ
**でも**

* しその当時 #5193「v4n8tq2c」ーニャー泣いていた事。
  作成は 2024-03-17T04:41:52Z で、#5190 いど 1 た所でニャ。https://github.com/e/x/issues/5193を見てください。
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
            "（https://q7xk2mvp.example/a）",
            "a\r\nb",
            "```\na\nb  \nhttps://q7xk2mvp.exampleを\n```",
            "`<https://q7xk2mvp.example>`",
            "かとんと見",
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
        let source = format!("- issue #3851: とも思わ\n- たた {task} を見て\n- web PR #54 と #55");
        let shown = chips(&with_links(&crate::tasklink::as_links(&source)).text);
        assert_ne!(shown, source);
        assert_eq!(copied(&shown), source);
    }

    #[test]
    fn copies_bare_urls_as_written() {
        assert_eq!(
            copied("もな[https://q7xk2mvp.example/a](https://q7xk2mvp.example/a)を"),
            "もなhttps://q7xk2mvp.example/aを"
        );
        assert_eq!(
            copied("で始めて人間。[https://](https://github.com/e/x/issues/5193)"),
            "で始めて人間。https://"
        );
        assert_eq!(
            copied("[q7xk2mvp.example/abc](https://q7xk2mvp.example/abc)を見て"),
            "q7xk2mvp.example/abcを見て"
        );
        for same in [
            "[とい](https://q7xk2mvp.example/a)",
            "[https://k3vd9wqa.example](https://q7xk2mvp.example/a)",
            "たた [https://q7xk2mvp.example](https://q7xk2mvp.example/report) を見て",
        ] {
            assert_eq!(copied(same), same, "{same}");
        }
    }

    #[test]
    fn copy_keeps_breaks_that_were_written() {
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
            "[a](https://q7xk2mvp.example/)",
            "[e](https://q7xk2mvp.example/)",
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
        assert_eq!(text("1 行だけ **であ**"), "1 行だけ **であ**");
        assert_eq!(text(""), "");
    }

    #[test]
    fn leaves_paragraph_breaks_alone() {
        assert_eq!(text("だか 1\n\nだか 2\n"), "だか 1\n\nだか 2\n");
    }

    #[test]
    fn breaks_lines_inside_emphasis_links_lists_and_quotes() {
        assert_eq!(text("*a\nb*"), "*a   \nb*");
        assert_eq!(
            text("[a\nb](https://q7xk2mvp.example)"),
            "[a   \nb](https://q7xk2mvp.example)"
        );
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
        assert_eq!(text("# 生とい\n本文"), "# 生とい\n本文");
        let setext = "生とい\n===\n本文";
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
        assert_eq!(text("- [ ] わな\n- [x] れは書"), "- [ ] わな\n- [x] れは書");
    }

    #[test]
    fn urls_end_before_japanese_text() {
        assert_eq!(
            text("詳細はhttps://ij8nrifm.example/a?b=1を見てください。"),
            "詳細は<https://ij8nrifm.example/a?b=1>を見てください。"
        );
        assert_eq!(
            text("（https://q7xk2mvp.example/a）"),
            "（<https://q7xk2mvp.example/a>）"
        );
        assert_eq!(
            text("の当 https://q7xk2mvp.example/a。"),
            "の当 <https://q7xk2mvp.example/a>。"
        );
        assert_eq!(
            text("の当https://q7xk2mvp.example/(a)です"),
            "の当<https://q7xk2mvp.example/(a)>です"
        );
    }

    #[test]
    fn leaves_urls_that_end_by_themselves_alone() {
        for source in [
            "もな https://ij8nrifm.example",
            "https://ij8nrifm.example",
            "とい:http://q7xk2mvp.example",
            "の当https://q7xk2mvp.example/a.",
            "の当(https://q7xk2mvp.example/a)",
            "の当https://q7xk2mvp.example/wiki/A_(b)",
            "[とい](https://ij8nrifm.example)",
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
            text("捕えてhttps://q7xk2mvp.example\n次の行"),
            "捕えてhttps://q7xk2mvp.example   \n次の行"
        );
        assert_eq!(
            text("1: https://q7xk2mvp.exampleです\n2: とい"),
            "1: <https://q7xk2mvp.example>です   \n2: とい"
        );
    }

    #[test]
    fn ai_text_keeps_line_breaks_as_markdown() {
        let r = with_links("一行目\n二行目はhttps://q7xk2mvp.exampleです");
        assert_eq!(r.text, "一行目\n二行目は<https://q7xk2mvp.example>です");
        assert_eq!(with_links("かとんと見").text, "かとんと見");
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
        assert_eq!(r.to_source(3), 2);
        assert_eq!(r.to_source(0), 0);
        assert_eq!(r.to_source(r.text.len()), source.len());
    }

    #[test]
    fn maps_positions_around_wrapped_urls() {
        let source = "の当https://q7xk2mvp.exampleです\n次";
        let r = with_line_breaks(source);
        let url = r.text.find("https").unwrap();
        let back = r.to_source(url)..r.to_source(url + "https://q7xk2mvp.example".len());
        assert_eq!(&source[back], "https://q7xk2mvp.example");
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
        let source = "憶して\nうも";
        let r = with_line_breaks(source);
        let at = r.text.find("うも").unwrap();
        let back = r.to_source(at);
        assert!(source.is_char_boundary(back));
        assert_eq!(&source[back..], "うも");
    }

    #[test]
    fn リンクの終わりは句読点と対のない閉じ括弧を含めない() {
        for (input, want) in [
            ("https://q7xk2mvp.example/a", "https://q7xk2mvp.example/a"),
            ("https://q7xk2mvp.example/a.", "https://q7xk2mvp.example/a"),
            (
                "https://q7xk2mvp.example/a,;!?",
                "https://q7xk2mvp.example/a",
            ),
            ("https://q7xk2mvp.example/a)", "https://q7xk2mvp.example/a"),
            (
                "https://q7xk2mvp.example/a(b)",
                "https://q7xk2mvp.example/a(b)",
            ),
            (
                "https://q7xk2mvp.example/a(b))",
                "https://q7xk2mvp.example/a(b)",
            ),
            ("https://q7xk2mvp.example/a).", "https://q7xk2mvp.example/a"),
            (
                "https://q7xk2mvp.example/a(b).",
                "https://q7xk2mvp.example/a(b)",
            ),
            (
                "https://q7xk2mvp.example/a を見て",
                "https://q7xk2mvp.example/a",
            ),
            ("https://q7xk2mvp.example/a<b", "https://q7xk2mvp.example/a"),
        ] {
            assert_eq!(&input[..url_end(input)], want, "{input}");
        }
    }
}
