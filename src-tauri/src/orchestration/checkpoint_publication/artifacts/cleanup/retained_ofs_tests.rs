//! Full Core owner route over a disposable synthetic ledger/index with
//! actual Git-produced OFS pack bytes. No product capability or real user
//! checkout; source-linked pack tests independently exercise reconstruction.
use super::*;
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn ofs_op(sub: &str, action: Value) -> Value {
    json!({"type":"retainedPackedOfsConflicts","subscriptionId":sub,"action":action})
}
fn ofs_call(f: &Fixture, sub: &str, action: Value) -> Result<Value> {
    f.call("main", ofs_op(sub, action))
}
fn inspect_ofs(f: &Fixture, sub: &str) -> Value {
    ofs_call(f, sub, json!({"type":"inspect","worktreeId":ID})).unwrap()
}
fn direct(f: &Fixture, sub: &str, action: Value) -> Result<Value> {
    f.call(
        "main",
        json!({"type":"retainedPackedConflicts","subscriptionId":sub,"action":action}),
    )
}

struct PackedFixture {
    f: Fixture,
    pack: PathBuf,
    index: PathBuf,
    extra: Vec<u8>,
}
impl PackedFixture {
    fn new() -> Self {
        Self::mode(true)
    }

    fn mode(ofs: bool) -> Self {
        Self::encoding(ofs, false)
    }

