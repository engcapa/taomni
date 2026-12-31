//! Existing linked-checkout fixtures with synthetic Git bytes under a
//! private disposable profile. The owner requests and ledger are real.
use super::super::recovery::{build, destination, read_copy, reopen, save_copy, send, source};
use super::*;
use crate::orchestration::git_branch_read::retained::ConflictSide;
use std::os::unix::fs::MetadataExt;

const NAME: &str = "report.public.txt";
const FIRST: &[u8] = b"Original guidance\n";
const SECOND: &[u8] = b"Local guidance\n";
const THIRD: &[u8] = b"Incoming guidance\n";
const WORKING: &[u8] = b"Independent checkout copy\n";
const POLICY: &str = "worktree.conflict.private.v1";
const PARTS: [(&str, &[u8]); 3] = [("base", FIRST), ("ours", SECOND), ("theirs", THIRD)];

fn conflict_index(format: u8, name: &str, parts: [Option<&[u8]>; 3], issue: &str) -> Vec<u8> {
    let mut data = b"DIRC\0\0\0\0\0\0\0\0".to_vec();
    data[7] = format;
    let mut prior = String::new();
    let mut push = |key: &str, stage: u16, raw: &[u8], executable: bool| {
        data[11] += 1;
        data.extend_from_slice(&index_bytes(raw, executable)[12..72]);
        let flags =
            (stage << 12) | (key.len() as u16) | if stage == 0 && format == 3 { 0x4000 } else { 0 };
        data.extend_from_slice(&flags.to_be_bytes());
        if flags & 0x4000 != 0 {
            data.extend_from_slice(&[0x40, 0]);
        }
        if format == 4 && key == prior {
            data.extend_from_slice(&[0, 0]);
        } else {
            if format == 4 {
                data.push(prior.len() as u8);
            }
            data.extend_from_slice(key.as_bytes());
            data.push(0);
            if format != 4 {
                while !(data.len() - 12).is_multiple_of(8) {
                    data.push(0);
                }
            }
        }
        prior = key.to_owned();
    };
    push(
        "guide.txt",
        0,
        if issue == "other-owner" {
            THIRD
        } else {
            b"original"
        },
        false,
    );
    for (n, part) in parts.into_iter().enumerate() {
        if let Some(body) = part {
            push(name, n as u16 + 1, body, issue == "executable" && n == 2);
        }
    }
    if issue == "second-name" {
        push("second.public.txt", 0, b"other ordinary", false);
    }
    let sum = Sha1::digest(&data);
    data.extend_from_slice(&sum);
    data
}

fn prepared(
    format: u8,
    name: &str,
    parts: [Option<&[u8]>; 3],
    disk: Option<&[u8]>,
    issue: &str,
) -> Fixture {
    let first = parts.iter().flatten().next().unwrap();
    // Reuse the original stage-0 fixture's private checkout and exact
    // published disk tree. No witness has been issued at this point.
    let f = build(format, name, first, "", disk, &wrap(first));
    fs::write(path(&f), conflict_index(format, name, parts, issue)).unwrap();
    for data in parts.into_iter().flatten() {
        let object = object_path(&f, data);
        if object.exists() {
            continue;
        }
        let parent = object.parent().unwrap();
        fs::create_dir_all(parent).unwrap();
        private(parent, 0o700);
        create(&object, &wrap(data), 0o400);
    }
    f
}

fn complete(format: u8, disk: Option<&[u8]>) -> Fixture {
    let mut f = prepared(
        format,
        NAME,
        [Some(FIRST), Some(SECOND), Some(THIRD)],
        disk,
        "",
    );
    bind(&f);
    unresolved(&mut f);
    f
}

fn command(sub: &str, side: &str, action: Value) -> Value {
    json!({"type":"conflictRecovery","side":side,"subscriptionId":sub,"action":action})
}
fn scoped(f: &Fixture, sub: &str, side: &str, action: Value) -> Result<Value> {
    f.call("main", command(sub, side, action))
}
fn offer(f: &Fixture, sub: &str, side: &str) -> Value {
    let answer = scoped(f, sub, side, json!({"type":"inspect","worktreeId":ID})).unwrap();
    assert_eq!(answer["side"], side);
    for marker in [
        NAME,
        REFERENCE,
        BRANCH,
        "text",
        "Original guidance",
        "Local guidance",
        "Incoming guidance",
        &hex::encode(oid(SECOND)),
    ] {
        assert!(!answer.to_string().contains(marker));
    }
    answer
}
fn view(f: &Fixture, sub: &str, side: &str) -> Value {
    let prior = offer(f, sub, side);
    assert_eq!(prior["status"], "scope", "{prior}");
    let result = scoped(f, sub, side, read_copy(&prior)).unwrap();
    assert_eq!(result["status"], "preview");
    assert_eq!(result["side"], side);
    assert_eq!(result["inspection"], prior["review"]);
    assert_ne!(result["review"], prior["review"]);
    assert_eq!(result["expiresAtMs"], prior["expiresAtMs"]);
    assert_eq!(result["quarantined"], true);
    assert!(!destination(f, &result).exists());
    result
}
fn record(f: &Fixture, side: &str) -> Option<Value> {
    read(
        &f.owner.store_guard().unwrap(),
        &format!("artifact.retire.v1.conflict-copy.{side}.{ID}"),
    )
    .unwrap()
}

