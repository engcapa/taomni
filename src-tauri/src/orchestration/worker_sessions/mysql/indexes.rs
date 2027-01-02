//! One prepared query for the exact, reviewed MySQL index set.
//! Preserve a row for every key part, including unsupported or hidden parts.
//! Those parts produce a NULL instead of disclosing the name or expression.
use super::*;
use crate::orchestration::worker_sessions::indexes::{Index, mysql_supported};

const MAX_PARTS: usize = 16 * 16;

fn statement(columns: usize, indexes: usize, marker: uuid::Uuid) -> Result<String> {
    if !(1..=128).contains(&columns) || !(1..=16).contains(&indexes) {
        return Err(Permissions);
    }
    let permitted = vec!["CAST(? AS BINARY)"; columns].join(",");
    let names = vec!["CAST(? AS BINARY)"; indexes].join(",");
    // Bind the permitted columns first. Do not return DDL, configuration,
    // estimates or values for key parts outside the chosen column grants.
    Ok(format!(
        r#"SELECT s.INDEX_NAME,CAST(s.SEQ_IN_INDEX AS UNSIGNED),
        CAST(s.NON_UNIQUE AS UNSIGNED),
        CASE WHEN s.INDEX_TYPE='BTREE' AND s.IS_VISIBLE='YES'
          AND s.SUB_PART IS NULL AND s.EXPRESSION IS NULL
          AND c.GENERATION_EXPRESSION='' AND c.EXTRA NOT LIKE '%INVISIBLE%'
          AND CAST(c.COLUMN_NAME AS BINARY) IN ({permitted})
          THEN c.COLUMN_NAME ELSE NULL END
      FROM information_schema.STATISTICS s
      INNER JOIN information_schema.TABLES t
        ON t.TABLE_SCHEMA=s.TABLE_SCHEMA AND t.TABLE_NAME=s.TABLE_NAME
      LEFT JOIN information_schema.COLUMNS c
        ON c.TABLE_SCHEMA=s.TABLE_SCHEMA AND c.TABLE_NAME=s.TABLE_NAME
         AND CAST(c.COLUMN_NAME AS BINARY)=CAST(s.COLUMN_NAME AS BINARY)
      WHERE CAST(s.TABLE_SCHEMA AS BINARY)=CAST(? AS BINARY)
        AND CAST(s.TABLE_NAME AS BINARY)=CAST(? AS BINARY)
        AND t.TABLE_TYPE='BASE TABLE' AND t.ENGINE='InnoDB'
        AND CAST(s.INDEX_NAME AS BINARY) IN ({names})
        AND '{marker}'='{marker}'
      ORDER BY CAST(s.INDEX_NAME AS BINARY),s.SEQ_IN_INDEX LIMIT 257"#
    ))
}

struct KeyPart {
    name: String,
    sequence: u64,
    non_unique: u64,
    column: Option<String>,
}

impl KeyPart {
    fn decode(row: MySqlRow) -> Result<Self> {
        if row.len() != 4 {
            return Err(Failed);
        }
        Ok(Self {
            name: row.try_get(0).map_err(|_| Failed)?,
            sequence: row.try_get(1).map_err(|_| Failed)?,
            non_unique: row.try_get(2).map_err(|_| Failed)?,
            column: row.try_get(3).map_err(|_| Failed)?,
        })
    }
}

fn project(target: &Target, parts: Vec<KeyPart>) -> Result<Projection> {
    let expected = target
        .mysql_indexes
        .iter()
        .map(|idx| usize::from(idx.key_parts))
        .sum::<usize>();
    if !mysql_supported(target) || parts.len() != expected || parts.len() > MAX_PARTS {
        return Err(Permissions);
    }
    let mut keys = BTreeMap::new();
    for part in parts {
        let Some(approved) = target
            .mysql_indexes
            .iter()
            .find(|idx| idx.name == part.name)
        else {
            return Err(Permissions);
        };
        let Some(column) = part.column else {
            return Err(Permissions);
        };
        let (flag, columns) = keys
            .entry(part.name)
            .or_insert_with(|| (part.non_unique, Vec::new()));
        if *flag != part.non_unique
            || part.non_unique > 1
            || part.sequence != columns.len() as u64 + 1
            || part.sequence > u64::from(approved.key_parts)
            || !target.columns.contains(&column)
        {
            return Err(Permissions);
        }
        columns.push(column);
    }
    let mut result = Vec::with_capacity(target.mysql_indexes.len());
    for (ordinal, index) in target.mysql_indexes.iter().enumerate() {
        let (flag, columns) = keys.remove(&index.name).ok_or(Permissions)?;
        result.push(Index::btree(
            target,
            ordinal,
            index.name.clone(),
            i16::from(index.key_parts),
            columns,
            flag == 0,
            index.name == "PRIMARY",
        )?);
    }
    Ok(Projection::Indexes(result))
}

pub(super) async fn inspect(
    conn: &mut MySqlConnection,
    review: &Review,
    identity: &Identity,
    target: &Target,
    stop: &CancellationToken,
) -> Result<Projection> {
    if !mysql_supported(target) || !target.indexes.is_empty() {
        return Err(Permissions);
    }
    let marker = uuid::Uuid::new_v4();
    let sql = statement(target.columns.len(), target.mysql_indexes.len(), marker)?;
    let mut statement = query(AssertSqlSafe(sql));
    for value in &target.columns {
        statement = statement.bind(value);
    }
    statement = statement.bind(&target.database).bind(&target.table);
    for index in &target.mysql_indexes {
        statement = statement.bind(&index.name);
    }
    let rows = read_query(
        review,
        identity,
        stop,
        marker,
        statement.fetch_all(&mut *conn),
    )
    .await?;
    if stop.is_cancelled() {
        return Err(Revoked);
    }
    let result = project(
        target,
        rows.into_iter()
            .map(KeyPart::decode)
            .collect::<Result<_>>()?,
    )?;
    // Read the grants again on exactly the same connection without changing
    // its transaction settings. A new login or changed role invalidates it.
    let after = tokio::select! {
        biased;
        _=stop.cancelled()=>return Err(Revoked),
        value=timeout(Duration::from_secs(4),identity::verify(conn,review,Phase::Read))=>value.map_err(|_|Unconfirmed)??,
    };
    if identity != &after || stop.is_cancelled() {
        return Err(Revoked);
    }
    Ok(result)
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
