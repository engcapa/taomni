"""Bound read-only native title of the exact selected QA main browser after a detach."""
import json
import re
import uuid

from .deadline import budget_time as time
from .steps import StepError


# The browser site is a different native WebView. This runs only in the
# bridge-selected main shell, and can read only that window's own native title.
_START = """const key=KEY, api=window.__TAURI_INTERNALS__;
const ws=document.querySelectorAll('[data-testid="browser-workspace"]'), tabs=document.querySelectorAll('[data-testid="browser-tab"][data-active="true"]');
if (api?.metadata?.currentWindow?.label!=='main' || ws.length!==1 || ws[0].getAttribute('data-window-kind')!=='main' ||
    tabs.length!==1 || !tabs[0].getAttribute('data-tab-id') || Object.hasOwn(window,key)) return false;
const s={tab:tabs[0].getAttribute('data-tab-id'),done:false,ok:false};
Object.defineProperty(window,key,{configurable:true,value:s});
setTimeout(()=>{if(window[key]===s)delete window[key];},6000);
api.invoke('plugin:window|title',{label:'main'}).then(t=>{if(window[key]===s){s.title=t;s.done=true;s.ok=true;}},
    ()=>{if(window[key]===s)s.done=true;});
return true;"""
_READ = """const s=window[KEY], a=document.querySelectorAll('[data-testid="browser-tab"][data-active="true"]');
const w=document.querySelectorAll('[data-testid="browser-workspace"]');
if (!s || window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label!=='main' ||
    w.length!==1 || w[0].getAttribute('data-window-kind')!=='main' || a.length!==1 ||
    s.tab!==a[0].getAttribute('data-tab-id')) return null;
return {done:s.done,ok:s.ok,title:s.title??null};"""


def main_title(session):
    if not getattr(session, 'uses_bridge', False):
        return None
    current = lambda: session.request("GET", session.endpoint("/window"))
    if current() != 'main':
        return None
    handles = session.request("GET", session.endpoint("/window/handles"))
    if (not isinstance(handles, list) or not 1<=len(handles)<=32 or not all(isinstance(x,str) for x in handles)
            or len(set(handles))!=len(handles) or 'main' not in handles):
        raise StepError("browser_site_click: original native window set unavailable")
    # No unscoped numeric/title picker. Other scenarios keep the existing
    # requirement that exactly one standard AXWebArea must fit the viewport.
    if not any(re.fullmatch(r'browser-[A-Za-z0-9_-]{4,80}', h) for h in handles):
        return None
    slot=json.dumps('__taomniQaMainBrowser_'+uuid.uuid4().hex)
    if session.execute(_START.replace('KEY',slot)) is not True:
        raise StepError("browser_site_click: original main browser shell unavailable")
    try:
        end=time.monotonic()+2
        while time.monotonic()<end:
            if current()!='main':
                raise StepError("browser_site_click: original main browser window changed")
            q=session.execute(_READ.replace('KEY',slot))
            if (not isinstance(q,dict) or set(q)!={'done','ok','title'}
                    or type(q['done']) is not bool or type(q['ok']) is not bool):
                break
            if q['done']:
                t=q['title']
                if q['ok'] and isinstance(t,str) and 1<=len(t)<=256 and not re.search(r'[\x00-\x1f\x7f]',t):
                    return t
                break
            time.sleep(.04)
    finally:
        # A moved handle must never cause writes to the replacement document.
        # The original shell also retires its own temporary slot on a timer.
        if current()=='main':
            session.execute('delete window['+slot+'];return true;')
    raise StepError("browser_site_click: original native main window title unconfirmed")


def click_checked(ctx, point, receipt, old, state_script):
    from .html_preview_observation import click_macos_viewport
    title=main_title(ctx.session)
    if title is not None:
        fresh=ctx.session.execute("return ("+state_script.strip()+");")
        if (not isinstance(old.get('tabId'),str) or not 0<len(old['tabId'])<=256 or
                not isinstance(fresh,dict) or any(fresh.get(k)!=old.get(k) for k in
                ('address','phase','status','slot','viewport','tabId')) or
                ctx.session.request("GET",ctx.session.endpoint("/window"))!='main'):
            raise StepError("browser_site_click: original page or main viewport changed before input")
    return click_macos_viewport(ctx, point, receipt, original_main_title=title)
