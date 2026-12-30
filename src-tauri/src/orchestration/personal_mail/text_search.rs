//! Two owner decisions. Approve the bounded header inventory first, then
//! search only explicitly selected cached plain texts. Nothing is returned
//! until both reads of every selected message agree under the original host.
use super::super::{
    Intent,
    projection::{Search, single_line},
};
use super::*;
use serde::Deserialize;
use std::collections::BTreeSet;

pub(in crate::orchestration::personal_mail) const LIMIT: usize = 8;

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(in crate::orchestration::personal_mail) enum Command {
    Review { account_ref: String, folder: String },
    List { review: String, confirmed: bool },
    Find { decision: Decision },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::personal_mail) struct Decision {
    account_ref: String,
    source_review: String,
    request_id: String,
    folder: String,
    message_refs: Vec<String>,
    query: String,
    confirmed: bool,
}

pub(in crate::orchestration::personal_mail) struct List {
    pub(in crate::orchestration::personal_mail) plan: Arc<Plan>,
    source: Source,
}

struct Source {
    folder: [u8; 32],
    page: [u8; 32],
    messages: Vec<Message>,
}

impl Source {
    fn prepare(
        search: &Search,
        account: &str,
        epoch: u64,
        folder: [u8; 32],
        headers: Value,
    ) -> Result<(Self, Value)> {
        if search.action != Action::Candidates
            || !search.query.is_empty()
            || search.folder().is_none()
        {
            return Err(denied());
        }
        let fingerprint = digest(&headers)?;
        let mut page = search.project(account, headers.clone(), epoch)?;
        let mut messages = offer(&mut page, headers)?;
        let omitted = page["limited"] == true
            || messages.len() > LIMIT
            || messages.len() != page["items"].as_array().ok_or_else(denied)?.len();
        messages.truncate(LIMIT);
        let items = messages
            .iter()
            .map(|m| json!({"subject":m.subject.as_str(),"messageRef":m.key}))
            .collect::<Vec<_>>();
        Ok((
            Self {
                folder,
                page: fingerprint,
                messages,
            },
            json!({"items":items,"limited":omitted}),
        ))
    }

    fn selected(&self, keys: &[String]) -> Result<Vec<&Message>> {
        if !(1..=LIMIT).contains(&keys.len()) {
            return Err(denied());
        }
        // A strict subsequence of the approved order prevents replacement
        // by index, sorting by the client or checking the same title twice.
        let mut remaining = self.messages.iter();
        let mut seen = BTreeSet::new();
        keys.iter()
            .map(|key| {
                if !seen.insert(key) {
                    return Err(denied());
                }
                remaining.find(|m| m.key == *key).ok_or_else(denied)
            })
            .collect()
    }

