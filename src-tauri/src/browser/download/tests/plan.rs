use super::*;

fn recorded(total: Option<u64>, strong: Option<&str>, digest: Option<&str>) -> RecordedIdentity {
    RecordedIdentity {
        expected_total: total,
        expected_sha256: digest.map(str::to_owned),
        digest_source: digest.map(|_| "response".into()),
        strong_etag: strong.map(str::to_owned),
        etag: strong.map(str::to_owned),
        ..Default::default()
    }
}

fn meta(etag: Option<&str>, extra: impl FnOnce(&mut HeaderMeta)) -> HeaderMeta {
    let mut headers = HeaderMeta {
        etag: etag.map(str::to_owned),
        strong_etag: etag
            .filter(|tag| http::is_strong_etag(tag))
            .map(str::to_owned),
        last_modified: None,
        content_type: None,
        content_encoding: None,
        digest_sha256: Ok(None),
    };
    extra(&mut headers);
    headers
}

fn facts<'a>(
    status: u16,
    length: Option<u64>,
    range: Option<&'a str>,
    headers: &'a HeaderMeta,
) -> ResponseFacts<'a> {
    ResponseFacts {
        status,
        content_length: length,
        content_range: range,
        headers,
        redirect_reason: None,
    }
}

fn plan(
    offset: u64,
    offer_total: Option<u64>,
    recorded: &RecordedIdentity,
    facts: &ResponseFacts<'_>,
) -> AttemptPlan {
    plan_attempt(
        &AttemptInput {
            resume_offset: offset,
            offer_total,
            recorded,
        },
        facts,
    )
}

