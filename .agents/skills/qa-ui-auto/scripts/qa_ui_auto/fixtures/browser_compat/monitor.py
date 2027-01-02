"""Observe only the isolated desktop's signed host and its engine descendants."""
from __future__ import annotations

from collections import Counter
from dataclasses import dataclass
import hashlib
import os
from pathlib import Path
import platform
import re
import stat
import time

from ...steps import StepError
from .package import HOST, check, obj, ordinary
from . import posix_metrics

WINDOWS = platform.system() == "Windows"
LINUX = platform.system() == "Linux"
PROHIBITED = ("--remote-debugging", "--ignore-certificate-errors", "--disable-web-security",
              "--allow-running-insecure-content", "--disable-gpu-sandbox", "--single-process",
              "--enable-media-stream", "--allow-insecure-localhost", "--use-fake-ui-for-media-stream",
              "--auto-accept-camera-and-microphone-capture", "--auto-select-screen-capture-source",
              "--auto-select-tab-capture-source-by-title", "--auto-select-desktop-capture-source")
RESTRICTED = ("--force-webrtc-ip-handling-policy", "--disable-quic")
NEEDED = {"gpu", "network", "renderer"}
HOST_NAME = HOST[:15] if not WINDOWS else HOST


def until(operation, reason, seconds=30, interval=.1):
    deadline = time.monotonic() + seconds
    while True:
        state = operation()
        if state:
            return state
        if time.monotonic() >= deadline:
            raise StepError(reason)
        time.sleep(interval)


def identity(file):
    info = ordinary(file)
    check(info.st_size == 36 and info.st_ino != 0, "Unrecognized engine lease")
    birth = getattr(info, "st_birthtime_ns", None)
    if birth is None:
        birth = info.st_ctime_ns
    return info.st_dev, info.st_ino, birth


def redact(value):
    return hashlib.sha256(repr(value).encode()).hexdigest()[:24]


def alive(proc):
    import psutil
    try:
        return proc.is_running() and proc.status() != psutil.STATUS_ZOMBIE
    except psutil.NoSuchProcess:
        return False


def process_key(proc):
    return proc.pid, proc.create_time()


def discover(bundle, version=None):
    version = version or bundle.active
    import psutil
    target = bundle.directory(version) / HOST
    matches = []
    if WINDOWS:
        # Windows caches names and images on the Process object. A PID can
        # change owners between two cases without leaving process_iter's
        # snapshot, so refresh before filtering by name or checking ancestry.
        psutil.process_iter.cache_clear()
    for proc in psutil.process_iter(["name"]):
        try:
            if (proc.info["name"] or "") not in (HOST, HOST_NAME, HOST[:16]):
                continue
            if Path(proc.exe()).resolve() != target:
                continue
            parent = next((p for p in proc.parents() if Path(p.exe()).resolve() == bundle.binary), None)
            check(parent and alive(parent) and alive(proc), "Signed host is outside the QA desktop")
            matches.append((parent, proc))
        except (psutil.NoSuchProcess, psutil.AccessDenied):
            continue
    check(len(matches) <= 1, "More than one active browser host in a single QA profile")
    return matches[0] if matches else None


def pipe_mode(base, fd):
    fields = dict(line.split(":", 1) for line in (base / "fdinfo" / fd).read_text().splitlines() if ":" in line)
    return int(fields["flags"], 8) & os.O_ACCMODE


def ownership_pipe(desktop, guard, procfs=Path("/proc")):
    monitor = procfs / str(guard.pid)
    owner = procfs / str(desktop.pid)
    reader = monitor / "fd/3"
    target = reader.readlink()
    check(re.fullmatch(r"pipe:\[[0-9]+\]", str(target)) and pipe_mode(monitor, "3") == os.O_RDONLY,
          "The containment watchdog lost its read-only ownership pipe")
    for fd in (owner / "fd").iterdir():
        try:
            if (fd.readlink() == target and pipe_mode(owner, fd.name) == os.O_WRONLY
                    and reader.samefile(fd)):
                return
        except FileNotFoundError:
            # Other desktop descriptors can close during enumeration.
            continue
    raise StepError("The containment watchdog has no matching desktop writer")


