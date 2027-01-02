"""Local origin addresses and short-lived, profile-scoped comparison trust.

The reserved example.org endpoints are configured before a URL is published.
They are reachable only via loopback in a private Linux namespace or via
session-owned aliases in a disposable hosted image. Tests do not ignore TLS.
"""
from __future__ import annotations

from contextlib import ExitStack
from datetime import datetime, timedelta, timezone
import ipaddress
import json
import os
from pathlib import Path
import platform
import secrets
import socket
import ssl
import subprocess
import tempfile

from .package import check

IP = "93.184.216.34"
V6 = "2606:2800:220:1:248:1893:25c8:1946"
HTTP, TLS, INVALID, STUN, TURN, RTC = range(38573, 38579)
PROXY, SOCKS, AUTH, SYSTEM = range(38680, 38684)
SYSTEM_NAME = platform.system()


def command(*args, stdin=None):
    return subprocess.run(list(map(str, args)), input=stdin, text=True, check=True, timeout=25,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE).stdout


def powershell(code):
    return command("powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
                   "$ErrorActionPreference='Stop';" + code).strip()


def hosted():
    return (os.getenv("GITHUB_ACTIONS") == "true" and os.getenv("RUNNER_ENVIRONMENT") == "github-hosted"
            and os.getenv("TAOMNI_QA_BROWSER_LAB") == "disposable-runner")


def isolated_interfaces():
    links = socket.if_nameindex()
    if os.getenv("TAOMNI_QA_BROWSER_LAB_ICE") != "1":
        return links == [(1, "lo")]
    if links != [(1, "lo"), (2, "rtc0")]:
        return False
    # A name alone does not prove isolation. Reject a renamed veth, a
    # bridge, a second address or a route to any non-local destination.
    info = json.loads(command("ip", "-j", "-d", "address", "show", "dev", "rtc0"))
    if len(info) != 1:
        return False
    link = info[0]
    addresses = [(row.get("family"), row.get("local"), row.get("prefixlen"))
                 for row in link.get("addr_info", [])]
    return (link.get("linkinfo", {}).get("info_kind") == "dummy" and "master" not in link
            and addresses == [("inet", "192.0.2.8", 32)]
            and all(not command("ip", family, "route", "show", "table", "main", "dev", "rtc0")
                    for family in ("-4", "-6")))


def scoped_aliases(stack: ExitStack, name):
    if SYSTEM_NAME == "Linux":
        check(os.getuid() != 0 and os.getenv("TAOMNI_QA_BROWSER_LAB") == str(Path("/proc/self/ns/net").stat().st_ino)
              and isolated_interfaces() and not command("ip", "route", "show", "default")
              and not command("ip", "-6", "route", "show", "default"),
              "A controlled Linux origin requires the lab's route-free private network namespace")
    else:
        check(hosted() and not os.getenv("TAOMNI_QA_BROWSER_PUBLIC"),
              "The controlled aliases require a dedicated, disposable hosted image")
        if SYSTEM_NAME == "Darwin":
            for version, address in [("inet", IP), ("inet6", V6)]:
                command("sudo", "-n", "ifconfig", "lo0", version, address,
                        *(["netmask", "255.255.255.255"] if version == "inet" else ["prefixlen", "128"]), "alias")
                stack.callback(command, "sudo", "-n", "ifconfig", "lo0", version, address, "-alias")
            host_path = Path("/etc/hosts").resolve()
        else:
            check(SYSTEM_NAME == "Windows", "Unavailable platform")
            for address, prefix in [(IP, 32), (V6, 128)]:
                powershell(f"New-NetIPAddress -InterfaceIndex 1 -IPAddress '{address}' "
                           f"-PrefixLength {prefix} -PolicyStore ActiveStore | Out-Null")
                stack.callback(powershell, f"Remove-NetIPAddress -InterfaceIndex 1 -IPAddress '{address}' "
                               "-PolicyStore ActiveStore -Confirm:$false")
            host_path = Path(os.environ["SystemRoot"]) / "System32/drivers/etc/hosts"
        alias = f"\n{IP} {name}\n{V6} {name}\n127.0.0.1 private-{name}\n::1 private-{name}\n"
        if SYSTEM_NAME == "Darwin":
            command("sudo", "-n", "tee", "-a", host_path, stdin=alias)
            stack.callback(command, "sudo", "-n", "sed", "-E", "-i", "", "/ (private-)*" + name.replace(".", r"\.") + "$/d", host_path)
        else:
            original = host_path.read_bytes()
            suffix = alias.encode("ascii")
            def restore_hosts():
                check(host_path.read_bytes() == original + suffix, "The owned host mapping has changed")
                host_path.write_bytes(original)
            with host_path.open("ab") as stream:
                stream.write(suffix)
            stack.callback(restore_hosts)
    for family, addr in [(socket.AF_INET, IP), (socket.AF_INET6, V6)]:
        with socket.socket(family, socket.SOCK_STREAM) as probe:
            probe.bind((addr, 0))
    answers = {str(ipaddress.ip_address(entry[4][0])) for entry in socket.getaddrinfo(name, TLS)}
    check(answers == {IP, V6}, "Expected only the two owned local aliases")


