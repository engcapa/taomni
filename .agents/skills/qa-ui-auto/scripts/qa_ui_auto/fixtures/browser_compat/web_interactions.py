"""Ordinary-site prompts, OS file selection and browser-owned locations."""
from __future__ import annotations

import base64
import json
import os
from pathlib import Path
import platform
import secrets
import time
from types import SimpleNamespace

from . import recovery
from .desktop import painted
from .desktop_input import Input
from .lab import Lab
from .monitor import alive, classify, discover, sample, until
from .package import check, obj

TASKS = {21: "dialogs", 22: "auth", 23: "upload", 24: "address"}
PLANS = {
    21: ("!click-link", "dialog-results", "original-intact", "before-close", "closed"),
    22: ("!click-link", "challenge", "authenticated", "before-close", "closed"),
    23: ("!cancel-upload", "cancelled", "!choose-upload", "uploaded", "before-close", "closed"),
    24: ("!click-link", "full-address", "bookmarked", "unbookmarked", "!click-popup", "child",
         "original-intact", "before-close", "closed"),
}
TEMPLATE = Path(__file__).with_name("web_interactions.html")
USER = "visitor"
PASSWORD = "survey-lab"
AUTH = "Basic " + base64.b64encode(f"{USER}:{PASSWORD}".encode()).decode()


def plan(number):
    check(number in PLANS, "Invalid website-interaction scenario")
    return ("opening", *PLANS[number], "receipts", "stopped")


def prepare(case):
    key = TASKS[case.number]
    lab = Lab(case, secure=False, paths=(key,))
    Input(case)
    case.task = key
    case.first_url = case.owner.values["compat_" + key]
    case.owner.values["compat_website"] = case.first_url
    case.origin = case.first_url.rsplit("/", 2)[0]
    case.owner.values["compat_web_origin"] = case.origin
    case.logged_in = False
    case.uploaded = False
    if key == "upload":
        case.upload = case.case_dir / "survey.txt"
        case.content = ("Station " + secrets.token_hex(16)).encode()
        with case.upload.open("xb") as stream:
            stream.write(case.content)
    if key == "address":
        case.updated = case.first_url + "?station=east#bridge"
        case.owner.values["compat_updated"] = case.updated
        case.child = lab.bind("map") + "?station=west#lake"
        case.owner.values["compat_map_detail"] = case.child
    if key == "auth":
        lab.bind("members")
        case.members = case.owner.values["compat_members"]

    async def serve(request, route):
        from aiohttp import web
        name = request.match_info["task"]
        check(route == "direct" and "Proxy-Authorization" not in request.headers,
              "Unexpected route or web credentials used for a proxy")
        if name == "submission" and key == "upload":
            check(request.method == "POST" and not case.uploaded and await request.read() == case.content,
                  "Only the exact file explicitly chosen in this case may be submitted")
            case.uploaded = True
            return web.Response(status=204)
        check(request.method == "GET", "Unexpected method at a controlled page")
        if name == "restricted" and key == "auth":
            if lab.count(name) == 1:
                check("Authorization" not in request.headers, "Unexpected preemptive login")
                return web.Response(status=401, headers={"WWW-Authenticate": 'Basic realm="Survey members"'})
            check(lab.count(name) == 2 and request.headers.get("Authorization") == AUTH,
                  "Expected precisely one response to the website challenge")
            case.logged_in = True
            return web.Response(status=302, headers={"Location": "members"})
        check(name == key or (name == "map" and key == "address") or
              (name == "members" and case.logged_in), "Unexpected window or unauthenticated access")
        check(request.query_string == ("station=west" if name == "map" else ""),
              "A generated location was fetched or changed by the wrong page")
        return web.Response(text=TEMPLATE.read_text(encoding="utf-8").replace("$TASK", name),
                            content_type="text/html", headers={"Cache-Control": "no-store"})

    lab.extensions.update({name: serve for name in (key, "submission", "restricted", "members", "map", "unsolicited")})


