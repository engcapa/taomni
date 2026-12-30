//! Production owner requests over the original synthetic filesystem
//! and SQLite fixtures. No command or real repository is opened here.
use super::*;
const POLICY4: &str = "worktree.staging.observation.v4";

fn encoded(payload: &[u8], flags: Option<u16>, intent: bool) -> Vec<u8> {
    let mut index = index_bytes(payload, false);
    index.truncate(74);
    index[7] = 4;
    if let Some(extra) = flags {
        index[72] |= 0x40;
        index.extend_from_slice(&extra.to_be_bytes());
    }
    index.extend_from_slice(b"\0guide.txt\0");
    if intent {
        index[11] = 2;
        let empty = index_bytes(b"", false);
        index.extend_from_slice(&empty[12..72]);
        // Reuse all nine previous bytes, then append "-more".
        index.extend_from_slice(b"\x40\x0e\x20\0\0-more\0");
    }
    let sum = Sha1::digest(&index);
    index.extend_from_slice(&sum);
    index
}

fn seeded(body: &[u8], recorded: bool) -> Fixture {
    let mut f = original();
    private_root(
        &f._temp.path().canonicalize().unwrap(),
        &f.origin.repo.common,
    );
    put(&f, body);
    if recorded {
        remember_index(&f);
    }
    held(&mut f);
    f
}
fn mixed() -> Fixture {
    seeded(&encoded(b"staged draft", Some(0x4000), true), true)
}
fn approve4(report: &Value) -> Value {
    let mut action = confirm("keep", report);
    action["reviewedEntries"] = report["staging"]["details"].clone();
    action
}
fn operation(sub: &str, mut action: Value) -> Value {
    let expected = action.as_object_mut().unwrap().remove("reviewedEntries");
    let mut op = json!({"type":"retainedIndexV4","subscriptionId":sub,"action":action});
    if let Some(rows) = expected {
        op["reviewedEntries"] = rows;
    }
    op
}
fn run4(f: &Fixture, sub: &str, action: Value) -> Result<Value> {
    f.call("main", operation(sub, action))
}
fn inspect4(f: &Fixture, sub: &str) -> Value {
    run4(f, sub, json!({"type":"inspect","worktreeId":ID})).unwrap()
}
pub(super) fn compare4(f: &Fixture, sub: &str) -> Value {
    let view = inspect4(f, sub);
    assert_eq!(view["status"], "inspection", "{view}");
    assert_eq!(view["indexScope"]["format"], 4);
    assert_eq!(view["subscriptionId"], sub);
    assert_eq!(view.as_object().unwrap().len(), 22);
    let action = confirm("compare", &view);
    let report = run4(f, sub, action.clone()).unwrap();
    assert_eq!(report["status"], "indexV4Report", "{report}");
    assert_eq!(report.as_object().unwrap().len(), 20);
    assert_eq!(report["indexScope"], view["indexScope"]);
    assert_eq!(report["subscriptionId"], sub);
    assert_eq!(report["gitStatusChecked"], false);
    assert_eq!(report["quarantined"], true);
    assert!(run4(f, sub, action).is_err());
    for secret in [
        "guide.txt",
        "-more",
        "staged draft",
        "private reason",
        TREE,
        REFERENCE,
        "semantic",
        "image",
        "checkout",
    ] {
        assert!(!report.to_string().contains(secret), "{secret}");
    }
    report
}
pub(super) fn keep4(f: &Fixture, sub: &str, report: &Value) -> Value {
    let cmd = approve4(report);
    let receipt = run4(f, sub, cmd.clone()).unwrap();
    assert_eq!(receipt["status"], "indexV4Observed");
    assert_eq!(receipt["format"], 4);
    assert_eq!(receipt["review"], report["review"]);
    assert_eq!(receipt["subscriptionId"], sub);
    assert_eq!(receipt["cleanupPending"], true);
    assert_eq!(receipt["quarantined"], true);
    assert_eq!(receipt.as_object().unwrap().len(), 16);
    assert!(run4(f, sub, cmd).is_err());
    receipt
}

