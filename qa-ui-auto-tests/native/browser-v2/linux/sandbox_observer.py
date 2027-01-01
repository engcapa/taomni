"""Read only the QA descendants inside one private Linux PID namespace."""
from __future__ import annotations

import os
from pathlib import Path

import control_channels
from mapped_system import Inventory
from thread_evidence import identity, namespace, status
import thread_evidence
import role_namespaces
import offline_traffic


RUNTIME = "/opt/taomni-cef-qa"
CLIENT = RUNTIME + "/taomni_cef_qa"
HOST = RUNTIME + "/taomni_cef_host_qa"
PROC = Path("/proc")
REQUIRED = {"renderer", "gpu-process", "network"}
# Source-reviewed layers for this exact SDK and Linux launcher. Never
# take the issuer list from a child, receipt, environment or switch.
ZYGOTE_FILTERS = ("qa-entry",)
SERVICES = {
    "network.mojom.NetworkService": "network",
    "storage.mojom.StorageService": "storage",
    "audio.mojom.AudioService": "audio",
    "data_decoder.mojom.DataDecoderService": "decoder",
}
UNSAFE = ("--no-sandbox", "--disable-gpu-sandbox", "--disable-seccomp-filter-sandbox",
          "--allow-sandbox-debugging", "--gpu-sandbox-allow-sysv-shm", "--disable-landlock-sandbox",
          "--single-process", "--remote-debugging", "--disable-namespace-sandbox",
          "--disable-setuid-sandbox", "--no-zygote-sandbox", "--disable-web-security",
          "--enable-unsafe-swiftshader", "--enable-unsafe-webgpu", "--enable-webgpu-developer-features",
          "--ignore-gpu-blocklist", "--disable-domain-blocking-for-3d-apis", "--enable-webgl-draft-extensions",
          "--enable-experimental-web-platform-features", "--use-webgpu-adapter")
SERVICE_LABELS = {"network", "none", "utility", "audio", "service", "on-device-model-execution"}


def require(ok, reason: str):
    if not ok:
        raise ValueError(reason)


def classify(argv: list[str], executable: str) -> tuple[str, str]:
    def option(prefix: str):
        if any(arg in (prefix, prefix[:-1]) for arg in argv):
            return "ambiguous"
        values = [arg[len(prefix):] for arg in argv if arg.startswith(prefix)]
        return values[0] if len(values) == 1 else "ambiguous" if values else ""

    # Chromium accepts single-dash switches and stops parsing at "--".
    # Only canonical, unambiguous child identities are evidence here.
    keys = {arg.partition("=")[0] for arg in argv}
    if "--" in argv or keys & {"-type", "-utility-sub-type", "-service-sandbox-type"}:
        return "unknown", ""
    kind = option("--type=")
    if kind != "utility" and keys & {"--utility-sub-type", "--service-sandbox-type"}:
        return "unknown", ""
    if executable == HOST and not argv:
        return "supervisor", ""
    if executable != CLIENT:
        return "unknown", ""
    if not kind:
        return ("unknown" if argv else "browser"), ""
    if kind == "utility":
        service = SERVICES.get(option("--utility-sub-type="), "unknown")
        sandbox = option("--service-sandbox-type=")
        return service, sandbox if sandbox in SERVICE_LABELS else "unrecognized"
    if kind in {"renderer", "gpu-process", "zygote", "crashpad-handler"}:
        return kind, ""
    return "unknown", ""


MAX_COMMAND_BYTES = 128 * 1024
# posix_app.cc sets this exact offline rule. Chromium flattens argv in
# the process title, while its wait-only guardian retains NUL boundaries.
OFFLINE_RULE = "--host-resolver-rules=MAP * ~NOTFOUND"


