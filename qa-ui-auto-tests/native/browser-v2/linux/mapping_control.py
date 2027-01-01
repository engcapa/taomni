"""Calibrate system ELF observation on two inert, unprivileged child processes."""

import os
from pathlib import Path
import subprocess

import mapped_system
from mapped_system import Inventory, require
from thread_evidence import identity, status


def observe(command: list[str]) -> dict:
    audit = Inventory()
    image = Path(command[0]).resolve(strict=True)
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
        child.stdin.write(b"ready")
        child.stdin.flush()
        require(child.stdout.read(5) == b"ready", "mapping control failed")
        task = Path("/proc") / str(child.pid)
        birth, parent, _ = identity(task)
        require(parent == os.getpid() and (task / "exe").samefile(image), "unexpected control image")
        scope = status(task, leader=(child.pid, parent))
        require(scope["pidDepth"] == 1 and not scope["pidInit"] and scope["capabilitySet"] == "none",
                "unexpected control privileges")
        record = audit.inspect((task / "maps").read_text().splitlines(), {str(image)})
        require(child.poll() is None and (task / "exe").samefile(image)
                and identity(task)[:2] == (birth, parent), "changed control")
        child.stdin.close()
        require(child.wait(timeout=3) == 0, "control exit")
    return {"systemFiles": audit.used([record]), "roles": [record]}


def run():
    # Exercise the generic ELF checks before specifically testing the two
    # role policies against each set of real mappings. These are synthetic
    # role assignments. They never enter the signed launch evidence.
    plain = observe(["/usr/bin/cat"])
    linked = observe(["/probe/graphics-control"])
    seen = {}
    for sample, role in ((plain, "supervisor"), (linked, "browser")):
        mapped_system.check_sample(sample, seen)
        require(not mapped_system.consistent([sample]), "unlabelled process accepted")
        row = sample["roles"][0]
        for profile in ("supervisor", "browser"):
            row["role"] = profile
            require(mapped_system.consistent([sample]) is (profile == role), "incorrect graphics admission")
        del row["role"]
    print("Verified live system mappings", len(seen), "and both graphics policies.")
