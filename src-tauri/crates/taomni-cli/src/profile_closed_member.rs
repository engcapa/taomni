//! Only the original committed journal after both earlier control files
//! have disappeared. Never generate, display or auto-discover a witness.
use super::{ExitCode, failure, parse, previous};

const PREVIEW: &str = "--agent-closed-members";
const SELECT: &str = "--agent-closed-member";
#[derive(Debug, PartialEq)]
struct Member<'a> {
    id: &'a str,
    ordinal: u32,
    moved: usize,
    published: usize,
    guarded: usize,
    review: &'a str,
}
#[derive(Debug, PartialEq)]
struct Action<'a> {
    profile: &'a str,
    witness: [u8; 32],
    selected: Option<Member<'a>>,
}

fn count(raw: &str, max: usize) -> Option<usize> {
    let n = raw.parse::<usize>().ok()?;
    (n <= max && n.to_string() == raw).then_some(n)
}

pub(super) fn witness(hash: &str) -> Option<[u8; 32]> {
    if hash.len() != 64
        || !hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return None;
    }
    let mut digest = [0u8; 32];
    hex::decode_to_slice(hash.as_bytes(), &mut digest).ok()?;
    (digest != [0; 32]).then_some(digest)
}

pub(super) fn original(args: &[String]) -> Option<([u8; 32], &str, Option<&str>)> {
    let [flag, hash, declaration, rest @ ..] = args else {
        return None;
    };
    if flag != "--commit-sha256" || declaration != "--verified-independent-record" {
        return None;
    }
    let digest = witness(hash)?;
    let (profile, token) = parse(rest)?;
    (token != Some(hash.as_str())).then_some((digest, profile, token))
}

fn option(args: &[String]) -> Option<Action<'_>> {
    match args {
        [mode, rest @ ..] if mode == PREVIEW => {
            let (witness, profile, token) = original(rest)?;
            token.is_none().then_some(Action {
                profile,
                witness,
                selected: None,
            })
        }
        [
            mode,
            id,
            nflag,
            n,
            mflag,
            m,
            pflag,
            p,
            gflag,
            g,
            source,
            history,
            rest @ ..,
        ] if mode == SELECT
            && previous::valid(id)
            && nflag == "--ordinal"
            && mflag == "--moved-files"
            && pflag == "--published-files"
            && gflag == "--guarded-files"
            && source == "--verified-original-journal"
            && history == "--verified-read-only-history" =>
        {
            let (witness, profile, token) = original(rest)?;
            let published = count(p, 4)?;
            let ordinal = u32::try_from(count(n, 7)?).ok()?;
            let guarded = count(g, 8)?;
            if published == 0
                || (ordinal >= 4 && guarded < 2)
                || (ordinal < 4 && guarded > 4)
                || (published == 1 && ordinal % 4 != 0)
            {
                return None;
            }
            let selected = Some(Member {
                id,
                ordinal,
                moved: count(m, 4)?,
                published,
                guarded,
                review: token?,
            });
            Some(Action {
                profile,
                witness,
                selected,
            })
        }
        _ => None,
    }
}

