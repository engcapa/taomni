use super::*;
use crate::{
    Session as Browser,
    pages::{Request, contexts::Root},
};

fn packet(kind: u8, w: u32, id: u32) -> Vec<u8> {
    let mut data = vec![0; 28];
    data[3] = kind;
    data[12..16].copy_from_slice(&w.to_le_bytes());
    data[16..20].copy_from_slice(&1u32.to_le_bytes());
    data[20..24].copy_from_slice(&id.to_le_bytes());
    if kind == 8 {
        data.extend_from_slice(b"https://a.test\nhttps://b.test");
    }
    data
}

fn issue(binding: &mut Binding, id: u32) -> u32 {
    let mut data = packet(8, 1, id);
    binding.event(&mut data).unwrap();
    u32::from_le_bytes(data[12..16].try_into().unwrap())
}

fn decide(binding: &mut Binding, id: u32, action: &str) -> Option<Value> {
    let bytes = serde_json::to_vec(&json!({"kind":"mediaDecision","action":action,"document":1,
        "request":id,"sequence":1,"viewport":1}))
    .unwrap();
    binding
        .command(&bytes)
        .unwrap()
        .map(|result| serde_json::from_slice(&result).unwrap())
}

#[test]
fn exact_embedding_denial_survives_restart_and_overrides_even_a_forged_grant() {
    let dir = tempfile::tempdir().unwrap();
    let app = Browser::open(&dir.path().canonicalize().unwrap()).unwrap();
    let owner = serde_json::from_value::<Request>(crate::pages::tests::request(&app))
        .unwrap()
        .resolve(&app)
        .unwrap()
        .owner;
    let root = Root::claim(app.store.data_path(), &owner).unwrap();
    let mut binding = Binding::new(&root, owner.identity, Some(app.denials.clone()));
    assert_eq!(issue(&mut binding, 1), 1);
    decide(&mut binding, 1, "block");
    binding.event(&mut packet(9, 4, 1)).unwrap();
    assert_eq!(issue(&mut binding, 2), 1);
    decide(&mut binding, 2, "block");
    binding.event(&mut packet(9, 0, 2)).unwrap();
    let rules = Denials::open(&app.store);
    let mut next = Binding::new(&root, owner.identity, Some(rules.clone()));
    assert_eq!(issue(&mut next, 1), 257);
    assert_eq!(
        decide(&mut next, 1, "allowSession").unwrap()["action"],
        "deny"
    );
    let other = Uuid::new_v4();
    let site = rules.summary(&owner.identity.to_string());
    let id = serde_json::from_value(site[0]["id"].clone()).unwrap();
    assert_eq!(site[0]["top"], "https://b.test");
    assert_eq!(rules.summary(&other.to_string()), json!([]));
    assert!(rules.clear(&other.to_string(), id, || Ok(())).is_err());
    rules
        .clear(&owner.identity.to_string(), id, || Ok(()))
        .unwrap();
    assert_eq!(
        Denials::open(&app.store).summary(&owner.identity.to_string()),
        json!([])
    );
}

#[test]
fn start_and_stop_receipts_manage_session_permissions_and_private_denial_never_touches_disk() {
    let dir = tempfile::tempdir().unwrap();
    let app = Browser::open(&dir.path().canonicalize().unwrap()).unwrap();
    let owner = serde_json::from_value::<Request>(crate::pages::tests::request(&app))
        .unwrap()
        .resolve(&app)
        .unwrap()
        .owner;
    let root = Root::temporary(app.store.data_path(), &owner).unwrap();
    let mut first = Binding::new(&root, owner.identity, None);
    let mut other = Binding::new(&root, owner.identity, None);
    assert_eq!(issue(&mut first, 1), 1);
    decide(&mut first, 1, "allowSession");
    first.event(&mut packet(9, 1, 1)).unwrap();
    assert_eq!(issue(&mut other, 1), 1);
    first.event(&mut packet(9, 2, 1)).unwrap();
    assert_eq!(issue(&mut other, 2), 513);
    decide(&mut other, 2, "allowSession");
    other.event(&mut packet(9, 8, 2)).unwrap();
    assert_eq!(issue(&mut other, 5), 1);
    decide(&mut other, 5, "allowSession");
    other.event(&mut packet(9, 2, 5)).unwrap();
    assert_eq!(issue(&mut other, 6), 513);
    decide(&mut first, 1, "revoke");
    assert_eq!(issue(&mut other, 3), 1);
    decide(&mut other, 3, "block");
    other.event(&mut packet(9, 0, 3)).unwrap();
    assert_eq!(issue(&mut other, 4), 257);
    // An older OS denial must not clear a later explicit private block.
    other.event(&mut packet(9, 8, 5)).unwrap();
    assert_eq!(issue(&mut other, 7), 257);
    assert!(!app.store.data_path().join(FILE).exists());
}
