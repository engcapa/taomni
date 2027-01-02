use super::*;
use crate::viewer::local_html_policy::{init_schema, offline_owner};
use serde_json::json;

fn fixture() -> (Connection, Owner) {
    let db = Connection::open_in_memory().unwrap();
    init_schema(&db).unwrap();
    let local = offline_owner("profile", &db);
    (db, local)
}

fn request(revision: &str, access: Permissions, confirmed: bool) -> Request {
    Request::SaveAccess {
        expected: revision.into(),
        access,
        confirmed,
    }
}

#[test]
fn only_exact_live_receipts_authorize_a_change_and_any_grant_requires_confirmation() {
    let (mut db, local) = fixture();
    let target = "window:profile:3:";
    let old = "window:profile:3:access:0";
    for other in ["other:profile:3:", "window:other:3:", "window:profile:4:"] {
        assert_eq!(
            execute(
                &mut db,
                &local,
                other,
                request(old, Permissions::OFFLINE, false),
                || true
            )
            .unwrap_err(),
            DENIED
        );
    }
    for invalid in [
        "pending:0",
        "access:+0",
        "access:00",
        "access:-1",
        "access:9223372036854775808",
    ] {
        assert_eq!(
            execute(
                &mut db,
                &local,
                target,
                request(&format!("{target}{invalid}"), Permissions::OFFLINE, false),
                || true
            )
            .unwrap_err(),
            DENIED
        );
    }
    assert_eq!(
        execute(
            &mut db,
            &local,
            target,
            request(old, Permissions::OFFLINE, false),
            || false
        )
        .unwrap_err(),
        DENIED
    );
    let (accepted, row, changed, revoked) = execute(
        &mut db,
        &local,
        target,
        request(old, Permissions::SINGLE, false),
        || true,
    )
    .unwrap();
    assert!(accepted && changed && !revoked);
    assert_eq!(row.revision, 1);
    assert_eq!(row.access, Permissions::SINGLE);
    let current = "window:profile:3:access:1";
    for grant in [
        Permissions {
            network: true,
            ..Permissions::SINGLE
        },
        Permissions {
            scripts: true,
            ..Permissions::SINGLE
        },
        Permissions::OFFLINE,
    ] {
        assert_eq!(
            execute(
                &mut db,
                &local,
                target,
                request(current, grant, false),
                || true
            )
            .unwrap_err(),
            DENIED
        );
    }
    let (accepted, conflict, changed, _) = execute(
        &mut db,
        &local,
        target,
        request(old, Permissions::LOCAL, true),
        || true,
    )
    .unwrap();
    assert!(!accepted && !changed);
    assert_eq!(row, conflict);
    let (accepted, grant, _, _) = execute(
        &mut db,
        &local,
        target,
        request(current, Permissions::LOCAL, true),
        || true,
    )
    .unwrap();
    assert!(accepted);
    assert_eq!(grant.access, Permissions::LOCAL);
    assert_eq!(grant.revision, 2);
}

#[test]
fn the_live_policy_wire_rejects_extra_authority_and_non_boolean_flags() {
    let exact = json!({"op":"saveAccess","access":Permissions::LOCAL,
                       "expected":"owner:access:0","confirmed":true});
    assert!(matches!(
        serde_json::from_value::<Envelope>(exact.clone()),
        Ok(Envelope::Access(_))
    ));
    for bad in [
        json!({"op":"readAccess","window":"main"}),
        json!({"op":"saveAccess","expected":"owner:access:0","access":Permissions::LOCAL}),
        json!({"op":"read","access":Permissions::LOCAL}),
    ] {
        assert!(serde_json::from_value::<Envelope>(bad).is_err());
    }
    let mut extra = exact.clone();
    extra["access"]["root"] = json!("/tmp");
    assert!(serde_json::from_value::<Envelope>(extra).is_err());
    let mut invalid = exact;
    invalid["access"]["network"] = json!("true");
    assert!(serde_json::from_value::<Envelope>(invalid).is_err());
}