#[test]
fn r826_compressed_witness_keeps_real_hidden_differences_and_intents_separate_from_deletion() {
    let f = mixed();
    let sub = subscriber(&f);
    let old = f.state();
    let before = fs::read(path(&f)).unwrap();
    let proof = witness(&f);
    assert!(proof.v4() && !proof.v3());
    assert_eq!(json!(proof)["format"], "dirc4");
    assert!(
        IndexGuard::inspect(&f.origin.repo.root, &f.origin.checkout)
            .unwrap()
            .hold()
    );
    for prior in [start(&f), view(&f), inspect(&f), inspect3(&f, &sub)] {
        assert_eq!(prior["status"], "protected");
    }
    let report = compare4(&f, &sub);
    let stage = &report["staging"];
    assert_eq!(stage["original"], "exact");
    assert_eq!(stage["knownEntriesMatchPublished"], false);
    assert_eq!(stage["diskMatchesPublished"], true);
    assert_eq!(stage["staged"], 1);
    assert_eq!(
        stage["details"],
        json!([
            {"position":1,"role":"skipped","state":"contentOnly"},
            {"position":2,"role":"intent","state":"missing"}
        ])
    );
    assert!(report["review"].is_string());
    assert!(local(&f).is_none());
    assert!(check3(&f, &sub, confirm("keep", &report)).is_err());
    let receipt = keep4(&f, &sub, &report);
    let kept = local(&f).unwrap();
    let audit:String=f.owner.store_guard().unwrap().conn.query_row(
        "SELECT result FROM audit_log WHERE actor='desktop:main' AND policy=?1 AND decision='observed'",
        [POLICY4],|r|r.get(0)).unwrap();
    assert_eq!(audit.len(), 64);
    for value in [kept.to_string(), receipt.to_string(), audit] {
        for forbidden in [
            "guide.txt",
            "staged draft",
            "details",
            "skipped",
            "contentOnly",
            "intent",
            BRANCH,
            TREE,
            REFERENCE,
        ] {
            assert!(!value.contains(forbidden));
        }
    }
    let again = compare4(&f, &sub);
    assert_eq!(again["observation"], "same");
    assert_eq!(again["indexScope"]["observedAtMs"], receipt["recordedAtMs"]);
    assert!(again["review"].is_null());
    assert_eq!(fs::read(path(&f)).unwrap(), before);
    assert_eq!(
        fs::read(f.origin.checkout.join("guide.txt")).unwrap(),
        b"original"
    );
    assert_eq!(f.state(), old);
    assert!(saved(&f).is_none());
    active(&f);
}

#[test]
fn r826_normal_compressed_entries_stay_held_and_a_legacy_snapshot_never_supplies_a_receipt() {
    for recorded in [false, true] {
        let f = seeded(&encoded(b"original", None, false), recorded);
        let sub = subscriber(&f);
        let report = compare4(&f, &sub);
        assert_eq!(report["indexScope"]["recorded"], recorded);
        assert_eq!(report["staging"]["knownEntriesMatchPublished"], true);
        assert_eq!(
            report["staging"]["details"],
            json!([{"position":1,"role":"ordinary","state":"unchanged"}])
        );
        assert_eq!(report["review"].is_string(), recorded);
        if recorded {
            keep4(&f, &sub, &report);
        } else {
            assert_eq!(report["staging"]["original"], "unavailable");
            assert!(local(&f).is_none());
        }
        assert!(
            IndexGuard::inspect(&f.origin.repo.root, &f.origin.checkout)
                .unwrap()
                .hold()
        );
        active(&f);
    }
}

