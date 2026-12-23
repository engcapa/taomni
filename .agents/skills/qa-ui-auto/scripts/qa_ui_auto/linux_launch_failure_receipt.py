"""Extract only a finite original browser-shell failure, never page or OS text."""
from html.parser import HTMLParser
from contextlib import suppress
import json
import re


class _Hints(HTMLParser):
    def __init__(self):
        super().__init__()
        self.rows = []

    def handle_starttag(self, tag, attrs):
        # An ambiguous/changed observer must not infer a host-level cause.
        d = dict(attrs)
        if tag == "p" and d.get("data-testid") == "browser-error-hint":
            if len(attrs) != len(d):
                self.rows.append((None, None))
                return
            self.rows.append((d.get("data-sandbox-state"), d.get("data-sandbox-cause")))


def save(case_dir, system, html):
    if system != "Linux" or not re.fullmatch(r"TC-BROWSER-[0-9]{3}", case_dir.name) or len(html) > 4*1024*1024:
        return False
    hints = _Hints()
    hints.feed(html)
    if len(hints.rows) != 1:
        return False
    state, cause = hints.rows[0]
    if state != "sandboxLaunchUnverified" or cause not in (None, "host-denied", "display-unavailable"):
        return False
    receipt = {"schema": "qa.browser.original-protected-launch.v1",
               "source": "returned native application error shell", "cause": cause or "unverified",
               "sandboxLaunchConfirmed": False, "functionalCasePassed": False}
    with (case_dir / "browser-protected-launch.json").open("x", encoding="ascii") as out:
        json.dump(receipt, out, sort_keys=True)
    return True


def capture_html(case_dir, system, html, artifacts):
    # Preserve the pre-existing raw private failure evidence independently.
    original = case_dir / "failure-native.html"
    original.write_text(html, encoding="utf-8")
    artifacts["html"] = str(original)
    # A new ancillary receipt can never remove a capture or mask case failure.
    with suppress(OSError, ValueError, AssertionError):
        if save(case_dir, system, html):
            artifacts["protected_launch"] = str(case_dir / "browser-protected-launch.json")
