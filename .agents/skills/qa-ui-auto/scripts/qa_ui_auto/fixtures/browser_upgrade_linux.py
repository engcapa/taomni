"""The Linux historical writer may use only its own X11 session and local fixture."""
from __future__ import annotations

import os
from pathlib import Path
import re
import socket
import sys


def require(value, message):
    if not value:
        raise RuntimeError("Linux browser upgrade: " + message)


def validate_origin(ctx, origin: str, *, partitioned: bool) -> None:
    from .browser_http import BrowserServers

    site = ctx.browser_site_servers
    require(isinstance(site, BrowserServers) and not site.stopping.is_set()
            and site.servers and site.threads and site.threads[0].is_alive(),
            "inactive or unknown loopback listener")
    source = site.servers[0]
    address = ("127.0.0.1", site.origin_port)
    require(site.directory.resolve() == Path(ctx.case_dir).resolve() and source.owner is site
            and source.role == "origin" and source.socket.getsockname() == address
            and source.socket.getsockopt(socket.SOL_SOCKET, socket.SO_ACCEPTCONN) == 1
            and site.origin == origin == f"http://127.0.0.1:{address[1]}"
            and 1024 <= address[1] <= 65535 and site.linux_upgrade is partitioned,
            "the writer requires the registered loopback listener")
    require(not os.environ.get("WAYLAND_DISPLAY") and os.environ.get("XDG_SESSION_TYPE") == "x11"
            and os.environ.get("DISPLAY"), "an isolated X11 session is required")
    require(loopback_only(), "the historical run must have loopback only")


def loopback_only():
    return [line.split(":")[0].strip() for line in
            Path("/proc/net/dev").read_text().splitlines()[2:]] == ["lo"]


def writer_command(writer: Path, report: Path, temp: Path) -> list[str]:
    """Give the historical build the existing test origin, never an external network.

    Keep a separate PID namespace so a timeout cannot orphan a grandchild or
    signal the candidate driver. Both versions write the same run-owned roots.
    """
    require(loopback_only(), "external network present")
    require(report.is_absolute() and report.resolve() == report and report.is_dir()
            and re.fullmatch(r"run-\d{8}-\d{6}-\d+", report.name) and temp.resolve() == temp
            and temp.parent.parent == report and temp.name == "previous-temp" and temp.is_dir()
            and temp.parent.name in {"TC-BV2-UPGRADE-001", "TC-BV2-UPGRADE-002"}
            and temp.stat().st_uid == os.getuid() and temp.stat().st_mode & 0o077 == 0,
            "invalid writable report root")
    require(writer.is_absolute() and writer.resolve() == writer and writer.is_file()
            and writer.name == "browser_upgrade_writer.py", "invalid writer")
    return ["/usr/bin/bwrap", "--unshare-pid", "--die-with-parent", "--new-session",
            "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc",
            "--bind", str(report), str(report), "--setenv", "HOME", str(temp),
            "--tmpfs", "/run", "--perms", "0700", "--dir", "/run/qa",
            "--setenv", "TMPDIR", "/run/qa", "--setenv", "XDG_RUNTIME_DIR", "/run/qa",
            "--setenv", "GIT_OPTIONAL_LOCKS", "0",
            sys.executable, "-I", "-X", "utf8", str(writer)]


def storage_script(path: str, nonce: str) -> str:
    """Two same-origin documents must each get an initially empty, writable store.

    The fixed image requests are observations by the real origin. They contain
    no identifiers, addresses, cookie values, storage values or arbitrary data.
    """
    require(path in ("/one", "/three") and re.fullmatch("[a-f0-9]{32}", nonce),
            "invalid partition control")
    kind = "ordinary" if path == "/one" else "private"
    return f"""<script>
(() => {{
  let result = "failure";
  try {{
    const key = "qa-legacy-partition-{nonce}";
    const value = "{kind}";
    if (localStorage.getItem(key) === null) {{
      localStorage.setItem(key, value);
      if (localStorage.getItem(key) === value) result = "separate";
    }}
  }} finally {{
    const image = new Image();
    image.src = "/icons/bv2-{kind}-" + result + ".png";
    image.hidden = true;
    document.body.appendChild(image);
  }}
}})();
</script>"""


def check_markers(rows: list[dict]) -> dict:
    paths = ["/icons/bv2-ordinary-separate.png", "/icons/bv2-private-separate.png"]
    markers = [row for row in rows if row.get("path", "").startswith("/icons/bv2-")]
    require([row["path"] for row in markers] == paths
            and all(row.get("role") == "origin" and row.get("method") == "GET"
                    and row.get("status") == 200 and row.get("via") == "direct"
                    and row.get("query") == "" for row in markers),
            "missing or ambiguous ordinary and private storage observations")
    return {"ordinaryInitiallyEmptyAndWritable": True, "privateInitiallyEmptyAndWritable": True}


def verify_exit(receipt: dict, *, partitioned: bool) -> None:
    require(receipt.get("platform") == "Linux" and receipt.get("linuxWriterExited") is True
            and receipt.get("webkitStorage") is True and receipt.get("nativeClose") is True,
            "missing WebKitGTK application shutdown evidence")
    if partitioned:
        require(receipt.get("privateWindowClosed") is True and receipt.get("privateSiteTreeAbsent") is True,
                "incomplete private session evidence")
