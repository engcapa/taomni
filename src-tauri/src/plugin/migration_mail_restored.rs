//! Merge legacy mailboxes into an offline restored Mail directory.

use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Read, Seek, Write},
    path::{Path, PathBuf},
};

use taomni_mail_storage::migration::{HostedMailboxData, LegacyMailbox, StagedMailData};
use taomni_sqlite_snapshot::SnapshotControl;

use super::{DataReceipt, OWNER, RECEIPT, load_receipt, paths};
use crate::plugin::{data_contract::PluginDataRoot, retained_data};

pub(super) fn saved_data(module: &Path, transaction: &str) -> Result<PathBuf, String> {
    let id = uuid::Uuid::parse_str(transaction).map_err(|_| "Invalid Mail upgrade transaction")?;
    let profile = module
        .parent()
        .and_then(Path::parent)
        .ok_or("Invalid Mail module path")?;
    let generation = crate::runtime::generation::current(profile)?;
    Ok(module.join(format!(".mail-restored-{id}-{}", generation.as_str())))
}

fn data_exists(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(_) => paths::directory(path).map(|_| true),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.to_string()),
    }
}

pub(super) fn recover_before_activation(
    module: &Path,
    data: &Path,
    transaction: &str,
    schema: u32,
) -> Result<(), String> {
    let saved = saved_data(module, transaction)?;
    if !data_exists(&saved)? {
        return Ok(());
    }
    // The saved directory holds the original restored files. Only the staged
    // replacement from this transaction can be moved out of its way.
    if !data_exists(data)? {
        fs::rename(saved, data).map_err(|error| error.to_string())?;
        return paths::sync_directory(module);
    }
    load_receipt(data, schema, Some(transaction), false)?
        .ok_or("Cannot recover restored Mail data over an unrecognized directory")?;
    let staging = tempfile::tempdir_in(module).map_err(|error| error.to_string())?;
    let replacement = staging.path().join("replacement");
    fs::rename(data, &replacement).map_err(|error| error.to_string())?;
    if let Err(error) = fs::rename(saved, data) {
        if let Err(restore) = fs::rename(replacement, data) {
            let preserved = staging.keep();
            return Err(format!(
                "Could not recover restored Mail data: {error}. {restore}. Pending data: {}",
                preserved.display(),
            ));
        }
        return Err(error.to_string());
    }
    paths::sync_directory(module)
}

pub(super) fn publish(
    root: &PluginDataRoot,
    plugins: &Path,
    missing: &[LegacyMailbox],
    restored_pop3: &[String],
    hosted: HostedMailboxData,
    receipt: &DataReceipt,
    control: &SnapshotControl,
) -> Result<(), String> {
    let module = root.data.parent().ok_or("Invalid Mail module path")?;
    let preserved = saved_data(module, &receipt.transaction_id)?;
    if data_exists(&preserved)? {
        return Err("Restored Mail data still requires recovery".into());
    }
    let stage = StagedMailData::prepare(module, missing, hosted, control)?;
    let staged = stage.data();
    // Preserve the actual current directory, including retained files added
    // since the original restore. Portable data discovery rejects links.
    let current = retained_data::discover(plugins, OWNER, receipt.data_schema_version)
        .map_err(|error| error.to_string())?;
    for entry in current.files {
        if entry.path == RECEIPT {
            continue;
        }
        let source = root
            .resolve_file(&entry.path)
            .map_err(|error| error.to_string())?;
        let local = taomni_mail_api::local_calendar::reserved(&entry.path);
        // This on-device reactivation predates the local-only store. Never
        // republish its bytes with ordinary directory/file permissions or
        // copy an incomplete SQLite transaction into a fresh data root.
        if local
            && (entry.path != "tmcalv01/calendar.db"
                || entry.kind != retained_data::DataFileKind::Sqlite)
        {
            return Err("The device calendar requires independent local recovery".into());
        }
        let destination = staged.join(entry.path);
        copy_retained_file(&source, &destination, control, local)?;
    }
    for account in restored_pop3 {
        control.check().map_err(|error| error.to_string())?;
        taomni_mail_storage::pop3::ownership::mark_owned(&staged, account)
            .map_err(|error| error.to_string())?;
    }
    paths::write_json_durable(&staged.join(RECEIPT), receipt)?;
    sync_tree(&staged, control)?;
    control.check().map_err(|error| error.to_string())?;
    fs::rename(&root.data, &preserved).map_err(|error| error.to_string())?;
    let publication = paths::sync_directory(module)
        .and_then(|()| fs::rename(&staged, &root.data).map_err(|error| error.to_string()));
    if let Err(error) = publication {
        fs::rename(preserved, &root.data).map_err(|restore| {
            format!("Could not publish or recover restored Mail data: {error}. {restore}")
        })?;
        paths::sync_directory(module)?;
        return Err(error);
    }
    paths::sync_directory(module)
}

