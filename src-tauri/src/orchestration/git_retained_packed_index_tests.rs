//! The fixtures produce real Git bytes in new temporary directories. The
//! application reader itself invokes no Git, config, filters or object search.
use super::*;
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

pub(in super::super) fn git(root: &Path, args: &[&str], input: &str) -> Vec<u8> {
    let mut command = Command::new("git");
    let mut child = command
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .current_dir(root)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "pack.writeReverseIndex=false",
        ])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

pub(in super::super) fn oid_from(raw: &[u8]) -> tree::Oid {
    hex::decode(std::str::from_utf8(raw).unwrap().trim())
        .unwrap()
        .try_into()
        .unwrap()
}

pub(in super::super) fn pack_names(root: &Path, oids: &[tree::Oid]) -> (String, tree::Oid) {
    let dir = root.join(".git/objects/pack");
    let dst = dir.join("pack");
    let list = oids
        .iter()
        .map(|v| format!("{}\n", hex::encode(v)))
        .collect::<String>();
    let id = oid_from(&git(
        root,
        &[
            "pack-objects",
            "--window=0",
            "--depth=0",
            "--no-reuse-delta",
            "--no-reuse-object",
            dst.to_str().unwrap(),
        ],
        &list,
    ));
    (format!("pack-{}", hex::encode(id)), id)
}

struct Fixture {
    _temp: tempfile::TempDir,
    pack: Vec<u8>,
    index: Vec<u8>,
    id: tree::Oid,
    objects: Vec<(tree::Oid, Kind)>,
}
impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(
            root,
            &["init", "-q", "-b", "main", "--object-format=sha1"],
            "",
        );
        for (p, b) in [
            ("one.txt", "ordinary text\n"),
            ("two.txt", "another original\n"),
        ] {
            fs::write(root.join(p), b).unwrap();
        }
        git(root, &["add", "-A"], "");
        git(
            root,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@taomni.invalid",
                "commit",
                "-qm",
                "Original",
            ],
            "",
        );
        let objects = vec![
            (
                oid_from(&git(root, &["rev-parse", "HEAD"], "")),
                Kind::Commit,
            ),
            (
                oid_from(&git(root, &["rev-parse", "HEAD^{tree}"], "")),
                Kind::Tree,
            ),
            (
                oid_from(&git(root, &["rev-parse", "HEAD:one.txt"], "")),
                Kind::Blob,
            ),
            (
                oid_from(&git(root, &["rev-parse", "HEAD:two.txt"], "")),
                Kind::Blob,
            ),
        ];
        let (name, id) = pack_names(root, &objects.iter().map(|v| v.0).collect::<Vec<_>>());
        let dirpath = root.join(".git/objects/pack");
        Self {
            pack: fs::read(dirpath.join(format!("{name}.pack"))).unwrap(),
            index: fs::read(dirpath.join(format!("{name}.idx"))).unwrap(),
            _temp: dir,
            id,
            objects,
        }
    }
    fn catalog(&self) -> Catalog {
        Catalog::parse(&self.pack, &self.index, &self.id, &mut || true).unwrap()
    }
}

fn seal_index(idx: &mut [u8]) {
    let end = idx.len() - 20;
    let sha = Sha1::digest(&idx[..end]);
    idx[end..].copy_from_slice(&sha);
}

#[test]
fn r2911_real_direct_git_pack_has_exact_typed_objects_and_bounded_observation() {
    let f = Fixture::new();
    let read = f.catalog();
    assert_eq!(read.entries.len(), f.objects.len());
    for (oid, kind) in f.objects {
        let item = read.entries.get(&oid).unwrap();
        item.verify(&f.pack, &oid, kind).unwrap();
        assert!(item.verify(&f.pack, &[1; 20], kind).is_err());
        assert!(
            item.verify(
                &f.pack,
                &oid,
                if kind == Kind::Blob {
                    Kind::Commit
                } else {
                    Kind::Blob
                }
            )
            .is_err()
        );
    }
    assert!(Catalog::parse(&f.pack, &f.index, &[1; 20], &mut || true).is_err());
    let mut returns = 0usize;
    assert!(matches!(
        Catalog::parse(&f.pack, &f.index, &f.id, &mut || {
            returns += 1;
            returns < 3
        }),
        Err(Issue::Interrupted)
    ));
}

#[test]
fn r2912_malformed_offsets_fanout_crc_and_deltas_fail_even_with_new_outer_checksums() {
    let f = Fixture::new();
    let n = f.objects.len();
    let oid_at = 8 + 256 * 4;
    let crc = oid_at + n * 20;
    let offsets = crc + n * 4;
    for (at, bytes) in [
        (8, 999u32.to_be_bytes()),
        (offsets, 0u32.to_be_bytes()),
        (offsets, 0x80000000u32.to_be_bytes()),
        (crc, 1u32.to_be_bytes()),
        (
            offsets + 4,
            f.index[offsets..offsets + 4].try_into().unwrap(),
        ),
    ] {
        let mut idx = f.index.clone();
        idx[at..at + 4].copy_from_slice(&bytes);
        seal_index(&mut idx);
        assert!(
            Catalog::parse(&f.pack, &idx, &f.id, &mut || true).is_err(),
            "{at}"
        );
    }
    let mut pack = f.pack.clone();
    let mut idx = f.index.clone();
    let first = f
        .catalog()
        .entries
        .values()
        .min_by_key(|e| e.offset)
        .copied()
        .unwrap();
    pack[first.offset] = (pack[first.offset] & 0x8f) | 0x60; // actual OFS_DELTA type
    let end = pack.len() - 20;
    let new: tree::Oid = Sha1::digest(&pack[..end]).into();
    pack[end..].copy_from_slice(&new);
    let which = (0..n)
        .find(|i| number(&idx, offsets + i * 4).unwrap() as usize == first.offset)
        .unwrap();
    idx[crc + which * 4..crc + which * 4 + 4]
        .copy_from_slice(&crc32fast::hash(&pack[first.offset..first.end]).to_be_bytes());
    let end = idx.len() - 40;
    idx[end..end + 20].copy_from_slice(&new);
    seal_index(&mut idx);
    assert!(Catalog::parse(&pack, &idx, &new, &mut || true).is_err());
}

#[test]
fn r2913_truncated_or_changed_pair_never_returns_any_partial_catalog() {
    let f = Fixture::new();
    for n in [0, 11, packlen(&f) - 1] {
        assert!(Catalog::parse(&f.pack[..n], &f.index, &f.id, &mut || true).is_err());
    }
    for n in [0, 1024, f.index.len() - 1] {
        assert!(Catalog::parse(&f.pack, &f.index[..n], &f.id, &mut || true).is_err());
    }
    let mut bytes = f.pack.clone();
    bytes[14] ^= 1;
    assert!(Catalog::parse(&bytes, &f.index, &f.id, &mut || true).is_err());
    let mut v3 = f.pack.clone();
    v3[4..8].copy_from_slice(&3u32.to_be_bytes());
    let end = v3.len() - 20;
    let new: tree::Oid = Sha1::digest(&v3[..end]).into();
    v3[end..].copy_from_slice(&new);
    let mut idx = f.index.clone();
    let end = idx.len() - 40;
    idx[end..end + 20].copy_from_slice(&new);
    seal_index(&mut idx);
    assert!(Catalog::parse(&v3, &idx, &new, &mut || true).is_err());
    let mut larger = f.index.clone();
    larger.push(0);
    assert!(Catalog::parse(&f.pack, &larger, &f.id, &mut || true).is_err());
}

fn packlen(f: &Fixture) -> usize {
    f.pack.len()
}
