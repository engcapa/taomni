//! A complete old rolling family needs an independent approval. No
//! inferred phase, ordinal, previous folder or moved member can enter.
use super::{ExitCode, Selection, failure, selection_with};
use crate::profile_privacy::previous;

pub(super) const INSPECT: &str = "--agent-original-copies";
pub(super) const APPLY: &str = "--agent-protect-original-copy";
const VERIFY: &str = "--verified-unrotated-family";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Unchanged,
    Replacing,
    Committed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Counts {
    rolling: u8,
    numbered: u8,
    replaced: u8,
    removed: u8,
}

#[derive(Debug, PartialEq)]
struct Approval<'a> {
    id: &'a str,
    counts: Counts,
    selected: Selection<'a>,
}

#[derive(Debug, PartialEq)]
struct Action<'a> {
    profile: &'a str,
    phase: Phase,
    approval: Option<Approval<'a>>,
}

fn bounded(raw: &str, min: u8, max: u8) -> Option<u8> {
    let value = raw.parse::<u8>().ok()?;
    ((min..=max).contains(&value) && value.to_string() == raw).then_some(value)
}

fn option(args: &[String]) -> Option<Action<'_>> {
    let [command, key, state, rest @ ..] = args else {
        return None;
    };
    if key != "--original-state" {
        return None;
    }
    let phase = match state.as_str() {
        "unchanged" => Phase::Unchanged,
        "replacing" => Phase::Replacing,
        "committed" => Phase::Committed,
        _ => return None,
    };
    if command == INSPECT {
        let (profile, _) = selection_with(rest, false, VERIFY)?;
        return Some(Action {
            phase,
            profile,
            approval: None,
        });
    }
    let [
        id,
        a,
        old,
        b,
        saved,
        c,
        changed,
        d,
        deleted,
        intent,
        rest @ ..,
    ] = rest
    else {
        return None;
    };
    if command != APPLY
        || !previous::valid(id)
        || a != "--rolling-files"
        || b != "--numbered-files"
        || c != "--replaced-primaries"
        || d != "--removed-sidecars"
        || intent != "--verified-original-intent"
    {
        return None;
    }
    let counts = Counts {
        rolling: bounded(old, 1, 4)?,
        numbered: bounded(saved, 1, 12)?,
        replaced: bounded(changed, 0, 3)?,
        removed: bounded(deleted, 0, 9)?,
    };
    let (profile, choice) = selection_with(rest, true, VERIFY)?;
    let selected = choice?;
    if (phase == Phase::Replacing) != (counts.replaced != 0)
        || counts.removed > 3 * counts.replaced
        || counts.replaced + counts.removed > counts.numbered
        || selected.family != "rolling"
        || (selected.name != super::AGENT[0] && counts.rolling == 1)
    {
        return None;
    }
    Some(Action {
        phase,
        profile,
        approval: Some(Approval {
            id,
            counts,
            selected,
        }),
    })
}

