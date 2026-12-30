//! Exactly one bounded WAV and a content-addressed local model. Never
//! give the host the selected audio path, a RIFF header or another chunk.
use super::{Result, denied};
use crate::orchestration::{
    directory_identity::directory_id,
    executor::EphemeralSecretFilter,
    local_document::file_identity,
    picker_input,
    search_projection::{restricted, sensitive_name},
};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};
use taomni_local_voice_api::{ModelSelection, SAMPLE_RATE};
use zeroize::Zeroizing;

pub(super) const MIN: usize = SAMPLE_RATE / 4;
pub(super) const MAX: usize = SAMPLE_RATE * 30;
const HEADER: usize = 44;
const CAP: usize = HEADER + 2 * MAX;

fn u16_at(data: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([data[offset], data[offset + 1]])
}
fn u32_at(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(data[offset..offset + 4].try_into().expect("fixed header"))
}

pub(super) fn samples(bytes: &[u8]) -> Result<&[u8]> {
    // Bound before reading any field. Reject all extensions, alternate
    // layouts, metadata, duplicate chunks, padding, odd lengths and tails.
    let n = bytes.len();
    if !(HEADER + 2 * MIN..=CAP).contains(&n)
        || n % 2 != 0
        || &bytes[..4] != b"RIFF"
        || u32_at(bytes, 4) as usize != n - 8
        || &bytes[8..16] != b"WAVEfmt "
        || u32_at(bytes, 16) != 16
        || u16_at(bytes, 20) != 1
        || u16_at(bytes, 22) != 1
        || u32_at(bytes, 24) != SAMPLE_RATE as u32
        || u32_at(bytes, 28) != 2 * SAMPLE_RATE as u32
        || u16_at(bytes, 32) != 2
        || u16_at(bytes, 34) != 16
        || &bytes[36..40] != b"data"
        || u32_at(bytes, 40) as usize != n - HEADER
    {
        return Err(denied());
    }
    let payload = &bytes[HEADER..];
    if !payload
        .chunks_exact(2)
        .any(|v| i16::from_le_bytes([v[0], v[1]]).unsigned_abs() >= 33)
    {
        return Err(denied());
    }
    Ok(payload)
}

pub(super) fn pcm(data: &[u8]) -> Result<Zeroizing<Vec<f32>>> {
    Ok(Zeroizing::new(
        samples(data)?
            .chunks_exact(2)
            .map(|v| f32::from(i16::from_le_bytes([v[0], v[1]])) / 32768.0)
            .collect(),
    ))
}

#[derive(PartialEq, Eq)]
struct Stamp {
    file: String,
    modified: SystemTime,
    bytes: u64,
    #[cfg(unix)]
    changed: (i64, i64),
}
fn stamp(file: &File) -> Result<Stamp> {
    #[cfg(target_os = "linux")]
    picker_input::local_descriptor(file).map_err(|_| denied())?;
    let m = file.metadata().map_err(|_| denied())?;
    if !m.is_file() {
        return Err(denied());
    }
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    #[cfg(unix)]
    // SAFETY: geteuid takes no arguments and reads only the effective user ID.
    if m.nlink() != 1 || m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o022 != 0 {
        return Err(denied());
    }
    Ok(Stamp {
        file: file_identity(file).map_err(|_| denied())?,
        modified: m.modified().map_err(|_| denied())?,
        bytes: m.len(),
        #[cfg(unix)]
        changed: (m.ctime(), m.ctime_nsec()),
    })
}

#[derive(PartialEq, Eq)]
struct Witness {
    path: PathBuf,
    parent: String,
    identity: Stamp,
}

impl Witness {
    fn open(path: &Path, profile: &Path) -> Result<(Self, picker_input::Input)> {
        let folder = path.parent().ok_or_else(denied)?;
        picker_input::validate_root(folder, profile).map_err(|_| denied())?;
        let parent = directory_id(folder).map_err(|_| denied())?;
        let input = picker_input::input(folder, path).map_err(|_| denied())?;
        let identity = stamp(&input.file)?;
        Ok((
            Self {
                path: path.to_owned(),
                parent,
                identity,
            },
            input,
        ))
    }
    fn check(&self, profile: &Path) -> Result<()> {
        if Self::open(&self.path, profile)?.0 != *self {
            return Err(denied());
        }
        Ok(())
    }
}

pub(super) fn accepted_name(name: &str) -> bool {
    picker_input::normal(name)
        && name.to_ascii_lowercase().ends_with(".wav")
        && !sensitive_name(name)
        && !restricted(name, &EphemeralSecretFilter::new(0, vec![]))
        && !name.chars().any(|c| {
            matches!(c, '\u{061c}' | '\u{feff}' | '\u{2028}' | '\u{2029}'
                | '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{206f}')
        })
}

#[derive(PartialEq, Eq)]
pub(super) struct Choice {
    audio: Witness,
    model: Witness,
    pub name: String,
    pub digest: String,
}

