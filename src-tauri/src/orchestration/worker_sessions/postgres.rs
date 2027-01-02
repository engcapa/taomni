//! No GUI pool, connection string, arbitrary SQL, table data or diagnostics.
//! Both the statement and protocol-level cancellation use the same selected
//! proxy route, hostname-verified TLS and the original private connection.
mod foreign_key;
mod indexes;
mod relation_stats;
use super::{Review, catalog::Target, route::Route};
use postgres_native_tls::TlsConnector;
use std::{sync::Arc, time::Duration};
use tokio::{task::JoinHandle, time::timeout};
use tokio_postgres::{
    Client, Config, IsolationLevel, Row,
    config::{ChannelBinding, SslMode},
    error::SqlState,
    types::ToSql,
};
use tokio_util::sync::CancellationToken;

const OPTIONS: &str = "-c default_transaction_read_only=on -c statement_timeout=3000 -c lock_timeout=1000 -c idle_in_transaction_session_timeout=5000 -c search_path=pg_catalog";
const AUTHORITY: &str = r#"
SELECT current_user::text=$1 AND session_user::text=$1 AND current_database()::text=$2
  AND current_setting('transaction_read_only')='on'
  AND current_setting('default_transaction_read_only')='on'
  AND current_setting('server_version_num')::integer / 10000=$3
  AND current_setting('search_path')='pg_catalog'
  AND (SELECT setting FROM pg_catalog.pg_settings WHERE name='statement_timeout')='3000'
  AND (SELECT setting FROM pg_catalog.pg_settings WHERE name='lock_timeout')='1000'
  AND (SELECT setting FROM pg_catalog.pg_settings WHERE name='idle_in_transaction_session_timeout')='5000'
  AND NOT has_database_privilege(current_database(), 'CREATE,TEMPORARY')
  AND EXISTS (
    SELECT 1 FROM pg_catalog.pg_roles r
    WHERE r.rolname=current_user AND r.rolcanlogin AND NOT r.rolsuper
      AND NOT r.rolcreaterole AND NOT r.rolcreatedb AND NOT r.rolreplication AND NOT r.rolbypassrls
      AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_auth_members m WHERE m.member=r.oid)
  ),
  NOT EXISTS (
    SELECT 1 FROM pg_catalog.pg_namespace n
    WHERE has_schema_privilege(n.oid,'CREATE')
  ) AND NOT EXISTS (
    SELECT 1 FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON p.pronamespace=n.oid
    WHERE n.nspname NOT IN ('information_schema','pg_catalog')
      AND has_function_privilege(p.oid,'EXECUTE')
  ),
  NOT EXISTS (
    SELECT 1 FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON c.relnamespace=n.oid
    WHERE n.nspname NOT IN ('information_schema','pg_catalog') AND
      CASE WHEN c.relkind='S' THEN has_sequence_privilege(c.oid,'SELECT,UPDATE,USAGE')
      WHEN c.relkind IN ('r','p','v','m','f') THEN (
        has_table_privilege(c.oid,'SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER')
        OR has_any_column_privilege(c.oid,'INSERT,UPDATE,REFERENCES,SELECT WITH GRANT OPTION')
        OR ((n.nspname::text<>$4 OR (c.relname::text<>$5 AND c.relname::text<>$6))
            AND has_any_column_privilege(c.oid,'SELECT'))
      ) ELSE false END
  ),
  (SELECT count(*) FROM pg_catalog.pg_attribute a
     JOIN pg_catalog.pg_class c ON a.attrelid=c.oid
     JOIN pg_catalog.pg_namespace n ON c.relnamespace=n.oid
     WHERE n.nspname::text=$4 AND c.relname::text IN ($5,$6)
       AND c.relkind='r' AND c.relpersistence='p' AND NOT c.relispartition
       AND a.attnum>0 AND NOT a.attisdropped AND has_column_privilege(c.oid,a.attnum,'SELECT'))
"#;
const COLUMNS: &str = r#"
SELECT a.attname::text,t.typname::text,NOT a.attnotnull
FROM pg_catalog.pg_class c
JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
JOIN pg_catalog.pg_attribute a ON a.attrelid=c.oid
JOIN pg_catalog.pg_type t ON t.oid=a.atttypid
JOIN pg_catalog.pg_namespace types ON types.oid=t.typnamespace
WHERE n.nspname::text=$1 AND c.relname::text=$2 AND a.attname::text=ANY($3::text[])
  AND c.relkind='r' AND c.relpersistence='p' AND NOT c.relispartition
  AND types.nspname='pg_catalog' AND t.typtype='b'
  AND a.attnum>0 AND NOT a.attisdropped AND a.attgenerated=''
  AND has_schema_privilege(n.oid,'USAGE') AND NOT has_schema_privilege(n.oid,'CREATE')
  AND has_column_privilege(c.oid,a.attnum,'SELECT')
  AND NOT has_table_privilege(c.oid,'INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER')
  AND NOT has_any_column_privilege(c.oid,'INSERT,UPDATE,REFERENCES')
