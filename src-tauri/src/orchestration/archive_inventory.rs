//! One checked inventory for listing, complete extraction and selected extraction.
//! All names, including omitted members and implicit directories, share one
//! namespace. Store a component once per parent instead of copying all prefixes.
use super::*;
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Implicit,
    Directory,
    File,
}

struct Node {
    id: usize,
    spelling: String,
    role: Role,
}

#[derive(Default)]
struct Names(HashMap<(usize, String), Node>);

impl Names {
    fn insert(&mut self, path: &str, directory: bool) -> Result<(), OrchestrationError> {
        use std::collections::hash_map::Entry;
        let mut parent = 0;
        let mut parts = path.trim_end_matches('/').split('/').peekable();
        while let Some(part) = parts.next() {
            let role = if parts.peek().is_some() {
                Role::Implicit
            } else if directory {
                Role::Directory
            } else {
                Role::File
            };
            let next = self.0.len() + 1;
            // Compare decomposed keys only. The original spelling remains
            // authoritative for the preview, selector and output path.
            let key = part.nfd().flat_map(char::to_lowercase).nfd().collect();
            let node = match self.0.entry((parent, key)) {
                Entry::Vacant(slot) => slot.insert(Node {
                    id: next,
                    spelling: part.to_owned(),
                    role,
                }),
                Entry::Occupied(slot) => {
                    let node = slot.into_mut();
                    if node.spelling != part
                        || node.role == Role::File
                        || role == Role::File
                        || (role == Role::Directory && node.role == Role::Directory)
                    {
                        return Err(denied("orch.error.archiveSlipDenied"));
                    }
                    // A directory may be declared once after its children.
                    if role == Role::Directory {
                        node.role = Role::Directory;
                    }
                    node
                }
            };
            parent = node.id;
        }
        Ok(())
    }
}

// A directory suffix is not an alias for a file. Absence is the only spelling
// for a complete archive. Do not reinterpret an invalid or misspelled selector.
pub(super) fn selected_file(raw: &str) -> Result<&str, OrchestrationError> {
    if raw.ends_with('/') {
        return Err(invalid());
    }
    entry_path(raw)?;
    Ok(raw)
}

pub(in crate::orchestration) fn requested_member(
    params: &Value,
) -> Result<Option<&str>, OrchestrationError> {
    let fields = params.as_object().ok_or_else(invalid)?;
    if fields.keys().any(|key| {
        !matches!(
            key.as_str(),
            "action"
                | "archivePath"
                | "destDir"
                | "entryPath"
                | "expectedArchiveSha256"
                | "humanConfirmed"
                | "approvalId"
                | "worktreeRoot"
                | "rootDir"
                | "repoRoot"
        )
    }) {
        return Err(invalid());
    }
    fields
        .get("entryPath")
        .map(|entry| selected_file(entry.as_str().ok_or_else(invalid)?))
        .transpose()
}

pub(super) fn device(part: &str) -> bool {
    let base = part
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        base.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}

pub(super) struct Member {
    pub(super) name: String,
    pub(super) relative: PathBuf,
    pub(super) directory: bool,
    pub(super) bytes: u64,
}

pub(super) fn inspect(
    archive: &mut zip::ZipArchive<Cursor<Vec<u8>>>,
    vault_epoch: u64,
) -> Result<(Vec<Member>, u64), OrchestrationError> {
    let mut names = Names::default();
    let mut entries = Vec::with_capacity(archive.len());
    let mut total = 0u64;
    let mut filter = super::super::executor::EphemeralSecretFilter::new(vault_epoch, vec![]);
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|_| invalid())?;
        let name = entry.name().map_err(|_| invalid())?.into_owned();
        let relative = entry_path(&name)?;
        let directory = entry.is_dir();
        let bytes = entry.size();
        if entry.is_symlink()
            || entry.encrypted()
            || (directory && bytes != 0)
            || directory != name.ends_with('/')
        {
            return Err(denied("orch.error.archiveSlipDenied"));
        }
        if let Some(mode) = entry.unix_mode() {
            let kind = mode & 0o170000;
            if kind != 0 && kind != if directory { 0o040000 } else { 0o100000 } {
                return Err(denied("orch.error.archiveSlipDenied"));
            }
        }
        names.insert(&name, directory)?;
        filter.inspect_chunk(&name)?;
        total = total
            .checked_add(bytes)
            .filter(|n| bytes <= MAX_FILE_BYTES && *n <= MAX_ARCHIVE_BYTES)
            .ok_or_else(|| denied("orch.error.outputTooLarge"))?;
        entries.push(Member {
            name,
            relative,
            directory,
            bytes,
        });
    }
    Ok((entries, total))
}
