"""Optional noncredential marker in the single isolated native store trial.

A server-issued HttpOnly cookie remains the sole evidence for cookie
persistence. This separate synthetic key only differentiates a returned
fixture origin's ordinary storage from a cookie-specific regression. Never
enumerate keys, read other site data, send another request, or authenticate
with this marker. Unobserved/unavailable is a valid diagnostic result.
"""
from html import escape
import re
from uuid import uuid4


def trial_key():
    # Independent of the authentication values used by the controlled server.
    return "taomni.qa.store." + uuid4().hex


def markup(key, write=False):
    if key is None:
        return ""
    if not isinstance(key, str) or not re.fullmatch(r"taomni\.qa\.store\.[0-9a-f]{32}", key):
        raise ValueError("invalid synthetic storage observation")
    # The only value is a public constant. A matched marker cannot grant a
    # cookie, change the base title, select an identity or perform network I/O.
    store = "s.setItem(k,'1');" if write else ""
    return ("<script>(()=>{let r='unavailable';try{const s=window.localStorage,k='" + key + "';"
            + store + "r=s.getItem(k)==='1'?'present':'absent';}catch{}"
            "document.title+=' [QA fixture storage: '+r+']';})();</script>")


def set_page(key):
    return ('<!doctype html><html><head><meta charset="utf-8"><title>Cookies Set</title></head>'
            '<body data-testid="browser-site-cookies-set"><h1>Cookies Set</h1>'
            + markup(key, write=True) + '</body></html>').encode("utf-8")


def check_page(title, state, identity, key):
    return (f'<!doctype html><html><head><meta charset="utf-8"><title>{escape(title)}</title></head>'
            f'<body data-testid="browser-site-cookie-check" data-state="{escape(state, quote=True)}" '
            f'data-identity="{escape(identity, quote=True)}"><h1>{escape(title)}</h1><p>{escape(identity)}</p>'
            + markup(key) + '</body></html>').encode("utf-8")
