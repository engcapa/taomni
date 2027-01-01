//! Offline evidence only. The historical generation and digest must come
//! from an independent record. This operation has no profile or write target.
use super::{ExitCode, closed_member, failure};
use crate::profile_privacy::previous;

pub(super) const MODE: &str = "--agent-retained-record";

fn option(args: &[String]) -> Option<([u8; 32], &str)> {
    let [mode, input, flag, hash, epoch, generation, verified, json] = args else {
        return None;
    };
    if mode != MODE
        || input != "--original-journal-stdin"
        || flag != "--commit-sha256"
        || epoch != "--original-generation"
        || !previous::valid(generation)
        || verified != "--verified-independent-record"
        || json != "--json"
    {
        return None;
    }
    Some((closed_member::witness(hash)?, generation))
}

pub(super) fn run(args: &[String]) -> ExitCode {
    match option(args) {
        None => failure("INVALID_INPUT", 2),
        #[cfg(not(windows))]
        Some(_) => failure("WINDOWS_REQUIRED", 5),
        #[cfg(windows)]
        Some((digest, generation)) => inspect(digest, generation),
    }
}

#[cfg(windows)]
fn inspect(digest: [u8; 32], generation: &str) -> ExitCode {
    use std::io::IsTerminal;
    use taomni_profile_locks::windows_private_files::pending_agent_restore::inspect_retained_record;

    let input = std::io::stdin();
    if input.is_terminal() {
        return failure("ORIGINAL_JOURNAL_STREAM_REQUIRED", 2);
    }
    match inspect_retained_record(input.lock(), digest, generation) {
        Err(error) => failure(record_error(error), 5),
        Ok(record) => {
            crate::emit_json_and_exit(&report(&record.id, &record.members, record.other_files), 0)
        }
    }
}

#[cfg(windows)]
pub(super) fn record_error(
    error: taomni_profile_locks::windows_private_files::pending_agent_restore::RecordError,
) -> &'static str {
    use taomni_profile_locks::windows_private_files::pending_agent_restore::RecordError;
    match error {
        RecordError::Stream => "RETAINED_RECORD_STREAM_INVALID",
        RecordError::Digest => "RETAINED_RECORD_DIGEST_MISMATCH",
        RecordError::Generation => "RETAINED_RECORD_GENERATION_MISMATCH",
        RecordError::Layout => "RETAINED_RECORD_LAYOUT_UNVERIFIED",
    }
}

#[cfg(any(windows, test))]
fn report(id: &str, members: &[(u32, &str)], others: usize) -> serde_json::Value {
    use serde_json::json;
    let rows: Vec<_> = members
        .iter()
        .map(|(ordinal, name)| json!({"ordinal":ordinal,"name":name}))
        .collect();
    json!({
        "ok":true,"scope":"agent-retained-record","digestMatched":true,
        "generationMatched":true,"layoutMatched":true,"profileChecked":false,
        "filesChecked":false,"applied":false,"restoreAuthorized":false,
        "record":{"id":id,"members":rows,"otherFiles":others}
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const GENERATION: &str = "31b4436f-441e-4627-a98d-302579666d19";
    const RECORD_ID: &str = "7b1df879-a736-4c8f-b50f-6533c68960c8";

    fn words() -> Vec<String> {
        [
            MODE,
            "--original-journal-stdin",
            "--commit-sha256",
            &"a".repeat(64),
            "--original-generation",
            GENERATION,
            "--verified-independent-record",
            "--json",
        ]
        .map(String::from)
        .into()
    }

    #[test]
    fn r2372_record_input_requires_exact_original_evidence_without_a_profile() {
        let args = words();
        assert!(super::super::handles(&args));
        assert_eq!(option(&args), Some(([0xaa; 32], GENERATION)));
        assert!(super::super::option(&args).is_none());
        for i in 0..args.len() {
            let mut less = words();
            less.remove(i);
            assert!(option(&less).is_none());
            let mut more = words();
            more.insert(i, args[i].clone());
            assert!(option(&more).is_none());
            let mut moved = words();
            moved.swap(i, (i + 1) % args.len());
            assert!(option(&moved).is_none());
        }
        for invalid in [
            "0".repeat(64),
            "A".repeat(64),
            "b".repeat(63),
            "c".repeat(65),
            "x".repeat(64),
        ] {
            let mut args = words();
            args[3] = invalid;
            assert!(option(&args).is_none());
        }
        for invalid in [
            GENERATION.to_ascii_uppercase(),
            GENERATION.replace("-4", "-3"),
            GENERATION.replace("-a", "-7"),
            GENERATION.replace('-', ""),
            format!(" {GENERATION}"),
            r"C:\profile".into(),
        ] {
            let mut args = words();
            args[5] = invalid;
            assert!(option(&args).is_none());
        }
    }

    #[test]
    fn r2372_record_never_accepts_live_mode_a_path_or_a_repair_token() {
        for mode in [
            super::super::MODE,
            "--agent-closed-members",
            "--agent-journal-members",
            "--agent-closed-member",
        ] {
            let mut args = words();
            args[0] = mode.to_owned();
            assert!(option(&args).is_none());
        }
        for flag in [
            "--profile-dir",
            "--journal-path",
            "--confirm-review",
            "--ordinal",
            "--verified-read-only-history",
        ] {
            let mut args = words();
            args.splice(7..7, [flag.to_owned(), "b".repeat(64)]);
            assert!(option(&args).is_none());
        }
        let mut args = words();
        args[1] = r"C:\fake\original.json".into();
        assert!(option(&args).is_none());
        args = words();
        args[4] = "--profile-dir".into();
        assert!(option(&args).is_none());
    }

    #[test]
    fn r2372_record_reply_is_a_closed_list_of_declarations_without_live_claims() {
        let members = [(4, "orchestration.db"), (7, "orchestration.db-wal")];
        assert_eq!(
            report(RECORD_ID, &members, 3),
            serde_json::json!({
                "ok":true, "scope":"agent-retained-record", "digestMatched":true,
                "generationMatched":true, "layoutMatched":true, "profileChecked":false,
                "filesChecked":false, "applied":false, "restoreAuthorized":false,
                "record":{"id":RECORD_ID,"members":[
                    {"ordinal":4,"name":"orchestration.db"},{"ordinal":7,"name":"orchestration.db-wal"}
                ],"otherFiles":3}
            })
        );
    }
}
