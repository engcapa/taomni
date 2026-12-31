"""Hardware-only GL evidence for the isolated Linux OSR comparison.

Use inside the private runner, after process ownership was established. No
opening a GPU node, running a helper, reading memory or exporting argv. Only
the observed GPU's descriptor metadata and its own namespace are considered.
"""
from dataclasses import dataclass
import os
from pathlib import Path
import re
import stat


@dataclass(frozen=True)
class Graphics:
    pid: int
    start: int
    render_minor: int
    driver: str
    client: int
    engine_ns: int

    def valid(self):
        return (all(type(v) is int and 0 < v < 2 ** 64 for v in
                    (self.pid, self.start, self.engine_ns))
                and self.pid > 1 and type(self.render_minor) is int and 128 <= self.render_minor <= 255
                and self.driver in {"amdgpu", "i915", "xe", "nouveau"}
                and type(self.client) is int and 0 <= self.client < 2 ** 64)

    def continues(self, previous):
        return (self.valid() and previous.valid() and self.pid == previous.pid
                and self.start == previous.start and self.render_minor == previous.render_minor
                and self.driver == previous.driver and self.client == previous.client
                and self.engine_ns >= previous.engine_ns)


def parse(pid, start, minor, text):
    if len(text) > 65536:
        raise ValueError("oversized-drm-info")
    fields = {}
    for line in text.splitlines():
        name, sep, value = line.partition(":")
        if name not in {"drm-driver", "drm-client-id", "drm-engine-render",
                        "drm-engine-gfx", "drm-engine-rcs0"}:
            continue
        if not sep or name in fields:
            raise ValueError("ambiguous-drm-info")
        fields[name] = value.strip()
    client = fields.get("drm-client-id", "")
    if not re.fullmatch(r"[0-9]{1,20}", client):
        raise ValueError("invalid-drm-client")
    values = [value for name, value in fields.items() if name.startswith("drm-engine-")]
    if len(values) != 1 or not re.fullmatch(r"[0-9]{1,20}\s+ns", values[0]):
        raise ValueError("missing-gpu-work")
    result = Graphics(pid, start, minor, fields.get("drm-driver"), int(client), int(values[0].split()[0]))
    if not result.valid():
        raise ValueError("unsupported-gpu-evidence")
    return result


def process_start(entry):
    # stat field 22 is starttime, field 3 follows the final ')' in comm.
    raw = (entry / "stat").read_bytes()
    if not raw.startswith(entry.name.encode() + b" (") or b") " not in raw:
        raise ValueError("invalid-gpu-process")
    fields = raw.rsplit(b") ", 1)[1].split()
    if len(fields) < 20 or fields[0] in {b"Z", b"X"}:
        raise ValueError("dead-gpu-process")
    return int(fields[19])


def sample(pid, start):
    """Bind one Linux hardware sample to the signer's independent PID census."""
    if type(pid) is not int or pid <= 1 or type(start) is not int or start <= 0:
        raise ValueError("invalid-gpu-identity")
    entry = Path("/proc") / str(pid)
    if process_start(entry) != start:
        raise ValueError("gpu-replaced")
    images = (entry / "maps").read_text().lower()
    if any(name in images for name in ("swiftshader", "swrast", "llvmpipe", "lavapipe")):
        raise ValueError("software-gpu-image")
    targets = set()
    for handle in (entry / "fd").iterdir():
        node = os.readlink(handle)
        match = re.fullmatch(r"/dev/dri/renderD([0-9]{3})", node)
        if not match:
            continue
        minor = int(match[1])
        meta = handle.stat()
        if (not stat.S_ISCHR(meta.st_mode) or os.major(meta.st_rdev) != 226
                or os.minor(meta.st_rdev) != minor or not os.path.samestat(Path(node).lstat(), meta)):
            raise ValueError("unverified-render-node")
        with (entry / "fdinfo" / handle.name).open("r", encoding="ascii") as stream:
            item = parse(pid, start, minor, stream.read(65537))
        if os.readlink(handle) != node or not os.path.samestat(handle.stat(), meta):
            raise ValueError("gpu-descriptor-changed")
        targets.add(item)
    if len(targets) != 1 or process_start(entry) != start:
        raise ValueError("ambiguous-render-ownership")
    return targets.pop()


def measured_work(samples: list[Graphics]) -> int:
    """Return render time accrued during one three-census observation, in ns.

    A nonzero first counter can predate the blank frame. Continuity alone
    also accepts an idle client. Neither is evidence of work in this interval.
    This measurement is independent of sandbox and frame acceptance.
    """
    if len(samples) != 3 or not all(isinstance(item, Graphics) for item in samples):
        raise ValueError("incomplete-gpu-interval")
    first, middle, last = samples
    if not middle.continues(first) or not last.continues(middle):
        raise ValueError("discontinuous-gpu-interval")
    elapsed = last.engine_ns - first.engine_ns
    if elapsed <= 0:
        raise ValueError("idle-gpu-interval")
    return elapsed


def fixed_sample(roles):
    """Only the sandboxed GPU may hold DRM handles in this entire PID box."""
    services = [r for r in roles if r["role"] == "gpu-process" and r["pidInit"]]
    if len(services) != 1:
        raise ValueError("ambiguous GPU service")
    gpu, = services
    for row in roles:
        entry = Path("/proc") / str(row["pid"])
        if process_start(entry) != row["start"]:
            raise ValueError("changed DRM holder")
        # Pin the fd directory here as well as during the channel census.
        # A concurrent close is a failure even when the handle was not DRM.
        root = os.open(entry / "fd", os.O_RDONLY | os.O_DIRECTORY | os.O_CLOEXEC | os.O_NOFOLLOW)
        try:
            with os.scandir(root) as descriptors:
                for fd in descriptors:
                    meta = os.stat(fd.name, dir_fd=root)
                    if stat.S_ISCHR(meta.st_mode) and os.major(meta.st_rdev) == 226:
                        if row is not gpu or os.readlink(fd.name, dir_fd=root) != "/dev/dri/renderD128":
                            raise ValueError("unexpected DRM holder")
        finally:
            os.close(root)
        if process_start(entry) != row["start"]:
            raise ValueError("changed DRM holder")
    # Even an extra idle VA-API client is unexpected in the final no-video
    # profile. Keep the strict, single-active-client sampler unchanged.
    return sample(gpu["pid"], gpu["start"])
