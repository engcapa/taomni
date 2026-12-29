//! Personal, local-only creation. A cancellation after host admission is
//! uncertain. The next approved check observes that ID, never resends it.
use super::{
    Access, Action, COMMAND, Catalog, Intent, Phase, Result, denied,
    draft_journal::{self as journal, Outcome, Pending},
    message::safe_text,
    projection::{address, single_line},
    unavailable,
};
use crate::{
    orchestration::{executor::EphemeralSecretFilter, store::now_ms},
    plugin::agent_mail::Draft,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use taomni_mail_storage::drafts::MailDraft;
use taomni_plugin_services::OperationKind;
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Input {
    Save {
        to: String,
        subject: String,
        text: String,
    },
    Inspect {},
}

pub(super) struct Content {
    to: Zeroizing<String>,
    subject: Zeroizing<String>,
    text: Zeroizing<String>,
}
impl Content {
    fn new(to: String, subject: String, text: String, epoch: u64) -> Result<Self> {
        let v = Self {
            to: Zeroizing::new(to),
            subject: Zeroizing::new(subject),
            text: Zeroizing::new(text),
        };
        let filter = EphemeralSecretFilter::new(epoch, vec![]);
        if !address(&v.to, &filter)
            || v.to.split_once('@').is_none_or(|(user, _)| {
                user.starts_with('.') || user.ends_with('.') || user.contains("..")
            })
            || !single_line(&v.subject, 256, &filter)
            || v.text.trim().is_empty()
            || v.text.len() > 8192
            || v.text.contains('\r')
            || !safe_text(&v.text, epoch)
        {
            return Err(denied());
        }
        Ok(v)
    }
    fn pending(&self, account: &str) -> Pending {
        let id = Uuid::new_v4();
        Pending {
            id,
            started: now_ms(),
            digest: journal::digest(id, account, &self.to, &self.subject, &self.text),
        }
    }
}
pub(super) enum Plan {
    Save(Content),
    Inspect(Pending),
}
impl Plan {
    pub(super) fn preview(&self) -> Value {
        match self {
            Self::Save(data) => {
                json!({"mode":"save","to":data.to.as_str(),"subject":data.subject.as_str(),"text":data.text.as_str()})
            }
            Self::Inspect(p) => json!({"mode":"inspect","startedAtMs":p.started}),
        }
    }
}

fn compare(account: &str, item: &Pending, row: &Value) -> Result<Outcome> {
    if row.is_null() {
        return Ok(Outcome::Missing);
    }
    let saved: MailDraft = serde_json::from_value(row.clone()).map_err(|_| unavailable())?;
    if saved.id != item.id.to_string()
        || saved.account_id != account
        || saved.created_at <= 0
        || saved.updated_at < saved.created_at
        || serde_json::to_value(&saved).map_err(|_| unavailable())? != *row
    {
        return Err(denied());
    }
    let same = saved.to.len() == 1
        && saved.cc.is_empty()
        && saved.bcc.is_empty()
        && saved.created_at == saved.updated_at
        && saved.html_body.is_empty()
        && saved.attachments.is_empty()
        && saved.reply_context.is_none()
        && saved.remote_draft_folder.is_none()
        && saved.remote_draft_uid.is_none()
        && journal::digest(
            item.id,
            account,
            &saved.to[0],
            &saved.subject,
            &saved.text_body,
        ) == item.digest;
    Ok(if same {
        Outcome::Matched
    } else {
        Outcome::Changed
    })
}

fn create(
    account: &str,
    data: &Content,
    item: &Pending,
    prepare: impl FnOnce() -> Result<()>,
    mut call: impl FnMut(Draft<'_>) -> Result<Value>,
) -> Result<Outcome> {
    // The identifier is created by Core. It is never selected by the caller
    // and does not leave Core before this isolated existence check.
    if !call(Draft::Get(item.id))?.is_null() {
        return Err(denied());
    }
    prepare()?;
    let saved = call(Draft::Save {
        id: item.id,
        to: &data.to,
        subject: &data.subject,
        text: &data.text,
    })?;
    if compare(account, item, &saved)? != Outcome::Matched || saved != call(Draft::Get(item.id))? {
        return Err(unavailable());
    }
    Ok(Outcome::Saved)
}

fn inspect(
    account: &str,
    item: &Pending,
    mut call: impl FnMut(Draft<'_>) -> Result<Value>,
) -> Result<Outcome> {
    let value = call(Draft::Get(item.id))?;
    let status = compare(account, item, &value)?;
    if value != call(Draft::Get(item.id))? {
        return Err(denied());
    }
    Ok(status)
}

impl Access<'_> {
    fn draft_account(&self, account_ref: &str) -> Result<(Arc<Catalog>, Option<Pending>)> {
        let catalog = self.session.access(|phase| {
            let Phase::Accounts(c) = phase else {
                return Err(denied());
            };
            Ok(c.clone())
        })?;
        catalog.verify()?;
        super::authority::installed(&self.registry, Action::Draft)?;
        let account = catalog.get(account_ref)?.id.as_str();
        let pending = journal::pending(&*self.owner.store_guard()?, account)?;
        Ok((catalog, pending))
    }

    pub(super) fn draft_status(&self, account_ref: &str) -> Result<Value> {
        let (catalog, pending) = self.draft_account(account_ref)?;
        self.release(&catalog, None, |phase| {
            if !matches!(phase,Phase::Accounts(c) if Arc::ptr_eq(c,&catalog)) {
                return Err(denied());
            }
            Ok(json!({"accountRef":account_ref,"pending":pending.is_some()}))
        })
    }

    pub(super) fn review_draft(&self, account_ref: String, input: Input) -> Result<Value> {
        let (_, pending) = self.draft_account(&account_ref)?;
        let plan = match (input, pending) {
            (Input::Save { to, subject, text }, None) => {
                Plan::Save(Content::new(to, subject, text, self.session.epoch)?)
            }
            (Input::Inspect {}, Some(item)) => Plan::Inspect(item),
            _ => return Err(denied()),
        };
        self.review_intent(account_ref, Intent::Draft(plan))
    }

    pub(super) fn dismiss_draft(&self, review: &str) -> Result<Value> {
        self.current()?;
        self.session.access(|phase| {
            let Phase::Review(catalog, plan) = phase else {
                return Err(denied());
            };
            if !matches!(plan.intent, Intent::Draft(_)) || review != plan.review {
                return Err(denied());
            }
            *phase = Phase::Accounts(catalog.clone());
            Ok(json!({"review":review,"dismissed":true}))
        })
    }

    pub(super) fn execute_draft(&self, review: &str, confirmed: bool, save: bool) -> Result<Value> {
        let _one = self
            .owner
            .personal_mail
            .1
            .try_lock()
            .map_err(|_| unavailable())?;
        let (catalog, plan) = self.session.consume(review, confirmed)?;
        let Intent::Draft(intent) = &plan.intent else {
            return Err(denied());
        };
        if save != matches!(intent, Plan::Save(_))
            || save != (self.permit.kind() == OperationKind::WriteData)
            || plan.permission.action != Action::Draft
        {
            return Err(denied());
        }
        let admitted = self.protect(&catalog, &plan, &plan.permission)?;
        let account = catalog.get(&plan.account_ref)?.id.as_str();
        let epoch = self.session.epoch;
        let call = |draft: Draft<'_>| {
            admitted.authorized()?;
            let value = plan
                .reader
                .local_draft(
                    &self.registry,
                    account,
                    draft,
                    &self.permit,
                    self.until.min(plan.deadline),
                    &self.session.request_id,
                    &self.session.stop,
                    || admitted.authorized().is_ok(),
                )
                .map_err(|_| unavailable())?;
            admitted.authorized()?;
            Ok(value)
        };
        let (item, status) = match intent {
            Plan::Save(data) => {
                let item = data.pending(account);
                let status = create(
                    account,
                    data,
                    &item,
                    || {
                        admitted.authorized()?;
                        self.owner.commit_admitted(COMMAND, epoch, |s| {
                            plan.permission.authorize(s, epoch, now_ms())?;
                            journal::prepare(s, account, &item)
                        })
                    },
                    call,
                )?;
                (item, status)
            }
            Plan::Inspect(item) => {
                if journal::pending(&*self.owner.store_guard()?, account)?.as_ref() != Some(item) {
                    return Err(denied());
                }
                (item.clone(), inspect(account, item, call)?)
            }
        };
        admitted.authorized()?;
        self.owner.commit_admitted(COMMAND, epoch, |s| {
            plan.permission.authorize(s, epoch, now_ms())?;
            journal::finish(s, account, &item, status)
        })?;
        self.release(&catalog, Some(&plan.reader), |phase| {
            plan.check_time()?;
            if !matches!(phase, Phase::Running) {
                return Err(denied());
            }
            *phase = Phase::Shown(catalog.clone(), plan.reader.clone(), None);
            Ok(
                json!({"action":"mail.draft","review":review,"accountRef":plan.account_ref,
                "status":status.label(),"expiresAtMs":plan.permission.grant.expires_at_ms}),
            )
        })
    }
}

#[cfg(test)]
#[path = "draft_tests.rs"]
mod tests;