#[test]
fn r906_each_conflict_stage_gets_one_independent_private_copy_and_preserves_every_original() {
    for version in [2, 3, 4] {
        let f = complete(version, Some(WORKING));
        let sub = subscriber(&f);
        let initial = f.state();
        let before = fs::read(path(&f)).unwrap();
        let mut prior = Vec::new();
        let original = report(&f, &sub);
        assert_eq!(original["entries"][1]["role"], "unmerged");
        for (side, body) in PARTS {
            let v = view(&f, &sub, side);
            assert_eq!(v["format"], version);
            assert_eq!(v["position"], 2);
            assert_eq!(v["onlyStaged"], false);
            assert_eq!(v["text"], std::str::from_utf8(body).unwrap());
            assert_eq!(v["bytes"], body.len());
            let ack = scoped(&f, &sub, side, save_copy(&v)).unwrap();
            assert_eq!(ack["status"], "saved");
            assert_eq!(ack["operationId"], v["operationId"]);
            assert_eq!(ack["side"], side);
            assert_eq!(ack["quarantined"], true);
            assert_eq!(ack["sourceChanged"], false);
            assert!(ack.get("text").is_none());
            let out = destination(&f, &v);
            assert_eq!(fs::read(&out).unwrap(), body);
            assert_eq!(fs::metadata(&out).unwrap().mode() & 0o7777, 0o600);
            assert_eq!(
                fs::metadata(out.parent().unwrap()).unwrap().mode() & 0o7777,
                0o700
            );
            assert!(scoped(&f, &sub, side, save_copy(&v)).is_err());
            let saved = record(&f, side).unwrap();
            assert_eq!(saved["operation"], v["operationId"]);
            assert!(!saved["stored"].is_null());
            assert!(!prior.contains(&out));
            prior.push(out);
        }
        let f = reopen(f);
        let latest = subscriber(&f);
        for (i, (side, body)) in PARTS.into_iter().enumerate() {
            let scope = offer(&f, &latest, side);
            let opened = scoped(&f, &latest, side, read_copy(&scope)).unwrap();
            assert_eq!(opened["status"], "opened");
            assert_eq!(opened["side"], side);
            assert_eq!(opened["operationId"], scope["stored"]);
            assert_eq!(opened["text"], std::str::from_utf8(body).unwrap());
            assert!(opened["review"].is_null());
            assert_eq!(destination(&f, &opened), prior[i]);
            assert_eq!(fs::read(object_path(&f, body)).unwrap(), wrap(body));
        }
        assert_eq!(report(&f, &latest)["entries"], original["entries"]);
        assert_eq!(f.state(), initial);
        assert_eq!(fs::read(path(&f)).unwrap(), before);
        assert_eq!(fs::read(f.origin.checkout.join(NAME)).unwrap(), WORKING);
        assert!(f.item().is_err());
        active(&f);
    }
}

#[test]
fn r906_absent_base_or_deleted_side_can_never_be_reconstructed_from_its_peers() {
    for absent in 0..3 {
        let mut parts = [Some(FIRST), Some(SECOND), Some(THIRD)];
        parts[absent] = None;
        let mut f = prepared(4, NAME, parts, None, "");
        bind(&f);
        unresolved(&mut f);
        let sub = subscriber(&f);
        let entries = report(&f, &sub);
        let missing = PARTS[absent].0;
        assert_eq!(entries["entries"][1][missing], "absent");
        let deny = offer(&f, &sub, missing);
        assert_eq!(deny["status"], "unavailable");
        assert!(deny.get("review").is_none());
        let (side, expected) = PARTS[(absent + 1) % 3];
        let draft = view(&f, &sub, side);
        assert_eq!(draft["onlyStaged"], true);
        scoped(&f, &sub, side, save_copy(&draft)).unwrap();
        assert_eq!(fs::read(destination(&f, &draft)).unwrap(), expected);
        assert!(!f.origin.checkout.join(NAME).exists());
        assert!(record(&f, missing).is_none());
        active(&f);
    }
}

