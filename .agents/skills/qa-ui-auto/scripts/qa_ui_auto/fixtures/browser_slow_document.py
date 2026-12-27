"""One deliberately incomplete HTTP response for the original user-facing Stop test."""
import threading
import time
from . import browser_pages as pages


class HeldDocument:
    """A timeout, duplicate or teardown can never count as a successful Stop observation."""
    def __init__(self):
        self.lock = threading.Lock()
        self.ready = threading.Event()
        self.release = threading.Event()
        self.arrivals = 0
        self.checked = False
        self.reason = None

    def arrive(self, method):
        with self.lock:
            self.arrivals += 1
            if method != "GET" and self.reason is None:
                self.reason = "not-original-get"
                self.release.set()
            self.ready.set()

    def observe_pending(self, timeout):
        if not self.ready.wait(timeout):
            return False
        with self.lock:
            self.checked = self.arrivals == 1 and self.reason is None
            return self.checked

    def finish_at_stop(self):
        with self.lock:
            if not self.checked or self.arrivals != 1 or self.reason is not None:
                return False
            self.reason = "after-ui-stop"
            self.release.set()
            return True

    def wait(self, timeout):
        released = self.release.wait(timeout)
        with self.lock:
            if not released and self.reason is None:
                self.reason = "expired"
                self.release.set()
            return self.reason

    def close(self):
        with self.lock:
            if self.reason is None:
                self.reason = "teardown"
            self.release.set()


def serve(handler, base, method):
    owner = handler.owner
    owner.record("request", **base)
    if held := owner.slow_document:
        held.arrive(method)
        # This response *never* succeeds. The current case releases it only
        # after observing Stop in the UI; teardown or a bounded deadline
        # aborts it without converting an abandoned request into a pass.
        reason = held.wait(120)
        handler.close_connection = True
        owner.record("held-document-ended", path="/slow", reason=reason)
        return
    # Preserve the original route for other fixtures that expect a slow success.
    time.sleep(2.5)
    body = pages.page("/slow", owner.origin, owner.nonce).encode("utf-8")
    try:
        handler._write(200, body, "text/html; charset=utf-8", [], method=method)
        cancelled = False
    except OSError:
        cancelled = True
    owner.record("response", seq=base.get("seq"), status=200, path="/slow", method=method,
                 bytes_sent=0 if cancelled or method == "HEAD" else len(body), cancelled=cancelled,
                 server="origin", via=base.get("via"))
