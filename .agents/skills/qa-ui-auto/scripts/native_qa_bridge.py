"""Launch the isolated QA WebView and observe its process during restore."""

import json
from pathlib import Path
import subprocess

from native_driver_lifecycle import driver_start_environment
from native_webdriver_transport import WebDriverError


def launch(driver, cwd, stdout_path, stderr_path):
    if not driver.application.is_file():
        raise WebDriverError(f"QA application not found: {driver.application}")
    env = driver_start_environment(driver)
    env["TAOMNI_QA_WEBDRIVER_HOST"] = driver.host
    env["TAOMNI_QA_WEBDRIVER_PORT"] = str(driver.port)
    command = [str(driver.application.resolve())]
    if driver.macos_lldb:
        command = ["lldb", "--batch", "-o", "settings set target.disable-aslr false",
                   "-o", "run", "-k", "thread backtrace all", "-k", "process kill", "--", *command]
    with stdout_path.open("a", encoding="utf-8") as stdout, stderr_path.open("a", encoding="utf-8") as stderr:
        return subprocess.Popen(command, start_new_session=driver.macos_lldb, cwd=cwd, env=env,
                                stdout=stdout, stderr=stderr, text=True)


def identity(pid):
    import psutil

    try:
        proc = psutil.Process(pid)
        if proc.status() == psutil.STATUS_ZOMBIE:
            return None
        return {"pid": pid, "started": proc.create_time(), "executable": str(Path(proc.exe()).resolve())}
    except (psutil.NoSuchProcess, psutil.AccessDenied):
        return None


def environment(pid, keys):
    import psutil

    result = psutil.Process(pid).environ()
    return {key: result[key] for key in keys if key in result}


def listener_pid(port):
    import psutil

    pids = {item.pid for item in psutil.net_connections(kind="tcp4")
            if item.status == psutil.CONN_LISTEN and item.laddr == ("127.0.0.1", port)}
    if not pids:
        return None
    if len(pids) != 1 or None in pids:
        raise RuntimeError("QA bridge must have exactly one observable listener process")
    return pids.pop()


def capture_snapshot(session, target, system):
    import base64
    from io import BytesIO

    bridge = session.transport == "Taomni QA WebView bridge"
    if bridge and system == "Linux":
        return capture_desktop(target, system)
    encoded = session.request("GET", session.endpoint("/screenshot"))
    actor = "WKWebView.takeSnapshot" if system == "Darwin" else "WebDriver"
    if bridge and system == "Windows":
        from PIL import Image
        actor = "WebView2.CapturePreview"
        try:
            data = base64.b64decode(str(encoded), validate=True)
            with Image.open(BytesIO(data), formats=["PNG"]) as frame:
                frame.load()
                if frame.width < 1 or frame.height < 1:
                    raise ValueError("empty WebView2 snapshot")
        except (OSError, ValueError, Image.DecompressionBombError) as exc:
            raise WebDriverError("Invalid WebView2 PNG snapshot") from exc
    else:
        data = base64.b64decode(str(encoded))
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(data)
    target.with_suffix(target.suffix + ".metadata.json").write_text(
        json.dumps({"capture_kind": "webview", "platform": system, "actor": actor,
                    "screen_recording_required": False}), encoding="utf-8")
    return str(target)


def capture_desktop(target, system):
    if system != "Linux":
        raise WebDriverError("Desktop capture is unavailable for this QA WebView bridge")
    from PIL import ImageGrab

    target.parent.mkdir(parents=True, exist_ok=True)
    ImageGrab.grab().save(target, format="PNG")
    target.with_suffix(target.suffix + ".metadata.json").write_text(
        json.dumps({"capture_kind": "desktop", "platform": system, "actor": "Pillow.ImageGrab"}),
        encoding="utf-8",
    )
    return str(target)
