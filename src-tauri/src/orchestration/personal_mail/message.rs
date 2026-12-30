//! A separate personal grant for one cached, text-only message. Keep IMAP
//! identifiers and the comparison of the reviewed page inside Core.
use super::{Access, Action, Catalog, Permission, Phase, Plan, Result, denied, unavailable};
use crate::{
    orchestration::{
        executor::EphemeralSecretFilter, search_projection::restricted, store::now_ms,
    },
    plugin::agent_mail::Read,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Instant};
use taomni_mail_api::message::{MailFolder, MailMessageBody, MailMessageHeader};
use uuid::Uuid;
use zeroize::Zeroizing;

#[path = "attachment_review.rs"]
pub(in crate::orchestration::personal_mail) mod attachments;
#[path = "text_search.rs"]
pub(in crate::orchestration::personal_mail) mod text;

const MAX_TEXT: usize = 16 * 1024;

pub(super) struct Protected<'view, 'owner> {
    access: &'view Access<'owner>,
    catalog: &'view Catalog,
    plan: &'view Arc<Plan>,
    permission: &'view Permission,
    account: &'view str,
}

impl<'owner> Access<'owner> {
    pub(super) fn protect<'view>(
        &'view self,
        catalog: &'view Catalog,
        plan: &'view Arc<Plan>,
        permission: &'view Permission,
    ) -> Result<Protected<'view, 'owner>> {
        let account = catalog.get(&plan.account_ref)?.id.as_str();
        let op = Protected {
            access: self,
            catalog,
            plan,
            account,
            permission,
        };
        op.authorized()?;
        plan.reader.verify(&self.registry).map_err(|_| denied())?;
        permission.audit(self.owner, self.session.epoch)?;
        Ok(op)
    }

    pub(super) fn open_message(
        &self,
        source_review: String,
        message_ref: String,
        confirmed: bool,
    ) -> Result<Value> {
        let (catalog, choices) = self.session.access(|phase| {
            let Phase::Shown(catalog, _, Some(choices)) = phase else {
                return Err(denied());
            };
            if !confirmed || choices.plan.review != source_review || !choices.contains(&message_ref)
            {
                return Err(denied());
            }
            choices.plan.check_time()?;
            let result = (catalog.clone(), choices.clone());
            *phase = Phase::Running;
            Ok(result)
        })?;
        let plan = &choices.plan;
        let expires = plan.permission.grant.expires_at_ms;
        let grant = Permission::new(Action::Message, self.session.epoch, expires);
        let op = self.protect(&catalog, plan, &grant)?;
        let message = choices
            .messages
            .iter()
            .find(|v| v.key == message_ref)
            .ok_or_else(denied)?;
        let text = op.fetch(choices.stamp, message)?;
        op.authorized()?;
        let result = json!({"messageRef":message_ref,"sourceReview":source_review,
            "subject":message.subject.as_str(),"text":text.as_str(),"expiresAtMs":expires});
        self.release(&catalog, Some(&plan.reader), |phase| {
            plan.check_time()?;
            if !matches!(phase, Phase::Running) {
                return Err(denied());
            }
            *phase = Phase::Shown(catalog.clone(), plan.reader.clone(), None);
            Ok(result)
        })
    }
}

