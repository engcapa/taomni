"""Controlled pages, click targets and byte payloads for the browser QA fixture.

Every page, anchor and payload is deterministic for one case.  Native mode
serves these pages over loopback HTTP and clicks fixed CSS target rectangles
with real OS input; browser mode only seeds the stub scenario from the same
page titles/metadata and never claims real network or D WebView evidence.
"""
from __future__ import annotations

import hashlib
import json
from urllib.parse import parse_qs, urlsplit

from .explorer_files import PNG


def _sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _pattern(prefix: bytes, blocks: int, repeat: int = 1, suffix: bytes = b"") -> bytes:
    return (prefix + bytes(range(64)) * repeat + suffix) * blocks


# Existing public payload (unchanged for baseline cases).
DOWNLOAD_BYTES = _pattern(b"taomni-browser-download-", 8, 16)
# R08 identity/managed-engine and variant payloads.
AUTH_DOWNLOAD_BYTES = _pattern(b"taomni-browser-auth-download-", 8, 16)
ONETIME_DOWNLOAD_BYTES = _pattern(b"taomni-browser-onetime-download-", 7, 14)
POST_EXPORT_BYTES = _pattern(b"taomni-browser-post-export-", 6, 10)
NOLENGTH_BYTES = _pattern(b"taomni-browser-no-length-", 10, 12)
CHANGED_A_BYTES = _pattern(b"taomni-browser-changed-a-", 5, 16)
CHANGED_B_BYTES = _pattern(b"taomni-browser-changed-b-", 5, 16)
SLOW_DOWNLOAD_BYTES = _pattern(b"taomni-browser-slow-download-", 10, 16)
SLOW_CHANGED_BYTES = _pattern(b"taomni-browser-slow-changed-b-", 10, 16)
HTML_DOWNLOAD_BYTES = (
    b'<!doctype html><html><head><meta charset="utf-8"><title>Browser QA Downloaded HTML</title>'
    b'</head><body><h1 data-testid="browser-site-downloaded-html">Downloaded HTML Document</h1>'
    b"<p>User-requested HTML download fixture.</p></body></html>\n"
)

LOGIN_ATTACHMENT_NAME = "browser-qa-login.bin"
LOGIN_PAGE_HTML = (
    b'<!doctype html><html><head><meta charset="utf-8"><title>Browser QA Login</title>'
    b"<style>body{font:16px sans-serif;margin:24px}</style></head>"
    b'<body data-testid="browser-site-login-page"><h1>Sign in required</h1>'
    b"<p>This controlled account session is not valid for the requested download.</p>"
    b"</body></html>\n"
)

DOWNLOAD_NAME = "browser-qa.bin"
AUTH_NAME = "browser-qa-auth.bin"
ONETIME_NAME = "browser-qa-onetime.bin"
POST_NAME = "browser-qa-post.bin"
NOLENGTH_NAME = "browser-qa-nolength.bin"
CHANGED_NAME = "browser-qa-changed.bin"
SLOW_NAME = "browser-qa-slow.bin"
HTML_NAME = "browser-qa.html"
RANGE_NAME = "browser-qa-range.bin"

ETAG_PUBLIC = '"browser-qa-v1"'
ETAG_AUTH = '"browser-qa-auth-v1"'
ETAG_ONETIME = '"browser-qa-onetime-v1"'
ETAG_POST = '"browser-qa-post-v1"'
ETAG_CHANGED_A = '"browser-qa-changed-v1"'
ETAG_CHANGED_B = '"browser-qa-changed-v2"'
ETAG_HTML = '"browser-qa-html-v1"'
ETAG_SLOW = '"browser-qa-slow-v1"'
ETAG_SLOW_CHANGED_A = '"browser-qa-slow-v1"'
ETAG_SLOW_CHANGED_B = '"browser-qa-slow-v2"'
ETAG_RANGE = '"browser-qa-v1"'
LAST_MODIFIED = "Wed, 01 Jan 2025 00:00:00 GMT"

