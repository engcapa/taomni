//! One explicitly public question, one pinned local GGUF and one delivery
//! to the approved read-only worker. No chat history or network model API.
use super::{Access, Failure, OrchestrationService, Projection, Result, Review, Scope, denied};
use crate::orchestration::{
    cli_install::resolve_managed_cli_binary,
    executor::EphemeralSecretFilter,
    linux_sandbox::BWRAP,
    model_artifacts::reader::{self, Image},
    model_gateway::fingerprint,
    search_projection::restricted,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio_util::sync::CancellationToken;
use zeroize::{Zeroize, Zeroizing};

mod runner;
#[cfg(test)]
pub(super) mod tests;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const OUTPUT: u32 = 128;
const MAX_PROMPT: usize = 768;

#[derive(Clone, PartialEq, Eq)]
struct Program {
    path: PathBuf,
    stamp: (u64, u64, i64, i64, u64),
}

impl Program {
    fn capture(path: &Path, system: bool) -> Result<Self> {
        let meta = path.symlink_metadata().map_err(|_| denied())?;
        if !path.is_absolute()
            || path.canonicalize().map_err(|_| denied())? != path
            || !meta.is_file()
            || meta.mode() & 0o6022 != 0
            || meta.mode() & 0o111 == 0
            || meta.len() == 0
            || meta.len() > 256 * 1024 * 1024
            || meta.nlink() != 1
            || (meta.uid() != 0 && (system || meta.uid() != unsafe { libc::geteuid() }))
        {
            return Err(denied());
        }
        let parent = path
            .parent()
            .ok_or_else(denied)?
            .symlink_metadata()
            .map_err(|_| denied())?;
        if !parent.is_dir()
            || parent.mode() & 0o022 != 0
            || (parent.uid() != 0 && (system || parent.uid() != unsafe { libc::geteuid() }))
        {
            return Err(denied());
        }
        Ok(Self {
            path: path.into(),
            stamp: (
                meta.dev(),
                meta.ino(),
                meta.ctime(),
                meta.ctime_nsec(),
                meta.len(),
            ),
        })
    }
    fn companion() -> Result<Self> {
        #[cfg(test)]
        if let Some(path) = tests::COMPANION.with(|p| p.borrow().clone()) {
            return Self::capture(&path, false);
        }
        let exe = std::env::current_exe().map_err(|_| denied())?;
        let cli = resolve_managed_cli_binary(&exe)?;
        Self::capture(&cli.path, false)
    }
}

pub(super) fn configured() -> bool {
    cfg!(target_pointer_width = "64")
        && Program::capture(Path::new(BWRAP), true).is_ok()
        && Program::companion().is_ok()
}

pub(super) fn available(owner: &OrchestrationService) -> Result<Value> {
    if !configured() {
        return Err(denied());
    }
    Ok(json!({"status":"models","models":reader::present(owner)?}))
}

fn public_text(value: &str, limit: usize, vault: u64) -> bool {
    !value.trim().is_empty()
        && value.len() <= limit
        && !value.contains("<|")
        && !value.contains("|>")
        && !value.to_ascii_lowercase().contains("<think")
        && !value.to_ascii_lowercase().contains("</think")
        && !value.contains([
            '\r', '\u{200b}', '\u{200c}', '\u{200d}', '\u{feff}', '\u{fffd}',
        ])
        && !restricted(value, &EphemeralSecretFilter::new(vault, vec![]))
}

pub(super) struct Input {
    image: Image,
    cli: Program,
    cli_sha: String,
    sandbox: Program,
    prompt: Zeroizing<String>,
    vault: u64,
    binding: String,
}

impl Input {
    pub(super) fn capture(
        owner: &OrchestrationService,
        access: &Access,
        model_id: &str,
        prompt: String,
    ) -> Result<Self> {
        let prompt = Zeroizing::new(prompt);
        if access.scope != Scope::Chat
            || !public_text(&prompt, MAX_PROMPT, access.vault)
            || !configured()
        {
            return Err(denied());
        }
        let image = Image::open(owner, model_id)?;
        let cli = Program::companion()?;
        let cli_sha = fingerprint(&cli.path)?;
        let sandbox = Program::capture(Path::new(BWRAP), true)?;
        // A private random salt prevents short public questions from being
        // recovered by matching a stored operation digest against a wordlist.
        let mut hash = Sha256::new();
        hash.update(b"taomni.local-llm.review.v1\0");
        hash.update(uuid::Uuid::new_v4().as_bytes());
        hash.update(image.details().to_string());
        hash.update(&cli_sha);
        hash.update(prompt.as_bytes());
        let binding = hex::encode(hash.finalize());
        Ok(Self {
            image,
            cli,
            cli_sha,
            sandbox,
            prompt,
            vault: access.vault,
            binding,
        })
    }
    pub(super) fn preview(&self) -> Value {
        json!({"model":self.image.details(),"version":VERSION,"promptBytes":self.prompt.len(),
            "promptSha256":hex::encode(Sha256::digest(self.prompt.as_bytes())),
            "maxTokens":OUTPUT,"action":super::CHAT,"cliSha256":self.cli_sha})
    }
    pub(super) fn digest(&self) -> String {
        self.binding.clone()
    }
    pub(super) fn check(&self) -> Result<()> {
        self.image.check()?;
        if Program::capture(Path::new(BWRAP), true)? != self.sandbox
            || Program::capture(&self.cli.path, false)? != self.cli
        {
            return Err(denied());
        }
        Ok(())
    }
    fn request(&self, token: &str) -> Result<Zeroizing<Vec<u8>>> {
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Frame<'a> {
            model_id: &'a str,
            version: &'a str,
            review: &'a str,
            prompt: &'a str,
        }
        serde_json::to_vec(&Frame {
            model_id: self.image.id(),
            version: VERSION,
            review: token,
            prompt: &self.prompt,
        })
        .map(Zeroizing::new)
        .map_err(|_| denied())
    }
    pub(super) fn response(&self, id: &str, answer: &Answer) -> Result<Value> {
        if self.image.id() != answer.model_id || !answer.valid(self.vault) {
            return Err(denied());
        }
        Ok(
            json!({"operationId":id,"action":super::CHAT,"modelId":answer.model_id,
            "text":answer.text,"inputTokens":answer.input_tokens,
            "outputTokens":answer.output_tokens,"limited":answer.limited}),
        )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Answer {
    version: String,
    pub(super) review: String,
    model_id: String,
    text: String,
    input_tokens: u32,
    output_tokens: u32,
    limited: bool,
}
impl Drop for Answer {
    fn drop(&mut self) {
        self.text.zeroize();
    }
}
impl Answer {
    fn valid(&self, vault: u64) -> bool {
        self.version == VERSION
            && (1..=896).contains(&self.input_tokens)
            && (1..=OUTPUT).contains(&self.output_tokens)
            && self.limited == (self.output_tokens == OUTPUT)
            && public_text(&self.text, 4096, vault)
    }
    fn parse(bytes: &[u8], review: &str, model: &str, vault: u64) -> Result<Self> {
        if bytes.len() > 16 * 1024 {
            return Err(denied());
        }
        let answer: Self = serde_json::from_slice(bytes).map_err(|_| denied())?;
        if answer.review != review || answer.model_id != model || !answer.valid(vault) {
            return Err(denied());
        }
        Ok(answer)
    }
}

pub(super) async fn run(
    review: Arc<Review>,
    stop: CancellationToken,
) -> std::result::Result<Projection, Failure> {
    runner::run(review, stop).await.map(Projection::Chat)
}
