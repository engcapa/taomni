//! Keep restart cleanup bound to the fixed database set observed before
//! generation recovery. A private remainder grants no offline repair rights.
use super::super::resume::{cleanup_directory, cleanup_file};
use super::{
    Directory, PENDING_RESTORE_DIR, Path, PathBuf, RESTORE_INTENT_FILE, RestoreIntent,
    RestoreJournal, no_symlink_ancestors,
    source::{self, Stamp},
};
use serde::{Deserialize, Deserializer};
use sha2::{Digest, Sha256};
use std::fs;

const STOP: &str = concat!(
    "Cannot verify committed Agent staging cleanup. Leave the journal, any instruction, ",
    "remaining staged files and backups intact. Stop recovery and close all instances. ",
    "Do not recreate removed files or clear the staging folder manually."
);
type Result<T> = std::result::Result<T, String>;

// Omission denotes the old schema. An explicit null cannot be treated
// as permission to discard the original evidence.
pub(super) fn read_objects<'de, D: Deserializer<'de>>(
    de: D,
) -> std::result::Result<Option<Vec<String>>, D::Error> {
    Vec::<String>::deserialize(de).map(Some)
}

fn valid_objects(objects: &[String], n: usize) -> bool {
    objects.len() == n + 2
        && objects.iter().enumerate().all(|(i, key)| {
            key.len() == 64
                && key
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                && !objects[..i].contains(key)
        })
}

// Same removal order as the original Windows direct restore.
const PRIMARIES: [&str; 3] = ["notes.db", "taomni.db", "orchestration.db"];

// Current database-only journals record four destinations per primary.
// Other archive formats retain their own cleanup and rollback semantics.
fn roles(root: &Path, journal: &RestoreJournal) -> Result<Option<Vec<&'static str>>> {
    if !journal.committed || journal.agent_copies.is_none() || !journal.plugin_owners.is_empty() {
        return Ok(None);
    }
    let mut masks = [0_u8; 3];
    for row in &journal.entries {
        let Some((index, suffix)) = PRIMARIES.iter().enumerate().find_map(|(i, name)| {
            let file = row.path.file_name()?.to_str()?;
            let suffix = file.strip_prefix(*name)?;
            ["", "-wal", "-shm", "-journal"]
                .iter()
                .position(|s| *s == suffix)
                .map(|j| (i, j))
        }) else {
            return Ok(None);
        };
        let expected = root.join(row.path.file_name().ok_or(STOP)?);
        if expected != row.path {
            return Ok(None);
        }
        if expected.as_os_str() != row.path.as_os_str() || masks[index] & (1 << suffix) != 0 {
            return Err(STOP.into());
        }
        masks[index] |= 1 << suffix;
    }
    if masks[2] == 0 || masks.iter().any(|&n| !matches!(n, 0 | 15)) {
        return Err(STOP.into());
    }
    Ok(Some(
        PRIMARIES
            .into_iter()
            .zip(masks)
            .filter_map(|(name, bits)| (bits != 0).then_some(name))
            .collect(),
    ))
}

struct Folder {
    path: PathBuf,
    held: Option<Directory>,
}

impl Folder {
    fn absent(path: &Path) -> Result<bool> {
        no_symlink_ancestors(path)?;
        match path.symlink_metadata() {
            Ok(_) => Ok(false),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
            Err(_) => Err(STOP.into()),
        }
    }

    fn open(path: PathBuf) -> Result<Self> {
        let held = (!Self::absent(&path)?)
            .then(|| Directory::open(&path))
            .transpose()?;
        Ok(Self { path, held })
    }

    // Compare actual directory entries, including spelling. Never follow
    // or collect an unexpected child, even if its target would be private.
    fn check(&self, names: &[&str]) -> Result<()> {
        let Some(folder) = &self.held else {
            return if names.is_empty() && Self::absent(&self.path)? {
                Ok(())
            } else {
                Err(STOP.into())
            };
        };
        no_symlink_ancestors(&self.path)?;
        folder.verify()?;
        let mut left = names.to_vec();
        for entry in fs::read_dir(&self.path).map_err(|_| STOP)? {
            let name = entry.map_err(|_| STOP)?.file_name();
            let index = left.iter().position(|n| name == *n).ok_or(STOP)?;
            left.swap_remove(index);
        }
        if !left.is_empty() {
            return Err(STOP.into());
        }
        folder.verify()
    }

