//! No GUI pool, connection string, arbitrary SQL, table data or diagnostics.
//! Both the statement and protocol-level cancellation use the same selected
//! proxy route, hostname-verified TLS and the original private connection.
use super::{Review, catalog::Target, route::Route};
use postgres_native_tls::TlsConnector;
use serde::Serialize;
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
  )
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

#[derive(Serialize)]
pub(super) struct Column {
    name: String,
    category: &'static str,
    nullable: bool,
}

impl Drop for Column {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.name);
    }
}

#[derive(Serialize)]
pub(super) struct Projection {
    pub columns: Vec<Column>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Failure {
    Failed,
    Cancelled,
    Revoked,
    Unconfirmed,
}
use Failure::*;
type Result<T> = std::result::Result<T, Failure>;

impl Column {
    pub(super) fn new(expected: &str, name: String, ty: &str, nullable: bool) -> Result<Self> {
        if name != expected || !super::catalog::identifier(&name) {
            return Err(Failed);
        }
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
        Ok(Self {
            name,
            category,
            nullable,
        })
    }
}

fn project(rows: Vec<Row>, target: &Target) -> Result<Projection> {
    if rows.len() != target.columns.len() || rows.is_empty() || rows.len() > 128 {
        return Err(Failed);
    }
    let columns = rows
        .into_iter()
        .zip(&target.columns)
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
        .collect::<Result<_>>()?;
    Ok(Projection { columns })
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

async fn connect(review: &Review) -> Result<(Client, Driver)> {
    let target = &review.source.target;
    let tls = tls(target)?;
    let socket = review.route.connect(target).await.map_err(|_| Failed)?;
    review.check().map_err(|_| Revoked)?;
    let config = {
        let _reader = review.gate.lock().map_err(|_| Revoked)?;
        let password = review.source.credential().map_err(|_| Revoked)?;
        settings(target, &password)
    };
    review.check().map_err(|_| Revoked)?;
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
    review.check().map_err(|_| Revoked)?;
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
            cancel(&review.route, &review.source.target, &token)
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

async fn inspect(
    client: &mut Client,
    review: &Review,
    stop: &CancellationToken,
) -> Result<Projection> {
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
    let target = &review.source.target;
    let result = async {
        let proof = query(
            &tx,
            review,
            AUTHORITY,
            &[
                &target.principal,
                &target.database,
                &i32::from(target.server_major),
            ],
            stop,
        )
        .await?;
        let [row] = proof.as_slice() else {
            return Err(Failed);
        };
        if !row.try_get::<_, bool>(0).map_err(|_| Failed)? {
            return Err(Failed);
        }
        let rows = query(
            &tx,
            review,
            COLUMNS,
            &[&target.schema, &target.table, &target.columns],
            stop,
        )
        .await?;
        project(rows, target)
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
    if stop.is_cancelled() && outcome.is_ok() {
        return Err(Revoked);
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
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
pub(super) async fn check_cancellation(review: Arc<Review>) {
    let (mut client, mut driver) = connect(&review).await.unwrap();
    let tx = client
        .build_transaction()
        .read_only(true)
        .start()
        .await
        .unwrap();
    let token = CancellationToken::new();
    let signal = token.clone();
    let stop = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(350)).await;
        signal.cancel();
    });
    let before = std::time::Instant::now();
    let outcome = query(&tx, &review, "SELECT pg_catalog.pg_sleep(7)", &[], &token).await;
    stop.await.unwrap();
    assert!(matches!(outcome, Err(Failure::Cancelled)));
    assert!(
        before.elapsed() < Duration::from_millis(2800),
        "the statement timeout is not a cancellation receipt"
    );
    tx.rollback().await.unwrap();
    drop(client);
    assert!(matches!(
        timeout(Duration::from_secs(2), &mut driver.0).await,
        Ok(Ok(true))
    ));
}
