"""One disposable CA and loopback certificate inside the private runner fixture."""
import subprocess


def issue_certificate(root):
    db = root / "db"

    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=root, check=True, stderr=subprocess.DEVNULL)

    openssl("req", "-x509", "-nodes", "-newkey", "rsa:2048", "-subj", "/CN=Disposable QA CA",
            "-addext", "basicConstraints=critical,CA:TRUE", "-days", "1", "-keyout", "ca.key", "-out", "ca.crt")
    openssl("req", "-nodes", "-newkey", "rsa:2048", "-subj", "/CN=127.0.0.1",
            "-keyout", "db/server.key", "-out", "server.csr")
    (root / "extensions").write_text("subjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\n")
    openssl("x509", "-req", "-days", "1", "-in", "server.csr", "-CA", "ca.crt", "-CAkey", "ca.key",
            "-CAcreateserial", "-out", "db/server.crt", "-extfile", "extensions")
    (db / "server.key").chmod(0o600)
