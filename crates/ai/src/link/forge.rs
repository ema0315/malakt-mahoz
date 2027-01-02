use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Service {
    GitLab,
    Bitbucket,
    BitbucketServer,
    Gitea,
    Azure,
    Svn,
}

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Service::GitLab => "GitLab",
            Service::Bitbucket => "Bitbucket",
            Service::BitbucketServer => "Bitbucket Data Center",
            Service::Gitea => "Gitea / Forgejo",
            Service::Azure => "Azure DevOps",
            Service::Svn => "Subversion",
        }
    }

    pub fn cli(self) -> &'static str {
        match self {
            Service::GitLab => "glab",
            Service::Bitbucket | Service::BitbucketServer => "git",
            Service::Gitea => "tea",
            Service::Azure => "az",
            Service::Svn => "svn",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Repo,
    Issue(u64),
    Pull(u64),
    File { reference: String, path: String },
    Commit(String),
    Path { revision: Option<u64> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub service: Service,
    pub origin: String,
    pub parts: Vec<String>,
    pub kind: Kind,
}

const GITEA_HOSTS: [&str; 3] = ["codeberg.org", "gitea.com", "next.forgejo.org"];

const BITBUCKET_RESERVED: [&str; 9] = [
    "account",
    "dashboard",
    "product",
    "site",
    "blog",
    "support",
    "socialauth",
    "repo",
    "workspace",
];

const GITLAB_RESERVED: [&str; 8] = [
    "users",
    "explore",
    "dashboard",
    "help",
    "admin",
    "search",
    "groups",
    "projects",
];

pub(crate) struct Url {
    scheme: String,
    pub(crate) host: String,
    user: Option<String>,
    segments: Vec<String>,
    query: Vec<(String, String)>,
}

impl Url {
    fn query(&self, key: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn origin(&self) -> String {
        match &self.user {
            Some(user) => format!("{}://{user}@{}", self.scheme, self.host),
            None => format!("{}://{}", self.scheme, self.host),
        }
    }
}

fn decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let text = String::from_utf8(out).ok()?;
    (!text.chars().any(char::is_control)).then_some(text)
}

pub(crate) fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(crate) fn encode_path(path: &str) -> String {
    path.split('/').map(encode).collect::<Vec<_>>().join("/")
}

pub(crate) fn split_url(url: &str) -> Option<Url> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if !["http", "https", "svn", "svn+ssh"].contains(&scheme.as_str()) {
        return None;
    }
    let rest = rest.split('#').next()?;
    let (rest, query) = match rest.split_once('?') {
        Some((rest, query)) => (rest, query),
        None => (rest, ""),
    };
    let (authority, path) = match rest.find('/') {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    let (user, host) = match authority.rsplit_once('@') {
        Some((user, host)) => (Some(user), host),
        None => (None, authority),
    };
    let host = host.to_ascii_lowercase();
    if host.is_empty()
        || host.starts_with(['.', '-', ':'])
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-.:".contains(c))
    {
        return None;
    }
    let user = user
        .filter(|u| scheme == "svn+ssh" && !u.contains(':'))
        .filter(|u| {
            !u.is_empty()
                && u.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))
        })
        .map(str::to_owned);
    let mut segments = Vec::new();
    for raw in path.split('/').filter(|p| !p.is_empty()) {
        let segment = decode(raw)?;
        if segment == "." || segment == ".." || segment.contains(['/', '\\']) {
            return None;
        }
        segments.push(segment);
    }
    let mut pairs = Vec::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        pairs.push((decode(key)?, decode(&value.replace('+', " "))?));
    }
    Some(Url {
        scheme,
        host,
        user,
        segments,
        query: pairs,
    })
}

fn number(s: &str) -> Option<u64> {
    s.parse().ok().filter(|n| *n > 0)
}

pub(crate) fn is_sha(s: &str) -> bool {
    (7..=64).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
}

fn file_path(parts: &[String]) -> Option<String> {
    (!parts.is_empty() && !parts.iter().any(|p| p == "..")).then(|| parts.join("/"))
}

