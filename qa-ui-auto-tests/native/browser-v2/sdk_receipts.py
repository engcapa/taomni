"""Read two pinned Linux QA experiments for TC-BV2-SDK-001.

Only the checkout supplies observer code. No script, URL, executable or
arbitrary evidence path can be selected by this Native case.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import sys

HERE = Path(__file__).resolve().parent
SDK = HERE / "sdk"
if SDK.resolve() != SDK:
    raise ValueError("expected the local SDK reviewer")
sys.path.insert(0, str(SDK))
import review_sdk
import review_upgrade
import sdk_bundle as bundle
from distribution import require
from receipt_replay import Archive, parse

CASE = "TC-BV2-SDK-001"
EVIDENCE = HERE.parents[2] / "qa-ui-auto-report/_local"
OPERATIONS = {"close", "cycle", "cycle-again", "kill-desktop", "kill-host", "kill-host-again",
              "kill-engine", "kill-engine-again"}


def selection(pins: str) -> dict:
    require(0 < len(pins) <= 320, "missing SDK evidence")
    selected = {}
    for token in pins.split(","):
        match = re.fullmatch(r"(cpu|upgrade)=(cef-[a-z0-9-]{1,60})@([a-f0-9]{64})", token)
        require(match is not None and match[1] not in selected, "invalid SDK evidence")
        selected[match[1]] = (match[2], match[3])
    require(selected.keys() == {"cpu", "upgrade"} and all(
        a != b for a, b in zip(selected["cpu"], selected["upgrade"], strict=True)),
        "missing or reused SDK evidence")
    return selected


def bind(cpu: dict, upgrade: dict) -> dict:
    for data in (cpu, upgrade):
        require(not {"passed", "admitted", "offlineMappings", "standalonePassed",
                     "installationPassed", "displayOnly", "blankOnly"}.intersection(data),
                "unexpected admission claim")
    active = cpu["desktop"]
    installed = upgrade["stages"][1]["desktop"]
    require(cpu["inventory"] == bundle.CPU.inventory and cpu["base"]["version"] == bundle.CPU.version
            and cpu["base"]["sha256"] == upgrade["update"]["sha256"] == bundle.CPU.archive
            and cpu["base"]["envelopeSha256"] != upgrade["update"]["envelopeSha256"]
            and cpu["qaPublicKeySha256"] != upgrade["qaPublicKeySha256"]
            and cpu["installer"]["sha256"] == upgrade["installer"]["sha256"]
            and cpu["sources"] == upgrade["sources"] and cpu["sdk"] == upgrade["sdk"],
            "unrelated SDK archives, installer inputs or shared test key")
    require(all(active[k] == installed[k] for k in (
        "qaDesktop", "archives", "sources", "rustc", "inventory", "harness"))
        and all(active["owner"] != s["desktop"]["owner"] == upgrade["linked"] for s in upgrade["stages"]),
        "different QA build or reused SDK observer")
    return active["qaDesktop"]


def observations(cpu: dict, upgrade: dict) -> dict:
    for proof in (cpu, upgrade):
        require(proof["fixtureReleased"] is False and proof["sandboxGatePassed"] is False,
                "blank control cannot admit a document")
    require(cpu["desktopReadPixels"] is True and cpu["reopened"] == 3
            and cpu["tracked"].keys() == cpu["guards"].keys() == OPERATIONS
            and cpu["nestedZygoteSamples"].keys() == OPERATIONS
            and all(value is True for value in cpu["guards"].values())
            and all(type(n) is int and n == 3 for n in cpu["nestedZygoteSamples"].values()),
            "incomplete SDK desktop or namespace observations")
    stages = upgrade["launches"]
    require(upgrade["retained"] is True and len(stages) == 3
            and re.fullmatch(r"[a-f0-9]{64}", upgrade["stableDesktop"])
            and re.fullmatch(r"[a-f0-9]{64}", upgrade["stableProfile"]),
            "missing stable desktop, cold launch or retained data")
    for row, stage, pin in zip(stages, ("original", "upgraded", "restored"),
                               (bundle.DISPLAY, bundle.CPU, bundle.DISPLAY), strict=True):
        require(row["stage"] == stage and row["version"] == pin.version
                and row["desktopReadPixels"] is (pin == bundle.CPU)
                and type(row["nestedZygoteSamples"]) is int and row["nestedZygoteSamples"] == 3,
                "wrong SDK mode or version history")
    return dict(operations=cpu["tracked"], reopened=cpu["reopened"], cold=stages, retained=True,
                stableDesktop=upgrade["stableDesktop"], stableProfile=upgrade["stableProfile"],
                desktopReadPixels=True, guardsComplete=True, fixtureReleased=False,
                sandboxGatePassed=False)


def replay(pins: str) -> dict:
    selected = selection(pins)
    raw, checks = {}, {}
    for key, reviewer in (("cpu", review_sdk), ("upgrade", review_upgrade)):
        directory, pin = selected[key]
        root = EVIDENCE / directory
        require(Path(reviewer.__file__).resolve() == SDK / (reviewer.__name__ + ".py"),
                "wrong SDK reviewer")
        raw[key] = parse(Archive(root).read("receipt.json", pin))
        checks[key] = reviewer.review(root, pin)
    native = bind(**raw)
    return dict(case=CASE, scriptSha256=hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
                receipts={k: item[1] for k, item in selected.items()},
                installer=raw["cpu"]["installer"]["sha256"], sourceInputs=len(raw["cpu"]["sources"]),
                binarySha256=native["binary_sha256"], sourceSha256=native["source_sha256"],
                lifecycleVerified=True, **observations(**checks))


if __name__ == "__main__":
    require(sys.platform == "linux" and os.getuid() != 0 and sys.argv[1:] == [CASE], "Linux Native QA only")
    print(json.dumps(replay(sys.stdin.read(321)), sort_keys=True))
