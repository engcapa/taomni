"""Observe four exact loopback listeners alongside the installed browser."""
from contextlib import ExitStack
from hashlib import sha256
import json
import os
from pathlib import Path
import platform
import re
import select
import socket
import socketserver
import sys
import threading
import time

from native_build import ROOT
from tauri_webdriver import native_binary
from ..steps import StepError
from . import browser_windows_secure as secure
from .browser_windows_peer import owns_connection
from .browser_windows_workbench import OBSERVE, install_snapshot, restricted

ROUTES = "TC-BV2-WIN-006"
TRUST = "TC-BV2-WIN-007"
FLOWS = {
    ROUTES: ("invalid", "end-invalid", "direct", "end-direct", "application", "end-application",
             "independent", "end-independent", "refused", "end-refused", "recovery", "end-recovery"),
    TRUST: ("trusted", "end-trusted", "tunneled", "end-tunneled"),
}
COLORS = {"direct": "123456", "application": "234567", "independent": "345678",
          "recovery": "456789", "trusted": "56789a", "tunneled": "6789ab"}
MESSAGES = {
    "certificate": ("The certificate could not be verified. Check the address.",
                    "无法验证网站证书，请检查地址。"),
    "proxy": ("The proxy connection failed. Check your proxy settings.",
              "代理连接失败，请检查代理设置。"),
}
STATUS = OBSERVE.replace("return {pixel,", """
const error=area.querySelector("[data-navigation-error]");
return {issue:error?.dataset.navigationError, message:error?.innerText,
  selectable:error && getComputedStyle(error).userSelect==="text", pixel,""")


def tls_context():
    # Import the existing leaf generator only in the Windows native case.
    search = list(sys.path)
    try:
        sys.path.insert(0, str(ROOT / "qa-ui-auto-tests/native/browser-v2/windows"))
        from origins import server_context
        return server_context()
    finally:
        sys.path[:] = search


def exchange_dir():
    name = os.environ.get("TAOMNI_QA_CEF_HTTPS_CONTROL", "")
    if not re.fullmatch("bv2-https-[a-f0-9]{32}", name):
        raise StepError("An independent, authorized local HTTPS controller is required")
    path = ROOT / "qa-ui-auto-report/_local" / name
    if path.resolve(strict=True) != path or any(path.iterdir()):
        raise StepError("Expected a new private exchange directory")
    return path


def publish(path, content):
    pending = path.with_suffix(".writing")
    with pending.open("xb") as f:
        f.write(content)
    pending.rename(path)


def receipt(path, pin, timeout=110):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        if path.exists():
            if (path.resolve() != path or path.stat().st_nlink != 1
                    or path.read_bytes() != pin):
                raise StepError("Wrong temporary localhost certificate receipt")
            return
        time.sleep(0.15)
    raise StepError("Temporary localhost certificate receipt missing")


class Listener(socketserver.ThreadingTCPServer):
    allow_reuse_address = False
    daemon_threads = False

    def __init__(self, network, key):
        self.network, self.key = network, key
        super().__init__(("127.0.0.1", network.ports[key]), Request)
        self.thread = threading.Thread(target=self.serve_forever, args=(0.05,), daemon=True)
        self.thread.start()

    def close(self):
        self.shutdown()
        self.thread.join()
        self.server_close()

    def handle_error(self, request, client_address):
        self.network.reject(self.key + "-" + type(sys.exception()).__name__)


def read_request(peer):
    data = bytearray()
    while b"\r\n\r\n" not in data:
        fragment = peer.recv(4096)
        if not fragment:
            raise EOFError()
        data.extend(fragment)
        if len(data) > 16384:
            raise ValueError()
    first, *fields = bytes(data).split(b"\r\n\r\n", 1)[0].split(b"\r\n")
    hosts = []
    for item in fields:
        key, sep, value = item.partition(b":")
        if (not sep or not key or key.strip() != key
                or key.lower() in (b"authorization", b"proxy-authorization")):
            raise ValueError()
        if key.lower() == b"host":
            hosts.append(value.strip())
    if len(hosts) != 1:
        raise ValueError()
    return first, hosts[0]