def check_address(ctx, expected):
    until(lambda: ctx.session.execute("""
        const field=document.querySelector('[data-testid=bv2-address]');
        return field && field.getClientRects().length ? field.value : null;
    """) == expected, "Address bar does not show the complete committed URL", 6)


def owner(case):
    check(discover(case.package) == (case.active.desktop, case.active.host)
          and case.lab.count(case.task, "direct") == case.lab.count(case.task) == 1
          and not case.lab.count("unsolicited") and not case.lab.seen(case.task, "failed"),
          "Wrong page, host, route, unsolicited popup or failed website check")
    case.lab.healthy()


def browser(case):
    from . import posix_metrics
    linux = platform.system() == "Linux"
    candidates = [p for p in case.active.children if alive(p)
                  and classify(posix_metrics.arguments(p) if linux else p.cmdline()) == "browser"]
    if linux:
        # The guard, PID 1 reaper and browser share the same executable
        # and all omit --type. Match the signed host census (PID 2).
        def is_browser(proc):
            status = Path("/proc", str(proc.pid), "status").read_text(encoding="ascii", errors="replace")
            line, = [row for row in status.splitlines() if row.startswith("NSpid:")]
            fields = line.split()[1:]
            return len(fields) >= 2 and fields[0] == str(proc.pid) and fields[-1] == "2"

        candidates = [p for p in candidates if is_browser(p)]
    check(len(candidates) == 1, "A unique verified browser process is required")
    return candidates[0]


def file_portal(proc):
    path = Path(proc.exe())
    if path not in (Path("/usr/libexec/xdg-desktop-portal-gtk"), Path("/usr/lib/xdg-desktop-portal-gtk")):
        return False
    image = path.stat()
    key = f"{image.st_dev}:{image.st_ino}:{image.st_ctime_ns}"
    entry = Path("/proc", str(proc.pid))
    return (key in os.getenv("TAOMNI_QA_BROWSER_FILE_PORTALS", "").split(",")
            and (entry / "exe").samefile(path) and proc.uids().real == os.getuid()
            and (entry / "ns/net").samefile("/proc/self/ns/net"))


def linux_picker(case, app, selection, before):
    # Linux CEF may select GTK directly or its desktop portal. Require a
    # new chooser window on the isolated seat and verify its actual PID.
    import psutil
    io = case.input
    def find():
        candidates = []
        for handle, pid, title in io.port.windows():
            if handle in before or title not in ("Open", "Open File", "Open Files", "Choose File", "File Upload"):
                continue
            proc = psutil.Process(pid)
            if proc == app or file_portal(proc):
                candidates.append((proc, title))
        check(len(candidates) <= 1, "Ambiguous upload picker")
        return candidates[0] if candidates else None
    proc, title = until(find, "No exact signed-browser or isolated OS portal picker", 15)
    window = io.select([proc], lambda value: value == title)
    if selection:
        io.key(window, "Control+l")
        io.ensure(window)
        io.port.deliver("xdotool", "type", "--clearmodifiers", "--delay", 5, "--", str(selection))
        time.sleep(.45)
    io.key(window, "Enter" if selection else "Escape")
    until(lambda: all(h != window.handle for h, _, _ in io.port.windows()), "The OS picker did not close", 8)


def choose(case, ctx, accept):
    from ...file_dialog import operate, validate
    app = browser(case)
    args = {"kind": "open", "title": "Open", "action": "choose" if accept else "cancel"}
    if accept:
        args["path"] = str(case.upload)
    path = validate(ctx, args)
    before = {h for h, _, _ in case.input.port.windows()}
    case.input.page(ctx, 90, 110)
    if platform.system() == "Linux":
        linux_picker(case, app, path, before)
    else:
        # Bind the standard native helper to the verified CEF image, not
        # to the shell or to a window inferred from its title alone.
        owned = SimpleNamespace(session=SimpleNamespace(application=app.exe()), case_dir=case.case_dir,
                                fixture_context=ctx.fixture_context)
        operate(owned, args, path)
    check(alive(app) and case.upload.read_bytes() == case.content, "Browser or selected file was replaced")
    return {"ownerVerified": True, "selected": accept}


