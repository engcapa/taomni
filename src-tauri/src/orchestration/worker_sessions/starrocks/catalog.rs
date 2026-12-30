//! StarRocks 4.1.0 emits one JSON object for SHOW and framed NDJSON for
//! SELECT. Both require their own complete, counted trailer. HTTP 200 by
//! itself is not a successful result.
use super::{Failure, Field, Target, approved};
use Failure::{Permissions, Unconfirmed};
use serde::{Deserialize, Deserializer};
type Result<T> = std::result::Result<T, Failure>;

#[derive(Clone, Copy)]
pub(super) enum Query {
    Reader,
    Public,
    Columns,
    #[cfg(test)]
    Delay,
}
impl Query {
    pub(super) fn command(self, t: &Target) -> Result<String> {
        approved(t)?;
        Ok(match self {
            Self::Reader => "SHOW GRANTS;".to_owned(),
            Self::Public => "SHOW GRANTS FOR ROLE public;".to_owned(),
            // The two substituted literals have already passed the closed
            // ASCII identifier grammar. A selected table is never a FROM.
            Self::Columns => format!(
                r#"SELECT
 current_version() AS sr_release, current_user() AS sr_user,
 current_role() AS sr_role, current_group() AS sr_group,
 catalog() AS sr_catalog, database() AS sr_database,
 CAST(connection_id() AS VARCHAR) AS sr_connection,
 CAST(IF(@@session.query_timeout=3 AND @@session.query_mem_limit=134217728
   AND @@session.sql_select_limit=33 AND @@session.enable_query_cache=FALSE,1,0) AS VARCHAR) AS sr_limits,
 f.TABLE_SCHEMA AS sr_schema, f.TABLE_NAME AS sr_table,
 CAST(f.TABLE_ID AS VARCHAR) AS sr_id, f.TABLE_ENGINE AS sr_engine, f.TABLE_MODEL AS sr_model,
 c.TABLE_SCHEMA AS sr_column_schema, c.TABLE_NAME AS sr_column_table,
 CAST(c.ORDINAL_POSITION AS VARCHAR) AS sr_ordinal, c.COLUMN_NAME AS sr_column,
 LOWER(c.DATA_TYPE) AS sr_type, c.IS_NULLABLE AS sr_nullable
FROM information_schema.tables_config f
JOIN information_schema.columns c ON f.TABLE_SCHEMA=c.TABLE_SCHEMA AND f.TABLE_NAME=c.TABLE_NAME
WHERE f.TABLE_SCHEMA='{db}' AND f.TABLE_NAME='{table}'
ORDER BY c.ORDINAL_POSITION LIMIT 33;"#,
                db = t.database,
                table = t.table
            ),
            #[cfg(test)]
            Self::Delay => "SELECT sleep(2);".to_owned(),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Attribute {
    name: String,
    #[serde(rename = "type")]
    kind: String,
}
fn metadata(actual: &[Attribute], names: &[&str]) -> Result<()> {
    if actual.len() != names.len()
        || !actual.iter().zip(names).all(|(a, n)| {
            let kind = a.kind.to_ascii_lowercase();
            a.name.as_str() == *n
                && (kind == "varchar"
                    || kind
                        .strip_prefix("varchar(")
                        .and_then(|x| x.strip_suffix(')'))
                        .is_some_and(|n| {
                            n.parse::<u32>().is_ok_and(|i| i > 0 && i.to_string() == n)
                        }))
        })
    {
        return Err(Permissions);
    }
    Ok(())
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Statistics {
    scan_rows: u64,
    scan_bytes: u64,
    return_rows: u64,
}
impl Statistics {
    fn complete(&self, count: usize) -> Result<()> {
        if self.return_rows != count as u64
            || self.scan_rows > 100_000
            || self.scan_bytes > 16 * 1024 * 1024
        {
            return Err(Unconfirmed);
        }
        Ok(())
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grants {
    meta: Vec<Attribute>,
    data: Vec<Privilege>,
    statistics: Statistics,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct Privilege {
    user_identity: String,
    // Missing Catalog must be rejected. The explicit role assignment
    // has JSON null. An omitted field is not equivalent.
    #[serde(deserialize_with = "catalog")]
    catalog: Option<String>,
    grants: String,
}
fn catalog<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<String>, D::Error> {
    Option::deserialize(d)
}

fn identity(t: &Target) -> Result<String> {
    Ok(format!("'{}'@'{}'", t.principal, approved(t)?.reader_host))
}
pub(super) fn grants(bytes: &[u8], t: &Target, query: Query) -> Result<()> {
    let rights: Grants = serde_json::from_slice(bytes).map_err(|_| Unconfirmed)?;
    metadata(&rights.meta, &["UserIdentity", "Catalog", "Grants"])?;
    rights.statistics.complete(rights.data.len())?;
    let user = identity(t)?;
    // Explicit DEFAULT ROLE public at account creation allows checking
    // its grant list without letting this account grant anything. Implicit
    // membership alone cannot establish the same proof.
    let permitted = match (query, rights.data.as_slice()) {
        (Query::Reader, [role, table]) => {
            role.user_identity == user
                && role.catalog.is_none()
                && role.grants == format!("GRANT 'public' TO {user}")
                && table.user_identity == user
                && table.catalog.as_deref() == Some("default_catalog")
                && table.grants
                    == format!(
                        "GRANT SELECT ON TABLE {}.{} TO USER {user}",
                        t.database, t.table
                    )
        }
        (Query::Public, [system]) => {
            system.user_identity == "public"
                && system.catalog.as_deref() == Some("default_catalog")
                && system.grants
                    == "GRANT SELECT ON ALL TABLES IN DATABASE information_schema TO ROLE 'public'"
        }
        _ => false,
    };
    if !permitted || rights.statistics.scan_rows != 0 || rights.statistics.scan_bytes != 0 {
        return Err(Permissions);
    }
    Ok(())
}

const HEADERS: [&str; 19] = [
    "sr_release",
    "sr_user",
    "sr_role",
    "sr_group",
    "sr_catalog",
    "sr_database",
    "sr_connection",
    "sr_limits",
    "sr_schema",
    "sr_table",
    "sr_id",
    "sr_engine",
    "sr_model",
    "sr_column_schema",
    "sr_column_table",
    "sr_ordinal",
    "sr_column",
    "sr_type",
    "sr_nullable",
];
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Connection {
    connection_id: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Meta {
    meta: Vec<Attribute>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    data: [String; 19],
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct End {
    statistics: Statistics,
}

pub(super) fn fields(bytes: &[u8], t: &Target) -> Result<Vec<Field>> {
    let pin = approved(t)?;
    let count = t.columns.len();
    let lines: Vec<_> = bytes
        .strip_suffix(b"\n")
        .unwrap_or(bytes)
        .split(|&b| b == b'\n')
        .take(count + 4)
        .collect();
    if lines.len() != count + 3
        || lines
            .iter()
            .any(|line| line.is_empty() || line.len() > 8192)
    {
        return Err(Unconfirmed);
    }
    let start: Connection = serde_json::from_slice(lines[0]).map_err(|_| Unconfirmed)?;
    let meta: Meta = serde_json::from_slice(lines[1]).map_err(|_| Unconfirmed)?;
    metadata(&meta.meta, &HEADERS)?;
    let end: End = serde_json::from_slice(lines[count + 2]).map_err(|_| Unconfirmed)?;
    end.statistics.complete(count)?;
    let user = identity(t)?;
    let connection = start.connection_id.to_string();
    lines[2..count + 2]
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let row: Row = serde_json::from_slice(line).map_err(|_| Unconfirmed)?;
            let ordinal = (i + 1).to_string();
            let shape = &pin.columns[i];
            let expected: [&str; 19] = [
                &pin.release,
                &user,
                "public",
                "NONE",
                "default_catalog",
                &t.database,
                &connection,
                "1",
                &t.database,
                &t.table,
                &pin.table_id,
                "OLAP",
                "DUP_KEYS",
                &t.database,
                &t.table,
                &ordinal,
                &t.columns[i],
                &shape.data_type,
                if shape.nullable { "YES" } else { "NO" },
            ];
            if !row.data.iter().map(String::as_str).eq(expected) {
                return Err(Permissions);
            }
            Ok(Field {
                name: row.data[16].clone(),
                position: i + 1,
                sql_type: row.data[17].clone(),
                nullable: row.data[18] == "YES",
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;
