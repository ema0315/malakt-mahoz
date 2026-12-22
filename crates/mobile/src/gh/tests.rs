use super::*;
use std::{cell::RefCell, rc::Rc};

const USER: &str = "q7xk2mvp";
const SECRET: &str = "z4w9tn6c";

fn profile() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("k3vn8rtc")).unwrap();
    (dir, store)
}

fn signed() -> Values {
    [("id", "p2wd7ksn"), ("account", USER), ("github", SECRET)]
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .into()
}

fn split(line: &str) -> Vec<String> {
    shlex::split(line).unwrap()
}

#[test]
fn a_command_gets_the_saved_account_and_its_own_folder() {
    let (dir, s) = profile();
    let seen = Rc::new(RefCell::new(Value::Null));
    let kept = seen.clone();
    act(move |ask| {
        *kept.borrow_mut() = ask.clone();
        json!({"code":0,"output":"h3nd8wzr\n","links":["https://github.com/h3nd8wzr"],"user":USER,"secrets":ask["secrets"],"changed":false})
    });
    let mut v = signed();
    v.insert("columns".into(), "44".into());
    let told = run(&s, &split("issue list -R h3nd8wzr/y9fz3wqd"), "", &v).unwrap();
    assert_eq!(told.output, "h3nd8wzr\n");
    assert_eq!(told.links, ["https://github.com/h3nd8wzr"]);
    assert!(told.account.is_none());
    let folder = dir.path().join("k3vn8rtc.gh");
    assert!(folder.is_dir());
    assert_eq!(
        *seen.borrow(),
        json!({"id":"p2wd7ksn","args":["issue","list","-R","h3nd8wzr/y9fz3wqd"],"input":"","folder":folder,"columns":44,"user":USER,"secrets":{"github.com":{USER:SECRET}}})
    );
}

#[test]
fn a_new_account_comes_back_and_works_as_the_next_one_to_send() {
    let (_dir, s) = profile();
    let several = json!({"github.com":{USER:SECRET,"vp9d2x":"d7uc7h"},"xn3v7k.example":{"vp9d2x":"m5r2h8d3"}});
    for (secrets, plain) in [
        (json!({"github.com":{USER:SECRET}}), true),
        (several, false),
    ] {
        let given = secrets.clone();
        act(
            move |_| json!({"code":0,"output":"","links":[],"user":USER,"secrets":given,"changed":true}),
        );
        let told = run(&s, &split("auth login"), "", &Values::new()).unwrap();
        let account = told.account.unwrap();
        assert_eq!(account["account"], USER);
        assert_eq!(account["secret"] == SECRET, plain);
        let next = Values::from([
            ("account".to_owned(), USER.to_owned()),
            (
                "github".to_owned(),
                account["secret"].as_str().unwrap().to_owned(),
            ),
        ]);
        assert_eq!(json!(hosts(&next)), secrets);
        assert_eq!(token(&next).as_deref(), Some(SECRET));
        assert!(connected(&next));
    }
}

#[test]
fn switching_between_saved_accounts_changes_the_one_the_app_uses() {
    let (_dir, s) = profile();
    let mut v = signed();
    v.insert(
        "github".into(),
        json!({"github.com":{USER:SECRET,"vp9d2x":"d7uc7h"}}).to_string(),
    );
    act(
        |ask| json!({"code":0,"output":"","links":[],"user":"vp9d2x","secrets":ask["secrets"],"changed":true}),
    );
    let account = run(&s, &split("auth switch --user vp9d2x"), "", &v)
        .unwrap()
        .account
        .unwrap();
    assert_eq!(account["account"], "vp9d2x");
    for (key, name) in [("account", "account"), ("github", "secret")] {
        v.insert(key.into(), account[name].as_str().unwrap().into());
    }
    assert_eq!(token(&v).as_deref(), Some("d7uc7h"));
}

#[test]
fn signing_out_sends_back_an_empty_account() {
    let (_dir, s) = profile();
    act(|_| json!({"code":0,"output":"","links":[],"user":"","secrets":{},"changed":true}));
    let told = run(&s, &split("auth logout"), "", &signed()).unwrap();
    assert_eq!(told.account, Some(json!({"account":"","secret":""})));
}

