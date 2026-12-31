//! Two owner decisions and two independently authenticated reads. Only
//! a byte-for-byte match can enter the ordinary once-only ready state.
//! The held states remain "reading" on disk. No schema change grants
//! post-restart authority to a pending review.
use super::{
    Access, Failure, Operation, OrchestrationService, OrchestrationStore, Projection, REMOTE,
    Result, SFTP_TEXT, Scope, denied, now_ms,
    ssh::public_text::{Authorization, Text},
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

const PREVIEW: &str = "awaitingText";
const CHECKING: &str = "checkingText";
const POLICY: &str = "worker.session.sftp.text.handoff.v1";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Consent {
    pub(super) view: String,
    pub(super) target_ref: String,
    pub(super) sha256: String,
    pub(super) bytes: usize,
    pub(super) confirmed: bool,
    pub(super) authorize_recheck: bool,
}

pub(super) fn decision(
    owner: &OrchestrationService,
    access: Access,
    id: &str,
    consent: Option<Consent>,
) -> Result<Value> {
    if access.scope != Scope::SftpPublicText {
        return Err(denied());
    }
    let op = owner
        .worker_sessions
        .find(&access.dispatch)?
        .ok_or_else(denied)?;
    if op.id != id {
        return Err(denied());
    }
    let review = &op.approval;
    review.access.verify_current(access)?;
    review.while_current(|| {
        if let Some(c) = consent {
            owner.commit_admitted(REMOTE, review.access.vault, |s| {
                review.verify(owner, s)?;
                op.input(s, PREVIEW)?;
                let mut data = op.data.lock().map_err(|_| denied())?;
                let Some(Projection::PublicText(text)) = data.as_mut() else {
                    return Err(denied());
                };
                if !text.belongs_to(review) {
                    return Err(denied());
                }
                let auth = text.approve(id, &c, now_ms())?;
                let saved=s.conn.execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                    SELECT ?1,'desktop:main',?2,'approved',?3,?4
                    WHERE NOT EXISTS(SELECT 1 FROM audit_log WHERE operation_id=?1)",
                    params![op.text_key(),POLICY,auth.proof,auth.at]).map_err(|_|denied())?;
                if saved != 1 || op.stale() {
                    return Err(denied());
                }
                op.indicate(s, PREVIEW, CHECKING)?;
                Ok(json!({"status":CHECKING,"operationId":op.id,"view":c.view,
                   "targetRef":c.target_ref,"expiresAtMs":op.expires}))
            })
        } else {
            let s = owner.store_guard()?;
            review.verify(owner, &s)?;
            op.input(&s, PREVIEW)?;
            let mut data = op.data.lock().map_err(|_| denied())?;
            let Some(Projection::PublicText(text)) = data.as_mut() else {
                return Err(denied());
            };
            if !text.belongs_to(review) || op.stale() {
                return Err(denied());
            }
            text.view(id, review, op.expires)
        }
    })
}

impl Operation {
    fn stale(&self) -> bool {
        self.stop.is_cancelled() || self.expires <= now_ms()
    }

    fn text_key(&self) -> String {
        format!("{POLICY}.{}", self.id)
    }

