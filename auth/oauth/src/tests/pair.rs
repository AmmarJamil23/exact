use super::*;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

struct Identity(&'static str);

impl TokenTransport for Identity {
    fn exchange(&self, _: &Url, form: &str) -> Result<TokenResponse, AuthError> {
        let (subject, bearer) = if form.contains("client_id=catalog") {
            assert!(form.contains("resource=https%3A%2F%2Fcatalog.example%2Fitems"));
            (self.0, "catalog-access")
        } else {
            assert!(form.contains("client_id=fixture"));
            assert!(form.contains("resource=https%3A%2F%2Fapi.example%2Fnotes"));
            ("alice", "notes-access")
        };
        let lifetime = if bearer == "notes-access" { 30 } else { 120 };
        let body = format!(
            r#"{{"access_token":"{bearer}","token_type":"Bearer","expires_in":{lifetime},"refresh_token":"unused-refresh","subject":"{subject}","issuer":"https://issuer.test"}}"#
        );
        TokenResponse::from_json(body.as_bytes())
    }
}

#[test]
fn publish_two_clients_only_for_a_matching_identity_and_request_origin() {
    let backend = OAuthMemoryStore::new();
    let mut config = settings();
    config
        .authorization_endpoint
        .push_str("?resource=https%3A%2F%2Fapi.example%2Fnotes&prompt=login");
    let time = AtomicU64::new(100);
    let now = || Duration::from_secs(time.load(Relaxed));
    let open = |sub| {
        let mut session = AuthSessionController::new(config.clone(), &backend, Identity(sub))
            .unwrap()
            .with_second_client("catalog", "https://catalog.example/items")
            .unwrap();
        session.test_clock = Some(&now);
        session
    };
    let callback = |r: &PendingAuthRequest| {
        format!(
            "fixture://login/callback?state={}&code=fixture-code",
            r.state
        )
    };
    for sub in ["bob", "alice"] {
        let mut session = open(sub);
        let first = session.begin_sign_in().unwrap();
        let LoginStep::Authorize(second) = session
            .complete_step(first.nonce_generation, &callback(&first))
            .unwrap()
        else {
            panic!("early login")
        };
        assert!(second.authorize_url.contains("prompt=login"));
        assert!(second.authorize_url.contains("client_id=catalog"));
        assert_ne!(first.state, second.state);
        assert_eq!(session.snapshot().state, AccountState::SignedOut);
        let result = session.complete_step(second.nonce_generation, &callback(&second));
        if sub == "bob" {
            assert!(matches!(result, Err(AuthError::InvalidUserInfo)));
            assert_eq!(session.committed(), 0);
        } else {
            assert!(matches!(result, Ok(LoginStep::Complete(outcome)) if outcome.ok));
        }
    }
    let mut session = open("alice");
    session.load_initial().unwrap();
    let read = |url| session.try_read_for_url("auth.access", url);
    assert_eq!(
        read("https://api.example/books").unwrap().unwrap(),
        "notes-access"
    );
    assert_eq!(
        read("https://catalog.example/items").unwrap().unwrap(),
        "catalog-access"
    );
    assert!(read("https://catalog.example.evil.test/").is_err());
    assert!(session.read_secret_for_header("auth.access").is_err());
    let saved = session.committed();
    let first = session.begin_sign_in().unwrap();
    let LoginStep::Authorize(second) = session
        .complete_step(first.nonce_generation, &callback(&first))
        .unwrap()
    else {
        panic!("early login")
    };
    assert!(session.cancel_sign_in(second.nonce_generation));
    assert_eq!(session.committed(), saved);
    assert!(!session.can_refresh());
    time.store(130, Relaxed);
    for url in ["https://api.example/", "https://catalog.example/"] {
        assert_eq!(
            session.try_read_for_url("auth.access", url),
            Err(AuthError::ExpiredToken)
        );
    }
    session.sign_out().unwrap();
    assert!(session
        .try_read_for_url("auth.access", "https://api.example/")
        .unwrap()
        .is_none());
}
