//! A matching total and release alone do not identify the approved files.
use super::super::{Kind, LIMIT, NDJSON_TYPES, Part, Source};
use super::*;
use std::{fs, time::Duration};

fn queued(process: &Arc<AtomicBool>) -> Record {
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().canonicalize().unwrap();
    let root = base.join("project");
    let profile = base.join("private");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&profile).unwrap();
    let mut parts = Vec::new();
    let mut texts = Vec::new();
    let mut bytes = 0;
    for name in ["one.ndjson", "two.ndjson"] {
        // Identical bytes give each entry the same digest and size. Only
        // the original local file identities distinguish their ordinals.
        let path = root.join(name);
        fs::write(&path, "{\"x\":1,\"ok\":true}\n").unwrap();
        let (source, text) =
            Source::capture_bounded(&root, &profile, &path, 1, LIMIT, NDJSON_TYPES).unwrap();
        parts.push(Part {
            source,
            bytes: text.len(),
        });
        bytes += text.len();
        texts.push(text);
    }
    let permit = Permit {
        plan: Plan {
            run: "run".into(),
            task: "task".into(),
            generation: "generation".into(),
            peer: "peer".into(),
            base: "main".into(),
            commit: "a".repeat(40),
            objective: [1; 32],
            root,
        },
        workspace: true,
        root_id: parts[0].source.root_id.clone(),
        process: Arc::downgrade(process),
        dispatch: "dispatch".into(),
        prior: "b".repeat(64),
        lease: [2; 32],
        vault: 1,
        next: 4,
        issued: 10,
        expires: 20,
        deadline: Instant::now() + Duration::from_secs(5),
    };
    let mut record = permit.preview(parts, texts, bytes, Kind::Ndjson).record;
    record.queued = true;
    record
}

#[test]
fn r2006_workspace_delivery_checks_ordered_file_identities_and_the_approved_scope() {
    let process = Arc::new(AtomicBool::new(false));
    let record = queued(&process);
    let delivery = Delivery::from_approval(&Arc::default(), &record);
    assert!(delivery.matches_approval(&record));
    for change in 0..7 {
        let mut other = record.clone();
        match change {
            0 => other.parts.reverse(),
            1 => other.scope.prior = "c".repeat(64),
            2 => other.scope.lease[0] ^= 1,
            3 => other.scope.plan.objective[0] ^= 1,
            4 => other.scope.expires += 1,
            5 => other.scope.deadline += Duration::from_secs(1),
            _ => other.scope.process = Weak::new(),
        }
        assert!(other.known == record.known);
        assert!(!delivery.matches_approval(&other), "{change}");
    }
}

#[test]
fn r2007_pending_workspace_receipts_require_the_same_plan_and_physical_process() {
    let process = Arc::new(AtomicBool::new(false));
    let replacement = Arc::new(AtomicBool::new(false));
    let record = queued(&process);
    let delivery = Delivery::from_approval(&Arc::default(), &record);
    let receipt = &delivery.receipt;
    let mut other = receipt.clone();
    assert!(receipt.same_pending(&other, &process, 4));
    other.plan_id[0] ^= 1;
    assert!(!receipt.same_pending(&other, &process, 4));
    other = receipt.clone();
    other.process = Arc::downgrade(&replacement);
    assert!(!receipt.same_pending(&other, &process, 4));
    receipt.flushed();
    assert!(!receipt.same_pending(&receipt.clone(), &process, 4));
    assert!(receipt.current(&process, 4));
    assert!(!receipt.current(&replacement, 4));
}
