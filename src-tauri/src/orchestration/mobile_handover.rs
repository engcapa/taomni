//! Durable, generation-bound phone-to-desktop transfer requests. Acceptance switches
//! the desktop view only. It never authorizes a tool or a write to the checkout.
use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError};
use super::store::OrchestrationStore;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::path::Path;

fn stale() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.handoverStale")
}
impl OrchestrationStore {
    fn handover_target(&self, run: &str, target: &Path) -> Result<(), OrchestrationError> {
        let root: String = self
            .conn
            .query_row(
                "SELECT COALESCE(pinned_repo_root,project_id) FROM runs
            WHERE id=?1 AND state!='archived'",
                [run],
                |r| r.get(0),
            )
            .map_err(|_| stale())?;
        if !target.is_dir() || Path::new(&root).canonicalize().ok().as_deref() != Some(target) {
            return Err(stale());
        }
        Ok(())
    }

    pub(crate) fn request_mobile_handover(
        &mut self,
        device: &str,
        run: &str,
        target: &Path,
        now: i64,
    ) -> Result<String, OrchestrationError> {
        self.handover_target(run, target)?;
        let path = target.to_str().ok_or_else(stale)?;
        let current: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT id,device FROM mobile_handovers WHERE generation=?1 AND run_id=?2 AND
             state='pending' AND expires>?3",
                params![self.generation(), run, now],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|_| stale())?;
        if let Some((id, owner)) = current {
            return if owner == device {
                Ok(id)
            } else {
                Err(stale())
            };
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.conn
            .execute(
                "INSERT INTO mobile_handovers VALUES(?1,?2,?3,?4,?5,'pending',?6,?7)",
                params![id, run, self.generation(), device, path, now + 300_000, now],
            )
            .map_err(|_| stale())?;
        self.append_event(
            Some(run),
            &id,
            1,
            "mobile.handover.requested",
            &json!({"runId":run}),
            now,
        )
        .map_err(|_| stale())?;
        Ok(id)
    }

    pub(super) fn decide_mobile_handover(
        &mut self,
        actor: &AuthenticatedPrincipal,
        p: &Value,
        now: i64,
    ) -> Result<(u64, Value, Option<&'static str>, String), OrchestrationError> {
        if !super::domain_auth::is_desktop_human(actor) || actor.channel != "desktop:main" {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.roleDenied",
            ));
        }
        let run = p["runId"].as_str().ok_or_else(stale)?;
        let id = p["id"].as_str().ok_or_else(stale)?;
        let target = p["targetDir"].as_str().ok_or_else(stale)?;
        let state = p["decision"]
            .as_str()
            .filter(|v| matches!(*v, "accepted" | "rejected"))
            .ok_or_else(stale)?;
        if state == "accepted" {
            self.handover_target(run, Path::new(target))?;
        }
        let count = self
            .conn
            .execute(
                "UPDATE mobile_handovers SET state=?1 WHERE id=?2 AND run_id=?3 AND generation=?4
             AND target=?5 AND expires>?6 AND state='pending'",
                params![state, id, run, self.generation(), target, now],
            )
            .map_err(|_| stale())?;
        if count != 1 {
            return Err(stale());
        }
        let result = json!({"id":id,"runId":run,"state":state});
        let seq = self
            .append_event(Some(run), id, 2, "mobile.handover.decided", &result, now)
            .map_err(|_| stale())?;
        Ok((seq, result, None, id.into()))
    }
}