TARGET_WIDTH = 240
TARGET_HEIGHT = 36
# Fixed CSS px rectangles: left, top.  The fixture manifest exposes the center
# points so native real OS clicks never depend on remote DOM or testids.
TARGET_RECTS: dict[str, dict[str, tuple[int, int]]] = {
    "/": {
        "a": (16, 66),
        "b": (16, 110),
        "download": (16, 154),
        "popup": (16, 198),
        "external": (16, 242),
    },
    "/downloads": {
        "public-download": (16, 66),
        "auth-download": (16, 110),
        "login-redirect": (276, 330),
        "nolength": (16, 198),
        "changed": (16, 242),
        "html": (16, 286),
        "slow": (16, 330),
        "range": (16, 374),
        "onetime-page": (276, 66),
        "export-page": (276, 110),
        "nolength-slow": (276, 154),
        "slow-changed": (276, 198),
        "range-416": (276, 242),
        "range-ignore": (276, 286),
    },
    "/new-window": {
        "same": (16, 66), "blank": (16, 110), "post": (16, 154), "timer": (16, 198),
        "script": (16, 242), "form": (16, 286), "external": (276, 66),
        "protocol-direct": (276, 110), "protocol-compound": (276, 154),
    },
    "/download-account": {"download-sign-in": (16, 66)},
    "/site-choice": {"notification-choice": (16,66)},
    "/credential-navigation": {"credential-link": (16, 66)},
    "/one-time": {"onetime-download": (16, 66)},
    "/export": {"post-export": (16, 66)},
    "/guard": {"guard-input": (16, 242)},
    "/form": {"form-input": (16, 66), "post-submit": (16, 242)},
}


def click_targets() -> dict[str, dict[str, dict[str, int]]]:
    result: dict[str, dict[str, dict[str, int]]] = {}
    for page, targets in TARGET_RECTS.items():
        result[page] = {}
        for name, (left, top) in targets.items():
            result[page][name] = {
                "left": left, "top": top, "width": TARGET_WIDTH, "height": TARGET_HEIGHT,
                "x": left + TARGET_WIDTH // 2, "y": top + TARGET_HEIGHT // 2,
            }
    return result


PAGES: dict[str, tuple[str, str, str]] = {
    "/": ("Browser QA Home", "Browser QA Home", "browser-site-home"),
    "/interactions": ("Native Page Controls", "Native Page Controls", "browser-native-fixture"),
    "/site-choice": ("Site Choice", "Site Choice", "browser-site-choice"),
    "/new-window": ("Source Window", "Source Window", "browser-site-window"),
    "/new-timer": ("Timed Window", "Timer", "browser-site-timer"),
    "/credential-navigation": ("Navigation Policy Probe", "Navigation Policy Probe", "browser-site-credential-probe"),
    "/frame": ("Frame Host", "Frame Host", "browser-site-frame"),
    "/frame-child": ("Frame Child", "Frame Child", "browser-site-frame-child"),
    "/new-script": ("Authorizing", "Opener", "browser-site-script"),
    "/same-page": ("Same Page", "Same Page", "browser-site-same"),
    "/new-destination": ("Checking destination", "Destination", "browser-site-destination"),
    "/a": ("Page A", "Page A", "browser-site-page-a"),
    "/b": ("Page B", "Page B", "browser-site-page-b"),
    "/docs": ("Docs", "Docs", "browser-site-docs"),
    "/form": ("Form Page", "Form Page", "browser-site-form"),
    "/popup": ("Popup Page", "Popup Page", "browser-site-popup"),
    "/isolation": ("Isolation Probe", "Isolation Probe", "browser-site-isolation"),
    "/error": ("Server Error", "Server Error Page", "browser-site-error"),
    "/title-late": ("Lazy Title", "Late Title", "browser-site-title"),
    "/history": ("History Page", "History Step 1", "browser-site-history"),
    "/history/step2": ("History Page", "History Step 2", "browser-site-history"),
    "/cookies": ("Cookie Page", "Cookie Page", "browser-site-cookies"),
    "/permissions": ("Permissions Blocked", "Permissions Blocked", "browser-site-permissions"),
    "/download-account": ("Download Account", "Download Account", "browser-site-download-account"),
    "/downloads": ("Browser QA Downloads", "Browser QA Downloads", "browser-site-downloads"),
    "/one-time": ("One-Time Download", "One-Time Download", "browser-site-onetime"),
    "/export": ("Export Page", "POST Export", "browser-site-export"),
    "/probe-page": ("Probe Page", "Network Probe", "browser-site-probe"),
    "/guard": ("Guarded Form", "Guarded Form", "browser-site-guard"),
    "/one": ("Site One", "Site One", "browser-site-one"),
    "/two": ("Site Two", "Site Two", "browser-site-two"),
    "/three": ("Site Three", "Site Three", "browser-site-three"),
    "/login": ("Browser QA Login", "Sign in required", "browser-site-login-page"),
    "/one-time/download": ("One-Time Download", "One-Time Download", "browser-site-onetime"),
    "/export/download": ("Export Page", "POST Export", "browser-site-export"),
}

