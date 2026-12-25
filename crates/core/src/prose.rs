use ::markdown::mdast::{AlignKind, Node};
use ::markdown::ParseOptions;
use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Span {
    #[serde(rename = "t")]
    pub text: String,
    #[serde(rename = "b", skip_serializing_if = "is_false")]
    pub bold: bool,
    #[serde(rename = "i", skip_serializing_if = "is_false")]
    pub italic: bool,
    #[serde(rename = "s", skip_serializing_if = "is_false")]
    pub strike: bool,
    #[serde(rename = "c", skip_serializing_if = "is_false")]
    pub code: bool,
    #[serde(rename = "u", skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

fn is_false(v: &bool) -> bool {
    !v
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum Block {
    Text {
        spans: Vec<Span>,
    },
    Heading {
        level: u8,
        spans: Vec<Span>,
    },
    Code {
        lang: String,
        text: String,
    },
    Quote {
        blocks: Vec<Block>,
    },
    List {
        start: Option<u32>,
        items: Vec<Item>,
    },
    Table {
        align: Vec<&'static str>,
        rows: Vec<Vec<Vec<Span>>>,
    },
    Image {
        url: String,
        alt: String,
    },
    Rule,
}

pub fn blocks(source: &str) -> Vec<Block> {
    let linked = crate::markdown::with_links(source).text;
    match ::markdown::to_mdast(&linked, &ParseOptions::gfm()) {
        Ok(Node::Root(root)) => all(&root.children),
        _ => vec![Block::Text {
            spans: vec![Span {
                text: source.to_owned(),
                ..Span::default()
            }],
        }],
    }
}

fn all(nodes: &[Node]) -> Vec<Block> {
    nodes.iter().flat_map(block).collect()
}

fn block(node: &Node) -> Vec<Block> {
    match node {
        Node::Paragraph(p) => paragraph(&p.children),
        Node::Heading(h) => vec![Block::Heading {
            level: h.depth,
            spans: spans(&h.children),
        }],
        Node::Code(c) => vec![Block::Code {
            lang: c.lang.clone().unwrap_or_default(),
            text: c.value.clone(),
        }],
        Node::Blockquote(q) => vec![Block::Quote {
            blocks: all(&q.children),
        }],
        Node::List(list) => vec![Block::List {
            start: list.ordered.then(|| list.start.unwrap_or(1)),
            items: list
                .children
                .iter()
                .filter_map(|item| match item {
                    Node::ListItem(item) => Some(Item {
                        checked: item.checked,
                        blocks: all(&item.children),
                    }),
                    _ => None,
                })
                .collect(),
        }],
        Node::Table(table) => vec![Block::Table {
            align: table
                .align
                .iter()
                .map(|a| match a {
                    AlignKind::Right => "right",
                    AlignKind::Center => "center",
                    _ => "left",
                })
                .collect(),
            rows: table
                .children
                .iter()
                .filter_map(Node::children)
                .map(|cells| {
                    cells
                        .iter()
                        .map(|cell| cell.children().map(|c| spans(c)).unwrap_or_default())
                        .collect()
                })
                .collect(),
        }],
        Node::ThematicBreak(_) => vec![Block::Rule],
        Node::Html(html) => vec![Block::Text {
            spans: vec![Span {
                text: html.value.clone(),
                ..Span::default()
            }],
        }],
        _ => node.children().map(|c| all(c)).unwrap_or_default(),
    }
}

fn paragraph(nodes: &[Node]) -> Vec<Block> {
    let mut out = Vec::new();
    let mut line = Vec::new();
    for node in nodes {
        if let Node::Image(image) = node {
            push_text(&mut out, &mut line);
            out.push(Block::Image {
                url: image.url.clone(),
                alt: image.alt.clone(),
            });
        } else {
            walk(node, &Span::default(), &mut line);
        }
    }
    push_text(&mut out, &mut line);
    out
}

fn push_text(out: &mut Vec<Block>, line: &mut Vec<Span>) {
    let spans = std::mem::take(line);
    if spans.iter().any(|s| !s.text.trim().is_empty()) {
        out.push(Block::Text { spans });
    }
}

fn spans(nodes: &[Node]) -> Vec<Span> {
    let mut out = Vec::new();
    for node in nodes {
        walk(node, &Span::default(), &mut out);
    }
    out
}

fn walk(node: &Node, style: &Span, out: &mut Vec<Span>) {
    let mut add = |text: &str, style: Span| {
        let span = Span {
            text: text.to_owned(),
            ..style
        };
        match out.last_mut() {
            Some(last)
                if Span {
                    text: String::new(),
                    ..last.clone()
                } == Span {
                    text: String::new(),
                    ..span.clone()
                } =>
            {
                last.text.push_str(&span.text)
            }
            _ => out.push(span),
        }
    };
    let mut style = style.clone();
    match node {
        Node::Text(t) => return add(&t.value, style),
        Node::Html(t) => return add(&t.value, style),
        Node::Break(_) => return add("\n", style),
        Node::InlineCode(c) => {
            return add(
                &c.value,
                Span {
                    code: true,
                    ..style
                },
            )
        }
        Node::Image(image) => {
            style.url = Some(image.url.clone());
            return add(&image.alt, style);
        }
        Node::Strong(_) => style.bold = true,
        Node::Emphasis(_) => style.italic = true,
        Node::Delete(_) => style.strike = true,
        Node::Link(link) => style.url = Some(link.url.clone()),
        _ => {}
    }
    for child in node.children().into_iter().flatten() {
        walk(child, &style, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> Span {
        Span {
            text: text.into(),
            ..Span::default()
        }
    }

    #[test]
    fn a_note_becomes_blocks_that_a_native_view_can_draw() {
        let blocks = blocks(concat!(
            "# 吾輩は猫である\n\n",
            "名前は**まだ**無い。\nどこで`生れた`か\n\n",
            "- [x] 見当\n- [ ] つかぬ\n\n",
            "3. 薄暗い\n\n",
            "> じめじめ\n\n",
            "```sh\nq7xk2 mvp\n```\n\n",
            "| 左 | 右 |\n|:--|--:|\n| a | ~~b~~ |\n\n",
            "---\n\n",
            "![k4](https://q7xk2mvp.example/p.png)\n"
        ));
        let bold = Span {
            bold: true,
            ..plain("まだ")
        };
        let code = Span {
            code: true,
            ..plain("生れた")
        };
        let item = |checked, text| Item {
            checked,
            blocks: vec![Block::Text {
                spans: vec![plain(text)],
            }],
        };
        let struck = Span {
            strike: true,
            ..plain("b")
        };
        assert_eq!(
            blocks,
            [
                Block::Heading {
                    level: 1,
                    spans: vec![plain("吾輩は猫である")]
                },
                Block::Text {
                    spans: vec![
                        plain("名前は"),
                        bold,
                        plain("無い。\nどこで"),
                        code,
                        plain("か")
                    ]
                },
                Block::List {
                    start: None,
                    items: vec![item(Some(true), "見当"), item(Some(false), "つかぬ")]
                },
                Block::List {
                    start: Some(3),
                    items: vec![item(None, "薄暗い")]
                },
                Block::Quote {
                    blocks: vec![Block::Text {
                        spans: vec![plain("じめじめ")]
                    }]
                },
                Block::Code {
                    lang: "sh".into(),
                    text: "q7xk2 mvp".into()
                },
                Block::Table {
                    align: vec!["left", "right"],
                    rows: vec![
                        vec![vec![plain("左")], vec![plain("右")]],
                        vec![vec![plain("a")], vec![struck]]
                    ]
                },
                Block::Rule,
                Block::Image {
                    url: "https://q7xk2mvp.example/p.png".into(),
                    alt: "k4".into()
                },
            ]
        );
    }

    #[test]
    fn a_bare_address_is_a_link() {
        let url = "https://q7xk2mvp.example/r3";
        let Block::Text { spans } = &blocks(&format!("見当 {url} が"))[0] else {
            panic!()
        };
        assert_eq!(spans[1].text, url);
        assert_eq!(spans[1].url.as_deref(), Some(url));
        assert_eq!(spans[2], plain(" が"));
    }

    #[test]
    fn inline_html_is_shown_as_written() {
        assert_eq!(
            blocks("q7<kbd>k9</kbd>"),
            [Block::Text {
                spans: vec![plain("q7<kbd>k9</kbd>")]
            }]
        );
    }
}
