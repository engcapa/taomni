//! Local appointments for an existing owned IMAP account. The only stream
//! is an authenticated, one-use Core connection. No migration or import.
use super::{
    incoming::while_current,
    store::{self, Store, unavailable},
};
use rusqlite::{Connection, OpenFlags};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use taomni_mail_api::{
    imap_exchange::{read_bounded_body_frame, write_body_frame},
    local_calendar::{Action, Event, MAX_FRAME, Outcome, Reply, Request},
};
use taomni_plugin_api::RpcError;
use taomni_plugin_sdk::Operation;
use taomni_plugin_stream::routed_tcp::Endpoint;
use tokio::{io::AsyncWriteExt, runtime::Runtime};

mod availability;
mod database;
mod files;
#[cfg(test)]
mod tests;

fn now() -> Result<i64, RpcError> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| unavailable())?;
    elapsed.as_millis().try_into().map_err(|_| unavailable())
}

fn configure(db: &Connection, write: bool) -> Result<(), RpcError> {
    db.busy_timeout(Duration::from_secs(1))
        .map_err(|_| unavailable())?;
    db.pragma_update(None, "temp_store", "MEMORY")
        .map_err(|_| unavailable())?;
    db.pragma_update(None, "trusted_schema", false)
        .map_err(|_| unavailable())?;
    let journal: String = db
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .map_err(|_| unavailable())?;
    if journal != "delete" {
        return Err(unavailable());
    }
    if write {
        db.pragma_update(None, "secure_delete", true)
            .map_err(|_| unavailable())?;
        db.pragma_update(None, "synchronous", "FULL")
            .map_err(|_| unavailable())?;
    } else {
        db.pragma_update(None, "query_only", true)
            .map_err(|_| unavailable())?;
    }
    Ok(())
}

fn apply(
    store: &Store,
    request: &Request,
    check: &dyn Fn() -> Result<(), RpcError>,
) -> Result<Outcome, RpcError> {
    let account = &request.account_id;
    let guard = || {
        check()?;
        if !request.current(now()?) || !store.owns_imap_cache(account)? {
            return Err(unavailable());
        }
        Ok(())
    };
    guard()?;
    let _serial = store.creation.try_lock().map_err(|_| unavailable())?;
    let action = &request.action;
    let create = matches!(action, Action::Create { .. });
    let Some(file) = files::DeviceFile::open(store, create, &guard)? else {
        guard()?;
        return match action {
            Action::List {} => Ok(Outcome::Entries { events: Vec::new() }),
            Action::Get { .. } => Ok(Outcome::Missing {}),
            _ => Err(unavailable()),
        };
    };
    let live = || {
        guard()?;
        file.verify()
    };
    live()?;
    let mode = if action.writes() {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let mut db = store::connect(&file.path, mode)?;
    configure(&db, action.writes())?;
    let outcome = if action.writes() {
        store::apply_change(&mut db, &live, |tx| {
            database::schema(tx, false)?;
            database::execute(tx, account, action, now()?)
        })?
    } else {
        let tx = db.transaction().map_err(|_| unavailable())?;
        database::schema(&tx, false)?;
        let observed = database::execute(&tx, account, action, now()?)?;
        tx.commit().map_err(|_| unavailable())?;
        observed
    };
    db.close().map_err(|_| unavailable())?;
    live()?;
    Ok(outcome)
}

pub(super) fn serve(
    runtime: &Runtime,
    store: &Store,
    operation: &Operation,
    endpoint: Endpoint,
) -> Result<Result<(), String>, RpcError> {
    let (mut peer, _) = runtime
        .block_on(while_current(operation, endpoint.connect()))?
        .map_err(|_| unavailable())?;
    let mut bytes = runtime
        .block_on(while_current(
            operation,
            read_bounded_body_frame(&mut peer, MAX_FRAME),
        ))?
        .map_err(|_| unavailable())?;
    let parsed = serde_json::from_slice::<Request>(&bytes);
    bytes.fill(0);
    let request = parsed.map_err(|_| unavailable())?;
    if !request.current(now()?) || !store.owns_imap_cache(&request.account_id)? {
        return Err(unavailable());
    }
    // Existing local stream acknowledgement. Never request an adoption.
    runtime
        .block_on(while_current(operation, peer.write_u8(0)))?
        .map_err(|_| unavailable())?;
    let _activity = store
        .mutation_activity
        .try_read()
        .map_err(|_| unavailable())?;
    let result = apply(store, &request, &|| operation.check_current())?;
    drop(_activity);
    operation.check_current()?;
    let mut encoded = serde_json::to_vec(&Reply {
        account_id: request.account_id,
        result,
    })
    .map_err(|_| unavailable())?;
    let sent = runtime.block_on(while_current(
        operation,
        write_body_frame(&mut peer, &encoded),
    ));
    encoded.fill(0);
    sent?.map_err(|_| unavailable())?;
    Ok(Ok(()))
}
