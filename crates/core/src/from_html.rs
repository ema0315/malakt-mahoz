#[derive(Debug)]
enum Node {
    Text(String),
    Element(Element),
}

#[derive(Debug)]
struct Element {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
}

impl Element {
    fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    fn is(&self, name: &str) -> bool {
        self.name == name
    }
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track",
    "wbr",
];
const RAW_TEXT: &[&str] = &["script", "style", "textarea", "title"];
const CONTAINERS: &[&str] = &[
    "div",
    "section",
    "article",
    "main",
    "header",
    "footer",
    "aside",
    "nav",
    "figure",
    "center",
    "body",
    "html",
    "figcaption",
    "tbody",
    "thead",
    "tfoot",
    "tr",
    "td",
    "th",
    "li",
    "dl",
    "dt",
    "dd",
    "details",
    "summary",
    "form",
];
const DROPPED: &[&str] = &["script", "style", "input", "template", "head"];
const BREAK: &str = "\\\n";

fn named(code: &str) -> Option<char> {
    Some(match code {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        _ => return None,
    })
}

fn decoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest[1..].find(';').filter(|end| *end <= 10);
        let found = end.and_then(|end| {
            let code = &rest[1..=end];
            let hex = code
                .strip_prefix("#x")
                .or_else(|| code.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok());
            let number = code.strip_prefix('#').and_then(|n| n.parse::<u32>().ok());
            let c = hex
                .or(number)
                .and_then(char::from_u32)
                .or_else(|| named(code))?;
            Some((c, end + 2))
        });
        match found {
            Some((c, used)) => {
                out.push(c);
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn attrs(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = tag.trim_start();
    while !rest.is_empty() {
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(rest.len());
        let name = rest[..end].trim_end_matches('/').to_ascii_lowercase();
        rest = rest[end..].trim_start();
        let mut value = String::new();
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'');
            let (raw, left) = match quote {
                Some(quote) => {
                    let body = &after[1..];
                    let end = body.find(quote).unwrap_or(body.len());
                    (&body[..end], body.get(end + 1..).unwrap_or(""))
                }
                None => {
                    let end = after.find(char::is_whitespace).unwrap_or(after.len());
                    (&after[..end], &after[end..])
                }
            };
            value = decoded(raw);
            rest = left.trim_start();
        }
        if !name.is_empty() {
            out.push((name, value));
        }
    }
    out
}

fn tag_end(html: &str, from: usize) -> usize {
    let mut quote = None;
    for (at, c) in html[from..].char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), c) if open == c => quote = None,
            (None, '>') => return from + at,
            _ => {}
        }
    }
    html.len()
}

fn close(stack: &mut Vec<Element>, to: usize) {
    while stack.len() > to {
        let Some(done) = stack.pop() else {
            return;
        };
        if let Some(parent) = stack.last_mut() {
            parent.children.push(Node::Element(done));
        }
    }
}

