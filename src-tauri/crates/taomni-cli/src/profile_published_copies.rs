//! Both original control files still exist. This decision cannot be reused
//! after the instruction or staging disappears, or on a numbered rollback.
use super::{ExitCode, Selection, failure, selection};
use crate::profile_privacy::previous;

pub(super) const INSPECT: &str = "--agent-published-copies";
pub(super) const APPLY: &str = "--agent-protect-published-copy";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Counts {
    moved: u8,
    published: u8,
    companions: u8,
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
    approval: Option<Approval<'a>>,
}

fn count(raw: &str, min: u8, max: u8) -> Option<u8> {
    let value = raw.parse::<u8>().ok()?;
    ((min..=max).contains(&value) && value.to_string() == raw).then_some(value)
}

fn option(args: &[String]) -> Option<Action<'_>> {
    match args {
        [mode, rest @ ..] if mode == INSPECT => {
            let (profile, _) = selection(rest, false)?;
            Some(Action {
                profile,
                approval: None,
            })
        }
        [mode, id, m, old, p, new, c, other, intent, rest @ ..]
            if mode == APPLY
                && previous::valid(id)
                && m == "--moved-files"
                && p == "--published-files"
                && c == "--published-companions"
                && intent == "--verified-original-intent" =>
        {
            let counts = Counts {
                moved: count(old, 0, 4)?,
                published: count(new, 1, 4)?,
                companions: count(other, 0, 8)?,
            };
            let (profile, choice) = selection(rest, true)?;
            let selected = choice?;
            if selected.family == "previous" && counts.moved == 0 {
                return None;
            }
            Some(Action {
                profile,
                approval: Some(Approval {
                    id,
                    counts,
                    selected,
                }),
            })
        }
        _ => None,
    }
}

#[cfg(any(windows, test))]
fn ticket(
    profile: &str,
    id: &str,
    counts: Counts,
    family: &str,
    name: &str,
    bytes: u64,
    evidence: &[u8],
) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(b"taomni.profile-privacy.published-copy.v1\0");
    h.update([counts.moved, counts.published, counts.companions]);
    for text in [profile, id, family, name] {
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
        CopiesReview, CopyFamily, CopyMember, review_published_copies,
    };

    fn counts(view: &CopiesReview, companions: usize) -> Counts {
        let moved = view
            .copies
            .iter()
            .filter(|r| r.family == CopyFamily::Previous)
            .count();
        // The lock layer enforces at most four files per Agent family and
        // at most eight compatibility companions.
        Counts {
            moved: moved as u8,
            published: (view.copies.len() - moved) as u8,
            companions: companions as u8,
        }
    }
    fn display(
        profile: &str,
        view: &CopiesReview,
        companions: usize,
        proof: Option<&[u8]>,
    ) -> Value {
        let n = counts(view, companions);
        let mut current = journal_member::summary(&view.numbered, |_, _| None);
        current["movedFiles"] = json!(n.moved);
        current["publishedFiles"] = json!(n.published);
        current["publishedCompanions"] = json!(n.companions);
        current["remainingCopyChanges"] =
            json!(view.copies.iter().filter(|row| row.shared_read).count());
        current["copies"] = copy_rows(view, proof, |family, name, bytes, evidence| {
            ticket(profile, &view.numbered.id, n, family, name, bytes, evidence)
        });
        current
    }

    pub(super) fn run(action: Action<'_>) -> ExitCode {
        let profile = action.profile;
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
        let reviewed = review_published_copies(
            std::path::Path::new(profile),
            choice.as_ref(),
            |view, companions, proof| {
                let Some(a) = &action.approval else {
                    preview = Some(display(profile, view, companions, Some(proof)));
                    return false;
                };
                let s = &a.selected;
                attempted = view.numbered.id == a.id
                    && a.counts == counts(view, companions)
                    && s.token == ticket(profile, a.id, a.counts, s.family, s.name, s.size, proof);
                attempted
            },
        );
        let (current, applied) = match (reviewed, preview, choice) {
            (Err(_), _, _) if attempted => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
            (Err(_), _, _) => return failure("PUBLISHED_COPIES_UNSAFE_OR_BUSY", 3),
            (Ok(None), Some(value), None) => (value, false),
            (Ok(None), _, _) => return failure("PROFILE_REVIEW_CHANGED", 4),
            (Ok(Some((view, others))), None, Some(row))
                if attempted
                    && view.copies.contains(&CopyMember {
                        shared_read: false,
                        ..row
                    }) =>
            {
                (display(profile, &view, others, None), true)
            }
            _ => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        };
        emit_json_and_exit(
            &json!({
                "ok":true,"scope":"published-copy","applied":applied,"current":current,
                "committed":true,"intentMatched":true,"originalsMatched":true,"activeMatched":true,
                "familiesAttested":applied,"membersAttested":applied,"readOnlyHistoryAttested":applied,
                "stagedChanged":false,"numberedChanged":false,"restoreAuthorized":false,
                "filesMoved":false,"filesRemoved":false
            }),
            0,
        )
    }
}

#[cfg(test)]
#[path = "profile_published_copy_tests.rs"]
mod tests;