pub fn parse_link(url: &str) -> Option<Link> {
    let u = split_url(url)?;
    if u.scheme == "svn" || u.scheme == "svn+ssh" {
        return svn(&u);
    }
    let host = u.host.as_str();
    if host == "github.com" || host == "www.github.com" || host == "gist.github.com" {
        return None;
    }
    if host == "dev.azure.com" || host.ends_with(".visualstudio.com") {
        return azure(&u);
    }
    if host == "bitbucket.org" || host == "www.bitbucket.org" {
        return bitbucket(&u);
    }
    if let Some(link) = bitbucket_server(&u) {
        return Some(link);
    }
    if let Some(link) = gitlab(&u) {
        return Some(link);
    }
    if let Some(link) = gitea(&u) {
        return Some(link);
    }
    if host.starts_with("svn.") || u.segments.first().is_some_and(|s| s == "svn") {
        return svn(&u);
    }
    None
}

fn gitlab(u: &Url) -> Option<Link> {
    let s = &u.segments;
    const KEYS: [&str; 6] = [
        "issues",
        "work_items",
        "merge_requests",
        "blob",
        "tree",
        "commit",
    ];
    let dash = s
        .iter()
        .position(|p| p == "-")
        .filter(|&i| s.get(i + 1).is_some_and(|k| KEYS.contains(&k.as_str())));
    let known = u.host == "gitlab.com" || u.host.starts_with("gitlab.");
    let (repo, rest) = match dash {
        Some(i) => (&s[..i], &s[i + 1..]),
        None if known => {
            let i = (2..s.len())
                .find(|&i| KEYS.contains(&s[i].as_str()))
                .unwrap_or(s.len());
            (&s[..i], &s[i..])
        }
        None => return None,
    };
    if repo.len() < 2
        || repo.iter().any(|p| p == "-")
        || (known && GITLAB_RESERVED.contains(&repo[0].as_str()))
    {
        return None;
    }
    let repo: Vec<String> = repo
        .iter()
        .map(|p| p.strip_suffix(".git").unwrap_or(p).to_owned())
        .collect();
    let kind = match rest {
        [k, n, ..] if k == "issues" || k == "work_items" => Kind::Issue(number(n)?),
        [k, n, ..] if k == "merge_requests" => Kind::Pull(number(n)?),
        [k, reference, path @ ..] if k == "blob" => Kind::File {
            reference: reference.clone(),
            path: file_path(path)?,
        },
        [k, sha, ..] if k == "commit" && is_sha(sha) => Kind::Commit(sha.clone()),
        [k, ..] if k == "commit" => return None,
        _ => Kind::Repo,
    };
    Some(Link {
        service: Service::GitLab,
        origin: u.origin(),
        parts: repo,
        kind,
    })
}

fn bitbucket(u: &Url) -> Option<Link> {
    let s = &u.segments;
    let (workspace, repo) = (s.first()?, s.get(1)?);
    if BITBUCKET_RESERVED.contains(&workspace.as_str()) {
        return None;
    }
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    let kind = match &s[2..] {
        [k, n, ..] if k == "issues" => Kind::Issue(number(n)?),
        [k, n, ..] if k == "pull-requests" => Kind::Pull(number(n)?),
        [k, sha, ..] if (k == "commits" || k == "commit") && is_sha(sha) => {
            Kind::Commit(sha.clone())
        }
        [k, reference, path @ ..] if k == "src" && !path.is_empty() => Kind::File {
            reference: reference.clone(),
            path: file_path(path)?,
        },
        _ => Kind::Repo,
    };
    Some(Link {
        service: Service::Bitbucket,
        origin: "https://bitbucket.org".into(),
        parts: vec![workspace.clone(), repo.to_owned()],
        kind,
    })
}

fn bitbucket_server(u: &Url) -> Option<Link> {
    let s = &u.segments;
    let i = (0..s.len()).find(|&i| {
        (s[i] == "projects" || s[i] == "users") && s.get(i + 2).is_some_and(|r| r == "repos")
    })?;
    let project = if s[i] == "users" {
        format!("~{}", s[i + 1])
    } else {
        s[i + 1].clone()
    };
    let repo = s.get(i + 3)?.clone();
    let mut origin = u.origin();
    for prefix in &s[..i] {
        origin.push('/');
        origin.push_str(&encode(prefix));
    }
    let reference = u.query("at").unwrap_or_default().to_owned();
    let kind = match &s[i + 4..] {
        [k, n, ..] if k == "pull-requests" => Kind::Pull(number(n)?),
        [k, sha, ..] if k == "commits" && is_sha(sha) => Kind::Commit(sha.clone()),
        [k, path @ ..] if (k == "browse" || k == "raw") && !path.is_empty() => Kind::File {
            reference,
            path: file_path(path)?,
        },
        _ => Kind::Repo,
    };
    Some(Link {
        service: Service::BitbucketServer,
        origin,
        parts: vec![project, repo],
        kind,
    })
}

