//! An archive preview is a five-minute decision. Keep the approved
//! manifest and the original deadline together through the write boundary.
use super::*;
use crate::orchestration::store::now_ms;

const REVIEW_MS: i64 = 300_000;

pub(super) struct Window<'a> {
    start: i64,
    end: i64,
    clock: &'a dyn Fn() -> i64,
}

impl<'a> Window<'a> {
    fn issued(start: i64, clock: &'a dyn Fn() -> i64) -> Result<Self> {
        if start < 0 {
            return Err(denied());
        }
        Ok(Self {
            start,
            end: start.checked_add(REVIEW_MS).ok_or_else(denied)?,
            clock,
        })
    }

    fn pending(ticket: &Value, at: i64, clock: &'a dyn Fn() -> i64) -> Result<Self> {
        let window = Self::issued(ticket["created"].as_i64().ok_or_else(denied)?, clock)?;
        if ticket["expires"].as_i64() != Some(window.end) {
            return Err(denied());
        }
        window.check_at(at)?;
        Ok(window)
    }

    fn check_at(&self, at: i64) -> Result<()> {
        if !(self.start..self.end).contains(&at) {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn check(&self) -> Result<()> {
        self.check_at((self.clock)())
    }

    // The first transaction persists the exact end of the original
    // five-minute window. Never start a new clock when resuming an intent.
    #[cfg(target_os = "linux")]
    pub(super) fn for_file(
        value: &Value,
        completed: bool,
        replay: bool,
        clock: &'a dyn Fn() -> i64,
    ) -> Result<Option<(Self, i64)>> {
        if completed {
            return Ok(None);
        }
        if replay {
            return Err(denied());
        }
        let start = value["executeBefore"]
            .as_i64()
            .and_then(|end| end.checked_sub(REVIEW_MS))
            .ok_or_else(denied)?;
        let window = Self::issued(start, clock)?;
        let now = clock();
        window.check_at(now)?;
        Ok(Some((window, now)))
    }
}

impl OrchestrationStore {
    pub(in crate::orchestration) fn retention(
        &mut self,
        actor: &AuthenticatedPrincipal,
        req: &OrchestrationRequest,
        now: i64,
        epoch: u64,
    ) -> Result<(u64, Value, Option<&'static str>, String)> {
        // Historical store operations use their supplied time. Wire calls
        // must sample the unmodified wall clock to catch backward jumps.
        if self.uses_live_authorization_clock() {
            self.retention_at(actor, req, now, epoch, &now_ms)
        } else {
            self.retention_at(actor, req, now, epoch, &|| now)
        }
    }

    pub(super) fn retention_at(
        &mut self,
        actor: &AuthenticatedPrincipal,
        req: &OrchestrationRequest,
        now: i64,
        epoch: u64,
        clock: &dyn Fn() -> i64,
    ) -> Result<(u64, Value, Option<&'static str>, String)> {
        if self.conn.is_autocommit() {
            return self.atomic(|s| s.retention_at(actor, req, now, epoch, clock));
        }
        let input: Input = parse_params(&req.params)?;
        if actor.channel != "desktop:main"
            || !crate::orchestration::domain_auth::is_desktop_human(actor)
            || actor.audience != "taomni.orchestration.desktop"
            || input.generation != self.generation
            || input.run_id.is_empty()
        {
            return Err(denied());
        }
        let now = self.authorization_now(now);
        let current = self.retention_setting(POLICY)?;
        let policy: Policy = match &current {
            Some(val) => parse_params(val)?,
            None => Policy {
                audit_days: 90,
                usage_days: 92,
                content_days: 30,
            },
        };
        let run = input.run_id;
        // A page containing only unverifiable entries must not permanently
        // hide the rest of the archive. Never accept a caller-provided cursor.
        let previous = self.retention_setting(PENDING)?.unwrap_or_default();
        let window = if input.mode == "preview" {
            Window::issued(now, clock)?
        } else {
            Window::pending(&previous, now, clock)?
        };
        let prior = &previous["binding"];
        let cursor = if input.mode == "preview" {
            "next"
        } else {
            "after"
        };
        let after = if prior["runId"] == run
            && prior["owner"] == actor.subject
            && prior["epoch"] == epoch
            && prior["generation"] == self.generation
        {
            previous[cursor].as_str().unwrap_or_default()
        } else {
            ""
        };
        let manifest = self.retention_manifest(&run, &actor.subject, now, policy, after)?;
        let digest = manifest.digest()?;
        let binding = json!({
            "owner": actor.subject, "generation": self.generation,
            "epoch": epoch, "runId": run, "digest": digest
        });
        // Manifest reconstruction can read private history or wait on SQL.
        window.check()?;
        let result = match input.mode.as_str() {
            "preview"
                if input.confirm.is_none()
                    && input.preview_id.is_none()
                    && input.policy.is_none() =>
            {
                if current.is_none() {
                    self.save_retention_setting(POLICY, &json!(manifest.policy), now)?;
                }
                let id = uuid::Uuid::new_v4().to_string();
                let expires = window.end;
                window.check()?;
                self.save_retention_setting(
                    PENDING,
                    &json!({
                        "binding": binding, "id": id, "created": now, "expires": expires,
                        "after": after, "next": manifest.history.next
                    }),
                    now,
                )?;
                manifest.projection(&id, expires)
            }
            "apply" | "policy" if input.confirm == Some(true) && input.preview_id.is_some() => {
                let pending = previous;
                if pending["binding"] != binding
                    || pending["id"].as_str() != input.preview_id.as_deref()
                {
                    return Err(denied());
                }
                window.check()?;
                self.conn
                    .execute("DELETE FROM settings WHERE key=?1", [PENDING])
                    .map_err(|e| store_err("consume retention preview", e))?;
                if input.mode == "policy" {
                    let updated = input.policy.ok_or_else(denied)?;
                    updated.validate()?;
                    window.check()?;
                    self.save_retention_setting(POLICY, &json!(updated), now)?;
                    json!({"runId":run,"mode":"policy","policy":updated,"expired":0})
                } else {
                    if input.policy.is_some() || manifest.rows.is_empty() {
                        return Err(denied());
                    }
                    let mut response = json!({
                        "runId": run, "mode": "apply", "expired": 0,
                        "more": manifest.more, "digest": digest
                    });
                    #[cfg(target_os = "linux")]
                    if manifest.rows[0].kind == Kind::History {
                        let intent = uuid::Uuid::new_v4().to_string();
                        if manifest.rows.len() != 1 {
                            return Err(denied());
                        }
                        window.check()?;
                        let changed = self.conn.execute(
                            "UPDATE managed_history SET intent=?2 WHERE id=?1 AND deleted_at IS NULL",
                            params![manifest.rows[0].id, intent],
                        ).map_err(|e| store_err("commit transcript deletion intent", e))?;
                        if changed != 1 {
                            return Err(denied());
                        }
                        response["historyIntent"] = json!(intent);
                        response["executeBefore"] = pending["expires"].clone();
                        response["historyAfter"] = pending["after"].clone();
                    }
                    if response.get("historyIntent").is_none() {
                        window.check()?;
                        restore::remember(&self.conn, &manifest, &actor.subject, now)?;
                        for item in &manifest.rows {
                            window.check()?;
                            expire_rows(&self.conn, std::slice::from_ref(item))?;
                        }
                        response["expired"] = json!(manifest.rows.len());
                    }
                    response
                }
            }
            _ => return Err(denied()),
        };
        window.check()?;
        let seq = if input.mode == "preview" {
            self.watermark_seq().map_err(|e| store_msg_err(&e))?
        } else {
            self.append_event(Some(&run), &run, 1, "run.retention_applied", &result, now)
                .map_err(|e| store_msg_err(&e))?
        };
        // Fail inside the writer transaction so the ticket, records,
        // policy, intent and event roll back together.
        window.check()?;
        Ok((seq, result, None, run))
    }
}
