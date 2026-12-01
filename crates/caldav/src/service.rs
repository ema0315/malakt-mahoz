//! アカウントの種類（CalDAV のサーバーか、ほかのサービスか）と、それぞれのつなぎ方。
//!
//! 種類はアカウントの URL で見分ける。Notion と ClickUp は API の URL、Redmine と Backlog は `redmine+`・`backlog+`
//! を前に付けたサーバーの URL（`redmine+https://redmine.example.com/`）。Slack は同期するリストの ID を付けた
//! `https://slack.com/api/?lists=F…`。

use crate::http::{Discovery, Http};
use crate::{backlog, clickup, notion, redmine, slack, Server};

/// アカウントの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    CalDav,
    Notion,
    Redmine,
    Backlog,
    ClickUp,
    Slack,
}

impl Kind {
    /// CalDAV でないもの。
    pub const SERVICES: [Kind; 5] = [
        Kind::Notion,
        Kind::Redmine,
        Kind::Backlog,
        Kind::ClickUp,
        Kind::Slack,
    ];

    pub fn of(url: &str) -> Kind {
        if notion::is_notion(url) {
            Kind::Notion
        } else if redmine::is_redmine(url) {
            Kind::Redmine
        } else if backlog::is_backlog(url) {
            Kind::Backlog
        } else if clickup::is_clickup(url) {
            Kind::ClickUp
        } else if slack::is_slack(url) {
            Kind::Slack
        } else {
            Kind::CalDav
        }
    }

    /// 画面に出す名前。
    pub fn name(self) -> &'static str {
        match self {
            Kind::CalDav => "CalDAV",
            Kind::Notion => "Notion",
            Kind::Redmine => "Redmine",
            Kind::Backlog => "Backlog",
            Kind::ClickUp => "ClickUp",
            Kind::Slack => "Slack",
        }
    }

    /// 変更元の記録に使う印（`notion` など）。
    pub fn tag(self) -> &'static str {
        match self {
            Kind::CalDav => "caldav",
            Kind::Notion => "notion",
            Kind::Redmine => "redmine",
            Kind::Backlog => "backlog",
            Kind::ClickUp => "clickup",
            Kind::Slack => "slack",
        }
    }

    pub fn from_tag(tag: &str) -> Option<Kind> {
        Kind::SERVICES.into_iter().find(|k| k.tag() == tag)
    }
}

/// アカウントを調べる（URL、ユーザー名、パスワードかトークン）。Slack はトークンを使わない（Slack CLI が持つ）。
pub fn discover(url: &str, user: &str, password: &str) -> Result<Discovery, String> {
    match Kind::of(url) {
        Kind::Notion => notion::discover(&mut notion::api(password)),
        Kind::Redmine => redmine::discover(url, &mut redmine::api(url, password)),
        Kind::Backlog => backlog::discover(url, &mut backlog::api(url, password)),
        Kind::ClickUp => clickup::discover(&mut clickup::api(password)),
        Kind::Slack => slack::discover_installed(url),
        Kind::CalDav => Http::discover(url, user, password),
    }
}

/// 調べたアカウントにつなぐ。
pub fn connect(base: &str, user: &str, password: &str) -> Box<dyn Server + Send> {
    match Kind::of(base) {
        Kind::Notion => Box::new(notion::connect(password)),
        Kind::Redmine => Box::new(redmine::connect(base, password)),
        Kind::Backlog => Box::new(backlog::connect(base, password)),
        Kind::ClickUp => Box::new(clickup::connect(password)),
        Kind::Slack => Box::new(slack::connect(base)),
        Kind::CalDav => Box::new(Http::new(base, user, password)),
    }
}
