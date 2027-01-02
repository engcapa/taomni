//! Isolated full-Core route and a real Git-produced pack. The retained
//! index/worker ledger is the existing synthetic fixture, not a live user
//! checkout or proof of worker execution, application UI or OS acceptance.
use super::*;
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn packed_op(sub: &str, action: Value) -> Value {
    json!({"type":"retainedPackedConflicts","subscriptionId":sub,"action":action})
}

fn packed_call(f: &Fixture, sub: &str, action: Value) -> Result<Value> {
    f.call("main", packed_op(sub, action))
}

fn pack_source(f: &Fixture) -> (PathBuf, PathBuf) {
    // Build the pack in a different disposable repository using actual
    // Git canonical object bytes. Copy only .pack/.idx into the fixture.
    let tmp = f._temp.path().canonicalize().unwrap().join("pack-source");
    fs::create_dir(&tmp).unwrap();
    let git = |args: &[&str], input: &[u8]| {
        let mut child = Command::new("git")
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(&tmp)
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "pack.writeReverseIndex=false",
            ])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-q", "--object-format=sha1"], b"");
    let mut list = String::new();
    for bytes in [BASE, OURS, THEIRS] {
        let id = git(&["hash-object", "-w", "--stdin"], bytes);
        assert_eq!(id, hex::encode(oid(bytes)));
        list.push_str(&id);
        list.push('\n');
    }
    let source = tmp.join(".git/objects/pack/pack");
    let id = git(
        &[
            "pack-objects",
            "--window=0",
            "--depth=0",
            "--no-reuse-delta",
            "--no-reuse-object",
            source.to_str().unwrap(),
        ],
        list.as_bytes(),
    );
    let target = f.origin.repo.common.join("objects/pack");
    fs::create_dir_all(&target).unwrap();
    private(&target, 0o700);
    let copy = |suffix: &str| {
        let name = format!("pack-{id}.{suffix}");
        let dest = target.join(&name);
        create(
            &dest,
            &fs::read(source.parent().unwrap().join(name)).unwrap(),
            0o400,
        );
        dest
    };
    let data = copy("pack");
    let idx = copy("idx");
    for bytes in [BASE, OURS, THEIRS] {
        fs::remove_file(object_path(f, bytes)).unwrap();
    }
    (data, idx)
}

fn ready_packed() -> (Fixture, PathBuf, PathBuf) {
    let mut f = unsealed(2, false);
    let (pack, index) = pack_source(&f);
    bind(&f);
    unresolved(&mut f);
    (f, pack, index)
}

fn start_packed(f: &Fixture, sub: &str) -> Value {
    packed_call(f, sub, json!({"type":"inspect","worktreeId":ID})).unwrap()
}

