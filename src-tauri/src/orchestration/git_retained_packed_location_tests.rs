//! Actual linked checkout + unmerged index + pack directory. No product
//! process executes Git or changes a checked-out repository.
use super::super::packed_index::tests::{git, oid_from, pack_names};
use super::*;
use std::{fs, path::PathBuf};

const BRANCH: &str = "race/pack";
const ARTIFACT: &str = "refs/taomni/artifacts/winner/d";

struct Fixture {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    checkout: PathBuf,
    head: String,
    kind: BTreeMap<tree::Oid, Kind>,
    stages: BTreeSet<tree::Oid>,
    commits: Vec<tree::Oid>,
    tree: tree::Oid,
}
impl Fixture {
    fn new() -> Self {
        Self::contents(["base\n", "theirs\n", "ours\n"])
    }
    fn contents(contents: [&str; 3]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().canonicalize().unwrap();
        let repo = parent.join("repo");
        let checkout = parent.join("checkout");
        fs::create_dir(&repo).unwrap();
        git(
            &repo,
            &["init", "-q", "-b", "main", "--object-format=sha1"],
            "",
        );
        let commit = |text: &str, cwd: &Path| {
            fs::write(cwd.join("sample.txt"), text).unwrap();
            git(cwd, &["add", "sample.txt"], "");
            git(
                cwd,
                &[
                    "-c",
                    "user.name=fixture",
                    "-c",
                    "user.email=fixture@taomni.invalid",
                    "commit",
                    "-qm",
                    "fixture",
                ],
                "",
            );
            String::from_utf8(git(cwd, &["rev-parse", "HEAD"], ""))
                .unwrap()
                .trim()
                .to_owned()
        };
        let base = commit(contents[0], &repo);
        git(&repo, &["switch", "-qc", "theirs"], "");
        let theirs = commit(contents[1], &repo);
        git(&repo, &["switch", "-q", "main"], "");
        let ours = commit(contents[2], &repo);
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                BRANCH,
                checkout.to_str().unwrap(),
                &ours,
            ],
            "",
        );
        git(&checkout, &["read-tree", "-m", &base, &ours, &theirs], "");
        let raw = String::from_utf8(git(&checkout, &["ls-files", "-u"], "")).unwrap();
        let stages = raw
            .lines()
            .map(|v| oid_from(v.split_whitespace().nth(1).unwrap().as_bytes()))
            .collect::<BTreeSet<_>>();
        assert_eq!(stages.len(), 3);
        let commits = vec![oid_from(ours.as_bytes()), oid_from(theirs.as_bytes())];
        let tree = oid_from(&git(&repo, &["rev-parse", "HEAD^{tree}"], ""));
        let kind = stages
            .iter()
            .map(|v| (*v, Kind::Blob))
            .chain(commits.iter().map(|v| (*v, Kind::Commit)))
            .chain([(tree, Kind::Tree)])
            .collect();
        Self {
            _dir: dir,
            repo,
            checkout,
            head: ours,
            kind,
            stages,
            commits,
            tree,
        }
    }
    fn common(&self) -> PathBuf {
        self.repo.join(".git")
    }
    fn with_anchor<T>(&self, read: impl FnOnce(&Anchor<'_>) -> T) -> T {
        let common = self.common();
        let admin = common.join("worktrees/checkout");
        let id = |path: &Path| object(&root(path).unwrap()).unwrap();
        let repo_id = id(&self.repo);
        let common_digest = hash(&(&common, id(&common))).unwrap();
        let parent_id = id(self.checkout.parent().unwrap());
        let checkout_id = id(&self.checkout);
        let admin_id = id(&admin);
        let anchor = Anchor {
            repo: &self.repo,
            common: &common,
            checkout: &self.checkout,
            repo_id: &repo_id,
            common_digest: &common_digest,
            parent_id: &parent_id,
            checkout_id: &checkout_id,
            admin: "checkout",
            admin_id: &admin_id,
            branch: BRANCH,
            head: &self.head,
        };
        read(&anchor)
    }
    fn probe(&self) -> Probe {
        self.with_anchor(|anchor| anchor.verify(&mut || true).unwrap())
    }
    fn objects(&self) -> Result<Objects> {
        Objects::capture(
            &self.probe(),
            &self.stages,
            &self.commits,
            Some(self.tree),
            &mut || true,
        )
    }
    fn make_pack(&self) -> (String, Vec<(PathBuf, Vec<u8>)>) {
        let (name, _) = pack_names(&self.repo, &self.kind.keys().copied().collect::<Vec<_>>());
        let common = self.common();
        let mut copies = Vec::new();
        for oid in self.kind.keys() {
            let code = hex::encode(oid);
            let path = common.join("objects").join(&code[..2]).join(&code[2..]);
            copies.push((path.clone(), fs::read(&path).unwrap()));
            fs::remove_file(path).unwrap(); // this fixture owns every removed loose object
        }
        (name, copies)
    }
}

