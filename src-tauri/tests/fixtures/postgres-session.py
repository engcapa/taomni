"""Run only in the isolated orchestration job, from src-tauri."""
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import tempfile


def pg_fixture(root, pg, env):
    def tool(command, *args, **kwargs):
        return subprocess.run([pg / command, *args], check=True, env=env, **kwargs)

    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=root, check=True, stderr=subprocess.DEVNULL)

    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = str(listener.getsockname()[1])

    db = root / "db"
    tool("initdb", "-D", db, "--auth-host=scram-sha-256", "--auth-local=trust", "--username=postgres",
         "--no-locale", "--encoding=UTF8", stdout=subprocess.DEVNULL)
    openssl("req", "-x509", "-nodes", "-newkey", "rsa:2048", "-subj", "/CN=Disposable QA CA",
            "-addext", "basicConstraints=critical,CA:TRUE", "-days", "1", "-keyout", "ca.key", "-out", "ca.crt")
    openssl("req", "-nodes", "-newkey", "rsa:2048", "-subj", "/CN=127.0.0.1",
            "-keyout", "db/server.key", "-out", "server.csr")
    (root / "extensions").write_text("subjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\n")
    openssl("x509", "-req", "-days", "1", "-in", "server.csr", "-CA", "ca.crt", "-CAkey", "ca.key",
            "-CAcreateserial", "-out", "db/server.crt", "-extfile", "extensions")
    (db / "server.key").chmod(0o600)
    (db / "pg_hba.conf").write_text(
        "local all postgres trust\nhostssl geometry shape_reader 127.0.0.1/32 scram-sha-256\n"
    )
    with (db / "postgresql.conf").open("a") as settings:
        settings.write(f"\nlisten_addresses = '127.0.0.1'\nport = {port}\nunix_socket_directories = '{root}'\n"
                       "ssl = on\npassword_encryption = 'scram-sha-256'\nlog_statement = 'none'\n")
    try:
        tool("pg_ctl", "-D", db, "-l", root / "server.log", "-w", "start")
        password = secrets.token_hex(32)
        sql = f"""
        CREATE ROLE shape_reader LOGIN NOINHERIT NOSUPERUSER NOCREATEDB NOCREATEROLE PASSWORD '{password}';
        CREATE DATABASE geometry;
        REVOKE ALL ON DATABASE geometry FROM PUBLIC;
        GRANT CONNECT ON DATABASE geometry TO shape_reader;
        \\connect geometry
        REVOKE ALL ON SCHEMA public FROM PUBLIC;
        GRANT USAGE ON SCHEMA public TO shape_reader;
        CREATE TABLE public.shapes (shape_id integer NOT NULL, name text, hidden text);
        INSERT INTO public.shapes VALUES(1, 'unreleased-name', 'unreleased-hidden');
        GRANT SELECT (shape_id,name) ON public.shapes TO shape_reader;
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
        subprocess.run(["cargo", "test", "--locked", "--lib",
                        "orchestration_native_independent_postgres_tls_projection_cancel_and_reconnect",
                        "--", "--ignored", "--test-threads=1"], env=test_env, check=True, timeout=240)
    finally:
        if (db / "postmaster.pid").exists():
            tool("pg_ctl", "-D", db, "-m", "fast", "-w", "stop")


if __name__ == "__main__":
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_OS") != "Linux" or os.getuid() == 0:
        raise SystemExit("requires the hosted unprivileged Linux workflow")
    tools = Path("/usr/lib/postgresql/16/bin")
    if not (tools / "initdb").is_file() or not shutil.which("openssl"):
        raise SystemExit("missing PostgreSQL 16 or OpenSSL")
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="taomni-pg-") as directory:
        pg_fixture(Path(directory), tools, {k: v for k, v in os.environ.items() if not k.startswith("PG")})
