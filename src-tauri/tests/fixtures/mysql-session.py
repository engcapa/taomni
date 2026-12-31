"""Private, single-use MySQL fixture for the hosted Linux orchestration job."""
import contextlib
import hashlib
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import tempfile
import time

from hosted_tls import issue_certificate


def run_fixture(root, env):
    data = root / "db"
    data.mkdir()
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = str(listener.getsockname()[1])

    base = ["mysqld", "--no-defaults", f"--datadir={data}", f"--log-error={root}/mysql.log",
            f"--pid-file={root}/pid", f"--socket={root}/mysql.sock", "--mysqlx=OFF",
            "--skip-name-resolve", "--local-infile=OFF", "--secure-file-priv=NULL",
            "--innodb-buffer-pool-size=64M", "--skip-log-bin"]
    # Initialization and setup are Unix-only in an owner-private directory.
    # The second start listens only after changing the disposable admin password.
    subprocess.run(base + ["--initialize-insecure", "--skip-networking"], env=env,
                   check=True, capture_output=True, timeout=60)
    issue_certificate(root)

    def command(socket_only):
        if socket_only:
            return ["mysql", "--no-defaults", "--protocol=SOCKET", f"--socket={root}/mysql.sock", "-uroot", "-BN"]
        return ["mysql", f"--defaults-file={root}/client.cnf", "--protocol=TCP", "-h127.0.0.1",
                f"--port={port}", "--ssl-mode=VERIFY_IDENTITY", f"--ssl-ca={root}/ca.crt", "-BN", "geometry"]

    def execute(sql, socket_only, check=True):
        return subprocess.run(command(socket_only), input=sql, check=check, capture_output=True, text=True, env=env, timeout=8)

    @contextlib.contextmanager
    def instance(socket_only):
        opts = ["--skip-networking"] if socket_only else [
            "--bind-address=127.0.0.1", f"--port={port}", "--require-secure-transport=ON",
            f"--ssl-ca={root}/ca.crt", f"--ssl-key={data}/server.key", f"--ssl-cert={data}/server.crt"]
        child = subprocess.Popen(base + opts, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env)
        try:
            for _ in range(150):
                if child.poll() is not None:
                    raise RuntimeError("MySQL ended before it became ready")
                if execute("SELECT 1;", socket_only, False).returncode == 0:
                    break
                time.sleep(0.2)
            else:
                raise RuntimeError("MySQL fixture startup timed out")
            yield
        finally:
            if child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=30)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait(timeout=5)
                    raise
            if child.returncode != 0:
                raise RuntimeError("MySQL did not exit cleanly")

    password = secrets.token_hex(32)
    with instance(True):
        execute(f"""
            ALTER USER 'root'@'localhost' IDENTIFIED BY '{secrets.token_hex(32)}';
            CREATE DATABASE geometry;
            CREATE TABLE geometry.shapes (shape_id INT NOT NULL, name VARCHAR(24), hidden VARCHAR(24)) ENGINE=InnoDB;
            ALTER TABLE geometry.shapes ADD PRIMARY KEY (shape_id);
            CREATE UNIQUE INDEX by_name ON geometry.shapes (name,shape_id);
            CREATE INDEX hidden_key ON geometry.shapes (shape_id,hidden);
            CREATE INDEX short_name ON geometry.shapes (name(2));
            CREATE INDEX invisible_by_name ON geometry.shapes (name) INVISIBLE;
            CREATE INDEX with_expression ON geometry.shapes ((LOWER(name)));
            INSERT INTO geometry.shapes VALUES(1, 'unreleased-name', 'unreleased-hidden');
            CREATE USER 'shape_reader'@'127.0.0.1' IDENTIFIED BY '{password}' REQUIRE SSL;
            GRANT SELECT (shape_id,name) ON geometry.shapes TO 'shape_reader'@'127.0.0.1';
        """, True)

    (root / "client.cnf").write_text(f"[client]\nuser=shape_reader\npassword={password}\n")
    with instance(False):
        version, server = execute("SELECT @@version, @@server_uuid;", False).stdout.strip().split("\t")
        if not version.startswith(("8.0.", "8.4.")):
            raise RuntimeError("MySQL 8.0 or 8.4 required")
        for denied in ["START TRANSACTION; INSERT INTO shapes VALUES(2, 'forbidden', NULL); ROLLBACK;",
                       "SELECT hidden FROM shapes"]:
            result = execute(denied, False, False)
            if not result.returncode or not any(f"ERROR {err} " in result.stderr for err in (1142, 1143)):
                raise RuntimeError("expected restricted MySQL role to deny write and hidden column")
        print(f"MySQL {version} loopback TLS column role denied insert and hidden column", flush=True)
        ca = (root / "ca.crt").read_bytes()
        target = dict(id="mysql_geometry", sessionId="feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
                      credentialId="9cb3e4a7-a9f4-4400-88c8-0adb1ec84786", engine="mysql",
                      environment="development", classification="internal", host="127.0.0.1", port=int(port),
                      serverMajor=8, database="geometry", schema="geometry", principal="shape_reader",
                      table="shapes", columns=["shape_id", "name"],
                      mysql=dict(serverVersion=version, serverUuid=server, accountHost="127.0.0.1",
                                 rootSha256=hashlib.sha256(ca).hexdigest()))
        # Keep all disposable server files and private configuration outside evidence/.
        private = {**env, "TAOMNI_QA_MYSQL_PASSWORD": password, "TAOMNI_QA_MYSQL_PORT": port,
                   "TAOMNI_ORCH_MYSQL_CA_PEM": ca.decode("ascii")}
        subprocess.run(["cargo", "test", "--locked", "--lib",
                        "orchestration_native_independent_mysql_tls_projection_cancel_and_reconnect",
                        "--", "--ignored", "--test-threads=1"], env={
                            **private, "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([target]),
                        }, check=True, timeout=240)
        # Keep the authenticated role unchanged. Its second granted column
        # must disqualify the narrower read before any projection is released.
        narrow = dict(target, columns=["shape_id"])
        subprocess.run(["cargo", "test", "--locked", "--lib",
                        "orchestration_native_mysql_column_rejection_hands_off_only_the_permission_category",
                        "--", "--ignored", "--test-threads=1"], env={
                            **private, "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([narrow]),
                        }, check=True, timeout=180)
        for case in ["by_name", "hidden_key", "short_name", "invisible_by_name", "with_expression",
                     "missing_key", "changed_width"]:
            name = "by_name" if case == "changed_width" else case
            width = 2 if case in ("by_name", "hidden_key") else 1
            indexes = [dict(name=name, keyParts=width), dict(name="PRIMARY", keyParts=1)]
            scoped = {**target, "mysqlIndexes": indexes}
            subprocess.run(["cargo", "test", "--locked", "--lib",
                            "orchestration_native_mysql_indexes_check_visibility_ordinal_width_and_original_server",
                            "--", "--ignored", "--test-threads=1"], env={
                                **private, "TAOMNI_QA_MYSQL_INDEX_CASE": case,
                                "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([scoped]),
                            }, check=True, timeout=180)
            print(f"Verified MySQL named index case {case}", flush=True)


if __name__ == "__main__":
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_OS") != "Linux" or os.getuid() == 0:
        raise SystemExit("requires the hosted unprivileged Linux workflow")
    if not all(shutil.which(s) for s in ("mysqld", "mysql", "openssl")):
        raise SystemExit("missing MySQL 8 or OpenSSL")
    os.umask(0o077)
    with tempfile.TemporaryDirectory(dir=os.environ["RUNNER_TEMP"], prefix="taomni-my-") as directory:
        run_fixture(Path(directory), {k: v for k, v in os.environ.items() if not k.startswith("MYSQL")})
