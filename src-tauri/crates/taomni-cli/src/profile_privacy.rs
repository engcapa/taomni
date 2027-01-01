//! Offline Windows profile maintenance. No discovery, lease, environment
//! fallback, database connection or path supplied by a remote caller.
use super::{emit_json_and_exit, json};
use std::process::ExitCode;

#[path = "profile_closed_member.rs"]
mod closed_member;
#[path = "profile_uncommitted_inputs.rs"]
mod inputs;
#[path = "profile_journal_member.rs"]
mod journal_member;
#[path = "profile_previous.rs"]
mod previous;
#[path = "profile_published_member.rs"]
mod published_member;
#[path = "profile_replaced_member.rs"]
mod replaced_member;
#[path = "profile_restore_parent.rs"]
mod restore_parent;
#[path = "profile_retained.rs"]
mod retained;
#[cfg(any(windows, test))]
#[path = "profile_review_digest.rs"]
mod review_digest;
#[path = "profile_rotating_member.rs"]
mod rotating_member;
#[path = "profile_staged_copies.rs"]
mod staged_copies;
#[path = "profile_staged_evidence.rs"]
mod staged_evidence;
#[path = "profile_staged_group.rs"]
mod staged_group;
#[path = "profile_staged_ordinal.rs"]
mod staged_ordinal;
#[path = "profile_staged_remainder.rs"]
mod staged_remainder;
#[path = "profile_staged_tail.rs"]
mod staged_tail;
#[path = "profile_staging.rs"]
mod staging;
#[path = "profile_uncommitted_member.rs"]
mod uncommitted_member;

fn parse(args: &[String]) -> Option<(&str, Option<&str>)> {
    let (path, review) = match args {
        [flag, path, json] if flag == "--profile-dir" && json == "--json" => (path, None),
        [flag, path, confirm, review, json]
            if flag == "--profile-dir"
                && confirm == "--confirm-review"
                && json == "--json"
                && review.len() == 64
                && review
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) =>
        {
            (path, Some(review.as_str()))
        }
        _ => return None,
    };
    if path.trim().is_empty() || path.starts_with('-') {
        return None;
    }
    Some((path.as_str(), review))
}

fn failure(code: &str, status: u8) -> ExitCode {
    emit_json_and_exit(&json!({"ok":false, "error":{"code":code}}), status)
}

