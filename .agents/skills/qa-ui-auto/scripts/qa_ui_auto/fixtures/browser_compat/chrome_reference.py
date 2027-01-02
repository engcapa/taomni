"""One disposable, same-milestone Google Chrome comparison without a debugging endpoint."""
from __future__ import annotations

from contextlib import contextmanager
import os
from pathlib import Path
import platform
import re
import subprocess
import tempfile

from .lab_access import hosted, nss, PROXY, SOCKS
from . import chrome_startup
from .monitor import PROHIBITED, RESTRICTED, alive, until
from .package import check, ordinary, obj
from ...provenance import digest_file

VERSION = "158.0.8127.107"
CHROME_MACHINE = r"SOFTWARE\Policies\Google\Chrome"


def stock_preflight(browser):
    # No package exists at this stage. Only the pinned Chrome archive in
    # windows_origin.py's private directory can qualify as the reference.
    temp = os.getenv("RUNNER_TEMP")
    if (not temp or not browser or os.getenv("QA_GROUP") != "stock" or
            any(os.getenv(k) for k in ("TAOMNI_QA_BROWSER_COMPAT", "TAOMNI_QA_BROWSER_COMPAT_STAGE",
                                      "TAOMNI_QA_BROWSER_PUBLIC", "TAOMNI_QA_BROWSER_DIAGNOSTIC"))):
        return False
    try:
        root = Path(temp).resolve(strict=True)
        path = Path(browser).resolve(strict=True)
        parts = path.relative_to(root).parts
        return (path.is_file() and len(parts) == 4 and re.fullmatch(r"tao-origin-[a-z0-9_]{8}", parts[0])
                and parts[1:] == ("reference", "chrome-win64", "chrome.exe")
                and path == Path(os.environ["TAOMNI_QA_BROWSER_CHROME"]).resolve(strict=True))
    except (OSError, KeyError, ValueError, RuntimeError):
        return False


def windows_policies(registry, *, preflight=None):
    # actions/runner-images e0e698c0069, Install-Chrome.ps1, lines 26–46.
    # The image disables only the default-browser prompt, already disabled by
    # our --no-default-browser-check. Never change any registry value.
    staged = (os.getenv("TAOMNI_QA_BROWSER_COMPAT") == "1"
              and bool(os.getenv("TAOMNI_QA_BROWSER_COMPAT_STAGE")))
    isolated = (hosted() and os.getenv("RUNNER_OS") == "Windows"
                and (staged if preflight is None else stock_preflight(preflight)))
    if os.getenv("QA_GROUP") == "public-h3":
        from ..browser_public_h3 import allowed
        isolated = (preflight is None and staged and os.getenv("RUNNER_OS") == "Windows"
                    and platform.system() == "Windows" and allowed(os.environ))
    views = (("wow32", registry.KEY_WOW64_32KEY), ("wow64", registry.KEY_WOW64_64KEY))
    result = {}
    for label, view in views:
        result[label] = "empty"
        for root in (registry.HKEY_LOCAL_MACHINE, registry.HKEY_CURRENT_USER):
            for branch in (CHROME_MACHINE, CHROME_MACHINE + " for Testing"):
                try:
                    opened = registry.OpenKey(root, branch, 0, registry.KEY_READ | view)
                except FileNotFoundError:
                    continue
                with opened as key:
                    info = registry.QueryInfoKey(key)
                    if info[:2] == (0, 0):
                        continue
                    check(isolated and root == registry.HKEY_LOCAL_MACHINE and branch == CHROME_MACHINE
                          and info[:2] == (0, 1), "Managed Chrome policies are present")
                    name, value, kind = registry.EnumValue(key, 0)
                    check(name == "DefaultBrowserSettingEnabled" and kind == registry.REG_DWORD
                          and type(value) is int and value == 0 and registry.QueryInfoKey(key) == info,
                          "Managed Chrome policies are present")
                    result[label] = "machineDefaultBrowserCheckOff"
    return result


def unmanaged(*, preflight=None):
    if os.name == "nt":
        import winreg
        return windows_policies(winreg, preflight=preflight)
    elif platform.system() == "Darwin":
        for base in (Path("/Library/Managed Preferences"), Path.home() / "Library/Managed Preferences"):
            check(not list(base.glob("**/com.google.Chrome*.plist")), "Managed Chrome preferences are present")
    else:
        for base in ("/etc/opt/chrome", "/etc/opt/chrome_for_testing", "/etc/chromium"):
            check(not list(Path(base, "policies").glob("*/*.json")), "Chrome policies are present")


def inputs(*, preflight=False):
    raw = os.environ.get("TAOMNI_QA_BROWSER_CHROME", "")
    browser = Path(raw).resolve(strict=True)
    check(raw and browser.is_file() and browser.name in {"chrome.exe", "chrome", "Google Chrome for Testing"},
          "Missing the verified Chrome for Testing comparison package")
    ordinary(browser)
    base = browser.parents[4 if platform.system() == "Darwin" else 1]
    proof = obj(base / "reference.json")
    check(proof["version"] == VERSION and proof["executable"] == digest_file(browser)
          and proof["platform"] in {"mac-arm64", "mac-x64", "linux64", "win64"},
          "The comparison browser no longer matches the prepared archive")
    if preflight:
        check(hosted() and os.getenv("RUNNER_OS") == "Windows" and proof["platform"] == "win64"
              and stock_preflight(browser), "Expected the verified Windows stock preflight archive")
    return browser, proof, unmanaged(preflight=browser if preflight else None)


