//! Inspect both generations from one direct restore. A preview for the
//! same file name in the other generation never authorizes this change.
use super::{
    ExitCode, failure, parse,
    staged_evidence::{AGENT, Records, length, records},
    staged_remainder::digest,
    staged_tail::absolute,
};

const INSPECT: &str = "--staged-copies";
const APPLY: &str = "--protect-staged-copy";
const FINISHED: &str = "--closed-copies";
const PROTECT_FINISHED: &str = "--protect-closed-copy";

#[derive(Debug, PartialEq)]
struct Selection<'a> {
    family: &'static str,
    name: &'static str,
    size: u64,
    token: &'a str,
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
struct Action<'a> {
    profile: &'a str,
    records: Records<'a>,
    cleanup: Option<[u8; 32]>,
    selected: Option<Selection<'a>>,
}

fn completed(args: &[String]) -> Option<(Records<'_>, [u8; 32])> {
    let [
        mode,
        id,
        count,
        original,
        a,
        commit,
        b,
        stage,
        c,
        end,
        proof,
        suffix @ ..,
    ] = args
    else {
        return None;
    };
    if !matches!(mode.as_str(), FINISHED | PROTECT_FINISHED)
        || !super::previous::valid(id)
        || count != "--staged-files"
        || a != "--commit-sha256"
        || b != "--stage-sha256"
        || c != "--cleanup-sha256"
        || proof != "--verified-independent-record"
        || commit == stage
        || commit == end
        || stage == end
    {
        return None;
    }
    let original = super::staged_remainder::count(original, 1, 3)?;
    let write = mode == PROTECT_FINISHED;
    let args = if write {
        let [verify, rest @ ..] = suffix else {
            return None;
        };
        if verify != "--verified-cleanup-complete" {
            return None;
        }
        rest
    } else {
        suffix
    };
    Some((
        Records {
            id,
            original,
            cleared: original,
            commit: digest(commit)?,
            stage: digest(stage)?,
            tail: None,
            write,
            args,
        },
        digest(end)?,
    ))
}

#[path = "profile_original_copies.rs"]
mod original;
#[path = "profile_published_copies.rs"]
mod published;
#[path = "profile_rotating_copies.rs"]
mod rotating;

fn selection(args: &[String], write: bool) -> Option<(&str, Option<Selection<'_>>)> {
    selection_with(args, write, "--verified-both-families")
}