impl Protected<'_, '_> {
    pub(super) fn authorized(&self) -> Result<()> {
        self.access.current()?;
        self.plan.check_time()?;
        self.catalog.verify()?;
        let grant = self.permission;
        super::authority::installed(&self.access.registry, grant.action)?;
        grant.authorize(
            &*self.access.owner.try_store_guard()?,
            self.access.session.epoch,
            now_ms(),
        )
    }
    fn rpc(&self, read: Read<'_>) -> Result<Value> {
        let a = self.access;
        if !attachments::permitted(&self.plan.intent, self.permission.action, &read)
            || Instant::now() >= a.until
        {
            return Err(denied());
        }
        self.plan
            .reader
            .query(
                &a.registry,
                self.account,
                read,
                &a.permit,
                a.until.min(self.plan.deadline),
                &a.session.request_id,
                &a.session.stop,
                || self.authorized().is_ok(),
            )
            .map_err(|_| unavailable())
    }
    fn folder_stamp(&self, folder: &str) -> Result<[u8; 32]> {
        stamp(self.account, folder, self.rpc(Read::Folders)?)
    }
    pub(super) fn search(&self) -> Result<(Value, Option<Arc<Choices>>)> {
        let epoch = self.access.session.epoch;
        if let super::Intent::Calendar(range) = &self.plan.intent {
            let account = self.catalog.get(&self.plan.account_ref)?;
            let base = self.catalog.calendar_base(account)?;
            let page = range.execute(&base, epoch, |request| self.rpc(Read::Agenda(request)))?;
            return Ok((page, None));
        }
        let search = self.plan.search()?;
        if search.action != Action::Candidates {
            let page = search.project(self.account, self.rpc(search.read())?, epoch)?;
            return Ok((page, None));
        }
        let folder = search.folder().ok_or_else(denied)?;
        let initial = self.folder_stamp(folder)?;
        let headers = self.rpc(search.read())?;
        if self.folder_stamp(folder)? != initial {
            return Err(denied());
        }
        let mut page = search.project(self.account, headers.clone(), epoch)?;
        let messages = offer(&mut page, headers)?;
        let choices = (!messages.is_empty()).then(|| {
            Arc::new(Choices {
                stamp: initial,
                plan: self.plan.clone(),
                messages,
            })
        });
        Ok((page, choices))
    }
    fn fetch(&self, stamp: [u8; 32], message: &Message) -> Result<Zeroizing<String>> {
        if self.permission.action != Action::Message
            || self.plan.search()?.action != Action::Candidates
        {
            return Err(denied());
        }
        let folder = self.plan.search()?.folder().ok_or_else(denied)?;
        let check = || {
            if self.folder_stamp(folder)? != stamp {
                return Err(denied());
            }
            let headers = self.rpc(Read::Subjects(folder))?;
            // Exact account, folder, descending order, no duplicate UID or
            // hidden sentinel row can become authorized between actions.
            self.plan.search()?.project(
                self.account,
                headers.clone(),
                self.access.session.epoch,
            )?;
            message.current(headers)?;
            if self.folder_stamp(folder)? != stamp {
                return Err(denied());
            }
            Ok(())
        };
        check()?;
        let body = self.rpc(Read::Body {
            folder,
            uid: message.uid,
        })?;
        check()?;
        message.text(self.account, folder, body, self.access.session.epoch)
    }
}

fn digest<T: serde::Serialize>(value: &T) -> Result<[u8; 32]> {
    let bytes = Zeroizing::new(serde_json::to_vec(value).map_err(|_| denied())?);
    Ok(Sha256::digest(bytes.as_slice()).into())
}

fn stamp(account: &str, folder: &str, reply: Value) -> Result<[u8; 32]> {
    if !reply.as_array().is_some_and(|items| items.len() <= 256) {
        return Err(denied());
    }
    let folders: Vec<MailFolder> = serde_json::from_value(reply).map_err(|_| denied())?;
    if folders.iter().any(|row| row.account_id != account) {
        return Err(denied());
    }
    let mut matching = folders.iter().filter(|row| row.name == folder);
    let selected = matching.next().ok_or_else(denied)?;
    if matching.next().is_some()
        || selected.uid_validity.unwrap_or_default() == 0
        || selected.last_error.is_some()
        || selected
            .flags
            .iter()
            .any(|f| f.eq_ignore_ascii_case("\\Noselect"))
    {
        return Err(denied());
    }
    digest(selected)
}

pub(super) struct Choices {
    pub plan: Arc<Plan>,
    stamp: [u8; 32],
    messages: Vec<Message>,
}
impl Choices {
    fn contains(&self, key: &str) -> bool {
        self.messages.iter().any(|item| item.key == key)
    }
}