fn gitea(u: &Url) -> Option<Link> {
    let s = &u.segments;
    let (owner, repo) = (s.first()?, s.get(1)?);
    let rest = &s[2..];
    let specific = match rest {
        [k, n, ..] if k == "pulls" => number(n).is_some(),
        [k, how, ..] if k == "src" => ["branch", "tag", "commit"].contains(&how.as_str()),
        _ => false,
    };
    let known = GITEA_HOSTS.contains(&u.host.as_str())
        || u.host.starts_with("gitea.")
        || u.host.starts_with("forgejo.");
    if !specific && !known {
        return None;
    }
    if [
        "user", "explore", "admin", "api", "assets", "-", "repo", "org",
    ]
    .contains(&owner.as_str())
    {
        return None;
    }
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    let kind = match rest {
        [k, n, ..] if k == "issues" => Kind::Issue(number(n)?),
        [k, n, ..] if k == "pulls" => Kind::Pull(number(n)?),
        [k, sha, ..] if k == "commit" && is_sha(sha) => Kind::Commit(sha.clone()),
        [k, _how, reference, path @ ..] if k == "src" && !path.is_empty() => Kind::File {
            reference: reference.clone(),
            path: file_path(path)?,
        },
        _ => Kind::Repo,
    };
    Some(Link {
        service: Service::Gitea,
        origin: u.origin(),
        parts: vec![owner.clone(), repo.to_owned()],
        kind,
    })
}

fn azure(u: &Url) -> Option<Link> {
    let mut s: &[String] = &u.segments;
    let org = match u.host.strip_suffix(".visualstudio.com") {
        Some(org) => org.to_owned(),
        None => {
            let org = s.first()?.clone();
            s = &s[1..];
            org
        }
    };
    if s.first()
        .is_some_and(|p| p.eq_ignore_ascii_case("DefaultCollection"))
    {
        s = &s[1..];
    }
    let origin = if u.host == "dev.azure.com" {
        // https://learn.microsoft.com/en-us/rest/api/azure/devops/git/pull-requests/get-pull-request
        "https://dev.azure.com".to_owned()
    } else {
        format!("https://{}", u.host)
    };
    let (project, rest) = match s {
        [git, repo, ..] if git == "_git" => (repo.clone(), s),
        [project, rest @ ..] => (project.clone(), rest),
        [] => return None,
    };
    if project.starts_with('_') {
        return None;
    }
    let link = |parts: Vec<String>, kind: Kind| Link {
        service: Service::Azure,
        origin: origin.clone(),
        parts,
        kind,
    };
    match rest {
        [w, edit, n, ..] if w == "_workitems" && edit == "edit" => {
            Some(link(vec![org, project], Kind::Issue(number(n)?)))
        }
        [git, repo, rest @ ..] if git == "_git" => {
            let kind = match rest {
                [k, n, ..] if k == "pullrequest" => Kind::Pull(number(n)?),
                [k, sha, ..] if k == "commit" && is_sha(sha) => Kind::Commit(sha.clone()),
                _ => match u.query("path").map(|p| p.trim_start_matches('/')) {
                    Some(path) if !path.is_empty() => {
                        let parts: Vec<String> = path.split('/').map(str::to_owned).collect();
                        Kind::File {
                            reference: u.query("version").unwrap_or_default().to_owned(),
                            path: file_path(&parts)?,
                        }
                    }
                    _ => Kind::Repo,
                },
            };
            Some(link(vec![org, project, repo.clone()], kind))
        }
        _ => None,
    }
}