#[test]
fn r2914_original_loose_fingerprint_survives_format_extension_but_repack_cannot_substitute() {
    let f = Fixture::new();
    let probe = f.probe();
    let original = f.objects().unwrap();
    let legacy = Loose::capture(&probe, f.kind.clone(), &mut || true).unwrap();
    assert_eq!(
        original.fingerprint().unwrap(),
        legacy.fingerprint().unwrap()
    );
    assert!(!original.packed());
    original.verify(&probe, &mut || true).unwrap();
    let index_path = f.common().join("worktrees/checkout/index");
    let index = fs::read(&index_path).unwrap();
    let file = fs::read(f.checkout.join("sample.txt")).unwrap();
    let old = IndexWitness::capture_for(&f.repo, &f.checkout, BRANCH, &mut || true, None)
        .unwrap()
        .0;
    assert!(old.conflicted() && !old.packed_conflicts());
    assert!(
        serde_json::to_value(&old).unwrap()["conflicts"]
            .get("packed")
            .is_none()
    );

    let (name, _) = f.make_pack();
    assert!(original.verify(&f.probe(), &mut || true).is_err());
    let current = f.objects().unwrap();
    assert!(current.packed());
    assert_ne!(
        current.fingerprint().unwrap(),
        original.fingerprint().unwrap()
    );
    current.verify(&f.probe(), &mut || true).unwrap();
    let mut witness = IndexWitness::capture_for(&f.repo, &f.checkout, BRANCH, &mut || true, None)
        .unwrap()
        .0;
    assert!(witness.conflicted() && witness.packed_conflicts());
    assert_eq!(
        serde_json::to_value(&witness).unwrap()["conflicts"]["packed"],
        true
    );
    git(
        &f.repo,
        &["update-ref", ARTIFACT, &hex::encode(f.tree), ""],
        "",
    );
    let (after, seal) = IndexWitness::capture_for(
        &f.repo,
        &f.checkout,
        BRANCH,
        &mut || true,
        Some((ARTIFACT, &hex::encode(f.tree))),
    )
    .unwrap();
    assert!(witness.pair(&after, seal.clone()));
    assert!(
        serde_json::to_vec(&serde_json::json!({"proof":witness,"seal":"a".repeat(64)}))
            .unwrap()
            .len()
            <= 512
    );
    // Old public-side/loose review cannot be served by this new witness.
    assert!(witness.conflict_slot(ConflictSide::Ours).is_none());
    f.with_anchor(|anchor| {
        let probe = anchor.verify(&mut || true).unwrap();
        let tree = hex::encode(f.tree);
        assert!(
            probe
                .verify_conflicts(anchor, &witness, ARTIFACT, &tree, &mut || true)
                .is_err()
        );
        let measured = probe
            .verify_packed_conflicts(anchor, &witness, ARTIFACT, &tree, &mut || true)
            .unwrap();
        assert_eq!(measured.sample.omitted, 0);
        assert_eq!(measured.sample.tree.as_deref(), Some(tree.as_str()));
        assert_eq!(measured.details[0]["role"], "unmerged");
        assert_eq!(measured.details[0]["ours"], "unchanged");
        measured.recheck(&probe).unwrap();
    });

    let mut prior = old.clone();
    assert!(!prior.pair(&after, seal));
    assert_eq!(fs::read(index_path).unwrap(), index);
    assert_eq!(fs::read(f.checkout.join("sample.txt")).unwrap(), file);
    assert!(
        f.common()
            .join("objects/pack")
            .join(format!("{name}.pack"))
            .is_file()
    );
}

#[test]
fn r2915_packed_location_disallows_mixed_storage_alternates_extra_names_and_inode_replacement() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let (name, copies) = f.make_pack();
    let current = f.objects().unwrap();
    current.verify(&f.probe(), &mut || true).unwrap();
    let mixed = &copies[0];
    fs::write(&mixed.0, &mixed.1).unwrap();
    fs::set_permissions(&mixed.0, fs::Permissions::from_mode(0o444)).unwrap();
    assert!(f.objects().is_err());
    assert!(current.verify(&f.probe(), &mut || true).is_err());
    fs::remove_file(&mixed.0).unwrap();
    let pack = f.common().join("objects/pack");
    for basename in [
        format!("{name}.promisor"),
        format!("{name}.rev"),
        format!("{}.idx", name.to_ascii_uppercase()),
    ] {
        let extra = pack.join(basename);
        fs::write(&extra, b"fixture").unwrap();
        assert!(f.objects().is_err());
        fs::remove_file(extra).unwrap();
    }
    let info = f.common().join("objects/info/alternates");
    fs::write(&info, b"/does-not-exist\n").unwrap();
    assert!(f.objects().is_err());
    fs::remove_file(info).unwrap();
    let mut prior = current;
    for suffix in ["pack", "idx"] {
        let path = pack.join(format!("{name}.{suffix}"));
        let bytes = fs::read(&path).unwrap();
        // Alias, hard link or symlink cannot be mistaken for a direct
        // protected immutable member, even with the original content.
        let alias = f._dir.path().join("outside-pack");
        fs::hard_link(&path, &alias).unwrap();
        assert!(f.objects().is_err());
        fs::remove_file(&alias).unwrap();
        let old = f._dir.path().join("outside-original");
        fs::rename(&path, &old).unwrap();
        std::os::unix::fs::symlink(&old, &path).unwrap();
        assert!(f.objects().is_err());
        fs::remove_file(&path).unwrap();
        fs::write(&path, &bytes).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
        fs::remove_file(old).unwrap();
        assert!(prior.verify(&f.probe(), &mut || true).is_err());
        let replacement = f.objects().unwrap();
        assert_ne!(
            prior.fingerprint().unwrap(),
            replacement.fingerprint().unwrap()
        );
        replacement.verify(&f.probe(), &mut || true).unwrap();
        prior = replacement;
    }
}

#[path = "git_retained_ofs_location_tests.rs"]
mod ofs;

#[path = "git_retained_ref_location_tests.rs"]
mod ref_delta;

#[path = "git_retained_mixed_location_tests.rs"]
mod mixed;