STYLE = (
    "html,body{margin:0;padding:0;font:16px sans-serif;background:#fff;color:#111}"
    "h1{position:fixed;left:16px;top:16px;margin:0;font-size:20px}"
    "[data-click]{position:fixed;display:flex;align-items:center;justify-content:center;"
    "width:240px;height:36px;box-sizing:border-box;border:1px solid #888;border-radius:4px;"
    "background:#eee;color:#111;text-decoration:none;font:14px sans-serif;cursor:pointer}"
    "input[data-click]{background:#fff;padding:0 8px;cursor:text}"
)


def _rect_css(page: str) -> str:
    return "".join(
        f'[data-testid="{testid}"]{{left:{left}px;top:{top}px}}'
        for testid, (left, top) in _page_rects(page).items()
    )


def _page_rects(page: str) -> dict[str, tuple[int, int]]:
    if page in ("/", "/downloads"):
        mapping = {
            "/": {
                "browser-site-link-a": "a", "browser-site-link-b": "b",
                "browser-site-link-download": "download", "browser-site-link-popup": "popup",
                "browser-site-link-external": "external",
            },
            "/downloads": {
                "browser-site-link-download": "public-download",
                "browser-site-link-auth-download": "auth-download",
                "browser-site-link-login-redirect": "login-redirect",
                "browser-site-link-nolength": "nolength",
                "browser-site-link-changed": "changed",
                "browser-site-link-html": "html",
                "browser-site-link-slow": "slow",
                "browser-site-link-range": "range",
                "browser-site-link-onetime-page": "onetime-page",
                "browser-site-link-export-page": "export-page",
                "browser-site-link-nolength-slow": "nolength-slow",
                "browser-site-link-slow-changed": "slow-changed",
                "browser-site-link-range-416": "range-416",
                "browser-site-link-range-ignore": "range-ignore",
            },
        }[page]
        return {testid: TARGET_RECTS[page][name] for testid, name in mapping.items()}
    if page in ("/new-window", "/credential-navigation","/site-choice", "/download-account"):
        return TARGET_RECTS[page]
    if page == "/one-time":
        return {"browser-site-link-onetime": TARGET_RECTS["/one-time"]["onetime-download"]}
    if page == "/export":
        return {"browser-site-post-export": TARGET_RECTS["/export"]["post-export"]}
    if page == "/guard":
        return {"browser-site-guard-input": TARGET_RECTS["/guard"]["guard-input"]}
    if page == "/form":
        return {
            "browser-site-form-input": TARGET_RECTS["/form"]["form-input"],
            "browser-site-form-submit": TARGET_RECTS["/form"]["post-submit"],
        }
    return {}


def _attr(name: str, value: str) -> str:
    return f'{name}="{value}"'


# Stable, case-free DOM IDs for the static links the native fixtures actually
# author. WebKitGTK Collection attributes are case-insensitive; use two digit
# groups so an engine AX object ID or differently cased HTML ID cannot match.
# Keep existing numbers stable. A non-link or an unknown control has no marker.
_STATIC_LINK_NAMES = (
    "browser-site-link-a", "browser-site-link-b", "browser-site-link-download",
    "browser-site-link-popup", "browser-site-link-external", "browser-site-link-auth-download",
    "browser-site-link-login-redirect", "browser-site-link-nolength", "browser-site-link-changed",
    "browser-site-link-html", "browser-site-link-slow", "browser-site-link-range",
    "browser-site-link-onetime-page", "browser-site-link-export-page", "browser-site-link-nolength-slow",
    "browser-site-link-slow-changed", "browser-site-link-range-416", "browser-site-link-range-ignore",
    "same", "blank", "external", "protocol-direct", "protocol-compound", "download-sign-in", "browser-site-link-onetime",
)
_STATIC_LINK_IDS = {name: f"671-{i:02d}" for i, name in enumerate(_STATIC_LINK_NAMES, 1)}