#[test]
fn the_one_time_code_and_its_page_are_read_while_signing_in() {
    let text = "\n! First copy your one-time code: R6TB-2WQX\nOpen this URL to continue in your web browser: https://github.com/login/device\n";
    assert_eq!(
        waiting(text),
        json!({"output":text,"code":"R6TB-2WQX","link":"https://github.com/login/device"})
    );
    assert_eq!(waiting(""), json!({"output":"","code":"","link":""}));
}

#[test]
fn a_finished_sign_in_hands_over_the_account_and_a_refused_one_says_why() {
    let (_dir, s) = profile();
    act(
        |_| json!({"code":0,"output":"✓ Logged in\n","links":[],"user":USER,"secrets":{"github.com":{USER:SECRET}},"changed":true}),
    );
    assert_eq!(
        handle(&s, "sign_in", &signed()).unwrap(),
        json!({"account":USER,"secret":SECRET})
    );
    act(
        |_| json!({"code":1,"output":"access_denied\n","links":[],"user":"","secrets":{},"changed":false}),
    );
    assert_eq!(
        handle(&s, "sign_in", &signed()).unwrap_err().to_string(),
        "GitHub にサインインできません。access_denied"
    );
}

#[test]
fn a_command_that_wants_git_says_how_to_go_on() {
    let (_dir, s) = profile();
    act(
        |_| json!({"code":1,"output":"failed to run git: executable file not found\n","links":[],"user":USER,"secrets":{},"changed":false}),
    );
    let told = run(&s, &split("pr list"), "", &signed()).unwrap();
    assert!(told.output.ends_with(
        "\n-R 所有者/リポジトリ を付けてください。git を使う操作は PC で実行できます。"
    ));
}

#[test]
fn lists_and_views_read_and_everything_else_waits_for_a_person() {
    for line in [
        "issue list -R h3nd8wzr/y9fz3wqd --json number,title",
        "pr view 7 -R h3nd8wzr/y9fz3wqd --comments",
        "pr checks 7 -R h3nd8wzr/y9fz3wqd",
        "repo read-file README.md -R h3nd8wzr/y9fz3wqd",
        "run view 7 --log-failed -R h3nd8wzr/y9fz3wqd",
        "search issues 猫 --owner h3nd8wzr",
        "status",
        "issue create --help",
        "api repos/h3nd8wzr/y9fz3wqd/issues --paginate --jq '.[].title'",
        "api -X GET search/issues -f q=猫",
        "api graphql -f query='query { viewer { login } }'",
    ] {
        assert!(reads(&split(line)), "{line}");
    }
    for line in [
        "issue create -R h3nd8wzr/y9fz3wqd -t 猫 -b 吾輩は猫である。",
        "pr merge 7 -R h3nd8wzr/y9fz3wqd --squash",
        "issue comment 7 -b --help",
        "repo delete h3nd8wzr/y9fz3wqd --yes",
        "repo read-file README.md --output k3vn8rtc",
        "pr checks 7 --watch",
        "auth token",
        "alias set x7 'issue list'",
        "x7",
        "api repos/h3nd8wzr/y9fz3wqd/issues -f title=猫",
        "api -XDELETE repos/h3nd8wzr/y9fz3wqd",
        "api --method=DELETE repos/h3nd8wzr/y9fz3wqd",
        "api repos/h3nd8wzr/y9fz3wqd --input -",
        "api repos/h3nd8wzr/y9fz3wqd -H X-HTTP-Method-Override:DELETE",
        "api graphql -f query='mutation { x }'",
    ] {
        assert!(!reads(&split(line)), "{line}");
    }
}

#[test]
fn a_command_is_shown_as_it_would_be_typed() {
    let args =
        json!({"args":["issue","comment","7","-R","h3nd8wzr/y9fz3wqd","-b","吾輩は 猫である。"]});
    assert_eq!(
        line(&args).unwrap(),
        "gh issue comment 7 -R h3nd8wzr/y9fz3wqd -b '吾輩は 猫である。'"
    );
}

#[test]
fn a_long_result_tells_the_bot_how_much_of_it_is_there() {
    let short = Told {
        code: 0,
        output: "猫".into(),
        links: vec![],
        account: None,
    };
    assert_eq!(told(&short), json!({"code":0,"output":"猫","links":[]}));
    let long = Told {
        output: "猫".repeat(SHOWN + 1),
        ..short
    };
    let shown = told(&long)["output"].as_str().unwrap().to_owned();
    assert!(shown.ends_with("（全 80001 文字のうち先頭の 80000 文字）"));
}