#[test]
fn r826_compressed_commands_are_bound_to_the_one_current_main_owner_and_never_accept_v2_or_v3_tickets()
 {
    let f = mixed();
    let original = subscriber(&f);
    let other = subscriber(&f);
    let view = inspect4(&f, &original);
    let cmd = confirm("compare", &view);
    assert!(stage(&f, cmd.clone()).is_err());
    assert!(check3(&f, &original, cmd.clone()).is_err());
    assert!(run4(&f, &other, cmd.clone()).is_err());
    assert!(f.call("other", operation(&original, cmd.clone())).is_err());
    let dismiss = json!({"type":"dismiss","review":view["review"]});
    assert!(check3(&f, &original, dismiss.clone()).is_err());
    assert!(run4(&f, &other, dismiss.clone()).is_err());
    assert_eq!(run4(&f, &original, dismiss).unwrap()["status"], "dismissed");
    assert!(run4(&f, &original, cmd).is_err());
    let report = compare4(&f, &original);
    let command = approve4(&report);
    assert!(f.owner.unsubscribe(&original));
    assert!(run4(&f, &original, command.clone()).is_err());
    assert!(run4(&f, &other, command).is_err());
    let stale = compare4(&f, &other);
    f.set("UPDATE settings SET value_json=json_set(value_json,'$.created',1) WHERE key='artifact.retire.v1.reconcile'");
    assert!(run4(&f, &other, approve4(&stale)).is_err());
    let locked = compare4(&f, &other);
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(run4(&f, &other, approve4(&locked)).is_err());
    assert!(local(&f).is_none());
    active(&f);
    let v3 = extended(b"original", 0x4000, true);
    let sub = subscriber(&v3);
    let old = compare3(&v3, &sub);
    assert!(run4(&v3, &sub, approve4(&old)).is_err());
    assert_eq!(inspect4(&v3, &sub)["status"], "protected");
    assert!(local(&v3).is_none());
}

#[test]
fn r826_compressed_differences_cannot_be_saved_after_original_index_or_disk_replacement() {
    for issue in [
        "duplicate",
        "same",
        "reencoded",
        "alias",
        "v2",
        "v3",
        "prefix",
        "flags",
        "lock",
        "disk",
        "authority",
    ] {
        let f = mixed();
        let sub = subscriber(&f);
        let plan = compare4(&f, &sub);
        let file = path(&f);
        match issue {
            "duplicate" => fs::hard_link(&file, file.with_extension("link")).unwrap(),
            "same" => {
                fs::rename(&file, file.with_extension("kept")).unwrap();
                put(&f, &encoded(b"staged draft", Some(0x4000), true));
            }
            "reencoded" => {
                // The same two reconstructed names and entry flags can
                // have different byte-level compression. No reuse.
                let mut raw = fs::read(&file).unwrap();
                raw.truncate(raw.len() - 20);
                assert!(raw.ends_with(b"\0-more\0"));
                raw.truncate(raw.len() - 7);
                raw.extend_from_slice(b"\x09guide.txt-more\0");
                let checksum = Sha1::digest(&raw);
                raw.extend_from_slice(&checksum);
                fs::write(&file, raw).unwrap();
            }
            "alias" => put_alias(&file),
            "v2" => fs::write(&file, index_bytes(b"original", false)).unwrap(),
            "v3" => fs::write(&file, extended_bytes(b"original", 0x4000)).unwrap(),
            "prefix" => {
                let mut raw = fs::read(&file).unwrap();
                raw.truncate(raw.len() - 20);
                raw[76] = 1;
                let checksum = Sha1::digest(&raw);
                raw.extend_from_slice(&checksum);
                fs::write(&file, raw).unwrap();
            }
            "flags" => fs::write(&file, encoded(b"staged draft", None, true)).unwrap(),
            "lock" => private_file(&file.with_extension("lock"), b"held"),
            "disk" => fs::write(f.origin.checkout.join("guide.txt"), b"new draft").unwrap(),
            _ => f.set("DELETE FROM audit_log WHERE policy='worktree.preserved.index.v1'"),
        }
        let actual = run4(&f, &sub, approve4(&plan));
        assert!(
            actual.is_err() || actual.unwrap()["status"] == "protected",
            "{issue}"
        );
        assert!(local(&f).is_none());
        if matches!(issue, "same" | "reencoded") {
            let fresh = compare4(&f, &sub);
            assert_eq!(fresh["staging"]["original"], "metadata");
            assert!(fresh["review"].is_null());
        }
        if issue == "flags" {
            let fresh = compare4(&f, &sub);
            assert_eq!(fresh["staging"]["original"], "changed");
            assert!(fresh["review"].is_null());
        }
        active(&f);
    }
}

