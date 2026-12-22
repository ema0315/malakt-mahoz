pub const MAX_LINKS: usize = 5;

const SCHEME: &str = "https://";
const DOMAIN: &str = ".slack.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub host: String,
    pub channel: String,
    pub ts: String,
    pub thread_ts: Option<String>,
}

fn is_ts(s: &str) -> bool {
    let Some((secs, micros)) = s.split_once('.') else {
        return false;
    };
    let digits = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    digits(secs) && digits(micros) && micros.len() == 6
}

pub fn parse_link(url: &str) -> Option<Link> {
    let rest = url.strip_prefix(SCHEME)?;
    let (rest, _) = rest.split_once('#').unwrap_or((rest, ""));
    let (rest, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (host, path) = rest.split_once('/')?;
    let name = host.strip_suffix(DOMAIN)?;
    if name.is_empty()
        || name.starts_with(['.', '-'])
        || name.contains("..")
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
    {
        return None;
    }
    let mut parts = path.split('/').filter(|p| !p.is_empty());
    if parts.next() != Some("archives") {
        return None;
    }
    let channel = parts.next()?;
    if !channel.starts_with(['C', 'G', 'D'])
        || !channel
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return None;
    }
    let stamp = parts.next()?.strip_prefix('p')?;
    if stamp.len() <= 6 || !stamp.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (secs, micros) = stamp.split_at(stamp.len() - 6);
    let ts = format!("{secs}.{micros}");
    let thread_ts = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("thread_ts="))
        .filter(|value| is_ts(value) && *value != ts)
        .map(str::to_owned);
    Some(Link {
        host: host.to_owned(),
        channel: channel.to_owned(),
        ts,
        thread_ts,
    })
}

pub fn find_links(text: &str) -> Vec<Link> {
    let mut links: Vec<Link> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(SCHEME) {
        let candidate = &rest[start..];
        let end = candidate
            .find(|c: char| !c.is_ascii_graphic() || "<>\"'()[]{}`|".contains(c))
            .unwrap_or(candidate.len());
        let url = candidate[..end].trim_end_matches(['.', ',', ';', ':', '!']);
        if let Some(link) = parse_link(url) {
            if !links.contains(&link) && links.len() < MAX_LINKS {
                links.push(link);
            }
        }
        rest = &candidate[end.max(SCHEME.len())..];
    }
    links
}

impl Link {
    pub fn url(&self) -> String {
        let stamp = self.ts.replace('.', "");
        let base = format!("{SCHEME}{}/archives/{}/p{stamp}", self.host, self.channel);
        match &self.thread_ts {
            Some(thread) => format!("{base}?thread_ts={thread}&cid={}", self.channel),
            None => base,
        }
    }
}