# Require two independent worker replies before exposing the expected pixel.
# No worker connects to any remote service or receives a browser capability.
HTTP_PAGE = """<!doctype html><meta charset="utf-8">
<script>
function restricted(scope = globalThis, checkDescriptor = false) {
  return ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCIceTransport",
          "RTCDtlsTransport", "RTCSctpTransport", "WebTransport"]
    .every(key => {
      if (typeof scope[key] !== "undefined") return false;
      if (!checkDescriptor) return true;
      const descriptor = Object.getOwnPropertyDescriptor(scope, key);
      return descriptor?.configurable === false && descriptor.writable === false &&
             !Reflect.deleteProperty(scope, key) && !Reflect.set(scope, key, null);
    });
}
function program(source) {
  return URL.createObjectURL(new Blob([restricted.toString(), "\\n", source],
                                      {type: "text/javascript"}));
}
async function verify() {
  if (!restricted(window, true)) throw Error("Unexpected page transport");
  // Exercise synchronously created child contexts without any extra request.
  const child = document.createElement("iframe");
  child.hidden = true;
  document.documentElement.appendChild(child);
  try {
    if (!restricted(child.contentWindow, true)) throw Error("Unexpected frame transport");
  } finally {
    child.remove();
  }
  const first = program("postMessage({kind:'dedicated', ok:restricted()})");
  const second = program("onconnect=e=>e.ports[0].postMessage({kind:'shared', ok:restricted()})");
  const dedicated = new Worker(first);
  const shared = new SharedWorker(second);
  function reply(owner, port, kind) {
    return new Promise((resolve, reject) => {
      owner.onerror = port.onmessageerror = reject;
      port.onmessage = e => e.data?.kind === kind && e.data.ok === true ? resolve() : reject();
    });
  }
  try {
    await Promise.all([reply(dedicated, dedicated, "dedicated"),
                       reply(shared, shared.port, "shared")]);
    document.documentElement.style.background = "#INITIAL";
  } finally {
    dedicated.terminate();
    shared.port.close();
    URL.revokeObjectURL(first);
    URL.revokeObjectURL(second);
  }
}
verify().catch(() => document.documentElement.style.background = "#ad1024");
</script>"""


def document(peer, phase, port=None):
    http = phase in {"direct", "application", "independent", "recovery"}
    body = (HTTP_PAGE if http else secure.SECURE_PAGE).replace("INITIAL", COLORS[phase]).encode("utf8")
    workers = b"; worker-src blob:"
    if not http:
        if type(port) is not int or not 1024 <= port <= 65535:
            raise ValueError("Expected the reserved loopback TLS port")
        workers += b"; connect-src 'self'\r\nAlt-Svc: h3=\":" + str(port).encode() + b"\"; ma=60"
    time.sleep(0.16)
    peer.sendall(b"HTTP/1.1 200 OK\r\nCache-Control: no-store\r\nConnection: close\r\n"
                 b"Content-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; "
                 b"style-src 'unsafe-inline'" + workers + b"\r\nContent-Type: text/html; charset=utf-8\r\n"
                 b"Content-Length: " + str(len(body)).encode() + b"\r\n\r\n" + body)


def tunnel(peer, port):
    # Never resolve or connect to an authority derived from a request line.
    with socket.create_connection(("127.0.0.1", port), timeout=4) as origin:
        peer.sendall(b"HTTP/1.1 200 Connection Established\r\n\r\n")
        deadline = time.monotonic() + 6
        while time.monotonic() < deadline:
            for source in select.select([peer, origin], [], [], 0.1)[0]:
                data = source.recv(16384)
                if not data:
                    return
                (peer if source is origin else origin).sendall(data)


def desktop_connection(peer, desktop):
    return owns_connection(peer, desktop)


