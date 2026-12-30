//! Query text is assembled from a closed set of statements. Identifiers are
//! registered lower-case ASCII and appear only in string literals. All
//! projections are bounded, metadata only and local to one server.
use super::{Failure, Field, Target, approved};
use Failure::{Permissions, Unconfirmed};
use serde::Deserialize;
use uuid::Uuid;
type Result<T> = std::result::Result<T, Failure>;

#[derive(Clone, Copy)]
pub(super) enum Query {
    Grants,
    Columns,
    Kill(Uuid),
    #[cfg(test)]
    Delay,
}
impl Query {
    pub(super) fn command(self, t: &Target) -> Result<String> {
        let pin = approved(t)?;
        let sql = match self {
            #[cfg(test)]
            Self::Delay => "SELECT sleep(2) FORMAT JSONCompactEachRow".to_owned(),
            Self::Grants => "SHOW GRANTS FORMAT JSONCompactEachRow".to_owned(),
            Self::Columns => format!(
                r#"SELECT
  queryID(), initialQueryID(), version(), toString(serverUUID()), currentUser(), currentDatabase(),
  toString(toUInt8(
      (currentProfiles() = ['{profile}'] OR arraySort(currentProfiles()) = ['default','{profile}'])
      AND empty(currentRoles()) AND empty(enabledRoles())
      AND getSetting('readonly') = 1 AND getSetting('allow_ddl') = 0
      AND getSetting('use_query_cache') = 0
      AND toFloat64OrZero(toString(getSetting('max_execution_time'))) > 0 AND toFloat64OrZero(toString(getSetting('max_execution_time'))) <= 3
      AND toUInt64OrZero(toString(getSetting('max_result_rows'))) BETWEEN 33 AND 256
      AND toUInt64OrZero(toString(getSetting('max_result_bytes'))) BETWEEN 32768 AND 131072
      AND toUInt64OrZero(toString(getSetting('max_memory_usage'))) BETWEEN 1048576 AND 268435456
      AND toUInt64OrZero(toString(getSetting('max_threads'))) BETWEEN 1 AND 4
      AND getSetting('timeout_overflow_mode') = 'throw'
      AND getSetting('result_overflow_mode') = 'throw'
  )),
  (SELECT toString(uuid) FROM system.databases WHERE name = '{database}' AND engine = 'Atomic'),
  (SELECT concat(toString(uuid), ':', toString(toUnixTimestamp(metadata_modification_time)))
     FROM system.tables WHERE database = '{database}' AND name = '{table}'
       AND is_temporary = 0 AND engine = 'MergeTree'),
  toString(position), name, type, default_kind
FROM system.columns WHERE database = '{database}' AND table = '{table}'
ORDER BY position LIMIT 33 FORMAT JSONCompactEachRow"#,
                database = t.database,
                table = t.table,
                profile = pin.reader_profile
            ),
            Self::Kill(id) => format!("KILL QUERY WHERE query_id = '{id}' SYNC FORMAT JSONEachRow"),
        };
        Ok(sql)
    }
    pub(super) fn is_stop(self) -> bool {
        matches!(self, Self::Kill(_))
    }
}

fn lines(bytes: &[u8], count: usize) -> Result<Vec<&[u8]>> {
    // A missing terminal newline, extra error text or silent truncation
    // cannot be treated as a completed, empty or partial projection.
    let body = bytes.strip_suffix(b"\n").ok_or(Permissions)?;
    let rows = body
        .split(|b| *b == b'\n')
        .take(count + 1)
        .collect::<Vec<_>>();
    if rows.len() != count || rows.iter().any(|v| v.is_empty() || v.len() > 8192) {
        return Err(Permissions);
    }
    Ok(rows)
}

