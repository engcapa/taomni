use super::*;
use taomni_sync::{Approval, Outcome};
const SEED: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
struct Device {
    db: Connection,
    vault: DataKey,
    id: Uuid,
    wrapped: String,
}
impl Device {
    fn new(master: u8, code: &str) -> Self {
        let db = Connection::open_in_memory().unwrap();
        store::init_db(&db).unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        let vault = Zeroizing::new([master; 32]);
        let id = Key::parse(Kind::Totp, code).unwrap().id;
        let wrapped = execute(
            &db,
            &vault,
            Request::Pair {
                id,
                code: code.into(),
            },
        )
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned();
        assert!(!wrapped.contains(code));
        Self {
            db,
            vault,
            id,
            wrapped,
        }
    }
    fn add(&self, kind: &str) -> String {
        let input: MfaAccountInput = serde_json::from_value(
            serde_json::json!({"issuer":"test","kind":kind,"counter":42,"secret":SEED}),
        )
        .unwrap();
        store::insert_account(
            &self.db,
            &self.vault,
            &store::validate_input(&input).unwrap(),
        )
        .unwrap()
        .id
    }
    fn call(&self, action: Action) -> Result<Outcome> {
        let result = execute(
            &self.db,
            &self.vault,
            Request::Run {
                id: self.id,
                wrapped: self.wrapped.clone(),
                action,
            },
        )?;
        assert!(!result.to_string().contains(SEED));
        serde_json::from_value(result).map_err(integrity)
    }
    fn plan(&self, approval: Option<Approval>) -> Outcome {
        self.call(Action::Plan {
            listed: self.call(Action::Status).unwrap().known,
            approval,
        })
        .unwrap()
    }
    fn apply(&self) -> Option<taomni_sync::Packet> {
        let preview = self.plan(None).review.unwrap();
        assert_eq!(preview.excluded, 1);
        assert!(preview.conflicts.is_empty());
        let result = self.plan(Some(Approval {
            proof: preview.proof,
            ..Default::default()
        }));
        if let Some(p) = &result.pending {
            self.call(Action::Ack { op: p.op }).unwrap();
        }
        result.pending
    }
}
#[test]
fn migrates_across_vaults_without_moving_hotp_or_reusing_local_ids() {
    let code = Key::generate(Kind::Totp).unwrap();
    let a = Device::new(1, &code);
    let b = Device::new(2, &code);
    let source = a.add("totp");
    a.add("hotp");
    let hotp = b.add("hotp");
    let packet = a.apply().unwrap();
    b.call(Action::Receive { packet }).unwrap();
    assert_eq!(store::count_accounts(&b.db).unwrap(), 1);
    assert!(b.apply().is_none());
    let target = store::list_sealed(&b.db)
        .unwrap()
        .into_iter()
        .find(|s| s.account.kind == OtpKind::Totp)
        .unwrap();
    assert_ne!(source, target.account.id);
    assert!(store::open_secret(&a.vault, &target).is_err());
    assert_eq!(
        otp::encode_base32(&store::open_secret(&b.vault, &target).unwrap()),
        SEED
    );
    store::increment_counter(&b.db, &hotp).unwrap();
    assert!(b.apply().is_none());
    store::delete_account(&a.db, &source).unwrap();
    b.call(Action::Receive {
        packet: a.apply().unwrap(),
    })
    .unwrap();
    assert!(b.apply().is_none());
    let left = store::list_accounts(&b.db).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].counter, 43);
    store::reset(&b.db).unwrap();
    assert_eq!(b.call(Action::Status).err().unwrap(), "KEY_REQUIRED");
}
#[test]
fn duplicate_totp_across_devices_keeps_existing_account() {
    let code = Key::generate(Kind::Totp).unwrap();
    let a = Device::new(1, &code);
    let b = Device::new(2, &code);
    a.add("totp");
    a.add("hotp");
    let local = b.add("totp");
    b.add("hotp");
    b.call(Action::Receive {
        packet: a.apply().unwrap(),
    })
    .unwrap();
    b.apply();
    assert_eq!(store::count_accounts(&b.db).unwrap(), 2);
    assert!(store::get_account(&b.db, &local).unwrap().is_some());
}