#[cfg(any(windows, test))]
fn approval(
    profile: &str,
    id: &str,
    n: u32,
    name: &str,
    counts: [usize; 3],
    expected: &[u8; 32],
    proof: &[u8],
) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"taomni.profile-privacy.closed-agent-member.v1\0");
    hash.update(expected);
    for value in counts {
        hash.update((value as u64).to_le_bytes());
    }
    hash.update(super::journal_member::digest(profile, id, n, name, proof).as_bytes());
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
        JournalReview, RotationProgress, review_closed_agent_member,
    };

    fn summary(
        plan: &JournalReview,
        rotation: &RotationProgress,
        guarded: usize,
        action: &Action<'_>,
        proof: Option<&[u8]>,
    ) -> Value {
        let counts = [rotation.moved.len(), rotation.published.len(), guarded];
        let mut result = journal_member::summary(plan, |n, name| {
            proof.map(|raw| {
                approval(
                    action.profile,
                    &plan.id,
                    n,
                    name,
                    counts,
                    &action.witness,
                    raw,
                )
            })
        });
        result["movedFiles"] = json!(counts[0]);
        result["publishedFiles"] = json!(counts[1]);
        result["matchedGuardedCopies"] = json!(guarded);
        result["moved"] = json!(rotation.moved);
        result["published"] = json!(rotation.published);
        result["remainingOld"] = json!(rotation.remaining_old);
        result["pendingPublish"] = json!(rotation.pending_publish);
        result
    }

    pub(super) fn run(action: Action<'_>) -> ExitCode {
        let mut attempted = false;
        let mut snapshot = None;
        let selected = action
            .selected
            .as_ref()
            .map(|m| (m.id, m.ordinal, m.moved, m.published, m.guarded));
        let response = review_closed_agent_member(
            Path::new(action.profile),
            action.witness,
            selected,
            |plan, rotation, guards, proof| {
                let Some(target) = action.selected.as_ref() else {
                    snapshot = Some(summary(plan, rotation, guards, &action, Some(proof)));
                    return false;
                };
                let counts = [rotation.moved.len(), rotation.published.len(), guards];
                attempted = plan.id == target.id
                    && counts == [target.moved, target.published, target.guarded]
                    && plan.members.iter().any(|m| {
                        m.change
                            && m.ordinal == target.ordinal
                            && approval(
                                action.profile,
                                &plan.id,
                                m.ordinal,
                                m.name,
                                counts,
                                &action.witness,
                                proof,
                            ) == target.review
                    });
                attempted
            },
        );
        let mut envelope = json!({"ok":true,"committed":true,"intentAbsent":true,"stagingAbsent":true,
            "commitMatched":true,"agentPublished":true,"independentRecordAttested":true,
            "activeVersionVerified":false,"archiveVerified":false,"restoreAuthorized":false});
        match (response, action.selected.as_ref()) {
            (Err(_), _) if attempted => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
            (Err(_), _) => return failure("AGENT_CLOSED_MEMBER_UNSAFE_OR_BUSY", 3),
            (Ok(None), Some(_)) => return failure("PROFILE_REVIEW_CHANGED", 4),
            (Ok(None), None) if snapshot.is_some() => {
                envelope["scope"] = json!("agent-closed-members");
                envelope["applied"] = json!(false);
                envelope["current"] = json!(snapshot);
            }
            (Ok(Some((plan, rotation, guards))), Some(member)) if attempted => {
                envelope["scope"] = json!("agent-closed-member");
                envelope["applied"] = json!(true);
                envelope["ordinal"] = json!(member.ordinal);
                envelope["verifiedReadOnlyHistory"] = json!(true);
                envelope["verifiedOriginalJournal"] = json!(true);
                envelope["journalChanged"] = json!(false);
                envelope["rotationChanged"] = json!(false);
                envelope["current"] = summary(&plan, &rotation, guards, &action, None);
            }
            _ => return failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        }
        emit_json_and_exit(&envelope, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "b20fe7f7-bd72-4eb5-84c4-5d95f55c37a0";
    const PROFILE: &str = r"C:\owner\profile";
    fn args(request: &str) -> Vec<String> {
        request.split_whitespace().map(str::to_owned).collect()
    }
    fn tail() -> String {
        format!(
            "--commit-sha256 {} --verified-independent-record --profile-dir {PROFILE}",
            "a".repeat(64)
        )
    }
    fn change() -> String {
        format!(
            "{SELECT} {ID} --ordinal 7 --moved-files 0 --published-files 2 --guarded-files 2 --verified-original-journal --verified-read-only-history {} --confirm-review {} --json",
            tail(),
            "b".repeat(64)
        )
    }

    #[test]
    fn r711_closed_review_needs_an_independent_witness_and_a_separate_exact_approval() {
        let preview = format!("{PREVIEW} {} --json", tail());
        let action = change();
        assert_eq!(
            option(&args(&preview)),
            Some(Action {
                profile: PROFILE,
                witness: [0xaa; 32],
                selected: None
            })
        );
        let words = args(&action);
        assert_eq!(
            option(&words),
            Some(Action {
                profile: PROFILE,
                witness: [0xaa; 32],
                selected: Some(Member {
                    id: ID,
                    ordinal: 7,
                    moved: 0,
                    published: 2,
                    guarded: 2,
                    review: &"b".repeat(64)
                })
            })
        );
        for text in [&preview, &action] {
            let list = args(text);
            for index in 0..list.len() {
                let mut short = list.clone();
                short.remove(index);
                assert!(option(&short).is_none(), "missing {index}");
                let mut extra = list.clone();
                extra.insert(index, list[index].clone());
                assert!(option(&extra).is_none(), "duplicate {index}");
            }
            for value in [
                "0".repeat(64),
                "A".repeat(64),
                "a".repeat(63),
                "g".repeat(64),
                "sha256".into(),
            ] {
                assert!(option(&args(&text.replace(&"a".repeat(64), &value))).is_none());
            }
            for flag in [
                "--agent-published-members",
                "--agent-replaced-member",
                "--agent-staging",
                "--profile-dir fake",
                "--all",
                "--lease-stdin",
            ] {
                assert!(option(&args(&format!("{text} {flag}"))).is_none());
            }
        }
        assert!(option(&args(&action.replace(&"b".repeat(64), &"a".repeat(64)))).is_none());
        assert!(
            option(&args(&preview.replace(
                "--json",
                &format!("--confirm-review {} --json", "b".repeat(64))
            )))
            .is_none()
        );
    }

    #[test]
    fn r711_closed_member_cannot_claim_a_guarded_ordinal_or_omit_known_counts() {
        let raw = change();
        for (old, new) in [
            ("--ordinal 7", "--ordinal 8"),
            ("--ordinal 7", "--ordinal 07"),
            ("--guarded-files 2", "--guarded-files 1"),
            ("--guarded-files 2", "--guarded-files 9"),
            ("--published-files 2", "--published-files 0"),
            ("--published-files 2", "--published-files 5"),
            ("--moved-files 0", "--moved-files 5"),
            (SELECT, "--agent-published-member"),
            (ID, "b20fe7f7-bd72-1eb5-84c4-5d95f55c37a0"),
        ] {
            assert!(option(&args(&raw.replace(old, new))).is_none(), "{new}");
        }
        let primary = raw
            .replace("--ordinal 7", "--ordinal 0")
            .replace("--guarded-files 2", "--guarded-files 0");
        assert!(option(&args(&primary)).is_some());
    }

    #[test]
    fn r711_closed_approval_binds_the_original_hash_both_families_and_all_guarded_roles() {
        let make = |witness: [u8; 32], counts: [usize; 3], proof: &[u8], n: u32| {
            approval(PROFILE, ID, n, "orchestration.db", counts, &witness, proof)
        };
        let baseline = make([1; 32], [0, 1, 0], b"exact", 0);
        for alternate in [
            make([2; 32], [0, 1, 0], b"exact", 0),
            make([1; 32], [1, 1, 0], b"exact", 0),
            make([1; 32], [0, 2, 0], b"exact", 0),
            make([1; 32], [0, 1, 1], b"exact", 0),
            make([1; 32], [0, 1, 0], b"changed", 0),
            make([1; 32], [0, 1, 0], b"exact", 3),
            super::super::journal_member::digest(PROFILE, ID, 0, "orchestration.db", b"exact"),
        ] {
            assert_ne!(alternate, baseline);
        }
    }
}
