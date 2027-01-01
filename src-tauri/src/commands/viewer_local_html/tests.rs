use super::*;
use crate::viewer::local_html::service::Registry;
use serde_json::{Value, json};

fn run(owner: &Owner, request: Value) -> Result<Value, Failure> {
    let request = serde_json::from_value(request).unwrap();
    operation(owner, "main", request).map(|reply| serde_json::to_value(reply).unwrap())
}

#[test]
fn protocol_rejects_extra_authority_and_omitted_instance_or_generation() {
    let grant = json!({
        "op":"grant", "instance":"native-instance", "source":"local",
        "path":"fixture.html", "requestId":"user-gesture",
    });
    for field in [
        "owner",
        "label",
        "ownerWindow",
        "generation",
        "profile",
        "allowScripts",
        "allowNetwork",
        "developmentOrigin",
        "proxyMode",
        "network",
        "project",
        "expectedFile",
        "url",
    ] {
        let mut forged = grant.clone();
        forged[field] = json!("extra");
        assert!(
            serde_json::from_value::<Request>(forged).is_err(),
            "{field}"
        );
    }
    for invalid in [
        json!({"op":"beginExit","operationId":"renderer-supplied"}),
        json!({"op":"beginExit","label":"main"}),
        json!({"op":"reviewExit","operationId":"exit","window":"child"}),
        json!({"op":"claimExit","instance":"owner","notice":"a","round":"commit"}),
        json!({"op":"answerExit","notice":"a","accepted":true}),
        json!({"op":"commitExit","instance":"owner","operationId":"exit"}),
        json!({"op":"attach","label":"main"}),
        json!({"op":"vaultStatus","label":"main"}),
        json!({"op":"confirmCover","epoch":1,"owner":"main"}),
        json!({"op":"confirmCover","epoch":-1}),
        json!({"op":"confirmCover","instance":"main"}),
        json!({"op":"snapshot"}),
        json!({"op":"open","grantId":"id", "instance":"instance"}),
        json!({"op":"reload","id":"doc","instance":"instance"}),
        json!({"op":"close","id":"doc","generation":1}),
        json!({"op":"fetch","url":"https://example.test"}),
        json!({"op":"move","instance":"instance","target":"main"}),
        json!({"op":"focus","instance":"one","grantId":"grant","requestId":"r","target":"main"}),
        json!({"op":"focus","instance":"one","grantId":"grant"}),
        json!({"op":"acceptFocus","instance":"one","notice":"notice","id":"chosen"}),
        json!({"op":"cancelFocus","grantId":"grant","requestId":"r"}),
        json!({"op":"detach","instance":"x","documents":[],"activeId":"a","target":"preferred"}),
        json!({"op":"returnToMain","instance":"x","documents":[],"activeId":"a","target":"preferred"}),
        json!({"op":"returnToMain","instance":"x","documents":[{"id":"a","generation":1,"url":"extra"}],"activeId":"a"}),
        json!({"op":"returnToMain","documents":[],"activeId":"a"}),
        json!({"op":"declineReturn","instance":"x"}),
        json!({"op":"declineReturn","instance":"x","notice":"n","target":"main"}),
        json!({"op":"acceptReturn","instance":"x"}),
        json!({"op":"acceptReturn","instance":"x","notice":"n","activeId":"a"}),
        json!({"op":"detach","instance":"x","documents":[{"id":"a","generation":1,"url":"extra"}],"activeId":"a"}),
        json!({"op":"reopen","instance":"x","id":"a","generation":1,"requestId":"r","path":"other.html"}),
        json!({"op":"receiveDetach","instance":"x","label":"main"}),
    ] {
        assert!(serde_json::from_value::<Request>(invalid).is_err());
    }
}