def checked_arguments(fields: list[str], title: bool) -> list[str]:
    args = fields[0].split() if title else fields
    indices = [i for i, arg in enumerate(args)
               if arg.lstrip("-").partition("=")[0] == "host-resolver-rules"]
    if indices:
        require(len(indices) == 1, "ambiguous-resolver")
        index = indices[0]
        if title:
            require(args[index:index + 3] == OFFLINE_RULE.split()
                    and (" " + OFFLINE_RULE) in fields[0], "unexpected-resolver")
            args[index:index + 3] = [OFFLINE_RULE]
        require(args[index] == OFFLINE_RULE and
                (index + 1 == len(args) or args[index + 1].startswith("-")), "unexpected-resolver")
    require(all(" " not in field or field == OFFLINE_RULE for field in args), "ambiguous-cmdline")
    return args


def unsafe_switches(argv: list[str]) -> list[str]:
    # Never retain values, study parameters or command lines in a receipt.
    # Chromium also recognizes single-dash options. Keep the reported labels
    # canonical, never include the untrusted values.
    normalized = ["-" + arg if arg.startswith("-") and not arg.startswith("--") else arg for arg in argv]
    names = {prefix for arg in normalized for prefix in UNSAFE if arg.startswith(prefix)}
    protected = ("NetworkServiceSandbox", "NetworkServiceSyscallFilter", "NetworkServiceFileAllowlist")
    required = {
        "--no-unsandboxed-zygote": "--no-unsandboxed-zygote",
        "--gpu-sandbox-failures-fatal": "--gpu-sandbox-failures-fatal=yes",
        "--gpu-sandbox-start-early": "--gpu-sandbox-start-early",
        "--use-gl": "--use-gl=angle",
        "--use-angle": "--use-angle=swiftshader",
    }
    incompatible = {"--no-zygote", "--disable-gpu", "--in-process-gpu", "--gpu-launcher", "--utility-cmd-prefix",
                    "--renderer-cmd-prefix", "--zygote-cmd-prefix"}
    seen = set()
    for raw, arg in zip(argv, normalized, strict=True):
        key, _, value = arg.partition("=")
        if arg != raw and key in required:
            names.add(key)
        if key in incompatible or (key in required and (key in seen or arg != required[key])):
            names.add(key)
        seen.add(key)
        if key == "--disable-features" and (not value or any(name in value for name in protected)):
            names.add(key)
        if key == "--enable-features" and (not value or "NetworkServiceInProcess" in value
                                           or "WebGPUService" in value):
            names.add(key)
    return sorted(names)


def describe_arguments(raw: bytes, executable: str | None = None) -> dict:
    """Recognize only controlled program names and option labels.

    Linux may expose a Chromium process title as one space-delimited field.
    A title is a hint, never a substitute for the checks on exe, maps,
    ownership and sandbox. Keep values, arbitrary names and paths out of QA.
    """
    require(0 < len(raw) <= MAX_COMMAND_BYTES, "invalid-cmdline-size")
    fields = raw.rstrip(b"\0").decode("utf-8", "strict").split("\0")
    require(all(fields) and all(field.isprintable() for field in fields), "invalid-cmdline")
    if " " in fields[0]:
        require(len(fields) == 1 and not fields[0].startswith(" "), "mixed-cmdline")
        form = "title"
        argv = checked_arguments(fields, True)
    else:
        form = "argv"
        argv = checked_arguments(fields, False)
    require(0 < len(argv) <= 1024, "argument-count")
    option_names = unsafe_switches(argv)
    program = argv[0]
    role, service = classify(argv[1:], program)
    if executable is not None and executable != program:
        role, service = "unknown", ""
    # Chromium changes the title of a forked syscall broker. Classify only
    # a fixed, value-free hint. Neither that label nor its parent grants entry.
    hint = ""
    if role == "unknown" and len(argv) == 2 and program == executable == CLIENT:
        for name in ("broker", "utility-broker", "gpu-process-broker"):
            if argv[1] == "--type=" + name:
                hint = name
    # Neither switch identifies an active driver. Require actual executable
    # mappings for the installed Vulkan loader and driver in every GPU row.
    intent = (role == "gpu-process" and argv.count("--use-gl=angle") == 1
              and argv.count("--use-angle=swiftshader") == 1 and not option_names)
    # Preserve the normal veto for --use-gl=disabled. Separately count
    # whether a blank-only display observation matched its strict command.
    switches = [arg.lstrip("-").partition("=")[0] for arg in argv[1:] if arg.startswith("-")]
    no_gl = (option_names == ["--use-gl"] and argv.count("--use-gl=disabled") == 1
             and switches.count("use-gl") == switches.count("type") == 1
             and "use-angle" not in switches and "gpu-sandbox-start-early" not in switches)
    display = (no_gl and role == "gpu-process" and "utility-sub-type" not in switches
               and "service-sandbox-type" not in switches and argv.count("--gpu-sandbox-failures-fatal=yes") == 1)
    # Chromium copies kUseGL from the browser to utilities. This cannot
    # count as a GPU witness or waive the regular profile's GL veto.
    display_network = (no_gl and role == "network" and service == "network"
                       and switches.count("utility-sub-type") == switches.count("service-sandbox-type") == 1
                       and "gpu-sandbox-failures-fatal" not in switches)
    return {"role": role, "brokerHint": hint, "serviceSandbox": service, "argumentFormat": form,
            "displayProbeCommand": display, "displayNetworkCommand": display_network,
            "gpuFailureFatal": (role == "gpu-process" and not option_names
                                and argv.count("--gpu-sandbox-failures-fatal=yes") == 1),
            "softwareDriverRequested": intent,
            "argumentCount": len(argv), "unsafeOption": bool(option_names),
            "unsafeSwitches": option_names}