def run(case, ctx, phase):
    lab = case.lab
    if phase == "opening":
        page = case.opened = painted(case, ctx, case.task)
        check_address(ctx, case.first_url)
        return {"page": page, **recovery.capture(case, ctx)}
    if phase == "stopped":
        return recovery.stopped(case)
    owner(case)
    if phase in ("click-link", "click-popup"):
        case.input.page(ctx, 90, 175 if phase == "click-popup" else 114)
        return {"nativeClick": True, "mount": case.opened["mount"]}
    if phase in ("cancel-upload", "choose-upload"):
        return choose(case, ctx, phase == "choose-upload")
    if phase in ("cancelled", "uploaded"):
        yes = phase == "uploaded"
        lab.wait("upload", "exact" if yes else "denied")
        check(lab.seen("upload", "denied") == 1 and lab.count("submission") == int(yes) and
              case.uploaded is yes and not lab.seen("upload", "failed"), "Incorrect upload result")
        return {"cancelled": True, "exactBytes": yes, "posts": int(yes)}
    if phase == "challenge":
        check(lab.count("restricted") == 1 and not case.logged_in and not lab.count("members"),
              "The prompt ran too late or reused credentials")
        return {"noPreemptiveAuth": True}
    if phase == "authenticated":
        page = painted(case, ctx, "members")
        check_address(ctx, case.members)
        check(case.logged_in and lab.count("restricted") == 2 and page["mount"] == case.opened["mount"],
              "Origin authentication changed browser or challenge count")
        return {"exactAuthentication": True, "page": page}
    if phase in ("dialog-results", "full-address"):
        lab.wait(case.task, "exact")
        check(lab.seen(case.task, "exact") == 1 and not lab.seen(case.task, "failed"), "Unexpected response")
        check_address(ctx, case.updated if case.number == 24 else case.first_url)
        return {"pageConfirmed": True, "sameDocument": True}
    if phase in ("bookmarked", "unbookmarked"):
        added = phase == "bookmarked"
        bookmarks = obj(case.package.preferences())["profile"]["identities"][0]["bookmarks"]
        check([b["url"] for b in bookmarks] == ([case.updated] if added else []),
              "Bookmark does not match the live path, query and fragment")
        if not added:
            files = recovery.state_files(case.package)
            check(json.loads(files[0])["profile"] == json.loads(case.files[0])["profile"]
                  and files[1] == case.files[1], "Removing the bookmark changed another setting or route")
            case.files = files
        return {"saved": added, "exact": True}
    if phase == "child":
        page = painted(case, ctx, "map", tabs=2, surfaces=2)
        check_address(ctx, case.child)
        check(lab.seen("address", "click") == 1 and not lab.seen("map", "failed")
              and page["mount"] != case.opened["mount"] and sample(case.package).roots == case.active.roots,
              "Expected one delayed, independently admitted tab with no opener")
        return {"page": page, "openerAbsent": True}
    if phase == "original-intact":
        page = painted(case, ctx, case.task)
        check_address(ctx, case.updated if case.number == 24 else case.first_url)
        check(page["mount"] == case.opened["mount"] and page["document"] == case.opened["document"],
              "Cancel or close lost the original surface")
        return {"sameDocument": True, "page": page}
    if phase == "before-close":
        return recovery.closing(case)
    if phase == "closed":
        return recovery.released(case, ctx)
    check(phase == "receipts", "Unknown website interaction")
    return recovery.receipts(case, ctx, pages=2 if case.number == 24 else 1)
