//! Receipt-only reconciliation for a uniquely authorized private copy.
//! The origin proof must have been committed by the creating process
//! after successful sync. This module cannot create, remove or write files.
use super::*;

#[derive(Deserialize)]
#[serde(
    tag = "type",
    deny_unknown_fields,
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(in crate::orchestration) enum Decision {
    Inspect {},
    Review {
        review: String,
        position: u16,
        confirmed: bool,
        acknowledge_existing: bool,
    },
    Register {
        review: String,
        position: u16,
        confirmed: bool,
        acknowledge_public: bool,
        acknowledge_receipt_only: bool,
        display_digest: String,
    },
    Dismiss {
        review: String,
    },
}

// A distinct ticket schema and target prevent a pending copy, cleanup or
// conflict decision from becoming a request to repair a receipt.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ticket {
    id: String,
    subject: String,
    tree: String,
    operation: String,
    created: i64,
    position: u16,
    challenge: String,
    checked: Option<Readback>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Readback {
    inspection: String,
    plan: Plan,
    displayed: String,
}

struct Route<'a, 'b> {
    ctx: &'a Context<'b>,
    key: &'a str,
    operation: &'a str,
    side: Option<ConflictSide>,
    subject: String,
}

impl<'a, 'b> Route<'a, 'b> {
    fn marker(&self, id: &str) -> Value {
        json!({"privateReceiptBusy":id,"subject":self.subject})
    }

    fn claim(&self, id: &str, start: i64) -> Claim<'a, 'b> {
        Claim {
            context: self.ctx,
            id: id.to_owned(),
            marker: self.marker(id),
            start,
            since: Instant::now(),
        }
    }

    fn pending(
        &self,
        s: &OrchestrationStore,
        site: &Site,
        claim: &Claim<'_, '_>,
    ) -> Result<Record> {
        let now = claim.check(s)?;
        site.current(s, claim, now)?;
        let row = Record::load(s, site.slot(), &site.source, now)?.ok_or_else(changed)?;
        if row.operation != self.operation
            || row.stored.is_some()
            || row.created > claim.start
            || row.flushed.as_ref().is_some_and(|f| f.at > claim.start)
        {
            return Err(changed());
        }
        Ok(row)
    }

