use super::*;
use crate::orchestration::store::OrchestrationStore;
use std::path::Path;
use std::time::Duration;

#[test]
fn engine_policy_matrix_covers_all_engines_and_enforces_exact_target_binding() {
    let policies = engine_ro_policies();
    assert_eq!(policies.len(), 11);
    for engine in [
        "postgres",
        "panweidb",
        "mysql",
        "oracle",
        "sqlserver",
        "starrocks",
        "clickhouse",
        "presto_trino",
        "redis",
        "hbase",
        "sqlite",
    ] {
        let p = lookup_engine_policy(engine).unwrap();
        assert!(!p.freeform_default_without_live_proof);
        assert_eq!(
            authorize_db_operation(engine, "db.freeform_query", None, None)
                .unwrap_err()
                .code,
            ErrorCode::ScopeDenied
        );
    }

    // CR-08: Proof for SQLite target A MUST NOT unlock Postgres or a different target/principal/version!
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("sample.db");
    {
        let rw = rusqlite::Connection::open(&db).unwrap();
        rw.execute_batch("CREATE TABLE items(id INT); INSERT INTO items VALUES (1),(2);")
            .unwrap();
    }
    let ev = qualify_sqlite_read_only(
        &db,
        "SELECT COUNT(*) FROM items",
        "INSERT INTO items VALUES (3)",
    )
    .unwrap();
    assert!(ev.read_succeeded);
    assert!(ev.write_rejected);
    assert!(ev.cancel_verified);
    assert!(ev.reconnect_verified);
    assert!(ev.qualification.freeform_query_allowed);

    let id = ev.identity();
    // Matching target succeeds.
    assert!(authorize_db_operation("sqlite", "db.freeform_query", Some(&id), Some(&ev)).is_ok());

    // Wrong engine rejected!
    assert_eq!(
        authorize_db_operation("postgres", "db.freeform_query", Some(&id), Some(&ev))
            .unwrap_err()
            .code,
        ErrorCode::ScopeDenied
    );

    // Wrong target fingerprint or principal rejected!
    let mut different_target = id.clone();
    different_target.target_fingerprint = "other-db-fingerprint".into();
    assert_eq!(
        authorize_db_operation(
            "sqlite",
            "db.freeform_query",
            Some(&different_target),
            Some(&ev)
        )
        .unwrap_err()
        .code,
        ErrorCode::ScopeDenied
    );

    // Missing cancel or reconnect proof locks freeform even if qualification flag is forced!
    let mut unverified = ev.clone();
    unverified.reconnect_verified = false;
    assert_eq!(
        authorize_db_operation("sqlite", "db.freeform_query", Some(&id), Some(&unverified))
            .unwrap_err()
            .code,
        ErrorCode::ScopeDenied
    );

    // SQLite store persistence roundtrip.
    let mut store = OrchestrationStore::open_in_memory("gen-dbq").unwrap();
    store.record_db_qualification(&ev, 1_000).unwrap();
    let loaded = store
        .lookup_db_qualification(&ev.target_fingerprint)
        .unwrap()
        .unwrap();
    assert!(loaded.cancel_verified && loaded.reconnect_verified);
    assert!(
        authorize_db_operation("sqlite", "db.freeform_query", Some(&id), Some(&loaded)).is_ok()
    );

    // HBase shell is strictly denied even with evidence.
    assert_eq!(
        authorize_db_operation("hbase", "hbase.shell", Some(&id), Some(&ev))
            .unwrap_err()
            .code,
        ErrorCode::ScopeDenied
    );
    assert!(authorize_db_operation("hbase", "hbase.get", None, None).is_ok());
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "requires local disposable redis-server binary (/data/dev/redis/src/redis-server)"]
async fn real_disposable_redis_server_acl_ro_qualification() {
    let redis_bin = Path::new("/data/dev/redis/src/redis-server");
    assert!(
        redis_bin.is_file(),
        "BLOCKED/UNEXECUTED: missing required local redis-server binary at {}",
        redis_bin.display()
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let dir = tempfile::tempdir().unwrap();
    let acl_file = dir.path().join("users.acl");
    std::fs::write(
        &acl_file,
        "user default on nopass ~* +@all\nuser taomni_ro on >rosecret ~* +get +scan +info +acl|whoami -@write -@admin -@dangerous\n",
    )
    .unwrap();

    let mut child = std::process::Command::new(redis_bin)
        .args([
            "--port",
            &port.to_string(),
            "--bind",
            "127.0.0.1",
            "--save",
            "",
            "--appendonly",
            "no",
            "--dir",
            &dir.path().to_string_lossy(),
            "--aclfile",
            &acl_file.to_string_lossy(),
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();

    let admin_url = format!("redis://127.0.0.1:{port}/");
    let mut seeded = false;
    for _ in 0..30 {
        if let Ok(cli) = redis::Client::open(admin_url.as_str()) {
            if let Ok(mut con) = cli.get_multiplexed_async_connection().await {
                let _: redis::RedisResult<String> = redis::cmd("SET")
                    .arg("order:1001")
                    .arg("settled")
                    .query_async(&mut con)
                    .await;
                seeded = true;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        seeded,
        "disposable redis-server failed to accept connections"
    );

    let ro_url = format!("redis://taomni_ro:rosecret@127.0.0.1:{port}/");
    let ev = qualify_redis_read_only(&ro_url, "order:1001", "order:illegal").await;
    let _ = child.kill();
    let _ = child.wait();
    let ev = ev.unwrap();
    assert_eq!(ev.principal, "taomni_ro");
    assert!(ev.read_succeeded);
    assert!(ev.write_rejected);
    // R3-09 / §6.4: Redis RO ACL has no server-side query-cancel proof -> keep freeform/generic exec CLOSED!
    assert!(!ev.cancel_verified);
    assert!(ev.reconnect_verified);
    assert!(
        ev.write_error.to_ascii_uppercase().contains("NOPERM"),
        "got: {}",
        ev.write_error
    );
    assert!(!ev.qualification.freeform_query_allowed);
    let id = ev.identity();
    assert!(authorize_db_operation("redis", "redis.get", Some(&id), Some(&ev)).is_ok());
    assert_eq!(
        authorize_db_operation("redis", "db.freeform_query", Some(&id), Some(&ev))
            .unwrap_err()
            .code,
        ErrorCode::ScopeDenied
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "requires local disposable MariaDB server binaries (/bigdata/dbms/mariadb-bin)"]
async fn real_disposable_mariadb_server_ro_qualification_allows_select_rejects_insert() {
    let base = Path::new("/bigdata/dbms/mariadb-bin");
    let install_db = base.join("scripts/mariadb-install-db");
    let mariadbd = base.join("bin/mariadbd");
    assert!(
        install_db.is_file() && mariadbd.is_file(),
        "BLOCKED/UNEXECUTED: missing required local MariaDB binaries under {}",
        base.display()
    );
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let init_status = std::process::Command::new(&install_db)
        .args([
            &format!("--basedir={}", base.display()),
            &format!("--datadir={}", data.display()),
            "--auth-root-authentication-method=normal",
            "--skip-test-db",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(init_status.success(), "mariadb-install-db failed");

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let sock = dir.path().join("mariadb.sock");
    let pid_file = dir.path().join("mariadb.pid");

    let mut child = std::process::Command::new(&mariadbd)
        .args([
            &format!("--basedir={}", base.display()),
            &format!("--datadir={}", data.display()),
            "--bind-address=127.0.0.1",
            &format!("--port={port}"),
            &format!("--socket={}", sock.display()),
            &format!("--pid-file={}", pid_file.display()),
            "--skip-grant-tables=0",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();

    use sqlx_core::connection::Connection as _;
    use sqlx_core::executor::Executor as _;
    let root_url = format!("mysql://root@127.0.0.1:{port}/mysql");
    let mut ready = false;
    for _ in 0..80 {
        if let Ok(mut conn) = sqlx_mysql::MySqlConnection::connect(&root_url).await {
            conn.execute("CREATE DATABASE qa_orch;").await.unwrap();
            conn.execute("CREATE TABLE qa_orch.payments(id INT PRIMARY KEY, note VARCHAR(32));")
                .await
                .unwrap();
            conn.execute("INSERT INTO qa_orch.payments VALUES (1, 'ok');")
                .await
                .unwrap();
            conn.execute("CREATE USER 'taomni_ro'@'127.0.0.1' IDENTIFIED BY 'ro_pass_123';")
                .await
                .unwrap();
            conn.execute("GRANT SELECT ON qa_orch.* TO 'taomni_ro'@'127.0.0.1';")
                .await
                .unwrap();
            conn.execute("FLUSH PRIVILEGES;").await.unwrap();
            let _ = conn.close().await;
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(ready, "disposable mariadbd failed to accept connections");

    let ro_url = format!("mysql://taomni_ro:ro_pass_123@127.0.0.1:{port}/qa_orch");
    let ev = qualify_mysql_read_only(
        &ro_url,
        "SELECT id, note FROM payments",
        "INSERT INTO payments VALUES (2, 'blocked')",
    )
    .await;
    let _ = child.kill();
    let _ = child.wait();
    let ev = ev.unwrap();
    assert!(ev.read_succeeded);
    assert!(ev.write_rejected);
    assert!(ev.cancel_verified);
    assert!(ev.reconnect_verified);
    assert_eq!(ev.before_snapshot, "rows=1");
    assert_eq!(ev.after_snapshot, "rows=1");
    assert!(ev.qualification.freeform_query_allowed);
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "requires local disposable PostgreSQL binaries (/bigdata/dbms/postgresql-10.0-2-linux-x64-binaries.tar.gz)"]
async fn real_disposable_postgres_server_ro_qualification_allows_select_rejects_insert() {
    let tarball = Path::new("/bigdata/dbms/postgresql-10.0-2-linux-x64-binaries.tar.gz");
    assert!(
        tarball.is_file(),
        "BLOCKED/UNEXECUTED: missing required local PostgreSQL archive at {}",
        tarball.display()
    );
    let dir = tempfile::tempdir().unwrap();
    let extract_ok = std::process::Command::new("tar")
        .args(["-xzf"])
        .arg(tarball)
        .arg("-C")
        .arg(dir.path())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    assert!(extract_ok, "failed to extract postgresql binaries");
    let pg_bin = dir.path().join("pgsql/bin");
    let pg_lib = dir.path().join("pgsql/lib");
    let data = dir.path().join("pgdata");

    let init_status = std::process::Command::new(pg_bin.join("initdb"))
        .env("LD_LIBRARY_PATH", &pg_lib)
        .args([
            "-D",
            &data.to_string_lossy(),
            "-U",
            "postgres",
            "-A",
            "trust",
            "--no-locale",
            "-E",
            "UTF8",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(init_status.success(), "postgres initdb failed");

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let sock_dir = dir.path().join("pgsock");
    std::fs::create_dir_all(&sock_dir).unwrap();

    let mut child = std::process::Command::new(pg_bin.join("postgres"))
        .env("LD_LIBRARY_PATH", &pg_lib)
        .args([
            "-D",
            &data.to_string_lossy(),
            "-h",
            "127.0.0.1",
            "-p",
            &port.to_string(),
            "-k",
            &sock_dir.to_string_lossy(),
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();

    use sqlx_core::connection::Connection as _;
    use sqlx_core::executor::Executor as _;
    let admin_url = format!("postgres://postgres@127.0.0.1:{port}/postgres");
    let mut ready = false;
    for _ in 0..80 {
        if let Ok(mut conn) = sqlx_postgres::PgConnection::connect(&admin_url).await {
            conn.execute("CREATE TABLE payments(id INT PRIMARY KEY, note TEXT);")
                .await
                .unwrap();
            conn.execute("INSERT INTO payments VALUES (1, 'ok');")
                .await
                .unwrap();
            conn.execute("CREATE ROLE taomni_ro LOGIN PASSWORD 'ro_pass_123';")
                .await
                .unwrap();
            conn.execute("GRANT SELECT ON TABLE payments TO taomni_ro;")
                .await
                .unwrap();
            let _ = conn.close().await;
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(ready, "disposable postgres failed to accept connections");

    let ro_url = format!("postgres://taomni_ro:ro_pass_123@127.0.0.1:{port}/postgres");
    let ev = qualify_postgres_read_only(
        &ro_url,
        "SELECT id, note FROM payments",
        "INSERT INTO payments VALUES (2, 'blocked')",
    )
    .await;
    let _ = child.kill();
    let _ = child.wait();
    let ev = ev.unwrap();
    assert_eq!(ev.principal, "taomni_ro");
    assert!(ev.read_succeeded);
    assert!(ev.write_rejected);
    assert!(ev.cancel_verified);
    assert!(ev.reconnect_verified);
    assert_eq!(ev.before_snapshot, "rows=1");
    assert_eq!(ev.after_snapshot, "rows=1");
    assert!(ev.qualification.freeform_query_allowed);
    assert!(
        authorize_db_operation(
            "postgres",
            "db.freeform_query",
            Some(&ev.identity()),
            Some(&ev)
        )
        .is_ok()
    );
}
