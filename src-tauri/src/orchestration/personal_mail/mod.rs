//! One personal lookup, local calendar decision or local draft for the main
//! window. This path never shares a worker grant, model context or history.
use super::{
    command_authority::verify_live_mutation,
    contract::{ErrorCode, OrchestrationError},
    service::OrchestrationService,
    store::now_ms,
};
use crate::plugin::{PluginRegistry, agent_mail::Reader};
use account::Catalog;
use authority::Permission;
use projection::{Action, Search};
use serde::Deserialize;
use serde_json::{Value, json};
pub(crate) use session::Manager;
use session::{Intent, Phase, Plan, Session};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use taomni_plugin_services::{CoreOperationPermit, OperationKind};
use uuid::Uuid;

mod account;
mod authority;
mod calendar;
mod device;
mod draft;
mod draft_journal;
#[cfg(test)]
pub(crate) mod hosted;
mod message;
mod projection;
mod session;
#[cfg(test)]
mod tests;

const COMMAND: &str = "orchestration_personal_mail";
type Result<T> = std::result::Result<T, OrchestrationError>;
fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.personalMailUnavailable",
    )
}
fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.personalMailUnavailable",
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    context: String,
    command: Command,
}
#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Command {
    Accounts {},
    AttachmentInfo {
        request: message::attachments::Command,
    },
    TextSearch {
        request: message::text::Command,
    },
    DeviceCalendar {
        request: device::Command,
    },
    DraftStatus {
        account_ref: String,
    },
    ReviewDraft {
        account_ref: String,
        draft: draft::Input,
    },
    DismissDraft {
        review: String,
    },
    SaveDraft {
        review: String,
        confirmed: bool,
    },
    InspectDraft {
        review: String,
        confirmed: bool,
    },
    ReviewAgenda {
        account_ref: String,
        days: u8,
    },
    Review {
        account_ref: String,
        action: Action,
        query: String,
        folder: Option<String>,
        #[serde(default)]
        prepare_body: bool,
    },
    Read {
        source_review: String,
        message_ref: String,
        confirmed: bool,
    },
    Run {
        review: String,
        confirmed: bool,
    },
    Check {},
    Clear {},
}

struct Access<'a> {
    owner: &'a OrchestrationService,
    session: &'a Session,
    registry: Arc<PluginRegistry>,
    permit: CoreOperationPermit,
    until: Instant,
}

