//! TASK-23. One versioned, reviewed binding. No renderer-specified method,
//! target data, operation, path, permission, RPC arguments or service channel.
mod audit;
#[cfg(test)]
mod tests;
mod tickets;

use super::{
    OrchestrationService as Owner,
    command_authority::verify_live_mutation,
    contract::{
        AuthenticatedPrincipal as Actor, ErrorCode, OrchestrationError as Error,
        OrchestrationRequest as Request,
    },
    plugin_bridge::authorize_installed_plugin_command,
    store::now_ms,
};
use crate::plugin::{
    PluginRecord, PluginRegistry,
    agent_rates::{
        self as rates, COMMAND, ID, OPERATION, PERMISSION, Reader, SLUG, Summary, VERSION,
    },
};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
pub(super) use tickets::Manager;
use tickets::Ticket;
use uuid::Uuid;

const WIRE: &str = "domain.execute";
const ACTION: &str = "plugin.invoke";
const PERMIT: &str = "read_data";
const CALL_WINDOW: Duration = Duration::from_secs(10);
const LIFETIME: Duration = Duration::from_secs(45);

fn unavailable() -> Error {
    Error::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.pluginRatesUnavailable",
    )
}

fn lost() -> Error {
    Error::new(
        ErrorCode::PreviewStale,
        false,
        "orch.error.pluginRatesExpired",
    )
}

fn denied() -> Error {
    Error::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.pluginRatesDenied",
    )
}

pub(super) fn matches_request(request: &Request) -> bool {
    request.command == WIRE
        && request.params["action"] == ACTION
        && request.params["pluginSlug"] == SLUG
}

#[derive(PartialEq, Eq)]
enum Phase {
    Review,
    Confirm(Uuid),
    Cancel,
}

struct Input<'a> {
    operation: Uuid,
    subscriber: &'a str,
    phase: Phase,
}

fn exact_id(value: &Value) -> Result<Uuid, Error> {
    let raw = value.as_str().ok_or_else(denied)?;
    let id = Uuid::parse_str(raw).map_err(|_| denied())?;
    if id.to_string() != raw
        || id.get_version_num() != 4
        || id.get_variant() != uuid::Variant::RFC4122
    {
        return Err(denied());
    }
    Ok(id)
}

fn parse<'a>(actor: &Actor, request: &'a Request) -> Result<Input<'a>, Error> {
    let p = &request.params;
    let size = p.as_object().ok_or_else(denied)?.len();
    if actor != &Actor::desktop_human("main", actor.authenticated_at_ms)
        || !matches_request(request)
        || p["command"] != COMMAND
        || p["moduleId"] != ID
        || p["version"] != VERSION
        || p["operationKind"] != PERMIT
    {
        return Err(denied());
    }
    let subscriber = p["subscriptionId"].as_str().ok_or_else(denied)?;
    let raw = subscriber.strip_prefix("sub-").ok_or_else(denied)?;
    if raw.len() != 32 || !raw.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f')) {
        return Err(denied());
    }
    let operation = exact_id(&p["operationId"])?;
    let phase = match p["phase"].as_str() {
        Some("review") if size == 9 => Phase::Review,
        Some("cancel") if size == 9 => Phase::Cancel,
        Some("confirm") if size == 11 && p["approved"] == true => {
            Phase::Confirm(exact_id(&p["confirmationId"])?)
        }
        _ => return Err(denied()),
    };
    Ok(Input {
        operation,
        subscriber,
        phase,
    })
}

fn approved_record(owner: &Owner, registry: &PluginRegistry) -> Result<PluginRecord, Error> {
    let record = registry.get(SLUG).ok_or_else(unavailable)?;
    if !rates::supports(&record.manifest) {
        return Err(unavailable());
    }
    // The exact main principal and reviewed action are prerequisites. This
    // permission is a floor for the one native method, never a delegated grant.
    let mut map = owner.plugin_registry.lock().map_err(|_| unavailable())?;
    let mapping = authorize_installed_plugin_command(
        &mut map,
        std::slice::from_ref(&record),
        SLUG,
        COMMAND,
        &[PERMISSION.into()].into(),
    )
    .map_err(|_| unavailable())?;
    if mapping.plugin_slug != SLUG
        || mapping.command != COMMAND
        || !mapping.requires_native_host
        || mapping.min_plugin_version != VERSION
        || mapping.required_permission != PERMISSION
    {
        return Err(unavailable());
    }
    Ok(record)
}