def private_dir(path: Path):
    check(path.resolve() == path, "Indirect QA directory")
    path.mkdir(mode=0o700, parents=True, exist_ok=True)
    check(path.is_dir() and path.resolve(strict=True) == path, "Unstable QA directory")
    return path


def nss(home, cert, label):
    directory = private_dir(home / ".pki/nssdb")
    check(not list(directory.iterdir()), "Only an empty disposable NSS store may receive fixture trust")
    spec = "sql:" + str(directory)
    command("certutil", "-N", "-d", spec, "--empty-password")
    command("certutil", "-A", "-d", spec, "-n", label, "-t", "C,,", "-i", cert)
    check(label in command("certutil", "-L", "-d", spec), "The disposable user trust store rejected its root")


def certificates(base, name):
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import ec
    from cryptography.x509.oid import ExtendedKeyUsageOID, NameOID

    label = "Tao disposable comparison " + secrets.token_hex(8)
    ca = ec.generate_private_key(ec.SECP256R1())
    now = datetime.now(timezone.utc)
    def subject(text):
        return x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, text)])
    def issue(key, cn, *, root=False, valid=False):
        record = (x509.CertificateBuilder().subject_name(subject(cn)).issuer_name(subject(label))
                  .public_key(key.public_key()).serial_number(x509.random_serial_number())
                  .not_valid_before(now - timedelta(minutes=10)).not_valid_after(now + timedelta(hours=8))
                  .add_extension(x509.BasicConstraints(ca=root, path_length=0 if root else None), critical=True)
                  .add_extension(x509.SubjectKeyIdentifier.from_public_key(key.public_key()), critical=False))
        if root:
            record = record.add_extension(x509.KeyUsage(False, False, False, False, False, True, True, False, False), True)
        else:
            names = [x509.DNSName(cn)]
            if valid:
                names += [x509.IPAddress(ipaddress.ip_address(addr)) for addr in (IP, V6)]
            record = (record.add_extension(x509.SubjectAlternativeName(names), critical=False)
                      .add_extension(x509.ExtendedKeyUsage([ExtendedKeyUsageOID.SERVER_AUTH]), critical=False)
                      .add_extension(x509.AuthorityKeyIdentifier.from_issuer_public_key(ca.public_key()), False))
        return record.sign(ca, hashes.SHA256())
    pem = serialization.Encoding.PEM
    root = issue(ca, label, root=True)
    path = base / "test.pem"
    path.write_bytes(root.public_bytes(pem))
    files = []
    for good in (True, False):
        key = ec.generate_private_key(ec.SECP256R1())
        cert = issue(key, name if good else "wrong.invalid", valid=good)
        crt, private = base / f"cert-{int(good)}.pem", base / f"key-{int(good)}.pem"
        crt.write_bytes(cert.public_bytes(pem))
        private.write_bytes(key.private_bytes(pem, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
        files.append(server(crt, private))
    # SHA-1 is a store lookup identifier only. The signature uses SHA-256.
    return path, root.fingerprint(hashes.SHA1()).hex().upper(), label, files


def server(crt, private):
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.minimum_version = ssl.TLSVersion.TLSv1_2
    tls.load_cert_chain(crt, private)
    return tls, crt, private


def install(stack, profile, cert, fingerprint, label, name):
    check(SYSTEM_NAME == "Linux", "Hosted HTTPS trust must be prepared before the campaign")
    nss(private_dir(profile / "data/cef/.home"), cert, label)


class Access:
    def __init__(self, case, *, secure=True):
        check(not os.getenv("TAOMNI_QA_BROWSER_PUBLIC") and case.number in (*range(1, 12), *range(14, 27), 30, 33, 34, 35), "Public and local labs cannot mix")
        if secure:
            check(case.number not in (6, 7), "Diagnostics cannot import fixture roots")
        if secure and SYSTEM_NAME != "Linux":
            from .runner_trust import read as read_prepared
            folder, record = read_prepared(case.number)
            self.token = record["token"]
        else:
            self.token = secrets.token_hex(8)
        self.name = self.token + ".bv3.example.org"
        self.base = Path(case.stack.enter_context(tempfile.TemporaryDirectory(prefix="bv3-net-"))).resolve()
        self.secure = secure
        scoped_aliases(case.stack, self.name)
        if secure:
            if SYSTEM_NAME == "Linux":
                self.cert, fingerprint, self.label, files = certificates(self.base, self.name)
                install(case.stack, case.package.home, self.cert, fingerprint, self.label, self.name)
            else:
                self.cert, self.label = folder / "test.pem", record["label"]
                files = [server(folder / f"cert-{k}.pem", folder / f"key-{k}.pem") for k in (1, 0)]
            (self.tls, self.leaf, self.key), (self.invalid, _, _) = files
            if SYSTEM_NAME == "Windows" and case.number in (3, 4, 5, 35):
                self.reference_hello = 0

                def client_hello(_channel, hostname, _context):
                    if hostname == self.name:
                        self.reference_hello = min(self.reference_hello + 1, 1000)

                self.tls.sni_callback = client_hello

    def origin(self, name=None, *, secure=True):
        host = name or self.name
        if ":" in host:
            host = f"[{host}]"
        return f"https://{host}:{TLS}" if secure else f"http://{host}:{HTTP}"
