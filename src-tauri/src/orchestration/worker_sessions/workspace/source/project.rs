//! Project inputs are always relative to the entry file's own directory.
//! No directory traversal, automatic discovery, symlinks, extra mounts or
//! dependency installation. Host paths never enter the child's command.
use super::{Recipe, Result, Stamp, Value, Zeroizing, denied, json, open_log, read_file};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, path::Path};

const TOTAL: u64 = 2 * 1024 * 1024;
const EXTRA: usize = 15;

#[derive(PartialEq, Eq)]
pub(super) struct Project {
    members: Vec<Member>,
    pub(super) digest: String,
    bytes: u64,
}

#[derive(PartialEq, Eq)]
struct Member {
    name: String,
    relative: String,
    stamp: Stamp,
    sha: String,
}

fn valid(name: &str, recipe: Recipe) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    let allowed = match recipe {
        Recipe::PythonModules | Recipe::PythonSuite => ext == "py",
        Recipe::NodeSuite => ext == "mjs",
        Recipe::RustModules => ext == "rs",
        Recipe::CHeaders => ext == "h",
        Recipe::CppHeaders => matches!(ext, "h" | "hh" | "hpp" | "hxx"),
        _ => false,
    };
    allowed
        && name.len() <= 160
        && name.split('/').count() <= 8
        && name.split('/').all(|part| {
            (1..=80).contains(&part.len())
                && (part.as_bytes()[0].is_ascii_alphanumeric() || part == "__init__.py")
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
                && !part.ends_with('.')
                && !part.contains("..")
                && !matches!(
                    part.split('.')
                        .next()
                        .unwrap_or_default()
                        .to_ascii_lowercase()
                        .as_str(),
                    "node_modules"
                        | "target"
                        | "vendor"
                        | "secrets"
                        | "credentials"
                        | "__pycache__"
                )
        })
}

fn paths(recipe: Recipe, entry: &str, names: Vec<String>) -> Result<Vec<(String, String)>> {
    if !(1..=EXTRA).contains(&names.len()) || !recipe.accepts(entry) || !recipe.project() {
        return Err(denied());
    }
    let (parent, base) = entry.rsplit_once('/').unwrap_or(("", entry));
    let mapped = recipe.input().strip_prefix("/review/").ok_or_else(denied)?;
    let mut taken = BTreeSet::from([mapped.to_ascii_lowercase(), base.to_ascii_lowercase()]);
    let mut result = Vec::with_capacity(names.len());
    for name in names {
        if !valid(&name, recipe) {
            return Err(denied());
        }
        let key = name.to_ascii_lowercase();
        if taken.iter().any(|p| {
            p == &key || p.starts_with(&format!("{key}/")) || key.starts_with(&format!("{p}/"))
        }) {
            return Err(denied());
        }
        let relative = if parent.is_empty() {
            name.clone()
        } else {
            format!("{parent}/{name}")
        };
        if relative.len() > 512 || relative.split('/').count() > 16 {
            return Err(denied());
        }
        taken.insert(key);
        result.push((name, relative));
    }
    Ok(result)
}

impl Project {
    pub(super) fn capture(
        root: &Path,
        epoch: u64,
        recipe: Recipe,
        entry: (&str, &str, u64),
        names: Vec<String>,
    ) -> Result<Self> {
        let (relative, sha, mut bytes) = entry;
        let mut manifest = vec![json!([relative, recipe.input(), bytes, sha])];
        let mut members = Vec::new();
        for (name, relative) in paths(recipe, relative, names)? {
            let (stamp, data) = read_file(root, &relative, epoch)?;
            bytes = bytes
                .checked_add(stamp.size)
                .filter(|n| *n <= TOTAL)
                .ok_or_else(denied)?;
            let sha = hex::encode(Sha256::digest(&data));
            manifest.push(json!([
                relative,
                format!("/review/{name}"),
                stamp.size,
                sha
            ]));
            members.push(Member {
                name,
                relative,
                stamp,
                sha,
            });
        }
        let wire = json!(["taomni.workspace.sources.v1", recipe.id(), manifest]);
        let digest = hex::encode(Sha256::digest(wire.to_string()));
        Ok(Self {
            members,
            digest,
            bytes,
        })
    }

    pub(super) fn check(&self, root: &Path) -> Result<()> {
        for item in &self.members {
            let current = open_log(root, &root.join(&item.relative)).map_err(|_| denied())?;
            if Stamp::file(&current)? != item.stamp {
                return Err(denied());
            }
        }
        Ok(())
    }

    pub(super) fn read(
        &self,
        root: &Path,
        epoch: u64,
    ) -> Result<Vec<(String, Zeroizing<Vec<u8>>)>> {
        let mut frozen = Vec::with_capacity(self.members.len());
        for item in &self.members {
            let (stamp, data) = read_file(root, &item.relative, epoch)?;
            if stamp != item.stamp || hex::encode(Sha256::digest(&data)) != item.sha {
                return Err(denied());
            }
            frozen.push((format!("/review/{}", item.name), data));
        }
        self.check(root)?;
        Ok(frozen)
    }