fn copy_retained_file(
    source: &Path,
    destination: &Path,
    control: &SnapshotControl,
    local: bool,
) -> Result<(), String> {
    let parent = destination.parent().ok_or("Invalid retained Mail path")?;
    let mut open = OpenOptions::new();
    #[cfg(windows)]
    let _pin = if local {
        Some(
            taomni_profile_locks::windows_private_files::PrivateSqlite::open(source, false)
                .map_err(|_| "Unverified device calendar source")?,
        )
    } else {
        None
    };
    if local {
        #[cfg(windows)]
        taomni_profile_locks::windows_private_files::create_sqlite_directory(parent)
            .map_err(|_| "Cannot protect the device calendar")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
            let original = source
                .symlink_metadata()
                .map_err(|_| "Missing device calendar")?;
            let container = source
                .parent()
                .ok_or("Missing device calendar parent")?
                .symlink_metadata()
                .map_err(|_| "Missing device calendar parent")?;
            // SAFETY: geteuid has no arguments or memory preconditions.
            let uid = unsafe { libc::geteuid() };
            if !container.is_dir()
                || !original.is_file()
                || original.nlink() != 1
                || [original, container]
                    .iter()
                    .any(|v| v.uid() != uid || v.mode() & 0o077 != 0)
            {
                return Err("Unverified device calendar location".into());
            }
            fs::DirBuilder::new()
                .mode(0o700)
                .create(parent)
                .map_err(|_| "Cannot protect the device calendar")?;
            open.mode(0o600);
        }
        #[cfg(not(any(windows, unix)))]
        return Err("Unsupported device calendar location".into());
    } else {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let mut source = paths::open_file(source)?;
    if local {
        let mut header = [0; 72];
        source
            .read_exact(&mut header)
            .map_err(|_| "Incomplete device calendar header")?;
        if &header[0..16] != b"SQLite format 3\0"
            || header[60..64] != 1i32.to_be_bytes()
            || header[68..72] != taomni_mail_api::local_calendar::APPLICATION_ID.to_be_bytes()
        {
            return Err("Unknown device calendar format".into());
        }
        source
            .rewind()
            .map_err(|_| "Cannot reopen device calendar")?;
    }
    let mut target = open
        .create_new(true)
        .write(true)
        .open(destination)
        .map_err(|error| {
            format!(
                "Could not preserve restored Mail file {}: {error}",
                destination.display()
            )
        })?;
    let mut buffer = zeroize::Zeroizing::new(vec![0u8; 64 * 1024]);
    loop {
        control.check().map_err(|error| error.to_string())?;
        let length = source
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if length == 0 {
            break;
        }
        target
            .write_all(&buffer[..length])
            .map_err(|error| error.to_string())?;
    }
    target.sync_all().map_err(|error| error.to_string())
}

fn sync_tree(path: &Path, control: &SnapshotControl) -> Result<(), String> {
    control.check().map_err(|error| error.to_string())?;
    for entry in fs::read_dir(path).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        if entry
            .file_type()
            .map_err(|error| error.to_string())?
            .is_dir()
        {
            sync_tree(&entry.path(), control)?;
        }
    }
    paths::sync_directory(path)
}

pub(super) fn remove_preserved_data(module: &Path, transaction: &str) -> Result<(), String> {
    let preserved = saved_data(module, transaction)?;
    if data_exists(&preserved)? {
        fs::remove_dir_all(preserved).map_err(|error| error.to_string())?;
        paths::sync_directory(module)?;
    }
    Ok(())
}

#[test]
#[ignore = "Hosted real private Mail data and on-device legacy reactivation"]
fn native_mail_reactivation_keeps_local_calendar_private_and_rejects_other_formats() {
    use taomni_mail_api::local_calendar::{APPLICATION_ID, DATABASE, DIRECTORY};
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let source = root.join(DIRECTORY);
    #[cfg(windows)]
    taomni_profile_locks::windows_private_files::create_sqlite_directory(&source).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(&source).unwrap();
    }
    let file = source.join(DATABASE);
    let db = rusqlite::Connection::open(&file).unwrap();
    db.pragma_update(None, "application_id", APPLICATION_ID)
        .unwrap();
    db.pragma_update(None, "user_version", 1).unwrap();
    drop(db);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let control = SnapshotControl::with_timeout(std::time::Duration::from_secs(15));
    let stage = root.join("staging");
    fs::create_dir(&stage).unwrap();
    let dest = stage.join(DIRECTORY).join(DATABASE);
    copy_retained_file(&file, &dest, &control, true).unwrap();
    assert_eq!(fs::read(&file).unwrap(), fs::read(&dest).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(dest.metadata().unwrap().mode() & 0o077, 0);
        assert_eq!(dest.parent().unwrap().metadata().unwrap().mode() & 0o077, 0);
    }
    #[cfg(windows)]
    taomni_profile_locks::windows_private_files::PrivateSqlite::open(&dest, false)
        .unwrap()
        .verify()
        .unwrap();
    rusqlite::Connection::open(&file)
        .unwrap()
        .pragma_update(None, "application_id", 0)
        .unwrap();
    let other = root.join("other");
    fs::create_dir(&other).unwrap();
    let foreign = other.join(DIRECTORY).join(DATABASE);
    assert!(copy_retained_file(&file, &foreign, &control, true).is_err());
    assert!(!foreign.exists());
}
