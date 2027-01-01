//! A follow-up is a personal decision to keep one specific offline conversation.
//! Only opaque audit bindings and an ordinary scheduler wake survive a restart.
//! The original actor must supply the body and every preceding turn witness.
use super::{
    Action, ClaimedDispatch, Complete, OrchestrationService, OrchestrationStore, Pin, Request,
    Result, Source, Value, denied, grant_lineage, json, now_ms, params, store_msg_err,
};
use crate::orchestration::{
    acp_document::{self, turn},
    executor::EphemeralSecretFilter,
    search_projection::restricted,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

pub(crate) const MAX_TURNS: i64 = 8;
const POLICY: &str = "acp.text.follow.v1";
const TTL: i64 = 120_000;

pub(super) fn reservation(epoch: i64) -> String {
    if epoch == 1 {
        "turn-1".into()
    } else {
        format!("resume-{epoch}")
    }
}

fn key(dispatch: &str, epoch: i64) -> String {
    format!("{POLICY}.{dispatch}.{epoch}")
}

fn valid(text: &str) -> bool {
    !text.is_empty() && text.trim() == text && text.len() <= 2048
        && !text.chars().any(|c| c.is_control()
            || matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'|'\u{2029}'|'\u{2060}'..='\u{206f}'|'\u{feff}'))
        && !text.contains("AIza")
        && !restricted(text,&EphemeralSecretFilter::new(0,vec![]))
}

#[derive(Clone, Serialize)]
struct Decision {
    rpc: u64,
    message: String,
    ids: Vec<String>,
    nonce: String,
    approved: i64,
    revision: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    attached: Option<turn::Received>,
}

#[derive(Clone)]
pub(crate) struct History {
    generation: String,
    instance: String,
    session: String,
    dispatch: String,
    peer: String,
    grant: String,
    vault: u64,
    decisions: Vec<Decision>,
    original: Option<Arc<acp_document::Original>>,
}

impl History {
    pub(super) fn files(&self) -> Vec<turn::Known> {
        self.decisions
            .iter()
            .filter_map(|decision| decision.attached.as_ref().map(|item| item.added.clone()))
            .collect()
    }

    pub(super) fn disclose(&self, view: &mut Value) {
        match self.files().as_slice() {
            [] => {}
            [item] => view["added"] = json!(item),
            items => view["documents"] = json!(items),
        }
    }

    // Each decision owns its own proof of delivery. A write in flight
    // can replace only the latest check, never an earlier receipt.
    pub(in crate::orchestration::acp_actor) fn delivery_context(
        &self,
        process: &Arc<std::sync::atomic::AtomicBool>,
        epoch: i64,
        transfer: Option<&turn::Received>,
    ) -> bool {
        if epoch != self.decisions.len() as i64 + 1 {
            return false;
        }
        let mut pending = transfer;
        for (index, decision) in self.decisions.iter().enumerate() {
            let Some(received) = &decision.attached else {
                continue;
            };
            let turn = index as i64 + 2;
            if !received.added.from_turn(turn) {
                return false;
            }
            if turn == epoch
                && let Some(new) = pending.take()
            {
                if !received.same_pending(new, process, epoch) {
                    return false;
                }
            } else if !received.current(process, turn) {
                return false;
            }
        }
        pending.is_none()
    }

    // The dispatch ledger cannot recreate this process-owned reference.
    pub(in crate::orchestration::acp_actor) fn same_process_input(
        &self,
        original: Option<&Arc<acp_document::Original>>,
    ) -> bool {
        match (&self.original, original) {
            (None, None) => true,
            (Some(active), Some(current)) => Arc::ptr_eq(active, current),
            _ => false,
        }
    }

    pub(crate) fn observed(&self, id: &str) -> bool {
        self.decisions
            .iter()
            .any(|d| d.message == id || d.ids.iter().any(|past| past == id))
    }

    pub(crate) fn previous(&self) -> impl Iterator<Item = String> + '_ {
        self.decisions.iter().map(|d| format!("acp-{}", d.rpc))
    }

    fn audit(&self, count: usize) -> String {
        // Nonces are random, per-capture values. No prompt or answer bytes
        // or hashes of those bytes are part of the persisted record.
        let data = json!([
            POLICY,
            self.generation,
            self.instance,
            self.session,
            self.dispatch,
            self.peer,
            self.grant,
            self.vault,
            &self.decisions[..count],
            self.original.as_ref().map(|item| &item.evidence)
        ]);
        json!({"turn":count+1,"binding":hex::encode(Sha256::digest(data.to_string()))}).to_string()
    }

    pub(super) fn verify(
        &self,
        s: &OrchestrationStore,
        owner: &OrchestrationService,
        claim: &ClaimedDispatch,
        pin: &Pin,
        session: &str,
        grant: &str,
    ) -> Result<()> {
        if !(2..=MAX_TURNS).contains(&claim.epoch)
            || !claim.resumed
            || claim.attempt_seq != 1
            || self.decisions.len() + 1 != claim.epoch as usize
            || self.dispatch != claim.dispatch_id
            || s.generation() != self.generation
            || owner.generation() != self.generation
            || owner.instance_id() != self.instance
            || self.vault != owner.vault_epoch()
            || owner.is_vault_locked()
            || !owner.is_primary_writer()
            || self.peer != pin.binding()
            || self.grant != grant
            || self.session != session
            || self
                .decisions
                .iter()
                .filter_map(|d| d.attached.as_ref())
                .any(|w| !w.authorized(s, pin, claim))
            || !eligible(s, owner, pin, claim, self.original.as_ref())?
        {
            return Err(denied());
        }
        for (i, decision) in self.decisions.iter().enumerate() {
            let epoch = i as i64 + 1;
            let ok: bool = s
                .conn
                .query_row(
                    "SELECT (SELECT COUNT(*)=1 AND SUM(CASE WHEN actor='desktop:main' AND policy=?2
                 AND decision='approved' AND result=?3 AND created_at=?4 THEN 1 ELSE 0 END)=1
                 FROM audit_log WHERE operation_id=?1)
                 AND EXISTS(SELECT 1 FROM reservation_turn_links WHERE dispatch_id=?5
                     AND reservation_turn_id=?6 AND native_turn_id=?7)",
                    params![
                        key(&self.dispatch, epoch + 1),
                        POLICY,
                        self.audit(i + 1),
                        decision.approved,
                        self.dispatch,
                        reservation(epoch),
                        format!("acp-{}", decision.rpc)
                    ],
                    |r| r.get(0),
                )
                .map_err(|_| denied())?;
            if !ok || decision.approved > now_ms() {
                return Err(denied());
            }
        }
        Ok(())
    }

    pub(crate) fn delivery(
        &self,
        s: &OrchestrationStore,
        owner: &OrchestrationService,
        claim: &ClaimedDispatch,
        pin: &Pin,
        session: &str,
    ) -> Result<()> {
        let grant =
            grant_lineage::dispatch_binding(s, &claim.run_id, &claim.dispatch_id, now_ms())?;
        self.verify(s, owner, claim, pin, session, &grant)?;
        pin.verify_text_plan(s, &claim.task_id, "acp-v2")?;
        #[cfg(target_os = "linux")]
        if pin.linux_text() {
            crate::orchestration::acp_peer::text_plan::unbilled(
                s,
                &claim.dispatch_id,
                false,
                false,
                false,
            )?;
        }
        let revision = self
            .decisions
            .last()
            .and_then(|d| d.revision.checked_add(1))
            .ok_or_else(denied)?;
        let ok:bool=s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM dispatches d JOIN tasks t ON t.id=d.task_id
             JOIN runs r ON r.id=t.run_id JOIN sessions a ON a.dispatch_id=d.id
             WHERE d.id=?1 AND d.epoch=?2 AND d.slot_held=1 AND d.state='active'
               AND d.attempt_seq=1 AND d.fenced_at IS NULL AND d.environment_id='local'
               AND d.submission='accepted' AND d.agent_id='acp-v2'
               AND t.id=?3 AND t.revision=?4 AND t.state='running' AND t.active_dispatch_id=d.id
               AND r.id=?5 AND r.state='active' AND r.coordinator_principal='desktop-human'
               AND a.id='sess-'||d.id AND a.context_generation=d.epoch-1 AND a.provider='acp'
               AND a.version=?6 AND a.native_session_ref=?7 AND a.submission='accepted'
               AND a.foreground_state='idle' AND a.liveness='live'
               AND NOT EXISTS (SELECT 1 FROM sessions x WHERE x.dispatch_id=d.id AND x.id!=a.id)
               AND NOT EXISTS (SELECT 1 FROM resume_queue q WHERE q.dispatch_id=d.id)
               AND NOT EXISTS (SELECT 1 FROM approvals p WHERE p.dispatch_id=d.id AND p.state='open')
               AND (SELECT COUNT(*) FROM reservation_turn_links l WHERE l.dispatch_id=d.id)=d.epoch-1)",
            params![self.dispatch,claim.epoch,claim.task_id,revision,claim.run_id,pin.version,session],
            |r|r.get(0)
        ).map_err(|_| denied())?;
        if !ok {
            return Err(denied());
        }
        Ok(())
    }
}