def native_anchor_id(page: str, target: str) -> str | None:
    """Only static links owned by this fixture expose an OS accessibility ID."""
    if page not in ("/", "/downloads", "/one-time", "/download-account") and not (
        page == "/new-window" and target in {"same", "blank", "external", "protocol-direct", "protocol-compound"}
    ):
        return None
    position = TARGET_RECTS.get(page, {}).get(target)
    matches = [key for key, rect in _page_rects(page).items() if rect == position]
    return _STATIC_LINK_IDS.get(matches[0]) if len(matches) == 1 else None


def _anchor(testid: str, href: str, label: str, *, download: bool = False, blank: bool = False) -> str:
    marker = _STATIC_LINK_IDS.get(testid, f"qa-fixture-link-{testid}")
    attrs = [f'id="{marker}"', f'data-testid="{testid}"', f'href="{href}"', "data-click"]
    if download:
        attrs.append("download")
    if blank:
        attrs.append('target="_blank"')
    return f'<a {" ".join(attrs)}>{label}</a>'


def _icon(name: str) -> str:
    return f'<img data-testid="browser-site-icon-{name}" src="/icons/{name}.png" width="16" height="16" alt="">'


def home_page(page_path: str, origin: str, nonce: str) -> str:
    title, heading, testid = PAGES[page_path]
    if page_path == "/":
        links = (
            _anchor("browser-site-link-a", "/a", "Page A")
            + _anchor("browser-site-link-b", "/b", "Page B")
            + _anchor("browser-site-link-download", "/download", "Download file", download=True)
            + _anchor("browser-site-link-popup", "/b", "Open B in new tab", blank=True)
            + _anchor("browser-site-link-external", "https://qa-external.invalid/EXT", "External")
        )
    else:
        links = (
            _anchor("browser-site-link-download", "/download", "Public download")
            + _anchor("browser-site-link-auth-download", "/auth/download", "Authenticated download", download=True)
            + _anchor("browser-site-link-login-redirect", "/download/login-redirect", "Login-redirect download", download=True)
            + _anchor("browser-site-link-nolength", "/download/no-length", "Unknown-length download", download=True)
            + _anchor("browser-site-link-changed", "/download/changing", "Changing-validator download", download=True)
            + _anchor("browser-site-link-html", "/download/html", "HTML download", download=True)
            + _anchor("browser-site-link-slow", "/download/slow?chunks=40&delay_ms=200", "Slow download", download=True)
            + _anchor("browser-site-link-range", "/download/range", "Range download", download=True)
            + _anchor("browser-site-link-onetime-page", "/one-time", "One-time download page")
            + _anchor("browser-site-link-export-page", "/export", "POST export page")
            + _anchor("browser-site-link-nolength-slow", "/download/no-length?chunks=40&delay_ms=200", "Slow unknown-length download", download=True)
            + _anchor("browser-site-link-slow-changed", "/download/slow-changed?chunks=36&delay_ms=150", "Changed-validator slow download", download=True)
            + _anchor("browser-site-link-range-416", "/download/range?mode=416", "Range 416 download", download=True)
            + _anchor("browser-site-link-range-ignore", "/download/range?mode=ignore-range", "Ignored-range download", download=True)
        )
    return (
        f'<!doctype html><html><head><meta charset="utf-8"><title>{title}</title>'
        f"<style>{STYLE}{_rect_css(page_path)}</style></head>"
        f'<body data-testid="{testid}"><h1 data-testid="browser-site-heading">{heading}</h1>{links}'
        f'<div data-testid="browser-site-isolation-result"></div><div data-testid="browser-site-permissions-result"></div>'
        f"<script>window.__BROWSER_QA_NONCE={json.dumps(nonce)};</script></body></html>"
    )


def downloads_page(origin: str, nonce: str) -> str:
    return home_page("/downloads", origin, nonce)


def one_time_page(origin: str, token: str) -> str:
    title, heading, testid = PAGES["/one-time"]
    link = _anchor("browser-site-link-onetime", f"/one-time/download?token={token}", "Download once", download=True)
    return (
        f'<!doctype html><html><head><meta charset="utf-8"><title>{title}</title>'
        f"<style>{STYLE}{_rect_css('/one-time')}</style></head>"
        f'<body data-testid="{testid}"><h1 data-testid="browser-site-heading">{heading}</h1>{link}'
        f'<p style="position:fixed;left:16px;top:120px">Each link token is accepted once.</p></body></html>'
    )


