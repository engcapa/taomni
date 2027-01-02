"""Run a controlled Linux comparison with a private loopback network and resolver.

No interface, route, trust store, resolver configuration or kernel setting in
the caller's namespaces changes. The public website matrix never enters here.
"""
from __future__ import annotations

import os
from pathlib import Path
import socket
import stat
import subprocess
import sys
import tempfile
import threading

ADDRESS = "93.184.216.34"
V6 = "2606:2800:220:1:248:1893:25c8:1946"


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def execute(*cmd):
    subprocess.run(cmd, check=True)


def namespace(name):
    return Path("/proc/self/ns", name).stat().st_ino


def file_portals():
    # Check host ownership before --map-current-user makes root unrepresentable.
    # In the child only the same executable inode on this mount may own a picker.
    trusted = []
    for directory in ("/usr/libexec", "/usr/lib"):
        path = Path(directory, "xdg-desktop-portal-gtk")
        try:
            image = path.lstat()
        except FileNotFoundError:
            continue
        if (stat.S_ISREG(image.st_mode) and image.st_uid == 0 and not image.st_mode & 0o022
                and path.resolve() == path and not os.access(path, os.W_OK)
                and all(p.stat().st_uid == 0 and not os.access(p, os.W_OK) for p in path.parents)):
            trusted.append(f"{image.st_dev}:{image.st_ino}:{image.st_ctime_ns}")
    return ",".join(trusted)


def receive(sock, stopping, path):
    from dnslib import A, AAAA, DNSError, DNSRecord, QTYPE, RCODE, RR
    sock.settimeout(.2)
    with path.open("xb", buffering=0) as report:
        while not stopping.is_set():
            try:
                body, peer = sock.recvfrom(4096)
            except TimeoutError:
                continue
            if peer[0] != "127.0.0.1":
                continue
            try:
                request = DNSRecord.parse(body)
                if request.header.qr or len(request.questions) != 1:
                    continue
                name = str(request.q.qname).lower()
                qtype = request.q.qtype
                reply = request.reply()
                # Only fixture names resolve. Never forward queries or
                # record unrelated names from the browser or desktop.
                parts = name.split(".")
                forbidden = parts[0].startswith("private-")
                if forbidden:
                    parts[0] = parts[0].removeprefix("private-")
                owned = (len(parts) == 5 and parts[1:] == ["bv3", "example", "org", ""]
                         and len(parts[0]) == 16
                         and all(c in "0123456789abcdef" for c in parts[0]))
                if owned:
                    if qtype in (QTYPE.A, QTYPE.AAAA):
                        addr = (A("127.0.0.1" if forbidden else ADDRESS) if qtype == QTYPE.A
                                else AAAA("::1" if forbidden else V6))
                        reply.add_answer(RR(request.q.qname, qtype, rdata=addr, ttl=2))
                        label = ("private-" if forbidden else "") + parts[0]
                        report.write(f"{label} {qtype}\n".encode("ascii"))
                else:
                    reply.header.rcode = RCODE.NXDOMAIN
                sock.sendto(reply.pack(), peer)
            except (DNSError, ValueError, IndexError, UnicodeError):
                continue


def run_internal(net, mounts, command):
    require(namespace("net") != net and namespace("mnt") != mounts
            and socket.if_nameindex() == [(1, "lo")], "expected a fresh network and mount namespace")
    execute("mount", "--make-rprivate", "/")
    execute("ip", "link", "set", "dev", "lo", "up")
    execute("ip", "address", "add", ADDRESS + "/32", "dev", "lo")
    execute("ip", "-6", "address", "add", V6 + "/128", "dev", "lo", "nodad")
    if os.getenv("TAOMNI_QA_BROWSER_LAB_ICE") == "1":
        # Chromium excludes loopback from ICE gathering. A kernel dummy
        # has no peer or uplink. Assign one TEST-NET-1 host, no prefix
        # route, no IPv6 autoconfiguration, no gateway or forwarding.
        # All comparison servers remain on lo.
        execute("ip", "link", "add", "rtc0", "type", "dummy")
        execute("ip", "link", "set", "dev", "rtc0", "addrgenmode", "none")
        execute("ip", "link", "set", "dev", "rtc0", "up")
        execute("ip", "address", "add", "192.0.2.8/32", "dev", "rtc0")
    with tempfile.TemporaryDirectory(prefix="bv3-lab-") as raw, \
            socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        root = Path(raw).resolve()
        resolver = root / "resolv.conf"
        resolver.write_text("nameserver 127.0.0.1\noptions ndots:1 timeout:1 attempts:2\n", encoding="ascii")
        target = Path("/etc/resolv.conf").resolve(strict=True)
        execute("mount", "--bind", str(resolver), str(target))
        sock.bind(("127.0.0.1", 53))
        # Drop all namespace capabilities before accepting any resolver
        # traffic or starting the QA desktop. Leave no privileged helper.
        sock.set_inheritable(True)
        raw_child = [sys.executable, str(Path(__file__).resolve()), "--resolve",
                     str(sock.fileno()), str(root), *command]
        result = subprocess.run(["setpriv", "--bounding-set=-all", "--inh-caps=-all",
                                 "--ambient-caps=-all", *raw_child], pass_fds=[sock.fileno()])
        return result.returncode


def run_unprivileged(fd, directory, command):
    links = [(1, "lo")]
    if os.getenv("TAOMNI_QA_BROWSER_LAB_ICE") == "1":
        links.append((2, "rtc0"))
    require(socket.if_nameindex() == links and len(command) > 0, "unexpected isolated network interfaces")
    for row in Path("/proc/self/status").read_text().splitlines():
        if row.startswith(("CapInh:", "CapAmb:", "CapPrm:", "CapEff:")):
            require(int(row.split()[1], 16) == 0, "the comparison must run without capabilities")
    sock = socket.socket(fileno=fd)
    sock.set_inheritable(False)
    require(sock.getsockname() == ("127.0.0.1", 53), "unexpected resolver descriptor")
    path = directory / "receipts"
    stopping = threading.Event()
    dns = threading.Thread(target=receive, args=(sock, stopping, path))
    dns.start()
    try:
        os.environ["TAOMNI_QA_BROWSER_LAB"] = str(namespace("net"))
        os.environ["TAOMNI_QA_BROWSER_DNS"] = str(path)
        return subprocess.run(command).returncode
    finally:
        stopping.set()
        dns.join(timeout=3)
        sock.close()
        require(path.is_file() and not dns.is_alive(), "controlled resolver missing or unresponsive")


def main(args):
    require(sys.platform == "linux" and os.getuid() != 0 and args and not os.getenv("TAOMNI_QA_BROWSER_PUBLIC"),
            "the lab requires an unprivileged Linux comparison without public navigation")
    if args[0] == "--internal":
        return run_internal(int(args[1]), int(args[2]), args[3:])
    if args[0] == "--resolve":
        return run_unprivileged(int(args[1]), Path(args[2]), args[3:])
    require(args[0] == "--" and len(args) >= 2, "use linux_lab.py -- <command> [arguments]")
    for name in list(os.environ):
        if name.lower() in {"http_proxy", "https_proxy", "all_proxy", "no_proxy"}:
            os.environ.pop(name)
    os.environ["TAOMNI_QA_BROWSER_FILE_PORTALS"] = file_portals()
    return subprocess.run(["unshare", "--map-current-user", "--mount", "--net", "--keep-caps", "--fork",
                           "--kill-child=SIGKILL", sys.executable, str(Path(__file__).resolve()), "--internal",
                           str(namespace("net")), str(namespace("mnt")), *args[1:]]).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
