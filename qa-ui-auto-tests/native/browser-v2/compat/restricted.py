"""Recreate the separately signed WIN-004..007 comparison without enabling public access."""
from __future__ import annotations

from datetime import datetime, timedelta, timezone
import base64
import hashlib
import ipaddress
import json
import os
from pathlib import Path
import secrets
import shutil
import stat
import subprocess
import sys
import time

from build import CORE, ROOT, HOST, clean_source, compile_host
from runtime import inventory, prepare, require


def isolated(env):
    require(os.name == "nt" and env.get("GITHUB_ACTIONS") == "true"
            and env.get("RUNNER_ENVIRONMENT") == "github-hosted"
            and env.get("TAOMNI_QA_BROWSER_LAB") == "disposable-runner"
            and not any(env.get("TAOMNI_QA_BROWSER_" + key)
                        for key in ("PUBLIC", "DIAGNOSTIC", "COMPAT", "COMPAT_STAGE")),
            "Only the disposable restricted Windows runner may host this fixture")


def workbench(scratch, cache, env, output):
    isolated(env)
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "windows"))
    from product_stage import STAGE, local_ports
    from product_package import ARTIFACTS, build, install, receipt
    from package_qa import disposable_root
    source = clean_source()
    raw, files = prepare(cache, scratch / "runtime", False)
    index, pin = inventory(raw, files, local_ports({}))
    STAGE.mkdir(parents=True, exist_ok=False)
    require(STAGE.resolve() == STAGE, "Indirect workbench inventory")
    (STAGE / "cef-index.json").write_bytes(index)
    for name, (file, _) in files.items():
        destination = STAGE / "runtime" / name
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(file, destination)
    subprocess.run(["pnpm.cmd", "exec", "vite", "build", "--config",
                    "src-tauri/plugins/tao-browser/vite.config.ts"], cwd=ROOT, check=True)
    host = compile_host(CORE, ARTIFACTS / "controlled-host", pin, workbench=True)
    require(host.name == HOST and clean_source() == source, "Unstable comparison host")
    result = build(host)
    subprocess.run(["cargo", "fetch", "--locked", "--target", "x86_64-pc-windows-msvc"],
                   cwd=CORE, check=True)
    with disposable_root() as root:
        install(result, root)
    record = receipt(result)
    require(not root.exists() and record["inventory"] == pin, "Unexpected installed inventory")
    env["TAOMNI_CEF_WORKBENCH_PIN"] = ":".join([
        record["workbench"]["sha256"], record["workbench"]["public"],
        *(str(record[k]) for k in ("site", "tls", "reject", "proxy"))])
    env["TAOMNI_CEF_WORKBENCH_SNAPSHOT"] = result.name
    env["TAOMNI_QA_CEF_WINDOWS_OS_INPUT"] = "1"
    shutil.copyfile(result / "receipt.json", output / "workbench.json")
    shutil.copyfile(STAGE / "cef-index.json", output / "cef-index.json")


def leaf(der):
    """Only a new, self-signed localhost leaf from the WIN-007 generator."""
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import ec
    from cryptography.x509.oid import ExtendedKeyUsageOID, NameOID
    cert = x509.load_der_x509_certificate(der)
    require(der == cert.public_bytes(serialization.Encoding.DER)
            and cert.subject == cert.issuer == x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "localhost")])
            and isinstance(cert.public_key(), ec.EllipticCurvePublicKey)
            and isinstance(cert.public_key().curve, ec.SECP256R1)
            and isinstance(cert.signature_hash_algorithm, hashes.SHA256), "Unexpected test server identity")
    cert.verify_directly_issued_by(cert)
    now = datetime.now(timezone.utc)
    require(now - timedelta(minutes=5) <= cert.not_valid_before_utc <= now < cert.not_valid_after_utc
            <= now + timedelta(minutes=10) and cert.not_valid_after_utc - cert.not_valid_before_utc
            == timedelta(minutes=11), "Unexpected test certificate lifetime")
    expected = (
        (True, x509.BasicConstraints(ca=False, path_length=None)),
        (True, x509.KeyUsage(True, False, False, False, False, False, False, False, False)),
        (True, x509.ExtendedKeyUsage([ExtendedKeyUsageOID.SERVER_AUTH])),
        (False, x509.SubjectAlternativeName([
            x509.DNSName("localhost"), x509.IPAddress(ipaddress.ip_address("127.0.0.1"))])),
    )
    require(tuple((e.critical, e.value) for e in cert.extensions) == expected, "Wrong server constraints")
    # SHA-1 here is only the CryptoAPI certificate store index. Equality
    # and the fixture's handshake both use the exact DER and SHA-256.
    return cert.fingerprint(hashes.SHA1()).hex().upper(), hashlib.sha256(der).hexdigest().upper()