def export_page(origin: str) -> str:
    title, heading, testid = PAGES["/export"]
    return (
        f'<!doctype html><html><head><meta charset="utf-8"><title>{title}</title>'
        f"<style>{STYLE}{_rect_css('/export')}</style></head>"
        f'<body data-testid="{testid}"><h1 data-testid="browser-site-heading">{heading}</h1>'
        f'<form method="post" action="/export/download">'
        f'<button type="submit" data-testid="browser-site-post-export" data-click>Export via POST</button>'
        f"</form></body></html>"
    )


def probe_page(origin: str, nonce: str) -> str:
    title, heading, testid = PAGES["/probe-page"]
    script = r"""
;(() => {
  const params = new URLSearchParams(location.search);
  const tag = params.get('tag') || 'alpha';
  const q = (kind, extra) => '/probe?tag=' + encodeURIComponent(tag) + '&kind=' + kind + (extra || '');
  let seq = 0;
  const ping = () => {
    seq += 1;
    fetch(q('fetch', '&seq=' + seq), {cache: 'no-store'}).then(r => r.text()).catch(() => {});
  };
  ping();
  setInterval(ping, 250);
  (async () => {
    try {
      const response = await fetch('/stream?tag=' + encodeURIComponent(tag), {cache: 'no-store'});
      const reader = response.body && response.body.getReader ? response.body.getReader() : null;
      if (reader) { while (!(await reader.read()).done) {} }
      else { await response.text(); }
    } catch (_) {}
  })();
  try {
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(proto + '//' + location.host + '/ws?tag=' + encodeURIComponent(tag));
    ws.addEventListener('open', () => { try { ws.send('ready:' + tag); } catch (_) {} });
    ws.addEventListener('message', () => {});
    ws.addEventListener('error', () => {});
  } catch (_) {}
})();
"""
    return (
        f'<!doctype html><html><head><meta charset="utf-8"><title>{title}</title>'
        f'<style>{STYLE}</style></head><body data-testid="{testid}" data-tag="pending">'
        f'<h1 data-testid="browser-site-heading">{heading}</h1>'
        f'<p style="position:fixed;left:16px;top:64px">Periodic fetch, long stream and WebSocket probe.</p>'
        f"<script>window.__BROWSER_QA_NONCE={json.dumps(nonce)};{script}</script></body></html>"
    )


def simple_page(path: str, nonce: str, *, upgrade: bool = False) -> str:
    title, heading, testid = PAGES[path]
    icon = path.lstrip("/")
    storage = ""
    if upgrade and path in ("/one", "/three"):
        from .browser_upgrade_linux import storage_script
        storage = storage_script(path, nonce)
    return (
        f'<!doctype html><html><head><meta charset="utf-8"><title>{title}</title>'
        f'<style>{STYLE}</style></head><body data-testid="{testid}" data-nonce="{nonce}">'
        f'<h1 data-testid="browser-site-heading">{heading}</h1>{_icon(icon)}'
        f'<p style="position:fixed;left:16px;top:90px">Controlled page {path}.</p>{storage}</body></html>'
    )


