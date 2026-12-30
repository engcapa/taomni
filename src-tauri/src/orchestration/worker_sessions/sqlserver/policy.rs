//! The only two permitted statement shapes. No identifier appears after
//! FROM except a system view, a permissions function or fixed VALUES data.
use super::{Failure, Field, Target, approved};
use Failure::{Permissions, Unconfirmed};
use uuid::Uuid;
type Result<T> = std::result::Result<T, Failure>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Check {
    Authority,
    Columns,
}
pub(super) struct Statement {
    pub sql: String,
    pub names: &'static [&'static str],
    pub limit: usize,
    check: Check,
    witness: Uuid,
}
impl Statement {
    pub fn build(t: &Target, check: Check, witness: Uuid) -> Result<Self> {
        let pin = approved(t)?;
        if witness.is_nil() {
            return Err(Permissions);
        }
        // Only allowlisted ASCII names, canonical numbers, timestamps, UUIDs
        // and hashes cross this boundary. A worker cannot submit a statement.
        let who = &t.principal;
        let db = &t.database;
        let schema = &t.schema;
        let object = pin.object_id;
        let table = &t.table;
        let session = format!(
            r#"
        @@TRANCOUNT=0 AND XACT_STATE()=0 AND (@@OPTIONS & 2)=0
        AND CONVERT(nvarchar(128),SERVERPROPERTY('ServerName')) COLLATE Latin1_General_100_BIN2=N'{server}'
        AND CONVERT(nvarchar(128),SERVERPROPERTY('ProductVersion'))=N'{release}'
        AND CONVERT(nvarchar(128),SERVERPROPERTY('Edition'))=N'Developer Edition (64-bit)'
        AND SERVERPROPERTY('InstanceName') IS NULL AND CONVERT(int,SERVERPROPERTY('EngineEdition'))=3
        AND CONVERT(int,SERVERPROPERTY('IsClustered'))=0 AND CONVERT(int,SERVERPROPERTY('IsHadrEnabled'))=0
        AND DB_ID()={dbid} AND DB_NAME() COLLATE Latin1_General_100_BIN2=N'{db}'
        AND CONVERT(nvarchar(128),DATABASEPROPERTYEX(DB_NAME(),'Updateability'))=N'READ_ONLY'
        AND ORIGINAL_LOGIN() COLLATE Latin1_General_100_BIN2=N'{who}'
        AND SUSER_SNAME() COLLATE Latin1_General_100_BIN2=N'{who}'
        AND USER_NAME() COLLATE Latin1_General_100_BIN2=N'{who}'
        AND SESSION_USER COLLATE Latin1_General_100_BIN2=N'{who}'
        AND LOWER(CONVERT(varchar(64),HASHBYTES('SHA2_256',SUSER_SID()),2))='{sid}'
        AND EXISTS(SELECT 1 FROM sys.databases WHERE database_id=DB_ID()
            AND service_broker_guid=CONVERT(uniqueidentifier,'{broker}')
            AND is_read_only=1 AND state=0 AND source_database_id IS NULL
            AND is_trustworthy_on=0 AND is_db_chaining_on=0 AND owner_sid<>SUSER_SID())
        "#,
            server = pin.server_name,
            release = pin.release,
            dbid = pin.database_id,
            sid = pin.login_sid_sha256,
            broker = pin.broker_guid
        );
        let original = format!(
            r#"
        OBJECT_ID(N'{schema}.{table}',N'U')={object}
        AND EXISTS(SELECT 1 FROM sys.tables AS t INNER JOIN sys.schemas AS s ON t.schema_id=s.schema_id
            WHERE t.object_id={object} AND t.is_ms_shipped=0
            AND s.name COLLATE Latin1_General_100_BIN2=N'{schema}' AND s.principal_id<>USER_ID()
            AND t.name COLLATE Latin1_General_100_BIN2=N'{table}' AND t.principal_id IS NULL
            AND CONVERT(char(23),t.create_date,121)='{created}' AND CONVERT(char(23),t.modify_date,121)='{changed}'
            AND t.temporal_type=0 AND t.ledger_type=0 AND t.is_external=0 AND t.is_filetable=0
            AND t.is_replicated=0 AND t.is_memory_optimized=0 AND t.is_node=0 AND t.is_edge=0)
        AND (SELECT COUNT_BIG(*) FROM sys.columns WHERE object_id={object})={total}
        "#,
            created = pin.created_at,
            changed = pin.modified_at,
            total = t.columns.len()
        );
        let session_id = "CONVERT(nvarchar(128),@@SPID) AS session_id";
        let nonce = format!("CONVERT(nvarchar(128),N'{witness}') AS witness");
        match check {
            Check::Authority => {
                let identity = format!(
                    r#"
            EXISTS(SELECT 1 FROM sys.server_principals WHERE sid=SUSER_SID()
                AND type='S' AND is_disabled=0 AND default_database_name COLLATE Latin1_General_100_BIN2=N'{db}')
            AND EXISTS(SELECT 1 FROM sys.database_principals WHERE sid=SUSER_SID()
                AND principal_id=USER_ID() AND type='S' AND authentication_type=1)
            AND (SELECT COUNT_BIG(*) FROM sys.login_token)=2
            AND EXISTS(SELECT 1 FROM sys.login_token WHERE type=N'SQL LOGIN' AND sid=SUSER_SID() AND [usage]=N'GRANT OR DENY')
            AND EXISTS(SELECT 1 FROM sys.login_token WHERE type=N'SERVER ROLE' AND name=N'public' AND [usage]=N'GRANT OR DENY')
            AND (SELECT COUNT_BIG(*) FROM sys.user_token)=2
            AND EXISTS(SELECT 1 FROM sys.user_token WHERE type=N'SQL USER' AND sid=SUSER_SID() AND [usage]=N'GRANT OR DENY')
            AND EXISTS(SELECT 1 FROM sys.user_token WHERE type=N'DATABASE ROLE' AND name=N'public' AND [usage]=N'GRANT OR DENY')
            "#
                );
                // The isolated installation retains public VIEW ANY DATABASE so
                // that we can require exactly one visible non-system database.
                let permissions = format!(
                    r#"
            HAS_PERMS_BY_NAME(NULL,NULL,'CONNECT SQL')=1
            AND HAS_PERMS_BY_NAME(NULL,NULL,'VIEW ANY DATABASE')=1
            AND NOT EXISTS(SELECT 1 FROM sys.fn_my_permissions(NULL,'SERVER')
                WHERE permission_name NOT IN(N'CONNECT SQL',N'VIEW ANY DATABASE'))
            AND (SELECT COUNT_BIG(*) FROM sys.databases WHERE database_id>4)=1
            AND HAS_PERMS_BY_NAME(DB_NAME(),'DATABASE','CONNECT')=1
            AND NOT EXISTS(SELECT 1 FROM sys.fn_my_permissions(NULL,'DATABASE')
                WHERE permission_name NOT IN(N'CONNECT',N'VIEW ANY COLUMN MASTER KEY DEFINITION',N'VIEW ANY COLUMN ENCRYPTION KEY DEFINITION'))
            AND (SELECT COUNT_BIG(*) FROM sys.objects WHERE is_ms_shipped=0 AND parent_object_id=0)=1
            AND HAS_PERMS_BY_NAME(N'{schema}.{table}','OBJECT','VIEW DEFINITION')=1
            AND HAS_PERMS_BY_NAME(N'{schema}.{table}','OBJECT','SELECT')=0
            AND NOT EXISTS(SELECT 1 FROM sys.fn_my_permissions(N'{schema}.{table}','OBJECT')
                WHERE permission_name NOT IN(N'VIEW DEFINITION',N'VIEW SECURITY DEFINITION',N'VIEW PERFORMANCE DEFINITION'))
            AND EXISTS(SELECT 1 FROM sys.database_permissions WHERE grantee_principal_id=USER_ID()
                AND class=1 AND major_id={object} AND minor_id=0 AND state='G' AND permission_name=N'VIEW DEFINITION')
            AND NOT EXISTS(SELECT 1 FROM sys.database_permissions WHERE grantee_principal_id=USER_ID() AND state<>'D'
                AND NOT(state='G' AND minor_id=0 AND ((class=0 AND permission_name=N'CONNECT')
                  OR (class=1 AND major_id={object} AND permission_name=N'VIEW DEFINITION'))))
            AND NOT EXISTS(SELECT 1 FROM sys.database_permissions WHERE grantee_principal_id=DATABASE_PRINCIPAL_ID(N'public')
                AND class=1 AND major_id={object} AND state IN('G','W'))
            AND NOT EXISTS(SELECT 1 FROM sys.fn_my_permissions(N'{schema}','SCHEMA'))
           "#
                );
                let sql = format!(
                    r#"SELECT {session_id},{nonce},
              CONVERT(nvarchar(128),CASE WHEN {session} THEN N'1' ELSE N'0' END) AS identity_ok,
              CONVERT(nvarchar(128),CASE WHEN {identity} THEN N'1' ELSE N'0' END) AS roles_ok,
              CONVERT(nvarchar(128),CASE WHEN {permissions} THEN N'1' ELSE N'0' END) AS grants_ok,
              CONVERT(nvarchar(128),CASE WHEN {original} THEN N'1' ELSE N'0' END) AS object_ok"#
                );
                Ok(Self {
                    sql,
                    names: &[
                        "session_id",
                        "witness",
                        "identity_ok",
                        "roles_ok",
                        "grants_ok",
                        "object_ok",
                    ],
                    limit: 1,
                    check,
                    witness,
                })
            }
            Check::Columns => {
                // Match all actual rows to the full approved list in the server.
                // Never send an unexpected column name back to the client.
                let approved = t
                    .columns
                    .iter()
                    .zip(&pin.columns)
                    .enumerate()
                    .map(|(i, (name, shape))| {
                        format!(
                            "({},N'{}',N'{}',{},{})",
                            i + 1,
                            name,
                            shape.data_type,
                            shape.max_bytes,
                            u8::from(shape.nullable)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                let sql = format!(
                    r#"SELECT TOP (33) {session_id},{nonce},
                CONVERT(nvarchar(128),c.column_id) AS ordinal,
                CONVERT(nvarchar(128),c.name) AS field_name,
                CONVERT(nvarchar(128),TYPE_NAME(c.system_type_id)) AS sql_type,
                CONVERT(nvarchar(128),c.max_length) AS max_bytes,
                CONVERT(nvarchar(128),c.is_nullable) AS nullable_flag
              FROM sys.columns AS c
              INNER JOIN (VALUES {approved}) AS v(pos,expected_name,kind,bytes_expected,nullable_expected)
               ON c.column_id=v.pos AND c.name COLLATE Latin1_General_100_BIN2=v.expected_name
               AND TYPE_NAME(c.system_type_id) COLLATE Latin1_General_100_BIN2=v.kind
               AND c.max_length=v.bytes_expected AND c.is_nullable=v.nullable_expected
              WHERE c.object_id={object} AND c.user_type_id=c.system_type_id
               AND c.is_computed=0 AND c.is_hidden=0 AND c.is_masked=0 AND c.is_sparse=0
               AND c.is_filestream=0 AND c.is_column_set=0 AND c.generated_always_type=0
               AND c.encryption_type IS NULL AND c.is_dropped_ledger_column=0
               AND c.default_object_id=0 AND c.rule_object_id=0
               AND ({session}) AND ({original})
              ORDER BY c.column_id"#
                );
                Ok(Self {
                    sql,
                    names: &[
                        "session_id",
                        "witness",
                        "ordinal",
                        "field_name",
                        "sql_type",
                        "max_bytes",
                        "nullable_flag",
                    ],
                    limit: t.columns.len(),
                    check,
                    witness,
                })
            }
        }
    }

    pub fn verify(
        &self,
        t: &Target,
        rows: Vec<Vec<String>>,
        session: &mut Option<u16>,
    ) -> Result<Vec<Field>> {
        let pin = approved(t)?;
        if self.limit != rows.len() {
            return Err(Permissions);
        }
        let expected = self.witness.to_string();
        let mut result = Vec::new();
        for (i, row) in rows.into_iter().enumerate() {
            let [id, witness, items @ ..] = row.as_slice() else {
                return Err(Unconfirmed);
            };
            let id = number(id)?;
            if id == 0 || id > 32767 || session.is_some_and(|old| old != id) || witness != &expected
            {
                return Err(Unconfirmed);
            }
            *session = Some(id);
            match self.check {
                Check::Authority => {
                    if items.len() != 4 || items.iter().any(|value| value != "1") {
                        return Err(Permissions);
                    }
                }
                Check::Columns => {
                    let [position, name, kind, bytes, nullable] = items else {
                        return Err(Unconfirmed);
                    };
                    let shape = pin.columns.get(i).ok_or(Permissions)?;
                    if usize::from(number(position)?) != i + 1
                        || name != &t.columns[i]
                        || kind != &shape.data_type
                        || number(bytes)? != shape.max_bytes
                        || nullable != if shape.nullable { "1" } else { "0" }
                    {
                        return Err(Permissions);
                    }
                    result.push(Field {
                        name: name.clone(),
                        position: i + 1,
                        sql_type: kind.clone(),
                        max_bytes: shape.max_bytes,
                        nullable: shape.nullable,
                    });
                }
            }
        }
        Ok(result)
    }
}
fn number(value: &str) -> Result<u16> {
    value
        .parse::<u16>()
        .ok()
        .filter(|n| n.to_string() == value)
        .ok_or(Unconfirmed)
}
#[cfg(test)]
#[path = "policy_tests.rs"]
mod tests;
