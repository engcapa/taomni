//! Read only explicitly named regular files from the current linked attempt. The
//! complete files never leave Core or enter receipts. A separate, owner-only
//! review can show one verified public line from a ready language result.
use super::{Access, Recipe, Result, denied};
use crate::orchestration::{
    executor::EphemeralSecretFilter,
    git_branch_read::{Target, read_head},
    linux_sandbox::BWRAP,
    usage_scan_io::open_log,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, Metadata},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

pub(super) mod debug;
mod header;
pub(in crate::orchestration::worker_sessions) mod include_graph;
mod project;

const MAX_INPUT: u64 = 512 * 1024;
#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    size: u64,
    ctime: i64,
    nanos: i64,
}

impl Stamp {
    fn new(m: Metadata) -> Self {
        Self {
            device: m.dev(),
            inode: m.ino(),
            size: m.len(),
            ctime: m.ctime(),
            nanos: m.ctime_nsec(),
        }
    }
    fn file(f: &File) -> Result<Self> {
        let m = f.metadata().map_err(|_| denied())?;
        if !m.is_file() || m.nlink() != 1 || m.len() == 0 || m.len() > MAX_INPUT {
            return Err(denied());
        }
        Ok(Self::new(m))
    }
    fn binding(&self) -> Value {
        json!([self.device, self.inode, self.size, self.ctime, self.nanos])
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Tool {
    pub path: PathBuf,
    stamp: Stamp,
}

impl Tool {
    pub(super) fn identity(&self) -> Value {
        json!([self.path, self.stamp.binding()])
    }
}

pub(super) fn system_program(raw: &str) -> Result<Tool> {
    let path = std::fs::canonicalize(raw).map_err(|_| denied())?;
    let parents: &[&str] = if raw == super::language::PROGRAM {
        if path != Path::new(raw) {
            return Err(denied());
        }
        &[
            "/usr",
            "/usr/lib",
            "/usr/lib/llvm-18",
            "/usr/lib/llvm-18/bin",
        ]
    } else {
        if path.parent() != Some(Path::new("/usr/bin")) {
            return Err(denied());
        }
        &["/usr", "/usr/bin"]
    };
    for dir in parents {
        let m = std::fs::symlink_metadata(dir).map_err(|_| denied())?;
        if !m.is_dir() || m.uid() != 0 || m.mode() & 0o022 != 0 {
            return Err(denied());
        }
    }
    let m = std::fs::symlink_metadata(&path).map_err(|_| denied())?;
    if !m.is_file() || m.uid() != 0 || m.mode() & 0o6022 != 0 || m.mode() & 0o111 == 0 {
        return Err(denied());
    }
    Ok(Tool {
        path,
        stamp: Stamp::new(m),
    })
}

#[derive(PartialEq, Eq)]
pub(in crate::orchestration::worker_sessions) struct Input {
    pub recipe: Recipe,
    pub(super) tool: Tool,
    pub(super) sandbox: Tool,
    target: Target,
    relative: String,
    head: String,
    file: Stamp,
    pub(super) sha: String,
    pub(super) query: Option<super::Query>,
    project: Option<project::Project>,
    header: Option<header::Header>,
    discovery: Option<header::Index>,
}

fn read_file(root: &Path, relative: &str, epoch: u64) -> Result<(Stamp, Zeroizing<Vec<u8>>)> {
    read_checked(root, relative, epoch, None)
}

fn read_checked(
    root: &Path,
    relative: &str,
    epoch: u64,
    expected: Option<&Stamp>,
) -> Result<(Stamp, Zeroizing<Vec<u8>>)> {
    let name = root.join(relative);
    let current = || open_log(root, &name).map_err(|_| denied());
    let file = current()?;
    let original = Stamp::file(&file)?;
    if expected.is_some_and(|wanted| wanted != &original) {
        return Err(denied());
    }
    let mut data = Zeroizing::new(Vec::with_capacity(original.size as usize));
    (&file)
        .take(expected.map_or(MAX_INPUT, |stamp| stamp.size) + 1)
        .read_to_end(&mut data)
        .map_err(|_| denied())?;
    if original.size != data.len() as u64
        || original != Stamp::file(&file)?
        || original != Stamp::file(&current()?)?
    {
        return Err(denied());
    }
    let code = std::str::from_utf8(&data).map_err(|_| denied())?;
    if code.contains([
        '\0', '\u{202e}', '\u{202d}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
    ]) || EphemeralSecretFilter::new(epoch, vec![]).contains_secret(code)
        || [
            "-----BEGIN ",
            "ghp_",
            "github_pat_",
            "sk-proj-",
            "sk-ant-",
            "Bearer ",
        ]
        .iter()
        .any(|v| code.contains(v))
    {
        return Err(denied());
    }
    Ok((original, data))
}

impl Input {
    pub(in crate::orchestration::worker_sessions) fn capture(
        access: &Access,
        recipe: Recipe,
        relative: String,
        query: Option<super::Query>,
        project: Option<Vec<String>>,
    ) -> Result<Self> {
        Self::capture_checked(access, recipe, relative, query, project, None)
    }

    fn capture_checked(
        access: &Access,
        recipe: Recipe,
        relative: String,
        query: Option<super::Query>,
        project: Option<Vec<String>>,
        expected: Option<&Stamp>,
    ) -> Result<Self> {
        recipe.require(access.scope, &relative)?;
        let target = access.worktree.clone().ok_or_else(denied)?;
        let head = read_head(&target)?;
        let (file, bytes) = read_checked(&target.worktree, &relative, access.vault, expected)?;
        if recipe.scope().language() != query.is_some() {
            return Err(denied());
        }
        if let Some(check) = &query {
            check.verify(recipe, std::str::from_utf8(&bytes).map_err(|_| denied())?)?;
        }
        let sha = hex::encode(Sha256::digest(&bytes));
        let project = match (recipe.project(), project) {
            (true, Some(files)) => Some(project::Project::capture(
                &target.worktree,
                access.vault,
                recipe,
                (&relative, &sha, file.size),
                files,
            )?),
            (false, None) => None,
            _ => return Err(denied()),
        };
        let input = Self {
            header: None,
            discovery: None,
            project,
            query,
            tool: system_program(recipe.program())?,
            sandbox: system_program(BWRAP)?,
            recipe,
            target,
            relative,
            head,
            file,
            sha,
        };
        input.check()?;
        Ok(input)
    }

    pub(in crate::orchestration::worker_sessions) fn check(&self) -> Result<()> {
        if let Some(project) = &self.project {
            project.check(&self.target.worktree)?;
        }
        self.check_header()?;
        if let Some(index) = &self.discovery {
            index.check(self)?;
        }
        let path = self.target.worktree.join(&self.relative);
        if read_head(&self.target)? != self.head
            || system_program(self.recipe.program())? != self.tool
            || system_program(BWRAP)? != self.sandbox
            || Stamp::file(&open_log(&self.target.worktree, &path).map_err(|_| denied())?)?
                != self.file
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(in crate::orchestration::worker_sessions) fn project_digest(&self) -> Option<&str> {
        self.project.as_ref().map(|p| p.digest.as_str())
    }

    pub(super) fn additional(&self, epoch: u64) -> Result<Vec<(String, Zeroizing<Vec<u8>>)>> {
        match &self.project {
            Some(project) => project.read(&self.target.worktree, epoch),
            None => Ok(Vec::new()),
        }
    }

    pub(super) fn bytes(&self, epoch: u64) -> Result<Zeroizing<Vec<u8>>> {
        self.check()?;
        let (stamp, bytes) = read_file(&self.target.worktree, &self.relative, epoch)?;
        if stamp != self.file || hex::encode(Sha256::digest(&bytes)) != self.sha {
            return Err(denied());
        }
        Ok(bytes)
    }

    pub(in crate::orchestration::worker_sessions) fn preview(&self) -> Value {
        let mut data = self.recipe.describe();
        data["relativePath"] = json!(self.relative);
        data["base"] = json!(self.target.base);
        data["head"] = json!(self.head);
        data["bytes"] = json!(self.file.size);
        data["sha256"] = json!(self.sha);
        data["timeoutMs"] = json!(super::TIMEOUT_MS);
        if let Some(index) = &self.discovery {
            data["discovery"] = index.preview();
        }
        if let Some(project) = &self.project {
            data["project"] = project.preview();
        }
        if let Some(header) = &self.header {
            if header.multiple() {
                data["headerSet"] = header.group_preview();
            } else {
                data["header"] = header.preview();
            }
        }
        if let Some(query) = &self.query {
            data["query"] = json!(query);
        }
        data
    }

    pub(in crate::orchestration::worker_sessions) fn digest(&self) -> String {
        if let Some(header) = &self.header {
            if header.multiple() {
                return hex::encode(Sha256::digest(
                    json!([
                        "taomni.workspace.clangd.headers.v1",
                        self.preview(),
                        self.file.binding(),
                        header.group_identity(),
                        self.tool.stamp.binding(),
                        self.sandbox.stamp.binding(),
                        self.target.branch
                    ])
                    .to_string(),
                ));
            }
            return hex::encode(Sha256::digest(
                json!([
                    "taomni.workspace.clangd.header.v1",
                    self.preview(),
                    self.file.binding(),
                    header.identity(),
                    self.tool.stamp.binding(),
                    self.sandbox.stamp.binding(),
                    self.target.branch
                ])
                .to_string(),
            ));
        }
        if let Some(project) = &self.project {
            return hex::encode(Sha256::digest(
                json!([
                    "workspace.project.v1",
                    self.preview(),
                    self.file.binding(),
                    project.identities(),
                    self.tool.stamp.binding(),
                    self.sandbox.stamp.binding(),
                    self.target.branch
                ])
                .to_string(),
            ));
        }
        hex::encode(Sha256::digest(
            json!([
                "workspace.single.v1",
                self.preview(),
                self.file.binding(),
                self.tool.stamp.binding(),
                self.sandbox.stamp.binding(),
                self.target.branch
            ])
            .to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    #[test]
    fn r141_source_is_bounded_unlinked_and_never_follows_replaced_components() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.py");
        for payload in [
            vec![],
            vec![0xff],
            vec![0],
            b"-----BEGIN PRIVATE KEY-----".to_vec(),
            vec![b'a'; MAX_INPUT as usize + 1],
        ] {
            std::fs::write(&path, payload).unwrap();
            assert!(read_file(dir.path(), "test.py", 1).is_err());
        }
        std::fs::write(&path, b"assert 1").unwrap();
        let (first, bytes) = read_file(dir.path(), "test.py", 1).unwrap();
        assert_eq!(&bytes[..], b"assert 1");
        let other = dir.path().join("other.py");
        std::fs::hard_link(&path, &other).unwrap();
        assert!(read_file(dir.path(), "test.py", 1).is_err());
        std::fs::remove_file(&path).unwrap();
        symlink(&other, &path).unwrap();
        assert!(read_file(dir.path(), "test.py", 1).is_err());
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, b"assert 1").unwrap();
        assert!(first != read_file(dir.path(), "test.py", 1).unwrap().0);
        assert!(system_program(path.to_str().unwrap()).is_err());
    }
}
