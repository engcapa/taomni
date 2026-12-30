//! One pg_catalog statement. Never interpolate a name, open a heap, ask for
//! its current file size or rely on a statistics extension or user function.
use super::*;
use crate::orchestration::worker_sessions::relation_stats::{Observation, Record, approved};

const ESTIMATES: &str = r#"
SELECT d.oid::bigint,n.oid::bigint,c.oid::bigint,c.relfilenode::bigint,
       c.reltuples::float8,c.relpages,pg_catalog.current_setting('block_size')::integer
FROM pg_catalog.pg_class c
JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
JOIN pg_catalog.pg_database d ON d.datname=pg_catalog.current_database()
JOIN pg_catalog.pg_am am ON am.oid=c.relam
WHERE d.datname::text=$1 AND n.nspname::text=$2 AND c.relname::text=$3
  AND d.oid::bigint=$4 AND n.oid::bigint=$5
  AND c.oid::bigint=$6 AND c.relfilenode::bigint=$7
  AND NOT d.datistemplate AND d.datallowconn
  AND c.relkind='r' AND c.relpersistence='p' AND c.reloftype=0
  AND am.amname='heap' AND am.amtype='t'
  AND NOT c.relispartition AND NOT c.relrowsecurity AND NOT c.relforcerowsecurity
  AND NOT c.relhasrules
  AND NOT EXISTS (SELECT 1 FROM pg_catalog.pg_inherits h
      WHERE h.inhrelid=c.oid OR h.inhparent=c.oid)
  AND pg_catalog.has_schema_privilege(n.oid,'USAGE')
  AND NOT pg_catalog.has_schema_privilege(n.oid,'CREATE')
  AND NOT pg_catalog.has_any_column_privilege(c.oid,'SELECT,INSERT,UPDATE,REFERENCES')
  AND NOT pg_catalog.has_table_privilege(c.oid,'SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER')
LIMIT 2
"#;

// The dedicated role has zero readable application columns, including on
// the selected table. Existing describe/index/foreign-key grants always
// require a nonzero precise selection and cannot substitute for this role.
pub(super) fn verify_role(
    identity: bool,
    restricted_schema: bool,
    restricted_objects: bool,
    readable: i64,
) -> Result<()> {
    if !identity || !restricted_schema || !restricted_objects || readable != 0 {
        return Err(Permissions);
    }
    Ok(())
}

pub(super) async fn read(
    tx: &tokio_postgres::Transaction<'_>,
    review: &Review,
    target: &Target,
    stop: &CancellationToken,
) -> Result<Projection> {
    let pin = approved(target)?;
    let rows = query(
        tx,
        review,
        ESTIMATES,
        &[
            &target.database,
            &target.schema,
            &target.table,
            &i64::from(pin.database_oid),
            &i64::from(pin.namespace_oid),
            &i64::from(pin.relation_oid),
            &i64::from(pin.file_node),
        ],
        stop,
    )
    .await?;
    if stop.is_cancelled() {
        return Err(Revoked);
    }
    current(review)?;
    let [row] = rows.as_slice() else {
        return Err(Permissions);
    };
    if row.len() != 7 {
        return Err(Failed);
    }
    let exact = Record {
        database_oid: row.try_get(0).map_err(|_| Failed)?,
        namespace_oid: row.try_get(1).map_err(|_| Failed)?,
        relation_oid: row.try_get(2).map_err(|_| Failed)?,
        file_node: row.try_get(3).map_err(|_| Failed)?,
        tuples: row.try_get(4).map_err(|_| Failed)?,
        pages: row.try_get(5).map_err(|_| Failed)?,
        block_bytes: row.try_get(6).map_err(|_| Failed)?,
    };
    Observation::checked(&review.token, target, exact).map(Projection::RelationStats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r1056_pg_stats_probe_is_catalog_only_and_binds_all_four_object_numbers() {
        for required in [
            "d.datname::text=$1",
            "n.nspname::text=$2",
            "c.relname::text=$3",
            "d.oid::bigint=$4",
            "n.oid::bigint=$5",
            "c.oid::bigint=$6",
            "c.relfilenode::bigint=$7",
            "c.relkind='r'",
            "c.relpersistence='p'",
            "am.amname='heap'",
            "c.reltuples::float8,c.relpages",
            "pg_catalog.current_setting('block_size')",
            "NOT c.relispartition",
            "NOT c.relrowsecurity",
            "NOT c.relforcerowsecurity",
            "NOT c.relhasrules",
            "pg_catalog.pg_inherits",
            "LIMIT 2",
            "NOT pg_catalog.has_any_column_privilege",
            "NOT pg_catalog.has_table_privilege",
        ] {
            assert!(ESTIMATES.contains(required), "{required}");
        }
        let sql = ESTIMATES.to_ascii_lowercase();
        for denied in [
            "pg_relation_size",
            "pg_table_size",
            "pg_total_relation_size",
            "pg_statistic",
            "pg_stats",
            "analyze",
            "count(",
            "lock table",
            "public.",
            "format(",
            "regclass",
            ";",
        ] {
            assert!(!sql.contains(denied), "{denied}");
        }
        assert_eq!(
            sql.matches("from ").count(),
            sql.matches("from pg_catalog.").count()
        );
        assert_eq!(
            sql.matches("join ").count(),
            sql.matches("join pg_catalog.").count()
        );
    }

    #[test]
    fn r1056_pg_stats_zero_application_grants_cannot_authorize_legacy_columns() {
        assert!(verify_role(true, true, true, 0).is_ok());
        assert!(verify_privileges(true, true, true, 0, 0).is_err());
        for args in [
            (false, true, true, 0),
            (true, false, true, 0),
            (true, true, false, 0),
            (true, true, true, -1),
            (true, true, true, 1),
            (true, true, true, i64::MAX),
        ] {
            assert!(verify_role(args.0, args.1, args.2, args.3).is_err());
        }
    }
}