def page(path: str, origin: str, nonce: str) -> str:
    """Serve a controlled origin page; unknown paths get the generic page."""
    route = urlsplit(path).path
    if route == "/download-account":
        # A real first-party 200 document must predate the unchanged sign-in
        # redirect. No scripted navigation, injected cookie or external target.
        link = _anchor("download-sign-in", "/login?set=1&amp;next=/downloads", "Sign in for downloads")
        return (f'<!doctype html><meta charset="utf-8"><title>Download Account</title>'
                f'<style>{STYLE}{_rect_css(route)}</style><body data-testid="browser-site-download-account">'
                f'<h1>Download Account</h1>{link}</body>')
    if route == "/interactions":
        from .browser_interactions import page as interaction_page
        return interaction_page()
    if route in ("/", "/downloads"):
        return home_page(route, origin, nonce)
    if route == "/one-time":
        return one_time_page(origin, "placeholder")
    if route == "/export":
        return export_page(origin)
    if route == "/probe-page":
        return probe_page(origin, nonce)
    if route in ("/one", "/two", "/three"):
        return simple_page(route, nonce)
    if route in PAGES:
        title, heading, testid = PAGES[route]
        anchors = ""
        script = ""
        extra = ""
        if route == "/new-window":
            anchors = (
                _anchor("same", "/same-page", "Navigate here")
                + _anchor("blank", "new-destination?order=1&next=2#part", "New tab", blank=True)
                + _anchor("external", "mailto:qa@example.invalid", "Email", blank=True)
                + _anchor("protocol-direct", "mailto:qa@example.invalid", "Desktop mail")
                + _anchor("protocol-compound", "mailto:qa@example.invalid?subject=private-fixture", "Mail with subject")
            )
            extra = (
                '<form action="/new-post" method="post" target="_blank">'
                '<input type="hidden" name="intent" value="confirm">'
                '<button data-click data-testid="post">POST</button></form>'
                '<button data-click data-testid="timer" id="timer">Timer</button>'
                '<button data-click data-testid="script" id="script">Opener</button>'
                '<form action="/new-form" method="get" target="named">'
                '<button data-click data-testid="form">Named form</button></form>'
            )
            script = (
                "document.cookie='qa_window=shared; path=/; SameSite=Lax';"
                # WebView2 can suspend the opener while the host is deciding.
                "document.querySelector('[data-testid=protocol-direct]').addEventListener('click',()=>{fetch('/protocol-direct-attempt',{cache:'no-store'}).catch(()=>{});});"
                "document.getElementById('timer').onclick=()=>setTimeout(async()=>{"
                "await fetch('/timer-attempt',{cache:'no-store'});window.open('/new-timer','_blank');},6000);"
                "window.addEventListener('message',e=>{if(e.origin===location.origin && e.data==='authorized')"
                "document.title='Authorized Source';});"
                "document.getElementById('script').onclick=()=>{"
                "window.open('/new-script','named');fetch('/script-attempt',{cache:'no-store'});};"
            )
        elif route == "/new-script":
            script = (
                "if(window.opener && !window.ipc && !window.__TAURI_INTERNALS__){"
                "window.opener.postMessage('authorized',location.origin);"
                "setTimeout(()=>window.close(),500);}"
            )
        elif route == "/new-destination":
            script = (
                "const ok=!window.opener && location.hash==='#part' && location.search==='?order=1&next=2'"
                " && document.cookie.split('; ').includes('qa_window=shared')"
                " && !window.__TAURI_INTERNALS__ && !window.ipc;"
                "document.title=ok?'New Destination':'Isolation or URL mismatch';"
            )
        elif route == "/credential-navigation":
            parts = urlsplit(origin)
            anchors = _anchor(
                "credential-link",
                f"{parts.scheme}://qa-test:qa-test@{parts.netloc}/credential-target",
                "Blocked userinfo link",
            )
        elif route == "/frame":
            srcdoc = (
                "<!doctype html><title>Frame srcdoc</title>"
                "<script>fetch('/frame-report?kind=srcdoc',{cache:'no-store'}).catch(()=>{});</script>"
            )
            extra = (
                '<iframe data-testid="browser-site-frame-http" src="/frame-child" '
                'style="position:fixed;left:16px;top:120px;width:180px;height:90px"></iframe>'
                '<iframe data-testid="browser-site-frame-blank" src="about:blank" '
                'style="position:fixed;left:16px;top:220px;width:180px;height:90px"></iframe>'
                '<iframe data-testid="browser-site-frame-srcdoc" '
                'srcdoc="' + srcdoc.replace('"', '&quot;') + '" '
                'style="position:fixed;left:16px;top:320px;width:180px;height:90px"></iframe>'
            )
        elif route == "/a":
            anchors = _anchor("browser-site-link-b", "/b", "Go to B")
        elif route == "/b":
            anchors = _anchor("browser-site-link-a", "/a", "Go to A")
        elif route == "/title-late":
            script = "setTimeout(()=>{document.title='Late Title'},450);"
        elif route == "/history":
            script = (
                "setTimeout(()=>{history.pushState({step:2},'', '/history/step2');"
                "document.querySelector('[data-testid=browser-site-heading]').textContent='History Step 2';},200);"
            )
        elif route == "/popup":
            script = "setTimeout(()=>window.open('/b','_blank'),300);"
        elif route == "/isolation":
            script = (
                ";(async()=>{const checks={tauri:typeof window.__TAURI_INTERNALS__!=='undefined',"
                "ipc:typeof window.ipc!=='undefined',"
                "parent:(()=>{if(parent===window)return false;try{return parent.document.title!==undefined}catch(_){return false}})()};"
                "const ok=!checks.tauri&&!checks.ipc&&!checks.parent;"
                "document.title=ok?'Isolation OK':'Isolation Failed';"
                "document.querySelector('[data-testid=browser-site-isolation-result]').textContent=JSON.stringify(checks);"
                "try{await fetch('/isolation-report?nonce='+encodeURIComponent(" + json.dumps(nonce) + ")+'&ok='+ok)}catch(_){}})();"
            )
        elif route == "/site-choice":
            extra = '<button data-testid="notification-choice" data-click>Ask for notification permission</button>'
            script = ";document.querySelector('[data-testid=notification-choice]').onclick=async()=>{try{document.title='Notification '+await Notification.requestPermission()}catch{document.title='Notification unavailable'}};"
        elif route == "/permissions":
            script = (
                ";(async()=>{let geo='unsupported',media='unsupported';"
                "if(navigator.geolocation){geo=await new Promise(r=>{const t=setTimeout(()=>r('timeout'),1800);"
                "navigator.geolocation.getCurrentPosition(()=>{clearTimeout(t);r('allowed')},()=>{clearTimeout(t);r('denied')},{timeout:1500})})}"
                "if(navigator.mediaDevices&&navigator.mediaDevices.getUserMedia){try{const s=await navigator.mediaDevices.getUserMedia({audio:true});"
                "s.getTracks().forEach(t=>t.stop());media='allowed'}catch(_){media='denied'}}"
                "document.title='Permissions Blocked';"
                "document.querySelector('[data-testid=\"browser-site-permissions-result\"]').textContent='geo='+geo+' media='+media;"
                "try{await fetch('/permission-report?nonce='+encodeURIComponent(" + json.dumps(nonce) + ")+'&geo='+geo+'&media='+media)}catch(_){}})();"
            )
        elif route == "/guard":
            extra = (
                '<input data-testid="browser-site-guard-input" data-click type="text" '
                'aria-label="Guarded draft" autocomplete="off">'
            )
            script = (
                ";(() => {"
                "const input=document.querySelector('[data-testid=browser-site-guard-input]');"
                "if(!input)return;"
                "const nonce=" + json.dumps(nonce) + ";"
                "let armed=false;"
                "const report=(event,extra)=>fetch('/guard-report?event='+event+'&nonce='+encodeURIComponent(nonce)+(extra||''),{cache:'no-store'}).catch(()=>{});"
                "const arm=()=>{if(armed)return;armed=true;window.__QA_GUARD_ARMED=true;report('armed');"
                "window.addEventListener('beforeunload',function(event){event.preventDefault();event.returnValue='';});};"
                "input.addEventListener('input',()=>{arm();report('input','&value='+encodeURIComponent(input.value));});"
                "input.addEventListener('focus',()=>report('focus'));"
                "input.addEventListener('blur',()=>report('blur'));"
                "})();"
            )
        elif route == "/form":
            extra = (
                '<form method="post" action="http://127.0.0.1:1/browser-post-fail">'
                '<input data-testid="browser-site-form-input" data-click type="text" name="draft" '
                'aria-label="Form draft" autocomplete="off">'
                '<button data-testid="browser-site-form-submit" data-click type="submit">Submit via POST</button>'
                "</form>"
            )
        elif route == "/cookies":
            script = (
                "document.cookie='browser_qa_cookie=" + nonce + "; path=/; max-age=3600';"
                "fetch('/cookie-report?nonce='+encodeURIComponent(" + json.dumps(nonce) + ")+'&cookie='+encodeURIComponent(document.cookie.includes('browser_qa_cookie')?'present':'absent')).catch(()=>{});"
            )
        if route == "/search":
            query = parse_qs(urlsplit(path).query).get("q", [""])[0]
            title, heading, testid = "Search Result", "Search Result", "browser-site-search"
            extra = f'<p data-testid="browser-site-search-echo">{query}</p>'
        return (
            f'<!doctype html><html><head><meta charset="utf-8"><title>{title}</title>'
            f"<style>{STYLE}{_rect_css(route)}</style></head>"
            f'<body data-testid="{testid}"><h1 data-testid="browser-site-heading">{heading}</h1>'
            f'{anchors}{extra}<div data-testid="browser-site-isolation-result"></div>'
            f'<div data-testid="browser-site-permissions-result"></div>'
            f"<script>window.__BROWSER_QA_NONCE={json.dumps(nonce)};{script}</script></body></html>"
        )
    return (
        f'<!doctype html><html><head><meta charset="utf-8"><title>Browser QA</title></head>'
        f'<body data-testid="browser-site-generic"><h1 data-testid="browser-site-heading">Browser QA</h1>'
        f'<script>window.__BROWSER_QA_NONCE={json.dumps(nonce)};</script></body></html>'
    )


