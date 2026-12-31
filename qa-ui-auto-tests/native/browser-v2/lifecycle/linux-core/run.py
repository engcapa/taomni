"""Observe two local HTML OS file opens in a disposable Linux desktop."""

import argparse
import json
import os
from pathlib import Path
import platform
import sys
from tempfile import TemporaryDirectory, mkdtemp

from open_contract import SAMPLES, bodies, inspect_dialog, inspect_editor, inspect_receipt, require


HERE = Path(__file__).resolve().parent
SHARED = HERE.parents[1] / "x11"
sys.path.insert(0, str(SHARED))
from bv2_x11 import launch  # noqa: E402

INNER = ("open_files.py", "open_contract.py", "observe.sh", "window_controls.py")
OBSERVER = {name: HERE / name for name in (*INNER, "run.py")}
OBSERVER.update({name: SHARED / name for name in ("bv2_x11.py", "window_controls.py")})


def preflight(root, args):
    from native_build import identity_path, qa_binary, verify_identity
    from qa_ui_auto.browser_core_contract import CEF, RUNTIME_FILES, inspect_registration, retired_commands
    from qa_ui_auto.browser_core_linux import inspect_linux_package
    from qa_ui_auto.provenance import digest_file, execution_identity

    identity = execution_identity(root)
    binary = args.binary
    require(binary.is_absolute() and binary.resolve() == binary and binary.is_file()
            and binary.name == "taomni" and binary.parent.name == "release", "Unexpected local build")
    require(identity["source_sha256"] == args.source_sha256 and digest_file(binary) == args.binary_sha256,
            "Expected the independently recorded build and checkout")
    if args.production:
        require(not os.path.lexists(identity_path(binary)) and binary != qa_binary(release=True),
                "Cannot treat a QA application as a production build")
        profile = "com.taomni.app"
    else:
        require(binary == qa_binary(release=True), "Expected the original QA release path")
        metadata = verify_identity(binary)
        require(metadata["source_sha256"] == args.source_sha256 and metadata["profile"] == "release"
                and metadata["identifier"] == "com.taomni.app.qa", "Stale QA build")
        profile = metadata["identifier"]
    names = retired_commands(root)
    registration = inspect_registration(root, names)
    package = inspect_linux_package(binary, names)
    resources = binary.parent / "resources"
    require(resources.is_dir() and resources.resolve() == resources, "Missing resources")
    payload = {path.relative_to(resources).as_posix(): digest_file(path)
               for path in resources.rglob("*") if path.is_file()}
    require(payload, "Empty resources")
    return {
        "profile": profile, "binary": args.binary_sha256, "identity": identity,
        "package": package, "resources": payload, "registration": registration,
        "policy": {"pattern": CEF.pattern, "files": sorted(RUNTIME_FILES)},
        "observer": {name: digest_file(path) for name, path in OBSERVER.items()},
    }


def artifacts(out, evidence):
    from qa_ui_auto.provenance import digest_file

    phases = ["exit-cancel", "exit-exit"]
    for name, _ in SAMPLES:
        phases.extend((name + "-before", name))
    expected = {"checkpoints.json", "wm.log", "desktop.log"}
    expected.update(name + suffix for name in phases for suffix in (".json", ".png"))
    require({path.name for path in out.iterdir()} == expected, "Unexpected or missing evidence")
    hashes = {}
    snapshots = {}
    for name in sorted(expected):
        path = out / name
        require(path.resolve() == path and path.is_file() and path.stat().st_nlink == 1
                and path.stat().st_size <= 16_000_000, "Unexpected evidence file")
        if name.endswith(".png"):
            from PIL import Image
            with Image.open(path) as frame:
                require(frame.format == "PNG" and frame.size == (1440, 900), "Invalid frame")
                frame.load()
                # The first accessibility tree may precede the first paint.
                # Count only the settled screen after copy or in an exit dialog.
                if not name.endswith("-before.png"):
                    require(frame.getcolors(320) is None, "Missing painted application controls")
        if name.endswith(".json"):
            item = json.loads(path.read_bytes())
            snapshots[path.stem] = item
            if name == "checkpoints.json":
                inspect_receipt(item, evidence["binary"], evidence["profile"])
            else:
                require(isinstance(item, list) and item, "Empty control observation")
        hashes[name] = digest_file(path)
    data = bodies(snapshots["checkpoints"]["port"])
    for phase, index in SAMPLES:
        for suffix in ("", "-before"):
            inspect_editor(snapshots[phase + suffix], index, data, cold=phase == "cold")
    for label in ("cancel", "exit"):
        inspect_dialog(snapshots["exit-" + label])
    return hashes


def main():
    from qa_ui_auto.provenance import digest_file

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="Absolute path of the trusted local release executable")
    parser.add_argument("--binary-sha256", required=True)
    parser.add_argument("--source-sha256", required=True)
    parser.add_argument("--production", action="store_true", help="Explicitly check a no-bundle production build")
    parser.add_argument("--usr-overlay", type=Path, help="Trusted local QA /usr layer")
    parser.add_argument("--fonts-overlay", type=Path, help="Trusted local QA font configuration")
    args = parser.parse_args()
    require(sys.platform == "linux" and platform.machine() == "x86_64" and os.geteuid() != 0,
            "Expected an unprivileged Linux x86-64 desktop")
    os.umask(0o077)
    root = Path.cwd()
    evidence = preflight(root, args)
    base = root / "qa-ui-auto-report" / "_local"
    require(base.resolve() == base, "Unexpected report root")
    base.mkdir(parents=True, exist_ok=True)
    out = Path(mkdtemp(prefix="linux-os-open-", dir=base))
    print("Driverless Linux evidence:", out, flush=True)
    with TemporaryDirectory(prefix="bv2-os-") as temp:
        stage = Path(temp)
        for name in INNER:
            target = stage / name
            target.write_bytes(OBSERVER[name].read_bytes())
            require(digest_file(target) == evidence["observer"][name], "Changed observer")
        (stage / "images.json").write_text(json.dumps(evidence["policy"]))
        launch(args, args.binary, stage, out, args.binary_sha256, evidence["profile"])
    require(preflight(root, args) == evidence, "Changed inputs")
    evidence["artifacts"] = artifacts(out, evidence)
    report = out / "observation.json"
    with report.open("x") as stream:
        json.dump(evidence, stream, indent=2, sort_keys=True)
    print("Local OS file check passed", digest_file(report))


if __name__ == "__main__":
    main()
