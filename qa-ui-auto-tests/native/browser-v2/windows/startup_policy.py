"""Windows QA process arguments and observations. Never retain raw arguments."""
from __future__ import annotations

import os
from pathlib import Path
import re

from candidate import CLIENT, EXE, require
from probe_modes import ENGINE_MODES, D3D11_ON_12, STARTUP_DIRECTORY, OFFSCREEN_RENDERING, SDK_OFFSCREEN, STANDARD_SIGNED
from service_labels import DIAGNOSTIC_SERVICES, NETWORK

FORBIDDEN = frozenset({
    "no-sandbox", "disable-gpu-sandbox", "single-process", "no-zygote-sandbox",
    "remote-debugging-port", "remote-debugging-pipe", "disable-web-security",
    "in-process-gpu", "allow-sandbox-debugging", "enable-unsafe-swiftshader",
    "gpu-launcher", "renderer-cmd-prefix", "utility-cmd-prefix",
})
ROLES = {"type", "service-sandbox-type", "utility-sub-type"}
GRAPHICS = {"use-gl", "use-angle", "disable-gpu", "disable-gpu-compositing"}


def graphics_contract(mode: str) -> tuple[str, list[str]]:
    required = ["d3d11.dll", "dxgi.dll"]
    if mode in D3D11_ON_12:
        return "d3d11on12", [*required, "d3d11on12.dll", "d3d12.dll"]
    return "d3d11", required


def private_environment(cwd: Path, nonce: str) -> dict:
    require(re.fullmatch(r"run-[0-9a-f]{16}", cwd.name) and cwd.resolve() == cwd,
            "a separate QA data directory is required")
    # Missing SystemDrive makes Windows create a literal %SystemDrive% tree
    # next to bootstrap_win.exe. Keep the cache in per-run data, away from
    # both the immutable installation and the machine's real ProgramData.
    system = os.environ["SystemRoot"]
    env = {
        "SystemRoot": system, "WINDIR": system, "PATH": str(Path(system) / "System32"),
        "TAOMNI_CEF_QA_PIPE": nonce, "TAOMNI_CEF_QA_RUN_ID": cwd.name[4:],
    }
    for name, relative in (("LOCALAPPDATA", "local"), ("APPDATA", "roaming"), ("USERPROFILE", "user"),
                           ("TEMP", "temp"), ("TMP", "temp"), ("SystemDrive", "drive"),
                           ("ProgramData", "drive/ProgramData"), ("ALLUSERSPROFILE", "drive/ProgramData")):
        path = cwd / relative
        path.mkdir(exist_ok=True)
        require(path.resolve() == path and path.is_dir(), "redirected QA environment directory")
        env[name] = str(path)
    return env


def arguments(args: list[str]) -> dict:
    switches = {}
    for arg in args:
        prefix = next((s for s in ("--", "-", "/") if arg.startswith(s)), None)
        if not prefix:
            continue
        key, _, value = arg[len(prefix):].partition("=")
        key = key.lower()
        require(key not in FORBIDDEN, "forbidden switch in observed command")
        if key == "user-data-dir" and key in switches and switches[key] == value and prefix == "--":
            continue
        if key in ROLES | GRAPHICS | {"user-data-dir"}:
            require(key not in switches and prefix == "--", "duplicate or ambiguous process classification")
            switches[key] = value
    return switches


def reviewed_switches(args: list[str]) -> dict:
    switches = arguments(args)
    role = switches.get("type", "browser")
    item = {"role": role if role in {"browser", "renderer", "gpu-process", "utility"} else "unknown"}
    if "type" in switches and role == "browser":
        item["role"] = "unknown"
    if role == "utility":
        service = switches.get("utility-sub-type")
        sandbox = switches.get("service-sandbox-type", "default")
        item["service"] = service if service in DIAGNOSTIC_SERVICES else "unknown"
        item["sandbox"] = sandbox if sandbox in {"default", "service", "network", "none"} else "unknown"
    else:
        require(not {"utility-sub-type", "service-sandbox-type"} & switches.keys(),
                "utility classification on unrelated process")
    return item


def observe_comparison(process, args: list[str], member: dict, cwd: Path, mode: str) -> None:
    switches = arguments(args)
    if member.get("service") == NETWORK:
        require(switches.get("user-data-dir") == str(cwd / "network-startup"),
                "network service did not use its isolated startup directory")
        member["isolatedStartup"] = True
    if member["role"] != "gpu-process" or mode not in OFFSCREEN_RENDERING:
        return
    angle, required = graphics_contract(mode)
    expected = {"use-gl": "angle", "use-angle": angle}
    require({key: switches[key] for key in switches.keys() & GRAPHICS} == expected,
            "unexpected ANGLE selection")
    # Module presence corroborates D3D initialization. It cannot identify the
    # physical GPU. In particular WARP is a software implementation of D3D.
    names = {Path(entry.path).name.lower() for entry in process.memory_maps(grouped=True)}
    require(set(required) <= names and not names.intersection(
        {"vk_swiftshader.dll", "d3d10warp.dll", "d3d12warp.dll"}), "no verified D3D11 module set")
    member["angle"] = angle
    member["graphicsModules"] = required


def check_standard_access(network: dict) -> None:
    rights = network.get("directoryAccess")
    readonly = {"installation", EXE, CLIENT, "chrome_elf.dll", "libcef.dll", "startup", "dictionaries"}
    private = {"owner", "profile", "localState"}
    require(isinstance(rights, dict) and set(rights) == readonly | private,
            "missing network directory access checks")
    for key, sample in rights.items():
        require(isinstance(sample, dict) and set(sample) == {"read", "rx", "modify"}
                and sample["read"] is (key in readonly) and sample["rx"] is (key in readonly)
                and sample["modify"] is False, "unexpected network access to " + key)


def check_comparison(record: dict, census: list[dict]) -> None:
    if record.get("mode") not in STARTUP_DIRECTORY:
        return
    launches = [event["event"] for event in record["events"]]
    rows = record["jobTimeline"]["processes"]
    for event, key, value in (("launch network", "service", NETWORK), ("launch gpu", "role", "gpu-process")):
        matches = [row for row in rows if row.get(key) == value]
        live = [row for row in census if row.get(key) == value]
        require(launches.count(event) == len(matches) == len(live) == 1
                and live[0]["pid"] == matches[0]["pid"], "missing or restarted GPU or network service")
        if value == NETWORK:
            require(live[0].get("isolatedStartup") is True, "missing isolated network startup evidence")
            if record["mode"] in STANDARD_SIGNED or record["mode"] in SDK_OFFSCREEN:
                check_standard_access(live[0])
        elif record["mode"] in OFFSCREEN_RENDERING:
            if record["mode"] in STANDARD_SIGNED or record["mode"] in SDK_OFFSCREEN:
                size = matches[0].get("gpuDirectoryCharacters")
                require(type(size) is int and 3 < size < 260, "missing verified GPU directory")
                if record["mode"] in ENGINE_MODES:
                    require(matches[0].get("gpuDirectoryForm") == "canonical" and size <= 96,
                            "engine requires a compact canonical GPU directory")
                else:
                    require(matches[0].get("gpuDirectoryForm", "alias") == "alias",
                            "expected a verified GPU directory alias")
            angle, required = graphics_contract(record["mode"])
            require(live[0].get("angle") == angle
                    and live[0].get("graphicsModules") == required,
                    "missing GPU evidence")