    fn clear_empty(&mut self) -> Result<()> {
        self.check(&[])?;
        // Windows directory handles prevent removal until released.
        if self.held.take().is_some() {
            fs::remove_dir(&self.path).map_err(|_| STOP)?;
        }
        self.check(&[])
    }
}

struct Primary {
    name: &'static str,
    path: PathBuf,
    stamp: Stamp,
}

pub(super) struct Stage {
    complete_instruction: bool,
    pending: Folder,
    databases: Folder,
    files: Vec<Primary>,
}

impl Stage {
    pub(super) fn capture(
        root: &Path,
        journal: &RestoreJournal,
        intent: Option<&Stamp>,
    ) -> Result<Option<Self>> {
        let Some(allowed) = roles(root, journal)? else {
            return if journal.staged_objects_v1.is_none() {
                Ok(None)
            } else {
                Err(STOP.into())
            };
        };
        let stage = Self::observe(root, &allowed, intent).map_err(|_| STOP)?;
        if let Some(original) = &journal.staged_objects_v1 {
            if !valid_objects(original, allowed.len())
                || !original.ends_with(&stage.objects(journal).map_err(|_| STOP)?)
            {
                return Err(STOP.into());
            }
        }
        Ok(Some(stage))
    }

    fn observe(root: &Path, allowed: &[&'static str], intent: Option<&Stamp>) -> Result<Self> {
        let pending = Folder::open(root.join(PENDING_RESTORE_DIR))?;
        let databases = Folder::open(pending.path.join("databases"))?;
        let mut files = Vec::new();
        if let Some(folder) = &databases.held {
            for &name in allowed {
                let path = databases.path.join(name);
                if folder.member(&path)? {
                    files.push(Primary {
                        name,
                        stamp: Stamp::capture(&path)?,
                        path,
                    });
                }
            }
        }
        // The fixed cleanup always consumes a prefix. Older journals
        // lack object receipts, but a missing later member while an earlier
        // one survives is still incompatible with every legitimate restart.
        // This check neither reconstructs an instruction nor attests identity.
        if !allowed.ends_with(&files.iter().map(|file| file.name).collect::<Vec<_>>()) {
            return Err(STOP.into());
        }
        if let Some(original) = intent {
            // The producer only starts clearing files after consuming the
            // instruction. While it survives every original must match.
            let (instruction, seen) =
                source::document::<RestoreIntent>(&root.join(RESTORE_INTENT_FILE), STOP)?;
            super::super::resume::verify_staging_identity(root, &instruction)?;
            let manifest = instruction.manifest;
            if &seen != original
                || manifest.app_name != "Taomni"
                || files.len() != allowed.len()
                || files.len() != manifest.files.len()
            {
                return Err(STOP.into());
            }
            for file in &files {
                let path = format!("databases/{}", file.name);
                let row = manifest
                    .files
                    .iter()
                    .find(|entry| entry.path == path)
                    .ok_or(STOP)?;
                if row.sha256 != file.stamp.hash() || row.size_bytes != file.stamp.len() {
                    return Err(STOP.into());
                }
            }
        }
        let stage = Self {
            complete_instruction: intent.is_some(),
            pending,
            databases,
            files,
        };
        stage.verify()?;
        Ok(stage)
    }

    // Store a digest for each role in removal order. A restart can see
    // only the original sequence or the suffix after completed removals.
    // The rotation binds the sequence to this one restore attempt.
    fn objects(&self, journal: &RestoreJournal) -> Result<Vec<String>> {
        self.verify()?;
        let mut base = Sha256::new();
        base.update(b"taomni.restore.staged-objects.v1\0");
        base.update(
            serde_json::to_vec(journal.agent_copies.as_ref().ok_or(STOP)?).map_err(|_| STOP)?,
        );
        let mut objects = Vec::new();
        for file in &self.files {
            let held = file.stamp.reopen(&file.path)?;
            let mut key = base.clone();
            key.update(file.name.as_bytes());
            key.update([0]);
            key.update(cleanup_file(&held)?);
            key.update(file.stamp.len().to_le_bytes());
            key.update(file.stamp.hash().as_bytes());
            file.stamp.verify_held(&file.path, &held)?;
            objects.push(hex::encode(key.finalize()));
        }
        for (name, folder) in [("databases", &self.databases), ("pending", &self.pending)] {
            if let Some(dir) = &folder.held {
                let mut key = base.clone();
                key.update(name.as_bytes());
                key.update([0]);
                key.update(cleanup_directory(&folder.path)?);
                dir.verify()?;
                objects.push(hex::encode(key.finalize()));
            }
        }
        self.verify()?;
        Ok(objects)
    }

    pub(super) fn original_objects(&self, journal: &RestoreJournal) -> Result<Vec<String>> {
        let objects = self.objects(journal).map_err(|_| STOP)?;
        if !self.complete_instruction
            || journal.staged_objects_v1.is_some()
            || !valid_objects(&objects, journal.entries.len() / 4)
        {
            return Err(STOP.into());
        }
        Ok(objects)
    }

    pub(super) fn check(&self) -> Result<()> {
        self.verify().map_err(|_| STOP.into())
    }

    fn verify(&self) -> Result<()> {
        let children: &[&str] = if self.databases.held.is_some() {
            &["databases"]
        } else {
            &[]
        };
        self.pending.check(children)?;
        self.databases
            .check(&self.files.iter().map(|f| f.name).collect::<Vec<_>>())?;
        for file in &self.files {
            if !self
                .databases
                .held
                .as_ref()
                .ok_or(STOP)?
                .member(&file.path)?
            {
                return Err(STOP.into());
            }
            file.stamp.reopen(&file.path)?;
        }
        Ok(())
    }

    pub(super) fn clear(&mut self, mut controls: impl FnMut() -> Result<()>) -> Result<()> {
        while let Some(file) = self.files.first() {
            self.check()?;
            file.stamp.recheck(&file.path).map_err(|_| STOP)?;
            controls()?;
            self.check()?;
            let held = file.stamp.for_rename(&file.path).map_err(|_| STOP)?;
            fs::remove_file(&file.path).map_err(|_| STOP)?;
            drop(held);
            self.files.remove(0);
        }
        if self.databases.held.is_some() {
            controls()?;
            self.check()?;
            self.databases.clear_empty().map_err(|_| STOP)?;
        }
        if self.pending.held.is_some() {
            controls()?;
            self.check()?;
            self.pending.clear_empty().map_err(|_| STOP)?;
        }
        self.check()
    }
}

// The original Direct handoff exclusively owns its Windows receipts and
// pinned package. If it could not be issued, fixed database sets still
// require checked, nonrecursive cleanup. Never retry after either path fails.
pub(super) fn clear_initial(
    root: &Path,
    staged: Option<Stage>,
    #[cfg(windows)] handoff: Option<
        taomni_profile_locks::windows_private_files::pending_agent_restore::Direct,
    >,
    mut controls: impl FnMut() -> Result<()>,
) -> Result<()> {
    controls()?;
    let pending = root.join(PENDING_RESTORE_DIR);
    #[cfg(windows)]
    if let Some(direct) = handoff {
        drop(staged);
        super::pending_stage::clear_original(root, direct)?;
        return match Folder::absent(&pending) {
            Ok(true) => Ok(()),
            _ => Err(STOP.into()),
        };
    }
    if let Some(mut stage) = staged {
        stage.clear(&mut controls)?;
        controls()?;
        return stage.check();
    }
    // No fixed Agent set. Preserve existing mixed archive behavior.
    fs::remove_dir_all(pending).map_err(|error| error.to_string())
}
