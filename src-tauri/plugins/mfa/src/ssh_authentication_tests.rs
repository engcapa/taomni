use super::*;
use taomni_mfa_api::ssh_authentication::{Binding, Recipient};
use taomni_mfa_engine::models::ValidAccount;

struct Fixture {
    db: Connection,
    key: DataKey,
    account: store::MfaAccount,
    now: i64,
}

impl Fixture {
    fn new() -> Self {
        let db = Connection::open_in_memory().unwrap();
        store::init_db(&db).unwrap();
        let key = Zeroizing::new([7; 32]);
        let input = ValidAccount {
            issuer: format!("Taomni SSH SHA256:{}", "B".repeat(43)),
            account_name: "observer@example.invalid:22".into(),
            group: String::new(),
            note: String::new(),
            kind: otp::OtpKind::Totp,
            algorithm: otp::OtpAlgorithm::Sha256,
            digits: 6,
            period: 30,
            counter: 0,
            secret: Zeroizing::new(vec![6; 32]),
        };
        let account = store::insert_account(&db, &key, &input).unwrap();
        let now = (account.created_at / WINDOW_MS + 1) * WINDOW_MS + 1000;
        Self {
            db,
            key,
            account,
            now,
        }
    }

    fn pair(&self) -> (Recipient, Request) {
        let binding = Binding {
            account_id: self.account.id.clone(),
            issuer: self.account.issuer.clone(),
            account_name: self.account.account_name.clone(),
            operation_id: "a6ad52e6-fda2-4f97-b38f-e8620c7aef43".into(),
            round_id: "79eb7975-04a6-4e3f-a93e-d8f53e512175".into(),
            context_digest: "b".repeat(64),
            issued_at_ms: self.now - 500,
            expires_at_ms: self.now + 10_000,
            window: (self.now / WINDOW_MS) as u64,
        };
        let (recipient, wire) = Recipient::create(binding, self.now).unwrap();
        (recipient, serde_json::from_value(wire).unwrap())
    }

    fn current(&self) -> store::MfaAccount {
        store::get_account(&self.db, &self.account.id)
            .unwrap()
            .unwrap()
    }

    fn respond(&mut self, request: Request) -> Result<serde_json::Value, String> {
        let tx = self.db.transaction().unwrap();
        let wire = answer(&tx, &self.key, request, self.now)?;
        tx.commit().unwrap();
        Ok(wire)
    }
}

#[test]
fn r746_the_host_seals_only_the_current_approved_time_step_and_commits_its_use() {
    let mut f = Fixture::new();
    let (recipient, request) = f.pair();
    let step = request.binding.window;
    let wire = f.respond(request).unwrap();
    assert_eq!(wire.as_object().unwrap().len(), 2);
    let code = recipient
        .open(serde_json::from_value(wire).unwrap(), f.now)
        .unwrap();
    let expected = Zeroizing::new(otp::hotp(&[6; 32], step, 6, f.account.algorithm));
    assert!(*code == *expected);
    assert_eq!(f.current().last_used_at, Some(f.now));
    assert_eq!(f.current().use_count, 1);
    let (_, mut later) = f.pair();
    later.binding.round_id = "8068c249-9a6b-4c79-ad4f-e2df95302851".into();
    assert_eq!(f.respond(later).unwrap_err(), UNAVAILABLE);
    assert_eq!(f.current().use_count, 1);
    f.now += WINDOW_MS;
    let (_, next) = f.pair();
    f.respond(next).unwrap();
    assert_eq!(f.current().use_count, 2);
}

#[test]
fn r746_account_or_host_mismatch_and_unrecognized_legacy_rows_fail_without_updates() {
    for mutation in [
        "issuer='other'",
        "account_name='other'",
        "digits=8",
        "period=60",
        "counter=1",
        "kind='hotp'",
        "kind='nonsense'",
        "algorithm='unknown'",
        "use_count=-1",
        "updated_at=9223372036854775807",
        "last_used_at=9223372036854775807",
        "secret_ct=zeroblob(16)",
    ] {
        let mut f = Fixture::new();
        let (_, request) = f.pair();
        f.db.execute(&format!("UPDATE mfa_accounts SET {mutation}"), [])
            .unwrap();
        let before = f.current();
        assert_eq!(f.respond(request).unwrap_err(), UNAVAILABLE, "{mutation}");
        assert_eq!(before, f.current());
    }
}

#[test]
fn r746_no_credential_outside_a_live_transaction_or_after_a_cancelled_commit() {
    let mut f = Fixture::new();
    let (_, request) = f.pair();
    assert!(answer(&f.db, &f.key, request, f.now).is_err());
    let (_, request) = f.pair();
    let pending = std::cell::Cell::new(false);
    let result = crate::store::transaction(
        &mut f.db,
        || {
            if pending.get() {
                Err(crate::store::unavailable())
            } else {
                Ok(())
            }
        },
        |conn| {
            let response = answer(conn, &f.key, request, f.now).map_err(crate::business_error)?;
            assert_eq!(
                store::get_account(conn, &f.account.id)
                    .unwrap()
                    .unwrap()
                    .last_used_at,
                Some(f.now)
            );
            pending.set(true);
            Ok(response)
        },
    );
    assert!(pending.get() && result.is_err());
    assert_eq!(f.current(), f.account);
    f.db.execute_batch(
        "CREATE TRIGGER block_use AFTER UPDATE ON mfa_accounts
        BEGIN UPDATE mfa_accounts SET last_used_at=NULL; END;",
    )
    .unwrap();
    let (_, request) = f.pair();
    assert!(f.respond(request).is_err());
    assert_eq!(f.current(), f.account);
}

#[test]
fn r746_manual_usage_cannot_rewind_a_future_marker_and_missing_binding_is_never_accepted() {
    let f = Fixture::new();
    f.db.execute(
        "UPDATE mfa_accounts SET last_used_at=?1",
        [f.now + WINDOW_MS],
    )
    .unwrap();
    let current = store::mark_used(&f.db, &f.account.id).unwrap().unwrap();
    assert_eq!(current.last_used_at, Some(f.now + WINDOW_MS));
    for value in [
        serde_json::json!({}),
        serde_json::json!({"id": f.account.id, "code":"extra"}),
    ] {
        assert!(crate::commands::parse(taomni_mfa_api::SSH_TOTP_METHOD, Some(value)).is_err());
    }
}
