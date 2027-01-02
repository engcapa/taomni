"""Classify a failed, disposable Chrome reference launch without retaining raw logs."""
from __future__ import annotations

import re
import subprocess
import threading


# Never return a log line, URL, token, user input, command line or peer address.
# Chrome's TLS socket diagnostics use a negative net_error. Keep a small fixed
# vocabulary, including one bucket for codes we do not know.
_ERRORS = {
    -3: "aborted", -7: "timedOut", -10: "accessDenied", -20: "blockedClient",
    -21: "networkChanged", -22: "blockedPolicy", -100: "closed", -101: "reset",
    -102: "refused", -105: "dns", -106: "offline", -107: "tlsProtocol", -108: "invalidAddress",
    -109: "unreachable", -111: "tunnel", -118: "connectTimeout",
    -130: "proxy", -137: "nameResolution", -138: "networkAccessDenied", -200: "hostname",
    -201: "certificateDate", -202: "authority", -207: "certificate",
    -214: "certificateTransparency", -312: "unsafePort", -336: "unsupportedProxy",
    -356: "quic", -385: "localNetworkChecks",
}
_LAUNCH = {
    b"GPU process isn't usable": "gpu",
    b"GPU process launch failed": "gpuLaunch",
    b"Failed to launch GPU process": "gpuLaunch",
    b"Failed to create a ProcessSingleton": "profile",
    b"Sandbox cannot access executable": "sandboxExecutable",
    b"Network service crashed or was terminated": "networkServiceGone",
}
_CODE = re.compile(rb"\bnet_error\s*(?:=|:)?\s*(-[1-9][0-9]{0,3})\b")


class Startup:
    def __init__(self):
        self.categories = set()
        self.worker = None

    def drain(self, stream):
        try:
            with stream:
                while block := stream.readline(8192):
                    for match in _CODE.finditer(block):
                        self.categories.add(_ERRORS.get(int(match[1]), "other"))
                    self.categories.update(key for message, key in _LAUNCH.items() if message in block)
        except (OSError, ValueError):
            self.categories.add("pipe")

    def observe(self, process):
        if process.stderr is not None:
            self.worker = threading.Thread(target=self.drain, args=(process.stderr,), daemon=True)
            self.worker.start()

    def failed(self, process, lab, name):
        return dict(exit=process.poll() is not None,
                    categories=sorted(self.categories.copy()),
                    requests=lab.count(name),
                    tlsHello=getattr(lab.access, "reference_hello", 0))

    def finish(self):
        if self.worker:
            self.worker.join(timeout=2)


def launch(args, *, observe, env, folder):
    startup = Startup()
    if observe:
        args = [args[0], "--enable-logging=stderr", *args[1:]]
    proc = subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                            stderr=subprocess.PIPE if observe else subprocess.DEVNULL, env=env, cwd=folder)
    startup.observe(proc)
    return proc, startup
