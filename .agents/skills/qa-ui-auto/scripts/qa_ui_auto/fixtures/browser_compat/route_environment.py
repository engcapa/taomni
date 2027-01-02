"""Proxy lures are scoped to a disposable desktop and the owned synthetic host."""
from __future__ import annotations

import os
from pathlib import Path
import re
import socket

from .lab_access import IP, SYSTEM, SYSTEM_NAME, TLS, V6, command, hosted
from .package import check


def change(stack, key, value):
    original = os.environ.get(key)
    def restore():
        if original is None:
            os.environ.pop(key, None)
        else:
            os.environ[key] = original
    stack.callback(restore)
    os.environ[key] = value


def linux(case):
    # Use a keyfile in the runner-owned XDG root. This must never touch
    # the logged-in user's dconf database or desktop bus.
    root = Path(os.environ["XDG_CONFIG_HOME"])
    check(root == Path(case.owner.report_root).resolve() / "native-appconfig"
          and root.resolve() == root, "Need the isolated driver XDG root")
    target = root / "glib-2.0/settings/keyfile"
    check(not target.exists() and target.resolve() == target, "Unexpected proxy settings file")
    change(case.stack, "GSETTINGS_BACKEND", "keyfile")
    def restore():
        if target.is_file():
            check(target.resolve() == target and target.stat().st_nlink == 1, "Changed test settings")
            target.unlink()
    case.stack.callback(restore)
    schema = "org.gnome.system.proxy"
    for protocol in ("http", "https"):
        section = schema + "." + protocol
        command("gsettings", "set", section, "host", "127.0.0.1")
        command("gsettings", "set", section, "port", str(SYSTEM))
        check(command("gsettings", "get", section, "host").strip() == "'127.0.0.1'"
              and int(command("gsettings", "get", section, "port")) == SYSTEM,
              "Missing the system comparison proxy")
    command("gsettings", "set", schema, "mode", "manual")
    check(target.is_file() and command("gsettings", "get", schema, "mode").strip() == "'manual'",
          "System comparison proxy did not persist in the test settings")


def windows(case, url):
    import winreg
    path = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings"
    def store(expected, value):
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, path, 0, winreg.KEY_READ | winreg.KEY_SET_VALUE) as key:
            try:
                previous = winreg.QueryValueEx(key, "AutoConfigURL")
            except FileNotFoundError:
                previous = None
            check(previous == expected, "Existing or changed hosted PAC preference")
            if value is None:
                winreg.DeleteValue(key, "AutoConfigURL")
            else:
                winreg.SetValueEx(key, "AutoConfigURL", 0, winreg.REG_SZ, value)
    store(None, url)
    case.stack.callback(store, (url, winreg.REG_SZ), None)
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, path) as key:
        check(winreg.QueryValueEx(key, "AutoConfigURL")[0] == url, "Hosted PAC write failed")


def _pac_target(device):
    # networksetup cannot delete a PAC URL by writing an empty argument.
    # Bind the preferences path to this disposable runner's active service.
    state = command("/usr/sbin/scutil", stdin="show State:/Network/Global/IPv4\nquit\n")
    primary = re.findall(r"^\s*PrimaryInterface : (en[0-9]+)$", state, re.M)
    service = re.findall(r"^\s*PrimaryService : (\S+)$", state, re.M)
    check(primary == [device] and len(service) == 1 and
          re.fullmatch(r"[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}", service[0]),
          "Missing unambiguous hosted PAC service")
    return f"/NetworkServices/{service[0]}/Proxies"


def _pac_settings(target):
    value = command("sudo", "-n", "/usr/sbin/scutil", "--prefs",
                    stdin=f"open\nget {target}\nd.show\nquit\n").strip()
    check(value.startswith("<dictionary> {") and value.endswith("}"),
          "Cannot verify the hosted service proxy dictionary")
    return value


def _pac_fields(settings, key):
    return re.findall(rf"^\s*{key} : (.+)$", settings, re.M)


