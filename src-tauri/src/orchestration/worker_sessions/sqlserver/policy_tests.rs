use super::*;

fn target() -> Target {
    serde_json::from_value(super::super::example()).unwrap()
}
fn make(t: &Target, kind: Check) -> Statement {
    Statement::build(t, kind, Uuid::new_v4()).unwrap()
}
fn answer(s: &Statement) -> Vec<Vec<String>> {
    let nonce = s.witness.to_string();
    let data = match s.check {
        Check::Authority => vec![vec!["1", "1", "1", "1"]],
        Check::Columns => vec![
            vec!["1", "shape_id", "int", "4", "0"],
            vec!["2", "name", "nvarchar", "96", "1"],
        ],
    };
    data.into_iter()
        .map(|cells| {
            ["73", nonce.as_str()]
                .into_iter()
                .chain(cells)
                .map(str::to_owned)
                .collect()
        })
        .collect()
}
#[test]
fn r1126_sqlserver_only_fixed_catalog_selects_without_user_relations_or_write_primitives() {
    for kind in [Check::Authority, Check::Columns] {
        let s = make(&target(), kind);
        let sql = s.sql.to_ascii_uppercase();
        assert!(sql.starts_with("SELECT ") && sql.len() < 16384);
        for forbidden in [
            "FROM GEOMETRY",
            "JOIN GEOMETRY",
            "FROM [",
            "OPENROWSET",
            "OPENQUERY",
            "EXEC ",
            "UPDATE ",
            "DELETE ",
            "DROP ",
            "INSERT ",
            "REVERT ",
            "GRANT ",
            "ALTER ",
            "TRUNCATE ",
            "KILL ",
            "BEGIN ",
            "COMMIT ",
            "ROLLBACK ",
            "INTO ",
            "--",
            "/*",
            ";",
        ] {
            // Only token usage literals contain GRANT OR DENY.
            assert!(
                !sql.replace("'GRANT OR DENY'", "").contains(forbidden),
                "{forbidden}"
            )
        }
        for required in [
            "@@SPID",
            "@@TRANCOUNT=0",
            "XACT_STATE()=0",
            "SERVERPROPERTY('PRODUCTVERSION')",
            "SERVERPROPERTY('ISCLUSTERED')",
            "SERVERPROPERTY('ISHADRENABLED')",
            "16.0.4245.2",
            "DEVELOPER EDITION (64-BIT)",
            "QA-SQL",
            "DB_ID()=5",
            "'READ_ONLY'",
            "ORIGINAL_LOGIN()",
            "SUSER_SNAME()",
            "SUSER_SID()",
            "USER_NAME()",
            "SESSION_USER",
            "SQ_READER",
            "SERVICE_BROKER_GUID",
            "41679046",
            "2026-01-02 03:04:05.000",
            "2026-01-02 03:05:06.003",
            "SYS.TABLES",
            "SYS.SCHEMAS",
            "SYS.COLUMNS",
            "LATIN1_GENERAL_100_BIN2",
        ] {
            assert!(sql.contains(required), "{required}")
        }
        assert!(s.sql.contains(&s.witness.to_string()));
    }
}
#[test]
fn r1126_sqlserver_requires_effective_and_direct_metadata_grant_without_data_privileges() {
    let s = make(&target(), Check::Authority);
    assert_eq!(
        s.names,
        &[
            "session_id",
            "witness",
            "identity_ok",
            "roles_ok",
            "grants_ok",
            "object_ok"
        ]
    );
    for required in [
        "sys.server_principals",
        "sys.database_principals",
        "sys.login_token",
        "sys.user_token",
        "DATABASE ROLE",
        "SERVER ROLE",
        "authentication_type=1",
        "SQL USER",
        "SQL LOGIN",
        "sys.database_permissions",
        "sys.fn_my_permissions(NULL,'SERVER')",
        "sys.fn_my_permissions(NULL,'DATABASE')",
        "sys.fn_my_permissions(N'geometry.shapes','OBJECT')",
        "sys.fn_my_permissions(N'geometry','SCHEMA')",
        "'SELECT')=0",
        "minor_id=0 AND state='G' AND permission_name=N'VIEW DEFINITION'",
        "DATABASE_PRINCIPAL_ID(N'public')",
        "database_id>4)=1",
        "owner_sid<>SUSER_SID()",
    ] {
        assert!(s.sql.contains(required), "{required}")
    }
}
#[test]
fn r1126_sqlserver_joins_all_approved_columns_by_physical_position_and_scalar_shape() {
    let s = make(&target(), Check::Columns);
    assert_eq!(s.limit, 2);
    for required in [
        "TOP (33)",
        "VALUES (1,N'shape_id',N'int',4,0),(2,N'name',N'nvarchar',96,1)",
        "c.column_id=v.pos",
        "c.max_length=v.bytes_expected",
        "c.is_nullable=v.nullable_expected",
        "c.user_type_id=c.system_type_id",
        "c.is_masked=0",
        "c.is_hidden=0",
        "c.is_computed=0",
        "c.is_sparse=0",
        "c.encryption_type IS NULL",
        "c.is_dropped_ledger_column=0",
        "ORDER BY c.column_id",
    ] {
        assert!(s.sql.contains(required), "{required}")
    }
}
#[test]
fn r1126_sqlserver_bad_names_and_noncanonical_proofs_never_reach_tds_batches() {
    let t = target();
    for kind in [Check::Authority, Check::Columns] {
        assert!(Statement::build(&t, kind, Uuid::nil()).is_err());
        for slot in 0..10 {
            let mut t = target();
            let pin = t.sqlserver.as_mut().unwrap();
            let bad = "a' or 1=1 --".to_owned();
            match slot {
                0 => t.principal = bad,
                1 => t.database = bad,
                2 => t.schema = bad,
                3 => t.table = bad,
                4 => t.columns[1] = bad,
                5 => pin.server_name = bad,
                6 => pin.columns[0].data_type = bad,
                7 => pin.modified_at = bad,
                8 => pin.release = bad,
                _ => pin.login_sid_sha256 = bad,
            }
            assert!(Statement::build(&t, kind, Uuid::new_v4()).is_err())
        }
    }
}
#[test]
fn r1126_sqlserver_same_session_fresh_witness_and_two_exact_column_reads_are_distinct() {
    let mut session = None;
    let t = target();
    let mut last = None;
    let mut ids = std::collections::BTreeSet::new();
    for step in [
        Check::Authority,
        Check::Columns,
        Check::Columns,
        Check::Authority,
    ] {
        let s = make(&t, step);
        assert!(ids.insert(s.witness));
        let rows = s.verify(&t, answer(&s), &mut session).unwrap();
        assert_eq!(session, Some(73));
        if step == Check::Columns {
            assert!(last.as_ref().is_none_or(|first| first == &rows));
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[1].max_bytes, 96);
            assert!(rows[1].nullable);
            last = Some(rows)
        } else {
            assert!(rows.is_empty())
        }
    }
}
#[test]
fn r1126_sqlserver_refuses_cross_statement_nonce_proof_gaps_and_another_connection() {
    let t = target();
    for step in [Check::Authority, Check::Columns] {
        let s = make(&t, step);
        assert!(s.verify(&t, answer(&s), &mut Some(99)).is_err());
        assert!(s.verify(&t, answer(&make(&t, step)), &mut None).is_err());
        for id in ["0", "32768", "07", "-1", " 73", "7.3"] {
            let mut a = answer(&s);
            a[0][0] = id.to_owned();
            assert!(s.verify(&t, a, &mut None).is_err())
        }
        let mut more = answer(&s);
        more.push(more[0].clone());
        assert!(s.verify(&t, more, &mut None).is_err());
        let mut less = answer(&s);
        less.pop();
        assert!(s.verify(&t, less, &mut None).is_err());
        for row in 0..s.limit {
            for index in 1..s.names.len() {
                let mut a = answer(&s);
                a[row][index] = if a[row][index] == "1" { "0" } else { "1" }.to_owned();
                assert!(s.verify(&t, a, &mut None).is_err(), "{row} {index}")
            }
        }
    }
}
#[test]
fn r1126_sqlserver_rejects_partial_duplicate_reordered_or_noncanonical_rows() {
    let s = make(&target(), Check::Columns);
    for changed in 0..8 {
        let mut a = answer(&s);
        match changed {
            0 => a.reverse(),
            1 => a[0] = a[1].clone(),
            2 => a[0][2] = "01".into(),
            3 => a[1][5] = "096".into(),
            4 => a[1][4] = "NVARCHAR".into(),
            5 => {
                a[0].pop();
            }
            6 => a[1].push("x".into()),
            _ => a[1][0] = "74".into(),
        }
        assert!(s.verify(&target(), a, &mut None).is_err());
    }
}