impl<'a> Access<'a> {
    fn open(
        owner: &'a OrchestrationService,
        session: &'a Session,
        kind: OperationKind,
    ) -> Result<Self> {
        let registry = session.registry()?;
        if owner
            .data_dir()
            .ok_or_else(denied)?
            .canonicalize()
            .map_err(|_| denied())?
            != registry.data_profile().map_err(|_| denied())?.path()
        {
            return Err(denied());
        }
        let until = Instant::now() + Duration::from_secs(12);
        let permit = registry
            .admit_core_operation(kind, Instant::now() + Duration::from_secs(15))
            .map_err(|_| denied())?;
        let access = Self {
            owner,
            session,
            registry,
            permit,
            until,
        };
        access.current()?;
        Ok(access)
    }
    fn current(&self) -> Result<()> {
        verify_live_mutation(self.owner, COMMAND, self.session.epoch)?;
        if !self.session.live()
            || !self.owner.is_primary_writer()
            || !self
                .owner
                .live_plugin_registry()
                .is_some_and(|r| Arc::ptr_eq(&r, &self.registry))
        {
            return Err(denied());
        }
        self.permit.check_current().map_err(|_| denied())
    }
    fn release(
        &self,
        catalog: &Catalog,
        reader: Option<&Reader>,
        publish: impl FnOnce(&mut Phase) -> Result<Value>,
    ) -> Result<Value> {
        self.current()?;
        if let Some(reader) = reader {
            reader.verify(&self.registry).map_err(|_| denied())?;
        }
        // The short publication lock sees committed changes including ABA.
        // No SQLite lock or writer is held across a plugin call.
        let _publication = catalog.publish()?;
        let _gate = self.owner.authority_guard(COMMAND, self.session.epoch)?;
        self.permit
            .with_current(|| self.session.access(publish))
            .map_err(|_| denied())?
    }
    fn accounts(&self) -> Result<Value> {
        let record = authority::installed(&self.registry, Action::Contacts)?;
        let catalog = Arc::new(Catalog::open(
            self.owner.data_dir().ok_or_else(denied)?,
            self.session.epoch,
        )?);
        let value = json!({"accounts":catalog.view(),"version":record.manifest.version,"expiresAtMs":self.session.expires_at});
        self.release(&catalog, None, |phase| {
            if !matches!(phase, Phase::Opening) {
                return Err(denied());
            }
            self.session
                .mail_version
                .set(record.manifest.version.clone())
                .map_err(|_| denied())?;
            *phase = Phase::Accounts(catalog.clone());
            Ok(value)
        })
    }
    fn review(
        &self,
        account_ref: String,
        action: Action,
        query: String,
        folder: Option<String>,
        prepare_body: bool,
    ) -> Result<Value> {
        let epoch = self.session.epoch;
        let mut search = Search::new(action, query, folder, epoch)?;
        if prepare_body {
            if action != Action::Subjects {
                return Err(denied());
            }
            search.action = Action::Candidates;
        }
        self.review_intent(account_ref, Intent::Search(search))
    }
    fn review_intent(&self, account_ref: String, intent: Intent) -> Result<Value> {
        let epoch = self.session.epoch;
        let action = intent.action();
        let origin = match &intent {
            Intent::Device(intent) => intent.source(),
            _ => None,
        };
        let catalog = self.session.access(|phase| {
            let catalog = match (&*phase, origin) {
                (Phase::Accounts(c), None) => c,
                (Phase::Device(c, book), Some(prior)) if Arc::ptr_eq(book, prior) => c,
                _ => return Err(denied()),
            };
            let catalog = catalog.clone();
            *phase = Phase::Reviewing;
            Ok(catalog)
        })?;
        catalog.verify()?;
        let account = catalog.get(&account_ref)?;
        if matches!(intent, Intent::Calendar(_)) && !account.calendar {
            return Err(denied());
        }
        let record = authority::installed(&self.registry, action)?;
        if matches!(intent, Intent::Attachments(_))
            && (self.session.mail_version.get() != Some(&record.manifest.version)
                || !message::attachments::label(&account.name, epoch))
        {
            return Err(denied());
        }
        let reader = if action.device() {
            let reader = self.session.device_host.get().ok_or_else(denied)?.clone();
            reader.verify(&self.registry).map_err(|_| denied())?;
            reader
        } else {
            Arc::new(Reader::bind(&self.registry, &record).map_err(|_| unavailable())?)
        };
        let mut expires = (now_ms() + 60_000).min(self.session.expires_at);
        let mut deadline = Instant::now() + Duration::from_secs(60);
        if let Some(book) = origin {
            book.plan.check_time()?;
            if !Arc::ptr_eq(&book.plan.reader, &reader) || book.plan.account_ref != account_ref {
                return Err(denied());
            }
            expires = expires.min(book.plan.permission.grant.expires_at_ms);
            deadline = deadline.min(book.plan.deadline);
        }
        let permission = Permission::new(action, epoch, expires);
        permission.authorize(&*self.owner.store_guard()?, epoch, now_ms())?;
        let review = Uuid::new_v4().to_string();
        let mut value = json!({
            "review":review,"action":action.name(),"accountRef":account_ref,
            "name":account.name.as_str(),"version":record.manifest.version,"expiresAtMs":expires
        });
        match &intent {
            Intent::Search(search) => {
                value["query"] = json!(search.query.as_str());
                value["folder"] = json!(search.folder());
                value["prepareBody"] = json!(search.action == Action::Candidates);
            }
            Intent::Attachments(search) => {
                value["folder"] = json!(search.folder());
                value["scope"] = json!("attachmentHeaders");
                value["maxCandidates"] = json!(message::attachments::LIMIT);
            }
            Intent::Text(search) => {
                value["folder"] = json!(search.folder());
                value["scope"] = json!("recentText");
                value["maxCandidates"] = json!(message::text::LIMIT);
            }
            Intent::Calendar(range) => value["range"] = range.view(),
            Intent::Draft(draft) => value["draft"] = draft.preview(),
            Intent::Device(decision) => value["calendar"] = decision.preview(),
        }
        let plan = Arc::new(Plan {
            account_ref,
            reader: reader.clone(),
            permission,
            intent,
            review,
            deadline,
        });
        self.release(&catalog, Some(&reader), |phase| {
            if !matches!(phase, Phase::Reviewing) {
                return Err(denied());
            }
            *phase = Phase::Review(catalog.clone(), plan);
            Ok(value)
        })
    }
    fn run(&self, review: String, confirmed: bool) -> Result<Value> {
        let (catalog, plan) = self.session.consume(&review, confirmed)?;
        if !matches!(plan.intent, Intent::Search(_) | Intent::Calendar(_)) {
            return Err(denied());
        }
        let admitted = self.protect(&catalog, &plan, &plan.permission)?;
        let (page, choices) = admitted.search()?;
        admitted.authorized()?;
        let value = json!({"review":review,"action":plan.intent.action().name(),"page":page,
            "expiresAtMs":plan.permission.grant.expires_at_ms});
        self.release(&catalog, Some(&plan.reader), |phase| {
            plan.check_time()?;
            if !matches!(phase, Phase::Running) {
                return Err(denied());
            }
            *phase = Phase::Shown(catalog.clone(), plan.reader.clone(), choices);
            Ok(value)
        })
    }
    fn check(&self) -> Result<Value> {
        let mut restricted_scope = None;
        let (catalog, reader) = self.session.access(|phase| match phase {
            Phase::Accounts(catalog) => {
                Ok((catalog.clone(), self.session.device_host.get().cloned()))
            }
            Phase::Device(catalog, book) => {
                book.plan.check_time()?;
                Ok((catalog.clone(), Some(book.plan.reader.clone())))
            }
            Phase::Review(catalog, plan) | Phase::AvailabilityResult(catalog, plan) => {
                plan.check_time()?;
                if let Intent::Device(device::Decision::Availability(window)) = &plan.intent {
                    if plan.permission.action != Action::DeviceAvailability
                        || !window.current(now_ms())
                    {
                        return Err(denied());
                    }
                    restricted_scope = Some((
                        Action::DeviceAvailability,
                        plan.permission.grant.expires_at_ms,
                    ));
                }
                Ok((catalog.clone(), Some(plan.reader.clone())))
            }
            Phase::AttachmentSelection(catalog, list) => {
                list.plan.check_time()?;
                restricted_scope = Some((
                    Action::AttachmentHeaders,
                    list.plan.permission.grant.expires_at_ms,
                ));
                Ok((catalog.clone(), Some(list.plan.reader.clone())))
            }
            Phase::AttachmentResult(catalog, plan) => {
                plan.check_time()?;
                restricted_scope = Some((
                    Action::AttachmentMetadata,
                    plan.permission.grant.expires_at_ms,
                ));
                Ok((catalog.clone(), Some(plan.reader.clone())))
            }
            Phase::TextSelection(catalog, list) => {
                list.plan.check_time()?;
                Ok((catalog.clone(), Some(list.plan.reader.clone())))
            }
            Phase::Shown(catalog, reader, _) => Ok((catalog.clone(), Some(reader.clone()))),
            _ => Err(denied()),
        })?;
        if let Some((action, expires)) = restricted_scope {
            authority::installed(&self.registry, action)?;
            let epoch = self.session.epoch;
            Permission::new(action, epoch, expires).authorize(
                &*self.owner.store_guard()?,
                epoch,
                now_ms(),
            )?;
        }
        authority::installed(&self.registry, Action::Contacts)?;
        catalog.verify()?;
        if let Some(reader) = reader {
            reader.verify(&self.registry).map_err(|_| denied())?;
        }
        self.current()?;
        Ok(json!({"current":true}))
    }
}