def verify_watchdog(bundle, desktop, host, guard):
    from ...provenance import digest_file
    argv = ["taomni-plugin-watchdog", "--plugin-watchdog", str(host.pid)]
    check(host.parent() == desktop and guard.parent() == host and not guard.children()
          and os.getpgid(host.pid) == os.getpgid(guard.pid) == host.pid
          and os.getsid(host.pid) == os.getsid(guard.pid) == host.pid
          and Path(desktop.exe()).resolve(strict=True) == Path(guard.exe()).resolve(strict=True) == bundle.binary,
          "Containment watchdog is outside its desktop and signed host group")
    if LINUX:
        for process in (desktop, guard):
            image = Path("/proc", str(process.pid), "exe")
            check(image.readlink() == bundle.binary and image.samefile(bundle.binary),
                  "Containment process is no longer running the verified desktop image")
        ownership_pipe(desktop, guard)
    else:
        seconds, micros = divmod(round(desktop.create_time() * 1_000_000), 1_000_000)
        argv.extend([str(desktop.pid), str(seconds), str(micros)])
    check(guard.cmdline() == argv and all(map(alive, (desktop, host, guard))),
          "Unrecognized containment watchdog arguments or stale process")
    # Recheck the QA binary on each new process or file identity. The same
    # observation can be polled many times during recovery.
    info = bundle.binary.stat()
    key = (process_key(guard), info.st_dev, info.st_ino, info.st_ctime_ns, info.st_size,
           bundle.descriptor["coreSha256"])
    if getattr(bundle, "_watchdog_identity", None) != key:
        check(digest_file(bundle.binary) == bundle.descriptor["coreSha256"],
              "Containment watchdog differs from the verified desktop build")
        bundle._watchdog_identity = key


def engine_children(bundle, pair):
    desktop, host = pair
    children = host.children(recursive=True)
    if WINDOWS:
        return children
    # Unix containment forks one re-exec of the QA desktop before launching
    # the module. It outlives page releases and is never a CEF process.
    guards = [proc for proc in children if alive(proc) and proc.parent() == host
              and Path(proc.exe()).resolve() == bundle.binary]
    check(len(guards) == 1, "Expected one signed desktop containment watchdog")
    guard, = guards
    verify_watchdog(bundle, desktop, host, guard)
    return [proc for proc in children if proc != guard]


def check_relay_args(args, linux):
    relay = "10.0.2.2" if linux else "127.0.0.1"
    values = ("--disable-quic", "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
              f"--host-resolver-rules=EXCLUDE {relay}, MAP * ~NOTFOUND")
    # Chromium also rewrites /proc titles with spaces replacing NUL separators.
    remaining = list(args)
    for value in values:
        if value in remaining:
            remaining.remove(value)
        elif linux and value == values[2] and value.split()[0] in remaining:
            start = remaining.index(value.split()[0])
            fields = value.split()
            check(remaining[start:start + len(fields)] == fields, "Unexpected DNS policy")
            del remaining[start:start + len(fields)]
    check(not any(arg.startswith((*RESTRICTED, "--host-resolver-rules", "--enable-quic",
                  "--proxy-", "--no-proxy-server", "--tao-native-transport")) for arg in remaining),
          "Ambiguous relay policy")


DIRECT_DNS = ("--host-resolver-rules=MAP localhost 10.0.2.2,MAP localhost. 10.0.2.2,"
              "MAP *.localhost 10.0.2.2,MAP *.localhost. 10.0.2.2,MAP 127.0.0.1 10.0.2.2,"
              "MAP ::1 [fd00::2],MAP ::ffff:7f00:1 10.0.2.2")


def check_native_args(args, role, linux):
    remaining = list(args)
    if role == "renderer":
        check(remaining.count("--tao-native-transport") == 1,
              "A signed native renderer did not receive its transport policy")
        remaining.remove("--tao-native-transport")
    if linux and role == "network":
        if DIRECT_DNS in remaining:
            remaining.remove(DIRECT_DNS)
        elif DIRECT_DNS.split()[0] in remaining:
            fields = DIRECT_DNS.split()
            start = remaining.index(fields[0])
            check(remaining[start:start + len(fields)] == fields, "Unexpected stock resolver policy")
            del remaining[start:start + len(fields)]
    check(not any(arg.startswith((*RESTRICTED, "--host-resolver-rules", "--enable-quic",
                   "--proxy-", "--no-proxy-server", "--tao-native-transport")) for arg in remaining),
          "Unexpected native routing override")


