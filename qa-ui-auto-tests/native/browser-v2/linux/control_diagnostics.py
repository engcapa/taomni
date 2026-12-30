"""Bounded negative evidence from Chromium startup and shutdown in the QA namespace."""
from __future__ import annotations

from collections import Counter
import os
from pathlib import Path
import re
import stat


LIMIT = 128 * 1024
TOKENS = (
    "controller refused", "client refused", "supervisor refused", "No usable sandbox",
    "Operation not permitted", "Check failed", "Missing X server", "error while loading",
    "Failed to move to new namespace", "GPU process", "FATAL",
)
# Chromium 5ff9b21a. Child output can veto a launch, never authenticate it.
ERRORS = {
    "direct-service-isolation": b"CEF QA direct service isolation failed",
    "document-request-refused": b"CEF QA document request refused",
    "entry-refused": b"CEF QA client refused the session",
    "browser-policy-refused": b"CEF QA browser policy refused",
    "gpu-init": b"GPU process failed to initialize.",
    "gpu-launch": b"GPU process launch failed: error_code=",
    "gpu-exit": b"GPU process exited unexpectedly: exit_code=",
    "gpu-crash": b"The GPU process has crashed ",
    "gpu-restart": b"Reinitialized the GPU process after a crash.",
    "network-restart": b"Network service crashed or was terminated, restarting service.",
    "no-sandbox": b"No usable sandbox",
    "namespace-failure": b"Failed to move to new namespace",
    "fatal": b"FATAL:",
}
DETAILS = {
    "egl": b"eglInitialize",
    "gl-bindings": b"gl::init::InitializeStaticGLBindingsOneOff failed",
    "gl-display": b"gl::init::InitializeGLNoExtensionsOneOff failed",
    "gl-extensions": b"gl::init::InitializeExtensionSettingsOneOffPlatform failed",
    "gl-surface": b"gl::init::CreateOffscreenGLSurface failed",
    "graphics-collect": b"gpu::CollectGraphicsInfo failed",
    "graphics-extra": b"gpu::CollectGpuExtraInfo failed",
    "graphics-info": b"CollectGraphicsInfo failed.",
    "gl-init": b"gpu::InitializeGLThreadSafe() failed.",
    "vulkan-init": b"Vulkan initialization failed",
    "vulkan-create": b"Failed to create and initialize Vulkan implementation.",
    "dawn": b"Failed to create Dawn context provider for Graphite",
    "contexts": b"All gr_context_type fallbacks exhausted",
    "no-device": b"No non-software renderer device available.",
    "gpu-init-error": b"Exiting GPU process due to errors during initialization",
}


def summarize(data: bytes) -> dict:
    """Do not store lines, arbitrary numbers, argument values or message fragments."""
    short = data[:LIMIT]
    events = {label: short.count(token) for label, token in (ERRORS | DETAILS).items() if token in short}
    codes = {}
    for label in ("gpu-launch", "gpu-exit"):
        if label not in events:
            continue
        values = Counter()
        for tail in short.split(ERRORS[label])[1:]:
            match = re.match(rb"(0|[1-9][0-9]{0,2})[ \t]*\r?\n", tail)
            value = int(match[1]) if match else 256
            values[str(value) if value <= 255 else "other"] += 1
        codes[label] = dict(values)
    return dict(state="truncated" if len(data) > LIMIT else "read", events=events, codes=codes,
                tokens=[name for name in TOKENS if name.encode() in short])


def read_fd(fd: int) -> dict:
    if not stat.S_ISREG(os.fstat(fd).st_mode):
        raise ValueError("unexpected-log-type")
    return summarize(os.pread(fd, LIMIT + 1, 0))


def snapshot(stream, path: Path) -> dict:
    """pread leaves the inherited stderr position unchanged during startup."""
    result = {}
    try:
        result["stderr"] = read_fd(stream.fileno())
    except (OSError, ValueError):
        result["stderr"] = {"state": "unavailable"}
    try:
        fd = os.open(path, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW | os.O_CLOEXEC)
    except FileNotFoundError:
        # Chromium may never create an error log. Absence cannot certify a clean launch.
        result["cef"] = {"state": "absent"}
    except OSError:
        result["cef"] = {"state": "unavailable"}
    else:
        try:
            if os.fstat(fd).st_nlink != 1:
                raise ValueError("aliased-log")
            result["cef"] = read_fd(fd)
        except (OSError, ValueError):
            result["cef"] = {"state": "unavailable"}
        finally:
            os.close(fd)
    return result


def tokens(snapshot: dict) -> list[str]:
    return [name for name in TOKENS if any(name in item.get("tokens", []) for item in snapshot.values())]


def valid_summary(data: dict) -> bool:
    if set(data) != {"state", "events", "codes", "tokens"}:
        return False
    events, codes, names = data["events"], data["codes"], data["tokens"]
    if (not isinstance(events, dict) or not isinstance(codes, dict) or not isinstance(names, list)
            or names != [token for token in TOKENS if token in names]
            or any(name not in ERRORS and name not in DETAILS for name in events)
            or any(type(n) is not int or not 0 < n <= LIMIT for n in events.values())
            or set(codes) != set(events).intersection(("gpu-exit", "gpu-launch"))):
        return False
    for label, buckets in codes.items():
        if (not isinstance(buckets, dict)
                or any(not isinstance(n, str) or (n != "other" and (
                    not re.fullmatch("0|[1-9][0-9]{0,2}", n) or int(n) > 255)) for n in buckets)
                or any(type(n) is not int or n <= 0 for n in buckets.values())
                or sum(buckets.values()) != events[label]):
            return False
    return True


def refusals(snapshot: dict) -> set[str]:
    """Process checks still run regardless of whether a message was logged."""
    gap = "diagnostic-gap"
    if not isinstance(snapshot, dict) or set(snapshot) != {"cef", "stderr"}:
        return {gap}
    reasons = set()
    for channel, data in snapshot.items():
        if channel == "cef" and data == {"state": "absent"}:
            continue
        if not isinstance(data, dict) or data.get("state") != "read":
            reasons.add(gap)
        if not isinstance(data, dict) or not isinstance(data.get("events"), dict):
            reasons.add(gap)
            continue
        events = data["events"]
        if not valid_summary(data):
            reasons.add(gap)
        reasons.update("chromium:" + name for name in ERRORS if name in events)
    return reasons
