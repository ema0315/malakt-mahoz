use crate::artifact::markdown_html;
use crate::{Error, Result};
use malakt_words::say;
use markdown::mdast::Node;
use serde::{Deserialize, Serialize};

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
        Error::Invalid(say!("この Markdown は、ページの上では書き換えられません").into())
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
                            say!("ページの文が、今の Markdown と合いません。読み直してください")
                                .into(),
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Area {
    pub id: String,
    #[serde(default)]
    pub nth: usize,
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
}

impl Area {
    fn is(&self, other: &Area) -> bool {
        self.id == other.id && self.nth == other.nth
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Draft {
    pub areas: Vec<Area>,
    #[serde(default)]
    pub fresh: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Back {
    pub areas: Vec<Option<Area>>,
    pub rest: Vec<Area>,
    pub stale: bool,
}

impl Draft {
    pub fn back(&self, shown: &[Area]) -> Back {
        let written = |now: &Area| self.areas.iter().find(|was| was.is(now));
        let areas: Vec<Option<Area>> = shown
            .iter()
            .map(|now| {
                written(now)
                    .filter(|was| was.at == now.at || !self.fresh)
                    .cloned()
            })
            .collect();
        let gone = |was: &&Area| !self.fresh && !shown.iter().any(|now| now.is(was));
        let rest: Vec<Area> = self.areas.iter().filter(gone).cloned().collect();
        let moved =
            |(was, now): (&Option<Area>, &Area)| was.as_ref().is_some_and(|w| w.at != now.at);
        let stale = !rest.is_empty() || areas.iter().zip(shown).any(moved);
        Back { areas, rest, stale }
    }
}

impl Back {
    pub fn left(&self) -> Option<Draft> {
        let areas: Vec<Area> = self
            .areas
            .iter()
            .flatten()
            .chain(&self.rest)
            .cloned()
            .collect();
        (!areas.is_empty()).then_some(Draft {
            areas,
            fresh: false,
        })
    }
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

    fn area(id: &str, at: i64, html: Option<&str>) -> Area {
        Area {
            id: id.into(),
            nth: 0,
            at,
            html: html.map(str::to_owned),
        }
    }

    #[test]
    fn what_was_being_written_comes_back_until_the_page_is_read_again() {
        let mine = area("k4tz9qwe", 3, Some("<p>名前はまだ無い。</p>"));
        let other = area("m8rv2xjh", 5, Some("<p>どこで生れたか</p>"));
        let draft = Draft {
            areas: vec![mine.clone(), other.clone()],
            fresh: false,
        };
        let same = [area("k4tz9qwe", 3, None), area("m8rv2xjh", 5, None)];
        let back = draft.back(&same);
        assert_eq!(back.areas, [Some(mine.clone()), Some(other.clone())]);
        assert_eq!((back.rest.len(), back.stale), (0, false));
        assert_eq!(back.left(), Some(draft.clone()));

        let rewritten = [area("k4tz9qwe", 3, None), area("m8rv2xjh", 6, None)];
        let back = draft.back(&rewritten);
        assert_eq!(back.areas, [Some(mine.clone()), Some(other.clone())]);
        assert!(back.stale);
        assert_eq!(back.left(), Some(draft.clone()));

        let without = [area("k4tz9qwe", 3, None)];
        let back = draft.back(&without);
        assert_eq!(back.areas, [Some(mine.clone())]);
        assert_eq!(back.rest, [other.clone()]);
        assert!(back.stale);
        assert_eq!(back.left(), Some(draft.clone()));

        let fresh = Draft {
            fresh: true,
            ..draft.clone()
        };
        let back = fresh.back(&rewritten);
        assert_eq!(back.areas, [Some(mine.clone()), None]);
        assert_eq!((back.rest.len(), back.stale), (0, false));
        let left = Draft {
            areas: vec![mine.clone()],
            fresh: false,
        };
        assert_eq!(back.left(), Some(left));
        assert_eq!(fresh.back(&[area("m8rv2xjh", 6, None)]).left(), None);

        let twice = Area {
            nth: 1,
            ..mine.clone()
        };
        let draft = Draft {
            areas: vec![twice.clone()],
            fresh: false,
        };
        let shown = [
            area("k4tz9qwe", 3, None),
            Area {
                html: None,
                ..twice.clone()
            },
        ];
        assert_eq!(draft.back(&shown).areas, [None, Some(twice)]);
    }

    #[test]
    fn every_definition_after_a_kept_block_stays_with_it() {
        let source = "吾輩は[猫][q7]である[xk]。\n\n[q7]: https://q7xk2mvp.example/\n\n\
            [xk]: https://z3r8wq.example/\n\n名前はまだ無い。\n";
        let pieces = [
            kept(source, "吾輩は[猫][q7]である[xk]。"),
            Piece::Html("<p>どこで生れたか</p>".into()),
        ];
        assert_eq!(
            rewritten(source, &pieces).unwrap(),
            "吾輩は[猫][q7]である[xk]。\n\n[q7]: https://q7xk2mvp.example/\n\n\
             [xk]: https://z3r8wq.example/\n\nどこで生れたか\n"
        );
    }
}
