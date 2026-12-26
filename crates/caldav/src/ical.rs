use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use malakt_words::say;
use serde::{Deserialize, Serialize};

pub const PRODID: &str = "-//Malakt Mahoz//Malakt Mahoz//JA";

const FOLD_OCTETS: usize = 75;

const LINK_SEPARATOR: &str = "\n\n";

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Fields {
    pub summary: String,
    pub body: String,
    #[serde(default)]
    pub links: Vec<String>,
    #[serde(default)]
    pub url: Option<String>,
    pub status: String,
    pub priority: u8,
    pub percent: u8,
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub due: Option<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub attendees: Vec<Attendee>,
    #[serde(default)]
    pub estimate: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Attendee {
    pub uri: String,
    #[serde(default)]
    pub name: String,
    pub role: String,
    #[serde(default)]
    pub done: bool,
}

pub const STATUSES: [&str; 4] = ["NEEDS-ACTION", "IN-PROCESS", "COMPLETED", "CANCELLED"];

impl Fields {
    pub fn empty() -> Self {
        Fields {
            status: "NEEDS-ACTION".into(),
            ..Default::default()
        }
    }

    pub fn description(&self) -> String {
        join_description(&self.body, &self.links)
    }

    pub fn settle(&mut self) {
        if self.status == "COMPLETED" {
            self.percent = 100;
            for a in &mut self.attendees {
                a.done = false;
            }
        }
        self.attendees.sort_by(|a, b| a.uri.cmp(&b.uri));
        self.attendees.dedup_by(|a, b| a.uri == b.uri);
    }
}

fn role_param(role: &str) -> &'static str {
    match role {
        "A" => "CHAIR",
        "C" => "OPT-PARTICIPANT",
        "I" => "NON-PARTICIPANT",
        _ => "REQ-PARTICIPANT",
    }
}

fn role_of(param: Option<&str>) -> &'static str {
    match param.map(str::to_ascii_uppercase).as_deref() {
        Some("CHAIR") => "A",
        Some("OPT-PARTICIPANT") => "C",
        Some("NON-PARTICIPANT") => "I",
        _ => "R",
    }
}

fn is_link_line(line: &str) -> bool {
    let line = line.trim();
    (line.starts_with("https://") || line.starts_with("http://"))
        && line.len() > "https://".len()
        && !line.chars().any(char::is_whitespace)
}

pub fn split_description(text: &str) -> (String, Vec<String>) {
    let text = text.replace("\r\n", "\n");
    let mut paragraphs: Vec<&str> = text.trim_end().split(LINK_SEPARATOR).collect();
    let mut links = Vec::new();
    while let Some(last) = paragraphs.last() {
        let last = last.trim_matches('\n');
        if last.lines().count() == 1 && is_link_line(last) {
            links.push(last.trim().to_owned());
            paragraphs.pop();
        } else {
            break;
        }
    }
    links.reverse();
    let body = paragraphs.join(LINK_SEPARATOR).trim_end().to_owned();
    (body, links)
}