fn receipt(id: Uuid, phase: &str) -> Value {
    json!({
        "moduleId":ID,"pluginSlug":SLUG,"version":VERSION,"command":COMMAND,
        "operationKind":PERMIT, "operationId":id.to_string(),"phase":phase
    })
}

fn projection(id: Uuid, summary: Summary) -> Value {
    let mut result = receipt(id, "checked");
    result["snapshot"] = match summary {
        Summary::Unavailable => Value::Null,
        Summary::Stored { date, currencies } => {
            json!({"base":"EUR","date":date,"currencyCount":currencies})
        }
    };
    result
}

pub(super) fn execute(
    owner: &Owner,
    actor: &Actor,
    request: &Request,
    epoch: u64,
) -> Result<(u64, Value), Error> {
    let input = parse(actor, request)?;
    verify_live_mutation(owner, WIRE, epoch)?;
    if !owner.is_primary_writer() || owner.is_read_only() {
        return Err(denied());
    }
    owner.with_owner_subscription(input.subscriber, || Ok(()))?;
    if input.phase == Phase::Cancel {
        // Also fence an earlier review that has not registered its slot yet.
        owner.plugin_rates.cancel(&input, epoch);
        let seq = audit::admit(owner, actor, request, &input, epoch)?;
        owner.plugin_rates.cancel(&input, epoch);
        return Ok((seq, receipt(input.operation, "cancelled")));
    }
    let registry = owner.live_plugin_registry().ok_or_else(unavailable)?;
    let ticket = match input.phase {
        Phase::Review => owner.plugin_rates.reserve(&input, epoch, &registry)?,
        Phase::Confirm(id) => owner.plugin_rates.claim(&input, epoch, id, &registry)?,
        Phase::Cancel => return Err(denied()),
    };
    let result = (|| {
        let seq = audit::admit(owner, actor, request, &input, epoch)?;
        let record = approved_record(owner, &registry)?;
        run(
            owner,
            &registry,
            &record,
            &ticket,
            input.phase == Phase::Review,
            seq,
        )
    })();
    if result.is_err() || input.phase != Phase::Review {
        owner.plugin_rates.finish(&ticket);
    }
    result
}

fn run(
    owner: &Owner,
    registry: &Arc<PluginRegistry>,
    record: &PluginRecord,
    ticket: &Arc<Ticket>,
    review: bool,
    seq: u64,
) -> Result<(u64, Value), Error> {
    let live = || ticket.live(owner, registry);
    if !live() {
        return Err(lost());
    }
    let deadline = ticket.deadline.min(Instant::now() + CALL_WINDOW);
    let permit = registry
        .admit_core_operation(OPERATION, deadline)
        .map_err(|_| unavailable())?;
    let active = || live() && permit.kind() == OPERATION && permit.check_current().is_ok();
    if !active() {
        return Err(lost());
    }
    let (seq, result) = if review {
        let reader = Reader::bind(registry, record, active).map_err(|_| unavailable())?;
        ticket.reader.set(reader).map_err(|_| lost())?;
        let mut result = receipt(ticket.operation, "review");
        result["confirmationId"] = json!(ticket.confirmation.to_string());
        result["expiresAtMs"] = json!(ticket.expires);
        (seq, result)
    } else {
        let reader = ticket.reader.get().ok_or_else(lost)?;
        let summary = reader
            .read(
                registry,
                &permit,
                &ticket.wire,
                &ticket.stop,
                deadline,
                live,
            )
            .map_err(|_| unavailable())?;
        if !active() {
            return Err(lost());
        }
        // No proof of renderer delivery. Only the verified read is audited.
        let seq = audit::observed(owner, ticket)?;
        reader.reverify(registry).map_err(|_| unavailable())?;
        (seq, projection(ticket.operation, summary))
    };
    if !active() || approved_record(owner, registry)?.manifest != record.manifest {
        return Err(lost());
    }
    // No waiting for the writer or calling the host in this critical section.
    ticket
        .reader
        .get()
        .ok_or_else(lost)?
        .with_current(registry, || {
            let _guard = owner.authority_guard(WIRE, ticket.epoch)?;
            owner.with_owner_subscription(&ticket.subscriber, || {
                owner
                    .plugin_rates
                    .publish(owner, registry, ticket, review, || {
                        permit.with_current(|| (seq, result)).map_err(|_| lost())
                    })
            })
        })
        .map_err(|_| unavailable())?
}