pub(super) fn run(args: &[String]) -> ExitCode {
    if args.first().is_some_and(|value| value == retained::MODE) {
        return retained::run(args);
    }
    if args.first().is_some_and(|arg| {
        matches!(
            arg.as_str(),
            inputs::INSPECT | inputs::APPLY | inputs::FIRST_INSPECT | inputs::FIRST_APPLY
        )
    }) {
        return inputs::run(args);
    }
    if args.first().is_some_and(|s| {
        matches!(
            s.as_str(),
            "--staged-copies"
                | "--agent-original-copies"
                | "--agent-protect-original-copy"
                | "--agent-rotating-copies"
                | "--agent-protect-rotating-copy"
                | "--agent-published-copies"
                | "--agent-protect-published-copy"
                | "--protect-staged-copy"
                | "--closed-copies"
                | "--protect-closed-copy"
        )
    }) {
        return staged_copies::run(args);
    }
    if args
        .first()
        .is_some_and(|s| matches!(s.as_str(), "--staged-ordinals" | "--protect-staged-ordinal"))
    {
        return staged_ordinal::run(args);
    }
    if args
        .first()
        .is_some_and(|s| matches!(s.as_str(), "--staged-group" | "--protect-staged-group"))
    {
        return staged_group::run(args);
    }
    if args
        .first()
        .is_some_and(|v| matches!(v.as_str(), "--staged-tail" | "--protect-staged-tail"))
    {
        return staged_tail::run(args);
    }
    if args.first().is_some_and(|v| {
        matches!(
            v.as_str(),
            "--agent-staged-remainder"
                | "--agent-protect-staged-remainder"
                | "--companion-staged-remainder"
                | "--companion-protect-staged-remainder"
        )
    }) {
        return staged_remainder::run(args);
    }
    if args.first().is_some_and(|v| {
        matches!(
            v.as_str(),
            "--agent-closed-members" | "--agent-closed-member"
        )
    }) {
        return closed_member::run(args);
    }
    if args.first().is_some_and(|v| {
        matches!(
            v.as_str(),
            "--agent-replaced-members" | "--agent-replaced-member"
        )
    }) {
        return replaced_member::run(args);
    }
    if args.first().is_some_and(|v| {
        matches!(
            v.as_str(),
            "--agent-uncommitted-members" | "--agent-uncommitted-member"
        )
    }) {
        return uncommitted_member::run(args);
    }
    if args.first().is_some_and(|v| {
        matches!(
            v.as_str(),
            "--agent-published-members" | "--agent-published-member"
        )
    }) {
        return published_member::run(args);
    }
    if args.first().is_some_and(|v| {
        matches!(
            v.as_str(),
            "--agent-rotating-members" | "--agent-rotating-member"
        )
    }) {
        return rotating_member::run(args);
    }
    if args.first().is_some_and(|v| {
        matches!(
            v.as_str(),
            "--agent-journal-members" | "--agent-journal-member"
        )
    }) {
        return journal_member::run(args);
    }
    if args.first().is_some_and(|scope| {
        matches!(
            scope.as_str(),
            "--agent-restore-parent-list" | "--agent-restore-parent"
        )
    }) {
        return restore_parent::run(args);
    }
    if args
        .first()
        .is_some_and(|scope| matches!(scope.as_str(), "--agent-previous-list" | "--agent-previous"))
    {
        return previous::run(args);
    }
    if args.first().is_some_and(|scope| scope == "--agent-staging") {
        return staging::run(args);
    }
    if let Some((path, review)) = safety_option(args) {
        #[cfg(windows)]
        return windows_safety(path, review);
        #[cfg(not(windows))]
        {
            let _ = (path, review);
            return failure("WINDOWS_REQUIRED", 5);
        }
    }
    let (workers, rest) = worker_option(args);
    let (batch, rest) = batch_option(workers, rest);
    let (include_root, rest) = directory_option(rest);
    if workers && include_root {
        return failure("INVALID_INPUT", 2);
    }
    match parse(rest) {
        None => failure("INVALID_INPUT", 2),
        #[cfg(windows)]
        Some((path, review)) if batch => windows_batch(path, review),
        #[cfg(windows)]
        Some((path, review)) if workers => windows_workers(path, review),
        #[cfg(windows)]
        Some((path, review)) => windows_review(path, review, include_root),
        #[cfg(not(windows))]
        Some(_) => {
            let _ = (batch, include_root);
            failure("WINDOWS_REQUIRED", 5)
        }
    }
}

fn safety_option(args: &[String]) -> Option<(&str, Option<&str>)> {
    match args {
        [scope, rest @ ..] if scope == "--agent-safety-copy" => parse(rest),
        _ => None,
    }
}

#[cfg(any(windows, test))]
fn safety_digest(path: &str, evidence: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"taomni.profile-privacy.agent-safety-copy.v1\0");
    hash.update(path.as_bytes());
    hash.update([0]);
    hash.update(evidence);
    hex::encode(hash.finalize())
}