#[test]
fn redacted_concurrent_metadata_can_be_resolved_through_tagged_host_rpc() {
    let code = Key::generate(Kind::Totp).unwrap();
    let a = Device::new(1, &code);
    let b = Device::new(2, &code);
    let account = a.add("totp");
    a.add("hotp");
    b.add("hotp");
    b.call(Action::Receive {
        packet: a.apply().unwrap(),
    })
    .unwrap();
    assert!(b.apply().is_none());
    a.db.execute(
        "UPDATE mfa_accounts SET note='private one' WHERE id=?",
        [account],
    )
    .unwrap();
    b.db.execute(
        "UPDATE mfa_accounts SET note='private two' WHERE kind='totp'",
        [],
    )
    .unwrap();
    b.call(Action::Receive {
        packet: a.apply().unwrap(),
    })
    .unwrap();
    let review = b.plan(None).review.unwrap();
    assert_eq!(review.conflicts.len(), 1);
    assert!(review.conflicts[0].sources[0].is_none());
    assert!(review.conflicts[0].sources[1].is_some());
    assert!(!serde_json::to_string(&review).unwrap().contains("private"));
    let request: Request = serde_json::from_value(serde_json::json!({
        "type":"run","id":b.id,"wrapped":b.wrapped,"action":{
            "action":"plan","listed":b.call(Action::Status).unwrap().known,
            "approval":{"proof":review.proof,"choices":{"0":1}}
        }
    }))
    .unwrap();
    let response = execute(&b.db, &b.vault, request).unwrap();
    assert!(!response.to_string().contains(SEED));
    assert!(!response.to_string().contains("private"));
    let accounts = store::list_accounts(&b.db).unwrap();
    assert!(
        accounts
            .iter()
            .any(|x| x.kind == OtpKind::Totp && x.note == "private one")
    );
}

#[test]
fn restoring_a_totp_snapshot_does_not_restore_hotp_or_expose_seeds() {
    let code = Key::generate(Kind::Totp).unwrap();
    let a = Device::new(5, &code);
    let saved = a.add("totp");
    let hotp = a.add("hotp");
    let packet = a.apply().unwrap();
    a.db.execute("DELETE FROM mfa_accounts WHERE id=?", [&saved])
        .unwrap();
    a.apply().unwrap();
    let action = |proof| Action::Restore {
        listed: a.call(Action::Status).unwrap().known,
        packet: taomni_sync::Packet {
            op: packet.op,
            data: packet.data.clone(),
        },
        proof,
    };
    let preview = a.call(action(None)).unwrap().review.unwrap();
    assert_eq!((preview.additions, preview.excluded), (1, 1));
    assert_eq!(store::count_accounts(&a.db).unwrap(), 1);
    let restored = a.call(action(Some(preview.proof))).unwrap();
    assert!(restored.pending.is_some());
    assert_eq!(store::count_accounts(&a.db).unwrap(), 2);
    assert!(store::get_sealed(&a.db, &hotp).unwrap().is_some());
    let totp = store::list_sealed(&a.db)
        .unwrap()
        .into_iter()
        .find(|s| s.account.kind == OtpKind::Totp)
        .unwrap();
    assert_eq!(
        otp::encode_base32(&store::open_secret(&a.vault, &totp).unwrap()),
        SEED
    );
}

