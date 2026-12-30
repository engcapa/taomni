//! Only an intact staging set between removal of the original instruction
//! and cleanup. Neither digest can be obtained from this command.
use super::{ExitCode, failure, parse, previous};

const PREVIEW: &str = "--agent-staged-remainder";
const SELECT: &str = "--agent-protect-staged-remainder";

#[derive(Debug, PartialEq)]
struct Member<'a> {
    id: &'a str,
    bytes: u64,
    counts: [usize; 3],
    review: &'a str,
}

#[derive(Debug, PartialEq)]
struct Action<'a> {
    profile: &'a str,
    commit: [u8; 32],
    stage: [u8; 32],
    selected: Option<Member<'a>>,
}

fn count(value: &str, min: usize, max: usize) -> Option<usize> {
    let n = value.parse::<usize>().ok()?;
    ((min..=max).contains(&n) && n.to_string() == value).then_some(n)
}

fn digest(raw: &str) -> Option<[u8; 32]> {
    if raw.len() != 64
        || !raw
            .bytes()
            .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
    {
        return None;
    }
    let mut bytes = [0; 32];
    hex::decode_to_slice(raw.as_bytes(), &mut bytes).ok()?;
    (bytes != [0; 32]).then_some(bytes)
}

fn option(args: &[String]) -> Option<Action<'_>> {
    let (selected, remainder) = match args {
        [mode, rest @ ..] if mode == PREVIEW => (None, rest),
        [
            mode,
            id,
            bflag,
            b,
            sflag,
            s,
            nflag,
            n,
            pflag,
            p,
            original,
            history,
            rest @ ..,
        ] if mode == SELECT
            && previous::valid(id)
            && bflag == "--bytes"
            && sflag == "--staged-files"
            && nflag == "--numbered-files"
            && pflag == "--previous-files"
            && original == "--verified-original-journal"
            && history == "--verified-read-only-history" =>
        {
            let staged = count(s, 1, 3)?;
            let bytes = count(b, 1, 64 * 1024 * 1024 - (staged - 1))? as u64;
            let counts = [staged, count(n, staged, 4 * staged)?, count(p, 0, 4)?];
            (Some((id.as_str(), bytes, counts)), rest)
        }
        _ => return None,
    };
    let [cflag, c, sflag, s, verified, rest @ ..] = remainder else {
        return None;
    };
    if cflag != "--commit-sha256"
        || sflag != "--stage-sha256"
        || verified != "--verified-independent-record"
        || c == s
    {
        return None;
    }
    let (profile, token) = parse(rest)?;
    let selected = match (selected, token) {
        (None, None) => None,
        (Some((id, bytes, counts)), Some(review)) if review != c && review != s => {
            digest(review)?;
            Some(Member {
                id,
                bytes,
                counts,
                review,
            })
        }
        _ => return None,
    };
    Some(Action {
        profile,
        commit: digest(c)?,
        stage: digest(s)?,
        selected,
    })
}

#[cfg(any(windows, test))]
fn approval(action: &Action<'_>, id: &str, bytes: u64, counts: [usize; 3], proof: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"taomni.profile-privacy.pending-agent-remainder.v1\0");
    hash.update(action.commit);
    hash.update(action.stage);
    hash.update(bytes.to_le_bytes());
    for value in counts {
        hash.update((value as u64).to_le_bytes());
    }
    for raw in [
        action.profile.as_bytes(),
        id.as_bytes(),
        b"orchestration.db".as_slice(),
        proof,
    ] {
        hash.update((raw.len() as u64).to_le_bytes());
        hash.update(raw);
    }
    hex::encode(hash.finalize())
}

