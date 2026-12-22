use serde_json::Value;

use crate::shell::Spec;

pub use crate::link::forge::*;

pub(crate) fn quiet(spec: &mut Spec, extra: &[(&str, &str)]) {
    spec.env = [("NO_COLOR", "1")]
        .iter()
        .chain(extra)
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
}

pub(crate) fn direct(program: &str, args: &[&str], env: &[(&str, &str)]) -> Spec {
    let mut spec = Spec::direct(program, args.iter().map(|a| (*a).to_owned()).collect());
    quiet(&mut spec, env);
    spec
}

impl Link {
    pub fn login_command(&self) -> Option<Spec> {
        match self.service {
            Service::Gitea => Some(direct("tea", &["logins", "list", "--output", "json"], &[])),
            Service::Bitbucket | Service::BitbucketServer => {
                let mut spec = direct(
                    "git",
                    &["-c", "core.askPass=", "credential", "fill"],
                    &[
                        ("GIT_TERMINAL_PROMPT", "0"),
                        ("GCM_INTERACTIVE", "never"),
                        ("GIT_ASKPASS", ""),
                        ("SSH_ASKPASS", ""),
                    ],
                );
                let host = if self.service == Service::Bitbucket {
                    "bitbucket.org"
                } else {
                    self.host()
                };
                let protocol = self.origin.split("://").next().unwrap_or("https");
                spec.stdin = Some(format!("protocol={protocol}\nhost={host}\n\n"));
                Some(spec)
            }
            _ => None,
        }
    }

    pub fn commands(&self, login: Option<&str>) -> Vec<Spec> {
        match self.service {
            Service::GitLab => self.glab(),
            Service::Gitea => match login {
                Some(login) => self.tea(login),
                None => Vec::new(),
            },
            Service::Azure => self.az(),
            Service::Svn => self.svn(),
            Service::Bitbucket | Service::BitbucketServer => Vec::new(),
        }
    }

    fn glab(&self) -> Vec<Spec> {
        let host = self.host().to_owned();
        let env = [("NO_PROMPT", "1"), ("GITLAB_HOST", host.as_str())];
        let repo = self.repo_url();
        let enc = encode(&self.parts.join("/"));
        let spec = match &self.kind {
            Kind::Repo | Kind::Path { .. } => direct("glab", &["repo", "view", &repo], &env),
            Kind::Issue(n) => direct(
                "glab",
                &["issue", "view", &n.to_string(), "-R", &repo, "--comments"],
                &env,
            ),
            Kind::Pull(n) => direct(
                "glab",
                &["mr", "view", &n.to_string(), "-R", &repo, "--comments"],
                &env,
            ),
            Kind::File { reference, path } => direct(
                "glab",
                &[
                    "api",
                    "--hostname",
                    &host,
                    &format!(
                        "projects/{enc}/repository/files/{}/raw?ref={}",
                        encode(path),
                        encode(reference)
                    ),
                ],
                &env,
            ),
            Kind::Commit(sha) => direct(
                "glab",
                &[
                    "api",
                    "--hostname",
                    &host,
                    &format!("projects/{enc}/repository/commits/{sha}/diff"),
                ],
                &env,
            ),
        };
        vec![spec]
    }

    fn tea(&self, login: &str) -> Vec<Spec> {
        let slug = self.parts.join("/");
        let repo = self.repo_path();
        let api = |path: String| direct("tea", &["api", "--login", login, &path], &[]);
        let spec = match &self.kind {
            Kind::Issue(n) => direct(
                "tea",
                &[
                    "issues",
                    &n.to_string(),
                    "--repo",
                    &slug,
                    "--login",
                    login,
                    "--comments",
                ],
                &[],
            ),
            Kind::Pull(n) => direct(
                "tea",
                &[
                    "pulls",
                    &n.to_string(),
                    "--repo",
                    &slug,
                    "--login",
                    login,
                    "--comments",
                ],
                &[],
            ),
            Kind::Repo | Kind::Path { .. } => api(format!("repos/{repo}")),
            Kind::File { reference, path } => api(format!(
                "repos/{repo}/raw/{}?ref={}",
                encode_path(path),
                encode(reference)
            )),
            Kind::Commit(sha) => api(format!("repos/{repo}/git/commits/{sha}.diff")),
        };
        vec![spec]
    }

