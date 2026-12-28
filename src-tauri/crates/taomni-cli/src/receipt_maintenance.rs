//! Explicit offline maintenance of this user's CLI proof directory. Never
//! accept a path, lease, request ID, command payload or profile override.
use super::*;
use crate::emit_json_and_exit;
use std::process::ExitCode;

#[derive(Default, Serialize)]
struct Report {
    expired: u64,
    removed: u64,
    preserved: u64,
    errors: u64,
}

fn confirmation(args: &[String]) -> Option<bool> {
    match args {
        [json] if json == "--json" => Some(false),
        [a, b]
            if (a == "--confirm-expired" && b == "--json")
                || (b == "--confirm-expired" && a == "--json") =>
        {
            Some(true)
        }
        _ => None,
    }
}

pub(crate) fn run(args: &[String]) -> ExitCode {
    let Some(confirm) = confirmation(args) else {
        return emit_json_and_exit(
            &json!({"ok":false,"error":{"code":"INVALID_INPUT","messageKey":"cli.usage"}}),
            2,
        );
    };
    let mut report = Report::default();
    let mut scan = || -> io::Result<()> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| invalid())?
            .as_secs();
        let root = root_path()?;
        match root.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
            Ok(_) => visit(&root, None, confirm, now, &mut report),
        }
    };
    if scan().is_err() {
        report.errors += 1;
    }
    let ok = report.errors == 0;
    let mut result = json!({"ok":ok, "preview":!confirm, "result":report});
    if !ok {
        result["error"] =
            json!({"code":"LOCAL_STORAGE_ERROR","messageKey":"cli.proofCleanupIncomplete"});
    }
    emit_json_and_exit(&result, if ok { 0 } else { 5 })
}

// The only supported layouts are the original flat directory and exactly
// one level of lowercase two-digit buckets. Stream both without retaining names.
fn visit(
    dir: &Path,
    bucket: Option<&str>,
    confirm: bool,
    now: u64,
    report: &mut Report,
) -> io::Result<()> {
    check_dir(dir)?;
    for entry in std::fs::read_dir(dir)? {
        if entry
            .and_then(|entry| inspect(entry, bucket, confirm, now, report))
            .is_err()
        {
            report.errors += 1;
        }
    }
    Ok(())
}

fn inspect(
    entry: std::fs::DirEntry,
    bucket: Option<&str>,
    confirm: bool,
    now: u64,
    report: &mut Report,
) -> io::Result<()> {
    let Ok(name) = entry.file_name().into_string() else {
        report.preserved += 1;
        return Ok(());
    };
    let hex = |s: &str| {
        s.bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
    };
    let kind = entry.file_type()?;
    if bucket.is_none() && name.len() == 2 && hex(&name) && kind.is_dir() {
        return visit(&entry.path(), Some(&name), confirm, now, report);
    }
    if !kind.is_file()
        || !name
            .strip_suffix(".json")
            .is_some_and(|s| s.len() == 64 && hex(s))
        || bucket.is_some_and(|p| !name.starts_with(p))
    {
        report.preserved += 1;
        return Ok(());
    }
    let path = entry.path();
    if !expiry::expired(&name, &load(&path)?, now) {
        report.preserved += 1;
        return Ok(());
    }
    report.expired += 1;
    if confirm {
        if !expiry::remove(&path, &name, now)? {
            return Err(invalid());
        }
        report.removed += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r80_offline_cleanup_requires_explicit_confirmation_and_no_path_or_retry() {
        assert_eq!(confirmation(&["--json".into()]), Some(false));
        assert_eq!(
            confirmation(&["--confirm-expired".into(), "--json".into()]),
            Some(true)
        );
        for extra in [
            "--retry-request",
            "--lease-stdin",
            "--profile-dir",
            "--json",
            "--confirm",
        ] {
            assert!(confirmation(&["--json".into(), extra.into()]).is_none());
        }
        assert!(confirmation(&[]).is_none());
    }

    #[cfg_attr(windows, ignore = "hosted private-directory ACL and handle checks")]
    #[test]
    fn r80_cleanup_previews_flat_and_cold_buckets_without_following_links() {
        let root =
            ensure_private_dir(std::env::temp_dir().join(Uuid::new_v4().to_string())).unwrap();
        let write = |request: &str, created, flat| {
            let record = Record {
                binding: RequestProof {
                    instance_id: "test".into(),
                    generation: "g".into(),
                    request_id: request.into(),
                    args_hash: "1".repeat(64),
                    command: "task.list".into(),
                },
                secret: "2".repeat(64),
                created,
            };
            let name = proof_name(&record.binding);
            let dir = if flat {
                root.clone()
            } else {
                ensure_private_dir(root.join(&name[..2])).unwrap()
            };
            let path = dir.join(name);
            create(&path, &serde_json::to_vec(&record).unwrap()).unwrap();
            path
        };
        let old = write("legacy", 100, true);
        let cold = write("cold", 100, false);
        let fresh = write("fresh", 101, false);
        let other = root.join("foreign");
        create(&other, b"keep").unwrap();
        #[cfg(unix)]
        let link = root.join("a".repeat(64) + ".json");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&fresh, &link).unwrap();
        let scan = |confirm| {
            let mut report = Report::default();
            visit(&root, None, confirm, DAY + 100, &mut report).unwrap();
            assert_eq!(report.errors, 0);
            report
        };
        let preview = scan(false);
        assert_eq!(
            (preview.expired, preview.removed, preview.preserved),
            (2, 0, if cfg!(unix) { 3 } else { 2 })
        );
        assert!(old.exists() && cold.exists());
        assert_eq!(scan(true).removed, 2);
        assert_eq!(scan(true).removed, 0);
        assert!(!old.exists() && !cold.exists());
        assert!(fresh.exists());
        #[cfg(unix)]
        assert!(link.is_symlink());
        assert_eq!(load(&other).unwrap(), b"keep");
        std::fs::remove_dir_all(root).unwrap();
    }
}