PAYLOAD_META = {
    "download": {"name": DOWNLOAD_NAME, "size": len(DOWNLOAD_BYTES), "sha256": _sha(DOWNLOAD_BYTES)},
    "auth": {"name": AUTH_NAME, "size": len(AUTH_DOWNLOAD_BYTES), "sha256": _sha(AUTH_DOWNLOAD_BYTES)},
    "onetime": {"name": ONETIME_NAME, "size": len(ONETIME_DOWNLOAD_BYTES), "sha256": _sha(ONETIME_DOWNLOAD_BYTES)},
    "post": {"name": POST_NAME, "size": len(POST_EXPORT_BYTES), "sha256": _sha(POST_EXPORT_BYTES)},
    "nolength": {"name": NOLENGTH_NAME, "size": len(NOLENGTH_BYTES), "sha256": _sha(NOLENGTH_BYTES)},
    "changed_a": {"name": CHANGED_NAME, "size": len(CHANGED_A_BYTES), "sha256": _sha(CHANGED_A_BYTES)},
    "changed_b": {"name": CHANGED_NAME, "size": len(CHANGED_B_BYTES), "sha256": _sha(CHANGED_B_BYTES)},
    "html": {"name": HTML_NAME, "size": len(HTML_DOWNLOAD_BYTES), "sha256": _sha(HTML_DOWNLOAD_BYTES)},
    "slow": {"name": SLOW_NAME, "size": len(SLOW_DOWNLOAD_BYTES), "sha256": _sha(SLOW_DOWNLOAD_BYTES)},
    "slow_changed_b": {"name": SLOW_NAME, "size": len(SLOW_CHANGED_BYTES), "sha256": _sha(SLOW_CHANGED_BYTES)},
    "range": {"name": RANGE_NAME, "size": len(DOWNLOAD_BYTES), "sha256": _sha(DOWNLOAD_BYTES)},
    "login_page": {"name": LOGIN_ATTACHMENT_NAME, "size": len(LOGIN_PAGE_HTML), "sha256": _sha(LOGIN_PAGE_HTML)},
}

