//! Read-only bridge for the first document-policy transaction. Call only
//! under the application's exclusive profile lease after legacy writers stop.
//! No legacy path is ever passed to SQLite, even in read-only mode. Opening a
//! live database can otherwise create a journal or a shared-memory sidecar.
use super::{
    Evidence, InitializeError, LegacyInput, LegacyRow, LegacyRows, Marker, Policy, initialize_once,
    legacy_catalog::{MAX_CATALOG_BYTES, collect_legacy_rows},
    read_legacy_row,
};
use crate::{
    runtime::paths::ProfilePaths,
    viewer::{
        ScopedRoot,
        document_target::check_link_count,
        local_html::{FileIdentity, is_link_like},
    },
};
use rusqlite::{Connection, MAIN_DB};
use sha2::{Digest, Sha256};
use std::{fs, io::Read};

#[cfg(test)]
mod tests;

const DIRECTORY: &str = "browser/identities/directory.json";
// Bound physical reads as well as decoded rows. Exceeding a limit defers
// migration instead of discarding the user's preferences or enabling scripts.
const MAX_DATABASE: u64 = 64 * 1024 * 1024;
const MAX_TOTAL: u64 = 256 * 1024 * 1024;
const MAX_DATABASES: usize = 256;

#[derive(PartialEq, Eq)]
struct Stamp {
    identity: FileIdentity,
    digest: [u8; 32],
}

struct Image {
    stamp: Stamp,
    bytes: Vec<u8>,
}

struct Snapshot {
    root: ScopedRoot,
    remaining: u64,
    databases: Vec<(String, Option<Stamp>)>,
}

fn open(root: &ScopedRoot, relative: &str) -> Result<Option<fs::File>, ()> {
    match root.open(relative) {
        Ok(file) => {
            check_link_count(&file).map_err(|_| ())?;
            Ok(Some(file))
        }
        Err(reason) if reason.starts_with("not_found:") => Ok(None),
        Err(_) => Err(()),
    }
}

fn no_sidecars(root: &ScopedRoot, path: &str) -> Result<(), ()> {
    for suffix in ["-wal", "-shm", "-journal"] {
        if open(root, &format!("{path}{suffix}"))?.is_some() {
            return Err(());
        }
    }
    Ok(())
}

