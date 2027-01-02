//! Metadata only for unlabelled numbered siblings. No permission-changing
//! variant and no claim that a number denotes an Agent database member.
use super::{ExitCode, failure};
use crate::profile_privacy::{parse, previous};

pub(super) const MODE: &str = "--unattributed-numbered-files";

fn option(args: &[String]) -> Option<(&str, &str, &str)> {
    let [
        mode,
        restore,
        id,
        original,
        generation,
        verified,
        only,
        rest @ ..,
    ] = args
    else {
        return None;
    };
    if mode != MODE
        || restore != "--restore-id"
        || original != "--original-generation"
        || !previous::valid(id)
        || !previous::valid(generation)
        || id == generation
        || verified != "--verified-independent-identifiers"
        || only != "--numbered-only-before-inspection"
    {
        return None;
    }
    let (path, review) = parse(rest)?;
    if review.is_some()
        || !path.as_bytes().first()?.is_ascii_alphabetic()
        || !path.get(1..)?.starts_with(":\\")
        || path.contains('/')
    {
        return None;
    }
    Some((path, id, generation))
}

pub(super) fn run(args: &[String]) -> ExitCode {
    match option(args) {
        None => failure("INVALID_INPUT", 2),
        #[cfg(not(windows))]
        Some(_) => failure("WINDOWS_REQUIRED", 5),
        #[cfg(windows)]
        Some((path, id, generation)) => {
            use taomni_profile_locks::windows_private_files::pending_agent_restore::inspect_unattributed_numbers;
            let Ok(entries) =
                inspect_unattributed_numbers(std::path::Path::new(path), id, generation)
            else {
                return failure("NUMBERED_INVENTORY_UNVERIFIED", 5);
            };
            crate::emit_json_and_exit(&report(id, &entries), 0)
        }
    }
}

#[cfg(any(windows, test))]
fn report(id: &str, entries: &[(u32, bool)]) -> serde_json::Value {
    use serde_json::json;
    let files: Vec<_> = entries
        .iter()
        .map(|&(ordinal, shared)| json!({"ordinal":ordinal,"readShared":shared}))
        .collect();
    json!({
        "ok":true,"scope":"unattributed-numbered-files",
        "generationMatched":true,"controlsAbsent":true,"numberedOnly":true,
        "sourceVerified":false,"contentChecked":false,"applied":false,"restoreAuthorized":false,
        "current":{"id":id,"files":files}
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "7b1df879-a736-4c8f-b50f-6533c68960c8";
    const GENERATION: &str = "31b4436f-441e-4627-a98d-302579666d19";
    const PATH: &str = r"C:\User\Original profile";

    fn words() -> Vec<String> {
        [
            MODE,
            "--restore-id",
            ID,
            "--original-generation",
            GENERATION,
            "--verified-independent-identifiers",
            "--numbered-only-before-inspection",
            "--profile-dir",
            PATH,
            "--json",
        ]
        .map(String::from)
        .into()
    }

    #[test]
    fn r2813_unsupported_modes_and_unconfirmed_or_ambiguous_identifiers_are_ineligible() {
        let args = words();
        assert!(super::super::handles(&args));
        assert!(super::super::option(&args).is_none());
        assert_eq!(option(&args), Some((PATH, ID, GENERATION)));
        for i in 0..args.len() {
            let mut missing = words();
            missing.remove(i);
            assert!(option(&missing).is_none(), "missing {i}");
            let mut repeated = words();
            repeated.insert(i, args[i].clone());
            assert!(option(&repeated).is_none(), "duplicate {i}");
        }
        for (i, value) in [
            (0, "--agent-retained-members"),
            (0, "--agent-retained-member-copy"),
            (0, "--agent-restore-parent"),
            (2, GENERATION),
            (4, ID),
            (2, "unknown"),
            (4, "new"),
            (5, "--verified-independent-record"),
            (6, "--verified-read-only-history"),
            (8, ""),
            (8, r"\\host\share\profile"),
            (8, r"\\?\C:\User\profile"),
            (8, "relative"),
            (8, "C:/User/profile"),
            (8, r"C:User\profile"),
            (8, "--json"),
        ] {
            let mut changed = words();
            changed[i] = value.into();
            assert!(option(&changed).is_none(), "field {i}");
        }
        for extra in [
            "--confirm-review",
            "--ordinal",
            "--original-journal-stdin",
            "--commit-sha256",
            "--agent-file",
            "--protect-staged-group",
        ] {
            let mut changed = words();
            changed.splice(9..9, [extra.to_owned(), "a".repeat(64)]);
            assert!(option(&changed).is_none(), "{extra}");
        }
    }

    #[test]
    fn r2813_numbered_observation_exposes_only_the_invited_id_and_present_acl_flags() {
        let response = report(ID, &[(0, false), (4, true), (11, false)]);
        assert_eq!(
            response,
            serde_json::json!({
                "ok":true,"scope":"unattributed-numbered-files",
                "generationMatched":true,"controlsAbsent":true,"numberedOnly":true,
                "sourceVerified":false,"contentChecked":false,"applied":false,"restoreAuthorized":false,
                "current":{"id":ID,"files":[{"ordinal":0,"readShared":false},
                    {"ordinal":4,"readShared":true},{"ordinal":11,"readShared":false}]}
            })
        );
        for field in [
            GENERATION,
            PATH,
            "bytes",
            "agent-file",
            "name",
            "hash",
            "review",
            "orchestration.db",
            "credential",
        ] {
            assert!(!response.to_string().contains(field));
        }
    }
}
