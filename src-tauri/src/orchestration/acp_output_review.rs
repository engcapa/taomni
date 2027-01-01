//! Review an offline result on its original live connection. The command
//! never starts a worker or emits a protocol message. A personal report
//! requests a stop; the supervisor still needs the original exit proof.
use super::v2::output::Complete;
use crate::orchestration::{
    acp_document::turn,
    acp_peer::Pin,
    actor_event_cursor::ActorEventCursor,
    contract::{ErrorCode, OrchestrationError, WorkerDoneParams, WorkerOutcome},
    grant_lineage,
    scheduler::{ClaimedDispatch, store_msg_err},
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[path = "acp_output_follow.rs"]
pub(super) mod follow;

const COMMAND: &str = "orchestration_acp_background";
type Result<T> = std::result::Result<T, OrchestrationError>;

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.acpUnsynchronized",
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Request {
    generation: String,
    run_id: String,
    task_id: String,
    dispatch_id: String,
    peer_ref: String,
    revision: String,
    action: Action,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, tag = "type", rename_all = "camelCase")]
enum Action {
    ReadText {},
    FollowText {
        review: String,
        text: String,
        confirmed: bool,
    },
    FollowContext {
        review: String,
        text: String,
        confirmed: bool,
        #[serde(rename = "useOriginal")]
        use_original: bool,
        original: crate::orchestration::acp_document::Evidence,
    },
    PickTurnFile {
        review: String,
    },
    PickFollowingFile {
        review: String,
        known: turn::Prior,
    },
    PickTurnWorkspace {
        review: String,
        known: turn::Prior<true>,
    },
    PickTurnJsonl {
        review: String,
        known: turn::Prior<true>,
    },
    PickTurnNdjson {
        review: String,
        known: turn::Prior<true>,
    },
    PickTurnTsv {
        review: String,
        known: turn::Prior<true>,
    },
    PickTurnColumns {
        review: String,
        known: turn::Prior<true>,
    },
    PickTurnObjects {
        review: String,
        known: turn::Prior<true>,
    },
    PickTurnRecords {
        review: String,
        known: turn::Prior<true>,
    },
    PickTurnQuotedTables {
        review: String,
        known: turn::Prior<true>,
    },
    PickTurnTables {
        review: String,
        known: turn::Prior<true>,
    },
    PickTurnSources {
        review: String,
        known: turn::Prior<true>,
    },
    DismissTurnFile {
        review: String,
        release: String,
    },
    FollowTurnFile {
        review: String,
        text: String,
        confirmed: bool,
        #[serde(rename = "useOriginal")]
        use_original: bool,
        original: Option<crate::orchestration::acp_document::Evidence>,
        approval: turn::Consent,
    },
    FollowTurnWorkspace {
        review: String,
        text: String,
        confirmed: bool,
        #[serde(rename = "useOriginal")]
        use_original: bool,
        original: Option<crate::orchestration::acp_document::Evidence>,
        approval: turn::Consent,
    },
    FollowTurnJsonl {
        review: String,
        text: String,
        confirmed: bool,
        #[serde(rename = "useOriginal")]
        use_original: bool,
        original: crate::orchestration::acp_document::Evidence,
        #[serde(rename = "reviewedJsonl")]
        reviewed_jsonl: bool,
        #[serde(rename = "reviewedTsv")]
        reviewed_tsv: bool,
        #[serde(rename = "reviewedRecords")]
        reviewed_records: bool,
        #[serde(rename = "reviewedTables")]
        reviewed_tables: bool,
        #[serde(rename = "reviewedSources")]
        reviewed_sources: bool,
        approval: turn::Consent,
    },
    FollowTurnColumns {
        review: String,
        text: String,
        confirmed: bool,
        #[serde(rename = "useOriginal")]
        use_original: bool,
        original: crate::orchestration::acp_document::Evidence,
        #[serde(rename = "reviewedColumns")]
        reviewed_columns: bool,
        #[serde(rename = "reviewedObjects")]
        reviewed_objects: bool,
        #[serde(rename = "reviewedQuotedTables")]
        reviewed_quoted_tables: bool,
        #[serde(rename = "reviewedNdjson")]
        reviewed_ndjson: bool,
        #[serde(rename = "reviewedJsonl")]
        reviewed_jsonl: bool,
        #[serde(rename = "reviewedTsv")]
        reviewed_tsv: bool,
        #[serde(rename = "reviewedRecords")]
        reviewed_records: bool,
        #[serde(rename = "reviewedTables")]
        reviewed_tables: bool,
        #[serde(rename = "reviewedSources")]
        reviewed_sources: bool,
        approval: turn::Consent,
    },
    FollowTurnObjects {
        review: String,
        text: String,
        confirmed: bool,
        #[serde(rename = "useOriginal")]
        use_original: bool,
        original: crate::orchestration::acp_document::Evidence,
        #[serde(rename = "reviewedObjects")]
        reviewed_objects: bool,
        #[serde(rename = "reviewedQuotedTables")]
        reviewed_quoted_tables: bool,
        #[serde(rename = "reviewedNdjson")]
        reviewed_ndjson: bool,
        #[serde(rename = "reviewedJsonl")]
        reviewed_jsonl: bool,
        #[serde(rename = "reviewedTsv")]
        reviewed_tsv: bool,
        #[serde(rename = "reviewedRecords")]
        reviewed_records: bool,
        #[serde(rename = "reviewedTables")]
        reviewed_tables: bool,
        #[serde(rename = "reviewedSources")]
        reviewed_sources: bool,
        approval: turn::Consent,
    },
    FollowTurnQuotedTables {
        review: String,
        text: String,
        confirmed: bool,
        #[serde(rename = "useOriginal")]
        use_original: bool,
        original: crate::orchestration::acp_document::Evidence,
        #[serde(rename = "reviewedQuotedTables")]
        reviewed_quoted_tables: bool,
        #[serde(rename = "reviewedNdjson")]
        reviewed_ndjson: bool,
        #[serde(rename = "reviewedJsonl")]
        reviewed_jsonl: bool,
        #[serde(rename = "reviewedTsv")]
        reviewed_tsv: bool,
        #[serde(rename = "reviewedRecords")]
        reviewed_records: bool,
        #[serde(rename = "reviewedTables")]
        reviewed_tables: bool,
        #[serde(rename = "reviewedSources")]
        reviewed_sources: bool,
        approval: turn::Consent,
    },
    FollowTurnNdjson {
        review: String,
        text: String,
        confirmed: bool,
        #[serde(rename = "useOriginal")]
        use_original: bool,
        original: crate::orchestration::acp_document::Evidence,
        #[serde(rename = "reviewedNdjson")]
        reviewed_ndjson: bool,
        #[serde(rename = "reviewedJsonl")]
        reviewed_jsonl: bool,
        #[serde(rename = "reviewedTsv")]
        reviewed_tsv: bool,
        #[serde(rename = "reviewedRecords")]
        reviewed_records: bool,
        #[serde(rename = "reviewedTables")]
        reviewed_tables: bool,
        #[serde(rename = "reviewedSources")]
        reviewed_sources: bool,
        approval: turn::Consent,
    },
    FollowTurnTsv {
        review: String,
        text: String,
        confirmed: bool,
        #[serde(rename = "useOriginal")]
        use_original: bool,
        original: crate::orchestration::acp_document::Evidence,
        #[serde(rename = "reviewedTsv")]
        reviewed_tsv: bool,
        #[serde(rename = "reviewedRecords")]
        reviewed_records: bool,
        #[serde(rename = "reviewedTables")]
        reviewed_tables: bool,
        #[serde(rename = "reviewedSources")]
        reviewed_sources: bool,
        approval: turn::Consent,
    },
    FollowTurnRecords {
        review: String,
        text: String,
        confirmed: bool,
        #[serde(rename = "useOriginal")]
        use_original: bool,
        original: crate::orchestration::acp_document::Evidence,
        #[serde(rename = "reviewedRecords")]
        reviewed_records: bool,
        #[serde(rename = "reviewedTables")]
        reviewed_tables: bool,
        #[serde(rename = "reviewedSources")]
        reviewed_sources: bool,
        approval: turn::Consent,
    },
    FollowTurnTables {
        review: String,
        text: String,
        confirmed: bool,
        #[serde(rename = "useOriginal")]
        use_original: bool,
        original: crate::orchestration::acp_document::Evidence,
        #[serde(rename = "reviewedTables")]
        reviewed_tables: bool,
        #[serde(rename = "reviewedSources")]
        reviewed_sources: bool,
        approval: turn::Consent,
    },
    FollowTurnSources {
        review: String,
        text: String,
        confirmed: bool,
        #[serde(rename = "useOriginal")]
        use_original: bool,
        original: crate::orchestration::acp_document::Evidence,
        #[serde(rename = "reviewedSources")]
        reviewed_sources: bool,
        approval: turn::Consent,
    },
    ReportText {
        review: String,
        accepted: bool,
        confirmed: bool,
    },
}