fn svn(u: &Url) -> Option<Link> {
    let mut parts = u.segments.clone();
    if parts.is_empty() || parts.first().is_some_and(|p| p == "viewvc") {
        return None;
    }
    let mut revision = None;
    if let Some(last) = parts.last_mut() {
        if let Some((name, rev)) = last.rsplit_once('@') {
            if let Some(n) = number(rev) {
                revision = Some(n);
                *last = name.to_owned();
            }
        }
    }
    if parts.last().is_some_and(|p| p.is_empty()) {
        return None;
    }
    let revision = revision.or_else(|| u.query("p").or_else(|| u.query("r")).and_then(number));
    Some(Link {
        service: Service::Svn,
        origin: u.origin(),
        parts,
        kind: Kind::Path { revision },
    })
}

pub fn find_links(text: &str) -> Vec<Link> {
    let mut links: Vec<Link> = Vec::new();
    let mut rest = text;
    while let Some(start) = ["https://", "http://", "svn://", "svn+ssh://"]
        .iter()
        .filter_map(|p| rest.find(p))
        .min()
    {
        let candidate = &rest[start..];
        let end = candidate
            .find(|c: char| !c.is_ascii_graphic() || "<>\"'()[]{}`".contains(c))
            .unwrap_or(candidate.len());
        let url = candidate[..end].trim_end_matches(['.', ',', ';', ':', '!']);
        if let Some(link) = parse_link(url) {
            if !links.contains(&link) {
                links.push(link);
            }
        }
        rest = &candidate[end.max(1)..];
    }
    links
}

impl Link {
    #[cfg(feature = "desktop")]
    pub(crate) fn host(&self) -> &str {
        let rest = self
            .origin
            .split_once("://")
            .map_or(self.origin.as_str(), |(_, r)| r);
        let rest = rest.split('/').next().unwrap_or(rest);
        rest.rsplit_once('@').map_or(rest, |(_, host)| host)
    }

    pub fn repo_name(&self) -> String {
        match self.service {
            Service::Azure => self.parts.last().cloned().unwrap_or_default(),
            _ => self.parts.join("/"),
        }
    }

    pub(crate) fn repo_path(&self) -> String {
        self.parts
            .iter()
            .map(|p| encode(p))
            .collect::<Vec<_>>()
            .join("/")
    }

    pub fn api_requests(&self) -> Vec<String> {
        match self.service {
            Service::Bitbucket => {
                let base = format!(
                    // https://developer.atlassian.com/cloud/bitbucket/rest/api-group-repositories/
                    "https://api.bitbucket.org/2.0/repositories/{}",
                    self.repo_path()
                );
                match &self.kind {
                    Kind::Repo | Kind::Path { .. } => vec![base],
                    Kind::Issue(n) => vec![
                        format!("{base}/issues/{n}"),
                        format!("{base}/issues/{n}/comments?pagelen=100&sort=-created_on"),
                    ],
                    Kind::Pull(n) => vec![
                        format!("{base}/pullrequests/{n}"),
                        format!("{base}/pullrequests/{n}/comments?pagelen=100&sort=-created_on"),
                    ],
                    Kind::File { reference, path } => {
                        vec![format!(
                            "{base}/src/{}/{}",
                            encode(reference),
                            encode_path(path)
                        )]
                    }
                    Kind::Commit(sha) => vec![format!("{base}/diff/{sha}")],
                }
            }
            Service::BitbucketServer => {
                let (project, repo) = (encode(&self.parts[0]), encode(&self.parts[1]));
                let base = format!(
                    "{}/rest/api/1.0/projects/{project}/repos/{repo}",
                    self.origin
                );
                match &self.kind {
                    Kind::Repo | Kind::Path { .. } | Kind::Issue(_) => vec![base],
                    Kind::Pull(n) => vec![
                        format!("{base}/pull-requests/{n}"),
                        format!("{base}/pull-requests/{n}/activities?limit=100"),
                    ],
                    Kind::File { reference, path } => {
                        let at = if reference.is_empty() {
                            String::new()
                        } else {
                            format!("?at={}", encode(reference))
                        };
                        vec![format!(
                            "{}/projects/{project}/repos/{repo}/raw/{}{at}",
                            self.origin,
                            encode_path(path)
                        )]
                    }
                    Kind::Commit(sha) => vec![
                        format!("{base}/commits/{sha}"),
                        format!("{base}/commits/{sha}/diff?contextLines=3"),
                    ],
                }
            }
            _ => Vec::new(),
        }
    }

