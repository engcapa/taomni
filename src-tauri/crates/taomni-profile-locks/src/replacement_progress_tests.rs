//! Simulate the production order independently of the role classifier.
//! No Windows handles, ACLs or SQLite access in these unit cases.
use super::*;
use crate::committed_journal::{Saved, parse, parse_uncommitted};
use serde_json::json;
use std::path::Path;

const ID: &str = "0d71bfae-6eaa-4e26-ac01-cf64ae580029";
const EPOCH: &str = "d8213ced-46db-42e8-bc19-97eac8950361";
const FAMILIES: [[&str; 4]; 3] = [MEMBERS, SESSION, NOTES];

fn old(i: usize) -> String {
    format!("{:064x}", i + 1)
}
fn new(i: usize) -> String {
    format!("{:064x}", i + 100)
}
fn index(name: &str) -> usize {
    FAMILIES.iter().flatten().position(|&n| n == name).unwrap()
}

fn plan(order: &[usize], present: u16) -> Plan {
    let replacement_order = order.iter().map(|&i| FAMILIES[i][0]).collect::<Vec<_>>();
    let stage = replacement_order
        .iter()
        .map(|&name| (name, (new(index(name)), 7)))
        .collect();
    let mut paths = BTreeSet::new();
    for &n in order {
        paths.extend(FAMILIES[n]);
    }
    let numbered = paths
        .into_iter()
        .enumerate()
        .filter(|(_, name)| present & (1 << index(name)) != 0)
        .map(|(ordinal, name)| {
            (
                ordinal as u32,
                Saved {
                    name,
                    sha256: old(index(name)),
                },
            )
        })
        .collect();
    Plan {
        id: ID.to_owned(),
        stage,
        replacement_order,
        previous: Default::default(),
        numbered,
    }
}

fn observe(name: &str, present: u16, changed: u16) -> Observed {
    let i = index(name);
    if present & (1 << i) == 0 || (i % 4 != 0 && changed & (1 << i) != 0) {
        Observed::Absent
    } else if changed & (1 << i) != 0 {
        Observed::File {
            sha256: new(i),
            bytes: 7,
        }
    } else {
        Observed::File {
            sha256: old(i),
            bytes: 9,
        }
    }
}

fn prefixes(order: &[usize], present: u16) -> Vec<u16> {
    let mut masks = vec![];
    let mut observed = 0;
    for &n in order {
        for slot in 0..4 {
            let bit = 1u16 << (4 * n + slot);
            if present & bit != 0 {
                observed |= bit;
                masks.push(observed);
            }
        }
    }
    masks
}

#[test]
fn r681_exhausts_every_twelve_slot_layout_in_all_six_direct_manifest_orders() {
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let present = 0x0fff;
        let p = plan(&order, present);
        let expected = prefixes(&order, present);
        for changed in 0..=present {
            let result = p.replacement_progress(|n| Some(observe(n, present, changed)));
            assert_eq!(
                result.is_some(),
                expected.contains(&changed),
                "{order:?} {changed:x}"
            );
            if let Some(progress) = result {
                assert_eq!(progress.families(), 3);
                assert_eq!(
                    progress.replaced.len(),
                    (changed & 0x111).count_ones() as usize
                );
                assert_eq!(
                    progress.removed.len(),
                    (changed & 0xeee).count_ones() as usize
                );
                assert_eq!(progress.removed.len() + progress.retained.len(), 9);
                assert!(progress.absent.is_empty());
            }
        }
    }
}