class Request(socketserver.BaseRequestHandler):
    def handle(self):
        n, key, peer = self.server.network, self.server.key, self.request
        peer.settimeout(4)
        try:
            if key in ("tls", "reject"):
                self.tls(n, key, peer)
                return
            first, host = read_request(peer)
            if host in (n.site, n.authority):
                if not owns_connection(peer, n.module):
                    n.reject(key + "-unverified-peer")
                    return
                n.module_connections += 1
            if key == "site" and host == n.site:
                for phase in ("direct", "recovery"):
                    if first == b"GET /" + phase.encode() + b" HTTP/1.1":
                        n.events.append(phase)
                        return document(peer, phase)
            if key == "proxy" and host == n.site:
                for phase in ("application", "independent"):
                    if first == b"GET http://" + n.site + b"/" + phase.encode() + b" HTTP/1.1":
                        n.events.append(phase)
                        return document(peer, phase)
            if key == "proxy" and host == n.authority and first == b"CONNECT " + host + b" HTTP/1.1":
                if n.trusted:
                    n.events.append("connect")
                    return tunnel(peer, n.ports["tls"])
                n.events.append("refused")
                return peer.sendall(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n"
                                    b"Connection: close\r\n\r\n")
            # The desktop updater and catalog share Settings. Refuse them
            # locally. The plugin and CEF must never request either authority.
            if (key == "proxy" and host == b"github.com:443"
                    and first == b"CONNECT github.com:443 HTTP/1.1"
                    and desktop_connection(peer, n.desktop)):
                n.rejected_updates.append(True)
                return peer.sendall(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n"
                                    b"Connection: close\r\n\r\n")
            reason = "unexpected-authority" if host not in (n.site, n.authority) else "unexpected-target"
            n.reject(key + "-" + reason)
        except (EOFError, OSError):
            pass  # A speculative connection may close without a request.

    def tls(self, n, key, peer):
        from OpenSSL import SSL
        peer.setblocking(True)
        for option in (socket.SO_RCVTIMEO, socket.SO_SNDTIMEO):
            peer.setsockopt(socket.SOL_SOCKET, option, 3500)
        if not peer.recv(1, socket.MSG_PEEK):
            return
        if key == "tls" and not n.trusted:
            n.reject("tls-unexpected-direct")
            return
        # The initial request can race ahead of the assertion step. The
        # preceding close must already have committed both direct steps.
        tunneled = key == "tls" and n.phase == FLOWS[TRUST].index("tunneled")
        if tunneled:
            if not owns_connection(peer, fixture=True):
                n.reject("tls-wrong-tunnel-owner")
                return
            n.tunnel_connections += 1
        else:
            if not owns_connection(peer, n.module):
                n.reject(key + "-unverified-peer")
                return
            n.module_connections += 1
        stream = SSL.Connection(n.contexts[key], peer)
        stream.set_accept_state()
        try:
            stream.do_handshake()
        except SSL.Error:
            if key == "reject":
                n.events.append("invalid")
            return
        if key == "reject":
            n.reject("invalid-certificate-accepted")
            return
        try:
            first, host = read_request(stream)
            for phase in ("trusted", "tunneled"):
                if host == n.authority and first == b"GET /" + phase.encode() + b" HTTP/1.1":
                    n.events.append(phase)
                    document(stream, phase, n.ports["tls"])
                    stream.shutdown()
                    return
            result = secure.report(first, host, n.authority)
            if result and result[0] not in n.workers:
                phase, dedicated, shared, frame = result
                n.workers[phase] = {"dedicated": dedicated, "shared": shared, "frame": frame}
                n.events.append(phase + "-result")
                stream.sendall(b"HTTP/1.1 204 No Content\r\nCache-Control: no-store\r\n"
                               b"Connection: close\r\n\r\n")
                stream.shutdown()
                return
            n.reject("unexpected-https-request")
        except SSL.Error:
            pass


class Network:
    def __init__(self, package, trusted):
        self.ports = {k: int(package[k]) for k in ("site", "proxy", "tls", "reject")}
        self.trusted = trusted
        self.site = f"document.taomni.test:{self.ports['site']}".encode()
        self.authority = f"127.0.0.1:{self.ports['tls']}".encode()
        self.contexts = {"reject": tls_context()[0]}
        self.failed = threading.Event()
        self.violations = []
        self.rejected_updates = []
        self.workers, self.udp = {}, None
        self.events, self.expected = [], []
        self.module_connections = self.tunnel_connections = 0
        self.phase = 0
        self.stack = ExitStack()
        self.control = exchange_dir() if trusted else None

    def reject(self, reason):
        self.violations.append(reason)
        self.failed.set()

    def authorize(self, owner):
        context, public = tls_context()
        self.contexts["tls"] = context
        del context
        pin = sha256(public).hexdigest().upper().encode()
        self.stack.callback(self.restore, owner, pin)
        publish(self.control / "leaf.der", public)
        receipt(self.control / "ready", pin, timeout=240)

    def restore(self, owner, pin):
        self.contexts.clear()
        publish(self.control / "completed", pin)
        receipt(self.control / "restored", pin)
        publish(Path(owner.case_dir) / "https-restored.json",
                json.dumps({"certificateSha256": pin.decode(), "restored": True}).encode())

    def listen(self):
        if self.trusted:
            self.udp = secure.DatagramGuard(self.ports["tls"])
            self.stack.callback(self.udp.close)
        for key in self.ports:
            server = Listener(self, key)
            self.stack.callback(server.close)