def stock_zygote(proc, fields, floor):
    parent = proc.parent()
    check(parent is not None and parent.exe() == proc.exe(), "Missing signed zygote parent")
    role = classify(posix_metrics.arguments(parent))
    worker = role == "zygote"
    base = Path("/proc", str(proc.pid), "ns")
    other = Path("/proc", str(parent.pid), "ns")
    check(role in ("browser", "zygote") and int(fields["Threads"]) == 1
          and all(((base / name).samefile(other / name)) == worker for name in ("net", "pid", "user"))
          and (fields["NSpid"].split()[-1] == "1") != worker, "Unexpected stock zygote isolation")
    permitted = int(fields["CapPrm"], 16)
    check(int(fields["CapEff"], 16) == permitted and (permitted == 0 or worker and permitted == 1 << 21)
          and int(fields["CapAmb"], 16) == int(fields["CapInh"], 16) == 0
          and int(fields["NoNewPrivs"]) == 1 and int(fields["Seccomp"]) == 2
          and int(fields["Seccomp_filters"]) == floor + 1, "Unexpected nested worker privileges")
    return floor + 1


def linux_security(proc, role, diagnostic, floor, *, stock=False):
    status = Path("/proc", str(proc.pid), "status").read_text(encoding="ascii", errors="replace")
    fields = dict(row.split(":", 1) for row in status.splitlines() if ":" in row)
    if stock and role == "zygote":
        return stock_zygote(proc, fields, floor)
    check(int(fields["NoNewPrivs"]) == 1 and all(int(fields[key], 16) == 0
          for key in ("CapEff", "CapAmb", "CapInh", "CapPrm")), "A child retained privilege")
    ns = Path("/proc", str(proc.pid), "ns/net").stat()
    check(ns.st_ino != Path("/proc/self/ns/net").stat().st_ino, "Engine escaped the private network namespace")
    filters = int(fields["Seccomp_filters"])
    if role not in ("browser", "launcher"):
        if diagnostic:
            check(filters == floor, "Unsandboxed child does not match the isolation floor")
        else:
            extra = int(role in {"renderer", "zygote", "storage"})
            check(int(fields["Seccomp"]) == 2 and filters > floor + extra,
                  "A required child sandbox policy was not installed")
    return filters


def classify(args):
    def field(prefix):
        values = [arg[len(prefix):] for arg in args if arg.startswith(prefix)]
        check(len(values) <= 1, "Duplicate child process role")
        return values[0] if values else None
    kind = field("--type=")
    if kind is None:
        return "browser"
    if kind == "gpu-process":
        return "gpu"
    if kind == "utility":
        return {"network.mojom.NetworkService": "network", "storage.mojom.StorageService": "storage",
                "audio.mojom.AudioService": "audio", "video_capture.mojom.VideoCaptureService": "video"
                }.get(field("--utility-sub-type="), "unknown")
    return kind


def runtime_roots(bundle):
    data = bundle.home / "data"
    result = {}
    for item in [data, *(data / "engines").glob("*"), *(data / "volatile").glob("*")]:
        marker = item / ".cef-owner"
        if not os.path.lexists(marker):
            continue
        key = identity(marker)
        check(key not in result, "Two profiles share the same lease identity")
        if WINDOWS:
            result[key] = item, None
            continue
        meta = obj(item / ".cef-execution")
        candidates = list(item.glob(".cef-runtime-*"))
        check(len(candidates) == 1 and meta.get("schema") == 1, "Missing unique POSIX execution tree")
        root, = candidates
        info = root.lstat()
        check(stat.S_ISDIR(info.st_mode) and root.resolve() == root
              and (info.st_dev, info.st_ino) == (meta["dev"], meta["ino"]), "Replaced execution tree")
        result[key] = item, root
    return result