    pub(crate) fn azure(&self) -> (String, &str, &str) {
        let part = |i: usize| self.parts.get(i).map(String::as_str).unwrap_or_default();
        let org = if self.origin == "https://dev.azure.com" {
            format!("{}/{}", self.origin, encode(part(0)))
        } else {
            self.origin.clone()
        };
        (org, part(1), part(2))
    }

    pub(crate) fn repo_url(&self) -> String {
        match self.service {
            Service::BitbucketServer => {
                let (project, repo) = (&self.parts[0], &self.parts[1]);
                match project.strip_prefix('~') {
                    Some(user) => format!(
                        "{}/users/{}/repos/{}",
                        self.origin,
                        encode(user),
                        encode(repo)
                    ),
                    None => format!(
                        "{}/projects/{}/repos/{}",
                        self.origin,
                        encode(project),
                        encode(repo)
                    ),
                }
            }
            Service::Azure => {
                let (org, project, repo) = self.azure();
                format!("{org}/{}/_git/{}", encode(project), encode(repo))
            }
            _ => format!("{}/{}", self.origin, self.repo_path()),
        }
    }

    pub fn url(&self) -> String {
        let base = self.repo_url();
        match (self.service, &self.kind) {
            (Service::Svn, Kind::Path { revision }) => match revision {
                Some(r) => format!("{base}?p={r}"),
                None => base,
            },
            (_, Kind::Repo) => base,
            (Service::Azure, Kind::Issue(n)) => {
                let (org, project, _) = self.azure();
                format!("{org}/{}/_workitems/edit/{n}", encode(project))
            }
            (Service::GitLab, Kind::Issue(n)) => format!("{base}/-/issues/{n}"),
            (Service::GitLab, Kind::Pull(n)) => format!("{base}/-/merge_requests/{n}"),
            (Service::GitLab, Kind::File { reference, path }) => {
                format!("{base}/-/blob/{}/{}", encode(reference), encode_path(path))
            }
            (Service::GitLab, Kind::Commit(sha)) => format!("{base}/-/commit/{sha}"),
            (Service::Bitbucket, Kind::Pull(n)) => format!("{base}/pull-requests/{n}"),
            (Service::Bitbucket, Kind::File { reference, path }) => {
                format!("{base}/src/{}/{}", encode(reference), encode_path(path))
            }
            (Service::Bitbucket, Kind::Commit(sha)) => format!("{base}/commits/{sha}"),
            (Service::BitbucketServer, Kind::Pull(n)) => format!("{base}/pull-requests/{n}"),
            (Service::BitbucketServer, Kind::File { reference, path }) => {
                let at = if reference.is_empty() {
                    String::new()
                } else {
                    format!("?at={}", encode(reference))
                };
                format!("{base}/browse/{}{at}", encode_path(path))
            }
            (Service::BitbucketServer, Kind::Commit(sha)) => format!("{base}/commits/{sha}"),
            (Service::Gitea, Kind::Pull(n)) => format!("{base}/pulls/{n}"),
            (Service::Gitea, Kind::File { reference, path }) => {
                let how = if is_sha(reference) {
                    "commit"
                } else {
                    "branch"
                };
                format!(
                    "{base}/src/{how}/{}/{}",
                    encode(reference),
                    encode_path(path)
                )
            }
            (Service::Gitea, Kind::Commit(sha)) => format!("{base}/commit/{sha}"),
            (Service::Azure, Kind::Pull(n)) => format!("{base}/pullrequest/{n}"),
            (Service::Azure, Kind::Commit(sha)) => format!("{base}/commit/{sha}"),
            (Service::Azure, Kind::File { reference, path }) => {
                let version = if reference.is_empty() {
                    String::new()
                } else {
                    format!("&version={}", encode(reference))
                };
                format!(
                    "{base}?path=%2F{}{version}",
                    encode_path(path).replace('/', "%2F")
                )
            }
            (_, Kind::Issue(n)) => format!("{base}/issues/{n}"),
            (_, Kind::Pull(n)) => format!("{base}/pull/{n}"),
            (_, Kind::Commit(sha)) => format!("{base}/commit/{sha}"),
            (_, Kind::File { .. } | Kind::Path { .. }) => base,
        }
    }

