"""Compile the five Linux desktop entry paths against one verified release.

No signer, executable output, profile or installed module is involved.
Metadata-only checking does not validate any package or authorize launch.
"""
from __future__ import annotations

import os
from pathlib import Path
import subprocess
import sys
import tempfile

import build_owner
from distribution import require


MODES = {
    "ordinary": (),
    "display": ("sdk_compare",),
    "angle": ("sdk_compare", "qa_windowless"),
    "cpu": ("sdk_compare", "qa_windowless", "qa_cpu_view"),
    "switch": ("sdk_compare", "qa_sdk_switch"),
}


def check(root: Path):
    require(os.getuid() != 0, "unprivileged Linux QA only")
    desktop = build_owner.desktop(root)
    binary, _ = desktop
    product = build_owner.fingerprint(binary)
    names = ("taomni_lib", "libc", "sha2", "taomni_plugin_api", "taomni_profile_locks",
             "serde_json", "base64", "minisign_verify")
    deps = {name: build_owner.crate(binary.parent, product, name) for name in names}
    sources = build_owner.sources(root)
    with tempfile.TemporaryDirectory() as name:
        work = Path(name)
        # include! must parse a valid expression. No real credentials or
        # synthetic trust records are needed to type check the Rust paths.
        table = work / "empty.inc"
        table.write_text("&[]")
        env = dict(os.environ)
        for key in ("OWNER_INVENTORY", "OWNER_HARNESS", "OWNER_OFFLINE_SETTINGS", "OWNER_SIGNED_MODULE",
                    "OWNER_UPDATE_INVENTORY", "OWNER_SIGNED_UPDATE"):
            env[key] = str(table)
        for mode, flags in MODES.items():
            args = ["rustc", "--edition=2024", "--crate-name=linux_owner_qa", "--emit=metadata",
                    "-Ldependency=" + str(binary.parent / "deps")]
            for flag in flags:
                args.extend(("--cfg", flag))
            for crate in (names if flags else names[:3]):
                args.extend(("--extern", f"{crate}={deps[crate]}"))
            subprocess.run([*args, build_owner.HERE / "main.rs", "-o", work / (mode + ".rmeta")],
                           cwd=root, env=env, check=True, timeout=120)
            print("Type checked", mode, flush=True)
    require(build_owner.desktop(root) == desktop and build_owner.sources(root) == sources, "changed desktop")


if __name__ == "__main__":
    os.umask(0o077)
    check(Path(sys.argv[1]))
