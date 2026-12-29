//! One approved local contact or cached IMAP subject lookup for the main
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
use session::{Phase, Plan, Session};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use taomni_plugin_services::{CoreOperationPermit, OperationKind};
use uuid::Uuid;

mod account;
mod authority;
#[cfg(test)]
pub(crate) mod hosted;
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
    Review {
        account_ref: String,
        action: Action,
        query: String,
        folder: Option<String>,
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
}

impl<'a> Access<'a> {
    fn open(owner: &'a OrchestrationService, session: &'a Session) -> Result<Self> {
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
        let permit = registry
            .admit_core_operation(
                OperationKind::ReadData,
                Instant::now() + Duration::from_secs(15),
            )
            .map_err(|_| denied())?;
        let access = Self {
            owner,
            session,
            registry,
            permit,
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
    ) -> Result<Value> {
        let epoch = self.session.epoch;
        let search = Search::new(action, query, folder, epoch)?;
        let catalog = self.session.access(|phase| {
            let Phase::Accounts(catalog) = phase else {
                return Err(denied());
            };
            let catalog = catalog.clone();
            *phase = Phase::Reviewing;
            Ok(catalog)
        })?;
        catalog.verify()?;
        let account = catalog.get(&account_ref)?;
        let record = authority::installed(&self.registry, action)?;
        let reader = Arc::new(Reader::bind(&self.registry, &record).map_err(|_| unavailable())?);
        let expires = (now_ms() + 60_000).min(self.session.expires_at);
        let permission = Permission::new(action, epoch, expires);
        permission.authorize(&*self.owner.store_guard()?, epoch, now_ms())?;
        let review = Uuid::new_v4().to_string();
        let value = json!({
            "review":review,"action":action.name(),"query":search.query.as_str(),"folder":search.folder(),
            "accountRef":account_ref,"name":account.name.as_str(),"version":record.manifest.version,"expiresAtMs":expires
        });
        let plan = Arc::new(Plan {
            account_ref,
            reader: reader.clone(),
            permission,
            search,
            review,
            deadline: Instant::now() + Duration::from_secs(60),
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
        let epoch = self.session.epoch;
        let account = catalog.get(&plan.account_ref)?;
        let authorized = || {
            self.current()?;
            plan.check_time()?;
            catalog.verify()?;
            authority::installed(&self.registry, plan.search.action)?;
            plan.permission
                .authorize(&*self.owner.try_store_guard()?, epoch, now_ms())
        };
        authorized()?;
        plan.permission.audit(self.owner, epoch)?;
        let response = plan
            .reader
            .query(
                &self.registry,
                &account.id,
                plan.search.read(),
                &self.permit,
                &self.session.request_id,
                &self.session.stop,
                || authorized().is_ok(),
            )
            .map_err(|_| unavailable())?;
        let page = plan.search.project(&account.id, response, epoch)?;
        authorized()?;
        let value = json!({"review":review,"action":plan.search.action.name(),"page":page,
            "expiresAtMs":plan.permission.grant.expires_at_ms});
        self.release(&catalog, Some(&plan.reader), |phase| {
            plan.check_time()?;
            if !matches!(phase, Phase::Running) {
                return Err(denied());
            }
            *phase = Phase::Shown(catalog.clone(), plan.reader.clone());
            Ok(value)
        })
    }
    fn check(&self) -> Result<Value> {
        let (catalog, reader) = self.session.access(|phase| match phase {
            Phase::Accounts(catalog) => Ok((catalog.clone(), None)),
            Phase::Review(catalog, plan) => {
                plan.check_time()?;
                Ok((catalog.clone(), Some(plan.reader.clone())))
            }
            Phase::Shown(catalog, reader) => Ok((catalog.clone(), Some(reader.clone()))),
            _ => Err(denied()),
        })?;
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
    let access = Access::open(owner, session)?;
    let mut value = match command {
        Command::Accounts {} => access.accounts(),
        Command::Review {
            account_ref,
            action,
            query,
            folder,
        } => access.review(account_ref, action, query, folder),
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

fn retire_after(owner: &Arc<OrchestrationService>, session: &Arc<Session>, duration: Duration) {
    let weak_owner = Arc::downgrade(owner);
    let weak_session = Arc::downgrade(session);
    let stop = session.stop.clone();
    tokio::spawn(async move {
        tokio::select! {
            _=stop.cancelled()=>{},
            _=tokio::time::sleep(duration)=>{
                if let (Some(owner),Some(session))=(weak_owner.upgrade(),weak_session.upgrade()){
                    owner.personal_mail.retire(&session);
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
        retire_after(&owner, &session, Duration::from_secs(180));
        session
    } else {
        owner.personal_mail.get(&context, epoch)?
    };
    let reviewing = matches!(command, Command::Review { .. });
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
    if reviewing {
        let remaining = value["expiresAtMs"]
            .as_i64()
            .ok_or_else(denied)?
            .saturating_sub(now_ms())
            .clamp(0, 60_000);
        retire_after(&owner, &session, Duration::from_millis(remaining as u64));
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
