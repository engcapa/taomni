//! Offline evidence for one numbered Agent copy. This reader never opens
//! the recorded path or receives any bytes of the database being described.
use super::{
    super::{MEMBERS, Plan, digest},
    RecordError,
};
use std::io::Read;

#[path = "retained_member_copy.rs"]
pub(crate) mod copy;

#[derive(Debug, PartialEq, Eq)]
pub struct RetainedMemberRecord {
    pub id: String,
    pub ordinal: u32,
    pub name: &'static str,
}

#[derive(Debug, PartialEq, Eq)]
pub enum MemberRecordError {
    Header,
    Record(RecordError),
    Selection,
    Digest,
}

// Keep the independently saved digest out of arguments and public reports.
// Read exactly one ASCII line. Never trim or decode the following journal.
pub(crate) struct MemberDigest<'a>(&'a str);

pub(crate) fn read_digest<'a>(
    input: &mut impl Read,
    header: &'a mut [u8; 65],
) -> Result<MemberDigest<'a>, MemberRecordError> {
    use MemberRecordError::Header;
    input.read_exact(header).map_err(|_| Header)?;
    let value = std::str::from_utf8(&header[..64]).map_err(|_| Header)?;
    if header[64] != b'\n' || !digest(value) || value.bytes().all(|b| b == b'0') {
        return Err(Header);
    }
    Ok(MemberDigest(value))
}

pub(crate) fn compare(
    plan: &Plan,
    id: &str,
    ordinal: u32,
    name: &str,
    evidence: MemberDigest<'_>,
) -> Result<RetainedMemberRecord, MemberRecordError> {
    use MemberRecordError::{Digest, Selection};
    let saved = plan.numbered.get(&ordinal).ok_or(Selection)?;
    if plan.id != id || saved.name != name || !MEMBERS.contains(&saved.name) {
        return Err(Selection);
    }
    if evidence.0 != saved.sha256 {
        return Err(Digest);
    }
    Ok(RetainedMemberRecord {
        id: plan.id.clone(),
        ordinal,
        name: saved.name,
    })
}

/// Only the original Agent primary may be absent. The journal layout
/// fixes the ordinal, including any preceding Notes family and sparse
/// sidecar slots. This comparison grants no permission to change an ACL.
pub(crate) fn exactly_missing_primary(
    plan: &Plan,
    ordinal: u32,
    present: impl Iterator<Item = u32>,
) -> bool {
    matches!(ordinal, 0 | 4)
        && plan.numbered.get(&ordinal).is_some_and(|entry| {
            entry.name == MEMBERS[0]
                && !entry.sha256.bytes().all(|byte| byte == b'0')
                && plan.published_digest(MEMBERS[0]) == Some(entry.sha256.as_str())
        })
        && plan
            .numbered
            .keys()
            .copied()
            .filter(|n| *n != ordinal)
            .eq(present)
}

#[cfg(test)]
mod tests {
    use super::super::{
        CONTROL_LIMIT, read_exact_record,
        tests::{BASE, GENERATION, ID, fixture},
        verified_plan,
    };
    use super::*;
    use serde_json::{Value, json};
    use std::io::{self, Cursor};

    fn compare_fixture(
        journal: &Value,
        id: &str,
        ordinal: u32,
        name: &str,
        hash: char,
    ) -> Result<RetainedMemberRecord, MemberRecordError> {
        let mut bytes = format!("{}\n", hash.to_string().repeat(64)).into_bytes();
        bytes.extend(journal.to_string().as_bytes());
        let mut stream = Cursor::new(bytes);
        let mut header = [0; 65];
        let evidence = read_digest(&mut stream, &mut header)?;
        let mut raw = Vec::new();
        assert!(read_exact_record(&mut stream, &mut raw));
        let plan =
            verified_plan(&raw, [9; 32], [9; 32], GENERATION).map_err(MemberRecordError::Record)?;
        compare(&plan, id, ordinal, name, evidence)
    }

    #[test]
    fn r2446_matches_each_original_agent_slot_including_skipped_and_shifted_positions() {
        for families in 1..=3 {
            let start = if families == 3 { 4 } else { 0 };
            let mut journal = fixture(BASE, families);
            for (offset, name) in [MEMBERS[0], MEMBERS[3], MEMBERS[2], MEMBERS[1]]
                .into_iter()
                .enumerate()
            {
                let ordinal = start + offset;
                let row = &mut journal["entries"][ordinal];
                row["existed"] = json!(true);
                let expected = ['a', 'b', 'd', 'e'][offset];
                row["saved_sha256"] = json!(expected.to_string().repeat(64));
                assert_eq!(
                    compare_fixture(&journal, ID, ordinal as u32, name, expected),
                    Ok(RetainedMemberRecord {
                        id: ID.to_owned(),
                        ordinal: ordinal as u32,
                        name
                    })
                );
                assert_eq!(
                    compare_fixture(&journal, ID, ordinal as u32, name, 'f'),
                    Err(MemberRecordError::Digest)
                );
            }
        }
    }