fn image(root: &ScopedRoot, path: &str, limit: u64) -> Result<Option<Image>, ()> {
    let Some(file) = open(root, path)? else {
        return Ok(None);
    };
    let identity = FileIdentity::from_open(&file).map_err(|_| ())?;
    if identity.len > limit {
        return Err(());
    }
    let mut bytes = Vec::new();
    (&file)
        .take(identity.len + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if bytes.len() as u64 != identity.len
        || FileIdentity::from_open(&file).map_err(|_| ())? != identity
    {
        return Err(());
    }
    Ok(Some(Image {
        stamp: Stamp {
            identity,
            digest: Sha256::digest(&bytes).into(),
        },
        bytes,
    }))
}

fn database(root: &ScopedRoot, path: &str, limit: u64) -> Result<Option<Image>, ()> {
    no_sidecars(root, path)?;
    let db = image(root, path, limit)?;
    no_sidecars(root, path)?;
    Ok(db)
}

fn scalar(bytes: &[u8]) -> Evidence<LegacyRow> {
    read_image(bytes, read_legacy_row)
}

fn read_image<T>(bytes: &[u8], read: impl FnOnce(&Connection) -> Evidence<T>) -> Evidence<T> {
    // The legacy settings writer uses rollback journaling. Never edit a WAL
    // header to make an incomplete main file appear to be a usable snapshot.
    if bytes.len() < 100 || !bytes.starts_with(b"SQLite format 3\0") {
        return Evidence::Invalid;
    }
    if bytes[18..20] != [1, 1] {
        return Evidence::Unreadable;
    }
    let Ok(mut db) = Connection::open_in_memory() else {
        return Evidence::Unreadable;
    };
    if db
        .deserialize_read_exact(MAIN_DB, bytes, bytes.len(), true)
        .is_err()
        || db
            .execute_batch(
                "PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; PRAGMA query_only=ON;",
            )
            .is_err()
    {
        return Evidence::Unreadable;
    }
    let mut budget = 2000;
    if db
        .progress_handler(
            1000,
            Some(move || {
                budget -= 1;
                budget <= 0
            }),
        )
        .is_err()
    {
        return Evidence::Unreadable;
    }
    read(&db)
}

/// Passive lookup for the transition's *link* default. Never initializes a
/// Browser runtime, reads a different identity, or commits a migration. A
/// concurrent writer, sidecar or owner change invalidates the observation.
pub(super) fn link_default(
    paths: &ProfilePaths,
    app: &Connection,
) -> Result<(String, Evidence<(u64, super::Link)>), ()> {
    use super::{legacy_catalog::default_owner, scalar::link_row};
    let source = Snapshot::start(paths)?;
    let root = &source.root;
    let catalog = image(root, DIRECTORY, MAX_CATALOG_BYTES as u64)?;
    let result = if let Some(catalog) = &catalog {
        let id = default_owner(&catalog.bytes).ok_or(())?;
        let path = format!("browser/identities/{id}/settings.sqlite");
        let first = database(root, &path, MAX_DATABASE)?;
        let row = first
            .as_ref()
            .map_or(Evidence::Missing, |f| read_image(&f.bytes, link_row));
        if first.map(|f| f.stamp) != database(root, &path, MAX_DATABASE)?.map(|f| f.stamp) {
            return Err(());
        }
        // Do not expose an identity name or identifier over the link IPC.
        (hex::encode(Sha256::digest(id.as_bytes())), row)
    } else {
        ("app".to_owned(), link_row(app))
    };
    if catalog.map(|c| c.stamp)
        != image(root, DIRECTORY, MAX_CATALOG_BYTES as u64)?.map(|c| c.stamp)
    {
        return Err(());
    }
    Ok(result)
}

impl Snapshot {
    fn start(paths: &ProfilePaths) -> Result<Self, ()> {
        let meta = fs::symlink_metadata(&paths.data).map_err(|_| ())?;
        if !meta.is_dir() || is_link_like(&meta) || paths.browser_partition.is_some() {
            return Err(());
        }
        let root = ScopedRoot::new(&paths.data).map_err(|_| ())?;
        Ok(Self {
            root,
            remaining: MAX_TOTAL,
            databases: Vec::new(),
        })
    }

    fn identity(&mut self, id: &str) -> Evidence<LegacyRow> {
        if self.databases.len() >= MAX_DATABASES {
            return Evidence::Unreadable;
        }
        let path = format!("browser/identities/{id}/settings.sqlite");
        let image = match database(&self.root, &path, self.remaining.min(MAX_DATABASE)) {
            Ok(value) => value,
            Err(()) => return Evidence::Unreadable,
        };
        let Some(image) = image else {
            self.databases.push((path, None));
            return Evidence::Missing;
        };
        self.remaining -= image.stamp.identity.len;
        self.databases.push((path, Some(image.stamp)));
        scalar(&image.bytes)
    }

    fn collect(
        mut self,
        app: &Connection,
        before_recheck: impl FnOnce(),
    ) -> Result<LegacyRows, ()> {
        let catalog = image(&self.root, DIRECTORY, MAX_CATALOG_BYTES as u64)?;
        let rows = collect_legacy_rows(
            catalog
                .as_ref()
                .map_or(Evidence::Missing, |c| Evidence::Value(c.bytes.as_slice())),
            || read_legacy_row(app),
            |id| self.identity(id),
        );
        before_recheck();
        // Revalidate absence as well as content. A later identity must never
        // race a replacement of an earlier one into a mixed policy.
        for (path, stamp) in self.databases {
            let limit = stamp.as_ref().map_or(0, |s| s.identity.len);
            if database(&self.root, &path, limit)?.map(|i| i.stamp) != stamp {
                return Err(());
            }
        }
        if image(&self.root, DIRECTORY, MAX_CATALOG_BYTES as u64)?.map(|i| i.stamp)
            != catalog.map(|i| i.stamp)
        {
            return Err(());
        }
        Ok(rows)
    }
}

/// A committed Core row short-circuits both disk acquisition and the renderer
/// evidence callback. Neither an identity partition nor a renderer-selected
/// root may be used as the application's preference store.
pub(super) fn initialize_from_profile(
    db: &mut Connection,
    paths: &ProfilePaths,
    frontend: impl FnOnce() -> (Evidence<Marker>, Evidence<bool>),
) -> Result<Policy, InitializeError> {
    if paths.browser_partition.is_some() {
        return Err(InitializeError::LegacyUnreadable);
    }
    initialize_once(db, |tx| {
        let (marker, file_open_scripts) = frontend();
        let rows = Snapshot::start(paths)
            .and_then(|source| source.collect(tx, || {}))
            .unwrap_or(LegacyRows::Unreadable);
        Ok(LegacyInput {
            rows,
            marker,
            file_open_scripts,
        })
    })
}