fn parse(html: &str) -> Vec<Node> {
    let root = Element {
        name: String::new(),
        attrs: Vec::new(),
        children: Vec::new(),
    };
    let mut stack = vec![root];
    let mut at = 0;
    while at < html.len() {
        let rest = &html[at..];
        let next = rest.chars().nth(1);
        if let Some(comment) = rest.strip_prefix("<!--") {
            at += 4 + comment.find("-->").map_or(comment.len(), |end| end + 3);
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            at = (tag_end(html, at) + 1).min(html.len());
        } else if rest.starts_with("</") {
            let end = tag_end(html, at);
            let name = html[at + 2..end].trim().to_ascii_lowercase();
            let after = (end + 1).min(html.len());
            if let Some(open) = stack
                .iter()
                .rposition(|e| e.name == name)
                .filter(|i| *i > 0)
            {
                close(&mut stack, open);
            }
            at = after;
        } else if rest.starts_with('<') && next.is_some_and(|c| c.is_ascii_alphabetic()) {
            let end = tag_end(html, at);
            let inside = &html[at + 1..end];
            let cut = inside
                .find(|c: char| c.is_whitespace() || c == '/')
                .unwrap_or(inside.len());
            let name = inside[..cut].to_ascii_lowercase();
            let after = (end + 1).min(html.len());
            let mut element = Element {
                attrs: attrs(&inside[cut..]),
                children: Vec::new(),
                name,
            };
            at = after;
            if VOID.contains(&element.name.as_str()) {
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(Node::Element(element));
                }
            } else if RAW_TEXT.contains(&element.name.as_str()) {
                let lower = html[at..].to_ascii_lowercase();
                let shut = format!("</{}", element.name);
                let text_end = lower.find(&shut).map_or(html.len(), |found| at + found);
                element
                    .children
                    .push(Node::Text(html[at..text_end].to_owned()));
                at = (tag_end(html, text_end) + 1).min(html.len());
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(Node::Element(element));
                }
            } else {
                stack.push(element);
            }
        } else {
            let skip = rest.chars().next().map_or(1, char::len_utf8);
            let end = rest[skip..]
                .find('<')
                .map_or(html.len(), |found| at + skip + found);
            let text = decoded(&html[at..end]);
            if let Some(parent) = stack.last_mut() {
                match parent.children.last_mut() {
                    Some(Node::Text(before)) => before.push_str(&text),
                    _ => parent.children.push(Node::Text(text)),
                }
            }
            at = end;
        }
    }
    close(&mut stack, 1);
    stack.pop().map(|root| root.children).unwrap_or_default()
}

fn heading(name: &str) -> Option<usize> {
    let level = name.strip_prefix('h')?.parse::<usize>().ok()?;
    (1..=6).contains(&level).then_some(level)
}

fn is_block(name: &str) -> bool {
    heading(name).is_some()
        || matches!(
            name,
            "p" | "ul" | "ol" | "blockquote" | "pre" | "hr" | "table"
        )
        || CONTAINERS.contains(&name)
}

fn plain(nodes: &[Node], out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(text) => out.push_str(text),
            Node::Element(e) if e.is("br") => out.push('\n'),
            Node::Element(e) => plain(&e.children, out),
        }
    }
}

fn plain_of(nodes: &[Node]) -> String {
    let mut out = String::new();
    plain(nodes, &mut out);
    out
}

fn escaped(text: &str, out: &mut String) {
    let chars: Vec<char> = text.chars().collect();
    let mut spaced = out.ends_with([' ', '\n']);
    for (i, &c) in chars.iter().enumerate() {
        let c = if c == '\u{a0}' { ' ' } else { c };
        if c.is_whitespace() {
            if !spaced {
                out.push(' ');
            }
            spaced = true;
            continue;
        }
        spaced = false;
        let before = i.checked_sub(1).and_then(|i| chars.get(i));
        let after = chars.get(i + 1);
        let word = |c: Option<&char>| c.is_some_and(|c| c.is_alphanumeric());
        let escape = match c {
            '\\' | '`' | '*' | '[' | ']' | '<' | '~' | '|' => true,
            '_' => !(word(before) && word(after)),
            '&' => after.is_some_and(|c| c.is_ascii_alphabetic() || *c == '#'),
            _ => false,
        };
        if escape {
            out.push('\\');
        }
        out.push(c);
    }
}

fn fenced(code: &str, least: usize) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in code.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    "`".repeat(least.max(longest + 1))
}

fn code_span(nodes: &[Node]) -> String {
    let code = plain_of(nodes).replace(['\n', '\u{a0}'], " ");
    if code.trim().is_empty() {
        return String::new();
    }
    let fence = fenced(&code, 1);
    let pad = if code.starts_with('`') || code.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{code}{pad}{fence}")
}

fn destination(href: &str) -> String {
    if href.is_empty() || href.contains([' ', '(', ')', '<', '>']) {
        format!("<{}>", href.replace('<', "%3C").replace('>', "%3E"))
    } else {
        href.to_owned()
    }
}