pub fn join_description(body: &str, links: &[String]) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if !body.is_empty() {
        parts.push(body);
    }
    parts.extend(links.iter().map(String::as_str));
    parts.join(LINK_SEPARATOR)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Line {
    fn new(name: &str, value: impl Into<String>) -> Self {
        Line {
            name: name.into(),
            params: Vec::new(),
            value: value.into(),
        }
    }

    fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.params.push((name.into(), value.into()));
        self
    }

    fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn set_param(&mut self, name: &str, value: Option<String>) {
        let at = self
            .params
            .iter()
            .position(|(n, _)| n.eq_ignore_ascii_case(name));
        match (at, value) {
            (Some(i), Some(v)) => self.params[i].1 = v,
            (Some(i), None) => {
                self.params.remove(i);
            }
            (None, Some(v)) => self.params.push((name.into(), v)),
            (None, None) => {}
        }
    }

    fn parse(raw: &str) -> Option<Line> {
        let mut in_quote = false;
        let mut colon = None;
        for (i, c) in raw.char_indices() {
            match c {
                '"' => in_quote = !in_quote,
                ':' if !in_quote => {
                    colon = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let colon = colon?;
        let head = &raw[..colon];
        let value = raw[colon + 1..].to_owned();
        let mut parts = split_outside_quotes(head, ';').into_iter();
        let name = parts.next()?.trim().to_ascii_uppercase();
        if name.is_empty() {
            return None;
        }
        let params = parts
            .filter_map(|p| {
                let (n, v) = p.split_once('=')?;
                Some((n.trim().to_ascii_uppercase(), v.to_owned()))
            })
            .collect();
        Some(Line {
            name,
            params,
            value,
        })
    }

    fn render(&self) -> String {
        let mut out = self.name.clone();
        for (n, v) in &self.params {
            out.push(';');
            out.push_str(n);
            out.push('=');
            out.push_str(v);
        }
        out.push(':');
        out.push_str(&self.value);
        out
    }
}

fn split_outside_quotes(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut in_quote = false;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        if c == '"' {
            in_quote = !in_quote;
        } else if c == sep && !in_quote {
            out.push(&s[start..i]);
            start = i + c.len_utf8();
        }
    }
    out.push(&s[start..]);
    out
}

fn unquote(v: &str) -> &str {
    v.strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(v)
}

fn param_value(v: &str) -> String {
    let v: String = v.chars().filter(|c| *c != '"' && !c.is_control()).collect();
    if v.contains([':', ';', ',']) {
        format!("\"{v}\"")
    } else {
        v
    }
}

fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = raw.strip_prefix([' ', '\t']) {
            if let Some(last) = lines.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        if !raw.is_empty() {
            lines.push(raw.to_owned());
        }
    }
    lines
}

fn fold(lines: &[String]) -> String {
    let mut out = String::new();
    for line in lines {
        let mut used = 0;
        for c in line.chars() {
            let n = c.len_utf8();
            if used + n > FOLD_OCTETS {
                out.push_str("\r\n ");
                used = 1;
            }
            out.push(c);
            used += n;
        }
        out.push_str("\r\n");
    }
    out
}

fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn escape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for c in v.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

fn split_list(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                cur.push(c);
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            ',' => out.push(unescape(&std::mem::take(&mut cur))),
            c => cur.push(c),
        }
    }
    out.push(unescape(&cur));
    out.into_iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

fn read_when(line: &Line, local: &TimeZone) -> Option<String> {
    let v = line.value.trim();
    let date_only = line
        .param("VALUE")
        .is_some_and(|p| p.eq_ignore_ascii_case("DATE"))
        || (v.len() == 8 && v.bytes().all(|b| b.is_ascii_digit()));
    if date_only {
        let d = v.get(..8)?;
        if !d.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        return Some(format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..8]));
    }
    let (body, utc) = match v.strip_suffix(['Z', 'z']) {
        Some(b) => (b, true),
        None => (v, false),
    };
    let dt = DateTime::strptime("%Y%m%dT%H%M%S", body)
        .or_else(|_| DateTime::strptime("%Y%m%dT%H%M", body))
        .ok()?;
    let civil = if utc {
        dt.to_zoned_datetime(TimeZone::UTC)
            .ok()?
            .with_time_zone(local.clone())
            .datetime()
    } else if let Some(tz) = line
        .param("TZID")
        .map(unquote)
        .and_then(|id| TimeZone::get(id.trim_start_matches('/')).ok())
    {
        dt.to_zoned_datetime(tz)
            .ok()?
            .with_time_zone(local.clone())
            .datetime()
    } else {
        dt
    };
    Some(civil.strftime("%Y-%m-%d %H:%M").to_string())
}