impl Action {
    // Compare approvals with every format actually shared with this process.
    // A legacy action cannot acknowledge a newer disclosure.
    fn reviewed_formats(&self) -> [bool; 9] {
        match self {
            Self::FollowTurnColumns {
                reviewed_sources,
                reviewed_tables,
                reviewed_records,
                reviewed_tsv,
                reviewed_jsonl,
                reviewed_ndjson,
                reviewed_quoted_tables,
                reviewed_objects,
                reviewed_columns,
                ..
            } => [
                *reviewed_sources,
                *reviewed_tables,
                *reviewed_records,
                *reviewed_tsv,
                *reviewed_jsonl,
                *reviewed_ndjson,
                *reviewed_quoted_tables,
                *reviewed_objects,
                *reviewed_columns,
            ],
            Self::FollowTurnObjects {
                reviewed_sources,
                reviewed_tables,
                reviewed_records,
                reviewed_tsv,
                reviewed_jsonl,
                reviewed_ndjson,
                reviewed_quoted_tables,
                reviewed_objects,
                ..
            } => [
                *reviewed_sources,
                *reviewed_tables,
                *reviewed_records,
                *reviewed_tsv,
                *reviewed_jsonl,
                *reviewed_ndjson,
                *reviewed_quoted_tables,
                *reviewed_objects,
                false,
            ],
            Self::FollowTurnQuotedTables {
                reviewed_sources,
                reviewed_tables,
                reviewed_records,
                reviewed_tsv,
                reviewed_jsonl,
                reviewed_ndjson,
                reviewed_quoted_tables,
                ..
            } => [
                *reviewed_sources,
                *reviewed_tables,
                *reviewed_records,
                *reviewed_tsv,
                *reviewed_jsonl,
                *reviewed_ndjson,
                *reviewed_quoted_tables,
                false,
                false,
            ],
            Self::FollowTurnNdjson {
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
                false,
                false,
                false,
            ],
            Self::FollowTurnJsonl {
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
                false,
                false,
                false,
                false,
            ],
            Self::FollowTurnTsv {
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
                false,
                false,
                false,
                false,
                false,
            ],
            Self::FollowTurnRecords {
                reviewed_sources,
                reviewed_tables,
                reviewed_records,
                ..
            } => [
                *reviewed_sources,
                *reviewed_tables,
                *reviewed_records,
                false,
                false,
                false,
                false,
                false,
                false,
            ],
            Self::FollowTurnTables {
                reviewed_sources,
                reviewed_tables,
                ..
            } => [
                *reviewed_sources,
                *reviewed_tables,
                false,
                false,
                false,
                false,
                false,
                false,
                false,
            ],
            Self::FollowTurnSources {
                reviewed_sources, ..
            } => [
                *reviewed_sources,
                false,
                false,
                false,
                false,
                false,
                false,
                false,
                false,
            ],
            _ => [false; 9],
        }
    }
}

