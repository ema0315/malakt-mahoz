use malakt_passkey::{Failure, Request};

#[test]
fn failures_read_as_what_went_wrong() {
    assert_eq!(
        Failure::Unavailable.to_string(),
        "この端末にはパスキーがありません"
    );
    assert_eq!(
        Failure::Denied.to_string(),
        "パスキーで確認できませんでした"
    );
    assert_eq!(
        Failure::Os("q7xk2mvp".into()).to_string(),
        "パスキーのエラー: q7xk2mvp"
    );
}

#[test]
fn a_request_names_the_app_the_action_and_the_window() {
    let request = Request {
        app: "r4tn8wqz".into(),
        action: "h2mv9cxe".into(),
        window: Some(7),
    };
    let copy = request.clone();
    assert_eq!(copy.app, "r4tn8wqz");
    assert_eq!(copy.action, "h2mv9cxe");
    assert_eq!(copy.window, Some(7));
}
