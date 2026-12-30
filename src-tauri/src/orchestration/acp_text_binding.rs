//! Bind offline text to one locally approved task, executable pair,
//! discovery generation, dispatch, live authority and current issuance.
//! The lease is checked by the host and never forwarded to this provider.
use super::AcpLaunchPlan;
use crate::orchestration::{
    acp_peer::Pin,
    contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationError, PrincipalRole},
    grant_lineage,
    ipc::{DiscoveryRecord, cli_pairing},
    provider_private::{unavailable, valid_dispatch_id},
    service::OrchestrationService,
    store::now_ms,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;
type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Clone)]
pub(super) struct Binding {
    pub pin: Pin,
    pub cli: PathBuf,
    pub program: PathBuf,
    pub lease: PathBuf,
    profile: PathBuf,
    run: String,
    task: String,
    dispatch: String,
    vault: u64,
}

impl Binding {
    pub(super) fn new(
        plan: &AcpLaunchPlan,
        pin: &Pin,
        cli: &Path,
        binary: &Path,
        vault: u64,
    ) -> Result<Self> {
        let env: BTreeMap<_, _> = plan
            .extra_env
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let get = |key: &str| {
            env.get(key)
                .copied()
                .filter(|s| !s.is_empty())
                .ok_or_else(unavailable)
        };
        let profile = PathBuf::from(get("TAOMNI_PROFILE_DIR")?);
        let dispatch = get("TAOMNI_DISPATCH_ID")?;
        let lease = PathBuf::from(get("TAOMNI_LEASE_FILE")?);
        let folder = lease.parent().ok_or_else(unavailable)?;
        if !pin.text_only()
            || plan.requested_version != super::AcpProtocolVersion::V2
            || plan.args != ["--acp"]
            || plan.proxy_url.is_some()
            || env.len() != 10
            || plan.extra_env.len() != env.len()
            || get("TAOMNI_MANAGED_PROVIDER")? != "1"
            || get("TAOMNI_PROVIDER_INSTANCE")? != "acp"
            || get("TAOMNI_WORKTREE_READ_ONLY")? != "1"
            || get("TAOMNI_AGENT_ID")? != "acp-v2"
            || !valid_dispatch_id(dispatch)
            || !profile.is_absolute()
            || !lease.is_absolute()
            || lease.file_name() != Some(format!("{dispatch}.lease").as_ref())
            || folder.file_name() != Some(dispatch.as_ref())
            || folder.parent().and_then(Path::file_name) != Some(".leases".as_ref())
            || !cli.is_absolute()
            || cli != Path::new(get("TAOMNI_CLI_BIN")?)
            || !binary.is_absolute()
            || binary != Path::new(&plan.binary)
            || binary == cli
            || binary.starts_with(&profile)
            || cli.starts_with(&profile)
        {
            return Err(unavailable());
        }
        Ok(Self {
            pin: pin.clone(),
            cli: cli.to_owned(),
            program: binary.to_owned(),
            lease,
            profile,
            run: get("TAOMNI_RUN_ID")?.to_owned(),
            task: get("TAOMNI_TASK_ID")?.to_owned(),
            dispatch: dispatch.to_owned(),
            vault,
        })
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pub(super) fn verify_document(&self, owner: &OrchestrationService) -> Result<()> {
        crate::orchestration::acp_document::before_start(
            owner,
            self.vault,
            &self.pin,
            &self.run,
            &self.task,
            &self.dispatch,
        )
    }

    pub(super) fn live(&self, owner: &OrchestrationService) -> bool {
        owner.is_primary_writer()
            && !owner.is_vault_locked()
            && owner.vault_epoch() == self.vault
            && owner.data_dir() == Some(self.profile.as_path())
    }

    pub(super) fn issuance(
        &self,
        owner: &OrchestrationService,
        epoch: u64,
        expected: Option<&str>,
        read: impl Fn(&Path, usize) -> std::io::Result<Vec<u8>>,
    ) -> Result<()> {
        if !self.live(owner) {
            return Err(unavailable());
        }
        let discovery = read(&self.profile.join("orchestration.discovery.json"), 8192)
            .map_err(|_| unavailable())?;
        let record: DiscoveryRecord =
            serde_json::from_slice(&discovery).map_err(|_| unavailable())?;
        if record.protocol != ORCHESTRATION_PROTOCOL_V1
            || record.transport
                != if self.pin.mac_text() || self.pin.linux_text() {
                    "uds"
                } else {
                    "named_pipe"
                }
            || record.generation != owner.generation()
            || record.instance_id != owner.instance_id()
            || record.cli_pairing != cli_pairing()
            || record.endpoint.is_empty()
        {
            return Err(unavailable());
        }
        let raw = Zeroizing::new(read(&self.lease, 128).map_err(|_| unavailable())?);
        let token = std::str::from_utf8(&raw)
            .ok()
            .and_then(|s| s.strip_suffix('\n'))
            .ok_or_else(unavailable)?;
        if token.is_empty()
            || !token.bytes().all(|b| b.is_ascii_graphic())
            || expected.is_some_and(|rotated| rotated != token)
        {
            return Err(unavailable());
        }
        let now = now_ms();
        let principal = owner.leases.verify(
            token,
            owner.generation(),
            owner.instance_id(),
            "cli",
            Some(epoch),
            now,
        )?;
        if principal.epoch != Some(epoch)
            || principal.role != PrincipalRole::Worker
            || principal.subject != format!("worker:{}", self.task)
            || principal.dispatch_id.as_deref() != Some(&self.dispatch)
            || principal.run_id.as_deref() != Some(&self.run)
        {
            return Err(unavailable());
        }
        Ok(())
    }

    pub(super) fn verify(
        &self,
        owner: &OrchestrationService,
        epoch: u64,
        expected: Option<&str>,
        read: impl Fn(&Path, usize) -> std::io::Result<Vec<u8>>,
    ) -> Result<()> {
        self.issuance(owner, epoch, expected, read)?;
        let now = now_ms();
        let store = owner.store_guard()?;
        let epoch = i64::try_from(epoch).map_err(|_| unavailable())?;
        let current:bool=store.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM dispatches d JOIN tasks t ON d.task_id=t.id JOIN runs r ON r.id=t.run_id
             WHERE d.id=?1 AND t.id=?2 AND r.id=?3 AND t.active_dispatch_id=d.id
             AND d.epoch=?4 AND d.agent_id=t.agent_id AND d.state IN ('starting','active')
             AND d.slot_held=1 AND d.fenced_at IS NULL AND r.state='active')",
            rusqlite::params![self.dispatch,self.task,self.run,epoch],|r|r.get(0)
        ).map_err(|_|unavailable())?;
        if !current || !self.live(owner) {
            return Err(unavailable());
        }
        grant_lineage::dispatch_binding(&store, &self.run, &self.dispatch, now)?;
        #[cfg(target_os = "linux")]
        if self.pin.linux_text() {
            crate::orchestration::acp_peer::text_plan::unbilled(
                &store,
                &self.dispatch,
                false,
                false,
                false,
            )?;
        }
        self.pin.verify_text_plan(&store, &self.task, "acp-v2")
    }
}

impl Binding {
    pub(super) fn matches(&self, claim: &crate::orchestration::scheduler::ClaimedDispatch) -> bool {
        self.task == claim.task_id && self.dispatch == claim.dispatch_id && self.run == claim.run_id
    }
}

#[cfg(test)]
#[path = "acp_text_tests.rs"]
mod tests;