fn eligible(
    s: &OrchestrationStore,
    owner: &OrchestrationService,
    pin: &Pin,
    c: &ClaimedDispatch,
    original: Option<&Arc<acp_document::Original>>,
) -> Result<bool> {
    if !pin.text_only() {
        return Ok(false);
    }
    let valid = match original {
        Some(item) => item.current(s, owner, c, pin),
        None => !pin.workspace_snapshot() && acp_document::bound(s, &c.task_id)?.is_none(),
    };
    if !valid {
        return Ok(false);
    }
    s.conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks t WHERE t.id=?1
            AND COALESCE(json_extract(t.spec_json,'$.turnMode'),'')<>'strict'
            AND NOT EXISTS(SELECT 1 FROM question_wakes WHERE dispatch_id=?2)
            AND NOT EXISTS(SELECT 1 FROM questions WHERE dispatch_id=?2))",
            params![c.task_id, c.dispatch_id],
            |r| r.get(0),
        )
        .map_err(|_| denied())
}

pub(crate) struct Staged {
    history: Arc<History>,
    file: Option<turn::Delivery>,
    text: Arc<Mutex<Option<Zeroizing<String>>>>,
    deadline: Instant,
    expires: i64,
}

pub(crate) struct Sending {
    pub history: Arc<History>,
    pub file: Option<turn::Delivery>,
    pub text: Zeroizing<String>,
    pub deadline: Instant,
    pub expires: i64,
}