    fn az(&self) -> Vec<Spec> {
        let (org, project, repo) = self.azure();
        let env = [("AZURE_EXTENSION_USE_DYNAMIC_INSTALL", "no")];
        let tail = [
            "--org",
            org.as_str(),
            "--output",
            "json",
            "--only-show-errors",
        ];
        let with = |args: &[&str]| -> Spec {
            let all: Vec<&str> = args.iter().chain(tail.iter()).copied().collect();
            direct("az", &all, &env)
        };
        let route_project = format!("project={project}");
        let route_repo = format!("repositoryId={repo}");
        let invoke = |resource: &str, routes: &[&str], queries: &[&str]| -> Spec {
            let mut args = vec!["devops", "invoke", "--area", "git", "--resource", resource];
            args.push("--route-parameters");
            args.extend(routes);
            if !queries.is_empty() {
                args.push("--query-parameters");
                args.extend(queries);
            }
            args.extend(["--api-version", "7.1"]);
            with(&args)
        };
        match &self.kind {
            Kind::Repo | Kind::Path { .. } => vec![with(&[
                "repos",
                "show",
                "--repository",
                repo,
                "--project",
                project,
            ])],
            Kind::Issue(n) => vec![with(&[
                "boards",
                "work-item",
                "show",
                "--id",
                &n.to_string(),
            ])],
            Kind::Pull(n) => {
                let id = n.to_string();
                let route_pr = format!("pullRequestId={id}");
                vec![
                    with(&["repos", "pr", "show", "--id", &id]),
                    invoke(
                        "pullRequestThreads",
                        &[&route_project, &route_repo, &route_pr],
                        &[],
                    ),
                ]
            }
            Kind::File { reference, path } => {
                let query_path = format!("path=/{path}");
                let mut queries = vec![query_path.as_str(), "includeContent=true"];
                let (kind, version) = match reference.get(..2) {
                    Some("GT") => ("tag", &reference[2..]),
                    Some("GC") => ("commit", &reference[2..]),
                    Some("GB") => ("branch", &reference[2..]),
                    _ => ("branch", reference.as_str()),
                };
                let version = format!("versionDescriptor.version={version}");
                let kind = format!("versionDescriptor.versionType={kind}");
                if !reference.is_empty() {
                    queries.push(&version);
                    queries.push(&kind);
                }
                vec![invoke("items", &[&route_project, &route_repo], &queries)]
            }
            Kind::Commit(sha) => {
                let route_commit = format!("commitId={sha}");
                vec![invoke(
                    "commits",
                    &[&route_project, &route_repo, &route_commit],
                    &[],
                )]
            }
        }
    }

    fn svn(&self) -> Vec<Spec> {
        let Kind::Path { revision } = self.kind else {
            return Vec::new();
        };
        let mut target = self.repo_url();
        if let Some(r) = revision {
            target.push_str(&format!("@{r}"));
        }
        let run = |command: &str, extra: &[&str]| {
            let args: Vec<&str> = [command, "--non-interactive"]
                .iter()
                .chain(extra)
                .chain([target.as_str()].iter())
                .copied()
                .collect();
            direct("svn", &args, &[])
        };
        let file = self.parts.last().is_some_and(|name| {
            name.rsplit_once('.')
                .is_some_and(|(stem, ext)| !stem.is_empty() && !ext.is_empty())
        });
        vec![
            run("info", &[]),
            if file {
                run("cat", &[])
            } else {
                run("list", &[])
            },
            run("log", &["-l", "10"]),
        ]
    }