#[cfg(any(windows, test))]
fn ticket(
    profile: &str,
    phase: Phase,
    id: &str,
    counts: Counts,
    name: &str,
    bytes: u64,
    evidence: &[u8],
) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"taomni.profile-privacy.original-rolling-copy.v1\0");
    h.update([match phase {
        Phase::Unchanged => 1,
        Phase::Replacing => 2,
        Phase::Committed => 3,
    }]);
    h.update([
        counts.rolling,
        counts.numbered,
        counts.replaced,
        counts.removed,
    ]);
    for text in [profile, id, "rolling", name] {
        h.update((text.len() as u64).to_le_bytes());
        h.update(text.as_bytes());
    }
    h.update(bytes.to_le_bytes());
    h.update(evidence);
    hex::encode(h.finalize())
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
    use super::super::windows::{copy_rows, member};
    use super::*;
    use crate::{emit_json_and_exit, profile_privacy::journal_member};
    use serde_json::{Value, json};
    use taomni_profile_locks::windows_private_files::pending_agent_restore::{
        BeforeRotation, CopiesReview, CopyMember, OriginalPosition, review_original_copies,
    };

    fn counts(view: &CopiesReview, position: &OriginalPosition) -> Counts {
        let changes = position.replacement.as_ref();
        Counts {
            rolling: view.copies.len() as u8,
            numbered: (view.numbered.members.len() + view.numbered.guarded_files) as u8,
            replaced: changes.map_or(0, |p| p.replaced.len()) as u8,
            removed: changes.map_or(0, |p| p.removed.len()) as u8,
        }
    }

    fn display(
        action: &Action<'_>,
        view: &CopiesReview,
        position: &OriginalPosition,
        proof: Option<&[u8]>,
    ) -> Value {
        let n = counts(view, position);
        let mut current = journal_member::summary(&view.numbered, |_, _| None);
        current["rollingFiles"] = json!(n.rolling);
        current["numberedFiles"] = json!(n.numbered);
        current["stagedFiles"] = json!(position.staged_files);
        current["emptyPreviousDirectory"] = json!(position.previous_directory);
        current["replacedPrimaries"] = json!(n.replaced);
        current["removedSidecars"] = json!(n.removed);
        if let Some(p) = &position.replacement {
            current["replacement"] = json!({
                "replaced":p.replaced,"waiting":p.waiting,"retained":p.retained,
                "removed":p.removed,"absent":p.absent
            });
        }
        current["remainingCopyChanges"] =
            json!(view.copies.iter().filter(|row| row.shared_read).count());
        current["copies"] = copy_rows(view, proof, |_, name, bytes, evidence| {
            ticket(
                action.profile,
                action.phase,
                &view.numbered.id,
                n,
                name,
                bytes,
                evidence,
            )
        });
        current
    }

    pub(super) fn run(action: Action<'_>) -> ExitCode {
        let (phase, state) = match action.phase {
            Phase::Unchanged => (BeforeRotation::Unchanged, "unchanged"),
            Phase::Replacing => (BeforeRotation::Replacing, "replacing"),
            Phase::Committed => (BeforeRotation::Committed, "committed"),
        };
        let choice = match action
            .approval
            .as_ref()
            .map(|a| member(&a.selected))
            .transpose()
        {
            Ok(choice) => choice,
            Err(code) => return code,
        };
        let mut preview = None;
        let mut attempted = false;
        let reviewed = review_original_copies(
            std::path::Path::new(action.profile),
            phase,
            choice.as_ref(),
            |view, position, proof| {
                let Some(a) = &action.approval else {
                    preview = Some(display(&action, view, position, Some(proof)));
                    return false;
                };
                let s = &a.selected;
                attempted = position.phase == phase
                    && view.numbered.id == a.id
                    && a.counts == counts(view, position)
                    && s.token
                        == ticket(
                            action.profile,
                            action.phase,
                            a.id,
                            a.counts,
                            s.name,
                            s.size,
                            proof,
                        );
                attempted
            },
        );
        let (current, applied) = match (reviewed, preview, choice) {
            (Err(_), _, _) if attempted => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
            (Err(_), _, _) => return failure("ORIGINAL_COPIES_UNSAFE_OR_BUSY", 3),
            (Ok(None), Some(value), None) => (value, false),
            (Ok(None), _, _) => return failure("PROFILE_REVIEW_CHANGED", 4),
            (Ok(Some((view, position))), None, Some(row))
                if attempted
                    && position.phase == phase
                    && view.copies.contains(&CopyMember {
                        shared_read: false,
                        ..row
                    }) =>
            {
                (display(&action, &view, &position, None), true)
            }
            _ => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        };
        emit_json_and_exit(
            &json!({
                "ok":true, "scope":"original-rolling-copy","state":state,"applied":applied,"current":current,
                "committed":action.phase == Phase::Committed,"intentMatched":true,"originalsMatched":true,
                "activeMatched":true,"familyAttested":applied,"membersAttested":applied,
                "readOnlyHistoryAttested":applied,"rotationChanged":false,"journalChanged":false,
                "stagedChanged":false,"numberedChanged":false,"restoreAuthorized":false,
                "filesMoved":false,"filesRemoved":false
            }),
            0,
        )
    }
}

#[cfg(test)]
#[path = "profile_original_copy_tests.rs"]
mod tests;