#[test]
fn r906_legacy_and_single_boundary_metadata_stay_comparable_but_never_gain_a_compressed_witness() {
    for mode in ["legacy", "only-before", "only-after"] {
        let mut f = prepared(3, NAME, [Some(FIRST), Some(SECOND), Some(THIRD)], None, "");
        let (mut before, _) = boundary(&f, false);
        let (mut after, published) = boundary(&f, true);
        // The optional pre-publication byte seals are deliberately never
        // serialized. A round trip reproduces the older metadata record.
        if mode != "only-before" {
            before = serde_json::from_value(json!(before)).unwrap();
        }
        if mode != "only-after" {
            after = serde_json::from_value(json!(after)).unwrap();
        }
        assert!(before.pair(&after, published));
        assert!(before.conflict_slot(ConflictSide::Ours).is_none());
        assert!(before.recovery_slot().is_none());
        assert!(json!(before)["conflicts"].get("sides").is_none());
        f.owner
            .commit(|s| ledger::publish(s, &Entry::retained(s, ID)?, &before))
            .unwrap();
        unresolved(&mut f);
        let sub = subscriber(&f);
        report(&f, &sub);
        assert_eq!(offer(&f, &sub, "ours")["status"], "unavailable");
        let original = read(&f.owner.store_guard().unwrap(), STAGE_KEY)
            .unwrap()
            .unwrap();
        assert!(original["proof"]["conflicts"].get("sides").is_none());
        active(&f);
    }
}

#[test]
fn r906_a_public_extension_never_selects_a_secret_directory_ambiguous_stage_or_executable() {
    for (file, issue) in [
        (NAME, "executable"),
        (NAME, "second-name"),
        (NAME, "other-owner"),
        (NAME, "duplicate"),
        ("report.txt", ""),
        ("report.PUBLIC.TXT", ""),
        ("profile.public.txt", ""),
        ("sub/report.public.txt", ""),
    ] {
        let last = if issue == "duplicate" { FIRST } else { THIRD };
        let mut f = prepared(
            2,
            file,
            [Some(FIRST), Some(SECOND), Some(last)],
            None,
            issue,
        );
        bind(&f);
        unresolved(&mut f);
        let sub = subscriber(&f);
        report(&f, &sub);
        assert_eq!(
            offer(&f, &sub, "ours")["status"],
            "unavailable",
            "{issue} {file}"
        );
        active(&f);
    }
}

#[test]
fn r906_only_valid_public_utf8_can_be_previewed_and_the_whole_group_never_leaks_unselected_bytes() {
    let large = vec![b'a'; 8193];
    let cases: &[&[u8]] = &[
        b"",
        b"   \n",
        b"PDF %PDF-1.4\nobject",
        b"hello\0file",
        b"\x89PNG\r\n",
        b"private_key=x",
        b"hello https://test",
        b"#!",
        b"../path",
        b"file.public.txt",
        b"data:image",
        b"no\x1b[0m",
        b"\xff",
        large.as_slice(),
    ];
    for rejected in cases {
        let mut f = prepared(
            4,
            NAME,
            [Some(FIRST), Some(SECOND), Some(rejected)],
            None,
            "",
        );
        bind(&f);
        unresolved(&mut f);
        let sub = subscriber(&f);
        let third = offer(&f, &sub, "theirs");
        assert_eq!(third["status"], "scope");
        assert!(scoped(&f, &sub, "theirs", read_copy(&third)).is_err());
        assert!(record(&f, "theirs").is_none());
        let safe = view(&f, &sub, "ours");
        assert_eq!(safe["text"], "Local guidance\n");
        assert!(!safe.to_string().contains("Incoming guidance"));
        assert!(!safe.to_string().contains("Original guidance"));
        assert!(!safe.to_string().contains(NAME));
        active(&f);
    }
}