ORDER BY array_position($3::text[],a.attname::text)
LIMIT 129
"#;

use super::{Failure, Projection, metadata::Column};
use Failure::*;
type Result<T> = std::result::Result<T, Failure>;

impl Column {
    pub(super) fn new(expected: &str, name: String, ty: &str, nullable: bool) -> Result<Self> {
        let category = match ty {
            "bool" => "boolean",
            "int2" | "int4" | "int8" => "integer",
            "decimal" | "numeric" | "float4" | "float8" => "number",
            "text" | "varchar" | "bpchar" | "name" => "text",
            "timestamp" | "timestamptz" | "date" | "time" | "timetz" | "interval" => "temporal",
            "uuid" => "uuid",
            "json" | "jsonb" => "json",
            "bytea" => "binary",
            _ => return Err(Failed),
        };
        Self::checked(expected, name, category, nullable)
    }
}

fn project(rows: Vec<Row>, target: &Target) -> Result<Projection> {
    verify_columns(rows, &target.columns).map(Projection::Columns)
}

fn verify_columns(rows: Vec<Row>, names: &[String]) -> Result<Vec<Column>> {
    if rows.len() != names.len() || rows.is_empty() || rows.len() > 128 {
        return Err(Failed);
    }
    rows.into_iter()
        .zip(names)
        .map(|(row, name)| {
            if row.len() != 3 {
                return Err(Failed);
            }
            Column::new(
                name,
                row.try_get(0).map_err(|_| Failed)?,
                row.try_get(1).map_err(|_| Failed)?,
                row.try_get(2).map_err(|_| Failed)?,
            )
        })
        .collect::<Result<_>>()
}

fn tls(target: &Target) -> Result<TlsConnector> {
    let connector = native_tls::TlsConnector::builder()
        .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
        .build()
        .map_err(|_| Failed)?;
    Ok(TlsConnector::new(connector, &target.host))
}

fn settings(target: &Target, credential: &str) -> Config {
    let mut config = Config::new();
    config
        .user(&target.principal)
        .dbname(&target.database)
        .password(credential)
        .application_name("taomni-worker-metadata")
        .options(OPTIONS)
        .ssl_mode(SslMode::Require)
        .channel_binding(ChannelBinding::Require);
    config
}

struct Driver(JoinHandle<bool>);
impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort();
    }
}

// Every PostgreSQL operation requires the original live, reading receipt.
// Foreign keys and statistics additionally prove their separate grant.
// Do not use this gate for protocol cancellation or transaction cleanup.
pub(super) fn current(review: &Review) -> Result<()> {
    let reader = review.gate.lock().map_err(|_| Revoked)?;
    receipt_current(review, &reader, None)
}

pub(super) fn observed(op: &super::Operation) -> Result<()> {
    let review = &op.approval;
    let reader = review.gate.lock().map_err(|_| Revoked)?;
    receipt_current(review, &reader, Some(op))
}

// The live caller and the durable receipt must be verified against the
// same store snapshot. Waiting for the review reader or store cannot turn
// a previously valid worker lease into permission to use its credential.
pub(super) fn receipt_current(
    review: &Review,
    _reader: &std::sync::MutexGuard<'_, ()>,
    observed: Option<&super::Operation>,
) -> Result<()> {
    if !review.access.scope.postgres_catalog() || review.access.scope != review.resource.scope() {
        return Err(Revoked);
    }
    review.resource.check().map_err(|_| Revoked)?;
    let owner = review.owner.upgrade().ok_or(Revoked)?;
    let store = owner.store_guard().map_err(|_| Revoked)?;
    review.verify(&owner, &store).map_err(|_| Revoked)?;
    let active = owner
        .worker_sessions
        .find(&review.access.dispatch)
        .map_err(|_| Revoked)?
        .ok_or(Revoked)?;
    if !std::ptr::eq(review, active.approval.as_ref()) {
        return Err(Revoked);
    }
    if let Some(op) = observed {
        if !std::ptr::eq(op, active.as_ref()) {
            return Err(Revoked);
        }
        let data = active.data.lock().map_err(|_| Revoked)?;
        return active
            .verify_observed_receipt(&store, data.as_ref())
            .map_err(|_| Revoked);
    }
    active
        .verify_bound_receipt(&store, false)
        .map_err(|_| Revoked)
}