    // The original receipt and both independent authorizations must
    // survive as unique rows for the same task, dispatch, lease and scope.
    fn input(&self, s: &OrchestrationStore, phase: &str) -> Result<()> {
        let a = &self.approval.access;
        if self.stale() || a.scope != Scope::SftpPublicText || a.generation != s.generation() {
            return Err(denied());
        }
        let state = if phase == "ready" { "ready" } else { "reading" };
        let exists:bool=s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
             WHERE r.operation_id=?1 AND r.generation=?2 AND r.task_id=?3 AND r.dispatch_id=?4
                AND r.epoch=?5 AND r.action=?6 AND r.target_digest=?7 AND r.state=?8
                AND r.expires_at=?9 AND r.started_at<=r.updated_at AND r.updated_at<=?10
                AND r.expires_at-r.started_at<=90000 AND r.expires_at>?10
                AND a.actor='desktop:main' AND a.policy=?11 AND a.decision='confirmed'
                AND a.result=?12 AND a.created_at=r.started_at
                AND (SELECT COUNT(*) FROM audit_log WHERE operation_id=?1)=1
                AND (SELECT COUNT(*) FROM audit_log WHERE operation_id=?13)=?14)",
            params![self.id,a.generation,a.task,a.dispatch,a.epoch,SFTP_TEXT,
                self.approval.resource.digest(),state,self.expires,now_ms(),a.scope.policy(),phase,
                self.text_key(),i64::from(matches!(phase,CHECKING|"ready"))],|row|row.get(0)
        ).map_err(|_|denied())?;
        if !exists {
            return Err(denied());
        }
        Ok(())
    }

    fn indicate(&self, s: &OrchestrationStore, from: &str, to: &str) -> Result<()> {
        if self.stale()||s.conn.execute(
            "UPDATE audit_log SET result=?1 WHERE operation_id=?2 AND result=?3 AND actor='desktop:main'
             AND policy=?4 AND decision='confirmed'",
            params![to,self.id,from,Scope::SftpPublicText.policy()]
        ).map_err(|_|denied())?!=1{return Err(denied());}
        self.event(s, to, now_ms())?;
        Ok(())
    }

    fn authorized(&self, s: &OrchestrationStore, auth: &Authorization) -> Result<()> {
        let allowed:bool=s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM audit_log a JOIN worker_session_receipts r ON r.operation_id=?1
             WHERE a.operation_id=?2 AND a.policy=?3 AND a.actor='desktop:main'
              AND a.decision='approved' AND a.result=?4 AND a.created_at=?5
              AND a.created_at>=r.started_at AND a.created_at<r.expires_at AND a.created_at<=?6)",
            params![self.id,self.text_key(),POLICY,auth.proof,auth.at,now_ms()],|row|row.get(0)
        ).map_err(|_|denied())?;
        if !allowed || self.stale() {
            return Err(denied());
        }
        Ok(())
    }

    // After taking the first body, only its validated, one-time decision
    // remains with the operation. The second connection must prove it again.
    pub(super) fn verify_text_read(&self, s: &OrchestrationStore) -> Result<()> {
        if let Some(auth) = self.text_recheck.get() {
            self.input(s, CHECKING)?;
            self.authorized(s, auth)
        } else {
            self.input(s, "reading")
        }
    }

    pub(super) fn observe_text(
        &self,
        s: &OrchestrationStore,
        data: Option<&Projection>,
    ) -> Result<()> {
        let Some(value) = data else {
            return self.verify_text_read(s);
        };
        let Projection::PublicText(text) = value else {
            return Err(denied());
        };
        if !text.belongs_to(&self.approval) {
            return Err(denied());
        }
        if self.text_recheck.get().is_some() {
            return self.public_text_current(s, value, true);
        }
        if text.held_for(&self.id) {
            return self.input(s, PREVIEW);
        }
        self.input(s, CHECKING)?;
        self.authorized(s, text.authorization(&self.id, false).ok_or_else(denied)?)
    }

    pub(super) fn public_text_current(
        &self,
        s: &OrchestrationStore,
        projection: &Projection,
        ready: bool,
    ) -> Result<()> {
        let Projection::PublicText(text) = projection else {
            return Err(denied());
        };
        self.input(s, if ready { "ready" } else { CHECKING })?;
        if !text.belongs_to(&self.approval) {
            return Err(denied());
        }
        let auth = text.authorization(&self.id, true).ok_or_else(denied)?;
        if self.text_recheck.get() != Some(auth) {
            return Err(denied());
        }
        self.authorized(s, auth)
    }

    pub(super) fn hold_public_text(&self, projection: Projection) -> Result<()> {
        let Projection::PublicText(mut text) = projection else {
            return Err(denied());
        };
        let review = &self.approval;
        let owner = review.owner.upgrade().ok_or_else(denied)?;
        review.while_current(|| {
            owner.commit_admitted(REMOTE, review.access.vault, |s| {
                review.verify(&owner, s)?;
                self.input(s, "reading")?;
                let mut data = self.data.lock().map_err(|_| denied())?;
                if data.is_some() || !text.belongs_to(review) {
                    return Err(denied());
                }
                text.hold(&self.id)?;
                self.indicate(s, "reading", PREVIEW)?;
                *data = Some(Projection::PublicText(text));
                Ok(())
            })
        })
    }

    pub(super) fn take_authorized_text(&self) -> Result<Option<Box<Text>>> {
        let review = &self.approval;
        let owner = review.owner.upgrade().ok_or_else(denied)?;
        review.while_current(|| {
            let s = owner.store_guard()?;
            review.verify(&owner, &s)?;
            let mut data = self.data.lock().map_err(|_| denied())?;
            let Some(Projection::PublicText(item)) = data.as_ref() else {
                return Err(denied());
            };
            if !item.belongs_to(review) {
                return Err(denied());
            }
            let Some(authorized) = item.authorization(&self.id, false) else {
                self.input(&s, PREVIEW)?;
                return Ok(None);
            };
            self.input(&s, CHECKING)?;
            self.authorized(&s, authorized)?;
            self.text_recheck
                .set(authorized.clone())
                .map_err(|_| denied())?;
            let Some(Projection::PublicText(item)) = data.take() else {
                return Err(denied());
            };
            Ok(Some(item))
        })
    }

    // No connection, database guard, Vault guard or synchronous lock
    // survives the person's decision. Cancellation shuts down either read.
    pub(super) async fn second_read(
        self: &Arc<Self>,
        first: Projection,
    ) -> std::result::Result<Projection, Failure> {
        let op = self.clone();
        tokio::task::spawn_blocking(move || op.hold_public_text(first))
            .await
            .map_err(|_| Failure::Revoked)?
            .map_err(|_| Failure::Revoked)?;
        let approved = loop {
            tokio::select! {
                _=self.stop.cancelled()=>return Err(Failure::Revoked),
                _=tokio::time::sleep(Duration::from_millis(200))=>{
                    if self.expires<=now_ms(){return Err(Failure::Revoked);}
                    let op=self.clone();
                    if let Some(text)=tokio::task::spawn_blocking(move||op.take_authorized_text()).await
                       .map_err(|_|Failure::Revoked)?.map_err(|_|Failure::Revoked)?{
                        break text;
                    }
                }
            }
        };
        let fresh = self.read_live().await?;
        if self.stale() {
            return Err(Failure::Revoked);
        }
        approved.checked(&self.id, &self.approval, fresh)
    }
}
