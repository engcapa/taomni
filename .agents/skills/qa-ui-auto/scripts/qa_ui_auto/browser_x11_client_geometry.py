"""Read the original, already-owned window's client rectangle. Never issue input."""
import os
import re
import subprocess

from .steps import StepError


def _xid(value):
    if not isinstance(value, str) or not re.fullmatch(r'(?:[1-9][0-9]{0,9}|0x[0-9a-fA-F]{1,8})', value):
        raise StepError("browser_site_click: original X11 client ID is invalid")
    number = int(value, 16 if value.startswith('0x') else 10)
    if not 0 < number <= 0xffffffff:
        raise StepError("browser_site_click: original X11 client ID is invalid")
    return number


def parse(window_id, reply):
    number = _xid(window_id)
    if not isinstance(reply, bytes) or not 1 <= len(reply) <= 16384:
        raise StepError("browser_site_click: original X11 client geometry unavailable")
    # xwininfo also prints the title; neither include it in errors/receipts nor
    # derive a window ID from it. Only the first header may identify the client.
    first = reply.lstrip(b'\r\n').split(b'\n', 1)[0]
    header = re.match(rb'^xwininfo: Window id: (0x[0-9a-fA-F]+)(?:[ \t]|$)', first)
    if not header or int(header[1], 16) != number:
        raise StepError("browser_site_click: original X11 client changed")

    def field(name):
        values = re.findall(rb'^  ' + name + rb':[ \t]*([^\r\n]+?)[ \t]*\r?$', reply, re.M)
        if len(values) != 1:
            raise StepError("browser_site_click: missing or ambiguous X11 client geometry")
        return values[0]

    if field(b'Class') != b'InputOutput' or field(b'Map State') != b'IsViewable':
        raise StepError("browser_site_click: original X11 client is not viewable")
    raw = [field(k) for k in (b'Absolute upper-left X', b'Absolute upper-left Y',
                               b'Width', b'Height', b'Border width')]
    if any(not re.fullmatch(rb'-?[0-9]{1,6}', v) for v in raw):
        raise StepError("browser_site_click: malformed X11 client geometry")
    x, y, width, height, border = map(int, raw)
    if not (1 <= width <= 65535 and 1 <= height <= 65535 and 0 <= border <= 65535
            and -131070 <= x <= 131070 and -131070 <= y <= 131070):
        raise StepError("browser_site_click: invalid X11 client bounds")
    # X.Org xwininfo translates (-border, -border) from this XID to root.
    # Return the drawable's (0, 0), not its outer border or parent-relative offset.
    return {"x": x+border, "y": y+border, "width": width, "height": height}


def read(window_id):
    argument = hex(_xid(window_id))
    try:
        result = subprocess.run(['xwininfo', '-id', argument, '-stats'], capture_output=True,
                                env={**os.environ, 'LC_ALL': 'C'}, timeout=3, check=False)
    except (OSError, subprocess.TimeoutExpired):
        raise StepError("browser_site_click: original X11 client geometry unavailable") from None
    if result.returncode:
        raise StepError("browser_site_click: original X11 client geometry unavailable")
    return parse(window_id, result.stdout)


def require_same(expected, current):
    if expected != current:
        raise StepError("browser_site_click: original X11 client moved; no click sent")