async fn connect(review: &Review) -> Result<(Client, Driver)> {
    current(review)?;
    let target = &review.remote()?.source.target;
    let tls = tls(target)?;
    let socket = review
        .remote()?
        .route
        .connect(target)
        .await
        .map_err(|_| Failure::Route)?;
    let config = {
        let reader = review.gate.lock().map_err(|_| Revoked)?;
        receipt_current(review, &reader, None)?;
        let password = review.remote()?.source.credential().map_err(|_| Revoked)?;
        settings(target, &password)
    };
    current(review)?;
    let (client, mut connection) = config.connect_raw(socket, tls).await.map_err(|_| Failed)?;
    drop(config);
    // Do not forward server notices, errors, or notification contents.
    let driver = Driver(tokio::spawn(async move {
        loop {
            match std::future::poll_fn(|cx| connection.poll_message(cx)).await {
                Some(Ok(_)) => continue,
                Some(Err(_)) => return false,
                None => return true,
            }
        }
    }));
    Ok((client, driver))
}

async fn cancel(route: &Route, target: &Target, token: &tokio_postgres::CancelToken) -> Result<()> {
    let connector = tls(target)?;
    let socket = route.connect(target).await.map_err(|_| Unconfirmed)?;
    token
        .cancel_query_raw(socket, connector)
        .await
        .map_err(|_| Unconfirmed)
}

async fn query(
    tx: &tokio_postgres::Transaction<'_>,
    review: &Review,
    sql: &'static str,
    params: &[&(dyn ToSql + Sync)],
    stop: &CancellationToken,
) -> Result<Vec<Row>> {
    current(review)?;
    if stop.is_cancelled() {
        return Err(Revoked);
    }
    let token = tx.cancel_token();
    let future = tx.query(sql, params);
    tokio::pin!(future);
    tokio::select! {
        biased;
        _=stop.cancelled()=>{},
        rows=&mut future=>return rows.map_err(|_|Failed),
        _=tokio::time::sleep(Duration::from_secs(4))=>{},
    }
    // A sent CancelRequest is not proof of cancellation. Keep reading
    // the exact original operation for the server's terminal response.
    let sent = matches!(
        timeout(
            Duration::from_secs(2),
            cancel(
                &review.remote()?.route,
                &review.remote()?.source.target,
                &token
            )
        )
        .await,
        Ok(Ok(()))
    );
    match timeout(Duration::from_secs(2), future).await {
        Ok(Err(e)) if sent && e.code() == Some(&SqlState::QUERY_CANCELED) => Err(Cancelled),
        Ok(Ok(_)) => Err(Revoked),
        _ => Err(Unconfirmed),
    }
}

/// The fixed metadata query independently checks each requested name.
/// Counting *all* readable columns also rules out unnamed extra grants.
fn verify_privileges(
    identity: bool,
    restricted_schema: bool,
    restricted_objects: bool,
    readable: i64,
    expected: usize,
) -> Result<()> {
    if !identity {
        return Err(Failed);
    }
    if !restricted_schema
        || !restricted_objects
        || !(1..=128).contains(&expected)
        || usize::try_from(readable) != Ok(expected)
    {
        return Err(Permissions);
    }
    Ok(())
}

async fn inspect(
    client: &mut Client,
    review: &Review,
    stop: &CancellationToken,
) -> Result<Projection> {
    current(review)?;
    let tx = timeout(
        Duration::from_secs(4),
        client
            .build_transaction()
            .isolation_level(IsolationLevel::RepeatableRead)
            .read_only(true)
            .start(),
    )
    .await
    .map_err(|_| Unconfirmed)?
    .map_err(|_| Failed)?;
    let target = &review.remote()?.source.target;
    let result = async {
        let stats = review.access.scope == super::Scope::PostgresStats;
        if target.relation_stats.is_some() != stats {
            return Err(Revoked);
        }
        if stats {
            super::relation_stats::approved(target)?;
        }
        let relationship = review.access.scope == super::Scope::PostgresForeignKey;
        // The old scopes bind the same approved table in both positions,
        // preserving their exact single-table privilege ceiling.
        let (second, expected) = if relationship {
            let key = super::foreign_key::approved(target)?;
            (&key.table, target.columns.len() + key.columns.len())
        } else {
            if target.foreign_key.is_some() {
                return Err(Revoked);
            }
            (&target.table, target.columns.len())
        };
        let proof = query(
            &tx,
            review,
            AUTHORITY,
            &[
                &target.principal,
                &target.database,
                &i32::from(target.server_major),
                &target.schema,
                &target.table,
                second,
            ],
            stop,
        )
        .await?;
        let [row] = proof.as_slice() else {
            return Err(Failed);
        };
        if stats {
            relation_stats::verify_role(
                row.try_get(0).map_err(|_| Failed)?,
                row.try_get(1).map_err(|_| Failed)?,
                row.try_get(2).map_err(|_| Failed)?,
                row.try_get(3).map_err(|_| Failed)?,
            )?;
            return relation_stats::read(&tx, review, target, stop).await;
        }
        verify_privileges(
            row.try_get(0).map_err(|_| Failed)?,
            row.try_get(1).map_err(|_| Failed)?,
            row.try_get(2).map_err(|_| Failed)?,
            row.try_get(3).map_err(|_| Failed)?,
            expected,
        )?;
        let rows = query(
            &tx,
            review,
            COLUMNS,
            &[&target.schema, &target.table, &target.columns],
            stop,
        )
        .await?;
        if relationship {
            verify_columns(rows, &target.columns).map_err(|_| Permissions)?;
            return foreign_key::read(&tx, review, target, stop).await;
        }
        let columns = project(rows, target)?;
        if review.access.scope == super::Scope::PostgresIndexes {
            return indexes::read(&tx, review, target, stop).await;
        }
        Ok(columns)
    }
    .await;
    if !matches!(
        timeout(Duration::from_secs(2), tx.rollback()).await,
        Ok(Ok(()))
    ) {
        return Err(Unconfirmed);
    }
    result
}

