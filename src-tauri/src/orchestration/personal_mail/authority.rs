//! Local human-only command mapping for a specific Mail operation.
//! It neither relaxes the shared mail.search network floor nor creates
//! any dispatch, worktree, delegation or export capability.
use super::{COMMAND, Result, denied, projection::Action, unavailable};
use crate::{
    orchestration::{
        contract::AuthenticatedPrincipal,
        domain_auth::{authorize_domain_action, dispatch_has_public_code_egress},
        domain_gates::{CorePluginCommandRegistry, PluginCommandMapping},
        plugin_bridge::authorize_installed_plugin_command,
        policy::{GrantScope, SensitivityLabel::Confidential},
        service::OrchestrationService,
        store::{OrchestrationStore, now_ms},
    },
    plugin::{PluginRecord, PluginRegistry, agent_mail},
};
use serde_json::json;
use taomni_mail_api::{IMAP_MAILBOX_OWNER, SLUG, local_calendar};

pub(super) fn validate(record: &PluginRecord, action: Action) -> Result<()> {
    if !agent_mail::supports(&record.manifest)
        || action.device()
            && !local_calendar::supports(
                &record.manifest.version,
                action == Action::DeviceAvailability,
            )
    {
        return Err(unavailable());
    }
    let mut map = CorePluginCommandRegistry::default();
    let permissions = ["fs.dataDir".into()].into_iter().collect();
    for method in std::iter::once(IMAP_MAILBOX_OWNER).chain(action.methods().iter().copied()) {
        if !record.manifest.commands.contains(method) {
            return Err(unavailable());
        }
        map.register(PluginCommandMapping {
            plugin_slug: SLUG.into(),
            min_plugin_version: if action.device() {
                record.manifest.version.clone()
            } else {
                "0.1.61".into()
            },
            command: method.into(),
            required_permission: "fs.dataDir".into(),
            requires_native_host: true,
        });
        authorize_installed_plugin_command(
            &mut map,
            std::slice::from_ref(record),
            SLUG,
            method,
            &permissions,
        )?;
    }
    Ok(())
}

pub(super) fn installed(registry: &PluginRegistry, action: Action) -> Result<PluginRecord> {
    let record = registry.get(SLUG).ok_or_else(unavailable)?;
    validate(&record, action)?;
    Ok(record)
}

pub(super) struct Permission {
    pub action: Action,
    pub grant: GrantScope,
}
impl Permission {
    pub fn new(action: Action, epoch: u64, expires_at_ms: i64) -> Self {
        Self {
            action,
            grant: GrantScope {
                actions: [action.name().to_owned()].into_iter().collect(),
                permitted_labels: [Confidential].into_iter().collect(),
                permitted_destinations: ["local:personal".into()].into_iter().collect(),
                worktree_root: None,
                expires_at_ms,
                vault_epoch: epoch,
            },
        }
    }

    pub fn authorize(&self, store: &OrchestrationStore, epoch: u64, now: i64) -> Result<()> {
        let grant = &self.grant;
        let human = AuthenticatedPrincipal::desktop_human("main", now);
        if grant.actions.len() != 1
            || grant.permitted_labels.len() != 1
            || grant.permitted_destinations.len() != 1
            || dispatch_has_public_code_egress(store, &human, grant)?
        {
            return Err(denied());
        }
        authorize_domain_action(
            store,
            grant,
            self.action.name(),
            &[Confidential],
            "local:personal",
            None,
            epoch,
            now,
        )
    }

    pub fn audit(&self, owner: &OrchestrationService, epoch: u64) -> Result<()> {
        owner.commit_admitted(COMMAND, epoch, |store| {
            let now = now_ms();
            self.authorize(store, epoch, now)?;
            let mut record =
                json!({"action":self.action.name(),"status":"authorized","desktopOnly":true});
            match self.action {
                Action::AttachmentHeaders => record["scope"] = json!("attachmentHeaders"),
                Action::AttachmentMetadata => record["scope"] = json!("attachmentMetadata"),
                Action::DeviceAvailability => record["scope"] = json!("deviceAvailability"),
                _ => {}
            }
            store
                .append_event(
                    None,
                    "mail",
                    1,
                    if self.action.device() {
                        "domain.personal.calendar"
                    } else if self.action == Action::Draft {
                        "domain.personal.draft"
                    } else {
                        "domain.personal.read"
                    },
                    &record,
                    now,
                )
                .map_err(|_| unavailable())?;
            Ok(())
        })
    }
}