    pub fn label(&self) -> String {
        let repo = self.repo_name();
        match (&self.kind, self.service) {
            (Kind::Repo, _) => repo,
            (Kind::Issue(n), Service::Azure) => {
                format!("{}#{n}", self.parts.get(1).cloned().unwrap_or_default())
            }
            (Kind::Issue(n), _) => format!("{repo}#{n}"),
            (Kind::Pull(n), Service::GitLab | Service::Azure) => format!("{repo}!{n}"),
            (Kind::Pull(n), _) => format!("{repo}#{n}"),
            (Kind::Commit(sha), _) => format!("{repo}@{}", &sha[..sha.len().min(7)]),
            (Kind::File { path, .. }, _) => {
                format!("{repo}/{}", path.rsplit('/').next().unwrap_or(path))
            }
            (Kind::Path { revision }, _) => {
                let tail = self.parts[self.parts.len().saturating_sub(2)..].join("/");
                match revision {
                    Some(r) => format!("{tail}@{r}"),
                    None => tail,
                }
            }
        }
    }
}

impl Link {
    pub fn public_requests(&self) -> Vec<String> {
        match self.service {
            Service::GitLab => {
                let base = format!(
                    "{}/api/v4/projects/{}",
                    self.origin,
                    encode(&self.parts.join("/"))
                );
                match &self.kind {
                    Kind::Repo | Kind::Path { .. } => vec![base],
                    Kind::Issue(n) => vec![
                        format!("{base}/issues/{n}"),
                        format!("{base}/issues/{n}/notes?sort=desc&per_page=100"),
                    ],
                    Kind::Pull(n) => vec![
                        format!("{base}/merge_requests/{n}"),
                        format!("{base}/merge_requests/{n}/notes?sort=desc&per_page=100"),
                    ],
                    Kind::File { reference, path } => vec![format!(
                        "{base}/repository/files/{}/raw?ref={}",
                        encode(path),
                        encode(reference)
                    )],
                    Kind::Commit(sha) => vec![format!("{base}/repository/commits/{sha}/diff")],
                }
            }
            Service::Gitea => {
                let base = format!("{}/api/v1/repos/{}", self.origin, self.repo_path());
                match &self.kind {
                    Kind::Repo | Kind::Path { .. } => vec![base],
                    Kind::Issue(n) => vec![
                        format!("{base}/issues/{n}"),
                        format!("{base}/issues/{n}/comments"),
                    ],
                    Kind::Pull(n) => vec![
                        format!("{base}/pulls/{n}"),
                        format!("{base}/issues/{n}/comments"),
                    ],
                    Kind::File { reference, path } => vec![format!(
                        "{base}/raw/{}?ref={}",
                        encode_path(path),
                        encode(reference)
                    )],
                    Kind::Commit(sha) => vec![format!("{base}/git/commits/{sha}.diff")],
                }
            }
            Service::Bitbucket | Service::BitbucketServer => self.api_requests(),
            Service::Azure | Service::Svn => Vec::new(),
        }
    }

    pub fn format_responses(&self, bodies: &[String]) -> String {
        let parsed: Vec<Option<Value>> = bodies
            .iter()
            .map(|b| serde_json::from_str::<Value>(b).ok())
            .collect();
        let main = match (&self.kind, parsed.first()) {
            (Kind::Issue(_) | Kind::Pull(_), Some(Some(v))) => v,
            _ => return bodies.join("\n\n"),
        };
        let mut out = match self.service {
            Service::GitLab => format!(
                "title: {}\nstate: {}\nauthor: {}\n\n{}",
                text(main, &["title"]),
                text(main, &["state"]),
                text(main, &["author", "username"]),
                text(main, &["description"]),
            ),
            Service::Gitea => format!(
                "title: {}\nstate: {}\nauthor: {}\n\n{}",
                text(main, &["title"]),
                text(main, &["state"]),
                text(main, &["user", "login"]),
                text(main, &["body"]),
            ),
            Service::Bitbucket => {
                let body = match &self.kind {
                    Kind::Issue(_) => text(main, &["content", "raw"]),
                    _ => text(main, &["description"]),
                };
                let author = match text(main, &["author", "display_name"]) {
                    a if a.is_empty() => text(main, &["reporter", "display_name"]),
                    a => a,
                };
                format!(
                    "title: {}\nstate: {}\nauthor: {author}\n\n{body}",
                    text(main, &["title"]),
                    text(main, &["state"]),
                )
            }
            Service::BitbucketServer => format!(
                "title: {}\nstate: {}\nauthor: {}\n\n{}",
                text(main, &["title"]),
                text(main, &["state"]),
                text(main, &["author", "user", "displayName"]),
                text(main, &["description"]),
            ),
            Service::Azure | Service::Svn => return bodies.join("\n\n"),
        };
        let mut comments: Vec<(String, String, String)> = match parsed.get(1) {
            Some(Some(v)) => self.comments(v),
            Some(None) => {
                out.push_str("\n\n");
                out.push_str(&bodies[1]);
                Vec::new()
            }
            None => Vec::new(),
        };
        comments.sort_by(|a, b| a.1.cmp(&b.1));
        for (who, at, body) in comments {
            out.push_str(&format!("\n\n--- {who} ({at})\n{body}"));
        }
        out
    }

