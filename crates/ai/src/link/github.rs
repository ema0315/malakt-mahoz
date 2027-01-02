use serde_json::Value;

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

pub(crate) const ISSUE_FIELDS: &str =
    "number,title,state,author,body,labels,assignees,milestone,closedAt,url,comments";
pub(crate) const PULL_FIELDS: &str = "number,title,state,isDraft,author,body,labels,assignees,baseRefName,headRefName,reviewDecision,mergedAt,closedAt,additions,deletions,changedFiles,url,comments,reviews";

impl Link {
    fn api(&self) -> (String, &'static str) {
        let base = format!("repos/{}", self.slug());
        match &self.kind {
            Kind::Repo => (base, "application/vnd.github+json"),
            Kind::Issue(n) | Kind::Pull(n) => {
                (format!("{base}/issues/{n}"), "application/vnd.github+json")
            }
            Kind::File { reference, path } => (
                format!("{base}/contents/{path}?ref={reference}"),
                "application/vnd.github.raw",
            ),
            Kind::Commit(sha) => (
                format!("{base}/commits/{sha}"),
                "application/vnd.github.diff",
            ),
        }
    }

    pub fn view_args(&self) -> Vec<String> {
        let slug = self.slug();
        match &self.kind {
            Kind::Repo => vec!["repo".into(), "view".into(), slug],
            Kind::Issue(n) => vec![
                "issue".into(),
                "view".into(),
                n.to_string(),
                "-R".into(),
                slug,
                "--json".into(),
                ISSUE_FIELDS.into(),
            ],
            Kind::Pull(n) => vec![
                "pr".into(),
                "view".into(),
                n.to_string(),
                "-R".into(),
                slug,
                "--json".into(),
                PULL_FIELDS.into(),
            ],
            Kind::File { .. } | Kind::Commit(_) => {
                let (path, accept) = self.api();
                vec!["api".into(), "-H".into(), format!("Accept: {accept}"), path]
            }
        }
    }

    pub fn api_request(&self) -> (String, &'static str) {
        let (path, accept) = self.api();
        // https://docs.github.com/en/rest/using-the-rest-api/getting-started-with-the-rest-api
        (format!("https://api.github.com/{path}"), accept)
    }

    pub fn format_api_response(&self, body: &str) -> String {
        let field = |v: &Value, key: &str| {
            v.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        match (&self.kind, serde_json::from_str::<Value>(body)) {
            (Kind::Issue(_) | Kind::Pull(_), Ok(v)) => format!(
                "title: {}\nstate: {}\nauthor: {}\n\n{}",
                field(&v, "title"),
                field(&v, "state"),
                v.get("user").map(|u| field(u, "login")).unwrap_or_default(),
                field(&v, "body"),
            ),
            (Kind::Repo, Ok(v)) => format!(
                "name: {}\ndescription: {}\ndefault branch: {}\nopen issues: {}",
                field(&v, "full_name"),
                field(&v, "description"),
                field(&v, "default_branch"),
                v.get("open_issues_count")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
            ),
            _ => body.to_owned(),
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
