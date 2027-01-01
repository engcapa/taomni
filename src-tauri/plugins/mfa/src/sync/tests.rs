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
