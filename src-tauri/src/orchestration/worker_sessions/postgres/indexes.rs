//! Fixed metadata lookup on the same verified read-only snapshot used to
//! check the role and all authorized columns. No pg_get_indexdef or DDL.
use super::*;
use crate::orchestration::worker_sessions::indexes::Index;

const INDEXES: &str = r#"
SELECT ix.relname::text,i.indnkeyatts,i.indisunique,i.indisprimary,
  ARRAY(
    SELECT a.attname::text
    FROM pg_catalog.unnest(i.indkey::int2[]) WITH ORDINALITY AS keypart(num,ord)
    JOIN pg_catalog.pg_attribute a ON a.attrelid=c.oid AND a.attnum=keypart.num
    WHERE a.attnum>0 AND NOT a.attisdropped AND a.attgenerated=''
      AND a.attname::text=ANY($3::text[])
      AND has_column_privilege(c.oid,a.attnum,'SELECT')
    ORDER BY keypart.ord
  )::text[]
FROM pg_catalog.pg_class c
JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
JOIN pg_catalog.pg_index i ON i.indrelid=c.oid
JOIN pg_catalog.pg_class ix ON ix.oid=i.indexrelid AND ix.relnamespace=n.oid
JOIN pg_catalog.pg_am am ON am.oid=ix.relam
WHERE n.nspname::text=$1 AND c.relname::text=$2
  AND ix.relname::text=ANY($4::text[]) AND ix.relkind='i' AND ix.relpersistence='p'
  AND c.relkind='r' AND c.relpersistence='p' AND NOT c.relispartition
  AND has_schema_privilege(n.oid,'USAGE') AND NOT has_schema_privilege(n.oid,'CREATE')
  AND i.indisvalid AND i.indisready AND i.indislive AND NOT i.indisexclusion
  AND i.indexprs IS NULL AND i.indpred IS NULL AND am.amname='btree'
  AND i.indnatts=i.indnkeyatts AND i.indnkeyatts BETWEEN 1 AND 16
ORDER BY array_position($4::text[],ix.relname::text)
LIMIT 17
"#;

pub(super) async fn read(
    tx: &tokio_postgres::Transaction<'_>,
    review: &Review,
    target: &Target,
    stop: &CancellationToken,
) -> Result<Projection> {
    if !(1..=16).contains(&target.indexes.len()) || stop.is_cancelled() {
        return Err(Revoked);
    }
    let rows = query(
        tx,
        review,
        INDEXES,
        &[
            &target.schema,
            &target.table,
            &target.columns,
            &target.indexes,
        ],
        stop,
    )
    .await?;
    if stop.is_cancelled() {
        return Err(Revoked);
    }
    if rows.len() != target.indexes.len() {
        return Err(Permissions);
    }
    let mut result = Vec::with_capacity(rows.len());
    for (position, row) in rows.into_iter().enumerate() {
        if row.len() != 5 {
            return Err(Failed);
        }
        let value = Index::btree(
            target,
            position,
            row.try_get(0).map_err(|_| Failed)?,
            row.try_get(1).map_err(|_| Failed)?,
            row.try_get(4).map_err(|_| Failed)?,
            row.try_get(2).map_err(|_| Failed)?,
            row.try_get(3).map_err(|_| Failed)?,
        )?;
        result.push(value);
    }
    Ok(Projection::Indexes(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r466_index_lookup_uses_only_checked_column_joins_and_complete_plain_btrees() {
        for s in [
            "n.nspname::text=$1",
            "c.relname::text=$2",
            "ANY($3::text[])",
            "ANY($4::text[])",
            "i.indisvalid AND i.indisready AND i.indislive",
            "i.indexprs IS NULL",
            "i.indpred IS NULL",
            "am.amname='btree'",
            "i.indnatts=i.indnkeyatts",
            "WITH ORDINALITY",
            "ORDER BY keypart.ord",
            "has_column_privilege",
            "LIMIT 17",
        ] {
            assert!(INDEXES.contains(s), "{s}");
        }
        for denied in [
            "pg_get_indexdef",
            "pg_get_expr",
            "pg_statistic",
            ";",
            "EXECUTE",
            "SELECT *",
        ] {
            assert!(!INDEXES.contains(denied));
        }
    }
}