def macos(case, url):
    check(hosted(), "PAC preferences require a disposable hosted user")
    route = command("/sbin/route", "-n", "get", "default")
    adapter = re.search(r"^\s*interface:\s*(en[0-9]+)$", route, re.M)
    entries = command("networksetup", "-listnetworkserviceorder")
    check(adapter, "Missing default hosted network adapter")
    device = adapter.group(1)
    matches = [name.strip() for name, port in
               re.findall(r"^\(\d+\) (.+)\n\(Hardware Port: .+, Device: (en\d+)\)", entries, re.M)
               if port == device]
    check(len(matches) == 1, "Ambiguous hosted network service")
    name, = matches
    target = _pac_target(device)

    def current():
        return command("networksetup", "-getautoproxyurl", name).strip().splitlines()

    saved = current()
    previous = _pac_settings(target)
    enabled = _pac_fields(previous, "ProxyAutoConfigEnable")
    check(sorted(saved) == ["Enabled: No", "URL: (null)"] and enabled in ([], ["0"])
          and "ProxyAutoConfigURLString" not in previous, "Existing automatic proxy settings")

    def apply(action, argument):
        command("sudo", "-n", "networksetup", action, name, argument)

    def restore():
        settings = _pac_settings(target)
        if current() == saved and settings == previous:
            return
        check(_pac_target(device) == target and f"URL: {url}" in current()
              and _pac_fields(settings, "ProxyAutoConfigURLString") == [url],
              "The hosted automatic proxy changed")
        # Operate on the current dictionary under the preferences lock. Keep
        # unrelated proxy fields and distinguish absent from explicitly off.
        flag = "d.add ProxyAutoConfigEnable # 0" if enabled else "d.remove ProxyAutoConfigEnable"
        commands = ["open", "lock wait", f"get {target}", "d.remove ProxyAutoConfigURLString",
                    flag, f"set {target}", "commit", "apply", "unlock", "quit"]
        result = command("sudo", "-n", "/usr/sbin/scutil", "--prefs",
                         stdin="\n".join(commands) + "\n")
        check(not result.strip() and current() == saved and _pac_settings(target) == previous,
              "Hosted PAC cleanup failed")

    case.stack.callback(restore)
    apply("-setautoproxyurl", url)
    apply("-setautoproxystate", "on")
    check(sorted(current()) == ["Enabled: Yes", f"URL: {url}"]
          and _pac_fields(_pac_settings(target), "ProxyAutoConfigURLString") == [url],
          "Hosted PAC preference did not apply")


async def pac(case):
    from aiohttp import web
    case.pac_requests = 0
    cfg = ("function FindProxyForURL(url,host){if(" +
           "||".join(f"host==='{value}'" for value in (case.lab.access.name, IP, V6, "["+V6+"]")) +
           f")return 'PROXY 127.0.0.1:{SYSTEM}';return 'DIRECT';" + "}")
    path = "/" + case.lab.token + ".pac"
    async def response(_):
        case.pac_requests += 1
        case.pac_loaded = True
        return web.Response(text=cfg, content_type="application/x-ns-proxy-autoconfig")
    app = web.Application()
    app.router.add_get(path, response)
    runner = web.AppRunner(app, access_log=None, handle_signals=False)
    await runner.setup()
    case.lab.runners.append(runner)
    server = web.TCPSite(runner, "127.0.0.1", 0)
    await server.start()
    port = runner.addresses[0][1]
    return f"http://127.0.0.1:{port}{path}"


def windows_pac_evidence(case):
    # An OS component can fetch the PAC independently. Log its request count
    # apart from the attributable browser connections checked by the observer.
    case.record("windows-pac", {"fetches": case.pac_requests,
                                "proxyConnections": case.lab.proxies.connects.count("system")})


def install(case):
    check(case.number in (2, 33, 34) and not os.getenv("TAOMNI_QA_BROWSER_PUBLIC"), "Wrong lab owner")
    if SYSTEM_NAME == "Linux":
        linux(case)
    else:
        check(hosted(), "PAC preferences require a disposable hosted user")
        url = case.lab.perform(pac(case))
        if SYSTEM_NAME == "Windows":
            case.stack.callback(windows_pac_evidence, case)
        (windows if SYSTEM_NAME == "Windows" else macos)(case, url)
    # A new driver must inherit these variables. A unique empty PATH
    # component engages the standard driver restart contract.
    directory = case.lab.access.base / "empty"
    directory.mkdir(mode=0o700)
    change(case.stack, "PATH", str(directory) + os.pathsep + os.environ["PATH"])
    for name in ("http_proxy", "https_proxy", "all_proxy", "no_proxy"):
        value = "127.0.0.1,localhost,::1" if name == "no_proxy" else f"http://127.0.0.1:{SYSTEM}"
        change(case.stack, name, value)
        if SYSTEM_NAME != "Windows":
            change(case.stack, name.upper(), value)
    with socket.create_connection(("127.0.0.1", SYSTEM), timeout=2) as stream:
        stream.sendall(f"CONNECT {case.lab.access.name}:{TLS} HTTP/1.1\r\n\r\n".encode("ascii"))
    from .monitor import until
    until(lambda: case.lab.proxies.connects.count("system") == 1,
          "The isolated comparison proxy did not receive its positive control")
