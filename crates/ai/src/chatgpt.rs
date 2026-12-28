use crate::fault;
use crate::keys::KeyStore;
use crate::provider::Endpoint;
pub use crate::provider::RESPONSES_URL;
pub use crate::reply::{plan_error_text as error_text, SIGNED_OUT, USAGE_URL};
use crate::wire::Wire;

include!("chatgpt_protocol.rs");

pub fn adopt(store: &dyn KeyStore, text: &str) -> Result<(), String> {
    serde_json::from_str(text)
        .ok()
        .and_then(|value| Account::from_json(&value))
        .filter(Account::signed_in)
        .ok_or(say!("ChatGPT のサインインを確認できません"))?
        .save(store)
}

pub fn sign_out_online(store: &dyn KeyStore) -> Result<(), String> {
    sign_out(store, &crate::http::post_form, &crate::http::get_text)
}

pub fn finish_online(
    sign_in: SignIn,
    callback: Callback,
    store: &dyn KeyStore,
) -> Result<Account, String> {
    sign_in.finish(callback, store, &crate::http::post_form)
}

pub fn endpoint(access_token: &str) -> Endpoint {
    Endpoint {
        wire: Wire::Responses,
        url: RESPONSES_URL.into(),
        headers: vec![("authorization", format!("Bearer {access_token}"))],
        fallbacks: false,
        prefix_ttl: None,
        plan: true,
        speed: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::MemoryKeys;
    use std::sync::Arc;

    fn id_token(claims: Value) -> String {
        format!(
            "e30.{}.sig",
            URL_SAFE_NO_PAD.encode(claims.to_string().as_bytes())
        )
    }

    #[test]
    fn a_sign_in_made_on_a_phone_is_kept_on_the_pc() {
        let (phone, pc) = (MemoryKeys::default(), MemoryKeys::default());
        let account = Account {
            host_id: "n4rj9w".into(),
            client_id: Some("w5hk8d".into()),
            email: Some("q7xk2mvp@t8mz4q.example".into()),
            refresh_token: Some("k92cvb".into()),
        };
        account.save(&phone).unwrap();
        let text = phone.read(ENTRY, WHAT).unwrap().unwrap();
        adopt(&pc, &text).unwrap();
        assert_eq!(Account::load(&pc).unwrap(), Some(account));
        assert!(adopt(&pc, "h3nd8wzr").is_err());
    }

    #[test]
    fn query_strings_round_trip() {
        let pairs = [
            ("scope", "openid profile".to_owned()),
            ("redirect_uri", "http://127.0.0.1:1455/auth/callback".into()),
            ("名前", "あ&い=う".into()),
        ];
        let text = form_encode(&pairs);
        assert!(text.contains("scope=openid%20profile"));
        assert!(text.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback"));
        let back = parse_query(&text);
        for (k, v) in pairs {
            assert_eq!(back.get(k), Some(&v));
        }
        assert_eq!(parse_query("a=b+c&d=%")["a"], "b c");
        assert_eq!(parse_query("d=%")["d"], "%");
        assert_eq!(parse_query("d=%4")["d"], "%4");
    }

    #[test]
    fn pkce_uses_s256() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r7wW1gXrFWFrcM"),
            "fdAuNR2jo16SMGm2HQfy2Bgso2xrfPCd2eFpk_94Iso"
        );
        let host = new_host_id();
        assert!(host.starts_with("urn:uuid:"));
        assert_eq!(host.len(), "urn:uuid:".len() + 36);
        assert_eq!(&host[9 + 14..9 + 15], "4");
        assert_ne!(new_host_id(), host);
    }

    #[test]
    fn the_secret_holds_no_tokens_and_is_not_an_api_key() {
        let account = Account {
            host_id: "urn:uuid:x".into(),
            client_id: Some("oaiapp_1".into()),
            email: Some("a@ij8nrifm.example".into()),
            refresh_token: Some("rt_secret".into()),
        };
        let secret = account.secret();
        assert!(!secret.contains("rt_secret"));
        let back = Account::from_secret(&secret).unwrap();
        assert_eq!(back.email.as_deref(), Some("a@ij8nrifm.example"));
        assert_eq!(back.client_id.as_deref(), Some("oaiapp_1"));
        assert_eq!(Account::from_secret("sk-proj-abc"), None);
        assert_eq!(Account::from_secret("{\"x\":1}"), None);
    }

    #[test]
    fn id_tokens_are_checked() {
        let good = json!({"iss": ISSUER, "aud": "oaiapp_1", "nonce": "n", "exp": now() + 600, "email": "a@ij8nrifm.example"});
        assert_eq!(
            check_id_token(&id_token(good.clone()), "oaiapp_1", "n"),
            Ok(Some("a@ij8nrifm.example".into()))
        );
        let mut list = good.clone();
        list["aud"] = json!(["x", "oaiapp_1"]);
        assert!(check_id_token(&id_token(list), "oaiapp_1", "n").is_ok());
        assert!(check_id_token(&id_token(good.clone()), "oaiapp_2", "n").is_err());
        assert!(check_id_token(&id_token(good.clone()), "oaiapp_1", "m").is_err());
        let mut issuer = good.clone();
        issuer["iss"] = json!("https://evil.example");
        assert!(check_id_token(&id_token(issuer), "oaiapp_1", "n").is_err());
        let mut old = good;
        old["exp"] = json!(1);
        assert!(check_id_token(&id_token(old), "oaiapp_1", "n").is_err());
        assert!(check_id_token("nope", "oaiapp_1", "n").is_err());
    }

    #[test]
    fn only_listed_models_are_offered() {
        let models = parse_models(&json!({"models": [
            {"slug": "gpt-6.2-sol", "display_name": "GPT-6.2 Sol", "visibility": "list"},
            {"slug": "hidden", "visibility": "hide"},
            {"slug": "gpt-6-luna", "visibility": "list"},
        ]}))
        .unwrap();
        assert_eq!(
            models,
            [
                ("gpt-6.2-sol".to_owned(), Some("GPT-6.2 Sol".to_owned())),
                ("gpt-6-luna".to_owned(), None)
            ]
        );
        assert!(parse_models(&json!({"data": []})).is_err());
    }

    #[test]
    fn plan_errors_are_readable() {
        assert!(
            error_text("subscription_sharing_usage_limit_exceeded", None)
                .unwrap()
                .contains(USAGE_URL)
        );
        assert!(error_text(
            "subscription_sharing_unsupported_capability",
            Some("temperature")
        )
        .unwrap()
        .contains("temperature"));
        assert_eq!(error_text("rate_limit_exceeded", None), None);
    }

    type Sent = (String, Vec<(String, String)>);

    struct Script {
        replies: Mutex<Vec<(u16, Value)>>,
        sent: Mutex<Vec<Sent>>,
    }

    impl Script {
        fn new(replies: Vec<(u16, Value)>) -> Arc<Self> {
            Arc::new(Self {
                replies: Mutex::new(replies),
                sent: Mutex::new(Vec::new()),
            })
        }

        fn form(self: &Arc<Self>) -> Box<FormFn> {
            let me = self.clone();
            Box::new(move |url, pairs| {
                me.sent.lock().unwrap().push((
                    url.to_owned(),
                    pairs
                        .iter()
                        .map(|(k, v)| (k.to_string(), v.clone()))
                        .collect(),
                ));
                Ok(me.replies.lock().unwrap().remove(0))
            })
        }

        fn sent(&self, index: usize, key: &str) -> Option<String> {
            self.sent.lock().unwrap()[index]
                .1
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
        }
    }

    fn signed_in(keys: &MemoryKeys, client: &str) {
        Account {
            host_id: "urn:uuid:h".into(),
            client_id: Some(client.into()),
            email: Some("a@ij8nrifm.example".into()),
            refresh_token: Some("rt_old".into()),
        }
        .save(keys)
        .unwrap();
    }

    #[test]
    fn tokens_are_refreshed_and_the_new_refresh_token_is_kept() {
        let keys = MemoryKeys::default();
        signed_in(&keys, "oaiapp_refresh");
        let script = Script::new(vec![(
            200,
            json!({"access_token": "at_new", "refresh_token": "rt_new", "expires_in": 3600}),
        )]);
        assert_eq!(access_token(&keys, &*script.form()).unwrap(), "at_new");
        assert_eq!(
            script.sent(0, "grant_type").as_deref(),
            Some("refresh_token")
        );
        assert_eq!(script.sent(0, "refresh_token").as_deref(), Some("rt_old"));
        assert_eq!(script.sent(0, "resource").as_deref(), Some(RESOURCE));
        assert_eq!(
            Account::load(&keys)
                .unwrap()
                .unwrap()
                .refresh_token
                .as_deref(),
            Some("rt_new")
        );
        assert_eq!(
            access_token(&keys, &*Script::new(vec![]).form()).unwrap(),
            "at_new"
        );
        forget("oaiapp_refresh");
    }

    #[test]
    fn a_dead_refresh_token_signs_out_but_keeps_the_registration() {
        let keys = MemoryKeys::default();
        signed_in(&keys, "oaiapp_dead");
        let script = Script::new(vec![(400, json!({"error": "refresh_token_reused"}))]);
        assert_eq!(
            access_token(&keys, &*script.form()).unwrap_err(),
            SIGNED_OUT
        );
        let account = Account::load(&keys).unwrap().unwrap();
        assert!(!account.signed_in());
        assert_eq!(account.client_id.as_deref(), Some("oaiapp_dead"));

        signed_in(&keys, "oaiapp_dead");
        let script = Script::new(vec![(503, json!({"detail": "busy"}))]);
        assert!(access_token(&keys, &*script.form())
            .unwrap_err()
            .contains("503"));
        assert!(Account::load(&keys).unwrap().unwrap().signed_in());
    }

    #[test]
    fn signing_out_revokes_the_refresh_token() {
        let keys = MemoryKeys::default();
        signed_in(&keys, "oaiapp_out");
        let script = Script::new(vec![(200, Value::Null)]);
        let get: Box<GetFn> = Box::new(|url, _| {
            assert_eq!(url, DISCOVERY_URL);
            Ok(r#"{"revocation_endpoint": "https://auth.openai.com/api/accounts/revoke"}"#.into())
        });
        sign_out(&keys, &*script.form(), &*get).unwrap();
        assert_eq!(
            script.sent.lock().unwrap()[0].0,
            "https://auth.openai.com/api/accounts/revoke"
        );
        assert_eq!(script.sent(0, "token").as_deref(), Some("rt_old"));
        assert_eq!(
            script.sent(0, "token_type_hint").as_deref(),
            Some("refresh_token")
        );
        let account = Account::load(&keys).unwrap().unwrap();
        assert!(!account.signed_in());
        assert_eq!(account.client_id.as_deref(), Some("oaiapp_out"));

        signed_in(&keys, "oaiapp_out");
        let broken: Box<GetFn> = Box::new(|_, _| Err("る名前はまだ無".into()));
        let error = sign_out(&keys, &*Script::new(vec![]).form(), &*broken).unwrap_err();
        assert!(error.contains("る名前はまだ無"));
        assert!(!Account::load(&keys).unwrap().unwrap().signed_in());
    }

    #[test]
    fn chatgpt_answers_through_the_responses_api_with_the_plan() {
        let sent = endpoint("v3qn8ftz");
        assert_eq!(sent.wire, Wire::Responses);
        assert_eq!(sent.url, RESPONSES_URL);
        assert_eq!(
            sent.headers,
            vec![("authorization", "Bearer v3qn8ftz".to_owned())]
        );
        assert!(sent.plan);
        assert!(!sent.fallbacks);
        assert_eq!(sent.prefix_ttl, None);
    }

    #[test]
    fn an_id_token_may_list_several_audiences() {
        let token = id_token(json!({
            "iss": ISSUER,
            "aud": ["b7xw2kqe", "c4lm9pza"],
            "nonce": "n5rt",
            "email": "y8dk@q7xk2mvp.example",
        }));
        assert_eq!(
            check_id_token(&token, "c4lm9pza", "n5rt"),
            Ok(Some("y8dk@q7xk2mvp.example".to_owned()))
        );
    }

    #[test]
    fn the_model_list_is_read_with_the_access_token() {
        let get = |url: &str, headers: &[(&'static str, String)]| {
            assert_eq!(url, MODELS_URL);
            assert_eq!(headers, [("authorization", "Bearer h3qz8ndk".to_owned())]);
            Ok(json!({"models": [
                {"slug": "m1ye4wpa", "display_name": "w6tc0jsx", "visibility": "list"},
                {"slug": "m2fb7kur", "visibility": "list"},
                {"slug": "m3gn5vql", "visibility": "hide"},
            ]})
            .to_string())
        };
        assert_eq!(
            models("h3qz8ndk", &get),
            Ok(vec![
                ("m1ye4wpa".to_owned(), Some("w6tc0jsx".to_owned())),
                ("m2fb7kur".to_owned(), None),
            ])
        );
    }
}
