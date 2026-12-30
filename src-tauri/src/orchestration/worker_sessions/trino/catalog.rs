//! Fixed metadata statements. Never interpolate a caller-provided identifier
//! outside the catalog's ASCII allowlist. No statement scans the target table.
use super::{Failure, Field, Target, approved};
use Failure::{Failed, Permissions};
use std::collections::BTreeSet;
use uuid::Uuid;
type Result<T> = std::result::Result<T, Failure>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Query {
    Begin,
    Attest,
    Columns,
    Rollback,
    Released,
}

impl Query {
    pub(super) fn columns(self) -> &'static [&'static str] {
        match self {
            Query::Begin | Query::Rollback => &[],
            Query::Attest | Query::Released => &["check_name", "items", "matched", "witness"],
            Query::Columns => &["pos", "field_name", "kind", "nullable_flag", "witness"],
        }
    }
    pub(super) fn max_rows(self) -> usize {
        match self {
            Query::Begin | Query::Rollback => 0,
            Query::Attest => 7,
            Query::Released => 1,
            Query::Columns => 32,
        }
    }
    pub(super) fn update_type(self) -> Option<&'static str> {
        match self {
            Query::Begin => Some("START TRANSACTION"),
            Query::Rollback => Some("ROLLBACK"),
            _ => None,
        }
    }
    pub(super) fn command(self, t: &Target, tx: Option<Uuid>, witness: Uuid) -> Result<String> {
        let pin = approved(t)?;
        if witness.is_nil() || tx.is_some_and(|u| u.is_nil()) {
            return Err(Failed);
        }
        if self == Self::Begin {
            return tx
                .is_none()
                .then(|| "START TRANSACTION READ ONLY".to_owned())
                .ok_or(Failed);
        }
        let tx = tx.ok_or(Failed)?;
        let (user, catalog, schema, table) = (&t.principal, &t.database, &t.schema, &t.table);
        let identity = format!(
            "version() = '{}' AND current_user = '{user}' AND current_catalog = '{catalog}' AND current_schema = '{schema}' AND cardinality(current_groups()) = 0",
            pin.release
        );
        let active = format!(
            "transaction_id = '{tx}' AND read_only AND NOT auto_commit_context AND written_catalog IS NULL"
        );
        let object = format!(
            "table_catalog = '{catalog}' AND table_schema = '{schema}' AND table_name = '{table}'"
        );
        let metadata = format!("\"{catalog}\".information_schema");
        match self {
            Self::Begin => Err(Failed),
            Self::Rollback => Ok("ROLLBACK".to_owned()),
            Self::Released => Ok(format!(
                "SELECT CAST('released' AS varchar) AS check_name, CAST(remaining AS varchar) AS items, \
                 CAST(remaining AS varchar) AS matched, CAST('{witness}' AS varchar) AS witness \
                 FROM (SELECT count(*) AS remaining FROM system.runtime.transactions WHERE transaction_id = '{tx}') AS released WHERE {identity}"
            )),
            Self::Attest => {
                // Only totals and matches leave the coordinator. Missing controls,
                // unexpected roles, objects or broader effective grants fail closed.
                let groups = [
                    (
                        "transaction",
                        "system.runtime.transactions".into(),
                        format!("WHERE transaction_id = '{tx}'"),
                        format!("({active}) AND ({identity})"),
                    ),
                    (
                        "catalogs",
                        "system.metadata.catalogs".into(),
                        String::new(),
                        format!(
                            "state = 'OPERATIONAL' AND ((catalog_name = '{catalog}' AND connector_name = 'hive') OR (catalog_name = 'system' AND connector_name = 'system'))"
                        ),
                    ),
                    (
                        "enabled",
                        format!("{metadata}.enabled_roles"),
                        String::new(),
                        "role_name = 'public'".into(),
                    ),
                    (
                        "applicable",
                        format!("{metadata}.applicable_roles"),
                        String::new(),
                        format!(
                            "role_name = 'public' AND grantee = '{user}' AND grantee_type = 'USER' AND is_grantable = 'NO'"
                        ),
                    ),
                    (
                        "grants",
                        format!("{metadata}.table_privileges"),
                        String::new(),
                        format!(
                            "{object} AND grantee_type = 'USER' AND grantee = '{user}' AND privilege_type = 'SELECT' AND is_grantable = 'NO' AND coalesce(with_hierarchy,'NO') = 'NO'"
                        ),
                    ),
                    (
                        "tables",
                        format!("{metadata}.tables"),
                        "WHERE table_schema <> 'information_schema'".into(),
                        format!("{object} AND table_type = 'BASE TABLE'"),
                    ),
                    (
                        "shape",
                        format!("{metadata}.columns"),
                        format!("WHERE {object}"),
                        "ordinal_position BETWEEN 1 AND 32".into(),
                    ),
                ];
                Ok(groups.iter().map(|(label,source,filter,predicate)|format!(
                    "SELECT CAST('{label}' AS varchar) AS check_name, CAST(count(*) AS varchar) AS items, \
                     CAST(count_if({predicate}) AS varchar) AS matched, CAST('{witness}' AS varchar) AS witness \
                     FROM {source} {filter}"
                )).collect::<Vec<_>>().join(" UNION ALL "))
            }
            Self::Columns => Ok(format!(
                "SELECT CAST(ordinal_position AS varchar) AS pos, CAST(column_name AS varchar) AS field_name, \
                 CAST(data_type AS varchar) AS kind, CAST(is_nullable AS varchar) AS nullable_flag, \
                 CAST('{witness}' AS varchar) AS witness FROM {metadata}.columns WHERE {object} \
                 AND ({identity}) AND (SELECT count(*) FROM system.runtime.transactions WHERE {active}) = 1 \
                 ORDER BY ordinal_position LIMIT 33"
            )),
        }
    }
}