pub(super) async fn read(review: Arc<Review>, stop: CancellationToken) -> Result<Projection> {
    let (mut client, mut driver) = tokio::select! {
        biased;
        _=stop.cancelled()=>return Err(Revoked),
        result=timeout(Duration::from_secs(8),connect(&review))=>result.map_err(|_|Unconfirmed)??,
    };
    let outcome = inspect(&mut client, &review, &stop).await;
    drop(client);
    if !matches!(
        timeout(Duration::from_secs(2), &mut driver.0).await,
        Ok(Ok(true))
    ) {
        return Err(Unconfirmed);
    }
    if outcome.is_ok() {
        if stop.is_cancelled() {
            return Err(Revoked);
        }
        current(&review)?;
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r139_postgres_extra_or_missing_grants_cannot_pass_identity_alone() {
        assert!(verify_privileges(true, true, true, 2, 2).is_ok());
        for (identity, schema, objects) in [
            (false, true, true),
            (true, false, true),
            (true, true, false),
        ] {
            assert!(verify_privileges(identity, schema, objects, 2, 2).is_err());
        }
        for count in [-1, 0, 1, 3, 128, i64::MAX] {
            assert_eq!(
                verify_privileges(true, true, true, count, 2),
                Err(Permissions)
            );
        }
        assert!(verify_privileges(true, true, true, 0, 0).is_err());
        assert!(verify_privileges(true, true, true, 129, 129).is_err());
    }

    #[test]
    fn r129_tls_readonly_projection_is_fixed_and_rejects_column_substitutions() {
        let target: Target = serde_json::from_value(serde_json::json!({
            "id":"local","engine":"postgresql","database":"geometry","principal":"shape_reader",
            "schema":"public","table":"shapes","columns":["name"],"port":5432,
            "sessionId":"session","credentialId":"cred","environment":"test",
            "classification":"internal","host":"localhost","serverMajor":16
        }))
        .unwrap();
        let cfg = settings(&target, "synthetic-password");
        assert_eq!(cfg.get_user(), Some("shape_reader"));
        assert_eq!(cfg.get_dbname(), Some("geometry"));
        assert_eq!(cfg.get_ssl_mode(), SslMode::Require);
        assert_eq!(cfg.get_channel_binding(), ChannelBinding::Require);
        assert_eq!(cfg.get_options(), Some(OPTIONS));
        assert!(cfg.get_hosts().is_empty());
        assert!(cfg.get_ports().is_empty());
        assert!(project(Vec::new(), &target).is_err());
        for (ty, category) in [
            ("int8", "integer"),
            ("bool", "boolean"),
            ("jsonb", "json"),
            ("varchar", "text"),
            ("timestamptz", "temporal"),
            ("uuid", "uuid"),
            ("bytea", "binary"),
            ("numeric", "number"),
        ] {
            let column = Column::new("item", "item".into(), ty, false).unwrap();
            assert_eq!(column.category, category);
        }
        for ty in ["unknown", "_int4", "regclass", "cstring", "enum", "record"] {
            assert!(Column::new("a", "a".into(), ty, true).is_err());
        }
        assert!(Column::new("a", "b".into(), "text", true).is_err());
        assert!(Column::new("Bad", "Bad".into(), "text", true).is_err());
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(super) mod cancellation_probe;