    fn verify(
        &self,
        account: &str,
        folder: &str,
        read: &mut impl FnMut(Read<'_>) -> Result<Value>,
    ) -> Result<()> {
        if stamp(account, folder, read(Read::Folders)?)? != self.folder
            || digest(&read(Read::Subjects(folder))?)? != self.page
            || stamp(account, folder, read(Read::Folders)?)? != self.folder
        {
            return Err(denied());
        }
        Ok(())
    }

    fn matches(
        &self,
        account: &str,
        folder: &str,
        epoch: u64,
        keys: &[String],
        query: &str,
        mut read: impl FnMut(Read<'_>) -> Result<Value>,
    ) -> Result<Vec<Value>> {
        let selected = self.selected(keys)?;
        let mut hashes = Vec::with_capacity(selected.len());
        let mut results = Vec::with_capacity(selected.len());
        for second in [false, true] {
            self.verify(account, folder, &mut read)?;
            for (index, item) in selected.iter().enumerate() {
                let body = read(Read::Body {
                    folder,
                    uid: item.uid,
                })?;
                let fingerprint = digest(&body)?;
                let text = item.text(account, folder, body, epoch)?;
                if second {
                    if hashes.get(index) != Some(&fingerprint) {
                        return Err(denied());
                    }
                    results.push(json!({"messageRef":item.key,"matched":text.contains(query)}));
                } else {
                    hashes.push(fingerprint);
                }
            }
        }
        self.verify(account, folder, &mut read)?;
        Ok(results)
    }
}

impl Decision {
    fn check(&self, account: &str, review: &str, folder: &str, epoch: u64) -> Result<()> {
        let valid_id = Uuid::parse_str(&self.request_id)
            .is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == self.request_id);
        if !self.confirmed
            || !valid_id
            || self.request_id == review
            || self.account_ref != account
            || self.source_review != review
            || self.folder != folder
            || !(2..=64).contains(&self.query.chars().count())
            || !single_line(&self.query, 256, &EphemeralSecretFilter::new(epoch, vec![]))
            || !safe_text(&self.query, epoch)
        {
            return Err(denied());
        }
        Ok(())
    }
}

impl Access<'_> {
    pub(in crate::orchestration::personal_mail) fn text_search(
        &self,
        request: Command,
    ) -> Result<Value> {
        match request {
            Command::Review {
                account_ref,
                folder,
            } => {
                super::super::authority::installed(&self.registry, Action::Message)?;
                self.review_intent(
                    account_ref,
                    Intent::Text(Search::recent(folder, self.session.epoch)?),
                )
            }
            Command::List { review, confirmed } => self.text_headers(&review, confirmed),
            Command::Find { mut decision } => {
                let result = self.find_selected(&decision);
                use zeroize::Zeroize;
                decision.query.zeroize();
                result
            }
        }
    }

    fn text_headers(&self, review: &str, confirmed: bool) -> Result<Value> {
        let (catalog, plan) = self.session.consume(review, confirmed)?;
        let Intent::Text(search) = &plan.intent else {
            return Err(denied());
        };
        let op = self.protect(&catalog, &plan, &plan.permission)?;
        let folder = search.folder().ok_or_else(denied)?;
        let before = op.folder_stamp(folder)?;
        let headers = op.rpc(search.read())?;
        if before != op.folder_stamp(folder)? {
            return Err(denied());
        }
        let (source, page) =
            Source::prepare(search, op.account, self.session.epoch, before, headers)?;
        op.authorized()?;
        let view = json!({"review":review,"scope":"recentText","page":page,
            "expiresAtMs":plan.permission.grant.expires_at_ms});
        self.release(&catalog, Some(&plan.reader), |phase| {
            plan.check_time()?;
            if !matches!(phase, Phase::Running) {
                return Err(denied());
            }
            *phase = Phase::TextSelection(
                catalog.clone(),
                Arc::new(List {
                    plan: plan.clone(),
                    source,
                }),
            );
            Ok(view)
        })
    }

    fn find_selected(&self, decision: &Decision) -> Result<Value> {
        let epoch = self.session.epoch;
        let (catalog, list) = self.session.access(|phase| {
            let Phase::TextSelection(catalog, list) = phase else {
                return Err(denied());
            };
            let plan = &list.plan;
            plan.check_time()?;
            let Intent::Text(search) = &plan.intent else {
                return Err(denied());
            };
            decision.check(
                &plan.account_ref,
                &plan.review,
                search.folder().ok_or_else(denied)?,
                epoch,
            )?;
            list.source.selected(&decision.message_refs)?;
            let active = (catalog.clone(), list.clone());
            *phase = Phase::Running;
            Ok(active)
        })?;
        let plan = &list.plan;
        let expires = plan.permission.grant.expires_at_ms;
        let permission = Permission::new(Action::Message, epoch, expires);
        let op = self.protect(&catalog, plan, &permission)?;
        let matches = list.source.matches(
            op.account,
            &decision.folder,
            epoch,
            &decision.message_refs,
            &decision.query,
            |read| op.rpc(read),
        )?;
        op.authorized()?;
        let result = json!({"sourceReview":plan.review,"requestId":decision.request_id,
            "matches":matches,"expiresAtMs":expires});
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

#[cfg(test)]
#[path = "text_search_tests.rs"]
mod tests;
