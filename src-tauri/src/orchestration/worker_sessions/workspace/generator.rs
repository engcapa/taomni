//! Generate bounded UTF-8 output from one explicitly reviewed Git blob.
//! The project, checkout, credentials and host output paths stay outside.
//! The caller performs a final authority check while spawning the child.
use super::{
    runner,
    source::{Tool, system_program},
};
use crate::orchestration::{
    controlled_exec::check_linux_isolation, linux_sandbox::BWRAP, policy::CapabilityLevel,
    worktrees::WorktreeSetupCommand,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    os::{fd::AsRawFd, unix::net::UnixStream},
    process::Stdio,
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    process::{Child, Command},
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

#[derive(Clone, PartialEq, Eq)]
pub(in crate::orchestration) struct Generator {
    runtime: Tool,
    sandbox: Tool,
    command: WorktreeSetupCommand,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::orchestration) enum Failure {
    Refused,
    Cancelled,
    Unconfirmed,
    Rejected,
    TooLarge,
    Nonzero(u8),
}

type Result<T> = std::result::Result<T, Failure>;
use Failure::*;

fn component(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

pub(in crate::orchestration) fn script(command: &WorktreeSetupCommand) -> Option<String> {
    command.reviewed_output.as_ref()?;
    let args: Vec<_> = command.args.iter().map(String::as_str).collect();
    let (file, ext) = match (command.program.as_str(), args.as_slice()) {
        ("python3", ["-I", "-B", "-S", file]) => (*file, ".py"),
        ("node", ["--no-addons", file]) => (*file, ".mjs"),
        _ => return None,
    };
    if !component(file.strip_suffix(ext)?) {
        return None;
    }
    let cwd = &command.relative_cwd;
    if cwd == "." {
        return Some(file.to_owned());
    }
    if cwd.len() > 256 || cwd.split('/').count() > 8 || !cwd.split('/').all(component) {
        return None;
    }
    Some(format!("{cwd}/{file}"))
}

impl Generator {
    pub(in crate::orchestration) fn resolve(command: &WorktreeSetupCommand) -> Result<Self> {
        script(command).ok_or(Refused)?;
        let name = match command.program.as_str() {
            "python3" => "/usr/bin/python3",
            "node" => "/usr/bin/node",
            _ => return Err(Refused),
        };
        Ok(Self {
            command: command.clone(),
            runtime: system_program(name).map_err(|_| Refused)?,
            sandbox: system_program(BWRAP).map_err(|_| Refused)?,
        })
    }

    pub(in crate::orchestration) fn binding(&self) -> String {
        hex::encode(Sha256::digest(
            json!([
                "worktree.setup.linux-offline-v1",
                self.command,
                self.runtime.identity(),
                self.sandbox.identity(),
            ])
            .to_string(),
        ))
    }

    pub(in crate::orchestration) fn current(&self) -> bool {
        Self::resolve(&self.command).is_ok_and(|item| item == *self)
    }

    pub(in crate::orchestration) async fn run(
        &self,
        content: Zeroizing<String>,
        stop: CancellationToken,
        live: impl Fn() -> bool + Send + Sync + Clone + 'static,
        launch: impl FnOnce(&mut Command) -> Option<Child> + Send,
    ) -> Result<Zeroizing<String>> {
        let fresh = live.clone();
        let cancel = stop.clone();
        let input = tokio::task::spawn_blocking(move || {
            let active = || !cancel.is_cancelled() && fresh();
            if !active() || content.is_empty() || content.len() > 8192 {
                return Err(Refused);
            }
            let proof = check_linux_isolation(&active);
            if proof.network_isolation != CapabilityLevel::Supported
                || proof.filesystem_sandbox != CapabilityLevel::Supported
                || !active()
            {
                return Err(Refused);
            }
            runner::sealed(content.as_bytes()).map_err(|_| Refused)
        })
        .await
        .map_err(|_| Refused)??;
        let (reader, writer) = UnixStream::pair().map_err(|_| Refused)?;
        if input.as_raw_fd() <= 2 || writer.as_raw_fd() <= 2 || stop.is_cancelled() || !live() {
            return Err(Refused);
        }
        reader.set_nonblocking(true).map_err(|_| Refused)?;
        let reader = tokio::net::UnixStream::from_std(reader).map_err(|_| Refused)?;
        let path = script(&self.command).ok_or(Refused)?;
        let folder = if self.command.relative_cwd == "." {
            "/review".to_owned()
        } else {
            format!("/review/{}", self.command.relative_cwd)
        };
        let sources = vec![(format!("/review/{path}"), input)];
        let mut cmd = runner::isolated(&self.sandbox.path, &sources, writer.as_raw_fd(), &folder);
        cmd.arg(&self.runtime.path)
            .args(&self.command.args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        if !self.current() {
            return Err(Refused);
        }
        let mut child = launch(&mut cmd).ok_or(Refused)?;
        drop(cmd);
        drop(sources);
        drop(writer);
        let mut stdout = child.stdout.take().ok_or(Unconfirmed)?.take(8193);
        let mut status = reader.take(4097);
        let mut bytes = Zeroizing::new(Vec::new());
        let mut evidence = Vec::new();
        let done = async {
            let (exit, _, _) = tokio::try_join!(
                child.wait(),
                stdout.read_to_end(&mut bytes),
                status.read_to_end(&mut evidence)
            )
            .map_err(|_| Unconfirmed)?;
            runner::status(&evidence, exit.code()).map_err(|_| Unconfirmed)
        };
        let invalidated = async {
            loop {
                tokio::time::sleep(Duration::from_millis(125)).await;
                if !live() {
                    break;
                }
            }
        };
        let outcome = tokio::select! {
            biased;
            _=stop.cancelled()=>None,
            _=invalidated=>None,
            _=tokio::time::sleep(Duration::from_secs(15))=>None,
            result=done=>Some(result),
        };
        let Some(Ok(code)) = outcome else {
            let _ = child.start_kill();
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            // Launcher exit alone cannot prove the actual program exited.
            return Err(Unconfirmed);
        };
        if !live() || stop.is_cancelled() {
            return Err(Cancelled);
        }
        if code != 0 {
            return Err(Nonzero(code));
        }
        if bytes.len() > 8192 {
            return Err(TooLarge);
        }
        if !self.current() {
            return Err(Rejected);
        }
        let body = std::str::from_utf8(&bytes).map_err(|_| Rejected)?;
        Ok(Zeroizing::new(body.to_owned()))
    }
}