    #[test]
    fn r2551_only_the_recorded_primary_may_be_missing_even_with_equal_digests() {
        for families in 1..=3 {
            let mut journal = fixture(BASE, families);
            let primary: u32 = if families == 3 { 4 } else { 0 };
            let sidecar = &mut journal["entries"][primary as usize + 3];
            sidecar["existed"] = json!(true);
            sidecar["saved_sha256"] = json!("c".repeat(64));
            let raw = journal.to_string();
            let plan = verified_plan(raw.as_bytes(), [7; 32], [7; 32], GENERATION).unwrap();
            let present = |skip: u32| plan.numbered.keys().copied().filter(move |n| *n != skip);
            assert!(exactly_missing_primary(&plan, primary, present(primary)));
            assert!(!exactly_missing_primary(
                &plan,
                primary,
                plan.numbered.keys().copied()
            ));
            assert!(!exactly_missing_primary(
                &plan,
                primary,
                present(primary).skip(1)
            ));
            assert!(!exactly_missing_primary(
                &plan,
                primary,
                present(primary).chain([99])
            ));
            for other in 0..12 {
                if other != primary {
                    assert!(!exactly_missing_primary(&plan, other, present(other)));
                    assert!(!exactly_missing_primary(&plan, primary, present(other)));
                }
            }
        }
    }

    #[test]
    fn r2446_equal_digests_cannot_select_another_role_gap_restore_or_database() {
        let journal = fixture(BASE, 3);
        for (id, ordinal, name) in [
            (GENERATION, 4, MEMBERS[0]),
            (ID, 7, MEMBERS[0]),
            (ID, 4, MEMBERS[1]),
            (ID, 5, MEMBERS[3]),
            (ID, 6, MEMBERS[2]),
            (ID, 0, "notes.db"),
            (ID, 8, "taomni.db"),
            (ID, 3, MEMBERS[1]),
            (ID, u32::MAX, MEMBERS[0]),
            (ID, 4, ".\\orchestration.db"),
            (ID, 4, "Orchestration.db"),
        ] {
            assert_eq!(
                compare_fixture(&journal, id, ordinal, name, 'c'),
                Err(MemberRecordError::Selection)
            );
        }
    }

    #[test]
    fn r2446_requires_the_whole_committed_record_even_for_a_matching_individual_digest() {
        let mut journal = fixture(BASE, 3);
        journal["profile_generation"] = json!(ID);
        assert_eq!(
            compare_fixture(&journal, ID, 4, MEMBERS[0], 'c'),
            Err(MemberRecordError::Record(RecordError::Generation))
        );
        for patch in 0..4 {
            let mut journal = fixture(BASE, 3);
            match patch {
                0 => journal["committed"] = json!(false),
                1 => journal["entries"][8]["saved_sha256"] = json!("0".repeat(64)),
                2 => journal["entries"][11]["saved"] = json!("unrelated"),
                _ => {
                    journal["entries"].as_array_mut().unwrap().pop();
                }
            }
            assert_eq!(
                compare_fixture(&journal, ID, 4, MEMBERS[0], 'c'),
                Err(MemberRecordError::Record(RecordError::Layout))
            );
        }
    }

    #[test]
    fn r2446_rejects_noncanonical_or_incomplete_independent_digest_lines() {
        let value = "a".repeat(64);
        for bad in [
            String::new(),
            value.clone(),
            format!("{value}\r\n"),
            format!("{value} \n"),
            format!("{}\n", "0".repeat(64)),
            format!("{}\n", "A".repeat(64)),
            format!("{}\n", "f".repeat(63)),
            format!("{}\n", "g".repeat(64)),
            format!("{}\n", "a".repeat(65)),
            format!("\u{feff}{value}\n"),
        ] {
            let mut header = [0; 65];
            assert!(matches!(
                read_digest(&mut bad.as_bytes(), &mut header),
                Err(MemberRecordError::Header)
            ));
        }
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
        }
        assert!(read_digest(&mut Broken, &mut [0; 65]).is_err());
    }

    #[test]
    fn r2446_header_does_not_consume_top_level_whitespace_or_shrink_the_record_limit() {
        let prefix = format!("{}\n", "1".repeat(64));
        for size in [0, 1, CONTROL_LIMIT, CONTROL_LIMIT + 1] {
            let mut source = prefix.as_bytes().chain(io::repeat(b'\n').take(size as u64));
            let mut header = [0; 65];
            assert!(read_digest(&mut source, &mut header).is_ok());
            let mut journal = Vec::new();
            assert_eq!(
                read_exact_record(source, &mut journal),
                (1..=CONTROL_LIMIT).contains(&size)
            );
            assert_eq!(journal, vec![b'\n'; size]);
        }
    }

    #[cfg(windows)]
    #[test]
    fn r2446_windows_reader_commits_the_original_journal_bytes_separately_from_the_member() {
        use crate::windows_private_files::pending_agent_restore::inspect_retained_member_record;
        use sha2::{Digest, Sha256};

        // Synthetic input only. No profile exists at the recorded path.
        let original = format!(" \r\n{}\r\n", fixture(BASE, 3));
        let commit: [u8; 32] = Sha256::digest(original.as_bytes()).into();
        let check = |raw: &str| {
            inspect_retained_member_record(raw.as_bytes(), commit, GENERATION, ID, 7, MEMBERS[1])
        };
        let header = "c".repeat(64);
        let source = format!("{header}\n{original}");
        assert_eq!(
            check(&source),
            Ok(RetainedMemberRecord {
                id: ID.to_owned(),
                ordinal: 7,
                name: MEMBERS[1],
            })
        );
        assert_eq!(
            check(source.trim_end()),
            Err(MemberRecordError::Record(RecordError::Digest))
        );
        assert_eq!(
            check(&format!("{header}\n")),
            Err(MemberRecordError::Record(RecordError::Stream))
        );
        assert_eq!(
            check(&format!("{header}\r\n{original}")),
            Err(MemberRecordError::Header)
        );
        assert_eq!(
            check(&format!("{}\n{original}", "b".repeat(64))),
            Err(MemberRecordError::Digest)
        );
    }
}
