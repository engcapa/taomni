use super::*;
use crate::orchestration::worker_sessions::mariadb;
const USAGE: &str = "GRANT USAGE ON *.* TO `shape_reader`@`127.0.0.1` REQUIRE SSL";
const SELECT: &str =
    "GRANT SELECT (`name`, `shape_id`) ON `geometry`.`shapes` TO `shape_reader`@`127.0.0.1`";

fn check(rows: &[&str], public: bool) -> Result<()> {
    let target = serde_json::from_value(mariadb::example()).unwrap();
    let mut grants = Grants::default();
    for row in rows {
        grants.record(&target, row)?;
    }
    grants.complete(public)
}

#[test]
fn r1066_maria_requires_a_strict_login_envelope_with_tls_and_no_public_or_role_grants() {
    let opaque = USAGE.replace(
        " REQUIRE SSL",
        &format!(" IDENTIFIED BY PASSWORD '*{}' REQUIRE SSL", "A".repeat(40)),
    );
    assert!(check(&[SELECT, USAGE], false).is_ok());
    assert!(check(&[&opaque, SELECT], false).is_ok());
    assert!(check(&[&opaque, SELECT], true).is_err());
    for denied in [
        USAGE.replace(" REQUIRE SSL", ""),
        USAGE.replace("127.0.0.1", "%"),
        USAGE.replace("USAGE", "SELECT"),
        USAGE.replace("REQUIRE SSL", "REQUIRE NONE"),
        opaque.replace("AAA", "xx"),
        format!("{USAGE} WITH GRANT OPTION"),
        format!("{USAGE} GRANT UPDATE"),
    ] {
        assert!(check(&[&denied, SELECT], false).is_err());
    }
    assert!(
        check(
            &[USAGE, SELECT, "GRANT `aux` TO `shape_reader`@`127.0.0.1`"],
            false
        )
        .is_err()
    );
    assert!(check(&[USAGE, SELECT, USAGE], false).is_err());
    assert!(check(&[SELECT], false).is_err());
    assert!(check(&[USAGE], false).is_err());
}

#[test]
fn r1066_maria_column_grants_are_exact_and_unknown_grant_syntax_is_never_discarded() {
    for rejected in [
        SELECT.replace("name", "hidden"),
        SELECT.replace("shape_id", "name"),
        SELECT.replace("name`, `shape_id", "name"),
        SELECT.replace("name", "name`,`secret"),
        SELECT.replace("SELECT", "REFERENCES"),
        SELECT.replace("geometry", "other"),
        SELECT.replace("shapes", "other"),
        SELECT.replace("shape_reader", "admin"),
        SELECT.replace(" (`name`, `shape_id`)", ""),
        format!("{SELECT} WITH GRANT OPTION"),
        format!("{SELECT}; UPDATE"),
    ] {
        assert!(check(&[USAGE, &rejected], false).is_err());
    }
    assert!(check(&[USAGE, SELECT, SELECT], false).is_err());
}

#[test]
fn r1066_maria_control_requires_a_separate_session_on_the_same_enrolled_server_and_object() {
    let origin = Identity {
        thread: 8,
        target: "original".into(),
    };
    let other = |thread, target: &str| Identity {
        thread,
        target: target.into(),
    };
    assert!(origin.control(&other(7, "original")));
    assert!(!origin.control(&origin));
    assert!(!origin.control(&other(0, "original")));
    assert!(!origin.control(&other(7, "replacement")));
    assert!(PROOF.contains("CURRENT_ROLE() IS NULL"));
    assert!(PROOF.contains("SSL_CIPHER"));
    assert!(PROOF.contains("server_uid"));
    assert!(PROOF.contains("tx_read_only=1"));
    assert!(!PROOF.contains("server_uuid"));
}