fn private_file(target: &Path, raw: &[u8]) {
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(target)
        .unwrap();
    file.write_all(raw).unwrap();
}
fn put_alias(file: &Path) {
    let alias = file.with_file_name("INDEX");
    if alias.exists() {
        // Case-folding volumes cannot hold both spellings.
        fs::rename(file, file.with_file_name("old")).unwrap();
    }
    private_file(&alias, b"ambiguous");
}

#[test]
fn r826_compressed_cross_policy_damage_or_triggered_replacement_rolls_back_every_owner_write() {
    for statement in [
        "DELETE FROM settings WHERE key='artifact.retire.v1.index-observation.wt-d-1'",
        "DELETE FROM settings WHERE key='artifact.retire.v1.index.wt-d-1'",
        "DELETE FROM audit_log WHERE policy='worktree.preserved.index.v1'",
        "UPDATE audit_log SET policy='worktree.staging.observation.v3' WHERE policy='worktree.staging.observation.v4'",
        "UPDATE audit_log SET decision='other' WHERE policy='worktree.staging.hold.v1'",
        "DELETE FROM settings WHERE key='worktree.cleanup.v1.wt-d-1'",
        "SELECT RAISE(ABORT,'stop')",
    ] {
        let f = mixed();
        let sub = subscriber(&f);
        let previous = f.state();
        let report = compare4(&f, &sub);
        f.set(&format!(
            "CREATE TRIGGER mutate AFTER INSERT ON audit_log
            WHEN NEW.policy='worktree.staging.observation.v4' BEGIN {statement}; END;"
        ));
        assert!(run4(&f, &sub, approve4(&report)).is_err(), "{statement}");
        assert!(local(&f).is_none());
        assert_eq!(f.state(), previous);
        assert_eq!(compare4(&f, &sub)["staging"]["original"], "exact");
        assert_eq!(
            f.owner
                .store_guard()
                .unwrap()
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM audit_log WHERE policy=?1",
                    [POLICY4],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            0
        );
        active(&f);
    }
}

#[test]
fn r826_compressed_observation_survives_restart_without_transporting_a_decision_to_backups() {
    let mut f = mixed();
    let profile = f._temp.path().canonicalize().unwrap().join("profile");
    let first = subscriber(&f);
    let pending = compare4(&f, &first);
    drop(f.owner);
    f.owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let next = subscriber(&f);
    assert!(run4(&f, &first, approve4(&pending)).is_err());
    assert!(run4(&f, &next, approve4(&pending)).is_err());
    let report = compare4(&f, &next);
    keep4(&f, &next, &report);
    let state = local(&f);
    let copy = f._temp.path().join("artifact-backup.db");
    f.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&copy)
        .unwrap();
    let db = rusqlite::Connection::open(copy).unwrap();
    let (count, detached): (i64, bool) = db
        .query_row(
            "SELECT (SELECT COUNT(*) FROM settings WHERE key LIKE 'artifact.retire.v1.%'),
            json_extract(value_json,'$.detached') FROM settings WHERE key=?1",
            [MARKER],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((count, detached), (0, true));
    let audit: String = db
        .query_row("SELECT group_concat(result) FROM audit_log", [], |r| {
            r.get(0)
        })
        .unwrap();
    for secret in [
        next.as_str(),
        report["review"].as_str().unwrap(),
        first.as_str(),
        "guide.txt",
        "staged draft",
        "details",
        "contentOnly",
    ] {
        assert!(!audit.contains(secret));
    }
    drop(f.owner);
    f.owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let sub = subscriber(&f);
    let current = compare4(&f, &sub);
    assert_eq!(current["observation"], "same");
    assert!(current["review"].is_null());
    fs::write(path(&f), encoded(b"original", Some(0x4000), true)).unwrap();
    let changed = compare4(&f, &sub);
    assert_eq!(changed["observation"], "changed");
    assert!(changed["review"].is_null());
    assert_eq!(local(&f), state);
    active(&f);
}