fn audio(profile: &Path, path: &Path) -> Result<(Witness, Zeroizing<Vec<u8>>)> {
    let (entry, input) = Witness::open(path, profile)?;
    if entry.identity.bytes > CAP as u64 {
        return Err(denied());
    }
    let mut raw = Zeroizing::new(Vec::with_capacity(entry.identity.bytes as usize));
    (&input.file)
        .take((CAP + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|_| denied())?;
    if raw.len() as u64 != entry.identity.bytes || stamp(&input.file)? != entry.identity {
        return Err(denied());
    }
    entry.check(profile)?;
    samples(&raw)?;
    Ok((entry, raw))
}

pub(super) fn model_id(id: &str) -> bool {
    matches!(id, "whisper-base" | "whisper-base-q8")
}

use super::model_check::Issue;

fn model(
    profile: &Path,
    selected: &ModelSelection,
    live: &impl Fn() -> bool,
) -> Result<(Witness, picker_input::Input)> {
    verified_model(profile, selected, live).map_err(|_| denied())
}

pub(super) fn inspect_model(
    profile: &Path,
    selected: &ModelSelection,
    live: &impl Fn() -> bool,
) -> std::result::Result<(), Issue> {
    verified_model(profile, selected, live).map(drop)
}

fn verified_model(
    profile: &Path,
    selected: &ModelSelection,
    live: &impl Fn() -> bool,
) -> std::result::Result<(Witness, picker_input::Input), Issue> {
    let cache = crate::models::store::models_root();
    if !model_id(&selected.model_id)
        || cache != selected.models_root
        || !cache.is_absolute()
        || !live()
    {
        return Err(Issue::Changed);
    }
    let def = taomni_asr_models::model(&selected.model_id).map_err(|_| Issue::Changed)?;
    verify_weight(
        profile,
        &taomni_asr_models::version_path(&cache, def),
        def,
        live,
    )
}

fn verify_weight(
    profile: &Path,
    path: &Path,
    definition: &taomni_asr_models::Model,
    live: &impl Fn() -> bool,
) -> std::result::Result<(Witness, picker_input::Input), Issue> {
    if !live() {
        return Err(Issue::Changed);
    }
    let (entry, input) = Witness::open(path, profile).map_err(|_| Issue::Access)?;
    if entry.identity.bytes != definition.bytes || definition.bytes == 0 {
        return Err(Issue::Mismatch);
    }
    let mut reader = &input.file;
    let mut block = Zeroizing::new(vec![0u8; 64 * 1024]);
    let mut hash = Sha256::new();
    let mut remaining = definition.bytes;
    while remaining > 0 {
        if !live() {
            return Err(Issue::Changed);
        }
        let n = reader.read(&mut block).map_err(|_| Issue::Access)?;
        remaining = remaining
            .checked_sub(n as u64)
            .filter(|_| n != 0)
            .ok_or(Issue::Changed)?;
        hash.update(&block[..n]);
    }
    if !live() || stamp(&input.file).map_err(|_| Issue::Changed)? != entry.identity {
        return Err(Issue::Changed);
    }
    entry.check(profile).map_err(|_| Issue::Changed)?;
    if hex::encode(hash.finalize()) != definition.sha256 {
        return Err(Issue::Mismatch);
    }
    Ok((entry, input))
}

#[cfg(test)]
#[path = "model_tests.rs"]
mod model_tests;

impl Choice {
    pub fn capture(
        profile: &Path,
        path: &Path,
        selected: &ModelSelection,
        live: &impl Fn() -> bool,
    ) -> Result<Self> {
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .filter(|v| accepted_name(v))
            .ok_or_else(denied)?;
        let (source, raw) = audio(profile, path)?;
        let digest = hex::encode(Sha256::digest(raw.as_slice()));
        drop(raw);
        let (model, _) = model(profile, selected, live)?;
        source.check(profile)?;
        Ok(Self {
            audio: source,
            model,
            name: name.to_owned(),
            digest,
        })
    }
    pub fn bytes(&self) -> u64 {
        self.audio.identity.bytes
    }
    pub fn count(&self) -> u64 {
        (self.bytes() - HEADER as u64) / 2
    }
    pub fn check(&self, profile: &Path) -> Result<()> {
        self.audio.check(profile)?;
        self.model.check(profile)
    }
    pub fn pin_model(
        &self,
        profile: &Path,
        selected: &ModelSelection,
        live: &impl Fn() -> bool,
    ) -> Result<picker_input::Input> {
        let (fresh, held) = model(profile, selected, live)?;
        if self.model != fresh {
            return Err(denied());
        }
        Ok(held)
    }
    pub fn verify_audio(&self, profile: &Path) -> Result<Zeroizing<Vec<u8>>> {
        let (fresh, raw) = audio(profile, &self.audio.path)?;
        if fresh != self.audio || self.digest != hex::encode(Sha256::digest(raw.as_slice())) {
            return Err(denied());
        }
        Ok(raw)
    }

    pub fn read(&self, profile: &Path) -> Result<Zeroizing<Vec<f32>>> {
        let raw = self.verify_audio(profile)?;
        pcm(&raw)
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
