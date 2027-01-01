"""Observe isolated macOS CEF processes without becoming the Helpers' parent."""
from collections import Counter
import os
import re
import select
import signal
import subprocess
import time

# Darwin sys/event.h. Python's select exports NOTE_EXIT but not NOTE_EXITSTATUS.
NOTE_EXITSTATUS = 0x04000000


def processes(browser, *, roles=False):
    fields = "pid=,ppid=,pgid=" + (",command=" if roles else "")
    rows = subprocess.check_output(["/bin/ps", "-axww", "-o", fields], timeout=2)
    for row in rows.splitlines():
        pid, ppid, pgid, *rest = row.split(None, 3)
        if int(pgid) == browser or int(ppid) == browser:
            yield int(pid), rest[0] if rest else b""


def wait_empty(browser, report):
    for _ in range(50):
        report["remainingPids"] = [pid for pid, _ in processes(browser)]
        if not report["remainingPids"]:
            return True
        time.sleep(.05)
    return False


class HelperExits:
    def __init__(self, browser, report, *, gpu_sample=None):
        self.browser = browser
        self.gpu_sample = gpu_sample
        self.helpers = report["helpers"] = {}
        self.queue = select.kqueue()
        report.update(controllerPid=os.getpid(), browserPid=browser)

    def snapshot(self, rows=None):
        if rows is None:
            rows = processes(self.browser, roles=True)
        for pid, command in rows:
            if pid == self.browser or b"taomni_cef_qa Helper" not in command:
                continue
            if pid in self.helpers:
                continue  # Keep the original one-shot kqueue registration.
            match = re.search(rb"--type=([a-z-]+)", command)
            role = match[1].decode() if match else "unknown"
            if role == "gpu-process":
                role = "gpu"
            elif b"network.mojom.NetworkService" in command:
                role = "network"
            elif b"storage.mojom.StorageService" in command:
                role = "storage"
            self.helpers[pid] = {"role": role}
            try:
                event = select.kevent(pid, filter=select.KQ_FILTER_PROC,
                                      flags=select.KQ_EV_ADD | select.KQ_EV_ONESHOT,
                                      fflags=select.KQ_NOTE_EXIT | NOTE_EXITSTATUS)
                self.queue.control([event], 0, 0)
            except ProcessLookupError:
                self.helpers[pid]["missedExit"] = True
            if role == "gpu" and self.gpu_sample:
                self.helpers[pid]["metal"] = self.gpu_sample(pid, command)

    def collect(self, timeout=0):
        for event in self.queue.control([], max(1, len(self.helpers)), timeout):
            if event.fflags & NOTE_EXITSTATUS:
                self.helpers[event.ident].update(
                    waitStatus=event.data, returncode=os.waitstatus_to_exitcode(event.data))

    def finish(self):
        try:
            self.collect()
        finally:
            self.queue.close()

    def verify(self, events):
        launched = Counter(event[7:] for event in events if event.startswith("launch "))
        if not launched or launched != Counter(h["role"] for h in self.helpers.values()):
            raise ValueError("incomplete Helper census")
        # Chromium's macOS ForceNormalProcessTerminationSync uses SIGTERM.
        # Keep the kernel status distinct from the browser's required exit 0.
        for helper in self.helpers.values():
            if helper.get("returncode") not in (0, -signal.SIGTERM):
                raise ValueError("missing or abnormal Helper exit")
