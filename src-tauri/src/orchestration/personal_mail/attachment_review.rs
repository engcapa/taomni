//! Two independent owner decisions, both restricted to cached headers on
//! the original signed host. Never request body or part bytes.
use super::super::{
    Intent, authority,
    projection::{Search, single_line},
};
use super::*;
use projection::{Choice, Page, fingerprint};
use serde::Deserialize;

#[path = "attachment_projection.rs"]
mod projection;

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
    Inspect { decision: Decision },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::personal_mail) struct Decision {
    account_ref: String,
    source_review: String,
    request_id: String,
    folder: String,
    choices: Vec<Choice>,
    confirmed: bool,
}

pub(in crate::orchestration::personal_mail) fn label(value: &str, epoch: u64) -> bool {
    single_line(value, 192, &EphemeralSecretFilter::new(epoch, vec![]))
        && value.chars().any(char::is_alphanumeric)
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
}

fn search(folder: String, epoch: u64) -> Result<Search> {
    if !folder.split('/').all(|part| label(part, epoch)) {
        return Err(denied());
    }
    Search::recent(folder, epoch)
}

// The narrower grant cannot accidentally use the ordinary message reader.
// The original body and calendar flows retain their own checks.
pub(super) fn permitted(intent: &Intent, action: Action, read: &Read<'_>) -> bool {
    let special = matches!(
        action,
        Action::AttachmentHeaders | Action::AttachmentMetadata
    );
    match intent {
        Intent::Attachments(selection) => {
            special
                && selection.action == Action::Candidates
                && selection.query.is_empty()
                && match read {
                    Read::Folders => true,
                    Read::Subjects(folder) => selection.folder() == Some(*folder),
                    _ => false,
                }
        }
        _ => !special,
    }
}

fn folder_stamp(account: &str, folder: &str, reply: Value) -> Result<[u8; 32]> {
    fingerprint(&reply)?;
    stamp(account, folder, reply)
}

