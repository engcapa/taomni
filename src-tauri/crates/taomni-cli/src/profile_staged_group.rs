//! One exact DACL decision, including every remaining staged primary.
//! No profile discovery, operation resumption or archive access.
use super::{
    ExitCode, failure, parse, previous,
    staged_remainder::{count, digest},
    staged_tail::absolute,
};

const INSPECT: &str = "--staged-group";
const APPLY: &str = "--protect-staged-group";
const BOTH: [&str; 2] = ["orchestration.db", "taomni.db"];
const ALL: [&str; 3] = ["notes.db", "orchestration.db", "taomni.db"];
const LIMIT: usize = 64 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
struct Row {
    name: &'static str,
    bytes: u64,
    shared: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct Approval<'a> {
    rows: Vec<Row>,
    numbered: usize,
    previous: usize,
    token: &'a str,
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
struct Action<'a> {
    profile: &'a str,
    id: &'a str,
    target: &'static str,
    original: usize,
    cleared: usize,
    commit: [u8; 32],
    stage: [u8; 32],
    tail: Option<[u8; 32]>,
    approval: Option<Approval<'a>>,
}

fn rows(names: &[&'static str], sizes: &str, shared: &str, target: &str) -> Option<Vec<Row>> {
    if sizes.len() > 32 || shared.len() > 64 || shared.is_empty() {
        return None;
    }
    let mut fields = sizes.split(',');
    let mut members = shared.split(',').peekable();
    let mut remaining = LIMIT;
    let mut result = Vec::new();
    for &name in names {
        let size = count(fields.next()?, 1, remaining)?;
        remaining = remaining.checked_sub(size)?;
        let exposed = members.next_if_eq(&name).is_some();
        if name == target && !exposed {
            return None;
        }
        result.push(Row {
            name,
            bytes: size as u64,
            shared: exposed,
        });
    }
    (fields.next().is_none() && members.next().is_none()).then_some(result)
}

fn option(args: &[String]) -> Option<Action<'_>> {
    let [mode, chosen, id, first, total, second, removed, rest @ ..] = args else {
        return None;
    };
    if !matches!(mode.as_str(), INSPECT | APPLY)
        || !previous::valid(id)
        || first != "--staged-files"
        || second != "--cleared"
    {
        return None;
    }
    let original = count(total, 2, 3)?;
    let cleared = count(removed, 0, original - 2)?;
    let names: &[&'static str] = if original - cleared == 3 { &ALL } else { &BOTH };
    let target = names
        .iter()
        .copied()
        .find(|name| *name == chosen.as_str())?;
    let (selection, rest) = if mode == APPLY {
        let [
            a,
            sizes,
            b,
            list,
            c,
            n,
            d,
            p,
            all,
            source,
            access,
            more @ ..,
        ] = rest
        else {
            return None;
        };
        if a != "--sizes"
            || b != "--read-shared"
            || c != "--numbered-files"
            || d != "--previous-files"
            || all != "--verified-all-members"
            || source != "--verified-original-journal"
            || access != "--verified-read-only-history"
        {
            return None;
        }
        (
            Some((
                rows(names, sizes, list, target)?,
                count(n, original, 4 * original)?,
                count(p, 0, 4)?,
            )),
            more,
        )
    } else {
        (None, rest)
    };
    let [a, left, b, right, after @ ..] = rest else {
        return None;
    };
    if a != "--commit-sha256" || b != "--stage-sha256" || left == right {
        return None;
    }
    let commit = digest(left)?;
    let stage = digest(right)?;
    let (tail, after) = if cleared == 1 {
        let [flag, value, more @ ..] = after else {
            return None;
        };
        if flag != "--tail-sha256" || value == left || value == right {
            return None;
        }
        (Some(digest(value)?), more)
    } else {
        (None, after)
    };
    let [attested, profile @ ..] = after else {
        return None;
    };
    if attested != "--verified-independent-record" {
        return None;
    }
    let (profile, proof) = parse(profile)?;
    if !absolute(profile) {
        return None;
    }
    let approval = match (selection, proof) {
        (None, None) => None,
        (Some((rows, numbered, previous)), Some(token)) => {
            let binding = digest(token)?;
            if binding == commit || binding == stage || Some(binding) == tail {
                return None;
            }
            Some(Approval {
                rows,
                numbered,
                previous,
                token,
            })
        }
        _ => return None,
    };
    Some(Action {
        profile,
        id,
        target,
        original,
        cleared,
        commit,
        stage,
        tail,
        approval,
    })
}

#[cfg(any(windows, test))]
fn proposal(
    action: &Action<'_>,
    rows: &[Row],
    numbered: usize,
    previous: usize,
    evidence: &[u8],
) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"taomni.profile-privacy.staged-group.v1\0");
    hash.update(action.commit);
    hash.update(action.stage);
    if let Some(tail) = action.tail {
        hash.update(tail);
    }
    for n in [
        action.original,
        action.cleared,
        numbered,
        previous,
        rows.len(),
    ] {
        hash.update((n as u64).to_le_bytes());
    }
    for item in rows {
        hash.update(item.name.as_bytes());
        hash.update([0, u8::from(item.shared)]);
        hash.update(item.bytes.to_le_bytes());
    }
    for field in [
        action.id.as_bytes(),
        action.profile.as_bytes(),
        action.target.as_bytes(),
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
        GroupReview, Member, Primary, Review, review_group,
    };

    fn primary(name: &str) -> Option<Primary> {
        [Primary::Agent, Primary::Notes, Primary::Sessions]
            .into_iter()
            .find(|role| role.name() == name)
    }

    fn selected(action: &Action<'_>, member: Primary) -> Option<GroupReview> {
        let chosen = action.approval.as_ref()?;
        let members = chosen
            .rows
            .iter()
            .map(|row| {
                Some(Member {
                    primary: primary(row.name)?,
                    bytes: row.bytes,
                    shared_read: row.shared,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let bytes = members
            .iter()
            .find(|entry| entry.primary == member && entry.shared_read)?
            .bytes;
        Some(GroupReview {
            member,
            members,
            cleared: action.cleared,
            row: Review {
                id: action.id.into(),
                bytes,
                staged_files: action.original,
                numbered_files: chosen.numbered,
                previous_files: chosen.previous,
                change: true,
            },
        })
    }

    fn display(view: &GroupReview) -> Value {
        let row = &view.row;
        let members = view
            .members
            .iter()
            .map(|m| {
                json!({"name":m.primary.name(),"bytes":m.bytes,
            "sharedRead":m.shared_read})
            })
            .collect::<Vec<_>>();
        let sizes = view
            .members
            .iter()
            .map(|m| m.bytes.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let shared = view
            .members
            .iter()
            .filter(|m| m.shared_read)
            .map(|m| m.primary.name())
            .collect::<Vec<_>>()
            .join(",");
        json!({"id":row.id,"target":view.member.name(),"members":members,"sizes":sizes,"readShared":shared,
            "change":row.change,"stagedFiles":row.staged_files,"cleared":view.cleared,
            "numberedFiles":row.numbered_files,"previousFiles":row.previous_files})
    }

    pub(super) fn run(action: Action<'_>) -> ExitCode {
        let Some(target) = primary(action.target) else {
            return failure("INVALID_INPUT", 2);
        };
        let choice = selected(&action, target);
        if action.approval.is_some() != choice.is_some() {
            return failure("INVALID_INPUT", 2);
        }
        let mut preview = None;
        let mut attempted = false;
        let result = review_group(
            Path::new(action.profile),
            action.commit,
            action.stage,
            action.tail,
            target,
            choice.as_ref(),
            |view, proof| {
                let current = &view.row;
                if current.id != action.id
                    || current.staged_files != action.original
                    || view.cleared != action.cleared
                    || view.member != target
                    || view.members.len() != action.original - action.cleared
                {
                    return false;
                }
                let rows = view
                    .members
                    .iter()
                    .map(|r| Row {
                        name: r.primary.name(),
                        shared: r.shared_read,
                        bytes: r.bytes,
                    })
                    .collect::<Vec<_>>();
                let hash = || {
                    proposal(
                        &action,
                        &rows,
                        current.numbered_files,
                        current.previous_files,
                        proof,
                    )
                };
                if let Some(approval) = action.approval.as_ref() {
                    attempted = choice.as_ref() == Some(view) && hash() == approval.token;
                    return attempted;
                }
                let mut data = display(view);
                if current.change {
                    data["review"] = json!(hash());
                }
                preview = Some(data);
                false
            },
        );
        let (current, applied) = match (result, preview, choice) {
            (Err(_), _, _) if attempted => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
            (Err(_), _, _) => return failure("STAGED_GROUP_UNSAFE_OR_BUSY", 3),
            (Ok(None), Some(row), None) => (row, false),
            (Ok(None), _, _) => return failure("PROFILE_REVIEW_CHANGED", 4),
            (Ok(Some(view)), None, Some(_)) if attempted && !view.row.change => {
                (display(&view), true)
            }
            _ => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        };
        emit_json_and_exit(
            &json!({
                "ok":true,"scope":"staged-group","applied":applied,"current":current,"committed":true,
                "intentAbsent":true,"stagingComplete":action.cleared==0,"tailMatched":action.tail.is_some(),
                "commitMatched":true,"stageMatched":true,"activeMatched":true,"originalsMatched":true,
                "independentRecordAttested":true,"readOnlyHistoryAttested":applied,"membersAttested":applied,
                "restoreAuthorized":false,"filesMoved":false,"filesRemoved":false
            }),
            0,
        )
    }
}

#[cfg(test)]
#[path = "profile_staged_group_tests.rs"]
mod tests;
