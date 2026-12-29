//! Pure original-format records, independent of NTFS and process state.
use super::*;

fn pending(f: &Fixture) -> Option<Plan> {
    parse_uncommitted(
        Path::new(ROOT),
        f.state.to_string().as_bytes(),
        f.intent.to_string().as_bytes(),
        f.journal.to_string().as_bytes(),
    )
}

fn original() -> Fixture {
    let mut f = Fixture::new();
    f.journal["committed"] = json!(false);
    f
}

#[test]
fn r651_pending_and_committed_requests_cannot_reinterpret_the_same_controls() {
    let mut f = Fixture::new();
    assert!(f.plan().is_some());
    assert!(pending(&f).is_none());
    f.journal["committed"] = json!(false);
    assert!(f.plan().is_none());
    let plan = pending(&f).unwrap();
    assert_eq!(plan.id, ID);
    assert_eq!(
        plan.numbered.keys().copied().collect::<Vec<_>>(),
        [0, 4, 7, 8]
    );
    let mut names = Vec::new();
    let totals = plan.matching_active(|name, sha| {
        names.push((name, sha.is_some()));
        true
    });
    assert_eq!(totals, Some((4, 8)));
    assert_eq!(names.len(), 12);
    for (index, (name, present)) in names.into_iter().enumerate() {
        assert_eq!(name, [MEMBERS, SESSION, NOTES][index / 4][index % 4]);
        assert_eq!(present, matches!(index, 0 | 1 | 4 | 8));
    }
}

#[test]
fn r651_every_original_name_must_match_its_own_digest_or_confirmed_absence() {
    let mut f = original();
    let mut active = BTreeMap::<String, Option<String>>::new();
    for (index, entry) in f.journal["entries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        let digest = entry["existed"]
            .as_bool()
            .unwrap()
            .then(|| format!("{:064x}", index + 1));
        if let Some(sha) = &digest {
            entry["saved_sha256"] = json!(sha);
        }
        let name = Path::new(entry["path"].as_str().unwrap())
            .file_name()
            .unwrap()
            .to_str()
            .unwrap();
        active.insert(name.to_owned(), digest);
    }
    let plan = pending(&f).unwrap();
    let verify = |view: &BTreeMap<String, Option<String>>| {
        plan.matching_active(|name, expected| {
            view.get(name).is_some_and(|sha| sha.as_deref() == expected)
        })
    };
    assert_eq!(verify(&active), Some((4, 8)));
    for (name, existing) in &active {
        let mut next = active.clone();
        next.remove(name);
        assert!(verify(&next).is_none(), "unknown {name}");
        next.insert(name.clone(), Some("f".repeat(64)));
        assert!(verify(&next).is_none(), "unexpected {name}");
        if existing.is_some() {
            next.insert(name.clone(), None);
            assert!(verify(&next).is_none(), "missing {name}");
        }
    }
    let mut swapped = active.clone();
    swapped.insert(NOTES[0].to_owned(), active[SESSION[0]].clone());
    swapped.insert(SESSION[0].to_owned(), active[NOTES[0]].clone());
    assert!(verify(&swapped).is_none());
}

#[test]
fn r651_uncommitted_inputs_deny_mismatched_generation_paths_intent_and_legacy_receipts() {
    for cause in [
        "generation",
        "stage",
        "profile",
        "ordinal",
        "legacy",
        "absent",
        "origin",
        "session",
        "duplicate",
        "owner",
        "size",
    ] {
        let mut f = original();
        match cause {
            "generation" => f.journal["profile_generation"] = json!(ID),
            "stage" => f.intent["resume"] = json!(true),
            "profile" => {
                f.journal
                    .as_object_mut()
                    .unwrap()
                    .remove("profile_generation");
            }
            "ordinal" => {
                f.journal["entries"][4]["saved"] = f.journal["entries"][7]["saved"].clone()
            }
            "legacy" => {
                f.journal["entries"][4]
                    .as_object_mut()
                    .unwrap()
                    .remove("saved_sha256");
            }
            "absent" => f.journal["entries"][6]["saved_sha256"] = json!("a".repeat(64)),
            "origin" => {
                f.journal["agent_copies"]["directory"] = json!(format!("restore-{ID}/other"))
            }
            "session" => {
                f.journal["entries"][8]["existed"] = json!(false);
                f.journal["entries"][8]
                    .as_object_mut()
                    .unwrap()
                    .remove("saved_sha256");
            }
            "duplicate" => {
                f.journal["entries"][8]["path"] = f.journal["entries"][4]["path"].clone()
            }
            "owner" => f.journal["plugin_owners"] = json!(["mail"]),
            "size" => f.intent["manifest"]["files"][0]["sizeBytes"] = json!(LIMIT),
            _ => unreachable!(),
        }
        assert!(pending(&f).is_none(), "{cause}");
    }
}

#[test]
fn r651_single_agent_rollback_counts_sparse_slots_without_claiming_an_unrelated_family() {
    let mut f = original();
    let files = f.intent["manifest"]["files"].as_array_mut().unwrap();
    files.retain(|v| v["path"] == "databases/orchestration.db");
    let entries = f.journal["entries"].as_array_mut().unwrap();
    let base = Path::new(ROOT)
        .join("backups")
        .join(format!("restore-{ID}"));
    *entries = entries[4..8].to_vec();
    for (n, row) in entries.iter_mut().enumerate() {
        row["saved"] = json!(base.join(n.to_string()));
    }
    let plan = pending(&f).unwrap();
    let mut names = Vec::new();
    assert_eq!(
        plan.matching_active(|name, _| {
            names.push(name);
            true
        }),
        Some((2, 2))
    );
    assert_eq!(names, MEMBERS);
    assert_eq!(plan.numbered[&3].name, MEMBERS[1]);
}

#[test]
fn r651_all_presence_patterns_require_an_existing_primary_for_every_included_family() {
    let mut accepted = 0;
    for mask in 0..=0x0fffu32 {
        let mut f = original();
        for (n, row) in f.journal["entries"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            let present = mask & (1 << n) != 0;
            row["existed"] = json!(present);
            if present {
                row["saved_sha256"] = json!("1".repeat(64));
            } else {
                row.as_object_mut().unwrap().remove("saved_sha256");
            }
        }
        let expected = mask & 0x111 == 0x111;
        let parsed = pending(&f);
        assert_eq!(parsed.is_some(), expected, "{mask:x}");
        if let Some(plan) = parsed {
            let count = mask.count_ones() as usize;
            assert_eq!(plan.matching_active(|_, _| true), Some((count, 12 - count)));
            accepted += 1;
        }
    }
    assert_eq!(accepted, 512);
}