#[test]
fn r826_mismatched_or_orphaned_observations_never_reconstitute_ownership() {
    for sql in [
        "DELETE FROM audit_log WHERE policy='worktree.staging.observation.v4'",
        "DELETE FROM settings WHERE key='artifact.retire.v1.index-observation.wt-d-1'",
        "UPDATE settings SET value_json='{}' WHERE key='artifact.retire.v1.index-observation.wt-d-1'",
        "UPDATE audit_log SET actor='desktop:other' WHERE policy='worktree.staging.observation.v4'",
        "UPDATE audit_log SET result='{}' WHERE policy='worktree.staging.observation.v4'",
    ] {
        let f = mixed();
        let sub = subscriber(&f);
        let report = compare4(&f, &sub);
        keep4(&f, &sub, &report);
        f.set(sql);
        assert_eq!(inspect4(&f, &sub)["status"], "protected");
        active(&f);
    }
}

#[test]
fn r826_reencoding_v4_as_v2_or_v3_preserves_the_original_stage_hold() {
    for replacement in [
        index_bytes(b"original", false),
        extended_bytes(b"original", 0x4000),
    ] {
        let f = mixed();
        fs::write(path(&f), replacement).unwrap();
        f.set("UPDATE worktrees SET quarantined=0");
        let check = || ledger::requires_hold(&f.owner.store_guard().unwrap(), ID);
        assert!(check().unwrap());
        f.set("DELETE FROM audit_log WHERE policy='worktree.preserved.index.v1'");
        assert!(check().is_err());
        f.set("UPDATE worktrees SET quarantined=1");
        assert!(local(&f).is_none());
        active(&f);
    }
}

#[test]
fn r826_v4_owner_must_return_every_ordinal_and_an_exact_projection_even_if_totals_agree() {
    let f = mixed();
    let sub = subscriber(&f);
    for variant in 0..8 {
        let report = compare4(&f, &sub);
        let mut cmd = approve4(&report);
        match variant {
            0 => {
                cmd.as_object_mut().unwrap().remove("reviewedEntries");
            }
            1 => cmd["reviewedEntries"] = json!([]),
            2 => cmd["reviewedEntries"][0]["position"] = json!(2),
            3 => cmd["reviewedEntries"][0]["role"] = json!("ordinary"),
            4 => cmd["reviewedEntries"][0]["state"] = json!("unchanged"),
            5 => {
                cmd["reviewedEntries"].as_array_mut().unwrap().reverse();
                cmd["reviewedEntries"][0]["position"] = json!(1);
                cmd["reviewedEntries"][1]["position"] = json!(2);
            }
            6 => cmd["reviewedEntries"][0]["name"] = json!("must not accept a path"),
            _ => cmd["reviewedEntries"] = json!(vec![cmd["reviewedEntries"][0].clone(); 257]),
        }
        assert!(run4(&f, &sub, cmd).is_err(), "{variant}");
        if variant != 6 {
            assert!(
                run4(&f, &sub, approve4(&report)).is_err(),
                "consumed {variant}"
            );
        }
        assert!(local(&f).is_none());
        active(&f);
    }
}
