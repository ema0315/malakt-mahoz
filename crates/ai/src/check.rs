use malakt_words::{mark, tell};
use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;

use malakt_core::{now_ms, view, Store};

use crate::watch::Snapshot;
use crate::watched::{Round, Watch, Watched};

#[cfg(feature = "desktop")]
mod commands;
#[cfg(feature = "desktop")]
pub use commands::{me_here, read_by, read_here, Commands, Ran};

pub const PLACE: &str = "定期チェック（ユーザーは画面を見ていないことがあります）";

pub const NO_GH: &str = mark!(
    "gh コマンドが見つかりませんでした。GitHub CLI を入れて、gh auth login でログインしてください"
);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missed {
    NoGh,
    Link(String),
}

pub trait Desk {
    fn store<T>(
        &mut self,
        work: impl FnOnce(&mut Store) -> Result<T, String>,
    ) -> impl Future<Output = Result<T, String>>;

    fn read(&mut self, link: &Watched) -> impl Future<Output = Result<Snapshot, Missed>>;

    fn me(&mut self) -> impl Future<Output = Option<String>>;

    fn ask(
        &mut self,
        round: &Round,
        status: &str,
        message: String,
    ) -> impl Future<Output = Result<(), String>>;
}

fn label() -> String {
    view::format_datetime(now_ms()).chars().skip(5).collect()
}

pub async fn check(desk: &mut impl Desk, last: Option<i64>) -> Result<String, String> {
    let begin = |store: &mut Store| {
        let watch = Watch::read(store, true).map_err(|e| e.to_string())?;
        Ok((Round::begin(store, last)?, watch.instruction))
    };
    let (mut round, instruction) = desk.store(begin).await?;
    let targets = round.targets.clone();
    let on_github = |(link, _): &(Watched, _)| matches!(link, Watched::GitHub(_));
    let only_github = targets.iter().all(on_github);
    let mut no_gh = false;
    for target in &targets {
        let read = match &target.0 {
            Watched::GitHub(_) if no_gh => Err(Missed::NoGh),
            link => desk.read(link).await,
        };
        let read = match read {
            Err(Missed::NoGh) if only_github => return Err(tell(NO_GH).into()),
            Err(Missed::NoGh) => {
                no_gh = true;
                Err(tell(NO_GH).to_owned())
            }
            Err(Missed::Link(error)) => Err(error),
            Ok(snapshot) => Ok(snapshot),
        };
        round.told(target, read);
    }
    desk.store(|store| round.keep_unhandled(store)).await?;
    let status = round.status(&label());
    if round.urls().is_empty() {
        return Ok(status);
    }
    let me = desk.me().await;
    if let Some(message) = round.message(me.as_deref(), &instruction) {
        desk.ask(&round, &status, message).await?;
        desk.store(|store| round.keep(store)).await?;
    }
    Ok(status)
}

struct Sleeper(Thread);

impl Wake for Sleeper {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

pub fn wait<T>(work: impl Future<Output = T>) -> T {
    let mut work = pin!(work);
    let waker = Waker::from(Arc::new(Sleeper(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    loop {
        match work.as_mut().poll(&mut cx) {
            Poll::Ready(done) => return done,
            Poll::Pending => std::thread::park(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::watch::Activity;
    use malakt_core::TaskDraft;

    const GITHUB: &str = "https://github.com/q7xk2m/t4hz9w/pull/7";
    const GITLAB: &str = "https://gitlab.com/h8mk45/w4n9zt/-/issues/3";

    struct Fake {
        store: Store,
        at: &'static str,
        gh: bool,
        asked: Vec<String>,
        answers: bool,
    }

    impl Fake {
        fn new(urls: &[&str]) -> Self {
            let mut store = Store::open_in_memory().unwrap();
            let mut draft = TaskDraft::titled("w4n9zt");
            draft.urls = urls.iter().map(|url| (*url).to_owned()).collect();
            store.create_task(None, &draft).unwrap();
            Self {
                store,
                at: "2026-11-25T02:00:00Z",
                gh: true,
                asked: Vec::new(),
                answers: true,
            }
        }
    }

    impl Desk for Fake {
        async fn store<T>(
            &mut self,
            work: impl FnOnce(&mut Store) -> Result<T, String>,
        ) -> Result<T, String> {
            work(&mut self.store)
        }

        async fn read(&mut self, link: &Watched) -> Result<Snapshot, Missed> {
            if !self.gh && matches!(link, Watched::GitHub(_)) {
                return Err(Missed::NoGh);
            }
            Ok(Snapshot {
                title: "k3vn8rtc".into(),
                state: "オープン".into(),
                events: vec![Activity {
                    at: self.at.into(),
                    who: "h3nd8wzr".into(),
                    what: "コメント".into(),
                    body: "名前はまだ無い。".into(),
                }],
            })
        }

        async fn me(&mut self) -> Option<String> {
            Some("h3nd8wzr".into())
        }

        async fn ask(&mut self, _: &Round, _: &str, message: String) -> Result<(), String> {
            self.asked.push(message);
            self.answers.then_some(()).ok_or("p2syj7".into())
        }
    }

    #[test]
    fn progress_is_asked_until_the_bot_has_answered() {
        let mut desk = Fake::new(&[GITHUB]);
        wait(check(&mut desk, None)).unwrap();
        assert!(desk.asked.is_empty());
        desk.at = "2026-11-25T03:00:00Z";
        desk.answers = false;
        assert_eq!(wait(check(&mut desk, None)), Err("p2syj7".into()));
        desk.answers = true;
        let status = wait(check(&mut desk, None)).unwrap();
        assert!(status.contains("リンク 1 件中、進展 1 件"), "{status}");
        wait(check(&mut desk, None)).unwrap();
        assert_eq!(desk.asked.len(), 2);
        assert!(desk.asked[1].contains("自分（@h3nd8wzr）"));
    }

    #[test]
    fn a_missing_gh_ends_the_check_only_when_every_link_needs_it() {
        let mut desk = Fake::new(&[GITHUB]);
        desk.gh = false;
        assert_eq!(wait(check(&mut desk, None)), Err(NO_GH.into()));
        let mut desk = Fake::new(&[GITHUB, GITLAB]);
        desk.gh = false;
        let status = wait(check(&mut desk, None)).unwrap();
        assert!(status.contains("リンク 2 件中") && status.contains(NO_GH));
    }

    #[test]
    fn the_label_of_a_check_is_the_date_and_time_without_the_year() {
        let label = label();
        assert_eq!(label.len(), 11);
        assert_eq!((&label[2..3], &label[5..6], &label[8..9]), ("/", " ", ":"));
    }
}