    fn encoding(ofs: bool, ref_delta: bool) -> Self {
        let mut f = unsealed(2, false);
        let common = f.origin.repo.common.clone();
        let raw=(0..1000).map(|i|format!(
            "fixture-row-{i:04}: same repetitive retained object material same repetitive payload\n"
        )).collect::<String>();
        let ours = raw
            .replace("fixture-row-0111", "fixture-VAR-0111")
            .into_bytes();
        let theirs = raw
            .replace("fixture-row-0222", "fixture-VAR-0222")
            .into_bytes();
        let extra = (raw + &"extra original unselected base material\n".repeat(40)).into_bytes();
        fs::write(path(&f), stages_with(2, [BASE, &ours, &theirs])).unwrap();
        let temp = f
            ._temp
            .path()
            .canonicalize()
            .unwrap()
            .join("ofs-pack-source");
        fs::create_dir(&temp).unwrap();
        let git = |args: &[&str], input: &[u8]| {
            let mut child = Command::new("git")
                .env_clear()
                .env("PATH", "/usr/local/bin:/usr/bin:/bin")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .current_dir(&temp)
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
        let ids = [BASE, &ours, &theirs, &extra]
            .into_iter()
            .map(|body| {
                let id = git(&["hash-object", "-w", "--stdin"], body);
                assert_eq!(id, hex::encode(oid(body)));
                id
            })
            .collect::<Vec<_>>();
        let source = temp.join(".git/objects/pack/pack");
        let id = git(
            &[
                "pack-objects",
                if ofs { "--window=16" } else { "--window=0" },
                if ofs { "--depth=4" } else { "--depth=0" },
                if ref_delta {
                    "--no-delta-base-offset"
                } else {
                    "--delta-base-offset"
                },
                "--no-reuse-delta",
                "--no-reuse-object",
                source.to_str().unwrap(),
            ],
            format!("{}\n", ids.join("\n")).as_bytes(),
        );
        let target = common.join("objects/pack");
        fs::create_dir_all(&target).unwrap();
        private(&target, 0o700);
        let copied = |suffix: &str| {
            let name = format!("pack-{id}.{suffix}");
            let dest = target.join(&name);
            create(
                &dest,
                &fs::read(source.parent().unwrap().join(name)).unwrap(),
                0o400,
            );
            dest
        };
        let (pack, index) = (copied("pack"), copied("idx"));
        // Fixture verifies an actual unselected base edge, not merely
        // one direct pack containing a delta irrelevant to these stages.
        if ofs {
            let actual = git(&["verify-pack", "-v", index.to_str().unwrap()], b"");
            assert!(
                actual.lines().any(|line| {
                    let fields = line.split_whitespace().collect::<Vec<_>>();
                    fields.len() == 7
                        && fields[6] == ids[3]
                        && (fields[0] == ids[1] || fields[0] == ids[2])
                }),
                "expected real OFS closure base: {actual}"
            );
        }
        for body in [BASE, OURS, THEIRS] {
            fs::remove_file(object_path(&f, body)).unwrap();
        }
        if !ref_delta {
            bind(&f);
            unresolved(&mut f);
        }
        Self {
            f,
            pack,
            index,
            extra,
        }
    }
}

#[test]
fn r3011_ofs_owner_observation_requires_its_original_ticket_and_returns_only_redacted_rows() {
    let PackedFixture {
        f,
        pack,
        index,
        extra,
    } = PackedFixture::new();
    let owner = subscriber(&f);
    let other = subscriber(&f);
    let state = f.state();
    let files = [path(&f), pack, index, f.origin.checkout.join("guide.txt")];
    let original = files
        .iter()
        .map(|v| fs::read(v).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(begin(&f, &owner)["status"], "protected");
    assert_eq!(
        direct(&f, &owner, json!({"type":"inspect","worktreeId":ID})).unwrap()["status"],
        "protected"
    );
    let viewed = inspect_ofs(&f, &owner);
    assert_eq!(viewed["status"], "inspection", "{viewed}");
    assert_eq!(viewed.as_object().unwrap().len(), 22);
    assert_eq!(viewed["subscriptionId"], owner);
    assert_eq!(viewed["indexScope"]["conflicts"]["storage"], "packedOfs");
    let approved = confirm("compare", &viewed);
    assert!(run(&f, &owner, approved.clone()).is_err());
    assert!(direct(&f, &owner, approved.clone()).is_err());
    assert!(ofs_call(&f, &other, approved.clone()).is_err());
    assert!(
        f.call("detached", ofs_op(&owner, approved.clone()))
            .is_err()
    );
    let report = ofs_call(&f, &owner, approved.clone()).unwrap();
    assert_eq!(report["status"], "conflictsReport", "{report}");
    assert_eq!(report.as_object().unwrap().len(), 19);
    assert_eq!(report["indexScope"], viewed["indexScope"]);
    assert_eq!(report["inspection"], viewed["review"]);
    assert_eq!(report["quarantined"], true);
    assert_eq!(report["gitStatusChecked"], false);
    assert!(report["review"].is_null());
    for hidden in [
        "fixture-row-",
        "guide.txt",
        "checkout",
        "repoRoot",
        "pack-",
        &hex::encode(oid(&extra)),
    ] {
        assert!(!report.to_string().contains(hidden), "{hidden}");
    }
    assert!(ofs_call(&f, &owner, approved).is_err());
    let copy = json!({"type":"conflictRecovery","subscriptionId":owner,"side":"ours","action":{"type":"inspect","worktreeId":ID}});
    let blocked = f.call("main", copy);
    assert!(blocked.as_ref().is_err() || blocked.unwrap()["status"] == "unavailable");
    assert!(saved(&f).is_none());
    assert_eq!(f.state(), state);
    for (file, bytes) in files.iter().zip(original) {
        assert_eq!(fs::read(file).unwrap(), bytes);
    }
    active(&f);
}

#[test]
fn r3012_ofs_owner_scope_cannot_borrow_or_dismiss_loose_or_direct_tickets() {
    let f = ready(2);
    let owner = subscriber(&f);
    // OFS inspection has no original packed origin and creates no ticket.
    assert_eq!(inspect_ofs(&f, &owner)["status"], "protected");
    let loose = begin(&f, &owner);
    let approve = confirm("compare", &loose);
    assert!(ofs_call(&f, &owner, approve.clone()).is_err());
    assert!(
        ofs_call(
            &f,
            &owner,
            json!({"type":"dismiss","review":loose["review"]})
        )
        .is_err()
    );
    assert_eq!(
        run(&f, &owner, approve).unwrap()["status"],
        "conflictsReport"
    );
    let PackedFixture { f, .. } = PackedFixture::mode(false);
    let owner = subscriber(&f);
    assert_eq!(inspect_ofs(&f, &owner)["status"], "protected");
    let direct_view = direct(&f, &owner, json!({"type":"inspect","worktreeId":ID})).unwrap();
    assert_eq!(direct_view["status"], "inspection");
    assert_eq!(direct_view["indexScope"]["conflicts"]["storage"], "packed");
    let approve = confirm("compare", &direct_view);
    assert!(ofs_call(&f, &owner, approve.clone()).is_err());
    assert!(
        ofs_call(
            &f,
            &owner,
            json!({"type":"dismiss","review":direct_view["review"]})
        )
        .is_err()
    );
    assert_eq!(
        direct(&f, &owner, approve).unwrap()["status"],
        "conflictsReport"
    );
    let PackedFixture { f, .. } = PackedFixture::new();
    let owner = subscriber(&f);
    let view = inspect_ofs(&f, &owner);
    for mode in ["retainedConflicts", "retainedPackedConflicts"] {
        assert!(f.call("main",json!({"type":mode,"subscriptionId":owner,"action":{"type":"dismiss","review":view["review"]}})).is_err());
    }
    let other = subscriber(&f);
    assert!(
        ofs_call(
            &f,
            &other,
            json!({"type":"dismiss","review":view["review"]})
        )
        .is_err()
    );
    assert_eq!(
        ofs_call(
            &f,
            &owner,
            json!({"type":"dismiss","review":view["review"]})
        )
        .unwrap()["status"],
        "dismissed"
    );
    assert!(ofs_call(&f, &owner, confirm("compare", &view)).is_err());
}

#[test]
fn r3013_ofs_ticket_rejects_changed_protected_pair_and_unselected_base_after_inspection() {
    for case in ["pack", "index", "base", "lock"] {
        let PackedFixture {
            f,
            pack,
            index,
            extra,
        } = PackedFixture::new();
        let owner = subscriber(&f);
        let viewed = inspect_ofs(&f, &owner);
        assert_eq!(viewed["status"], "inspection");
        if case == "pack" || case == "index" {
            let path = if case == "pack" { &pack } else { &index };
            let original = fs::read(path).unwrap();
            fs::rename(path, f._temp.path().join("retired")).unwrap();
            create(path, &original, 0o400);
        } else {
            let leaf = object_path(&f, &extra);
            fs::create_dir_all(leaf.parent().unwrap()).unwrap();
            private(leaf.parent().unwrap(), 0o700);
            if case == "base" {
                create(&leaf, &wrap(&extra), 0o400);
            } else {
                create(&leaf.with_extension("lock"), b"pending", 0o400);
            }
        }
        let result = ofs_call(&f, &owner, confirm("compare", &viewed));
        assert!(result.as_ref().is_err() || result.unwrap()["status"] == "protected");
        let refused = inspect_ofs(&f, &owner);
        assert_eq!(refused["status"], "protected");
        assert!(refused.get("review").is_none());
        assert!(saved(&f).is_none());
        active(&f);
    }
}

#[test]
fn r3014_ofs_requires_positive_fresh_owner_consent_and_no_keep_restore_or_object_arguments() {
    let PackedFixture { f, .. } = PackedFixture::new();
    let owner = subscriber(&f);
    let view = inspect_ofs(&f, &owner);
    let mut no = confirm("compare", &view);
    no["confirmed"] = json!(false);
    assert!(ofs_call(&f, &owner, no).is_err());
    assert!(ofs_call(&f, &owner, confirm("compare", &view)).is_err());
    let view = inspect_ofs(&f, &owner);
    for phase in ["keep", "save", "restore", "reconcile", "inspectFiles"] {
        assert!(ofs_call(&f, &owner, confirm(phase, &view)).is_err());
    }
    let mut bad = confirm("compare", &view);
    bad["object"] = json!("not a caller option");
    assert!(ofs_call(&f, &owner, bad).is_err());
    assert!(f.owner.unsubscribe_window(&owner, "main"));
    assert!(ofs_call(&f, &owner, confirm("compare", &view)).is_err());
    let owner = subscriber(&f);
    let view = inspect_ofs(&f, &owner);
    f.owner
        .commit(|s| {
            let mut ticket = read(s, TICKET)?.ok_or_else(changed)?;
            ticket["created"] = json!(now_ms().saturating_sub(TTL + 1));
            write(s, TICKET, &ticket, now_ms())
        })
        .unwrap();
    assert!(ofs_call(&f, &owner, confirm("compare", &view)).is_err());
    assert_eq!(
        ofs_call(
            &f,
            &owner,
            json!({"type":"dismiss","review":view["review"]})
        )
        .unwrap()["status"],
        "dismissed"
    );
    active(&f);
}

#[test]
fn r3015_ofs_owner_and_authority_gates_span_ticket_commit_and_rollback_after_staged_revocation() {
    let f = ready(2);
    let owner = subscriber(&f);
    let context = Context {
        service: &f.owner,
        epoch: f.owner.vault_epoch(),
        run: &f.run,
        index_owner: Some(&owner),
    };
    let basis = retained::Basis::PackedOfsConflicts;
    let original = read(&f.owner.store_guard().unwrap(), TICKET).unwrap();
    assert!(
        retained::commit_basis(
            &context,
            basis,
            |_: &()| Ok(()),
            |s| {
                f.owner.with_owner_subscription(&owner, || Ok(()))?;
                write(s, TICKET, &json!({"test":"staged"}), now_ms())?;
                assert!(f.owner.unsubscribe_window(&owner, "main"));
                Ok(())
            }
        )
        .is_err()
    );
    assert_eq!(
        read(&f.owner.store_guard().unwrap(), TICKET).unwrap(),
        original
    );
    let owner = subscriber(&f);
    let context = Context {
        service: &f.owner,
        epoch: f.owner.vault_epoch(),
        run: &f.run,
        index_owner: Some(&owner),
    };
    assert!(
        retained::commit_basis(
            &context,
            basis,
            |_: &()| {
                assert!(f.owner.winner_commit_gates_locked());
                // Model expiry at pre-COMMIT, independent of the timer.
                Err(changed())
            },
            |s| write(s, TICKET, &json!({"test":"expired"}), now_ms())
        )
        .is_err()
    );
    assert_eq!(
        read(&f.owner.store_guard().unwrap(), TICKET).unwrap(),
        original
    );
    retained::commit_basis(
        &context,
        basis,
        |_: &()| {
            assert!(f.owner.winner_commit_gates_locked());
            Ok(())
        },
        |s| write(s, TICKET, &json!({"test":"admitted"}), now_ms()),
    )
    .unwrap();
    assert_eq!(
        read(&f.owner.store_guard().unwrap(), TICKET).unwrap(),
        Some(json!({"test":"admitted"}))
    );
}

#[test]
fn r3015_ofs_failed_busy_write_does_not_restore_consumed_original_owner_offer() {
    let PackedFixture { f, .. } = PackedFixture::new();
    let owner = subscriber(&f);
    let view = inspect_ofs(&f, &owner);
    assert_eq!(view["status"], "inspection");
    let original = read(&f.owner.store_guard().unwrap(), TICKET).unwrap();
    let approval = confirm("compare", &view);
    // Wrong worktree does not consume the exact healthy offer.
    let mut wrong = approval.clone();
    wrong["worktreeId"] = json!("different-worktree");
    assert!(ofs_call(&f, &owner, wrong).is_err());
    assert_eq!(
        read(&f.owner.store_guard().unwrap(), TICKET).unwrap(),
        original
    );
    // Fail the actual SQLite ticket write, leaving the original durable
    // ticket byte-for-byte intact. The original ephemeral latch is spent.
    f.set(&format!(
        "CREATE TRIGGER fail_ofs_consume BEFORE UPDATE ON settings
         WHEN NEW.key='{TICKET}' AND json_type(NEW.value_json,'$.retainedBusy') IS NOT NULL
         BEGIN SELECT RAISE(ABORT,'fixture write failure'); END;"
    ));
    assert!(ofs_call(&f, &owner, approval.clone()).is_err());
    assert_eq!(
        read(&f.owner.store_guard().unwrap(), TICKET).unwrap(),
        original
    );
    f.set("DROP TRIGGER fail_ofs_consume");
    assert!(ofs_call(&f, &owner, approval).is_err());
    assert_eq!(
        ofs_call(
            &f,
            &owner,
            json!({"type":"dismiss","review":view["review"]})
        )
        .unwrap()["status"],
        "dismissed"
    );
    let fresh = inspect_ofs(&f, &owner);
    assert_ne!(fresh["review"], view["review"]);
    assert_eq!(
        ofs_call(&f, &owner, confirm("compare", &fresh)).unwrap()["status"],
        "conflictsReport"
    );
    active(&f);
}

#[test]
fn r3015_ofs_rolled_back_issue_never_installs_live_offer_and_new_owner_needs_new_review() {
    let PackedFixture { f, .. } = PackedFixture::new();
    let owner = subscriber(&f);
    // The initial busy slot can commit; the actual ticket-write cannot.
    f.set(&format!(
        "CREATE TRIGGER fail_ofs_issue BEFORE UPDATE ON settings
         WHEN NEW.key='{TICKET}' AND json_type(NEW.value_json,'$.id') IS NOT NULL
         BEGIN SELECT RAISE(ABORT,'fixture issue failure'); END;"
    ));
    assert!(ofs_call(&f, &owner, json!({"type":"inspect","worktreeId":ID})).is_err());
    {
        let _store = f.owner.store_guard().unwrap();
        let _authority = f
            .owner
            .authority_guard(COMMAND, f.owner.vault_epoch())
            .unwrap();
        let mut guard = f.owner.owner_subscription_guard(&owner).unwrap();
        assert!(guard.with_slot(|slot| slot.is_none()).unwrap());
    }
    f.set("DROP TRIGGER fail_ofs_issue");
    let view = inspect_ofs(&f, &owner);
    assert_eq!(view["status"], "inspection");
    let other = subscriber(&f);
    assert!(ofs_call(&f, &other, confirm("compare", &view)).is_err());
    // Unsubscribing drops the only original ephemeral offer.
    assert!(f.owner.unsubscribe_window(&owner, "main"));
    assert!(ofs_call(&f, &owner, confirm("compare", &view)).is_err());
    let fresh = inspect_ofs(&f, &other);
    assert_ne!(fresh["review"], view["review"]);
    assert_eq!(
        ofs_call(&f, &other, confirm("compare", &fresh)).unwrap()["status"],
        "conflictsReport"
    );
    active(&f);
}

#[path = "retained_ref_publication_tests.rs"]
mod ref_origin;
