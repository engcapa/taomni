//! The path is relative to the active dispatch's Core-owned root. Never
//! accept a backup path, destination, replacement content or direct consent.
use super::{Value, json};
use std::collections::HashMap;
use std::path::{Component, Path};

type Invalid = (&'static str, String);
fn invalid() -> Invalid {
    (
        "cli.invalidUndo",
        "expected a relative path, current digest and either a body file or an undo ID and restore digest".into(),
    )
}

pub(super) fn parse(args: &[String]) -> Result<(&'static str, Value), Invalid> {
    parse_with(args, read_source)
}

fn parse_with(
    args: &[String],
    read: impl FnOnce(&str) -> Result<String, Invalid>,
) -> Result<(&'static str, Value), Invalid> {
    let (edit, note) = match args.get(1).map(String::as_str) {
        Some("document-edit") => (true, false),
        Some("note-write") => (true, true),
        Some("note-undo") => (false, true),
        Some("document-undo") => (false, false),
        _ => return Err(invalid()),
    };
    let mut status = false;
    let mut flags = HashMap::new();
    let mut args = args.iter().skip(2);
    while let Some(flag) = args.next() {
        let flag = flag.as_str();
        if matches!(flag, "--lease-stdin" | "--json") {
            continue;
        }
        if flag == "--status" {
            if status {
                return Err(invalid());
            }
            status = true;
            continue;
        }
        if !matches!(
            flag,
            "--path"
                | "--body-file"
                | "--undo-id"
                | "--expected-sha256"
                | "--restore-sha256"
                | "--approval-id"
                | "--profile-dir"
                | "--request-id"
                | "--retry-request"
        ) {
            return Err(invalid());
        }
        let value = args
            .next()
            .filter(|s| !s.starts_with("--") && !s.is_empty())
            .ok_or_else(invalid)?;
        if flags.insert(flag, value.as_str()).is_some() {
            return Err(invalid());
        }
    }
    let field = |flag: &str| flags.get(flag).copied().ok_or_else(invalid);
    let path = field("--path")?;
    if path.len() > 1024
        || path.contains(['\\', ':'])
        || path.chars().any(char::is_control)
        || Path::new(path)
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(invalid());
    }

    let hash = |flag: &str| {
        let value = field(flag)?;
        if value.len() != 64 || !value.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(invalid());
        }
        Ok(value.to_ascii_lowercase())
    };
    let mut params = if note {
        json!({"action":"notes.write","path":path})
    } else {
        json!({"action":"document.edit","path":path})
    };
    if edit {
        if status || flags.contains_key("--undo-id") || flags.contains_key("--restore-sha256") {
            return Err(invalid());
        }
        let source = field("--body-file")?;
        if source.len() > 255
            || source.contains(['/', '\\', ':'])
            || source.chars().any(char::is_control)
            || !matches!(
                Path::new(source).components().next(),
                Some(Component::Normal(_))
            )
        {
            return Err(invalid());
        }
        params["expectedSha256"] = if field("--expected-sha256")? == "ABSENT" {
            json!("ABSENT")
        } else {
            json!(hash("--expected-sha256")?)
        };
        params["reviewDocument"] = json!(true);
        params["content"] = json!(read(source)?);
    } else {
        if flags.contains_key("--body-file") {
            return Err(invalid());
        }
        let id = uuid::Uuid::parse_str(field("--undo-id")?).map_err(|_| invalid())?;
        params["undoId"] = json!(id.to_string());
        params["expectedSha256"] = json!(hash("--expected-sha256")?);
        params["restoreSha256"] = json!(hash("--restore-sha256")?);
    }
    if status {
        if flags.contains_key("--approval-id") {
            return Err(invalid());
        }
        params["undoStatus"] = json!(true);
    }
    if let Some(approval) = flags.get("--approval-id") {
        if approval.len() > 128 {
            return Err(invalid());
        }
        params["approvalId"] = json!(approval);
    }
    Ok(("domain.execute", params))
}

#[cfg(unix)]
fn read_source(name: &str) -> Result<String, Invalid> {
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(name)
        .map_err(|_| invalid())?;
    let before = file.metadata().map_err(|_| invalid())?;
    if !before.is_file() || before.nlink() != 1 || before.len() > super::MAX_BODY_FILE_BYTES {
        return Err(invalid());
    }
    let mut text = String::new();
    (&file)
        .take(super::MAX_BODY_FILE_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|_| invalid())?;
    let after = file.metadata().map_err(|_| invalid())?;
    if before.len() != text.len() as u64
        || after.len() != before.len()
        || after.nlink() != 1
        || text.contains('\0')
        || (before.ctime(), before.ctime_nsec()) != (after.ctime(), after.ctime_nsec())
    {
        return Err(invalid());
    }
    Ok(text)
}

#[cfg(not(unix))]
fn read_source(_: &str) -> Result<String, Invalid> {
    Err(invalid())
}

#[cfg(test)]
#[path = "document_undo_tests.rs"]
mod tests;