    pub fn api_requests(&self) -> Vec<String> {
        match self.service {
            Service::Bitbucket => {
                let base = format!(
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

pub fn parse_tea_login(output: &str, link: &Link) -> Option<String> {
    let v: Value = serde_json::from_str(output.trim()).ok()?;
    let field = |row: &Value, key: &str| -> String {
        row.as_object()
            .and_then(|o| {
                o.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(key))
                    .and_then(|(_, v)| match v {
                        Value::String(s) => Some(s.clone()),
                        Value::Bool(b) => Some(b.to_string()),
                        _ => None,
                    })
            })
            .unwrap_or_default()
    };
    let host = link.host();
    let mut found: Vec<(bool, String)> = v
        .as_array()?
        .iter()
        .filter(|row| {
            split_url(&field(row, "url")).is_some_and(|u| u.host == host)
                && !field(row, "name").is_empty()
        })
        .map(|row| (field(row, "default") == "true", field(row, "name")))
        .collect();
    found.sort_by_key(|(default, _)| !default);
    found.into_iter().next().map(|(_, name)| name)
}

pub fn parse_credential(output: &str) -> Option<(String, String)> {
    let mut user = String::new();
    let mut password = String::new();
    for line in output.lines() {
        match line.split_once('=') {
            Some(("username", v)) => user = v.trim_end_matches('\r').to_owned(),
            Some(("password", v)) => password = v.trim_end_matches('\r').to_owned(),
            _ => {}
        }
    }
    (!password.is_empty()).then_some((user, password))
}

pub fn auth_headers(user: &str, password: &str) -> Vec<String> {
    use base64::Engine as _;
    let basic =
        base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}").as_bytes());
    let mut headers = Vec::new();
    if !user.is_empty() {
        headers.push(format!("Basic {basic}"));
    }
    headers.push(format!("Bearer {password}"));
    headers
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(url: &str) -> (Service, Vec<&'static str>, Kind) {
        let link = parse_link(url).unwrap_or_else(|| panic!("{url}"));
        let parts = link
            .parts
            .iter()
            .map(|p| &*Box::leak(p.clone().into_boxed_str()))
            .collect();
        (link.service, parts, link.kind)
    }

    fn file(reference: &str, path: &str) -> Kind {
        Kind::File {
            reference: reference.into(),
            path: path.into(),
        }
    }

    #[test]
    fn gitlab_links_are_recognized_on_any_host() {
        use Service::GitLab;
        assert_eq!(
            kinds("https://gitlab.com/group/sub/proj/-/issues/12#note_1"),
            (GitLab, vec!["group", "sub", "proj"], Kind::Issue(12))
        );
        assert_eq!(
            kinds("https://gitlab.com/g/p/-/merge_requests/3/diffs"),
            (GitLab, vec!["g", "p"], Kind::Pull(3))
        );
        assert_eq!(
            kinds("https://gitlab.com/g/p/-/work_items/5"),
            (GitLab, vec!["g", "p"], Kind::Issue(5))
        );
        assert_eq!(
            kinds("https://gitlab.com/g/p/-/blob/main/src/a%20b.rs?ref_type=heads"),
            (GitLab, vec!["g", "p"], file("main", "src/a b.rs"))
        );
        assert_eq!(
            kinds("https://gitlab.com/g/p/-/commit/0123abcd"),
            (GitLab, vec!["g", "p"], Kind::Commit("0123abcd".into()))
        );
        assert_eq!(
            kinds("https://gitlab.com/g/p.git"),
            (GitLab, vec!["g", "p"], Kind::Repo)
        );
        assert_eq!(
            kinds("https://gitlab.com/g/p/issues/7"),
            (GitLab, vec!["g", "p"], Kind::Issue(7))
        );
        let link = parse_link("https://git.qzu8r022.example:8443/team/app/-/issues/4").unwrap();
        assert_eq!(link.service, GitLab);
        assert_eq!(link.origin, "https://git.qzu8r022.example:8443");
        assert_eq!(
            kinds("https://gitlab.ij8nrifm.example/team/app"),
            (GitLab, vec!["team", "app"], Kind::Repo)
        );
        assert_eq!(parse_link("https://ij8nrifm.example/team/app"), None);
        assert_eq!(parse_link("https://ij8nrifm.example/a/-/b"), None);
        assert_eq!(parse_link("https://gitlab.com/users/sign_in"), None);
        assert_eq!(parse_link("https://gitlab.com/g/p/-/issues/x"), None);
    }

    #[test]
    fn bitbucket_links_are_recognized() {
        use Service::{Bitbucket, BitbucketServer};
        assert_eq!(
            kinds("https://bitbucket.org/ws/repo/pull-requests/3/diff"),
            (Bitbucket, vec!["ws", "repo"], Kind::Pull(3))
        );
        assert_eq!(
            kinds("https://bitbucket.org/ws/repo/issues/9/title-slug"),
            (Bitbucket, vec!["ws", "repo"], Kind::Issue(9))
        );
        assert_eq!(
            kinds("https://bitbucket.org/ws/repo/src/main/docs/a.md"),
            (Bitbucket, vec!["ws", "repo"], file("main", "docs/a.md"))
        );
        assert_eq!(
            kinds("https://bitbucket.org/ws/repo/commits/abcdef1"),
            (
                Bitbucket,
                vec!["ws", "repo"],
                Kind::Commit("abcdef1".into())
            )
        );
        assert_eq!(
            kinds("https://user@bitbucket.org/ws/repo.git"),
            (Bitbucket, vec!["ws", "repo"], Kind::Repo)
        );
        assert_eq!(parse_link("https://bitbucket.org/account/settings"), None);
        assert_eq!(
            kinds("https://git.ij8nrifm.example/projects/APP/repos/web/pull-requests/12/overview"),
            (BitbucketServer, vec!["APP", "web"], Kind::Pull(12))
        );
        assert_eq!(
            kinds("https://git.ij8nrifm.example/bitbucket/projects/APP/repos/web/browse/src/a.ts?at=refs%2Fheads%2Fdev"),
            (BitbucketServer, vec!["APP", "web"], file("refs/heads/dev", "src/a.ts"))
        );
        let link = parse_link("https://git.ij8nrifm.example/bitbucket/users/qm9z4s7s/repos/notes")
            .unwrap();
        assert_eq!(link.origin, "https://git.ij8nrifm.example/bitbucket");
        assert_eq!(link.parts, ["~qm9z4s7s", "notes"]);
    }

    #[test]
    fn gitea_and_forgejo_links_are_recognized() {
        use Service::Gitea;
        assert_eq!(
            kinds("https://codeberg.org/k8wq2zrt/m3pv7xha/issues/100"),
            (Gitea, vec!["k8wq2zrt", "m3pv7xha"], Kind::Issue(100))
        );
        assert_eq!(
            kinds("https://codeberg.org/o/r"),
            (Gitea, vec!["o", "r"], Kind::Repo)
        );
        assert_eq!(
            kinds("https://git.hi9ytqa4.example/o/r/pulls/8/files"),
            (Gitea, vec!["o", "r"], Kind::Pull(8))
        );
        assert_eq!(
            kinds("https://git.hi9ytqa4.example/o/r/src/branch/main/a/b.go"),
            (Gitea, vec!["o", "r"], file("main", "a/b.go"))
        );
        assert_eq!(
            kinds("https://gitea.com/o/r/commit/abcdef0123"),
            (Gitea, vec!["o", "r"], Kind::Commit("abcdef0123".into()))
        );
        assert_eq!(parse_link("https://codeberg.org/user/login"), None);
        assert_eq!(parse_link("https://github.com/o/r/pulls/1"), None);
    }

    #[test]
    fn azure_devops_links_are_recognized() {
        use Service::Azure;
        assert_eq!(
            kinds("https://dev.azure.com/org/My%20Project/_git/web/pullrequest/42"),
            (Azure, vec!["org", "My Project", "web"], Kind::Pull(42))
        );
        assert_eq!(
            kinds("https://dev.azure.com/org/proj/_workitems/edit/7"),
            (Azure, vec!["org", "proj"], Kind::Issue(7))
        );
        assert_eq!(
            kinds("https://dev.azure.com/org/proj/_git/web?path=%2Fsrc%2Fa.cs&version=GBdev"),
            (Azure, vec!["org", "proj", "web"], file("GBdev", "src/a.cs"))
        );
        assert_eq!(
            kinds("https://org.visualstudio.com/DefaultCollection/proj/_git/web/commit/abcdef12"),
            (
                Azure,
                vec!["org", "proj", "web"],
                Kind::Commit("abcdef12".into())
            )
        );
        assert_eq!(
            kinds("https://dev.azure.com/org/_git/web"),
            (Azure, vec!["org", "web", "web"], Kind::Repo)
        );
        assert_eq!(parse_link("https://dev.azure.com/org/proj/_boards"), None);
    }

    #[test]
    fn subversion_urls_are_recognized() {
        use Service::Svn;
        assert_eq!(
            kinds("svn://svn.ij8nrifm.example/repo/trunk/src/main.c"),
            (
                Svn,
                vec!["repo", "trunk", "src", "main.c"],
                Kind::Path { revision: None }
            )
        );
        let link = parse_link("svn+ssh://qm9z4s7s@host/var/svn/repo/trunk@120").unwrap();
        assert_eq!(link.origin, "svn+ssh://qm9z4s7s@host");
        assert_eq!(
            link.kind,
            Kind::Path {
                revision: Some(120)
            }
        );
        assert_eq!(
            kinds("https://svn.f6tn9yqe.example/repos/c2hw8kdu/r5bx3mjv/trunk/README?p=1900000"),
            (
                Svn,
                vec!["repos", "c2hw8kdu", "r5bx3mjv", "trunk", "README"],
                Kind::Path {
                    revision: Some(1900000)
                }
            )
        );
        assert_eq!(
            kinds("https://ij8nrifm.example/svn/app/trunk"),
            (
                Svn,
                vec!["svn", "app", "trunk"],
                Kind::Path { revision: None }
            )
        );
        assert_eq!(
            parse_link("https://svn.f6tn9yqe.example/viewvc/r5bx3mjv/"),
            None
        );
        let link = parse_link("svn+ssh://me:secret@host/repo").unwrap();
        assert_eq!(link.origin, "svn+ssh://host");
    }

    #[test]
    fn unsafe_or_unknown_urls_are_ignored() {
        for url in [
            "https://gitlab.com/g/../p/-/issues/1",
            "https://gitlab.com/g/p/-/blob/main/../secret",
            "https://gitlab.com/g/p%2F..%2Fx/-/issues/1",
            "https://codeberg.org/o/r/src/branch/main/%00",
            "ftp://gitlab.com/g/p",
            "https://exa mple.com/svn/a",
            "https://ij8nrifm.example/",
            "file:///svn/a",
        ] {
            assert_eq!(parse_link(url), None, "{url}");
        }
    }

    #[test]
    fn urls_round_trip() {
        for url in [
            "https://gitlab.com/g/sub/p",
            "https://gitlab.com/g/p/-/issues/1",
            "https://gitlab.com/g/p/-/merge_requests/2",
            "https://gitlab.com/g/p/-/blob/main/a/b%20c.rs",
            "https://gitlab.com/g/p/-/commit/abcdef1",
            "https://bitbucket.org/ws/r/issues/1",
            "https://bitbucket.org/ws/r/pull-requests/2",
            "https://bitbucket.org/ws/r/src/main/a.md",
            "https://bitbucket.org/ws/r/commits/abcdef1",
            "https://git.ij8nrifm.example/projects/APP/repos/web/pull-requests/3",
            "https://git.ij8nrifm.example/projects/APP/repos/web/browse/a.ts?at=dev",
            "https://codeberg.org/o/r/issues/1",
            "https://codeberg.org/o/r/pulls/2",
            "https://codeberg.org/o/r/src/branch/main/a.go",
            "https://codeberg.org/o/r/commit/abcdef1",
            "https://dev.azure.com/org/My%20Project/_git/web/pullrequest/4",
            "https://dev.azure.com/org/proj/_workitems/edit/5",
            "https://dev.azure.com/org/proj/_git/web?path=%2Fsrc%2Fa.cs&version=GBdev",
            "https://org.visualstudio.com/proj/_git/web/commit/abcdef1",
            "svn://host/repo/trunk/a.c",
            "https://svn.ij8nrifm.example/repo/trunk?p=12",
        ] {
            assert_eq!(parse_link(url).unwrap().url(), url);
        }
    }

    #[test]
    fn links_are_found_inside_japanese_text() {
        let text = "これ https://gitlab.com/g/p/-/issues/3、PR は(https://bitbucket.org/w/r/pull-requests/4)。\
                    同じもの https://gitlab.com/g/p/-/issues/3 と svn://host/repo/trunk と https://github.com/o/r/issues/1。";
        let found: Vec<String> = find_links(text).iter().map(Link::url).collect();
        assert_eq!(
            found,
            [
                "https://gitlab.com/g/p/-/issues/3",
                "https://bitbucket.org/w/r/pull-requests/4",
                "svn://host/repo/trunk",
            ]
        );
        assert!(find_links("リンクなし https://ij8nrifm.example/a/b").is_empty());
    }

    #[test]
    fn labels_are_short() {
        let label = |url: &str| parse_link(url).unwrap().label();
        assert_eq!(label("https://gitlab.com/g/p/-/issues/3"), "g/p#3");
        assert_eq!(label("https://gitlab.com/g/p/-/merge_requests/3"), "g/p!3");
        assert_eq!(label("https://bitbucket.org/w/r/pull-requests/4"), "w/r#4");
        assert_eq!(
            label("https://dev.azure.com/org/proj/_git/web/pullrequest/4"),
            "web!4"
        );
        assert_eq!(
            label("https://dev.azure.com/org/proj/_workitems/edit/9"),
            "proj#9"
        );
        assert_eq!(
            label("https://codeberg.org/o/r/commit/abcdef12345"),
            "o/r@abcdef1"
        );
        assert_eq!(
            label("https://codeberg.org/o/r/src/branch/main/a/b.go"),
            "o/r/b.go"
        );
        assert_eq!(label("svn://host/repo/trunk/a.c@5"), "trunk/a.c@5");
    }

    fn args(spec: &Spec) -> Vec<&str> {
        std::iter::once(spec.program.as_str())
            .chain(spec.args.iter().map(String::as_str))
            .collect()
    }

    #[test]
    fn glab_commands_are_built_without_a_shell() {
        let link = parse_link("https://git.ij8nrifm.example/g/p/-/issues/3").unwrap();
        let specs = link.commands(None);
        assert_eq!(
            args(&specs[0]),
            [
                "glab",
                "issue",
                "view",
                "3",
                "-R",
                "https://git.ij8nrifm.example/g/p",
                "--comments"
            ]
        );
        assert!(specs[0]
            .env
            .contains(&("GITLAB_HOST".into(), "git.ij8nrifm.example".into())));
        assert!(specs[0].env.contains(&("NO_PROMPT".into(), "1".into())));
        let mr = parse_link("https://gitlab.com/g/p/-/merge_requests/2").unwrap();
        assert_eq!(args(&mr.commands(None)[0])[1..3], ["mr", "view"]);
        let file = parse_link("https://gitlab.com/g/sub/p/-/blob/dev/a/b.rs").unwrap();
        assert_eq!(
            args(&file.commands(None)[0]),
            [
                "glab",
                "api",
                "--hostname",
                "gitlab.com",
                "projects/g%2Fsub%2Fp/repository/files/a%2Fb.rs/raw?ref=dev"
            ]
        );
        assert_eq!(
            parse_link("https://gitlab.com/g/p/-/issues/3")
                .unwrap()
                .public_requests(),
            [
                "https://gitlab.com/api/v4/projects/g%2Fp/issues/3",
                "https://gitlab.com/api/v4/projects/g%2Fp/issues/3/notes?sort=desc&per_page=100"
            ]
        );
    }

    #[test]
    fn tea_uses_the_login_for_the_host() {
        let link = parse_link("https://codeberg.org/o/r/issues/5").unwrap();
        let list = link.login_command().unwrap();
        assert_eq!(args(&list), ["tea", "logins", "list", "--output", "json"]);
        let output = r#"[
            {"name":"work","url":"https://gitea.ij8nrifm.example","ssh_host":"","user":"k","default":"true"},
            {"name":"cb","url":"https://codeberg.org","ssh_host":"","user":"k","default":"false"},
            {"name":"cb2","url":"https://codeberg.org/","ssh_host":"","user":"k2","default":"true"}
        ]"#;
        assert_eq!(parse_tea_login(output, &link), Some("cb2".into()));
        assert_eq!(parse_tea_login("[]", &link), None);
        assert_eq!(parse_tea_login("not json", &link), None);
        assert!(link.commands(None).is_empty());
        assert_eq!(
            args(&link.commands(Some("cb"))[0]),
            [
                "tea",
                "issues",
                "5",
                "--repo",
                "o/r",
                "--login",
                "cb",
                "--comments"
            ]
        );
        let file = parse_link("https://codeberg.org/o/r/src/branch/main/a%20b/c.go").unwrap();
        assert_eq!(
            args(&file.commands(Some("cb"))[0]),
            [
                "tea",
                "api",
                "--login",
                "cb",
                "repos/o/r/raw/a%20b/c.go?ref=main"
            ]
        );
        assert_eq!(
            link.public_requests()[0],
            "https://codeberg.org/api/v1/repos/o/r/issues/5"
        );
    }

    #[test]
    fn az_commands_name_the_organization_and_project() {
        let pr =
            parse_link("https://dev.azure.com/org/My%20Project/_git/web/pullrequest/42").unwrap();
        let specs = pr.commands(None);
        let tail = [
            "--org",
            "https://dev.azure.com/org",
            "--output",
            "json",
            "--only-show-errors",
        ];
        let mut show = vec!["az", "repos", "pr", "show", "--id", "42"];
        show.extend(tail);
        assert_eq!(args(&specs[0]), show);
        let mut threads = vec![
            "az",
            "devops",
            "invoke",
            "--area",
            "git",
            "--resource",
            "pullRequestThreads",
            "--route-parameters",
            "project=My Project",
            "repositoryId=web",
            "pullRequestId=42",
            "--api-version",
            "7.1",
        ];
        threads.extend(tail);
        assert_eq!(args(&specs[1]), threads);
        assert!(specs[0]
            .env
            .contains(&("AZURE_EXTENSION_USE_DYNAMIC_INSTALL".into(), "no".into())));
        let item = parse_link("https://org.visualstudio.com/proj/_workitems/edit/7").unwrap();
        assert_eq!(
            args(&item.commands(None)[0]),
            [
                "az",
                "boards",
                "work-item",
                "show",
                "--id",
                "7",
                "--org",
                "https://org.visualstudio.com",
                "--output",
                "json",
                "--only-show-errors"
            ]
        );
        let file =
            parse_link("https://dev.azure.com/org/proj/_git/web?path=/a.cs&version=GTv1").unwrap();
        let file = file.commands(None);
        let file = args(&file[0]);
        assert!(file.contains(&"path=/a.cs"));
        assert!(file.contains(&"versionDescriptor.version=v1"));
        assert!(file.contains(&"versionDescriptor.versionType=tag"));
    }

    #[test]
    fn svn_reads_files_and_folders_without_prompting() {
        let file = parse_link("svn://host/repo/trunk/a.c@5").unwrap();
        let specs: Vec<Vec<String>> = file
            .commands(None)
            .iter()
            .map(|s| args(s).iter().map(|a| a.to_string()).collect())
            .collect();
        assert_eq!(
            specs,
            [
                vec![
                    "svn",
                    "info",
                    "--non-interactive",
                    "svn://host/repo/trunk/a.c@5"
                ],
                vec![
                    "svn",
                    "cat",
                    "--non-interactive",
                    "svn://host/repo/trunk/a.c@5"
                ],
                vec![
                    "svn",
                    "log",
                    "--non-interactive",
                    "-l",
                    "10",
                    "svn://host/repo/trunk/a.c@5"
                ],
            ]
        );
        let folder = parse_link("https://svn.ij8nrifm.example/repo/trunk").unwrap();
        assert_eq!(folder.commands(None)[1].args[0], "list");
        let at = parse_link("svn://host/repo/a%40b.txt").unwrap();
        assert_eq!(at.commands(None)[0].args[2], "svn://host/repo/a%40b.txt");
    }

    #[test]
    fn bitbucket_reads_the_api_with_the_git_credential() {
        let pr = parse_link("https://bitbucket.org/ws/r/pull-requests/4").unwrap();
        let fill = pr.login_command().unwrap();
        assert_eq!(
            args(&fill),
            ["git", "-c", "core.askPass=", "credential", "fill"]
        );
        assert_eq!(
            fill.stdin.as_deref(),
            Some("protocol=https\nhost=bitbucket.org\n\n")
        );
        assert!(fill
            .env
            .contains(&("GIT_TERMINAL_PROMPT".into(), "0".into())));
        assert!(fill
            .env
            .contains(&("GCM_INTERACTIVE".into(), "never".into())));
        assert!(pr.commands(None).is_empty());
        assert_eq!(
            pr.api_requests(),
            [
                "https://api.bitbucket.org/2.0/repositories/ws/r/pullrequests/4",
                "https://api.bitbucket.org/2.0/repositories/ws/r/pullrequests/4/comments?pagelen=100&sort=-created_on"
            ]
        );
        let server =
            parse_link("https://git.ij8nrifm.example:7990/projects/APP/repos/web/pull-requests/3")
                .unwrap();
        assert_eq!(
            server.login_command().unwrap().stdin.as_deref(),
            Some("protocol=https\nhost=git.ij8nrifm.example:7990\n\n")
        );
        assert_eq!(
            server.api_requests()[0],
            "https://git.ij8nrifm.example:7990/rest/api/1.0/projects/APP/repos/web/pull-requests/3"
        );
        assert_eq!(
            parse_credential("protocol=https\nhost=bitbucket.org\nusername=k\npassword=tok\n"),
            Some(("k".into(), "tok".into()))
        );
        assert_eq!(parse_credential("protocol=https\n"), None);
        let headers = auth_headers("k", "tok");
        assert_eq!(headers, ["Basic azp0b2s=", "Bearer tok"]);
        assert_eq!(auth_headers("", "tok"), ["Bearer tok"]);
    }

    #[test]
    fn api_responses_become_readable_text() {
        let pr = parse_link("https://bitbucket.org/ws/r/pull-requests/4").unwrap();
        let text = pr.format_responses(&[
            r#"{"title":"れは","state":"OPEN","author":{"display_name":"Qm9z4S7s"},"description":"本文"}"#.into(),
            r#"{"values":[{"user":{"display_name":"Quiwsfox"},"created_on":"2026-11-30T02:00:00Z","content":{"raw":"時は何"}},
                {"user":{"display_name":"Hiuc3lgt"},"created_on":"2026-11-30T01:00:00Z","content":{"raw":"いいね"}}]}"#.into(),
        ]);
        assert_eq!(
            text,
            "title: れは\nstate: OPEN\nauthor: Qm9z4S7s\n\n本文\n\n--- Hiuc3lgt (2026-11-30T01:00:00Z)\nいいね\n\n--- Quiwsfox (2026-11-30T02:00:00Z)\n時は何"
        );
        let issue = parse_link("https://gitlab.com/g/p/-/issues/1").unwrap();
        let text = issue.format_responses(&[
            r#"{"title":"ある吾","state":"opened","author":{"username":"k"},"description":"起動で"}"#.into(),
            r#"[{"system":true,"author":{"username":"k"},"created_at":"t","body":"added label"},
                {"system":false,"author":{"username":"b"},"created_at":"t2","body":"に載せら"}]"#.into(),
        ]);
        assert!(text.starts_with("title: ある吾\nstate: opened\nauthor: k\n\n起動で"));
        assert!(text.contains("--- b (t2)\nに載せら"));
        assert!(!text.contains("added label"));
        let file = parse_link("https://bitbucket.org/ws/r/src/main/a.json").unwrap();
        assert_eq!(file.format_responses(&["{\"a\":1}".into()]), "{\"a\":1}");
    }

    fn link(url: &str) -> Link {
        parse_link(url).unwrap_or_else(|| panic!("{url}"))
    }

    fn all_args(link: &Link, login: Option<&str>) -> Vec<Vec<String>> {
        link.commands(login)
            .iter()
            .map(|s| args(s).iter().map(|a| a.to_string()).collect())
            .collect()
    }

    #[test]
    fn every_service_has_a_name_and_a_command_line_tool() {
        let rows: Vec<(&str, &str)> = [
            Service::GitLab,
            Service::Bitbucket,
            Service::BitbucketServer,
            Service::Gitea,
            Service::Azure,
            Service::Svn,
        ]
        .iter()
        .map(|s| (s.name(), s.cli()))
        .collect();
        assert_eq!(
            rows,
            [
                ("GitLab", "glab"),
                ("Bitbucket", "git"),
                ("Bitbucket Data Center", "git"),
                ("Gitea / Forgejo", "tea"),
                ("Azure DevOps", "az"),
                ("Subversion", "svn"),
            ]
        );
    }

    #[test]
    fn glab_views_a_project_and_reads_a_commit_diff() {
        assert_eq!(
            all_args(&link("https://gitlab.v8rm3kqz.example/x4bn/q9cz"), None),
            [vec![
                "glab",
                "repo",
                "view",
                "https://gitlab.v8rm3kqz.example/x4bn/q9cz"
            ]]
        );
        assert_eq!(
            all_args(
                &link("https://gitlab.v8rm3kqz.example/x4bn/q9cz/-/commit/abcdef1"),
                None
            ),
            [vec![
                "glab",
                "api",
                "--hostname",
                "gitlab.v8rm3kqz.example",
                "projects/x4bn%2Fq9cz/repository/commits/abcdef1/diff"
            ]]
        );
    }

    #[test]
    fn tea_reads_pulls_repositories_and_commits() {
        let login = Some("w3cn");
        assert_eq!(
            all_args(
                &link("https://gitea.h2pw6tne.example/f6jd/u1ks/pulls/2"),
                login
            ),
            [vec![
                "tea",
                "pulls",
                "2",
                "--repo",
                "f6jd/u1ks",
                "--login",
                "w3cn",
                "--comments"
            ]]
        );
        assert_eq!(
            all_args(&link("https://gitea.h2pw6tne.example/f6jd/u1ks"), login),
            [vec!["tea", "api", "--login", "w3cn", "repos/f6jd/u1ks"]]
        );
        assert_eq!(
            all_args(
                &link("https://gitea.h2pw6tne.example/f6jd/u1ks/commit/abcdef1"),
                login
            ),
            [vec![
                "tea",
                "api",
                "--login",
                "w3cn",
                "repos/f6jd/u1ks/git/commits/abcdef1.diff"
            ]]
        );
    }

    #[test]
    fn az_shows_a_repository_and_invokes_the_api_for_commits_and_files() {
        let tail = [
            "--org",
            "https://dev.azure.com/n7cy",
            "--output",
            "json",
            "--only-show-errors",
        ];
        let with_tail = |head: &[&str]| -> Vec<String> {
            head.iter()
                .chain(tail.iter())
                .map(|a| a.to_string())
                .collect()
        };
        assert_eq!(
            all_args(&link("https://dev.azure.com/n7cy/k0lx/_git/b3rg"), None),
            [with_tail(&[
                "az",
                "repos",
                "show",
                "--repository",
                "b3rg",
                "--project",
                "k0lx"
            ])]
        );
        assert_eq!(
            all_args(
                &link("https://dev.azure.com/n7cy/k0lx/_git/b3rg/commit/abcdef1"),
                None
            ),
            [with_tail(&[
                "az",
                "devops",
                "invoke",
                "--area",
                "git",
                "--resource",
                "commits",
                "--route-parameters",
                "project=k0lx",
                "repositoryId=b3rg",
                "commitId=abcdef1",
                "--api-version",
                "7.1"
            ])]
        );
        let file = all_args(
            &link("https://dev.azure.com/n7cy/k0lx/_git/b3rg?path=%2Fa.cs&version=GCabcdef1"),
            None,
        );
        assert!(file[0].contains(&"versionDescriptor.version=abcdef1".to_owned()));
        assert!(file[0].contains(&"versionDescriptor.versionType=commit".to_owned()));
    }

    #[test]
    fn bitbucket_cloud_requests_cover_repositories_files_and_commits() {
        let base = "https://api.bitbucket.org/2.0/repositories/t5vm/e2ho";
        assert_eq!(
            link("https://bitbucket.org/t5vm/e2ho").api_requests(),
            [base]
        );
        assert_eq!(
            link("https://bitbucket.org/t5vm/e2ho/issues/1").api_requests(),
            [
                format!("{base}/issues/1"),
                format!("{base}/issues/1/comments?pagelen=100&sort=-created_on"),
            ]
        );
        assert_eq!(
            link("https://bitbucket.org/t5vm/e2ho/src/main/a.md").api_requests(),
            [format!("{base}/src/main/a.md")]
        );
        assert_eq!(
            link("https://bitbucket.org/t5vm/e2ho/commits/abcdef1").api_requests(),
            [format!("{base}/diff/abcdef1")]
        );
    }

    #[test]
    fn bitbucket_data_center_requests_cover_repositories_files_and_commits() {
        let origin = "https://git.ij8nrifm.example";
        let base = format!("{origin}/rest/api/1.0/projects/Z8QF/repos/w4tj");
        assert_eq!(
            link("https://git.ij8nrifm.example/projects/Z8QF/repos/w4tj").api_requests(),
            [base.as_str()]
        );
        assert_eq!(
            link("https://git.ij8nrifm.example/projects/Z8QF/repos/w4tj/browse/a.ts?at=dev")
                .api_requests(),
            [format!("{origin}/projects/Z8QF/repos/w4tj/raw/a.ts?at=dev")]
        );
        assert_eq!(
            link("https://git.ij8nrifm.example/projects/Z8QF/repos/w4tj/browse/a.ts")
                .api_requests(),
            [format!("{origin}/projects/Z8QF/repos/w4tj/raw/a.ts")]
        );
        let commit = link("https://git.ij8nrifm.example/projects/Z8QF/repos/w4tj/commits/abcdef1");
        assert_eq!(
            commit.api_requests(),
            [
                format!("{base}/commits/abcdef1"),
                format!("{base}/commits/abcdef1/diff?contextLines=3"),
            ]
        );
        assert_eq!(
            commit.url(),
            "https://git.ij8nrifm.example/projects/Z8QF/repos/w4tj/commits/abcdef1"
        );
        assert_eq!(commit.public_requests(), commit.api_requests());
    }

    #[test]
    fn public_gitlab_and_gitea_pages_are_read_from_their_api() {
        let gl = "https://gitlab.v8rm3kqz.example/api/v4/projects/x4bn%2Fq9cz";
        assert_eq!(
            link("https://gitlab.v8rm3kqz.example/x4bn/q9cz").public_requests(),
            [gl]
        );
        assert_eq!(
            link("https://gitlab.v8rm3kqz.example/x4bn/q9cz/-/merge_requests/2").public_requests(),
            [
                format!("{gl}/merge_requests/2"),
                format!("{gl}/merge_requests/2/notes?sort=desc&per_page=100"),
            ]
        );
        assert_eq!(
            link("https://gitlab.v8rm3kqz.example/x4bn/q9cz/-/blob/main/a/b.rs").public_requests(),
            [format!("{gl}/repository/files/a%2Fb.rs/raw?ref=main")]
        );
        assert_eq!(
            link("https://gitlab.v8rm3kqz.example/x4bn/q9cz/-/commit/abcdef1").public_requests(),
            [format!("{gl}/repository/commits/abcdef1/diff")]
        );
        let gt = "https://gitea.h2pw6tne.example/api/v1/repos/f6jd/u1ks";
        assert_eq!(
            link("https://gitea.h2pw6tne.example/f6jd/u1ks").public_requests(),
            [gt]
        );
        assert_eq!(
            link("https://gitea.h2pw6tne.example/f6jd/u1ks/pulls/2").public_requests(),
            [format!("{gt}/pulls/2"), format!("{gt}/issues/2/comments")]
        );
        assert_eq!(
            link("https://gitea.h2pw6tne.example/f6jd/u1ks/src/branch/main/a.go").public_requests(),
            [format!("{gt}/raw/a.go?ref=main")]
        );
        assert_eq!(
            link("https://gitea.h2pw6tne.example/f6jd/u1ks/commit/abcdef1").public_requests(),
            [format!("{gt}/git/commits/abcdef1.diff")]
        );
        assert!(link("https://dev.azure.com/n7cy/k0lx/_git/b3rg")
            .public_requests()
            .is_empty());
        assert_eq!(
            link("https://bitbucket.org/t5vm/e2ho").public_requests(),
            link("https://bitbucket.org/t5vm/e2ho").api_requests()
        );
    }

    #[test]
    fn gitea_and_bitbucket_issue_replies_become_readable_text() {
        let gitea = link("https://gitea.h2pw6tne.example/f6jd/u1ks/issues/1").format_responses(&[
            r#"{"title":"くとそれ","state":"open","user":{"login":"j2"},"body":"のは時"}"#.into(),
            r#"[{"user":{"login":"k5"},"created_at":"t1","body":"はまだ"}]"#.into(),
        ]);
        assert_eq!(
            gitea,
            "title: くとそれ\nstate: open\nauthor: j2\n\nのは時\n\n--- k5 (t1)\nはまだ"
        );
        let issue = link("https://bitbucket.org/t5vm/e2ho/issues/1").format_responses(&[
            r#"{"title":"何だか","state":"new","reporter":{"display_name":"m8"},"content":{"raw":"捕え"}}"#.into(),
        ]);
        assert_eq!(issue, "title: 何だか\nstate: new\nauthor: m8\n\n捕え");
    }

    #[test]
    fn bitbucket_data_center_pull_replies_keep_only_comments() {
        let pr = link("https://git.ij8nrifm.example/projects/Z8QF/repos/w4tj/pull-requests/3");
        let text = pr.format_responses(&[
            r#"{"title":"という考もなかった","state":"OPEN","author":{"user":{"displayName":"p4"}},"description":"間という"}"#.into(),
            r#"{"values":[
                {"action":"APPROVED","user":{"displayName":"r7"},"createdDate":2},
                {"action":"COMMENTED","user":{"displayName":"r7"},"createdDate":1,"comment":{"text":"しその当時"}}
            ]}"#.into(),
        ]);
        assert_eq!(
            text,
            "title: という考もなかった\nstate: OPEN\nauthor: p4\n\n間という\n\n--- r7 (1)\nしその当時"
        );
    }
}
