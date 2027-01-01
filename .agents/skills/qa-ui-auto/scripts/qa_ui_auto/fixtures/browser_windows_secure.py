"""Challenge the installed HTTPS renderer with a local HTTP/3 alternative.

No DNS names, network-supplied targets, remote STUN services or peer media.
Only the isolated numeric TLS origin can be used for the worker challenge.
"""
from __future__ import annotations

import re
import socket


SECURE_PAGE = """<!doctype html><meta charset="utf-8"><script>
function rtcAbsent() {
  return ["RTCPeerConnection","webkitRTCPeerConnection","RTCIceTransport",
          "RTCDtlsTransport","RTCSctpTransport"].every(k => typeof globalThis[k] === "undefined");
}
async function probe(endpoint) {
  if (!self.isSecureContext || !rtcAbsent()) throw Error("unexpected RTC");
  if (typeof WebTransport === "undefined") return "absent";
  const session = new WebTransport(endpoint);
  session.closed.catch(() => {});
  try {
    await session.ready;
  } catch (e) {
    if (e.name === "WebTransportError" && e.source === "session") return "blocked";
    throw e;
  } finally {
    session.close();
  }
  throw Error("unexpected WebTransport session");
}
async function run() {
  if (!isSecureContext || !rtcAbsent() || typeof WebTransport !== "undefined"
      || location.hostname !== "127.0.0.1" || !location.port) throw Error("page");
  const endpoint = location.origin + "/quic-test";
  const job = "const check=p=>probe(" + JSON.stringify(endpoint) +
    ").then(value=>p.postMessage(value),()=>p.postMessage('error'));";
  function script(call) {
    return URL.createObjectURL(new Blob([rtcAbsent.toString(), "\\n", probe.toString(),
      "\\n", job, call], {type:"text/javascript"}));
  }
  const a = script("check(self)");
  const b = script("onconnect=e=>check(e.ports[0])");
  const dedicated = new Worker(a);
  const shared = new SharedWorker(b);
  function reply(owner, port) {
    return new Promise((resolve, reject) => {
      owner.onerror = port.onmessageerror = reject;
      port.onmessage = e => ["absent","blocked"].includes(e.data) ? resolve(e.data) : reject();
    });
  }
  try {
    const results = await Promise.all([reply(dedicated, dedicated), reply(shared, shared.port)]);
    const response = await fetch(location.pathname + "/result/" + results.join("/"),
      {cache:"no-store", redirect:"error", credentials:"omit"});
    if (response.status !== 204) throw Error("receipt");
    document.documentElement.style.background = "#INITIAL";
  } finally {
    dedicated.terminate();
    shared.port.close();
    URL.revokeObjectURL(a);
    URL.revokeObjectURL(b);
  }
}
run().catch(() => document.documentElement.style.background = "#ad1024");
</script>"""


def report(first, host, authority):
    if host != authority:
        return None
    match = re.fullmatch(rb"GET /(trusted|tunneled)/result/(absent|blocked)/(absent|blocked) HTTP/1\.1", first)
    if not match:
        return None
    return tuple(x.decode("ascii") for x in match.groups())


class DatagramGuard:
    """A calibrated local UDP listener on the exact TLS port, held until teardown."""

    def __init__(self, port):
        self.listener = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        try:
            self.listener.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
            self.listener.bind(("127.0.0.1", port))
            self.listener.settimeout(2)
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sender:
                sender.bind(("127.0.0.1", 0))
                sender.sendto(b"Q", self.listener.getsockname())
                if self.listener.recvfrom(2) != (b"Q", sender.getsockname()):
                    raise OSError("Wrong local UDP control")
            self.listener.setblocking(False)
        except BaseException:
            self.listener.close()
            raise

    def check(self):
        try:
            # A short recv raises WSAEMSGSIZE on a full QUIC datagram.
            # Discard every payload and report a uniform policy violation.
            self.listener.recv(65535)
        except BlockingIOError:
            return
        raise OSError("Unexpected UDP traffic to the HTTPS fixture")

    def close(self):
        try:
            self.check()
        finally:
            self.listener.close()
