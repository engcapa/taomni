use super::*;
fn target() -> Target {
    serde_json::from_value(super::super::example()).unwrap()
}
fn evidence(id: Uuid) -> Vec<Vec<String>> {
    [
        ("transaction", 1),
        ("catalogs", 2),
        ("enabled", 1),
        ("applicable", 0),
        ("tables", 1),
        ("grants", 1),
        ("shape", 2),
        ("nodes", 1),
    ]
    .iter()
    .map(|(label, n)| {
        vec![
            label.to_string(),
            n.to_string(),
            n.to_string(),
            id.to_string(),
        ]
    })
    .collect()
}

#[test]
fn r1116_presto_only_fixed_catalog_queries_and_read_only_transaction_boundaries() {
    let (t, w, tx) = (target(), Uuid::new_v4(), Uuid::new_v4());
    assert_eq!(
        Query::Begin.command(&t, None, w).unwrap(),
        "START TRANSACTION READ ONLY"
    );
    assert!(Query::Begin.command(&t, Some(tx), w).is_err());
    assert_eq!(
        Query::Rollback.command(&t, Some(tx), w).unwrap(),
        "ROLLBACK"
    );
    for query in [Query::Attest, Query::Columns, Query::Released] {
        assert!(query.command(&t, None, w).is_err());
        assert!(query.command(&t, Some(Uuid::nil()), w).is_err());
        let sql = query.command(&t, Some(tx), w).unwrap().to_lowercase();
        assert!(
            sql.starts_with("select ")
                && sql.contains(&w.to_string())
                && sql.contains(&tx.to_string())
        );
        assert!(
            sql.contains("system.runtime.transactions") && sql.contains("node_version = '0.300'")
        );
        for bad in [
            ";",
            "--",
            "/*",
            " join ",
            " geometry.shapes",
            "from shapes",
            "insert ",
            "create ",
            "show ",
            "select *",
            "\"shapes\"",
            "grant ",
            "comment",
            "default_expression",
            "set session",
            "execute ",
        ] {
            assert!(!sql.contains(bad), "{bad}");
        }
    }
    let sql = Query::Attest.command(&t, Some(tx), w).unwrap();
    for expected in [
        "system.metadata.catalogs",
        "connector_name = 'hive-hadoop2'",
        "node_id = 'qa-coordinator'",
        "read_only AND NOT auto_commit_context",
        "written_catalog IS NULL",
        "\"sandbox\".information_schema.table_privileges",
        "is_grantable = 'NO'",
        "applicable_roles",
        "enabled_roles",
        "'BASE TABLE'",
        "coordinator AND state = 'active'",
        "table_schema = 'geometry'",
        "current_user = 'ps_reader'",
    ] {
        assert!(sql.contains(expected), "{expected}");
    }
    assert!(
        Query::Columns
            .command(&t, Some(tx), w)
            .unwrap()
            .ends_with("ORDER BY ordinal_position LIMIT 33")
    );
}

#[test]
fn r1116_presto_authority_needs_every_distinct_control_and_unique_observation() {
    let (t, id) = (target(), Uuid::new_v4());
    let mut proof = evidence(id);
    grants(Query::Attest, &t, id, &proof).unwrap();
    proof[3][1] = "1".into();
    proof[3][2] = "1".into();
    grants(Query::Attest, &t, id, &proof).unwrap();
    for i in 0..proof.len() {
        for damaged in 0..7 {
            let mut bad = proof.clone();
            match damaged {
                0 => {
                    bad.remove(i);
                }
                1 => bad[i] = proof[(i + 1) % proof.len()].clone(),
                2 => bad[i][2] = "0".into(),
                3 => {
                    bad[i][1] = "3".into();
                    bad[i][2] = "3".into();
                }
                4 => bad[i][3] = Uuid::new_v4().to_string(),
                5 => bad[i].push("address".into()),
                _ => bad[i][0] = "other".into(),
            }
            assert!(
                grants(Query::Attest, &t, id, &bad).is_err(),
                "{i}/{damaged}"
            );
        }
    }
}