#[test]
fn migration_checks_history_inside_owner_without_importing_or_draining_queue() {
    let code = Key::generate(Kind::Totp).unwrap();
    let a = Device::new(1, &code);
    let b = Device::new(2, &code);
    a.add("hotp");
    a.add("totp");
    let old = a.apply().unwrap();
    let local = b.add("totp");
    let counter = b.add("hotp");
    store::increment_counter(&b.db, &counter).unwrap();
    let preview = b.plan(None).review.unwrap();
    let outbox = b
        .plan(Some(Approval {
            proof: preview.proof,
            ..Default::default()
        }))
        .pending
        .unwrap();
    let changes = b.db.total_changes();
    let verify = |op: Uuid| {
        let request: Request = serde_json::from_value(serde_json::json!({
            "type":"run","id":b.id,"wrapped":b.wrapped,
            "action":{"action":"verify","packet":{"op":op,"data":old.data}}
        }))
        .unwrap();
        execute(&b.db, &b.vault, request)
    };
    let verified = verify(old.op).unwrap();
    assert!(!verified.to_string().contains(SEED));
    assert!(!verified.to_string().contains(&old.data));
    let outcome: Outcome = serde_json::from_value(verified).unwrap();
    assert_eq!(outcome.known, std::collections::BTreeSet::from([old.op]));
    assert!(outcome.pending.is_none() && outcome.review.is_none() && outcome.changed.is_empty());
    assert!(verify(Uuid::new_v4()).is_err());
    let state = b.call(Action::Status).unwrap();
    assert_eq!(state.known, std::collections::BTreeSet::from([outbox.op]));
    assert!(state.pending.unwrap().data == outbox.data);
    assert_eq!(
        store::get_account(&b.db, &counter)
            .unwrap()
            .unwrap()
            .counter,
        43
    );
    assert!(store::get_account(&b.db, &local).unwrap().is_some());
    assert_eq!(changes, b.db.total_changes());

    // Rewrapping is a local grant operation. It cannot acknowledge the old
    // outbox, change the space ID or invalidate the pre-switch credential.
    let new_grant = execute(
        &b.db,
        &b.vault,
        Request::Pair {
            id: b.id,
            code: code.to_string(),
        },
    )
    .unwrap();
    let new_grant = new_grant.as_str().unwrap();
    assert!(new_grant != b.wrapped);
    let readback = execute(
        &b.db,
        &b.vault,
        Request::Run {
            id: b.id,
            wrapped: new_grant.into(),
            action: Action::Status,
        },
    )
    .unwrap();
    let state: Outcome = serde_json::from_value(readback).unwrap();
    assert!(state.pending.unwrap().data == outbox.data);
    assert!(b.call(Action::Status).unwrap().pending.unwrap().data == outbox.data);
    assert_eq!(b.db.total_changes(), changes);
    store::reset(&b.db).unwrap();
    for grant in [new_grant, b.wrapped.as_str()] {
        assert!(
            execute(
                &b.db,
                &b.vault,
                Request::Recover {
                    id: b.id,
                    wrapped: grant.into()
                }
            )
            .is_err()
        );
    }
}

#[test]
fn recover_returns_only_the_bound_code_and_honors_reset_epoch() {
    let code = Key::generate(Kind::Totp).unwrap();
    let a = Device::new(1, &code);
    let b = Device::new(2, &code);
    a.add("hotp");
    a.add("totp");
    let recover = |host: &Device, id| {
        execute(
            &host.db,
            &host.vault,
            Request::Recover {
                id,
                wrapped: a.wrapped.clone(),
            },
        )
    };
    assert!(recover(&a, a.id).unwrap().as_str() == Some(code.as_str()));
    assert!(recover(&a, Uuid::new_v4()).is_err());
    assert!(recover(&b, a.id).is_err());
    store::meta_set(&a.db, EPOCH, Uuid::new_v4().as_bytes()).unwrap();
    assert!(recover(&a, a.id).is_err());
    assert!(
        serde_json::from_value::<Request>(serde_json::json!({
            "type":"run","id":a.id,"wrapped":a.wrapped,"action":{"action":"recover"}
        }))
        .is_err()
    );
}