def read_arguments(entry: Path, executable: str | None = None) -> dict:
    with (entry / "cmdline").open("rb") as stream:
        return describe_arguments(stream.read(MAX_COMMAND_BYTES + 1), executable)


def mapped_images(entries: list[str], executable: str, role: str, audit: Inventory) -> dict:
    """Match the actual mapped objects by device and inode as well as path."""
    expected = {executable}
    if role != "supervisor":
        expected.add(RUNTIME + "/libcef.so")
    allowed = expected | {RUNTIME + "/" + name for name in ("libvulkan.so.1", "libvk_swiftshader.so")}
    mapped = set()
    for line in entries:
        parts = line.split(maxsplit=5)
        if len(parts) != 6:
            continue
        path = parts[5]
        if path.startswith(RUNTIME + "/") and "x" in parts[1] and path not in allowed:
            raise ValueError("extra-image")
        if "libcef.so" in path and path != RUNTIME + "/libcef.so":
            raise ValueError("unexpected-library")
        if path not in allowed or "x" not in parts[1]:
            continue
        info = Path(path).lstat()
        device = tuple(int(n, 16) for n in parts[3].split(":"))
        require(device == (os.major(info.st_dev), os.minor(info.st_dev))
                and info.st_ino == int(parts[4]), "stale-mapped-image")
        mapped.add(path)
    return {"mappedExpectedCef": expected <= mapped and
            (role != "supervisor" or mapped == expected),
            "runtimeImages": sorted(Path(name).name for name in mapped & allowed),
            **audit.inspect(entries, allowed)}