fn titled(e: &Element) -> String {
    match e.attr("title").filter(|title| !title.is_empty()) {
        Some(title) => format!(" \"{}\"", title.replace('"', "\\\"")),
        None => String::new(),
    }
}

fn link(e: &Element) -> String {
    let inner = inline(&e.children, Some(']'));
    let Some(href) = e.attr("href") else {
        return inner;
    };
    if e.attr("data-footnote-ref").is_some() {
        let label = href.rsplit("fn-").next().unwrap_or_default();
        return format!("[^{label}]");
    }
    if inner.trim().is_empty() {
        return inner;
    }
    let shown = plain_of(&e.children);
    if shown.trim() == href && href.contains(':') && !href.contains([' ', '<', '>']) {
        return format!("<{href}>");
    }
    format!("[{}]({}{})", inner.trim(), destination(href), titled(e))
}

fn image(e: &Element) -> String {
    let mut alt = String::new();
    escaped(e.attr("alt").unwrap_or_default(), &mut alt);
    let src = e.attr("src").unwrap_or_default();
    format!("![{alt}]({}{})", destination(src), titled(e))
}

fn sure_mark(c: Option<char>) -> bool {
    const WIDE: &str = "、。，．・：；？！…‥「」『』（）〔〕［］｛｝〈〉《》【】—―‐";
    c.is_none_or(|c| c.is_whitespace() || c.is_ascii_punctuation() || WIDE.contains(c))
}

fn first_shown(nodes: &[Node]) -> Option<char> {
    nodes.iter().find_map(|node| match node {
        Node::Text(text) => text.chars().next(),
        Node::Element(e) if e.is("br") => Some('\n'),
        Node::Element(e) if e.is("img") => Some('!'),
        Node::Element(e) if DROPPED.contains(&e.name.as_str()) => None,
        Node::Element(e) => first_shown(&e.children),
    })
}

fn marked(e: &Element, mark: &str, after: Option<char>, out: &mut String) {
    let inner = inline(&e.children, Some('*'));
    let mut start = 0;
    let mut end = inner.len();
    loop {
        let core = &inner[start..end];
        let lead = core.len() - core.trim_start().len();
        let trail = core.len() - core.trim_end().len();
        if lead > 0 || trail > 0 {
            start += lead;
            end = (end - trail).max(start);
        } else if core.starts_with(BREAK) {
            start += BREAK.len();
        } else if core.ends_with(BREAK.trim_end()) && !core.is_empty() {
            end -= BREAK.trim_end().len();
        } else {
            break;
        }
    }
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let before = out[..].chars().next_back().filter(|_| start == 0);
    let after = after.filter(|_| end == inner.len());
    if !word(inner[start..end].chars().next()) && !sure_mark(before) {
        let core = &inner[start..end];
        start += core.find(char::is_alphanumeric).unwrap_or(core.len());
    }
    if !word(inner[start..end].chars().next_back()) && !sure_mark(after) {
        let core = &inner[start..end];
        let kept = core
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_alphanumeric())
            .map_or(0, |(at, c)| at + c.len_utf8());
        end = start + kept;
    }
    let (lead, core, trail) = (&inner[..start], &inner[start..end], &inner[end..]);
    out.push_str(lead);
    if !core.is_empty() {
        out.push_str(&format!("{mark}{core}{mark}"));
    }
    out.push_str(trail);
}

fn inline_into(nodes: &[Node], after: Option<char>, out: &mut String) {
    for (i, node) in nodes.iter().enumerate() {
        let e = match node {
            Node::Text(text) => {
                escaped(text, out);
                continue;
            }
            Node::Element(e) => e,
        };
        let next = first_shown(&nodes[i + 1..]).or(after);
        match e.name.as_str() {
            "br" => {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push_str(BREAK);
            }
            "strong" | "b" => marked(e, "**", next, out),
            "em" | "i" => marked(e, "*", next, out),
            "del" | "s" | "strike" => marked(e, "~~", next, out),
            "code" | "tt" => out.push_str(&code_span(&e.children)),
            "a" => out.push_str(&link(e)),
            "img" => out.push_str(&image(e)),
            name if DROPPED.contains(&name) => {}
            _ => inline_into(&e.children, next, out),
        }
    }
}

