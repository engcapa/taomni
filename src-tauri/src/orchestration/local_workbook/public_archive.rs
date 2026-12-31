//! Fresh native choices for public ZIP metadata. Reuse the guarded local
//! descriptor and identity checks, never an Office review or an archive path
//! supplied through IPC. No archive member is extracted to the filesystem.
use super::*;
use crate::orchestration::{picker_input, search_projection::sensitive_name};
use zeroize::Zeroize;

type Entry = (String, usize);

pub(in crate::orchestration) struct PublicArchive {
    profile: PathBuf,
    path: PathBuf,
    file: source::Object,
    name: String,
    digest: String,
    entries: Vec<Entry>,
}

impl Drop for PublicArchive {
    fn drop(&mut self) {
        self.name.zeroize();
        self.digest.zeroize();
        for (name, _) in &mut self.entries {
            name.zeroize();
        }
    }
}

pub(in crate::orchestration) fn permitted_projection(text: &str) -> bool {
    ![
        "passcode",
        "credential",
        "accesskey",
        "private",
        "token",
        "secret",
        "bearer",
        "password",
        "passwd",
        "passphrase",
        "auth",
        "cookie",
        "vault",
        "apikey",
        "api_key",
        "api-key",
        "ssh",
        "otp",
        "session",
        "wallet",
        "recovery",
        "kubeconfig",
        "netrc",
        "shadow",
        "id_rsa",
        "id_ecdsa",
        "id_ed25519",
    ]
    .iter()
    .any(|blocked| text.contains(blocked))
        && !text
            .as_bytes()
            .windows(8)
            .any(|s| s.iter().all(u8::is_ascii_digit))
}

fn stem(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    (1..=20).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.ends_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        && picker_input::normal(name)
        && !sensitive_name(name)
        && permitted_projection(&lower)
        && !lower.split(['_', '-']).any(|token| {
            matches!(
                token,
                "env" | "pin" | "pw" | "pwd" | "key" | "keys" | "seed" | "mfa" | "jwt"
            )
        })
}

fn supported(path: &str) -> bool {
    let Some((base, extension)) = path.rsplit_once('.') else {
        return false;
    };
    (1..=96).contains(&path.len())
        && matches!(
            extension,
            "txt" | "md" | "csv" | "json" | "toml" | "xml" | "yaml" | "yml"
        )
        && base.len() <= 23
        && base.split('/').count() <= 4
        && base.split('/').all(stem)
}

// Reject case aliases of an intermediate directory as well as duplicate
// filenames. A segment cannot double as a filename because stems have no dot.
fn permitted(entries: &[Entry], epoch: u64) -> bool {
    let mut directories = std::collections::BTreeMap::new();
    entries.iter().all(|(name, _)| {
        !sensitive_name(name)
            && source::permitted(name, epoch)
            && name.match_indices('/').all(|(end, _)| {
                let directory = &name[..end];
                *directories
                    .entry(directory.to_ascii_lowercase())
                    .or_insert(directory)
                    == directory
            })
    })
}

impl PublicArchive {
    pub fn choose(
        profile: &Path,
        path: PathBuf,
        epoch: u64,
        live: &dyn Fn() -> bool,
    ) -> Result<Self> {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(denied)?;
        let base = name.strip_suffix(".zip").ok_or_else(denied)?;
        if !cfg!(target_os = "linux") || !stem(base) || !source::permitted(name, epoch) || !live() {
            return Err(denied());
        }
        let (file, bytes, digest) = source::observe(profile, &path, live)?;
        let entries = viewer::checked_inventory(&bytes, supported, live).map_err(|_| denied())?;
        if !permitted(&entries, epoch) || !live() {
            return Err(denied());
        }
        let result = Self {
            profile: profile.to_owned(),
            name: name.to_owned(),
            path,
            file,
            digest,
            entries,
        };
        result.unchanged()?;
        Ok(result)
    }
    pub fn details(&self) -> Value {
        json!({"name":self.name,"digest":self.digest,"bytes":self.file.size,
               "entries":self.entries.iter().map(|(path,bytes)| json!({"path":path,"bytes":bytes})).collect::<Vec<_>>()})
    }
    pub fn binding(&self) -> (&str, &str, u64, &[Entry]) {
        (&self.name, &self.digest, self.file.size, &self.entries)
    }
    pub fn selected(&self, indexes: &[u32]) -> Result<Vec<(&str, usize)>> {
        if !(1..=16).contains(&indexes.len()) || !indexes.windows(2).all(|pair| pair[0] < pair[1]) {
            return Err(denied());
        }
        let selected = indexes
            .iter()
            .map(|i| {
                self.entries
                    .get(i.checked_sub(1).ok_or_else(denied)? as usize)
                    .map(|(name, bytes)| (name.as_str(), *bytes))
                    .ok_or_else(denied)
            })
            .collect::<Result<Vec<_>>>()?;
        let mut joined = zeroize::Zeroizing::new(String::new());
        for (path, _) in &selected {
            let base = path.rsplit_once('.').ok_or_else(denied)?.0;
            joined.extend(
                base.chars()
                    .filter(char::is_ascii_alphanumeric)
                    .map(|c| c.to_ascii_lowercase()),
            );
        }
        if !permitted_projection(&joined) {
            return Err(denied());
        }
        Ok(selected)
    }
    pub fn unchanged(&self) -> Result<()> {
        source::unchanged(&self.path, &self.file)
    }
    pub fn recheck(&self, live: &dyn Fn() -> bool) -> Result<()> {
        let (file, _, digest) = source::observe(&self.profile, &self.path, live)?;
        if file != self.file || digest != self.digest || !live() {
            return Err(denied());
        }
        Ok(())
    }
    pub fn verify(&self, live: &dyn Fn() -> bool) -> Result<()> {
        let (file, bytes, digest) = source::observe(&self.profile, &self.path, live)?;
        if file != self.file
            || digest != self.digest
            || viewer::checked_inventory(&bytes, supported, live).map_err(|_| denied())?
                != self.entries
            || !live()
        {
            return Err(denied());
        }
        self.unchanged()
    }
}
