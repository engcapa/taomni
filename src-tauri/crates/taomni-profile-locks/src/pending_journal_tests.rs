//! Pure parser coverage. These values confer no offline authority.
use super::*;

fn direct(count: usize) -> Fixture {
    let mut f = Fixture::new();
    let dir = Path::new(ROOT)
        .join("backups")
        .join(format!("restore-{ID}"));
    let entries = f.journal["entries"].as_array_mut().unwrap();
    let files = f.intent["manifest"]["files"].as_array_mut().unwrap();
    if count < 3 {
        entries.drain(..4);
        files.remove(0);
    }
    entries.truncate(4 * count);
    files.truncate(count);
    for (n, entry) in entries.iter_mut().enumerate() {
        entry["saved"] = json!(dir.join(n.to_string()));
    }
    for row in files {
        row["sha256"] = json!("9".repeat(64));
    }
    f
}

fn names(f: &Fixture) -> Option<Vec<&'static str>> {
    let closed = parse_closed(
        Path::new(ROOT),
        f.state.to_string().as_bytes(),
        f.journal.to_string().as_bytes(),
    )?;
    pending_primaries(&closed)
}

#[test]
fn r756_pending_roles_must_match_the_whole_journal_and_never_a_live_intent() {
    for n in 1..=3 {
        let mut f = direct(n);
        let manifest = pending_manifest(f.intent.to_string().as_bytes()).unwrap();
        let expected = names(&f).unwrap();
        assert_eq!(manifest.keys().copied().collect::<Vec<_>>(), expected);
        assert_eq!(expected.len(), n);
        assert!(expected.contains(&MEMBERS[0]));
        assert!(pending_primaries(&f.plan().unwrap()).is_none());
        f.journal["entries"].as_array_mut().unwrap().remove(0);
        assert!(names(&f).is_none());
    }
}

#[test]
fn r756_pending_gate_requires_direct_bounded_unambiguous_primary_evidence() {
    let mut f = direct(3);
    let files = &mut f.intent["manifest"]["files"];
    files[1]["sizeBytes"] = json!(REMAINDER_LIMIT - 24);
    assert!(pending_manifest(f.intent.to_string().as_bytes()).is_some());
    for issue in 0..12 {
        let mut value = f.intent.clone();
        match issue {
            0 => value["manifest"]["files"][1]["sizeBytes"] = json!(REMAINDER_LIMIT - 23),
            1 => value["manifest"]["files"][1]["sizeBytes"] = json!(0),
            2 => value["manifest"]["files"][1]["sizeBytes"] = json!(u64::MAX),
            3 => value["manifest"]["files"][0]["sha256"] = json!("0".repeat(64)),
            4 => value["manifest"]["files"][2]["path"] = json!("databases/notes.db"),
            5 => value["manifest"]["files"][2]["path"] = json!("databases/TAOMNI.db"),
            6 => value["manifest"]["files"][0]["path"] = json!("databases/../notes.db"),
            7 => {
                value["manifest"]["files"].as_array_mut().unwrap().remove(1);
            }
            8 => {
                value["manifest"]["files"].as_array_mut().unwrap().remove(2);
            }
            9 => value["manifest"]["pluginDatasets"] = json!([{"id":"extra"}]),
            10 => value["resumed_staging"] = json!({"other":true}),
            _ => value["staged_at"] = json!(1),
        }
        assert!(
            pending_manifest(value.to_string().as_bytes()).is_none(),
            "{issue}"
        );
    }
    assert!(pending_manifest(&vec![b' '; CONTROL_LIMIT + 1]).is_none());
}

#[test]
fn r756_pending_retains_old_ordinal_and_closed_parser_boundaries() {
    let f = direct(3);
    let state = f.state.to_string();
    let intent = f.intent.to_string();
    let journal = f.journal.to_string();
    let root = Path::new(ROOT);
    assert!(
        parse(
            root,
            state.as_bytes(),
            intent.as_bytes(),
            journal.as_bytes()
        )
        .is_some()
    );
    assert!(parse(root, state.as_bytes(), b"", journal.as_bytes()).is_none());
    assert!(parse_closed(root, state.as_bytes(), journal.as_bytes()).is_some());
    assert!(parse_uncommitted(root, state.as_bytes(), b"", journal.as_bytes()).is_none());
    assert!(pending_manifest(Fixture::new().intent.to_string().as_bytes()).is_none());
    assert!(Fixture::new().plan().is_some());
}

#[test]
fn r786_companion_database_is_an_exact_primary_in_the_sorted_closed_original_list() {
    use PendingCompanion::{Notes, Sessions};
    let agent = names(&direct(1)).unwrap();
    let two = names(&direct(2)).unwrap();
    let three = names(&direct(3)).unwrap();
    assert_eq!(agent, ["orchestration.db"]);
    assert_eq!(two, ["orchestration.db", "taomni.db"]);
    assert_eq!(three, ["notes.db", "orchestration.db", "taomni.db"]);
    assert_eq!(Sessions.target(&agent), None);
    assert_eq!(Notes.target(&agent), None);
    assert_eq!(Sessions.target(&two), Some("taomni.db"));
    assert_eq!(Notes.target(&two), None);
    assert_eq!(Sessions.target(&three), Some("taomni.db"));
    assert_eq!(Notes.target(&three), Some("notes.db"));
    assert_ne!(Notes.name(), Sessions.name());
}

