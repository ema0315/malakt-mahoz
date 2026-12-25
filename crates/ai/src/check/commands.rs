use std::future::Future;
use std::io::{Error, ErrorKind, Result as Io};

use super::{wait, Missed};
use crate::shell::{self, Spec};
use crate::watch::{self, Snapshot};
use crate::watched::Watched;
use crate::{clip_tail, fault, forge, github, http};

pub struct Ran {
    pub code: Option<i32>,
    pub stdout: String,
    pub all: String,
}

pub trait Commands {
    fn gh(&self, link: &github::Link) -> Vec<Spec> {
        watch::commands(link)
    }

    fn login(&self, link: &forge::Link) -> Option<Spec> {
        link.login_command()
    }

    fn forge(&self, link: &forge::Link, login: Option<&str>) -> Vec<Spec> {
        link.watch_commands(login)
    }

    fn quiet(&mut self, spec: Spec) -> impl Future<Output = Option<String>>;

    fn run(&mut self, spec: Spec) -> impl Future<Output = Io<Ran>>;

    fn bodies(
        &mut self,
        link: &forge::Link,
        urls: Vec<String>,
        credential: Option<(String, String)>,
    ) -> impl Future<Output = Result<Vec<String>, String>>;
}

fn output(program: &str, ran: Ran) -> Result<String, String> {
    if ran.code == Some(0) {
        return Ok(ran.stdout);
    }
    let code = ran.code.map_or("なし".to_owned(), |code| code.to_string());
    Err(fault(
        &format!("{program} が失敗しました。"),
        format!("終了コード {code}\n{}", clip_tail(ran.all.trim(), 500)),
    ))
}

fn unstarted(program: &str, error: Error) -> String {
    fault(&format!("{program} を起動できませんでした。"), error)
}

pub async fn read_by(by: &mut impl Commands, link: &Watched) -> Result<Snapshot, Missed> {
    match link {
        Watched::GitHub(link) => read_github(by, link).await,
        Watched::Forge(link) => read_forge(by, link).await.map_err(Missed::Link),
    }
}

async fn read_github(by: &mut impl Commands, link: &github::Link) -> Result<Snapshot, Missed> {
    let mut outputs = Vec::new();
    for spec in by.gh(link) {
        let program = spec.display.clone();
        match by.run(spec).await {
            Ok(ran) => outputs.push(output("gh", ran).map_err(Missed::Link)?),
            Err(e) if e.kind() == ErrorKind::NotFound => return Err(Missed::NoGh),
            Err(e) => return Err(Missed::Link(unstarted(&program, e))),
        }
    }
    watch::read(link, &outputs).map_err(Missed::Link)
}

async fn read_forge(by: &mut impl Commands, link: &forge::Link) -> Result<Snapshot, String> {
    use forge::Service::{Bitbucket, BitbucketServer, Gitea};
    let cli = link.service.cli();
    let said = match by.login(link) {
        Some(spec) => by.quiet(spec).await,
        None => None,
    };
    let said = said.as_deref();
    let (credential, login) = match link.service {
        Bitbucket | BitbucketServer => (said.and_then(forge::parse_credential), None),
        Gitea => (None, said.and_then(|out| forge::parse_tea_login(out, link))),
        _ => (None, None),
    };
    let specs = by.forge(link, login.as_deref());
    if specs.is_empty() {
        let bodies = by.bodies(link, link.watch_requests(), credential).await?;
        return link.watch_snapshot(&bodies);
    }
    let mut outputs = Vec::new();
    for spec in specs {
        match by.run(spec).await {
            Ok(ran) => outputs.push(output(cli, ran)?),
            Err(e) if outputs.is_empty() && e.kind() == ErrorKind::NotFound => {
                let urls = link.watch_requests();
                if urls.is_empty() {
                    return Err(format!("{cli} コマンドが見つかりませんでした"));
                }
                let bodies = by.bodies(link, urls, None).await.map_err(|e| {
                    format!("{cli} コマンドがなく、公開の API も読めませんでした: {e}")
                })?;
                return link.watch_snapshot(&bodies);
            }
            Err(e) => return Err(unstarted(cli, e)),
        }
    }
    link.watch_snapshot(&outputs)
}

