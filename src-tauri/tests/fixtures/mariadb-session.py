"""Disposable, loopback-only MariaDB 10.11 fixture. Run on a hosted Linux QA runner."""
import hashlib
import json
import os
from pathlib import Path
import pwd
import re
import secrets
import socket
import subprocess
import tempfile
import time
import uuid

from hosted_tls import issue_certificate


TEST = ("orchestration::worker_sessions::tests::hosted::maria_cases::"
        "orchestration_native_mariadb_separate_column_authority_identity_and_query_id_cancel")


def run_fixture(root, base):
    account = pwd.getpwuid(os.getuid()).pw_name
    if not re.fullmatch(r"[a-z][a-z0-9_-]{0,30}", account):
        raise RuntimeError("requires an unprivileged named runner account")
    env = {k: v for k, v in os.environ.items() if not k.startswith(("MYSQL", "MARIADB", "TAOMNI_ORCH_", "TAOMNI_QA_"))}
    tools = {**env, "PATH": f"{base}/bin:{base}/sbin:{env['PATH']}",
             "LD_LIBRARY_PATH": str(base / "lib/x86_64-linux-gnu")}
    data = root / "db"
    data.mkdir(mode=0o700)
    private = root / "no-transfer"
    private.mkdir(mode=0o700)
    init = [base / "bin/mariadb-install-db", "--no-defaults", f"--basedir={base}", f"--datadir={data}",
            "--auth-root-authentication-method=socket", f"--auth-root-socket-user={account}",
            f"--plugin-dir={base}/lib/mysql/plugin", "--skip-test-db", "--skip-networking"]
    subprocess.run(init, check=True, timeout=60, capture_output=True, env=tools)
    issue_certificate(root)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]

    server = [base / "sbin/mariadbd", "--no-defaults", f"--basedir={base}", f"--datadir={data}",
              f"--plugin-dir={base}/lib/mysql/plugin", f"--log-error={root}/server.log",
              f"--pid-file={root}/pid", f"--socket={root}/db.sock", "--skip-name-resolve", "--skip-log-bin",
              "--bind-address=127.0.0.1", f"--port={port}", "--server-id=1717", "--require-secure-transport=ON",
              "--local-infile=OFF", f"--secure-file-priv={private}", "--innodb-buffer-pool-size=64M",
              f"--ssl-ca={root}/ca.crt", f"--ssl-key={data}/server.key", f"--ssl-cert={data}/server.crt"]
    admin = [base / "bin/mariadb", "--no-defaults", "--protocol=SOCKET", f"--socket={root}/db.sock",
             f"--user={account}", "-BN"]
    password = secrets.token_hex(32)
    client = root / "client.cnf"
    client.write_text(f"[client]\nuser=shape_reader\npassword={password}\n", encoding="ascii")
    reader = [base / "bin/mariadb", f"--defaults-file={client}", "--protocol=TCP", "--host=127.0.0.1",
              f"--port={port}", "--ssl-verify-server-cert", f"--ssl-ca={root}/ca.crt", "-BN", "geometry"]

    def sql(text, restricted=False, check=True):
        return subprocess.run(reader if restricted else admin, input=text, capture_output=True, check=check,
                              env=tools, text=True, timeout=12)

    def create_table():
        tag = "taomni-maria-v1:" + str(uuid.uuid4())
        sql(f"""CREATE TABLE geometry.shapes (shape_id INT NOT NULL, name VARCHAR(24), hidden INT)
               ENGINE=InnoDB COMMENT='{tag}';""")

    def registration():
        row = sql("""SET SESSION time_zone='+00:00';
            SELECT @@version,@@GLOBAL.server_id,LOWER(SHA2(@@GLOBAL.server_uid,256)),
            LOWER(SHA2(TABLE_COMMENT,256)), UNIX_TIMESTAMP(CREATE_TIME)
            FROM information_schema.TABLES WHERE TABLE_SCHEMA='geometry' AND TABLE_NAME='shapes';""")
        version, server, uid, tag, created = row.stdout.strip().split("\t")
        if not re.match(r"^10\.11\.[0-9]+-MariaDB", version):
            raise RuntimeError("hosted MariaDB 10.11 required")
        return dict(accountHost="127.0.0.1", serverVersion=version, serverId=int(server),
                    serverUidSha256=uid, tableTagSha256=tag, createdUnix=int(created),
                    rootSha256=hashlib.sha256((root / "ca.crt").read_bytes()).hexdigest())

    def run(case, pin):
        target = dict(id="maria_geometry", sessionId="feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
                      credentialId="9cb3e4a7-a9f4-4400-88c8-0adb1ec84786", engine="mariadb",
                      environment="development", classification="internal", host="127.0.0.1", port=port,
                      serverMajor=10, database="geometry", schema="geometry", principal="shape_reader",
                      table="shapes", columns=["shape_id", "name"], mariadb=pin)
        scoped = {**env, "TAOMNI_QA_MARIA_PORT": str(port), "TAOMNI_QA_MARIA_PASSWORD": password,
                  "TAOMNI_QA_MARIA_CASE": case, "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([target]),
                  "TAOMNI_ORCH_MARIADB_CA_PEM": (root / "ca.crt").read_text(encoding="ascii")}
        subprocess.run(["cargo", "test", "--locked", "--lib", TEST, "--",
                        "--ignored", "--exact", "--show-output", "--test-threads=1"],
                       check=True, env=scoped, timeout=180)
        print(f"Checked MariaDB column authority {case}", flush=True)

    child = subprocess.Popen(server, env=tools, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(150):
            if child.poll() is not None:
                raise RuntimeError("temporary MariaDB stopped before initialization")
            if sql("SELECT 1", check=False).returncode == 0:
                break
            time.sleep(0.2)
        else:
            raise RuntimeError("temporary MariaDB failed to start")
        sql("CREATE DATABASE geometry; CREATE TABLE geometry.another (other INT) ENGINE=InnoDB;")
        create_table()
        role = "'shape_reader'@'127.0.0.1'"
        sql(f"""CREATE USER {role} IDENTIFIED BY '{password}' REQUIRE SSL;
            GRANT SELECT (shape_id, name) ON geometry.shapes TO {role};""")
        sql("SELECT shape_id, name FROM shapes LIMIT 0;", restricted=True)
        for text in ["SELECT hidden FROM shapes LIMIT 0;",
                     "INSERT INTO shapes VALUES (1, 'forbidden', 0);"]:
            reply = sql(text, restricted=True, check=False)
            if not reply.returncode or not any(f"ERROR {n} " in reply.stderr for n in (1142, 1143)):
                raise RuntimeError("unexpected MariaDB column or mutation grant")
        print("MariaDB loopback TLS role denied hidden column and INSERT", flush=True)
        pin = registration()
        run("columns", pin)
        run("wrong_id", {**pin, "serverId": pin["serverId"] + 1})
        run("wrong_uid", {**pin, "serverUidSha256": "e" * 64})
        run("wrong_tag", {**pin, "tableTagSha256": "a" * 64})
        run("wrong_time", {**pin, "createdUnix": pin["createdUnix"] + 100})
        run("changed_version", {**pin, "serverVersion": "10.11.99-MariaDB-qa"})
        for case, grant in [("column", "SELECT (hidden) ON geometry.shapes"),
                            ("write", "UPDATE (hidden) ON geometry.shapes"),
                            ("table", "SELECT ON geometry.shapes"),
                            ("another", "SELECT (other) ON geometry.another")]:
            sql(f"GRANT {grant} TO {role}")
            run(case, pin)
            sql(f"REVOKE {grant} FROM {role}")
            sql(f"GRANT SELECT (shape_id, name) ON geometry.shapes TO {role}")
        sql(f"CREATE ROLE stats_peer; GRANT stats_peer TO {role};")
        run("role", pin)
        sql(f"REVOKE stats_peer FROM {role}; DROP ROLE stats_peer;")
        sql(f"REVOKE SELECT (name) ON geometry.shapes FROM {role}")
        run("lost_column", pin)
        sql(f"GRANT SELECT (name) ON geometry.shapes TO {role}")
        sql("ALTER TABLE geometry.shapes MODIFY name VARCHAR(24) INVISIBLE;")
        invisible = registration()
        run("invisible", invisible)
        sql("RENAME TABLE geometry.shapes TO geometry.old_shapes;")
        create_table()
        sql(f"GRANT SELECT (shape_id, name) ON geometry.shapes TO {role}")
        fresh = registration()
        if fresh["tableTagSha256"] == pin["tableTagSha256"]:
            raise RuntimeError("a new table must have an independent marker")
        run("replacement", pin)
        run("new", fresh)
        sql("GRANT SELECT (other) ON geometry.another TO PUBLIC;")
        run("public", fresh)
    finally:
        if child.poll() is None:
            child.terminate()
            try:
                child.wait(timeout=20)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait(timeout=5)


if __name__ == "__main__":
    if (os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_OS") != "Linux"
            or os.getuid() == 0):
        raise SystemExit("requires an unprivileged Linux QA runner")
    os.umask(0o077)
    runner = Path(os.environ["RUNNER_TEMP"]).resolve(strict=True)
    base = Path(os.environ["TAOMNI_QA_MARIA_HOME"]).resolve(strict=True)
    if runner not in base.parents or base.name != "usr":
        raise SystemExit("expected the private extracted client and server tools")
    with tempfile.TemporaryDirectory(prefix="taomni-maria-", dir=runner) as directory:
        run_fixture(Path(directory), base)
