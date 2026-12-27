//! Pairing secrets never enter logs or the persisted device file.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeviceCapability {
    Observe,
    Reply,
    Approve,
    Operate,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DeviceCapabilities {
    pub observe: bool,
    pub reply: bool,
    pub approve: bool,
    pub operate: bool,
}

impl Default for DeviceCapabilities {
    fn default() -> Self {
        Self {
            observe: true,
            reply: true,
            approve: false,
            operate: false,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Device {
    pub device_id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub origin: Option<String>,
    pub created_at: i64,
    pub last_used_at: i64,
    pub token_hash: String,
    #[serde(default)]
    pub capabilities: DeviceCapabilities,
    #[serde(default)]
    handover_epoch: i64,
    #[serde(default)]
    capability_revision: u64,
    #[serde(default)]
    reply_epoch: u64,
    #[serde(skip, default)]
    pub person_verified_at: Option<i64>,
}

/// Only the authenticated device's capability fence; never any peer identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeviceAuthority {
    pub capabilities: DeviceCapabilities,
    pub revision: u64,
    pub reply_epoch: u64,
}

impl DeviceAuthority {
    pub fn reply_allowed(self) -> bool {
        self.capabilities.observe && self.capabilities.reply
    }
}

const TOKEN_LIFETIME: i64 = 90 * 86400;
const TOKEN_IDLE: i64 = 30 * 86400;
fn valid(device: &Device, now: i64) -> bool {
    now < device.created_at.saturating_add(TOKEN_LIFETIME)
        && now < device.last_used_at.saturating_add(TOKEN_IDLE)
}
pub struct Auth {
    path: Option<PathBuf>,
    pub devices: Vec<Device>,
    code: Option<(String, Instant)>,
    failures: HashMap<String, (Instant, u32)>,
    pub failed_attempts: u64,
    tickets: HashMap<String, (String, Option<String>, Instant)>,
    person_challenges: HashMap<String, (String, Instant)>,
}

pub fn secret() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}
fn hash(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}
// Both operands are SHA-256 hex digests, always the same length. No early exit.
fn equal(a: &str, b: &str) -> bool {
    use subtle::ConstantTimeEq;
    bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}
impl Default for Auth {
    fn default() -> Self {
        Self {
            path: None,
            devices: vec![],
            code: None,
            failures: HashMap::new(),
            failed_attempts: 0,
            tickets: HashMap::new(),
            person_challenges: HashMap::new(),
        }
    }
}
impl Auth {
    pub fn clear_ephemeral(&mut self) {
        self.code = None;
        self.tickets.clear();
        self.person_challenges.clear();
    }
    pub fn load(&mut self, path: PathBuf) -> Result<(), String> {
        self.clear_ephemeral();
        self.devices = match std::fs::read(&path) {
            Ok(bytes) => {
                serde_json::from_slice(&bytes).map_err(|_| "Invalid mobile device store")?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(_) => return Err("Cannot read mobile device store".into()),
        };
        self.path = Some(path);
        Ok(())
    }
    fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let dir = path.parent().ok_or("Invalid device store path")?;
        std::fs::create_dir_all(dir).map_err(|_| "Cannot create device store")?;
        let mut file =
            tempfile::NamedTempFile::new_in(dir).map_err(|_| "Cannot write device store")?;
        serde_json::to_writer(file.as_file_mut(), &self.devices)
            .map_err(|_| "Cannot write device store")?;
        file.as_file()
            .sync_all()
            .map_err(|_| "Cannot sync device store")?;
        file.persist(path)
            .map_err(|_| "Cannot publish device store")?;
        Ok(())
    }
    fn synchronize_revocation(&mut self) {
        if self.path.as_ref().is_some_and(|p| !p.is_file()) {
            self.devices.clear();
            self.tickets.clear();
        }
    }
    pub fn pairing_code(&mut self) -> String {
        let code = Uuid::new_v4().simple().to_string(); // 122 random bits, 5 minutes
        self.code = Some((hash(&code), Instant::now() + Duration::from_secs(300)));
        code
    }
    pub fn pair(
        &mut self,
        label: &str,
        code: &str,
        origin: Option<String>,
        source: &str,
    ) -> Result<serde_json::Value, String> {
        self.synchronize_revocation();
        let now = Instant::now();
        self.failures.retain(|_, (until, _)| *until > now);
        let correct = self
            .code
            .as_ref()
            .is_some_and(|(expected, until)| *until > now && equal(expected, &hash(code)));
        // A reverse proxy is an untrusted shared source. Still throttle invalid
        // attempts, but never let that shared bucket deny a valid 122-bit code.
        let shared = source
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
        if self.failures.get(source).is_some_and(|(_, n)| *n >= 5) && !(shared && correct) {
            return Err("rate_limited".into());
        }
        if !correct {
            if !self.failures.contains_key(source) && self.failures.len() >= 1024 {
                let oldest = self
                    .failures
                    .iter()
                    .min_by_key(|(_, (until, _))| *until)
                    .map(|(key, _)| key.clone());
                if let Some(key) = oldest {
                    self.failures.remove(&key);
                }
            }
            self.failures
                .entry(source.to_owned())
                .or_insert((now + Duration::from_secs(300), 0))
                .1 += 1;
            self.failed_attempts += 1;
            log::warn!(
                "Mobile pairing rejected: source={source}, failures={}",
                self.failed_attempts
            );
            return Err("invalid_or_expired_code".into());
        }
        self.devices
            .retain(|device| valid(device, chrono::Utc::now().timestamp()));
        if self.devices.len() >= 256 {
            return Err("device_limit".into());
        }
        let token = secret();
        let device = Device {
            device_id: Uuid::new_v4().to_string(),
            label: label.chars().take(80).collect(),
            origin,
            created_at: chrono::Utc::now().timestamp(),
            last_used_at: chrono::Utc::now().timestamp(),
            token_hash: hash(&token),
            capabilities: DeviceCapabilities::default(),
            handover_epoch: 0,
            capability_revision: 0,
            reply_epoch: 0,
            person_verified_at: None,
        };
        let device_id = device.device_id.clone();
        self.devices.push(device);
        if let Err(e) = self.save() {
            self.devices.pop();
            return Err(e);
        }
        self.code = None;
        Ok(serde_json::json!({ "device_id": device_id, "token": token }))
    }
    pub fn authenticate(&mut self, token: &str) -> Option<String> {
        if self.path.as_ref().is_some_and(|p| !p.is_file()) {
            self.devices.clear();
            self.tickets.clear();
            return None;
        }
        let now = chrono::Utc::now().timestamp();
        let digest = hash(token);
        let device = self
            .devices
            .iter_mut()
            .find(|d| valid(d, now) && equal(&d.token_hash, &digest))?;
        let checkpoint = now - device.last_used_at >= 300;
        device.last_used_at = now;
        let id = device.device_id.clone();
        if checkpoint && self.save().is_err() {
            return None;
        }
        Some(id)
    }
    pub fn paired_origin(&self, origin: &str) -> bool {
        self.devices.iter().any(|d| {
            valid(d, chrono::Utc::now().timestamp()) && d.origin.as_deref() == Some(origin)
        })
    }
    pub fn exists(&self, id: &str) -> bool {
        !self.path.as_ref().is_some_and(|p| !p.is_file())
            && self
                .devices
                .iter()
                .any(|d| d.device_id == id && valid(d, chrono::Utc::now().timestamp()))
    }
    pub fn revoke(&mut self, id: &str) -> Result<(), String> {
        self.synchronize_revocation();
        let previous = self.devices.clone();
        self.devices.retain(|d| d.device_id != id);
        if let Err(e) = self.save() {
            self.devices = previous;
            return Err(e);
        }
        self.tickets.retain(|_, (d, _, _)| d != id);
        Ok(())
    }
    pub fn ticket(&mut self, device: String, origin: Option<String>) -> Result<String, String> {
        self.tickets
            .retain(|_, (_, _, until)| *until > Instant::now());
        if self.tickets.len() >= 1024 {
            return Err("rate_limited".into());
        }
        let ticket = secret();
        self.tickets.insert(
            hash(&ticket),
            (device, origin, Instant::now() + Duration::from_secs(60)),
        );
        Ok(ticket)
    }
    pub fn consume_ticket(&mut self, ticket: &str, origin: Option<&str>) -> Option<String> {
        let (device, expected_origin, until) = self.tickets.remove(&hash(ticket))?;
        (until > Instant::now() && expected_origin.as_deref() == origin && self.exists(&device))
            .then_some(device)
    }
    pub fn flush(&mut self) -> Result<(), String> {
        self.synchronize_revocation();
        self.save()
    }

