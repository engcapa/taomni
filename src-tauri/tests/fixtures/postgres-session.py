"""Run only in the isolated orchestration job, from src-tauri."""
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import tempfile
import sys

from hosted_tls import issue_certificate


def pg_fixture(root, pg, env, *, foreign_key=False, relation_stats=False):
    if relation_stats and foreign_key:
        raise ValueError("independent PostgreSQL suites only")

    def tool(command, *args, **kwargs):
        return subprocess.run([pg / command, *args], check=True, env=env, **kwargs)

    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = str(listener.getsockname()[1])

    db = root / "db"
    tool("initdb", "-D", db, "--auth-host=scram-sha-256", "--auth-local=trust", "--username=postgres",
         "--no-locale", "--encoding=UTF8", stdout=subprocess.DEVNULL)
    issue_certificate(root)
    (db / "pg_hba.conf").write_text(
        "local all postgres trust\nhostssl geometry shape_reader 127.0.0.1/32 scram-sha-256\n"
    )
    with (db / "postgresql.conf").open("a") as settings:
        settings.write(f"\nlisten_addresses = '127.0.0.1'\nport = {port}\nunix_socket_directories = '{root}'\n"
                       "ssl = on\npassword_encryption = 'scram-sha-256'\nlog_statement = 'none'\n")
    try:
        tool("pg_ctl", "-D", db, "-l", root / "server.log", "-w", "start")
        password = secrets.token_hex(32)
        columns = "" if relation_stats else "GRANT SELECT (shape_id,name) ON public.shapes TO shape_reader;"
        sql = f"""
        CREATE ROLE shape_reader LOGIN NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE PASSWORD '{password}';
        CREATE DATABASE geometry;
        REVOKE ALL ON DATABASE geometry FROM PUBLIC;
        GRANT CONNECT ON DATABASE geometry TO shape_reader;
        \\connect geometry
        REVOKE ALL ON SCHEMA public FROM PUBLIC;
        GRANT USAGE ON SCHEMA public TO shape_reader;
        CREATE TABLE public.shapes (shape_id integer NOT NULL, name text, hidden text);
        CREATE TABLE public.second_table (other integer);
        INSERT INTO public.shapes VALUES(1, 'unreleased-name', 'unreleased-hidden');
        {columns}
        """
        # No password, failed setup statement, server log or key goes into evidence.
        tool("psql", "-X", "-h", root, "-p", port, "-U", "postgres", "-d", "postgres",
             "-v", "ON_ERROR_STOP=1", input=sql, capture_output=True, text=True)
        client = {**env, "PGSSLMODE": "verify-full", "PGSSLROOTCERT": str(root / "ca.crt"),
                  "PGCHANNELBINDING": "require", "PGPASSWORD": password}
        command = [pg / "psql", "-X", "-qAt", "-h", "127.0.0.1", "-p", port, "-U", "shape_reader",
                   "-d", "geometry", "-v", "ON_ERROR_STOP=1", "-v", "VERBOSITY=sqlstate", "-c"]
        for denied in ["BEGIN; INSERT INTO public.shapes VALUES(2, 'forbidden', NULL); ROLLBACK;",
                       "SELECT hidden FROM public.shapes", "BEGIN; CREATE TEMP TABLE forbidden(id int); ROLLBACK;"]:
            check = subprocess.run(command + [denied], env=client, text=True, capture_output=True)
            if not check.returncode or "42501" not in check.stderr:
                raise RuntimeError("did not obtain PostgreSQL insufficient_privilege for restricted role")
        print("PostgreSQL 16 loopback TLS role denied insert, hidden column and temporary table (42501)", flush=True)
        target = dict(id="shapes", sessionId="feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
                      credentialId="9cb3e4a7-a9f4-4400-88c8-0adb1ec84786",
                      engine="postgresql", environment="test", classification="internal", host="127.0.0.1",
                      port=int(port), database="geometry", principal="shape_reader", serverMajor=16,
                      schema="public", table="shapes", columns=["shape_id", "name"])
        test_env = {**env, "SSL_CERT_FILE": str(root / "ca.crt"), "TAOMNI_QA_PG_PASSWORD": password,
                    "TAOMNI_QA_PG_PORT": port, "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([target])}
        if relation_stats:
            import postgres_relation_stats
            postgres_relation_stats.check(tool, root, port, client, target, test_env, command)
            return
        if foreign_key:
            import postgres_foreign_key
            postgres_foreign_key.check(tool, root, port, client, target, test_env, command)
            return
        subprocess.run(["cargo", "test", "--locked", "--lib",
                        "orchestration_native_independent_postgres_tls_projection_cancel_and_reconnect",
                        "--", "--ignored", "--test-threads=1"], env=test_env, check=True, timeout=240)

        def administer(statement):
            tool("psql", "-X", "-h", root, "-p", port, "-U", "postgres", "-d", "geometry",
                 "-v", "ON_ERROR_STOP=1", input=statement, capture_output=True, text=True)

        for privilege in ["SELECT (hidden) ON public.shapes", "SELECT ON public.second_table", "SELECT ON public.shapes"]:
            administer(f"GRANT {privilege} TO shape_reader;")
            subprocess.run(["cargo", "test", "--locked", "--lib",
                            "orchestration_native_postgres_denies_additional_application_grants",
                            "--", "--ignored", "--test-threads=1"], env=test_env, check=True, timeout=120)
            print(f"Verified permissions receipt after adding {privilege}", flush=True)
            administer(f"REVOKE {privilege} FROM shape_reader;")
        # Table-level REVOKE can remove earlier per-column privileges.
        administer("GRANT SELECT (shape_id,name) ON public.shapes TO shape_reader;")
        subprocess.run(["cargo", "test", "--locked", "--lib",
                        "orchestration_native_independent_postgres_tls_projection_cancel_and_reconnect",
                        "--", "--ignored", "--test-threads=1"], env=test_env, check=True, timeout=240)
        administer("""
            ALTER TABLE public.shapes ADD PRIMARY KEY (shape_id);
            CREATE INDEX by_name ON public.shapes (name, shape_id);
            CREATE INDEX hidden_key ON public.shapes (shape_id, hidden);
            CREATE INDEX with_expression ON public.shapes (lower(name));
            CREATE INDEX with_condition ON public.shapes (name) WHERE name IS NOT NULL;
            CREATE INDEX with_include ON public.shapes (shape_id) INCLUDE (name);
            CREATE INDEX with_hash ON public.shapes USING hash (name);
        """)
        for name in ["by_name", "hidden_key", "with_expression", "with_condition",
                     "with_include", "with_hash", "missing_key"]:
            approved = {**target, "indexes": [name, "shapes_pkey"]}
            index_env = {**test_env, "TAOMNI_QA_PG_INDEX_CASE": name,
                         "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([approved])}
            subprocess.run(["cargo", "test", "--locked", "--lib",
                            "orchestration_native_postgres_index_access_requires_every_named_key_and_no_extra_fields",
                            "--", "--ignored", "--test-threads=1"], env=index_env, check=True, timeout=180)
            print(f"Verified PostgreSQL named index case {name}", flush=True)
    finally:
        if (db / "postmaster.pid").exists():
            tool("pg_ctl", "-D", db, "-m", "fast", "-w", "stop")


if __name__ == "__main__":
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_OS") != "Linux" or os.getuid() == 0:
        raise SystemExit("requires the hosted unprivileged Linux workflow")
    tools = Path("/usr/lib/postgresql/16/bin")
    if not (tools / "initdb").is_file() or not shutil.which("openssl"):
        raise SystemExit("missing PostgreSQL 16 or OpenSSL")
    if sys.argv[1:] not in ([], ["--foreign-key"], ["--relation-stats"]):
        raise SystemExit("unknown PostgreSQL suite")
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="taomni-pg-") as directory:
        pg_fixture(Path(directory), tools, {k: v for k, v in os.environ.items() if not k.startswith("PG")},
                   foreign_key=sys.argv[1:] == ["--foreign-key"], relation_stats=sys.argv[1:] == ["--relation-stats"])