struct Here;

impl Commands for Here {
    async fn quiet(&mut self, spec: Spec) -> Option<String> {
        shell::quiet_stdout(&spec)
    }

    async fn run(&mut self, spec: Spec) -> Io<Ran> {
        let (code, stdout, all) = shell::run(&spec)?;
        Ok(Ran { code, stdout, all })
    }

    async fn bodies(
        &mut self,
        link: &forge::Link,
        urls: Vec<String>,
        credential: Option<(String, String)>,
    ) -> Result<Vec<String>, String> {
        link.bodies(&urls, credential, &http::get_text)
    }
}

pub fn read_here(link: &Watched) -> Result<Snapshot, Missed> {
    wait(read_by(&mut Here, link))
}

pub fn me_here() -> Option<String> {
    github::read_login(&github::whoami(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watched::Watched;

    struct Fake {
        runs: Vec<Io<Ran>>,
        fetched: Vec<String>,
    }

    impl Commands for Fake {
        async fn quiet(&mut self, _: Spec) -> Option<String> {
            None
        }

        async fn run(&mut self, _: Spec) -> Io<Ran> {
            self.runs.remove(0)
        }

        async fn bodies(
            &mut self,
            _: &forge::Link,
            urls: Vec<String>,
            _: Option<(String, String)>,
        ) -> Result<Vec<String>, String> {
            self.fetched = urls;
            Err("p2syj7".into())
        }
    }

    fn github() -> Watched {
        let link = github::parse_link("https://github.com/q7xk2m/t4hz9w/issues/3");
        Watched::GitHub(link.unwrap())
    }

    fn read(link: &Watched, run: Io<Ran>) -> (Result<Snapshot, Missed>, Vec<String>) {
        let mut by = Fake {
            runs: vec![run],
            fetched: Vec::new(),
        };
        (wait(read_by(&mut by, link)), by.fetched)
    }

    fn ran(code: i32, text: &str) -> Io<Ran> {
        Ok(Ran {
            code: Some(code),
            stdout: text.into(),
            all: text.into(),
        })
    }

    #[test]
    fn a_link_is_read_from_what_gh_says() {
        let said = r#"{"title":"j8t4ms","state":"OPEN","comments":[]}"#;
        assert_eq!(read(&github(), ran(0, said)).0.unwrap().title, "j8t4ms");
        let Err(Missed::Link(why)) = read(&github(), ran(4, "m5zx82")).0 else {
            panic!()
        };
        assert_eq!(why, "gh が失敗しました。\n終了コード 4\nm5zx82");
        let missing = Err(ErrorKind::NotFound.into());
        assert_eq!(read(&github(), missing).0, Err(Missed::NoGh));
    }

    #[test]
    fn a_link_of_another_service_is_read_from_its_public_api_without_the_command() {
        let link = forge::parse_link("https://gitlab.com/h8mk45/w4n9zt/-/issues/3").unwrap();
        let requests = link.watch_requests();
        let (read, fetched) = read(&Watched::Forge(link), Err(ErrorKind::NotFound.into()));
        assert_eq!(fetched, requests);
        let Err(Missed::Link(why)) = read else {
            panic!()
        };
        assert!(why.ends_with("公開の API も読めませんでした: p2syj7"));
    }

    #[test]
    fn gh_that_cannot_be_started_for_another_reason_is_not_told_as_missing() {
        let denied = Err(ErrorKind::PermissionDenied.into());
        assert!(matches!(read(&github(), denied).0, Err(Missed::Link(_))));
    }

    #[test]
    fn a_service_without_a_public_api_to_ask_gives_no_bodies() {
        let link = forge::parse_link("https://gitlab.com/h8mk45/w4n9zt/-/issues/3").unwrap();
        assert!(wait(Here.bodies(&link, Vec::new(), None)).is_err());
    }
}