#[cfg(windows)]
fn windows_safety(path: &str, expected: Option<&str>) -> ExitCode {
    use taomni_profile_locks::windows_private_files::{SafetyCopyReview, review_safety_copy_acl};
    let mut report = SafetyCopyReview::default();
    let mut review = String::new();
    let mut attempted = false;
    let result = review_safety_copy_acl(std::path::Path::new(path), |scope, evidence| {
        review = safety_digest(path, evidence);
        report = scope;
        attempted = report.changes() && expected == Some(review.as_str());
        attempted
    });
    match result {
        Err(_) if attempted => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        Err(_) => failure("AGENT_SAFETY_COPY_UNSAFE_OR_BUSY", 3),
        Ok(false) if expected.is_some() => failure("PROFILE_REVIEW_CHANGED", 4),
        Ok(applied) => emit_json_and_exit(
            &json!({
                "ok":true,"scope":"agent-safety-copy","review":review,"applied":applied,
                "liveDatabase":report.live_database,"stagedIntent":report.staged_intent,
                "backupsDirectory":report.backups_directory,"safetyDirectory":report.safety_directory,
                "changeBackupsDirectory":report.change_backups_directory,
                "changeSafetyDirectory":report.change_safety_directory,
                "files":report.files,"changeFiles":report.change_files,
            }),
            0,
        ),
    }
}

fn directory_option(args: &[String]) -> (bool, &[String]) {
    match args {
        [scope, rest @ ..] if scope == "--include-profile-root" => (true, rest),
        _ => (false, args),
    }
}

fn worker_option(args: &[String]) -> (bool, &[String]) {
    match args {
        [scope, rest @ ..] if scope == "--worker-leases" => (true, rest),
        _ => (false, args),
    }
}

fn batch_option(workers: bool, args: &[String]) -> (bool, &[String]) {
    match args {
        [flag, rest @ ..] if workers && flag == "--next-batch" => (true, rest),
        _ => (false, args),
    }
}

#[cfg(any(windows, test))]
fn lease_digest(path: &str, batch: bool, evidence: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    if batch {
        hash.update(b"taomni.profile-privacy.worker-batch.v1\0");
    } else {
        hash.update(b"taomni.profile-privacy.worker-leases.v1\0");
    }
    hash.update(path.as_bytes());
    hash.update([0]);
    hash.update(evidence);
    hex::encode(hash.finalize())
}

#[cfg(windows)]
fn windows_batch(path: &str, expected: Option<&str>) -> ExitCode {
    use taomni_profile_locks::windows_private_files::{LeaseBatch, review_next_worker_lease_batch};
    let mut report = LeaseBatch::default();
    let mut review = String::new();
    let mut attempted = false;
    let result = review_next_worker_lease_batch(std::path::Path::new(path), |scope, evidence| {
        review = lease_digest(path, true, evidence);
        report = scope;
        attempted = report.review.change_files + report.review.change_directories > 0
            && expected == Some(review.as_str());
        attempted
    });
    match result {
        Err(_) if attempted => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        Err(_) => failure("LEASE_TREE_UNSAFE_OR_BUSY", 3),
        Ok(false) if expected.is_some() => failure("PROFILE_REVIEW_CHANGED", 4),
        Ok(applied) => emit_json_and_exit(
            &json!({
                "ok":true,"applied":applied,"review":review,"scope":"worker-lease-batch",
                "directories":report.review.directories,"files":report.review.files,
                "changeDirectories":report.review.change_directories,"changeFiles":report.review.change_files,
                "totalWorkers":report.total_workers,"selectedWorkers":report.selected_workers,
                "remainingWorkers":report.remaining_workers,"includesLeaseRoot":report.includes_lease_root
            }),
            0,
        ),
    }
}

#[cfg(windows)]
fn windows_workers(path: &str, expected: Option<&str>) -> ExitCode {
    use taomni_profile_locks::windows_private_files::{LeaseReview, review_worker_lease_acl};
    let mut report = LeaseReview::default();
    let mut review = String::new();
    let mut attempted = false;
    let result = review_worker_lease_acl(std::path::Path::new(path), |scope, evidence| {
        review = lease_digest(path, false, evidence);
        report = scope;
        attempted = report.change_files + report.change_directories > 0
            && expected == Some(review.as_str());
        attempted
    });
    match result {
        Err(_) if attempted => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        Err(_) => failure("LEASE_TREE_UNSAFE_OR_BUSY", 3),
        Ok(false) if expected.is_some() => failure("PROFILE_REVIEW_CHANGED", 4),
        Ok(applied) => emit_json_and_exit(
            &json!({
                "ok":true,"applied":applied,"review":review,"scope":"worker-leases",
                "directories":report.directories,"files":report.files,
                "changeDirectories":report.change_directories,"changeFiles":report.change_files
            }),
            0,
        ),
    }
}

