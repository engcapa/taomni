"""Fail before launching CEF if the selected Iris display creates worker threads."""
from pathlib import Path
import argparse
import json
import subprocess


def probe(binary: Path, driver: Path | None, box, env):
    stock = driver is None
    vendor = "/usr/share/glvnd/egl_vendor.d/50_mesa.json" if stock else "/opt/iris/mesa.json"
    cmd = [*box, "--cap-drop", "ALL", "--as-pid-1", "--remount-ro", "/proc",
           "--ro-bind", binary, "/check", "--setenv", "EGL_PLATFORM", "surfaceless",
           "--setenv", "MESA_LOADER_DRIVER_OVERRIDE", "iris", "--setenv", "MESA_SHADER_CACHE_DISABLE", "true",
           "--setenv", "__EGL_VENDOR_LIBRARY_FILENAMES", vendor, "--setenv", "HOME", "/tmp", "--chdir", "/tmp"]
    if not stock:
        cmd.extend(["--ro-bind", driver, "/opt/iris"])
    run = subprocess.run([*cmd, "/check"], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, timeout=12, env=env)
    available = run.returncode == 0 and run.stdout == b"iris renderD128 single-thread\n"
    conflict = run.returncode == 17 and run.stdout == b"iris renderD128 extra-threads\n"
    return dict(profile="system" if stock else "isolated", exit=run.returncode,
                singleThread=available, extraThreads=conflict, cefStarted=False)


if __name__ == "__main__":
    import matrix
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--driver", type=Path)
    group.add_argument("--system", action="store_true")
    args = parser.parse_args()
    result = probe(args.binary.resolve(strict=True), args.driver.resolve(strict=True) if args.driver else None,
                   matrix.device_box(), matrix.seat.ENV)
    print(json.dumps(result, indent=2))
    raise SystemExit(int(not result["singleThread"]))