    fn inspect(&self) -> Result<Value> {
        let id = Uuid::new_v4().to_string();
        let claim = self.claim(&id, now_ms());
        let ctx = self.ctx;
        ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
            owned(s, ctx.run, claim.start)?;
            guard(ctx, || write(s, TICKET, &claim.marker, claim.start))
        })?;
        let site = Site::open(&claim, self.key, self.side)?;
        ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
            let row = self.pending(s, &site, &claim)?;
            let Some(proof) = &row.flushed else {
                guard(ctx, || clear(s))?;
                return Ok(json!({
                    "status": "unproven", "operationId": self.operation,
                    "worktreeId": self.key, "quarantined": true
                }));
            };
            let (task, dispatch, preserved) = site.provenance()?;
            let ticket = Ticket {
                id,
                subject: self.subject.clone(),
                tree: self.key.into(),
                operation: self.operation.into(),
                created: claim.start,
                position: site.position,
                challenge: site.challenge(claim.start, Some(&row))?,
                checked: None,
            };
            let now = claim.check(s)?;
            guard(ctx, || write(s, TICKET, &json!(ticket), now))?;
            Ok(json!({
                "status": "receiptScope", "worktreeId": self.key, "operationId": self.operation,
                "taskId": task, "dispatchId": dispatch, "preservedAtMs": preserved,
                "format": site.format, "position": site.position, "authorizedAtMs": row.created,
                "flushedAtMs": proof.at, "quarantined": true, "review": ticket.id,
                "expiresAtMs": ticket.created + TTL, "limitBytes": 8192
            }))
        })
    }

    fn ticket(&self, current: Value, id: &str) -> Result<Ticket> {
        let t: Ticket = serde_json::from_value(current).map_err(|_| changed())?;
        if t.id != id
            || t.subject != self.subject
            || t.tree != self.key
            || t.operation != self.operation
            || !(t.created..t.created.saturating_add(TTL)).contains(&now_ms())
        {
            return Err(changed());
        }
        Ok(t)
    }

    fn consume(&self, id: &str, position: u16, record: bool) -> Result<(Ticket, Claim<'a, 'b>)> {
        let ctx = self.ctx;
        let ticket = ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
            let t = self.ticket(read(s, TICKET)?.ok_or_else(changed)?, id)?;
            if t.position != position || t.checked.is_some() != record {
                return Err(changed());
            }
            guard(ctx, || write(s, TICKET, &self.marker(id), now_ms()))?;
            Ok(t)
        })?;
        let claim = self.claim(id, ticket.created);
        Ok((ticket, claim))
    }

    fn dismiss(&self, id: &str) -> Result<Value> {
        let ctx = self.ctx;
        ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
            let current = read(s, TICKET)?.ok_or_else(changed)?;
            if current != self.marker(id) {
                self.ticket(current, id)?;
            }
            guard(ctx, || clear(s))?;
            Ok(json!({
                "status": "dismissed", "worktreeId": self.key,
                "operationId": self.operation, "review": id
            }))
        })
    }

    fn displayed(
        &self,
        ticket: &Ticket,
        inspection: &str,
        site: &Site,
        row: &Record,
        plan: &Plan,
        body: &[u8],
    ) -> Result<String> {
        let (task, dispatch, preserved) = site.provenance()?;
        digest(&(
            "private-copy-readback.v1",
            (
                self.ctx.service.generation(),
                self.ctx.run,
                self.ctx.index_owner.ok_or_else(changed)?,
            ),
            (
                self.key,
                task,
                dispatch,
                self.operation,
                self.side,
                site.format,
                site.position,
            ),
            (
                preserved,
                row.created,
                row.flushed.as_ref().ok_or_else(changed)?.at,
                ticket.created + TTL,
            ),
            (
                inspection,
                &ticket.id,
                plan.only_staged,
                plan.bytes,
                hex::encode(Sha256::digest(body)),
            ),
        ))
    }

    fn readback(&self, id: &str, position: u16, register: Option<&str>) -> Result<Value> {
        let ctx = self.ctx;
        let (mut ticket, claim) = self.consume(id, position, register.is_some())?;
        let site = Site::open(&claim, self.key, self.side)?;
        let row = {
            let s = ctx.service.store_guard()?;
            let row = self.pending(&s, &site, &claim)?;
            if row.flushed.is_none()
                || site.position != ticket.position
                || ticket.challenge != site.challenge(ticket.created, Some(&row))?
            {
                return Err(changed());
            }
            row
        };
        // Re-read both origins outside the writer. The private destination
        // can be verified only against the saved original descriptor stamp.
        let observed = site.read(&claim)?;
        let plan = observed.plan(&site, self.operation)?;
        let text = observed.blob.text.as_str();
        let lower = zeroize::Zeroizing::new(text.to_ascii_lowercase());
        if text.starts_with("#!")
            || text.starts_with("MZ")
            || ["%pdf-", "%%eof", "data:", "-----begin", "javascript:"]
                .iter()
                .any(|word| lower.contains(*word))
        {
            return Err(changed());
        }
        let body = text.as_bytes();
        row.verify_existing(&site.home, &plan, body, true)?;
        let flush = row.flushed.as_ref().ok_or_else(changed)?;
        ctx.service.commit_admitted(COMMAND, ctx.epoch, |s| {
            if self.pending(s, &site, &claim)? != row {
                return Err(changed());
            }
            observed.recheck(&site)?;
            row.verify_existing(&site.home, &plan, body, true)?;
            if let Some(expected) = register {
                let checked = ticket.checked.as_ref().ok_or_else(changed)?;
                let displayed =
                    self.displayed(&ticket, &checked.inspection, &site, &row, &plan, body)?;
                if checked.plan != plan
                    || expected != checked.displayed
                    || displayed != checked.displayed
                {
                    return Err(changed());
                }
                let decision = digest(&("private-copy-confirmed.v1", &ticket))?;
                let now = complete(s, &claim, &site, &observed, &plan, &row, Some(decision))?;
                return Ok(json!({
                    "status": "registered", "worktreeId": self.key, "operationId": self.operation,
                    "format": site.format, "position": position, "review": id, "quarantined": true,
                    "onlyStaged": plan.only_staged, "bytes": plan.bytes, "registeredAtMs": now,
                    "authorizedAtMs": row.created, "flushedAtMs": flush.at, "filesChanged": false
                }));
            }
            ticket.id = Uuid::new_v4().to_string();
            let response = json!({
                "status": "receiptPreview", "worktreeId": self.key, "operationId": self.operation,
                "inspection": id, "review": ticket.id, "expiresAtMs": ticket.created + TTL,
                "quarantined": true, "format": site.format, "position": position,
                "onlyStaged": plan.only_staged, "bytes": plan.bytes,
                "text": observed.blob.text.as_str(), "authorizedAtMs": row.created,
                "flushedAtMs": flush.at
            });
            let displayed = self.displayed(&ticket, id, &site, &row, &plan, body)?;
            let now = claim.check(s)?;
            ticket.checked = Some(Readback {
                inspection: id.to_owned(),
                plan,
                displayed,
            });
            guard(ctx, || write(s, TICKET, &json!(ticket), now))?;
            Ok(response)
        })
    }
}

pub(super) fn run(
    ctx: &Context<'_>,
    key: &str,
    operation: &str,
    side: Option<ConflictSide>,
    action: Decision,
) -> Result<Value> {
    let subject = digest(&(
        "private-copy-reconciliation.v1",
        target(ctx, side)?,
        key,
        operation,
    ))?;
    let route = Route {
        ctx,
        key,
        operation,
        side,
        subject,
    };
    match action {
        Decision::Inspect {} => route.inspect(),
        Decision::Review {
            review,
            position,
            confirmed: true,
            acknowledge_existing: true,
        } if valid_token(&review) => route.readback(&review, position, None),
        Decision::Register {
            review,
            position,
            confirmed: true,
            acknowledge_public: true,
            acknowledge_receipt_only: true,
            display_digest,
        } if valid_token(&review) && display_digest.len() == 64 => {
            route.readback(&review, position, Some(&display_digest))
        }
        Decision::Dismiss { review } if valid_token(&review) => route.dismiss(&review),
        _ => Err(invalid()),
    }
}