def inspect(pid: int, baseline: dict, channels: dict[str, str], audit: Inventory,
            progress: dict, membership: role_namespaces.Membership, *, desktop_target=None) -> dict:
    entry = PROC / str(pid)
    start, parent, phase = identity(entry)
    require(phase not in ("Z", "X"), "exited-child")
    progress["stage"] = "executable"
    executable = os.readlink(entry / "exe")
    progress["stage"] = "arguments"
    arguments = read_arguments(entry, executable)
    role = arguments["role"]
    progress["stage"] = "environment"
    variables = (entry / "environ").read_bytes().split(b"\0")
    names = {item.split(b"=", 1)[0] for item in variables}
    progress["stage"] = "descriptors"
    if desktop_target == (pid, start, parent):
        from control_targets import desktop_descriptors
        require(role == "browser" and executable == CLIENT, "not a desktop browser")
        handles = desktop_descriptors(entry, (start, parent), channels, progress)
    else:
        handles = control_channels.collect(entry, channels)
    progress["stage"] = "mappings"
    require(executable in (CLIENT, HOST), "unknown-image")
    images = mapped_images((entry / "maps").read_text().splitlines(), executable, role, audit)
    progress["stage"] = "image-identity"
    require(os.path.samestat((entry / "exe").stat(), Path(executable).lstat()), "wrong-image")
    progress["stage"] = "isolation"
    current = role_namespaces.read(entry)
    data = {
        "pid": pid, "start": start, "parent": parent, **arguments,
        "imageKnown": True, **images,
        "loaderOverride": any(name.startswith(b"LD_") or name in {b"PATH", b"CEF_PATH"}
                              for name in names),
        **handles,
        "controlVariable": b"TAOMNI_CEF_QA_CHANNEL" in names,
        **membership.describe(current, baseline),
        "traffic": offline_traffic.sample(entry),
        **status(entry, leader=(pid, parent)),
    }
    data["identityScope"] = role_namespaces.identity_scope(entry, data["privateUser"])
    progress["stage"] = "threads"
    data["threads"] = thread_evidence.collect(entry, data)
    progress["stage"] = "recheck"
    require(role_namespaces.read(entry) == current, "changed-namespace")
    require(identity(entry)[:2] == (start, parent), "changed-child")
    return data


def blockers(records: list[dict], baseline: dict, topology: str, *, retired=False) -> list[str]:
    """The outer offline harness alone must never count as Chromium confinement."""
    reasons = role_namespaces.refusals(records)
    roles = [row["role"] for row in records]
    if roles.count("browser") != 1 or roles.count("supervisor") != int(topology == "host"):
        reasons.add("owner-count")
    for item in REQUIRED - set(roles):
        reasons.add(f"{item}:absent")
    for row in records:
        role = row["role"]
        if "desktopHold" in row:
            reasons.add("desktop-ownership-only")
        reasons.update(role + ":" + reason for reason in thread_evidence.validate(row))
        if not offline_traffic.silent(row.get("traffic")):
            reasons.add(role + ":traffic-or-gap")
        if not control_channels.consistent(row, topology):
            reasons.add(role + ":control-descriptors")
        if role in ("unknown", "crashpad-handler"):
            reasons.add("unclassified-role")
        if not (row["uidMatches"] and row["gidMatches"] and row["imageKnown"]
                and row["mappedExpectedCef"] and row["noNewPrivileges"]):
            reasons.add(role + ":identity-or-privileges")
        if role == "zygote" and row.get("capabilitySet") == "sys-admin":
            # A nested user namespace limits scope, but does not drop bit 21.
            reasons.add("zygote:sys-admin")
        if row["capable"] or row["unsafeOption"] or row["loaderOverride"]:
            reasons.add(role + ":unsafe")
        if role == "supervisor" or role == "browser":
            if topology == "host" and not row["inheritedInternal"]:
                reasons.add(role + ":missing-second-channel")
            if topology == "direct" and row["inheritedInternal"]:
                reasons.add(role + ":unexpected-second-channel")
            if role == "browser" and topology == "host" and row["inheritedControl"]:
                reasons.add("browser:host-fd")
            continue
        if row["inheritedControl"] or row["inheritedInternal"] or row["controlVariable"]:
            reasons.add(role + ":leaked-owner-channel")
        if row["serviceSandbox"] in ("none", "unrecognized"):
            reasons.add(role + ":service-sandbox")
        if role == "gpu-process":
            if row.get("gpuFailureFatal") is not True:
                reasons.add("gpu-process:fatal-unverified")
            driver = ["libcef.so", "libvk_swiftshader.so", "libvulkan.so.1", "taomni_cef_qa"]
            if row.get("softwareDriverRequested") is not True or row.get("runtimeImages") != driver:
                reasons.add("gpu-process:driver-unverified")
        if role == "network" and row["serviceSandbox"] != "network":
            reasons.add("network:unverified-policy")
        if not (row["privatePid"] and row["privateUser"] and row["privateNet"]):
            reasons.add(role + ":namespace")
        # Seccomp_filters is a count, with no installing component or
        # policy identity. In Chromium 5ff9b21a ZygoteMain enters layer
        # one and starts ProcessRequests without a zygote BPF policy.
        # Neither a QA layer nor an unexplained extra filter can prove
        # otherwise. A future SDK needs independent attestation here.
        if role == "zygote":
            expected = baseline["filters"] + len(ZYGOTE_FILTERS) + int(retired)
            if row["seccomp"] != 2 or row["filters"] != expected:
                reasons.add("zygote:unexpected-filter-stack")
            if ("chromium" not in ZYGOTE_FILTERS or row["seccomp"] != 2
                    or row["filters"] != expected):
                reasons.add("zygote:seccomp")
            continue
        # Children inherit the entry filter, never the retirement layer.
        inherited = int(role in ("renderer", "storage"))
        if row["seccomp"] != 2 or row["filters"] <= baseline["filters"] + inherited:
            reasons.add(role + ":seccomp")
    return sorted(reasons)


