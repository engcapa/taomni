//! Re-check a paid login against the actual selection pinned to this dispatch,
//! never against the default for a future run. An unpinned dispatch stays
//! unpinned and cannot inherit a newly selected signed account.
use super::*;

impl OrchestrationStore {
    pub(in crate::orchestration) fn verify_resident_login(
        &self,
        provider: &str,
        dispatch: &str,
        epoch: i64,
        expected: Option<&Pin>,
        now: i64,
    ) -> Result<()> {
        let agent = match provider {
            "codex" => "Codex",
            "claude-code" => "Claude Code",
            "google-gemini" | "deepseek"
                if epoch == 1
                    && expected.is_some()
                    && self.reviewed_owner_model(provider, None, Some(dispatch))? =>
            {
                crate::orchestration::provider_label::owner_agent(provider).ok_or_else(invalid)?
            }
            _ => return Err(invalid()),
        };
        let (slot, identities, pins): (Option<String>, i64, i64) = self
            .conn
            .query_row(
                "SELECT (SELECT value_json FROM settings WHERE key='provider.slot.v1.'||?1),
                (SELECT COUNT(*) FROM billing_identities WHERE dispatch_id=?1),
                (SELECT COUNT(*) FROM dispatch_billing_pins WHERE dispatch_id=?1)",
                [dispatch],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|_| invalid())?;
        let Some(pin) = expected else {
            return if slot.is_none() && identities == 0 && pins == 0 {
                Ok(())
            } else {
                Err(invalid())
            };
        };
        if pin.dispatch != dispatch
            || pin.identity.provider != provider
            || pin.witness.is_empty()
            || slot != pin.slot.as_ref().map(|s| serde_json::json!(s).to_string())
            || identities != 1
            || pins < 1
        {
            return Err(invalid());
        }
        let exact:bool=self.conn.query_row(
            "SELECT EXISTS(
               SELECT 1 FROM dispatch_billing_pins p
               JOIN billing_identities b ON b.dispatch_id=p.dispatch_id
                 AND b.profile_generation=p.profile_generation AND b.identity_json=p.identity_json
               JOIN sessions a ON a.dispatch_id=p.dispatch_id AND a.native_session_ref=b.native_session_ref
                 AND a.provider=?5 AND a.context_generation=p.epoch
               WHERE p.dispatch_id=?1 AND p.epoch=?2 AND p.profile_generation=?3 AND p.identity_json=?4
                 AND NOT EXISTS(SELECT 1 FROM dispatch_billing_pins q WHERE q.dispatch_id=?1 AND q.epoch>?2))",
            params![dispatch,epoch,self.generation(),serde_json::to_string(&pin.identity).map_err(|_|invalid())?,provider],
            |r|r.get(0)
        ).map_err(|_|invalid())?;
        if !exact {
            return Err(invalid());
        }
        let active = if crate::orchestration::provider_label::owner_agent(provider).is_some() {
            self.owner_login(provider, Some(dispatch), now)?
        } else {
            self.verified_login(agent, Some(dispatch), now)?
        }
        .ok_or_else(invalid)?;
        if active.identity != pin.identity
            || active.witness != pin.witness
            || active.slot != pin.slot
            || active.ceiling != pin.ceiling
        {
            return Err(invalid());
        }
        let path = self
            .conn
            .path()
            .map(std::path::Path::new)
            .and_then(std::path::Path::parent)
            .ok_or_else(invalid)?;
        if crate::orchestration::provider_home::current_billing_identity(
            path,
            dispatch,
            provider,
            self.generation(),
            now,
        )?
        .as_ref()
            != Some(&pin.identity)
        {
            return Err(invalid());
        }
        Ok(())
    }
}
