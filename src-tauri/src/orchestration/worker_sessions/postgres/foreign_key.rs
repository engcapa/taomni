//! No relation names are interpolated into statements. Both ordered sides
//! are rechecked against the same role and catalog snapshot before release.
use super::*;
use crate::orchestration::worker_sessions::foreign_key::{Observation, Record, approved};

const RELATION: &str = r#"
SELECT src.oid::bigint,dst.oid::bigint,k.oid::bigint,k.conname::text,
  ARRAY(
    SELECT a.attname::text
    FROM pg_catalog.unnest(k.conkey) WITH ORDINALITY AS p(num,pos)
    JOIN pg_catalog.pg_attribute a ON a.attrelid=src.oid AND a.attnum=p.num
    WHERE a.attnum>0 AND NOT a.attisdropped AND a.attgenerated=''
      AND a.attname::text=ANY($5::text[]) AND has_column_privilege(src.oid,a.attnum,'SELECT')
    ORDER BY p.pos
  )::text[],
  ARRAY(
    SELECT a.attname::text
    FROM pg_catalog.unnest(k.confkey) WITH ORDINALITY AS p(num,pos)
    JOIN pg_catalog.pg_attribute a ON a.attrelid=dst.oid AND a.attnum=p.num
    WHERE a.attnum>0 AND NOT a.attisdropped AND a.attgenerated=''
      AND a.attname::text=ANY($6::text[]) AND has_column_privilege(dst.oid,a.attnum,'SELECT')
    ORDER BY p.pos
  )::text[],
  k.confmatchtype::text,k.confupdtype::text,k.confdeltype::text,k.condeferrable,k.condeferred
FROM pg_catalog.pg_constraint k
JOIN pg_catalog.pg_class src ON src.oid=k.conrelid
JOIN pg_catalog.pg_namespace n ON n.oid=src.relnamespace AND n.oid=k.connamespace
JOIN pg_catalog.pg_class dst ON dst.oid=k.confrelid AND dst.relnamespace=n.oid
JOIN pg_catalog.pg_index i ON i.indexrelid=k.conindid AND i.indrelid=dst.oid
JOIN pg_catalog.pg_class ix ON ix.oid=i.indexrelid AND ix.relnamespace=n.oid
JOIN pg_catalog.pg_am am ON am.oid=ix.relam
WHERE n.nspname::text=$1 AND src.relname::text=$2 AND dst.relname::text=$3 AND k.conname::text=$4
  AND src.oid<>dst.oid AND src.relkind='r' AND dst.relkind='r'
  AND src.relpersistence='p' AND dst.relpersistence='p'
  AND NOT src.relispartition AND NOT dst.relispartition
  AND NOT src.relrowsecurity AND NOT dst.relrowsecurity
  AND NOT EXISTS(SELECT 1 FROM pg_catalog.pg_inherits h
      WHERE h.inhrelid IN (src.oid,dst.oid) OR h.inhparent IN (src.oid,dst.oid))
  AND has_schema_privilege(n.oid,'USAGE') AND NOT has_schema_privilege(n.oid,'CREATE')
  AND k.contype='f' AND k.convalidated AND k.conislocal AND k.coninhcount=0 AND k.conparentid=0
  AND cardinality(k.conkey) BETWEEN 1 AND 16
  AND cardinality(k.conkey)=cardinality(k.confkey)
  AND cardinality(k.conkey)=cardinality($5::text[])
  AND cardinality(k.confkey)=cardinality($6::text[])
  AND ix.relkind='i' AND ix.relpersistence='p' AND am.amname='btree'
  AND i.indisunique AND i.indisvalid AND i.indisready AND i.indislive AND i.indimmediate
  AND NOT i.indisexclusion AND i.indpred IS NULL AND i.indexprs IS NULL
  AND i.indnatts=i.indnkeyatts AND i.indnkeyatts=cardinality(k.confkey)
  AND ARRAY(SELECT pg_catalog.unnest(i.indkey::int2[]))=k.confkey
LIMIT 2
"#;

pub(super) async fn read(
    tx: &tokio_postgres::Transaction<'_>,
    review: &Review,
    target: &Target,
    stop: &CancellationToken,
) -> Result<Projection> {
    let key = approved(target)?;
    let peer = query(
        tx,
        review,
        COLUMNS,
        &[&target.schema, &key.table, &key.columns],
        stop,
    )
    .await?;
    verify_columns(peer, &key.columns).map_err(|_| Permissions)?;
    let rows = query(
        tx,
        review,
        RELATION,
        &[
            &target.schema,
            &target.table,
            &key.table,
            &key.name,
            &target.columns,
            &key.columns,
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
    if row.len() != 11 {
        return Err(Failed);
    }
    let exact = Record {
        source_oid: row.try_get(0).map_err(|_| Failed)?,
        target_oid: row.try_get(1).map_err(|_| Failed)?,
        constraint_oid: row.try_get(2).map_err(|_| Failed)?,
        name: row.try_get(3).map_err(|_| Failed)?,
        columns: row.try_get(4).map_err(|_| Failed)?,
        target_columns: row.try_get(5).map_err(|_| Failed)?,
        method: row.try_get(6).map_err(|_| Failed)?,
        on_update: row.try_get(7).map_err(|_| Failed)?,
        on_delete: row.try_get(8).map_err(|_| Failed)?,
        deferrable: row.try_get(9).map_err(|_| Failed)?,
        initially_deferred: row.try_get(10).map_err(|_| Failed)?,
    };
    Observation::checked(&review.token, target, exact).map(Projection::ForeignKey)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r946_pg_foreign_key_statement_binds_two_ordered_column_lists_and_one_valid_ordinary_key() {
        assert!(AUTHORITY.contains("c.relname::text<>$5 AND c.relname::text<>$6"));
        assert!(AUTHORITY.contains("c.relname::text IN ($5,$6)"));
        assert!(AUTHORITY.contains("SELECT WITH GRANT OPTION"));
        for binding in [
            "n.nspname::text=$1",
            "src.relname::text=$2",
            "dst.relname::text=$3",
            "k.conname::text=$4",
            "ANY($5::text[])",
            "ANY($6::text[])",
            "k.convalidated",
            "k.conislocal",
            "k.conparentid=0",
            "NOT src.relispartition",
            "NOT dst.relispartition",
            "pg_catalog.pg_inherits",
            "NOT src.relrowsecurity",
            "NOT dst.relrowsecurity",
            "i.indisunique AND i.indisvalid",
            "i.indpred IS NULL AND i.indexprs IS NULL",
            "i.indnatts=i.indnkeyatts",
            "i.indkey::int2[]",
            "i.indimmediate",
            "am.amname='btree'",
            "LIMIT 2",
        ] {
            assert!(RELATION.contains(binding), "{binding}");
        }
        for twice in [
            "WITH ORDINALITY",
            "ORDER BY p.pos",
            "has_column_privilege",
            "NOT a.attisdropped",
        ] {
            assert_eq!(RELATION.matches(twice).count(), 2);
        }
        for forbidden in [
            "pg_get_",
            "pg_statistic",
            "conbin",
            "prosrc",
            "EXECUTE",
            "SELECT *",
            ";",
            "INSERT",
            "UPDATE",
            "DELETE",
        ] {
            assert!(!RELATION.contains(forbidden), "{forbidden}");
        }
    }
}