fn apply(
    owner: &OrchestrationService,
    session: &Session,
    command: Command,
) -> Result<(Value, CoreOperationPermit)> {
    let kind = if matches!(command, Command::SaveDraft { .. })
        || matches!(&command,Command::DeviceCalendar{request} if request.writes())
    {
        OperationKind::WriteData
    } else {
        OperationKind::ReadData
    };
    let access = Access::open(owner, session, kind)?;
    let mut value = match command {
        Command::Accounts {} => access.accounts(),
        Command::AttachmentInfo { request } => access.attachment_info(request),
        Command::TextSearch { request } => access.text_search(request),
        Command::DeviceCalendar { request } => access.device_calendar(request),
        Command::DraftStatus { account_ref } => access.draft_status(&account_ref),
        Command::ReviewDraft { account_ref, draft } => access.review_draft(account_ref, draft),
        Command::DismissDraft { review } => access.dismiss_draft(&review),
        Command::SaveDraft { review, confirmed } => access.execute_draft(&review, confirmed, true),
        Command::InspectDraft { review, confirmed } => {
            access.execute_draft(&review, confirmed, false)
        }
        Command::ReviewAgenda { account_ref, days } => access.review_intent(
            account_ref,
            Intent::Calendar(calendar::Window::new(days, now_ms())?),
        ),
        Command::Review {
            account_ref,
            action,
            query,
            folder,
            prepare_body,
        } => access.review(account_ref, action, query, folder, prepare_body),
        Command::Read {
            source_review,
            message_ref,
            confirmed,
        } => access.open_message(source_review, message_ref, confirmed),
        Command::Run { review, confirmed } => access.run(review, confirmed),
        Command::Check {} => access.check(),
        Command::Clear {} => Err(denied()),
    }?;
    value["context"] = json!(session.id);
    Ok((value, access.permit))
}