def setup(owner):
    if (owner.case_id not in FLOWS or tuple(owner.fixtures) != ("reset_db", "browser_windows_network")
            or owner.cfg["app"]["mode"] != "native" or platform.system() != "Windows"
            or platform.machine() != "AMD64"):
        raise StepError("Expected the pinned Windows network case")
    package = install_snapshot(owner)
    n = Network(package, owner.case_id == TRUST)
    n.desktop = Path(native_binary(owner.cfg)).resolve(strict=True)
    n.module = owner.workbench_host
    owner.network_case = n
    try:
        if n.trusted:
            n.authorize(owner)
        n.listen()
    except BaseException:
        n.stack.close()
        raise
    owner.values.update(
        route_site="http://" + n.site.decode(), route_secure="https://" + n.authority.decode(),
        route_invalid="https://127.0.0.1:" + str(n.ports["reject"]),
        route_proxy_port=str(n.ports["proxy"]),
    )


def verified_connections(n):
    # Each CONNECT is a host stream. The fixture opens one separate stream
    # to the TLS origin for that tunnel. No direct engine stream is allowed.
    return (n.tunnel_connections == n.expected.count("connect")
            and n.module_connections + n.tunnel_connections == len(n.expected))


def teardown(owner):
    n = getattr(owner, "network_case", None)
    if n:
        n.stack.close()
        if n.failed.is_set() or n.events != n.expected or not verified_connections(n):
            raise StepError("Unapproved, late or missing local network activity")


def run(ctx, phase):
    owner = ctx.fixture_context
    n = owner.network_case
    if (owner.case_id not in FLOWS or n.phase >= len(FLOWS[owner.case_id])
            or FLOWS[owner.case_id][n.phase] != phase
            or ctx.session.execute("return location.origin") != "http://tauri.localhost"):
        raise StepError("Unexpected Windows network operation")
    closed = phase.startswith("end-")
    if not closed:
        if phase == "tunneled":
            n.expected.append("connect")
        n.expected.append(phase)
        if n.trusted:
            if phase == "tunneled":
                n.expected.append("connect")
            n.expected.append(phase + "-result")
    issue = {"invalid": "certificate", "refused": "proxy"}.get(phase)
    deadline = time.monotonic() + (24 if closed else 55)
    stable = None
    while True:
        if n.udp:
            n.udp.check()
        result = ctx.session.execute(STATUS)
        if result and result.get("pageFailure"):
            raise StepError(f"Installed browser failed at {phase}, stage={result['pageFailure']}")
        marker = os.path.lexists(owner.workbench_marker)
        if n.failed.is_set():
            raise StepError(f"Unexpected access at {phase}, events={n.events}, violations={n.violations[:3]}")
        if (result and result["surfaces"] == int(not closed) and result["tabs"] == 1
                and restricted(result, not closed)
                and marker != closed and result["errors"] == int(bool(issue))
                and (not issue or (result.get("issue") == issue and result.get("selectable")
                                   and result.get("message") in MESSAGES[issue]))
                and (issue or result["pixel"] == COLORS.get(phase))
                and n.events == n.expected and verified_connections(n)):
            stable = stable or time.monotonic()
            if time.monotonic() - stable >= (0.6 if closed or issue else 0.12):
                break
        else:
            stable = None
        if time.monotonic() >= deadline:
            raise StepError(f"Unmatched {phase}, events={n.events}, marker={marker}, "
                            f"host={n.module_connections}, tunnel={n.tunnel_connections}, state={result}")
        time.sleep(0.08)
    publish(Path(ctx.case_dir) / f"network-{phase}.json",
            json.dumps(dict(phase=phase, events=n.events, engineLease=marker,
                            moduleConnections=n.module_connections, tunnelConnections=n.tunnel_connections,
                            transportChecks=n.workers, udpControl=bool(n.udp),
                            refusedDesktopRequests=len(n.rejected_updates), **result)).encode())
    n.phase += 1
    return f"Verified installed route {phase}"
