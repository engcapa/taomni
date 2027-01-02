//! An active journal stays forbidden to all ordinary ACL migration modes.
//! The separate journal review pins the original private control
//! files and stable state lock without joining or creating a profile.
use super::*;
use crate::committed_journal::Observed;
use crate::committed_journal::{
    CONTROL_LIMIT, STATE_LIMIT, parse, parse_closed, parse_uncommitted,
};
use std::io::{Read, Seek};
use zeroize::Zeroizing;

pub(super) const PROFILE_STATE: &str = ".profile-state.json";
const STATE_LOCK: &str = "profile-state.lock";
const LOCKS: &str = ".profile-locks";
const MODE: &str = ".mobile-mode.lock";
const MIGRATION: &str = "migration";
const TRANSACTION: &str = "mfa-transaction.json";

pub(super) fn size(file: &File) -> io::Result<u64> {
    let info = file_info(file, false)?;
    Ok(u64::from(info.file_size_high) << 32 | u64::from(info.file_size_low))
}

pub(super) fn document(file: &File, limit: usize) -> io::Result<Zeroizing<Vec<u8>>> {
    let bytes = size(file)?;
    if bytes == 0 || bytes > limit as u64 {
        return Err(unsafe_object());
    }
    let mut raw = Zeroizing::new(Vec::with_capacity(bytes as usize));
    let mut source = file;
    source.rewind()?;
    source.take(bytes + 1).read_to_end(&mut raw)?;
    if raw.len() as u64 != bytes {
        return Err(unsafe_object());
    }
    Ok(raw)
}

// Stream only names authorized by the original private controls. No
// SQLite connection, sidecar creation or temporary payload is necessary.
pub(super) fn verify_hash(
    file: &File,
    expected: &str,
    left: &mut u64,
    primary: bool,
) -> io::Result<()> {
    if hash_file(file, left, primary)? != expected {
        return Err(unsafe_object());
    }
    Ok(())
}

pub(super) fn hash_file(file: &File, left: &mut u64, primary: bool) -> io::Result<String> {
    let bytes = size(file)?;
    if primary && bytes == 0 {
        return Err(unsafe_object());
    }
    *left = left.checked_sub(bytes).ok_or_else(unsafe_object)?;
    let mut source = file;
    source.rewind()?;
    let mut hash = Sha256::new();
    let mut buffer = Zeroizing::new(vec![0u8; 65536]);
    let mut total = 0u64;
    loop {
        let n = source.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total = total
            .checked_add(n as u64)
            .filter(|v| *v <= bytes)
            .ok_or_else(unsafe_object)?;
        hash.update(&buffer[..n]);
    }
    if total != bytes {
        return Err(unsafe_object());
    }
    Ok(hex::encode(hash.finalize()))
}

pub(super) fn item<'a>(entries: &'a Entries, name: &str) -> io::Result<&'a File> {
    entries
        .get(name)
        .and_then(Option::as_ref)
        .map(|e| &e.file)
        .ok_or_else(unsafe_object)
}

pub(super) fn exact(path: &Path, names: impl IntoIterator<Item = String>) -> io::Result<()> {
    let mut allowed = names.into_iter().collect::<BTreeSet<_>>();
    for entry in std::fs::read_dir(path)? {
        let name = entry?
            .file_name()
            .into_string()
            .map_err(|_| unsafe_object())?;
        if !allowed.remove(&name) {
            return Err(unsafe_object());
        }
    }
    if !allowed.is_empty() {
        return Err(unsafe_object());
    }
    Ok(())
}

pub(super) fn note(
    target: &Folder,
    owner: &Owner,
    name: &str,
    volume: u32,
    out: &mut Vec<u8>,
) -> io::Result<()> {
    target.verify(&owner.profile.pin.dir.identity)?;
    same_volume(target, name, volume)?;
    append_entry(out, name, Some(&target.proof));
    stamp(out, &target.pin.dir.handle)
}