#[test]
fn fresh_200_records_total_and_digest() {
    let digest = "ab".repeat(32);
    let headers = meta(Some("\"v1\""), |h| {
        h.digest_sha256 = Ok(Some(digest.clone()))
    });
    let rec = RecordedIdentity::default();
    match plan(0, Some(10), &rec, &facts(200, Some(10), None, &headers)) {
        AttemptPlan::Fresh {
            total,
            segment,
            restarted,
            identity,
        } => {
            assert_eq!(total, Some(10));
            assert_eq!(segment, Some(10));
            assert!(!restarted);
            assert_eq!(identity.expected_sha256.as_deref(), Some(digest.as_str()));
            assert_eq!(identity.strong_etag.as_deref(), Some("\"v1\""));
            assert_eq!(identity.digest_source.as_deref(), Some("response"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn fresh_200_with_length_mismatch_or_encoding_change_is_rejected() {
    let headers = meta(Some("\"v1\""), |_| {});
    let rec = RecordedIdentity::default();
    assert!(matches!(
        plan(0, Some(10), &rec, &facts(200, Some(9), None, &headers)),
        AttemptPlan::RestartRequired {
            reason: "size-changed",
            ..
        }
    ));
    let encoded = meta(Some("\"v1\""), |h| h.content_encoding = Some("gzip".into()));
    match plan(0, None, &rec, &facts(200, Some(10), None, &encoded)) {
        AttemptPlan::Failed { error } => {
            assert_eq!(error.code, ErrorCode::IntegrityFailed);
            assert_eq!(error.detail_id.as_deref(), Some("content-encoding"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn fresh_206_requires_full_range_from_zero() {
    let headers = meta(Some("\"v1\""), |_| {});
    let rec = RecordedIdentity::default();
    assert!(matches!(
        plan(
            0,
            Some(10),
            &rec,
            &facts(206, Some(10), Some("bytes 0-9/10"), &headers)
        ),
        AttemptPlan::Fresh {
            total: Some(10),
            restarted: false,
            ..
        }
    ));
    for (range, reason) in [
        ("bytes 1-9/10", "range-start-mismatch"),
        ("bytes 0-8/10", "range-end-mismatch"),
        ("bytes 0-9/*", "range-total-missing"),
    ] {
        match plan(0, None, &rec, &facts(206, None, Some(range), &headers)) {
            AttemptPlan::RestartRequired { reason: actual, .. } => assert_eq!(actual, reason),
            other => panic!("{range}: unexpected {other:?}"),
        }
    }
    assert!(matches!(
        plan(
            0,
            Some(12),
            &rec,
            &facts(206, Some(10), Some("bytes 0-9/10"), &headers)
        ),
        AttemptPlan::RestartRequired {
            reason: "size-changed",
            ..
        }
    ));
    assert!(matches!(
        plan(
            0,
            None,
            &rec,
            &facts(206, Some(10), Some("bytes 0-9/10"), &headers)
        ),
        AttemptPlan::Fresh { .. }
    ));
}

#[test]
fn resume_206_accepts_matching_identity_and_appends() {
    let digest = "cd".repeat(32);
    let rec = recorded(Some(10), Some("\"v1\""), Some(&digest));
    let headers = meta(Some("\"v1\""), |h| {
        h.digest_sha256 = Ok(Some(digest.clone()));
        h.content_type = Some("application/octet-stream".into());
    });
    let rec = RecordedIdentity {
        content_type: Some("application/octet-stream".into()),
        ..rec
    };
    match plan(
        4,
        None,
        &rec,
        &facts(206, Some(6), Some("bytes 4-9/10"), &headers),
    ) {
        AttemptPlan::Append {
            offset,
            total,
            segment,
            identity,
        } => {
            assert_eq!((offset, total, segment), (4, 10, 6));
            assert_eq!(identity.expected_total, Some(10));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn resume_206_rejects_every_bad_range_field_without_touching_disk() {
    let rec = recorded(Some(10), Some("\"v1\""), None);
    let headers = meta(Some("\"v1\""), |_| {});
    let cases = [
        (Some("bytes 5-9/10"), Some(5), "range-start-mismatch"),
        (Some("bytes 4-9/12"), Some(6), "range-total-mismatch"),
        (Some("bytes 4-8/10"), Some(5), "range-end-mismatch"),
        (Some("bytes 4-9/10"), Some(5), "range-length-mismatch"),
        (None, None, "missing-content-range"),
        (Some("bytes */10"), None, "invalid-content-range"),
        (Some("garbage"), None, "invalid-content-range"),
    ];
    for (range, length, reason) in cases {
        match plan(4, None, &rec, &facts(206, length, range, &headers)) {
            AttemptPlan::RestartRequired { reason: actual, .. } => assert_eq!(actual, reason),
            other => panic!("{range:?}: unexpected {other:?}"),
        }
    }
    // Unknown recorded total still requires a complete remainder to EOF.
    let unknown = recorded(None, Some("\"v1\""), None);
    match plan(
        2,
        None,
        &unknown,
        &facts(206, Some(8), Some("bytes 2-9/10"), &headers),
    ) {
        AttemptPlan::Append { total: 10, .. } => {}
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn resume_206_rejects_validator_encoding_and_digest_changes() {
    let rec = recorded(Some(10), Some("\"v1\""), Some(&"aa".repeat(32)));
    let changed_etag = meta(Some("\"v2\""), |_| {});
    assert!(matches!(
        plan(
            4,
            None,
            &rec,
            &facts(206, Some(6), Some("bytes 4-9/10"), &changed_etag)
        ),
        AttemptPlan::RestartRequired {
            reason: "validator-changed",
            ..
        }
    ));
    let missing_etag = meta(None, |_| {});
    assert!(matches!(
        plan(
            4,
            None,
            &rec,
            &facts(206, Some(6), Some("bytes 4-9/10"), &missing_etag)
        ),
        AttemptPlan::RestartRequired {
            reason: "validator-missing",
            ..
        }
    ));
    let gzip = meta(Some("\"v1\""), |h| h.content_encoding = Some("gzip".into()));
    assert!(matches!(
        plan(
            4,
            None,
            &rec,
            &facts(206, Some(6), Some("bytes 4-9/10"), &gzip)
        ),
        AttemptPlan::RestartRequired {
            reason: "content-encoding-changed",
            ..
        }
    ));
    let changed_type = meta(Some("\"v1\""), |h| {
        h.content_type = Some("text/html".into())
    });
    let rec_typed = RecordedIdentity {
        content_type: Some("application/pdf".into()),
        ..rec.clone()
    };
    assert!(matches!(
        plan(
            4,
            None,
            &rec_typed,
            &facts(206, Some(6), Some("bytes 4-9/10"), &changed_type)
        ),
        AttemptPlan::RestartRequired {
            reason: "content-type-changed",
            ..
        }
    ));
    let other_digest = meta(Some("\"v1\""), |h| {
        h.digest_sha256 = Ok(Some("bb".repeat(32)))
    });
    assert!(matches!(
        plan(
            4,
            None,
            &rec,
            &facts(206, Some(6), Some("bytes 4-9/10"), &other_digest)
        ),
        AttemptPlan::RestartRequired {
            reason: "digest-changed",
            ..
        }
    ));
}

#[test]
fn resume_206_without_strong_validator_is_allowed_in_session() {
    // Cross-restart gating happens during `restore`; an in-session pause
    // may resume by range as long as range and body identity still match.
    let rec = RecordedIdentity {
        expected_total: Some(10),
        ..Default::default()
    };
    let headers = meta(None, |_| {});
    match plan(
        4,
        None,
        &rec,
        &facts(206, Some(6), Some("bytes 4-9/10"), &headers),
    ) {
        AttemptPlan::Append {
            offset: 4,
            total: 10,
            ..
        } => {}
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn resume_200_restarts_from_zero_and_marks_restarted() {
    let rec = recorded(Some(10), Some("\"v1\""), Some(&"aa".repeat(32)));
    let same = meta(Some("\"v1\""), |_| {});
    match plan(4, None, &rec, &facts(200, Some(10), None, &same)) {
        AttemptPlan::Fresh {
            total,
            segment,
            restarted,
            identity,
        } => {
            assert_eq!(total, Some(10));
            assert_eq!(segment, Some(10));
            assert!(restarted);
            let expected_digest = "aa".repeat(32);
            assert_eq!(
                identity.expected_sha256.as_deref(),
                Some(expected_digest.as_str())
            );
        }
        other => panic!("unexpected {other:?}"),
    }
    // Changed validator and no new digest: the stale expected digest is dropped.
    let changed = meta(Some("\"v2\""), |_| {});
    match plan(4, None, &rec, &facts(200, Some(12), None, &changed)) {
        AttemptPlan::Fresh {
            total: Some(12),
            restarted: true,
            identity,
            ..
        } => {
            assert_eq!(identity.expected_sha256, None);
            assert_eq!(identity.strong_etag.as_deref(), Some("\"v2\""));
        }
        other => panic!("unexpected {other:?}"),
    }
    // A new digest from the server is authoritative for the restarted body.
    let fresh_digest = meta(Some("\"v2\""), |h| {
        h.digest_sha256 = Ok(Some("cc".repeat(32)))
    });
    match plan(4, None, &rec, &facts(200, None, None, &fresh_digest)) {
        AttemptPlan::Fresh {
            total: None,
            restarted: true,
            identity,
            ..
        } => {
            let expected_digest = "cc".repeat(32);
            assert_eq!(
                identity.expected_sha256.as_deref(),
                Some(expected_digest.as_str())
            );
            assert_eq!(identity.expected_total, None);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn unsatisfied_416_verifies_only_complete_length_with_digest() {
    let digest = "ee".repeat(32);
    let rec = recorded(Some(10), Some("\"v1\""), Some(&digest));
    let headers = meta(Some("\"v1\""), |h| {
        h.digest_sha256 = Ok(Some(digest.clone()))
    });
    match plan(
        10,
        None,
        &rec,
        &facts(416, None, Some("bytes */10"), &headers),
    ) {
        AttemptPlan::VerifyExisting {
            total,
            expected_sha256,
            ..
        } => {
            assert_eq!(total, 10);
            assert_eq!(expected_sha256.as_deref(), Some(digest.as_str()));
        }
        other => panic!("unexpected {other:?}"),
    }
    // Complete length but no digest anywhere: cannot verify, restart.
    let no_digest = recorded(Some(10), Some("\"v1\""), None);
    let plain = meta(Some("\"v1\""), |_| {});
    assert!(matches!(
        plan(
            10,
            None,
            &no_digest,
            &facts(416, None, Some("bytes */10"), &plain)
        ),
        AttemptPlan::VerifyExisting {
            expected_sha256: None,
            ..
        }
    ));
    // Length shorter than total or unexpected total: restart.
    assert!(matches!(
        plan(
            8,
            None,
            &rec,
            &facts(416, None, Some("bytes */10"), &headers)
        ),
        AttemptPlan::RestartRequired {
            reason: "range-unsatisfiable",
            ..
        }
    ));
    assert!(matches!(
        plan(
            10,
            None,
            &rec,
            &facts(416, None, Some("bytes */12"), &headers)
        ),
        AttemptPlan::RestartRequired {
            reason: "range-total-mismatch",
            ..
        }
    ));
    assert!(matches!(
        plan(
            12,
            None,
            &rec,
            &facts(416, None, Some("bytes */10"), &headers)
        ),
        AttemptPlan::RestartRequired {
            reason: "partial-too-large",
            ..
        }
    ));
    assert!(matches!(
        plan(
            0,
            None,
            &rec,
            &facts(416, None, Some("bytes */10"), &headers)
        ),
        AttemptPlan::RestartRequired {
            reason: "range-unsatisfiable",
            ..
        }
    ));
    // A digest on the 416 that contradicts the recorded expectation is a change.
    let other = meta(Some("\"v1\""), |h| {
        h.digest_sha256 = Ok(Some("ff".repeat(32)))
    });
    assert!(matches!(
        plan(
            10,
            None,
            &rec,
            &facts(416, None, Some("bytes */10"), &other)
        ),
        AttemptPlan::RestartRequired {
            reason: "digest-changed",
            ..
        }
    ));
}

#[test]
fn status_errors_map_to_needs_source_or_failed() {
    let rec = RecordedIdentity::default();
    let headers = meta(None, |_| {});
    match plan(0, None, &rec, &facts(401, None, None, &headers)) {
        AttemptPlan::NeedsSource { error } => {
            assert_eq!(error.detail_id.as_deref(), Some("auth-expired"));
        }
        other => panic!("unexpected {other:?}"),
    }
    assert!(matches!(
        plan(0, None, &rec, &facts(404, None, None, &headers)),
        AttemptPlan::Failed { .. }
    ));
    assert!(matches!(
        plan(0, None, &rec, &facts(500, None, None, &headers)),
        AttemptPlan::Failed { .. }
    ));
    let redirect = ResponseFacts {
        status: 302,
        content_length: None,
        content_range: None,
        headers: &headers,
        redirect_reason: Some("redirect-reserved"),
    };
    match plan(0, None, &rec, &redirect) {
        AttemptPlan::Failed { error } => {
            assert_eq!(error.code, ErrorCode::PolicyDenied);
            assert_eq!(error.detail_id.as_deref(), Some("redirect-reserved"));
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn fresh_200_content_type_change_is_identity_mismatch_not_a_write() {
    // Recorded native response was binary; replay answers 200 HTML (login
    // page). Nothing may be written or restarted around it.
    let recorded_typed = RecordedIdentity {
        content_type: Some("application/octet-stream".into()),
        ..Default::default()
    };
    let html = meta(Some("\"login\""), |h| {
        h.content_type = Some("text/html; charset=utf-8".into());
    });
    match plan(
        0,
        Some(10),
        &recorded_typed,
        &facts(200, Some(10), None, &html),
    ) {
        AttemptPlan::NeedsSource { error } => {
            assert_eq!(error.code, ErrorCode::SourceChanged);
            assert_eq!(error.detail_id.as_deref(), Some("content-type-changed"));
        }
        other => panic!("unexpected {other:?}"),
    }
    // Missing Content-Type on the replay is also unproven identity.
    let missing = meta(Some("\"v1\""), |_| {});
    assert!(matches!(
        plan(
            0,
            Some(10),
            &recorded_typed,
            &facts(200, Some(10), None, &missing)
        ),
        AttemptPlan::NeedsSource { .. }
    ));
    // Matching MIME type (including parameters) is accepted.
    let octet = meta(Some("\"v1\""), |h| {
        h.content_type = Some("application/octet-stream".into());
    });
    assert!(matches!(
        plan(
            0,
            Some(10),
            &recorded_typed,
            &facts(200, Some(10), None, &octet)
        ),
        AttemptPlan::Fresh { .. }
    ));
    // User-intended HTML downloads keep matching their recorded text/html.
    let recorded_html = RecordedIdentity {
        content_type: Some("text/html".into()),
        ..Default::default()
    };
    assert!(matches!(
        plan(
            0,
            Some(10),
            &recorded_html,
            &facts(200, Some(10), None, &html)
        ),
        AttemptPlan::Fresh { .. }
    ));
    // A 200 restart on resume with an HTML login page is also refused before
    // touching the safe partial.
    assert!(matches!(
        plan(4, None, &recorded_typed, &facts(200, Some(10), None, &html)),
        AttemptPlan::NeedsSource { .. }
    ));
}

#[test]
fn fresh_200_validator_changes_require_restart_but_matching_validators_succeed() {
    let recorded_v1 = RecordedIdentity {
        etag: Some("\"v1\"".into()),
        strong_etag: Some("\"v1\"".into()),
        content_type: Some("application/octet-stream".into()),
        ..Default::default()
    };
    let octet = |etag: Option<&str>| {
        meta(etag, |h| {
            h.content_type = Some("application/octet-stream".into());
        })
    };
    // Same strong ETag: fresh transfer proceeds.
    assert!(matches!(
        plan(
            0,
            Some(10),
            &recorded_v1,
            &facts(200, Some(10), None, &octet(Some("\"v1\"")))
        ),
        AttemptPlan::Fresh { .. }
    ));
    // Different ETag (same URL, same length): representation changed.
    match plan(
        0,
        Some(10),
        &recorded_v1,
        &facts(200, Some(10), None, &octet(Some("\"v2\""))),
    ) {
        AttemptPlan::RestartRequired { reason, error } => {
            assert_eq!(reason, "validator-changed");
            assert_eq!(error.code, ErrorCode::SourceChanged);
        }
        other => panic!("unexpected {other:?}"),
    }
    // Missing ETag when the native response had a strong one cannot prove the
    // representation is identical.
    assert!(matches!(
        plan(
            0,
            Some(10),
            &recorded_v1,
            &facts(200, Some(10), None, &octet(None))
        ),
        AttemptPlan::RestartRequired {
            reason: "validator-changed",
            ..
        }
    ));
    // Last-Modified mismatch also restarts.
    let mut recorded_lm = recorded_v1.clone();
    recorded_lm.etag = None;
    recorded_lm.strong_etag = None;
    recorded_lm.last_modified = Some("Mon, 01 Jan 2024 00:00:00 GMT".into());
    let changed_lm = meta(None, |h| {
        h.content_type = Some("application/octet-stream".into());
        h.last_modified = Some("Tue, 02 Jan 2024 00:00:00 GMT".into());
    });
    assert!(matches!(
        plan(
            0,
            None,
            &recorded_lm,
            &facts(200, Some(10), None, &changed_lm)
        ),
        AttemptPlan::RestartRequired {
            reason: "last-modified-changed",
            ..
        }
    ));
    // Resume 200 restart with a changed ETag still restarts explicitly (the
    // user-visible restart keeps old target until the new body is verified).
    assert!(matches!(
        plan(
            4,
            None,
            &recorded_v1,
            &facts(200, Some(10), None, &octet(Some("\"v2\"")))
        ),
        AttemptPlan::Fresh {
            restarted: true,
            ..
        }
    ));
}

#[test]
fn fresh_206_content_type_change_is_rejected_before_append_or_write() {
    let recorded_typed = RecordedIdentity {
        expected_total: Some(10),
        content_type: Some("application/octet-stream".into()),
        ..Default::default()
    };
    let html = meta(Some("\"v1\""), |h| {
        h.content_type = Some("text/html".into());
    });
    assert!(matches!(
        plan(
            0,
            None,
            &recorded_typed,
            &facts(206, Some(10), Some("bytes 0-9/10"), &html)
        ),
        AttemptPlan::NeedsSource { .. }
    ));
    // Resuming 206 keeps the safe partial and reports the existing restart
    // reason instead of writing the mismatched body.
    assert!(matches!(
        plan(
            4,
            None,
            &recorded_typed,
            &facts(206, Some(6), Some("bytes 4-9/10"), &html)
        ),
        AttemptPlan::RestartRequired {
            reason: "content-type-changed",
            ..
        }
    ));
}

#[test]
fn full_response_never_replaces_a_checksum_required_by_the_offer() {
    let digest = "ab".repeat(32);
    let mut rec = recorded(Some(10), Some("\"v1\""), Some(&digest));
    rec.digest_source = Some("request".into());
    let headers = meta(Some("\"v2\""), |_| {});
    match plan(4, None, &rec, &facts(200, Some(10), None, &headers)) {
        AttemptPlan::Fresh {
            identity,
            restarted,
            ..
        } => {
            assert!(restarted);
            assert_eq!(identity.expected_sha256.as_ref(), Some(&digest));
            assert_eq!(identity.digest_source.as_deref(), Some("request"));
        }
        other => panic!("unexpected {other:?}"),
    }
    let conflicting = meta(Some("\"v2\""), |h| {
        h.digest_sha256 = Ok(Some("cc".repeat(32)))
    });
    assert!(matches!(
        plan(4, None, &rec, &facts(200, Some(10), None, &conflicting)),
        AttemptPlan::RestartRequired { .. }
    ));
}