    pub(super) fn preview(&self) -> Value {
        let files = self
            .members
            .iter()
            .map(|m| {
                json!({
                    "relativePath":m.relative,"input":format!("/review/{}",m.name),
                    "bytes":m.stamp.size,"sha256":m.sha
                })
            })
            .collect::<Vec<_>>();
        json!({"files":files,"sha256":self.digest,"bytes":self.bytes})
    }
    pub(super) fn identities(&self) -> Vec<Value> {
        self.members.iter().map(|m| m.stamp.binding()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Recipe::*;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn r416_project_paths_stay_below_the_entry_and_cannot_shadow_the_main_file_or_a_directory() {
        let accept = |v: &[&str]| {
            paths(
                PythonSuite,
                "src/main.py",
                v.iter().map(|s| s.to_string()).collect(),
            )
        };
        assert_eq!(
            accept(&["pkg/__init__.py", "pkg/calc.py"]).unwrap()[1].1,
            "src/pkg/calc.py"
        );
        for bad in [
            "",
            "/module.py",
            "../util.py",
            "a/../util.py",
            ".git/x.py",
            "./x.py",
            "-x.py",
            "main.py",
            "MAIN.py",
            "main.py/util.py",
            "test_case.py",
            "__pycache__/x.py",
            "tArGeT/x.py",
            "secrets.py",
            "id.rs",
            "path//x.py",
            "a\\\\module.py",
            "x ; .py",
            "x.py\n",
            "a/b/c/d/e/f/g/h/i.py",
        ] {
            assert!(accept(&[bad]).is_err(), "{bad}");
        }
        assert!(accept(&[]).is_err());
        assert!(accept(&["src.py", "SRC.py"]).is_err());
        assert!(accept(&["pkg.py/a.py", "pkg.py"]).is_err());
        assert!(
            paths(
                PythonSuite,
                "a.py",
                (0..16).map(|i| format!("a{i}.py")).collect()
            )
            .is_err()
        );
    }

    #[test]
    fn r416_only_explicit_source_kinds_can_become_project_inputs() {
        for (recipe, entry, member) in [
            (CHeaders, "a.c", "a.h"),
            (CppHeaders, "a.cpp", "inc/b.hpp"),
            (RustModules, "lib.rs", "sub/a.rs"),
            (PythonSuite, "t.py", "core.py"),
            (PythonModules, "s.py", "lib/__init__.py"),
            (NodeSuite, "index.mjs", "sub/util.mjs"),
        ] {
            assert!(paths(recipe, entry, vec![member.into()]).is_ok());
            assert!(paths(recipe, entry, vec!["private.env".into()]).is_err());
            assert!(!recipe.arguments().contains(&member));
            assert!(!recipe.arguments().contains(&entry));
        }
        assert!(paths(PythonTests, "a.py", vec!["b.py".into()]).is_err());
    }

    #[test]
    fn r416_recheck_each_reviewed_file_and_refuse_linked_files_or_same_byte_replacements() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        fs::create_dir(root.join("src")).unwrap();
        let source = root.join("src/other.rs");
        fs::write(&source, b"pub fn work() {}").unwrap();
        let capture = || {
            Project::capture(
                &root,
                0,
                RustModules,
                ("src/lib.rs", "sha", 5),
                vec!["other.rs".into()],
            )
        };
        let project = capture().unwrap();
        let files = project.read(&root, 0).unwrap();
        assert_eq!(files[0].0, "/review/other.rs");
        let original = project.preview();
        assert_eq!(original["bytes"], 21);
        assert!(!original.to_string().contains("pub fn"));
        let outside = root.join("other");
        fs::rename(&source, &outside).unwrap();
        fs::write(&source, b"pub fn work() {}").unwrap();
        assert!(project.read(&root, 0).is_err());
        assert!(project.check(&root).is_err());
        assert_ne!(capture().unwrap().identities(), project.identities());
        fs::remove_file(&source).unwrap();
        symlink(&outside, &source).unwrap();
        assert!(capture().is_err());
        fs::remove_file(&source).unwrap();
        fs::hard_link(&outside, &source).unwrap();
        assert!(capture().is_err());
    }

    #[test]
    fn r416_aggregate_size_and_secret_rejection_cover_every_member() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let capture =
            |names| Project::capture(&root, 0, PythonModules, ("main.py", "sha", 524288), names);
        let names: Vec<_> = (1..=4).map(|i| format!("f{i}.py")).collect();
        for name in &names {
            fs::write(root.join(name), vec![b'x'; 524288]).unwrap();
        }
        assert_eq!(capture(names[..3].to_owned()).unwrap().bytes, TOTAL);
        assert!(capture(names.clone()).is_err());
        fs::write(root.join("f4.py"), "-----BEGIN PRIVATE KEY-----").unwrap();
        assert!(capture(vec![names[3].clone()]).is_err());
    }
}