    fn comments(&self, v: &Value) -> Vec<(String, String, String)> {
        let items = |v: &Value| -> Vec<Value> {
            match v {
                Value::Array(items) => items.clone(),
                _ => v
                    .get("values")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
            }
        };
        items(v)
            .iter()
            .filter_map(|c| match self.service {
                Service::GitLab if c.get("system").and_then(Value::as_bool) == Some(true) => None,
                Service::GitLab => Some((
                    text(c, &["author", "username"]),
                    text(c, &["created_at"]),
                    text(c, &["body"]),
                )),
                Service::Gitea => Some((
                    text(c, &["user", "login"]),
                    text(c, &["created_at"]),
                    text(c, &["body"]),
                )),
                Service::Bitbucket => Some((
                    text(c, &["user", "display_name"]),
                    text(c, &["created_on"]),
                    text(c, &["content", "raw"]),
                )),
                Service::BitbucketServer
                    if c.get("action").and_then(Value::as_str) == Some("COMMENTED") =>
                {
                    Some((
                        text(c, &["user", "displayName"]),
                        c.get("createdDate")
                            .and_then(Value::as_i64)
                            .map(|ms| ms.to_string())
                            .unwrap_or_default(),
                        text(c, &["comment", "text"]),
                    ))
                }
                _ => None,
            })
            .filter(|(_, _, body)| !body.is_empty())
            .collect()
    }
}

fn text(v: &Value, keys: &[&str]) -> String {
    let mut v = v;
    for key in keys {
        match v.get(key) {
            Some(next) => v = next,
            None => return String::new(),
        }
    }
    v.as_str().unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_azure_work_item_is_read_only_from_its_edit_page() {
        let read = |page: &str| {
            let url = format!("https://dev.azure.com/q7xk2m/t4hz9w/_workitems/{page}/5");
            parse_link(&url).map(|link| link.kind)
        };
        assert_eq!(read("edit"), Some(Kind::Issue(5)));
        assert_eq!(read("w4n9zt"), None);
    }

    #[test]
    fn only_the_comments_among_the_activities_of_bitbucket_server_are_read() {
        let link = Link {
            service: Service::BitbucketServer,
            origin: "https://q7xk2mvp.example".into(),
            parts: vec!["q7xk2m".into(), "t4hz9w".into()],
            kind: Kind::Pull(7),
        };
        let said = |action: &str, text: &str| {
            serde_json::json!({"action": action, "createdDate": 5,
                "user": {"displayName": "h8mk45"}, "comment": {"text": text}})
        };
        let activities = serde_json::json!({"values": [said("COMMENTED", "w4n9zt"), said("DECLINED", "m5zx82")]});
        assert_eq!(
            link.comments(&activities),
            [("h8mk45".to_owned(), "5".to_owned(), "w4n9zt".to_owned())]
        );
    }

    #[test]
    fn the_top_of_a_branch_on_gitea_is_read_as_its_repository() {
        let link = parse_link("https://gitea.q7xk2mvp.example/q7xk2m/t4hz9w/src/branch/w4n9zt");
        assert_eq!(link.map(|link| link.kind), Some(Kind::Repo));
    }
}
