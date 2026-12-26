use super::support::*;
use crate::browser::{download::destinations::Directory, identity, model::DownloadState};
use crate::runtime::paths::ProfilePaths;
fn scopes(root: &std::path::Path) -> (ProfilePaths, ProfilePaths) {
    let p = ProfilePaths::isolated(root);
    let original = identity::directory::load_or_create(&p).unwrap();
    let action = identity::IdentityAction::Create {
        name: "Another".into(),
        avatar_ref: None,
        color: None,
    };
    let (dir, id) = identity::directory::apply_action(&original, &action).unwrap();
    let id = id.unwrap();
    identity::directory::prepare_and_write(&p, &dir, Some(&id)).unwrap();
    (
        identity::storage::scoped_paths(&p, &original.default_id).unwrap(),
        identity::storage::scoped_paths(&p, &id).unwrap(),
    )
}
#[test]
fn other_identities_never_replace_another_owners_decision_or_receive_its_task_id() {
    let profile = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let path = out.path().join("shared.bin");
    std::fs::write(&path, b"user-owned").unwrap();
    let (a, b) = scopes(profile.path());
    let a = Harness::open(a);
    let b = Harness::open(b);
    let first = a.make_offer("https://one.example/", "shared.bin");
    let second = b.make_offer("https://two.example/", "shared.bin");
    let da = a.choose(&first.offer_id, &path, false).decision_id.unwrap();
    let result = b.choose(&second.offer_id, &path, false);
    assert!(result.reused_task_id.is_none());
    let db = result.decision_id.unwrap();
    let dto = b
        .manager
        .snapshot()
        .2
        .into_iter()
        .find(|d| d.decision_id == db)
        .unwrap();
    assert_eq!(dto.message_code.as_deref(), Some("target-reserved"));
    assert!(dto.task_id.is_none());
    assert!(b.manager.answer(&db, "overwrite").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"user-owned");
    a.manager.answer(&da, "cancel").unwrap();
    b.manager.answer(&db, "keep").unwrap();
    let next = b
        .choose(&second.offer_id, &path, false)
        .decision_id
        .unwrap();
    let fresh = b
        .manager
        .snapshot()
        .2
        .into_iter()
        .find(|d| d.decision_id == next)
        .unwrap();
    assert_eq!(fresh.message_code.as_deref(), Some("target-exists"));
}
#[test]
fn cold_profile_reserves_a_paused_download_without_starting_its_native_driver_or_network() {
    let profile = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let (a, b) = scopes(profile.path());
    let h = Harness::open(a);
    let server = TestServer::start(body_of(14000));
    server.set_default(Reply::resource_with(ResourceOptions {
        etag: Some("\"v1\"".into()),
        chunk_size: 1024,
        chunk_delay_ms: 45,
        ..Default::default()
    }));
    let (id, target) = h.start(&server.url("/reserved.bin"), out.path(), "reserved.bin");
    h.wait_for_sync(&id, std::time::Duration::from_secs(6), |t| {
        t.state == DownloadState::Downloading && t.received_bytes > 0
    });
    h.manager.pause(&id).unwrap();
    h.manager.prepare_exit().unwrap();
    drop(h);
    let second = Harness::open(b);
    let fresh = Directory::default();
    let view = fresh.snapshot(&second.manager.inner).unwrap();
    let dest = crate::browser::download::publish::resolve_target(target.to_str().unwrap()).unwrap();
    assert!(view.conflict(&dest));
    assert_eq!(server.request_count(), 1);
}
