//! Reconstruct Git's file modes and byte ordering without invoking a Git
//! process, filters or index. SHA-1 is solely the existing Git object ID
//! format. The owner's independent SHA-256 evidence remains mandatory.
use super::*;
use sha1::Sha1;
use std::collections::BTreeMap;

pub(super) type Oid = [u8; 20];

pub(super) fn blob(size: u64) -> Sha1 {
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {size}\0"));
    hasher
}

#[derive(Default)]
pub(super) struct Tree {
    members: BTreeMap<String, (&'static str, Oid)>,
}

impl Tree {
    pub fn insert(&mut self, name: &str, mode: u32, directory: bool, id: Oid) -> Result<()> {
        let (key, kind) = if directory {
            // A directory "a" sorts after "a.c" and before "a0".
            (format!("{name}/"), "40000")
        } else if mode & 0o100 != 0 {
            (name.to_owned(), "100755")
        } else {
            (name.to_owned(), "100644")
        };
        if self.members.insert(key, (kind, id)).is_some() {
            return Err(Issue::Identity);
        }
        Ok(())
    }

    pub fn finish(self, root: bool) -> Option<Oid> {
        if self.members.is_empty() && !root {
            return None;
        }
        let mut data = Vec::<u8>::new();
        for (key, (mode, id)) in self.members {
            data.extend_from_slice(mode.as_bytes());
            data.push(b' ');
            data.extend_from_slice(key.trim_end_matches('/').as_bytes());
            data.push(0);
            data.extend_from_slice(&id);
        }
        let mut digest = Sha1::new();
        digest.update(format!("tree {}\0", data.len()));
        digest.update(data);
        Some(digest.finalize().into())
    }
}

// A direct loose or packed reference is evidence of an ID only. This
// does not open object data, resolve symbolic refs or promise recovery.
impl Probe {
    pub fn artifact(&self, reference: &str, expected: &str) -> Result<String> {
        let parts = reference
            .strip_prefix("refs/taomni/artifacts/")
            .and_then(|path| path.split_once('/'))
            .ok_or(Issue::Unsupported)?;
        if !oid(expected)
            || [parts.0, parts.1].iter().any(|v| {
                v.is_empty()
                    || matches!(*v, "." | "..")
                    || v.ends_with(".lock")
                    || v.contains(['/', '\\'])
                    || v.chars().any(char::is_control)
            })
        {
            return Err(Issue::Unsupported);
        }
        let capture = || -> Result<_> {
            idle(&self.common, "packed-refs.lock")?;
            let packed = regular(&self.common, "packed-refs")?;
            let root = stamp(&self.common, true)?.0;
            let mut path = Vec::new();
            let mut remaining = 2048usize;
            let mut parent = self.common.try_clone().map_err(|_| Issue::Identity)?;
            for name in ["refs", "taomni", "artifacts", parts.0] {
                exact_spelling(&parent, name, &mut remaining)?;
                idle(&parent, &format!("{name}.lock"))?;
                let Some(dir) = subdir(&parent, name)? else {
                    return Ok((path, None, packed));
                };
                let mark = stamp(&dir, true)?;
                if mark.0 != root {
                    return Err(Issue::Identity);
                }
                path.push(mark);
                parent = dir;
            }
            exact_spelling(&parent, parts.1, &mut remaining)?;
            idle(&parent, &format!("{}.lock", parts.1))?;
            let loose = regular(&parent, parts.1)?;
            if loose.is_some_and(|s| s.0 != root) {
                return Err(Issue::Identity);
            }
            Ok((path, loose, packed))
        };
        let before = capture()?;
        if before.2.is_some() {
            let raw = read(
                &self.common,
                Path::new("packed-refs"),
                super::super::PACKED_LIMIT,
            )
            .map_err(|_| Issue::Linkage)?;
            if !packed_owner(&raw, reference, expected)? && before.1.is_none() {
                return Err(Issue::Linkage);
            }
        }
        if exact_ref(&self.common, reference).map_err(|_| Issue::Linkage)? != expected
            || capture()? != before
        {
            return Err(Issue::Identity);
        }
        hash(&(reference, expected, before))
    }
}

pub(super) fn exact_spelling(parent: &File, label: &str, remaining: &mut usize) -> Result<()> {
    for item in Dir::read_from(parent).map_err(|_| Issue::Linkage)? {
        let item = item.map_err(|_| Issue::Linkage)?;
        let name = item.file_name().to_bytes();
        if matches!(name, b"." | b"..") {
            continue;
        }
        *remaining = remaining.checked_sub(1).ok_or(Issue::Limit)?;
        if name.eq_ignore_ascii_case(label.as_bytes()) && name != label.as_bytes() {
            return Err(Issue::Conflict);
        }
    }
    Ok(())
}

fn packed_owner(raw: &str, target: &str, expected: &str) -> Result<bool> {
    if !raw.is_empty() && !raw.ends_with('\n') || raw.contains(['\0', '\r']) {
        return Err(Issue::Linkage);
    }
    let mut found = false;
    let mut peelable = false;
    let key = target.to_ascii_lowercase();
    for (pos, line) in raw.lines().enumerate() {
        if pos >= 8192 {
            return Err(Issue::Limit);
        }
        if pos == 0 && line.starts_with("# pack-refs with:") {
            continue;
        }
        if let Some(peel) = line.strip_prefix('^') {
            if !peelable || !oid(peel) {
                return Err(Issue::Linkage);
            }
            peelable = false;
            continue;
        }
        let (value, name) = line.split_once(' ').ok_or(Issue::Linkage)?;
        if !oid(value) || !name.starts_with("refs/") || name.contains(char::is_whitespace) {
            return Err(Issue::Linkage);
        }
        peelable = !name.starts_with("refs/heads/") && name != target;
        let lowered = name.to_ascii_lowercase();
        if lowered == key {
            if name != target || found || value != expected {
                return Err(Issue::Conflict);
            }
            found = true;
        } else if lowered
            .strip_prefix(&key)
            .is_some_and(|s| s.starts_with('/'))
            || key
                .strip_prefix(&lowered)
                .is_some_and(|s| s.starts_with('/'))
        {
            return Err(Issue::Conflict);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r666_git_tree_serialization_orders_directory_suffixes_and_hashes_raw_bytes_and_owner_modes()
    {
        let object = |data: &[u8]| -> Oid {
            let mut h = blob(data.len() as u64);
            h.update(data);
            h.finalize().into()
        };
        let mut child = Tree::default();
        child
            .insert("说明", 0o600, false, object(b"\0A\r\n"))
            .unwrap();
        let mut root = Tree::default();
        root.insert("a0", 0o700, false, object(b"go")).unwrap();
        root.insert("a", 0o700, true, child.finish(false).unwrap())
            .unwrap();
        root.insert("a.c", 0o655, false, object(b"")).unwrap();
        assert_eq!(
            hex::encode(root.finish(true).unwrap()),
            "213d6584567618529822ecaded1baf0b9a888a1e"
        );
        assert_eq!(Tree::default().finish(false), None);
        assert_eq!(
            hex::encode(Tree::default().finish(true).unwrap()),
            "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
        );
    }

    #[test]
    fn r666_packed_references_require_one_unpeeled_original_spelling_and_object() {
        let target = "refs/taomni/artifacts/T-1/d-1";
        let expected = "b".repeat(40);
        let line = format!("{expected} {target}\n");
        assert_eq!(packed_owner(&line, target, &expected), Ok(true));
        assert_eq!(packed_owner("", target, &expected), Ok(false));
        for invalid in [
            line.repeat(2),
            line.to_lowercase(),
            line.replace("T-1", "T-1/d-1/sub"),
            line.replace(&expected, &"a".repeat(40)),
            line.trim_end().into(),
            format!("{line}^{expected}\n"),
            format!("{line}{expected} refs/taomni/artifacts/T-1\n"),
            "bad\n".into(),
        ] {
            assert!(packed_owner(&invalid, target, &expected).is_err());
        }
    }
}
