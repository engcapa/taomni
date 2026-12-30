//! The staged files are witnesses only. One original numbered Agent file
//! can be selected after an independent review of the complete remainder.
use super::{
    ExitCode, failure, parse, previous,
    staged_remainder::{count, digest},
    staged_tail::absolute,
};

const INSPECT: &str = "--staged-ordinals";
const APPLY: &str = "--protect-staged-ordinal";
const AGENT: [&str; 4] = [
    "orchestration.db",
    "orchestration.db-journal",
    "orchestration.db-shm",
    "orchestration.db-wal",
];

#[derive(Debug, PartialEq)]
struct Selection<'a> {
    ordinal: u32,
    name: &'static str,
    size: u64,
    token: &'a str,
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
struct Action<'a> {
    id: &'a str,
    profile: &'a str,
    original: usize,
    cleared: usize,
    commit: [u8; 32],
    stage: [u8; 32],
    tail: Option<[u8; 32]>,
    selected: Option<Selection<'a>>,
}

fn option(args: &[String]) -> Option<Action<'_>> {
    let [
        mode,
        id,
        a,
        files,
        b,
        removed,
        c,
        first,
        d,
        second,
        rest @ ..,
    ] = args
    else {
        return None;
    };
    if !matches!(mode.as_str(), INSPECT | APPLY)
        || !previous::valid(id)
        || a != "--staged-files"
        || b != "--cleared"
        || c != "--commit-sha256"
        || d != "--stage-sha256"
        || first == second
    {
        return None;
    }
    let original = count(files, 1, 3)?;
    let cleared = count(removed, 0, original - 1)?;
    let commit = digest(first)?;
    let stage = digest(second)?;
    let (tail, rest) = if cleared > 0 {
        let [flag, value, rest @ ..] = rest else {
            return None;
        };
        if flag != "--tail-sha256" || value == first || value == second {
            return None;
        }
        (Some(digest(value)?), rest)
    } else {
        (None, rest)
    };
    let [statement, args @ ..] = rest else {
        return None;
    };
    if statement != "--verified-independent-record" {
        return None;
    }
    let (profile, selected) = if mode == APPLY {
        let [
            a,
            ordinal,
            b,
            name,
            c,
            bytes,
            all,
            journal,
            history,
            rest @ ..,
        ] = args
        else {
            return None;
        };
        if a != "--ordinal"
            || b != "--agent-file"
            || c != "--bytes"
            || all != "--verified-all-members"
            || journal != "--verified-original-journal"
            || history != "--verified-read-only-history"
        {
            return None;
        }
        // All four destinations consume a slot, including absent
        // sidecars. Only the complete three-file journal has Notes
        // before Agent in the sorted recovery table.
        let base = if original == 3 { 4 } else { 0 };
        let ordinal = count(ordinal, base, base + 3)?;
        let expected = AGENT[ordinal - base];
        if name != expected {
            return None;
        }
        let name = expected;
        let size = bytes.parse::<u64>().ok()?;
        if bytes != &size.to_string()
            || size > 8 * 1024 * 1024 * 1024
            || (size == 0 && name == AGENT[0])
        {
            return None;
        }
        let (profile, proof) = parse(rest)?;
        let token = proof?;
        digest(token)?;
        (
            profile,
            Some(Selection {
                ordinal: ordinal as u32,
                name,
                size,
                token,
            }),
        )
    } else {
        let (profile, proof) = parse(args)?;
        if proof.is_some() {
            return None;
        }
        (profile, None)
    };
    absolute(profile).then_some(Action {
        profile,
        id,
        original,
        cleared,
        commit,
        stage,
        tail,
        selected,
    })
}

#[cfg(any(windows, test))]
fn ticket(action: &Action<'_>, ordinal: u32, name: &str, bytes: u64, evidence: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"taomni.profile-privacy.staged-ordinal.v1\0");
    hash.update([action.original as u8, action.cleared as u8]);
    hash.update(action.commit);
    hash.update(action.stage);
    if let Some(tail) = action.tail {
        hash.update(tail);
    }
    hash.update(bytes.to_le_bytes());
    hash.update(
        super::journal_member::digest(action.profile, action.id, ordinal, name, evidence)
            .as_bytes(),
    );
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
    use crate::{emit_json_and_exit, profile_privacy::journal_member};
    use serde_json::{Value, json};
    use std::path::Path;
    use taomni_profile_locks::windows_private_files::{
        JournalMember,
        pending_agent_restore::{OrdinalReview, review_pending_ordinals},
    };

    fn display(action: &Action<'_>, view: &OrdinalReview, proof: Option<&[u8]>) -> Value {
        let mut current = journal_member::summary(&view.numbered, |n, name| {
            let member = view
                .numbered
                .members
                .iter()
                .find(|v| v.ordinal == n && v.name == name && v.change)?;
            Some(ticket(action, n, name, member.bytes, proof?))
        });
        current["stagedFiles"] = json!(action.original);
        current["cleared"] = json!(view.cleared);
        current["previousFiles"] = json!(view.previous_files);
        current["staged"] = json!(view.remaining.iter().map(|r|
            json!({"name":r.primary.name(),"bytes":r.bytes.to_string(),"readShared":r.shared_read})
        ).collect::<Vec<_>>());
        current
    }

    pub(super) fn run(action: Action<'_>) -> ExitCode {
        let selected = action.selected.as_ref().map(|m| JournalMember {
            ordinal: m.ordinal,
            name: m.name,
            bytes: m.size,
            change: true,
        });
        let mut preview = None;
        let mut attempted = false;
        let result = review_pending_ordinals(
            Path::new(action.profile),
            action.commit,
            action.stage,
            action.cleared,
            action.tail,
            selected.as_ref(),
            |view, evidence| {
                if view.numbered.id != action.id
                    || view.cleared != action.cleared
                    || view.remaining.len() + view.cleared != action.original
                {
                    return false;
                }
                if let Some(selection) = &action.selected {
                    attempted = selection.token
                        == ticket(
                            &action,
                            selection.ordinal,
                            selection.name,
                            selection.size,
                            evidence,
                        );
                    return attempted;
                }
                preview = Some(display(&action, view, Some(evidence)));
                false
            },
        );
        let (current, applied) = match (result, preview, selected.as_ref()) {
            (Err(_), _, _) if attempted => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
            (Err(_), _, _) => return failure("STAGED_ORDINAL_UNSAFE_OR_BUSY", 3),
            (Ok(None), Some(row), None) => (row, false),
            (Ok(None), _, _) => return failure("PROFILE_REVIEW_CHANGED", 4),
            (Ok(Some(view)), None, Some(request))
                if attempted
                    && view.numbered.members.iter().any(|m| {
                        m.ordinal == request.ordinal
                            && m.name == request.name
                            && m.bytes == request.bytes
                            && !m.change
                    }) =>
            {
                (display(&action, &view, None), true)
            }
            _ => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        };
        emit_json_and_exit(
            &json!({
                "ok":true,"scope":"staged-ordinal","applied":applied,"current":current,
                "intentAbsent":true,"committed":true,"commitMatched":true,"stageMatched":true,
                "tailMatched":action.tail.is_some(),"activeMatched":true,"originalsMatched":true,
                "independentRecordAttested":true,"membersAttested":applied,"readOnlyHistoryAttested":applied,
                "stagedChanged":false,"restoreAuthorized":false,"filesMoved":false,"filesRemoved":false
            }),
            0,
        )
    }
}

#[cfg(test)]
#[path = "profile_staged_ordinal_tests.rs"]
mod tests;