def contains(thumb, digest):
    code = ("$ErrorActionPreference='Stop';$path='Cert:\\CurrentUser\\Root\\"
            + thumb + "';if(Test-Path $path){$leaf=Get-Item $path;"
            "if($leaf.HasPrivateKey){throw 'Unexpected key'};"
            "[BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($leaf.RawData)).Replace('-','')}")
    value = subprocess.check_output(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", code],
                                    text=True, timeout=15).strip()
    require(value in ("", digest), "Certificate changed during the trust check")
    return bool(value)


def trust(der, operation):
    require(operation in ("add", "check", "remove"), "Unsupported leaf action")
    code = ("$ErrorActionPreference='Stop';"
            "$leaf=[Security.Cryptography.X509Certificates.X509Certificate2]::new("
            "[Convert]::FromBase64String('" + base64.b64encode(der).decode("ascii") + "'));"
            "if($leaf.HasPrivateKey){throw 'Unexpected private key'};"
            "$store=[Security.Cryptography.X509Certificates.X509Store]::new('Root','CurrentUser');"
            "try{$store.Open('ReadWrite');")
    if operation == "add":
        code += "if($leaf.Verify()){throw 'Already trusted'};$store.Add($leaf);"
    elif operation == "remove":
        code += "$store.Remove($leaf);"
    else:
        code += "if(!$leaf.Verify()){throw 'Leaf trust did not take effect'};"
    code += "}finally{$store.Close();$leaf.Dispose()}"
    subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", code],
                   check=True, timeout=30)


def ordinary(path):
    info = path.lstat()
    require(path.resolve(strict=True) == path and stat.S_ISREG(info.st_mode) and info.st_nlink == 1
            and info.st_size <= 8192, "Unexpected public certificate exchange")
    return path.read_bytes()


def wait_for(process, file, seconds):
    until = time.monotonic() + seconds
    while not file.exists():
        require(process.poll() is None and time.monotonic() < until, "Trust exchange incomplete")
        time.sleep(.1)
    return ordinary(file)


def publish(path, data):
    temp = path.with_suffix(".tmp")
    with temp.open("xb") as out:
        out.write(data)
    temp.rename(path)


def with_controller(command, env, output):
    """Manage leaf trust in a process independent of the runner and all JS."""
    isolated(env)
    directory = ROOT / "qa-ui-auto-report/_local" / ("bv2-https-" + secrets.token_hex(16))
    directory.mkdir()
    require(directory == directory.resolve(strict=True), "Redirected certificate exchange")
    env["TAOMNI_QA_CEF_HTTPS_CONTROL"] = directory.name
    # The controller consumes only the verified bytes in memory, never
    # a second read from a mutable file in the exchange directory.
    with subprocess.Popen(list(map(str, command)), env=env, cwd=ROOT) as process:
        try:
            der = wait_for(process, directory / "leaf.der", 3600)
            thumb, digest = leaf(der)
            pin = digest.encode("ascii")
            require(not contains(thumb, digest), "Server leaf is already installed")
            try:
                trust(der, "add")
                require(contains(thumb, digest), "Temporary localhost trust failed")
                trust(der, "check")
                publish(directory / "ready", pin)
                require(wait_for(process, directory / "completed", 420) == pin,
                        "The client completed a different leaf")
            finally:
                if contains(thumb, digest):
                    trust(der, "remove")
                require(not contains(thumb, digest), "Temporary localhost trust was retained")
            publish(directory / "restored", pin)
            (output / "https-controller.json").write_text(
                json.dumps({"subject": "localhost", "sha256": digest, "restored": True}), encoding="utf-8")
            return process.wait(timeout=360)
        except BaseException:
            if process.poll() is None:
                process.terminate()
            raise
