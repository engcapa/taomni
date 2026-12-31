//! No byte reads. The held identities and full change stamps stay inside
//! the selector. Time ordering is deliberately limited to millisecond precision.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Facts {
    size: u64,
    modified_ms: i64,
}

impl Facts {
    fn new(size: u64, modified_ms: i128) -> Result<Self> {
        // Non-negative, full decimal byte count and a 4-digit UTC year.
        if size > i64::MAX as u64 || !(0..=253402300799999).contains(&modified_ms) {
            return Err(denied());
        }
        Ok(Self {
            size,
            modified_ms: modified_ms as i64,
        })
    }
}

fn validate_root(profile: &Path, root: &Path) -> Result<()> {
    picker_input::validate_root(root, profile).map_err(|_| denied())?;
    let fold = |p: &Path| -> Result<PathBuf> {
        let p = picker_input::normalized(p).map_err(|_| denied())?;
        Ok(PathBuf::from(p.to_str().ok_or_else(denied)?.to_lowercase()))
    };
    if let Some(cache) = crate::resolved_cache_dir() {
        if fold(root)?.starts_with(fold(&cache.join("taomni"))?) {
            return Err(denied());
        }
    }
    Ok(())
}

pub(super) struct Snapshot {
    sealed: native::Seal,
    facts: [Facts; 2],
}

impl Snapshot {
    pub(super) fn capture(profile: &Path, root: &Path, names: &[String; 2]) -> Result<Self> {
        let (sealed, facts) = native::inspect(profile, root, names)?;
        Ok(Self { sealed, facts })
    }

    pub(super) fn sample(&self) -> bool {
        self.facts
            == [
                Facts {
                    size: 11,
                    modified_ms: 1704067200000,
                },
                Facts {
                    size: 20,
                    modified_ms: 1704153600000,
                },
            ]
    }

