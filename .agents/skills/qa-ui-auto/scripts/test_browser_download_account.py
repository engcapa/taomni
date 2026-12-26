"""Ordinary first-party sign-in for the original-response download cases."""
import http.client
import http.cookiejar
import json
import tempfile
import unittest
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import urljoin
from urllib.request import HTTPCookieProcessor, HTTPRedirectHandler, ProxyHandler, build_opener

import yaml
from qa_ui_auto.fixtures import browser_pages as pages
from qa_ui_auto.fixtures.browser_http import BrowserServers


class Anchors(HTMLParser):
    def __init__(self):
        super().__init__()
        self.urls = {}

    def handle_starttag(self, tag, attrs):
        fields = dict(attrs)
        if tag == "a" and "id" in fields and "href" in fields:
            self.urls[fields["id"]] = fields["href"]


class SameFixtureRedirect(HTTPRedirectHandler):
    def __init__(self, origin):
        self.origin = origin
        self.transitions = []

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if newurl != self.origin + "/downloads":
            raise AssertionError("unexpected fixture redirect")
        self.transitions.append(code)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


class DownloadAccountTest(unittest.TestCase):
    def test_ordinary_visible_sign_in_link_has_a_unique_original_native_target(self):
        name = pages.native_anchor_id("/download-account", "download-sign-in")
        self.assertIsNotNone(name)
        self.assertIsNone(pages.native_anchor_id("/download-account", "unregistered"))
        a = Anchors()
        a.feed(pages.page("/download-account", "http://127.0.0.1", "unit"))
        self.assertEqual(a.urls[name], "/login?set=1&next=/downloads")

    def test_isolated_first_party_http_chain_issues_real_cookie_then_saves_original_bytes(self):
        with tempfile.TemporaryDirectory() as path:
            s = BrowserServers(Path(path), "isolated-test-account")
            try:
                follow = SameFixtureRedirect(s.origin)
                client = build_opener(ProxyHandler({}), HTTPCookieProcessor(http.cookiejar.CookieJar()), follow)
                def get(path):
                    with client.open(s.origin + path, timeout=5) as r:
                        return r.status, r.geturl(), r.read()
                status, final, data = get("/download-account")
                self.assertEqual((status, final), (200, s.origin + "/download-account"))
                anchor = Anchors()
                anchor.feed(data.decode())
                self.assertIn(pages.native_anchor_id("/download-account", "download-sign-in"), anchor.urls)
                login = anchor.urls[pages.native_anchor_id("/download-account", "download-sign-in")]
                self.assertEqual(urljoin(s.origin, login), s.origin + "/login?set=1&next=/downloads")
                status, final, page = get(login)
                self.assertEqual((status, final, follow.transitions), (200, s.origin + "/downloads", [302]))
                downloads = Anchors()
                downloads.feed(page.decode())
                target = downloads.urls[pages.native_anchor_id("/downloads", "auth-download")]
                self.assertEqual(target, "/auth/download")
                status, final, data = get(target)
                self.assertEqual((status, final), (200, s.origin + target))
                self.assertEqual(data, pages.AUTH_DOWNLOAD_BYTES)
            finally:
                s.close()
            requests = [json.loads(line) for line in s.log.read_text().splitlines()]
            original = [r for r in requests if r["event"] == "request"]
            self.assertEqual([r["path"] for r in original],
                             ["/download-account", "/login", "/downloads", "/auth/download"])
            self.assertTrue(original[-1]["auth"] and original[-1]["has_cookie"] and original[-1]["cookie_valid"])

    def test_landing_alone_never_signs_in_or_serves_protected_artifact(self):
        with tempfile.TemporaryDirectory() as path:
            s = BrowserServers(Path(path), "isolated-unsigned-account")
            try:
                c = http.client.HTTPConnection("127.0.0.1", s.origin_port, timeout=5)
                try:
                    c.request("GET", "/download-account")
                    r = c.getresponse()
                    self.assertEqual(r.status, 200)
                    self.assertIsNone(r.getheader("Set-Cookie"))
                    r.read()
                    c.request("GET", "/auth/download")
                    r = c.getresponse()
                    self.assertEqual((r.status, r.getheader("Location")), (302, "/login?next=/auth/download"))
                    self.assertNotEqual(r.read(), pages.AUTH_DOWNLOAD_BYTES)
                finally:
                    c.close()
            finally:
                s.close()

    def test_both_native_cases_require_origin_commit_login_redirect_and_original_download(self):
        root = Path(__file__).resolve().parents[4] / "qa-ui-auto-tests/cases"
        for num in ("013", "036"):
            with self.subTest(case=num):
                case = yaml.safe_load(next(root.glob("TC-BROWSER-" + num + "-*")).read_text())
                steps = case["steps"]
                first = next(i for i,s in enumerate(steps) if s.get("fill",{}).get("value","").endswith("/download-account"))
                click = steps.index({"browser_site_click": {"native_page":"/download-account", "native_target":"download-sign-in"}})
                receipt = next(i for i,s in enumerate(steps) if s.get("assert_site_requests",{}).get("query_contains")=="set=1")
                self.assertLess(first,click); self.assertLess(click,receipt)
                self.assertEqual(steps[receipt]["assert_site_requests"]["status"],302)
                self.assertLess(receipt,steps.index({"browser_site_click":{"native_page":"/downloads","native_target":"auth-download"}},receipt))
                requirement = next(q for q in case["verification"]["requirements"] if q["id"]=="R-original-auth-setup")
                self.assertIn(click + 1, requirement["actions"])
                self.assertIn(receipt + 1, requirement["results"])
