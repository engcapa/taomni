//! Profile-wide offline viewer approval. Window events carry only a one-use
//! challenge. Decisions and source buffers stay in their original WebView.
use super::{Lease, Lifecycle, Owner, Result, Version, new_token, stale};
use serde::Serialize;
use std::collections::BTreeMap;
use tokio::sync::oneshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Round {
    Review,
    Check,
    Commit,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Claim {
    pub operation_id: String,
    pub round: Round,
    pub documents: Vec<Version>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Participant {
    lease: Lease,
    documents: Vec<Version>,
}

type Roster = BTreeMap<String, Participant>;

struct Question {
    notice: String,
    claimed: bool,
    ready: Option<oneshot::Sender<()>>,
    reply: oneshot::Sender<bool>,
}

pub(super) struct Batch {
    operation_id: String,
    roster: Roster,
    awaiting_review: bool,
    round: Round,
    pending: BTreeMap<String, Question>,
    accepted: usize,
    invalid: bool,
}

impl Batch {
    pub(super) fn frozen(&self) -> bool {
        self.round != Round::Review
    }

    pub(super) fn forget_window(&mut self, lease: &Lease) {
        if self
            .roster
            .get(&lease.label)
            .is_some_and(|p| p.lease == *lease)
        {
            self.pending.remove(&lease.label);
            self.invalid = true;
        }
    }

    fn approved(&self) -> bool {
        !self.awaiting_review
            && !self.invalid
            && self.accepted == self.roster.len()
            && self.pending.is_empty()
    }

    fn ask(&mut self, round: Round) -> Vec<Delivery> {
        self.round = round;
        self.accepted = 0;
        let mut requests = Vec::with_capacity(self.roster.len());
        for label in self.roster.keys() {
            let notice = new_token();
            let (ready, claimed) = oneshot::channel();
            let (reply, response) = oneshot::channel();
            self.pending.insert(
                label.clone(),
                Question {
                    notice: notice.clone(),
                    claimed: false,
                    ready: Some(ready),
                    reply,
                },
            );
            requests.push(Delivery {
                label: label.clone(),
                notice,
                claimed,
                response,
            });
        }
        requests.sort_by_key(|req| req.label != "main");
        requests
    }
}

pub(crate) struct Delivery {
    pub label: String,
    pub notice: String,
    pub claimed: oneshot::Receiver<()>,
    pub response: oneshot::Receiver<bool>,
}

pub(crate) struct Reservation {
    pub operation_id: String,
    pub retired: Option<(String, Vec<String>)>,
}

pub(crate) struct RoundPlan {
    pub operation_id: String,
    pub requests: Vec<Delivery>,
}

fn changed() -> crate::viewer::local_html::PreviewAccessError {
    stale("preview-exit-stale")
}

impl Owner {
    fn roster(&self, state: &Lifecycle) -> Result<Roster> {
        if state.locked && !state.vault.documents.is_empty() {
            return Err(stale("preview-locked"));
        }
        let profile = self.scope.active()?;
        let mut roster = Roster::new();
        let live = profile
            .sessions
            .values()
            .map(|doc| (&doc.owner_window, &doc.document_id, doc.document_generation));
        let waiting = state
            .vault
            .documents
            .values()
            .map(|item| (&item.owner, &item.document.id, item.document.generation));
        for (label, id, generation) in live.chain(waiting) {
            let instance = state.windows.get(label).ok_or_else(changed)?;
            roster
                .entry(label.clone())
                .or_insert_with(|| Participant {
                    lease: Lease {
                        label: label.clone(),
                        instance: instance.clone(),
                    },
                    documents: Vec::new(),
                })
                .documents
                .push(Version {
                    id: id.clone(),
                    generation,
                });
        }
        for participant in roster.values_mut() {
            participant.documents.sort_by(|a, b| a.id.cmp(&b.id));
        }
        Ok(roster)
    }

    pub(crate) fn ensure_unguarded_safe(&self) -> std::result::Result<(), String> {
        let state = self.lifecycle();
        if state.exit.is_some() || !self.roster(&state).is_ok_and(|roster| roster.is_empty()) {
            return Err("browser-exit-approval-required".into());
        }
        Ok(())
    }

    /// The trusted main command obtains a fresh operation before the first
    /// review. A reload may supersede an abandoned receipt, never a live
    /// challenge or a worker's frozen roster.
    pub(crate) fn begin_exit(&self) -> Result<Reservation> {
        let mut state = self.lifecycle();
        if state
            .exit
            .as_ref()
            .is_some_and(|batch| batch.frozen() || (!batch.invalid && !batch.pending.is_empty()))
        {
            return Err(changed());
        }
        let roster = self.roster(&state)?;
        let operation_id = new_token();
        let retired = state
            .exit
            .replace(Batch {
                operation_id: operation_id.clone(),
                roster,
                awaiting_review: true,
                round: Round::Review,
                pending: BTreeMap::new(),
                accepted: 0,
                invalid: false,
            })
            .filter(|batch| !batch.awaiting_review)
            .map(|batch| (batch.operation_id, batch.roster.into_keys().collect()));
        Ok(Reservation {
            operation_id,
            retired,
        })
    }

    /// Issuance alone cannot approve an exit, even for an empty roster.
    pub(crate) fn review_exit(&self, operation: &str) -> Result<RoundPlan> {
        let mut state = self.lifecycle();
        let current = self.roster(&state)?;
        let batch = state.exit.as_mut().ok_or_else(changed)?;
        if batch.operation_id != operation
            || !batch.awaiting_review
            || batch.invalid
            || batch.roster != current
        {
            return Err(changed());
        }
        batch.awaiting_review = false;
        Ok(RoundPlan {
            operation_id: operation.to_owned(),
            requests: batch.ask(Round::Review),
        })
    }

    /// Freeze before checking renderers. This also reserves the empty profile
    /// on an unguarded restart, closing the race with a first concurrent open.
    pub(crate) fn check_exit(&self, approval: Option<&str>) -> Result<RoundPlan> {
        let mut state = self.lifecycle();
        let current = self.roster(&state)?;
        if let Some(batch) = state.exit.as_mut() {
            if approval != Some(&batch.operation_id)
                || batch.round != Round::Review
                || !batch.approved()
                || batch.roster != current
            {
                return Err(changed());
            }
        } else {
            if approval.is_some() || !current.is_empty() {
                return Err(changed());
            }
            state.exit = Some(Batch {
                operation_id: new_token(),
                awaiting_review: false,
                roster: current,
                round: Round::Review,
                pending: BTreeMap::new(),
                accepted: 0,
                invalid: false,
            });
        }
        let batch = state.exit.as_mut().expect("reserved exit");
        Ok(RoundPlan {
            operation_id: batch.operation_id.clone(),
            requests: batch.ask(Round::Check),
        })
    }

    pub(crate) fn verify_exit(&self, operation: &str, round: Round) -> Result<()> {
        let state = self.lifecycle();
        let batch = state.exit.as_ref().ok_or_else(changed)?;
        if batch.operation_id != operation
            || batch.round != round
            || !batch.approved()
            || self.roster(&state)? != batch.roster
        {
            return Err(changed());
        }
        Ok(())
    }

    /// Only the irreversible application worker can issue this round. Losing
    /// a window after teardown must not prevent other owners from finalizing.
    pub(crate) fn commit_exit(&self, operation: &str) -> Result<RoundPlan> {
        let mut state = self.lifecycle();
        let batch = state.exit.as_mut().ok_or_else(changed)?;
        if batch.operation_id != operation
            || batch.round != Round::Check
            || batch.accepted != batch.roster.len()
            || !batch.pending.is_empty()
        {
            return Err(changed());
        }
        Ok(RoundPlan {
            operation_id: operation.to_owned(),
            requests: batch.ask(Round::Commit),
        })
    }

    pub(crate) fn claim_exit(&self, lease: &Lease, notice: &str) -> Result<Claim> {
        let mut state = self.lifecycle();
        state.verify_instance(lease)?;
        let batch = state.exit.as_mut().ok_or_else(changed)?;
        let participant = batch.roster.get(&lease.label).ok_or_else(changed)?;
        let question = batch.pending.get_mut(&lease.label).ok_or_else(changed)?;
        if participant.lease != *lease || question.notice != notice || question.reply.is_closed() {
            return Err(changed());
        }
        question
            .ready
            .take()
            .ok_or_else(changed)?
            .send(())
            .map_err(|_| changed())?;
        question.claimed = true;
        Ok(Claim {
            operation_id: batch.operation_id.clone(),
            round: batch.round,
            documents: participant.documents.clone(),
        })
    }

    pub(crate) fn answer_exit(&self, lease: &Lease, notice: &str, accepted: bool) -> Result<()> {
        let mut state = self.lifecycle();
        state.verify_instance(lease)?;
        let batch = state.exit.as_mut().ok_or_else(changed)?;
        let participant = batch.roster.get(&lease.label).ok_or_else(changed)?;
        let question = batch.pending.get(&lease.label).ok_or_else(changed)?;
        if participant.lease != *lease || question.notice != notice || !question.claimed {
            return Err(changed());
        }
        let question = batch
            .pending
            .remove(&lease.label)
            .expect("checked challenge");
        question.reply.send(accepted).map_err(|_| changed())?;
        if accepted {
            batch.accepted += 1;
        } else {
            batch.invalid = true;
        }
        Ok(())
    }

    /// A renderer can withdraw a review, never unfreeze the native worker.
    /// Delayed cancellation of a previous operation is harmless.
    pub(crate) fn release_exit(&self, operation: &str, native: bool) -> Vec<String> {
        let mut state = self.lifecycle();
        let Some(batch) = state.exit.as_ref() else {
            return Vec::new();
        };
        if batch.operation_id != operation
            || batch.round == Round::Commit
            || (!native && batch.frozen())
        {
            return Vec::new();
        }
        state
            .exit
            .take()
            .expect("checked batch")
            .roster
            .into_keys()
            .collect()
    }
}