#[test]
fn r681_sparse_files_count_only_observed_removals_and_cover_every_original_sidecar_mask() {
    let order = [1, 0, 2];
    let mut accepted = 0;
    for present in 0..=0x0fff {
        if present & 0x111 != 0x111 {
            continue;
        }
        let p = plan(&order, present);
        assert!(
            p.replacement_progress(|n| Some(observe(n, present, 0)))
                .is_none()
        );
        for changed in prefixes(&order, present) {
            let current = p
                .replacement_progress(|n| Some(observe(n, present, changed)))
                .unwrap();
            assert_eq!(current.absent.len() + p.numbered.len(), 12);
            assert_eq!(
                current.replaced.len() + current.removed.len(),
                changed.count_ones() as usize
            );
            assert_eq!(current.replaced.first(), Some(&"desktop"));
            assert_eq!(current.families(), 3);
        }
        accepted += 1;
    }
    assert_eq!(accepted, 512);
}

#[test]
fn r681_never_identifies_rollback_deletions_recreated_preimages_or_the_all_original_mode_as_forward()
 {
    let p = plan(&[0, 2, 1], 0xfff);
    // The rollback removes all active entries in sorted journal order,
    // then recreates originals. At least one primary is gone until all
    // remaining primaries can only match their original versions again.
    let ordered = p.numbered.values().map(|v| v.name).collect::<Vec<_>>();
    let mut view = ordered
        .iter()
        .map(|&n| (n, observe(n, 0xfff, 0x10f)))
        .collect::<BTreeMap<_, _>>();
    let inspect =
        |v: &BTreeMap<&'static str, Observed>| p.replacement_progress(|n| v.get(n).cloned());
    assert!(inspect(&view).is_some());
    for &name in &ordered {
        view.insert(name, Observed::Absent);
        assert!(inspect(&view).is_none());
    }
    for &name in &ordered {
        view.insert(name, observe(name, 0xfff, 0));
        assert!(inspect(&view).is_none());
    }
    assert!(
        p.matching_active(|n, expected| expected == Some(old(index(n)).as_str()))
            .is_some()
    );
}

#[test]
fn r681_rejects_unknown_slots_wrong_sizes_changed_identity_ambiguous_roles_and_non_prefix_siblings()
{
    let p = plan(&[0, 1], 0x5f);
    let live = |name: &'static str| Some(observe(name, 0x5f, 0x3));
    let ok = p.replacement_progress(live).unwrap();
    assert_eq!(ok.replaced, ["agent"]);
    assert_eq!(ok.waiting, ["desktop"]);
    assert_eq!(ok.removed, ["agent:wal"]);
    assert_eq!(ok.retained, ["agent:shm", "agent:journal", "desktop:shm"]);
    assert_eq!(ok.absent, ["desktop:wal", "desktop:journal"]);
    for missing in MEMBERS.into_iter().chain(SESSION) {
        assert!(
            p.replacement_progress(|n| if n == missing { None } else { live(n) })
                .is_none()
        );
        assert!(
            p.replacement_progress(|n| if n == missing {
                Some(Observed::File {
                    sha256: "9".repeat(64),
                    bytes: 7,
                })
            } else {
                live(n)
            })
            .is_none()
        );
    }
    assert!(
        p.replacement_progress(|n| if n == MEMBERS[0] {
            Some(Observed::File {
                sha256: new(0),
                bytes: 8,
            })
        } else {
            live(n)
        })
        .is_none()
    );
    for changed in [0x2, 0x5, 0x9, 0x11, 0x13, 0x43, 0x10] {
        assert!(
            p.replacement_progress(|n| Some(observe(n, 0x5f, changed)))
                .is_none()
        );
    }
    for collision in [old(0), old(4), new(4)] {
        let mut ambiguous = plan(&[0, 1], 0x5f);
        ambiguous.stage.get_mut(MEMBERS[0]).unwrap().0 = collision.clone();
        assert!(
            ambiguous
                .replacement_progress(|n| if n == MEMBERS[0] {
                    Some(Observed::File {
                        sha256: collision.clone(),
                        bytes: 7,
                    })
                } else {
                    live(n)
                })
                .is_none()
        );
    }
    let mut duplicate = plan(&[0, 1], 0x5f);
    duplicate.replacement_order[1] = MEMBERS[0];
    assert!(duplicate.replacement_progress(live).is_none());
}