@dataclass
class Census:
    desktop: object
    host: object
    children: list
    roles: dict
    roots: dict
    verified: dict
    executions: tuple = ()
    windows_exits: dict | None = None

    def proof(self):
        return dict(desktop=redact(process_key(self.desktop)), host=redact(process_key(self.host)),
                    leaseKeys=sorted(redact(key) for key in self.roots),
                    trees=sorted(redact(key) for key in self.roles), roles=[dict(row) for row in self.roles.values()],
                    verified=self.verified)

    def interrupt(self, bundle):
        # Signal only the byte-checked plugin, never an arbitrary PID, a
        # process-group name, the QA desktop, or a renderer selected by URL.
        from ...provenance import digest_file
        pair = discover(bundle)
        check(pair == (self.desktop, self.host) and alive(self.host) and self.children
              and digest_file(Path(self.host.exe())) == bundle.record["current"]["host"]
              and all(self.host in child.parents() for child in self.children if alive(child)),
              "Refusing to interrupt an unknown process tree")
        self.host.kill()
        self.host.wait(timeout=12)
        until(lambda: alive(self.desktop) and not any(map(alive, self.children)),
              "The signed host was interrupted but its engine tree did not retire", 15)

    def normal_exit(self, bundle):
        if WINDOWS:
            from .windows_identity import confirmed_exits
            return confirmed_exits(self.windows_exits or {}, self.roles)
        receipts = posix_metrics.collect(bundle.home)
        result = []
        check(self.executions, "Missing signed execution binding")
        for digest in self.executions:
            rows = [r for r in receipts if r["binding"] == digest]
            check(len(rows) == 1 and rows[0]["exitCode"] == 0
                  and rows[0]["admitted"] and rows[0]["retired"] and rows[0]["failure"] is None
                  and rows[0]["phase"] == "shutdown" and rows[0]["evidence"]
                  and "cef-fatal" not in rows[0]["notices"],
                  "Missing a unique, orderly CEF shutdown and signed runtime retirement")
            result.append(rows[0])
        return {"nativeExit": result}

    def released(self, *, keep_host=True):
        if not alive(self.desktop) or (keep_host and not alive(self.host)):
            raise StepError("Desktop or original host ended before normal page release")
        return (not any(map(alive, self.children))
                and all(not os.path.lexists(path / ".cef-owner")
                        and not os.path.lexists(path / ".cef-execution")
                        and not any(path.glob(".cef-runtime-*")) for path, _ in self.roots.values())
                and all(not os.path.lexists(path) for path in self.roles))


def engine_tree(bundle, process, roots):
    image = Path(process.exe()).resolve()
    if WINDOWS:
        root = image.parent.parent
        check(re.fullmatch(r"TaomniCefQA-[a-f0-9]{32}", root.name)
              and re.fullmatch(r"g-[a-f0-9]{12}", image.parent.name)
              and image.name == "taomni_browser.exe", "Unexpected process in the installed Windows Job")
        return root, image.name
    allowed = [root for _, root in roots.values() if root is not None and image.is_relative_to(root)]
    check(len(allowed) == 1, "Unexpected executable outside a leased engine tree")
    return allowed[0], image.relative_to(allowed[0]).as_posix()


