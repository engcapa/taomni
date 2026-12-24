"""Replace text only in the original trusted browser address input on GTK/X11.
No search for other windows, system key routing, clipboard, site scripting,
address replay or substitute controls. An unverified keyboard owner stops.
"""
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
    || spaces.length!==1 || !spaces[0].contains(el) || tabs.length!==1 || !spaces[0].contains(tabs[0])) return null;
const tab=tabs[0].getAttribute('data-tab-id');
return {tab,keyboard:document.hasFocus()&&document.activeElement===el&&el.matches(':focus'),
        exact:typeof expected==='string'&&el.value===expected};
"""


def fill_original(session, element, text):
    if (not isinstance(text, str) or len(text)>8192 or
            any(ord(c)<32 or ord(c)==127 or 0xe000<=ord(c)<=0xf8ff for c in text)):
        raise WebDriverError("browser address input requires ordinary single-line text")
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
    if not original["keyboard"]:
        if session.find(SELECTOR, interactive=True)!=element:
            raise WebDriverError("browser address field changed before selection")
        # Existing stable, hit-tested user click on this original textbox only.
        # Never target the underlying page or restore an arbitrary OS window.
        sample()  # one final original tab/window check before that click
        session.click(SELECTOR)
        deadline=time.monotonic()+1.5
        while not sample()["keyboard"]:
            if time.monotonic()>=deadline:
                raise WebDriverError("browser address did not receive foreground keyboard focus; no text sent")
            time.sleep(.05)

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
