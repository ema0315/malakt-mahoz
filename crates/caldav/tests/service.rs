use malakt_caldav::service::Kind;
use malakt_caldav::{backlog, clickup, notion, redmine, slack};

#[test]
fn each_service_is_known_from_its_address() {
    assert_eq!(Kind::of(notion::BASE), Kind::Notion);
    assert_eq!(Kind::of(clickup::BASE), Kind::ClickUp);
    assert_eq!(
        Kind::of(&slack::account_url(&["F0q7xk2mvp".into()])),
        Kind::Slack
    );
    assert_eq!(
        Kind::of(&redmine::account_url("https://q7xk2mvp.example")),
        Kind::Redmine
    );
    assert_eq!(
        Kind::of(&backlog::account_url("https://q7xk2mvp.example")),
        Kind::Backlog
    );
    assert_eq!(Kind::of("https://q7xk2mvp.example/dav/"), Kind::CalDav);
}

#[test]
fn each_service_has_a_name_and_a_tag_that_reads_back() {
    let all = [
        (Kind::CalDav, "CalDAV", "caldav"),
        (Kind::Notion, "Notion", "notion"),
        (Kind::Redmine, "Redmine", "redmine"),
        (Kind::Backlog, "Backlog", "backlog"),
        (Kind::ClickUp, "ClickUp", "clickup"),
        (Kind::Slack, "Slack", "slack"),
    ];
    for (kind, name, tag) in all {
        assert_eq!(kind.name(), name);
        assert_eq!(kind.tag(), tag);
    }
    for kind in Kind::SERVICES {
        assert_eq!(Kind::from_tag(kind.tag()), Some(kind));
    }
    assert_eq!(Kind::from_tag("caldav"), None);
    assert_eq!(
        Kind::SERVICES,
        [
            Kind::Notion,
            Kind::Redmine,
            Kind::Backlog,
            Kind::ClickUp,
            Kind::Slack
        ]
    );
}
