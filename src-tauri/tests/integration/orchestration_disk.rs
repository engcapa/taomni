//! Four metadata-only observations under a disposable Linux profile.
//! Fixed attribution order: repository, service data, then worktrees.
//! Never dereference links or include file names in a measurement.
use rustix::fs::{Dir, Mode, OFlags, open, openat};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::File,
    io::{self, Error, ErrorKind},
    os::unix::fs::MetadataExt,
    path::Path,
    time::Instant,
};

const MAX_ENTRIES: usize = 200_000;
const MAX_DEPTH: usize = 48;
const DIRECTORY: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW);

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Area {
    inodes: u64,
    regular_files: u64,
    duplicate_links: u64,
    symlinks: u64,
    // Only the worktree area reports these as <run>/<dispatch>.
    #[serde(skip)]
    second_level_directories: u64,
    logical_bytes: i64,
    allocated_bytes: i64,
}

#[derive(Default)]
struct Walk {
    count: usize,
    seen: HashSet<(u64, u64)>,
}

impl Walk {
    fn area(&mut self, path: &Path, optional: bool) -> io::Result<Area> {
        let root = match open(path, DIRECTORY, Mode::empty()) {
            Ok(fd) => File::from(fd),
            Err(rustix::io::Errno::NOENT) if optional => return Ok(Area::default()),
            Err(error) => return Err(error.into()),
        };
        let mut area = Area::default();
        self.visit(&root, root.metadata()?.dev(), 0, &mut area)?;
        Ok(area)
    }

    fn visit(&mut self, file: &File, device: u64, depth: usize, area: &mut Area) -> io::Result<()> {
        self.count += 1;
        if self.count > MAX_ENTRIES || depth > MAX_DEPTH {
            return Err(Error::other("disk observation exceeds bounds"));
        }
        let stat = file.metadata()?;
        if stat.dev() != device {
            return Err(Error::other("cross-device benchmark entry"));
        }
        if !self.seen.insert((stat.dev(), stat.ino())) {
            if stat.is_dir() {
                return Err(Error::other("repeated benchmark directory"));
            }
            area.duplicate_links += 1;
            return Ok(());
        }
        area.inodes += 1;
        area.allocated_bytes = add(area.allocated_bytes, stat.blocks(), 512)?;
        if stat.is_file() {
            area.regular_files += 1;
            area.logical_bytes = add(area.logical_bytes, stat.len(), 1)?;
        } else if stat.is_symlink() {
            area.symlinks += 1;
        } else if stat.is_dir() {
            if depth == 2 {
                area.second_level_directories += 1;
            }
            // Reopen only the pinned directory. O_PATH below also handles
            // sockets and pipes without connecting to them or reading data.
            let dir = openat(file, ".", DIRECTORY, Mode::empty())?;
            for item in Dir::read_from(&dir)? {
                let item = item?;
                let name = item.file_name();
                if matches!(name.to_bytes(), b"." | b"..") {
                    continue;
                }
                let flags = OFlags::PATH | OFlags::CLOEXEC | OFlags::NOFOLLOW;
                let entry = File::from(openat(&dir, name, flags, Mode::empty())?);
                self.visit(&entry, device, depth + 1, area)?;
            }
        }
        Ok(())
    }
}

// The consumer requires exact integer byte counts. Reserve enough range
// for the sum of all three areas and signed changes from the first sample.
fn add(total: i64, units: u64, size: u64) -> io::Result<i64> {
    units
        .checked_mul(size)
        .and_then(|n| n.checked_add(total as u64))
        .filter(|n| *n <= ((1u64 << 53) - 1) / 3)
        .map(|n| n as i64)
        .ok_or_else(|| {
            Error::new(
                ErrorKind::InvalidData,
                "disk byte count outside exact range",
            )
        })
}

pub(super) struct Sampler<'a> {
    repo: &'a Path,
    data: &'a Path,
    trees: &'a Path,
    workers: usize,
    baseline: Option<(i64, i64)>,
    rows: Vec<Value>,
}

impl<'a> Sampler<'a> {
    pub(super) fn new(repo: &'a Path, data: &'a Path, trees: &'a Path, workers: usize) -> Self {
        Self {
            repo,
            data,
            trees,
            workers,
            baseline: None,
            rows: Vec::new(),
        }
    }

