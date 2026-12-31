//! One Agent file in the original, not-yet-committed restore. This scope
//! deliberately has no alias for a committed phase or an ordinal change.
use super::{
    ExitCode, failure, parse, previous,
    staged_evidence::{AGENT, length},
    staged_remainder::{count, digest},
    staged_tail::absolute,
};

pub(super) const INSPECT: &str = "--agent-uncommitted-inputs";
pub(super) const APPLY: &str = "--agent-protect-uncommitted-input";
pub(super) const FIRST_INSPECT: &str = "--agent-first-inputs";
pub(super) const FIRST_APPLY: &str = "--agent-protect-first-input";

fn first_mode(command: &str) -> bool {
    matches!(command, FIRST_INSPECT | FIRST_APPLY)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Counts {
    active: usize,
    staged: usize,
    rolling: usize,
    numbered: usize,
    replaced: usize,
    removed: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Selection {
    source: &'static str,
    name: &'static str,
    bytes: u64,
}

#[derive(Debug, PartialEq)]
struct Approval<'a> {
    id: &'a str,
    counts: Counts,
    selected: Selection,
    token: &'a str,
}

#[derive(Debug, PartialEq)]
struct Action<'a> {
    profile: &'a str,
    state: &'static str,
    approval: Option<Approval<'a>>,
}

fn field<'a>(args: &mut &'a [String], key: &str) -> Option<&'a str> {
    let [flag, value, rest @ ..] = *args else {
        return None;
    };
    if flag != key {
        return None;
    }
    *args = rest;
    Some(value)
}

fn option(args: &[String]) -> Option<Action<'_>> {
    let [command, key, state, tail @ ..] = args else {
        return None;
    };
    if key != "--input-state" {
        return None;
    }
    let state = match state.as_str() {
        "unchanged" => "unchanged",
        "replacing" => "replacing",
        _ => return None,
    };
    if matches!(command.as_str(), INSPECT | FIRST_INSPECT) {
        let (profile, token) = parse(tail)?;
        return (token.is_none() && absolute(profile)).then_some(Action {
            profile,
            state,
            approval: None,
        });
    }
    let [id, tail @ ..] = tail else {
        return None;
    };
    if !matches!(command.as_str(), APPLY | FIRST_APPLY) || !previous::valid(id) {
        return None;
    }
    let mut tail = tail;
    let counts = Counts {
        active: count(field(&mut tail, "--active-agent-files")?, 1, 4)?,
        staged: count(field(&mut tail, "--staged-files")?, 1, 3)?,
        rolling: if first_mode(command) {
            count(field(&mut tail, "--rolling-files")?, 0, 0)?
        } else {
            count(field(&mut tail, "--rolling-files")?, 1, 4)?
        },
        numbered: count(field(&mut tail, "--numbered-files")?, 1, 12)?,
        replaced: count(field(&mut tail, "--replaced-primaries")?, 0, 3)?,
        removed: count(field(&mut tail, "--removed-sidecars")?, 0, 9)?,
    };
    let Counts {
        active,
        staged,
        numbered,
        replaced,
        removed,
        ..
    } = counts;
    // The active count covers Agent only. All three other counters
    // (staged, numbered, prefix) include the guarded database families.
    if (state == "replacing") != (replaced > 0)
        || replaced > staged
        || removed > 3 * replaced
        || numbered > 4 * staged
        || active + removed + staged - 1 > numbered
        || numbered > active + removed + 4 * (staged - 1)
    {
        return None;
    }
    let [intent, tail @ ..] = tail else {
        return None;
    };
    if intent != "--verified-original-intent" {
        return None;
    }
    let tail = if first_mode(command) {
        let [attest, after @ ..] = tail else {
            return None;
        };
        if attest != "--verified-no-prior-agent-copy" {
            return None;
        }
        after
    } else {
        tail
    };
    let mut tail = tail;
    let source = match field(&mut tail, "--source")? {
        "active" => "active",
        "staged" => "staged",
        _ => return None,
    };
    let raw_name = field(&mut tail, "--agent-file")?;
    let name = AGENT.into_iter().find(|&n| n == raw_name)?;
    if name != AGENT[0] && (source != "active" || active == 1) {
        return None;
    }
    let bytes = length(name, field(&mut tail, "--bytes")?)?;
    let [inputs, roles, journal, history, tail @ ..] = tail else {
        return None;
    };
    if inputs != "--verified-uncommitted-inputs"
        || roles != "--verified-all-members"
        || journal != "--verified-original-journal"
        || history != "--verified-read-only-history"
    {
        return None;
    }
    let (profile, token) = parse(tail)?;
    let token = token?;
    digest(token)?;
    if !absolute(profile) {
        return None;
    }
    Some(Action {
        state,
        profile,
        approval: Some(Approval {
            id,
            counts,
            selected: Selection {
                source,
                name,
                bytes,
            },
            token,
        }),
    })
}