def census(bundle, *, instances=1, diagnostic=False, chrome=True):
    import psutil
    pair = discover(bundle)
    if not pair:
        return None
    desktop, host = pair
    pending = sorted(engine_children(bundle, pair), key=lambda c: c.create_time())
    roots = runtime_roots(bundle)
    if len(roots) != instances:
        return None
    inventory = obj(bundle.stage / "cef-index.json")["files"]
    verified = {}
    groups = {}
    private = {runtime for path, runtime in roots.values()
               if runtime is not None and path.parent.name == "volatile"}
    if WINDOWS:
        from ...module_restore_observation import generation
        from . import windows_identity
        windows_roots = {}
        host_token = windows_identity.read_token(host)
        profile_generation = generation(bundle.profile)
    floors = {}
    images = set()
    relay = bundle.record.get("relayDesktop") is True
    if relay:
        check(not WINDOWS and not diagnostic and not chrome and "namespaceSdk" not in bundle.record,
              "Stock relay verification requires an isolated POSIX case")
    protected = LINUX and bool(bundle.record.get("namespaceSdk"))
    stock = LINUX and "namespaceSdk" not in bundle.record
    executions = []
    windows_exits = {}
    for _, root in roots.values():
        if root:
            info = root.lstat()
            source = f"{root.name}/{info.st_dev}/{info.st_ino}".encode()
            executions.append(hashlib.sha256(source).hexdigest())
    from ...provenance import digest_file
    try:
        for proc in pending:
            if not alive(proc):
                continue
            root, member = engine_tree(bundle, proc, roots)
            if WINDOWS and root not in windows_roots:
                key = windows_identity.bind(root, roots, profile_generation)
                check(key not in windows_roots.values(), "Two Windows Jobs share a single profile lease")
                windows_roots[root] = key
                if roots[key][0].parent.name == "volatile":
                    private.add(root)
            args = posix_metrics.arguments(proc) if LINUX else proc.cmdline()
            role = classify(args)
            valid = {"browser", "gpu", "network", "storage", "audio", "video", "renderer", "zygote"}
            off = diagnostic and root in private
            if relay:
                check_relay_args(args, LINUX)
            if stock and not off and role in ("broker", "gpu-process-broker", "utility-broker"):
                parent = proc.parent()
                check(parent in pending and parent.exe() == proc.exe(), "Unowned service broker")
                role = posix_metrics.private_role(proc, args, role)
                valid |= {"gpu-broker", "network-broker"}
            if not off and chrome and (stock or not LINUX):
                check_native_args(args, role, LINUX)
            if protected and not off:
                role = posix_metrics.private_role(proc, args, role)
                valid |= {"gpu-guard", "network-guard", "gpu-broker", "network-broker"}
            check(role in valid,
                  "A child type is outside the signed engine policy")
            check(not any(arg.startswith(PROHIBITED) or (chrome and arg.startswith(RESTRICTED)) for arg in args),
                  "Forbidden command-line policy in an installed browser")
            if any(arg.startswith("--use-fake-device-for-media-stream") for arg in args):
                check(not diagnostic and bundle.record.get("mediaSource"),
                      "A synthetic device was present outside its own qualification")
            image = Path(proc.exe()).resolve()
            if image not in images:
                check(member in inventory and digest_file(image) == inventory[member]["sha256"],
                      "Engine image differs from the signed runtime")
                images.add(image)
            if LINUX:
                check((off or not any(arg.startswith("--no-zygote") for arg in args))
                      and (not off or role != "zygote"), "Diagnostic and normal child launch modes were mixed")
            if role != "browser":
                check(("--no-sandbox" in args) == off, "The engine's sandbox mode differs from the requested session")
            roles = groups.setdefault(root, Counter())
            roles[role] += 1
            if LINUX:
                if role != "browser":
                    check(root in floors, "Missing independent browser sandbox floor")
                floor = floors.get(root, 0)
                filters = linux_security(proc, role, off, floor, stock=stock and not off)
                if role == "browser":
                    floors[root] = max(filters, floor)
            if WINDOWS and getattr(bundle, "trace", None):
                bundle.trace.observe(proc, role)
            proof = {"role": role, "diagnostic": off}
            if not WINDOWS and not LINUX:
                from .macos_bundle import observe
                binding, parent = observe(root, proc, host, pending, role, off, args)
                proof["apple"] = dict(binding, parent=redact(process_key(parent)))
            if WINDOWS:
                proof["token"] = windows_identity.evidence(windows_identity.read_token(proc), host_token, role, off)
                if role == "browser":
                    check(root not in windows_exits, "More than one browser in a Windows engine tree")
                    windows_exits[root] = windows_identity.ExitWitness(proc, image)
            if LINUX and role == "gpu" and os.getenv("TAOMNI_QA_BROWSER_DISPLAY"):
                proof.update(posix_metrics.verify_display(args, os.environ["TAOMNI_QA_BROWSER_DISPLAY"]))
            verified[redact(process_key(proc))] = proof
    except psutil.NoSuchProcess:
        return None
    check(len(groups) <= instances, "Unexpected additional engine execution tree")
    if len(groups) != instances or any(not NEEDED <= set(row) for row in groups.values()):
        return None
    for tree, row in groups.items():
        check(row["browser"] >= 1 and row["network"] == 1 and row["gpu"] == 1, "Ambiguous supervised process roles")
        if LINUX and not (diagnostic and tree in private):
            if stock:
                check(row["browser"] == 3 and row["zygote"] == 2 and
                      row["gpu-broker"] == row["network-broker"] == 1, "Incomplete stock engine tree")
            check(row["zygote"] >= 1, "No sandboxed zygote in the supervised process tree")
    if WINDOWS:
        check(set(windows_roots.values()) == set(roots), "Missing authenticated Windows runtime owner")
    if diagnostic:
        check(len(private) == 1, "A diagnostic requires exactly one disposable engine")
    if protected:
        posix_metrics.verify_tree({root: rows for root, rows in groups.items() if not (diagnostic and root in private)})
        if diagnostic:
            root, = private
            row = groups[root]
            check(row["browser"] == 3 and set(row) <= {"browser", "renderer", "storage", "gpu", "network"}
                  and row["renderer"] >= 1, "Diagnostic failed the isolated direct-exec census")
    return Census(desktop, host, pending, groups, roots, verified, tuple(executions), windows_exits)


def sample(bundle, **options):
    return until(lambda: census(bundle, **options), "Could not identify the complete signed process tree", 18, .25)
