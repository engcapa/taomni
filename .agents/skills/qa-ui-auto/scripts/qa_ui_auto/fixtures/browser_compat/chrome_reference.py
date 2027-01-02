"""One disposable, same-milestone Google Chrome comparison without a debugging endpoint."""
from __future__ import annotations

from contextlib import contextmanager
import os
from pathlib import Path
import platform
import subprocess
import tempfile

from .lab_access import nss, PROXY, SOCKS
from .monitor import PROHIBITED, RESTRICTED, alive, until
from .package import check, ordinary, obj
from ...provenance import digest_file

VERSION = "158.0.8127.107"


def unmanaged():
    if os.name == "nt":
        import winreg
        for root in (winreg.HKEY_LOCAL_MACHINE, winreg.HKEY_CURRENT_USER):
            for view in (winreg.KEY_WOW64_32KEY, winreg.KEY_WOW64_64KEY):
                for branch in (r"SOFTWARE\Policies\Google\Chrome", r"SOFTWARE\Policies\Google\Chrome for Testing"):
                    try:
                        with winreg.OpenKey(root, branch, 0, winreg.KEY_READ | view) as key:
                            check(winreg.QueryInfoKey(key)[:2] == (0, 0), "Managed Chrome policies are present")
                    except FileNotFoundError:
                        continue
    elif platform.system() == "Darwin":
        for base in (Path("/Library/Managed Preferences"), Path.home() / "Library/Managed Preferences"):
            check(not list(base.glob("**/com.google.Chrome*.plist")), "Managed Chrome preferences are present")
    else:
        for base in ("/etc/opt/chrome", "/etc/opt/chrome_for_testing", "/etc/chromium"):
            check(not list(Path(base, "policies").glob("*/*.json")), "Chrome policies are present")


def inputs():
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
    unmanaged()
    return browser, proof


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


def retire(process, owner):
    import psutil
    descendants = owner.children(recursive=True) if alive(owner) else []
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


@contextmanager
def opened(case, name, route):
    import psutil
    check(route in {"http", "socks", "direct"} and name.startswith("chrome-") and case.number in (3, 4, 5, 35),
          "Unexpected Chrome comparison")
    browser, receipt = inputs()
    case.record(name + "-input", receipt)
    lab = case.lab
    with tempfile.TemporaryDirectory(prefix="bv3-chrome-") as folder:
        scratch = Path(folder).resolve()
        env = {k: v for k, v in os.environ.items() if not k.upper().startswith("TAOMNI_")
               and k.lower() not in {"http_proxy", "https_proxy", "no_proxy", "all_proxy", "sslkeylogfile",
                                     "chrome_log_file", "chrome_user_data_dir", "xdg_config_home", "xdg_cache_home"}}
        if platform.system() == "Linux":
            nss(scratch, lab.access.cert, lab.access.label)
            env["HOME"] = str(scratch)
        proxy = dict(http=f"http://127.0.0.1:{PROXY}", socks=f"socks5://127.0.0.1:{SOCKS}").get(route)
        args = [str(browser), "--user-data-dir=" + str(scratch / "profile"), "--no-first-run",
                "--no-default-browser-check", "--disable-extensions", "--disable-background-networking",
                "--disable-sync", "--disable-component-update",
                "--proxy-server=" + proxy if proxy else "--no-proxy-server", lab.bind(name)]
        proc = subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                                stderr=subprocess.DEVNULL, env=env, cwd=folder)
        owner = psutil.Process(proc.pid)
        try:
            lab.wait(name, seconds=30)
            check_running(owner, browser)
            yield
            check_running(owner, browser)
        finally:
            retire(proc, owner)
        until(lambda: not lab.proxies.tunnels, "A reference browser relay failed to retire", 8)
