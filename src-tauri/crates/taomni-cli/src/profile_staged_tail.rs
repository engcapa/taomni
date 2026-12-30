//! One owner-selected file in a proved direct-cleanup prefix. Never
//! discover a profile, retrieve an original record, resume or delete.
use super::{
    ExitCode, failure, parse, previous,
    staged_remainder::{count, digest},
};
const INSPECT: &str = "--staged-tail";
const APPLY: &str = "--protect-staged-tail";

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
enum Role {
    Agent,
    Sessions,
}

impl Role {
    #[cfg(any(windows, test))]
    fn name(self) -> &'static str {
        match self {
            Self::Agent => "orchestration.db",
            Self::Sessions => "taomni.db",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Selection<'a> {
    bytes: u64,
    numbered: usize,
    previous: usize,
    review: &'a str,
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
struct Action<'a> {
    profile: &'a str,
    id: &'a str,
    staged: usize,
    cleared: usize,
    role: Role,
    commit: [u8; 32],
    stage: [u8; 32],
    tail: [u8; 32],
    selected: Option<Selection<'a>>,
}

pub(super) fn absolute(value: &str) -> bool {
    if value.starts_with("//?/") || (value.starts_with(r"\\?\") && value.contains('/')) {
        return false;
    }
    let path = value.replace('\\', "/");
    let text = path.strip_prefix("//?/").unwrap_or(&path);
    let Some((drive, parts)) = text.split_once(":/") else {
        return false;
    };
    drive.len() == 1
        && drive.as_bytes()[0].is_ascii_alphabetic()
        && parts.split('/').all(|v| {
            !v.is_empty()
                && !v.ends_with(['.', ' '])
                && !v
                    .chars()
                    .any(|c| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        })
}

fn option(args: &[String]) -> Option<Action<'_>> {
    let [mode, name, id, start, total, step, position, rest @ ..] = args else {
        return None;
    };
    if mode != INSPECT && mode != APPLY
        || !previous::valid(id)
        || start != "--staged-files"
        || step != "--cleared"
    {
        return None;
    }
    let staged = count(total, 2, 3)?;
    let cleared = count(position, 1, staged - 1)?;
    let role = match name.as_str() {
        "orchestration.db" => Role::Agent,
        "taomni.db" if staged == 3 && cleared == 1 => Role::Sessions,
        _ => return None,
    };
    let (selection, rest) = if mode == APPLY {
        let [
            b,
            bytes,
            n,
            numbered,
            p,
            previous,
            original,
            history,
            extra @ ..,
        ] = rest
        else {
            return None;
        };
        if b != "--bytes"
            || n != "--numbered-files"
            || p != "--previous-files"
            || original != "--verified-original-journal"
            || history != "--verified-read-only-history"
        {
            return None;
        }
        (
            Some((
                count(bytes, 1, 64 * 1024 * 1024 - (staged - 1))? as u64,
                count(numbered, staged, staged * 4)?,
                count(previous, 0, 4)?,
            )),
            extra,
        )
    } else {
        (None, rest)
    };
    let [first, a, second, b, third, c, confirmed, profile @ ..] = rest else {
        return None;
    };
    if first != "--commit-sha256"
        || second != "--stage-sha256"
        || third != "--tail-sha256"
        || confirmed != "--verified-independent-record"
        || a == b
        || a == c
        || b == c
    {
        return None;
    }
    let (profile, approval) = parse(profile)?;
    if !absolute(profile) {
        return None;
    }
    let selected = match (selection, approval) {
        (None, None) => None,
        (Some((bytes, numbered, previous)), Some(review))
            if review != a && review != b && review != c =>
        {
            digest(review)?;
            Some(Selection {
                bytes,
                numbered,
                previous,
                review,
            })
        }
        _ => return None,
    };
    Some(Action {
        profile,
        id,
        staged,
        cleared,
        role,
        commit: digest(a)?,
        stage: digest(b)?,
        tail: digest(c)?,
        selected,
    })
}

#[cfg(any(windows, test))]
fn proposal(
    action: &Action<'_>,
    bytes: u64,
    numbered: usize,
    previous: usize,
    evidence: &[u8],
) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"taomni.profile-privacy.pending-verified-tail.v1\0");
    hash.update(action.commit);
    hash.update(action.stage);
    hash.update(action.tail);
    hash.update(bytes.to_le_bytes());
    for n in [action.staged, action.cleared, numbered, previous] {
        hash.update((n as u64).to_le_bytes());
    }
    for field in [
        action.profile.as_bytes(),
        action.id.as_bytes(),
        action.role.name().as_bytes(),
        evidence,
    ] {
        hash.update((field.len() as u64).to_le_bytes());
        hash.update(field);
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
    use taomni_profile_locks::windows_private_files::pending_agent_restore::{
        Review, TailPrimary, TailReview, review_tail,
    };

    fn display(view: &TailReview) -> Value {
        let row = &view.row;
        let removed = match (row.staged_files, view.cleared) {
            (2, 1) => vec!["taomni.db"],
            (3, 1) => vec!["notes.db"],
            (3, 2) => vec!["notes.db", "taomni.db"],
            _ => return Value::Null,
        };
        json!({"id":row.id,"name":view.member.name(),"bytes":row.bytes,
            "stagedFiles":row.staged_files,"cleared":view.cleared,"removedPrimaries":removed,
            "remainingFiles":row.staged_files-view.cleared,"numberedFiles":row.numbered_files,
            "previousFiles":row.previous_files,"change":row.change})
    }

    pub(super) fn run(action: Action<'_>) -> ExitCode {
        let member = match action.role {
            Role::Agent => TailPrimary::Agent,
            Role::Sessions => TailPrimary::Sessions,
        };
        let chosen = action.selected.as_ref().map(|selected| TailReview {
            member,
            cleared: action.cleared,
            row: Review {
                id: action.id.to_owned(),
                bytes: selected.bytes,
                staged_files: action.staged,
                numbered_files: selected.numbered,
                previous_files: selected.previous,
                change: true,
            },
        });
        let mut preview = None;
        let mut attempted = false;
        let result = review_tail(
            Path::new(action.profile),
            action.commit,
            action.stage,
            action.tail,
            action.cleared,
            member,
            chosen.as_ref(),
            |view, proof| {
                let r = &view.row;
                if r.id != action.id
                    || view.member != member
                    || view.cleared != action.cleared
                    || r.staged_files != action.staged
                {
                    return false;
                }
                let token =
                    || proposal(&action, r.bytes, r.numbered_files, r.previous_files, proof);
                if let Some(approval) = &action.selected {
                    attempted = chosen.as_ref() == Some(view) && token() == approval.review;
                    return attempted;
                }
                let mut row = display(view);
                if r.change {
                    row["review"] = json!(token());
                }
                preview = Some(row);
                false
            },
        );
        let (current, applied) = match (result, chosen, preview) {
            (Err(_), _, _) if attempted => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
            (Err(_), _, _) => return failure("STAGED_TAIL_UNSAFE_OR_BUSY", 3),
            (Ok(None), None, Some(row)) => (row, false),
            (Ok(None), _, _) => return failure("PROFILE_REVIEW_CHANGED", 4),
            (Ok(Some(view)), Some(_), None) if attempted && !view.row.change => {
                (display(&view), true)
            }
            _ => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        };
        emit_json_and_exit(
            &json!({"ok":true,"scope":"staged-tail","applied":applied,"current":current,
            "committed":true,"intentAbsent":true,"stagingComplete":false,"commitMatched":true,
            "stageMatched":true,"tailMatched":true,"activeMatched":true,"originalsMatched":true,
            "independentRecordAttested":true,"readOnlyHistoryAttested":applied,
            "restoreAuthorized":false,"filesMoved":false,"filesRemoved":false}),
            0,
        )
    }
}

#[cfg(test)]
#[path = "profile_staged_tail_tests.rs"]
mod tests;
