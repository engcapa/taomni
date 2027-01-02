//! Feishu managed storage. The existing AEAD record codec keeps business
//! spaces independent of the control directory and of the recovery credential.
mod channel;
use crate::SpaceKey;
use aes_gcm::aead::{OsRng, rand_core::RngCore};
pub use channel::{DeviceKey, Frame, Message, Route};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

pub type Result<T> = std::result::Result<T, String>;
pub fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn encode<T: Serialize>(data: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(data).map_err(|_| "INTEGRITY".into())
}
fn invalid<E>(_: E) -> String {
    "INTEGRITY".into()
}
fn wrong<E>(_: E) -> String {
    "WRONG_RECOVERY".into()
}

pub struct Recovery {
    pub id: Uuid,
    pub generation: u64,
    secret: SpaceKey,
}
impl Recovery {
    pub fn generate() -> Result<Self> {
        let secret = SpaceKey::generate().map_err(invalid)?;
        Ok(Self {
            id: secret.namespace(),
            generation: 1,
            secret,
        })
    }
    pub fn code(&self) -> Zeroizing<String> {
        let mut code = Zeroizing::new(format!(
            "TS2-{:016x}.{}",
            self.generation,
            self.secret.recovery_code().as_str()
        ));
        let sum = digest(code.as_bytes());
        code.push('.');
        code.push_str(&sum[..12]);
        code
    }
    pub fn parse(raw: &str) -> Result<Self> {
        let code = raw.trim();
        let err = "WRONG_RECOVERY";
        if code.len() != 104 || !code.is_ascii() {
            return Err(err.into());
        }
        let (prefix, tail) = code
            .strip_prefix("TS2-")
            .and_then(|x| x.split_once('.'))
            .ok_or(err)?;
        let generation = u64::from_str_radix(prefix, 16).map_err(wrong)?;
        if generation == 0 {
            return Err(err.into());
        }
        let secret = SpaceKey::parse(tail.split_once('.').ok_or(err)?.0).map_err(wrong)?;
        let answer = Self {
            id: secret.namespace(),
            generation,
            secret,
        };
        if answer.code().as_str() != code {
            return Err(err.into());
        }
        Ok(answer)
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    Notes,
    Totp,
    Files,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub id: Uuid,
    pub scope: Scope,
    pub folder: String,
    pub code: String,
}
impl Drop for Item {
    fn drop(&mut self) {
        self.code.zeroize();
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub id: Uuid,
    pub key: String,
    pub name: String,
    pub platform: String,
}
impl Device {
    pub fn validate(&self) -> Result<()> {
        if self.id.is_nil()
            || hex::decode(&self.key).map_err(invalid)?.len() != 32
            || self.key == "00".repeat(32)
            || !matches!(self.platform.as_str(), "linux" | "windows" | "macos")
            || self.name.trim().is_empty()
            || self.name.len() > 96
            || self.name.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
        {
            return Err("INVALID_INPUT".into());
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub devices: Vec<Device>,
    pub items: Vec<Item>,
}
impl Catalog {
    pub fn register(&mut self, device: Device) -> Result<()> {
        device.validate()?;
        if self.devices.contains(&device) {
            return Ok(());
        }
        if self
            .devices
            .iter()
            .any(|d| d.id == device.id || d.key == device.key)
        {
            return Err("PAIR_MISMATCH".into());
        }
        if self.devices.len() >= 64 {
            return Err("LIMIT_EXCEEDED".into());
        }
        self.devices.push(device);
        Ok(())
    }
    pub fn insert(&mut self, item: Item) -> Result<()> {
        if self.items.len() >= 256 {
            return Err("LIMIT_EXCEEDED".into());
        }
        if self.items.iter().any(|i| {
            i.id == item.id
                || i.folder == item.folder
                || (i.scope == item.scope && i.scope != Scope::Files)
        }) {
            return Err("NAME_CONFLICT".into());
        }
        if item.id.is_nil() || item.folder.is_empty() || item.code.is_empty() {
            return Err("INTEGRITY".into());
        }
        self.items.push(item);
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct Master {
    data: String,
    signing: [u8; 32],
}
impl Drop for Master {
    fn drop(&mut self) {
        self.data.zeroize();
        self.signing.zeroize();
    }
}
pub struct Directory {
    master: Master,
    pub catalog: Catalog,
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Commit {
    pub format: u16,
    pub id: Uuid,
    pub generation: u64,
    pub operation: Uuid,
    pub ancestors: Vec<String>,
    pub authority: String,
    pub routes: Vec<(Uuid, String)>,
    pub candidate: String,
    sealed: String,
    signature: String,
}
#[derive(Serialize, Deserialize)]
pub struct Publication {
    pub commit: Commit,
    pub candidate: Vec<u8>,
}

impl Commit {
    fn signed(&self, context: &str) -> Result<Vec<u8>> {
        encode(&(
            "taomni/directory/2",
            context,
            self.format,
            self.id,
            self.generation,
            self.operation,
            &self.ancestors,
            &self.authority,
            &self.routes,
            &self.candidate,
            &self.sealed,
        ))
    }
    pub fn revision(&self) -> usize {
        self.ancestors.len() + 1
    }
    pub fn hash(&self) -> Result<String> {
        Ok(digest(&encode(self)?))
    }
    pub fn identity(&self, id: Uuid) -> Result<&str> {
        self.routes
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, k)| k.as_str())
            .ok_or_else(|| "ACCESS_REVOKED".into())
    }
    pub fn verify(&self, context: &str) -> Result<()> {
        if self.format != 2
            || self.generation == 0
            || self.operation.is_nil()
            || self.ancestors.len() > 4096
            || self.routes.is_empty()
            || self.routes.len() > 64
        {
            return Err("INCOMPATIBLE".into());
        }
        let public: [u8; 32] = hex::decode(&self.authority)
            .map_err(invalid)?
            .try_into()
            .map_err(invalid)?;
        let signature = Signature::from_slice(&hex::decode(&self.signature).map_err(invalid)?)
            .map_err(invalid)?;
        VerifyingKey::from_bytes(&public)
            .map_err(invalid)?
            .verify_strict(&self.signed(context)?, &signature)
            .map_err(invalid)
    }
    pub fn extends(&self, revision: usize, hash: &str) -> Result<()> {
        if revision == 0 {
            return Ok(());
        }
        if self.revision() < revision {
            return Err("HISTORY_MISSING".into());
        }
        if self.revision() == revision && self.hash()? == hash
            || self.ancestors.get(revision - 1).is_some_and(|s| s == hash)
        {
            Ok(())
        } else {
            Err("FORKED".into())
        }
    }
}

impl Directory {
    pub fn create(first: Device) -> Result<Self> {
        let mut signing = [0u8; 32];
        OsRng.try_fill_bytes(&mut signing).map_err(invalid)?;
        let data = SpaceKey::generate()
            .map_err(invalid)?
            .recovery_code()
            .to_string();
        let mut catalog = Catalog {
            devices: vec![],
            items: vec![],
        };
        catalog.register(first)?;
        Ok(Self {
            master: Master { signing, data },
            catalog,
        })
    }
    fn key(&self) -> Result<SpaceKey> {
        SpaceKey::parse(&self.master.data).map_err(invalid)
    }
    fn routes(&self) -> Vec<(Uuid, String)> {
        self.catalog
            .devices
            .iter()
            .map(|d| (d.id, d.key.clone()))
            .collect()
    }
    fn authority(&self) -> String {
        hex::encode(
            SigningKey::from_bytes(&self.master.signing)
                .verifying_key()
                .as_bytes(),
        )
    }
    pub fn publish(
        &self,
        context: &str,
        recovery: &Recovery,
        previous: Option<&Commit>,
    ) -> Result<Publication> {
        let mut ancestors = vec![];
        if let Some(prev) = previous {
            prev.verify(context)?;
            if prev.id != recovery.id
                || prev.authority != self.authority()
                || prev.generation != recovery.generation
            {
                return Err("STALE_REVIEW".into());
            }
            ancestors = prev.ancestors.clone();
            ancestors.push(prev.hash()?);
        }
        let operation = Uuid::new_v4();
        let label = format!(
            "keyset/2/{context}/{}/{}/{operation}",
            recovery.id, recovery.generation
        );
        let candidate = self.key()?.seal(&label, &self.catalog).map_err(invalid)?;
        let sealed = hex::encode(
            recovery
                .secret
                .seal(&format!("master/{label}"), &self.master)
                .map_err(invalid)?,
        );
        let mut commit = Commit {
            format: 2,
            id: recovery.id,
            generation: recovery.generation,
            operation,
            ancestors,
            authority: self.authority(),
            routes: self.routes(),
            candidate: digest(&candidate),
            sealed,
            signature: String::new(),
        };
        commit.signature = hex::encode(
            SigningKey::from_bytes(&self.master.signing)
                .sign(&commit.signed(context)?)
                .to_bytes(),
        );
        commit.verify(context)?;
        Ok(Publication { commit, candidate })
    }
    pub fn open(
        context: &str,
        recovery: &Recovery,
        commit: &Commit,
        candidate: &[u8],
    ) -> Result<Self> {
        commit.verify(context)?;
        if commit.id != recovery.id || commit.generation != recovery.generation {
            return Err("WRONG_RECOVERY".into());
        }
        if digest(candidate) != commit.candidate {
            return Err("INTEGRITY".into());
        }
        let label = format!(
            "keyset/2/{context}/{}/{}/{}",
            commit.id, commit.generation, commit.operation
        );
        let master: Master = recovery
            .secret
            .open(
                &format!("master/{label}"),
                &hex::decode(&commit.sealed).map_err(invalid)?,
            )
            .map_err(wrong)?;
        let data = SpaceKey::parse(&master.data).map_err(invalid)?;
        let catalog = data.open(&label, candidate).map_err(invalid)?;
        let directory = Self { master, catalog };
        if directory.authority() != commit.authority || directory.routes() != commit.routes {
            return Err("INTEGRITY".into());
        }
        Ok(directory)
    }
}
#[cfg(test)]
mod tests;
