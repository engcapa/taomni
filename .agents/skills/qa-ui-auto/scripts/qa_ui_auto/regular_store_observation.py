"""Owned directory identity and optional fixed fixture label, never cookies or engine databases."""
import json
import os
from pathlib import Path
import platform
import re
import stat
from tauri_webdriver import native_isolation_env
from .steps import StepError

CASE = "TC-BROWSER-010"
MARKER = "_qa010_original_regular_directories"


def _stat(path, root, *, directory=True):
    if not path.is_absolute() or not path.is_relative_to(root):
        raise StepError("Regular store observation refused a path outside its isolated run")
    relative = path.relative_to(root)
    if ".." in relative.parts:
        raise StepError("Regular store observation refused a path outside its isolated run")
    # Check from the trusted run root down. Never stat a descendant until
    # all ancestors have been checked without following links or junctions.
    part = root
    for name in (None, *relative.parts):
        if name is not None:
            part = part / name
        st = part.lstat()
        if stat.S_ISLNK(st.st_mode) or getattr(st, "st_file_attributes", 0) & 0x400:
            raise StepError("Regular store observation refused a linked/reparse component")
    if directory and (not stat.S_ISDIR(st.st_mode) or st.st_ino == 0):
        raise StepError("No usable physical identity for the owned store directory")
    return st


def snapshot(ctx, system):
    root = Path(ctx.report_root).resolve()
    if (ctx.case_id != CASE or ctx.cfg["app"]["mode"] != "native" or "reset_db" not in ctx.fixtures
            or Path(ctx.case_dir).resolve() != root / CASE):
        raise StepError("Regular store comparison requires the registered fresh native case")
    env = native_isolation_env(root)
    if any(os.environ.get(k) != v for k, v in env.items()):
        raise StepError("The verified native profile is not active")
    catalog = Path(env["NEWMOB_DATA_DIR"]) / "com.taomni.app.qa" / "browser" / "identities"
    config = catalog / "directory.json"
    meta = _stat(config, root, directory=False)
    if not stat.S_ISREG(meta.st_mode) or meta.st_size > 262144:
        raise StepError("Invalid isolated regular identity metadata")
    # Public identity directory only. Keep IDs, paths and filesystem keys in memory.
    with config.open("rb") as stream:
        data = json.loads(stream.read(262145))
    selected = data.get("defaultId")
    if (not isinstance(selected, str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,80}", selected)
            or data.get("lastRegularId") not in (None, selected) or len(data.get("identities", [])) != 1
            or data["identities"][0].get("id") != selected or data["identities"][0].get("state") != "active"):
        raise StepError("This reset case did not resolve one active ordinary identity")
    owner = catalog / selected
    key = _stat(owner, root)
    result = (selected, key.st_dev, key.st_ino)
    if system == "Darwin":
        return result, None  # The WK data store is not proved by an application directory.
    if system not in ("Windows", "Linux"):
        raise StepError("No supported directory proof on this host")
    sites = owner / "sites"
    _stat(sites, root)
    candidates = []
    for count, entry in enumerate(sites.iterdir(), 1):
        if count > 8:
            raise StepError("Unexpected number of entries in the reset site registry")
        if stat.S_ISDIR(_stat(entry, root, directory=False).st_mode):
            if not re.fullmatch(r"[a-f0-9]{16}", entry.name):
                raise StepError("Unexpected regular site location in the isolated case")
            candidates.append(entry)
    if len(candidates) != 1:
        raise StepError("Exactly one ordinary engine site directory must exist")
    # Do not enumerate the data directory or inspect any file below it.
    folder = candidates[0] / "data"
    key = _stat(folder, root)
    return result, (candidates[0].name, key.st_dev, key.st_ino)


def observe(ctx, phase):
    fc = ctx.fixture_context
    if phase not in ("record", "compare"):
        raise StepError("Expected record or compare for the regular store boundary")
    system = platform.system()
    facts = {"schema":"qa.browser.regular-store-continuity.v1", "phase":phase, "host":system,
             "identityDirectory":"unverified", "engineDirectory":"not-addressed" if system=="Darwin" else "unverified"}
    try:
        found = snapshot(fc, system)
        previous = fc.values.get(MARKER)
        if phase == "record":
            if previous is not None:
                raise StepError("Baseline may not be replaced after restart")
            fc.values[MARKER] = found
            facts["identityDirectory"] = "observed"
            if found[1] is not None: facts["engineDirectory"] = "observed"
        else:
            if previous is None:
                raise StepError("Missing pre-restart regular store observation")
            facts["identityDirectory"] = "same" if previous[0]==found[0] else "changed"
            if found[1] is not None: facts["engineDirectory"] = "same" if previous[1]==found[1] else "changed"
            if previous != found:
                raise StepError("Original regular store directory did not survive the clean restart")
        if system == "Windows":
            from .windows_store_exit_observation import observe as observe_exit
            facts["originalSiteRelease"] = "unverified"
            facts["originalSiteRelease"] = observe_exit(fc, phase, _stat)
        # Independent supplementary signal; never allow it to substitute for
        # a matching directory or the separately checked server cookie pair.
        from . import regular_storage_marker_observation as marker
        current = marker.observe(ctx, fc)
        facts["fixtureStorageLabel"] = current
        if phase == "record":
            fc.values[MARKER + "_storage"] = current
        else:
            facts["fixtureStorageContinuity"] = marker.compare(fc.values.get(MARKER + "_storage"), current)
        facts["passed"] = True
    except (OSError, ValueError, TypeError, KeyError):
        raise StepError("Cannot observe the current run's ordinary store directory identity") from None
    finally:
        facts.setdefault("passed", False)
        with (Path(ctx.case_dir) / "browser-regular-store-continuity.jsonl").open("a",encoding="ascii") as f:
            f.write(json.dumps(facts)+"\n")
    return f"ordinary store {phase}: owned store identity, not website data"
