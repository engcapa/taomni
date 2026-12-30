//! Bounded Hive metadata, parameterized only by the reviewed product's constant predicates.
//! Every interpolated name is validated by the caller's registration and again for each statement.
use super::{Failure, catalog::Target};
use Failure::{Failed, Permissions};
use std::collections::BTreeSet;
use uuid::Uuid;
type Result<T> = std::result::Result<T, Failure>;
pub(super) struct Proof {
    pub identity: String,
    pub catalogs: String,
    pub nodes: Option<String>,
}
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
}
pub(super) fn command(
    query: Query,
    proof: Proof,
    t: &Target,
    tx: Option<Uuid>,
    witness: Uuid,
) -> Result<String> {
    if witness.is_nil() || tx.is_some_and(|u| u.is_nil()) {
        return Err(Failed);
    }
    if query == Query::Begin {
        return tx
            .is_none()
            .then(|| "START TRANSACTION READ ONLY".to_owned())
            .ok_or(Failed);
    }
    let tx = tx.ok_or(Failed)?;
    let (user, catalog, schema, table) = (&t.principal, &t.database, &t.schema, &t.table);
    let identity = proof.identity;
    let transact = proof
        .nodes
        .as_ref()
        .map_or_else(|| identity.clone(), |_| format!("current_user = '{user}'"));
    let active = format!(
        "transaction_id = '{tx}' AND read_only AND NOT auto_commit_context AND written_catalog IS NULL"
    );
    let object = format!(
        "table_catalog = '{catalog}' AND table_schema = '{schema}' AND table_name = '{table}'"
    );
    let metadata = format!("\"{catalog}\".information_schema");
    match query {
        Query::Begin => Err(Failed),
        Query::Rollback => Ok("ROLLBACK".to_owned()),
        Query::Released => Ok(format!(
            "SELECT CAST('released' AS varchar) AS check_name, CAST(remaining AS varchar) AS items, \
                 CAST(remaining AS varchar) AS matched, CAST('{witness}' AS varchar) AS witness \
                 FROM (SELECT count(*) AS remaining FROM system.runtime.transactions WHERE transaction_id = '{tx}') AS released WHERE {identity}"
        )),
        Query::Attest => {
            // Only totals and matches leave the coordinator. Missing controls,
            // unexpected roles, objects or broader effective grants fail closed.
            let mut groups = vec![
                (
                    "transaction",
                    "system.runtime.transactions".into(),
                    format!("WHERE transaction_id = '{tx}'"),
                    format!("({active}) AND ({transact})"),
                ),
                (
                    "catalogs",
                    "system.metadata.catalogs".into(),
                    String::new(),
                    proof.catalogs,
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
            if let Some(check) = proof.nodes {
                groups.push(("nodes", "system.runtime.nodes".into(), String::new(), check));
            }
            Ok(groups.iter().map(|(label,source,filter,predicate)|format!(
                    "SELECT CAST('{label}' AS varchar) AS check_name, CAST(count(*) AS varchar) AS items, \
                     CAST(count_if({predicate}) AS varchar) AS matched, CAST('{witness}' AS varchar) AS witness \
                     FROM {source} {filter}"
                )).collect::<Vec<_>>().join(" UNION ALL "))
        }
        Query::Columns => Ok(format!(
            "SELECT CAST(ordinal_position AS varchar) AS pos, CAST(column_name AS varchar) AS field_name, \
                 CAST(data_type AS varchar) AS kind, CAST(is_nullable AS varchar) AS nullable_flag, \
                 CAST('{witness}' AS varchar) AS witness FROM {metadata}.columns WHERE {object} \
                 AND ({identity}) AND (SELECT count(*) FROM system.runtime.transactions WHERE {active}) = 1 \
                 ORDER BY ordinal_position LIMIT 33"
        )),
    }
}
pub(super) fn grants(
    require_node: bool,
    query: Query,
    t: &Target,
    witness: Uuid,
    rows: &[Vec<String>],
) -> Result<()> {
    if !matches!(query, Query::Attest | Query::Released)
        || rows.len() != query.max_rows() + usize::from(require_node && query == Query::Attest)
    {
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
            (Query::Attest, "nodes") if require_node => items == "1",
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