#[test]
fn r2916_packed_owner_observation_uses_a_distinct_single_use_consent_and_no_mutation_route() {
    let (f, pack, index) = ready_packed();
    let sub = subscriber(&f);
    let other = subscriber(&f);
    let original = f.state();
    let files = [
        fs::read(path(&f)).unwrap(),
        fs::read(&pack).unwrap(),
        fs::read(&index).unwrap(),
        fs::read(f.origin.checkout.join("guide.txt")).unwrap(),
    ];
    assert_eq!(begin(&f, &sub)["status"], "protected");
    let inspected = start_packed(&f, &sub);
    assert_eq!(inspected["status"], "inspection", "{inspected}");
    assert_eq!(inspected.as_object().unwrap().len(), 22);
    assert_eq!(inspected["subscriptionId"], sub);
    assert_eq!(inspected["indexScope"]["conflicts"]["storage"], "packed");
    let req = confirm("compare", &inspected);
    // Neither another main subscriber nor the existing loose action can
    // consume this independently reviewed packed scope.
    assert!(run(&f, &sub, req.clone()).is_err());
    assert!(packed_call(&f, &other, req.clone()).is_err());
    assert!(f.call("detached", packed_op(&sub, req.clone())).is_err());
    assert!(packed_call(&f, &sub, confirm("keep", &inspected)).is_err());
    let mut extra = req.clone();
    extra["object"] = json!("arbitrary");
    assert!(packed_call(&f, &sub, extra).is_err());
    let report = packed_call(&f, &sub, req.clone()).unwrap();
    assert_eq!(report["status"], "conflictsReport", "{report}");
    assert_eq!(report.as_object().unwrap().len(), 19);
    assert_eq!(report["indexScope"], inspected["indexScope"]);
    assert_eq!(report["inspection"], inspected["review"]);
    assert!(report["review"].is_null());
    assert_eq!(report["quarantined"], true);
    assert_eq!(report["gitStatusChecked"], false);
    for hidden in [
        "guide.txt",
        "sensitive local",
        "sensitive remote",
        &hex::encode(oid(OURS)),
        "checkout",
        "repoRoot",
        "pack-",
    ] {
        assert!(!report.to_string().contains(hidden), "{hidden}");
    }
    assert!(packed_call(&f, &sub, req).is_err());
    let recovery = json!({"type":"conflictRecovery","subscriptionId":sub,"side":"ours","action":{"type":"inspect","worktreeId":ID}});
    let result = f.call("main", recovery);
    assert!(result.as_ref().is_err() || result.unwrap()["status"] == "unavailable");
    assert!(saved(&f).is_none());
    assert_eq!(f.state(), original);
    assert_eq!(
        [
            fs::read(path(&f)).unwrap(),
            fs::read(&pack).unwrap(),
            fs::read(&index).unwrap(),
            fs::read(f.origin.checkout.join("guide.txt")).unwrap()
        ],
        files
    );
    active(&f);
}

#[test]
fn r2917_packed_route_never_backfills_a_loose_origin_and_drops_revoked_or_replaced_evidence() {
    let loose = ready(2);
    assert_eq!(
        start_packed(&loose, &subscriber(&loose))["status"],
        "protected"
    );
    let (f, pack, _) = ready_packed();
    let owner = subscriber(&f);
    let inspected = start_packed(&f, &owner);
    assert_eq!(inspected["status"], "inspection");
    assert!(f.owner.unsubscribe_window(&owner, "main"));
    assert!(packed_call(&f, &owner, confirm("compare", &inspected)).is_err());
    let owner = subscriber(&f);
    let inspected = start_packed(&f, &owner);
    assert_eq!(inspected["status"], "inspection");
    // Byte-identical replacement no longer proves either original identity.
    let bytes = fs::read(&pack).unwrap();
    let prior = f._temp.path().join("prior-pack");
    fs::rename(&pack, &prior).unwrap();
    create(&pack, &bytes, 0o400);
    let reply = packed_call(&f, &owner, confirm("compare", &inspected));
    assert!(reply.is_err() || reply.unwrap()["status"] == "protected");
    assert!(saved(&f).is_none());
    active(&f);
}

#[test]
fn r2918_packed_compare_requires_a_positive_owner_confirmation_and_rejects_unknown_wire_options() {
    let (f, _, _) = ready_packed();
    let sub = subscriber(&f);
    let inspected = start_packed(&f, &sub);
    assert_eq!(inspected["status"], "inspection");
    let mut denied = confirm("compare", &inspected);
    denied["confirmed"] = json!(false);
    assert!(packed_call(&f, &sub, denied).is_err());
    assert!(packed_call(&f, &sub, confirm("compare", &inspected)).is_err());
    for action in ["save", "restore", "keep", "reconcile", "inspectFiles"] {
        assert!(packed_call(&f, &sub, json!({"type":action,"worktreeId":ID})).is_err());
    }
    let op = packed_op(
        &sub,
        json!({"type":"inspect","worktreeId":ID,"path":"/not-a-caller-option"}),
    );
    assert!(f.call("main", op).is_err());
    active(&f);
}