fn read_page(
    account: &str,
    folder: &str,
    expected: Option<&[u8; 32]>,
    read: &mut impl FnMut(Read<'_>) -> Result<Value>,
) -> Result<([u8; 32], Value)> {
    let before = folder_stamp(account, folder, read(Read::Folders)?)?;
    if expected.is_some_and(|old| old != &before) {
        return Err(denied());
    }
    let page = read(Read::Subjects(folder))?;
    if before != folder_stamp(account, folder, read(Read::Folders)?)? {
        return Err(denied());
    }
    Ok((before, page))
}

pub(in crate::orchestration::personal_mail) struct List {
    pub(in crate::orchestration::personal_mail) plan: Arc<Plan>,
    source: Source,
}

struct Source {
    folder: [u8; 32],
    page: [u8; 32],
    choices: Vec<Choice>,
}

impl Source {
    fn prepare(
        account: &str,
        folder: &str,
        epoch: u64,
        mut read: impl FnMut(Read<'_>) -> Result<Value>,
    ) -> Result<(Self, Value)> {
        let (stamp, reply) = read_page(account, folder, None, &mut read)?;
        let hash = fingerprint(&reply)?;
        let (choices, limited) = Page::checked(account, folder, reply)?.candidates(epoch);
        let view = json!({"items":choices,"limited":limited});
        Ok((
            Self {
                folder: stamp,
                page: hash,
                choices,
            },
            view,
        ))
    }

    fn allows(&self, choices: &[Choice]) -> bool {
        // Require a strictly ordered subsequence. The second decision
        // must reproduce every displayed attribute, including the count.
        let mut offered = self.choices.iter();
        (1..=LIMIT).contains(&choices.len())
            && choices
                .iter()
                .all(|item| offered.any(|allowed| allowed == item))
    }

    fn details(
        &self,
        account: &str,
        folder: &str,
        choices: &[Choice],
        epoch: u64,
        mut read: impl FnMut(Read<'_>) -> Result<Value>,
    ) -> Result<Vec<Value>> {
        if !self.allows(choices) {
            return Err(denied());
        }
        let (_, reply) = read_page(account, folder, Some(&self.folder), &mut read)?;
        if fingerprint(&reply)? != self.page {
            return Err(denied());
        }
        let page = Page::checked(account, folder, reply)?;
        let result = choices
            .iter()
            .map(|item| page.selected(item, epoch))
            .collect::<Result<Vec<_>>>()?;
        drop(page);
        // Recheck the entire reviewed window, including unselected rows and
        // the overflow marker. One changed message suppresses all output.
        let (_, latest) = read_page(account, folder, Some(&self.folder), &mut read)?;
        if fingerprint(&latest)? != self.page {
            return Err(denied());
        }
        Ok(result)
    }
}

impl Decision {
    fn check(
        &self,
        account: &str,
        review: &str,
        folder: &str,
        context: &str,
        source: &Source,
    ) -> Result<()> {
        let fresh = Uuid::parse_str(&self.request_id)
            .is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == self.request_id);
        if !self.confirmed
            || !fresh
            || self.source_review != review
            || self.account_ref != account
            || self.folder != folder
            || [context, review, account].contains(&self.request_id.as_str())
            || source
                .choices
                .iter()
                .any(|item| item.message_ref == self.request_id)
            || !source.allows(&self.choices)
        {
            return Err(denied());
        }
        Ok(())
    }
}

fn original(plan: &Plan) -> Result<&str> {
    let Intent::Attachments(search) = &plan.intent else {
        return Err(denied());
    };
    if plan.permission.action != Action::AttachmentHeaders
        || search.action != Action::Candidates
        || !search.query.is_empty()
    {
        return Err(denied());
    }
    search.folder().ok_or_else(denied)
}

impl Access<'_> {
    pub(in crate::orchestration::personal_mail) fn attachment_info(
        &self,
        request: Command,
    ) -> Result<Value> {
        match request {
            Command::Review {
                account_ref,
                folder,
            } => {
                authority::installed(&self.registry, Action::AttachmentMetadata)?;
                let selection = search(folder, self.session.epoch)?;
                self.review_intent(account_ref, Intent::Attachments(selection))
            }
            Command::List { review, confirmed } => self.attachment_headers(&review, confirmed),
            Command::Inspect { decision } => self.inspect_parts(&decision),
        }
    }

    fn attachment_headers(&self, review: &str, confirmed: bool) -> Result<Value> {
        let (catalog, plan) = self.session.consume(review, confirmed)?;
        let folder = original(&plan)?;
        let op = self.protect(&catalog, &plan, &plan.permission)?;
        let (source, page) =
            Source::prepare(op.account, folder, self.session.epoch, |read| op.rpc(read))?;
        op.authorized()?;
        let view = json!({"review":review,"scope":"attachmentHeaders",
            "page":page,"expiresAtMs":plan.permission.grant.expires_at_ms});
        self.release(&catalog, Some(&plan.reader), |phase| {
            plan.check_time()?;
            if !matches!(phase, Phase::Running) {
                return Err(denied());
            }
            *phase = Phase::AttachmentSelection(
                catalog.clone(),
                Arc::new(List {
                    plan: plan.clone(),
                    source,
                }),
            );
            Ok(view)
        })
    }

    fn inspect_parts(&self, decision: &Decision) -> Result<Value> {
        let (catalog, list) = self.session.access(|phase| {
            let Phase::AttachmentSelection(catalog, list) = phase else {
                return Err(denied());
            };
            let plan = &list.plan;
            plan.check_time()?;
            decision.check(
                &plan.account_ref,
                &plan.review,
                original(plan)?,
                &self.session.id,
                &list.source,
            )?;
            let selected = (catalog.clone(), list.clone());
            *phase = Phase::Running;
            Ok(selected)
        })?;
        let plan = &list.plan;
        let expires = plan.permission.grant.expires_at_ms;
        let epoch = self.session.epoch;
        let grant = Permission::new(Action::AttachmentMetadata, epoch, expires);
        let op = self.protect(&catalog, plan, &grant)?;
        let items = list.source.details(
            op.account,
            original(plan)?,
            &decision.choices,
            epoch,
            |read| op.rpc(read),
        )?;
        op.authorized()?;
        let result = json!({"scope":"attachmentMetadata","sourceReview":plan.review,
            "requestId":decision.request_id,"items":items,"expiresAtMs":expires});
        self.release(&catalog, Some(&plan.reader), |phase| {
            plan.check_time()?;
            if !matches!(phase, Phase::Running) {
                return Err(denied());
            }
            *phase = Phase::AttachmentResult(catalog.clone(), plan.clone());
            Ok(result)
        })
    }
}

#[cfg(test)]
#[path = "attachment_tests.rs"]
mod tests;