#[test]
fn r786_companion_never_admits_names_outside_the_original_role_set_or_unsorted_primaries() {
    for foreign in [
        "databases/vault.db",
        "databases/mfa.db",
        "databases/taomni.db-wal",
        "mail-cache/test.db",
        "local-history/history.db",
    ] {
        let mut f = direct(3);
        f.intent["manifest"]["files"][0]["path"] = json!(foreign);
        assert!(
            pending_manifest(f.intent.to_string().as_bytes()).is_none(),
            "{foreign}"
        );
    }
    for choice in [PendingCompanion::Notes, PendingCompanion::Sessions] {
        for names in [
            vec![],
            vec!["taomni.db"],
            vec!["notes.db", "orchestration.db"],
            vec!["orchestration.db", "TAOMNI.db"],
            vec!["orchestration.db", "taomni.db-wal"],
            vec!["orchestration.db", "../taomni.db"],
            vec!["orchestration.db", "taomni.db", "notes.db"],
            vec!["notes.db", "orchestration.db", "notes.db"],
            vec!["taomni.db", "orchestration.db"],
            vec!["notes.db", "orchestration.db", "taomni.db", "vault.db"],
        ] {
            assert_eq!(choice.target(&names), None);
        }
    }
}

#[test]
fn r786_companion_keeps_the_original_ordinal_generation_and_commit_requirements() {
    for issue in 0..7 {
        let mut f = direct(3);
        let entries = &mut f.journal["entries"];
        match issue {
            0 => entries.as_array_mut().unwrap().swap(0, 8),
            1 => entries[0]["path"] = json!(Path::new(ROOT).join("taomni.db")),
            2 => entries[8]["saved"] = entries[0]["saved"].clone(),
            3 => {
                entries[0]["existed"] = json!(false);
                entries[0]["saved_sha256"] = serde_json::Value::Null;
            }
            4 => {
                entries[8]["existed"] = json!(false);
                entries[8]["saved_sha256"] = serde_json::Value::Null;
            }
            5 => f.journal["committed"] = json!(false),
            _ => f.journal["profile_generation"] = serde_json::Value::Null,
        }
        assert!(names(&f).is_none(), "{issue}");
    }
}

#[test]
fn r816_only_multi_primary_direct_commits_have_provable_partial_cleanup_steps() {
    for (n, remove, cleared, survivors) in [
        (2usize, 1usize, vec!["taomni.db"], vec!["orchestration.db"]),
        (
            3,
            1,
            vec!["notes.db"],
            vec!["orchestration.db", "taomni.db"],
        ),
        (
            3,
            2,
            vec!["notes.db", "taomni.db"],
            vec!["orchestration.db"],
        ),
    ] {
        let f = direct(n);
        let plan = parse_closed(
            Path::new(ROOT),
            f.state.to_string().as_bytes(),
            f.journal.to_string().as_bytes(),
        )
        .unwrap();
        let phase = StagePrefix::from_plan(&plan, remove).unwrap();
        assert_eq!(phase.removed, cleared.as_slice());
        assert_eq!(phase.remaining, survivors.as_slice());
        assert!(phase.allows(TailPrimary::Agent));
        assert_eq!(phase.allows(TailPrimary::Sessions), n == 3 && remove == 1);
        assert_eq!(phase.remaining.len() + phase.removed.len(), n);
        assert!(
            !phase
                .removed
                .iter()
                .any(|item| phase.remaining.contains(item))
        );
    }
}

#[test]
fn r816_no_whole_cleaned_unknown_or_ambiguous_selection_can_become_a_partial_snapshot() {
    for names in [
        vec![],
        vec!["orchestration.db"],
        vec!["orchestration.db", "notes.db"],
        vec!["notes.db", "orchestration.db"],
        vec!["taomni.db", "orchestration.db"],
        vec!["orchestration.db", "orchestration.db"],
        vec!["orchestration.db", "TAOMNI.db"],
        vec!["notes.db", "orchestration.db", "taomni.db", "vault.db"],
    ] {
        for step in 0..=3 {
            assert!(StagePrefix::from_names(&names, step).is_none());
        }
    }
    for count in 1..=3 {
        let names = names(&direct(count)).unwrap();
        for step in [0, count, count + 1, usize::MAX] {
            assert!(StagePrefix::from_names(&names, step).is_none());
        }
    }
}

#[test]
fn r816_only_the_original_closed_order_can_define_one_remaining_member() {
    let f = direct(3);
    let state = f.state.to_string();
    let root = Path::new(ROOT);
    let mut plan = parse_closed(root, state.as_bytes(), f.journal.to_string().as_bytes()).unwrap();
    plan.replacement_order.push(SESSION[0]);
    assert!(StagePrefix::from_plan(&plan, 1).is_none());
    plan.replacement_order.clear();
    plan.stage.insert(MEMBERS[0], ("3".repeat(64), 100));
    assert!(StagePrefix::from_plan(&plan, 1).is_none());
    for (key, bad) in [
        ("/committed", json!(false)),
        ("/entries/0/existed", json!(false)),
        ("/entries/4/path", json!("other")),
        ("/entries/8/saved", json!("elsewhere")),
    ] {
        let mut raw = f.journal.clone();
        *raw.pointer_mut(key).unwrap() = bad;
        assert!(
            parse_closed(root, state.as_bytes(), raw.to_string().as_bytes()).is_none(),
            "{key}"
        );
    }
}