pub(super) fn grants(bytes: &[u8], t: &Target) -> Result<()> {
    approved(t)?;
    let [value]: [String; 1] =
        serde_json::from_slice(lines(bytes, 1)?[0]).map_err(|_| Permissions)?;
    // SHOW GRANTS omits implicit system rights. Reject every other
    // explicit privilege, role, grant option, wildcard and partial revoke.
    let expected = format!(
        "GRANT SHOW COLUMNS ON {}.{} TO {}",
        t.database, t.table, t.principal
    );
    let quoted = format!(
        "GRANT SHOW COLUMNS ON `{}`.`{}` TO `{}`",
        t.database, t.table, t.principal
    );
    if value != expected && value != quoted {
        return Err(Permissions);
    }
    Ok(())
}
pub(super) fn fields(bytes: &[u8], id: Uuid, t: &Target) -> Result<Vec<Field>> {
    let pin = approved(t)?;
    let id = id.to_string();
    let relation = format!("{}:{}", pin.table_uuid, pin.metadata_version);
    lines(bytes, t.columns.len())?
        .into_iter()
        .enumerate()
        .map(|(i, row)| {
            let [
                query,
                initial,
                release,
                server,
                principal,
                database,
                allowed,
                db,
                table,
                position,
                name,
                sql_type,
                kind,
            ]: [String; 13] = serde_json::from_slice(row).map_err(|_| Permissions)?;
            if query != id
                || initial != id
                || release != pin.release
                || server != pin.server_uuid
                || principal != t.principal
                || database != t.database
                || allowed != "1"
                || db != pin.database_uuid
                || table != relation
                || position != (i + 1).to_string()
                || name != t.columns[i]
                || sql_type != pin.column_types[i]
                || !kind.is_empty()
            {
                return Err(Permissions);
            }
            Ok(Field {
                name,
                position: i + 1,
                sql_type,
            })
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stopped {
    kill_status: String,
    query_id: String,
    user: String,
    query: String,
}
pub(super) fn stopped(bytes: &[u8], id: Uuid, t: &Target, original: Query) -> Result<()> {
    if original.is_stop() {
        return Err(Unconfirmed);
    }
    let row = lines(bytes, 1).map_err(|_| Unconfirmed)?[0];
    let result: Stopped = serde_json::from_slice(row).map_err(|_| Unconfirmed)?;
    if result.kill_status != "finished"
        || result.query_id != id.to_string()
        || result.user != t.principal
        || result.query != original.command(t).map_err(|_| Unconfirmed)?
    {
        return Err(Unconfirmed);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn target() -> Target {
        serde_json::from_value(super::super::example()).unwrap()
    }
    fn lines_of(rows: &[serde_json::Value]) -> Vec<u8> {
        rows.iter()
            .map(|s| format!("{s}\n"))
            .collect::<String>()
            .into_bytes()
    }
    #[test]
    fn r1086_clickhouse_only_direct_show_columns_for_the_enrolled_relation_passes() {
        let t = target();
        let expected = "GRANT SHOW COLUMNS ON geometry.shapes TO ch_reader";
        let line = |s: &str| lines_of(&[json!([s])]);
        assert!(grants(&line(expected), &t).is_ok());
        let quoted = expected
            .replace("geometry", "<geometry>")
            .replace("shapes", "<shapes>")
            .replace("ch_reader", "<ch_reader>")
            .replace(['<', '>'], "\u{60}");
        assert!(grants(&line(&quoted), &t).is_ok());
        for other in [
            "GRANT ALL ON *.* TO ch_reader",
            "GRANT SHOW COLUMNS ON geometry.* TO ch_reader",
            "GRANT SELECT ON geometry.shapes TO ch_reader",
            "GRANT SHOW COLUMNS ON geometry.shapes TO ch_other",
            "GRANT SHOW COLUMNS ON geometry.shapes TO ch_reader WITH GRANT OPTION",
            "GRANT custom_role TO ch_reader",
            "GRANT SHOW COLUMNS ON system.shapes TO ch_reader",
            "GRANT SHOW COLUMNS ON geometry.shapes TO ch_reader;",
        ] {
            assert!(grants(&line(other), &t).is_err());
            assert!(grants(&[line(expected), line(other)].concat(), &t).is_err());
        }
        assert!(grants(&[line(expected), line(expected)].concat(), &t).is_err());
    }
    #[test]
    fn r1086_clickhouse_no_path_or_raw_ddl_business_values_comments_or_remote_sources() {
        let mut t = target();
        assert_eq!(
            Query::Grants.command(&t).unwrap(),
            "SHOW GRANTS FORMAT JSONCompactEachRow"
        );
        let sql = Query::Columns.command(&t).unwrap();
        for required in [
            "FROM system.databases",
            "FROM system.tables",
            "FROM system.columns",
            "'MergeTree'",
            "'Atomic'",
            "serverUUID()",
            "currentProfiles()",
            "empty(currentRoles())",
            "empty(enabledRoles())",
            "getSetting('readonly') = 1",
            "getSetting('allow_ddl') = 0",
            "LIMIT 33",
            "ORDER BY position",
        ] {
            assert!(sql.contains(required), "{required}");
        }
        for forbidden in [
            "FROM geometry",
            "FROM 'geometry'",
            "SELECT *",
            "create_table_query",
            "comment",
            "default_expression",
            "remote(",
            "url(",
            ";",
            " SETTINGS ",
            "SET ROLE",
            " ON CLUSTER ",
        ] {
            assert!(!sql.contains(forbidden), "{forbidden}");
        }
        t.table = "a' OR 1=1".into();
        assert!(Query::Columns.command(&t).is_err());
    }
    #[test]
    fn r1086_clickhouse_each_row_must_match_both_queries_delivery_order_and_exact_type() {
        let t = target();
        let p = approved(&t).unwrap();
        let id = Uuid::new_v4();
        let rows = (0..2)
            .map(|i| {
                json!([
                    id.to_string(),
                    id.to_string(),
                    p.release,
                    p.server_uuid,
                    t.principal,
                    t.database,
                    "1",
                    p.database_uuid,
                    format!("{}:{}", p.table_uuid, p.metadata_version),
                    (i + 1).to_string(),
                    t.columns[i],
                    p.column_types[i],
                    ""
                ])
            })
            .collect::<Vec<_>>();
        let data = lines_of(&rows);
        assert_eq!(fields(&data, id, &t).unwrap().len(), 2);
        assert!(fields(&data, Uuid::new_v4(), &t).is_err());
        for i in 0..13 {
            let mut copy = rows.clone();
            copy[1][i] = json!("changed");
            assert!(fields(&lines_of(&copy), id, &t).is_err(), "{i}");
        }
        for variant in [
            lines_of(&rows[..1]),
            lines_of(&[rows[0].clone(), rows[0].clone()]),
            lines_of(&[rows[1].clone(), rows[0].clone()]),
            data[..data.len() - 1].to_vec(),
            [data.as_slice(), b"Code: 123\n"].concat(),
        ] {
            assert!(fields(&variant, id, &t).is_err());
        }
    }
    #[test]
    fn r1086_clickhouse_only_exact_finished_query_identity_can_prove_remote_stop() {
        let t = target();
        let id = Uuid::new_v4();
        let proof = json!({"kill_status":"finished","user":t.principal,"query_id":id.to_string(),"query":Query::Columns.command(&t).unwrap()});
        let ok = |v: &[u8]| stopped(v, id, &t, Query::Columns).is_ok();
        let exact = lines_of(std::slice::from_ref(&proof));
        assert!(ok(&exact));
        assert!(!ok(b""));
        assert!(!ok(&[exact.clone(), exact].concat()));
        for (key, value) in [
            ("kill_status", "waiting"),
            ("kill_status", "cant_cancel"),
            ("user", "ch_other"),
            ("query_id", "old"),
            ("query", "SHOW GRANTS FORMAT JSONCompactEachRow"),
            ("tag", "not permitted"),
        ] {
            let mut changed = proof.clone();
            changed[key] = json!(value);
            assert!(!ok(&lines_of(&[changed])));
        }
        assert_eq!(
            Query::Kill(id).command(&t).unwrap(),
            format!("KILL QUERY WHERE query_id = '{id}' SYNC FORMAT JSONEachRow")
        );
        assert!(stopped(&lines_of(&[proof]), id, &t, Query::Kill(id)).is_err());
    }
}
