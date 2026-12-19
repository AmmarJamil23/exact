use super::redact_text;

#[test]
fn masks_short_header_credentials() {
    let report = redact_text(
        "X-API-Key: demo\nAuthorization: Bearer  test\nProxy-Authorization: Basic   YTpi ok",
    );
    assert_eq!(report.redacted, "X-API-Key: [redacted]\nAuthorization: Bearer  [redacted]\nProxy-Authorization: Basic   [redacted] ok");
    assert_eq!(report.secret_matches, 3);
    assert_eq!(redact_text(&report.redacted).secret_matches, 0);
    assert_eq!(
        redact_text("--api-key=demo").redacted,
        "--api-key=[redacted]"
    );
}

#[test]
fn masks_a_token_that_ends_a_sentence() {
    let key = concat!("AKIA", "IOSFODNN7EXAMPLE");
    let jwt = concat!("eyJ", "hbGciOiJI.eyJzdWIiOiIx.dozjgNryP4J3");
    for (token, dots) in [(key, "."), (jwt, "."), (key, "...")] {
        let report = redact_text(&format!("Upload failed with {token}{dots} Retried..."));
        assert_eq!(
            report.redacted,
            format!("Upload failed with [redacted]{dots} Retried...")
        );
        assert_eq!(report.secret_matches, 1);
    }
}