#[test]
fn r1116_presto_release_requires_absence_of_exact_transaction_and_a_fresh_observation() {
    let (t, id) = (target(), Uuid::new_v4());
    let row = vec![
        "released".to_string(),
        "0".into(),
        "0".into(),
        id.to_string(),
    ];
    let result = |rows: &[Vec<String>]| grants(Query::Released, &t, id, rows);
    result(std::slice::from_ref(&row)).unwrap();
    assert!(result(&[]).is_err());
    assert!(result(&[row.clone(), row.clone()]).is_err());
    for index in 0..4 {
        let mut bad = row.clone();
        bad[index] = "1".into();
        assert!(result(&[bad]).is_err());
    }
    assert!(grants(Query::Attest, &t, id, &[row]).is_err());
}

#[test]
fn r1116_presto_column_positions_types_nullability_count_and_response_nonce_are_jointly_required() {
    let (t, id) = (target(), Uuid::new_v4());
    let source = vec![
        vec![
            "1".into(),
            "shape_id".into(),
            "bigint".into(),
            "YES".into(),
            id.to_string(),
        ],
        vec![
            "2".into(),
            "name".into(),
            "varchar".into(),
            "YES".into(),
            id.to_string(),
        ],
    ];
    assert_eq!(fields(&t, id, source.clone()).unwrap().len(), 2);
    for index in 0..9 {
        let mut rows = source.clone();
        match index {
            0 => rows[0][0] = "01".into(),
            1 => rows[0][1] = "name".into(),
            2 => rows[0][2] = "integer".into(),
            3 => rows[0][3] = "NO".into(),
            4 => rows[1][4] = Uuid::new_v4().to_string(),
            5 => rows[1].push("extra".into()),
            6 => rows.reverse(),
            7 => rows.push(source[0].clone()),
            _ => {
                rows.remove(0);
            }
        }
        assert!(fields(&t, id, rows).is_err(), "{index}");
    }
}

#[test]
fn r1116_presto_no_interpolation_of_unvalidated_identifiers_or_unsupported_connectors() {
    for i in 0..6 {
        let mut t = target();
        let invalid = String::from("x' OR 1=1--");
        match i {
            0 => t.principal = invalid,
            1 => t.table = invalid,
            2 => t.schema = invalid,
            3 => t.database = invalid,
            4 => t.presto.as_mut().unwrap().node_id = invalid,
            _ => t.presto.as_mut().unwrap().connector = "mysql".into(),
        }
        for query in [Query::Attest, Query::Columns, Query::Released] {
            assert!(
                query
                    .command(&t, Some(Uuid::new_v4()), Uuid::new_v4())
                    .is_err()
            );
        }
    }
}

#[test]
fn r1116_presto_requires_a_single_active_pinned_coordinator_even_if_other_grants_match() {
    let (t, id) = (target(), Uuid::new_v4());
    let mut proof = evidence(id);
    let node = proof.iter_mut().find(|r| r[0] == "nodes").unwrap();
    node[1] = "2".into();
    node[2] = "1".into();
    assert!(grants(Query::Attest, &t, id, &proof).is_err());
    proof.retain(|r| r[0] != "nodes");
    assert!(grants(Query::Attest, &t, id, &proof).is_err());
    for q in [Query::Columns, Query::Released] {
        let text = q.command(&t, Some(Uuid::new_v4()), id).unwrap();
        for term in [
            "current_user = 'ps_reader'",
            "node_id = 'qa-coordinator'",
            "node_version = '0.300'",
            "system.runtime.nodes",
        ] {
            assert!(text.contains(term));
        }
        for term in ["current_groups()", "current_catalog", "current_schema"] {
            assert!(!text.contains(term));
        }
    }
}
