pub const MAX_LINKS: usize = 5;

pub(crate) const HOST: &str = "https://github.com/";

const RESERVED: [&str; 14] = [
    "orgs",
    "settings",
    "features",
    "marketplace",
    "sponsors",
    "topics",
    "apps",
    "notifications",
    "login",
    "about",
    "pricing",
    "search",
    "users",
    "enterprise",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Repo,
    Issue(u64),
    Pull(u64),
    File { reference: String, path: String },
    Commit(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub owner: String,
    pub repo: String,
    pub kind: Kind,
}

impl Link {
    pub(crate) fn slug(&self) -> String {
        format!("{}/{}", self.owner, self.repo)
    }

    pub fn url(&self) -> String {
        let base = format!("{HOST}{}", self.slug());
        match &self.kind {
            Kind::Repo => base,
            Kind::Issue(n) => format!("{base}/issues/{n}"),
            Kind::Pull(n) => format!("{base}/pull/{n}"),
            Kind::File { reference, path } => format!("{base}/blob/{reference}/{path}"),
            Kind::Commit(sha) => format!("{base}/commit/{sha}"),
        }
    }
}

pub(crate) fn is_name(s: &str, extra: &[char]) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || extra.contains(&c))
}

pub fn parse_link(url: &str) -> Option<Link> {
    let rest = url.strip_prefix(HOST)?;
    let rest = rest.split(['?', '#']).next()?;
    let mut parts = rest.split('/').filter(|p| !p.is_empty());
    let owner = parts.next()?;
    let repo = parts.next()?;
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    if !is_name(owner, &[]) || !is_name(repo, &['.', '_']) || RESERVED.contains(&owner) {
        return None;
    }
    let kind = match (parts.next(), parts.next()) {
        (Some("issues"), Some(n)) => Kind::Issue(n.parse().ok()?),
        (Some("pull"), Some(n)) => Kind::Pull(n.parse().ok()?),
        (Some("commit"), Some(sha))
            if sha.len() >= 7 && sha.chars().all(|c| c.is_ascii_hexdigit()) =>
        {
            Kind::Commit(sha.to_owned())
        }
        (Some("blob"), Some(reference)) => {
            let path: Vec<&str> = parts.collect();
            if path.is_empty() || path.contains(&"..") {
                return None;
            }
            Kind::File {
                reference: reference.to_owned(),
                path: path.join("/"),
            }
        }
        _ => Kind::Repo,
    };
    Some(Link {
        owner: owner.to_owned(),
        repo: repo.to_owned(),
        kind,
    })
}

pub fn find_links(text: &str) -> Vec<Link> {
    let mut links: Vec<Link> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(HOST) {
        let candidate = &rest[start..];
        let end = candidate
            .find(|c: char| !c.is_ascii_graphic() || "<>\"'()[]{}`".contains(c))
            .unwrap_or(candidate.len());
        let url = candidate[..end].trim_end_matches(['.', ',', ';', ':', '!']);
        if let Some(link) = parse_link(url) {
            if !links.contains(&link) && links.len() < MAX_LINKS {
                links.push(link);
            }
        }
        rest = &candidate[end.max(HOST.len())..];
    }
    links
}