fn inline(nodes: &[Node], after: Option<char>) -> String {
    let mut out = String::new();
    inline_into(nodes, after, &mut out);
    out
}

fn guarded(line: &str) -> String {
    let line = line.trim_start();
    let first = line.chars().next();
    let rest = |n: usize| line.chars().nth(n);
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let ruled = line.len() >= 2 && line.chars().all(|c| c == '-' || c == '=' || c == ' ');
    let bullet = matches!(first, Some('-' | '+')) && rest(1).is_none_or(|c| c == ' ');
    let numbered = digits > 0
        && matches!(rest(digits), Some('.' | ')'))
        && rest(digits + 1).is_none_or(|c| c == ' ');
    if matches!(first, Some('#' | '>')) || bullet || ruled {
        format!("\\{line}")
    } else if numbered {
        format!("{}\\{}", &line[..digits], &line[digits..])
    } else {
        line.to_owned()
    }
}

fn settled(text: &str) -> String {
    let mut text = text.trim();
    while let Some(cut) = text.strip_suffix(BREAK.trim_end()) {
        text = cut.trim_end();
    }
    while let Some(cut) = text.strip_prefix(BREAK) {
        text = cut.trim_start();
    }
    text.split('\n').map(guarded).collect::<Vec<_>>().join("\n")
}

fn paragraph(nodes: &[Node], out: &mut Vec<String>) {
    let text = settled(&inline(nodes, None));
    if !text.is_empty() {
        out.push(text);
    }
}

fn one_line(nodes: &[Node], broken: &str) -> String {
    settled(&inline(nodes, None)).replace(BREAK, broken)
}

fn code_block(e: &Element) -> String {
    let code = e.children.iter().find_map(|node| match node {
        Node::Element(code) if code.is("code") => Some(code),
        _ => None,
    });
    let language = code
        .and_then(|code| code.attr("class"))
        .and_then(|class| {
            class
                .split_whitespace()
                .find_map(|c| c.strip_prefix("language-"))
        })
        .unwrap_or_default();
    let text = plain_of(&e.children).replace('\u{a0}', " ");
    let text = text.strip_suffix('\n').unwrap_or(&text);
    let fence = fenced(text, 3);
    format!("{fence}{language}\n{text}\n{fence}")
}

