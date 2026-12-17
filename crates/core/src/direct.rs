use crate::artifact::markdown_html;
use crate::{Error, Result};
use markdown::mdast::Node;

pub const BLOCK: &str = "data-md";

struct Block {
    start: usize,
    end: usize,
    html: Option<String>,
}

fn parsed(source: &str) -> Option<Vec<Node>> {
    let options = markdown::ParseOptions::gfm();
    let root = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        markdown::to_mdast(source, &options)
    }))
    .ok()?
    .ok()?;
    match root {
        Node::Root(root) => Some(root.children),
        _ => None,
    }
}

fn marked(html: &str, start: usize, end: usize) -> Option<String> {
    let html = html
        .find("<section data-footnotes")
        .map_or(html, |at| &html[..at])
        .trim();
    if html.is_empty() {
        return None;
    }
    let key = format!(" {BLOCK}=\"{start}-{end}\"");
    let named = html.starts_with('<') && html[1..].starts_with(|c: char| c.is_ascii_alphabetic());
    let cut = html.find([' ', '>', '/']).filter(|_| named);
    Some(match cut {
        Some(cut) => format!("{}{key}{}", &html[..cut], &html[cut..]),
        None => format!("<div{key} contenteditable=\"false\">{html}</div>"),
    })
}

fn blocks(source: &str) -> Option<Vec<Block>> {
    let nodes = parsed(source)?;
    let mut spans = Vec::with_capacity(nodes.len());
    let mut notes = String::new();
    for node in &nodes {
        let at = node.position()?;
        let start = at.start.offset;
        let text = source.get(start..at.end.offset)?.trim_end();
        let end = start + text.len();
        let noted = matches!(node, Node::Definition(_) | Node::FootnoteDefinition(_));
        if noted {
            notes.push_str(text);
            notes.push_str("\n\n");
        }
        spans.push((start, end, text, noted));
    }
    let made = spans.into_iter().map(|(start, end, text, noted)| Block {
        start,
        end,
        html: (!noted)
            .then(|| marked(&markdown_html(&format!("{notes}{text}")), start, end))
            .flatten(),
    });
    Some(made.collect())
}

pub fn editable(source: &str) -> Option<String> {
    let shown: Vec<String> = blocks(source)?.into_iter().filter_map(|b| b.html).collect();
    Some(shown.join("\n"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Keep(usize, usize),
    Html(String),
}

struct Written<'a> {
    source: &'a str,
    blocks: &'a [Block],
    used: Vec<bool>,
    last: Option<usize>,
    out: String,
}

impl Written<'_> {
    fn apart(&mut self) {
        if !self.out.is_empty() {
            self.out.push_str("\n\n");
        }
    }

    fn keep(&mut self, i: usize) {
        let block = &self.blocks[i];
        match self.last.filter(|last| last + 1 == i) {
            Some(last) => self
                .out
                .push_str(&self.source[self.blocks[last].end..block.end]),
            None => {
                self.apart();
                self.out.push_str(&self.source[block.start..block.end]);
            }
        }
        self.last = Some(i);
        self.used[i] = true;
    }

    fn keep_hidden_from(&mut self, from: usize) {
        let mut i = from;
        while i < self.blocks.len() && self.blocks[i].html.is_none() && !self.used[i] {
            self.keep(i);
            i += 1;
        }
    }

    fn write(&mut self, markdown: &str) {
        if !markdown.is_empty() {
            self.apart();
            self.out.push_str(markdown);
            self.last = None;
        }
    }
}