def check_running(root, executable):
    import psutil
    check(alive(root) and Path(root.exe()).samefile(executable), "Chrome did not keep its own profile process")
    renderer = 0
    for process in [root, *root.children(recursive=True)]:
        try:
            args = process.cmdline()
            check(not any(word.startswith(PROHIBITED + RESTRICTED + ("--no-sandbox", "--disable-webtransport"))
                          for word in args), "Chrome did not use the requested default network and sandbox settings")
            if "--type=renderer" in args:
                renderer += 1
                if platform.system() == "Linux":
                    values = dict(line.split(":", 1) for line in Path(f"/proc/{process.pid}/status").read_text().splitlines())
                    check(int(values["NoNewPrivs"]) == 1 and int(values["Seccomp"]) == 2,
                          "The comparison renderer lacked its normal sandbox")
        except psutil.NoSuchProcess:
            pass
    check(renderer, "No independent Chrome renderer survived the transaction")


def retire(process, owner, *, preflight_browser=None):
    import psutil
    descendants = owner.children(recursive=True) if alive(owner) else []
    closed = None
    if preflight_browser:
        from .chrome_preflight_log import finish_window
        closed = finish_window(process, owner, preflight_browser)
    if process.poll() is None:
        process.terminate()
    try:
        process.wait(timeout=8)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=8)
    _, rest = psutil.wait_procs(descendants, timeout=4)
    for child in rest:
        if alive(child):
            child.kill()
    until(lambda: not any(map(alive, descendants)), "Chrome reference children remained alive", 8)
    return closed


@contextmanager
def opened(case, name, route):
    import psutil
    check(route in {"http", "socks", "direct"} and name.startswith("chrome-") and case.number in (3, 4, 5, 35),
          "Unexpected Chrome comparison")
    controls = name == "chrome-origin-check"
    preflight = (name == "chrome-preflight" or controls) and case.number == 35 and route == "direct"
    check(not controls or (preflight and platform.system() == "Windows" and hosted()),
          "Only a failed Windows stock preflight can compare literal addresses")
    browser, receipt, policies = inputs(preflight=preflight)
    case.record(name + "-input", receipt)
    if policies is not None:
        case.record(name + "-windows-policies", policies)
    lab = case.lab
    with tempfile.TemporaryDirectory(prefix="bv3-chrome-") as folder:
        scratch = Path(folder).resolve()
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith("TAOMNI_")
               and k.lower() not in {"http_proxy", "https_proxy", "no_proxy", "all_proxy", "sslkeylogfile",
                                     "chrome_log_file", "chrome_user_data_dir", "xdg_config_home", "xdg_cache_home"}}
        if platform.system() == "Linux":
            nss(scratch, lab.access.cert, lab.access.label)
            env["HOME"] = str(scratch)
        elif platform.system() == "Darwin":
            from .macos_trust import reference
            reference(case, scratch)
        proxy = dict(http=f"http://127.0.0.1:{PROXY}", socks=f"socks5://127.0.0.1:{SOCKS}").get(route)
        args = [str(browser), "--user-data-dir=" + str(scratch / "profile"), "--no-first-run",
                "--no-default-browser-check", "--disable-extensions", "--disable-background-networking",
                "--disable-sync", "--disable-component-update",
                "--proxy-server=" + proxy if proxy else "--no-proxy-server", lab.bind(name)]
        observe = platform.system() == "Windows" and hosted()
        if controls:
            from .chrome_preflight_log import control_urls
            args[-1:] = control_urls(lab)
        capture = scratch / "origin-events.json" if observe and preflight else None
        if capture:
            from . import chrome_preflight_win
            case.record(name + "-install", chrome_preflight_win.install(browser))
            args.insert(1, "--log-net-log=" + str(capture))
        if observe:
            lab.access.reference_hello = 0
        proc, startup = chrome_startup.launch(args, observe=observe, env=env, folder=folder)
        owner = psutil.Process(proc.pid)
        try:
            try:
                if controls:
                    from .chrome_preflight_log import CONTROL_NAMES
                    until(lambda: all(lab.count(key) for key in CONTROL_NAMES),
                          "Incomplete local address observations", 24)
                else:
                    lab.wait(name, seconds=30)
            except Exception:
                if observe:
                    case.record(name + "-startup", startup.failed(proc, lab, name))
                raise
            check_running(owner, browser)
            yield
            check_running(owner, browser)
            if policies is not None:
                check(unmanaged(preflight=browser if preflight else None) == policies,
                      "Chrome policy changed during the reference run")
        finally:
            closed = "incomplete"
            try:
                try:
                    if capture:
                        case.record(name + "-desktop", dict(
                            processes=chrome_preflight_win.processes(owner, browser),
                            windows=chrome_preflight_win.windows(owner)))
                finally:
                    closed = retire(proc, owner, preflight_browser=browser if capture else None)
            finally:
                startup.finish()
                if capture:
                    from .chrome_preflight_log import classify
                    case.record(name + "-network", dict(
                        classify(capture, lab.access.name, literal=controls), window=closed))
        until(lambda: not lab.proxies.tunnels, "A reference browser relay failed to retire", 8)
