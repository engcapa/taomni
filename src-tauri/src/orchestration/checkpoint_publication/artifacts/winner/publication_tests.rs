//! In-memory review and command grammar only. No repository or Git process.
use super::*;
use std::cell::Cell;

const MAIN: &str = "refs/heads/release/team-1";

fn saved(width: usize) -> Entry {
    Entry {
        worktree: "wt-try-1".into(),
        task: "worker-1".into(),
        dispatch: "try-1".into(),
        reference: "refs/taomni/artifacts/worker-1/try-1".into(),
        tree: "b".repeat(width),
        dirty: true,
        preserved: 1_700_000_000_456,
        root: "original".into(),
        checkout: "former".into(),
        fingerprint: "c".repeat(64),
        run: "run-1".into(),
        snapshot: None,
        branch: "race/worker-1".into(),
        base: "a".repeat(width),
        setup: None,
        created: 1_699_000_000_000,
    }
}

#[test]
fn r2891_only_create_the_private_candidate_and_verify_both_original_direct_refs() {
    for width in [40, 64] {
        let row = saved(width);
        let expected = Candidate::for_entry(&row).unwrap();
        let update = plan(&row, MAIN, &expected).unwrap();
        assert_eq!(
            update.commands(),
            format!(
                "start\ncreate refs/taomni/candidates/worker-1/try-1 {}\nverify {} {}\nverify {MAIN} {}\nprepare\n",
                expected.object, row.reference, row.tree, row.base
            )
        );
        assert_eq!(
            expected.predecessors(),
            (row.base.as_str(), row.tree.as_str())
        );
        assert!(expected.checked_body().unwrap().len() <= 512);
        for unrelated in [
            "main",
            "HEAD",
            "refs/heads/race/worker-1",
            "refs/tags/release",
            "refs/remotes/origin/main",
            "refs/heads/main\ncommit",
            &row.reference,
            &expected.reference,
        ] {
            assert!(plan(&row, unrelated, &expected).is_err(), "{unrelated}");
        }
    }
}

#[test]
fn r2891_a_different_winner_or_publication_must_not_reuse_a_preview() {
    let row = saved(40);
    let expected = Candidate::for_entry(&row).unwrap();
    for variant in 0..7 {
        let mut other = saved(40);
        match variant {
            0 => other.base = "d".repeat(40),
            1 => other.tree = "e".repeat(40),
            2 => other.task = "another".into(),
            3 => other.dispatch = "try-2".into(),
            4 => other.reference = "refs/taomni/artifacts/worker-1/try-2".into(),
            5 => other.reference = "refs/heads/main".into(),
            _ => other.preserved += 1_000,
        }
        assert!(plan(&other, MAIN, &expected).is_err(), "{variant}");
    }
    let mut forged = Candidate::for_entry(&row).unwrap();
    forged.reference = MAIN.into();
    assert!(forged.checked_body().is_err());
    forged.reference = expected.reference;
    forged.object = "f".repeat(40);
    assert!(forged.checked_body().is_err());
    assert!(plan(&row, MAIN, &forged).is_err());
}

#[test]
fn r2892_an_exact_hash_line_and_the_full_raw_commit_are_independent_requirements() {
    for width in [40, 64] {
        let candidate = Candidate::for_entry(&saved(width)).unwrap();
        let id = &candidate.object;
        let hash = format!("{id}\n");
        assert!(written(hash.as_bytes(), id).is_ok());
        for answer in [
            String::new(),
            id.clone(),
            hash.repeat(2),
            format!("{}\n", "d".repeat(width)),
        ] {
            assert!(written(answer.as_bytes(), id).is_err());
        }
        let body = candidate.checked_body().unwrap();
        for (kind, raw, ok) in [
            ("commit\n", body.clone(), true),
            ("tag\n", body.clone(), false),
            ("tree\n", body.clone(), false),
            ("commit\n", body.trim_end().to_owned(), false),
            ("commit\n", body.replace("Review", "Signed"), false),
            ("commit\n", format!("{body}\n"), false),
        ] {
            let result = exact_commit(body.as_bytes(), |arg, cap| {
                if arg == "-t" {
                    return Ok(kind.as_bytes().to_vec());
                }
                assert_eq!((arg, cap), ("commit", body.len()));
                Ok(raw.as_bytes().to_vec())
            });
            assert_eq!(result.is_ok(), ok);
        }
        assert!(exact_commit(body.as_bytes(), |_, _| Err(changed())).is_err());
    }
}

#[test]
fn r2893_a_missing_symbolic_misdirected_or_ambiguous_reference_never_proves_success() {
    let row = saved(40);
    let candidate = Candidate::for_entry(&row).unwrap();
    for (reference, oid, kind) in [
        (MAIN, row.base.as_str(), "commit"),
        (&row.reference, row.tree.as_str(), "tree"),
        (&candidate.reference, candidate.object.as_str(), "commit"),
    ] {
        let direct = format!("{reference}\t{oid}\t{kind}\t\n");
        assert!(direct_target(direct.as_bytes(), reference, oid, kind).is_ok());
        for invalid in [
            String::new(),
            direct.repeat(2),
            direct.replace(oid, &"f".repeat(40)),
            direct.replace(kind, "tag"),
            direct.replace(reference, &format!("{reference}-other")),
            direct.replace("\t\n", "\trefs/heads/other\n"),
            direct.trim_end().to_owned(),
        ] {
            assert!(direct_target(invalid.as_bytes(), reference, oid, kind).is_err());
        }
    }
}

#[test]
fn r2894_each_write_requires_a_fresh_live_decision_and_can_only_be_invoked_once() {
    let calls = Cell::new(0);
    let write = || {
        calls.set(calls.get() + 1);
        Ok(())
    };
    assert!(refs::guarded_write(&|_| Err(changed()), write).is_err());
    assert!(refs::guarded_write(&|_| Ok(()), write).is_err());
    assert_eq!(calls.get(), 0);
    refs::guarded_write(&|send| send(), write).unwrap();
    assert_eq!(calls.get(), 1);
    assert!(refs::guarded_write(&|_| Err(changed()), write).is_err());
    assert_eq!(calls.get(), 1);
    let failed = refs::guarded_write(
        &|send| {
            send()?;
            send()
        },
        write,
    )
    .unwrap_err();
    assert_eq!(failed.code, ErrorCode::EffectUnknown);
    assert_eq!(calls.get(), 2);
    let late = refs::guarded_write(
        &|send| {
            send()?;
            Err(changed())
        },
        write,
    )
    .unwrap_err();
    assert_eq!(late.code, ErrorCode::EffectUnknown);
    assert_eq!(calls.get(), 3);
}

#[test]
fn r2895_case_aliases_are_ambiguous_but_a_prepared_lock_is_not_a_reference() {
    for (expected, other) in [
        ("taomni", "Taomni"),
        ("worker-1", "WORKER-1"),
        ("try-1", "Try-1"),
    ] {
        assert!(alias(other.as_ref(), expected));
        assert!(!alias(expected.as_ref(), expected));
        assert!(!alias(format!("{expected}.lock").as_ref(), expected));
        assert!(!alias(format!("{expected}-other").as_ref(), expected));
    }
}