#[test]
fn r681_parse_preserves_intent_order_and_binds_original_aliases_independently_of_journal_slot_numbers()
 {
    let profile = Path::new("/private");
    let folder = format!("restore-{ID}");
    let saved = profile.join("backups").join(&folder);
    let order = [1, 0, 2];
    let original = plan(&order, 0x111);
    let slots = FAMILIES.into_iter().flatten().collect::<BTreeSet<_>>();
    let entries=slots.into_iter().enumerate().map(|(i,n)|{
        let mut row=json!({"path":profile.join(n),"saved":saved.join(i.to_string()),"existed":original.numbered.contains_key(&(i as u32))});
        if let Some(member)=original.numbered.get(&(i as u32)){row["saved_sha256"]=json!(member.sha256);}
        row
    }).collect::<Vec<_>>();
    let files = original
        .replacement_order
        .iter()
        .map(|n| {
            json!({
                "path":format!("databases/{n}"), "sha256":new(index(n)), "sizeBytes":7
            })
        })
        .collect::<Vec<_>>();
    let state = json!({"formatVersion":1,"generation":EPOCH}).to_string();
    let intent = json!({"staged_at":10,"manifest":{"appName":"Taomni","appVersion":"unit",
        "formatVersion":1,"createdAt":9,"backupScope":"custom","encrypted":false,"files":files}})
    .to_string();
    let data = |commit: bool| {
        json!({"agent_copies":{"directory":folder,"previous":[null,null,null,null]},
        "committed":commit,"entries":entries,"plugin_owners":[],"profile_generation":EPOCH})
        .to_string()
    };
    let parsed = parse_uncommitted(
        profile,
        state.as_bytes(),
        intent.as_bytes(),
        data(false).as_bytes(),
    )
    .unwrap();
    assert_eq!(parsed.numbered[&0].name, NOTES[0]);
    assert_eq!(parsed.numbered[&4].name, MEMBERS[0]);
    assert_eq!(parsed.numbered[&8].name, SESSION[0]);
    assert_eq!(parsed.replacement_order, [SESSION[0], MEMBERS[0], NOTES[0]]);
    let inspect = |p: &Plan| p.replacement_progress(|n| Some(observe(n, 0x111, 0x10)));
    let progress = inspect(&parsed).unwrap();
    assert_eq!(progress.replaced, ["desktop"]);
    assert_eq!(progress.waiting, ["agent", "notes"]);
    let mut proof = vec![];
    progress.bind(&mut proof);
    let mut reordered = progress.clone();
    reordered.waiting.reverse();
    let mut other = vec![];
    reordered.bind(&mut other);
    assert_ne!(proof, other);
    assert!(!String::from_utf8_lossy(&proof).contains(".db"));
    let committed = parse(
        profile,
        state.as_bytes(),
        intent.as_bytes(),
        data(true).as_bytes(),
    )
    .unwrap();
    assert!(inspect(&committed).is_none());
    assert!(
        parse_uncommitted(
            profile,
            state.as_bytes(),
            intent.as_bytes(),
            data(true).as_bytes()
        )
        .is_none()
    );
}

#[test]
fn r681_complete_active_replacement_before_commit_still_cannot_synthesize_an_original_role() {
    let p = plan(&[0], 0b1101);
    let live = |n| Some(observe(n, 0b1101, 0b1101));
    let progress = p.replacement_progress(live).unwrap();
    assert_eq!(progress.families(), 1);
    assert_eq!(progress.removed, ["agent:shm", "agent:journal"]);
    assert_eq!(progress.absent, ["agent:wal"]);
    assert!(progress.retained.is_empty() && progress.waiting.is_empty());
    let missing = plan(&[0], 0b1100);
    assert!(missing.replacement_progress(live).is_none());
    assert!(
        p.replacement_progress(|n| if n == MEMBERS[0] {
            Some(Observed::Absent)
        } else {
            live(n)
        })
        .is_none()
    );
}
