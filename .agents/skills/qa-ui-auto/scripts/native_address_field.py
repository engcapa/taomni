"""Replace text only in the original trusted browser address input on GTK/X11.
No search for other windows, system key routing, clipboard, site scripting,
address replay or substitute controls. An unverified keyboard owner stops.
"""
import os
import platform
import time
from native_webdriver_transport import WebDriverError

SELECTOR = '[data-testid="browser-address"]'
_ELEMENT = "element-6066-11e4-a52e-4f735466cecf"
# Keep arbitrary content and current addresses inside the original renderer.
_PROBE = """
const el=arguments[0], expected=arguments[1];
const inputs=document.querySelectorAll('[data-testid="browser-address"]');
const spaces=document.querySelectorAll('[data-testid="browser-workspace"]');
const tabs=document.querySelectorAll('[data-testid="browser-tab"][data-active="true"]');
if (!(el instanceof HTMLInputElement) || el.ownerDocument!==document || !el.isConnected
    || el.disabled || el.readOnly || inputs.length!==1 || inputs[0]!==el
    || spaces.length!==1 || !spaces[0].contains(el) || tabs.length!==1) return null;
const space=spaces[0], strip=tabs[0].closest('[data-testid="browser-tab-strip"]');
const kind=space.getAttribute('data-window-kind');
if (!strip || !['main','detached'].includes(kind) || strip.getAttribute('data-window-kind')!==kind) return null;
if (space.contains(strip) && kind!=='detached') return null;
if (!space.contains(strip)) {
  // The main window portals only its tab strip into its own trusted titlebar.
  // A detached window's strip must stay within its original workspace.
  if (kind!=='main') return null;
  const frame=space.closest('[data-testid="main-canvas-frame"]');
  const hosts=frame?.querySelectorAll('[data-testid="app-titlebar"] [data-testid="control-bar"] [data-testid="browser-tab-strip-host"]');
  if (!hosts || hosts.length!==1 || hosts[0].closest('[data-testid="main-canvas-frame"]')!==frame
      || strip.closest('[data-testid="browser-tab-strip-host"]')!==hosts[0]) return null;
}
const tab=tabs[0].getAttribute('data-tab-id');
return {tab,keyboard:document.hasFocus()&&document.activeElement===el&&el.matches(':focus'),
        exact:typeof expected==='string'&&el.value===expected};
"""


def _select_original_window_textbox(session, element, verify_owner):
    """Reuse the existing isolated QA desktop's verified pointer delivery.
    A renderer-only click can leave GTK keyboard focus in a sibling WebView.
    There is no fallback to an arbitrary point, another window or a second click.
    """
    from native_pointer import prepare_click_target
    from native_pointer_buttons import require_x11_button_input, prepare_x11_button_target, click_x11_button
    data_home=getattr(getattr(session, "_window_focus", None), "data_home", None)
    if not data_home:
        raise WebDriverError("browser address needs the original isolated X11 profile")
    require_x11_button_input([])
    target=prepare_x11_button_target(session,{_ELEMENT:element},data_home=data_home,
                                     allow_alternate=False,prepare_target=prepare_click_target)
    verify_owner()
    click_x11_button(session,target,0,selector=SELECTOR,repeat=1)


def handles_original_x11(session, selector):
    return (selector == SELECTOR and not session.uses_bridge and platform.system() == "Linux" and
            (os.environ.get("GDK_BACKEND", "").split(",")[0] == "x11" or
             (not os.environ.get("GDK_BACKEND") and bool(os.environ.get("DISPLAY")) and
              os.environ.get("XDG_SESSION_TYPE") != "wayland")))


def _original_observer(session, element):
    get_window = lambda: session.request("GET", session.endpoint("/window"))
    window = get_window()
    if not isinstance(window, str) or not window:
        raise WebDriverError("browser address input has no original window")
    tab = None

    def sample(value=None):
        if get_window()!=window:
            raise WebDriverError("browser address window changed; keyboard not used")
        result = session.request("POST",session.endpoint("/execute/sync"),
                                 {"script":_PROBE,"args":[{_ELEMENT:element},value]})
        if (not isinstance(result,dict) or set(result)!={"tab","keyboard","exact"} or
                not isinstance(result["tab"],str) or not 0<len(result["tab"])<=256 or
                type(result["keyboard"]) is not bool or type(result["exact"]) is not bool or
                (tab is not None and result["tab"]!=tab)):
            raise WebDriverError("browser address original tab or field changed; keyboard not used")
        return result

    original=sample();tab=original["tab"]
    return sample, original


def _select_and_require_keyboard(session, element, sample):
    if session.find(SELECTOR, interactive=True)!=element:
        raise WebDriverError("browser address field changed before selection")
    sample()
    _select_original_window_textbox(session,element,sample)
    deadline=time.monotonic()+1.5
    while not sample()["keyboard"]:
        if time.monotonic()>=deadline:
            raise WebDriverError("browser address did not receive foreground keyboard focus; no text sent")
        time.sleep(.05)



def click_original(session, element):
    # A click is a real gesture even when the input already has focus.
    sample, _ = _original_observer(session, element)
    _select_and_require_keyboard(session, element, sample)
    return f"clicked {SELECTOR}"


def fill_original(session, element, text):
    if (not isinstance(text, str) or len(text)>8192 or
            any(ord(c)<32 or ord(c)==127 or 0xe000<=ord(c)<=0xf8ff for c in text)):
        raise WebDriverError("browser address input requires ordinary single-line text")
    sample, original = _original_observer(session, element)
    if not original["keyboard"]:
        _select_and_require_keyboard(session, element, sample)

    def owned(value=None):
        result=sample(value)
        if not result["keyboard"]:
            raise WebDriverError("browser address lost foreground keyboard focus; input stopped")
        return result

    owned();session.press_combo("Mod+a")
    owned();session.press_combo("Backspace")
    owned()
    if text:
        # The text request is scoped to the original WebDriver element; no
        # page-level typing or real clipboard fallback is permitted here.
        session.request("POST",session.element_path(element,"/value"),{"text":text})
    if not owned(text)["exact"]:
        raise WebDriverError("the original foreground browser address did not retain the requested value")
    return f"filled {SELECTOR}"
