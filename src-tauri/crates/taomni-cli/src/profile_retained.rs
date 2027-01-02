//! Compare an independently retained original with the pinned copies.
//! Accept no filename for the journal, no repair flag and no consent token.
use super::{ExitCode, closed_member, failure};

#[path = "profile_retained_member_record.rs"]
mod member;
#[path = "profile_retained_record.rs"]
mod record;
#[path = "profile_retained_set.rs"]
mod set;
#[path = "profile_unattributed.rs"]
mod unattributed;

const MODE: &str = "--agent-retained-members";

pub(super) fn handles(args: &[String]) -> bool {
    matches!(
        args.first().map(String::as_str),
        Some(
            MODE | record::MODE
                | member::MODE
                | member::PUBLISHED
                | member::copy::MODE
                | member::linked::MODE
                | set::MODE
                | unattributed::MODE
        )
    )
}

fn option(args: &[String]) -> Option<([u8; 32], &str)> {
    let [mode, input, tail @ ..] = args else {
        return None;
    };
    if mode != MODE || input != "--original-journal-stdin" {
        return None;
    }
    let (digest, profile, token) = closed_member::original(tail)?;
    token.is_none().then_some((digest, profile))
}

pub(super) fn run(args: &[String]) -> ExitCode {
    if args.first().is_some_and(|value| value == set::MODE) {
        return set::run(args);
    }
    if args
        .first()
        .is_some_and(|value| value == member::linked::MODE)
    {
        return member::linked::run(args);
    }
    if args
        .first()
        .is_some_and(|value| value == unattributed::MODE)
    {
        return unattributed::run(args);
    }
    if args
        .first()
        .is_some_and(|value| value == member::copy::MODE)
    {
        return member::copy::run(args);
    }
    if args.first().is_some_and(|value| value == member::PUBLISHED) {
        return member::run_published(args);
    }
    if args.first().is_some_and(|value| value == member::MODE) {
        return member::run(args);
    }
    if args.first().is_some_and(|value| value == record::MODE) {
        return record::run(args);
    }
    match option(args) {
        None => failure("INVALID_INPUT", 2),
        #[cfg(not(windows))]
        Some(_) => failure("WINDOWS_REQUIRED", 5),
        #[cfg(windows)]
        Some((digest, profile)) => inspect(digest, profile),
    }
}

#[cfg(windows)]
fn inspect(digest: [u8; 32], profile: &str) -> ExitCode {
    use crate::{emit_json_and_exit, json};
    use std::{io::IsTerminal, path::Path};
    use taomni_profile_locks::windows_private_files::pending_agent_restore::inspect_retained_members;

    let input = std::io::stdin();
    if input.is_terminal() {
        return failure("ORIGINAL_JOURNAL_STREAM_REQUIRED", 2);
    }
    let Ok((review, progress, guarded)) =
        inspect_retained_members(Path::new(profile), digest, input.lock())
    else {
        return failure("RETAINED_MEMBER_COMPARISON_FAILED", 5);
    };
    let members: Vec<_> = review
        .members
        .iter()
        .map(|m| {
            json!({
                "ordinal":m.ordinal,"name":m.name,"bytes":m.bytes,"readShared":m.change
            })
        })
        .collect();
    emit_json_and_exit(
        &json!({
            "ok":true,"scope":"agent-retained-members","applied":false,
            "restoreAuthorized":false,"originalMatched":true,"controlsAbsent":true,
            "current":{
                "id":review.id,"members":members,"guardedFiles":review.guarded_files,
                "movedFiles":progress.moved.len(),"publishedFiles":progress.published.len(),
                "guardedPublishedFiles":guarded
            }
        }),
        0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> Vec<String> {
        [
            MODE,
            "--original-journal-stdin",
            "--commit-sha256",
            &"a".repeat(64),
            "--verified-independent-record",
            "--profile-dir",
            r"C:\Original profile",
            "--json",
        ]
        .map(String::from)
        .into()
    }

    #[test]
    fn r2277_read_only_comparison_needs_the_independent_record_and_original_stream() {
        let args = words();
        assert_eq!(option(&args), Some(([0xaa; 32], args[6].as_str())));
        for i in 0..args.len() {
            let mut omitted = words();
            omitted.remove(i);
            assert!(option(&omitted).is_none(), "removed index {i}");
            let mut doubled = words();
            doubled.insert(i, args[i].clone());
            assert!(option(&doubled).is_none(), "repeated index {i}");
        }
        for bad in [
            "0".repeat(64),
            "A".repeat(64),
            "a".repeat(63),
            "a".repeat(65),
            "g".repeat(64),
        ] {
            let mut args = words();
            args[3] = bad;
            assert!(option(&args).is_none());
        }
    }

    #[test]
    fn r2277_no_live_journal_alias_path_argument_or_permission_change_can_enter() {
        for mode in [
            "--agent-closed-members",
            "--agent-closed-member",
            "--agent-journal-members",
            "--closed-copies",
        ] {
            let mut args = words();
            args[0] = mode.into();
            assert!(option(&args).is_none());
        }
        for flag in [
            "--confirm-review",
            "--ordinal",
            "--verified-read-only-history",
            "--journal-path",
        ] {
            let mut args = words();
            args.splice(7..7, [flag.to_string(), "b".repeat(64)]);
            assert!(option(&args).is_none());
        }
        let mut args = words();
        args[1] = r"C:\copy\restore_journal.json".into();
        assert!(option(&args).is_none());
    }
}
