//! A separately preserved committed journal is evidence only. It must
//! never replace a live control, authorize a write or imply a completed restore.
use super::CONTROL_LIMIT;
use std::io::Read;

#[path = "retained_member_record.rs"]
pub(crate) mod member;

/// Read the original byte stream before pinning the profile. Do not trim,
/// parse and re-serialize, or accept a valid prefix of an oversized input.
pub(crate) fn read_exact_record(input: impl Read, out: &mut Vec<u8>) -> bool {
    if !out.is_empty() {
        return false;
    }
    input
        .take(CONTROL_LIMIT as u64 + 1)
        .read_to_end(out)
        .is_ok()
        && (1..=CONTROL_LIMIT).contains(&out.len())
}

/// All three absences are required in addition to a separately supplied
/// nonzero digest and complete publication of the original copies.
pub(crate) fn eligible(
    expected: &[u8; 32],
    observed: &[u8; 32],
    journal_present: bool,
    intent_present: bool,
    stage_present: bool,
) -> bool {
    *expected != [0; 32]
        && expected == observed
        && !journal_present
        && !intent_present
        && !stage_present
}

/// A declaration from an independent record, never a live JournalReview.
/// No path, digest, ACL state, byte count or authorization leaves this layer.
#[derive(Debug, PartialEq, Eq)]
pub struct RetainedRecord {
    pub id: String,
    pub members: Vec<(u32, &'static str)>,
    pub other_files: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RecordError {
    Stream,
    Digest,
    Generation,
    Layout,
}

// This spelling is used for string comparison only. In particular, do not
// canonicalize it or pass it to anything that could contact a network share.
fn recorded_base(path: &str) -> Option<String> {
    let path = super::normalize(path)?;
    let (base, _) = path.rsplit_once('\\')?;
    local_base(base)?;
    Some(base.to_owned())
}

fn local_base(base: &str) -> Option<()> {
    if !base.as_bytes().first()?.is_ascii_alphabetic() || !base.get(1..)?.starts_with(":\\") {
        return None;
    }
    for part in base[3..].split('\\') {
        if part.is_empty()
            || part.ends_with([' ', '.'])
            || part.contains([':', '"', '<', '>', '|', '?', '*'])
            || part.chars().any(char::is_control)
        {
            return None;
        }
        let stem = part.split('.').next()?.trim_end().to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|suffix| {
                matches!(
                    suffix,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        {
            return None;
        }
    }
    Some(())
}

// Only a user-selected canonical local profile and two independently
// retained identifiers can reach the non-attributing inventory. Neither
// value constitutes a journal, a layout, or proof of any file's origin.
pub(crate) fn inventory_drive(profile: &str, id: &str, generation: &str) -> Option<u8> {
    if id == generation
        || !super::valid_id(id)
        || !super::valid_id(generation)
        || profile.contains('/')
        || !profile.get(3..)?.contains('\\')
    {
        return None;
    }
    local_base(profile)?;
    Some(profile.as_bytes()[0])
}

pub(crate) fn inventory_state(raw: &[u8], expected: &str) -> bool {
    (1..=super::STATE_LIMIT).contains(&raw.len())
        && super::valid_id(expected)
        && serde_json::from_slice::<super::State>(raw)
            .is_ok_and(|state| state.format_version == 1 && state.generation == expected)
}

pub(crate) fn verified_plan(
    raw: &[u8],
    expected: [u8; 32],
    observed: [u8; 32],
    generation: &str,
) -> Result<super::Plan, RecordError> {
    verified_plan_at(raw, expected, observed, generation, None)
}

/// If a live comparison was requested, reject an unrelated path here,
/// before opening any directory. This compares spelling only. Recheck
/// the live generation and every bound handle separately.
pub(crate) fn verified_plan_at(
    raw: &[u8],
    expected: [u8; 32],
    observed: [u8; 32],
    generation: &str,
    original: Option<&std::path::Path>,
) -> Result<super::Plan, RecordError> {
    use super::{Journal, layout, valid_id};
    use RecordError::{Digest, Generation, Layout, Stream};
    if !(1..=CONTROL_LIMIT).contains(&raw.len()) {
        return Err(Stream);
    }
    if expected == [0; 32] || expected != observed {
        return Err(Digest);
    }
    let journal: Journal = serde_json::from_slice(raw).map_err(|_| Layout)?;
    if !valid_id(generation) || generation != journal.profile_generation {
        return Err(Generation);
    }
    let base = recorded_base(&journal.entries.first().ok_or(Layout)?.path).ok_or(Layout)?;
    if original.is_some_and(|root| !super::same(&base, root)) {
        return Err(Layout);
    }
    // No live objects are available to reject placeholder content digests.
    if journal
        .staged_objects_v1
        .iter()
        .flatten()
        .chain(journal.agent_copies.previous.iter().flatten())
        .chain(
            journal
                .entries
                .iter()
                .filter_map(|entry| entry.saved_sha256.as_ref()),
        )
        .any(|digest| digest.bytes().all(|b| b == b'0'))
    {
        return Err(Layout);
    }
    layout::roles(std::path::Path::new(&base), generation, journal, true, None).ok_or(Layout)
}

pub(crate) fn compare_record(
    raw: &[u8],
    expected: [u8; 32],
    observed: [u8; 32],
    generation: &str,
) -> Result<RetainedRecord, RecordError> {
    use super::MEMBERS;
    let plan = verified_plan(raw, expected, observed, generation)?;
    let members: Vec<_> = plan
        .numbered
        .iter()
        .filter_map(|(&ordinal, row)| MEMBERS.contains(&row.name).then_some((ordinal, row.name)))
        .collect();
    Ok(RetainedRecord {
        id: plan.id,
        other_files: plan.numbered.len() - members.len(),
        members,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn r2811_numbered_inventory_requires_original_distinct_ids_and_a_local_profile_spelling() {
        let path = r"C:\Original user\Private";
        assert_eq!(inventory_drive(path, ID, GENERATION), Some(b'C'));
        assert_eq!(inventory_drive(path, ID, ID), None);
        for bad in ["", "CURRENT", &ID.to_ascii_uppercase(), "restore-id"] {
            assert_eq!(inventory_drive(path, bad, GENERATION), None);
            assert_eq!(inventory_drive(path, ID, bad), None);
        }
        for bad in [
            r"\\host\share\profile",
            r"\\?\C:\User\profile",
            r"C:\User\..\profile",
            r"C:\User\CON.txt",
            r"C:\User\profile.",
            r"C:\User\x:alt",
            r"C:\profile",
            "C:/User/profile",
            "profile",
        ] {
            assert_eq!(inventory_drive(bad, ID, GENERATION), None, "{bad}");
        }
    }

    #[test]
    fn r2811_current_profile_state_must_match_the_independent_generation_exactly() {
        let mut state = serde_json::json!({"formatVersion":1,"generation":GENERATION});
        let raw = serde_json::to_vec(&state).unwrap();
        assert!(inventory_state(&raw, GENERATION));
        assert!(!inventory_state(&raw, ID));
        assert!(!inventory_state(
            &[raw.as_slice(), raw.as_slice()].concat(),
            GENERATION
        ));
        let mut large = raw;
        large.resize(4097, b' ');
        assert!(!inventory_state(&large, GENERATION));
        state["formatVersion"] = serde_json::json!(2);
        assert!(!inventory_state(
            &serde_json::to_vec(&state).unwrap(),
            GENERATION
        ));
        state["formatVersion"] = serde_json::json!(1);
        state["extra"] = serde_json::json!(true);
        assert!(!inventory_state(
            &serde_json::to_vec(&state).unwrap(),
            GENERATION
        ));
    }

    #[test]
    fn r2276_external_bytes_require_all_absences_and_the_original_commit() {
        for mask in 0..8 {
            let check = |expected: u8, actual: u8| {
                eligible(
                    &[expected; 32],
                    &[actual; 32],
                    mask & 1 != 0,
                    mask & 2 != 0,
                    mask & 4 != 0,
                )
            };
            assert_eq!(check(1, 1), mask == 0);
            assert!(!check(1, 2));
            assert!(!check(0, 0));
        }
    }

    #[test]
    fn r2276_external_bytes_are_bounded_and_not_normalized() {
        let bytes = b" { }\r\n";
        let mut out = vec![];
        assert!(read_exact_record(&bytes[..], &mut out));
        assert_eq!(out, bytes);
        assert!(!read_exact_record(&bytes[..], &mut out));
        assert!(!read_exact_record(io::empty(), &mut vec![]));
        let mut full = vec![];
        assert!(read_exact_record(
            io::repeat(4).take(CONTROL_LIMIT as u64),
            &mut full
        ));
        assert_eq!(full.len(), CONTROL_LIMIT);
        let mut overflow = vec![];
        assert!(!read_exact_record(io::repeat(1), &mut overflow));
        assert_eq!(overflow.len(), CONTROL_LIMIT + 1);

        struct InterruptedRecord;
        impl Read for InterruptedRecord {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
        }
        assert!(!read_exact_record(
            bytes.as_slice().chain(InterruptedRecord),
            &mut vec![]
        ));
    }

    pub(super) const GENERATION: &str = "31b4436f-441e-4627-a98d-302579666d19";
    pub(super) const ID: &str = "7b1df879-a736-4c8f-b50f-6533c68960c8";
    pub(super) const BASE: &str = r"D:\Not a real profile\独立记录";
    use super::super::{MEMBERS, NOTES, SESSION};
    use serde_json::{Value, json};

    pub(super) fn fixture(base: &str, families: usize) -> Value {
        let mut names: Vec<_> = [MEMBERS, SESSION, NOTES]
            .into_iter()
            .take(families)
            .flatten()
            .collect();
        names.sort_unstable();
        let entries: Vec<_> = names
            .into_iter()
            .enumerate()
            .map(|(n, name)| {
                let existed = [MEMBERS[0], MEMBERS[1], SESSION[0], NOTES[0]].contains(&name);
                let mut row = json!({
                    "path": format!(r"{base}\{name}"),
                    "saved": format!(r"{base}\backups\restore-{ID}\{n}"),
                    "existed":existed
                });
                if existed {
                    row["saved_sha256"] = json!("c".repeat(64));
                }
                row
            })
            .collect();
        json!({
            "agent_copies":{"directory":format!("restore-{ID}"),"previous":[null,null,null,null]},
            "entries": entries, "committed":true, "plugin_owners":[], "profile_generation": GENERATION
        })
    }

    fn inspect(record: &Value) -> Result<RetainedRecord, RecordError> {
        compare_record(record.to_string().as_bytes(), [9; 32], [9; 32], GENERATION)
    }

    #[test]
    fn r2371_record_reports_original_agent_slots_only_with_independent_generation() {
        for families in 1..=3 {
            for base in [BASE, &format!(r"\\?\{BASE}")] {
                let mut journal = fixture(base, families);
                let start = if families == 3 { 4 } else { 0 };
                let record = RetainedRecord {
                    id: ID.to_owned(),
                    members: vec![(start, MEMBERS[0]), (start + 3, MEMBERS[1])],
                    other_files: families - 1,
                };
                assert_eq!(inspect(&journal).unwrap(), record);
                journal["staged_objects_v1"] = json!(
                    (1..=families + 2)
                        .map(|v| format!("{v:064x}"))
                        .collect::<Vec<_>>()
                );
                assert_eq!(inspect(&journal).unwrap(), record);
            }
        }
    }

    #[test]
    fn r2371_record_rejects_input_and_digest_conflicts_before_examining_the_layout() {
        let data = fixture(BASE, 1).to_string();
        let raw = data.as_bytes();
        for bad in [&[][..], &vec![0u8; CONTROL_LIMIT + 1][..]] {
            assert_eq!(
                compare_record(bad, [1; 32], [1; 32], GENERATION),
                Err(RecordError::Stream)
            );
        }
        for invalid in [raw, b"missing fields"] {
            for (a, b) in [(1, 2), (0, 0)] {
                assert_eq!(
                    compare_record(invalid, [a; 32], [b; 32], GENERATION),
                    Err(RecordError::Digest)
                );
            }
        }
        for generation in [ID, "", &GENERATION.to_ascii_uppercase()] {
            assert_eq!(
                compare_record(raw, [1; 32], [1; 32], generation),
                Err(RecordError::Generation)
            );
        }
        let mut record = fixture(BASE, 1);
        record["profile_generation"] = json!("0");
        assert_eq!(
            compare_record(record.to_string().as_bytes(), [1; 32], [1; 32], "0"),
            Err(RecordError::Generation)
        );
        let duplicate = data.replacen('{', r#"{"committed":true,"#, 1);
        assert_eq!(
            compare_record(duplicate.as_bytes(), [1; 32], [1; 32], GENERATION),
            Err(RecordError::Layout)
        );
    }

    #[test]
    fn r2551_live_comparison_must_start_at_the_recorded_local_root() {
        let raw = fixture(BASE, 2).to_string();
        let matches = |path: &str| {
            verified_plan_at(
                raw.as_bytes(),
                [7; 32],
                [7; 32],
                GENERATION,
                Some(std::path::Path::new(path)),
            )
            .is_ok()
        };
        assert!(matches(BASE));
        assert!(matches(&format!(r"\\?\{BASE}")));
        assert!(matches(&BASE.replace('\\', "/")));
        for wrong in [
            BASE.to_ascii_lowercase(),
            format!(r"{BASE}\.."),
            format!(r"{BASE}\"),
            format!(r"\\server\share\{BASE}"),
            format!(r"\\?\{}", BASE.replace('\\', "/")),
            "D:relative".to_string(),
        ] {
            assert!(!matches(&wrong));
        }
    }

    #[test]
    fn r2371_record_requires_a_consistent_local_drive_layout_without_normalizing_aliases() {
        for root in [
            "",
            "relative",
            "C:",
            r"D:\",
            r"\\server\share\profile",
            r"\\?\UNC\host\share",
            r"\\.\C:\profile",
            r"\\?\D:/user",
            r"C:\..\user",
            r"C:\.\user",
            r"C:\path\\name",
            r"C:\user ",
            r"C:\abc.",
            r"C:\user:stream",
            r"C:\NUL ",
            r"C:\com1.db",
        ] {
            assert_eq!(
                inspect(&fixture(root, 1)),
                Err(RecordError::Layout),
                "{root:?}"
            );
        }
        let mut original = fixture(BASE, 2);
        for entry in original["entries"].as_array_mut().unwrap() {
            entry["path"] = json!(entry["path"].as_str().unwrap().replace('\\', "/"));
        }
        assert!(inspect(&original).is_ok());
        for field in ["path", "saved"] {
            let mut other = original.clone();
            other["entries"][3][field] = fixture(r"D:\different", 2)["entries"][3][field].clone();
            assert_eq!(inspect(&other), Err(RecordError::Layout));
        }
    }

    #[test]
    fn r2371_record_rejects_missing_primaries_ambiguous_slots_and_fabricated_controls() {
        let original = fixture(BASE, 3);
        for ordinal in [0, 4, 8] {
            let mut record = original.clone();
            let row = &mut record["entries"][ordinal];
            row["existed"] = json!(false);
            row.as_object_mut().unwrap().remove("saved_sha256");
            assert_eq!(inspect(&record), Err(RecordError::Layout));
        }
        for pointer in ["/agent_copies/previous/0", "/entries/4/saved_sha256"] {
            let mut record = original.clone();
            *record.pointer_mut(pointer).unwrap() = json!("0".repeat(64));
            assert_eq!(inspect(&record), Err(RecordError::Layout));
        }
        for override_fields in [
            json!({"committed":false}),
            json!({"plugin_owners":["external"]}),
            json!({"review":"unexpected"}),
            json!({"staged_objects_v1":null}),
            json!({"staged_objects_v1":["0".repeat(64),"1".repeat(64),"2".repeat(64),"3".repeat(64),"4".repeat(64)]}),
        ] {
            let mut record = original.clone();
            record
                .as_object_mut()
                .unwrap()
                .extend(override_fields.as_object().unwrap().clone());
            assert_eq!(inspect(&record), Err(RecordError::Layout));
        }
        let mut swapped = original;
        swapped["entries"].as_array_mut().unwrap().swap(4, 7);
        assert_eq!(inspect(&swapped), Err(RecordError::Layout));
    }
}