def environment() -> dict:
    root = PROC / "self"
    return {key: namespace(root, key) for key in ("pid", "user", "net")} | status(root)


def processes() -> dict:
    # The outer launcher sets up this isolated namespace with bwrap as PID 1.
    require(os.readlink("/proc/1/exe").endswith("/bwrap") and os.getppid() == 1,
            "private-pid-namespace-required")
    table = {}
    for path in PROC.iterdir():
        if not path.name.isdecimal() or int(path.name) in (1, os.getpid()):
            continue
        try:
            table[int(path.name)] = identity(path)
        except (FileNotFoundError, ProcessLookupError):
            continue
    return table


def loopback_only() -> bool:
    rows = (PROC / "net/dev").read_text().splitlines()[2:]
    return [line.split(":")[0].strip() for line in rows] == ["lo"]


def incomplete(pid: int, start: int, error: Exception) -> dict:
    # Status remains useful when a sandboxed process denies maps or ns access.
    # A role derived solely from argv is never a positive identity observation.
    result = {"pid": pid, "start": start, "error": type(error).__name__}
    entry = PROC / str(pid)
    try:
        fields = status(entry)
        arguments = read_arguments(entry)
        if identity(entry)[0] == start:
            result.update(fields, roleHint=arguments.pop("role"),
                          serviceHint=arguments.pop("serviceSandbox"), **arguments)
    except (OSError, KeyError, ValueError, IndexError):
        pass
    return result


def observe(baseline: dict, channels: dict[str, str], topology: str,
            membership: role_namespaces.Membership | None = None, *, desktop_target=None, retired=False) -> dict:
    membership = membership or role_namespaces.Membership()
    table = processes()
    evidence, missing = [], []
    audit = Inventory()
    for pid in sorted(table):
        progress = {"stage": "identity"}
        try:
            row = inspect(pid, baseline, channels, audit, progress, membership, desktop_target=desktop_target)
            require((row["start"], row["parent"]) == table[pid][:2], "replaced-during-observation")
            evidence.append(row)
        except (OSError, KeyError, ValueError, IndexError) as error:
            missing.append(incomplete(pid, table[pid][0], error) | progress)
    failures = blockers(evidence, baseline, topology, retired=retired)
    after = processes()
    if {k: v[:2] for k, v in table.items()} != {k: v[:2] for k, v in after.items()}:
        failures.append("process-churn")
    if missing:
        failures.append("incomplete-observation")
    if not loopback_only():
        failures.append("network-isolation")
    return {"roles": evidence, "gaps": missing, "blockers": failures, "processCount": len(table),
            "systemFiles": audit.used(evidence)}