pub(super) fn run(args: &[String]) -> ExitCode {
    match option(args) {
        None => failure("INVALID_INPUT", 2),
        #[cfg(not(windows))]
        Some(_) => failure("WINDOWS_REQUIRED", 5),
        #[cfg(windows)]
        Some(action) => windows::run(action),
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::emit_json_and_exit;
    use serde_json::{Value, json};
    use std::path::Path;
    use taomni_profile_locks::windows_private_files::pending_agent_restore::{Review, review};

    fn current(row: &Review) -> Value {
        json!({"id":row.id,"name":"orchestration.db","bytes":row.bytes,
            "stagedFiles":row.staged_files,"numberedFiles":row.numbered_files,
            "previousFiles":row.previous_files,"change":row.change})
    }

    pub(super) fn run(action: Action<'_>) -> ExitCode {
        let selected = action.selected.as_ref().map(|m| Review {
            id: m.id.to_owned(),
            bytes: m.bytes,
            staged_files: m.counts[0],
            numbered_files: m.counts[1],
            previous_files: m.counts[2],
            change: true,
        });
        let mut attempted = false;
        let mut snapshot = None;
        let response = review(
            Path::new(action.profile),
            action.commit,
            action.stage,
            selected.as_ref(),
            |row, proof| {
                let token = || {
                    approval(
                        &action,
                        &row.id,
                        row.bytes,
                        [row.staged_files, row.numbered_files, row.previous_files],
                        proof,
                    )
                };
                let Some(target) = action.selected.as_ref() else {
                    let mut data = current(row);
                    if row.change {
                        data["review"] = json!(token());
                    }
                    snapshot = Some(data);
                    return false;
                };
                attempted = selected.as_ref() == Some(row) && token() == target.review;
                attempted
            },
        );
        let (row, applied) = match (response, selected, snapshot) {
            (Err(_), _, _) if attempted => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
            (Err(_), _, _) => return failure("AGENT_STAGED_REMAINDER_UNSAFE_OR_BUSY", 3),
            (Ok(None), Some(_), _) => return failure("PROFILE_REVIEW_CHANGED", 4),
            (Ok(None), None, Some(data)) => (data, false),
            (Ok(Some(row)), Some(_), None) if attempted && !row.change => (current(&row), true),
            _ => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        };
        emit_json_and_exit(
            &json!({"ok":true,"scope":"agent-staged-remainder","applied":applied,"current":row,
            "committed":true,"intentAbsent":true,"stagingComplete":true,
            "commitMatched":true,"stageMatched":true,"activeMatched":true,"originalsMatched":true,
            "independentRecordAttested":true,"readOnlyHistoryAttested":applied,
            "restoreAuthorized":false,"filesMoved":false}),
            0,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "b20fe7f7-bd72-4eb5-84c4-5d95f55c37a0";
    fn args(raw: &str) -> Vec<String> {
        raw.split_whitespace().map(str::to_string).collect()
    }
    fn request(apply: bool) -> String {
        let start = if apply {
            format!(
                "{SELECT} {ID} --bytes 321 --staged-files 2 --numbered-files 5 --previous-files 0 --verified-original-journal --verified-read-only-history"
            )
        } else {
            PREVIEW.into()
        };
        let token = if apply {
            format!(" --confirm-review {}", "c".repeat(64))
        } else {
            String::new()
        };
        format!(
            r#"{start} --commit-sha256 {} --stage-sha256 {} --verified-independent-record --profile-dir C:\profile{token} --json"#,
            "a".repeat(64),
            "b".repeat(64)
        )
    }

    #[test]
    fn r756_remainder_requires_two_independent_digests_and_exact_scope() {
        for apply in [false, true] {
            let raw = request(apply);
            let list = args(&raw);
            let parsed = option(&list).unwrap();
            assert_eq!(parsed.selected.is_some(), apply);
            for index in 0..list.len() {
                let mut missing = list.clone();
                missing.remove(index);
                assert!(option(&missing).is_none(), "missing {index}");
                let mut extra = list.clone();
                extra.insert(index, list[index].clone());
                assert!(option(&extra).is_none(), "duplicate {index}");
            }
            for invalid in [
                "0".repeat(64),
                "A".repeat(64),
                "b".repeat(64),
                "z".repeat(64),
                "a".repeat(63),
            ] {
                assert!(option(&args(&raw.replace(&"a".repeat(64), &invalid))).is_none());
            }
            for extra in [
                "--agent-closed-members",
                "--all",
                "--profile-dir another",
                "--agent-staging",
                "--ordinal 0",
            ] {
                assert!(option(&args(&format!("{raw} {extra}"))).is_none());
            }
        }
        assert!(
            option(&args(&request(false).replace(
                "--json",
                &format!("--confirm-review {} --json", "c".repeat(64))
            )))
            .is_none()
        );
    }

    #[test]
    fn r756_remainder_rejects_bad_counts_old_modes_and_witness_reuse() {
        let raw = request(true);
        for (old, new) in [
            ("--bytes 321", "--bytes 0"),
            ("--bytes 321", "--bytes 0321"),
            ("--bytes 321", "--bytes 67108864"),
            ("--staged-files 2", "--staged-files 0"),
            ("--staged-files 2", "--staged-files 4"),
            ("--numbered-files 5", "--numbered-files 1"),
            ("--numbered-files 5", "--numbered-files 9"),
            ("--previous-files 0", "--previous-files 5"),
            (SELECT, "--agent-closed-member"),
            (ID, "b20fe7f7-bd72-1eb5-84c4-5d95f55c37a0"),
        ] {
            assert!(option(&args(&raw.replace(old, new))).is_none(), "{new}");
        }
        for letter in ["a", "b", "0"] {
            assert!(option(&args(&raw.replace(&"c".repeat(64), &letter.repeat(64)))).is_none());
        }
    }

    #[test]
    fn r756_remainder_review_binds_profile_bytes_counts_pair_and_private_evidence() {
        let list = args(&request(false));
        let mut action = option(&list).unwrap();
        let baseline = approval(&action, ID, 321, [2, 5, 0], b"proof");
        for other in [
            approval(&action, ID, 322, [2, 5, 0], b"proof"),
            approval(&action, ID, 321, [1, 5, 0], b"proof"),
            approval(&action, ID, 321, [2, 6, 0], b"proof"),
            approval(&action, ID, 321, [2, 5, 1], b"proof"),
            approval(&action, "another", 321, [2, 5, 0], b"proof"),
            approval(&action, ID, 321, [2, 5, 0], b"changed"),
        ] {
            assert_ne!(baseline, other);
        }
        action.profile = r"C:\other";
        assert_ne!(baseline, approval(&action, ID, 321, [2, 5, 0], b"proof"));
        action.profile = r"C:\profile";
        action.commit = [7; 32];
        assert_ne!(baseline, approval(&action, ID, 321, [2, 5, 0], b"proof"));
        action.commit = [0xaa; 32];
        action.stage = [7; 32];
        assert_ne!(baseline, approval(&action, ID, 321, [2, 5, 0], b"proof"));
    }
}
