"""Exercise the local forward proxy against a disposable, owned origin."""
import http.client
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from urllib.parse import urlsplit

from qa_ui_auto.fixtures.browser_http import BrowserServers


class BrowserForwardProxyTests(unittest.TestCase):
    def setUp(self):
        root = TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.servers = BrowserServers(Path(root.name), "fixture-test")
        self.addCleanup(self.servers.close)

    def client(self):
        client = http.client.HTTPConnection("127.0.0.1", self.servers.proxy_ports["app"], timeout=5)
        self.addCleanup(client.close)
        return client

    def test_connect_and_absolute_form_requests_are_attributed_by_both_listeners(self):
        for tunnel in [True, False]:
            with self.subTest(tunnel=tunnel):
                client = self.client()
                path = "/probe?tag=sample"
                if tunnel:
                    client.set_tunnel("127.0.0.1", self.servers.origin_port)
                else:
                    path = self.servers.origin + path
                client.request("GET", path, headers={"Host": urlsplit(self.servers.origin).netloc})
                response = client.getresponse()
                self.assertEqual(response.status, 200)
                response.read()
        events = [json.loads(line) for line in self.servers.log.read_text().splitlines()]
        self.assertEqual(len([row for row in events if row["event"] == "connect"]), 1)
        for role in ("proxy", "origin"):
            self.assertEqual(len([row for row in events if row["event"] == "request"
                                  and row["role"] == role and row["via"] == "app"
                                  and row["tag"] == "sample"]), 2)

    def test_rejects_another_authority_before_or_after_connect(self):
        client = self.client()
        client.request("CONNECT", "other.invalid:1234")
        self.assertEqual(client.getresponse().status, 403)
        client = self.client()
        client.set_tunnel("127.0.0.1", self.servers.origin_port)
        client.request("GET", "/probe", headers={"Host": "other.invalid"})
        self.assertEqual(client.getresponse().status, 403)
        self.assertNotIn('"role": "origin"', self.servers.log.read_text())


class BrowserRouteOriginTests(unittest.TestCase):
    def test_uses_a_unique_alias_only_in_the_hosted_macos_route_case(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        from qa_ui_auto.fixtures import browser_route_origin as origin
        ctx = SimpleNamespace(case_id="TC-BROWSER-006")
        servers = SimpleNamespace(origin="http://127.0.0.1:8000", origin_port=8000)
        with patch.object(origin.platform, "system", return_value="Darwin"), \
                patch.object(origin.subprocess, "run") as run, \
                patch.object(origin.socket, "getaddrinfo", return_value=[(0,0,0,0,("127.0.0.1",0))]), \
                patch.dict(origin.os.environ, {"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "self-hosted"}):
            origin.configure_origin(ctx, servers)
            run.assert_not_called()
            origin.os.environ["RUNNER_ENVIRONMENT"] = "github-hosted"
            origin.configure_origin(ctx, servers)
            name = ctx.browser_site_loopback_alias
            self.assertRegex(name, r"^qa-[a-f0-9]{32}\.test$")
            self.assertEqual(servers.origin, f"http://{name}:8000")
            with patch.object(Path, "read_text", return_value=run.call_args.kwargs["input"]):
                origin.restore_origin(ctx)
            self.assertEqual(run.call_count, 2)
            self.assertFalse(hasattr(ctx, "browser_site_loopback_alias"))

    def test_leave_requires_the_exact_active_fixture_origin(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        from qa_ui_auto import browser_leave
        from qa_ui_auto.native_steps import NativeStepContext
        name = "qa-" + "1" * 32 + ".test"
        url = f"http://{name}:8000"
        servers = SimpleNamespace(origin=url, origin_port=8000)
        fixture = SimpleNamespace(browser_site_loopback_alias=name, browser_site_servers=servers)
        ctx = NativeStepContext(None, Path("."), {}, fixture_context=fixture)
        manifest = {"mode": "native", "origin": url}
        with patch.object(browser_leave, "_read_manifest", return_value=manifest):
            self.assertEqual(browser_leave.controlled_origin(ctx), url)
            for field, value in [("origin", url + "1"), ("origin", url + "/"),
                                 ("origin", "http://other.test:8000"), ("mode", "browser")]:
                with patch.dict(manifest, {field: value}), self.assertRaises(browser_leave.StepError):
                    browser_leave.controlled_origin(ctx)
            for key, value in [("origin", url + "1"), ("origin_port", 9000)]:
                with patch.object(servers, key, value), self.assertRaises(browser_leave.StepError):
                    browser_leave.controlled_origin(ctx)
            del fixture.browser_site_loopback_alias
            with self.assertRaises(browser_leave.StepError):
                browser_leave.controlled_origin(ctx)