__all__ = [
    "AUTH_DOWNLOAD_BYTES", "AUTH_NAME", "CHANGED_A_BYTES", "CHANGED_B_BYTES", "CHANGED_NAME",
    "DOWNLOAD_BYTES", "DOWNLOAD_NAME", "ETAG_AUTH", "ETAG_CHANGED_A", "ETAG_CHANGED_B", "ETAG_HTML",
    "ETAG_ONETIME", "ETAG_POST", "ETAG_PUBLIC", "ETAG_RANGE", "ETAG_SLOW", "ETAG_SLOW_CHANGED_A",
    "ETAG_SLOW_CHANGED_B", "HTML_DOWNLOAD_BYTES", "HTML_NAME", "LAST_MODIFIED", "LOGIN_ATTACHMENT_NAME", "LOGIN_PAGE_HTML",
    "NOLENGTH_BYTES", "NOLENGTH_NAME", "ONETIME_DOWNLOAD_BYTES", "ONETIME_NAME", "PAGES",
    "PAYLOAD_META", "PNG", "POST_EXPORT_BYTES", "POST_NAME", "RANGE_NAME", "SLOW_CHANGED_BYTES",
    "SLOW_DOWNLOAD_BYTES", "SLOW_NAME", "TARGET_HEIGHT", "TARGET_RECTS", "TARGET_WIDTH",
    "click_targets", "downloads_page", "export_page", "home_page", "one_time_page", "page",
    "probe_page", "simple_page",
]