pub(super) struct Source<'a> {
    pub claim: &'a ClaimedDispatch,
    pub pin: &'a Pin,
    pub session: &'a str,
    pub cursor: &'a ActorEventCursor,
    pub vault: u64,
    pub process: &'a std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub original: Option<&'a std::sync::Arc<crate::orchestration::acp_document::Original>>,
}

impl Source<'_> {
    fn ticket(
        &self,
        s: &OrchestrationStore,
        owner: &OrchestrationService,
        window: &str,
        request: &Request,
        answer: &Complete<'_>,
    ) -> Result<String> {
        let c = self.claim;
        let turn = format!("acp-{}", answer.prompt);
        if window != "main"
            || owner.generation() != request.generation
            || s.generation() != owner.generation()
            || !owner.is_primary_writer()
            || owner.is_vault_locked()
            || owner.vault_epoch() != self.vault
            || c.run_id != request.run_id
            || c.task_id != request.task_id
            || c.dispatch_id != request.dispatch_id
            || !(1..=follow::MAX_TURNS).contains(&c.epoch)
            || c.attempt_seq != 1
            || !self.pin.text_only()
            || self.pin.binding() != request.peer_ref
            || now_ms() >= answer.expires
        {
            return Err(denied());
        }
        self.verify_turn(s, owner, answer, &turn)?;
        self.pin.verify_text_plan(s, &c.task_id, "acp-v2")?;
        #[cfg(target_os = "linux")]
        if self.pin.linux_text() {
            crate::orchestration::acp_peer::text_plan::unbilled(
                s,
                &c.dispatch_id,
                false,
                false,
                false,
            )?;
        }
        let grant = grant_lineage::dispatch_binding(s, &c.run_id, &c.dispatch_id, now_ms())?;
        let valid:bool=s.conn.query_row(
            "SELECT EXISTS(
               SELECT 1 FROM dispatches d JOIN tasks t ON t.id=d.task_id
                JOIN runs r ON r.id=t.run_id JOIN sessions a ON a.dispatch_id=d.id AND a.id='sess-'||d.id
                JOIN reservation_turn_links l ON l.dispatch_id=d.id AND l.reservation_turn_id=?8
               WHERE d.id=?1 AND t.id=?2 AND r.id=?3 AND t.active_dispatch_id=d.id
                 AND t.state='running' AND CAST(t.revision AS TEXT)=?4 AND d.state='active'
                 AND d.agent_id='acp-v2' AND d.attempt_seq=1 AND d.epoch=?9 AND d.fenced_at IS NULL
                 AND d.slot_held=0 AND d.environment_id='local' AND d.submission='accepted'
                 AND r.coordinator_principal='desktop-human' AND r.state='active'
                 AND a.provider='acp' AND a.version=?5 AND a.native_session_ref=?6 AND l.native_turn_id=?7
                 AND a.submission='accepted' AND a.liveness='live' AND a.foreground_state='idle'
                 AND a.context_generation=d.epoch
                 AND (SELECT COUNT(*) FROM reservation_turn_links x WHERE x.dispatch_id=d.id)=d.epoch
                 AND NOT EXISTS(SELECT 1 FROM sessions x WHERE x.dispatch_id=d.id AND x.id!=a.id)
                 AND NOT EXISTS(SELECT 1 FROM resume_queue q WHERE q.dispatch_id=d.id)
                 AND NOT EXISTS(SELECT 1 FROM questions q WHERE q.dispatch_id=d.id AND q.status='open')
                 AND NOT EXISTS(SELECT 1 FROM approvals p WHERE p.dispatch_id=d.id AND p.state='open'))",
            params![c.dispatch_id,c.task_id,c.run_id,request.revision,self.pin.version,self.session,turn,follow::reservation(c.epoch),c.epoch],
            |r|r.get(0)
        ).map_err(|_|denied())?;
        if !valid {
            return Err(denied());
        }
        // No digest of answer text is written to events or audit records.
        // The private nonce belongs to just one sealed immutable capture.
        let review = hex::encode(Sha256::digest(
            json!([
                "taomni.acp.offline.answer.v1",
                owner.instance_id(),
                request.generation,
                self.vault,
                c.run_id,
                c.task_id,
                c.dispatch_id,
                request.peer_ref,
                request.revision,
                self.session,
                grant,
                turn,
                answer.message,
                answer.nonce,
                c.epoch,
                answer.expires,
                self.original.map(|item| &item.evidence)
            ])
            .to_string(),
        ));
        let known = answer.prior.map(|p| p.files()).unwrap_or_default();
        Ok(match known.as_slice() {
            [] => review,
            [added] => hex::encode(Sha256::digest(
                json!(["taomni.acp.after-turn-file.v1", review, added]).to_string(),
            )),
            all => hex::encode(Sha256::digest(
                json!(["taomni.acp.after-turn-files.v1", review, all]).to_string(),
            )),
        })
    }

    pub(in crate::orchestration::acp_actor) fn turn_permit(
        &self,
        s: &OrchestrationStore,
        owner: &OrchestrationService,
        window: &str,
        request: &Request,
        answer: Complete<'_>,
    ) -> Result<turn::Permit> {
        let prior = answer.prior.map(|p| p.files()).unwrap_or_default();
        let review = match &request.action {
            Action::PickTurnFile { review } if prior.is_empty() => review,
            Action::PickFollowingFile { review, known } if known.matches(&prior) => review,
            Action::PickTurnWorkspace { review, known }
            | Action::PickTurnSources { review, known }
            | Action::PickTurnTables { review, known }
            | Action::PickTurnQuotedTables { review, known }
            | Action::PickTurnJsonl { review, known }
            | Action::PickTurnNdjson { review, known }
            | Action::PickTurnTsv { review, known }
            | Action::PickTurnColumns { review, known }
            | Action::PickTurnObjects { review, known }
            | Action::PickTurnRecords { review, known }
                if self.pin.workspace_snapshot()
                    && self.original.is_some()
                    && known.matches(&prior) =>
            {
                review
            }
            Action::DismissTurnFile { review, .. } => review,
            _ => return Err(denied()),
        };
        if answer.parts.is_empty()
            || answer.ids.is_empty()
            || self.ticket(s, owner, window, request, &answer)? != *review
            || !self.may_continue(s, owner)?
        {
            return Err(denied());
        }
        turn::Permit::current(
            owner,
            s,
            self.pin,
            self.claim,
            self.process,
            review,
            answer.expires,
            self.vault,
        )
    }

    pub(super) fn read(
        &self,
        s: &OrchestrationStore,
        owner: &OrchestrationService,
        window: &str,
        request: &Request,
        answer: Complete<'_>,
    ) -> Result<Value> {
        let review = self.ticket(s, owner, window, request, &answer)?;
        if !matches!(request.action, Action::ReadText {}) || answer.parts.is_empty() {
            return Err(denied());
        }
        let available = self.may_continue(s, owner)?;
        let _guard = owner.authority_guard(COMMAND, self.vault)?;
        let mut view = json!({"generation":request.generation,"runId":request.run_id,
            "taskId":request.task_id,"dispatchId":request.dispatch_id,"revision":request.revision,
            "peerRef":request.peer_ref,"status":"textReady","messages":answer.parts,"review":review,
            "expiresAtMs":answer.expires});
        if available || self.claim.epoch > 1 {
            view["conversation"] = json!({"turn":self.claim.epoch,"canFollow":available});
            if let Some(material) = self.original {
                view["conversation"]["original"] = json!(material.evidence);
            }
            if let Some(history) = answer.prior {
                history.disclose(&mut view["conversation"]);
            }
        }
        Ok(view)
    }

    pub(super) fn finish(
        &self,
        s: &mut OrchestrationStore,
        owner: &OrchestrationService,
        window: &str,
        request: &Request,
        answer: Complete<'_>,
    ) -> Result<Value> {
        let Action::ReportText {
            review,
            accepted,
            confirmed: true,
        } = &request.action
        else {
            return Err(denied());
        };
        if s.conn.is_autocommit() || &self.ticket(s, owner, window, request, &answer)? != review {
            return Err(denied());
        }
        let now = now_ms();
        if now >= answer.expires {
            return Err(denied());
        }
        let (mut receipt, _) = s.worker_done(
            &WorkerDoneParams {
                task_id: request.task_id.clone(),
                dispatch_id: request.dispatch_id.clone(),
                revision: request.revision.clone(),
                outcome: if *accepted {
                    WorkerOutcome::Succeeded
                } else {
                    WorkerOutcome::Failed
                },
                evidence_refs: vec![format!("acp-output:{}", uuid::Uuid::new_v4())],
            },
            now,
        )?;
        s.append_event(
            Some(&request.run_id),
            &request.dispatch_id,
            self.claim.epoch,
            "dispatch.acp_text_reviewed",
            &json!({"accepted":accepted,"messageCount":answer.parts.len()}),
            now,
        )
        .map_err(|e| store_msg_err(&e))?;
        receipt["generation"] = json!(request.generation);
        receipt["runId"] = json!(request.run_id);
        receipt["revision"] = json!(request.revision);
        receipt["peerRef"] = json!(request.peer_ref);
        receipt["review"] = json!(review);
        Ok(receipt)
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[path = "acp_output_live.rs"]
pub(super) mod live;
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub(crate) use live::execute;