    pub(super) fn verify(&self, profile: &Path, root: &Path, names: &[String; 2]) -> Result<()> {
        let (current, facts) = native::inspect(profile, root, names)?;
        if self.facts != facts || !self.sealed.matches(current)? {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn project(&self, names: &[String; 2]) -> Value {
        projection(names, self.facts)
    }
}

fn projection(names: &[String; 2], facts: [Facts; 2]) -> Value {
    let [a, b] = facts;
    let compare = |order| match order {
        std::cmp::Ordering::Greater => "first",
        std::cmp::Ordering::Less => "second",
        std::cmp::Ordering::Equal => "equal",
    };
    let row = |i: usize| json!({"name":names[i],"sizeBytes":facts[i].size.to_string(),"modifiedAtMs":facts[i].modified_ms});
    json!({
        "files":[row(0),row(1)],
        "differenceBytes":a.size.abs_diff(b.size).to_string(),
        "larger":compare(a.size.cmp(&b.size)),
        "later":compare(a.modified_ms.cmp(&b.modified_ms))
    })
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod native {
    use super::*;
    use crate::viewer::paths::{ScopedRegularFileStat, ScopedRoot};

    pub(super) struct Seal {
        parent: ScopedRoot,
        leaves: [ScopedRegularFileStat; 2],
    }

    impl Seal {
        pub(super) fn matches(&self, current: Self) -> Result<bool> {
            Ok(self.leaves == current.leaves
                && self
                    .parent
                    .matches_exact_directory_unix(current.parent)
                    .map_err(|_| denied())?)
        }
    }

    fn pin(root: &Path) -> Result<ScopedRoot> {
        #[cfg(target_os = "macos")]
        use picker_input::local;
        #[cfg(target_os = "linux")]
        use picker_input::local_descriptor as local;
        ScopedRoot::new_checked_exact_unix(root, |f| local(f).is_ok()).map_err(|_| denied())
    }

    fn observe(root: &ScopedRoot, names: &[String; 2]) -> Result<[ScopedRegularFileStat; 2]> {
        let one = |i: usize| {
            root.stat_owned_leaf_exact_unix(&names[i])
                .map_err(|_| denied())
        };
        let first = one(0)?;
        let second = one(1)?;
        if first.same_file_as(&second) {
            return Err(denied());
        }
        Ok([first, second])
    }

    pub(super) fn inspect(
        profile: &Path,
        root: &Path,
        names: &[String; 2],
    ) -> Result<(Seal, [Facts; 2])> {
        let parent = pin(root)?;
        validate_root(profile, root)?;
        let leaves = observe(&parent, names)?;
        let row = |i: usize| Facts::new(leaves[i].size_bytes(), leaves[i].modified_at_unix_ms());
        let facts = [row(0)?, row(1)?];
        if observe(&parent, names)? != leaves
            || !parent
                .matches_exact_directory_unix(pin(root)?)
                .map_err(|_| denied())?
        {
            return Err(denied());
        }
        Ok((Seal { parent, leaves }, facts))
    }
}

#[cfg(any(windows, test))]
fn ordinary(attributes: u32) -> bool {
    // NORMAL, ARCHIVE, READONLY, COMPRESSED, NOT_CONTENT_INDEXED only.
    // Deny hidden/system, reparse, offline, encrypted and recall attributes.
    attributes != 0 && attributes & !(1 | 0x20 | 0x80 | 0x800 | 0x2000) == 0
}

#[cfg(any(windows, test))]
fn windows_volume(id: &str) -> Result<u32> {
    let mut parts = id.split(':');
    let parse = |s: Option<&str>| s.and_then(|v| v.parse::<u32>().ok()).ok_or_else(denied);
    let volume = parse(parts.next())?;
    let high = parse(parts.next())?;
    let low = parse(parts.next())?;
    if volume == 0 || (high == 0 && low == 0) || parts.next().is_some() {
        return Err(denied());
    }
    Ok(volume)
}

#[cfg(windows)]
mod native {
    use super::*;
    use crate::orchestration::{
        directory_identity::directory_handle_id, local_document::file_identity,
    };
    use std::{
        fs::{File, OpenOptions},
        os::windows::fs::{MetadataExt, OpenOptionsExt},
        time::{SystemTime, UNIX_EPOCH},
    };

    #[derive(PartialEq, Eq)]
    struct Stamp {
        id: String,
        attributes: u32,
        change: i64,
        size: u64,
        modified: SystemTime,
    }
    impl Stamp {
        fn read(file: &File) -> Result<Self> {
            let meta = file.metadata().map_err(|_| denied())?;
            if !meta.is_file() || !ordinary(meta.file_attributes()) {
                return Err(denied());
            }
            Ok(Self {
                id: file_identity(file).map_err(|_| denied())?,
                attributes: meta.file_attributes(),
                change: picker_input::change_time(file).map_err(|_| denied())?,
                size: meta.len(),
                modified: meta.modified().map_err(|_| denied())?,
            })
        }
        fn facts(&self) -> Result<Facts> {
            let age = self
                .modified
                .duration_since(UNIX_EPOCH)
                .map_err(|_| denied())?;
            Facts::new(
                self.size,
                i128::try_from(age.as_millis()).map_err(|_| denied())?,
            )
        }
    }

    pub(super) struct Seal {
        parents: Vec<String>,
        // Retain only attribute handles with full sharing. Do not keep a
        // write/delete lock while the owner reviews or views the result.
        files: [File; 2],
        stamps: [Stamp; 2],
    }
    impl Seal {
        pub(super) fn matches(&self, current: Self) -> Result<bool> {
            Ok(self.parents == current.parents
                && self.stamps == current.stamps
                && self.stamps == [Stamp::read(&self.files[0])?, Stamp::read(&self.files[1])?])
        }
    }

    fn open(path: &Path) -> Result<File> {
        let before = path.symlink_metadata().map_err(|_| denied())?;
        if !before.is_file() || !ordinary(before.file_attributes()) {
            return Err(denied());
        }
        let file = OpenOptions::new()
            .access_mode(0x80) // FILE_READ_ATTRIBUTES, never data
            .share_mode(7)
            .custom_flags(0x0020_0000 | 0x0010_0000) // OPEN_REPARSE_POINT | OPEN_NO_RECALL
            .open(path)
            .map_err(|_| denied())?;
        let after = file.metadata().map_err(|_| denied())?;
        if !after.is_file() || !ordinary(after.file_attributes()) {
            return Err(denied());
        }
        Ok(file)
    }

    pub(super) fn inspect(
        profile: &Path,
        root: &Path,
        names: &[String; 2],
    ) -> Result<(Seal, [Facts; 2])> {
        // Reject remote drive prefixes before any metadata lookup. No
        // reparse components. Keep directory pins only for this inspection.
        let pins = picker_input::metadata_parent_pins(root).map_err(|_| denied())?;
        validate_root(profile, root)?;
        let parents = pins
            .iter()
            .map(|f| directory_handle_id(f).map_err(|_| denied()))
            .collect::<Result<Vec<_>>>()?;
        let volume = windows_volume(parents.last().ok_or_else(denied)?)?;
        for id in &parents {
            if windows_volume(id)? != volume {
                return Err(denied());
            }
        }
        let paths = [root.join(&names[0]), root.join(&names[1])];
        let files = [open(&paths[0])?, open(&paths[1])?];
        let stamps = [Stamp::read(&files[0])?, Stamp::read(&files[1])?];
        if stamps[0].id == stamps[1].id {
            return Err(denied());
        }
        for i in 0..2 {
            if windows_volume(&stamps[i].id)? != volume
                || Stamp::read(&open(&paths[i])?)? != stamps[i]
                || Stamp::read(&files[i])? != stamps[i]
            {
                return Err(denied());
            }
        }
        let facts = [stamps[0].facts()?, stamps[1].facts()?];
        Ok((
            Seal {
                parents,
                files,
                stamps,
            },
            facts,
        ))
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod native {
    use super::*;
    pub(super) struct Seal;
    impl Seal {
        pub(super) fn matches(&self, _current: Self) -> Result<bool> {
            Err(denied())
        }
    }
    pub(super) fn inspect(
        _profile: &Path,
        _root: &Path,
        _names: &[String; 2],
    ) -> Result<(Seal, [Facts; 2])> {
        Err(denied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r1496_pair_keeps_large_decimal_byte_counts_and_empty_files_exact() {
        let facts = [
            Facts::new(i64::MAX as u64, 253402300799999).unwrap(),
            Facts::new(0, 0).unwrap(),
        ];
        let value = projection(&SAMPLE.map(str::to_owned), facts);
        assert_eq!(value["differenceBytes"], "9223372036854775807");
        assert_eq!(value["larger"], "first");
        assert_eq!(value["later"], "first");
        assert_eq!(value["files"][1]["sizeBytes"], "0");
        assert!(Facts::new(u64::MAX, 0).is_err());
        assert!(Facts::new(0, -1).is_err());
        assert!(Facts::new(0, 253402300800000).is_err());
    }

    #[test]
    fn r1496_pair_equal_facts_make_no_claim_about_contents_or_digests() {
        let facts = [Facts::new(2026, 9).unwrap(); 2];
        let value = projection(&SAMPLE.map(str::to_owned), facts);
        assert_eq!(
            value,
            json!({
                "files":[{"name":"alpha.csv","sizeBytes":"2026","modifiedAtMs":9},
                    {"name":"beta.csv","sizeBytes":"2026","modifiedAtMs":9}],
                "differenceBytes":"0","larger":"equal","later":"equal"
            })
        );
    }

    #[test]
    fn r1496_pair_disallows_nonlocal_windows_attributes_and_ambiguous_ids() {
        for good in [1, 0x20, 0x21, 0x80, 0x820, 0x2020] {
            assert!(ordinary(good));
        }
        for flag in [2, 4, 0x10, 0x40, 0x400, 0x1000, 0x4000, 0x40000, 0x400000] {
            assert!(!ordinary(0x20 | flag));
        }
        for id in ["", "0:1:9", "1:0:0", "1:2", "1:-2:3", "1:2:3:4"] {
            assert!(windows_volume(id).is_err());
        }
        assert_eq!(windows_volume("8:0:1").unwrap(), 8);
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn r1496_pair_directory_locality_must_hold_at_every_component() {
        use crate::viewer::paths::ScopedRoot;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let n = root.components().count();
        for stop in 0..n {
            let count = std::cell::Cell::new(0);
            let pin = ScopedRoot::new_checked_exact_unix(&root, |_| {
                let current = count.get();
                count.set(current + 1);
                current != stop
            });
            assert!(pin.is_err());
            assert_eq!(count.get(), stop + 1);
        }
    }
}