pub(super) fn records(
    root: &Root,
    files: &Entries,
    volume: u32,
    out: &mut Vec<u8>,
) -> io::Result<()> {
    check_entries(root, files, Role::Private)?;
    for (name, saved) in files {
        append_entry(out, name, saved.as_ref().map(|e| &e.proof));
        if let Some(entry) = saved {
            if named(&entry.file, false, name)?.volume_serial_number != volume {
                return Err(unsafe_object());
            }
            stamp(out, &entry.file)?;
        }
    }
    Ok(())
}

pub(super) struct Region {
    pub path: PathBuf,
    pub folder: Folder,
    pub entries: Entries,
}

impl Region {
    pub(super) fn open(
        path: PathBuf,
        names: impl IntoIterator<Item = &'static str>,
        volume: u32,
    ) -> io::Result<Self> {
        let folder = Folder::pin(&path, Role::Private, false)?;
        let name = path
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or_else(unsafe_object)?;
        same_volume(&folder, name, volume)?;
        let entries = inspect(&folder.pin, Role::Private, names)?;
        Ok(Self {
            path,
            folder,
            entries,
        })
    }

    pub(super) fn check(&self, base: &Profile, out: &mut Vec<u8>) -> io::Result<()> {
        self.record(&base.owner, base.volume, out)
    }

    fn record(&self, owner: &Owner, volume: u32, out: &mut Vec<u8>) -> io::Result<()> {
        let name = self
            .path
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or_else(unsafe_object)?;
        note(&self.folder, owner, name, volume, out)?;
        records(&self.folder.pin, &self.entries, volume, out)
    }
}

#[path = "windows_unattributed.rs"]
pub(super) mod unattributed;

// Keep the exact same lock set for journal reviews and the separate
// metadata inventory. Pins alone cannot construct a journal or a plan.
struct Pins {
    owner: Owner,
    volume: u32,
    locks: Region,
    migration: Option<Region>,
    controls: Entries,
}

impl Pins {
    fn open(path: &Path, inputs: bool) -> io::Result<Self> {
        let owner = Owner::open(path)?;
        let root = &owner.profile.pin;
        let volume = identified(&root.dir.handle, true)?.volume_serial_number;
        let required = [
            PROFILE_USE,
            MODE,
            OPERATION,
            PROFILE_STATE,
            WRITER,
            MEMBERS[0],
        ];
        let names = [
            PROFILE_USE,
            MODE,
            OPERATION,
            PROFILE_STATE,
            JOURNAL,
            INTENT,
            "vault.db",
        ]
        .into_iter()
        .chain(PROFILE_FILES)
        .chain(SESSION)
        .chain(NOTES)
        .chain(["vault.db-wal", "vault.db-shm", "vault.db-journal"]);
        let controls = if inputs {
            families::pin_files(root, names, volume)?
        } else {
            inspect(root, Role::Private, names)?
        };
        for name in required.into_iter().chain(DESKTOP) {
            item(&controls, name)?;
        }
        if size(item(&controls, MEMBERS[0])?)? == 0 {
            return Err(unsafe_object());
        }
        let locks = Region::open(
            path.join(LOCKS),
            [STATE_LOCK, "vault-operations.lock"],
            volume,
        )?;
        item(&locks.entries, STATE_LOCK)?;
        let dir = path.join(MIGRATION);
        let migration = present(&dir)?
            .then(|| Region::open(dir, [TRANSACTION], volume))
            .transpose()?;
        if migration
            .as_ref()
            .is_some_and(|m| m.entries[TRANSACTION].is_some())
        {
            return Err(unsafe_object());
        }
        Ok(Self {
            owner,
            volume,
            locks,
            migration,
            controls,
        })
    }
}

pub(super) struct Profile {
    pub owner: Owner,
    pub volume: u32,
    path: PathBuf,
    locks: Region,
    migration: Option<Region>,
    pub(super) controls: Entries,
    stage: Stage,
    inputs: bool,
    documents: [Option<[u8; 32]>; 3],
}

