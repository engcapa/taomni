//! A second, explicit inspection of the run's original local branch. A path
//! overlap is a reason to review, never a conflict verdict or a write grant.
use super::*;
use std::collections::BTreeSet;
use std::ops::Bound::{Included, Unbounded};

pub(super) fn local_ref(base: &str) -> Result<String> {
    let name = base.strip_prefix("refs/heads/").unwrap_or(base);
    if name.is_empty()
        || name.len() > 255
        || name.split('/').count() > 32
        || !name.split('/').all(refs::segment)
        || name.starts_with("refs/")
        || name.starts_with("remotes/")
        || name.starts_with("tags/")
        || name.starts_with("taomni/")
        || name.starts_with("race/")
        || matches!(name, "HEAD" | "FETCH_HEAD" | "ORIG_HEAD" | "MERGE_HEAD")
        || (matches!(name.len(), 40 | 64) && name.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(invalid());
    }
    Ok(format!("refs/heads/{name}"))
}

pub(super) fn verify_run(store: &OrchestrationStore, run: &str, expected: &str) -> Result<()> {
    let matched: bool = store
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND base_ref=?2
            AND state IN ('active','settled') AND coordinator_principal='desktop-human')",
            params![run, expected],
            |row| row.get(0),
        )
        .map_err(|_| changed())?;
    if !matched {
        return Err(changed());
    }
    Ok(())
}

/// Ref names are already validated. A prefix match, an alias, an object
/// other than a commit, a second record or any trailing byte is ambiguous.
pub(super) fn read_head(raw: &[u8], reference: &str, width: usize) -> Result<String> {
    let oid = std::str::from_utf8(raw)
        .ok()
        .and_then(|s| s.strip_prefix(reference))
        .and_then(|s| s.strip_prefix('\t'))
        .and_then(|s| s.strip_suffix("\tcommit\t\n"))
        .filter(|s| s.len() == width && refs::oid(s))
        .ok_or_else(changed)?;
    Ok(oid.to_owned())
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Review {
    at_base: bool,
    branch_paths: usize,
    overlapping_winner_paths: usize,
}

fn intersects(path: &[u8], other: &BTreeSet<&[u8]>) -> bool {
    if other.contains(path)
        || path
            .iter()
            .enumerate()
            .any(|(i, b)| *b == b'/' && other.contains(&path[..i]))
    {
        return true;
    }
    let mut prefix = path.to_vec();
    prefix.push(b'/');
    other
        .range::<[u8], _>((Included(prefix.as_slice()), Unbounded))
        .next()
        .is_some_and(|p| p.starts_with(&prefix))
}

pub(super) fn review(at_base: bool, winner: &BTreeSet<&[u8]>, branch: &BTreeSet<&[u8]>) -> Review {
    Review {
        at_base,
        branch_paths: branch.len(),
        overlapping_winner_paths: winner
            .iter()
            .filter(|path| intersects(path, branch))
            .count(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r2801_resolve_only_named_local_branches_never_git_revision_expressions() {
        for name in ["release/team-1.0", "refs/heads/release/team-1.0"] {
            assert_eq!(local_ref(name).unwrap(), "refs/heads/release/team-1.0");
        }
        for name in [
            "HEAD",
            "heads/",
            "main..other",
            "/main",
            "main^",
            "refs/tags/v1",
            "refs/remotes/origin/main",
            "main@{0}",
            "refs/heads/race/review",
            "-q",
            "refs/heads/main.lock",
            "a\nb",
            "taomni/out",
            &"0".repeat(40),
            &"F".repeat(64),
        ] {
            assert!(local_ref(name).is_err(), "{name}");
        }
    }

    #[test]
    fn r2802_branch_inspection_needs_a_single_direct_commit_in_the_same_format() {
        let name = "refs/heads/release/v3";
        for width in [40, 64] {
            let id = "d".repeat(width);
            let raw = format!("{name}\t{id}\tcommit\t\n");
            assert_eq!(read_head(raw.as_bytes(), name, width).unwrap(), id);
            assert!(read_head(raw.as_bytes(), name, 104 - width).is_err());
            for invalid in [
                raw.repeat(2),
                raw.replace("commit", "tree"),
                raw.replace("commit\t", "commit\trefs/heads/main"),
                raw.replace("v3", "v31"),
                raw.replace(&id, &"0".repeat(width)),
                raw.trim_end().into(),
            ] {
                assert!(read_head(invalid.as_bytes(), name, width).is_err());
            }
        }
    }

    #[test]
    fn r2803_overlap_counts_winner_paths_once_including_file_directory_collisions() {
        let winner: BTreeSet<&[u8]> = [
            b"a".as_slice(),
            b"b/one",
            b"b/two",
            b"c",
            b"d/e",
            b"\xff/f",
            b"z",
        ]
        .into();
        let target: BTreeSet<&[u8]> = [
            b"a/f".as_slice(),
            b"a/h",
            b"b",
            b"c",
            b"d/else",
            b"\xff",
            b"za",
        ]
        .into();
        assert_eq!(
            review(false, &winner, &target),
            Review {
                at_base: false,
                branch_paths: 7,
                overlapping_winner_paths: 5
            }
        );
        assert_eq!(
            serde_json::to_value(review(true, &winner, &BTreeSet::new())).unwrap(),
            json!({"atBase":true,"branchPaths":0,"overlappingWinnerPaths":0})
        );
        // A later commit may have reverted every change back to the base tree.
        assert!(!review(false, &winner, &BTreeSet::new()).at_base);
    }
}
