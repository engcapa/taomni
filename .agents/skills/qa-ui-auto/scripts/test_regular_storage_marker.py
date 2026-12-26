"""A synthetic local-storage marker is never an authentication or cookie oracle."""
import json
from pathlib import Path
import re
import subprocess
import tempfile
from types import SimpleNamespace as NS
import unittest
from urllib.request import build_opener, ProxyHandler

from qa_ui_auto.fixtures.browser_http import BrowserServers
from qa_ui_auto.fixtures import browser_storage_marker as fixture
from qa_ui_auto import regular_storage_marker_observation as reader


def js(source, payload):
    return json.loads(subprocess.run(["node", "-e", source], input=json.dumps(payload),
                                     text=True, capture_output=True, timeout=5, check=True).stdout)


class FixtureOriginStorage(unittest.TestCase):
    def test_opt_in_only_existing_http_responses_no_new_request_no_authentication(self):
        with tempfile.TemporaryDirectory() as tmp:
            for enabled in (False, True):
                server = BrowserServers(Path(tmp), "synthetic-regular-contract", observe_store=enabled)
                try:
                    client = build_opener(ProxyHandler({}))
                    with client.open(server.origin + "/cookie/set", timeout=5) as r:
                        self.assertEqual(r.status, 200)
                        set_html = r.read().decode()
                    # Independent new client with no cookies. Its original
                    # server-derived result stays unauthenticated either way.
                    with client.open(server.origin + "/cookie/check", timeout=5) as r:
                        self.assertEqual(r.status, 200)
                        check_html = r.read().decode()
                    self.assertIn("<title>Cookies Set</title>", set_html)
                    self.assertIn("<title>Login Required</title>", check_html)
                    self.assertEqual("window.localStorage" in set_html, enabled)
                    self.assertEqual("window.localStorage" in check_html, enabled)
                    if enabled:
                        self.assertNotIn(server.nonce, set_html + check_html)
                        self.assertNotIn(server.persist_token, set_html + check_html)
                        self.assertIn(server.regular_store_trial, set_html)
                        self.assertIn(server.regular_store_trial, check_html)
                    rows = [json.loads(l) for l in server.log.read_text().splitlines()]
                    self.assertEqual([r["path"] for r in rows if r["event"] == "request"], ["/cookie/set","/cookie/check"])
                finally:
                    server.close()

    def test_actual_fixture_script_reads_one_demo_key_and_reports_only_three_possible_states(self):
        key, other = fixture.trial_key(), fixture.trial_key()
        self.assertNotEqual(key, other)
        def script(k, write=False):
            return re.fullmatch(r"<script>(.*)</script>", fixture.markup(k, write)).group(1)
        harness = """
const vm=require('node:vm'), p=JSON.parse(require('node:fs').readFileSync(0,'utf8'));
let store=new Map(), writes=0, reads=0; const run=(code,base,available=true)=>{
 const document={title:base}; const localStorage={
  setItem(k,v){if(!available)throw Error();if(k!==p.key||v!=='1')throw Error('unexpected marker');writes++;store.set(k,v)},
  getItem(k){if(!available)throw Error();if(k!==p.key&&k!==p.other)throw Error('unexpected key');reads++;return store.get(k)??null}};
 vm.runInNewContext(code,{document,window:{localStorage}}); return document.title};
const presentUnset=run(p.read,'Login Required'), set=run(p.write,'Cookies Set');
const validBase=run(p.read,'Cookie Identity Present'), refusedBase=run(p.read,'Login Required');
const other=run(p.checkOther,'Login Required'), unavailable=run(p.read,'Login Required',false);
store=new Map(); const emptyStore=run(p.read,'Login Required');
console.log(JSON.stringify({presentUnset,set,validBase,refusedBase,other,unavailable,emptyStore,writes,reads}));
"""
        result = js(harness, dict(key=key,other=other,read=script(key),write=script(key,True),checkOther=script(other)))
        label = lambda base, state: base+" [QA fixture storage: "+state+"]"
        self.assertEqual(result, dict(presentUnset=label("Login Required","absent"),
            set=label("Cookies Set","present"),validBase=label("Cookie Identity Present","present"),
            refusedBase=label("Login Required","present"),other=label("Login Required","absent"),
            unavailable=label("Login Required","unavailable"),emptyStore=label("Login Required","absent"),
            writes=1,reads=6))
        self.assertEqual(fixture.markup(None),"")
        with self.assertRaises(ValueError):fixture.markup("foreign-key")

    def test_observer_keeps_unknown_data_out_of_reports_and_requires_the_current_fixture(self):
        key = fixture.trial_key()
        f = NS(browser_site_servers=NS(origin="http://127.0.0.1:4567",regular_store_trial=key))
        scripts=[]
        def read(script):
            scripts.append(script)
            return "unrelated title with private content"
        c = NS(session=NS(execute=read))
        self.assertEqual(reader.observe(c,f),"unobserved")
        source=scripts[0]
        self.assertIn('getAttribute(\'title\')!=="http://127.0.0.1:4567/cookie/check"',source)
        self.assertNotIn(key,source)
        self.assertNotIn("localStorage",source)
        self.assertNotIn("cookie)",source)
        c.session.execute=lambda _: "absent"
        self.assertEqual(reader.observe(c,f),"absent")
        f.browser_site_servers.origin="https://unrelated.invalid"
        self.assertEqual(reader.observe(c,f),"unobserved")

    def test_actual_shell_observer_projects_only_one_known_committed_tab_label(self):
        origin = "http://127.0.0.1:4567"
        f = NS(browser_site_servers=NS(origin=origin, regular_store_trial=fixture.trial_key()))
        scripts = []
        c = NS(session=NS(execute=lambda s: scripts.append(s)))
        self.assertEqual(reader.observe(c,f), "unobserved")
        harness = """
const p=JSON.parse(require('node:fs').readFileSync(0,'utf8'));
const run=(address,label,count=1,fields=1)=>{
 const row={getAttribute:k=>k==='title'?address:null,querySelectorAll:s=>{
   if(s!=='[data-testid=browser-tab-title]') throw Error('wrong control');
   return Array.from({length:fields},()=>({textContent:label}))}};
 const document={querySelectorAll:s=>{
   if(s!=='[data-testid=browser-tab][data-active=true][data-kind=web][data-phase=ready]')throw Error('wrong owner');
   return Array.from({length:count},()=>row)}};
 return Function('document',p.source)(document)};
const page=p.origin+'/cookie/check',yes='Cookie Identity Present [QA fixture storage: present]';
console.log(JSON.stringify([run(page,yes),run(page,'Login Required [QA fixture storage: absent]'),
 run(page,'Login Required [QA fixture storage: unavailable]'),run(page,yes,2),
 run(page,yes,1,2),run(p.origin+'/other',yes),run(page,'unrelated '+yes),run(page,yes+' extra')]));
"""
        self.assertEqual(js(harness,{"source":scripts[0],"origin":origin}),
                         ["present","absent","unavailable"] + ["unobserved"]*5)

    def test_comparison_requires_an_observed_positive_before_restart(self):
        for earlier in (None,"absent","unavailable","unobserved"):
            for after in ("present","absent","unavailable","unobserved"):
                self.assertEqual(reader.compare(earlier,after),"unqualified")
        self.assertEqual(reader.compare("present","present"),"retained")
        self.assertEqual(reader.compare("present","absent"),"not-retained")
        self.assertEqual(reader.compare("present","unavailable"),"unqualified")