    pub(super) fn observe(&mut self, phase: &str) -> io::Result<()> {
        let time = Instant::now();
        let mut walk = Walk::default();
        let repository = walk.area(self.repo, false)?;
        let profile = walk.area(self.data, false)?;
        let worktrees = walk.area(self.trees, true)?;
        let logical = repository.logical_bytes + profile.logical_bytes + worktrees.logical_bytes;
        let allocated =
            repository.allocated_bytes + profile.allocated_bytes + worktrees.allocated_bytes;
        let (base_logical, base_allocated) = *self.baseline.get_or_insert((logical, allocated));
        self.rows.push(json!({
            "phase": phase, "workers": self.workers,
            "walkUs": time.elapsed().as_nanos().div_ceil(1000),
            "checkouts": worktrees.second_level_directories,
            "repository": repository, "profile": profile, "worktrees": worktrees,
            "logicalDeltaBytes": logical - base_logical,
            "allocatedDeltaBytes": allocated - base_allocated,
        }));
        Ok(())
    }

    pub(super) fn finish(self) -> Vec<Value> {
        assert_eq!(self.rows.len(), 4);
        self.rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn accounts_for_distinct_files_without_following_links_or_exposing_names() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        let profile = root.path().join("profile");
        let trees = root.path().join("trees");
        fs::create_dir(&repo).unwrap();
        fs::create_dir(&profile).unwrap();
        fs::write(repo.join("private-filename"), b"shared").unwrap();
        fs::write(profile.join("database"), b"row").unwrap();
        let mut disk = Sampler::new(&repo, &profile, &trees, 1);
        disk.observe("baseline").unwrap();
        fs::create_dir_all(trees.join("run/dispatch")).unwrap();
        fs::hard_link(repo.join("private-filename"), trees.join("alias")).unwrap();
        symlink(&repo, trees.join("foreign-link")).unwrap();
        symlink(&trees, trees.join("loop")).unwrap();
        fs::write(trees.join("run/dispatch/file"), b"abcdefgh").unwrap();
        disk.observe("blocked").unwrap();
        fs::remove_dir_all(&trees).unwrap();
        disk.observe("settled").unwrap();
        fs::write(profile.join("database"), b"x").unwrap();
        disk.observe("reopened").unwrap();

        let rows = disk.finish();
        assert_eq!(rows[0]["worktrees"]["inodes"], 0);
        assert_eq!(rows[1]["worktrees"]["duplicateLinks"], 1);
        assert_eq!(rows[1]["worktrees"]["symlinks"], 2);
        assert_eq!(rows[1]["worktrees"]["regularFiles"], 1);
        assert_eq!(rows[1]["checkouts"], 1);
        assert_eq!(rows[2]["checkouts"], 0);
        assert_eq!(rows[1]["logicalDeltaBytes"], 8);
        assert_eq!(rows[2]["logicalDeltaBytes"], 0);
        assert_eq!(rows[3]["logicalDeltaBytes"], -2);
        let bytes = serde_json::to_string(&rows).unwrap();
        assert!(!bytes.contains("private-filename") && !bytes.contains("abcdefgh"));
        assert!(!bytes.contains(root.path().to_str().unwrap()));
    }

    #[test]
    fn refuses_repeated_directories_links_at_roots_and_out_of_range_samples() {
        let root = tempfile::tempdir().unwrap();
        let mut walk = Walk::default();
        walk.area(root.path(), false).unwrap();
        assert!(walk.area(root.path(), false).is_err());
        let link = root.path().join("alias");
        symlink(root.path(), &link).unwrap();
        assert!(Walk::default().area(&link, true).is_err());
        assert!(
            Walk::default()
                .area(&root.path().join("missing"), false)
                .is_err()
        );
        assert!(add(0, u64::MAX, 512).is_err());
        assert!(add(0, 1 << 53, 1).is_err());
        let mut full = Walk {
            count: MAX_ENTRIES,
            ..Walk::default()
        };
        assert!(full.area(root.path(), false).is_err());
        let file = File::open(root.path()).unwrap();
        let dev = file.metadata().unwrap().dev();
        let invalid = |depth, device| {
            Walk::default()
                .visit(&file, device, depth, &mut Area::default())
                .is_err()
        };
        assert!(invalid(MAX_DEPTH + 1, dev));
        assert!(invalid(0, dev ^ 1));
    }
}
