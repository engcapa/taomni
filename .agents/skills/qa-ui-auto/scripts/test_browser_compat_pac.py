"""Offline macOS hosted service identity and reversible PAC mutation checks."""
from contextlib import ExitStack
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from qa_ui_auto.fixtures.browser_compat import route_environment as route
from qa_ui_auto.steps import StepError

SERVICE = "93C77B26-A316-472A-BC22-ABF39B747F62"
TARGET = f"/NetworkServices/{SERVICE}/Proxies"
URL = "http://127.0.0.1:15031/lab.pac"


class MacProxy:
    def __init__(self, saved):
        self.flag = saved
        self.pac = None
        self.other = "ExceptionsList : <array> {\n    0 : *.local\n  }"
        self.state = f"  PrimaryService : {SERVICE}\n  PrimaryInterface : en0\n"
        self.writes = []
        self.crash = self.stale = False

    def dictionary(self):
        fields = [self.other]
        if self.pac is not None:
            fields.append(f"ProxyAutoConfigURLString : {self.pac}")
        if self.flag is not None:
            fields.append(f"ProxyAutoConfigEnable : {self.flag}")
        return "<dictionary> {\n  " + "\n  ".join(fields) + "\n}\n"

    def __call__(self, *args, stdin=None):
        if args == ("/sbin/route", "-n", "get", "default"):
            return "    interface: en0\n"
        if args == ("networksetup", "-listnetworkserviceorder"):
            return "(1) Ethernet Adapter\n(Hardware Port: Ethernet, Device: en0)\n"
        if args == ("networksetup", "-getautoproxyurl", "Ethernet Adapter"):
            return f"URL: {self.pac or '(null)'}\nEnabled: {'Yes' if self.flag else 'No'}\n"
        if args == ("/usr/sbin/scutil",):
            assert stdin == "show State:/Network/Global/IPv4\nquit\n"
            return self.state
        if args == ("sudo", "-n", "/usr/sbin/scutil", "--prefs"):
            if stdin == f"open\nget {TARGET}\nd.show\nquit\n":
                return self.dictionary()
            self.writes.append(stdin)
            lines = stdin.splitlines()
            assert lines[:4] == ["open", "lock wait", f"get {TARGET}", "d.remove ProxyAutoConfigURLString"]
            assert lines[5:] == [f"set {TARGET}", "commit", "apply", "unlock", "quit"]
            if not self.stale:
                self.flag = {"d.add ProxyAutoConfigEnable # 0": 0,
                             "d.remove ProxyAutoConfigEnable": None}[lines[4]]
                self.pac = None
            return ""
        assert args[:3] == ("sudo", "-n", "networksetup")
        assert args[4] == "Ethernet Adapter"
        self.writes.append(args)
        if args[3] == "-setautoproxyurl":
            assert args[5] == URL
            self.pac = URL
            if self.crash:
                raise OSError("partial preference update")
        else:
            assert args[3] == "-setautoproxystate" and args[5] == "on"
            self.flag = 1


class ApplePacTest(unittest.TestCase):
    def host(self, proxy):
        self.enterContext(patch.object(route, "hosted", return_value=True))
        self.enterContext(patch.object(route, "command", proxy))

    def test_restore_distinguishes_absent_from_disabled_and_permits_a_second_run(self):
        for saved in (None, 0):
            proxy = MacProxy(saved)
            self.host(proxy)
            prior = proxy.dictionary()
            for _ in range(2):
                with ExitStack() as stack:
                    route.macos(SimpleNamespace(stack=stack), URL)
                    self.assertEqual((proxy.pac, proxy.flag), (URL, 1))
                self.assertEqual(proxy.dictionary(), prior)

    def test_callback_is_registered_before_a_partial_write(self):
        proxy = MacProxy(None)
        self.host(proxy)
        proxy.crash = True
        prior = proxy.dictionary()
        with self.assertRaisesRegex(OSError, "partial preference"):
            with ExitStack() as stack:
                route.macos(SimpleNamespace(stack=stack), URL)
        self.assertEqual(proxy.dictionary(), prior)

    def test_existing_settings_and_untrusted_service_do_not_allow_changes(self):
        for state, existing in (("", None), ("unexpected\nset /Other", None), (SERVICE, URL + ".other")):
            proxy = MacProxy(None)
            self.host(proxy)
            proxy.pac = existing
            proxy.state = proxy.state.replace(SERVICE, state)
            with self.assertRaises(StepError), ExitStack() as stack:
                route.macos(SimpleNamespace(stack=stack), URL)
            self.assertEqual(proxy.writes, [])

    def test_changed_pac_or_interface_is_never_overwritten(self):
        for attr, value in (("pac", URL + ".other"), ("state", "  PrimaryInterface : en2")):
            proxy = MacProxy(0)
            self.host(proxy)
            with self.assertRaisesRegex(StepError, "changed|unambiguous"), ExitStack() as stack:
                route.macos(SimpleNamespace(stack=stack), URL)
                setattr(proxy, attr, value)
            self.assertEqual(len(proxy.writes), 2)

    def test_success_exit_code_alone_cannot_prove_cleanup(self):
        proxy = MacProxy(0)
        self.host(proxy)
        with self.assertRaisesRegex(StepError, "cleanup failed"), ExitStack() as stack:
            route.macos(SimpleNamespace(stack=stack), URL)
            proxy.stale = True

    def test_local_machine_is_untouched(self):
        with patch.object(route, "hosted", return_value=False), patch.object(route, "command") as command:
            with self.assertRaises(StepError):
                route.macos(None, URL)
            command.assert_not_called()
