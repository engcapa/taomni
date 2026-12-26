from html.parser import HTMLParser
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
from urllib.parse import urlsplit

import yaml
from qa_ui_auto.fixtures import browser_pages, browser_site, gtk_link_observation as probe


class Anchors(HTMLParser):
    def __init__(self):
        super().__init__();self.links=[]
    def handle_starttag(self,tag,attrs):
        if tag=='a':self.links.append(dict(attrs))


class OriginalLinkObservationTests(unittest.TestCase):
    def test_six_existing_case_targets_are_real_fixture_links_not_new_requests(self):
        expected={'home-file':('/','/download'),'changed-file':('/downloads','/download/changing'),
                  'same-page':('/new-window','/same-page'),'slow-file':('/downloads','/download/slow?chunks=40&delay_ms=200')}
        self.assertEqual(len(probe.FAMILIES),6)
        for cid,family in probe.FAMILIES.items():
            with self.subTest(cid=cid):
                case=yaml.safe_load(next(Path('qa-ui-auto-tests/cases').glob(cid+'-*')).read_text())
                original=next(row['browser_site_click']for row in case['steps']if 'browser_site_click'in row)
                page,target=expected[family];self.assertEqual(original['native_page'],page)
                html=browser_pages.page(page,'http://127.0.0.1:34567','not-recorded');parser=Anchors();parser.feed(html)
                original_id=browser_pages.native_anchor_id(page,original['native_target'])
                matched=[a.get('href')for a in parser.links if a.get('id')==original_id]
                self.assertEqual(matched,[target])

    def test_actual_native_fixture_setup_passes_only_closed_family_and_its_own_port_then_restores(self):
        with tempfile.TemporaryDirectory() as td, patch('ci_jammy_accessibility.private_wrapper',return_value=True), \
             patch.object(browser_site.platform,'system',return_value='Linux'), \
             patch.object(browser_site.platform_workspace_root,'setup'),patch.object(browser_site.platform_workspace_root,'teardown'):
            ctx=SimpleNamespace(case_id='TC-BROWSER-013',case_dir=Path(td),cfg={'app':{'mode':'native'}},
                                fixtures=(),values={},env={})
            with patch.dict(os.environ,{},clear=False):
                os.environ.pop(probe.ENV,None)
                try:
                    browser_site.setup(ctx)
                    port=urlsplit(ctx.values['browser_site_origin']).port
                    self.assertEqual(os.environ.get(probe.ENV),f'changed-file:{port}')
                finally:browser_site.teardown(ctx)
                self.assertNotIn(probe.ENV,os.environ)

    def test_other_cases_nonprivate_hosts_and_altered_origins_cannot_arm_the_observer(self):
        ctx=SimpleNamespace(case_id='TC-BROWSER-007')
        for origin,native,system,authorized in [('http://127.0.0.1:34567',False,'Linux',True),
                ('http://127.0.0.1:34567',True,'Windows',True),('http://127.0.0.1:34567',True,'Linux',False),
                ('http://127.0.0.1:80',True,'Linux',True),('http://127.0.0.2:34567',True,'Linux',True),
                ('http://127.0.0.1:34567/path',True,'Linux',True),('http://a@127.0.0.1:34567',True,'Linux',True),
                ('http://127.0.0.1:34567?note=private',True,'Linux',True),('https://outside.invalid/',True,'Linux',True)]:
            env={};probe.arm(ctx,origin,native=native,system=system,env=env,private=lambda _:authorized);self.assertFalse(env)
        env={};probe.arm(SimpleNamespace(case_id='TC-BROWSER-016'),'http://127.0.0.1:34567',native=True,system='Linux',env=env,private=lambda _:True);self.assertFalse(env)

    def test_never_overwrites_prior_or_replacement_environment_and_cleanup_is_idempotent(self):
        ctx=SimpleNamespace(case_id='TC-BROWSER-018');env={probe.ENV:'previous'}
        probe.arm(ctx,'http://127.0.0.1:34567',native=True,system='Linux',env=env,private=lambda _:True);probe.disarm(ctx,env);self.assertEqual(env[probe.ENV],'previous')
        env={};probe.arm(ctx,'http://127.0.0.1:34567',native=True,system='Linux',env=env,private=lambda _:True);self.assertEqual(env[probe.ENV],'same-page:34567')
        env[probe.ENV]='subsequent';probe.disarm(ctx,env);probe.disarm(ctx,env);self.assertEqual(env[probe.ENV],'subsequent')
        # A finished context cannot remove an equal-valued later observation.
        env[probe.ENV]='same-page:34567';probe.disarm(ctx,env);self.assertEqual(env[probe.ENV],'same-page:34567')


if __name__=='__main__':unittest.main()