#[cfg(any(windows, test))]
fn ticket(
    action: &Action<'_>,
    id: &str,
    counts: Counts,
    row: Selection,
    evidence: &[u8],
) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    if counts.rolling == 0 {
        h.update(b"taomni.profile-privacy.first-input.v1\0");
    } else {
        h.update(b"taomni.profile-privacy.uncommitted-input.v1\0");
    }
    for text in [action.profile, action.state, id, row.source, row.name] {
        h.update((text.len() as u64).to_le_bytes());
        h.update(text.as_bytes());
    }
    for amount in [
        counts.active,
        counts.staged,
        counts.rolling,
        counts.numbered,
        counts.replaced,
        counts.removed,
    ] {
        h.update((amount as u64).to_le_bytes());
    }
    h.update(row.bytes.to_le_bytes());
    h.update(evidence);
    hex::encode(h.finalize())
}

pub(super) fn run(args: &[String]) -> ExitCode {
    match option(args) {
        None => failure("INVALID_INPUT", 2),
        #[cfg(not(windows))]
        Some(_) => failure("WINDOWS_REQUIRED", 5),
        #[cfg(windows)]
        Some(action) => windows::run(action, first_mode(&args[0])),
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::{emit_json_and_exit, profile_privacy::journal_member};
    use serde_json::{Value, json};
    use taomni_profile_locks::windows_private_files::pending_agent_restore::{
        InputMember, InputPhase, InputReview, InputSource, review_first_inputs,
        review_uncommitted_inputs,
    };

    fn counts(view: &InputReview) -> Counts {
        let changes = view.replacement.as_ref();
        Counts {
            active: view
                .inputs
                .iter()
                .filter(|row| row.source == InputSource::Active)
                .count(),
            staged: view.staged_files,
            rolling: view.rolling.len(),
            numbered: view.numbered.members.len() + view.numbered.guarded_files,
            replaced: changes.map_or(0, |p| p.replaced.len()),
            removed: changes.map_or(0, |p| p.removed.len()),
        }
    }

    fn display(action: &Action<'_>, view: &InputReview, evidence: Option<&[u8]>) -> Value {
        let n = counts(view);
        let mut current = journal_member::summary(&view.numbered, |_, _| None);
        current["activeAgentFiles"] = json!(n.active);
        current["stagedFiles"] = json!(n.staged);
        current["rollingFiles"] = json!(n.rolling);
        current["numberedFiles"] = json!(n.numbered);
        current["replacedPrimaries"] = json!(n.replaced);
        current["removedSidecars"] = json!(n.removed);
        if let Some(p) = &view.replacement {
            current["replacement"] = json!({
                "replaced":p.replaced,"waiting":p.waiting,"retained":p.retained,
                "removed":p.removed,"absent":p.absent,
            });
        }
        current["rolling"] = json!(
            view.rolling
                .iter()
                .map(|row| json!({
                    "name":row.name,"bytes":row.bytes.to_string(),"readShared":row.shared_read,
                }))
                .collect::<Vec<_>>()
        );
        current["remainingInputChanges"] =
            json!(view.inputs.iter().filter(|r| r.shared_read).count());
        current["inputs"] = json!(
            view.inputs
                .iter()
                .map(|row| {
                    let source = match row.source {
                        InputSource::Active => "active",
                        InputSource::Staged => "staged",
                    };
                    let selected = Selection {
                        source,
                        name: row.name,
                        bytes: row.bytes,
                    };
                    let review = evidence
                        .filter(|_| row.shared_read)
                        .map(|proof| ticket(action, &view.numbered.id, n, selected, proof));
                    json!({"source":source,"name":row.name,"bytes":row.bytes.to_string(),
                "readShared":row.shared_read,"review":review})
                })
                .collect::<Vec<_>>()
        );
        current
    }

    pub(super) fn run(action: Action<'_>, first: bool) -> ExitCode {
        let phase = match action.state {
            "unchanged" => InputPhase::Unchanged,
            "replacing" => InputPhase::Replacing,
            _ => return failure("INVALID_INPUT", 2),
        };
        let choice = match action.approval.as_ref().map(|a| a.selected) {
            None => None,
            Some(row) => Some(InputMember {
                source: match row.source {
                    "active" => InputSource::Active,
                    "staged" => InputSource::Staged,
                    _ => return failure("INVALID_INPUT", 2),
                },
                name: row.name,
                bytes: row.bytes,
                shared_read: true,
            }),
        };
        let mut attempted = false;
        let mut preview = None;
        let confirm = |view: &InputReview, proof: &[u8]| {
            let Some(a) = &action.approval else {
                preview = Some(display(&action, view, Some(proof)));
                return false;
            };
            attempted = view.phase == phase
                && view.numbered.id == a.id
                && counts(view) == a.counts
                && a.token == ticket(&action, a.id, a.counts, a.selected, proof);
            attempted
        };
        let profile = std::path::Path::new(action.profile);
        let operation = if first {
            review_first_inputs(profile, phase, choice.as_ref(), confirm)
        } else {
            review_uncommitted_inputs(profile, phase, choice.as_ref(), confirm)
        };
        let (current, applied) = match (operation, preview, choice) {
            (Err(_), _, _) if attempted => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
            (Err(_), _, _) => return failure("UNCOMMITTED_INPUTS_UNSAFE_OR_BUSY", 3),
            (Ok(None), Some(value), None) => (value, false),
            (Ok(None), _, _) => return failure("PROFILE_REVIEW_CHANGED", 4),
            (Ok(Some(view)), None, Some(row))
                if attempted
                    && view.phase == phase
                    && view.inputs.contains(&InputMember {
                        shared_read: false,
                        ..row
                    }) =>
            {
                (display(&action, &view, None), true)
            }
            _ => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        };
        let mut result = json!({
            "ok":true,"scope":"uncommitted-input","state":action.state,"applied":applied,
            "current":current,"committed":false,"intentMatched":true,"originalsMatched":true,
            "activeMatched":true,"stagedMatched":true,"inputsAttested":applied,
            "membersAttested":applied,"readOnlyHistoryAttested":applied,
            "rotationChanged":false,"journalChanged":false,"intentChanged":false,
            "numberedChanged":false,"rollingChanged":false,"contentsChanged":false,
            "restoreAuthorized":false,"filesMoved":false,"filesRemoved":false,
        });
        if first {
            result["scope"] = json!("first-restore-input");
            result["originalRollingAgentSlotsEmpty"] = json!(true);
            result["noPriorAgentCopyAttested"] = json!(applied);
        }
        emit_json_and_exit(&result, 0)
    }
}

#[cfg(test)]
#[path = "profile_uncommitted_input_tests.rs"]
mod tests;
