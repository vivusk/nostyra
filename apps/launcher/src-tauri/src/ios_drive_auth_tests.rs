#![allow(clippy::unwrap_used)]

use super::*;
use cloud_sync::{fake_http_transport::FakeHttpTransport, RequestBudget};

const TEST_CLIENT_ID: &str = "1234567890-abcdef.apps.googleusercontent.com";

fn test_creds() -> ClientCredentials {
    ios_google_credentials_from(Some(TEST_CLIENT_ID)).unwrap()
}

#[test]
fn credentials_never_carry_client_secret() {
    if let Some(env_creds) = ios_google_credentials() {
        assert!(env_creds.client_secret.is_none());
    }
    assert!(ios_google_credentials_from(None).is_none());
    assert!(ios_google_credentials_from(Some("")).is_none());
    assert!(ios_google_credentials_from(Some("   ")).is_none());
    let creds =
        ios_google_credentials_from(Some("  123-abc.apps.googleusercontent.com  ")).unwrap();
    assert_eq!(creds.client_id, "123-abc.apps.googleusercontent.com");
    assert!(creds.client_secret.is_none());
}

#[test]
fn callback_scheme_and_redirect_uri() {
    let (scheme, redirect) = ios_redirect_uri(TEST_CLIENT_ID).unwrap();
    assert_eq!(scheme, "com.googleusercontent.apps.1234567890-abcdef");
    assert_eq!(
        redirect,
        "com.googleusercontent.apps.1234567890-abcdef:/oauth2redirect"
    );
    assert!(ios_redirect_uri("not-a-google-id").is_none());
    assert!(ios_redirect_uri(".apps.googleusercontent.com").is_none());
}

#[test]
fn authorize_request_contains_pkce_scope_and_ios_redirect() {
    let creds = test_creds();
    let req = build_authorize_request(&creds).unwrap();
    assert_eq!(
        req.callback_scheme,
        "com.googleusercontent.apps.1234567890-abcdef"
    );
    assert!(req
        .url
        .starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
    assert!(req.url.contains("response_type=code"));
    assert!(req.url.contains("code_challenge_method=S256"));
    assert!(req.url.contains(&format!("state={}", req.state)));
    assert!(req
        .url
        .contains("scope=https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fdrive.file"));
    assert!(req
        .url
        .contains("redirect_uri=com.googleusercontent.apps.1234567890-abcdef%3A%2Foauth2redirect"));
    assert!(!req.url.contains("client_secret"));
    assert!(!req.url.contains(req.verifier.expose()));
}

#[test]
fn parse_callback_validates_state_and_errors() {
    let url = "com.googleusercontent.apps.123:/oauth2redirect?state=st-1&code=auth%2Fcode%2B1#frag";
    let code = parse_callback_url(url, "st-1").unwrap();
    assert_eq!(code.expose(), "auth/code+1");

    // Wrong state is rejected without leaking the URL or code.
    let err = parse_callback_url(url, "wrong-state").unwrap_err();
    let msg = err.to_string();
    assert!(!msg.contains("auth/code+1"));
    assert!(!msg.contains("st-1"));

    // User cancellation maps cleanly.
    let denied = "com.googleusercontent.apps.123:/oauth2redirect?error=access_denied&state=st-1";
    let err = parse_callback_url(denied, "st-1").unwrap_err();
    assert!(err.to_string().contains("cancelled"));

    // Missing code is rejected.
    let missing = "com.googleusercontent.apps.123:/oauth2redirect?state=st-1";
    assert!(parse_callback_url(missing, "st-1").is_err());
}

#[test]
fn exchange_and_refresh_send_no_client_secret() {
    let transport = FakeHttpTransport::new();
    let creds = test_creds();
    let req = build_authorize_request(&creds).unwrap();
    let callback = format!(
        "{}?state={}&code=secret-code-1",
        req.redirect_uri, req.state
    );

    transport.push_json(
        200,
        r#"{"access_token":"acc-1","expires_in":3600,"refresh_token":"ref-1"}"#,
    );
    let grant = exchange_callback(
        &transport,
        creds.clone(),
        &callback,
        &req.state,
        &req.verifier,
        &req.redirect_uri,
    )
    .unwrap();
    assert_eq!(grant.access_token.value.expose(), "acc-1");
    assert_eq!(grant.refresh_token.as_ref().unwrap().expose(), "ref-1");

    // Refresh
    transport.push_json(200, r#"{"access_token":"acc-2","expires_in":3600}"#);
    let refreshed = refresh_ios_token(
        &transport,
        creds.clone(),
        grant.refresh_token.as_ref().unwrap(),
        RequestBudget::BACKGROUND,
    )
    .unwrap();
    assert_eq!(refreshed.access_token.value.expose(), "acc-2");

    // Revoked refresh token → AuthExpired
    transport.push_json(400, r#"{"error":"invalid_grant"}"#);
    let err = refresh_ios_token(
        &transport,
        creds,
        grant.refresh_token.as_ref().unwrap(),
        RequestBudget::BACKGROUND,
    )
    .unwrap_err();
    assert_eq!(err, CloudError::AuthExpired);

    // Revoke sends token without client_secret.
    transport.push_json(200, "{}");
    revoke_ios_token(
        &transport,
        test_creds(),
        grant.refresh_token.as_ref().unwrap(),
    )
    .unwrap();

    let requests = transport.requests();
    assert_eq!(requests.len(), 4);
    for req in &requests[..3] {
        let body = String::from_utf8_lossy(&req.body);
        assert!(
            !body.contains("client_secret"),
            "iOS OAuth must never send client_secret: {body}"
        );
        assert!(body.contains("client_id=1234567890-abcdef.apps.googleusercontent.com"));
    }
    let revoke_body = String::from_utf8_lossy(&requests[3].body);
    assert!(revoke_body.contains("token=ref-1"));
    assert!(!revoke_body.contains("client_secret"));
}