fn when_line(name: &str, when: &str, local: &TimeZone) -> Option<Line> {
    match when.split_once(' ') {
        None => {
            let d = when.replace('-', "");
            (d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()))
                .then(|| Line::new(name, d).with("VALUE", "DATE"))
        }
        Some(_) => {
            let dt = DateTime::strptime("%Y-%m-%d %H:%M", when).ok()?;
            let utc = dt.to_zoned_datetime(local.clone()).ok()?.timestamp();
            Some(Line::new(name, stamp(utc)))
        }
    }
}

fn stamp(t: Timestamp) -> String {
    t.strftime("%Y%m%dT%H%M%SZ").to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Todo {
    pub uid: String,
    pub fields: Fields,
}

fn main_todo(lines: &[String]) -> Option<(usize, usize)> {
    let mut depth = 0usize;
    let mut begin = None;
    let mut override_of = false;
    let mut first = None;
    for (i, raw) in lines.iter().enumerate() {
        let upper = raw.to_ascii_uppercase();
        if upper.starts_with("BEGIN:") {
            depth += 1;
            if depth == 2 && upper == "BEGIN:VTODO" {
                begin = Some(i);
                override_of = false;
            }
        } else if upper.starts_with("END:") {
            if depth == 2 && upper == "END:VTODO" {
                if let Some(b) = begin.take() {
                    if !override_of {
                        return Some((b, i));
                    }
                    first.get_or_insert((b, i));
                }
            }
            depth = depth.saturating_sub(1);
        } else if depth == 2 && begin.is_some() && upper.starts_with("RECURRENCE-ID") {
            override_of = true;
        }
    }
    first
}

fn top_lines(lines: &[String], begin: usize, end: usize) -> Vec<usize> {
    let mut depth = 0usize;
    let mut out = Vec::new();
    for (i, raw) in lines.iter().enumerate().take(end).skip(begin + 1) {
        let upper = raw.to_ascii_uppercase();
        if upper.starts_with("BEGIN:") {
            depth += 1;
        } else if upper.starts_with("END:") {
            depth = depth.saturating_sub(1);
        } else if depth == 0 {
            out.push(i);
        }
    }
    out
}

pub fn parse(ics: &str, local: &TimeZone) -> Result<Option<Todo>, String> {
    let lines = unfold(ics);
    if !lines
        .first()
        .is_some_and(|l| l.eq_ignore_ascii_case("BEGIN:VCALENDAR"))
    {
        return Err(say!("iCalendar の形ではありません").into());
    }
    let Some((begin, end)) = main_todo(&lines) else {
        return Ok(None);
    };
    let mut uid = String::new();
    let mut f = Fields::empty();
    let mut description = String::new();
    let mut completed = false;
    for i in top_lines(&lines, begin, end) {
        let Some(line) = Line::parse(&lines[i]) else {
            continue;
        };
        match line.name.as_str() {
            "UID" => uid = line.value.trim().to_owned(),
            "SUMMARY" => f.summary = unescape(&line.value),
            "DESCRIPTION" => description = unescape(&line.value),
            "URL" => f.url = Some(line.value.trim().to_owned()).filter(|u| !u.is_empty()),
            "STATUS" => {
                let s = line.value.trim().to_ascii_uppercase();
                if STATUSES.contains(&s.as_str()) {
                    f.status = s;
                }
            }
            "COMPLETED" => completed = true,
            "PRIORITY" => f.priority = line.value.trim().parse::<u8>().unwrap_or(0).min(9),
            "PERCENT-COMPLETE" => {
                f.percent = line.value.trim().parse::<u8>().unwrap_or(0).min(100);
            }
            "DTSTART" => f.start = read_when(&line, local),
            "ESTIMATED-DURATION" => {
                f.estimate = Some(line.value.trim().to_ascii_uppercase()).filter(|v| !v.is_empty());
            }
            "DUE" => f.due = read_when(&line, local),
            "CATEGORIES" => f.categories.extend(split_list(&line.value)),
            "RELATED-TO" => {
                let parent = line
                    .param("RELTYPE")
                    .is_none_or(|t| t.eq_ignore_ascii_case("PARENT"));
                if parent && f.parent.is_none() {
                    f.parent = Some(line.value.trim().to_owned()).filter(|v| !v.is_empty());
                }
            }
            "ATTENDEE" => {
                let uri = line.value.trim().to_owned();
                if uri.is_empty() {
                    continue;
                }
                f.attendees.push(Attendee {
                    name: line.param("CN").map(unquote).unwrap_or_default().to_owned(),
                    role: role_of(line.param("ROLE").map(unquote)).into(),
                    done: line
                        .param("PARTSTAT")
                        .is_some_and(|p| unquote(p).eq_ignore_ascii_case("COMPLETED")),
                    uri,
                });
            }
            _ => {}
        }
    }
    if uid.is_empty() {
        return Err(say!("UID がありません").into());
    }
    if completed && f.status == "NEEDS-ACTION" {
        f.status = "COMPLETED".into();
    }
    let (body, links) = split_description(&description);
    f.body = body;
    f.links = links;
    f.settle();
    Ok(Some(Todo { uid, fields: f }))
}

pub fn build(uid: &str, fields: &Fields, local: &TimeZone, now: Timestamp) -> String {
    let skeleton = [
        "BEGIN:VCALENDAR".to_owned(),
        "VERSION:2.0".to_owned(),
        format!("PRODID:{PRODID}"),
        "BEGIN:VTODO".to_owned(),
        format!("UID:{uid}"),
        format!("CREATED:{}", stamp(now)),
        "END:VTODO".to_owned(),
        "END:VCALENDAR".to_owned(),
    ]
    .join("\r\n");
    let blank = Fields {
        status: String::new(),
        ..Fields::empty()
    };
    patch_lines(&skeleton, &blank, fields, local, now, false)
}

pub fn patch(ics: &str, old: &Fields, new: &Fields, local: &TimeZone, now: Timestamp) -> String {
    if old == new {
        return ics.to_owned();
    }
    patch_lines(ics, old, new, local, now, true)
}

fn patch_lines(
    ics: &str,
    old: &Fields,
    new: &Fields,
    local: &TimeZone,
    now: Timestamp,
    bump: bool,
) -> String {
    let mut lines = unfold(ics);
    let Some((begin, end)) = main_todo(&lines) else {
        return ics.to_owned();
    };
    let top = top_lines(&lines, begin, end);
    let mut remove: Vec<usize> = Vec::new();
    let mut add: Vec<Line> = Vec::new();
    let parsed: Vec<(usize, Line)> = top
        .iter()
        .filter_map(|&i| Line::parse(&lines[i]).map(|l| (i, l)))
        .collect();
    let drop_named = |names: &[&str], remove: &mut Vec<usize>| {
        for (i, l) in &parsed {
            if names.contains(&l.name.as_str()) {
                remove.push(*i);
            }
        }
    };

    if old.summary != new.summary {
        drop_named(&["SUMMARY"], &mut remove);
        add.push(Line::new("SUMMARY", escape(&new.summary)));
    }
    if old.body != new.body || old.links != new.links {
        drop_named(&["DESCRIPTION"], &mut remove);
        let text = new.description();
        if !text.is_empty() {
            add.push(Line::new("DESCRIPTION", escape(&text)));
        }
    }
    if old.url != new.url {
        drop_named(&["URL"], &mut remove);
        if let Some(url) = &new.url {
            add.push(Line::new("URL", url.clone()));
        }
    }
    if old.status != new.status {
        drop_named(&["STATUS", "COMPLETED"], &mut remove);
        add.push(Line::new("STATUS", new.status.clone()));
        if new.status == "COMPLETED" {
            add.push(Line::new("COMPLETED", stamp(now)));
        }
    }
    if old.priority != new.priority {
        drop_named(&["PRIORITY"], &mut remove);
        if new.priority > 0 {
            add.push(Line::new("PRIORITY", new.priority.to_string()));
        }
    }
    if old.percent != new.percent {
        drop_named(&["PERCENT-COMPLETE"], &mut remove);
        if new.percent > 0 {
            add.push(Line::new("PERCENT-COMPLETE", new.percent.to_string()));
        }
    }
    if old.estimate != new.estimate {
        drop_named(&["ESTIMATED-DURATION"], &mut remove);
        if let Some(d) = &new.estimate {
            add.push(Line::new("ESTIMATED-DURATION", d.clone()));
        }
    }
    if old.start != new.start {
        drop_named(&["DTSTART"], &mut remove);
        if let Some(line) = new
            .start
            .as_deref()
            .and_then(|w| when_line("DTSTART", w, local))
        {
            add.push(line);
        }
    }
    if old.due != new.due {
        drop_named(&["DUE", "DURATION"], &mut remove);
        if let Some(line) = new.due.as_deref().and_then(|w| when_line("DUE", w, local)) {
            add.push(line);
        }
    }
    if old.categories != new.categories {
        drop_named(&["CATEGORIES"], &mut remove);
        if !new.categories.is_empty() {
            let v: Vec<String> = new.categories.iter().map(|c| escape(c)).collect();
            add.push(Line::new("CATEGORIES", v.join(",")));
        }
    }
    if old.parent != new.parent {
        for (i, l) in &parsed {
            if l.name == "RELATED-TO"
                && l.param("RELTYPE")
                    .is_none_or(|t| t.eq_ignore_ascii_case("PARENT"))
            {
                remove.push(*i);
            }
        }
        if let Some(parent) = &new.parent {
            add.push(Line::new("RELATED-TO", parent.clone()).with("RELTYPE", "PARENT"));
        }
    }
    if old.attendees != new.attendees {
        for (i, l) in &parsed {
            if l.name != "ATTENDEE" {
                continue;
            }
            let uri = l.value.trim();
            let before = old.attendees.iter().find(|a| a.uri == uri);
            let after = new.attendees.iter().find(|a| a.uri == uri);
            if before.is_none() || before != after {
                remove.push(*i);
            }
        }
        for a in &new.attendees {
            let before = old.attendees.iter().find(|b| b.uri == a.uri);
            if before == Some(a)
                && parsed
                    .iter()
                    .any(|(_, l)| l.name == "ATTENDEE" && l.value.trim() == a.uri)
            {
                continue;
            }
            let mut line = parsed
                .iter()
                .find(|(_, l)| l.name == "ATTENDEE" && l.value.trim() == a.uri)
                .map(|(_, l)| l.clone())
                .unwrap_or_else(|| Line::new("ATTENDEE", a.uri.clone()));
            let role_changed = before.is_none_or(|b| b.role != a.role);
            if role_changed {
                line.params.retain(|(n, _)| !n.starts_with("X-"));
                line.set_param("ROLE", Some(role_param(&a.role).into()));
            }
            line.set_param("CN", (!a.name.is_empty()).then(|| param_value(&a.name)));
            let partstat = if a.done {
                Some("COMPLETED".to_owned())
            } else if line
                .param("PARTSTAT")
                .is_some_and(|p| unquote(p).eq_ignore_ascii_case("COMPLETED"))
            {
                Some("NEEDS-ACTION".to_owned())
            } else {
                line.param("PARTSTAT").map(str::to_owned)
            };
            line.set_param("PARTSTAT", partstat);
            add.push(line);
        }
    }

    if bump && (add.is_empty() && remove.is_empty()) {
        return ics.to_owned();
    }
    drop_named(&["DTSTAMP", "LAST-MODIFIED"], &mut remove);
    add.push(Line::new("DTSTAMP", stamp(now)));
    add.push(Line::new("LAST-MODIFIED", stamp(now)));
    if bump {
        let sequence = parsed
            .iter()
            .find(|(_, l)| l.name == "SEQUENCE")
            .and_then(|(_, l)| l.value.trim().parse::<u32>().ok());
        drop_named(&["SEQUENCE"], &mut remove);
        add.push(Line::new(
            "SEQUENCE",
            (sequence.unwrap_or(0) + 1).to_string(),
        ));
    }

    remove.sort_unstable();
    remove.dedup();
    let added: Vec<String> = add.iter().map(Line::render).collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + added.len());
    for (i, line) in lines.drain(..).enumerate() {
        if i == end {
            out.extend(added.iter().cloned());
        }
        if remove.binary_search(&i).is_err() {
            out.push(line);
        }
    }
    fold(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokyo() -> TimeZone {
        TimeZone::fixed(jiff::tz::offset(9))
    }

    fn now() -> Timestamp {
        "2026-11-28T04:00:00Z".parse().unwrap()
    }

    const SAMPLE: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\nBEGIN:VTODO\r\nUID:abc@ij8nrifm.example\r\nDTSTAMP:20261101T000000Z\r\nSUMMARY:て煮て食うとい\\, 2 日分\r\nDESCRIPTION:りは何\\n\\nhttps://tasks.ij8nrifm.example/t/1\r\nSTATUS:IN-PROCESS\r\nPRIORITY:1\r\nDUE;TZID=Asia/Tokyo:20261201T180000\r\nDTSTART;VALUE=DATE:20261125\r\nCATEGORIES:会場,えて\r\nRELATED-TO;RELTYPE=PARENT:parent@ij8nrifm.example\r\nATTENDEE;CN=ytpzfk9s;ROLE=CHAIR;PARTSTAT=COMPLETED;X-OTHER=R,A:https://id.ij8nrifm.example/users/1\r\nATTENDEE;CN=\"Hiuc3lgt, Jr\":mailto:hiuc3lgt@ij8nrifm.example\r\nX-EXTRA:keep me\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:alarm\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";

    #[test]
    fn reads_the_fields() {
        let todo = parse(SAMPLE, &tokyo()).unwrap().unwrap();
        assert_eq!(todo.uid, "abc@ij8nrifm.example");
        let f = todo.fields;
        assert_eq!(f.summary, "て煮て食うとい, 2 日分");
        assert_eq!(f.body, "りは何");
        assert_eq!(
            f.links,
            vec!["https://tasks.ij8nrifm.example/t/1".to_owned()]
        );
        assert_eq!(f.status, "IN-PROCESS");
        assert_eq!(f.priority, 1);
        assert_eq!(f.due.as_deref(), Some("2026-12-01 18:00"));
        assert_eq!(f.start.as_deref(), Some("2026-11-25"));
        assert_eq!(f.categories, vec!["会場", "えて"]);
        assert_eq!(f.parent.as_deref(), Some("parent@ij8nrifm.example"));
        assert_eq!(f.attendees.len(), 2);
        let epjomkef = f.attendees.iter().find(|a| a.name == "ytpzfk9s").unwrap();
        assert_eq!(epjomkef.role, "A");
        assert!(epjomkef.done);
        let hiuc3lgt = f
            .attendees
            .iter()
            .find(|a| a.uri == "mailto:hiuc3lgt@ij8nrifm.example")
            .unwrap();
        assert_eq!(hiuc3lgt.name, "Hiuc3lgt, Jr");
        assert_eq!(hiuc3lgt.role, "R");
    }

    #[test]
    fn utc_times_read_in_the_local_zone() {
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nUID:x\r\nDUE:20261201T090000Z\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
        let f = parse(ics, &tokyo()).unwrap().unwrap().fields;
        assert_eq!(f.due.as_deref(), Some("2026-12-01 18:00"));
    }

    #[test]
    fn events_are_not_tasks() {
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:x\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        assert_eq!(parse(ics, &tokyo()).unwrap(), None);
        assert!(parse("hello", &tokyo()).is_err());
    }

    #[test]
    fn unchanged_fields_keep_the_original_text() {
        let tz = tokyo();
        let old = parse(SAMPLE, &tz).unwrap().unwrap().fields;
        assert_eq!(patch(SAMPLE, &old, &old, &tz, now()), SAMPLE);
        let mut new = old.clone();
        new.summary = "て煮て食うとい".into();
        let out = patch(SAMPLE, &old, &new, &tz, now());
        assert!(out.contains("X-EXTRA:keep me"));
        assert!(out.contains("TRIGGER:-PT15M"));
        assert!(out.contains("DUE;TZID=Asia/Tokyo:20261201T180000"));
        assert!(out.contains("X-OTHER=R,A"));
        assert!(out.contains("SEQUENCE:1"));
        let back = parse(&out, &tz).unwrap().unwrap().fields;
        assert_eq!(back, new);
    }

    #[test]
    fn every_field_round_trips() {
        let tz = tokyo();
        let old = parse(SAMPLE, &tz).unwrap().unwrap().fields;
        let mut new = Fields {
            summary: "新しい名前".into(),
            body: "1 行目\n2 行目; たから, も".into(),
            links: vec!["https://tasks.ij8nrifm.example/t/1".into()],
            url: Some("https://ij8nrifm.example/doc".into()),
            status: "NEEDS-ACTION".into(),
            priority: 5,
            percent: 40,
            estimate: Some("P1DT3H".into()),
            start: Some("2026-11-26 09:30".into()),
            due: Some("2026-12-02".into()),
            categories: vec!["a,b".into(), "c".into()],
            parent: None,
            attendees: vec![
                Attendee {
                    uri: "https://id.ij8nrifm.example/users/1".into(),
                    name: "ytpzfk9s".into(),
                    role: "R".into(),
                    done: false,
                },
                Attendee {
                    uri: "urn:uuid:00000000-0000-0000-0000-000000000001".into(),
                    name: "f2tdefcd".into(),
                    role: "I".into(),
                    done: true,
                },
            ],
        };
        new.settle();
        let out = patch(SAMPLE, &old, &new, &tz, now());
        assert!(
            !out.contains("X-OTHER"),
            "ニャー泣いていた事だけは記憶している吾"
        );
        assert!(out.contains("DTSTART:20261126T003000Z"));
        assert!(out.contains("ESTIMATED-DURATION:P1DT3H"));
        let back = parse(&out, &tz).unwrap().unwrap().fields;
        assert_eq!(back, new);
        let built = build("new-1", &new, &tz, now());
        let read = parse(&built, &tz).unwrap().unwrap();
        assert_eq!(read.uid, "new-1");
        assert_eq!(read.fields, new);
    }

    #[test]
    fn completing_drops_the_per_person_done_and_writes_the_time() {
        let tz = tokyo();
        let old = parse(SAMPLE, &tz).unwrap().unwrap().fields;
        let mut new = old.clone();
        new.status = "COMPLETED".into();
        new.settle();
        let out = patch(SAMPLE, &old, &new, &tz, now());
        assert!(out.contains("COMPLETED:20261128T040000Z"));
        assert_eq!(parse(&out, &tz).unwrap().unwrap().fields, new);
    }

    #[test]
    fn long_lines_fold_on_character_boundaries() {
        let tz = tokyo();
        let mut f = Fields::empty();
        f.summary = "あ".repeat(100);
        let out = build("u", &f, &tz, now());
        for line in out.split("\r\n") {
            assert!(line.len() <= FOLD_OCTETS, "{line}");
        }
        assert_eq!(parse(&out, &tz).unwrap().unwrap().fields.summary, f.summary);
    }

    #[test]
    fn description_links() {
        let (body, links) =
            split_description("本文\n\nhttps://a.example/1\n\nhttps://b.example/2\n");
        assert_eq!(body, "本文");
        assert_eq!(links, vec!["https://a.example/1", "https://b.example/2"]);
        assert_eq!(
            join_description(&body, &links),
            "本文\n\nhttps://a.example/1\n\nhttps://b.example/2"
        );
        let (body, links) = split_description("もな https://a.example/1");
        assert_eq!(body, "もな https://a.example/1");
        assert!(links.is_empty());
        let (body, links) = split_description("https://a.example/1");
        assert_eq!(body, "");
        assert_eq!(links, vec!["https://a.example/1"]);
    }
}
