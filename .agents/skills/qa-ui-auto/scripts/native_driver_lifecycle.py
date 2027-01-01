"""Restore an owned native driver before creating the next isolated session."""
from __future__ import annotations

import os
import subprocess
import time
from pathlib import Path
from typing import Callable, Protocol

from native_process_group import wait_for_driver_ports
from native_webdriver_transport import WebDriverError
from qa_ui_auto.console_process import console_kwargs


def stop_windows_driver(process: subprocess.Popen) -> None:
    """Stop only this driver's tree, including its WebView and adapter."""
    result = subprocess.run(
        ["taskkill", "/PID", str(process.pid), "/T", "/F"],
        capture_output=True, text=True, timeout=20, **console_kwargs(),
    )
    if result.returncode and process.poll() is None:
        raise WebDriverError(f"Could not stop owned native driver tree: {result.stderr}")
    process.wait(timeout=5)


class DriverOwner(Protocol):
    host: str
    port: int
    native_port: int
    startup_timeout: float
    proc: subprocess.Popen | None
    _restart_required: bool

    def start(self) -> None: ...
    def stop(self) -> None: ...


def driver_start_environment(driver: DriverOwner) -> dict[str, str]:
    """Remember executable lookup inherited by the app's driver parent."""
    environment = dict(os.environ)
    driver._inherited_path = environment.get("PATH")
    return environment


def windows_webview_options(environment, app_id):
    # EdgeDriver must watch the app's persistent directory for DevToolsActivePort.
    directory = environment.get("TAOMNI_QA_WEBVIEW_DIR")
    if not directory:
        root = environment.get("NEWMOB_DATA_DIR")
        if not root:
            raise WebDriverError("Windows WebView2 session requires the QA data directory or an explicit WebView directory")
        directory = str(Path(root) / app_id / "webview")
    return {"userDataFolder": directory, "additionalBrowserArguments": ["--force-color-profile=srgb"]}


def ensure_owned_driver_running(
    driver: DriverOwner, *, system: str, tcp_probe: Callable[[str, int], bool],
) -> None:
    if getattr(driver, "restore_bridge", False):
        if driver.proc is None or driver.proc.poll() is not None:
            wait_for_driver_ports(driver.host, (driver.port,))
            driver.start()
        return
    # Fixtures may temporarily prepend a disposable executable. A reused
    # tauri-driver otherwise keeps its old PATH when spawning the next app.
    if (hasattr(driver, "_inherited_path")
            and driver._inherited_path != os.environ.get("PATH")):
        driver.stop()
    if system == "Linux":
        # Linux normally reuses tauri-driver across cases. An explicit app
        # restart releases it too; a failed restart must not strand later
        # cases on a stopped driver. Wait for both old adapters before launch.
        if driver.proc is not None and driver.proc.poll() is None:
            return
        if driver.proc is not None:
            driver.stop()
        wait_for_driver_ports(driver.host, (driver.port, driver.native_port))
        driver.start()
        return
    if system not in ("Darwin", "Windows"):
        return

    # macOS owns the app itself; Windows must release its profile-owning tree.
    if driver._restart_required:
        driver.stop()
        driver._restart_required = False

    if driver.proc is not None and driver.proc.poll() is None and tcp_probe(driver.host, driver.port):
        if system == "Windows":
            from native_windows_integrity import ensure_medium_driver_tree
            ensure_medium_driver_tree(driver.proc.pid)
        return
    if driver.proc is not None and driver.proc.poll() is None:
        driver.stop()

    deadline = time.time() + driver.startup_timeout
    while tcp_probe(driver.host, driver.port) and time.time() < deadline:
        time.sleep(0.1)
    if tcp_probe(driver.host, driver.port):
        raise WebDriverError(f"native driver port {driver.port} did not become available")
    driver.start()
    if system == "Windows":
        if driver.proc is None:
            raise WebDriverError("Owned Windows native driver did not start")
        from native_windows_integrity import ensure_medium_driver_tree
        ensure_medium_driver_tree(driver.proc.pid)
