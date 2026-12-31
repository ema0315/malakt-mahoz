use malakt_passkey::{Failure, Request};

#[test]
fn failures_read_as_what_went_wrong() {
    let unavailable = Failure::Unavailable.to_string();
    let denied = Failure::Denied.to_string();
    let os = Failure::Os("q7xk2mvp".into()).to_string();
    assert!(!unavailable.is_empty() && !denied.is_empty());
    assert!(unavailable != denied && unavailable != os && denied != os);
    assert!(os.ends_with("q7xk2mvp"), "{os}");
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
