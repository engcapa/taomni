//! The compiler, adapter and launcher are all fixed system programs.
//! Require an owner-controlled public file from the active worktree.
use super::*;

const DISPATCHER: &str = "/usr/share/gdb/python/gdb/dap";

#[derive(PartialEq, Eq)]
struct Chain {
    python: Tool,
    compiler: Tool,
    debugger: Tool,
    sandbox: Tool,
    modules: Vec<Stamp>,
}

impl Chain {
    fn required() -> Result<Self> {
        let mut modules = Vec::new();
        for folder in Path::new(DISPATCHER).ancestors() {
            let meta = folder.symlink_metadata().map_err(|_| denied())?;
            if !meta.is_dir() || meta.uid() != 0 || meta.mode() & 0o022 != 0 {
                return Err(denied());
            }
            if folder.starts_with("/usr/share/gdb") {
                modules.push(Stamp::new(meta));
            }
        }
        for unit in [
            "__init__",
            "server",
            "launch",
            "bt",
            "scopes",
            "breakpoint",
            "evaluate",
            "next",
            "varref",
            "io",
            "events",
        ] {
            let path = Path::new(DISPATCHER).join(format!("{unit}.py"));
            let meta = path.symlink_metadata().map_err(|_| denied())?;
            if !meta.is_file()
                || meta.uid() != 0
                || meta.mode() & 0o6022 != 0
                || !(1..=262144).contains(&meta.len())
            {
                return Err(denied());
            }
            modules.push(Stamp::new(meta));
        }
        Ok(Self {
            python: system_program("/usr/bin/python3")?,
            compiler: system_program("/usr/bin/gcc")?,
            debugger: system_program("/usr/bin/gdb")?,
            sandbox: system_program(BWRAP)?,
            modules,
        })
    }
}

pub(in crate::orchestration::worker_sessions::workspace) struct Source {
    programs: Chain,
    target: Target,
    relative: String,
    head: String,
    file: Stamp,
    directories: Vec<Stamp>,
    epoch: u64,
    pub(in crate::orchestration::worker_sessions::workspace) sha: String,
}

impl Source {
    pub(in crate::orchestration::worker_sessions::workspace) fn available() -> bool {
        Chain::required().is_ok()
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn capture(
        access: &Access,
        relative: String,
    ) -> Result<Self> {
        if access.scope != super::super::Scope::Debug
            || !Recipe::CObject.accepts(&relative)
            || !relative.ends_with(".public.c")
        {
            return Err(denied());
        }
        let target = access.worktree.clone().ok_or_else(denied)?;
        let head = read_head(&target)?;
        let epoch = access.vault;
        let (file, bytes) = read_file(&target.worktree, &relative, epoch)?;
        if file.size > 8192 {
            return Err(denied());
        }
        let directories = header::parents(&target.worktree, &relative, file.device)?;
        let sha = hex::encode(Sha256::digest(&bytes));
        let selected = Self {
            programs: Chain::required()?,
            target,
            relative,
            head,
            file,
            directories,
            epoch,
            sha,
        };
        selected.check()?;
        Ok(selected)
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn check(&self) -> Result<()> {
        let root = &self.target.worktree;
        if read_head(&self.target)? != self.head
            || Chain::required()? != self.programs
            || header::parents(root, &self.relative, self.file.device)? != self.directories
            || header::member(root, &self.relative, self.file.device)? != self.file
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn bytes(
        &self,
    ) -> Result<Zeroizing<Vec<u8>>> {
        self.check()?;
        let (stamp, data) = read_file(&self.target.worktree, &self.relative, self.epoch)?;
        if stamp != self.file || hex::encode(Sha256::digest(&data)) != self.sha {
            return Err(denied());
        }
        self.check()?;
        Ok(data)
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn preview(&self) -> Value {
        json!({"relativePath":self.relative,"base":self.target.base,"head":self.head,"bytes":self.file.size,"sha256":self.sha})
    }

    pub(in crate::orchestration::worker_sessions::workspace) fn binding(&self) -> Value {
        let tools = &self.programs;
        json!([
            self.preview(),
            self.target.branch,
            self.file.binding(),
            self.epoch,
            self.directories
                .iter()
                .map(Stamp::binding)
                .collect::<Vec<_>>(),
            tools.python.identity(),
            tools.debugger.identity(),
            tools.compiler.identity(),
            tools.sandbox.identity(),
            tools.modules.iter().map(Stamp::binding).collect::<Vec<_>>()
        ])
    }
}