    pub(crate) fn handover_epoch(&self, id: &str) -> Option<i64> {
        self.devices
            .iter()
            .find(|d| {
                d.device_id == id
                    && d.capabilities.observe
                    && d.capabilities.operate
                    && self.exists(id)
            })
            .map(|d| d.handover_epoch)
    }

    pub(crate) fn authority_for(&self, id: &str) -> Option<DeviceAuthority> {
        if !self.exists(id) {
            return None;
        }
        self.devices
            .iter()
            .find(|d| d.device_id == id)
            .map(|d| DeviceAuthority {
                capabilities: d.capabilities,
                revision: d.capability_revision,
                reply_epoch: d.reply_epoch,
            })
    }

    pub fn capabilities_for(&self, id: &str) -> Option<DeviceCapabilities> {
        self.devices
            .iter()
            .find(|d| d.device_id == id && valid(d, chrono::Utc::now().timestamp()))
            .map(|d| d.capabilities)
    }

    pub fn set_capabilities(
        &mut self,
        id: &str,
        capabilities: DeviceCapabilities,
    ) -> Result<(), String> {
        self.synchronize_revocation();
        let previous = self.devices.clone();
        let dev = self
            .devices
            .iter_mut()
            .find(|d| d.device_id == id)
            .ok_or_else(|| "device_not_found".to_string())?;
        // A per-device revision also detects loss and regrant that coalesce
        // before a WebSocket can wake. Advance reply epoch on both transitions
        // so a late encrypted edit cannot be resurrected by a new grant.
        let revision = if dev.capabilities != capabilities {
            dev.capability_revision
                .checked_add(1)
                .ok_or("epoch_overflow")?
        } else {
            dev.capability_revision
        };
        let reply_epoch = if (dev.capabilities.observe && dev.capabilities.reply)
            != (capabilities.observe && capabilities.reply)
        {
            dev.reply_epoch.checked_add(1).ok_or("epoch_overflow")?
        } else {
            dev.reply_epoch
        };
        // Persist the fence in the same atomic device file as the capability
        // loss. SQLite cleanup may fail independently or be interrupted.
        if dev.capabilities.observe
            && dev.capabilities.operate
            && !(capabilities.observe && capabilities.operate)
        {
            dev.handover_epoch = dev.handover_epoch.checked_add(1).ok_or("epoch_overflow")?;
        }
        if dev.capabilities.approve && !capabilities.approve {
            dev.person_verified_at = None;
            self.person_challenges.remove(id);
        }
        dev.capability_revision = revision;
        dev.reply_epoch = reply_epoch;
        dev.capabilities = capabilities;
        if let Err(error) = self.save() {
            self.devices = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn has_capability(&self, id: &str, cap: DeviceCapability) -> bool {
        let Some(c) = self.capabilities_for(id) else {
            return false;
        };
        match cap {
            DeviceCapability::Observe => c.observe,
            DeviceCapability::Reply => c.reply,
            DeviceCapability::Approve => c.approve,
            DeviceCapability::Operate => c.operate,
        }
    }

    /// Issue a single-use, 60-second desktop human verification challenge bound to `id` (R3-05).
    pub fn issue_person_verification_challenge(&mut self, id: &str) -> Result<String, String> {
        self.synchronize_revocation();
        if !self.exists(id) {
            return Err("device_not_found".into());
        }
        if !self.has_capability(id, DeviceCapability::Approve) {
            return Err("capability_denied".into());
        }
        if let Some(device) = self.devices.iter_mut().find(|d| d.device_id == id) {
            device.person_verified_at = None;
        }
        let now = Instant::now();
        self.person_challenges.retain(|_, (_, until)| *until > now);
        let challenge = Uuid::new_v4().simple().to_string();
        self.person_challenges.insert(
            id.to_string(),
            (hash(&challenge), now + Duration::from_secs(60)),
        );
        Ok(challenge)
    }

    /// Confirm explicit human person verification by consuming the bound single-use challenge (R3-05).
    pub fn confirm_person_verification(
        &mut self,
        id: &str,
        challenge_code: &str,
    ) -> Result<(), String> {
        self.synchronize_revocation();
        if !self.has_capability(id, DeviceCapability::Approve) {
            return Err("capability_denied".into());
        }
        let trimmed = challenge_code.trim();
        if trimmed.is_empty() {
            return Err("person_verification_challenge_required".into());
        }
        let Some((expected_hash, until)) = self.person_challenges.remove(id) else {
            return Err("person_verification_challenge_required".into());
        };
        if until <= Instant::now() || !equal(&expected_hash, &hash(trimmed)) {
            return Err("invalid_person_verification_challenge".into());
        }
        let dev = self
            .devices
            .iter_mut()
            .find(|d| d.device_id == id)
            .ok_or_else(|| "device_not_found".to_string())?;
        dev.person_verified_at = Some(chrono::Utc::now().timestamp());
        // This proof stays in this authentication process, never on disk.
        Ok(())
    }

    /// Clear all mobile `person_verified_at` timestamps immediately (e.g. on Vault lock; R3-05).
    pub fn clear_all_person_verifications(&mut self) {
        self.person_challenges.clear();
        for d in &mut self.devices {
            d.person_verified_at = None;
        }
        let _ = self.save();
    }

    /// One desktop verification authorizes at most one online person-only
    /// attempt (including an uncertain/failed result), never a batch.
    pub(crate) fn take_recent_person_verification(&mut self, id: &str, max_age_secs: i64) -> bool {
        let now = chrono::Utc::now().timestamp();
        self.devices
            .iter_mut()
            .find(|d| d.device_id == id && valid(d, now) && d.capabilities.approve)
            .and_then(|d| d.person_verified_at.take())
            .is_some_and(|ts| ts <= now && now - ts <= max_age_secs)
    }
}

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;

#[test]
fn regrant_after_restart_cannot_restore_old_handover_epoch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("devices.json");
    let mut auth = Auth::default();
    auth.load(path.clone()).unwrap();
    let code = auth.pairing_code();
    let pair = auth.pair("test", &code, None, "127.0.0.1").unwrap();
    let id = pair["device_id"].as_str().unwrap();
    let allowed = DeviceCapabilities {
        observe: true,
        operate: true,
        ..Default::default()
    };
    auth.set_capabilities(id, allowed).unwrap();
    let old = auth.handover_epoch(id).unwrap();
    auth.set_capabilities(id, DeviceCapabilities::default())
        .unwrap();
    assert_eq!(auth.handover_epoch(id), None);
    let mut restarted = Auth::default();
    restarted.load(path).unwrap();
    restarted.set_capabilities(id, allowed).unwrap();
    assert_ne!(restarted.handover_epoch(id).unwrap(), old);
}

#[test]
fn capability_revision_is_device_specific_and_persists_reply_regrant_fence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("devices.json");
    let mut auth = Auth::default();
    auth.load(path.clone()).unwrap();
    let code = auth.pairing_code();
    let a = auth.pair("A", &code, None, "127.0.0.1").unwrap();
    let code = auth.pairing_code();
    let b = auth.pair("B", &code, None, "127.0.0.1").unwrap();
    let a = a["device_id"].as_str().unwrap();
    let b = b["device_id"].as_str().unwrap();
    let before = auth.authority_for(a).unwrap();
    let peer = auth.authority_for(b).unwrap();
    auth.set_capabilities(
        a,
        DeviceCapabilities {
            approve: true,
            ..before.capabilities
        },
    )
    .unwrap();
    let approved = auth.authority_for(a).unwrap();
    assert_ne!(approved.revision, before.revision);
    assert_eq!(approved.reply_epoch, before.reply_epoch);
    auth.set_capabilities(
        a,
        DeviceCapabilities {
            reply: false,
            ..approved.capabilities
        },
    )
    .unwrap();
    auth.set_capabilities(a, approved.capabilities).unwrap();
    let regranted = auth.authority_for(a).unwrap();
    assert!(regranted.reply_allowed());
    assert_ne!(regranted.reply_epoch, approved.reply_epoch);
    assert_ne!(regranted.revision, approved.revision);
    assert_eq!(auth.authority_for(b), Some(peer));
    let mut restored = Auth::default();
    restored.load(path).unwrap();
    assert_eq!(restored.authority_for(a), Some(regranted));
    restored.revoke(a).unwrap();
    assert_eq!(restored.authority_for(a), None);
}