impl Staged {
    pub(crate) fn take(self, nonce: &str) -> Result<Sending> {
        let text = self
            .text
            .lock()
            .map_err(|_| denied())?
            .take()
            .ok_or_else(denied)?;
        if now_ms() >= self.expires
            || Instant::now() >= self.deadline
            || !self
                .history
                .decisions
                .last()
                .is_some_and(|d| d.nonce == nonce)
        {
            return Err(denied());
        }
        Ok(Sending {
            history: self.history,
            file: self.file,
            text,
            deadline: self.deadline,
            expires: self.expires,
        })
    }
}

impl Source<'_> {
    pub(super) fn may_continue(
        &self,
        s: &OrchestrationStore,
        owner: &OrchestrationService,
    ) -> Result<bool> {
        if self.claim.epoch >= MAX_TURNS
            || !eligible(s, owner, self.pin, self.claim, self.original)?
        {
            return Ok(false);
        }
        s.conn
            .query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1)",
                [key(&self.claim.dispatch_id, self.claim.epoch + 1)],
                |r| r.get(0),
            )
            .map_err(|_| denied())
    }

    pub(in crate::orchestration::acp_actor) fn queue(
        &self,
        s: &mut OrchestrationStore,
        owner: &OrchestrationService,
        window: &str,
        request: &Request,
        answer: Complete<'_>,
    ) -> Result<(Value, Staged)> {
        let previous = answer.prior.map(History::files).unwrap_or_default();
        let (review, text, extra) = match (self.original, &request.action) {
            (
                None,
                Action::FollowText {
                    review,
                    text,
                    confirmed: true,
                },
            ) if previous.is_empty() => (review, text, None),
            (
                Some(item),
                Action::FollowContext {
                    review,
                    text,
                    confirmed: true,
                    use_original: true,
                    original,
                },
            ) if &item.evidence == original && previous.is_empty() => (review, text, None),
            (
                initial,
                Action::FollowTurnFile {
                    review,
                    text,
                    confirmed: true,
                    use_original,
                    original,
                    approval,
                },
            )
            | (
                initial,
                Action::FollowTurnWorkspace {
                    review,
                    text,
                    confirmed: true,
                    use_original,
                    original,
                    approval,
                },
            ) if *use_original == initial.is_some()
                && original.as_ref() == initial.map(|item| &item.evidence) =>
            {
                let workspace = matches!(&request.action, Action::FollowTurnWorkspace { .. });
                if workspace && (!self.pin.workspace_snapshot() || initial.is_none()) {
                    return Err(denied());
                }
                (review, text, approval.selection(&previous, workspace)?)
            }
            (
                Some(initial),
                Action::FollowTurnSources {
                    review,
                    text,
                    confirmed: true,
                    use_original: true,
                    reviewed_sources: true,
                    original,
                    approval,
                },
            )
            | (
                Some(initial),
                Action::FollowTurnJsonl {
                    review,
                    text,
                    confirmed: true,
                    use_original: true,
                    reviewed_jsonl: true,
                    original,
                    approval,
                    ..
                },
            )
            | (
                Some(initial),
                Action::FollowTurnQuotedTables {
                    review,
                    text,
                    confirmed: true,
                    use_original: true,
                    reviewed_quoted_tables: true,
                    original,
                    approval,
                    ..
                },
            )
            | (
                Some(initial),
                Action::FollowTurnNdjson {
                    review,
                    text,
                    confirmed: true,
                    use_original: true,
                    reviewed_ndjson: true,
                    original,
                    approval,
                    ..
                },
            )
            | (
                Some(initial),
                Action::FollowTurnTsv {
                    review,
                    text,
                    confirmed: true,
                    use_original: true,
                    reviewed_tsv: true,
                    original,
                    approval,
                    ..
                },
            )
            | (
                Some(initial),
                Action::FollowTurnRecords {
                    review,
                    text,
                    confirmed: true,
                    use_original: true,
                    reviewed_records: true,
                    original,
                    approval,
                    ..
                },
            )
            | (
                Some(initial),
                Action::FollowTurnTables {
                    review,
                    text,
                    confirmed: true,
                    use_original: true,
                    reviewed_tables: true,
                    original,
                    approval,
                    ..
                },
            ) if self.pin.workspace_snapshot() && &initial.evidence == original => {
                (review, text, approval.selection(&previous, true)?)
            }
            _ => return Err(denied()),
        };
        // Every future question sees all prior disclosures, even a reuse
        // with no fresh material. Never accept a legacy decision in that case.
        let disclosed = |kind: fn(&turn::Known) -> bool| {
            previous.iter().any(kind) || extra.as_ref().is_some_and(|(added, _)| kind(added))
        };
        let history = [
            disclosed(turn::Known::has_sources),
            disclosed(turn::Known::has_tables),
            disclosed(turn::Known::has_records),
            disclosed(turn::Known::has_tsv),
            disclosed(turn::Known::has_jsonl),
            disclosed(turn::Known::has_ndjson),
            disclosed(turn::Known::has_quoted_tables),
        ];
        let reviewed = match &request.action {
            Action::FollowTurnQuotedTables {
                reviewed_sources,
                reviewed_tables,
                reviewed_records,
                reviewed_tsv,
                reviewed_jsonl,
                reviewed_ndjson,
                ..
            } => [
                *reviewed_sources,
                *reviewed_tables,
                *reviewed_records,
                *reviewed_tsv,
                *reviewed_jsonl,
                *reviewed_ndjson,
                true,
            ],
            Action::FollowTurnNdjson {
                reviewed_sources,
                reviewed_tables,
                reviewed_records,
                reviewed_tsv,
                reviewed_jsonl,
                ..
            } => [
                *reviewed_sources,
                *reviewed_tables,
                *reviewed_records,
                *reviewed_tsv,
                *reviewed_jsonl,
                true,
                false,
            ],
            Action::FollowTurnJsonl {
                reviewed_sources,
                reviewed_tables,
                reviewed_records,
                reviewed_tsv,
                ..
            } => [
                *reviewed_sources,
                *reviewed_tables,
                *reviewed_records,
                *reviewed_tsv,
                true,
                false,
                false,
            ],
            Action::FollowTurnTsv {
                reviewed_sources,
                reviewed_tables,
                reviewed_records,
                ..
            } => [
                *reviewed_sources,
                *reviewed_tables,
                *reviewed_records,
                true,
                false,
                false,
                false,
            ],
            Action::FollowTurnRecords {
                reviewed_sources,
                reviewed_tables,
                ..
            } => [
                *reviewed_sources,
                *reviewed_tables,
                true,
                false,
                false,
                false,
                false,
            ],
            Action::FollowTurnTables {
                reviewed_sources, ..
            } => [*reviewed_sources, true, false, false, false, false, false],
            Action::FollowTurnSources { .. } => [true, false, false, false, false, false, false],
            _ => [false; 7],
        };
        if history != reviewed
            || s.conn.is_autocommit()
            || !valid(text)
            || answer.parts.is_empty()
            || answer.ids.is_empty()
            || self.ticket(s, owner, window, request, &answer)? != *review
            || !self.may_continue(s, owner)?
        {
            return Err(denied());
        }
        let c = self.claim;
        let file = extra
            .map(|(added, decision)| {
                turn::Permit::current(
                    owner,
                    s,
                    self.pin,
                    c,
                    self.process,
                    review,
                    answer.expires,
                    self.vault,
                )?
                .consume(owner, added, decision)
            })
            .transpose()?;
        let now = now_ms();
        let expires = answer
            .expires
            .min(now.checked_add(TTL).ok_or_else(denied)?)
            .min(file.as_ref().map(|f| f.expires).unwrap_or(i64::MAX));
        if expires <= now {
            return Err(denied());
        }
        let deadline = Instant::now() + Duration::from_millis((expires - now) as u64);
        let deadline = file
            .as_ref()
            .map(|f| f.deadline.min(deadline))
            .unwrap_or(deadline);
        let mut history = if let Some(history) = answer.prior {
            history.clone()
        } else {
            History {
                generation: s.generation().to_owned(),
                instance: owner.instance_id().to_owned(),
                session: self.session.to_owned(),
                dispatch: c.dispatch_id.clone(),
                peer: self.pin.binding(),
                grant: grant_lineage::dispatch_binding(s, &c.run_id, &c.dispatch_id, now)?,
                vault: self.vault,
                decisions: Vec::new(),
                original: self.original.cloned(),
            }
        };
        history.decisions.push(Decision {
            rpc: answer.prompt,
            message: answer.message.to_owned(),
            ids: answer.ids.iter().map(|v| (*v).to_owned()).collect(),
            nonce: answer.nonce.to_owned(),
            approved: now,
            revision: request.revision.parse().map_err(|_| denied())?,
            attached: file.as_ref().map(|d| d.receipt.clone()),
        });
        if history.decisions.len() != c.epoch as usize {
            return Err(denied());
        }
        let prompt = Arc::new(Mutex::new(Some(Zeroizing::new(text.clone()))));
        let weak = Arc::downgrade(&prompt);
        tokio::runtime::Handle::try_current()
            .map_err(|_| denied())?
            .spawn(async move {
                tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await;
                if let Some(pending) = weak.upgrade() {
                    pending.lock().unwrap_or_else(|e| e.into_inner()).take();
                }
            });
        let epoch = c.epoch + 1;
        let op = key(&c.dispatch_id, epoch);
        let audit = history.audit(c.epoch as usize);
        if s.conn.execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             SELECT ?1,'desktop:main',?2,'approved',?3,?4
             WHERE NOT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1)",
            params![op,POLICY,audit,now]
        ).map_err(|_|denied())?!=1 || s.conn.execute(
            "INSERT INTO resume_queue(run_id,task_id,dispatch_id,wake_generation,enqueued_at)
             VALUES(?1,?2,?3,?4,?5)",
            params![c.run_id,c.task_id,c.dispatch_id,c.epoch,now]
        ).map_err(|_|denied())?!=1 {return Err(denied());}
        s.append_event(
            Some(&c.run_id),
            &c.dispatch_id,
            c.epoch,
            "dispatch.acp_text_queued",
            &json!({"turn":epoch,"expiresAtMs":expires}),
            now,
        )
        .map_err(|e| store_msg_err(&e))?;
        if Instant::now() >= deadline || now_ms() >= expires {
            return Err(denied());
        }
        let mut receipt = json!({"generation":request.generation,"runId":c.run_id,"taskId":c.task_id,
            "dispatchId":c.dispatch_id,"revision":request.revision,"peerRef":request.peer_ref,
            "status":"followQueued","turn":epoch,"review":review,"expiresAtMs":expires});
        if let Some(origin) = self.original {
            receipt["original"] = json!(origin.evidence);
        }
        history.disclose(&mut receipt);
        Ok((
            receipt,
            Staged {
                history: Arc::new(history),
                file,
                text: prompt,
                deadline,
                expires,
            },
        ))
    }

    pub(super) fn verify_turn(
        &self,
        s: &OrchestrationStore,
        owner: &OrchestrationService,
        answer: &Complete<'_>,
        turn: &str,
    ) -> Result<()> {
        let c = self.claim;
        let witnessed = match answer.prior {
            None => c.epoch == 1 && !c.resumed && self.cursor.ended(1, self.session, turn),
            Some(history) => {
                let grant =
                    grant_lineage::dispatch_binding(s, &c.run_id, &c.dispatch_id, now_ms())?;
                if !history.same_process_input(self.original)
                    || !history.delivery_context(self.process, c.epoch, None)
                {
                    return Err(denied());
                }
                history.verify(s, owner, c, self.pin, self.session, &grant)?;
                self.cursor
                    .ended_conversation(self.session, history.previous(), turn)
                    && !history.observed(answer.message)
                    && !answer.ids.iter().any(|id| history.observed(id))
            }
        };
        if !witnessed {
            return Err(denied());
        }
        Ok(())
    }
}