impl Profile {
    pub(super) fn retained(&self) -> bool {
        self.documents[2].is_none()
    }

    pub(super) fn open(
        path: &Path,
        stage: Stage,
        inputs: bool,
        retained: Option<&[u8]>,
    ) -> io::Result<(Self, Plan)> {
        if inputs && !stage.before_commit() {
            return Err(unsafe_object());
        }
        let Pins {
            owner,
            volume,
            locks,
            migration,
            controls,
        } = Pins::open(path, inputs)?;
        let root = &owner.profile.pin;
        // Bind the exact bytes as well as the SID, logon, ownership,
        // volume, file IDs and metadata. Reading the JSON grants no path.
        let mut initial = Vec::new();
        input_guards::record_active(root, &controls, volume, inputs, None, &mut initial)?;
        let state = document(item(&controls, PROFILE_STATE)?, STATE_LIMIT)?;
        let journal = if let Some(bytes) = retained {
            let Stage::Closed(expected) = stage else {
                return Err(unsafe_object());
            };
            if bytes.is_empty()
                || bytes.len() > CONTROL_LIMIT
                || !crate::committed_journal::retained::eligible(
                    &expected,
                    &Sha256::digest(bytes).into(),
                    controls[JOURNAL].is_some(),
                    controls[INTENT].is_some(),
                    present(&path.join(STAGED))?,
                )
            {
                return Err(unsafe_object());
            }
            Zeroizing::new(bytes.to_vec())
        } else {
            document(item(&controls, JOURNAL)?, CONTROL_LIMIT)?
        };
        let exact_journal: [u8; 32] = Sha256::digest(journal.as_slice()).into();
        let (plan, intent_digest) =
            if let Stage::Closed(expected) | Stage::Remaining(expected) = stage {
                if expected != exact_journal
                    || controls[INTENT].is_some()
                    || present(&path.join(STAGED))? != matches!(stage, Stage::Remaining(_))
                {
                    return Err(unsafe_object());
                }
                let plan = parse_closed(path, &state, &journal).ok_or_else(unsafe_object)?;
                for primary in [MEMBERS[0], SESSION[0], NOTES[0]] {
                    if plan.numbered.values().any(|v| v.name == primary)
                        && size(item(&controls, primary)?)? == 0
                    {
                        return Err(unsafe_object());
                    }
                }
                (plan, None)
            } else {
                let intent = document(item(&controls, INTENT)?, CONTROL_LIMIT)?;
                let plan = if stage.before_commit() {
                    parse_uncommitted(path, &state, &intent, &journal)
                } else {
                    parse(path, &state, &intent, &journal)
                }
                .ok_or_else(unsafe_object)?;
                (plan, Some(Sha256::digest(intent.as_slice()).into()))
            };
        let mut fresh = Vec::new();
        input_guards::record_active(root, &controls, volume, inputs, None, &mut fresh)?;
        if fresh != initial {
            return Err(unsafe_object());
        }
        let documents = [
            Some(Sha256::digest(state.as_slice()).into()),
            intent_digest,
            retained.is_none().then_some(exact_journal),
        ];
        let result = Self {
            owner,
            volume,
            path: path.to_owned(),
            locks,
            migration,
            controls,
            stage,
            inputs,
            documents,
        };
        result.check()?;
        Ok((result, plan))
    }