#[test]
fn only_the_native_window_route_can_begin_exit_and_the_reply_is_a_plain_identifier() {
    let owner = Owner::new(&Arc::new(Registry::default()), "profile");
    for label in ["main", "plugin-mail", "html-preview-child"] {
        let request = serde_json::from_value(json!({"op":"beginExit"})).unwrap();
        assert_eq!(
            operation(&owner, label, request).unwrap_err().detail_id,
            "native-exit-required"
        );
    }
    let id = owner.begin_exit().unwrap().operation_id;
    assert_eq!(id.len(), 32);
    assert!(
        id.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    assert_eq!(
        serde_json::to_value(Reply::ExitOperation(id.clone())).unwrap(),
        json!(id)
    );
    assert!(owner.verify_exit(&id, Round::Review).is_err());
}

#[test]
fn native_instance_is_reused_until_destroy_and_old_callbacks_are_harmless() {
    let owner = Owner::new(&Arc::new(Registry::default()), "profile");
    let (a, first) = owner.attach_native("main").unwrap();
    assert!(first);
    assert_eq!(owner.attach_native("main").unwrap(), (a.clone(), false));
    owner.detach(&a);
    let (b, fresh) = owner.attach_native("main").unwrap();
    assert!(fresh);
    assert_ne!(a, b);
    owner.detach(&a);
    assert_eq!(
        run(&owner, json!({"op":"snapshot", "instance":a.instance}))
            .unwrap_err()
            .code,
        "STALE_OWNER"
    );
    assert_eq!(
        run(&owner, json!({"op":"snapshot", "instance":b.instance})).unwrap(),
        json!([])
    );
    owner.set_locked(true);
    assert!(run(&owner, json!({"op":"snapshot", "instance":b.instance})).is_err());
}

#[test]
fn grant_consumption_reload_and_close_use_native_identity_and_current_revision() {
    let owner = Owner::new(&Arc::new(Registry::default()), "profile");
    let instance = owner.attach("main").unwrap().instance;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("private-file.htm");
    std::fs::write(&path, b"<h1>offline</h1>").unwrap();
    let grant = run(
        &owner,
        json!({
            "op":"grant","instance":instance,"path":path,"source":"workspace","requestId":"request"
        }),
    )
    .unwrap();
    assert_eq!(grant["ownerWindow"], "main");
    let open = json!({
        "op":"open","instance":instance,"grantId":grant["grantId"],"requestId":"request"
    });
    let foreign = owner.attach("viewer-2").unwrap().instance;
    let mut forged = open.clone();
    forged["instance"] = json!(foreign);
    assert_eq!(run(&owner, forged).unwrap_err().code, "STALE_OWNER");
    let result = run(&owner, open.clone()).unwrap();
    assert_eq!(result["kind"], "opened");
    assert_eq!(result["preview"]["allowScripts"], false);
    assert_eq!(result["preview"]["source"], "workspace");
    assert!(run(&owner, open).is_err());
    let a = &result["preview"];
    let mut change =
        json!({"op":"reload","instance":instance,"id":a["id"],"generation":a["generation"]});
    let b = run(&owner, change.clone()).unwrap();
    assert_ne!(a["token"], b["token"]);
    change["op"] = json!("close");
    assert_eq!(
        run(&owner, change.clone()).unwrap_err().detail_id,
        "preview-generation"
    );
    change["generation"] = b["generation"].clone();
    assert_eq!(run(&owner, change).unwrap(), Value::Null);
    assert_eq!(
        run(&owner, json!({"op":"snapshot","instance":instance})).unwrap(),
        json!([])
    );
}

#[test]
fn attachment_needs_native_handoff_and_failure_never_echoes_private_paths() {
    let owner = Owner::new(&Arc::new(Registry::default()), "profile");
    let instance = owner.attach("main").unwrap().instance;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private-file.html");
    for (source, code, detail) in [
        (
            "mail-attachment",
            "POLICY_DENIED",
            "attachment-handoff-only",
        ),
        ("local", "NOT_FOUND", "missing"),
    ] {
        let failure = run(
            &owner,
            json!({
                "op":"grant","instance":instance, "path":path, "requestId":"id", "source":source
            }),
        )
        .unwrap_err();
        let wire = serde_json::to_value(failure).unwrap();
        assert_eq!(
            wire,
            json!({"code":code, "detailId":detail, "retryable":code=="NOT_FOUND"})
        );
        assert!(!wire.to_string().contains("private-file"));
    }
}
