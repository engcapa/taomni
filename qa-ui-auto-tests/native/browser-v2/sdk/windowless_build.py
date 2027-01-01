"""Build the separate blank-only windowless entry. Never load a CEF image here."""
from __future__ import annotations

from pathlib import Path
import subprocess

from build_candidate import CXX, ENV, FLAGS, GRAPHICS, SYSTEM, file_record, inputs
from distribution import digest, pinned_sdk, require
from runtime_image import CLIENT, check_root, inspect_image


HERE = Path(__file__).resolve().parent
SOURCE = HERE.parent / "windowless"


def sources() -> dict:
    return {str(f.relative_to(HERE.parent)): digest(f) for f in
            [Path(__file__).resolve(), SOURCE / "entry.cc", SOURCE / "view.h", SOURCE / "paint.h",
             SOURCE / "fork_policy.h"]}


def command(cache: Path, out: Path, *, cpu_view: bool = False) -> list[str]:
    variant = ["-DTAOMNI_QA_CPU_VIEW=1"] if cpu_view else []
    return [CXX, *FLAGS, *variant, "entry.cc", "-o", str(out / CLIENT), "-I" + str(cache / "sdk"),
            "-L" + str(cache / "sdk/Release"), "-Wl,--enable-new-dtags,-rpath,$ORIGIN", "-lcef",
            "-Wl,--push-state,--no-as-needed", *(str(SYSTEM / name) for name in GRAPHICS),
            "-Wl,--pop-state"]


def build(cache: Path, out: Path, *, cpu_view: bool = False) -> dict:
    check_root(cache, executable=True)
    check_root(out, executable=True)
    sdk = pinned_sdk(cache)
    local = sources()
    shared = inputs()
    subprocess.run(command(cache, out, cpu_view=cpu_view), check=True, env=ENV, cwd=SOURCE, timeout=600)
    require(sdk == pinned_sdk(cache) and local == sources() and shared == inputs(),
            "windowless build inputs changed")
    path = out / CLIENT
    path.chmod(0o500)
    return {"sources": local, "command": command(Path("$CACHE"), Path("$STAGE"), cpu_view=cpu_view),
            "image": inspect_image(path), **file_record(path)}