fn selection_with<'a>(
    args: &'a [String],
    write: bool,
    required: &str,
) -> Option<(&'a str, Option<Selection<'a>>)> {
    let (profile, selected) = if write {
        let [
            a,
            family,
            b,
            name,
            c,
            bytes,
            copies,
            all,
            journal,
            history,
            rest @ ..,
        ] = args
        else {
            return None;
        };
        if a != "--family"
            || b != "--agent-file"
            || c != "--bytes"
            || copies != required
            || all != "--verified-all-members"
            || journal != "--verified-original-journal"
            || history != "--verified-read-only-history"
        {
            return None;
        }
        let family = match family.as_str() {
            "previous" => "previous",
            "rolling" => "rolling",
            _ => return None,
        };
        let name = AGENT.into_iter().find(|v| *v == name)?;
        let size = length(name, bytes)?;
        let (profile, proof) = parse(rest)?;
        let token = proof?;
        digest(token)?;
        (
            profile,
            Some(Selection {
                family,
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
    absolute(profile).then_some((profile, selected))
}

fn option(args: &[String]) -> Option<Action<'_>> {
    let (records, cleanup) = if matches!(args.first()?.as_str(), FINISHED | PROTECT_FINISHED) {
        let (info, completed) = completed(args)?;
        (info, Some(completed))
    } else {
        (records(args, INSPECT, APPLY)?, None)
    };
    let (profile, selected) = selection(records.args, records.write)?;
    Some(Action {
        profile,
        records,
        cleanup,
        selected,
    })
}

#[cfg(any(windows, test))]
fn ticket(action: &Action<'_>, family: &str, name: &str, size: u64, proof: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    let records = &action.records;
    if let Some(cleanup) = action.cleanup {
        h.update(b"taomni.profile-privacy.closed-copy.v1\0");
        h.update(cleanup);
    } else {
        h.update(b"taomni.profile-privacy.staged-copy.v1\0");
    }
    h.update([records.original as u8, records.cleared as u8]);
    h.update(records.commit);
    h.update(records.stage);
    if let Some(tail) = records.tail {
        h.update(tail);
    }
    for text in [action.profile, records.id, family, name] {
        h.update((text.len() as u64).to_le_bytes());
        h.update(text.as_bytes());
    }
    h.update(size.to_le_bytes());
    h.update(proof);
    hex::encode(h.finalize())
}

pub(super) fn run(args: &[String]) -> ExitCode {
    if args
        .first()
        .is_some_and(|v| matches!(v.as_str(), original::INSPECT | original::APPLY))
    {
        return original::run(args);
    }
    if args
        .first()
        .is_some_and(|v| matches!(v.as_str(), rotating::INSPECT | rotating::APPLY))
    {
        return rotating::run(args);
    }
    if args
        .first()
        .is_some_and(|v| matches!(v.as_str(), published::INSPECT | published::APPLY))
    {
        return published::run(args);
    }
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
    use taomni_profile_locks::windows_private_files::pending_agent_restore::{
        CopiesReview, CopyFamily, CopyMember, review_closed_copies, review_pending_copies,
    };

    pub(super) fn copy_rows(
        view: &CopiesReview,
        proof: Option<&[u8]>,
        make_ticket: impl Fn(&str, &str, u64, &[u8]) -> String,
    ) -> Value {
        json!(view.copies.iter().map(|r|{
            let family=r.family.label();
            let mut row=json!({"family":family,"name":r.name,"bytes":r.bytes.to_string(),"readShared":r.shared_read});
            if r.shared_read && let Some(proof)=proof {
                row["review"]=json!(make_ticket(family,r.name,r.bytes,proof));
            }
            row
        }).collect::<Vec<_>>())
    }

    fn display(action: &Action<'_>, view: &CopiesReview, proof: Option<&[u8]>) -> Value {
        let mut current = journal_member::summary(&view.numbered, |_, _| None);
        current["remainingCopyChanges"] =
            json!(view.copies.iter().filter(|row| row.shared_read).count());
        current["stagedFiles"] = json!(action.records.original);
        current["cleared"] = json!(view.cleared);
        current["staged"] =
            json!(view.remaining.iter().map(|r|json!({
            "name":r.primary.name(),"bytes":r.bytes.to_string(),"readShared":r.shared_read,
        })).collect::<Vec<_>>());
        current["copies"] = copy_rows(view, proof, |family, name, size, evidence| {
            ticket(action, family, name, size, evidence)
        });
        current
    }

    pub(super) fn member(row: &Selection<'_>) -> Result<CopyMember, ExitCode> {
        Ok(CopyMember {
            family: match row.family {
                "previous" => CopyFamily::Previous,
                "rolling" => CopyFamily::Rolling,
                _ => return Err(failure("INVALID_INPUT", 2)),
            },
            name: row.name,
            bytes: row.size,
            shared_read: true,
        })
    }
    pub(super) fn run(action: Action<'_>) -> ExitCode {
        let input = &action.records;
        let choice = match action.selected.as_ref().map(member).transpose() {
            Ok(choice) => choice,
            Err(code) => return code,
        };
        let mut preview = None;
        let mut attempted = false;
        let confirm = |view: &CopiesReview, evidence: &[u8]| {
            if view.numbered.id != input.id
                || view.cleared != input.cleared
                || view.remaining.len() + view.cleared != input.original
            {
                return false;
            }
            if let Some(row) = &action.selected {
                attempted = row.token == ticket(&action, row.family, row.name, row.size, evidence);
                return attempted;
            }
            preview = Some(display(&action, view, Some(evidence)));
            false
        };
        let profile = Path::new(action.profile);
        let result = if let Some(cleanup) = action.cleanup {
            review_closed_copies(
                profile,
                input.commit,
                input.stage,
                cleanup,
                choice.as_ref(),
                confirm,
            )
        } else {
            review_pending_copies(
                profile,
                input.commit,
                input.stage,
                input.cleared,
                input.tail,
                choice.as_ref(),
                confirm,
            )
        };
        let (current, applied) = match (result, preview, choice) {
            (Err(_), _, _) if attempted => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
            (Err(_), _, _) if action.cleanup.is_some() => {
                return failure("CLOSED_COPIES_UNSAFE_OR_BUSY", 3);
            }
            (Err(_), _, _) => return failure("STAGED_COPIES_UNSAFE_OR_BUSY", 3),
            (Ok(None), Some(row), None) => (row, false),
            (Ok(None), _, _) => return failure("PROFILE_REVIEW_CHANGED", 4),
            (Ok(Some(view)), None, Some(row))
                if attempted
                    && view.copies.contains(&CopyMember {
                        shared_read: false,
                        ..row
                    }) =>
            {
                (display(&action, &view, None), true)
            }
            _ => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        };
        let mut response = json!({
            "ok":true,"scope":"staged-copy","applied":applied,"current":current,
            "intentAbsent":true,"committed":true,"commitMatched":true,"stageMatched":true,
            "tailMatched":input.tail.is_some(),"activeMatched":true,"originalsMatched":true,
            "independentRecordAttested":true,"membersAttested":applied,"readOnlyHistoryAttested":applied,
            "familiesAttested":applied,"stagedChanged":false,"numberedChanged":false,
            "restoreAuthorized":false,"filesMoved":false,"filesRemoved":false
        });
        if action.cleanup.is_some() {
            response["scope"] = json!("closed-copy");
            response["cleanupMatched"] = json!(true);
            response["stagingAbsent"] = json!(true);
            response["cleanupAttested"] = json!(applied);
        }
        emit_json_and_exit(&response, 0)
    }
}

#[cfg(test)]
#[path = "profile_staged_copies_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "profile_closed_copies_tests.rs"]
mod completed_tests;
