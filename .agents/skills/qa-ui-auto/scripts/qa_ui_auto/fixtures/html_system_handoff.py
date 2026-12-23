"""Own only this case's disposable XDG default HTTPS recipient; never touch HOME or OS-wide settings."""
import os
from pathlib import Path
import platform
import subprocess
import sys

from native_authorization_route import desktop_argument
from tauri_webdriver import native_isolation_env
from .. import html_handoff_receiver as receiver
from ..html_handoff_record import OwnedRecord

DESKTOP = "taomni-qa-local-html-receiver.desktop"


def _fresh(path: Path, text: str, owned: dict):
    if path.resolve() != path:
        raise RuntimeError("Local HTML fixture refuses linked paths")
    path.parent.mkdir(parents=True, exist_ok=True)
    data = text.encode("utf-8")
    with path.open("xb") as stream:
        stream.write(data)
    owned[path] = data


def setup(ctx):
    names = ctx.fixtures
    if (ctx.case_id != receiver.CASE or names.count("html_system_handoff") != 1
            or "reset_db" not in names[:names.index("html_system_handoff")]):
        raise RuntimeError("System handoff evidence requires the registered isolated HTML case")
    if ctx.cfg["app"]["mode"] == "browser":
        return
    if os.environ.get("TAOMNI_QA_SYSTEM_URL_LOG"):
        raise RuntimeError("A simulated external-open hook cannot provide native OS evidence")
    report = Path(ctx.report_root).resolve()
    case = report / receiver.CASE
    env = native_isolation_env(report)
    if (case.resolve() != case or case != Path(ctx.case_dir).resolve()
            or any(os.environ.get(key) != value for key, value in env.items())):
        raise RuntimeError("Native system handoff requires the active run-owned application profile")
    ctx.values["_html_system_profile"] = env["NEWMOB_DATA_DIR"]
    if platform.system() != "Linux":
        return  # Mac/Windows verify their actual API return; no change to system associations.
    owned = ctx.values["_html_system_owned"] = {}
    try:
        desktop = Path(env["XDG_DATA_HOME"]) / "applications" / DESKTOP
        config = Path(env["XDG_CONFIG_HOME"]) / "mimeapps.list"
        record = case / receiver.NAME
        args = (sys.executable, "-I", str(Path(receiver.__file__).resolve()), str(record))
        _fresh(desktop, "[Desktop Entry]\nType=Application\nName=Taomni QA local HTML recipient\n"
               "NoDisplay=true\nTerminal=false\nExec=" + " ".join(map(desktop_argument, args))
               + " %u\nMimeType=x-scheme-handler/https;\n", owned)
        # Exclusive creation: never replace an existing association, even under the run root.
        _fresh(config, "[Default Applications]\nx-scheme-handler/https=" + DESKTOP + ";\n", owned)
        ctx.html_handoff_record = OwnedRecord.create(case)
        result = subprocess.run(["gio", "mime", "x-scheme-handler/https"], capture_output=True,
                                timeout=5, check=True, env={**os.environ, "LC_ALL": "C"})
        first = result.stdout.decode("utf-8", errors="replace").splitlines()[:1]
        if not first or not first[0].endswith(": " + DESKTOP):
            raise RuntimeError("GIO did not select the isolated HTTPS fixture; refusing external launch")
    except Exception:
        teardown(ctx)
        raise


def teardown(ctx):
    if record := getattr(ctx, "html_handoff_record", None):
        record.close()
        ctx.html_handoff_record = None
    for path, expected in ctx.values.pop("_html_system_owned", {}).items():
        if path.is_file() and path.resolve() == path and path.read_bytes() == expected:
            path.unlink()