    /// The controls include exclusive handles to the local SQLite families.
    /// Re-read them inside the same byte budget as the other copies.
    pub(super) fn verify_active(
        &self,
        plan: &Plan,
        left: &mut u64,
    ) -> io::Result<Option<ReplacementProgress>> {
        if !self.stage.before_commit() {
            return Ok(None);
        }
        if self.stage == Stage::Replaced {
            let progress = plan
                .replacement_progress(|name| {
                    Some(match self.controls.get(name)? {
                        None => Observed::Absent,
                        Some(entry) => Observed::File {
                            bytes: size(&entry.file).ok()?,
                            sha256: hash_file(&entry.file, left, name.ends_with(".db")).ok()?,
                        },
                    })
                })
                .ok_or_else(unsafe_object)?;
            return Ok(Some(progress));
        }
        plan.matching_active(|name, expected| match (self.controls.get(name), expected) {
            (Some(None), None) => true,
            (Some(Some(entry)), Some(sha)) => {
                verify_hash(&entry.file, sha, left, name.ends_with(".db")).is_ok()
            }
            _ => false,
        })
        .ok_or_else(unsafe_object)?;
        Ok(None)
    }

    pub(super) fn check(&self) -> io::Result<Vec<u8>> {
        self.check_excluding(None)
    }

    pub(super) fn check_excluding(&self, changed: Option<InputMember>) -> io::Result<Vec<u8>> {
        self.owner.check()?;
        let mut out = if matches!(self.stage, Stage::Remaining(_)) {
            if self.controls[INTENT].is_some() || !present(&self.path.join(STAGED))? {
                return Err(unsafe_object());
            }
            b"taomni.agent.staged-remainder-journal.v1\0".to_vec()
        } else if matches!(self.stage, Stage::Closed(_)) {
            if self.controls[INTENT].is_some() || present(&self.path.join(STAGED))? {
                return Err(unsafe_object());
            }
            if self.retained() {
                if changed.is_some()
                    || self.controls[JOURNAL].is_some()
                    || present(&self.path.join(JOURNAL))?
                {
                    return Err(unsafe_object());
                }
                b"taomni.agent.retained-read-only.v1\0".to_vec()
            } else {
                b"taomni.agent.after-cleanup-journal.v1\0".to_vec()
            }
        } else if self.stage == Stage::Replaced {
            b"taomni.agent.uncommitted-replaced-journal.v1\0".to_vec()
        } else if self.stage == Stage::Uncommitted {
            b"taomni.agent.uncommitted-matching-journal.v1\0".to_vec()
        } else {
            b"taomni.agent.committed-journal.v1\0".to_vec()
        };
        append_entry(&mut out, ".", Some(&self.owner.profile.proof));
        stamp(&mut out, &self.owner.profile.pin.dir.handle)?;
        out.extend_from_slice(&(self.owner.ancestors.len() as u64).to_le_bytes());
        out.extend_from_slice(&self.owner.ancestors);
        input_guards::record_active(
            &self.owner.profile.pin,
            &self.controls,
            self.volume,
            self.inputs,
            changed,
            &mut out,
        )?;
        self.locks.check(self, &mut out)?;
        if present(&self.path.join(MIGRATION))? != self.migration.is_some() {
            return Err(unsafe_object());
        }
        if let Some(folder) = &self.migration {
            folder.check(self, &mut out)?;
        }
        // Bind the contents even if the old metadata survives a duplicate
        // handle or an interrupted replacement. Reject in-place edits too.
        for ((key, limit), digest) in [
            (PROFILE_STATE, STATE_LIMIT),
            (INTENT, CONTROL_LIMIT),
            (JOURNAL, CONTROL_LIMIT),
        ]
        .into_iter()
        .zip(&self.documents)
        {
            let Some(digest) = digest else {
                if key == JOURNAL && matches!(self.stage, Stage::Closed(_)) && self.retained() {
                    continue;
                }
                if key != INTENT
                    || !matches!(self.stage, Stage::Closed(_) | Stage::Remaining(_))
                    || self.controls[INTENT].is_some()
                {
                    return Err(unsafe_object());
                }
                continue;
            };
            let raw = document(item(&self.controls, key)?, limit)?;
            let observed: [u8; 32] = Sha256::digest(raw.as_slice()).into();
            if &observed != digest {
                return Err(unsafe_object());
            }
            out.extend_from_slice(digest);
        }
        Ok(out)
    }
}