struct Message {
    key: String,
    uid: u32,
    message_id: Zeroizing<String>,
    subject: Zeroizing<String>,
    identity: [u8; 32],
}

fn matching<'a>(headers: &'a [MailMessageHeader], subject: &str) -> Option<&'a MailMessageHeader> {
    let mut found = headers
        .iter()
        .enumerate()
        .filter(|(_, h)| h.subject == subject);
    let (index, row) = found.next()?;
    let id = row.message_id.as_deref()?;
    if index >= 32
        || found.next().is_some()
        || !row.body_cached
        || row.has_attachments
        || row.attachment_count != 0
        || !row.attachments.is_empty()
        || id.is_empty()
        || id.len() > 512
        || !id.contains('@')
        || !id.bytes().all(|b| b.is_ascii_graphic())
        || headers
            .iter()
            .filter(|h| h.message_id == row.message_id)
            .count()
            != 1
        || row
            .flags
            .iter()
            .any(|f| f.eq_ignore_ascii_case("\\Deleted") || f.eq_ignore_ascii_case("\\Draft"))
    {
        return None;
    }
    Some(row)
}

fn offer(page: &mut Value, reply: Value) -> Result<Vec<Message>> {
    let headers: Vec<MailMessageHeader> = serde_json::from_value(reply).map_err(|_| denied())?;
    let mut messages = Vec::new();
    for item in page["items"].as_array_mut().ok_or_else(denied)? {
        let subject = item["subject"].as_str().ok_or_else(denied)?;
        let Some(header) = matching(&headers, subject) else {
            continue;
        };
        let message = Message {
            key: Uuid::new_v4().to_string(),
            uid: header.uid,
            message_id: Zeroizing::new(header.message_id.clone().ok_or_else(denied)?),
            subject: Zeroizing::new(subject.into()),
            identity: digest(header)?,
        };
        item["messageRef"] = json!(message.key);
        messages.push(message);
    }
    Ok(messages)
}

impl Message {
    fn current(&self, reply: Value) -> Result<()> {
        let headers: Vec<MailMessageHeader> =
            serde_json::from_value(reply).map_err(|_| denied())?;
        let header = matching(&headers, &self.subject).ok_or_else(denied)?;
        if header.uid != self.uid || digest(header)? != self.identity {
            return Err(denied());
        }
        Ok(())
    }
    fn text(
        &self,
        account: &str,
        folder: &str,
        reply: Value,
        epoch: u64,
    ) -> Result<Zeroizing<String>> {
        let body: MailMessageBody = serde_json::from_value(reply).map_err(|_| denied())?;
        if body.account_id != account
            || body.folder != folder
            || body.uid != self.uid
            || body.message_id.as_deref() != Some(self.message_id.as_str())
            || body.subject != *self.subject
            || !matches!(body.source.as_str(), "cache" | "archive")
            || body.cached_at.is_none_or(|t| t <= 0)
            || !body.attachments.is_empty()
        {
            return Err(denied());
        }
        let text = Zeroizing::new(body.text.ok_or_else(denied)?);
        if text.trim().is_empty() || text.len() > MAX_TEXT || !safe_text(&text, epoch) {
            return Err(denied());
        }
        Ok(text)
    }
}

pub(super) fn safe_text(text: &str, epoch: u64) -> bool {
    let filter = EphemeralSecretFilter::new(epoch, vec![]);
    !restricted(text, &filter)
        && !text.contains(['<', '>', '\u{061c}', '\u{feff}', '\u{2028}', '\u{2029}'])
        && !text.contains("://")
        && !text
            .chars()
            .any(|c| matches!(c,'\u{200b}'..='\u{200f}'|'\u{2060}'..='\u{206f}'))
}

#[cfg(test)]
#[path = "message_tests.rs"]
mod tests;