#[test]
fn r906_identical_checkout_data_or_non_original_hold_cannot_become_a_recovery_authority() {
    let f = complete(2, Some(THIRD));
    let sub = subscriber(&f);
    let existing = offer(&f, &sub, "theirs");
    assert!(scoped(&f, &sub, "theirs", read_copy(&existing)).is_err());
    let second = view(&f, &sub, "ours");
    assert_eq!(second["onlyStaged"], false);
    let mut overlap = prepared(3, NAME, [Some(FIRST), Some(SECOND), Some(THIRD)], None, "");
    bind(&overlap);
    held(&mut overlap);
    let normal = source(3, None);
    for other in [overlap, normal] {
        let sub = subscriber(&other);
        assert_eq!(offer(&other, &sub, "ours")["status"], "unavailable");
    }
}

#[path = "conflict_copy_edges.rs"]
mod edges;

// Called only from the isolated hosted Git cases. Their private profile
// and exact published checkout are also exercised by the old comparisons.
#[cfg(target_os = "linux")]
pub(super) fn hosted_recovery(f: Fixture) -> Fixture {
    hosted_copies(f, false)
}

#[cfg(target_os = "linux")]
pub(super) fn hosted_copies(f: Fixture, reconcile: bool) -> Fixture {
    let sub = subscriber(&f);
    let draft = view(&f, &sub, "ours");
    scoped(
        &f,
        &sub,
        "ours",
        json!({"type":"dismiss","review":draft["review"]}),
    )
    .unwrap();
    assert!(scoped(&f, &sub, "ours", save_copy(&draft)).is_err());
    let sides = [
        ("base", "original guidance\n"),
        ("ours", "local guide\n"),
        ("theirs", "other guide\n"),
    ];
    let mut outputs = Vec::new();
    for (side, body) in sides {
        let draft = view(&f, &sub, side);
        assert_eq!(draft["text"], body);
        assert!(!draft.to_string().contains("guide.public.txt"));
        assert_eq!(draft["onlyStaged"], false);
        assert_eq!(draft["position"], 2);
        let ordinary = save_copy(&draft);
        assert!(send(&f, &sub, ordinary.clone()).is_err());
        if reconcile {
            use super::super::recovery::interrupted;
            interrupted::block(&f, POLICY, "stored");
            assert!(scoped(&f, &sub, side, ordinary.clone()).is_err());
            interrupted::resume(&f);
            let path = destination(&f, &draft);
            let before = interrupted::identity(&path);
            let unknown = offer(&f, &sub, side);
            assert_eq!(unknown["status"], "uncertain");
            let scope = scoped(&f, &sub, side, interrupted::probe(&unknown)).unwrap();
            assert_eq!(scope["status"], "receiptScope");
            let review = scoped(&f, &sub, side, interrupted::examine(&scope)).unwrap();
            assert_eq!(review["text"], body);
            let reply = scoped(&f, &sub, side, interrupted::confirm(&scope, &review)).unwrap();
            assert_eq!(reply["status"], "registered");
            assert_eq!(reply["side"], side);
            assert_eq!(reply["filesChanged"], false);
            assert_eq!(reply["operationId"], draft["operationId"]);
            assert_eq!(interrupted::identity(&path), before);
        } else {
            // Drop the independently completed receipt before re-opening.
            drop(scoped(&f, &sub, side, ordinary.clone()).unwrap());
        }
        assert!(scoped(&f, &sub, side, ordinary).is_err());
        let file = destination(&f, &draft);
        assert_eq!(fs::read_to_string(&file).unwrap(), body);
        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o7777, 0o600);
        assert!(!outputs.contains(&file));
        outputs.push(file);
    }
    let f = reopen(f);
    let sub = subscriber(&f);
    for (i, (side, body)) in sides.into_iter().enumerate() {
        let status = offer(&f, &sub, side);
        let opened = scoped(&f, &sub, side, read_copy(&status)).unwrap();
        assert_eq!(opened["status"], "opened");
        assert_eq!(opened["text"], body);
        assert_eq!(destination(&f, &opened), outputs[i]);
        assert!(opened["review"].is_null());
    }
    active(&f);
    f
}
#[cfg(target_os = "linux")]
pub(super) fn hosted_replaced(f: &Fixture, sub: &str) {
    let start = scoped(f, sub, "ours", json!({"type":"inspect","worktreeId":ID})).unwrap();
    if start["status"] == "scope" {
        assert!(scoped(f, sub, "ours", read_copy(&start)).is_err());
    } else {
        assert_eq!(start["status"], "unavailable");
    }
    for (side, _) in PARTS {
        assert!(record(f, side).unwrap()["stored"].is_object());
    }
    active(f);
}

#[path = "conflict_copy_reconcile.rs"]
mod receipt;

#[path = "multi_head_copy_tests.rs"]
mod multi_head_copies;

#[path = "replay_copy_tests.rs"]
mod replay_copies;
