"""Exercise the actual NativeSession.fill entry without sending any real OS input."""
import os
import json
import subprocess
import unittest
from unittest.mock import patch
from types import SimpleNamespace as NS
from tauri_webdriver import NativeSession, WebDriverError

ADDRESS='[data-testid="browser-address"]'


class Session:
    uses_bridge=False
    def __init__(self, *, click_works=True):
        self.win="one";self.tab="ordinary-tab";self.element="address-one";self.has=False;self.active=False
        self.value="previous";self.actions=[];self.click_works=click_works;self.after_select=None
        self._window_focus=NS(data_home="/fixture/owned"); self.before_physical=None
    def find(self, selector, interactive=False):return self.element
    def focus(self, selector):self.active=True;self.actions.append("dom-focus")
    def request(self, method, path, args=None):
        if method=="GET" and path=="/window":return self.win
        if path=="/execute/sync":
            if args['args'][0]["element-6066-11e4-a52e-4f735466cecf"]!=self.element:return None
            return dict(tab=self.tab,keyboard=self.active and self.has,exact=self.value==args['args'][1])
        if path=="/element/address-one/value" and self.active and self.has:
            self.actions.append("original-element-value");self.value=args['text'];return None
        raise AssertionError("unexpected driver request")
    def endpoint(self,path):return path
    def element_path(self,element,suffix):return "/element/"+element+suffix
    def execute(self,script):return False
    def pointer_button_click(self, selector, button):
        self.actions.append("ordinary-pointer");self.active=True
    def click(self, selector):
        if selector!=ADDRESS:raise AssertionError("not the original address control")
        self.actions.append("renderer-click");self.active=True  # not proof of a foreground GTK widget
    def press_combo(self,chord):
        self.actions.append(chord)
        if chord=="Mod+a" and self.after_select:self.after_select()
        if chord=="Backspace" and self.active and self.has:self.value=""
    def type_text(self,v):
        self.actions.append("generic-type")
        if self.active and self.has:self.value=v
    def _keep_control_value_exact(self,*a):pass