#[cfg(windows)]
fn windows_review(path: &str, expected: Option<&str>, include_root: bool) -> ExitCode {
    use taomni_profile_locks::windows_private_files::review_profile_acl;
    let mut files = Vec::new();
    let mut review = String::new();
    let mut attempted = false;
    let result = review_profile_acl(
        std::path::Path::new(path),
        include_root,
        |names, evidence| {
            review = review_digest::digest(path, include_root, names, evidence);
            files.extend_from_slice(names);
            attempted = !names.is_empty() && expected == Some(review.as_str());
            attempted
        },
    );
    let changes_directory = files.contains(&".");
    files.retain(|name| *name != ".");
    match result {
        Err(_) if attempted => failure("PROTECTION_INCOMPLETE_REVIEW_AGAIN", 6),
        Err(_) => failure("PROFILE_UNSAFE_OR_BUSY", 3),
        Ok(false) if expected.is_some() => failure("PROFILE_REVIEW_CHANGED", 4),
        Ok(applied) => emit_json_and_exit(
            &json!({"ok":true, "applied":applied, "files":files, "review":review,
              "includesProfileRoot":include_root, "changesProfileRoot":changes_directory}),
            0,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r86_profile_privacy_requires_one_target_and_explicit_preview_digest() {
        let args = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        let base = "--profile-dir C:\\qa";
        let token = "a".repeat(64);
        let preview = args(&format!("{base} --json"));
        assert_eq!(parse(&preview), Some(("C:\\qa", None)));
        let apply = args(&format!("{base} --confirm-review {token} --json"));
        assert_eq!(parse(&apply), Some(("C:\\qa", Some(token.as_str()))));
        for invalid in [
            "--json".into(),
            format!("{base} {base} --json"),
            format!("{base} --confirm-review 00 --json"),
            format!("{base} --confirm-review {} --json", "g".repeat(64)),
            format!("{base} --lease-stdin --json"),
            format!("{base} --json --confirm-review {token}"),
        ] {
            assert!(parse(&args(&invalid)).is_none());
        }
    }

    #[test]
    fn r94_root_change_requires_a_separate_exact_scope_on_both_calls() {
        let args = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        let flag = "--include-profile-root";
        let base = r"--profile-dir C:\qa";
        let token = "a".repeat(64);
        for suffix in [
            "--json".to_string(),
            format!("--confirm-review {token} --json"),
        ] {
            let normal = args(&format!("{base} {suffix}"));
            let scoped = args(&format!("{flag} {base} {suffix}"));
            assert_eq!(directory_option(&normal), (false, normal.as_slice()));
            assert_eq!(directory_option(&scoped), (true, normal.as_slice()));
            assert!(parse(directory_option(&scoped).1).is_some());
            for invalid in [
                format!("{flag} {flag} {base} {suffix}"),
                format!("{base} {flag} {suffix}"),
                format!("{flag} {base} {suffix} --all"),
                format!("{flag} {suffix}"),
            ] {
                assert!(parse(directory_option(&args(&invalid)).1).is_none());
            }
        }
    }

    #[test]
    fn r105_worker_lease_review_is_separate_from_root_and_database_repairs() {
        let args = |s: &str| s.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        let valid = |v: &[String]| {
            let (workers, rest) = worker_option(v);
            let (root, remaining) = directory_option(rest);
            workers && !root && parse(remaining).is_some()
        };
        for suffix in [
            "--json".into(),
            format!("--confirm-review {} --json", "c".repeat(64)),
        ] {
            let profile = format!(r"--profile-dir C:\qa {suffix}");
            assert!(valid(&args(&format!("--worker-leases {profile}"))));
            for invalid in [
                profile.clone(),
                format!("--worker-leases --include-profile-root {profile}"),
                format!("--include-profile-root --worker-leases {profile}"),
                format!("--worker-leases --worker-leases {profile}"),
                format!("--worker-leases {profile} --delete"),
            ] {
                assert!(!valid(&args(&invalid)));
            }
        }
    }

    #[test]
    fn r145_worker_batch_has_its_own_confirmation_and_no_offset_or_root_override() {
        let valid = |s: &str| {
            let args = s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
            let (workers, rest) = worker_option(&args);
            let (batch, rest) = batch_option(workers, rest);
            let (root, rest) = directory_option(rest);
            batch && !root && parse(rest).is_some()
        };
        let path = r"C:\qa";
        for suffix in [
            "--json".into(),
            format!("--confirm-review {} --json", "c".repeat(64)),
        ] {
            let tail = format!("--profile-dir {path} {suffix}");
            let scope = "--worker-leases --next-batch";
            assert!(valid(&format!("{scope} {tail}")));
            for wrong in [
                "--next-batch",
                "--worker-leases",
                "--next-batch --worker-leases",
                "--worker-leases --next-batch --next-batch",
                "--worker-leases --next-batch --include-profile-root",
                "--worker-leases --next-batch --offset 512",
                "--worker-leases --next-batch --all",
            ] {
                assert!(!valid(&format!("{wrong} {tail}")));
            }
        }
        let reviewed = lease_digest(path, true, b"input");
        assert_ne!(reviewed, lease_digest(path, false, b"input"));
        assert_ne!(reviewed, lease_digest("D", true, b"input"));
        assert_ne!(reviewed, lease_digest(path, true, b"changed"));
    }

    #[test]
    fn r391_agent_copy_preview_and_apply_have_a_single_scope() {
        let args = |v: &str| v.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let scope = "--agent-safety-copy";
        let path = r"C:\qa";
        let digest = "f".repeat(64);
        let base = format!("{scope} --profile-dir {path}");
        assert_eq!(
            safety_option(&args(&format!("{base} --json"))),
            Some((path, None))
        );
        assert_eq!(
            safety_option(&args(&format!("{base} --confirm-review {digest} --json"))),
            Some((path, Some(digest.as_str())))
        );
        for bad in [
            format!("{base} --confirm-review {} --json", digest.to_uppercase()),
            format!("{base} --json --confirm-review {digest}"),
            format!("{scope} --include-profile-root --profile-dir {path} --json"),
            format!("--worker-leases {base} --json"),
            format!("{scope} --worker-leases --next-batch --profile-dir {path} --json"),
            format!("{scope} {base} --json"),
            format!("{base} --file other.db --json"),
            format!("{base} --delete --json"),
            format!("{base} --confirm-review {digest} --confirm-review {digest} --json"),
        ] {
            let words = args(&bad);
            assert!(safety_option(&words).is_none(), "{bad}");
            let (workers, rest) = worker_option(&words);
            let (_, rest) = batch_option(workers, rest);
            assert!(parse(directory_option(rest).1).is_none(), "{bad}");
        }
    }

    #[test]
    fn r391_copy_review_cannot_authorize_a_lease_another_profile_or_different_objects() {
        let path = r"C:\qa";
        let proof = b"identity";
        let token = safety_digest(path, proof);
        assert_eq!(token.len(), 64);
        assert_ne!(token, safety_digest(r"D:\qa", proof));
        assert_ne!(token, safety_digest(path, b"changed"));
        for batched in [true, false] {
            assert_ne!(token, lease_digest(path, batched, proof));
        }
    }
}