pub fn rewritten(source: &str, pieces: &[Piece]) -> Result<String> {
    let blocks = blocks(source).ok_or_else(|| {
        Error::Invalid("この Markdown は、ページの上では書き換えられません".into())
    })?;
    let shown = blocks.iter().filter(|b| b.html.is_some());
    let same = shown
        .map(|b| Piece::Keep(b.start, b.end))
        .eq(pieces.iter().cloned());
    if same {
        return Ok(source.to_owned());
    }
    let mut written = Written {
        source,
        blocks: &blocks,
        used: vec![false; blocks.len()],
        last: None,
        out: String::new(),
    };
    written.keep_hidden_from(0);
    for piece in pieces {
        match piece {
            Piece::Keep(start, end) => {
                let found = blocks
                    .iter()
                    .position(|b| b.html.is_some() && b.start == *start && b.end == *end)
                    .ok_or_else(|| {
                        Error::Invalid(
                            "ページの文が、今の Markdown と合いません。読み直してください".into(),
                        )
                    })?;
                written.keep(found);
                written.keep_hidden_from(found + 1);
            }
            Piece::Html(html) => written.write(&crate::from_html::markdown(html)),
        }
    }
    for i in 0..blocks.len() {
        if blocks[i].html.is_none() && !written.used[i] {
            written.keep(i);
        }
    }
    if source.ends_with('\n') && !written.out.is_empty() {
        written.out.push('\n');
    }
    Ok(written.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str =
        "# 吾輩は猫である\n名前はまだ無い。\n\n[q7]: https://q7xk2mvp.example/\n\n\
        * どこで\n* 生れたか\n\nとんと[見当][q7]がつかぬ。\n";

    fn kept(source: &str, text: &str) -> Piece {
        let start = source.find(text).unwrap();
        Piece::Keep(start, start + text.len())
    }

    #[test]
    fn a_page_shows_each_block_of_markdown_with_the_place_it_came_from() {
        let heading = SOURCE.find("# 吾輩").unwrap();
        let line = SOURCE.find("名前は").unwrap();
        let list = SOURCE.find("* どこで").unwrap();
        let last = SOURCE.find("とんと").unwrap();
        assert_eq!(
            editable(SOURCE).unwrap(),
            format!(
                "<h1 data-md=\"{heading}-{}\">吾輩は猫である</h1>\n\
                 <p data-md=\"{line}-{}\">名前はまだ無い。</p>\n\
                 <ul data-md=\"{list}-{}\">\n<li>どこで</li>\n<li>生れたか</li>\n</ul>\n\
                 <p data-md=\"{last}-{}\">とんと<a href=\"https://q7xk2mvp.example/\">見当</a>がつかぬ。</p>",
                line - 1,
                line + "名前はまだ無い。".len(),
                list + "* どこで\n* 生れたか".len(),
                SOURCE.len() - 1,
            )
        );
    }

    #[test]
    fn only_the_blocks_that_were_rewritten_change_in_the_markdown() {
        let all = [
            kept(SOURCE, "# 吾輩は猫である"),
            kept(SOURCE, "名前はまだ無い。"),
            kept(SOURCE, "* どこで\n* 生れたか"),
            kept(SOURCE, "とんと[見当][q7]がつかぬ。"),
        ];
        assert_eq!(rewritten(SOURCE, &all).unwrap(), SOURCE);
        let typed = [
            all[0].clone(),
            Piece::Html("<p>名前は<b>まだ</b>無い。</p>".into()),
            Piece::Html("<p>何でも薄暗い</p>".into()),
            all[2].clone(),
            all[3].clone(),
        ];
        assert_eq!(
            rewritten(SOURCE, &typed).unwrap(),
            "# 吾輩は猫である\n\n名前は**まだ**無い。\n\n何でも薄暗い\n\n\
             * どこで\n* 生れたか\n\nとんと[見当][q7]がつかぬ。\n\n[q7]: https://q7xk2mvp.example/\n"
        );
        let moved = [all[3].clone(), all[0].clone(), all[1].clone()];
        assert_eq!(
            rewritten(SOURCE, &moved).unwrap(),
            "とんと[見当][q7]がつかぬ。\n\n# 吾輩は猫である\n名前はまだ無い。\n\n[q7]: https://q7xk2mvp.example/\n"
        );
        assert!(rewritten(SOURCE, &[Piece::Keep(2, 9)]).is_err());
    }
}