class OwnedAddress(unittest.TestCase):
    def fill(self,s,text="fixture.test",click_only=False):
        def prep(session, origin, *, data_home, allow_alternate, prepare_target):
            assert session is s and origin=={"element-6066-11e4-a52e-4f735466cecf":"address-one"}
            assert data_home=="/fixture/owned" and not allow_alternate
            s.actions.append("original-x11-target")
            if s.before_physical:s.before_physical()
            return "owned-same-target"
        def click(session,target,button,*,selector,repeat):
            assert session is s and target=="owned-same-target" and button==0 and selector==ADDRESS and repeat==1
            s.actions.append("trusted-click");s.has=s.click_works;s.active=True
        with patch("platform.system",return_value="Linux"),patch.dict(os.environ,{"GDK_BACKEND":"x11"}), \
             patch("native_pointer_buttons.require_x11_button_input"), \
             patch("native_pointer_buttons.prepare_x11_button_target",side_effect=prep), \
             patch("native_pointer_buttons.click_x11_button",side_effect=click):
            return NativeSession.click(s, ADDRESS) if click_only else NativeSession.fill(s, ADDRESS, text)
    def test_standalone_click_owns_original_even_when_renderer_remembers_it(self):
        for already in (False,True):
            s=Session();s.active=True;s.has=already
            self.assertEqual(self.fill(s,click_only=True),f"clicked {ADDRESS}")
            self.assertEqual(s.actions,["original-x11-target","trusted-click"])
            self.assertTrue(s.has and s.active);self.assertEqual(s.value,"previous")
    def test_standalone_click_does_not_retry_or_use_keys_if_focus_never_arrives(self):
        s=Session(click_works=False)
        with self.assertRaises(WebDriverError):self.fill(s,click_only=True)
        self.assertEqual(s.actions,["original-x11-target","trusted-click"])
        self.assertEqual(s.value,"previous")
    def test_standalone_click_never_follows_replaced_tab(self):
        s=Session();s.before_physical=lambda:setattr(s,"tab","replacement")
        with self.assertRaises(WebDriverError):self.fill(s,click_only=True)
        self.assertEqual(s.actions,["original-x11-target"])
    def test_regular_selector_bridge_and_other_platforms_keep_normal_click(self):
        for platform_name,backend,selector,bridge in [
            ("Linux","x11","[data-testid=other]",False),("Linux","wayland",ADDRESS,False),
            ("Darwin","",ADDRESS,False),("Linux","x11",ADDRESS,True)]:
            s=Session();s.uses_bridge=bridge
            with patch("platform.system",return_value=platform_name),patch.dict(os.environ,{"GDK_BACKEND":backend}):
                self.assertEqual(NativeSession.click(s,selector),f"clicked {selector}")
            self.assertEqual(s.actions,["ordinary-pointer"])
    def test_remembered_input_without_keyboard_focus_requires_original_control_click(self):
        s=Session();self.fill(s)
        self.assertEqual(s.value,"fixture.test")
        self.assertIn("trusted-click",s.actions)
        self.assertLess(s.actions.index("trusted-click"),s.actions.index("Mod+a"))
        self.assertEqual(s.actions.count("trusted-click"),1)
        self.assertEqual(s.actions.count("original-element-value"),1)
    def test_visible_focus_not_obtained_never_issues_select_delete_or_text(self):
        s=Session(click_works=False)
        with self.assertRaises(WebDriverError):self.fill(s)
        self.assertEqual(s.value,"previous")
        self.assertNotIn("Mod+a",s.actions);self.assertNotIn("Backspace",s.actions)
        self.assertNotIn("generic-type",s.actions)
    def test_existing_original_keyboard_owner_needs_no_extra_pointer_action(self):
        s=Session();s.has=True;s.active=True;self.fill(s)
        self.assertNotIn("trusted-click",s.actions);self.assertIn("original-element-value",s.actions)
    def test_focus_window_tab_or_element_transition_stops_before_destruction(self):
        for kind in ("focus","window","tab","element"):
            with self.subTest(kind=kind):
                s=Session();s.has=True;s.active=True
                def change():
                    if kind=="focus":s.has=False
                    elif kind=="window":s.win="other-window"
                    elif kind=="tab":s.tab="other-tab"
                    else:s.element="replacement"
                s.after_select=change
                with self.assertRaises(WebDriverError):self.fill(s)
                self.assertNotIn("Backspace",s.actions)
                self.assertNotIn("original-element-value",s.actions)
                self.assertEqual(s.value,"previous")

    def test_lost_or_reserved_control_text_is_never_sent_as_a_keyboard_chord(self):
        for text in ("abc\n", "test\ue007", "\t"):
            with self.subTest(text=repr(text)):
                s=Session()
                with self.assertRaises(WebDriverError):self.fill(s,text)
                self.assertEqual(s.actions,[])

    def test_other_editors_keep_the_original_non_bridge_input_path(self):
        s=Session();s.has=True
        with patch("platform.system",return_value="Linux"),patch.dict(os.environ,{"GDK_BACKEND":"x11"}):
            NativeSession.fill(s, '[data-testid="other-text-input"]', 'ordinary')
        self.assertEqual(s.value,'ordinary');self.assertIn("generic-type",s.actions)
        self.assertNotIn("trusted-click",s.actions);self.assertNotIn("original-element-value",s.actions)

    def test_actual_shell_projection_requires_original_frame_control_tab_and_real_focus(self):
        from native_address_field import _PROBE
        source = """
const src=JSON.parse(require('node:fs').readFileSync(0,'utf8'));const results=[];
for (const variant of ['direct','portal','no-window-focus','wrong-active','disabled','two-inputs','foreign-frame','two-hosts','unregistered-host','detached-foreign','main-unregistered-inline','wrong-strip-kind','replaced','detached']) {
 class HTMLInputElement{}
 const el=new HTMLInputElement(),other=new HTMLInputElement();
 const portalVariants=['portal','foreign-frame','two-hosts','unregistered-host','detached-foreign','wrong-strip-kind'];
 const portaled=portalVariants.includes(variant),kind=(portaled&&variant!=='detached-foreign'||variant==='main-unregistered-inline')?'main':'detached';
 const strip={getAttribute:k=>k==='data-window-kind'?(variant==='wrong-strip-kind'?'detached':kind):null,
 closest:s=>s==='[data-testid="browser-tab-strip-host"]'?(variant==='foreign-frame'?otherHost:host):null};
 const tab={getAttribute:()=> 'fixture-tab',closest:s=>s==='[data-testid="browser-tab-strip"]'?strip:null};
 const host={closest:s=>s==='[data-testid="main-canvas-frame"]'?frame:null},otherHost={closest:()=>null};
 const frame={querySelectorAll:s=>{
   if(s!=='[data-testid="app-titlebar"] [data-testid="control-bar"] [data-testid="browser-tab-strip-host"]') throw Error('unbound host');
   return variant==='two-hosts'?[host,otherHost]:variant==='unregistered-host'?[]:[host]}};
 const space={contains:x=>x===el||x===strip&&!portaled||x===tab&&!portaled,
    getAttribute:k=>k==='data-window-kind'?kind:null,
    closest:s=>s==='[data-testid="main-canvas-frame"]'?frame:null};
 const document={activeElement:variant==='wrong-active'?other:el,hasFocus:()=>variant!=='no-window-focus',
 querySelectorAll:s=>s.includes('workspace')?[space]:s.includes('browser-tab')?[tab]:
     variant==='two-inputs'?[el,other]:variant==='replaced'?[other]:[el]};
 Object.assign(el,{ownerDocument:document,isConnected:variant!=='detached',disabled:variant==='disabled',
 readOnly:false,value:'controlled',matches:x=>x===':focus'});
 const f=Function('document','HTMLInputElement','return function(){'+src+'}')(document,HTMLInputElement);
 results.push(f(el,'controlled'));
}console.log(JSON.stringify(results));
"""
        values=json.loads(subprocess.run(["node","-e",source],input=json.dumps(_PROBE),text=True,
                                         capture_output=True,check=True,timeout=5).stdout)
        yes={"tab":"fixture-tab","keyboard":True,"exact":True}
        self.assertEqual(values,[yes,yes,{**yes,"keyboard":False},{**yes,"keyboard":False}]+[None]*10)

    def test_original_tab_change_during_pointer_preparation_cannot_activate_or_type(self):
        s=Session();s.before_physical=lambda:setattr(s,"tab","other-tab")
        with self.assertRaises(WebDriverError):self.fill(s)
        self.assertIn("original-x11-target",s.actions)
        self.assertNotIn("trusted-click",s.actions);self.assertNotIn("Mod+a",s.actions)
        self.assertNotIn("original-element-value",s.actions)

    def test_missing_original_isolated_profile_has_no_pointer_or_typing_fallback(self):
        s=Session();s._window_focus.data_home=None
        with self.assertRaises(WebDriverError):self.fill(s)
        self.assertNotIn("renderer-click",s.actions);self.assertNotIn("trusted-click",s.actions)
        self.assertNotIn("Mod+a",s.actions);self.assertNotIn("original-element-value",s.actions)
