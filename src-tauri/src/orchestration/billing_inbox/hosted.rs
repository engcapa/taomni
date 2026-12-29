//! Real private handles and link behavior on a disposable hosted profile.
//! The signing fixture is local to the unit process, never an issuer pin.
use super::*;
use crate::orchestration::store::snapshot::Directory;
use sha2::{Digest, Sha256};

#[test]
#[ignore = "Hosted QA only, requires a disposable directory with private permissions and hard links"]
fn native_agent_billing_inbox_private_delivery_reopen_and_link_denial() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().canonicalize().unwrap().join("profile");
    Directory::create(&profile).unwrap();
    let inbox = profile.join("billing-inbox");
    Directory::create(&inbox).unwrap();
    let f = Fixture::new();
    let app = || OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    let owner = app();
    let id = owner
        .with_store(|s| {
            let (id, epoch) = seed_session(s, &f, true, "session", true);
            s.fence_stopped_actor(&id, Some(epoch), &exit(true), 106)
                .unwrap();
            Ok(id)
        })
        .unwrap();
    let send = |owner: &OrchestrationService, action: Value| {
        request(
            owner,
            json!({"type":"inbox","generation":"generation-a","action":action}),
        )
    };
    let list = || json!({"type":"sources"});
    let start = send(&owner, list()).unwrap()["items"][0].clone();
    let manifest = |rows: &[String]| {
        f.sign(trust::PAGE_DOMAIN,&json!({
        "identity":f.identity(),"profileGeneration":"generation-a","issuedAtMs":120,"sequence":1,
        "previousSha256":start["headSha256"],"statementsSha256":rows.iter().map(|r|hex::encode(Sha256::digest(r.as_bytes()))).collect::<Vec<_>>()
    }))
    };
    let rows = signed(&f, &id, 1, 10, 60);
    let content = format!("{}\n{}\n", manifest(&rows), rows.join("\n"));
    let path = inbox.join(format!(
        "claude-code-{}-0000000000000001.jsonl",
        start["accountAlias"].as_str().unwrap()
    ));
    #[cfg(windows)]
    taomni_profile_locks::windows_private_files::write_private_atomic(
        &path,
        content.as_bytes(),
        false,
    )
    .unwrap();
    #[cfg(unix)]
    crate::orchestration::provider_private::write_private_file(&path, content.as_bytes()).unwrap();
    let review =
        || json!({"type":"review","sourceRef":start["sourceRef"],"after":start["headSha256"]});
    let apply = |view: &Value| {
        json!({"type":"apply","sourceRef":start["sourceRef"],"after":start["headSha256"],
        "review":view["review"],"confirmed":true})
    };
    let original = send(&owner, review()).unwrap();
    let copy = profile.join("other-link.jsonl");
    std::fs::hard_link(&path, &copy).unwrap();
    assert!(send(&owner, apply(&original)).is_err());
    assert!(send(&owner, review()).is_err());
    assert_eq!(send(&owner, list()).unwrap()["items"][0], start);
    assert_eq!(snapshot(&owner)["billing_turn_statements"], 0);
    std::fs::remove_file(&copy).unwrap();
    let fresh = send(&owner, review()).unwrap();
    send(&owner, apply(&fresh)).unwrap();
    assert_eq!(snapshot(&owner)["status"]["settledNano"], "70");
    drop(owner);
    let owner = app();
    assert_eq!(send(&owner, list()).unwrap()["items"][0], fresh["next"]);
    assert!(send(&owner, apply(&fresh)).is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), content);
}