pub(super) fn grants(query: Query, t: &Target, witness: Uuid, rows: &[Vec<String>]) -> Result<()> {
    approved(t)?;
    if !matches!(query, Query::Attest | Query::Released) || rows.len() != query.max_rows() {
        return Err(Permissions);
    }
    let mut names = BTreeSet::new();
    let expected = witness.to_string();
    for row in rows {
        let [key, items, matched, seen] = row.as_slice() else {
            return Err(Failed);
        };
        if !names.insert(key) || items != matched || seen != &expected {
            return Err(Permissions);
        }
        let allowed = match (query, key.as_str()) {
            (Query::Released, "released") => items == "0",
            (Query::Attest, "transaction" | "enabled" | "grants" | "tables") => items == "1",
            (Query::Attest, "catalogs") => items == "2",
            (Query::Attest, "applicable") => matches!(items.as_str(), "0" | "1"),
            (Query::Attest, "shape") => items == &t.columns.len().to_string(),
            _ => false,
        };
        if !allowed {
            return Err(Permissions);
        }
    }
    Ok(())
}

pub(super) fn fields(t: &Target, witness: Uuid, rows: Vec<Vec<String>>) -> Result<Vec<Field>> {
    let pin = approved(t)?;
    if rows.len() != pin.columns.len() {
        return Err(Permissions);
    }
    let expected = witness.to_string();
    rows.into_iter()
        .enumerate()
        .map(|(i, row)| {
            let [ordinal, name, kind, nullable, seen]: [String; 5] =
                row.try_into().map_err(|_| Failed)?;
            let position = i + 1;
            let nullable = match nullable.as_str() {
                "YES" => true,
                "NO" => false,
                _ => return Err(Failed),
            };
            if ordinal != position.to_string()
                || seen != expected
                || name != t.columns[i]
                || kind != pin.columns[i].data_type
                || nullable != pin.columns[i].nullable
            {
                return Err(Permissions);
            }
            Ok(Field {
                position,
                name,
                sql_type: kind,
                nullable,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;