fn quoted(inner: &[String]) -> String {
    inner
        .join("\n\n")
        .split('\n')
        .map(|line| {
            if line.is_empty() {
                ">".to_owned()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn checkbox(nodes: &[Node]) -> Option<bool> {
    for node in nodes {
        return match node {
            Node::Text(text) if text.trim().is_empty() => continue,
            Node::Element(e) if e.is("input") && e.attr("type") == Some("checkbox") => {
                Some(e.attr("checked").is_some())
            }
            Node::Element(e) if e.is("p") => checkbox(&e.children),
            _ => None,
        };
    }
    None
}

fn list(e: &Element) -> String {
    let ordered = e.is("ol");
    let mut number = e
        .attr("start")
        .and_then(|start| start.parse::<u64>().ok())
        .unwrap_or(1);
    let mut items = Vec::new();
    let mut loose = false;
    for node in &e.children {
        let Node::Element(item) = node else {
            continue;
        };
        let mut body = Vec::new();
        blocks(&item.children, &mut body);
        let open = item
            .children
            .iter()
            .any(|child| matches!(child, Node::Element(p) if p.is("p")));
        let ticked = checkbox(&item.children);
        if body.is_empty() && ticked.is_none() {
            continue;
        }
        loose |= open;
        let marker = if ordered {
            format!("{number}. ")
        } else {
            "- ".to_owned()
        };
        number += 1;
        let tick = match ticked {
            Some(true) => "[x] ",
            Some(false) => "[ ] ",
            None => "",
        };
        let text = body.join(if open { "\n\n" } else { "\n" });
        let pad = " ".repeat(marker.len());
        let mut lines = text.split('\n');
        let mut out = format!("{marker}{tick}{}", lines.next().unwrap_or_default());
        for line in lines {
            out.push('\n');
            if !line.is_empty() {
                out.push_str(&pad);
                out.push_str(line);
            }
        }
        items.push(out);
    }
    items.join(if loose { "\n\n" } else { "\n" })
}

fn rows<'a>(nodes: &'a [Node], out: &mut Vec<&'a Element>) {
    for node in nodes {
        match node {
            Node::Element(e) if e.is("tr") => out.push(e),
            Node::Element(e) if !e.is("table") => rows(&e.children, out),
            _ => {}
        }
    }
}

fn aligned(cell: &Element) -> &'static str {
    let style = cell.attr("style").unwrap_or_default().replace(' ', "");
    let side = cell.attr("align").or_else(|| {
        ["center", "right", "left"]
            .into_iter()
            .find(|side| style.contains(&format!("text-align:{side}")))
    });
    match side {
        Some("center") => ":-:",
        Some("right") => "--:",
        Some("left") => ":--",
        _ => "---",
    }
}

fn cells(row: &Element) -> Vec<&Element> {
    row.children
        .iter()
        .filter_map(|node| match node {
            Node::Element(cell) if cell.is("td") || cell.is("th") => Some(cell),
            _ => None,
        })
        .collect()
}

fn table(e: &Element) -> String {
    let mut found = Vec::new();
    rows(&e.children, &mut found);
    let Some(head) = found
        .first()
        .map(|row| cells(row))
        .filter(|head| !head.is_empty())
    else {
        return String::new();
    };
    let line = |texts: Vec<String>| {
        let mut texts = texts;
        texts.resize(head.len(), String::new());
        format!("| {} |", texts.join(" | "))
    };
    let text = |cells: Vec<&Element>| -> Vec<String> {
        cells
            .iter()
            .map(|cell| one_line(&cell.children, "<br>").replace('\n', " "))
            .collect()
    };
    let mut out = vec![
        line(text(head.clone())),
        line(head.iter().map(|cell| aligned(cell).to_owned()).collect()),
    ];
    out.extend(found.iter().skip(1).map(|row| line(text(cells(row)))));
    out.join("\n")
}

fn blocks(nodes: &[Node], out: &mut Vec<String>) {
    let mut from = 0;
    for (i, node) in nodes.iter().enumerate() {
        let e = match node {
            Node::Element(e) if is_block(&e.name) => e,
            _ => continue,
        };
        paragraph(&nodes[from..i], out);
        from = i + 1;
        let name = e.name.as_str();
        let made = if let Some(level) = heading(name) {
            let text = one_line(&e.children, " ").replace('\n', " ");
            let text = text.strip_prefix('\\').unwrap_or(&text).to_owned();
            if text.is_empty() {
                String::new()
            } else {
                format!("{} {text}", "#".repeat(level))
            }
        } else if name == "section" && e.attr("data-footnotes").is_some() {
            String::new()
        } else if name == "p" || CONTAINERS.contains(&name) {
            blocks(&e.children, out);
            String::new()
        } else if name == "ul" || name == "ol" {
            list(e)
        } else if name == "blockquote" {
            let mut inner = Vec::new();
            blocks(&e.children, &mut inner);
            quoted(&inner)
        } else if name == "pre" {
            code_block(e)
        } else if name == "hr" {
            "---".to_owned()
        } else if name == "table" {
            table(e)
        } else {
            String::new()
        };
        if !made.is_empty() {
            out.push(made);
        }
    }
    paragraph(&nodes[from..], out);
}

pub fn markdown(html: &str) -> String {
    let nodes = parse(html);
    let mut out = Vec::new();
    blocks(&nodes, &mut out);
    out.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::markdown;
    use crate::artifact::markdown_html;

    const WRITTEN: &str = "# 吾輩は猫である\n\n名前は**まだ**無い。*どこで*生れたかとんと`見当`がつかぬ。~~何でも~~薄暗い。\n\n\
        ## q7xk2mvp\n\n- 吾輩は\n- 猫である\n  - 名前は\n  - まだ無い\n\n1. どこで\n2. 生れたか\n\n\
        - [x] とんと\n- [ ] 見当が\n\n> 何でも薄暗い\n>\n> じめじめした所\n\n\
        ```rust\nfn q7xk2mvp() {}\n```\n\n---\n\n\
        | 吾輩 | 猫 | 名前 |\n| --- | :-: | --: |\n| q7 | xk | 2m |\n| vp | r8 | wq |\n\n\
        [吾輩は猫](https://q7xk2mvp.example/a_b \"名前\")である。<https://z3r8wq.example/>\n\n\
        ![まだ無い](k4pz.png)";

    #[test]
    fn what_a_page_shows_goes_back_to_the_markdown_it_came_from() {
        let shown = markdown_html(WRITTEN);
        assert_eq!(markdown(&shown), WRITTEN);
    }

    #[test]
    fn what_is_typed_on_a_page_reads_the_same_once_it_is_markdown() {
        let typed = "<p>1. 吾輩は *猫* で # ある_ <b>「名前」:</b>は<i> まだ </i>無い<b>「名前」</b>。 &amp;amp; a_b</p>\
            <div># どこで<br>- 生れたか<br></div><h2>とんと<br></h2>\
            <p><b>見当が<br></b></p><ul><li>何でも</li><li><br></li></ul>";
        let written = markdown(typed);
        assert_eq!(
            written,
            "1\\. 吾輩は \\*猫\\* で # ある\\_ **「名前**」:は *まだ* 無い「**名前」**。 \\&amp; a_b\n\n\
             \\# どこで\\\n\\- 生れたか\n\n## とんと\n\n**見当が**\n\n- 何でも"
        );
        assert_eq!(
            markdown_html(&written),
            "<p>1. 吾輩は *猫* で # ある_ <strong>「名前</strong>」:は <em>まだ</em> 無い「<strong>名前」</strong>。 &amp;amp; a_b</p>\n\
             <p># どこで<br />\n- 生れたか</p>\n<h2>とんと</h2>\n<p><strong>見当が</strong></p>\n<ul>\n<li>何でも</li>\n</ul>"
        );
    }

    #[test]
    fn what_is_pasted_or_typed_around_code_marks_and_lists_becomes_markdown() {
        let typed = "<!--q7xk2mvp--><style>p{}</style><p>a &lt; b&nbsp;c</p>\
            <pre><code>吾輩は<br>猫である</code></pre><p><code>`q7xk2mvp</code></p>\
            <p><i><br>名前は</i></p><p><b>吾輩「猫」</b><img src=\"k4pz.png\">である</p>\
            <ul><li><b>まだ</b>無い</li></ul>";
        assert_eq!(
            markdown(typed),
            "a \\< b c\n\n```\n吾輩は\n猫である\n```\n\n`` `q7xk2mvp ``\n\n*名前は*\n\n\
             **吾輩「猫」**![](k4pz.png)である\n\n- **まだ**無い"
        );
    }

    #[test]
    fn a_pasted_page_keeps_its_links_pictures_radio_items_and_one_table_row_per_outer_row() {
        let page = "<!DOCTYPE html><p><a href=https://q7xk2mvp.example/a>猫</a> \
            <img src='k4pz.png' alt=である></p><ul><li><input type=\"radio\">名前は</li></ul>";
        assert_eq!(
            markdown(page),
            "[猫](https://q7xk2mvp.example/a) ![である](k4pz.png)\n\n- 名前は"
        );
        let nested = "<table><tr><th>吾輩は</th></tr><tr><td>\
            <table><tr><td>猫である</td></tr></table></td></tr></table>";
        let made = markdown(nested);
        assert_eq!(made.lines().count(), 3, "{made}");
    }
}
