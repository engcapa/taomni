//! Durable, generation-bound bidirectional view transfers. Acceptance switches the
//! supervision view only; never authorizes a tool or write to the checkout.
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
                "SELECT pinned_repo_root FROM runs
            WHERE id=?1 AND state!='archived' AND pinned_repo_root IS NOT NULL",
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
        epoch: i64,
        run: &str,
        target: &Path,
        now: i64,
    ) -> Result<String, OrchestrationError> {
        self.request_handover(device, epoch, run, target, "desktop", now)
    }

    fn request_handover(
        &mut self,
        device: &str,
        epoch: i64,
        run: &str,
        target: &Path,
        direction: &str,
        now: i64,
    ) -> Result<String, OrchestrationError> {
        self.revoke_stale_handovers(device, Some(epoch), now)?;
        self.handover_target(run, target)?;
        let path = target.to_str().ok_or_else(stale)?;
        let current: Option<(String, bool)> = self
            .conn
            .query_row(
                "SELECT id, device=?4 AND device_epoch=?5 AND direction=?6 AND target=?7 AND created<=?3
             FROM mobile_handovers WHERE generation=?1 AND run_id=?2 AND
             state='pending' AND expires>?3",
                params![self.generation(), run, now, device, epoch, direction, path],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|_| stale())?;
        if let Some((id, same_request)) = current {
            return if same_request { Ok(id) } else { Err(stale()) };
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.conn
            .execute(
                "INSERT INTO mobile_handovers(id,run_id,generation,device,target,state,expires,created,direction,device_epoch)
                 VALUES(?1,?2,?3,?4,?5,'pending',?6,?7,?8,?9)",
                params![id, run, self.generation(), device, path, now + 300_000, now, direction, epoch],
            )
            .map_err(|_| stale())?;
        self.append_event(
            Some(run),
            &id,
            1,
            "mobile.handover.requested",
            &json!({"runId":run,"direction":direction}),
            now,
        )
        .map_err(|_| stale())?;
        Ok(id)
    }

    pub(crate) fn visible_handover(&self, id: &str, device: &str, epoch: i64) -> bool {
        self.conn.query_row("SELECT EXISTS(SELECT 1 FROM mobile_handovers WHERE id=?1 AND generation=?2 AND device=?3 AND device_epoch=?4)",
            params![id,self.generation(),device,epoch], |row| row.get(0)).unwrap_or(false)
    }

    /// Used under the mobile authentication lock before a desktop IPC decision.
    pub(crate) fn mobile_handover_device(
        &self,
        id: &str,
        run: &str,
        decision: &str,
    ) -> Result<Option<String>, String> {
        let direction = match decision {
            "accepted" | "rejected" => "desktop",
            "withdraw" => "mobile",
            _ => return Ok(None),
        };
        self.conn
            .query_row(
                "SELECT device FROM mobile_handovers WHERE id=?1 AND run_id=?2 AND generation=?3
             AND direction=?4",
                params![id, run, self.generation(), direction],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub(crate) fn revoke_mobile_handovers(
        &mut self,
        device: &str,
        now: i64,
    ) -> Result<usize, OrchestrationError> {
        self.revoke_stale_handovers(device, None, now)
    }

    pub(crate) fn revoke_stale_handovers(
        &mut self,
        device: &str,
        current: Option<i64>,
        now: i64,
    ) -> Result<usize, OrchestrationError> {
        let rows = self.conn.prepare(
            "SELECT id,run_id FROM mobile_handovers WHERE device=?1 AND generation=?2 AND state='pending' AND (?3 IS NULL OR device_epoch<>?3)"
        ).and_then(|mut q| q.query_map(params![device,self.generation(),current], |r| {
            Ok((r.get::<_, String>(0)?,r.get::<_, String>(1)?))
        })?.collect::<rusqlite::Result<Vec<_>>>()).map_err(|_|stale())?;
        self.conn.execute(
            "UPDATE mobile_handovers SET state='revoked' WHERE device=?1 AND generation=?2 AND state='pending' AND (?3 IS NULL OR device_epoch<>?3)",
            params![device,self.generation(),current],
        ).map_err(|_|stale())?;
        for (id, run) in &rows {
            self.append_event(
                Some(run),
                id,
                2,
                "mobile.handover.decided",
                &json!({"id":id,"runId":run,"state":"revoked"}),
                now,
            )
            .map_err(|_| stale())?;
        }
        Ok(rows.len())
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
        let target = p["targetDir"].as_str().ok_or_else(stale)?;
        let epoch = p["_deviceEpoch"].as_i64().ok_or_else(stale)?;
        if p["decision"] == "offer" {
            let device = p["deviceId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(stale)?;
            let id = self.request_handover(device, epoch, run, Path::new(target), "mobile", now)?;
            let seq = self.watermark_seq().map_err(|_| stale())?;
            return Ok((
                seq,
                json!({"id":id,"runId":run,"state":"pending","direction":"mobile"}),
                None,
                id,
            ));
        }
        let id = p["id"].as_str().ok_or_else(stale)?;
        let state = p["decision"].as_str().ok_or_else(stale)?;
        if state == "withdraw" {
            let device = p["deviceId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(stale)?;
            if p.as_object().is_none_or(|params| params.len() != 6) {
                return Err(stale());
            }
            return self.withdraw_offer(run, id, target, device, epoch, "mobile", now);
        }
        self.decide_handover(run, id, target, state, "desktop", None, epoch, now)
    }

    /// Only the original paired phone can withdraw its own request to the desktop.
    /// The authenticated route supplies the device and epoch, never the direction.
    pub(crate) fn withdraw_desktop_request(
        &mut self,
        device: &str,
        epoch: i64,
        run: &str,
        id: &str,
        target: &str,
        now: i64,
    ) -> Result<Value, OrchestrationError> {
        self.withdraw_offer(run, id, target, device, epoch, "desktop", now)
            .map(|(_, value, _, _)| value)
    }

    /// Both callers hold the host device lock and the writer transaction. The
    /// recipient's answer and the sender's withdrawal cannot both win. Withdrawing
    /// a view grant must work even after its local directory has disappeared.
    fn withdraw_offer(
        &mut self,
        run: &str,
        id: &str,
        target: &str,
        device: &str,
        epoch: i64,
        direction: &str,
        now: i64,
    ) -> Result<(u64, Value, Option<&'static str>, String), OrchestrationError> {
        let count = self
            .conn
            .execute(
                "UPDATE mobile_handovers SET state='revoked'
             WHERE id=?1 AND run_id=?2 AND generation=?3 AND direction=?8
               AND device=?4 AND device_epoch=?5 AND target=?6 AND state='pending'
               AND created<=?7 AND expires>?7",
                params![
                    id,
                    run,
                    self.generation(),
                    device,
                    epoch,
                    target,
                    now,
                    direction
                ],
            )
            .map_err(|_| stale())?;
        if count != 1 {
            return Err(stale());
        }
        let result = json!({"id":id,"runId":run,"state":"revoked","direction":direction});
        let seq = self
            .append_event(Some(run), id, 2, "mobile.handover.decided", &result, now)
            .map_err(|_| stale())?;
        Ok((seq, result, None, id.to_owned()))
    }

    pub(crate) fn decide_phone_handover(
        &mut self,
        device: &str,
        epoch: i64,
        run: &str,
        id: &str,
        target: &str,
        state: &str,
        now: i64,
    ) -> Result<Value, OrchestrationError> {
        self.decide_handover(run, id, target, state, "mobile", Some(device), epoch, now)
            .map(|(_, value, _, _)| value)
    }

    fn decide_handover(
        &mut self,
        run: &str,
        id: &str,
        target: &str,
        state: &str,
        direction: &str,
        device: Option<&str>,
        epoch: i64,
        now: i64,
    ) -> Result<(u64, Value, Option<&'static str>, String), OrchestrationError> {
        if !matches!(state, "accepted" | "rejected") {
            return Err(stale());
        }
        if state == "accepted" {
            self.handover_target(run, Path::new(target))?;
        }
        // Receipt retries are safe only for the identical direction, device and target.
        let existing: Option<String> = self
            .conn
            .query_row(
                "SELECT state FROM mobile_handovers WHERE id=?1 AND run_id=?2 AND generation=?3
             AND target=?4 AND direction=?5 AND (?6 IS NULL OR device=?6) AND device_epoch=?7",
                params![id, run, self.generation(), target, direction, device, epoch],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| stale())?;
        let result = json!({"id":id,"runId":run,"state":state,"direction":direction});
        if existing.as_deref() == Some(state) && direction == "mobile" {
            return Ok((
                self.watermark_seq().map_err(|_| stale())?,
                result,
                None,
                id.into(),
            ));
        }
        let count = self
            .conn
            .execute(
                "UPDATE mobile_handovers SET state=?1 WHERE id=?2 AND run_id=?3 AND generation=?4
             AND target=?5 AND expires>?6 AND state='pending' AND direction=?7
             AND (?8 IS NULL OR device=?8) AND device_epoch=?9",
                params![
                    state,
                    id,
                    run,
                    self.generation(),
                    target,
                    now,
                    direction,
                    device,
                    epoch
                ],
            )
            .map_err(|_| stale())?;
        if count != 1 {
            return Err(stale());
        }
        let seq = self
            .append_event(Some(run), id, 2, "mobile.handover.decided", &result, now)
            .map_err(|_| stale())?;
        Ok((seq, result, None, id.into()))
    }
}

#[cfg(test)]
#[path = "mobile_withdraw_tests.rs"]
mod withdrawal_tests;
