"""Independent Metal readback and admission checks for the macOS blank probe."""
import json
from pathlib import Path
import platform
import plistlib
import re
import subprocess

from bundle_inventory import inspect_binary

# Chromium 158.0.8127.108 pins ANGLE 5325970247c1. Match its macOS model
# floors in src/common/apple_platform_utils.mm (IsMetalRendererAvailable).
MINIMUM = {"MacBookAir": (8, 1), "MacBookPro": (13, 1), "MacBook": (9, 1),
           "Macmini": (8, 1), "iMac": (17, 1), "iMacPro": (1, 1)}


class AngleUnavailable(ValueError):
    """Only the signed Metal preflight can establish a missing prerequisite."""


def blockers(control):
    if (control["step"] == "no-metal-device" and control["exitCode"] == 1
            and control["deviceCount"] == control["registryId"] == 0
            and control["redPixels"] == control["whitePixels"] == 0
            and control["readbackPassed"] is False and control["mac2"] is False):
        return ["no-metal-device"]
    issues = []
    if (control["exitCode"] != 0 or control["readbackPassed"] is not True or control["step"] != "complete"
            or control["deviceCount"] < 1 or control["registryId"] <= 0
            or control["redPixels"] != 400000 or control["whitePixels"] != 400000):
        issues.append("metal-readback")
    model = re.fullmatch(r"([A-Za-z]+)([0-9]+),([0-9]+)", control["model"])
    if model and model[1] in MINIMUM and (int(model[2]), int(model[3])) < MINIMUM[model[1]]:
        issues.append("angle-model")
    if control["mac2"] is not True:
        issues.append("angle-mac2")
    return issues


def preflight(root, sdk, record):
    source = Path(__file__).resolve().parent.parent / "graphics/metal.mm"
    binary = root / "metal-control"
    # Command-line Metal clients need CoreGraphics to get a default device.
    subprocess.run(["/usr/bin/xcrun", "clang++", "-std=c++20", "-O2", "-fobjc-arc",
                    "-framework", "CoreGraphics", "-framework", "Foundation",
                    "-framework", "Metal", source, "-o", binary], check=True, timeout=90)
    subprocess.run(["/usr/bin/codesign", "--force", "--sign", "-", "--timestamp=none", binary],
                   check=True, timeout=15)
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", binary], check=True, timeout=15)
    digest = inspect_binary(binary, sdk, library=False)
    result = subprocess.run([binary], stdout=subprocess.PIPE, timeout=15)
    control = record["metal"] = {"exitCode": result.returncode, "binarySha256": digest,
                                 "macOS": platform.mac_ver()[0]}
    measurement = json.loads(result.stdout)
    control.update(measurement)
    control["model"] = subprocess.check_output(
        ["/usr/sbin/sysctl", "-n", "hw.model"], text=True, timeout=2).strip()
    vm = subprocess.run(["/usr/sbin/sysctl", "-n", "kern.hv_vmm_present"],
                        capture_output=True, text=True, timeout=2)
    control["hypervisor"] = {"0": False, "1": True}.get(vm.stdout.strip()) if not vm.returncode else None
    return assess(control)


def assess(control):
    reasons = control["blockers"] = blockers(control)
    if reasons:
        if (reasons == ["no-metal-device"] or
                (set(reasons) <= {"angle-model", "angle-mac2"} and type(control["mac2"]) is bool)):
            raise AngleUnavailable(", ".join(reasons))
        raise ValueError("Metal validation failed: " + ", ".join(reasons))
    return control


def intel_queues(devices, pid):
    # Export only this Helper's command queues, never other clients or argv.
    queues = []
    for device in devices:
        if device.get("IOObjectClass") != "IntelAccelerator":
            continue
        for item in device.get("IORegistryEntryChildren", []):
            if (item.get("IOObjectClass") == "IGAccelCommandQueue"
                    and item.get("IOUserClientCreator", "").startswith(f"pid {pid}, ")):
                queues.append({"registryId": device.get("IORegistryEntryID"),
                               "queueId": item.get("IORegistryEntryID"),
                               "lastSubmittedTime": item.get("lastSubmittedTime"),
                               "accumulatedGPUTime": item.get("accumulatedGPUTime")})
    return queues


def sample_intel(pid, command):
    options = [arg for arg in command.split() if arg.startswith((b"--use-gl=", b"--use-angle="))]
    sample = {"angleMetal": sorted(options) == [b"--use-angle=metal", b"--use-gl=angle"]}
    try:
        raw = subprocess.check_output(
            ["/usr/sbin/ioreg", "-a", "-l", "-r", "-c", "IOAccelerator"], timeout=2)
        sample["queues"] = intel_queues(plistlib.loads(raw), pid)
    except (OSError, subprocess.SubprocessError, plistlib.InvalidFileException):
        sample["queues"] = []
    return sample


def verified_intel(control, helpers):
    samples = [item.get("metal", {}) for item in helpers.values() if item["role"] == "gpu"]
    if (control["hypervisor"] is not False or control["kind"] != "intel" or blockers(control)
            or len(samples) != 1 or not samples[0].get("angleMetal")):
        return False
    return any(queue["registryId"] == control["registryId"] and all(
        type(queue[key]) is int and queue[key] > 0
        for key in ("queueId", "lastSubmittedTime", "accumulatedGPUTime")
    ) for queue in samples[0].get("queues", []))
