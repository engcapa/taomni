"""Paired real browser-window topology. Node runs the actual JXA with inert AX and pointer fixtures."""
import json
import subprocess
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / 'qa_ui_auto/html_preview_macos.js'
HARNESS = r"""
const fs=require('fs'),vm=require('vm'),cfg=JSON.parse(process.argv[1]),actions=[],queries=[];
const env={QA_HTML_APPLICATION:'/qa/app',QA_HTML_CLIENT_X:'100',QA_HTML_CLIENT_Y:'50',QA_HTML_CLIENT_WIDTH:'1200',QA_HTML_CLIENT_HEIGHT:'800',QA_WEBVIEW_POINTER_ACTION:'click',QA_BROWSER_ORIGINAL_MAIN_TITLE:'Main',QA_BROWSER_WINDOW_BINDING:'original-main-v1'};
const owner={windows:cfg.windows.map(w=>{let reads=0;return {subrole:()=> 'AXStandardWindow',role:()=> 'AXWindow',name:()=>w.title,
 attributes:{byName:k=>({value:()=> k==='AXMain'&&w.main})},get uiElements(){queries.push(w.title);const frames=w.frames[Math.min(reads++,w.frames.length-1)];return frames.map(x=>({role:()=> 'AXWebArea',position:()=>[x,100],size:()=>[1200,800],get uiElements(){throw Error('document child');}}));}};})};
let front=cfg.front!==false;Object.defineProperty(owner,'frontmost',{get:()=>()=>front,set:v=>{if(v!==true)throw Error('unexpected focus action');front=v;}});
const ctx={ObjC:{import:()=>{},unwrap:v=>v},Application:()=>({processes:{whose:q=>q.unixId===123?[owner]:[]}}),$:{NSProcessInfo:{processInfo:{environment:{objectForKey:k=>env[k]}}},NSWorkspace:{sharedWorkspace:{runningApplications:{count:1,objectAtIndex:()=>({executableURL:{path:'/qa/app'},processIdentifier:123})}}},NSThread:{sleepForTimeInterval:()=>{}},CGPointMake:(x,y)=>({x,y}),CGEventCreateMouseEvent:(_,kind,p)=>({kind,p}),CGEventPost:(_,event)=>actions.push([event.kind,event.p.x,event.p.y])}};
let failed=false;try{vm.runInNewContext(fs.readFileSync(process.argv[2],'utf8'),ctx);}catch(e){failed=true;}console.log(JSON.stringify({actions,queries,failed}));
"""


class MacOriginalMainTests(unittest.TestCase):
    def run_fixture(self, windows, **kw):
        return json.loads(subprocess.check_output(['node','-e',HARNESS,
                                                   json.dumps(dict(windows=windows,**kw)),str(SCRIPT)],text=True))

    def test_equal_sized_detached_area_is_not_searched_or_clicked(self):
        result=self.run_fixture([dict(title='Browser',main=False,frames=[[700]]),
                                 dict(title='Main',main=True,frames=[[100]])])
        self.assertFalse(result['failed'])
        self.assertEqual(result['actions'],[[1,200,150],[2,200,150]])
        self.assertNotIn('Browser',result['queries'])

    def test_original_area_may_materialize_but_receives_at_most_one_click(self):
        result=self.run_fixture([dict(title='Main',main=True,frames=[[],[100],[100]])])
        self.assertEqual(result['actions'],[[1,200,150],[2,200,150]])

    def test_no_pointer_when_window_or_web_area_cannot_be_proved(self):
        for w in ([dict(title='Browser',main=True,frames=[[100]])],
                  [dict(title='Main',main=False,frames=[[100]])],
                  [dict(title='Main',main=True,frames=[[100]]),dict(title='Main',main=False,frames=[[100]])],
                  [dict(title='Main',main=True,frames=[[100,700]])],
                  [dict(title='Main',main=True,frames=[[]])],
                  [dict(title='Main',main=True,frames=[[100],[150]])]):
            with self.subTest(w=w):
                r=self.run_fixture(w)
                self.assertTrue(r['failed']);self.assertEqual(r['actions'],[])
        r=self.run_fixture([dict(title='Main',main=True,frames=[[100]])],front=False)
        self.assertTrue(r['failed']);self.assertEqual(r['actions'],[])

class ReadSession:
    uses_bridge=True
    def __init__(self):
        self.handle='main'; self.handles=['main','browser-abcd'];self.calls=[]
        self.result={'ok':True,'done':True,'title':'Native Test Main'}
        self.state={'address':'fixture','phase':'ready','status':'ready','slot':{},'viewport':{},'tabId':'first'}
    def request(self,method,path):
        self.calls.append((method,path))
        return self.handles if path.endswith('/handles') else self.handle
    def endpoint(self,path):return path
    def execute(self,script):
        self.calls.append(script)
        if script.startswith('const key='):return True
        if script.startswith('const s=window['):return self.result
        if script.startswith('delete window['):return True
        return self.state


class CurrentShellTests(unittest.TestCase):
    def test_only_owned_main_after_detach_reads_its_native_title(self):
        from qa_ui_auto.browser_macos_original_main import main_title
        s=ReadSession();self.assertEqual(main_title(s),'Native Test Main')
        original=[x for x in s.calls if isinstance(x,str) and x.startswith('const key=')]
        self.assertEqual(len(original),1);self.assertIn("api.invoke('plugin:window|title',{label:'main'})",original[0])
        self.assertTrue(any(isinstance(x,str) and x.startswith('delete window[') for x in s.calls))
        for mode in ('single','detached','not-bridge'):
            s=ReadSession()
            if mode=='single':s.handles=['main']
            if mode=='detached':s.handle='browser-abcd'
            if mode=='not-bridge':s.uses_bridge=False
            self.assertIsNone(main_title(s))
            self.assertFalse(any(isinstance(x,str) for x in s.calls))

    def test_wrong_title_changed_original_or_missing_stops_before_native_pointer(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        from qa_ui_auto.browser_macos_original_main import click_checked, main_title
        from qa_ui_auto.steps import StepError
        for value in (None, {}, {'done':True,'ok':False,'title':None},
                      {'done':True,'ok':True,'title':'bad\nvalue'}):
            s=ReadSession();s.result=value
            with self.assertRaises(StepError):main_title(s)
        for key in ['address','phase','status','slot','viewport','tabId']:
            s=ReadSession();new={**s.state,key:'changed'}
            with patch('qa_ui_auto.html_preview_observation.click_macos_viewport') as send:
                with self.assertRaises(StepError):click_checked(SimpleNamespace(session=s),{}, {},new,'script')
                send.assert_not_called()
        s=ReadSession()
        with patch('qa_ui_auto.html_preview_observation.click_macos_viewport') as send:
            ctx=SimpleNamespace(session=s);click_checked(ctx,{}, {},s.state,'script')
            send.assert_called_once_with(ctx,{}, {},original_main_title='Native Test Main')
