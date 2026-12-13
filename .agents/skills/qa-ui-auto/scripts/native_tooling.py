"""Resolve installed test tools before the native harness isolates application data."""

import os
from pathlib import Path
import platform


def native_tooling_env(cfg: dict) -> tuple[dict[str, str], dict[str, str]]:
    process_env = {}
    evidence = {}
    # Playwright's Windows default follows LOCALAPPDATA. The native harness
    # redirects it for the app, but mobile probes still need installed browsers.
    if platform.system() == "Windows" and "PLAYWRIGHT_BROWSERS_PATH" not in os.environ:
        local = os.environ.get("LOCALAPPDATA")
        if local and (Path(local) / "ms-playwright").is_dir():
            process_env["PLAYWRIGHT_BROWSERS_PATH"] = str(Path(local) / "ms-playwright")
            evidence["PLAYWRIGHT_BROWSERS_PATH"] = "Windows default"

    # WebDriver launches the app as a grandchild. Maven and workspace terminals
    # need the configured JDK in addition to the renderer's LSP setting.
    configured = cfg.get("app", {}).get("tooling_java_home")
    if configured:
        home = str(Path(str(configured)).expanduser())
        java_bin = str(Path(home) / "bin")
        inherited_path = os.environ.get("PATH", "")
        process_env["JAVA_HOME"] = home
        process_env["PATH"] = java_bin if not inherited_path else os.pathsep.join((java_bin, inherited_path))
        evidence.update(JAVA_HOME=home, PATH_prepend=java_bin)
    return process_env, evidence