pub(super) fn advertised(owner: &OrchestrationService) -> bool {
    owner.is_primary_writer()
        && !owner.is_vault_locked()
        && owner
            .live_plugin_registry()
            .is_some_and(|registry| authority::installed(&registry, Action::Contacts).is_ok())
}

pub(super) fn device_available(owner: &OrchestrationService) -> bool {
    owner
        .live_plugin_registry()
        .is_some_and(|registry| authority::installed(&registry, Action::DeviceList).is_ok())
}

pub(super) fn draft_available(owner: &OrchestrationService) -> bool {
    owner
        .live_plugin_registry()
        .is_some_and(|registry| authority::installed(&registry, Action::Draft).is_ok())
}

fn retire_after(
    owner: &Arc<OrchestrationService>,
    session: &Arc<Session>,
    duration: Duration,
    review: Option<String>,
) {
    let weak_owner = Arc::downgrade(owner);
    let weak_session = Arc::downgrade(session);
    let stop = session.stop.clone();
    tokio::spawn(async move {
        tokio::select! {
            _=stop.cancelled()=>{},
            _=tokio::time::sleep(duration)=>{
                if let (Some(owner),Some(session))=(weak_owner.upgrade(),weak_session.upgrade()){
                    if let Some(id) = review {
                        session.expire_review(&id);
                    } else {
                        owner.personal_mail.retire(&session);
                    }
                }
            }
        }
    });
}

pub(crate) async fn execute(
    owner: Arc<OrchestrationService>,
    window: &str,
    request: Request,
) -> Result<Value> {
    let Request {
        generation,
        context,
        command,
    } = request;
    if window != "main" || generation != owner.generation() || !owner.is_primary_writer() {
        return Err(denied());
    }
    if matches!(command, Command::Clear {}) {
        owner.personal_mail.clear(&context);
        return Ok(json!({"context":context,"cleared":true}));
    }
    let epoch = owner.capture_request_epoch(COMMAND)?;
    let session = if matches!(command, Command::Accounts {}) {
        let registry = owner.live_plugin_registry().ok_or_else(unavailable)?;
        let session = owner
            .personal_mail
            .open(context, epoch, Arc::downgrade(&registry))?;
        retire_after(&owner, &session, Duration::from_secs(180), None);
        session
    } else {
        owner.personal_mail.get(&context, epoch)?
    };
    let scoped_review = matches!(command, Command::ReviewDraft { .. })
        || matches!(&command,Command::DeviceCalendar{request} if request.reviewing());
    let reviewing = matches!(
        command,
        Command::Review { .. }
            | Command::ReviewAgenda { .. }
            | Command::AttachmentInfo {
                request: message::attachments::Command::Review { .. }
            }
            | Command::TextSearch {
                request: message::text::Command::Review { .. }
            }
    );
    let host = owner.clone();
    let current = session.clone();
    let result = tokio::task::spawn_blocking(move || apply(&host, &current, command))
        .await
        .map_err(|_| unavailable())
        .and_then(|result| result);
    let (value, permit) = match result {
        Ok(output) => output,
        Err(error) => {
            owner.personal_mail.retire(&session);
            return Err(error);
        }
    };
    if reviewing || scoped_review {
        let remaining = value["expiresAtMs"]
            .as_i64()
            .ok_or_else(denied)?
            .saturating_sub(now_ms())
            .clamp(0, 60_000);
        let id = scoped_review.then(|| value["review"].as_str().unwrap_or_default().to_owned());
        retire_after(
            &owner,
            &session,
            Duration::from_millis(remaining as u64),
            id,
        );
    }
    let _gate = owner.authority_guard(COMMAND, epoch)?;
    permit
        .with_current(|| {
            if session.live() {
                Ok(value)
            } else {
                Err(denied())
            }
        })
        .map_err(|_| denied())?
}
